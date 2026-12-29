#![allow(clippy::float_cmp, reason = "exact fixture values")]
use super::*;

/// A grey ambient at half intensity under a white sun at full intensity.
const LIGHT: MapTerrainLight = MapTerrainLight {
    sun_bgr: [255, 255, 255],
    sun_intensity: 1.0,
    ambient_bgr: [100, 100, 100],
    ambient_intensity: 0.5,
    sun_direction: [0.5, 0.0, 0.866],
};

fn slant() -> SunSlant {
    SunSlant::from_direction(LIGHT.sun_direction)
}

fn agent(id: u32, x: f32, viewpoint: bool) -> ShadowAgent {
    ShadowAgent {
        id,
        position: [x, 0.0, 0.0],
        plane: 0,
        camera_distance: 300.0,
        blob_radius: 20.0,
        eligible: true,
        extent: (30.0, 100.0),
        viewpoint,
    }
}

fn slot_of(draws: &[ShadowDraw], id: u32) -> Option<usize> {
    draws
        .iter()
        .find(|d| d.agent == id)
        .and_then(|d| match d.shape {
            ShadowShape::Accurate { slot, .. } => Some(slot),
            ShadowShape::Blob { .. } => None,
        })
}

#[test]
fn off_and_low_draw_blobs_and_the_levels_take_the_clients_pools() {
    assert_eq!(ShadowQuality::Off.pool(), None);
    assert_eq!(ShadowQuality::Low.pool(), None);
    assert_eq!(
        ShadowQuality::Medium.pool(),
        Some(TexPool {
            count: 1,
            side: 128
        })
    );
    assert_eq!(
        ShadowQuality::High.pool(),
        Some(TexPool {
            count: 9,
            side: 128
        })
    );
    assert_eq!(
        ShadowQuality::Ultra.pool(),
        Some(TexPool {
            count: 32,
            side: 256
        })
    );
    assert_eq!(ShadowQuality::from_pref(5), None);
    let mut shadows = AgentShadows::default();
    let draws = shadows.frame(
        ShadowQuality::Off,
        0.016,
        &[agent(1, 0.0, true)],
        (&LIGHT, slant()),
    );
    assert_eq!(draws.len(), 1, "Off still draws the blob");
    assert!(matches!(
        draws.first().map(|d| d.shape),
        Some(ShadowShape::Blob { radius }) if radius == 20.0
    ));
}

#[test]
fn the_fade_starts_at_1000_and_ends_at_the_levels_reach() {
    assert_eq!(distance_fade(ShadowQuality::High, 1000.0), 1.0);
    assert_eq!(distance_fade(ShadowQuality::High, 1250.0), 0.5);
    assert_eq!(distance_fade(ShadowQuality::Ultra, 1750.0), 0.5);
    assert_eq!(ShadowQuality::High.max_distance(), 1500.0);
    assert_eq!(ShadowQuality::Ultra.max_distance(), 2500.0);
    let mut shadows = AgentShadows::default();
    let mut far = agent(1, 0.0, false);
    far.camera_distance = 1500.0;
    assert!(
        shadows
            .frame(ShadowQuality::High, 0.016, &[far], (&LIGHT, slant()))
            .is_empty(),
        "none at the reach"
    );
}

#[test]
fn the_colour_is_the_light_ambient_takes_away() {
    // s = 0.5 + (1 - 1 * 255 / 255) = 0.5; 255 - 100 * 0.5 = 205.
    assert_eq!(shadow_strength(&LIGHT), 0.5);
    assert_eq!(shadow_colour(&LIGHT, 1.0), [205, 205, 205]);
    assert_eq!(shadow_colour(&LIGHT, 0.0), [0, 0, 0]);
    // A dark sun: s caps at 0.75.
    let dim = MapTerrainLight {
        sun_intensity: 0.0,
        ..LIGHT
    };
    assert_eq!(shadow_strength(&dim), 0.75);
    // Channels stay in R, G, B order from the B, G, R bytes.
    let tinted = MapTerrainLight {
        ambient_bgr: [0, 0, 200],
        ..LIGHT
    };
    assert_eq!(shadow_colour(&tinted, 1.0), [155, 255, 255]);
}

#[test]
fn blob_and_size_rules() {
    assert_eq!(blob_radius(40.0, 1.0), 30.0);
    assert_eq!(blob_radius(400.0, 1.0), 150.0);
    assert!(accurate_eligible(40.0, 150.0, 1.0));
    assert!(!accurate_eligible(150.0, 10.0, 1.0));
    assert!(!accurate_eligible(40.0, 100.0, 2.0));
    let low = SunSlant::from_direction([1.0, 0.0, 0.0]);
    assert!(
        (low.sin - ELEVATION_MIN.sin()).abs() < 1e-6,
        "clamped to 40°"
    );
    let high = SunSlant::from_direction([0.0, 0.0, 1.0]);
    assert!(
        (high.sin - ELEVATION_MAX.sin()).abs() < 1e-6,
        "clamped to 85°"
    );
    assert_eq!(accurate_rect(30.0, 100.0, high)[2], 100.0 * high.cot + 30.0);
}

