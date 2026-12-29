use super::{
    GEOMETRY_CHUNK_ID, SceneGeometry, SceneTexture, load_scene, not_drawn, omni_lights_in,
    raw_chunk_id, role_name,
};

/// The models scaled to the character are Chapter 2's 386747 and Chapters 3 and
/// 4's 164377 -- the drawn shadow decals -- and nothing else (164374, the other
/// `Prop`, has no geoset and no scale). Fails on a table keyed on the role, or
/// a chapter mixed up.
#[test]
fn the_shadow_decals_take_the_characters_scale() {
    use super::takes_character_scale;
    use crate::scene::CHAPTER_PREFS;
    let [ch1, ch2, ch3, ch4] = CHAPTER_PREFS;
    assert!(takes_character_scale(ch2, 386_747));
    assert!(takes_character_scale(ch3, 164_377));
    assert!(takes_character_scale(ch4, 164_377));
    assert!(!takes_character_scale(ch2, 164_374));
    assert!(!takes_character_scale(ch3, 164_374));
    assert!(!takes_character_scale(ch2, 164_377));
    assert!(!takes_character_scale(ch1, 386_733));
}
use crate::geometry::tests::{
    FakeSource, atex_dxt1, model_file, model_file_with_base_textures, model_file_with_layers,
};
use eden_assets::map::{MAGIC, MapChunks};
use eden_assets::material::{GEOMETRY_VERSION, LIGHT_RECORD_LEN, MIN_CHUNK_LEN};
use eden_assets::pregame::{Chapter, ModelRole};
use eden_core::AssetId;
use eden_store::{Asset, AssetSource, BoxFuture, Completion, FetchRequest, Presence, StoreError};
use std::sync::mpsc::SyncSender;

/// Chapter 1 attempts the backdrop, the slow sky and the
/// birds, and refuses the camera track and the bird rig **by role**,
/// before any fetch.
///
/// The ten birds (`scene::birds`) are a row of their own, after every other
/// model, placed by the rig's points, and the rig itself stays refused (it is
/// never drawn). A camera track drawn as scenery is still caught here.
///
/// Fails on a `not_drawn` that admits the rig or the camera track, or a loader
/// that walks `SceneDesc::models` instead of the draw list — the creation list
/// carries `386737` and `386738`, the draw list does not.
#[test]
fn chapter_one_draws_the_backdrop_and_the_sky_and_refuses_the_placed_models() {
    let scene = load_scene(&FakeSource::default(), Chapter::Prophecies.pref_value());

    let ids: Vec<u32> = scene.models().iter().map(|m| m.file_id).collect();
    assert_eq!(
        ids,
        vec![386_733, 386_736, 386_743, 386_736],
        "the draw list's order and its distinct ids, unsorted, then the birds"
    );

    let by_id = |id: u32| {
        *scene
            .models()
            .iter()
            .find(|m| m.file_id == id)
            .expect("the id was attempted")
    };
    // The two backdrop-class models reached the fetch and were refused
    // there, by the empty source -- which is what proves they were not
    // refused by role.
    assert_eq!(by_id(386_733).skipped, Some("unreadable"));
    assert_eq!(by_id(386_733).role, "backdrop");
    assert_eq!(by_id(386_743).skipped, Some("unreadable"));
    // The rig was refused before the fetch, by role.
    assert_eq!(by_id(386_736).role, "bird rig");
    assert!(
        by_id(386_736)
            .skipped
            .is_some_and(|reason| reason.contains("rig")),
        "the bird rig must be refused by role, not by the fetch"
    );

    // The birds reached the fetch.
    let birds = scene.models().last().expect("the bird row");
    assert_eq!(
        (birds.role, birds.skipped),
        ("bird instance", Some("unreadable"))
    );

    assert!(scene.is_empty(), "an empty source decodes nothing");
    assert_eq!(scene.drawn_models(), 0);
    assert_eq!(scene.skipped_models(), 4);
}

/// Every chapter is walked without a panic, attempts the backdrop it names, and
/// names an ambient of its own, not the renderer's grey.
///
/// Fails on a chapter whose backdrop is refused by role, an ordering fallback
/// that yields nothing when `DrawOrder::Unlisted` (no shipped chapter takes that
/// branch, so the ordered path is covered for every chapter and the fallback for
/// none), or a chapter whose global-zone light carries no ambient, at which
/// point the caller's `None` fallback becomes reachable.
#[test]
fn every_chapter_attempts_its_backdrop_and_names_an_ambient() {
    for chapter in Chapter::ALL {
        let scene = load_scene(&FakeSource::default(), chapter.pref_value());
        assert!(
            scene.models().iter().any(|m| m.role == "backdrop"),
            "{chapter:?} attempted no backdrop"
        );
        assert!(
            scene
                .models()
                .iter()
                .all(|m| m.geosets == 0 && m.skipped.is_some()),
            "{chapter:?} decoded something out of an empty source"
        );
        let ambient = scene
            .ambient()
            .unwrap_or_else(|| panic!("{chapter:?} names no ambient"));
        assert!(
            ambient.iter().all(|c| (0.0..=1.0).contains(c)),
            "{chapter:?}: {ambient:?} is not a colour"
        );
        assert!(
            ambient.iter().any(|c| (c - 0.25).abs() > 1e-3),
            "{chapter:?} came back as the renderer's own diagnostic grey"
        );
    }
}

/// The two role tables are total and disagree with each other nowhere: a
/// `ModelRole` variant with no arm is a compile error for `role_name` and
/// `not_drawn` both, so the value of this test is the *pairing*: a role that is
/// drawn must not be named as if it were placed.
#[test]
fn the_drawn_roles_are_exactly_the_baked_layout_ones() {
    let drawn: Vec<&'static str> = [
        ModelRole::Backdrop,
        ModelRole::BirdRig,
        ModelRole::BirdInstance,
        ModelRole::CameraTrack,
        ModelRole::StandPoints,
        ModelRole::SlowSky,
        ModelRole::Prop,
        ModelRole::CreatedAndReleased,
        ModelRole::Unspecified,
    ]
    .into_iter()
    .filter(|role| not_drawn(*role).is_none())
    .map(role_name)
    .collect();

    assert_eq!(drawn, vec!["backdrop", "slow sky", "unspecified"]);
}

