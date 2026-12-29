//! The pregame 3D backdrop's joins: a chapter's scene and a character loaded
//! into an `eden_render::Scene`, the chapter's light rig, frustum and clear.
//!
//! # The joins
//!
//! **The character is TEXTURED, not flat.** `eden-client` decides which
//! composite slot each geoset samples and builds the texels for each slot;
//! `eden-render` hands back an opaque [`AtlasId`] per upload; [`upload_atlases`]
//! plus [`part_texture`] are the only place the two meet.
//!
//! **The ENVIRONMENT is textured too, by a second join of the same shape with a
//! different key.** A scene model binds no composite atlas, so what the client
//! samples for it is its own base texture, out of the model's `0x0FA5` table.
//! `eden-client` decodes those to `R8G8B8A8` and gives each part the `.dat`
//! file id that selects one; [`upload_scene_textures`] uploads them, and
//! [`part_texture`] applies the client's own precedence -- a bound blit texture
//! first, the base texture otherwise. **Two keys, two maps, one rule**, and
//! they are two maps rather than one because binding a character's atlas to a
//! backdrop is the wrong-texels defect exactly.
//!
//! **The scene is LIT BY ITSELF.** [`scene_rig`] joins the chapter's ambient
//! and its models' omni lights to the renderer's rig; the chapter's
//! `(112, 98, 98)` ambient and the backdrop's omni lights reach the shader.

use std::collections::BTreeMap;

use eden_client::scene::geometry::SceneOmniLight;
use eden_client::{CharacterAtlas, CharacterGeometry, SceneGeometry, SceneTexture};
use eden_render::light::PART_COLOURS;
use eden_render::light::{
    DIAGNOSTIC_AMBIENT, DOLL_AMBIENT, DirectionalLight, FILL, KEY, LightRig, OmniLight,
    rig_uniform_from_scene_with_omni_at_base,
};
use eden_render::{
    AlphaTest, AtlasId, Blend, PartAppearance, PartGeometry, RenderError, Scene, Subject, Transform,
};

use crate::doll_draw::siblings::Siblings;

/// The hue, chosen explicitly rather than by `Scene`'s load order.
///
/// **`get` rather than `[]`, and the fallback is unreachable by construction**
/// — `i % len` is in range for any `i` — but this crate denies
/// `indexing_slicing` outside tests and an index a reader has to verify is
/// worse than one they do not. The pregame keeps the cycle because it is what
/// it drew before; the map window does not, which is why `main.rs` has one
/// colour for the ground and one for the props.
fn cycled_part_colour(i: usize) -> [f32; 3] {
    // `checked_rem` rather than `%`: the divisor is a non-empty array's
    // length and cannot be zero, but this crate denies bare arithmetic and a
    // reader should not have to prove that to read the line.
    i.checked_rem(PART_COLOURS.len())
        .and_then(|n| PART_COLOURS.get(n))
        .copied()
        .unwrap_or([1.0, 1.0, 1.0])
}

/// The game's world up.
///
/// **Data about the game's world, written here because this is the composition
/// root**. The test that keeps this honest: if `eden-cli` ever needs a depth
/// range or a Y-flip, the conversion has leaked, and that is the defect.
/// Neither appears in this
/// file.
pub const GAME_UP: [f32; 3] = [0.0, 0.0, -1.0];

/// The direction from the subject toward the eye: level, **north of the
/// subject looking south**, and **perpendicular to [`GAME_UP`]**, which
/// `frame_bounding_box` enforces rather than documents. A camera off that plane
/// makes a correctly proportioned standing figure look wrong on screen.
///
/// `+Y` and not `-Y`, and the difference was **read off the screen rather than
/// reasoned about**: with the eye south of the origin the pregame character
/// renders back-to-camera, so the bind pose faces **north** (`+Y`) and the
/// eye belongs on that side. Nothing about the geometry, the decode or the
/// conversion changes -- this moves the eye 180 degrees around the subject and
/// is the composition root's framing choice, which belongs here.
///
/// **It agrees with the client's one fixed camera.** Chapter 1's login camera
/// (`eden_client::scene::camera`) looks along `-Y` from its eye, never along its
/// track's rotation (`eden_assets::pregame::track_view`), so
/// an eye on the `+Y` side looking `-Y` is the client's own axis.
pub const VIEW_AXIS: [f32; 3] = [0.0, 1.0, 0.0];

/// Which subject the camera is framed on.
///
/// **The character**, and the alternative was measured rather than reasoned
/// about. `None` frames the union of everything loaded, which is the obvious
/// first camera and produces a picture of *the outside of the sky dome*: the
/// scene's union box is about 56,000 x 59,000 x 28,000 units, so the derived
/// eye sits ~67,000 units out, outside every model, and the dome occludes the
/// backdrop entirely. A screenshot of that is a smooth shaded hemisphere and
/// says nothing about whether anything decoded.
///
/// Framing the character puts the eye ~61 units from the origin, **inside** the
/// scene at about standing height, which is where the client's own camera is.
/// `Scene::record` then widens the far plane to reach the whole union, so the
/// backdrop behind the character is not clipped away.
///
/// **Eden's own choice, not a client fact**, for the orbit only: Chapter 1's
/// login draws through its own camera (`eden_client::scene::camera`), which
/// frames nothing.
pub const FRAME_ON: Option<Subject> = Some(Subject::Character);

/// The vertical field of view used when the chapter carries none, in radians.
///
/// **Eden's own parameter, and NOT a client fact.** Of the two pregame
/// frustums, the *character's* is unknown.
///
/// The chapter's **scene** frustum is a different matter --
/// [`chapter_fov_y_radians`] reads it off the scene descriptor, and when it
/// does, this default is not used. Chapter 1 supplies one; Chapters 2-4 do not,
/// and those fall back to this line.
const FOV_Y_RADIANS: f32 = std::f32::consts::FRAC_PI_6;

/// The value preference 43 that selects Chapter 1.
///
/// A citation and not a copy: [`eden_client::CHAPTER_PREFS`] is built from
/// `Chapter::…::pref_value()` in chapter order, and `eden-cli` may not name
/// `Chapter` itself.
const CH1_PREF: u32 = eden_client::CHAPTER_PREFS[0];

