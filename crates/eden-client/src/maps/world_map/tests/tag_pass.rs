//! **Tag creation and cull** and the tag flags.

use crate::maps::transform::Rect4u;

use super::super::{TagContext, ViewState, ZoneMapData, mission_tag_flags};
use super::{Fixture, HERE, HERE_RECT, zone};

/// The view at `t = 1`, focus `(1100, 1100)`, frame `800 × 400`: view rect
/// `x 700..1500`, `y 900..1300`, so the cull keeps `500 <= x < 1700` and
/// `800 <= y < 1400` (`±200/W·w`, `±100/H·h`).
#[test]
fn the_cull_keeps_the_view_grown_by_200_and_100_half_open() {
    let mut fx = Fixture::new();
    let cases: [([u32; 2], bool); 8] = [
        ([500, 1100], true),
        ([499, 1100], false),
        ([1699, 1100], true),
        ([1700, 1100], false),
        ([1100, 800], true),
        ([1100, 799], false),
        ([1100, 1399], true),
        ([1100, 1400], false),
    ];
    for (i, (icon, _)) in cases.iter().enumerate() {
        fx.add(200 + i as u32, zone(HERE_RECT, *icon));
    }
    let view = fx.open();
    assert_eq!(view.state(), ViewState::ZoomedIn);
    let r = view.view_rect();
    assert_eq!((r.x0, r.x1, r.y0, r.y1), (700.0, 1500.0, 900.0, 1300.0));
    let tagged: Vec<u32> = view.tags().iter().map(|t| t.mission).collect();
    for (i, (icon, kept)) in cases.iter().enumerate() {
        assert_eq!(tagged.contains(&(200 + i as u32)), *kept, "icon {icon:?}");
    }
}

/// The zoom-out's uncull pass creates the tags the culled
/// passes left out. Fails when the zoom-out culls.
#[test]
fn zoom_out_creates_tags_without_the_cull() {
    let mut fx = Fixture::new();
    fx.add(300, zone(HERE_RECT, [8000, 9000]));
    let mut view = fx.open();
    assert!(!view.tags().iter().any(|t| t.mission == 300));
    view.key_toggle_zoom(&fx.inputs());
    assert_eq!(view.state(), ViewState::ZoomingOut);
    assert!(view.tags().iter().any(|t| t.mission == 300));
}

/// Zoomed out every location is its small marker (list 1, 32 texels) and zoomed in its full
/// icon, not only the player's own location. Fails when the marker is keyed on the session's
/// mission.
#[test]
fn zoomed_out_every_icon_is_its_marker() {
    use super::super::icons::MissionBits;
    const OTHER: u32 = 301;
    let mut fx = Fixture::new();
    fx.add(OTHER, zone(HERE_RECT, [1200, 1150]));
    let mut view = fx.open();
    let ctx = TagContext {
        unlocked: &fx.unlocked,
        selected: None,
    };
    let bits = MissionBits::default();
    let lists = |view: &super::WorldMapView| -> Vec<(u32, Vec<u32>)> {
        view.tag_draws(&fx.zones, &bits, 0, None, false, &ctx, &|_| None, &|_| 0)
            .into_iter()
            .map(|t| (t.mission, t.layers.iter().map(|l| l.list).collect()))
            .collect()
    };
    assert_eq!(view.state(), ViewState::ZoomedIn);
    for (m, layers) in lists(&view) {
        assert!(!layers.contains(&1), "zoomed in, {m}: {layers:?}");
    }
    view.key_toggle_zoom(&fx.inputs());
    for _ in 0..40 {
        view.advance(0.016, &fx.inputs());
    }
    assert_eq!(view.state(), ViewState::ZoomedOut);
    let out = lists(&view);
    assert_eq!(out.len(), 2);
    for (m, layers) in out {
        assert_eq!(layers.first(), Some(&1), "zoomed out, {m}: {layers:?}");
    }
    // The hit test: a marker takes no press but a landmark's does.
    fx.zones[OTHER as usize].flags = 0x1_0000;
    let hits: Vec<(u32, bool)> = view
        .tag_draws(&fx.zones, &bits, 0, None, false, &ctx, &|_| None, &|_| 0)
        .into_iter()
        .map(|t| (t.mission, t.hittable))
        .collect();
    assert!(hits.contains(&(HERE, false)), "{hits:?}");
    assert!(hits.contains(&(OTHER, true)), "{hits:?}");
}

/// A zone of type 2 has only bit 2 (no `here` hiding), so it is a tag
/// unless a destroy branch applies.
fn kind2(icon: [u32; 2], rect: Rect4u) -> ZoneMapData {
    let mut z = zone(rect, icon);
    z.kind = 2;
    z
}

fn tagged(view: &super::WorldMapView, m: u32) -> bool {
    view.tags().iter().any(|t| t.mission == m)
}