/// A default `SceneGeometry` hands out no part and has no bounds.
///
/// Fails on an index that panics rather than returning `None`, which in the
/// composition root would take the window with it.
#[test]
fn an_empty_scene_geometry_yields_no_part_and_no_bounds() {
    let scene = SceneGeometry::default();
    assert!(scene.part(0).is_none());
    assert!(scene.union_bounds().is_none());
    assert_eq!(scene.len(), 0);
}

/// Two decodable models arrive **in the draw list's order**, and the
/// order is the chapter's, not the file ids' and not the creation list's.
///
/// Chapter 1's draw list is `386733, 386736, 386736, 386743`; the creation
/// list is `386733, 386736, 386736, 386737, 386738, 386743`. Serving only
/// the backdrop and the sky, the parts must come out backdrop-then-sky,
/// with the ten-instance repeat collapsed to nothing.
///
/// Fails on a sort anywhere — by file id, by role, by size — or a
/// de-duplication that drops the *second distinct* id rather than the repeated
/// one. The client issues one draw call after one clear with no sort, so a
/// reordering here is a different picture.
#[test]
fn the_decoded_parts_come_out_in_the_chapters_draw_order() {
    let source = FakeSource::default()
        .with(386_733, model_file())
        .with(386_743, model_file());

    let scene = load_scene(&source, Chapter::Prophecies.pref_value());

    assert_eq!(scene.len(), 2, "one geoset each");
    assert_eq!(scene.drawn_models(), 2);
    // The rig by role, and the birds (not served).
    assert_eq!(scene.skipped_models(), 2, "the bird rig and the birds");

    let drawn: Vec<u32> = scene
        .models()
        .iter()
        .filter(|m| m.skipped.is_none())
        .map(|m| m.file_id)
        .collect();
    assert_eq!(drawn, vec![386_733, 386_743]);

    // Every part is uploadable: a descriptor, bytes to match it, a finite
    // box. `Scene::load`'s geometry arguments, in order, plus the two
    // texture values the caller resolves against what it uploaded.
    for index in 0..scene.len() {
        let (desc, vertices, indices, min, max, _slot, _texture, _blend) =
            scene.part(index).expect("index < len yields a part");
        assert!(desc.vertex_count > 0 && desc.index_count > 0);
        assert!(!vertices.is_empty() && !indices.is_empty());
        assert!(min.iter().chain(&max).all(|v| v.is_finite()));
    }
    assert!(scene.union_bounds().is_some());

    // `Arc<dyn AssetSource>` is what the chain hands out, so the loader has
    // to take one through the same `&dyn` seam the character loader does.
    let boxed: std::sync::Arc<dyn AssetSource> = std::sync::Arc::new(FakeSource::default());
    assert!(load_scene(boxed.as_ref(), 0).is_empty());
    let _ = AssetId::from_raw(0);
}

/// The client's own pregame ambient, bytes `(112, 98, 98)` (B, G, R) `x
/// 1.0`, as RGB (`eden_assets::pregame::device_rgb`), as the tests'
/// subject. The ambient of Chapters 1 and 2.
const CLIENT_AMBIENT: [f32; 3] = [98.0 / 255.0, 98.0 / 255.0, 112.0 / 255.0];

/// One `0x1C` light record, every field distinguishable from every other.
///
/// `raw_kind` is the **file** byte: `0` is omni and `1` is directional.
fn light_record(raw_kind: u8, colour: [u8; 3], intensity: f32, far: f32) -> [u8; 0x1C] {
    let mut r = [0u8; 0x1C];
    r[0x00] = raw_kind;
    r[0x01..0x04].copy_from_slice(&colour);
    r[0x04..0x08].copy_from_slice(&intensity.to_le_bytes());
    // The FIRST attenuation float, which is not the cutoff. Distinct from
    // `far` so a decode that takes the wrong one is visible.
    r[0x08..0x0C].copy_from_slice(&7.5f32.to_le_bytes());
    r[0x0C..0x10].copy_from_slice(&far.to_le_bytes());
    r[0x10..0x14].copy_from_slice(&11.0f32.to_le_bytes());
    r[0x14..0x18].copy_from_slice(&(-22.0f32).to_le_bytes());
    r[0x18..0x1C].copy_from_slice(&33.0f32.to_le_bytes());
    r
}

/// The position [`light_record`] writes, as a named subject.
const FIXTURE_POSITION: [f32; 3] = [11.0, -22.0, 33.0];

/// [`model_file`]'s bytes with a light table spliced into the geometry
/// chunk.
///
/// **Rebuilt through the container parser rather than patched by offset**,
/// so the container's own framing — its type byte, its chunk ids, its
/// sizes — comes back out of the shared fixture instead of being restated
/// here. The geoset array is carried across untouched: it is located by
/// walking the header and the tables ahead of it, so inserting a light
/// table and bumping the count moves it consistently.
fn model_with_lights(records: &[[u8; 0x1C]]) -> Vec<u8> {
    assert_eq!(LIGHT_RECORD_LEN, 0x1C, "the stride these fixtures write");
    let base = model_file();
    let chunks = MapChunks::parse(&base).expect("the shared fixture is a container");

    let mut out = MAGIC.to_vec();
    out.push(chunks.container_type);
    for chunk in chunks.iter() {
        let id = raw_chunk_id(chunk.id);
        let payload = if id == GEOMETRY_CHUNK_ID {
            let mut geometry = chunk.bytes.to_vec();
            assert_eq!(
                geometry[0x30], 0,
                "the shared fixture must declare no lights of its own, or \
                 this splice adds a second table the header does not count"
            );
            geometry[0x30] = u8::try_from(records.len()).expect("a fixture declares few lights");
            let tail = geometry.split_off(MIN_CHUNK_LEN);
            for record in records {
                geometry.extend_from_slice(record);
            }
            geometry.extend_from_slice(&tail);
            geometry
        } else {
            chunk.bytes.to_vec()
        };
        out.extend_from_slice(&id.to_le_bytes());
        out.extend_from_slice(
            &u32::try_from(payload.len())
                .expect("a fixture chunk is small")
                .to_le_bytes(),
        );
        out.extend_from_slice(&payload);
    }
    out
}

