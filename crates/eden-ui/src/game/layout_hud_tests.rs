//! HUD pieces load the client's saved rows, as the client does: every HUD piece
//! Eden builds with a preference-window id row is keyed by it, opens at a saved
//! row's place against the row's own anchors (the saved-layout load: no clamp),
//! keeps it across a resize, leaves the row in the layout as loaded except for
//! customize mode's moves (the client saves HUD rows only from there), and goes
//! back to its code's place without a row.

#![allow(
    clippy::expect_used,
    clippy::unwrap_used,
    clippy::float_cmp,
    reason = "test fixtures; whole-unit rects"
)]

use eden_client::player_stats::XpLabel;
use eden_client::ui_strings::StringKey;

use super::agent_dialogue::{DialogueWindow, FIRST_CODE};
use super::bundle::BundleButton;
use super::compass::Compass;
use super::district::DistrictWindow;
use super::effects::EffectMonitor;
use super::game_clock::ClockWindow;
use super::layout::{self, hud};
use super::mission::{Panel, PanelWindow};
use super::net_status::NetStatus;
use super::observed_parties::ObservedPartiesHud;
use super::party::bar::BarFill;
use super::quest_log::TaskTracker;
use super::skill_monitor::MonitorWindow;
use super::skill_warmup::WarmupWindow;
use super::start_menu::StartMenuBar;
use super::stat_globe::{Stat, StatWindow};
use super::target::{TargetView, TargetWindow};
use super::weapon_bar::WeaponBarWindow;
use super::xp_bar::{XpBar, XpView};
use super::{FrameId, LayoutFile, Rect, ScaleInputs, Tree, UiScale, UiScaleLevel, Unit, WindowKey};

fn scale(screen: [u32; 2]) -> UiScale {
    let heights = crate::game::test_support::heights();
    UiScale::new(ScaleInputs::desktop(UiScaleLevel::Normal), &heights, screen)
}

/// Every keyed piece Eden builds in eden-ui, opened on `tree`: its frame
/// name and the row it must carry.
fn open_all(tree: &mut Tree) -> Vec<(&'static str, WindowKey)> {
    let root = tree.root();
    let _ = Compass::open(tree);
    let _ = ClockWindow::open(tree);
    let _ = XpBar::open(
        tree,
        &XpView {
            bar: (10, 5),
            level: 3,
            label: XpLabel::Level(3),
            level_up: false,
            agent: None,
        },
    );
    let _ = DistrictWindow::open(tree);
    let _ = NetStatus::open(tree, root);
    let _ = EffectMonitor::open(tree);
    for which in [Panel::Blurb, Panel::Status, Panel::Progress] {
        let _ = PanelWindow::open(tree, which);
    }
    let _ = super::hint::HintWindow::open(tree, root);
    let _ = WarmupWindow::open(tree);
    let _ = StartMenuBar::open(tree);
    let _ = StatWindow::open(tree, Stat::Health);
    let _ = StatWindow::open(tree, Stat::Energy);
    let _ = TargetWindow::open(
        tree,
        &TargetView {
            agent: 1,
            backdrop: None,
            fill: BarFill::Placeholder,
            tag: None,
            name: StringKey::Id(1),
            dots: None,
            dead: false,
        },
    );
    let _ = MonitorWindow::open(tree);
    let _ = WeaponBarWindow::open(tree);
    let _ = TaskTracker::open(tree);
    let _ = BundleButton::open(tree);
    let _ = DialogueWindow::open(tree, FIRST_CODE, "NpcDialogue1");
    let _ = DialogueWindow::open(tree, FIRST_CODE + 1, "NpcDialogue2");
    let _ = ObservedPartiesHud::open(tree);
    vec![
        ("Compass", hud::COMPASS),
        ("StClock", hud::ST_CLOCK),
        ("LevelProgress", hud::LEVEL_PROGRESS),
        ("District", hud::DISTRICT),
        ("DnStat", hud::DN_STAT),
        ("Effects", hud::EFFECTS),
        ("Blurb", hud::BLURB),
        ("MissionStatus", hud::MISSION_STATUS),
        ("MissionProgress", hud::MISSION_PROGRESS),
        ("Hint", hud::HINT),
        ("SkillWarmup", hud::SKILL_WARMUP),
        ("StartMenuBar", hud::START_MENU_BAR),
        ("StatHealth", hud::STAT_HEALTH),
        ("StatEnergy", hud::STAT_ENERGY),
        ("Target", hud::TARGET),
        ("SkillMonitor", hud::SKILL_MONITOR),
        ("WeaponBar", hud::WEAPON_BAR),
        ("TaskTracker", hud::TASK_TRACKER),
        ("Bundle", hud::BUNDLE),
        ("NpcDialogue1", hud::NPC_DIALOGUE_1),
        ("NpcDialogue2", hud::NPC_DIALOGUE_2),
        ("ObservedPartiesHud", hud::observer::OBSERVED_PARTIES),
    ]
}

