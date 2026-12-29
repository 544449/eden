use super::{
    CH1_CLEAR, CH1_PREF, FOV_Y_RADIANS, chapter_clear_colour, chapter_fov_y_radians,
    counts_as_posed, part_texture, scene_rig, shifted_palette,
};
use eden_render::Transform;
use eden_render::light::{DIAGNOSTIC_AMBIENT, rig_uniform};
use std::collections::BTreeMap;

/// A placed character: each palette row's `.w` gains its axis' offset
/// (the palette path ignores the part transform), rotation untouched;
/// at the origin the part transform is `IDENTITY` exactly.
#[test]
fn a_placed_palette_moves_by_the_placement() {
    let m = [
        [1.0, 2.0, 3.0, 4.0],
        [5.0, 6.0, 7.0, 8.0],
        [9.0, 10.0, 11.0, 12.0],
    ];
    let moved = shifted_palette(&[m], [0.5, -1.0, -17_499.5]);
    assert_eq!(
        moved,
        vec![[
            [1.0, 2.0, 3.0, 4.5],
            [5.0, 6.0, 7.0, 7.0],
            [9.0, 10.0, 11.0, -17_487.5],
        ]]
    );
    let origin = Transform::from_basis_scale_translation(
        [[1.0, 0.0, 0.0], [0.0, 1.0, 0.0], [0.0, 0.0, 1.0]],
        1.0,
        [0.0; 3],
    );
    assert_eq!(origin.rows(), Transform::IDENTITY.rows());
}

/// **A PART COUNTS AS POSED ONLY WHEN IT WAS FOUND AND GIVEN A PALETTE.**
///
/// Fails on: `posed` counting `set_palette`'s return alone, which is `true` for
/// every freshly loaded part -- so an unskinned character reports every part
/// posed. Also `is_some()` alone, which counts a palette handed to a part that
/// is gone.
#[test]
fn a_part_counts_as_posed_only_when_found_and_given_a_palette() {
    let palette: &[u8] = &[1, 2, 3];
    assert!(!counts_as_posed::<[u8]>(true, None), "found, no palette");
    assert!(counts_as_posed(true, Some(palette)), "found, palette");
    assert!(!counts_as_posed(false, Some(palette)), "gone, palette");
    assert!(!counts_as_posed::<[u8]>(false, None), "gone, no palette");
}

/// **THE TEXTURE PRECEDENCE, ASSERTED WITHOUT A GPU.**
///
/// A composited atlas wins over a model's own base texture, and the base
/// texture is reached when no atlas is bound — the client's rule and the
/// whole of what [`part_texture`] decides.
///
/// Fails on a resolution that takes the base texture first; a `slot.is_some()`
/// short-circuit, which would leave row 3 untextured although the client draws
/// it; a base lookup keyed on anything but the file id.
#[test]
fn a_bound_composited_atlas_wins_and_the_base_texture_is_the_fallback() {
    let composited: BTreeMap<usize, u8> = [(0usize, 10u8), (1, 11)].into_iter().collect();
    let base: BTreeMap<u32, u8> = [(4_101u32, 20u8), (4_102, 21)].into_iter().collect();

    assert_eq!(
        part_texture(Some(0), &composited, Some(4_101), &base),
        Some(10),
        "a bound slot wins: this is the character's case, and taking the \
         base texture here would repaint a composited part"
    );
    assert_eq!(
        part_texture(Some(1), &composited, None, &base),
        Some(11),
        "a bound slot with no base texture at all is still the slot"
    );
    assert_eq!(
        part_texture(Some(4), &composited, Some(4_102), &base),
        Some(21),
        "a slot NAMED but not BOUND falls through to the base texture -- \
         the test is whether the slot is bound, not `slot < 6`"
    );
    assert_eq!(
        part_texture(None, &composited, Some(4_102), &base),
        Some(21),
        "the environment's case: no slot, and the base texture by file id"
    );
    assert_eq!(
        part_texture(None, &composited, Some(4_103), &base),
        None,
        "an id that did not decode has no entry, so the part draws \
         untextured -- the hole is absence, not a stale neighbour"
    );
    assert_eq!(part_texture(None, &composited, None, &base), None);

    // The environment's map is empty by construction. Every part is then
    // decided by its base texture alone.
    let none: BTreeMap<usize, u8> = BTreeMap::new();
    assert_eq!(part_texture(Some(0), &none, Some(4_101), &base), Some(20));
    assert_eq!(part_texture(Some(0), &none, None, &base), None);
}

