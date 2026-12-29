//! `/tb reset` and `/tb reset all` on the HUD: the saved places dropped and
//! the open windows, widgets and buttons back at their defaults. What is
//! shown, collapsed and locked stays so. Nothing is sent.

use eden_client::options::{CLOCK_PLACE_PREFS, PrefId, toolbox_window};
use eden_ui::game::Tree;
use eden_ui::game::main_window::FRAME_NAME;

use super::main_window::COLLAPSED_KEY;
use crate::world_ui::WorldUi;
use crate::world_ui::hud::qol_layout::is_lock;

impl WorldUi {
    /// GWToolbox's main window has no saved place any more; an open one
    /// closes, and the next frame opens it at its default.
    pub(in crate::world_ui) fn reset_main_window(&mut self, tree: &mut Tree) {
        let qol = &mut self.hud.qol;
        qol.layout.forget(|name| name != FRAME_NAME);
        qol.main_window.close_menu(tree);
    }

    /// Every window, widget and button at its default place.
    pub(in crate::world_ui) fn reset_every_place(&mut self, tree: &mut Tree) {
        // No window follows a client frame any more.
        for slot in 0..toolbox_window::SLOTS {
            let snap = PrefId::ToolboxWindow(slot, toolbox_window::SNAP_FRAME);
            if self.options.pref(snap) != 0 {
                self.options.set_pref(snap, 0);
            }
        }
        for pref in CLOCK_PLACE_PREFS {
            self.options.set_pref(PrefId::Eden(pref), 0);
        }
        let qol = &mut self.hud.qol;
        qol.layout
            .forget(|name| name == COLLAPSED_KEY || is_lock(name));
        qol.main_window.close_menu(tree);
        qol.main_window.close_buttons(tree);
        qol.clock.close(tree);
        let widgets = [
            &mut qol.health,
            &mut qol.distance,
            &mut qol.corpses,
            &mut qol.server_info,
        ];
        for widget in widgets.into_iter().flatten() {
            widget.reset_place(tree);
        }
        qol.layout.reset_named(tree);
        self.hud.heroes.forget_places();
        tree.reset_places();
    }
}

#[cfg(test)]
#[allow(clippy::expect_used, reason = "test fixtures")]
mod tests {
    use eden_client::options::{EdenPref, PrefId};
    use eden_ui::game::dlg_msg::{SLOT_NO, SLOT_YES};
    use eden_ui::game::layout::WindowKey;
    use eden_ui::game::{Notify, Rect, ScaleInputs, Tree, UiScale, UiScaleLevel};

    use crate::world_ui::WorldUi;

    const KEY: WindowKey = WindowKey(1);

    /// `/tb reset all` asks first: No moves nothing, Yes drops every saved
    /// place; `/tb reset` hides the main window and opens Options. Nothing is
    /// sent. Catches a reset without the question or after No.
    #[test]
    fn every_place_is_reset_only_after_yes() {
        let res = eden_ui::game::test_support::stepped_resources();
        let mut tree = Tree::new(UiScale::new(
            ScaleInputs::desktop(UiScaleLevel::Normal),
            &res.heights(0),
            [1280, 800],
        ));
        let mut ui = WorldUi::default();
        let place = [10, 20, 30, 40];
        ui.hud.qol.layout.put("TimerWidget", place);
        ui.hud.qol.layout.put("TimerWidgetLock", [0, 1, 0, 0]);
        let body = eden_ui::game::FrameSpec::new(
            Rect::new(100.0, 100.0, 50.0, 50.0),
            Box::new(eden_ui::game::widgets::panel::Panel::new(0, None)),
        );
        let root = tree.root();
        let window = tree.add(root, body);
        tree.set_window_key(window, KEY);
        tree.set_window_rect(window, Rect::new(300.0, 300.0, 50.0, 50.0));
        let typed: Vec<u16> = "/tb reset all".encode_utf16().collect();

        for (answer, stays) in [(SLOT_NO, true), (SLOT_YES, false)] {
            assert!(ui.chat_command(&typed));
            ui.tb_reset_frame(&mut tree);
            let button = ui.tb_reset_button(answer).expect("the box");
            assert_eq!(ui.hud.qol.layout.get("TimerWidget"), Some(place), "asked");
            assert!(ui.tb_reset_notify(Notify::Activated(button)));
            ui.tb_reset_frame(&mut tree);
            let kept = ui.hud.qol.layout.get("TimerWidget").is_some();
            assert_eq!(kept, stays);
            let x = tree.rect(window).expect("open").x;
            assert_eq!((x - 300.0).abs() < 0.5, stays);
        }
        assert!(
            ui.hud.qol.layout.get("TimerWidgetLock").is_some(),
            "locks stay"
        );

        ui.set_option_pref(PrefId::Eden(EdenPref::MainWindow), 1);
        let typed: Vec<u16> = "/tb reset".encode_utf16().collect();
        assert!(ui.chat_command(&typed));
        ui.tb_reset_frame(&mut tree);
        assert_eq!(ui.options.pref(PrefId::Eden(EdenPref::MainWindow)), 0);
        assert!(ui.options.is_open());
        assert!(ui.take_requests().is_empty(), "nothing sent");
    }
}