/// A geometry chunk that declares a light and **no geoset at all**: a model
/// that cannot draw.
fn model_that_lights_but_cannot_draw(record: [u8; 0x1C]) -> Vec<u8> {
    let mut geometry = vec![0u8; MIN_CHUNK_LEN];
    geometry[0x00..0x04].copy_from_slice(&GEOMETRY_VERSION.to_le_bytes());
    geometry[0x30] = 1;
    geometry.extend_from_slice(&record);

    let mut out = MAGIC.to_vec();
    out.push(0);
    out.extend_from_slice(&GEOMETRY_CHUNK_ID.to_le_bytes());
    out.extend_from_slice(
        &u32::try_from(geometry.len())
            .expect("a fixture chunk is small")
            .to_le_bytes(),
    );
    out.extend_from_slice(&geometry);
    out
}

/// **Maps come from the container, bloated once at write**: the session's map loaders open the
/// container-then-archive chain (on demand with no archive) and read
/// their map through `map_content::memo`, which bloats nothing - readers
/// never bloat; the download write (`setup::download::ServiceForm`) does
/// (`a_service_form_map_is_stored_bloated`).
///
/// Fails when a session map loader stops naming the chain or the memo, the memo
/// bloats, or the write stops.
#[test]
fn map_loaders_open_the_chain_and_read_the_map_bloated() {
    let map_loaders = [
        (
            "map_content/geometry/loader.rs",
            include_str!("../../map_content/geometry/loader.rs"),
        ),
        (
            "map_content/textures.rs",
            include_str!("../../map_content/textures.rs"),
        ),
        (
            "map_content/foliage/draw.rs",
            include_str!("../../map_content/foliage/draw.rs"),
        ),
    ];
    // The negative control: a mistyped needle never fires.
    assert!(names_the_chain(concat!(
        "let chain = eden_store::bootstrap_container",
        "_then_legacy(None, Some(dat));"
    )));
    for (file, source) in map_loaders {
        assert!(names_the_chain(source), "{file} does not open the chain");
        assert!(
            source.contains(concat!("memo::", "MapFileMemo")),
            "{file} does not read its map through the memo"
        );
    }
    assert!(
        !include_str!("../../map_content/memo.rs").contains(concat!("runtime_form", "_with(")),
        "readers never bloat"
    );
    assert!(
        include_str!("../../setup/download.rs").contains(concat!("bloat_service", "_form(")),
        "the download write stores the bloated form"
    );
}

/// Whether `source` names the container-then-archive chain or reaches it
/// through `PregameLoader`. Needles are split so this file does not find
/// itself.
fn names_the_chain(source: &str) -> bool {
    [
        concat!("container", "_then_legacy"),
        concat!("PregameLoader", "::"),
    ]
    .iter()
    .any(|needle| source.contains(needle))
}

/// Fixture bytes as a source would serve them, unexpanded. These fixtures
/// are already the runtime form, except where a test says otherwise.
fn as_served(bytes: Vec<u8>) -> crate::geometry::RuntimeForm {
    crate::geometry::RuntimeForm::Served(std::sync::Arc::from(bytes.into_boxed_slice()))
}

/// A model in the `0x0BB8` **download** form declaring one light and no
/// geoset: the `0x30`-byte source header with `class_flags` `0x02`, whose
/// section is `u32 k` then `k` `0x1C` records, which the expansion copies
/// to sit after the `0x54` header and counts at `+0x30`.
fn download_form_model_with_light(record: [u8; 0x1C]) -> Vec<u8> {
    let mut geometry = vec![0u8; 0x30];
    geometry[0x00..0x04].copy_from_slice(&GEOMETRY_VERSION.to_le_bytes());
    geometry[0x08..0x0C].copy_from_slice(&0x02u32.to_le_bytes());
    geometry.extend_from_slice(&1u32.to_le_bytes());
    geometry.extend_from_slice(&record);

    let mut out = MAGIC.to_vec();
    out.push(eden_assets::model::MODEL_RIFF_TYPE);
    out.extend_from_slice(&0x0BB8u32.to_le_bytes());
    out.extend_from_slice(
        &u32::try_from(geometry.len())
            .expect("a fixture chunk is small")
            .to_le_bytes(),
    );
    out.extend_from_slice(&geometry);
    out
}

/// **A model served in the download form still lights the scene.**
///
/// A stream-0 container holds the download form. Its raw `0x0BB8` bytes carry
/// no `0x0FA0`, so the lights are read from the runtime form the parts decode
/// from.
///
/// Through `fetch_runtime_form` and `omni_lights_in`, the two halves
/// `load_scene` joins, and not through `load_scene` itself: a drawable
/// `0x0BB8` needs a compressed geoset this crate has no encoder for, and
/// `load_scene` reads lights only for a model that drew.
///
/// Fails on: Lights read from the bytes as served, which is the control
/// asserted first.
#[test]
fn a_download_form_models_lights_come_from_its_runtime_form() {
    let served = download_form_model_with_light(light_record(0, [10, 20, 30], 0.5, 9.0));
    assert!(
        omni_lights_in(&as_served(served.clone())).is_empty(),
        "the control: the bytes as served carry no 0x0FA0 and so no lights"
    );

    let source = FakeSource::default().with(386_733, served);
    let form =
        crate::geometry::fetch_runtime_form(&source, 386_733).expect("the download form expands");
    let lights = omni_lights_in(&form);
    assert_eq!(lights.len(), 1, "the one omni record");
    let (position, _, intensity, cutoff) = lights[0];
    for (axis, (got, want)) in position.iter().zip(FIXTURE_POSITION.iter()).enumerate() {
        assert!((got - want).abs() < f32::EPSILON, "axis {axis}: {got}");
    }
    assert!((intensity - 0.5).abs() < f32::EPSILON);
    assert_eq!(cutoff, Some(9.0));
}

