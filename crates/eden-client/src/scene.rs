//! The pregame scene description, forwarded to a crate that may not name it.
//!
//! `eden-assets`' `pregame` module holds the client's pregame scene as `const`
//! data: the ordered model list per chapter, the light zones, the haze, the
//! water and the camera track. It is *asset semantics*, so `eden-cli` may not
//! name it — the same boundary [`crate::geometry`] already works around for
//! `MeshDesc`, and the crate boundaries give it the same answer.
//!
//! So this module is **one function**. `eden-cli` writes
//!
//! ```ignore
//! let scene = eden_client::pregame_scene(eden_client::DEFAULT_CHAPTER_PREF);
//! ```
//!
//! and then reads `scene.lights`, `scene.draw`, `scene.haze` by **field
//! access**, naming nothing. There is no wrapper type here and there must not
//! be one: a wrapper would have to restate every field, and the copy would
//! drift from the source.
//!
//! # Three things this function does NOT let a caller get wrong
//!
//! Recorded here because each is a mistake that compiles, and the caller is on
//! the other side of a boundary that cannot warn it:
//!
//! 1. **There are three light zones and two of them are not the same light.**
//!    The environment key and the character rig's cool key share colour
//!    `(134, 164, 209)` and intensity **exactly**, and are still two different
//!    lights — different zone and *direction*, and
//!    only the rig is scaled by `SceneDesc::character_rig_base`. `SceneDesc`
//!    carries the environment's lights and **not** the rig, so a caller that
//!    treats `scene.lights` as the whole lighting model is missing the rig
//!    rather than holding a duplicate. `eden-assets` has a test named
//!    `the_environment_key_is_not_the_character_rig_key` that exists to stop
//!    the merge; nothing here undoes it.
//! 2. **`scene.draw`'s order is the algorithm.** The client draws the models
//!    in it, with no sort and no sky-first rule. A caller that reorders has
//!    changed the picture.
//!    `DrawOrder::Unlisted` is an honest gap and falls back to `scene.models`
//!    order; it is not permission to sort. All four chapters have an order, so
//!    nothing shipped takes that fallback.
//! 3. **The haze range and the light directions are game world-space floats.**
//!    The composition root may name the game's world as data. It
//!    may not convert it: *if `eden-cli` ever needs a depth range or
//!    a Y-flip, the conversion has leaked, and that is the defect.*
//!
//! Every constant is `eden-assets`' own; this module holds no number but the pref default below,
//! and that one is stated rather than chosen.
//!
//! # The scene's parts
//!
//! [`geometry`] decodes the chapter's models into owned bytes a surface can upload, [`placement`]
//! says where the character stands, [`camera`] is Chapter 1's director camera, [`light_anim`]
//! animates the models' lights each frame, [`effects`] runs the flames' particle clouds and the
//! banners' cloth, [`birds`] flies the ten birds, and [`water`] is Chapters 2 and 3's water.

pub mod birds;
pub mod camera;
pub mod effects;
pub mod geometry;
pub mod light_anim;
pub mod placement;
pub mod water;

/// The pref value 43 a fresh install reads: Chapter 1.
///
/// **Not a chosen default.** Only the options window writes the preference, so
/// an install where nobody has picked a chapter reads `0`, and
/// `Chapter::from_pref_value(0)` is Prophecies. A caller that has a *stored*
/// value passes that instead; this constant is for the caller that has none,
/// and it exists so the zero is explained at its one definition rather than
/// typed as a literal at each call site.
pub const DEFAULT_CHAPTER_PREF: u32 = 0;

/// Every pref value 43 that names a chapter, in chapter order.
///
/// **A citation, not a copy.** `eden-assets` owns the mapping and every entry
/// here is `Chapter::…::pref_value` evaluated in a `const`, so the numbers
/// cannot drift from the ones [`pregame_scene`] dispatches on — which is the
/// two-copies-of-one-fact defect this list would otherwise be, since the caller
/// that needs it is `eden-cli` and `eden-cli` may not name `Chapter`.
///
/// It exists because a surface offering a *choice* of chapter needs the legal
/// values, and [`DEFAULT_CHAPTER_PREF`] answers only *"which one when nobody
/// chose"*. Values outside this list are not refused anywhere —
/// `Chapter::from_pref_value` saturates at Chapter 4, matching the client — so
/// a caller that offers something else draws Chapter 4 while saying otherwise.
pub const CHAPTER_PREFS: [u32; 4] = [
    eden_assets::pregame::Chapter::Prophecies.pref_value(),
    eden_assets::pregame::Chapter::Factions.pref_value(),
    eden_assets::pregame::Chapter::Nightfall.pref_value(),
    eden_assets::pregame::Chapter::EyeOfTheNorth.pref_value(),
];