fn frame(tree: &Tree, name: &'static str) -> FrameId {
    tree.find_child_by_name(tree.root(), name)
        .unwrap_or_else(|| panic!("{name} under the root"))
}

/// Each piece: keyed; a saved row near the bottom-right of a large screen
/// opens it there (its own size, the row's anchored edges), the row stays
/// as loaded, a smaller screen keeps its distances from the bottom-right,
/// and an empty layout puts it back at its code's place.
#[test]
fn every_hud_piece_loads_its_saved_row() {
    const BIG: [u32; 2] = [1600, 1000];
    const SMALL: [u32; 2] = [1280, 800];
    /// The saved spot's distance from the right and bottom edges.
    const IN: [Unit; 2] = [23.0, 17.0];
    let mut tree = Tree::new(scale(BIG));
    let pieces = open_all(&mut tree);
    let screen = scale(BIG).screen;
    // The pieces' own places and sizes, and one row per piece.
    let mut file = LayoutFile::default();
    let mut before = Vec::new();
    for &(name, key) in &pieces {
        let id = frame(&tree, name);
        assert_eq!(tree.hud_key(id), Some(key), "{name}: keyed");
        let r = tree.rect(id).expect("placed");
        let client = Rect::new(screen[0] - IN[0] - r.w, screen[1] - IN[1] - r.h, r.w, r.h);
        file.rows
            .insert(key, layout::to_placement(client, screen, false));
        before.push((name, key, r));
    }
    tree.apply_placements(&file);
    for &(name, key, r) in &before {
        let id = frame(&tree, name);
        let now = tree.rect(id).expect("placed");
        // Its own size, or (a bar with a size query) the row's as answered.
        let want = tree.size_query(id, [r.w, r.h]);
        assert!(
            (now.w - want[0]).abs() < 1e-3 && (now.h - want[1]).abs() < 1e-3,
            "{name}: its size {now:?}, not {want:?}"
        );
        assert_eq!(
            [screen[0] - now.right(), screen[1] - now.bottom()],
            IN,
            "{name}: at the row ({now:?})"
        );
        assert_eq!(
            tree.placements().rows.get(&key),
            file.rows.get(&key),
            "{name}: the row as loaded"
        );
    }
    // A smaller window: the bottom-right distances hold (no clamp, the
    // anchors keep it on screen).
    tree.set_scale(scale(SMALL));
    let small = scale(SMALL).screen;
    for &(name, _, _) in &before {
        let now = tree.rect(frame(&tree, name)).expect("placed");
        assert_eq!(
            [small[0] - now.right(), small[1] - now.bottom()],
            IN,
            "{name}: re-resolved from the row's anchors"
        );
    }
    // No row: the code's place again.
    tree.set_scale(scale(BIG));
    tree.apply_placements(&LayoutFile::default());
    for &(name, _, r) in &before {
        assert_eq!(
            tree.rect(frame(&tree, name)),
            Some(r),
            "{name}: back at its default"
        );
    }
}

/// Catches a HUD piece dragged in customize mode snapping back to its loaded
/// row (the account's): the move must stick and be saved as the row, as the
/// client's place end saves it.
#[test]
fn a_hud_piece_moved_in_customize_mode_stays_and_is_saved() {
    let mut tree = Tree::new(scale([1280, 800]));
    let _ = Compass::open(&mut tree);
    let id = frame(&tree, "Compass");
    let r = tree.rect(id).expect("placed");
    let mut file = LayoutFile::default();
    let loaded = Rect::new(40.0, 50.0, r.w, r.h);
    file.rows.insert(
        hud::COMPASS,
        layout::to_placement(loaded, [1280.0, 800.0], false),
    );
    tree.apply_placements(&file);
    assert_eq!(tree.rect(id).map(|r| [r.x, r.y]), Some([40.0, 50.0]));
    let mut handles = super::place::PlaceHandles::open(
        &mut tree,
        &[super::place::PlaceTarget {
            frame: id,
            title: None,
            force_edge: false,
        }],
    );
    let handle = tree
        .children(tree.root())
        .last()
        .copied()
        .expect("the handle");
    // At the compass's own aspect (its size query), so the drop keeps it.
    let [w, h] = tree.size_query(id, [r.w, r.h]);
    tree.set_rect(handle, Rect::new(300.0, 200.0, w, h));
    handles.sync(&mut tree);
    assert!(handles.on_notify(&mut tree, super::Notify::Moved(handle)));
    // Within the row's whole-unit edges.
    let now = tree.rect(id).expect("placed");
    assert!(
        (now.x - 300.0).abs() < 0.5 && (now.y - 200.0).abs() < 0.5,
        "{now:?}"
    );
    let row = tree
        .placements()
        .rows
        .get(&hud::COMPASS)
        .copied()
        .expect("the row");
    let placed = layout::resolve(&row, [1280.0, 800.0], [0.0, 0.0]);
    assert_eq!([placed.x, placed.y], [300.0, 200.0]);
}