/// The colour **Chapter 1** clears its frame to, straight RGBA.
///
/// Chapter 1 clears to transparent black, `eden_assets::pregame::CLEAR_COLOUR`
/// = `[0, 0, 0, 0]`.
///
/// **The alpha is Eden's, and the RGB is the client's.** The client's value is
/// a colour handed to a clear on a target that is composited afterwards; this
/// one clears the **swapchain image**, where a zero alpha composites the
/// desktop through the window on any compositor that honours it — which reads
/// as a rendering bug. So the alpha is forced to `1.0` and nothing else moves.
/// `the_clear_colour_is_opaque_and_in_range` pins that for all four chapters.
///
/// It is a literal rather than a read of `CLEAR_COLOUR` because `eden-cli` does
/// not depend on `eden-assets` and `SceneDesc` carries no clear colour.
/// An `eden-assets` change would retire this copy.
const CH1_CLEAR: [f32; 4] = [0.0, 0.0, 0.0, 1.0];

/// Uploads a character's composite atlases and returns the slot-to-handle map
/// its parts are drawn through.
///
/// **This is the join.** `eden-client` decides which slot each geoset's
/// material samples and builds the texels for each slot; `eden-render` hands
/// back an opaque [`AtlasId`] for each upload; and this map is the only place
/// the two meet. Neither side can perform it alone: the decoder has no handle
/// to give and the renderer has no slot to look up, which is why the
/// composition root owns it and why nothing here interprets what a slot *is*.
///
/// A slot with no atlas simply has no entry, so the part draws flat — the same
/// outcome as a material naming no composited slot at all.
///
/// # Errors
///
/// As `eden_render::Scene::upload_atlas`: an upload failure is a GPU condition,
/// not an asset one, and the caller treats it the way it treats a failed mesh
/// upload.
fn upload_atlases(
    scene: &mut Scene,
    atlases: &[CharacterAtlas],
) -> Result<BTreeMap<usize, AtlasId>, RenderError> {
    let mut out = BTreeMap::new();
    for atlas in atlases {
        let id = scene.upload_atlas(atlas.width(), atlas.height(), atlas.pixels())?;
        out.insert(atlas.slot(), id);
    }
    Ok(out)
}

/// A character's two uploaded texture maps: composite slot → handle, and `.dat`
/// file id → handle.
///
/// **A named alias and not a bare tuple only because `clippy::type_complexity`
/// refuses the tuple** — the same reason `eden_client::CharacterPart` is one,
/// and it changes nothing for the caller, which destructures the pair with
/// `let`.
type CharacterTextureMaps = (BTreeMap<usize, AtlasId>, BTreeMap<u32, AtlasId>);

/// Loads every decoded part of `geometry` into `scene` and poses it, returning
/// `(textured, posed)`.
///
/// **The two counts are the join's own report and neither is decoration.**
/// `textured` says the atlas mapping ran at all — a wrong atlas still draws a
/// whole character, so nothing else distinguishes a working mapping from one
/// that resolved nothing. `posed` says the *skeleton* reached the geometry,
/// which no picture can: a bind pose is the identity, so an unskinned
/// character and a correctly posed one are the same image.
///
/// # Errors
///
/// [`RenderError`] from the first part that will not upload. A GPU condition
/// rather than an asset one, so the caller stops rather than skipping.
pub fn load_character_parts(
    scene: &mut Scene,
    geometry: &CharacterGeometry,
    atlases: &BTreeMap<usize, AtlasId>,
    uploaded: &BTreeMap<u32, AtlasId>,
) -> Result<(usize, usize), RenderError> {
    load_character_parts_at(scene, geometry, atlases, uploaded, [0.0; 3])
}

/// [`load_character_parts`] with the character standing at `at` (world
/// units, `−Z` up) instead of its model origin: the environment's character
/// placement (`eden_client::CharacterPlacement`, action point `0x8ebf`).
/// A translation only; the placements read so far all face `+Y`.
///
/// The palette path ignores the part transform (`mesh.vert`: a palette is a
/// complete model->world transform), so a posed part's palette rows carry
/// the translation too, and the part's bounds move with it.
///
/// # Errors
///
/// As [`load_character_parts`].
pub fn load_character_parts_at(
    scene: &mut Scene,
    geometry: &CharacterGeometry,
    atlases: &BTreeMap<usize, AtlasId>,
    uploaded: &BTreeMap<u32, AtlasId>,
    at: [f32; 3],
) -> Result<(usize, usize), RenderError> {
    load_character_parts_scaled(scene, geometry, atlases, uploaded, at, 1.0)
}

/// [`load_character_parts_at`] with the model scaled by `scale` about its
/// origin (the feet) before the move: the appearance height.
/// The palette rows, the part transform and the bounds all scale.
///
/// # Errors
///
/// As [`load_character_parts`].
pub fn load_character_parts_scaled(
    scene: &mut Scene,
    geometry: &CharacterGeometry,
    atlases: &BTreeMap<usize, AtlasId>,
    uploaded: &BTreeMap<u32, AtlasId>,
    at: [f32; 3],
    scale: f32,
) -> Result<(usize, usize), RenderError> {
    // A UI viewport's character: no chapter, so no mod2x latch (as
    // `agent_view::load_doll_model_parts`'s doll).
    load_character_parts_with_ids(scene, geometry, (atlases, uploaded), (at, scale), false)
        .map(|(textured, posed, _)| (textured, posed))
}

/// [`load_character_parts_scaled`] that also returns each geometry part's
/// scene part (`None` for a part that did not decode), for
/// [`pose_character`]; `mod2x`, the chapter's latch
/// (`eden_client::pregame_scene`), under which the parts' stage programs
/// are read.
///
/// # Errors
///
/// As [`load_character_parts`].
pub fn load_character_parts_with_ids(
    scene: &mut Scene,
    geometry: &CharacterGeometry,
    textures: (&BTreeMap<usize, AtlasId>, &BTreeMap<u32, AtlasId>),
    placed: ([f32; 3], f32),
    mod2x: bool,
) -> Result<(usize, usize, Vec<Option<eden_render::PartId>>), RenderError> {
    load_character_parts_with_uv(scene, geometry, textures, placed, mod2x)
        .map(|(textured, posed, ids, _)| (textured, posed, ids))
}

/// The parts [`load_character_parts_with_uv`] gives a texture-animation
/// clock: a world agent's stage programs scroll per frame
/// (`eden_mapdraw::uv_scroll::UvScroll`), and so do a pregame character's.
pub type CharacterLoad = (
    usize,
    usize,
    Vec<Option<eden_render::PartId>>,
    eden_mapdraw::uv_scroll::UvScroll,
);

