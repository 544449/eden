//! The four chapters' scene data: the models each chapter's load creates and
//! their order, the per-frame draw list, the lights, haze, water, camera and
//! bloom.
//!
//! The values are the client's own scene data.
//!
//! Data only. Every type used here is declared in [`super`]. The model roles
//! are Eden's reading of what each model is for, from where the draw list
//! uses it.

use super::{
    Ambient, Chapter, DrawCondition, DrawList, DrawOrder, DrawStep, Haze, LightZone, ModelRole,
    PREGAME_FOV_Y_RADIANS, SceneCamera, SceneDesc, SceneLight, SceneModel, Water,
};

use DrawCondition::{CharacterPresent, DetailHigh, DetailLow, RenderCapability6};
use ModelRole::{
    Backdrop, BirdInstance, BirdRig, CameraTrack, Prop, SlowSky, StandPoints, Unspecified,
};

/// One model the load creates once.
const fn model(file_id: u32, create_flags: u32, role: ModelRole) -> SceneModel {
    SceneModel::new(file_id, create_flags, 1, role)
}

/// The ten birds, created last: instances of the bird rig's file.
const fn birds(file_id: u32, create_flags: u32) -> SceneModel {
    SceneModel::new(file_id, create_flags, 10, BirdInstance)
}

/// One plain draw step: one instance, no flag, full time.
const fn draw(file_id: u32) -> DrawStep {
    DrawStep::new(file_id, 1, 0, 1.0)
}

/// A draw step on the overlay list, only under render capability 6.
const fn overlay(file_id: u32) -> DrawStep {
    draw(file_id).on(DrawList::Overlay).when(RenderCapability6)
}

/// A light whose load and activate directions are the same.
const fn light(
    zone: LightZone,
    colour: [u8; 3],
    intensity: f32,
    ambient: Option<Ambient>,
    direction: [f32; 3],
) -> SceneLight {
    SceneLight {
        zone,
        colour,
        intensity,
        ambient,
        direction_on_load: direction,
        direction,
    }
}

/// The water pair Chapters 2 and 3 load, with the perturb set on.
const CHAPTER_WATER: Water = Water::new(154_525, 157_020, true);

/// The haze heights every chapter sets.
const HAZE_HEIGHTS: (f32, f32) = (4999.0, 5000.0);

/// A chapter's haze from its colour and range.
const fn haze(colour: [u8; 4], near: f32, far: f32) -> Haze {
    Haze::new(colour, near, far, HAZE_HEIGHTS.0, HAZE_HEIGHTS.1)
}

// ---------------------------------------------------------------------------
// Chapter 1 -- Prophecies.
// ---------------------------------------------------------------------------

/// Chapter 1's light angles in degrees, `(A, B)`. The load builds the
/// direction as `(cos B cos A, sin B cos A, sin A)`, the activate as
/// `(cos A cos B, sin A cos B, sin B)`; the vectors below are those, and a
/// test recomputes them.
#[cfg(test)]
const CH1_LIGHT_ANGLES: (f64, f64) = (8.0, 314.0);

const CH1_MODELS: &[SceneModel] = &[
    model(386_733, 0xa2, Backdrop),
    model(386_736, 0xa2, BirdRig),
    model(386_737, 0xa2, CameraTrack),
    model(386_738, 0xa2, StandPoints),
    model(386_743, 0xa2, SlowSky),
    birds(386_736, 0x02),
];

const CH1_DRAW: &[DrawStep] = &[
    draw(386_733),
    DrawStep::new(386_736, 1, 8, 1.0),
    DrawStep::new(386_736, 10, 0, 1.0),
    DrawStep::new(386_743, 1, 0, 0.05),
];

const CH1_LIGHTS: &[SceneLight] = &[SceneLight {
    zone: LightZone::Global,
    colour: [134, 164, 209],
    intensity: 0.347,
    ambient: Some(Ambient::new([112, 98, 98], 1.0)),
    direction_on_load: [0.687_898, -0.712_339, 0.139_173],
    direction: [0.687_898, 0.096_668, -0.719_340],
}];

pub(super) const CH1: SceneDesc = SceneDesc {
    chapter: Chapter::Prophecies,
    models: CH1_MODELS,
    draw: DrawOrder::Listed(CH1_DRAW),
    lights: CH1_LIGHTS,
    haze: haze([42, 42, 36, 255], 0.0, 26_000.0),
    water: None,
    camera: Some(SceneCamera {
        track_model: 386_737,
        track_sequence: 0x3000_16bd,
        fov_y_radians: PREGAME_FOV_Y_RADIANS,
    }),
    character_rig_base: 1.0,
    post_bloom: 0.337,
};