/// A row at defaults (`0x02`) is not a place: the piece keeps its code's.
#[test]
fn a_row_at_defaults_leaves_the_code_place() {
    let mut tree = Tree::new(scale([1280, 800]));
    let _ = Compass::open(&mut tree);
    let id = frame(&tree, "Compass");
    let r = tree.rect(id).expect("placed");
    let mut file = LayoutFile::default();
    let mut row = layout::to_placement(Rect::new(5.0, 5.0, r.w, r.h), [1280.0, 800.0], false);
    row.at_default = true;
    file.rows.insert(hud::COMPASS, row);
    tree.apply_placements(&file);
    assert_eq!(tree.rect(id), Some(r));
}

/// The compass and the two stat bars take a saved row's size, as the
/// client's frames do (their size queries keep the compass at 1.1 x its
/// width and a bar at 8 % of its length), at every interface size; the
/// row is in frame units, so each size's pixels are Normal's times that
/// size's factor.
/// **Fails if** a piece keeps its code's size under a resized row, or its
/// pixels at a size are not Normal's times that size's factor.
#[test]
fn the_compass_and_stat_bars_take_their_rows_size_at_every_interface_size() {
    const SCREEN: [u32; 2] = [1600, 1000];
    let heights = crate::game::test_support::stepped_heights();
    // Row sizes (frame units); the compass top-right, the bars bottom.
    let rows = [
        ("Compass", hud::COMPASS, [300.0, 330.0], 10.0, true),
        ("StatHealth", hud::STAT_HEALTH, [320.0, 25.0], 400.0, false),
        ("StatEnergy", hud::STAT_ENERGY, [260.0, 20.0], 700.0, false),
    ];
    let mut px: Vec<(UiScaleLevel, f32, Vec<[Unit; 2]>)> = Vec::new();
    for level in UiScaleLevel::ALL {
        let scale = UiScale::new(ScaleInputs::desktop(level), &heights, SCREEN);
        let mut tree = Tree::new(scale);
        let _ = open_all(&mut tree);
        let screen = scale.screen;
        let mut file = LayoutFile::default();
        for &(_, key, [w, h], right, top) in &rows {
            let y = if top { 0.0 } else { screen[1] - 40.0 - h };
            let rect = Rect::new(screen[0] - right - w, y, w, h);
            // Edge anchors: whole-unit edges at every screen.
            file.rows
                .insert(key, layout::to_placement(rect, screen, true));
        }
        tree.apply_placements(&file);
        let mut sizes = Vec::new();
        for &(name, _, [w, h], _, _) in &rows {
            let now = tree.rect(frame(&tree, name)).expect("placed");
            assert!(
                [now.w, now.h] == [w, h],
                "{name} at {level:?}: the row's size, not {now:?}"
            );
            sizes.push([now.w * scale.px_per_unit, now.h * scale.px_per_unit]);
        }
        px.push((level, scale.px_per_unit, sizes));
    }
    let (_, normal_ppu, normal) = px
        .iter()
        .find(|(l, ..)| *l == UiScaleLevel::Normal)
        .cloned()
        .expect("Normal");
    for (level, ppu, sizes) in &px {
        let factor = ppu / normal_ppu;
        for (got, base) in sizes.iter().zip(&normal) {
            for axis in 0..2 {
                assert!(
                    (got[axis] - base[axis] * factor).abs() < 0.01,
                    "{level:?}: {got:?} is not Normal's {base:?} x {factor}"
                );
            }
        }
    }
}

