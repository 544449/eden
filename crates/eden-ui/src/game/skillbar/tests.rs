//! The bar in the tree: layout, press routing, sync from the client
//! state, the sweep's lifetime and the wedge.

#![allow(clippy::float_cmp, reason = "integer-valued units, compared exactly")]

use eden_client::skillbar::press::BarKind;
use eden_client::skillbar::state::ApplyContext;
use eden_client::skillbar::view::StipulationInputs;
use eden_client::skillbar::{
    HotKeyState, MapKind, SkillId, SkillRow, SkillRows, SkillbarEvent, UiEvent,
};
use eden_client::world::AgentId;

use super::layout::{Edge, ModeType, edge_from_position, mode_record, slot_layout_for, slot_rects};
use super::slot::SkillSlot;
use super::wedge::wedge;
use super::*;
use crate::game::scale::{ScaleInputs, UiScaleLevel};
use crate::game::tree::input::GameInput;
use crate::game::{DeviceRect, UiScale};

const ME: AgentId = AgentId(16);

fn scale() -> UiScale {
    UiScale::new(
        ScaleInputs::desktop(UiScaleLevel::Normal),
        &crate::game::test_support::heights(),
        [1024, 768],
    )
}

#[test]
fn the_grid_follows_the_aspect_ratio() {
    let g = slot_layout_for([448.0, 56.0], false, false);
    assert_eq!((g.cols, g.rows, g.slot), (8, 1, 56.0));
    let g = slot_layout_for([112.0, 224.0], false, false);
    assert_eq!((g.cols, g.rows, g.slot), (2, 4, 56.0));
    let g = slot_layout_for([56.0, 448.0], false, false);
    assert_eq!((g.cols, g.rows), (1, 8));
    let g = slot_layout_for([224.0, 112.0], false, false);
    assert_eq!((g.cols, g.rows), (4, 2));
    let g = slot_layout_for([100.0, 100.0], true, false);
    assert_eq!(
        (g.cols, g.rows, g.slot),
        (8, 1, 12.5),
        "single row: min(h, w / 8)"
    );
}

#[test]
fn slots_pack_edge_to_edge_and_a_gamepad_splits_a_row() {
    let bar = Rect::new(0.0, 0.0, 448.0, 56.0);
    let r = slot_rects(bar, &slot_layout_for([448.0, 56.0], false, false));
    assert_eq!(r[0], Rect::new(0.0, 0.0, 56.0, 56.0));
    assert_eq!(r[7], Rect::new(392.0, 0.0, 56.0, 56.0));
    let pad = slot_layout_for([454.0, 56.0], false, true);
    let r = slot_rects(Rect::new(0.0, 0.0, 454.0, 56.0), &pad);
    assert_eq!(r[3].x, 168.0);
    assert_eq!(r[4].x, 230.0, "a 6-unit gap before slot 4");
    let grid = slot_rects(
        Rect::new(0.0, 0.0, 112.0, 224.0),
        &slot_layout_for([112.0, 224.0], false, false),
    );
    assert_eq!(
        grid[2],
        Rect::new(0.0, 56.0, 56.0, 56.0),
        "row-major from the top-left"
    );
}

#[test]
fn the_edge_is_the_bars_screen_quadrant() {
    let screen = [1024.0, 768.0];
    assert_eq!(
        edge_from_position(Rect::new(288.0, 712.0, 448.0, 56.0), screen),
        Edge::Bottom
    );
    assert_eq!(
        edge_from_position(Rect::new(288.0, 0.0, 448.0, 56.0), screen),
        Edge::Top
    );
    assert_eq!(
        edge_from_position(Rect::new(0.0, 100.0, 56.0, 448.0), screen),
        Edge::Left
    );
    assert_eq!(
        edge_from_position(Rect::new(968.0, 100.0, 56.0, 448.0), screen),
        Edge::Right
    );
}

#[test]
fn a_bottom_bars_tip_sits_18_above_the_slot() {
    let rec = mode_record(ModeType::Locked, Edge::Bottom);
    assert_eq!(rec.art, layout::art::LOCKED_HORZ);
    let slot = Rect::new(100.0, 700.0, 56.0, 56.0);
    let tip = crate::game::widgets::tooltip::place(slot, [80.0, 40.0], &rec.tip_placement());
    assert_eq!(tip, Rect::new(100.0, 700.0 - 40.0 - 18.0, 80.0, 40.0));
    assert_eq!(
        mode_record(ModeType::Unlocked, Edge::Left).art,
        layout::art::UNLOCKED_VERT
    );
    let bg = rec.background(Rect::new(0.0, 0.0, 448.0, 56.0));
    assert_eq!(bg, Rect::new(-16.0, -7.0, 480.0, 74.0));
}

