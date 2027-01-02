//! The keyed windows, each opened, dropped somewhere
//! else, its layout taken and applied to a fresh tree, then opened again:
//! it must open where it was dropped. And the chat, which before was never
//! re-placed on a resize, stays inside a smaller window.

#![allow(
    clippy::expect_used,
    clippy::unwrap_used,
    clippy::float_cmp,
    reason = "test fixtures; whole-unit rects"
)]

use eden_client::ui_forms::UiForms;
use eden_client::ui_strings::StringKey;

use super::chat::ChatWindow;
use super::inventory::equipment::{EquipView, EquipmentWindow};
use super::inventory::storage::{StorageView, StorageWindow};
use super::inventory::trade::{TradeView, TradeWindow};
use super::mission_map::MissionMapWindow;
use super::pvp_item::{PvpItemView, PvpItemWindow};
use super::salvage::{SalvageView, SalvageWindow};
use super::templates::{Dialog, TYPE_EQUIPMENT, TYPE_SKILL, TemplatesDialog};
use super::upgrade::{UpgradeView, UpgradeWindow};
use super::vendor::guild_faction::{GuildFactionView, GuildFactionWindow};
use super::vendor::skill_tome::{SkillTomeView, SkillTomeWindow};
use super::{FrameId, LayoutFile, Rect, ScaleInputs, Tree, UiScale, UiScaleLevel, Unit, WindowKey};

/// Made-up rows of the equipment pane and the trade window, enough to open
/// both.
const FORMS: &str = "[Inventory-Equipment]\nDefSize=210,300\n[Inventory-Bags]\nDefSize=205,40\n\
    [GmView-Trade]\nDefSize=1000,700\nDlgTrade=280,90,400,0,lt\n";

fn tree(screen: [u32; 2]) -> Tree {
    crate::game::test_support::tree(screen)
}

fn scale(screen: [u32; 2]) -> UiScale {
    let heights = crate::game::test_support::heights();
    UiScale::new(ScaleInputs::desktop(UiScaleLevel::Normal), &heights, screen)
}

pub(super) type Open = fn(&mut Tree) -> FrameId;

fn forms() -> UiForms {
    let text = [crate::game::test_support::CHAT_FORMS, FORMS].concat();
    UiForms::parse(text.as_bytes()).unwrap()
}

/// Each keyed window: its preference-window id and how it opens.
pub(super) fn windows() -> Vec<(&'static str, WindowKey, Open)> {
    vec![
        ("Chat", super::chat::PREF_WINDOW, |t| {
            ChatWindow::open(t, &forms()).unwrap().window
        }),
        ("MapWindow", super::mission_map::PREF_WINDOW, |t| {
            MissionMapWindow::open(t, None).window
        }),
        ("Inventory", WindowKey(0x42), |t| {
            EquipmentWindow::open(t, &forms(), &EquipView::default())
                .unwrap()
                .window
        }),
        ("InvAccount", WindowKey(0x43), |t| {
            StorageWindow::open(t, &StorageView::default()).window
        }),
        ("Salvage", WindowKey(0x54), |t| {
            SalvageWindow::open(
                t,
                &SalvageView {
                    prompt: StringKey::Id(1),
                    rows: Vec::new(),
                    selected: None,
                    enabled: true,
                },
            )
            .window
        }),
        ("PvpItemCreate", WindowKey(0x52), |t| {
            PvpItemWindow::open(t, &PvpItemView::default()).window
        }),
        ("DlgTrade", WindowKey(0x5e), |t| {
            TradeWindow::open(t, &forms(), &TradeView::default())
                .unwrap()
                .window
        }),
        ("InvUpgrade", WindowKey(0x5f), |t| {
            UpgradeWindow::open(
                t,
                UpgradeView {
                    prompt: StringKey::Id(1),
                    name: StringKey::Id(1),
                    description: StringKey::Id(1),
                    icon: None,
                },
            )
            .window
        }),
        ("TempltLoadSkill", WindowKey(0x59), |t| {
            TemplatesDialog::open(t, Dialog::Load, TYPE_SKILL, 0).window()
        }),
        ("TempltManage", WindowKey(0x5b), |t| {
            TemplatesDialog::open(t, Dialog::Manage, TYPE_SKILL, 0).window()
        }),
        ("TempltSaveEquip", WindowKey(0x5c), |t| {
            TemplatesDialog::open(t, Dialog::Save, TYPE_EQUIPMENT, 0).window()
        }),
        ("TempltSaveSkill", WindowKey(0x5d), |t| {
            TemplatesDialog::open(t, Dialog::Save, TYPE_SKILL, 0).window()
        }),
        ("Vendor (guild faction)", WindowKey(0x60), |t| {
            GuildFactionWindow::open(
                t,
                &GuildFactionView {
                    title: StringKey::Id(1),
                    greeting: StringKey::Id(1),
                    cost: None,
                    letter: None,
                    sign_enabled: false,
                },
            )
            .window
        }),
        ("SkillTome", WindowKey(0x58), |t| {
            SkillTomeWindow::open(
                t,
                &SkillTomeView {
                    title: StringKey::Id(1),
                    list_title: StringKey::Id(1),
                    rows: Vec::new(),
                    learn_enabled: false,
                },
            )
            .window
        }),
    ]
}