/// [`load_character_parts_with_ids`] that also returns the parts whose
/// texture stages animate, for the caller's per-frame
/// `UvScroll::advance`; and uploads the techniques' cube maps
/// (`CharacterGeometry::cubes`) before the parts take their programs.
///
/// # Errors
///
/// As [`load_character_parts`].
pub fn load_character_parts_with_uv(
    scene: &mut Scene,
    geometry: &CharacterGeometry,
    (atlases, uploaded): (&BTreeMap<usize, AtlasId>, &BTreeMap<u32, AtlasId>),
    (at, scale): ([f32; 3], f32),
    mod2x: bool,
) -> Result<CharacterLoad, RenderError> {
    let mut ids = vec![None; geometry.len()];
    // At the origin and scale 1: `Transform::IDENTITY`'s rows exactly.
    let transform = Transform::from_basis_scale_translation(
        [[1.0, 0.0, 0.0], [0.0, 1.0, 0.0], [0.0, 0.0, 1.0]],
        scale,
        at,
    );
    let mut textured = 0usize;
    let mut posed = 0usize;
    let mut dx9s = CharacterPrograms::new(scene, (atlases, uploaded), mod2x)?;
    dx9s.upload_cubes(scene, geometry)?;
    // Parts drawn back to front among themselves (hair, a beard, a hood's fur
    // edge) take the character's one box and are keyed below, as an agent's.
    let siblings = Siblings::of_character(geometry);
    let whole = geometry.union_bounds();
    let mut palettes = vec![Vec::new(); geometry.len()];
    // `i` rather than `part`: the seam grew a seventh value,
    // and at `part` the destructure exceeds rustfmt's 100 columns, so
    // `else {` moves onto its own line -- one line over this function's
    // `too_many_lines` cap. Four characters, against an `#[allow]` that
    // would permanently weaken that gate for everything else in here.
    for i in 0..geometry.len() {
        let Some((desc, vertices, indices, min, max, slot, texture)) = geometry.part(i) else {
            continue;
        };
        let (min, max) = whole
            .filter(|_| siblings.as_ref().is_some_and(|s| s.holds(i)))
            .unwrap_or((min, max));
        // The client's three-way order. See `part_texture`.
        let atlas = part_texture(slot, atlases, texture, uploaded);
        textured = textured.saturating_add(usize::from(atlas.is_some()));
        // The material's blend, alpha test and draw state,
        // as the world's agent pass loads the same model
        // (`agent_view::agent_part` / `apply_part_state`): a hair part's
        // cut-out strands drew as solid sheets without the test.
        let state = geometry
            .part_state(i)
            .unwrap_or(eden_client::map_content::geometry::PartDrawState::OPAQUE);
        let alpha_test = geometry.part_alpha_test(i).flatten();
        let part = scene.load(
            Subject::Character,
            PartGeometry {
                desc,
                vertices,
                indices,
                min: shift(min.map(|v| v * scale), at),
                max: shift(max.map(|v| v * scale), at),
            },
            transform,
            PartAppearance {
                base_colour: cycled_part_colour(i),
                atlas,
                blend: eden_mapdraw::part_draw::part_blend(state),
                alpha_test: eden_mapdraw::map_frame::cut_out(alpha_test),
            },
        )?;
        eden_mapdraw::part_draw::apply_draw_state(scene, part, state);
        dx9s.apply(scene, part, (geometry, i));
        // THE POSE, and it is a second call rather than a parameter because
        // a palette is per part AND per pose -- geometry is uploaded once, a
        // pose changes per frame. `None` is the ordinary case and draws the
        // part at its transform. Both halves of `counts_as_posed` are
        // load-bearing; see that function.
        let palette = geometry
            .palette(i)
            .map(|rows| shifted_palette(&scaled_palette(rows, scale), at));
        let palette = palette.as_deref();
        posed = posed.saturating_add(usize::from(counts_as_posed(
            scene.set_palette(part, palette),
            palette,
        )));
        if let (Some(rows), Some(kept)) = (palette, palettes.get_mut(i)) {
            *kept = rows.to_vec();
        }
        if let Some(slot) = ids.get_mut(i) {
            *slot = Some(part);
        }
    }
    if let Some(siblings) = &siblings {
        siblings.key(scene, &|i| ids.get(i).copied().flatten(), &palettes);
    }
    dx9s.report(scene);
    Ok((textured, posed, ids, dx9s.take_uv()))
}

/// A pregame character's parts take their materials' programs, as the
/// world's agent pass gives an agent's (`agent_view::apply_part_programs`):
/// - The stage program, its layers' composite blit
///   slots sampling the character's atlases (`StageMapper::apply_composited`,
///   the world's call). Without it a part drew its base texture alone: a
///   metal's shine layer and a second texture were lost (armour too dark).
/// - The translated `DX9S` technique
///   (`Dx9sMapper::apply_character`; without it transparency is wrong). Its
///   cube maps
///   (`CharacterGeometry::cubes`) uploaded first, as the world agent pass
///   uploads `AgentModel::cubes`; a cube that did not decode takes the
///   client's failed-load placeholder, as in the world.
struct CharacterPrograms<'a> {
    stages: eden_mapdraw::stage_map::StageMapper,
    mapper: Option<eden_mapdraw::dx9s_map::scene::Dx9sMapper>,
    atlases: &'a BTreeMap<usize, AtlasId>,
    uploaded: &'a BTreeMap<u32, AtlasId>,
    cubes: BTreeMap<u32, eden_render::dx9s::cube::CubeId>,
}

impl<'a> CharacterPrograms<'a> {
    fn new(
        scene: &mut Scene,
        (atlases, uploaded): (&'a BTreeMap<usize, AtlasId>, &'a BTreeMap<u32, AtlasId>),
        mod2x: bool,
    ) -> Result<Self, RenderError> {
        Ok(Self {
            stages: eden_mapdraw::stage_map::StageMapper::new(scene, mod2x),
            mapper: scene
                .dx9s_rig()?
                .map(|rig| eden_mapdraw::dx9s_map::scene::Dx9sMapper::new(&rig)),
            atlases,
            uploaded,
            cubes: BTreeMap::new(),
        })
    }