/// The client's own pregame ambient, `(112, 98, 98) x 1.0` — what
/// `eden-client` hands over for Chapters 1 and 2.
const CLIENT_AMBIENT: [f32; 3] = [112.0 / 255.0, 98.0 / 255.0, 98.0 / 255.0];

/// **THE JOIN, ASSERTED WITHOUT A GPU: a scene's lights change the rig the
/// window is built with.**
///
/// Fails on a `scene_rig` that ignores its arguments; an ambient dropped on the
/// way through; an omni list collected and never counted; a colour
/// pre-multiplied by its intensity here, which the rig does itself and would
/// then apply twice.
#[test]
fn the_scenes_own_lights_change_the_rig_the_window_is_built_with() {
    let baseline = rig_uniform();
    assert!(
        baseline.omni_count[0].abs() < f32::EPSILON,
        "the rig every window used to get carries no omni light"
    );

    // No scene at all: the window keeps exactly what it had.
    let nothing = scene_rig(CH1_PREF, None, &[]);
    for (axis, want) in DIAGNOSTIC_AMBIENT.into_iter().enumerate() {
        assert!((nothing.ambient_colour[axis] - want).abs() < f32::EPSILON);
    }
    assert!(nothing.omni_count[0].abs() < f32::EPSILON);

    // A chapter, with its backdrop's own light. Chapter 1, so
    // `character_rig_base` is 1.0.
    let lit = scene_rig(
        CH1_PREF,
        Some(CLIENT_AMBIENT),
        &[([10.0, 20.0, 30.0], [0.25, 0.5, 0.75], 0.5, Some(320.0))],
    );

    for (axis, want) in CLIENT_AMBIENT.into_iter().enumerate() {
        assert!(
            (lit.ambient_colour[axis] - want).abs() < 1e-6,
            "channel {axis}: the chapter's ambient did not reach the rig"
        );
        assert!(
            (lit.ambient_colour[axis] - baseline.ambient_colour[axis]).abs() > 1e-3,
            "channel {axis} still holds the renderer's diagnostic grey"
        );
    }
    assert!(
        (lit.omni_count[0] - 1.0).abs() < f32::EPSILON,
        "the count is what the shader loops on: an array with a zero count \
         is an unlit scene with the data sitting right there"
    );
    assert!((lit.omni_pos_far[0][0] - 10.0).abs() < f32::EPSILON);
    assert!(
        (lit.omni_pos_far[0][3] - 320.0).abs() < f32::EPSILON,
        "the hard cutoff is the caller's `far`, not a derived number"
    );
    assert!(
        (lit.omni_colour_ref[0][1] - 0.25).abs() < f32::EPSILON,
        "the shader receives colour * intensity: 0.5 * 0.5"
    );
    assert!(
        (lit.omni_colour_ref[0][3] - 10.0).abs() < f32::EPSILON,
        "the attenuation reference is far / 32 = 10, and NOT 32 / far -- \
         transposing them inverts the whole falloff"
    );

    // The directional slots hold the chapter's global light, not the
    // doll's (`every_chapter_lights_its_backdrop_with_its_global_light`);
    // the model lights, all omni, add none.
    assert!(
        lit.fill_dir_intensity[3].abs() < f32::EPSILON,
        "one directional: the chapter's global light"
    );
}