/// The effect monitor opens at its code's rect with no row (unanchored).
/// Dragged in customize mode into the screen's right half at every
/// interface size, its row must be saved. A fresh tree that loads the
/// layout then places it in the right half, where its icons fill from the
/// right.
/// **Fails if** an unanchored HUD piece's move skips its row (the next
/// session's monitor is back at the top-left, its icons from the left).
#[test]
fn an_unanchored_hud_piece_dragged_right_saves_its_row() {
    for level in UiScaleLevel::ALL {
        let heights = crate::game::test_support::heights();
        let sc = UiScale::new(ScaleInputs::desktop(level), &heights, [1720, 1392]);
        let mut tree = Tree::new(sc);
        let _ = EffectMonitor::open(&mut tree);
        let id = frame(&tree, "Effects");
        assert!(!tree.is_anchored(id), "{level:?}: opens unanchored");
        let mut handles = super::place::PlaceHandles::open(
            &mut tree,
            &[super::place::PlaceTarget {
                frame: id,
                title: None,
                force_edge: false,
            }],
        );
        let handle = tree.children(tree.root()).last().copied().expect("h");
        let hr = tree.rect(handle).expect("the handle's rect");
        let x = (sc.screen[0] * 0.75).round();
        tree.set_rect(handle, Rect::new(x, 300.0, hr.w, hr.h));
        handles.sync(&mut tree);
        assert!(handles.on_notify(&mut tree, super::Notify::Moved(handle)));
        // Kept on screen: a large size's screen ends before `x + w`.
        let x = tree.abs_rect(id).expect("placed").x;
        let file = tree.placements().clone();
        assert!(
            file.rows.contains_key(&hud::EFFECTS),
            "{level:?}: the move saved no row"
        );
        let mut next = Tree::new(sc);
        let _ = EffectMonitor::open(&mut next);
        next.apply_placements(&file);
        let now = next.abs_rect(frame(&next, "Effects")).expect("placed");
        assert!((now.x - x).abs() < 0.5, "{level:?}: {now:?}");
        let centre = [now.x + now.w / 2.0, now.y + now.h / 2.0];
        let bits = eden_client::effects::anchor(centre, next.scale().screen);
        assert!(
            bits & eden_client::effects::ANCHOR_RIGHT != 0,
            "{level:?}: fills from the left"
        );
    }
}

/// Every HUD piece customize mode places and every keyed client window,
/// its login row at another size and place: the tree adopts the rows
/// first (the login blob), then the windows open, as live, and frames
/// pass. Each must stand at its row's place and size (a size query's
/// answer for that size; a window axis that cannot be resized may keep
/// its own) and leave its row as loaded (no account change at login).
/// **Fails if** a window opens at its code's size (or place) under a
/// loaded row, or rewrites the row it was loaded from.
#[test]
fn every_window_opens_at_its_login_rows_size_and_place() {
    const SCREEN: [u32; 2] = [1600, 1000];
    let mut res = crate::game::test_support::resources();
    let screen = scale(SCREEN).screen;
    let at = |i: usize| {
        let i = Unit::from(u16::try_from(i).unwrap_or(0));
        [180.0 + 7.0 * i, 140.0 + 5.0 * i]
    };
    let mut red = Vec::new();
    // The HUD pieces: each row wider and taller than the piece's own.
    let mut probe = Tree::new(scale(SCREEN));
    let pieces = open_all(&mut probe);
    let mut file = LayoutFile::default();
    let mut want = Vec::new();
    for (i, &(name, key)) in pieces.iter().enumerate() {
        let r = probe.rect(frame(&probe, name)).expect("placed");
        let [x, y] = at(i);
        let client = Rect::new(x, y, r.w + 40.0, r.h + 16.0);
        file.rows
            .insert(key, layout::to_placement(client, screen, false));
        want.push((name, key, client));
    }
    let mut t = Tree::new(scale(SCREEN));
    t.apply_placements(&file);
    let _ = open_all(&mut t);
    for _ in 0..3 {
        let _ = t.frame(&mut res);
    }
    for &(name, key, client) in &want {
        let id = frame(&t, name);
        let now = t.rect(id).expect("placed");
        let [w, h] = t.size_query(id, [client.w, client.h]);
        let expect = Rect::new(client.x, client.y, w, h);
        let off = (now.x - expect.x).abs() > 0.5
            || (now.y - expect.y).abs() > 0.5
            || (now.w - expect.w).abs() > 0.5
            || (now.h - expect.h).abs() > 0.5;
        if off {
            red.push(format!("{name}: {now:?}, saved {expect:?}"));
        }
        if t.placements().rows.get(&key) != file.rows.get(&key) {
            red.push(format!("{name}: its row changed at login"));
        }
    }
    // The keyed client windows, one tree each.
    for (i, (name, key, open)) in super::layout_windows_tests::windows()
        .into_iter()
        .enumerate()
    {
        let mut probe = Tree::new(scale(SCREEN));
        let id = open(&mut probe);
        let own = probe.rect(id).expect("placed");
        let [x, y] = at(i);
        let saved = Rect::new(x, y, own.w + 40.0, own.h + 30.0);
        let mut file = LayoutFile::default();
        file.rows
            .insert(key, layout::to_placement(saved, screen, false));
        let mut t = Tree::new(scale(SCREEN));
        t.apply_placements(&file);
        let id = open(&mut t);
        for _ in 0..3 {
            let _ = t.frame(&mut res);
        }
        let now = t.rect(id).expect("placed");
        let expect = saved;
        // An axis the window cannot be resized on may keep its own size.
        let [rw, rh] = t.resizable(id);
        let size_ok = |got: Unit, saved: Unit, own: Unit, free: bool| {
            (got - saved).abs() <= 0.5 || (!free && (got - own).abs() <= 0.5)
        };
        let off = (now.x - expect.x).abs() > 0.5
            || (now.y - expect.y).abs() > 0.5
            || !size_ok(now.w, saved.w, own.w, rw)
            || !size_ok(now.h, saved.h, own.h, rh);
        if off {
            red.push(format!("{name}: {now:?}, saved {expect:?}"));
        }
        if t.placements().rows.get(&key) != file.rows.get(&key) {
            red.push(format!(
                "{name}: its row changed at login: {:?} -> {:?}",
                file.rows.get(&key),
                t.placements().rows.get(&key)
            ));
        }
    }
    assert!(red.is_empty(), "{}", red.join("\n"));
}