// ---------------------------------------------------------------------------
// Chapter 2 -- Factions.
// ---------------------------------------------------------------------------

/// Chapter 2's light angles in degrees, `(A, B)`; both passes build
/// `(cos B cos A, sin B cos A, sin A)`.
#[cfg(test)]
const CH2_LIGHT_ANGLES: (f64, f64) = (5.913_612, 118.235_806);

const CH2_MODELS: &[SceneModel] = &[
    model(386_797, 0x22, Backdrop),
    model(164_374, 0x22, Unspecified),
    model(386_747, 0x22, Prop),
    model(164_367, 0x22, BirdRig),
    model(386_815, 0xa2, Unspecified),
    birds(164_367, 0x22),
];

const CH2_DRAW: &[DrawStep] = &[
    draw(386_797),
    // The character's ground shadow. It takes the character model's scale
    // (1 without a model), set once each time a character is set.
    draw(386_747).when(CharacterPresent),
    draw(164_374),
    DrawStep::new(164_367, 1, 8, 1.0),
    DrawStep::new(164_367, 10, 0, 1.0),
    draw(386_815).in_batch(1),
];

const CH2_LIGHTS: &[SceneLight] = &[light(
    LightZone::Global,
    [134, 164, 209],
    1.0,
    Some(Ambient::new([112, 98, 98], 1.0)),
    [-0.470_584, 0.876_320, 0.103_029],
)];

pub(super) const CH2: SceneDesc = SceneDesc {
    chapter: Chapter::Factions,
    models: CH2_MODELS,
    draw: DrawOrder::Listed(CH2_DRAW),
    lights: CH2_LIGHTS,
    haze: haze([42, 42, 36, 255], 0.0, 26_000.0),
    water: Some(CHAPTER_WATER),
    camera: None,
    character_rig_base: 1.0,
    post_bloom: 0.48,
};

// ---------------------------------------------------------------------------
// Chapter 3 -- Nightfall.
// ---------------------------------------------------------------------------

/// The key direction Chapters 3 and 4 share.
const KEY_DIRECTION: [f32; 3] = [0.519_512, 0.809_092, 0.274_730];

const CH3_MODELS: &[SceneModel] = &[
    model(164_364, 0x22, Backdrop),
    model(229_377, 0x22, Unspecified),
    model(164_374, 0x22, Unspecified),
    model(229_360, 0x22, Unspecified),
    model(229_361, 0x22, Unspecified),
    model(164_377, 0x22, Prop),
    model(164_367, 0x22, BirdRig),
    model(301_044, 0xa2, Unspecified),
    model(229_431, 0x22, Unspecified),
    birds(164_367, 0x22),
];

const CH3_DRAW: &[DrawStep] = &[
    draw(164_364),
    draw(229_377),
    draw(229_431),
    overlay(229_360),
    overlay(229_361),
    // The character's ground shadow. It takes the character model's scale
    // (1 without a model), set once each time a character is set.
    draw(164_377).when(CharacterPresent),
    draw(164_374),
    DrawStep::new(164_367, 1, 8, 1.0),
    DrawStep::new(164_367, 10, 0, 1.0),
    draw(301_044).in_batch(1),
];

const CH3_LIGHTS: &[SceneLight] = &[
    light(
        LightZone::Global,
        [210, 220, 245],
        0.8,
        Some(Ambient::new([88, 52, 98], 0.3)),
        KEY_DIRECTION,
    ),
    light(
        LightZone::Environment,
        [134, 164, 209],
        0.25,
        Some(Ambient::new([80, 80, 80], 0.79)),
        [0.155_885, -0.935_601, 0.316_783],
    ),
    light(
        LightZone::Environment,
        [210, 220, 245],
        0.4,
        None,
        KEY_DIRECTION,
    ),
];

pub(super) const CH3: SceneDesc = SceneDesc {
    chapter: Chapter::Nightfall,
    models: CH3_MODELS,
    draw: DrawOrder::Listed(CH3_DRAW),
    lights: CH3_LIGHTS,
    haze: haze([43, 22, 14, 255], 1190.0, 13_503.0),
    water: Some(CHAPTER_WATER),
    camera: None,
    character_rig_base: 0.5,
    post_bloom: 0.5,
};