/// The complete pregame scene for the chapter `chapter_pref` selects.
///
/// `chapter_pref` is a stored pref value 43, or [`DEFAULT_CHAPTER_PREF`] when
/// nothing has been stored. Out-of-range values saturate at Chapter 4, matching
/// the client, which draws Eye of the North for them; its own options never
/// store such a value.
///
/// Total: there is no failure mode. The data is `const`, so this reaches no
/// archive, no container and no IO, and it is callable before anything has been
/// provisioned.
#[must_use]
pub const fn pregame_scene(chapter_pref: u32) -> eden_assets::pregame::SceneDesc {
    eden_assets::pregame::Chapter::from_pref_value(chapter_pref).scene()
}

/// The factor the chapter scales `file_id`'s model animate `dt` by
/// (`DrawStep::time_scale`, the first step naming it; `1.0` for a model no
/// step names). Only Chapter 1's sky 386743 differs: it animates by
/// `dt * 0.05`. The global model clock is not scaled.
#[must_use]
pub fn pregame_time_scale(chapter_pref: u32, file_id: u32) -> f32 {
    pregame_scene(chapter_pref)
        .draw
        .steps()
        .iter()
        .find(|step| step.file_id == file_id)
        .map_or(1.0, |step| step.time_scale)
}

/// The chapter's haze as a scene's fog, `(fog_params, colour RGB)`: the
/// pair a map's environment hands `Scene::set_fog` (`map_content::sky::MapSky`), from
/// the chapter's haze and haze height (`eden_assets::pregame::Haze::record`).
/// The colour is also what Chapters 2 to 4 clear to.
#[must_use]
pub fn pregame_fog(chapter_pref: u32) -> ([f32; 4], [f32; 3]) {
    let haze = pregame_scene(chapter_pref).haze.record();
    (haze.fog_params(), crate::map_content::sky::haze_rgb(haze))
}

/// The grey of the post-off bloom quad the client draws over the pregame
/// backdrop and character on `chapter_pref`: the chapter's
/// bloom `(bloom, 1)` (`SceneDesc::post_bloom`) through
/// [`crate::map_content::sky::post_grey`], halved. Chapter 1 138, Chapters 2 to 4 143.
#[must_use]
pub fn pregame_post_grey(chapter_pref: u32) -> Option<u8> {
    crate::map_content::sky::post_grey(pregame_scene(chapter_pref).post_bloom, true)
}

/// The chapter's one **global-zone** directional, `(rgb, direction)`: `rgb`
/// the stored `colour * intensity / 255` in RGB, `direction` the unit
/// direction it travels ([`Pass::SURVIVING`](eden_assets::pregame::Pass::SURVIVING)).
/// It lights the backdrop, with the chapter's ambient and the models' omni lights; on
/// Chapters 3 and 4 it never reaches the character, whose zone excludes the
/// default zone ([`pregame_character_zone`]).
///
/// Every chapter creates exactly one (`eden_assets::pregame`'s
/// `LightZone::Global`); `None` is unreachable on retail data.
#[must_use]
pub fn pregame_backdrop_light(chapter_pref: u32) -> Option<([f32; 3], [f32; 3])> {
    use eden_assets::pregame::{LightZone, Pass};
    pregame_scene(chapter_pref)
        .lights_in(LightZone::Global)
        .next()
        .map(|l| (l.rgb(), l.unit_direction(Pass::SURVIVING)))
}

/// The pregame character's own light zone, `(lights, ambient, mod2x)`:
/// each light `(rgb, direction)` with `rgb` the stored `colour * intensity /
/// 255` in RGB and `direction` the unit direction it travels; `ambient` the
/// zone's ambients summed, RGB; `mod2x` the chapter's mod2x latch
/// (`SceneDesc::mod2x`).
pub type PregameCharacterZone = (Vec<([f32; 3], [f32; 3])>, [f32; 3], bool);

/// The light zone the client lights the pregame **character** with on
/// `chapter_pref`, or `None` for Chapters 1 and 2, which light it with the
/// character doll's zone (`eden_render::light::KEY` / `FILL`).
///
/// Chapters 3 and 4 light the character with their own zone
/// (`eden_assets::pregame::LightZone::Environment`), which excludes the default
/// zone: these lights are the whole of the character's light. The direction is
/// [`Pass::SURVIVING`](eden_assets::pregame::Pass::SURVIVING)'s; the two passes
/// agree on these chapters.
#[must_use]
pub fn pregame_character_zone(chapter_pref: u32) -> Option<PregameCharacterZone> {
    use eden_assets::pregame::{LightZone, Pass};
    let scene = pregame_scene(chapter_pref);
    let lights: Vec<_> = scene
        .lights_in(LightZone::Environment)
        .map(|l| (l.rgb(), l.unit_direction(Pass::SURVIVING)))
        .collect();
    if lights.is_empty() {
        return None;
    }
    let ambient = scene
        .lights_in(LightZone::Environment)
        .filter_map(|l| l.ambient)
        .fold([0.0; 3], |sum, a| {
            let rgb = a.rgb();
            [sum[0] + rgb[0], sum[1] + rgb[1], sum[2] + rgb[2]]
        });
    Some((lights, ambient, scene.mod2x()))
}