/// The client's own default puts the Effects monitor (`0,0 312x104 lt`) over
/// the District list, and a saved layout can move it down over the Experience
/// Bar too; it opens after them (on top). Drawn with no icons, a press on
/// either still reaches the piece, not the monitor's empty rect. Fails when
/// `EffectListFrame::hit_test` is left at the whole rect.
#[test]
fn the_effects_rect_lets_presses_through_to_the_district_list_and_xp_bar() {
    let mut tree = Tree::new(scale([1024, 768]));
    let district = DistrictWindow::open(&mut tree);
    // The list's native size, as its first measure gives it.
    district.size_to(&mut tree, [300.0, 20.0]);
    let _ = XpBar::open(
        &mut tree,
        &XpView {
            bar: (10, 5),
            level: 3,
            label: XpLabel::Level(3),
            level_up: false,
            agent: None,
        },
    );
    let effects = EffectMonitor::open(&mut tree);
    let mut res = crate::game::test_support::resources();
    let k = tree.scale().px_per_unit;
    let screen = tree.scale().screen;
    let size = tree.abs_rect(effects.frame).expect("effects");
    for (name, y) in [("District", 0.0), ("LevelProgress", 20.0)] {
        tree.set_position(
            effects.frame,
            layout::FramePosition::from_rect(
                Rect::new(0.0, y, size.w, size.h),
                screen,
                layout::frame_flags::LEFT | layout::frame_flags::TOP,
            ),
        );
        let _ = tree.frame(&mut res);
        let effects_rect = tree.abs_rect(effects.frame).expect("effects");
        let piece = frame(&tree, name);
        let r = tree.abs_rect(piece).expect("a rect");
        let centre = [r.x + r.w / 2.0, r.y + r.h.max(1.0) / 2.0];
        assert!(
            centre[0] < effects_rect.right() && centre[1] < effects_rect.bottom(),
            "{name} at {r:?} lies under the effects rect {effects_rect:?} (screen {screen:?})"
        );
        let (hit, _) = tree
            .hit_name([centre[0] * k, centre[1] * k])
            .expect("a frame under the point");
        let mut up = Some(hit);
        while let Some(f) = up.filter(|&f| f != piece) {
            assert_ne!(
                f, effects.frame,
                "{name}: the press stopped on the effects rect"
            );
            up = tree.parent(f);
        }
        assert_eq!(
            up,
            Some(piece),
            "{name}: the press reached {hit:?}, not {name}"
        );
    }
}

