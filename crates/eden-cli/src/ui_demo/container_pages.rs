//! The pregame's and the world UI's shot pages over an
//! ingested container with no archive behind it. `#[ignore]`: needs
//! the game executable beside `EDEN_GAME_DAT`.
//!
//! Each page is settled over the archive through a recording source; exactly
//! the files it read go into a fresh container (as an ingest stores them);
//! the pages are settled again over the container alone and must draw the
//! same: the draw count and every texture upload's pixels.

use std::collections::{BTreeSet, HashMap, HashSet};
use std::path::Path;
use std::sync::mpsc::SyncSender;
use std::sync::{Arc, Mutex};

use eden_client::ui_strings::Language;
use eden_core::AssetId;
use eden_store::{
    Asset, AssetSource, BoxFuture, Completion, FetchRequest, LegacyArchiveSource, Presence,
    StoreError,
};
use eden_ui::game::UiScaleLevel;

use super::{Build, DEMO_SIZE, GameScene, SceneCache};
use eden_render::UiTextureId;

use crate::epaint_adapter::{UiTextures, texture_id};

/// Frames a page gets to land its strings and decode its art.
const FRAME_CAP: usize = 600;

/// A source that names every id it was asked for.
#[derive(Debug)]
pub(crate) struct Recording {
    pub(crate) inner: Arc<dyn AssetSource>,
    pub(crate) ids: Mutex<BTreeSet<AssetId>>,
}

impl Recording {
    fn note(&self, id: AssetId) {
        self.ids.lock().expect("ids").insert(id);
    }
}

impl AssetSource for Recording {
    fn name(&self) -> &'static str {
        "recording"
    }

    fn fetch(&self, req: FetchRequest) -> BoxFuture<'_, Result<Asset, StoreError>> {
        self.note(req.id);
        self.inner.fetch(req)
    }

    fn probe(&self, id: AssetId) -> Presence {
        self.inner.probe(id)
    }

    fn fetch_many(&self, ids: Vec<AssetId>, out: SyncSender<Completion>) -> BoxFuture<'_, ()> {
        for &id in &ids {
            self.note(id);
        }
        self.inner.fetch_many(ids, out)
    }
}

/// One page as drawn: its name, the settled frame's draw count, and the
/// wrapping sum of an `FNV-1a` hash (size and pixels) of every texture the
/// settled frame draws, as last uploaded. Not the upload history: a page
/// draws placeholder text until its strings land, and how many frames that
/// takes is the run's timing.
type Page = (&'static str, usize, u64);

/// Writes a patch upload into its texture's pixels.
#[allow(
    clippy::arithmetic_side_effects,
    reason = "texel offsets inside an upload the renderer accepted; out of range is skipped by get"
)]
fn patch(pixels: &mut [u8], width: u32, [x, y]: [u32; 2], [w, h]: [u32; 2], src: &[u8]) {
    let row = (w as usize) * 4;
    for r in 0..h as usize {
        let at = ((y as usize + r) * width as usize + x as usize) * 4;
        if let (Some(dst), Some(from)) = (
            pixels.get_mut(at..at + row),
            src.get(r * row..(r + 1) * row),
        ) {
            dst.copy_from_slice(from);
        }
    }
}

fn fnv(hash: u64, bytes: &[u8]) -> u64 {
    bytes.iter().fold(hash, |h, &b| {
        (h ^ u64::from(b)).wrapping_mul(0x0100_0000_01b3)
    })
}