#[test]
fn the_size_grows_at_once_and_shrinks_after_500_frames() {
    let mut size = ShadowSize::default();
    assert!(size.update(30.0, 100.0));
    assert_eq!(size.extent(), (40.0, 110.0));
    for _ in 0..(SHRINK_FRAMES - 1) {
        assert!(!size.update(20.0, 80.0));
    }
    assert!(size.update(20.0, 80.0), "the 500th smaller frame shrinks");
    assert_eq!(size.extent(), (20.0, 80.0));
    assert!(size.update(400.0, 400.0));
    assert_eq!(size.extent(), (160.0, 210.0), "capped, then the margin");
}

#[test]
fn medium_gives_the_viewpoint_the_one_texture() {
    let mut shadows = AgentShadows::default();
    let agents = [agent(2, 50.0, false), agent(1, 400.0, true)];
    // Agent 2 draws first and takes the free texture; the viewpoint's
    // creation reassigns at once (an immediate reassignment), so from the next
    // frame on it is the viewpoint's.
    shadows.frame(ShadowQuality::Medium, 0.016, &agents, (&LIGHT, slant()));
    let draws = shadows.frame(ShadowQuality::Medium, 0.016, &agents, (&LIGHT, slant()));
    assert_eq!(slot_of(&draws, 1), Some(0), "the viewpoint, though farther");
    assert_eq!(slot_of(&draws, 2), None);
    assert_eq!(shadows.held(), 1);
}

/// The proximity sort keys the viewpoint's own shadow `0` where any other
/// agent's is at least 0.0001: one standing exactly on the viewpoint's spot
/// still loses the texture to it.
#[test]
fn the_viewpoint_wins_a_tie_on_its_own_spot() {
    let mut shadows = AgentShadows::default();
    let agents = [agent(1, 0.0, false), agent(2, 0.0, true)];
    shadows.frame(ShadowQuality::Medium, 0.016, &agents, (&LIGHT, slant()));
    let draws = shadows.frame(ShadowQuality::Medium, 0.016, &agents, (&LIGHT, slant()));
    assert_eq!(slot_of(&draws, 2), Some(0));
    assert_eq!(slot_of(&draws, 1), None);
}

#[test]
fn high_shadows_the_nine_nearest_accurately() {
    let mut shadows = AgentShadows::default();
    let agents: Vec<ShadowAgent> = (0..12)
        .map(|i| agent(i, f32::from(u16::try_from(i).unwrap_or(0)) * 10.0, i == 0))
        .collect();
    let draws = shadows.frame(ShadowQuality::High, 0.016, &agents, (&LIGHT, slant()));
    let accurate: Vec<u32> = draws
        .iter()
        .filter(|d| matches!(d.shape, ShadowShape::Accurate { .. }))
        .map(|d| d.agent)
        .collect();
    assert_eq!(accurate, (0..9).collect::<Vec<u32>>());
    assert_eq!(draws.len(), 12, "the rest draw blobs");
}

#[test]
fn a_new_nearest_agent_swaps_through_a_fade_out_and_in() {
    let mut shadows = AgentShadows::default();
    let light = (&LIGHT, slant());
    let a = agent(1, 0.0, false);
    let b = agent(2, 500.0, false);
    // Neither is the viewpoint: the sort runs from the origin. With Medium's
    // one texture, `a` (nearest) holds it after the first frame.
    let draws = shadows.frame(ShadowQuality::Medium, 0.016, &[a, b], light);
    assert_eq!(slot_of(&draws, 1), Some(0));
    // `b` walks to the origin, `a` away: the swap fades `a` out first.
    let a2 = agent(1, 900.0, false);
    let b2 = agent(2, 0.0, false);
    let draws = shadows.frame(ShadowQuality::Medium, 0.1, &[a2, b2], light);
    assert_eq!(slot_of(&draws, 1), Some(0), "still held while it fades out");
    let a_colour = draws.iter().find(|d| d.agent == 1).map(|d| d.colour);
    assert!(a_colour.is_some_and(|c| c[0] < 205), "fading: {a_colour:?}");
    // Two more 0.1 s frames: faded out (0.25 s), then swapped and fading in.
    shadows.frame(ShadowQuality::Medium, 0.1, &[a2, b2], light);
    shadows.frame(ShadowQuality::Medium, 0.1, &[a2, b2], light);
    let draws = shadows.frame(ShadowQuality::Medium, 0.1, &[a2, b2], light);
    assert_eq!(slot_of(&draws, 2), Some(0), "the nearer one took it");
    assert_eq!(slot_of(&draws, 1), None);
}

#[test]
fn a_closed_shadow_returns_its_texture() {
    let mut shadows = AgentShadows::default();
    let light = (&LIGHT, slant());
    shadows.frame(ShadowQuality::Medium, 0.016, &[agent(1, 0.0, true)], light);
    assert_eq!(shadows.held(), 1);
    shadows.frame(ShadowQuality::Medium, 0.016, &[], light);
    assert_eq!(shadows.held(), 0);
    let draws = shadows.frame(ShadowQuality::Medium, 0.016, &[agent(3, 0.0, true)], light);
    assert_eq!(slot_of(&draws, 3), Some(0), "the texture came back");
}