/// Each destroy branch of the tag pass, on the uncull pass, with a control that
/// keeps the tag:
/// 1. icon and all eight rect fields zero;
/// 2. `0x10000` unless the port list is non-empty;
/// 3. type 4 other than the one kept guild hall;
/// 4. failing the flag test (`flags & 6 == 0`);
/// 5. world 3 not prebuilt and the list empty: every
///    non-type-4 tag.
///
/// An existing tag is destroyed by the pass that fails it.
#[test]
fn each_destroy_branch() {
    let mut fx = Fixture::new();
    fx.add(401, kind2([0, 0], Rect4u::default()));
    fx.add(402, kind2([0, 0], HERE_RECT));
    let mut landmark = kind2([1100, 1100], HERE_RECT);
    landmark.flags = 0x1_0000;
    fx.add(403, landmark);
    let mut gh = kind2([1100, 1100], HERE_RECT);
    gh.kind = 4;
    fx.add(404, gh);
    fx.add(405, gh);
    fx.env.kept_guild_hall = Some(405);
    let mut hidden = zone(HERE_RECT, [1100, 1100]);
    hidden.flags = 0x20;
    fx.add(406, hidden);

    let mut view = fx.open();
    view.tag_pass(false, &fx.inputs());
    assert!(!tagged(&view, 401), "1: all zero");
    assert!(tagged(&view, 402), "1: control, a rect");
    assert!(tagged(&view, 403), "2: the list is non-empty");
    assert!(!tagged(&view, 404), "3: not the guild hall");
    assert!(tagged(&view, 405), "3: the guild hall");
    assert!(!tagged(&view, 406), "4: flags & 6 == 0");
    assert!(tagged(&view, HERE));

    fx.env.has_ports = false;
    view.tag_pass(false, &fx.inputs());
    assert!(!tagged(&view, 403), "2: the list is empty");
    assert!(tagged(&view, 402));

    fx.world = 3;
    let mut view3 = fx.open();
    fx.env.prebuilt = false;
    view3.tag_pass(false, &fx.inputs());
    assert!(
        !tagged(&view3, 402),
        "5: world 3 removes non-guild-hall tags"
    );
    assert!(!tagged(&view3, HERE));
    assert!(tagged(&view3, 405), "5: the guild hall stays");
    fx.env.prebuilt = true;
    view3.tag_pass(false, &fx.inputs());
    assert!(tagged(&view3, 402), "5: control, prebuilt");
}

/// A frame of zero width or height skips the pass.
#[test]
fn a_zero_frame_skips_the_pass() {
    let mut fx = Fixture::new();
    fx.add(300, zone(HERE_RECT, [8000, 9000]));
    let mut view = fx.open();
    view.frame_size = [0.0, 400.0];
    view.tag_pass(false, &fx.inputs());
    assert!(!tagged(&view, 300));
}

/// The tag flags: the type table, locking, the selected
/// quest's exception, the `here` rule and the alias step.
#[test]
fn mission_tag_flags_follow_the_client() {
    let mut zones = vec![ZoneMapData::default(); 900];
    let unlocked = vec![true; 900];
    let ctx = TagContext {
        unlocked: &unlocked,
        selected: None,
    };
    for (kind, bits) in [(2, 0b100), (14, 0), (17, 0b010), (18, 0b010), (5, 0b111)] {
        let mut z = zone(HERE_RECT, [10, 10]);
        z.kind = kind;
        zones[1] = z;
        assert_eq!(
            mission_tag_flags(&zones, 1, &ctx),
            Some(bits),
            "type {kind}"
        );
    }
    zones[1] = zone(HERE_RECT, [0, 0]);
    assert_eq!(mission_tag_flags(&zones, 1, &ctx), Some(0), "here hides");

    zones[1] = zone(HERE_RECT, [10, 10]);
    let locked = vec![false; 900];
    let locked_ctx = TagContext {
        unlocked: &locked,
        selected: None,
    };
    assert_eq!(mission_tag_flags(&zones, 1, &locked_ctx), Some(0));
    let selected = TagContext {
        unlocked: &locked,
        selected: Some(1),
    };
    assert_eq!(
        mission_tag_flags(&zones, 1, &selected),
        Some(0b100),
        "selected keeps bit 2"
    );
    zones[1].flags = 0x1_0000;
    assert_eq!(
        mission_tag_flags(&zones, 1, &locked_ctx),
        Some(0b111),
        "landmark: unlocked"
    );
    let short = TagContext {
        unlocked: &[],
        selected: None,
    };
    zones[1].flags = 0;
    assert_eq!(
        mission_tag_flags(&zones, 1, &short),
        Some(0),
        "past the bits: locked"
    );

    zones[2] = ZoneMapData {
        flags: 0x0800_0000,
        alias: 1,
        ..ZoneMapData::default()
    };
    assert_eq!(
        mission_tag_flags(&zones, 2, &ctx),
        Some(0b111),
        "the alias's flags"
    );
    // The table's row count means "no mission".
    zones[2].alias = u32::try_from(zones.len()).unwrap();
    assert_eq!(
        mission_tag_flags(&zones, 2, &ctx),
        None,
        "an alias of the row count is refused"
    );
    assert_eq!(mission_tag_flags(&zones, 5000, &ctx), None);
}