#[test]
fn the_wedge_covers_what_remains() {
    let r = DeviceRect {
        x: 0.0,
        y: 0.0,
        w: 56.0,
        h: 56.0,
    };
    let full = wedge(r, 0.0);
    // Centre + start + 5 octants: 5 triangles.
    assert_eq!(full.indices.len(), 15);
    let half = wedge(r, 0.5);
    // Start at the bottom middle, then 5π/4, 7π/4 and 2π.
    assert_eq!(half.indices.len(), 9);
    assert!(
        (half.vertices[1].pos.y - 56.0).abs() < 1e-3,
        "θ = π is the bottom edge"
    );
    assert_eq!(wedge(r, 1.0).indices, []);
}

struct Rows;

/// What [`Rows`] adds to a skill's icon for the HD-UI pick.
const HD_ICON: u32 = 10_000;
/// What [`Rows`] adds to a skill's icon for the tame-content pick.
const TAME_ICON: u32 = 20_000;

impl SkillRows for Rows {
    fn row(&self, skill: SkillId) -> Option<SkillRow> {
        (skill.0 != 0).then_some(SkillRow {
            kind: 5,
            icon: skill.0.wrapping_add(1000),
            recharge: 20,
            ..SkillRow::default()
        })
    }

    /// A different file per flag, so a swapped pair is seen.
    fn icon_file(&self, skill: SkillId, hd_ui: bool, tame_content: bool) -> Option<u32> {
        let pick = if hd_ui {
            HD_ICON
        } else if tame_content {
            TAME_ICON
        } else {
            0
        };
        self.row(skill).map(|r| r.icon.wrapping_add(pick))
    }
}

fn state() -> (HotKeyState, Vec<UiEvent>) {
    let mut s = HotKeyState::new();
    let mut out = Vec::new();
    let ctx = ApplyContext {
        now_ms: 1000,
        player_agent: Some(ME),
        controlled: Some(ME),
        defer_latch: false,
    };
    let mut skills = [SkillId::NONE; 8];
    skills[0] = SkillId(842);
    skills[1] = SkillId(223);
    s.apply(
        SkillbarEvent::HotKeys {
            agent: ME,
            count: 8,
            skills,
            copies: [0; 8],
            flag: 1,
        },
        &ctx,
        &Rows,
        &mut out,
    )
    .expect("bar");
    s.apply(
        SkillbarEvent::Recharge {
            agent: ME,
            skill: SkillId(223),
            copy: 0,
            seconds: 4,
        },
        &ctx,
        &Rows,
        &mut out,
    )
    .expect("recharge");
    (s, out)
}

fn sync_input<'a>(
    state: &'a HotKeyState,
    accessible: &'a dyn Fn(SkillId, &SkillRow) -> bool,
) -> BarSync<'a> {
    BarSync {
        state,
        rows: &Rows,
        now_ms: 1000,
        map: MapKind::Explorable,
        window_open: false,
        accessible,
        stipulation: StipulationInputs::default(),
        tame_content: false,
        hd_ui: false,
        key_badges: [None; 8],
    }
}

#[test]
fn a_press_on_a_slot_names_its_hotkey_on_the_down() {
    let mut t = Tree::new(scale());
    let root = t.root();
    let bar = SkillBarUi::open(
        &mut t,
        root,
        hud_default_rect([1024.0, 768.0]),
        BarKind::Hud,
        MapKind::Explorable,
        ME,
    );
    let k = t.scale().px_per_unit;
    let at = [(288.0 + 56.0 * 2.0 + 10.0) * k, (712.0 + 10.0) * k];
    let _ = t.input(GameInput::PointerMoved(at));
    let notes = t.input(GameInput::PointerButton {
        pos: at,
        primary: true,
        pressed: true,
    });
    let pressed: Vec<u8> = notes.into_iter().filter_map(|n| bar.pressed(n)).collect();
    assert_eq!(pressed, [2]);
    assert_eq!(bar.hovered_slot(&t), Some(2));
}

#[test]
fn sync_draws_the_state_and_the_sweep_ends_on_frame_time() {
    let mut t = Tree::new(scale());
    let root = t.root();
    let mut bar = SkillBarUi::open(
        &mut t,
        root,
        hud_default_rect([1024.0, 768.0]),
        BarKind::Hud,
        MapKind::Explorable,
        ME,
    );
    let (state, events) = state();
    let yes = |_: SkillId, _: &SkillRow| true;
    bar.sync(&mut t, &sync_input(&state, &yes), &events);
    let ids = bar.slots;
    let slot = move |t: &mut Tree, i: usize| {
        t.control_mut::<SkillSlot>(ids[i])
            .map(|s| (s.model().icon, s.recharging(), s.effects().ready))
    };
    assert_eq!(
        slot(&mut t, 0),
        Some((Some(1842), false, true)),
        "ready: filled, explorable, no sweep"
    );
    assert_eq!(
        slot(&mut t, 1),
        Some((Some(1223), true, false)),
        "sweeping: not ready"
    );
    assert_eq!(slot(&mut t, 2), Some((None, false, false)), "empty");
    assert!(!bar.advance(&mut t, 3.0));
    assert!(bar.advance(&mut t, 1.5), "the 4 s sweep ends on its own");
    assert_eq!(slot(&mut t, 1), Some((Some(1223), false, true)));
}

