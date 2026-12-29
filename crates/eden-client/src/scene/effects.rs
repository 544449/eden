//! The pregame scene's particle clouds (the torch
//! and bonfire flames) and cloth (the banners).
//!
//! The scene's models are drawn by [`crate::scene::geometry`] as geometry
//! only: its decode keeps no rig, so a model's cloth pieces and particle clouds
//! never left the file. The client animates every drawn model each frame, which
//! runs the model's emitters and cloth. Eden places those as the map's props
//! are placed ([`PropEffects`], driven by `eden-cli` `prop_clock`): one
//! placement per drawn model, at the origin.
//!
//! **The wind** (set the same way by every chapter): a clock of its own, `a =
//! sin(2.223 t)`, `b = sin(3.223 t + 0.1243123)`, force `(a, b, 0) / |(a, b)| ×
//! 5.6`. That is [`crate::map_content::wind`]'s formula with blend 1 and force 5.6
//! ([`chapter_wind`]). The force is global and persists; Eden sets it every
//! frame in all four chapters, the same value.
//!
//! **Not here:** the birds (they are [`crate::scene::birds`], posed through the
//! scene's [`crate::props::animation::PropAnimation`]) and the `Prop` models
//! placed at the stand point (`crate::scene::geometry`; lights: scaled to the
//! character, `SceneGeometry::part_takes_character_scale`).
//!
//! **Chapter 4's breath**: `301072`'s cloud is re-placed on
//! the character's `0x9a20` point when a character is set
//! ([`place_breath`]).

use eden_assets::map::sky::WindRecord;
use eden_assets::model::PoseMatrix;
use eden_assets::model::billboard::scale_vector_hq3;
use eden_assets::pregame::Chapter;
use eden_store::AssetSource;

use crate::map_content::wind::MapWind;
use crate::props::effects::{PlacedEffect, PropEffects};
use crate::scene::geometry::{ScenePolicy, model_role, not_drawn};

/// The wind force in every chapter.
pub const CHAPTER_WIND_FORCE: f32 = 5.6;

/// The chapter's wind: one formula for all four (module docs).
#[must_use]
pub fn chapter_wind(chapter_pref: u32) -> MapWind {
    match Chapter::from_pref_value(chapter_pref) {
        Chapter::Prophecies | Chapter::Factions | Chapter::Nightfall | Chapter::EyeOfTheNorth => {
            MapWind::new(Some(WindRecord {
                // `d = (1, 0, 0)`.
                azimuth: 0.0,
                elevation: 0.0,
                blend: 1.0,
                force: CHAPTER_WIND_FORCE,
            }))
        }
    }
}

/// The distinct models `chapter_pref` draws at the origin under `policy`,
/// in draw order: the draw list's steps the policy allows whose role is
/// drawn geometry ([`crate::scene::geometry`]'s rule).
#[must_use]
pub fn drawn_models(chapter_pref: u32, policy: ScenePolicy) -> Vec<u32> {
    let desc = crate::scene::pregame_scene(chapter_pref);
    let mut out: Vec<u32> = Vec::new();
    for step in desc.draw.steps() {
        if !policy.allows(step.condition)
            || not_drawn(model_role(&desc, step.file_id)).is_some()
            || out.contains(&step.file_id)
        {
            continue;
        }
        out.push(step.file_id);
    }
    out
}

/// The clouds, lightning and cloth of `chapter_pref`'s drawn models, each
/// placed once at the origin, in the chapter's wind.
#[must_use]
pub fn load_scene_effects(
    source: &dyn AssetSource,
    chapter_pref: u32,
    policy: ScenePolicy,
) -> PropEffects {
    let placed: Vec<PlacedEffect> = drawn_models(chapter_pref, policy)
        .into_iter()
        .enumerate()
        .map(|(prop_index, model_id)| PlacedEffect {
            model_id,
            prop_index,
            root: PoseMatrix::IDENTITY,
            keep: None,
            chunk: None,
        })
        .collect();
    // The client animates each scene model by the frame's `dt`.
    PropEffects::load(source, &placed, chapter_wind(chapter_pref)).with_steady_clock()
}

/// Chapter 4's breath: one particle cloud and no geoset.
pub const BREATH_MODEL: u32 = 301_072;

/// The character's model point the breath sits on
/// (an action point).
pub const BREATH_POINT: u32 = 0x9a20;