#[cfg(test)]
mod tests {
    use super::{
        CHAPTER_PREFS, DEFAULT_CHAPTER_PREF, pregame_backdrop_light, pregame_character_zone,
        pregame_fog, pregame_post_grey, pregame_scene,
    };
    use eden_assets::pregame::Chapter;

    /// **Only Chapter 1's sky runs at a scaled `dt`**: 386743 at
    /// `0.05`, Chapter 1's backdrop at 1, every Chapter 4 model at 1, an id no
    /// step names at 1. Fails when `pregame_time_scale` returns 1 (the field
    /// unread), or a step's scale is read from the wrong step.
    #[test]
    fn only_chapter_ones_sky_runs_at_a_scaled_dt() {
        use super::pregame_time_scale;
        assert!((pregame_time_scale(CHAPTER_PREFS[0], 386_743) - 0.05).abs() < f32::EPSILON);
        assert!((pregame_time_scale(CHAPTER_PREFS[0], 386_733) - 1.0).abs() < f32::EPSILON);
        for step in pregame_scene(CHAPTER_PREFS[3]).draw.steps() {
            assert!(
                (pregame_time_scale(CHAPTER_PREFS[3], step.file_id) - 1.0).abs() < f32::EPSILON
            );
        }
        assert!((pregame_time_scale(CHAPTER_PREFS[0], 1) - 1.0).abs() < f32::EPSILON);
    }

    /// **Chapter 4's haze is the client's navy fog, depth and height.**
    /// The haze is `(0xff111523, 1190, 13503)` with height `(4999, 5000)`. The
    /// colour word is B, G, R, so RGB `(17, 21, 35)`; the depth pair is `f =
    /// z * -1/12313 + 13503/12313`; the height band is `bottom 4999`, `top 5000`,
    /// so `d = 1` and `zw = (1, 5000)`.
    ///
    /// Fails on the colour read R, G, B (brown `(35, 21, 17)`); the heights not
    /// negated into the map record's terms (the band disarmed: `zw = (0, 0)`);
    /// a haze multiplier applied.
    #[test]
    fn chapter_four_fogs_navy_with_its_height_band() {
        let (params, colour) = pregame_fog(Chapter::EyeOfTheNorth.pref_value());
        let want = [17.0 / 255.0, 21.0 / 255.0, 35.0 / 255.0];
        for (got, want) in colour.into_iter().zip(want) {
            assert!((got - want).abs() < 1e-6, "{colour:?}");
        }
        let span = 13_503.0_f32 - 1190.0;
        let expected = [-1.0 / span, 13_503.0 / span, 1.0, 5000.0];
        for (got, want) in params.into_iter().zip(expected) {
            assert!((got - want).abs() < 1e-6, "{params:?} vs {expected:?}");
        }
    }

    /// **Chapter 4's character is lit by its own zone**: RGB `(183, 146, 87)`
    /// at 0.553554 travelling `(-0.263, -0.802, -0.177)` (normalised), RGB
    /// `(80, 73, 70)` at 0.6182184 on the scene's `(0.519, 0.809, 0.275)`,
    /// ambient RGB `(43, 85, 139)` at 0.503504; mod2x on. Chapters 1 and 2 have
    /// no zone of their own.
    ///
    /// Fails on the colours read R, G, B (the warm key turns blue); the global
    /// light or its ambient joined to the zone; the direction left at its
    /// stored length 0.862; mod2x off; a zone invented for Chapters 1 and 2.
    #[test]
    fn chapter_four_lights_its_character_with_its_own_zone() {
        let close = |got: [f32; 3], want: [f32; 3]| {
            got.into_iter().zip(want).all(|(g, w)| (g - w).abs() < 1e-5)
        };
        let (lights, ambient, mod2x) =
            pregame_character_zone(Chapter::EyeOfTheNorth.pref_value()).expect("Chapter 4's zone");
        assert!(mod2x);
        assert_eq!(lights.len(), 2);
        let scaled = |rgb: [f32; 3], k: f32| rgb.map(|c| c * k / 255.0);
        assert!(
            close(lights[0].0, scaled([183.0, 146.0, 87.0], 0.553_554)),
            "{lights:?}"
        );
        let length = 0.862_314_f32;
        let dir = [-0.263_263, -0.801_802, -0.177_177].map(|v: f32| v / length);
        assert!(close(lights[0].1, dir), "{lights:?}");
        assert!(
            close(lights[1].0, scaled([80.0, 73.0, 70.0], 0.618_218_4)),
            "{lights:?}"
        );
        assert!(
            close(lights[1].1, [0.519_512, 0.809_092, 0.274_730]),
            "{lights:?}"
        );
        assert!(
            close(ambient, scaled([43.0, 85.0, 139.0], 0.503_504)),
            "{ambient:?}"
        );
        for chapter in [Chapter::Prophecies, Chapter::Factions] {
            assert!(pregame_character_zone(chapter.pref_value()).is_none());
        }
        let (_, _, ch3_mod2x) =
            pregame_character_zone(Chapter::Nightfall.pref_value()).expect("Chapter 3's zone");
        assert!(ch3_mod2x);
    }