/// Every shot page of `build` over `source`.
fn pages(source: &Arc<dyn AssetSource>, dat: Option<&Path>, exe: &Path, build: Build) -> Vec<Page> {
    let cache = SceneCache::open_over(source, dat, exe, Language::ENGLISH).expect("scene");
    let mut scene = GameScene::open_with(cache, DEMO_SIZE, UiScaleLevel::Normal, build);
    let names = scene.shot_pages();
    names
        .iter()
        .enumerate()
        .map(|(page, &name)| {
            crate::ui_shot::script(&mut scene, page);
            // Each texture's latest whole upload while the page settles.
            let mut live: HashMap<UiTextureId, ([u32; 2], Vec<u8>)> = HashMap::new();
            let mut drawn = Vec::new();
            // The last frame's draw count: a page is settled only when a settled
            // frame draws what the one before it did (the first page's
            // images are asked for only as its first frames draw).
            let mut before: Option<usize> = None;
            for _ in 0..FRAME_CAP {
                scene.land_strings();
                scene.after_input();
                let gw = scene.frame();
                for upload in UiTextures::from_game_ui(&gw).uploads() {
                    if upload.whole {
                        live.insert(upload.id, (upload.size, upload.pixels.to_vec()));
                    } else if let Some((size, pixels)) = live.get_mut(&upload.id) {
                        patch(pixels, size[0], upload.offset, upload.size, upload.pixels);
                    }
                }
                drawn = gw
                    .draws
                    .iter()
                    .map(|d| texture_id(d.mesh.texture_id))
                    .collect();
                let same = before == Some(drawn.len());
                if same && scene.strings_settled() && !scene.res.images_waiting() {
                    break;
                }
                before = Some(drawn.len());
            }
            // The settled frame's textures by content: ids and the frames
            // strings and images took to land do not move it.
            let used: HashSet<UiTextureId> = drawn.iter().copied().collect();
            let hash = used
                .iter()
                .filter_map(|id| live.get(id))
                .map(|(size, pixels)| {
                    let one = fnv(0xcbf2_9ce4_8422_2325, &size[0].to_le_bytes());
                    fnv(fnv(one, &size[1].to_le_bytes()), pixels)
                })
                .fold(0u64, u64::wrapping_add);
            (name, drawn.len(), hash)
        })
        .collect()
}

/// The pregame's and the world UI's pages, over `source`.
fn both(source: &Arc<dyn AssetSource>, dat: Option<&Path>, exe: &Path) -> Vec<Page> {
    let mut all = pages(source, dat, exe, crate::ui_pregame::shell_spec().build);
    all.extend(pages(source, dat, exe, crate::world_ui::WorldUi::build));
    all
}

/// A fresh container at `root` holding what an ingest of `dat` would for
/// `ids`: each file under every id hard-linked to its MFT slot (a baseId and
/// its fileId share one), plus the depend table (the largest id hard-linked
/// with kind `0x1001`, as `eden_store::port_legacy_archive` picks it) and the
/// provisioning record naming it. The records written.
pub(crate) fn ingest_subset(
    dat: &Path,
    legacy: &Arc<dyn AssetSource>,
    ids: &BTreeSet<AssetId>,
    root: &Path,
) -> usize {
    use eden_container::{Container, ContainerOptions};
    if let Some(dir) = root.parent() {
        drop(std::fs::remove_dir_all(dir));
    }
    std::fs::create_dir_all(root).expect("root");
    Container::create(root, ContainerOptions::default()).expect("create");
    let container = Container::open(root).expect("open");
    let mut writer = container.open_writer().expect("writer");
    let archive = eden_container::legacy::LegacyArchive::open_path(dat).expect("archive");
    let group = |id: u32| -> Vec<u32> {
        archive.find_mft_index(id).map_or_else(Vec::new, |slot| {
            archive
                .directory_records()
                .filter(|record| record.mft_index == slot)
                .map(|record| record.file_id)
                .collect()
        })
    };
    let depend_table = group(0x1001).into_iter().max().expect("a depend table");
    let mut held = 0usize;
    let asked = ids
        .iter()
        .map(|id| u32::try_from(id.raw()).expect("a file id"));
    // A model (head stream 2, its bloat) is kept as
    // its served stream 0, as the port and a download store it.
    let download = LegacyArchiveSource::open(dat).expect("archive");
    let model = |id: u32| {
        archive
            .find_mft_index(id)
            .and_then(|slot| archive.entry(slot))
            .is_some_and(|e| e.stream_index == 2)
    };
    for file in asked.chain([depend_table]) {
        let id = AssetId::from_raw(u64::from(file));
        let read = if model(file) {
            download.read_download_form(id)
        } else {
            eden_store::block_on(legacy.fetch(FetchRequest::one_off(id)))
        };
        let Ok(asset) = read else {
            continue;
        };
        for linked in group(file) {
            writer
                .put_and_commit(AssetId::from_raw(u64::from(linked)), &asset.bytes)
                .expect("put");
            held = held.saturating_add(1);
        }
    }
    drop(archive);
    let record = eden_store::ProvisioningRecord {
        depend_table,
        latest_exe: 0,
    };
    writer
        .put_and_commit(eden_store::PROVISIONING_RECORD_ID, &record.to_bytes())
        .expect("record");
    writer.close().expect("close");
    held
}