// ---------------------------------------------------------------------------
// Chapter 4 -- Eye of the North.
// ---------------------------------------------------------------------------

const CH4_MODELS: &[SceneModel] = &[
    model(301_007, 0x22, Backdrop),
    model(301_072, 0x22, Unspecified),
    model(300_852, 0x22, Unspecified),
    model(300_851, 0x22, Unspecified),
    model(229_360, 0x22, Unspecified),
    model(164_377, 0x22, Prop),
    model(301_069, 0xa2, Unspecified),
    model(301_016, 0x22, Unspecified),
    model(301_026, 0x22, Unspecified),
];

const CH4_DRAW: &[DrawStep] = &[
    draw(301_007),
    overlay(229_360),
    draw(301_016),
    draw(301_026),
    draw(300_852).when(DetailLow),
    draw(300_851).when(DetailHigh),
    // The character's ground shadow. It takes the character model's scale
    // (1 without a model), set again every frame. 301072, the next step, keeps
    // its own scale.
    draw(164_377).when(CharacterPresent),
    draw(301_072).when(CharacterPresent),
    draw(301_069).in_batch(1),
];

const CH4_LIGHTS: &[SceneLight] = &[
    light(
        LightZone::Global,
        [70, 73, 80],
        0.8,
        Some(Ambient::new([99, 77, 52], 0.35)),
        KEY_DIRECTION,
    ),
    light(
        LightZone::Environment,
        [87, 146, 183],
        0.553_554,
        Some(Ambient::new([139, 85, 43], 0.503_504)),
        [-0.263_263, -0.801_802, -0.177_177],
    ),
    light(
        LightZone::Environment,
        [70, 73, 80],
        0.618_218_4,
        None,
        KEY_DIRECTION,
    ),
];

pub(super) const CH4: SceneDesc = SceneDesc {
    chapter: Chapter::EyeOfTheNorth,
    models: CH4_MODELS,
    draw: DrawOrder::Listed(CH4_DRAW),
    lights: CH4_LIGHTS,
    haze: haze([35, 21, 17, 255], 1190.0, 13_503.0),
    water: None,
    camera: None,
    character_rig_base: 0.5,
    post_bloom: 0.5,
};

#[cfg(test)]
mod tests {
    use super::super::Pass;
    use super::{CH1, CH1_LIGHT_ANGLES, CH2, CH2_LIGHT_ANGLES};

    /// `(cos B cos A, sin B cos A, sin A)`.
    fn load_direction((a, b): (f64, f64)) -> [f64; 3] {
        let (a, b) = (a.to_radians(), b.to_radians());
        [b.cos() * a.cos(), b.sin() * a.cos(), a.sin()]
    }

    /// `(cos A cos B, sin A cos B, sin B)`.
    fn activate_direction((a, b): (f64, f64)) -> [f64; 3] {
        let (a, b) = (a.to_radians(), b.to_radians());
        [a.cos() * b.cos(), a.sin() * b.cos(), b.sin()]
    }

    /// Within `2e-5`: the stated vectors and the stated angles agree to about
    /// `1e-5` (Chapter 1's activate `y`).
    fn close(stored: [f32; 3], derived: [f64; 3]) -> bool {
        stored
            .iter()
            .zip(derived)
            .all(|(&s, d)| (f64::from(s) - d).abs() < 2e-5)
    }

    /// **Chapters 1 and 2's light directions are their angles**: Chapter 1's
    /// two passes by their two formulas, Chapter 2's both by the load one.
    #[test]
    fn the_chapter_one_and_two_directions_come_from_their_angles() {
        let [ch1] = CH1.lights else {
            panic!("one Chapter 1 light")
        };
        let load = load_direction(CH1_LIGHT_ANGLES);
        let activate = activate_direction(CH1_LIGHT_ANGLES);
        assert!(close(ch1.direction_for(Pass::Load), load), "{load:?}");
        assert!(
            close(ch1.direction_for(Pass::Activate), activate),
            "{activate:?}"
        );
        let [ch2] = CH2.lights else {
            panic!("one Chapter 2 light")
        };
        let both = load_direction(CH2_LIGHT_ANGLES);
        assert!(close(ch2.direction_for(Pass::Load), both), "{both:?}");
        assert!(close(ch2.direction_for(Pass::Activate), both), "{both:?}");
    }
}