/// **The model's own light table reaches the seam, omni only, with the
/// cutoff taken from the second attenuation float.**
///
/// Fails on a decode that never reads the table. A decode that swaps the two
/// meanings of the file's type byte, which inverts every light in the game: the
/// directional record below would come back as the omni one and the omni one
/// would be dropped. A decode that hands over the FIRST attenuation
/// float as the cutoff, which cuts every light off at a fraction of its true
/// radius and reads as an over-dark scene rather than as an error. A colour
/// scaled by the intensity here, which would be applied twice downstream.
#[test]
fn a_models_own_omni_lights_reach_the_seam_and_its_directional_ones_do_not() {
    let omni = light_record(0, [10, 20, 30], 0.5, 9.0);
    let directional = light_record(1, [40, 50, 60], 0.25, 0.0);
    let lights = omni_lights_in(&as_served(model_with_lights(&[omni, directional])));

    assert_eq!(
        lights.len(),
        1,
        "exactly the omni record: file byte 0 is GR_LIGHT_OMNI and file \
         byte 1 is GR_LIGHT_DIRECTIONAL, which has no position to give"
    );
    let (position, colour, intensity, cutoff) = lights[0];
    for (axis, (got, want)) in position.iter().zip(FIXTURE_POSITION.iter()).enumerate() {
        assert!((got - want).abs() < f32::EPSILON, "axis {axis}: {got}");
    }
    // The record's bytes (10, 20, 30) are B, G, R: red is the third.
    assert!((colour[0] - 30.0 / 255.0).abs() < f32::EPSILON);
    assert!((colour[2] - 10.0 / 255.0).abs() < f32::EPSILON);
    assert!((intensity - 0.5).abs() < f32::EPSILON);
    assert_eq!(
        cutoff,
        Some(9.0),
        "the cutoff is the SECOND attenuation float, not the first (7.5)"
    );

    // And a model with no table of its own contributes nothing, which is
    // the common case: four of Chapter 1's five models declare none.
    assert_eq!(omni_lights_in(&as_served(model_file())), []);
    assert_eq!(omni_lights_in(&as_served(b"not a container".to_vec())), []);
}

/// **THE WIRE: a chapter's ambient and its backdrop's omni lights come out
/// of `load_scene` together.**
///
/// Both halves are asserted here because they travel together into one rig: the
/// client puts a model's lights in the **same** global zone the chapter's
/// ambient is set on.
///
/// Fails on a `SceneGeometry` that carries no lights at all, which is exactly
/// the state that leaves the window lit by the character doll's two constants
/// and a diagnostic grey while every piece of the real path is built and
/// tested. An ambient taken from the **environment** zone, which Chapters 3 and
/// 4 also have and which the models are not in. A light collected from a model
/// that was skipped.
#[test]
fn the_chapters_ambient_and_its_models_omni_lights_both_reach_the_scene() {
    let source = FakeSource::default()
        .with(
            386_733,
            model_with_lights(&[light_record(0, [10, 20, 30], 0.5, 9.0)]),
        )
        .with(386_743, model_file());

    let scene = load_scene(&source, Chapter::Prophecies.pref_value());

    let ambient = scene.ambient().expect("Chapter 1 sets an ambient");
    for (axis, (got, want)) in ambient.iter().zip(CLIENT_AMBIENT.iter()).enumerate() {
        assert!(
            (got - want).abs() < 1e-6,
            "channel {axis}: {got} is not the client's {want}"
        );
    }
    assert!(
        (ambient[2] - ambient[1]).abs() > 0.05,
        "the client's ambient is tinted, not grey: {ambient:?}. A grey one \
         here is the renderer's DIAGNOSTIC_AMBIENT wearing the chapter's name"
    );

    assert_eq!(scene.omni_lights().len(), 1, "the backdrop's own light");
    assert!((scene.omni_lights()[0].2 - 0.5).abs() < f32::EPSILON);
    // The record's bytes (10, 20, 30) are B, G,
    // R, so the device's red is the third.
    let colour = scene.omni_lights()[0].1;
    let want = [30.0 / 255.0, 20.0 / 255.0, 10.0 / 255.0];
    assert!(
        colour.iter().zip(want).all(|(g, w)| (g - w).abs() < 1e-6),
        "{colour:?}: the record's bytes read as R, G, B"
    );
    assert_eq!(scene.drawn_models(), 2);
}

/// The backdrop's own base texture. Decoded, so the decoder must produce
/// texels for it.
const BACKDROP_TEXTURE: u32 = 4_101;
/// A texture BOTH the backdrop and the sky name, so a decode keyed on the
/// part rather than on the id would produce it twice.
const SHARED_TEXTURE: u32 = 4_102;
/// An id the table encodes and the archive answers with bytes that are
/// **not an ATEX**.
///
/// Legitimate input: a table entry naming a wrong or damaged file.
const NOT_A_TEXTURE: u32 = 4_103;

