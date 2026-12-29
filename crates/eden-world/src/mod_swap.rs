//! A texture pack list change shows on the loaded map without a map load.
//!
//! Every frame [`pump`] compares `eden_client::texmod_hook::generation` (it
//! moves on every `ModList` change: a tick, a reorder, an add, a remove, a
//! drop install) with the one it last handled. When it moved:
//!
//! 1. A worker decodes every texture `scene_texture` uploaded since the map
//!    load began, through the hook as it now stands, then the map's terrain
//!    tiles. Nothing is decoded on the frame thread.
//! 2. Each frame takes decoded textures for at most [`FRAME_BUDGET`] and
//!    uploads their new pictures aside (`Scene::prepare_atlas`: one waited
//!    upload each, so a frame takes at least one). Only a texture that now
//!    decodes as RGBA (a replacement) or that showed one is uploaded; the
//!    file's own blocks over the file's own blocks are skipped.
//! 3. When the worker is done, one frame switches every prepared atlas at
//!    once (`Scene::commit_atlases`: each holder rebuilt once) and, when the
//!    tiles differ from those shown, uploads the terrain's array again whole
//!    (one waited upload of the map's tiles: that frame is over the budget).
//!
//! **Newest change wins:** a change during a swap drops what was prepared
//! and starts over from the list as it then stands. A map load drops the
//! swap (the new map decodes through the hook itself).
//!
//! A Texture quality change (`eden_render::texture_lod`) runs the same swap
//! over the agent, NPC and item model textures alone (`Uploaded::model`),
//! each uploaded again at the new level whatever it decodes as, no tiles:
//! the client re-marks every texture, and the shown map is uploaded again
//! whole by its own path (`map_view::load`). A map load during it starts it
//! over on the models noted then.
//!
//! Not covered (they change at the next map load): the sky and the water,
//! which hold their own images. Composited textures (dyed armour, faces) are
//! never replaced by a pack at all.

use std::hash::{Hash as _, Hasher as _};
use std::sync::mpsc;
use std::time::{Duration, Instant};

use eden_client::scene::geometry::SceneTexture;
use eden_render::AtlasId;
use eden_render::terrain::pass::TileLevels;

use eden_mapdraw::scene_texture::Uploaded;

/// The swap's upload time a frame, `untuned`: one prepared texture is about
/// 1.3 ms (a submit and its wait), so most frames take one or two.
const FRAME_BUDGET: Duration = Duration::from_millis(2);

/// The textures the worker decodes between looks at whether anyone still
/// listens (a newer change dropped the swap).
const DECODE_CHUNK: usize = 16;

/// What the worker hands back.
enum Decoded {
    Texture(SceneTexture),
    /// The terrain's tiles and a fingerprint of their level-0 bytes.
    Tiles(Vec<TileLevels>, u64),
}

/// What a swap replaces.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
struct Replace {
    /// A pack list change: every noted texture that decodes as RGBA now or
    /// showed RGBA, and the terrain tiles.
    packs: bool,
    /// A Texture quality change: every noted model texture.
    models: bool,
}

impl Replace {
    /// Whether a noted texture that showed RGBA or not (`was_rgba`), a
    /// model's or not (`model`), now decoding as RGBA (`rgba`) or not,
    /// takes its new picture.
    fn wants(self, (was_rgba, model): (bool, bool), rgba: bool) -> bool {
        (self.packs && (rgba || was_rgba)) || (self.models && model)
    }

    /// The files the worker decodes out of the noted `(file, model)`s,
    /// sorted, once each.
    fn files(self, noted: impl IntoIterator<Item = (u32, bool)>) -> Vec<u32> {
        let mut files: Vec<u32> = noted
            .into_iter()
            .filter(|&(_, model)| self.packs || (self.models && model))
            .map(|(file, _)| file)
            .collect();
        files.sort_unstable();
        files.dedup();
        files
    }

