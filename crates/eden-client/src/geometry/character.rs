//! The character load: appearance to posed, textured parts.

use eden_assets::composite::{COMPOSITE_DATA_FILE_ID, CompositeData, WornPiece, resolve_dyed};
use eden_assets::map::MapChunks;
use eden_assets::material::GEOMETRY_CHUNK_ID;
use eden_assets::model::collision::{DEFAULT_CYLINDER, bounding_cylinders};
use eden_assets::model::{
    GroupTable, Pose, SKELETON_CHUNK_ID, Skeleton, action_coords, group_palette_rows,
    uncompacted_lookup,
};
use eden_store::AssetSource;

use super::atlas::build_atlases_coloured;
use super::model::{LOGGED_CHUNK_IDS, decode_model_parts, raw_chunk_id};
use super::runtime_form::{FormError, RuntimeForm, fetch, fetch_runtime_form};
use super::{CharacterGeometry, GeometryError, PlacedPoint};

/// Decodes one character's geometry out of `source`.
///
/// `appearance_word` is the `u32` of a character summary; `worn` is that summary's piece
/// list — **composite item ids**, not file ids, each with the dye its `pieces[]` slot
/// carried; `ctor_flags` selects the skeleton through its bit 0.
/// [`appearance_of`](super::appearance_of) builds the list from a card.
///
/// The source seam is the whole reason this is separate from
/// [`PregameLoader`](crate::PregameLoader): a test drives it with an in-process
/// [`AssetSource`] serving known-good bytes, with no container, no runtime and
/// no network.
///
/// **`worn` is taken by value**, which is the shape [`appearance_of`](super::appearance_of) produces:
/// the card's two parallel arrays have to be joined into `[WornPiece]`
/// somewhere, so the caller allocates the list and this owns it for the load.
///
/// # Errors
///
/// [`GeometryError::CompositeFetch`], [`GeometryError::CompositeParse`] or
/// [`GeometryError::Resolve`]. A part that will not decode is skipped rather
/// than raised — see the module docs.
#[allow(
    clippy::needless_pass_by_value,
    reason = "the caller must build this list to call at all; owning it keeps appearance_of's return usable without a borrow that outlives the join"
)]
pub fn load_character(
    source: &dyn AssetSource,
    appearance_word: u32,
    worn: Vec<WornPiece>,
    ctor_flags: u32,
) -> Result<CharacterGeometry, GeometryError> {
    load_summary_character(source, appearance_word, worn, ctor_flags, true)
}

/// The composite types a character summary draws only with its helm bit
/// (`(type & ~2) == 0x11`).
const HELM_TYPES: [u32; 2] = [0x11, 0x13];

/// The pieces a character-select summary draws: one that fails validation is
/// skipped (one bad slot must not blank the whole card), and a helm type unless
/// `helm_shown`.
pub(crate) fn shown_pieces(
    data: &CompositeData,
    worn: Vec<WornPiece>,
    helm_shown: bool,
) -> Vec<WornPiece> {
    worn.into_iter()
        .filter(|piece| {
            let id = u32::from(piece.item_id);
            (helm_shown || !HELM_TYPES.contains(&data.item_type(id))) && data.validates(id)
        })
        .collect()
}