/// **THE WIRE: a chapter's own base textures come out of `load_scene`,
/// de-duplicated, and every part names the one it samples.**
///
/// This is the environment's half of the join the character already has.
/// Both halves are asserted together because they are only useful together: a
/// texture list nobody can key into, and a key with no list, each look finished
/// on their own.
///
/// Fails on a `SceneGeometry` that carries no textures at all, which is exactly
/// the state that leaves the window drawing a flat pastel backdrop while every
/// piece of the real path is built and tested. A decode keyed on the part
/// rather than the id, which produces `SHARED_TEXTURE` twice and uploads it
/// twice. A hole that is filled rather than left empty — `NOT_A_TEXTURE` must
/// yield no entry, and must not remove the part, fail the load, or renumber the
/// textures after it. A part whose seventh value is a position rather than a
/// file id, which the distinct ids here separate. And a `textures` ordered by
/// id rather than by first mention, which the ids do NOT separate — they are
/// ascending on purpose, so that assertion is about first mention only in
/// company with the sky naming an id the backdrop already did.
#[test]
fn the_chapters_base_textures_reach_the_seam_and_every_part_names_one() {
    let source = FakeSource::default()
        .with(
            386_733,
            model_file_with_base_textures(
                &[
                    Some(BACKDROP_TEXTURE),
                    Some(SHARED_TEXTURE),
                    Some(NOT_A_TEXTURE),
                ],
                &[0, 1, 2],
            ),
        )
        .with(
            386_743,
            model_file_with_base_textures(&[Some(SHARED_TEXTURE)], &[0]),
        )
        .with(BACKDROP_TEXTURE, atex_dxt1(64, 0xF800))
        .with(SHARED_TEXTURE, atex_dxt1(32, 0x07E0))
        .with(NOT_A_TEXTURE, b"not a texture at all".to_vec());

    let scene = load_scene(&source, Chapter::Prophecies.pref_value());

    assert_eq!(scene.drawn_models(), 2, "the backdrop and the sky");
    assert_eq!(
        scene.len(),
        4,
        "three backdrop geosets and one sky geoset: an unresolvable texture \
         must not cost a part"
    );

    // The keys, per part, in the chapter's draw order.
    let keys: Vec<Option<u32>> = (0..scene.len())
        .map(|index| scene.part(index).expect("index < len").6)
        .collect();
    assert_eq!(
        keys,
        vec![
            Some(BACKDROP_TEXTURE),
            Some(SHARED_TEXTURE),
            Some(NOT_A_TEXTURE),
            Some(SHARED_TEXTURE),
        ],
        "each part names the id its own material's layer 0 selects"
    );

    // The list: de-duplicated, in first-named order, and the hole absent
    // rather than filled.
    let decoded: Vec<u32> = scene.textures().iter().map(SceneTexture::file_id).collect();
    assert_eq!(
        decoded,
        vec![BACKDROP_TEXTURE, SHARED_TEXTURE],
        "one entry per DISTINCT id that decoded, in first-named order"
    );

    let first = &scene.textures()[0];
    assert_eq!((first.width(), first.height()), (64, 64));
    assert_eq!(
        first.pixels().len(),
        4 * 64 * 64,
        "straight R8G8B8A8, four bytes a texel"
    );
    assert_eq!(
        scene.textures()[1].width(),
        32,
        "the second texture is its own image, not a second copy of the first"
    );

    // The hole, stated as its own assertion because the vector comparison
    // above would also pass if the id were present under another name.
    assert!(
        !scene
            .textures()
            .iter()
            .any(|texture| texture.file_id() == NOT_A_TEXTURE),
        "an id that does not resolve to a decodable ATEX contributes no \
         texture; the parts naming it draw untextured"
    );

    // And a chapter whose textures are simply not in the archive still
    // draws: the failure policy applied to texels rather than to vertices.
    let no_images = FakeSource::default().with(
        386_733,
        model_file_with_base_textures(&[Some(BACKDROP_TEXTURE)], &[0]),
    );
    let bare = load_scene(&no_images, Chapter::Prophecies.pref_value());
    assert_eq!(bare.len(), 1, "the geometry still decoded");
    assert_eq!(bare.textures(), []);
}

/// A model that could not draw lights nothing.
///
/// Fails on: Collecting a model's lights before or regardless of its decode.
/// A model that did not decode contributes none — and a chapter that lit itself
/// with a backdrop it is not drawing would look plausible and be wrong.
#[test]
fn a_model_that_could_not_draw_contributes_no_light() {
    let record = light_record(0, [10, 20, 30], 0.5, 9.0);
    // The table itself is readable -- so a failure here is the *gating*,
    // not the decode.
    assert_eq!(
        omni_lights_in(&as_served(model_that_lights_but_cannot_draw(record))).len(),
        1
    );

    let source = FakeSource::default().with(386_733, model_that_lights_but_cannot_draw(record));
    let scene = load_scene(&source, Chapter::Prophecies.pref_value());

    assert_eq!(scene.drawn_models(), 0);
    assert!(
        scene.omni_lights().is_empty(),
        "a skipped model's lights must not reach the rig"
    );
    // The chapter's ambient is the chapter's and does not depend on a
    // model decoding, so it survives.
    assert!(scene.ambient().is_some());
}

/// An `AssetSource` that counts what reaches it and delegates everything.
///
/// **The seam the round trips are counted at.** One `fetch` is one round
/// trip: the request goes out and nothing else can be asked for until the
/// answer comes back. One `fetch_many` is one round trip whatever its
/// size, because every id in it is outstanding on the connection at once —
/// that is what `NetworkSource::fetch_many` does and what retail does.
#[derive(Debug)]
struct CountingSource {
    inner: std::sync::Arc<dyn AssetSource>,
    fetches: std::sync::atomic::AtomicUsize,
    batches: std::sync::atomic::AtomicUsize,
    batched_ids: std::sync::atomic::AtomicUsize,
}

impl CountingSource {
    fn new(inner: std::sync::Arc<dyn AssetSource>) -> Self {
        Self {
            inner,
            fetches: std::sync::atomic::AtomicUsize::new(0),
            batches: std::sync::atomic::AtomicUsize::new(0),
            batched_ids: std::sync::atomic::AtomicUsize::new(0),
        }
    }