/// **Save → reload, per window.** A drop writes the window's row under its
/// key; a new session that adopts the layout opens the window there. The
/// drop stays on screen (it moves back where there is no room): a window
/// placed partly off the screen is moved into view, which a drop past the
/// edge would test instead.
///
/// Fails with the chat's key off: no row is written for it.
#[test]
fn each_keyed_window_reopens_where_it_was_dropped() {
    for (name, key, open) in windows() {
        let mut first = tree([1280, 800]);
        let id = open(&mut first);
        let at = first.rect(id).unwrap();
        let [sw, sh] = first.scale().screen;
        let step = |pos: f32, size: f32, room: f32, by: f32| {
            if pos + size + by <= room {
                pos + by
            } else {
                pos - by
            }
        };
        let moved = Rect::new(
            step(at.x, at.w, sw, 37.0),
            step(at.y, at.h, sh, 21.0),
            at.w,
            at.h,
        );
        first.set_window_rect(id, moved);
        let file: LayoutFile = first.placements().clone();
        assert!(file.rows.contains_key(&key), "{name}: no row for {key:?}");
        let text = file.encode();

        let mut next = tree([1280, 800]);
        next.apply_placements(&LayoutFile::decode(&text).unwrap());
        let id = open(&mut next);
        let r = next.rect(id).unwrap();
        assert_eq!([r.x, r.y], [moved.x, moved.y], "{name}: {r:?}");
        assert_eq!([r.w, r.h], [moved.w, moved.h], "{name}: the size");
    }
}

/// **The chat stays inside a smaller window**. Its form row is locked `lb`, so
/// a resize keeps its left and bottom distances, as in the client; no clamp is
/// involved.
///
/// Fails with the re-resolve off (an unkeyed form window keeps its first rect
/// on a resize): the chat loses its distance from the bottom edge.
#[test]
fn the_chat_follows_a_smaller_window() {
    let mut t = tree([1600, 1000]);
    let chat = ChatWindow::open(&mut t, &forms()).unwrap().window;
    let before = t.rect(chat).unwrap();
    let below = t.scale().screen[1] - before.bottom();
    t.set_scale(scale([1024, 600]));
    let [w, h] = t.scale().screen;
    let after = t.rect(chat).unwrap();
    assert_eq!(after.x, before.x);
    assert!(
        (h - after.bottom() - below).abs() < 1e-3,
        "{after:?}, {below} below before"
    );
    assert!(
        after.right() <= w && after.bottom() <= h,
        "{after:?} in {w} x {h}"
    );
}

/// **A row saved on a larger screen opens on a smaller one by its anchors**:
/// the client keeps no clamp; a row anchored to the nearer edges
/// (`save_anchor`) is what keeps it on screen.
/// A chat dropped near the bottom-right of 1600 × 1000 reopens at the same
/// distances from the bottom-right of 1024 × 600, inside it.
#[test]
fn a_row_saved_on_a_larger_screen_opens_inside_by_its_anchors() {
    let mut big = tree([1600, 1000]);
    let chat = ChatWindow::open(&mut big, &forms()).unwrap().window;
    let r = big.rect(chat).unwrap();
    let [bw, bh] = big.scale().screen;
    big.set_window_rect(chat, Rect::new(bw - r.w - 10.0, bh - r.h - 20.0, r.w, r.h));
    let file = big.placements().clone();

    let mut small = tree([1024, 600]);
    small.apply_placements(&file);
    let chat = ChatWindow::open(&mut small, &forms()).unwrap().window;
    let s = small.rect(chat).unwrap();
    let [sw, sh] = small.scale().screen;
    assert!(
        bw - 10.0 > sw,
        "measured from the left, the saved right edge is past the small screen"
    );
    assert_eq!([s.right(), s.bottom()], [sw - 10.0, sh - 20.0], "{s:?}");
    assert!(s.x >= 0.0 && s.y >= 0.0, "{s:?}");
}