/// [`load_character`] for a character-select summary: a piece of composite type
/// 17 or 19 is also skipped unless the summary's `helm_shown` is set.
///
/// # Errors
///
/// As [`load_character`].
#[allow(
    clippy::needless_pass_by_value,
    reason = "as load_character: the caller builds the list to call at all"
)]
pub fn load_summary_character(
    source: &dyn AssetSource,
    appearance_word: u32,
    worn: Vec<WornPiece>,
    ctor_flags: u32,
    helm_shown: bool,
) -> Result<CharacterGeometry, GeometryError> {
    let bytes = fetch(source, COMPOSITE_DATA_FILE_ID)
        .map_err(|error| GeometryError::CompositeFetch { error })?;
    let data =
        CompositeData::parse(&bytes).map_err(|error| GeometryError::CompositeParse { error })?;
    let worn = shown_pieces(&data, worn, helm_shown);
    let model = resolve_dyed(&data, appearance_word, &worn, ctor_flags)
        .map_err(|error| GeometryError::Resolve { error })?;

    // The skeleton first, then the base body and the worn items, as the client
    // does. The skeleton file need not itself carry geometry: a skeleton-only
    // file is passed over ([`skeleton_only`]).
    let mut geometry = CharacterGeometry::default();

    // **The pose, before any geometry, because every part is posed against
    // it.** A character composite has ONE skeleton: none of the part
    // files carries a `0x0FA1` chunk of its own. `None` here is not a failure:
    // every part then draws at its model transform.
    //
    // Fetched and expanded ONCE, and the skeleton's own part decodes from the
    // same bytes: the expansion is costly and is not paid twice per card.
    let skeleton_file = model.skeleton.geometry;
    let skeleton_form = fetch_runtime_form(source, skeleton_file);
    let rest = match &skeleton_form {
        Ok(form) => rest_pose(skeleton_file, form).map(|rest| {
            geometry.points = rest.points;
            geometry.point_directions = rest.directions;
            geometry.cylinders = Some(rest.cylinders);
            rest.pose
        }),
        Err(error) => {
            tracing::warn!(
                file_id = skeleton_file,
                %error,
                "no pose: the skeleton file will not fetch or expand"
            );
            None
        }
    };

    let mut groups = Vec::new();
    for part in std::iter::once(&model.skeleton).chain(&model.parts) {
        if part.geometry == 0 {
            // A worn item whose record names no geometry for this sex. The
            // resolver carries the zero through deliberately; it is not a file
            // id and must not be fetched.
            continue;
        }
        let form = (part.geometry == skeleton_file).then_some(&skeleton_form);
        if form.is_some_and(skeleton_only) {
            continue;
        }
        load_part(
            source,
            part.geometry,
            form,
            rest.as_ref(),
            &mut geometry,
            Some(&mut groups),
        );
    }
    // The client's seam weld, in part order.
    geometry.seam_weld = log_weld(super::seams::weld_seams(&mut geometry.parts));
    // And its seam-group pass, as the agent model's
    // (`AgentModel::load_resolved`): the idle poses these vertices with the
    // agent model's palettes, and a seam copy left in its own group parted
    // from its twin under the pose (the hole under a card's jaw).
    let regroup = super::seams::regroup_seams(&mut geometry.parts, &mut groups);
    tracing::debug!(?regroup, "character geometry: seam groups");
    if let Some(pose) = rest.as_ref().filter(|_| regroup.added > 0) {
        for (part, table) in geometry.parts.iter_mut().zip(&groups) {
            if part.palette.is_some() {
                part.palette = group_palette_rows(table, uncompacted_lookup(pose)).ok();
            }
        }
    }

    // The union box is printed rather than asserted: the game's bind pose is not
    // known, and a T-pose makes arm span about equal to height. The atlases come
    // after the geometry: a part that would not decode still contributes its
    // texels to a slot another part samples, so neither loop gates the other.
    // The character's own skin and hair colours (the base components), when the
    // client's tables were read.
    let body = super::body_colours::colours_for(appearance_word);
    geometry.atlases = build_atlases_coloured(source, &data, &model, body);

    // A composited slot wins where one is filled, but an NPC's materials name
    // none at all -- it resolves to a single model file id and every layer
    // carries `combine == 6`, the "no blit texture" sentinel -- so without this
    // every NPC draws untextured however good the rest of the path is. Shared
    // with `crate::scene::geometry`, which reached the same fallback first from
    // the backdrop side: it is one decode of one `.dat` record, keyed on the id
    // a part named.
    //
    // After the parts, because a texture id is not knowable until the material
    // that names it has decoded; independent of `build_atlases`, because a
    // character can need both -- a composited body with an NPC-authored head is
    // expressible on disk and neither loop gates the other.
    // And every texture the parts' programs name (the
    // stage program's other layers, its `DX9S` technique's), as a world
    // agent's (`agent_model::load_part_textures`): the pregame draws them.
    geometry.textures = crate::scene::geometry::load_base_textures(source, &geometry.parts, true);
    // And the cube maps their techniques sample, as a world
    // agent's (`AgentModel::load_resolved` → `load_part_cubes`).
    geometry.cubes = crate::agent_model::model::load_cubes(
        source,
        crate::agent_model::model::part_cube_ids(&geometry.parts),
    );

    let (min, max) = geometry.union_bounds().unwrap_or_default();
    tracing::info!(
        parts = geometry.len(),
        skipped = geometry.skipped(),
        atlases = geometry.atlases.len(),
        textures = geometry.textures.len(),
        seams_moved = geometry.seam_weld.moved,
        min = ?min,
        max = ?max,
        "character geometry decoded"
    );
    Ok(geometry)
}