    fn counts(&self) -> (usize, usize, usize) {
        use std::sync::atomic::Ordering::Relaxed;
        (
            self.fetches.load(Relaxed),
            self.batches.load(Relaxed),
            self.batched_ids.load(Relaxed),
        )
    }
}

impl AssetSource for CountingSource {
    fn name(&self) -> &'static str {
        "counting"
    }

    fn fetch(&self, req: FetchRequest) -> BoxFuture<'_, Result<Asset, StoreError>> {
        self.fetches
            .fetch_add(1, std::sync::atomic::Ordering::Relaxed);
        self.inner.fetch(req)
    }

    fn probe(&self, id: AssetId) -> Presence {
        self.inner.probe(id)
    }

    /// Serves the batch itself rather than delegating it.
    ///
    /// **Because the fixture underneath answers no batch at all**:
    /// `geometry::tests::FakeSource::fetch_many` is `async {}`, which
    /// delivers nothing and would send every id back through `fetch`. That
    /// is the fake's limitation and not the loader's, and this instrument
    /// stands in for `NetworkSource`, whose `fetch_many` does put every id
    /// in flight. The ids are served through the INNER source's `fetch`,
    /// so they are not counted as round trips — they are one.
    fn fetch_many(&self, ids: Vec<AssetId>, out: SyncSender<Completion>) -> BoxFuture<'_, ()> {
        use std::sync::atomic::Ordering::Relaxed;
        self.batches.fetch_add(1, Relaxed);
        self.batched_ids.fetch_add(ids.len(), Relaxed);
        Box::pin(async move {
            for id in ids {
                let req = FetchRequest::one_off(id);
                let result = self.inner.fetch(req).await;
                if out
                    .send(Completion {
                        id,
                        request: req.request,
                        result,
                    })
                    .is_err()
                {
                    return;
                }
            }
        })
    }
}

/// A `FakeSource` shaped like Chapter 1: two drawable models and the three
/// base-texture ids between them, one of which does not decode.
fn chapter_one_fixture() -> FakeSource {
    FakeSource::default()
        .with(
            386_733,
            model_file_with_base_textures(
                &[
                    Some(BACKDROP_TEXTURE),
                    Some(SHARED_TEXTURE),
                    Some(NOT_A_TEXTURE),
                ],
                &[0, 1, 2],
            ),
        )
        .with(
            386_743,
            model_file_with_base_textures(&[Some(SHARED_TEXTURE)], &[0]),
        )
        .with(BACKDROP_TEXTURE, atex_dxt1(64, 0xF800))
        .with(SHARED_TEXTURE, atex_dxt1(32, 0x07E0))
        .with(NOT_A_TEXTURE, b"not a texture at all".to_vec())
}

/// **The positive control for the prefetch.** One Chapter 1 load asks the
/// source for **two batches and no single fetch**.
///
/// Fails on a loader that walks back to `fetch`-per-id, or a warm list built
/// from ids the loader does not go on to ask for (the batch would carry more
/// ids than the load uses).
#[test]
fn one_chapter_load_costs_two_batches_and_no_single_fetch() {
    let source = std::sync::Arc::new(chapter_one_fixture());
    let counting = CountingSource::new(source);

    let scene = load_scene(&counting, Chapter::Prophecies.pref_value());

    assert_eq!(scene.drawn_models(), 2, "the backdrop and the sky");
    assert_eq!(scene.textures().len(), 2, "two of the three ids decode");

    let (fetches, batches, ids) = counting.counts();
    assert_eq!(
        fetches, 0,
        "every id this load reads was warmed, so none of them may cost a \
         single fetch of its own"
    );
    assert_eq!(batches, 2, "one batch for the models, one for the textures");
    // Seven: the two drawn models, the stand-point model 386738 (the
    // loader reads the stand point inside the batch), the bird model
    // 386736, and three distinct base-texture ids,
    // deduplicated.
    assert_eq!(
        ids, 7,
        "two drawn models, the stand-point model, the birds and three distinct              base-texture ids"
    );
}

/// **The prefetch against the real archive**: zero single fetches and two
/// batches.
///
/// **The assertions are on the shape, not on the numbers.** A different
/// archive revision could change how many textures Chapter 1's backdrop names,
/// and that would not be a defect in this loader; zero single fetches and two
/// batches hold for any draw list. The counts are printed, so a disagreement is
/// diagnosable rather than merely detectable.
///
/// `#[ignore]`d: it needs the retail archive. Point `EDEN_GAME_DAT` at it,
/// and set `EDEN_REQUIRE_GAME_DAT=1` where a skip must be a red build rather
/// than a quiet pass.
#[test]
#[ignore = "requires the real Gw.dat (4.2 GB), not present in CI or on a machine without the game"]
fn a_real_chapter_one_load_costs_two_batches_and_no_single_fetch() {
    let Some(path) = crate::retail_dat::game_dat() else {
        return;
    };

    let provisioning = match eden_store::bootstrap_legacy_archive(&path) {
        Ok(provisioning) => provisioning,
        Err(error) => {
            // The whole chain: `StoreError::Legacy`'s own Display says
            // only "legacy archive error in gw-dat", and the sentence that
            // matters -- a sharing violation from the running client -- is
            // two sources down.
            let mut detail = vec![error.to_string()];
            let mut cause: Option<&dyn std::error::Error> = std::error::Error::source(&error);
            while let Some(next) = cause {
                detail.push(next.to_string());
                cause = std::error::Error::source(next);
            }
            let error = detail.join(": ");
            // The retail client holds the archive open while it runs
            // (Windows error 32). That is an environment state, not a
            // finding about this loader.
            crate::retail_dat::skip(&format!("the archive would not open: {error}"));
            return;
        }
    };

    let counting = CountingSource::new(std::sync::Arc::clone(provisioning.source()));
    let scene = load_scene(&counting, Chapter::Prophecies.pref_value());
    let (fetches, batches, ids) = counting.counts();

    println!(
        "chapter 1, retail archive: {} models drawn, {} skipped, {} parts, {} textures; \
         fetches={fetches} batches={batches} batched_ids={ids}",
        scene.drawn_models(),
        scene.skipped_models(),
        scene.len(),
        scene.textures().len(),
    );

    assert_eq!(fetches, 0, "no id may cost a round trip of its own");
    assert_eq!(batches, 2, "one for the models, one for the textures");
    assert!(
        ids > scene.textures().len(),
        "the batches carry the models as well as the textures"
    );
}