/// **The chapter's own frustum is taken where the client has one, and
/// Eden's own parameter where it has none.**
///
/// Fails on a `map_or` whose arms are swapped; not reading the descriptor at
/// all.
#[test]
fn the_chapters_own_frustum_is_taken_where_there_is_one() {
    let chapter_one = chapter_fov_y_radians(eden_client::DEFAULT_CHAPTER_PREF);
    assert!(
        (chapter_one - FOV_Y_RADIANS).abs() > 1e-3,
        "Chapter 1 supplies its own field of view and this is Eden's \
         fallback ({chapter_one} vs {FOV_Y_RADIANS}): the descriptor was \
         not read"
    );
    assert_eq!(
        chapter_one.to_bits(),
        eden_client::pregame_scene(eden_client::DEFAULT_CHAPTER_PREF)
            .camera
            .map_or(FOV_Y_RADIANS, |camera| camera.fov_y_radians)
            .to_bits(),
    );
    for pref in eden_client::CHAPTER_PREFS
        .into_iter()
        .filter(|pref| *pref != eden_client::DEFAULT_CHAPTER_PREF)
    {
        assert_eq!(
            chapter_fov_y_radians(pref).to_bits(),
            FOV_Y_RADIANS.to_bits(),
            "chapter pref {pref} has no camera of its own, so it takes \
             Eden's parameter"
        );
    }
}

/// **THE CLEAR IS PER-CHAPTER, AND CHAPTER 1 IS NOT ONE OF THE THREE.**
///
/// Asserted against the four byte values rather than against
/// `scene.haze.colour`, so that the *rule* is what is pinned.
#[test]
fn each_chapter_clears_to_its_own_colour_and_chapter_one_clears_to_black() {
    // RGB: the bytes B, G, R reversed (Chapter 4's `0xff111523` is navy). Read
    // R, G, B, Chapters 3 and 4 clear brown.
    let want: [[u8; 3]; 4] = [[0, 0, 0], [36, 42, 42], [14, 22, 43], [17, 21, 35]];
    for (pref, want) in eden_client::CHAPTER_PREFS.into_iter().zip(want) {
        let got = chapter_clear_colour(pref);
        for (axis, want) in want.into_iter().enumerate() {
            let want = f32::from(want) / 255.0;
            assert!(
                (got[axis] - want).abs() < 1e-6,
                "chapter pref {pref}, channel {axis}: {} is not {want}",
                got[axis]
            );
        }
        // A clear that is not opaque composites the desktop through the
        // window; the client's Chapter 1 value has alpha 0.
        assert!(
            (got[3] - 1.0).abs() < f32::EPSILON,
            "chapter pref {pref} clears with alpha {}",
            got[3]
        );
    }

    let bits = |clear: [f32; 4]| clear.map(f32::to_bits);
    assert_eq!(bits(chapter_clear_colour(CH1_PREF)), bits(CH1_CLEAR));
}

/// **CHAPTERS 1 AND 2 LIGHT THE CHARACTER WITH THE DOLL ZONE ALONE**
/// (the character light zone): the zone block holds
/// `KEY` and `FILL` at base 1.0 (their to-light vectors, colour times
/// scale), `DOLL_AMBIENT`, no wrap; Chapters 3 and 4 keep their own.
///
/// Fails on: the doll zone left off on Chapters 1 and 2 (the block dark, so
/// `mesh.frag` would light the character by the zone's zero); the fill's or the
/// key's scale dropped; the chapter's global ambient taken for the doll's; a
/// wrap set on a chapter without mod2x.
#[test]
fn chapters_one_and_two_light_the_character_with_the_doll_zone() {
    use eden_render::light::{DOLL_AMBIENT, FILL, KEY, RIG_DIR_SENSE, to_light_under};
    for pref in [eden_client::CHAPTER_PREFS[0], eden_client::CHAPTER_PREFS[1]] {
        let rig = scene_rig(pref, Some(CLIENT_AMBIENT), &[]);
        let key = to_light_under(RIG_DIR_SENSE, KEY.direction);
        let fill = to_light_under(RIG_DIR_SENSE, FILL.direction);
        for axis in 0..3 {
            assert!(
                (rig.zone_key_dir[axis] - key[axis]).abs() < 1e-6,
                "pref {pref}"
            );
            assert!(
                (rig.zone_fill_dir[axis] - fill[axis]).abs() < 1e-6,
                "pref {pref}"
            );
            let k = KEY.colour[axis] * KEY.intensity;
            let f = FILL.colour[axis] * FILL.intensity;
            assert!((rig.zone_key_colour[axis] - k).abs() < 1e-6, "pref {pref}");
            assert!((rig.zone_fill_colour[axis] - f).abs() < 1e-6, "pref {pref}");
            assert!((rig.zone_ambient[axis] - DOLL_AMBIENT[axis]).abs() < 1e-6);
        }
        assert!(
            rig.zone_ambient[3].abs() < f32::EPSILON,
            "no wrap: mod2x off"
        );
    }
}