/// Decodes an NPC model for a UI doll (a hero's posse cell or the hero
/// window's doll frame), posed at rest on its skeleton.
///
/// `parts` empty: a single-file NPC (`86`'s model file carries the skeleton
/// and the geosets), whose groups index the **compacted** palette, as
/// `AgentModel`'s `Lookup::Compacted` poses it in the world. Otherwise a
/// composite NPC (a hero: `86`'s file is the skeleton, `87`'s list the
/// meshes), posed **uncompacted** like a player (`compose_palette`).
///
/// Total, by this module's failure policy: a part that will not decode is
/// skipped and counted; every part skipped is an empty geometry.
pub fn load_npc_character(
    source: &dyn AssetSource,
    skeleton_file: u32,
    parts: &[u32],
) -> CharacterGeometry {
    let mut geometry = CharacterGeometry::default();
    let skeleton_form = fetch_runtime_form(source, skeleton_file);
    let rest = match &skeleton_form {
        Ok(form) => rest_pose(skeleton_file, form).map(|rest| {
            geometry.points = rest.points;
            geometry.point_directions = rest.directions;
            geometry.cylinders = Some(rest.cylinders);
            rest.pose
        }),
        Err(error) => {
            tracing::warn!(file_id = skeleton_file, %error, "no pose: the NPC model will not fetch or expand");
            None
        }
    };
    if parts.is_empty() {
        let mut rig = crate::props::animation::ModelRig::default();
        let decoded = match &skeleton_form {
            Ok(form) => decode_model_parts(
                source,
                skeleton_file,
                form,
                None,
                &mut geometry.parts,
                Some(&mut rig),
            ),
            Err(error) => Err(error.reason()),
        };
        if let Err(reason) = decoded {
            tracing::warn!(file_id = skeleton_file, reason, "NPC model skipped");
            geometry.skipped = geometry.skipped.saturating_add(1);
        }
        if let Some(pose) = rest.as_ref()
            && rig.groups.len() == geometry.parts.len()
        {
            for (part, groups) in geometry.parts.iter_mut().zip(&rig.groups) {
                part.palette = group_palette_rows(groups, |id| pose.matrix(id)).ok();
            }
        }
    } else {
        for &file in parts {
            let form = (file == skeleton_file).then_some(&skeleton_form);
            if form.is_some_and(skeleton_only) {
                continue;
            }
            load_part(source, file, form, rest.as_ref(), &mut geometry, None);
        }
        // The parts are combined, so their seams weld.
        geometry.seam_weld = log_weld(super::seams::weld_seams(&mut geometry.parts));
    }
    geometry.textures = crate::scene::geometry::load_base_textures(source, &geometry.parts, false);
    tracing::info!(
        skeleton_file,
        parts = geometry.len(),
        skipped = geometry.skipped(),
        textures = geometry.textures.len(),
        "NPC doll geometry decoded"
    );
    geometry
}

/// One geoset's transform palette, or `None` with a logged reason.
///
/// **Per geoset, because a `GroupTable` is.** Two geosets of one model
/// routinely bind different bones — that is what puts skin on a face and
/// armour on a chest inside one part — so a palette shared across them would
/// draw the face at the chest's joints: placed, shaded, and wrongly posed,
/// which is the defect class a picture cannot show.
///
/// **Extracted from [`load_model_parts`](super::model::load_model_parts) to keep that function under the
/// `too_many_lines` cap**, which it crossed at 106/100 when the composition
/// landed inline. The cap is a gate this crate keeps for everything else, and
/// an `#[allow]` here would have weakened it for the whole function rather
/// than for the six lines that caused it.
///
/// A failure degrades to `None` and a `WARN`: the part draws at its model
/// transform rather than losing the geometry. That is this module's failure
/// policy applied to bones instead of to texels.
///
/// [`uncompacted_lookup`] and not `Pose::matrix`: a skeleton may set flag bit
/// `0x1000_0000` on all its transforms (file 15018 does), which leaves the
/// compacted palette empty. The bit's meaning is not known.
pub(super) fn compose_palette(
    pose: Option<&Pose>,
    geoset: &eden_assets::model::Geoset<'_>,
    file_id: u32,
) -> Option<Vec<[[f32; 4]; 3]>> {
    let pose = pose?;
    match group_palette_rows(geoset.groups(), uncompacted_lookup(pose)) {
        Ok(palette) => Some(palette),
        Err(error) => {
            tracing::warn!(
                file_id,
                geoset = geoset.index(),
                %error,
                "geoset drawn unskinned: its transform ids do not resolve against \
                 this model's pose"
            );
            None
        }
    }
}