    /// **Chapter 4's backdrop is lit by its global light**: RGB `(80, 73,
    /// 70)` at 0.8, travelling `(0.519, 0.809, 0.275)`.
    ///
    /// Fails on the colour read R, G, B (`(70, 73, 80)`, a blue cast); the
    /// character zone's light taken instead; the direction un-normalised.
    #[test]
    fn chapter_four_lights_its_backdrop_with_its_global_light() {
        let (rgb, dir) =
            pregame_backdrop_light(Chapter::EyeOfTheNorth.pref_value()).expect("Chapter 4's");
        let want = [80.0_f32, 73.0, 70.0].map(|c| c * 0.8 / 255.0);
        assert!(
            rgb.into_iter().zip(want).all(|(g, w)| (g - w).abs() < 1e-5),
            "{rgb:?}"
        );
        let unit = [0.519_512_f32, 0.809_092, 0.274_730];
        assert!(
            dir.into_iter().zip(unit).all(|(g, w)| (g - w).abs() < 1e-5),
            "{dir:?}"
        );
        for chapter in Chapter::ALL {
            assert!(
                pregame_backdrop_light(chapter.pref_value()).is_some(),
                "{chapter:?}"
            );
        }
    }

    /// **Each chapter's post-off quad is its bloom `(b, 1)` grey** (0.337, 0.48,
    /// 0.5, 0.5, all halved): `floor(b * 0.125 * 255 + 128)` = 138, 143, 143, 143.
    ///
    /// Fails on the unhalved scale (148, 158, 159, 159); a chapter without a
    /// quad; Chapter 1 given Chapter 4's amount.
    #[test]
    fn each_chapter_draws_its_own_post_grey() {
        let greys: Vec<_> = Chapter::ALL
            .iter()
            .map(|c| pregame_post_grey(c.pref_value()))
            .collect();
        assert_eq!(greys, [Some(138), Some(143), Some(143), Some(143)]);
    }

    /// **The offered list and the dispatch agree, and every entry is
    /// distinct.**
    ///
    /// The list a chooser puts on the screen is the one thing that decides
    /// which chapter a user can reach, and it is separated from
    /// [`Chapter::from_pref_value`] by a crate boundary the caller cannot see
    /// across.
    ///
    /// Fails on a pref value that saturates rather than selecting — a fifth
    /// entry, or a typed literal that drifted from `pref_value` — which would
    /// put a row on the screen that silently draws Chapter 4. Two entries
    /// collapsing to one chapter, which is a chooser with a row that does
    /// nothing. A list that omits a chapter, which is a chapter no user can
    /// reach; or a `DEFAULT_CHAPTER_PREF` that is not Chapter 1.
    #[test]
    fn every_offered_pref_selects_its_own_chapter_and_all_four_are_offered() {
        assert_eq!(CHAPTER_PREFS.len(), Chapter::ALL.len());
        for (pref, chapter) in CHAPTER_PREFS.into_iter().zip(Chapter::ALL) {
            assert_eq!(pref, chapter.pref_value());
            assert_eq!(
                pregame_scene(pref).chapter,
                chapter,
                "pref {pref} does not select the chapter it is offered as"
            );
        }
        assert!(
            CHAPTER_PREFS.contains(&DEFAULT_CHAPTER_PREF),
            "the chapter a fresh install draws must be reachable from the list"
        );
        assert_eq!(
            pregame_scene(DEFAULT_CHAPTER_PREF).chapter,
            Chapter::Prophecies
        );
    }
}
