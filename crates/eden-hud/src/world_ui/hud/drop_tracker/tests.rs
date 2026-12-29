//! The wiring on a world UI with no session (synthetic items only).

#![allow(clippy::expect_used, clippy::unwrap_used, reason = "test fixtures")]

use eden_client::options::{EdenPref, PrefId};
use eden_client::qol::QolPrefs;
use eden_client::qol::drops::item_type;
use eden_client::ui_strings::{WireHandle, WireText};
use eden_client::world::AgentKind;
use eden_link::game::{ItemDetailLow, ItemMessage};
use eden_ui::game::drop_tracker::CellText;
use eden_ui::game::{Notify, Tree};

use crate::world_ui::WorldUi;
use crate::world_ui::test_support::stepped_1280x800 as tree;
use eden_world::agent_view::hud::Identity;

fn on(ui: &mut WorldUi, pref: EdenPref, value: bool) {
    ui.set_option_pref(PrefId::Eden(pref), u32::from(value));
}

/// Keeps the handles it gives out.
#[derive(Default)]
struct Kept {
    next: u64,
    live: Vec<WireHandle>,
}

impl eden_client::chat::WireSink for Kept {
    fn submit(&mut self, _: WireText) -> WireHandle {
        self.next = self.next.wrapping_add(1);
        let h = WireHandle(self.next);
        self.live.push(h);
        h
    }

    fn release(&mut self, handle: WireHandle) {
        self.live.retain(|&h| h != handle);
    }
}

/// The drop item and the agent holding it.
const ITEM: u32 = 500;
const AGENT: u32 = 40;

fn frame(ui: &mut WorldUi, tree: &mut Tree, kept: &mut Kept) {
    let prefs = QolPrefs::from_prefs(ui.options.prefs());
    ui.qol_drop_log(tree, kept, &prefs);
}

/// `OnAgentAdd` + `DropTrackerWindow::Draw`: nothing is logged with
/// tracking off (the default) and the window is hidden; on, the item agent
/// is logged once with the item's value; the window shows it; Clear
/// empties the log and releases its name; the close box turns the switch
/// off.
#[test]
fn the_drop_tracker_logs_item_agents_and_its_window_follows_its_switch() {
    let mut tree = tree();
    let mut ui = WorldUi::default();
    let mut kept = Kept::default();
    ui.inventory_host.pump(
        &mut tree,
        None,
        vec![ItemMessage::DetailLow(ItemDetailLow {
            item: ITEM,
            file_id: 1,
            item_type: item_type::SWORD,
            material: 0,
            field_22: 0,
            formula: 0,
            salvageable: 0,
            flags: 0x2_0000,
            value: 80,
        })],
    );
    std::rc::Rc::make_mut(&mut ui.name_context.identities).insert(
        AGENT,
        Identity {
            model_id: ITEM,
            kind: AgentKind::Item,
            team_token: 0,
            class_flags: 0,
            primary: 0,
        },
    );
    frame(&mut ui, &mut tree, &mut kept);
    assert!(
        ui.hud.drop_tracker.log.drops().is_empty(),
        "tracking is off"
    );
    assert!(ui.hud.drop_tracker.window.is_none(), "hidden by default");
    on(&mut ui, EdenPref::DropTracking, true);
    frame(&mut ui, &mut tree, &mut kept);
    frame(&mut ui, &mut tree, &mut kept);
    assert_eq!(ui.hud.drop_tracker.log.drops().len(), 1, "once per map");
    on(&mut ui, EdenPref::DropTrackerWindow, true);
    frame(&mut ui, &mut tree, &mut kept);
    let w = ui.hud.drop_tracker.window.as_ref().expect("shown");
    let view = w.view(&mut tree);
    assert!(view.tracking);
    assert_eq!((view.total, view.gold), (1, 80));
    assert_eq!(view.rows.len(), 1);
    // The Icon column first (no text), Qty fifth after it.
    assert_eq!(view.rows[0][0].text, CellText::Plain(String::new()));
    assert_eq!(view.rows[0][5].text, CellText::Plain("1".into()));
    assert_eq!(
        (view.icons.len(), view.icon_size),
        (1, 48.0),
        "GWToolbox's 48"
    );
    let [clear, mode] = w.buttons();
    let window = w.window;
    // Group By steps to Item Name: one group row.
    assert!(ui.hud.drop_tracker.on_notify(Notify::Activated(mode)));
    frame(&mut ui, &mut tree, &mut kept);
    let w = ui.hud.drop_tracker.window.as_ref().unwrap();
    assert_eq!(w.view(&mut tree).columns.len(), 3);
    assert!(ui.hud.drop_tracker.on_notify(Notify::Activated(clear)));
    frame(&mut ui, &mut tree, &mut kept);
    assert!(ui.hud.drop_tracker.log.drops().is_empty(), "cleared");
    assert!(kept.live.is_empty(), "no name kept after Clear");
    // A new map logs the agent again.
    ui.hud.drop_tracker.map_loaded();
    frame(&mut ui, &mut tree, &mut kept);
    assert_eq!(ui.hud.drop_tracker.log.drops().len(), 1);
    assert!(ui.hud.drop_tracker.on_notify(Notify::CloseClicked(window)));
    frame(&mut ui, &mut tree, &mut kept);
    assert!(ui.hud.drop_tracker.window.is_none());
    assert!(!QolPrefs::from_prefs(ui.options.prefs()).drops.window);
}