/// The rest pose of the skeleton in `file_id`'s runtime form, or `None` with a
/// logged reason.
///
/// **Every `None` is a degradation, never a failure**, per this module's
/// policy: the parts then draw at their model transforms. The four reasons are
/// kept distinct in the log because they say different things about different
/// subsystems:
///
/// | reason | what it means |
/// |---|---|
/// | the file will not fetch or expand | a store fault, or a download form Eden refuses; logged by the caller |
/// | not an FFNA container | the wrong file was served for the id |
/// | no `0x0FA1` chunk | the file carries no skeleton in either form |
/// | the chunk will not parse | a real skeleton decode finding |
///
/// The file service serves the **download** form, whose skeleton is
/// [`SOURCE_SKELETON_CHUNK_ID`](eden_assets::model::SOURCE_SKELETON_CHUNK_ID)
/// (`0x0BB9`), not `0x0FA1`, and `Skeleton::parse`'s own docs say the two are
/// **different formats**: read directly, every character draws unskinned,
/// which in a still frame is indistinguishable from a working one because a
/// bind pose is the identity. `bloat_model` alone refuses a file with no
/// `0x0BB8`, and a character's skeleton file is exactly that;
/// [`fetch_runtime_form`] expands both.
///
/// With the pose come the skeleton's action points placed in it
/// ([`rest_points`]) and its bounding cylinders.
fn rest_pose(file_id: u32, bytes: &RuntimeForm) -> Option<Rest> {
    let Ok(chunks) = MapChunks::parse(bytes) else {
        tracing::warn!(
            file_id,
            "no pose: the skeleton file is not an FFNA container"
        );
        return None;
    };
    let Some(chunk) = chunks
        .iter()
        .find(|chunk| raw_chunk_id(chunk.id) == SKELETON_CHUNK_ID)
    else {
        tracing::debug!(
            file_id,
            chunks = ?chunks.iter().take(LOGGED_CHUNK_IDS).map(|c| raw_chunk_id(c.id)).collect::<Vec<_>>(),
            "no pose: no 0x0FA1 chunk, and no 0x0BB9 that would expand into one"
        );
        return None;
    };
    let skeleton = match Skeleton::parse(chunk.bytes) {
        Ok(skeleton) => skeleton,
        Err(error) => {
            tracing::warn!(file_id, %error, "no pose: the 0x0FA1 chunk will not parse");
            return None;
        }
    };
    match Pose::rest(&skeleton) {
        Ok(pose) => {
            tracing::debug!(
                file_id,
                transforms = skeleton.transforms().len(),
                bind_pose = skeleton.is_bind_pose(),
                "rest pose composed"
            );
            let (points, directions) = rest_points(file_id, &skeleton, &pose);
            // A table that will not read: the client's no-record default.
            let cylinders = bounding_cylinders(chunk.bytes)
                .unwrap_or([DEFAULT_CYLINDER; 3])
                .map(|c| [c.radius, c.top, c.bottom]);
            Some(Rest {
                pose,
                points,
                directions,
                cylinders,
            })
        }
        Err(error) => {
            tracing::warn!(file_id, %error, "no pose: the hierarchy will not walk");
            None
        }
    }
}

/// One line per weld that found seams.
fn log_weld(weld: super::seams::SeamWeld) -> super::seams::SeamWeld {
    if weld.vertices > 0 {
        tracing::debug!(
            keys = weld.keys,
            vertices = weld.vertices,
            moved = weld.moved,
            max_shift = weld.max_shift,
            "character seams welded"
        );
    }
    weld
}