    /// The swap to run after a change: the running one's scope (`running`)
    /// and the changes' (a newer change starts over, losing neither).
    fn after(running: Option<Self>, packs: bool, models: bool) -> Option<Self> {
        let was = running.unwrap_or_default();
        let next = Self {
            packs: was.packs || packs,
            models: was.models || models,
        };
        (next.packs || next.models).then_some(next)
    }

    /// The swap to start again after a map load dropped this one: a quality
    /// change still owes the models (those noted after the load); a pack
    /// swap is the new map's own decode's.
    fn after_map_load(self) -> Option<Self> {
        self.models.then_some(Self {
            packs: false,
            models: true,
        })
    }
}

/// A swap under way.
struct Job {
    /// What it replaces.
    replace: Replace,
    /// `scene_texture::forget`'s count when it began.
    epoch: u64,
    noted: Vec<Uploaded>,
    decoded: mpsc::Receiver<Decoded>,
    tiles: Option<(Vec<TileLevels>, u64)>,
    /// The atlases prepared so far, and whether each now shows RGBA.
    prepared: Vec<(AtlasId, bool)>,
    began: Instant,
}

/// The swap's state, held by the map view's clock (`MapClock`), so
/// each view starts at its own first frame (no global).
#[derive(Default)]
pub struct ModSwap {
    /// The hook generation last handled; `None` before the first frame.
    seen: Option<u64>,
    /// The Texture quality level last handled; `None` before the first
    /// frame.
    lod_seen: Option<u32>,
    /// The fingerprint of the tiles last uploaded by a swap, and the map
    /// load (`scene_texture::forget`'s count) it belongs to.
    tiles_shown: Option<(u64, u64)>,
    job: Option<Job>,
}

/// Whether a swap runs (its worker's channel and textures carry no `Debug`).
impl std::fmt::Debug for ModSwap {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("ModSwap")
            .field("seen", &self.seen)
            .field("lod_seen", &self.lod_seen)
            .field("tiles_shown", &self.tiles_shown)
            .field("job", &self.job.is_some())
            .finish()
    }
}

/// One frame of the swap for map `map`, drawn on `renderer`. Nothing while
/// the pack list and the Texture quality stand.
pub fn pump(
    state: &mut ModSwap,
    map: u32,
    renderer: &mut impl eden_mapdraw::map_surface::MapSurface,
) {
    let generation = eden_client::texmod_hook::generation();
    let lod = eden_render::texture_lod();
    let (Some(seen), Some(lod_seen)) = (state.seen, state.lod_seen) else {
        // The first frame: what is loaded was decoded through this list, at
        // this level.
        state.seen = Some(generation);
        state.lod_seen = Some(lod);
        return;
    };
    let (packs, models) = (seen != generation, lod_seen != lod);
    if packs || models {
        state.seen = Some(generation);
        state.lod_seen = Some(lod);
        let running = state.job.take().map(|job| job.replace);
        if running.is_some()
            && let Some(scene) = renderer.world_scene()
        {
            scene.discard_prepared_atlases();
        }
        state.job = Replace::after(running, packs, models).and_then(|replace| start(map, replace));
    }
    let Some(job) = state.job.as_mut() else {
        return;
    };
    let Some(scene) = renderer.world_scene() else {
        return;
    };
    if eden_mapdraw::scene_texture::epoch() != job.epoch {
        scene.discard_prepared_atlases();
        state.job = job
            .replace
            .after_map_load()
            .and_then(|replace| start(map, replace));
        return;
    }
    let frame = Instant::now();
    let done = loop {
        match job.decoded.try_recv() {
            Ok(Decoded::Texture(texture)) => {
                let rgba = texture.blocks().is_none();
                for noted in job.noted.iter().filter(|n| n.file == texture.file_id()) {
                    if !job.replace.wants((noted.rgba, noted.model), rgba) {
                        continue;
                    }
                    match eden_mapdraw::scene_texture::prepare(scene, noted.atlas, &texture) {
                        Ok(()) => job.prepared.push((noted.atlas, rgba)),
                        Err(error) => tracing::warn!(%error, "a texture was not replaced"),
                    }
                }
            }
            Ok(Decoded::Tiles(tiles, print)) => job.tiles = Some((tiles, print)),
            Err(mpsc::TryRecvError::Empty) => break false,
            Err(mpsc::TryRecvError::Disconnected) => break true,
        }
        if frame.elapsed() >= FRAME_BUDGET {
            break false;
        }
    };
    if !done {
        return;
    }
    let Some(job) = state.job.take() else {
        return;
    };
    let changed = match scene.commit_atlases() {
        Ok(changed) => changed,
        Err(error) => {
            tracing::warn!(%error, "the prepared textures were not switched");
            0
        }
    };
    for (atlas, rgba) in &job.prepared {
        eden_mapdraw::scene_texture::set_rgba(*atlas, *rgba);
    }
    let mut tiles_again = 0_usize;
    if let Some((tiles, print)) = job.tiles
        && state.tiles_shown != Some((job.epoch, print))
    {
        match renderer.set_terrain_tiles(&tiles) {
            Ok(()) => {
                state.tiles_shown = Some((job.epoch, print));
                tiles_again = tiles.len();
            }
            Err(error) => tracing::warn!(%error, "the terrain tiles were not replaced"),
        }
    }
    let why = match job.replace {
        Replace {
            packs: true,
            models: true,
        } => "texture packs and texture quality changed",
        Replace { packs: true, .. } => "texture packs changed",
        Replace { .. } => "texture quality changed (model textures)",
    };
    eden_base::report(&format_args!(
        "map {map}: {why}: {changed} of {} loaded textures and {tiles_again} \
         terrain tiles replaced in place, {:.0} ms after the change",
        job.noted.len(),
        job.began.elapsed().as_secs_f64() * 1000.0
    ));
}