/// **A scene part's program textures are decoded, not its layer 0 alone**, and
/// the scene is whole only with every model it asked for read and every texture
/// its parts name decoded.
///
/// One material with two layers naming two table entries: the stage program
/// samples both, so both decode (the map path's set,
/// `crate::map_content::geometry`).
///
/// Fails on: `load_scene` decoding the base texture alone
/// (`load_base_textures(.., false)`): the second layer absent; or `whole`
/// without its model half, or without its texture half.
#[test]
fn a_scene_decodes_its_second_layer_and_is_not_whole_without_it() {
    const LAYERS: [u32; 2] = [4_201, 4_202];
    let source = FakeSource::default()
        .with(386_733, model_file_with_layers(&LAYERS.map(Some), &[0, 1]))
        .with(LAYERS[0], atex_dxt1(32, 0xF800))
        .with(LAYERS[1], atex_dxt1(32, 0x07E0));
    let mut scene = load_scene(&source, Chapter::Prophecies.pref_value());
    assert_eq!(scene.len(), 1);
    let program = scene
        .part_stages(0, false)
        .expect("one part")
        .expect("the fixture's two layers build a program");
    assert_eq!(
        program.textures,
        LAYERS.map(Some).to_vec(),
        "the program samples both layers"
    );
    let decoded: Vec<u32> = scene.textures().iter().map(SceneTexture::file_id).collect();
    assert_eq!(decoded, LAYERS);

    assert!(!scene.whole(), "the chapter's other models are not served");
    scene.models.retain(|model| model.skipped.is_none());
    assert!(scene.whole());
    scene.textures.pop();
    assert!(!scene.whole(), "its second layer is missing");
}

/// **A chapter's `0x80` model takes no haze, and its other models do.** Chapter
/// 4's 301069 (its mountain panorama) carries flags `0xa2` and 301007 `0x22`:
/// the panorama's part is unhazed, the backdrop's is not (`CREATE_NO_HAZE`).
/// Fails on the flag
/// not read (every part hazed: the sky fogged out); read off the wrong bit or
/// the wrong model.
#[test]
fn a_chapters_0x80_model_takes_no_haze() {
    let source = FakeSource::default()
        .with(301_007, model_file_with_base_textures(&[None], &[0]))
        .with(301_069, model_file_with_base_textures(&[None], &[0]));
    let scene = load_scene(&source, Chapter::EyeOfTheNorth.pref_value());
    let of = |file_id: u32| {
        let at = scene
            .gates
            .iter()
            .zip(scene.models.iter().filter(|m| m.skipped.is_none()))
            .find(|(_, model)| model.file_id == file_id)
            .map(|(gate, _)| gate.start)
            .expect("the model decoded");
        scene.part_unhazed(at)
    };
    assert!(!of(301_007), "the backdrop takes the haze");
    assert!(of(301_069), "the panorama takes none");
}

/// **Retail Chapter 4: every submitted part's stage program finds its
/// textures, and the aurora carries its scrolling `DX9S` technique.**
///
/// The aurora is 301007 geoset 28: amat
/// 299587, three layers each through a global-clock texture channel.
///
/// Fails when only the base textures are decoded (`load_base_textures(..,
/// false)`), or a technique or channel table stops reaching the scene part.
///
/// `#[ignore]`d: it needs the retail archive (`EDEN_GAME_DAT`;
/// `EDEN_REQUIRE_GAME_DAT=1` turns the skip into a failure).
#[test]
#[ignore = "requires the real Gw.dat (4.2 GB), not present in CI or on a machine without the game"]
fn the_chapter_four_aurora_has_its_textures_and_its_scrolling_technique() {
    let Some(path) = crate::retail_dat::game_dat() else {
        return;
    };
    let provisioning = eden_store::bootstrap_legacy_archive(&path).expect("the archive opens");
    let scene = load_scene(
        provisioning.source().as_ref(),
        Chapter::EyeOfTheNorth.pref_value(),
    );
    let decoded: Vec<u32> = scene.textures().iter().map(SceneTexture::file_id).collect();
    let order = scene.submit_order(super::ScenePolicy::default());
    let missing: Vec<usize> = order
        .iter()
        .copied()
        .filter(|&i| {
            scene
                .part_stages(i, false)
                .and_then(Result::ok)
                .is_some_and(|program| {
                    program
                        .textures
                        .iter()
                        .flatten()
                        .any(|id| !decoded.contains(id))
                })
        })
        .collect();
    println!(
        "chapter 4: {} parts submitted, {} textures decoded, programs missing a texture: {missing:?}",
        order.len(),
        decoded.len()
    );
    assert!(
        missing.is_empty(),
        "parts {missing:?} lose their stage program"
    );

    // The aurora: model 301007's geoset 28.
    let aurora = scene
        .gates
        .iter()
        .zip(scene.models.iter().filter(|m| m.skipped.is_none()))
        .find(|(_, model)| model.file_id == 301_007)
        .and_then(|(gate, _)| {
            (gate.start..gate.start + gate.count).find(|&i| scene.parts[i].geoset == 28)
        })
        .expect("301007 geoset 28 decoded");
    let technique = scene
        .part_dx9s(aurora)
        .expect("the aurora's DX9S technique");
    assert_eq!(technique.amat_file, Some(299_587));
    // Its UV entries hash channels 3 and 4 and, for the third
    // stage, nothing (hash 0): that layer is still.
    assert_eq!(
        technique.stage_channels,
        [[Some(3), Some(4), None]],
        "the aurora's stage channels"
    );
    for id in technique.textures.iter().flatten() {
        assert!(decoded.contains(id), "the aurora's layer {id} is decoded");
    }
}