/// The slot's icon is the table's pick for the sync's HD-UI and tame-content
/// flags, passed in that order (every other row here has both off).
#[test]
fn the_slot_icon_follows_the_hd_and_tame_flags_in_order() {
    let mut t = Tree::new(scale());
    let root = t.root();
    let mut bar = SkillBarUi::open(
        &mut t,
        root,
        hud_default_rect([1024.0, 768.0]),
        BarKind::Hud,
        MapKind::Explorable,
        ME,
    );
    let (state, events) = state();
    let yes = |_: SkillId, _: &SkillRow| true;
    let mut icon = |hd_ui: bool, tame_content: bool| {
        let mut input = sync_input(&state, &yes);
        input.hd_ui = hd_ui;
        input.tame_content = tame_content;
        bar.sync(&mut t, &input, &events);
        t.control_mut::<SkillSlot>(bar.slots[0])
            .and_then(|s| s.model().icon)
    };
    assert_eq!(icon(true, false), Some(1842 + HD_ICON), "HD UI");
    assert_eq!(icon(false, true), Some(1842 + TAME_ICON), "tame content");
    assert_eq!(icon(false, false), Some(1842), "neither");
}

#[test]
fn the_demo_shows_one_state_per_slot_and_a_tip_on_hover() {
    let mut t = Tree::new(scale());
    let mut demo = demo::SkillbarDemo::open(&mut t);
    let ids = demo.ui.slots;
    let fx = |t: &mut Tree, i: usize| {
        let s = t.control_mut::<SkillSlot>(ids[i]).expect("slot");
        (s.effects(), *s.model())
    };
    assert!(fx(&mut t, 0).0.ready);
    assert!(fx(&mut t, 1).0.recharge && !fx(&mut t, 1).0.ready);
    assert!(fx(&mut t, 2).0.pending);
    assert!(fx(&mut t, 3).0.charge && (fx(&mut t, 3).1.charge_ratio - 0.5).abs() < 1e-6);
    assert!(fx(&mut t, 4).0.inaccessible);
    let (e5, m5) = fx(&mut t, 5);
    assert!(!e5.ready && m5.stipulations.is_some_and(|s| s.failed));
    assert_eq!(fx(&mut t, 6).1.icon, None);
    assert_eq!(fx(&mut t, 7).1.border_cell, 1, "elite");

    let mut res = crate::game::test_support::resources();
    let mut plain = DrawList::new(DeviceRect::default());
    demo.paint_over(&t, &mut plain, &mut res);
    assert!(plain.draws().is_empty(), "no hover, no tip");
    demo.hover(&mut t, 0);
    assert_eq!(demo.ui.hovered_slot(&t), Some(0));
    let mut tipped = DrawList::new(t.scale().to_device(Rect::new(0.0, 0.0, 1024.0, 768.0)));
    res.insert_image(crate::game::ui_art::UiImage {
        file_id: crate::game::widgets::tooltip::SKIN,
        width: 32,
        height: 32,
        rgba: std::sync::Arc::from([255_u8; 32 * 32 * 4].as_slice()),
    });
    demo.paint_over(&t, &mut tipped, &mut res);
    assert!(
        !tipped.into_draws().is_empty(),
        "the tip's skin draws over slot 0"
    );
}