/// The breath's position when the character has no
/// [`BREATH_POINT`]: `(0, 0, -60)`.
const BREATH_DEFAULT_AT: [f32; 3] = [0.0, 0.0, -60.0];

/// Its direction then: `(0, 1, 0)`.
const BREATH_DEFAULT_DIR: [f32; 3] = [0.0, 1.0, 0.0];

/// The effect instance (its `prop_index` in
/// [`load_scene_effects`]) that `chapter_pref` attaches to the character's
/// breath point, or `None` (only Chapter 4 has one).
#[must_use]
pub fn breath_prop(chapter_pref: u32, policy: ScenePolicy) -> Option<usize> {
    if Chapter::from_pref_value(chapter_pref) != Chapter::EyeOfTheNorth {
        return None;
    }
    drawn_models(chapter_pref, policy)
        .iter()
        .position(|&id| id == BREATH_MODEL)
}

/// The breath's world matrix for `character` standing at `at`
/// scaled by `scale`.
///
/// The client places it once per character set, so the breath does not follow the
/// head after that. It takes the character model's action point `0x9a20`'s first
/// position and direction, or `(0, 0, -60)` and `(0, 1, 0)` when the character has
/// none. It flattens each direction (`z = 0`) and normalises it
/// ([`scale_vector_hq3`], so a vertical one becomes the zero vector, which
/// placement replaces with its default basis); there is no scale. The default
/// direction is used as it is.
///
/// Assumed: the point is in world space (the char model stands at the
/// placement, and the breath is a scene model at the origin), and the pose it
/// is read in is the rest pose Eden poses the character's points in. Eden
/// places the character by a translation and a uniform scale only (facing
/// `+Y`), so the world point is `at + scale · p` and the direction is the
/// model's.
#[must_use]
pub fn breath_root(character: &crate::CharacterGeometry, at: [f32; 3], scale: f32) -> PoseMatrix {
    let (position, direction) = match character.action_point(BREATH_POINT) {
        Some(p) => (
            [
                at[0] + scale * p[0],
                at[1] + scale * p[1],
                at[2] + scale * p[2],
            ],
            character
                .action_point_direction(BREATH_POINT)
                .map_or(BREATH_DEFAULT_DIR, |d| scale_vector_hq3([d[0], d[1], 0.0])),
        ),
        None => (BREATH_DEFAULT_AT, BREATH_DEFAULT_DIR),
    };
    PoseMatrix {
        rows: eden_compat::pick::geoset::prop_world(
            position,
            direction,
            eden_compat::pick::geoset::DEFAULT_UP,
            1.0,
        ),
    }
}