/// **EVERY CHAPTER LIGHTS ITS BACKDROP WITH ITS GLOBAL LIGHT**: the rig's
/// key slot holds the
/// chapter's one global directional (`eden_client::pregame_backdrop_light`),
/// the fill slot is dark, no base applies, and the ambient is the
/// chapter's own, unscaled.
///
/// Fails on: a chapter left on the doll's `KEY`/`FILL`; the base applied to the
/// global light; a second directional; the ambient scaled.
#[test]
fn every_chapter_lights_its_backdrop_with_its_global_light() {
    for pref in eden_client::CHAPTER_PREFS {
        let rig = scene_rig(pref, Some(CLIENT_AMBIENT), &[]);
        let (colour, direction) =
            eden_client::pregame_backdrop_light(pref).expect("a global light");
        let to = eden_render::light::to_light_under(eden_render::light::RIG_DIR_SENSE, direction);
        for axis in 0..3 {
            assert!(
                (rig.key_colour[axis] - colour[axis]).abs() < 1e-7,
                "pref {pref}"
            );
            assert!(
                (rig.key_dir_intensity[axis] - to[axis]).abs() < 1e-6,
                "pref {pref}"
            );
        }
        assert!(
            (rig.key_dir_intensity[3] - 1.0).abs() < f32::EPSILON,
            "pref {pref}: the base reached the global light"
        );
        assert!(
            rig.fill_dir_intensity[3].abs() < f32::EPSILON,
            "pref {pref}: the global zone has one directional"
        );
        for axis in 0..3 {
            assert!(
                (rig.ambient_colour[axis] - CLIENT_AMBIENT[axis]).abs() < f32::EPSILON,
                "pref {pref} channel {axis}: the ambient moved"
            );
        }
    }
}

/// Chapter 4's environment loaded through [`super::load_environment`]
/// into a headless scene, with its decoded geometry and the scroll it
/// returned; `None` after announcing a skip (no `EDEN_GAME_DAT`, no device).
fn chapter_four() -> Option<(
    eden_render::offscreen_map::OffscreenMap,
    eden_client::SceneGeometry,
    eden_mapdraw::uv_scroll::UvScroll,
)> {
    let Some(dat) = std::env::var_os("EDEN_GAME_DAT") else {
        assert!(
            std::env::var_os("EDEN_REQUIRE_GAME_DAT").is_none(),
            "EDEN_REQUIRE_GAME_DAT is set and EDEN_GAME_DAT is not"
        );
        println!("SKIPPED -- NOT A PASS: set EDEN_GAME_DAT to a copy of the retail archive");
        return None;
    };
    let loader = eden_client::PregameLoader::open_legacy_archive(std::path::Path::new(&dat))
        .expect("the archive opens");
    let pref = eden_client::CHAPTER_PREFS[3];
    let geometry = loader.scene(pref);
    let mut shot = eden_mapdraw::gpu_test::or_skip("the pregame environment", || {
        eden_render::offscreen_map::OffscreenMap::headless(
            [64, 64],
            eden_render::SceneCamera {
                up: super::GAME_UP,
                axis: super::VIEW_AXIS,
                fov_y_radians: super::FOV_Y_RADIANS,
            },
            rig_uniform(),
        )
    })?;
    let (scroll, _, _) = super::load_environment(shot.scene(), pref, &geometry).expect("it loads");
    Some((shot, geometry, scroll))
}

