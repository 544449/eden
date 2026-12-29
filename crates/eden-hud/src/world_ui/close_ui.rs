//! The game view's close-UI key.
//!
//! - It walks the floating dialogs, skipping `DlgTrade` and, with `gamepad`,
//!   `PartyMinions`; every existing child that is not a pinned dialog has its
//!   frame closed (with `gamepad`, cursor mode left first).
//! - Then it closes the chat frame and returns whether it closed a dialog.
//! - Callers: `CloseAllPanels` (`0x85`) with `gamepad = 0`; B's `0x12e` with
//!   `1`, as its fourth try, and when nothing closed, the cancel action.
//!
//! Eden has no dialog-row table: a "dialog" here is a root window
//! ([`eden_ui::game::widgets::window_frame::Window`]) with a close box
//! (`style::BUTTON_AREA`), shown and unpinned, and no GWToolbox window (those ignore the client's
//! key, as in GWToolbox); it is closed through [`Tree::close`], the same record and
//! [`eden_ui::game::Notify::CloseClicked`] its close box gives, so each host closes its own state.

use eden_ui::game::widgets::window_frame::style;
use eden_ui::game::window_styles::WindowKind;
use eden_ui::game::{FrameId, Resources, Tree};

use super::WorldUi;
use eden_feeds::ui_content::Content as _;

/// The trade window's frame name: never closed.
const TRADE: &str = "DlgTrade";
/// The party minions window's frame name: kept by the gamepad's close.
const PARTY_MINIONS: &str = "PartyMinions";

/// The shown, unpinned root dialogs the close-UI key `(gamepad)` closes.
pub(super) fn closable(tree: &mut Tree, gamepad: bool) -> Vec<FrameId> {
    let root = tree.root();
    let children = tree.children(root).to_vec();
    let mut out = Vec::new();
    for f in children {
        let named = match tree.name(f) {
            Some(TRADE) => false,
            Some(PARTY_MINIONS) => !gamepad,
            _ => true,
        };
        // A GWToolbox window ignores the client's close-UI key, as in GWToolbox.
        let toolbox = tree
            .nonclient(f)
            .is_some_and(|n| matches!(n.kind, WindowKind::Toolbox | WindowKind::ToolboxFixed));
        if !named || toolbox || !tree.visible(f) {
            continue;
        }
        let dialog = tree
            .window_chrome(f)
            .is_some_and(|w| !w.pinned() && w.style() & style::BUTTON_AREA != 0);
        if dialog {
            out.push(f);
        }
    }
    out
}

impl WorldUi {
    /// The close-UI key: every closable dialog's close box; whether one closed.
    pub(super) fn close_ui(&mut self, tree: &mut Tree, res: &mut Resources, gamepad: bool) -> bool {
        let frames = closable(tree, gamepad);
        for &frame in &frames {
            let closed = tree.close(frame);
            self.on_notify(tree, res, closed);
        }
        // Then the chat frame closes.
        self.chat.close_state(tree);
        // The Book window (assumed not a floating dialog).
        let book = self.book_close_key();
        !frames.is_empty() || book
    }
}

#[cfg(test)]
mod tests {
    use crate::world_ui::test_support::stepped_1024x768 as tree;
    use eden_ui::game::text::LabelText;
    use eden_ui::game::widgets::window_frame::{Window, style};
    use eden_ui::game::{FrameSpec, Rect, TextSource, Tree};

    fn window(
        tree: &mut Tree,
        style_bits: u32,
        name: Option<&'static str>,
    ) -> eden_ui::game::FrameId {
        let root = tree.root();
        let control = Window::new(
            LabelText::Authored(eden_client::ui_art::RichText::default()),
            TextSource::Runtime,
            style_bits,
            [0; 4],
        );
        let id = tree.add(
            root,
            FrameSpec::new(Rect::new(0.0, 0.0, 100.0, 100.0), Box::new(control)),
        );
        tree.set_identity(id, None, name);
        id
    }

    /// The close-UI key: a dialog with a close box closes;
    /// one without (a HUD window) stays; `DlgTrade` never closes;
    /// `PartyMinions` closes from `CloseAllPanels` but not from B. Fails
    /// without the name match.
    #[test]
    fn close_ui_takes_the_dialogs_but_trade() {
        let mut t = tree();
        let dialog = window(&mut t, style::BUTTON_AREA | style::CAPTION, None);
        let _hud = window(&mut t, style::CAPTION, None);
        let _trade = window(&mut t, style::BUTTON_AREA, Some(super::TRADE));
        let minions = window(&mut t, style::BUTTON_AREA, Some(super::PARTY_MINIONS));
        assert_eq!(super::closable(&mut t, false), [dialog, minions]);
        assert_eq!(super::closable(&mut t, true), [dialog]);
    }

    /// GWToolbox windows ignore the client's close-UI key, as in GWToolbox:
    /// a client dialog closes; a Toolbox-kind window, bare or under a host's
    /// chrome (the notepad), stays. Fails without the kind check.
    #[test]
    fn close_ui_leaves_gwtoolbox_windows_open() {
        use eden_ui::game::window_styles::WindowKind;
        use eden_ui::game::{FrameSpec, Nonclient};
        let mut t = tree();
        let framed = |t: &mut Tree, kind: WindowKind| {
            let control = Window::new(
                LabelText::Authored(eden_client::ui_art::RichText::default()),
                TextSource::Runtime,
                style::BUTTON_AREA | style::CAPTION,
                [0; 4],
            );
            let mut spec = FrameSpec::new(Rect::new(0.0, 0.0, 300.0, 200.0), Box::new(control));
            spec.nonclient = Some(Nonclient::new(
                Rect::new(0.0, 0.0, 0.0, 20.0),
                kind,
                [0.0; 2],
            ));
            let root = t.root();
            t.add(root, spec)
        };
        let client = framed(&mut t, WindowKind::Style(0));
        let _bare = framed(&mut t, WindowKind::Toolbox);
        let _fixed = framed(&mut t, WindowKind::ToolboxFixed);
        let _notepad = eden_ui::game::notepad::NotepadWindow::open(
            &mut t,
            "Notepad",
            eden_client::qol::notepad::Notes::default(),
            0,
        );
        assert_eq!(super::closable(&mut t, false), [client]);
        assert_eq!(super::closable(&mut t, true), [client]);
    }
}