/// Starts the worker over what is loaded now; `None` when it will not start.
fn start(map: u32, replace: Replace) -> Option<Job> {
    let (noted, epoch) = eden_mapdraw::scene_texture::uploaded();
    let files = replace.files(noted.iter().map(|n| (n.file, n.model)));
    let tiles = replace.packs;
    let (send, decoded) = mpsc::channel();
    std::thread::Builder::new()
        .name("eden-mod-swap".into())
        .spawn(move || decode(map, (&files, tiles), &send))
        .inspect_err(|error| tracing::warn!(%error, "the texture swap did not start"))
        .ok()?;
    Some(Job {
        replace,
        epoch,
        noted,
        decoded,
        tiles: None,
        prepared: Vec::new(),
        began: Instant::now(),
    })
}

/// The worker: `files` through the hook, then `map`'s terrain tiles when
/// `tiles`. It stops when the frame thread dropped the swap.
fn decode(map: u32, (files, tiles): (&[u32], bool), send: &mpsc::Sender<Decoded>) {
    let (Some(loader), Some(surfaces)) = (
        crate::map_load::loaders::map_loader(),
        crate::map_load::loaders::surface_loader(),
    ) else {
        return;
    };
    for chunk in files.chunks(DECODE_CHUNK) {
        for texture in loader.textures(chunk.to_vec()) {
            eden_mapdraw::scene_texture::expand_for_upload(&texture);
            if send.send(Decoded::Texture(texture)).is_err() {
                return;
            }
        }
    }
    if !tiles {
        return;
    }
    let surface = surfaces.surface(map);
    let mut print = std::hash::DefaultHasher::new();
    for texture in surface.textures() {
        let Some(texture) = texture.as_ref() else {
            continue;
        };
        texture
            .dxt3_levels()
            .map_or_else(|| texture.levels().first(), |blocks| blocks.first())
            .hash(&mut print);
    }
    if let Some(tiles) = crate::map_load::content::bake_tiles(map, &surface) {
        // A dropped swap: nothing to do with the tiles.
        let _ = send.send(Decoded::Tiles(tiles, print.finish()));
    }
}

#[cfg(test)]
mod tests;