    /// Uploads `geometry`'s cube maps for the techniques to sample (the
    /// world agent pass's `uploaded_cubes`).
    ///
    /// # Errors
    ///
    /// A GPU condition from an upload.
    fn upload_cubes(
        &mut self,
        scene: &mut Scene,
        geometry: &CharacterGeometry,
    ) -> Result<(), RenderError> {
        for cube in geometry.cubes() {
            if !self.cubes.contains_key(&cube.file_id)
                && let Some(id) = scene.upload_dx9s_cube(cube.width, cube.height, &cube.faces)?
            {
                self.cubes.insert(cube.file_id, id);
            }
        }
        Ok(())
    }

    /// The parts whose stage programs animate, with their clocks.
    fn take_uv(&mut self) -> eden_mapdraw::uv_scroll::UvScroll {
        std::mem::take(&mut self.stages.uv)
    }

    /// Part `i` of `geometry`, loaded as scene part `id`: its stage program,
    /// then its technique where the material has one (which the client draws
    /// instead).
    fn apply(
        &mut self,
        scene: &mut Scene,
        id: eden_render::PartId,
        (geometry, i): (&CharacterGeometry, usize),
    ) {
        let atlases = self.atlases;
        let blit = |slot: u8| atlases.get(&usize::from(slot)).copied();
        let program = geometry.part_stages(i, self.stages.mod2x());
        self.stages
            .apply_composited(scene, id, program, self.uploaded, &blit);
        if let Some(mapper) = self.mapper.as_mut() {
            mapper.apply_character(
                scene,
                id,
                (geometry, i),
                (self.uploaded, &self.cubes, &blit),
            );
        }
    }

    /// The mappers' tallies, as the scene parts report theirs.
    fn report(&self, scene: &Scene) {
        eden_base::report(&format_args!(
            "pregame: character parts: {}",
            self.stages.tally.line(0)
        ));
        if let Some(mapper) = self.mapper.as_ref() {
            eden_base::report(&format_args!(
                "pregame: {}",
                mapper.line_of("character parts", scene.dx9s_enabled())
            ));
        }
    }
}

/// Poses a loaded character (`ids` from [`load_character_parts_with_ids`])
/// on `palettes`, one per geometry part at the model origin, placed as the
/// load placed it (`at`, `scale`), its `siblings` keyed by where they now
/// stand. `false`, touching nothing, when the counts differ (the palettes are
/// another loader's parts).
pub fn pose_character(
    scene: &mut Scene,
    (ids, siblings): (&[Option<eden_render::PartId>], Option<&Siblings>),
    palettes: &[Vec<[[f32; 4]; 3]>],
    at: [f32; 3],
    scale: f32,
) -> bool {
    if ids.len() != palettes.len() {
        return false;
    }
    let placed: Vec<_> = palettes
        .iter()
        .map(|rows| shifted_palette(&scaled_palette(rows, scale), at))
        .collect();
    for (id, rows) in ids.iter().zip(&placed) {
        if let Some(id) = *id
            && !rows.is_empty()
        {
            let _live = scene.set_palette(id, Some(rows));
        }
    }
    if let Some(siblings) = siblings {
        siblings.key(scene, &|i| ids.get(i).copied().flatten(), &placed);
    }
    true
}

/// `p + at`.
fn shift(p: [f32; 3], at: [f32; 3]) -> [f32; 3] {
    [p[0] + at[0], p[1] + at[1], p[2] + at[2]]
}

/// A palette scaled by `scale` about the model origin: every element of each
/// 3x4 row (`S · M`).
fn scaled_palette(rows: &[[[f32; 4]; 3]], scale: f32) -> Vec<[[f32; 4]; 3]> {
    rows.iter()
        .map(|m| m.map(|row| row.map(|v| v * scale)))
        .collect()
}

/// A palette translated by `at`: each 3x4 row's `.w` (the game's own rows,
/// `mesh.vert`) gains that axis' offset.
fn shifted_palette(rows: &[[[f32; 4]; 3]], at: [f32; 3]) -> Vec<[[f32; 4]; 3]> {
    rows.iter()
        .map(|m| {
            let mut m = *m;
            for (row, offset) in m.iter_mut().zip(at) {
                row[3] += offset;
            }
            m
        })
        .collect()
}

/// Whether one part counts toward `posed`: `set_palette` found the part
/// (`applied`) **and** a palette was given.
///
/// `applied` alone is unconditionally `true` two lines after `load`, so
/// counting it makes `posed` equal `parts` on a run where the skeleton never
/// decoded; `palette.is_some()` alone counts a palette `clear_subject` had
/// already discarded. Generic over the palette so the test needs no matrix.
const fn counts_as_posed<T: ?Sized>(applied: bool, palette: Option<&T>) -> bool {
    applied && palette.is_some()
}

/// Uploads **both** of a character's texture sources and returns the two maps
/// its parts are drawn through: composite slot → handle, and `.dat` file id →
/// handle.
///
/// # Why both, and why together
///
/// The client's texture choice is three-way, not two-way:
/// a **filled** blit slot, else the model's own base texture, else white. So
/// a caller needs both maps to resolve any part, and a caller holding one of
/// them draws a whole class of subject untextured — which is what happened.
/// Once this path uploaded the atlases alone, and **every NPC drew flat**: an
/// NPC resolves to one model file id whose materials name no composited slot,
/// so the atlas map is empty for it and the fallback was never built.
///
/// They are uploaded in one call because the failure handling is identical and
/// because a call site that took one and forgot the other is exactly the defect
/// above. [`part_texture`] is the other half — it applies the order.
///
/// # If you are here because `uploaded` is reported unused, STOP
///
/// That diagnostic means a call site has stopped resolving through
/// [`part_texture`] — the only way this map goes unread — and **every NPC has
/// just gone back to drawing flat**. The obvious repair, renaming it
/// `_uploaded`, silences the one mechanism that notices.
///
/// # Errors
///
/// As `eden_render::Scene::upload_atlas`: a GPU condition, not an asset one.
pub fn upload_character_textures(
    scene: &mut Scene,
    geometry: &CharacterGeometry,
) -> Result<CharacterTextureMaps, RenderError> {
    let atlases = upload_atlases(scene, geometry.atlases())?;
    let textures = upload_scene_textures(scene, geometry.textures())?;
    Ok((atlases, textures))
}

/// [`load_environment`]'s answer: the scrolls, the parts per model, and the
/// scaled characters.
type LoadedEnvironment = (
    eden_mapdraw::uv_scroll::UvScroll,
    Vec<Vec<eden_render::PartId>>,
    Vec<CharacterScaled>,
);