/// Every floating dialog with a saved row `(name, key, open state kept)`.
const DIALOG_ROWS: [(&str, u16, bool); 46] = [
    ("AgentCommander0", 0x37, true),
    ("AgentCommander1", 0x38, true),
    ("AgentCommander2", 0x39, true),
    ("AgentCommander3", 0x62, true),
    ("AgentCommander4", 0x63, true),
    ("AgentCommander5", 0x64, true),
    ("AgentCommander6", 0x65, true),
    ("Attributes", 0x3a, true),
    ("AutoTourn", 0x3b, false),
    ("DeckBuilder", 0x3c, true),
    ("Dye", 0x3d, false),
    ("Friends", 0x3e, true),
    ("Guild", 0x3f, true),
    ("HairStyle", 0x40, false),
    ("HelpGuide", 0x41, true),
    ("Inventory", 0x42, true),
    ("InvAccount", 0x43, false),
    ("InvAggregate", 0x44, true),
    ("InvAuxiliary", 0x45, false),
    ("InvUpgrade", 0x5f, false),
    ("MapWindow", 0x46, true),
    ("ObserveSelect", 0x48, true),
    ("PartyBattle", 0x4b, false),
    ("PartyMinions", 0x61, true),
    ("PartySearch", 0x4d, true),
    ("PetCommanderPlayer", 0x4e, false),
    ("PetCommanderHero0", 0x4f, false),
    ("PetCommanderHero1", 0x50, false),
    ("PetCommanderHero2", 0x51, false),
    ("PetCommanderHero3", 0x66, false),
    ("PetCommanderHero4", 0x67, false),
    ("PetCommanderHero5", 0x68, false),
    ("PetCommanderHero6", 0x69, false),
    ("PvpItemCreate", 0x52, false),
    ("Quest", 0x53, true),
    ("Salvage", 0x54, false),
    ("ScoreChart", 0x55, true),
    ("SelectMission", 0x57, false),
    ("SkillTome", 0x58, false),
    ("TempltLoadEquip", 0x59, false),
    ("TempltManage", 0x5b, false),
    ("TempltSaveEquip", 0x5c, false),
    ("TempltSaveSkill", 0x5d, false),
    ("DlgTrade", 0x5e, false),
    ("Vendor", 0x60, false),
    ("PartyWindow", 0x4c, false),
];

/// The remembered set is exactly the twenty dialog rows kept, each a floating
/// dialog of the client's table. Each dialog row's window opened and closed on
/// a fresh tree: a remembered one's open sets its row's visible bit and its
/// close clears it; any other leaves no row. Then Eden's keyed windows by their
/// own open. Catches a dialog added to or missing from the set, and an open or
/// close writing a row it must not, or missing one it must.
#[test]
fn the_client_s_twenty_dialogs_alone_keep_a_visible_bit_on_open_and_close() {
    use super::layout::REMEMBERED_DIALOGS;
    let names = eden_client::floating_dialogs::FLOATING_DIALOGS.map(|(n, _)| n);
    let kept: Vec<_> = DIALOG_ROWS.iter().filter(|r| r.2).collect();
    assert_eq!(kept.len(), REMEMBERED_DIALOGS.len());
    for (key, name) in REMEMBERED_DIALOGS {
        assert!(names.contains(&name), "{name} is a floating dialog");
        assert!(
            kept.iter().any(|r| r.0 == name && WindowKey(r.1) == key),
            "{name}"
        );
    }
    for (name, key, kept) in DIALOG_ROWS {
        let key = WindowKey(key);
        let mut t = tree([1280, 800]);
        let root = t.root();
        let id = t.add(
            root,
            super::FrameSpec::new(
                Rect::new(10.0, 10.0, 200.0, 100.0),
                Box::new(super::widgets::panel::Panel::new(0, None)),
            ),
        );
        t.anchor_window(id, key, 0);
        let row = t.placements().rows.get(&key).map(|r| r.visible);
        assert_eq!(row, kept.then_some(true), "{name}: open");
        t.remove(id);
        let row = t.placements().rows.get(&key).map(|r| r.visible);
        assert_eq!(row, kept.then_some(false), "{name}: closed");
    }
    for (name, key, open) in windows() {
        let mut t = tree([1280, 800]);
        let id = open(&mut t);
        let kept = super::layout::is_remembered_dialog(key);
        let row = t.placements().rows.get(&key).map(|r| r.visible);
        assert_eq!(row, kept.then_some(true), "{name}: open");
        t.set_shown(id, false);
        let row = t.placements().rows.get(&key).map(|r| r.visible);
        assert_eq!(
            row,
            kept.then_some(true),
            "{name}: a frame hide is no close"
        );
    }
}

/// A client window grows on exactly the axes its style lets it, by its
/// bottom-right grip.
/// **Fails if** a resizable window's grip does nothing, or a fixed one grows.
#[test]
fn each_window_is_resized_by_its_grip_as_its_style_says() {
    use super::{GameInput, MouseButton};
    const BY: Unit = 40.0;
    for (name, _, open) in windows() {
        let mut tree = tree([1600, 1200]);
        let id = open(&mut tree);
        let axes = tree.resizable(id);
        let size = tree.rect(id).expect("placed");
        tree.set_window_rect(id, Rect::new(20.0, 20.0, size.w, size.h));
        let from = tree.abs_rect(id).expect("placed");
        let ppu = tree.scale().px_per_unit;
        let grip = [(from.right() - 3.0) * ppu, (from.bottom() - 3.0) * ppu];
        let to = [grip[0] + BY * ppu, grip[1] + BY * ppu];
        let button = |pos, pressed| GameInput::Button {
            pos,
            button: MouseButton::Primary,
            pressed,
        };
        let _ = tree.input(button(grip, true));
        let _ = tree.input(GameInput::PointerMoved(to));
        let _ = tree.input(button(to, false));
        let now = tree.abs_rect(id).expect("placed");
        let grew = [now.w - from.w, now.h - from.h].map(|by| by > BY * 0.5);
        assert_eq!(grew, axes, "{name}: {from:?} -> {now:?}");
    }
}