/// The character's ground decals
/// (`ModelRole::Prop`) draw at the stand point and nothing else moves:
/// Chapters 2–4 place every part of 164377 / 386747 at
/// `character_placement`'s position, every other part stays at the
/// origin, and Chapter 1 (no stand point, no `Prop` model) places nothing.
/// Retail-gated, as the aurora's.
///
/// Fails when `stand_drawn` returns `None` (the decals skipped).
#[test]
#[ignore = "requires the real Gw.dat (4.2 GB), not present in CI or on a machine without the game"]
#[allow(clippy::float_cmp, reason = "offsets are copied, not computed")]
fn the_character_decals_draw_at_the_stand_point() {
    let Some(path) = crate::retail_dat::game_dat() else {
        return;
    };
    let provisioning = eden_store::bootstrap_legacy_archive(&path).expect("the archive opens");
    let source = provisioning.source();
    for (pref, decal) in [(1_u32, 386_747_u32), (2, 164_377), (3, 164_377)] {
        let scene = load_scene(source.as_ref(), pref);
        let stand = crate::character_placement(source.as_ref(), pref)
            .expect("a stand point")
            .position;
        let placed: Vec<usize> = (0..scene.len())
            .filter(|&i| scene.part_offset(i) != [0.0; 3])
            .collect();
        assert!(
            !placed.is_empty(),
            "chapter pref {pref}: decal {decal} placed"
        );
        assert!(
            placed.iter().all(|&i| scene.part_offset(i) == stand),
            "chapter pref {pref}: at the stand point {stand:?}"
        );
        assert!(
            scene
                .models
                .iter()
                .any(|m| m.file_id == decal && m.skipped.is_none()),
            "chapter pref {pref}: {decal} drawn"
        );
    }
    let ch1 = load_scene(source.as_ref(), 0);
    assert!(
        (0..ch1.len()).all(|i| ch1.part_offset(i) == [0.0; 3]),
        "chapter 1: none"
    );
}

/// **Chapter 3's swordfish moves.** The client animates 164364 each frame;
/// its geoset 13 (27 groups) is the fish. One second of clock apart, its
/// palette differs.
///
/// Fails when the scene decode keeps no rig (`decode_scene_model` passing
/// `None`): no model is posed, the fish is not found.
///
/// `#[ignore]`d: it needs the retail archive (`EDEN_GAME_DAT`;
/// `EDEN_REQUIRE_GAME_DAT=1` turns the skip into a failure).
#[test]
#[ignore = "requires the real Gw.dat (4.2 GB), not present in CI or on a machine without the game"]
fn the_chapter_three_swordfish_is_posed_per_frame() {
    let Some(path) = crate::retail_dat::game_dat() else {
        return;
    };
    let provisioning = eden_store::bootstrap_legacy_archive(&path).expect("the archive opens");
    let scene = load_scene(
        provisioning.source().as_ref(),
        Chapter::Nightfall.pref_value(),
    );
    let mut animation = scene.animation().clone();
    println!(
        "chapter 3: {} scene models posed per frame",
        animation.instance_count()
    );
    let (instance, part) = (0..animation.instance_count())
        .filter(|&i| animation.model_id(i) == Some(164_364))
        .find_map(|i| {
            let (range, _) = animation.instance_parts(i)?;
            let start = range.start;
            range
                .clone()
                .find(|&p| scene.parts[p].geoset == 13)
                .map(|p| (i, p - start))
        })
        .expect("164364's geoset 13 is posed");
    let step = crate::props::animation::FrameStep {
        dt: 0.0,
        view_direction: Some([0.0, 1.0, 0.3]),
    };
    animation.prime(2.0);
    animation.update(step, |_| true, |_, _, _, _| {});
    let before = animation
        .part_pose(instance, part)
        .expect("a pose")
        .0
        .to_vec();
    animation.prime(1.0);
    animation.update(step, |_| true, |_, _, _, _| {});
    let after = animation
        .part_pose(instance, part)
        .expect("a pose")
        .0
        .to_vec();
    assert_eq!(before.len(), 27, "the fish's 27 groups");
    assert_ne!(before, after, "the swordfish holds one pose");
}

/// **A texture is see-through as a whole when most of what shows of it is half
/// see-through** (a ghost's robe), and not when only its rims are (hair, a
/// leaf) or when it is solid; clear texels do not count.
///
/// Fails on the clear texels counted as solid (a small beam on a large clear
/// texture reads as a cut-out), or any half alpha at all enough.
#[test]
fn a_texture_mostly_of_half_alpha_is_see_through() {
    use crate::geometry::{SceneImage, SourceImage};
    let texture = |rows: [(u8, usize); 3]| {
        let pixels: Vec<u8> = rows
            .iter()
            .flat_map(|&(alpha, count)| std::iter::repeat_n([9, 9, 9, alpha], count))
            .flatten()
            .collect();
        assert_eq!(pixels.len(), 16 * 16 * 4);
        SceneTexture::new(
            1,
            SceneImage::Rgba(SourceImage {
                width: 16,
                height: 16,
                pixels,
                dxtn: false,
            }),
        )
    };
    let robe = texture([(0, 200), (120, 40), (255, 16)]);
    let hair = texture([(0, 100), (120, 40), (255, 116)]);
    let solid = texture([(0, 0), (120, 0), (255, 256)]);
    let clear = texture([(0, 256), (120, 0), (255, 0)]);
    assert!(robe.see_through());
    for (name, other) in [("hair", hair), ("solid", solid), ("clear", clear)] {
        assert!(!other.see_through(), "{name}");
    }
}