/// Uploads one chapter's textures, loads its parts, and says what joined.
///
/// **The whole of drawing an environment**, a free function over
/// `(&mut Scene, &SceneGeometry)` so a caller holding a freshly decoded
/// geometry as a local can load it while the scene is borrowed out of its
/// renderer.
///
/// The caller has already cleared [`Subject::Environment`] if there was one.
/// This appends; it never clears.
///
/// Returns the parts whose textures scroll, for the caller's frame clock
/// (`PropClock::set_uv`): dropped, the scene draws its first frame forever.
/// And each of `geometry.animation()`'s instances' scene parts, in
/// part order (empty for a model this policy does not submit), for
/// `PropClock::set_scene_poses`.
///
/// # Errors
///
/// As `eden_render::Scene::upload_atlas` and `eden_render::Scene::load` — a GPU
/// condition, never an asset one. A texture that did not decode never reaches
/// here: it is absent from `textures()` and its parts simply find no entry.
#[allow(clippy::too_many_lines, reason = "one environment load, step by step")]
#[allow(clippy::float_cmp, reason = "the exact unscaled rate")]
pub fn load_environment(
    scene: &mut Scene,
    chapter_pref: u32,
    geometry: &SceneGeometry,
) -> Result<LoadedEnvironment, RenderError> {
    // **The environment's own join, and it is [`upload_atlases`]'s
    // twin with a different key**: `eden-client` decodes each distinct
    // base texture the chapter's parts name and each part carries the
    // `.dat` file id that selects one; this map is the only place the
    // two meet.
    let uploaded = upload_scene_textures(scene, geometry.textures())?;
    // The chapter's haze, which the client sets on activation:
    // the backdrop fogs as a map does, through the same formula
    // (`eden_client::pregame_fog`).
    let (fog_params, [r, g, b]) = eden_client::pregame_fog(chapter_pref);
    scene.set_fog(fog_params, [r, g, b, 0.0])?;
    // **The composited atlases a scene subject has, which is none.** A scene
    // model draws from its OWN textures, and passing the CHARACTER's atlases
    // here is the wrong-texels defect exactly -- a backdrop material naming
    // slot 0 would come back wearing somebody's face. The client binds a blit
    // slot's texture when one is bound and falls back to the model's base
    // texture when it is not, so the slot is resolved against the map this
    // subject actually holds.
    //
    // Empty for the shipped chapters: all 39 of Chapter 1's
    // backdrop layers and both of its sky layers carry `combine == 6`,
    // the "no blit texture" sentinel, so `slot` is `None` on every part.
    // The same holds on all FOUR chapters.
    let composited: BTreeMap<usize, AtlasId> = BTreeMap::new();
    let mut textured = 0usize;
    // Reported for the same reason `textured` is: a blend state that never
    // resolves draws a whole backdrop opaque, so the counts are what say the
    // mapping ran at all.
    let mut blended = 0usize;
    let mut tested = 0usize;
    // **Not `0..len()`.** `submit_order` reads the two `DrawStep` fields the
    // loader deliberately ignores: it drops the models this policy's conditions
    // refuse, and puts the overlay list after the primary one. Submitting every
    // part drew Chapter 4's `300852` and `300851` on top of each other -- the
    // client draws one or the other -- and drew Chapters 3 and 4's overlay models inline
    // where the post-process chain could see them.
    //
    // The policy is `eden-client`'s default because this crate cannot name the
    // types behind it (no `eden-assets` edge) and has nothing to say about
    // render capabilities that `eden-client` does not.
    let submitted = geometry.submit_order(eden_client::ScenePolicy::default());
    // Each loaded part's scene id, for the posed models.
    let mut loaded: Vec<Option<eden_render::PartId>> = vec![None; geometry.len()];
    // Each part's model ordinal (the parts are the drawn models'
    // geosets, model after model), for its sequence clock.
    let model_of: Vec<usize> = geometry
        .models()
        .iter()
        .enumerate()
        .flat_map(|(m, model)| std::iter::repeat_n(m, model.geosets))
        .collect();
    // The material's stage program, as a map prop's (`StageMapper::apply`):
    // without it a glow layer drew its layer-0 texture through the plain
    // equation. Under the chapter's mod2x latch, which Chapters 3 and 4 set.
    let mod2x = eden_client::pregame_scene(chapter_pref).mod2x();
    let mut stages = eden_mapdraw::stage_map::StageMapper::new(scene, mod2x);
    // The parts the chapter scales to the character.
    let mut scaled: Vec<CharacterScaled> = Vec::new();
    // The material's translated `DX9S` technique, which the client draws
    // instead of the `GRSN` passes: every Chapter 4 part has one, and the
    // aurora (301007 geoset 28) is one -- three scrolling layers added to the
    // frame -- that the stage path cannot draw.
    let mut dx9s = scene
        .dx9s_rig()?
        .map(|rig| eden_mapdraw::dx9s_map::scene::Dx9sMapper::new(&rig));
    for index in submitted {
        // Destructured and forwarded. The first value is a type this crate
        // may not name, and does not: it is bound by inference and passed
        // straight through.
        let Some((desc, vertices, indices, min, max, slot, texture, blend_state)) =
            geometry.part(index)
        else {
            // Unreachable: `index < len()`. Written as a skip rather
            // than an `unwrap` because a panic in the composition root
            // takes the window with it.
            continue;
        };
        let atlas = part_texture(slot, &composited, texture, &uploaded);
        textured = textured.saturating_add(usize::from(atlas.is_some()));
        let (blend, alpha_test) = mesh_blend(blend_state);
        blended = blended.saturating_add(usize::from(blend.is_some()));
        tested = tested.saturating_add(usize::from(alpha_test.is_some()));
        // A ground decal's box moves with it (`part_offset`).
        let offset = geometry.part_offset(index);
        let id = scene.load(
            Subject::Environment,
            PartGeometry {
                desc,
                vertices,
                indices,
                min: shift(min, offset),
                max: shift(max, offset),
            },
            // The pregame's environment parts are authored in world space, as
            // the character's are; the character's ground decals are
            // placed at its stand point (`SceneGeometry::part_offset`).
            Transform::from_basis_scale_translation(
                [[1.0, 0.0, 0.0], [0.0, 1.0, 0.0], [0.0, 0.0, 1.0]],
                1.0,
                offset,
            ),
            PartAppearance {
                base_colour: cycled_part_colour(index),
                atlas,
                // The material's own equation and alpha test, resolved by
                // `eden-client` from `texOps[0]` and arriving as plain scalars.
                // This crate is the only one that may name both sides, so the
                // mapping into `eden-render`'s enums lives here.
                blend,
                alpha_test,
            },
        )?;
        if let Some(slot) = loaded.get_mut(index) {
            *slot = Some(id);
        }
        if geometry.part_takes_character_scale(index) {
            scaled.push(CharacterScaled {
                id,
                min,
                max,
                at: offset,
            });
        }
        // The depth rule, band and cull the map path applies
        // (`apply_draw_state`): a blended glow loaded as OPAQUE / band 2 wrote
        // depth and drew in the opaque bucket, hiding what stands behind it.
        let state = geometry
            .part_state(index)
            .unwrap_or(eden_client::map_content::geometry::PartDrawState::OPAQUE);
        eden_mapdraw::part_draw::apply_draw_state(scene, id, state);
        // A sky or panorama takes no haze, as in the client.
        if geometry.part_unhazed(index) {
            let _live = scene.set_unhazed(id, true);
        }
        // The client animates every scene model each frame,
        // so its texture channels scroll as a scattered plant's do: the stage
        // program, and the translated passes following the technique's channels
        // (`StageMapper::apply_foliage`), on the returned clock.
        let scrolling = stages.uv.len();
        stages.apply_foliage(
            scene,
            id,
            geometry.part_stages(index, mod2x),
            geometry.part_dx9s(index),
            &uploaded,
        );
        // Its sequence-time channels run on its model's clock.
        let placed = model_of
            .get(index)
            .map(|&m| eden_client::uv_clock::Placed::Scene(m));
        stages.uv.after_part(placed, scrolling, (min, max));
        if let Some(dx9s) = dx9s.as_mut() {
            dx9s.apply_scene_part(scene, id, (geometry, index), &uploaded);
        }
    }
    // The join's own report: a wrong texture draws a whole backdrop, so the
    // count of parts that resolved to one is what says the mapping ran at
    // all. It counts the JOIN and not the SAMPLE: `MeshPass::record` also
    // requires the geoset to carry a real texcoord, so this number is an
    // upper bound on what the picture shows. `texture_bytes` because
    // `Scene::upload_atlas` never frees one: a chapter switch's textures
    // accumulate for the life of the window.
    tracing::info!(
        chapter_pref,
        parts = geometry.len(),
        textures = uploaded.len(),
        texture_bytes = texture_bytes(geometry),
        textured,
        blended,
        tested,
        "pregame: drawing the chapter's environment"
    );
    if let Some(dx9s) = dx9s.as_ref() {
        eden_base::report(&format_args!(
            "pregame: {}",
            dx9s.line_of("scene parts", scene.dx9s_enabled())
        ));
    }
    // A posed model's parts, all of them or none (a model is
    // submitted whole).
    let animation = geometry.animation();
    let mut posed: Vec<Vec<eden_render::PartId>> = (0..animation.instance_count())
        .map(|instance| {
            animation
                .instance_parts(instance)
                .and_then(|(range, _)| {
                    range
                        .map(|part| loaded.get(part).copied().flatten())
                        .collect::<Option<Vec<_>>>()
                })
                .unwrap_or_default()
        })
        .collect();
    // A model's second and later instances (the ten birds) draw
    // copies of its first's parts, each with its own palette, as a map
    // prop's instances do (`PropClock::bind`).
    for (instance, ids) in posed.iter_mut().enumerate() {
        if animation
            .instance_parts(instance)
            .is_none_or(|(_, first)| first)
        {
            continue;
        }
        let copies: Option<Vec<_>> = ids
            .iter()
            .enumerate()
            .map(|(k, &id)| {
                let (_, (min, max)) = animation.part_pose(instance, k)?;
                scene.load_instance(id, Transform::IDENTITY, min, max)
            })
            .collect();
        *ids = copies.unwrap_or_default();
    }
    let mut uv = stages.uv.finish();
    // A model the environment animates at a scaled `dt` (Chapter 1's
    // sky, 0.05) runs its sequence-time channels at that rate; the global
    // clock's channels do not change (`eden_client::pregame_time_scale`).
    for (m, model) in geometry.models().iter().enumerate() {
        let rate = eden_client::pregame_time_scale(chapter_pref, model.file_id);
        if rate != 1.0 {
            let _clocked = uv.set_rate(eden_client::uv_clock::Placed::Scene(m), rate);
        }
    }
    Ok((uv, posed, scaled))
}