/// **The pregame character's parts with a `DX9S` technique draw it
/// translated**, as a world agent's parts do (`Dx9sMapper::apply_agent`), not
/// by the `GRSN` blend and alpha test alone. Every card of the shots' demo
/// roster, loaded through [`super::load_character_parts_with_ids`] (the
/// select-ring character's, the creation doll's and a card thumbnail's path);
/// the default character's seven parts carry none.
///
/// Fails when the loader does not route a part through
/// `Dx9sMapper::apply_character`: 0 translated.
#[test]
#[ignore = "needs the 4.2 GB retail Gw.dat and a Vulkan device"]
fn the_pregame_characters_parts_draw_their_technique_translated() {
    let Some(dat) = std::env::var_os("EDEN_GAME_DAT") else {
        assert!(
            std::env::var_os("EDEN_REQUIRE_GAME_DAT").is_none(),
            "EDEN_REQUIRE_GAME_DAT is set and EDEN_GAME_DAT is not"
        );
        println!("SKIPPED -- NOT A PASS: set EDEN_GAME_DAT to a copy of the retail archive");
        return;
    };
    let loader = eden_client::PregameLoader::open_legacy_archive(std::path::Path::new(&dat))
        .expect("the archive opens");
    let roster = eden_ui::game::screens::PregameModel::demo().roster;
    let mut with_techniques = 0usize;
    for (n, card) in roster.characters().iter().enumerate() {
        let geometry = loader.character(Some(card)).expect("the card decodes");
        let Some(mut shot) = eden_mapdraw::gpu_test::or_skip("the pregame character", || {
            eden_render::offscreen_map::OffscreenMap::headless(
                [64, 64],
                eden_render::SceneCamera {
                    up: super::GAME_UP,
                    axis: super::VIEW_AXIS,
                    fov_y_radians: super::FOV_Y_RADIANS,
                },
                rig_uniform(),
            )
        }) else {
            return;
        };
        let (atlases, uploaded) =
            super::upload_character_textures(shot.scene(), &geometry).expect("uploads");
        super::load_character_parts_with_ids(
            shot.scene(),
            &geometry,
            (&atlases, &uploaded),
            ([0.0; 3], 1.0),
            false,
        )
        .expect("it loads");
        let expected = (0..geometry.len())
            .filter_map(|i| geometry.part_dx9s(i))
            .filter(|technique| !technique.post_surface)
            .count();
        let translated = shot.scene().dx9s_parts();
        println!(
            "card {n}: {} parts, {expected} with a technique, {translated} translated",
            geometry.len()
        );
        assert_eq!(translated, expected, "card {n}");
        with_techniques += usize::from(expected > 0);
    }
    assert!(with_techniques > 0, "some card's parts carry techniques");
}

/// Records what [`eden_mapdraw::uv_scroll::UvScroll::advance`] feeds the scene.
#[derive(Default)]
struct Fed(
    Vec<(
        eden_render::PartId,
        Vec<Option<eden_client::dx9s_material::TexTransRows>>,
    )>,
);

impl eden_mapdraw::uv_scroll::UvSink<eden_render::PartId> for Fed {
    fn restage(
        &mut self,
        _id: eden_render::PartId,
        _material: &eden_render::StageMaterial,
        _later: Vec<eden_render::LaterPass>,
    ) {
    }

    fn dx9s_tex_trans(
        &mut self,
        id: eden_render::PartId,
        rows: &[Option<eden_client::dx9s_material::TexTransRows>],
    ) {
        self.0.push((id, rows.to_vec()));
    }
}