#[test]
#[ignore = "requires a real Gw.exe + Gw.dat (EDEN_GAME_DAT); set EDEN_REQUIRE_GAME_DAT=1 to make a skip a failure"]
fn the_shot_pages_draw_the_same_from_an_ingested_container_alone() {
    let required = std::env::var("EDEN_REQUIRE_GAME_DAT").is_ok_and(|v| v == "1");
    let Some(dat) = std::env::var_os("EDEN_GAME_DAT").map(std::path::PathBuf::from) else {
        assert!(!required, "EDEN_REQUIRE_GAME_DAT=1 but no EDEN_GAME_DAT");
        println!("SKIPPED -- NOT A PASS: EDEN_GAME_DAT is not set");
        return;
    };
    let exe = dat.with_file_name("Gw.exe");
    let legacy: Arc<dyn AssetSource> = Arc::new(LegacyArchiveSource::open(&dat).expect("archive"));
    let recording = Arc::new(Recording {
        inner: Arc::clone(&legacy),
        ids: Mutex::default(),
    });
    let recorded: Arc<dyn AssetSource> = Arc::<Recording>::clone(&recording);
    let from_dat = both(&recorded, Some(&dat), &exe);
    let ids = std::mem::take(&mut *recording.ids.lock().expect("ids"));

    let dir = std::env::temp_dir().join(format!("eden-container-pages-{}", std::process::id()));
    let root = dir.join("eden.container");
    let held = ingest_subset(&dat, &legacy, &ids, &root);
    println!(
        "{} pages; the pages read {} ids, {held} records in the container",
        from_dat.len(),
        ids.len()
    );

    let alone = eden_client::setup::profile::game_source(Some(&root), None).expect("the container");
    // Every file the pages read that archive serves, the container serves.
    // (The rest are probes the archive refuses too.)
    let served = |source: &Arc<dyn AssetSource>, id: AssetId| {
        eden_store::block_on(source.fetch(FetchRequest::one_off(id))).is_ok()
    };
    let missing: Vec<u64> = ids
        .iter()
        .filter(|&&id| served(&legacy, id) && !served(&alone, id))
        .map(|id| id.raw())
        .collect();
    // Served by both with other bytes: the container reads a baseId through
    // the depend table (`depend_source.rs`), the archive by its own entry.
    let bytes = |source: &Arc<dyn AssetSource>, id: AssetId| {
        eden_store::block_on(source.fetch(FetchRequest::one_off(id)))
            .map(|a| a.bytes)
            .ok()
    };
    let converted: Vec<u64> = ids
        .iter()
        .filter(|&&id| {
            bytes(&legacy, id).is_some_and(|b| bytes(&alone, id).is_some_and(|c| b != c))
        })
        .map(|id| id.raw())
        .collect();
    println!("other bytes from the container (depend conversion): {converted:?}");
    // The settled pictures over the archive, for comparing runs.
    for (name, draws, hash) in &from_dat {
        println!("page {name}: {draws}/{hash:x}");
    }
    let from_container = both(&alone, None, &exe);
    // The art's download form (an item model's impostor) from the archive,
    // every other file from the container: `UiArt::open_game_source`.
    let with_download = both(&alone, Some(&dat), &exe);
    // The control: The archive again (a page that differs from itself is the
    // run's own timing: strings landing mid-settle).
    let again = both(&legacy, Some(&dat), &exe);
    drop(std::fs::remove_dir_all(&dir));
    let differ = |other: &[Page]| -> Vec<String> {
        from_dat
            .iter()
            .zip(other)
            .filter(|(a, b)| a != b)
            .map(|(a, b)| format!("{}: {}/{:x} vs {}/{:x}", a.0, a.1, a.2, b.1, b.2))
            .collect()
    };
    let draws = |pages: &[Page]| pages.iter().map(|p| (p.0, p.1)).collect::<Vec<_>>();
    println!(
        "container alone, pixels differ: {:#?}",
        differ(&from_container)
    );
    println!(
        "container + download form, pixels differ: {:#?}",
        differ(&with_download)
    );
    println!("Gw.dat twice, pixels differ: {:#?}", differ(&again));
    assert!(
        from_dat.len() > 2 && from_dat.iter().all(|p| p.1 > 0),
        "{from_dat:?}"
    );
    assert!(
        missing.is_empty(),
        "read over Gw.dat, not served by the container: {missing:?}"
    );
    assert_eq!(
        draws(&from_container),
        draws(&from_dat),
        "draw counts, container alone"
    );
    assert_eq!(
        draws(&with_download),
        draws(&from_dat),
        "draw counts, container + download"
    );
}