/// One scene part a chapter scales to the standing
/// character (`eden_client::SceneGeometry::part_takes_character_scale`):
/// its model-space box and where its model is placed.
#[derive(Clone, Copy, Debug)]
pub struct CharacterScaled {
    id: eden_render::PartId,
    min: [f32; 3],
    max: [f32; 3],
    at: [f32; 3],
}

impl CharacterScaled {
    /// The part drawn at its place, scaled by `scale` about its model origin.
    /// Returns whether the part was live.
    pub fn scale_to(&self, scene: &mut Scene, scale: f32) -> bool {
        let placed = |p: [f32; 3]| {
            [
                self.at[0] + scale * p[0],
                self.at[1] + scale * p[1],
                self.at[2] + scale * p[2],
            ]
        };
        let (a, b) = (placed(self.min), placed(self.max));
        let lo = [a[0].min(b[0]), a[1].min(b[1]), a[2].min(b[2])];
        let hi = [a[0].max(b[0]), a[1].max(b[1]), a[2].max(b[2])];
        scene.set_transform(
            self.id,
            Transform::from_basis_scale_translation(
                [[1.0, 0.0, 0.0], [0.0, 1.0, 0.0], [0.0, 0.0, 1.0]],
                scale,
                self.at,
            ),
            lo,
            hi,
        )
    }
}

/// How many bytes of texture one chapter's environment uploads.
///
/// The sum over the distinct textures `eden-client` decoded, in the `R8G8B8A8`
/// the GPU receives: what a chapter holds while it is drawn. Clearing its
/// subject (`Scene::clear_subject`) releases those atlases again.
fn texture_bytes(geometry: &SceneGeometry) -> usize {
    geometry.textures().iter().map(SceneTexture::rgba_len).sum()
}