/// The real page's tip asks for the client's description of slot 0's skill
/// (mode 0, the demo agent's rank 0) and its name by the table's string id,
/// and shows the table's energy cost.
#[test]
fn the_real_demo_tip_asks_for_the_skills_description() {
    use eden_client::skill::{
        ATTRIBUTE_NONE, DescribeContext, DescriptionKey, DescriptionKind, SkillData, SkillRecord,
        TITLE_NONE,
    };
    use eden_client::ui_strings::StringKey;

    /// Slot 0's string id in the synthetic table.
    const NAME: u32 = 0x1234;
    /// The table's energy row every synthetic skill names.
    const ENERGY_INDEX: u8 = 1;
    /// Its cost (invented; not the invented page's).
    const ENERGY_COST: u32 = 15;
    let rec = |id: u32| SkillRecord {
        id: SkillId(id),
        attribute: ATTRIBUTE_NONE,
        title: TITLE_NONE,
        name_id: NAME,
        energy_index: ENERGY_INDEX,
        ..SkillRecord::default()
    };
    let data = SkillData::from_parts(
        (0..8).map(rec).collect(),
        vec![0, ENERGY_COST],
        Vec::new(),
        Vec::new(),
    );
    let mut t = Tree::new(scale());
    let demo = demo::SkillbarDemo::open_real(&mut t, data, None);
    let key = |label: &crate::game::text::LabelText| match label {
        crate::game::text::LabelText::Client(slot) => Some(slot.key()),
        crate::game::text::LabelText::Authored(_) | crate::game::text::LabelText::Piece(_) => None,
    };
    assert_eq!(key(&demo.tip().name), Some(StringKey::Id(NAME)));
    assert_eq!(
        demo.tip().body.as_ref().and_then(key),
        Some(StringKey::Description(DescriptionKey {
            skill: SkillId(1),
            kind: DescriptionKind::AtRank(0),
            // The demo's account default: pref `0x32` concise on.
            ctx: DescribeContext {
                concise_pref: true,
                costume_mission: false,
            },
        }))
    );
    // The cost is the table's energy row (a tip at 0 energy shows none).
    let energy: Vec<_> = demo
        .tip()
        .stats
        .iter()
        .filter(|s| s.kind == crate::game::widgets::skill_tooltip::StatType::Energy)
        .map(|s| s.value.clone())
        .collect();
    assert_eq!(
        energy,
        [crate::game::widgets::skill_tooltip::number(ENERGY_COST)]
    );
}

#[test]
fn an_inaccessible_skill_hides_ready_and_a_picker_darkens_while_a_window_is_open() {
    let mut t = Tree::new(scale());
    let root = t.root();
    let mut bar = SkillBarUi::open(
        &mut t,
        root,
        hud_default_rect([1024.0, 768.0]),
        BarKind::Hud,
        MapKind::Outpost,
        ME,
    );
    let (state, events) = state();
    let no = |_: SkillId, _: &SkillRow| false;
    let mut input = sync_input(&state, &no);
    input.map = MapKind::Outpost;
    input.window_open = true;
    bar.sync(&mut t, &input, &events);
    let s = t.control_mut::<SkillSlot>(bar.slots[0]).expect("slot");
    assert!(s.effects().inaccessible && !s.effects().ready);
    assert!(s.model().darkened && !s.model().hover_allowed);
}

/// Catches the HUD skill bar staying 8 x 1 when customize mode's handle is
/// dragged tall (the frame took the handle's rect but its slots were never
/// re-gridded, and nothing snapped the size to a grid).
#[test]
fn customize_mode_reshapes_the_bar_into_a_column() {
    let mut t = Tree::new(scale());
    let root = t.root();
    let mut bar = SkillBarUi::open(
        &mut t,
        root,
        hud_default_rect([1024.0, 768.0]),
        BarKind::Hud,
        MapKind::Explorable,
        ME,
    );
    let mut handles = crate::game::place::PlaceHandles::open(
        &mut t,
        &[crate::game::place::PlaceTarget {
            frame: bar.bar,
            title: None,
            force_edge: false,
        }],
    );
    let handle = t.children(root).last().copied().expect("the handle");
    // Dragged tall and narrow: 60 x 430, bottom edge at 740.
    t.set_rect(handle, Rect::new(20.0, 310.0, 60.0, 430.0));
    handles.sync(&mut t);
    assert!(handles.on_notify(&mut t, Notify::Resized(handle)));
    bar.follow(&mut t);
    let r = t.rect(bar.bar).expect("the bar");
    // 1 x 8 at a 60-unit pitch (`max(60 / 1, 430 / 8)`), the bottom kept.
    assert_eq!([r.x, r.w, r.h, r.bottom()], [20.0, 60.0, 480.0, 740.0]);
    let s0 = t.rect(bar.slots[0]).expect("slot 0");
    let s7 = t.rect(bar.slots[7]).expect("slot 7");
    assert_eq!(s0.x, s7.x, "one column");
    assert!(s7.y > s0.y);
    assert_eq!(t.rect(handle), Some(r), "the handle snapped to the bar");
}

/// The weapon bar's size query keeps four cells: a square asks 2 x 2; a
/// hidden set keeps its cell (slots are placed by index).
#[test]
fn the_weapon_bar_snaps_to_its_four_cell_grids() {
    let frame = crate::game::weapon_bar::WeaponBarFrame::default();
    let side = 40.0;
    let span2 = side * (2.0 - 0.25);
    let got = Control::size_query(&frame, [span2 + 5.0, span2 + 5.0]).expect("answered");
    assert!((got[0] - got[1]).abs() < 1e-3, "2 x 2: square, {got:?}");
    let row = Control::size_query(&frame, [400.0, 100.0]).expect("answered");
    assert!(
        (row[0] / row[1] - (4.0 - 0.75) / 1.0).abs() < 1e-3,
        "4 x 1, {row:?}"
    );
}
