//! The Announcement window (`eden_ui::game::announcement`) on the world UI.
//!
//! - **The wire**: `51 Announcement` (the item feed) carries the coded
//!   text. One announcement shows at a time, the newest: a new one replaces
//!   the open one.
//! - **Close.** The close box and the close-UI key (`close_ui`: a dialog with
//!   a close box). No reopen at a map's load: the dialog keeps no open state.
//!
//! Eden-original glue; the rules are the window module's.

use eden_client::ui_strings::{StringKey, StringService, WireHandle};
use eden_feeds::wire_release::release_all;
use eden_link::game::{CharacterMisc, ItemMessage};
use eden_ui::game::announcement::AnnouncementWindow;
use eden_ui::game::{Notify, Resources, Tree};

use super::super::WorldUi;

/// The window while open, its text's handle, and what waits.
#[derive(Debug, Default)]
pub(crate) struct AnnouncementHost {
    window: Option<(AnnouncementWindow, WireHandle)>,
    /// The newest announcement's coded text, not shown yet.
    pending: Option<Vec<u16>>,
    /// Handles of closed windows, released at the next frame.
    released: Vec<WireHandle>,
}

impl AnnouncementHost {
    /// The close box: `true` when it was the window's.
    pub(crate) fn on_notify(&mut self, tree: &mut Tree, notify: Notify) -> bool {
        if !self
            .window
            .as_ref()
            .is_some_and(|(w, _)| w.close_clicked(notify))
        {
            return false;
        }
        if let Some((w, h)) = self.window.take() {
            w.close(tree);
            self.released.push(h);
        }
        true
    }

    /// The open window (a probe).
    #[cfg(test)]
    pub(super) fn window(&self) -> Option<&AnnouncementWindow> {
        self.window.as_ref().map(|(w, _)| w)
    }
}

impl WorldUi {
    /// One item message: `51`.
    pub(in crate::world_ui) fn announcement_item(&mut self, m: &ItemMessage) {
        if let ItemMessage::Service(CharacterMisc::Announcement { text }) = m {
            tracing::info!(units = text.0.len(), "StoC 51 announcement");
            self.hud.announcement.pending = Some(text.0.clone());
        }
    }

    /// Each frame: a new announcement replaces the open one; the text's
    /// wrapped height and the layout.
    pub fn announcement_frame(
        &mut self,
        tree: &mut Tree,
        res: &mut Resources,
        service: &mut StringService,
    ) {
        let host = &mut self.hud.announcement;
        if let Some(units) = host.pending.take() {
            if let Some((w, h)) = host.window.take() {
                w.close(tree);
                host.released.push(h);
            }
            if let Some(wire) = eden_client::agent_text::names::wire_name(&units) {
                let h = service.submit_wire(wire);
                let w = AnnouncementWindow::open(tree, StringKey::Wire(h));
                host.window = Some((w, h));
            } else {
                tracing::warn!("StoC 51 announcement: the text does not validate");
            }
        }
        release_all(service, host.released.drain(..));
        if let Some((w, _)) = host.window.as_mut() {
            w.measure(tree, res);
        }
    }
}

#[cfg(test)]
mod tests {
    use eden_client::ui_strings::StringService;
    use eden_link::game::{CharacterMisc, ItemMessage};
    use eden_link::guild::EncodedText;
    use eden_ui::game::Notify;

    use crate::world_ui::WorldUi;
    use crate::world_ui::test_support::on_1024x768 as tree;
    use eden_ui::game::test_support::stepped_resources as res;

    fn announcement(id: u16) -> ItemMessage {
        // A coded literal (one character), terminated.
        ItemMessage::Service(CharacterMisc::Announcement {
            text: EncodedText(vec![0x108, 0x107, id, 1]),
        })
    }

    /// `51`: the window opens with the text; a second replaces the first
    /// (one window); the close box closes it and frees the text. Fails when the
    /// old one is not closed (two windows).
    #[test]
    fn the_newest_announcement_replaces_the_open_one() {
        let mut res = res();
        let mut tree = tree(&res);
        let mut service = StringService::unavailable();
        let mut ui = WorldUi::default();
        ui.announcement_item(&announcement(0x41));
        ui.announcement_frame(&mut tree, &mut res, &mut service);
        let first = ui.hud.announcement.window().expect("open").window;
        assert_eq!(service.wires(), 1);
        ui.announcement_item(&announcement(0x42));
        ui.announcement_frame(&mut tree, &mut res, &mut service);
        let second = ui.hud.announcement.window().expect("open").window;
        assert_eq!(tree.rect(first), None);
        assert!(tree.rect(second).is_some());
        assert_eq!(service.wires(), 1);
        let root = tree.root();
        assert_eq!(tree.find_child_by_name(root, "Announcement"), Some(second));
        assert!(
            ui.hud
                .on_notify(&mut tree, Notify::CloseClicked(second), None)
        );
        ui.announcement_frame(&mut tree, &mut res, &mut service);
        assert!(ui.hud.announcement.window().is_none());
        assert_eq!(tree.rect(second), None);
        assert_eq!(service.wires(), 0);
    }
}