/// Uploads a chapter's own base textures and returns the file-id-to-handle map
/// its parts are drawn through.
///
/// **[`upload_atlases`]'s twin, and the same argument holds word for word**:
/// `eden-client` decides which texture each geoset's material samples and
/// decodes the texels for each one; `eden-render` hands back an opaque
/// [`AtlasId`]; and this map is the only place the two meet.
///
/// **The key is the texture's identity rather than its position**, which is
/// what makes a hole harmless: an id that did not decode simply has no entry,
/// so the part naming it draws untextured — the same outcome as a slot with no
/// atlas.
///
/// # Errors
///
/// As `eden_render::Scene::upload_atlas`: an upload failure is a GPU condition,
/// not an asset one, and the caller treats it the way it treats a failed mesh
/// upload.
fn upload_scene_textures(
    scene: &mut Scene,
    textures: &[SceneTexture],
) -> Result<BTreeMap<u32, AtlasId>, RenderError> {
    let mut out = BTreeMap::new();
    for texture in textures {
        let id = eden_mapdraw::scene_texture::upload(scene, texture)?;
        out.insert(texture.file_id(), id);
    }
    Ok(out)
}

/// Maps `eden-client`'s plain blend scalars into `eden-render`'s enums.
///
/// **This crate is the only one that may name both sides**, which is why the
/// mapping is here and not at either end: `eden-assets` must not know there is
/// a GPU, and `eden-render` may not name a parser type. The values cross as
/// `D3DBLEND` integers -- the form the client's own table stores -- so neither
/// side has to agree on an enum.
///
/// A factor integer with no mapping yields **no blend at all**: a catch-all
/// that turns an unknown value into a framebuffer operation fails silently and
/// totally.
fn mesh_blend(
    state: eden_client::scene::geometry::BlendState,
) -> (Option<Blend>, Option<AlphaTest>) {
    let (equation, test) = state;
    let blend = equation.and_then(|(src, dst)| Blend::from_d3d(src, dst));
    let alpha_test = test.map(|(greater_equal, reference)| AlphaTest {
        greater_equal,
        reference,
    });
    (blend, alpha_test)
}

/// **The client's own texture precedence for one part**: a bound composited
/// atlas first, the model's own base texture otherwise.
///
/// The client takes the composite texture at a slot below 6 when one is
/// there, and the model's base texture at the index otherwise, so the
/// *"bound"* test is a lookup and not a slot comparison: a material may name a
/// slot no atlas fills, and the client falls through to the base texture when
/// it does. Writing it as two lookups is what keeps that true here — a
/// `slot.is_some()` short-circuit would leave such a part untextured, which is
/// a missing texture rather than a wrong one, but it would be a divergence
/// nobody could see.
///
/// Generic over the handle so the rule is testable without a GPU: [`AtlasId`]
/// is opaque and a caller cannot construct one.
fn part_texture<T: Copy>(
    slot: Option<usize>,
    composited: &BTreeMap<usize, T>,
    texture: Option<u32>,
    base: &BTreeMap<u32, T>,
) -> Option<T> {
    slot.and_then(|slot| composited.get(&slot).copied())
        .or_else(|| texture.and_then(|file_id| base.get(&file_id).copied()))
}

/// The light rig the 3D pass is built with: **the chapter's own ambient and
/// its models' own omni lights.**
///
/// # This is the join, and it is the atlas defect's twin
///
/// `eden-client` decodes a chapter's ambient and every omni light its drawn
/// models declare; `eden-render` has the rig that carries both and a shader
/// that reads them. Neither side could perform the join, so it is here — and
/// until it was, `Scene` defaulted to `rig_uniform()` and every window drew
/// under the *pregame character doll's* two directionals over the renderer's
/// diagnostic grey, with **zero** omni lights, while the scene-lit path sat
/// built and tested one call away.
///
/// # What crosses, and what does not
///
/// Four scalars per light and three for the ambient. A light is not in the
/// declared seam set, so `eden-client` hands over
/// numbers named by nothing and [`OmniLight`] — `eden-render`'s own record —
/// is built *here*, from them.
///
/// # The two things this deliberately does NOT do
///
/// 1. **The chapter's global light is passed** on every chapter
///    (`eden_client::pregame_backdrop_light`, one directional, the fill slot
///    dark): the client lights the backdrop with it and the character not
///    at all (see below). **Every model light in the retail archive is omni**:
///    the chapter's global light is the scene's one directional. The base then
///    reaches nothing, as [`rig_uniform_from_scene_with_omni_at_base`]'s
///    `directional.is_empty()` rule says. The translated passes read the same
///    slots (`dx9s.vert`, `Dx9sMapper::new`'s `grLightDirDiffuse0` and
///    directional count).
/// 2. **No transform is applied to a position.** A light record stores model
///    space and the client rotates and translates by the model's matrix; the client
///    creates every chapter scene model at the origin, so the scene draws at
///    identity and model space *is* world space.
///
/// A chapter with no ambient of its own falls back to [`DIAGNOSTIC_AMBIENT`],
/// and so does a run with no scene at all.
///
/// # The chapter's own rig base
///
/// `SceneDesc::character_rig_base` is `1.0` for Chapters 1 and 2 and **`0.5`
/// for Chapters 3 and 4** — the client halves its two lights
/// on those two chapters. **The base does not reach the ambient**, and that is
/// not an omission — see [`rig_uniform_from_scene_with_omni_at_base`], which
/// explains why.
///
/// # The character's own zone (Chapters 3 and 4)
///
/// The rig also carries the chapter's **character zone**
/// (`eden_client::pregame_character_zone`), which lights the parts
/// [`light_by_character_zone`] marks instead of everything above: the client
/// lights the character there with its own exclusive zone, and none of the
/// scene's lights. Chapters 1 and 2 put the character doll's zone there
/// (`KEY`, `FILL`, `DOLL_AMBIENT` at the chapter's base), exclusive too.
///
/// [`KEY`]: eden_render::light::KEY
/// [`FILL`]: eden_render::light::FILL
pub fn scene_rig(
    chapter_pref: u32,
    ambient: Option<[f32; 3]>,
    omni: &[SceneOmniLight],
) -> LightRig {
    let lights: Vec<OmniLight> = omni
        .iter()
        .map(|&(position, colour, intensity, far)| OmniLight {
            position,
            colour,
            intensity,
            far,
        })
        .collect();
    let zone = eden_client::pregame_character_zone(chapter_pref);
    // The backdrop's directional: the chapter's global light, on every
    // chapter. The character reads the zone block (its own zone on Chapters 3
    // and 4, the doll's on 1 and 2), so the doll's `KEY`/`FILL` light
    // nothing else in the client.
    let backdrop: Vec<DirectionalLight> = eden_client::pregame_backdrop_light(chapter_pref)
        .map(|(colour, direction)| DirectionalLight {
            colour,
            intensity: 1.0,
            direction,
        })
        .into_iter()
        .collect();
    let mut rig = rig_uniform_from_scene_with_omni_at_base(
        &backdrop,
        &lights,
        ambient.unwrap_or(DIAGNOSTIC_AMBIENT),
        eden_client::pregame_scene(chapter_pref).character_rig_base,
    );
    // The backdrop is lit as the client lights a model:
    // `max(N.L, 0)` and the WHOLE sum saturated (ambient + key + omnis in
    // `[0, 1]`), which `mesh.frag`'s map-light mode is (`map_light.glsl`, the
    // world props' path). The other mode kept `abs(N.L)` and added the ambient
    // and key outside the omnis' clamp, so a surface by Chapter 1's fires lit
    // past 1 and the texture's colour ran past the client's.
    //
    // Chapters 1 and 2 only. A mod2x chapter's (3, 4) materials also take the
    // wrap-and-square on every directional, which
    // this mode gives the character fill alone; without it their back faces
    // went black (Chapter 3's ship), so they keep the other mode until the wrap
    // reaches backdrop parts.
    if !eden_client::pregame_scene(chapter_pref).mod2x() {
        rig.omni_count[1] = 1.0;
    }
    if let Some((zone, zone_ambient, mod2x)) = zone {
        let zone: Vec<DirectionalLight> = zone
            .into_iter()
            .map(|(colour, direction)| DirectionalLight {
                colour,
                intensity: 1.0,
                direction,
            })
            .collect();
        // mod2x: the wrap-and-square on the directionals (GWToolbox
        // shader-key bit 11).
        rig.set_character_zone(&zone, zone_ambient, mod2x);
    } else {
        // Chapters 1 and 2: the character takes the doll zone,
        // exclusively: `KEY` and `FILL` at `base` times their scales, the
        // ambient `DOLL_AMBIENT` times `base`. No scene light, ambient or omni
        // reaches the character.
        let scene = eden_client::pregame_scene(chapter_pref);
        let base = scene.character_rig_base;
        let doll = [KEY, FILL].map(|light| DirectionalLight {
            intensity: light.intensity * base,
            ..light
        });
        rig.set_character_zone(&doll, DOLL_AMBIENT.map(|c| c * base), scene.mod2x());
    }
    rig
}