/// **Every Chapter 4 part with a `DX9S` technique draws its translated
/// passes, not the `GRSN` fallback**: the client draws the technique (the
/// aurora, 301007 geoset 28, is three scrolling layers added to the frame);
/// the one part that cannot is 229360, which samples the scene copy (blit slot
/// 5) the pregame has none of. **The backdrop fogs with its chapter's haze**
/// (Chapter 4's navy depth-and-height fog, `eden_client::pregame_fog`), and
/// **its scroll moves over `dt`**: the scroll `load_environment` returns feeds
/// the translated parts' texture transforms, and a second of the global model
/// clock changes the rows (the aurora's channels run 20-90 s periods; the
/// flames' 3.3 s).
///
/// Fails on: `load_environment` not routing a part through
/// `Dx9sMapper::apply_scene_part` (the fallback forced): 0 translated. A
/// program texture not decoded (`load_base_textures(.., false)`): the samplers
/// refuse. No fog set: the scene keeps `[0, 1, 0, 0]`. The scroll dropped (an
/// empty one): nothing is fed. Channels read at a fixed clock: the rows do not
/// move.
#[test]
#[ignore = "needs the 4.2 GB retail Gw.dat and a Vulkan device"]
fn chapter_four_draws_its_techniques_in_its_haze_and_scrolls() {
    let Some((mut shot, geometry, mut scroll)) = chapter_four() else {
        return;
    };
    let submitted = geometry.submit_order(eden_client::ScenePolicy::default());
    let expected = submitted
        .iter()
        .filter_map(|&i| geometry.part_dx9s(i))
        .filter(|technique| !technique.post_surface)
        .count();
    let translated = shot.scene().dx9s_parts();
    println!(
        "chapter 4: {} parts submitted, {expected} with a technique not sampling the scene \
         copy, {translated} translated",
        submitted.len()
    );
    assert!(expected > 0, "the chapter's parts carry techniques");
    assert_eq!(translated, expected);

    let (params, colour) = eden_client::pregame_fog(eden_client::CHAPTER_PREFS[3]);
    let (set_params, set_colour) = shot.scene().fog();
    assert_eq!(set_params, params);
    assert_eq!(set_colour, [colour[0], colour[1], colour[2], 0.0]);
    assert!(set_params[2] > 0.0, "the height band is armed");

    let mut at_rest = Fed::default();
    scroll.advance(&mut at_rest, (0.0, None), |_, _| true, |_| None);
    let mut later = Fed::default();
    scroll.advance(&mut later, (1.0, None), |_, _| true, |_| None);
    println!(
        "chapter 4: {} scrolling parts, {} fed translated rows",
        scroll.len(),
        later.0.len()
    );
    assert!(!at_rest.0.is_empty(), "the translated parts are fed");
    let moved = later
        .0
        .iter()
        .filter(|(id, rows)| {
            at_rest
                .0
                .iter()
                .any(|(first, before)| first == id && before != rows)
        })
        .count();
    assert!(moved > 0, "a second of the model clock moves no rows");
}

/// A female Elementalist (a set with lightning veins, shoulder pads, a disc
/// belt and a sheer skirt): Stormforged, items 476..=479 (GWToolbox's
/// `ArmoryWindow` table, `eden_client::armory` `pieces.tsv`), dyed white (dye
/// colour 12).
fn stormforged() -> eden_client::CharacterCard {
    let dye = eden_client::PieceDye {
        color: 12,
        material: 1,
    };
    eden_client::CharacterCard {
        name: eden_client::CharacterName::new("Stand In".to_owned()),
        error: 0,
        last_outpost: 0,
        campaign: 0,
        level: 20,
        is_pvp: false,
        helm_shown: true,
        has_guild: false,
        primary_profession: 6,
        secondary_profession: 0,
        // Female (bit 0), profession 6 at bits 20..23, the rest a face.
        appearance_word: 1 | (2 << 1) | (1 << 5) | (3 << 10) | (2 << 15) | (6 << 20) | (4 << 24),
        worn: vec![476, 477, 478, 479],
        dye: vec![dye; 4],
        beta_modes: eden_client::qol::beta_modes::BetaModes::NONE,
    }
}