/// Re-places Chapter 4's breath on `character` (standing at
/// `at`, scaled by `scale`) in `effects`, the chapter's
/// [`load_scene_effects`]. Returns how many instances moved (0 on another
/// chapter).
pub fn place_breath(
    effects: &mut PropEffects,
    chapter_pref: u32,
    character: &crate::CharacterGeometry,
    at: [f32; 3],
    scale: f32,
) -> usize {
    breath_prop(chapter_pref, ScenePolicy::default()).map_or(0, |prop| {
        effects.set_root(prop, breath_root(character, at, scale))
    })
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::scene::CHAPTER_PREFS;

    /// Chapter 4 under the default policy: its drawn models in draw order, one
    /// detail arm, no `Prop`; its wind blows at 5.6. Fails on: Both detail
    /// arms, the stand-point prop placed at the origin.
    #[test]
    fn chapter_four_places_its_drawn_models_in_its_wind() {
        let ch4 = CHAPTER_PREFS[3];
        assert_eq!(
            drawn_models(ch4, ScenePolicy::default()),
            [
                301_007, 229_360, 301_016, 301_026, 300_851, 301_072, 301_069
            ]
        );
        let mut wind = chapter_wind(ch4);
        let f = wind.advance(0.5);
        assert!(((f[0] * f[0] + f[1] * f[1]).sqrt() - CHAPTER_WIND_FORCE).abs() < 1e-4);
        assert!(f[2].abs() < 1e-6);
    }

    /// Chapter 4's breath lands on the character's `0x9a20`
    /// point, placed and scaled as the character, facing the point's
    /// normalised direction; with no point it takes
    /// `(0, 0, -60)` facing `+Y`. Only Chapter 4 has a breath.
    ///
    /// Fails on the point left in model space (not moved to the stand), the
    /// scale dropped, the direction unnormalised, or a breath on another
    /// chapter.
    #[test]
    fn the_breath_sits_on_the_characters_head_point() {
        let at = [10.0, 20.0, -1000.0];
        let head = crate::CharacterGeometry::with_action_point(
            BREATH_POINT,
            [1.0, 2.0, -60.0],
            [0.0, 2.0, 0.0],
        );
        let root = breath_root(&head, at, 1.5);
        let [r0, r1, r2] = root.rows;
        assert_eq!([r0[3], r1[3], r2[3]], [11.5, 23.0, -1090.0]);
        let unscaled = r0[0] * r0[0] + r1[0] * r1[0] + r2[0] * r2[0];
        assert!((unscaled - 1.0).abs() < 1e-6, "no scale on the breath");
        let none = breath_root(&crate::CharacterGeometry::default(), at, 1.5);
        let [n0, n1, n2] = none.rows;
        assert_eq!([n0[3], n1[3], n2[3]], BREATH_DEFAULT_AT);
        assert_eq!(
            breath_prop(CHAPTER_PREFS[3], ScenePolicy::default()),
            Some(5)
        );
        for &chapter in &CHAPTER_PREFS[..3] {
            assert_eq!(breath_prop(chapter, ScenePolicy::default()), None);
        }
    }

    /// The breath's direction is flattened (`z = 0`) before it is normalised:
    /// `(3, 4, 5)` faces `(0.6, 0.8, 0)`; a vertical one becomes the zero
    /// vector, so the default basis (facing `+Y`) is taken.
    #[test]
    fn the_breath_direction_is_flattened_then_normalised() {
        let point = |direction| {
            let head = crate::CharacterGeometry::with_action_point(
                BREATH_POINT,
                [0.0, 0.0, -60.0],
                direction,
            );
            let [_, forward, _] = breath_root(&head, [0.0; 3], 1.0).rows;
            [forward[0], forward[1], forward[2]]
        };
        assert_eq!(point([3.0, 4.0, 5.0]), [-0.6, 0.8, 0.0]);
        let upright = breath_root(&crate::CharacterGeometry::default(), [0.0; 3], 1.0).rows;
        let [_, forward, _] = upright;
        assert_eq!(point([0.0, 0.0, 1.0]), [forward[0], forward[1], forward[2]]);
    }

    /// **The scene's effects step unjittered**: `load_scene_effects` (here over
    /// an empty source, so no model loads) hands back effects whose every
    /// instance steps by the frame's own `dt`, on every frame the map props'
    /// jitter table covers. Fails on `load_scene_effects` without
    /// `with_steady_clock` (the jittered map step on frames 1-6).
    #[test]
    fn the_scene_effects_step_by_the_frame_dt() {
        use crate::geometry::tests::FakeSource;
        use eden_particles::clock::seconds_to_ticks;
        let dt = 1.0 / 60.0;
        let plain = i32::try_from(seconds_to_ticks(dt)).expect("a frame's ticks");
        for &chapter in &CHAPTER_PREFS {
            let effects =
                load_scene_effects(&FakeSource::default(), chapter, ScenePolicy::default());
            for frame in 0..7_u64 {
                assert_eq!(
                    effects.ticks(dt, frame, 0),
                    plain,
                    "chapter {chapter} frame {frame}"
                );
            }
        }
    }

    /// **Chapters 1 and 3 blow Chapters 2 and 4's wind**
    /// (the same sines, phase and 5.6). Each chapter's force, stepped by uneven
    /// `dt`s from its own zero, equals Chapter 4's at every step and is 5.6
    /// long. Fails when Chapters 1 and 3 have no wind (zero force, `blows`
    /// false), or a different force or phase for either.
    #[test]
    fn every_chapter_blows_the_same_wind() {
        let mut reference = chapter_wind(CHAPTER_PREFS[3]);
        let mut others: Vec<MapWind> = CHAPTER_PREFS[..3]
            .iter()
            .map(|&c| chapter_wind(c))
            .collect();
        for dt in [0.016_f32, 0.25, 0.4, 1.3, 0.033] {
            let want = reference.advance(dt);
            for (i, wind) in others.iter_mut().enumerate() {
                assert!(wind.blows(), "chapter {} has no wind", i + 1);
                let got = wind.advance(dt);
                assert_eq!(got, want, "chapter {} at dt {dt}", i + 1);
                let len = (got[0] * got[0] + got[1] * got[1]).sqrt();
                assert!((len - CHAPTER_WIND_FORCE).abs() < 1e-4, "{len}");
            }
        }
    }
}