/// Lights the character parts `ids` by the rig's character zone
/// ([`scene_rig`]): Chapters 3 and 4 their own, Chapters 1 and 2 the doll's,
/// the light doubled on a mod2x chapter (3 and 4).
///
/// Assumed: the doubling. The mod2x latch turns a `0x22` layer's `MODULATE`
/// into `MODULATE2X` (`eden_assets::material::stages::promote_mod2x`), and the
/// doll zone halves its own lights under it to cancel that doubling; the
/// Chapter 3 and 4 zones are not halved. As the world's agents
/// (`Scene::set_character_light`, the skinned mod2x), every part is doubled,
/// not only a `0x22` layer's -- but for a part whose stage program already took
/// the mod2x rewrite (TFACTOR halved, the world's `staged_x2`), now that the
/// parts draw their programs.
pub fn light_by_character_zone(
    scene: &mut Scene,
    (geometry, ids): (Option<&CharacterGeometry>, &[Option<eden_render::PartId>]),
    chapter_pref: u32,
) {
    // Every chapter: Chapters 3 and 4 their own zone, 1 and 2 the doll's.
    let mod2x = eden_client::pregame_scene(chapter_pref).mod2x();
    for (i, id) in ids.iter().enumerate() {
        let Some(id) = id else {
            continue;
        };
        let staged_x2 = geometry
            .and_then(|g| g.part_stages(i, mod2x))
            .and_then(Result::ok)
            .is_some_and(|stages| stages.tfactor_halved);
        let _live = scene.set_character_zone(*id, true, mod2x && !staged_x2);
    }
}

/// The vertical field of view one chapter is framed with, in radians.
///
/// The chapter's own where the client implements a camera for it, and
/// [`FOV_Y_RADIANS`] where it does not — which is Chapters 2 to 4.
///
/// **The descriptor is read by field access and named nowhere**:
/// `eden_client::pregame_scene` returns an `eden-assets` type this crate may
/// not name.
pub fn chapter_fov_y_radians(chapter_pref: u32) -> f32 {
    eden_client::pregame_scene(chapter_pref)
        .camera
        .map_or(FOV_Y_RADIANS, |camera| camera.fov_y_radians)
}

/// The colour one chapter's frame is cleared to, straight RGBA.
///
/// # The rule is PER-CHAPTER, and it is not *"clear to the haze"*
///
/// All four values:
///
/// | chapter | clear colour, bytes B, G, R, A | same as |
/// |---|---|---|
/// | 1 | `[0, 0, 0, 0]` | a zero colour |
/// | 2 | `[42, 42, 36, 255]` | Chapter 2's `Haze::colour` |
/// | 3 | `[43, 22, 14, 255]` | Chapter 3's `Haze::colour` |
/// | 4 | `[35, 21, 17, 255]` | `0xff111523`, Chapter 4's `Haze::colour` |
///
/// **Chapter 1 is not a fourth instance of the rule and generalising to it
/// would be silent.** Its haze is `[42, 42, 36, 255]` — the *same* colour as
/// Chapter 2's — so a chapter-blind *"clear to the haze"* would paint Chapter 1
/// a plausible warm grey where the client paints black.
///
/// # The `[u8; 4]` → `[f32; 4]` conversion
///
/// **The bytes are B, G, R, A** (a D3DCOLOR word; `Haze::colour`), so
/// Chapter 4 clears to RGB `(17, 21, 35)`, navy, and Chapter 3 to `(14, 22,
/// 43)`. The conversion is
/// the chapter's fog colour ([`eden_client::pregame_fog`]), `channel / 255`,
/// one decode for both; the **alpha is discarded and replaced with `1.0`**
/// for the reason [`CH1_CLEAR`] gives: this clear reaches the swapchain image
/// rather than a composited offscreen target.
pub fn chapter_clear_colour(chapter_pref: u32) -> [f32; 4] {
    if chapter_pref == CH1_PREF {
        return CH1_CLEAR;
    }
    let [red, green, blue] = eden_client::pregame_fog(chapter_pref).1;
    [red, green, blue, 1.0]
}

#[cfg(test)]
mod tests;