/// The stand-in's part list is its idle's (cloth
/// included; it wears none), and its `DX9S` (technique) parts, the skirt
/// and belt, are geosets, not cloth pieces.
#[test]
#[ignore = "needs the 4.2 GB retail Gw.dat"]
fn the_stand_ins_technique_parts_are_geosets_not_cloth() {
    let Some(dat) = std::env::var_os("EDEN_GAME_DAT") else {
        println!("SKIPPED -- NOT A PASS: EDEN_GAME_DAT unset");
        return;
    };
    let loader = eden_client::PregameLoader::open_legacy_archive(std::path::Path::new(&dat))
        .expect("the archive");
    let card = stormforged();
    let geometry = loader.character(Some(&card)).expect("decodes");
    let idle = loader.character_idle(Some(&card), 0).expect("an idle");
    assert_eq!(
        geometry.len(),
        idle.drawn_len(),
        "one part list, cloth included"
    );
    let cloth = idle.cloth_parts();
    let technique: Vec<usize> = (0..geometry.len())
        .filter(|&i| geometry.part_dx9s(i).is_some())
        .collect();
    println!("cloth parts {cloth:?}, technique parts {technique:?}");
    assert!(!technique.is_empty(), "the skirt and belt draw a technique");
    assert!(
        technique.iter().all(|i| !cloth.contains(i)),
        "the technique parts are geosets"
    );
}

/// **a pregame character's parts draw their stage
/// programs**, as a world agent's do (`StageMapper::apply_composited`),
/// so a metal's shine layer (stage 1, `MODULATEALPHA_ADDCOLOR` of a
/// sphere-mapped texture) reaches the picture; and the textures those
/// programs name are decoded with the character. The stand-in's metal
/// pieces carry the shine (texture 39754).
///
/// Fails when the parts draw their base texture alone: 0 staged, and 39754 not
/// decoded.
#[test]
#[ignore = "needs the 4.2 GB retail Gw.dat and a Vulkan device"]
fn the_pregame_characters_parts_draw_their_stage_programs() {
    let Some(dat) = std::env::var_os("EDEN_GAME_DAT") else {
        assert!(
            std::env::var_os("EDEN_REQUIRE_GAME_DAT").is_none(),
            "EDEN_REQUIRE_GAME_DAT is set and EDEN_GAME_DAT is not"
        );
        println!("SKIPPED -- NOT A PASS: set EDEN_GAME_DAT to a copy of the retail archive");
        return;
    };
    let loader = eden_client::PregameLoader::open_legacy_archive(std::path::Path::new(&dat))
        .expect("the archive opens");
    let geometry = loader.character(Some(&stormforged())).expect("decodes");
    let Some(mut shot) = eden_mapdraw::gpu_test::or_skip("the pregame character", || {
        eden_render::offscreen_map::OffscreenMap::headless(
            [64, 64],
            eden_render::SceneCamera {
                up: super::GAME_UP,
                axis: super::VIEW_AXIS,
                fov_y_radians: super::FOV_Y_RADIANS,
            },
            rig_uniform(),
        )
    }) else {
        return;
    };
    let shine = 39_754;
    assert!(
        geometry.textures().iter().any(|t| t.file_id() == shine),
        "the shine texture decodes with the character"
    );
    let (atlases, uploaded) =
        super::upload_character_textures(shot.scene(), &geometry).expect("uploads");
    super::load_character_parts_with_ids(
        shot.scene(),
        &geometry,
        (&atlases, &uploaded),
        ([0.0; 3], 1.0),
        true,
    )
    .expect("it loads");
    let program = |i| geometry.part_stages(i, true).and_then(Result::ok);
    let expected = (0..geometry.len())
        .filter(|&i| program(i).is_some())
        .count();
    let with_shine = (0..geometry.len())
        .filter_map(program)
        .filter(|p| p.textures.contains(&Some(shine)))
        .count();
    let staged = shot.scene().staged_parts(super::Subject::Character);
    println!(
        "stand-in: {} parts, {expected} with a program ({with_shine} with the shine), {staged} staged",
        geometry.len()
    );
    assert!(with_shine > 0, "the metal carries its shine layer");
    assert_eq!(staged, expected);
}