/// What [`rest_pose`] reads of a skeleton.
struct Rest {
    pose: Pose,
    points: Vec<PlacedPoint>,
    /// `points`' directions, `(id, direction)`, same order.
    directions: Vec<PlacedPoint>,
    /// The model bound cylinder's slots, `[radius, top, bottom]`.
    cylinders: [[f32; 3]; 3],
}

/// Every action point of `skeleton` placed in `pose`, `(id, position)` in
/// table order (the model's action coordinates, `eden_assets::model::action_coords`),
/// and `(id, direction)` in the same order. Both empty, with a
/// WARN, when the transforms do not own the table's points.
fn rest_points(
    file_id: u32,
    skeleton: &Skeleton<'_>,
    pose: &Pose,
) -> (Vec<PlacedPoint>, Vec<PlacedPoint>) {
    let mut ids: Vec<u32> = skeleton.action_points().iter().map(|p| p.id).collect();
    ids.sort_unstable();
    ids.dedup();
    let mut placed = Vec::new();
    for id in ids {
        match action_coords(skeleton, pose, id) {
            Ok(found) => placed.extend(
                found
                    .into_iter()
                    .map(|c| (c.index, id, c.position, c.direction)),
            ),
            Err(error) => {
                tracing::warn!(file_id, %error, "no action points: the skeleton will not place");
                return (Vec::new(), Vec::new());
            }
        }
    }
    placed.sort_unstable_by_key(|&(index, _, _, _)| index);
    placed
        .into_iter()
        .map(|(_, id, at, dir)| ((id, at), (id, dir)))
        .unzip()
}

/// Whether the composite's skeleton file is a skeleton and nothing else: an
/// FFNA container with no `0x0FA0` geometry chunk. The player skeletons
/// (15018, 16257, 16267) hold `0x0FA6`, `0x0FA1` (the skeleton and its
/// sequences) and `0x0FA8` (the additional animation files) only, so this is
/// the expected case: neither drawn nor counted as a skipped part, nor warned
/// about.
fn skeleton_only(form: &Result<RuntimeForm, FormError>) -> bool {
    let Ok(form) = form else {
        return false;
    };
    MapChunks::parse(form).is_ok_and(|chunks| {
        !chunks
            .iter()
            .any(|chunk| raw_chunk_id(chunk.id) == GEOMETRY_CHUNK_ID)
    })
}

/// Fetches one character part's model file and appends every geoset that
/// decodes, counting a part that yielded nothing as skipped.
///
/// The decode itself is [`load_model_parts`](super::model::load_model_parts), which the scene loader shares.
/// This wrapper is only the character's *bookkeeping*: one refused part is one
/// increment of [`CharacterGeometry::skipped`], whatever the reason was.
///
/// `fetched` is the part's runtime form when the caller already has it (the
/// skeleton's own file), so it is not fetched and expanded a second time.
fn load_part(
    source: &dyn AssetSource,
    file_id: u32,
    fetched: Option<&Result<RuntimeForm, FormError>>,
    pose: Option<&Pose>,
    out: &mut CharacterGeometry,
    groups: Option<&mut Vec<GroupTable>>,
) {
    // With the file's cloth pieces after its geosets, as
    // the world's agent model decodes the same files (`AgentModel::
    // load_resolved`): the client's character is one model and draws them.
    let mut rig = crate::props::animation::ModelRig {
        cloth: true,
        ..crate::props::animation::ModelRig::default()
    };
    let decoded = match fetched {
        Some(Ok(form)) => {
            decode_model_parts(source, file_id, form, pose, &mut out.parts, Some(&mut rig))
        }
        Some(Err(error)) => Err(error.reason()),
        None => fetch_runtime_form(source, file_id)
            .map_err(|error| error.reason())
            .and_then(|form| {
                decode_model_parts(source, file_id, &form, pose, &mut out.parts, Some(&mut rig))
            }),
    };
    // The code that RETURNS an error does not log it; the code that
    // finally handles it does. This is that place -- `load_model_parts`
    // hands back a short reason precisely so the handler can report it.
    if let Err(reason) = decoded {
        tracing::warn!(file_id, reason, "model part skipped");
        out.skipped = out.skipped.saturating_add(1);
    }
    // Each appended part's group table, for the seam-group pass.
    if let Some(groups) = groups {
        groups.append(&mut rig.groups);
    }
}