/// The experience bar at its default place moves by a real drag: the Interface page's
/// handles over every listed window, a press on the bar's handle, the pointer moved.
/// Catches another piece's handle lying over the bar's, or the bar's grips covering it.
#[test]
fn the_experience_bar_is_dragged_by_its_handle() {
    use super::{GameInput, MouseButton};
    let mut tree = Tree::new(scale([1280, 800]));
    let _ = open_all(&mut tree);
    let root = tree.root();
    let targets: Vec<_> = super::options::pages::HUD_WINDOWS
        .iter()
        .filter_map(|hud| {
            Some(super::place::PlaceTarget {
                frame: tree.find_child_by_name(root, hud.name)?,
                title: None,
                force_edge: false,
            })
        })
        .collect();
    let mut handles = super::place::PlaceHandles::open(&mut tree, &targets);
    let bar = frame(&tree, "LevelProgress");
    let from = tree.abs_rect(bar).expect("placed");
    let ppu = tree.scale().px_per_unit;
    let px = |x: Unit, y: Unit| [x * ppu, y * ppu];
    let [x, y] = [from.x + from.w * 0.3, from.y + from.h * 0.5];
    let button = |pos, pressed| GameInput::Button {
        pos,
        button: MouseButton::Primary,
        pressed,
    };
    let mut notes = tree.input(button(px(x, y), true));
    notes.extend(tree.input(GameInput::PointerMoved(px(x + 300.0, y + 200.0))));
    handles.sync(&mut tree);
    notes.extend(tree.input(button(px(x + 300.0, y + 200.0), false)));
    for n in notes {
        let _ = handles.on_notify(&mut tree, n);
    }
    let now = tree.abs_rect(bar).expect("placed");
    assert!(
        (now.x - from.x - 300.0).abs() < 1.0 && (now.y - from.y - 200.0).abs() < 1.0,
        "{from:?} -> {now:?}"
    );
    assert!(tree.placements().rows.contains_key(&hud::LEVEL_PROGRESS));
}

/// Every listed window takes the size its handle's bottom-right grip is
/// dragged to, and keeps it in its row.
/// **Fails if** a piece answers a size of its own, whatever is asked.
#[test]
fn every_hud_window_is_resized_by_its_handle() {
    use super::{GameInput, MouseButton};
    const BY: Unit = 60.0;
    for hud in &super::options::pages::HUD_WINDOWS {
        let mut tree = Tree::new(scale([1600, 1000]));
        let _ = open_all(&mut tree);
        let root = tree.root();
        // The windows opened by other crates' hosts are not here.
        let Some(piece) = tree.find_child_by_name(root, hud.name) else {
            continue;
        };
        tree.set_visible(piece, true);
        let key = tree.hud_key(piece).expect("keyed");
        // Clear of the screen's edges, at its own size.
        let own = tree.rect(piece).expect("placed");
        let mut file = LayoutFile::default();
        let at = Rect::new(300.0, 300.0, own.w, own.h);
        let screen = tree.scale().screen;
        file.rows
            .insert(key, layout::to_placement(at, screen, true));
        tree.apply_placements(&file);
        let target = super::place::PlaceTarget {
            frame: piece,
            title: None,
            force_edge: false,
        };
        let mut handles = super::place::PlaceHandles::open(&mut tree, &[target]);
        let from = tree.abs_rect(piece).expect("placed");
        let ppu = tree.scale().px_per_unit;
        let grip = [from.right() * ppu, from.bottom() * ppu];
        let to = [grip[0] + BY * ppu, grip[1] + BY * ppu];
        let button = |pos, pressed| GameInput::Button {
            pos,
            button: MouseButton::Primary,
            pressed,
        };
        let mut notes = tree.input(button(grip, true));
        notes.extend(tree.input(GameInput::PointerMoved(to)));
        handles.sync(&mut tree);
        notes.extend(tree.input(button(to, false)));
        for n in notes {
            let _ = handles.on_notify(&mut tree, n);
        }
        let now = tree.abs_rect(piece).expect("placed");
        // The weapon bar folds into a taller grid instead of a wider one.
        let grew = (now.w - from.w).max(now.h - from.h);
        assert!(grew > BY * 0.5, "{}: {from:?} -> {now:?}", hud.name);
        let saved = tree.placements().clone();
        tree.apply_placements(&saved);
        let again = tree.abs_rect(piece).expect("placed");
        assert!((again.w - now.w).abs() <= 1.0, "{}: {again:?}", hud.name);
    }
}
