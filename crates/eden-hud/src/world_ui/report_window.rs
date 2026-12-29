//! The client's report window's host (`eden_ui::game::report_window`, the
//! rules `eden_client::report`): opened by Party Search's "Report", by
//! `/report` on the chat's whisper tab and by the server (`253 VoteBegin`,
//! which alone says whether Leeching can be picked).
//!
//! A report can harm the player it names, so only the "Report" button sends
//! it, once, and the window closes. Opening it, picking a reason and
//! "Cancel" send nothing. The name is never logged.
//!
//! The last pick is kept for the next window until the login screen.
//! The client saves it with the account's options; Eden does not, as a pick
//! would then send something.

use eden_client::guild_window::{Arg, coded_wire};
use eden_client::report::{Reason, Reported};
use eden_client::ui_strings::{StringKey, StringService, WireHandle};
use eden_link::game::{CharacterMisc, ItemMessage};
use eden_ui::game::report_window::{ReportNotify, ReportView, ReportWindow, TITLE};
use eden_ui::game::{GameInput, Notify, Resources, Tree};

use super::{WorldRequest, WorldUi};

/// The shot pages: as the client's own buttons open it, the pointer on the
/// greyed Leeching for its tip, and as the server opens it with Leeching.
pub(crate) const SHOT_PAGES: [&str; 3] = [
    "report_window",
    "report_window_tip",
    "report_window_leeching",
];
/// The page with the tip.
const SHOT_TIP: usize = 1;
/// The page the server opened.
const SHOT_SERVER: usize = 2;
/// The shot pages' name.
const SHOT_NAME: &str = "Invented Name";

/// The window, while open.
#[derive(Debug, Default)]
pub(crate) struct ReportHost {
    /// The player it is about; the window is open while there is one.
    about: Option<Reported>,
    window: Option<ReportWindow>,
    title: Option<WireHandle>,
    picked: Reason,
    /// `about` or `picked` is not yet shown.
    stale: bool,
    /// The shot page.
    shot: Option<usize>,
}

impl ReportHost {
    /// Closes the window.
    fn close(&mut self, tree: &mut Tree) {
        self.about = None;
        self.shot = None;
        if let Some(w) = self.window.take() {
            w.close(tree);
        }
    }
}

impl WorldUi {
    /// The last picked reason, for the next world.
    pub const fn report_picked(&self) -> Reason {
        self.report.picked
    }

    /// The last world's pick.
    pub const fn set_report_picked(&mut self, picked: Reason) {
        self.report.picked = picked;
    }

    /// Opens the window about the player `name` at the next frame; an open
    /// one changes to that player. Nothing without a name.
    pub(super) fn report_open(&mut self, name: &[u16], leeching: bool) {
        let Some(about) = Reported::new(name, leeching) else {
            return;
        };
        tracing::info!(leeching, "the report window opens");
        self.report.about = Some(about);
        self.report.stale = true;
    }

    /// `253`: the server opens the window.
    pub(super) fn report_item(&mut self, m: &ItemMessage) {
        if let ItemMessage::Service(CharacterMisc::VoteBegin { text, flag }) = m {
            self.report_open(&text.0, *flag != 0);
        }
    }

    /// The open window's texts and layout, each frame.
    pub(super) fn report_frame(
        &mut self,
        tree: &mut Tree,
        res: &mut Resources,
        service: &mut StringService,
    ) {
        let host = &mut self.report;
        let fresh = host.about.filter(|_| host.stale);
        if (host.about.is_none() || fresh.is_some())
            && let Some(title) = host.title.take()
        {
            service.release(title);
        }
        if let Some(about) = fresh {
            host.stale = false;
            host.title = coded_wire(TITLE, &[(7, Arg::Literal(about.name()))])
                .map(|text| service.submit_wire(text));
            let view = ReportView {
                title: host.title.map(StringKey::Wire),
                picked: about.shown(host.picked),
                leeching: about.leeching(),
            };
            let window = host.window.get_or_insert_with(|| ReportWindow::open(tree));
            window.set(tree, view);
        }
        let Some(w) = host.window.as_ref() else {
            return;
        };
        w.layout(tree, res);
        if host.shot == Some(SHOT_TIP)
            && let Some(r) = w.row(Reason::Leeching).and_then(|id| tree.abs_rect(id))
        {
            let k = tree.scale().px_per_unit;
            let at = [(r.x + r.h * 0.5) * k, (r.y + r.h * 0.5) * k];
            let _ = tree.input(GameInput::PointerMoved(at));
        }
    }

    /// The shot's strings landed: the open window measures its texts again,
    /// as [`Self::report_frame`] does each frame in the game. `true` when one
    /// is open.
    pub(super) fn report_relayout(&self, tree: &mut Tree, res: &mut Resources) -> bool {
        let Some(w) = self.report.window.as_ref() else {
            return false;
        };
        w.layout(tree, res);
        true
    }

    /// The window's clicks.
    pub(super) fn report_notify(&mut self, tree: &mut Tree, n: Notify) -> bool {
        let window = self.report.window.as_ref();
        let Some(asked) = window.and_then(|w| w.notify(n)) else {
            return false;
        };
        match asked {
            ReportNotify::Pick(reason) => {
                self.report.picked = reason;
                self.report.stale = true;
            }
            ReportNotify::Report => {
                // Taken: a second press finds no one to report.
                let about = self.report.about.take();
                if let Some(about) = about.filter(|_| self.report.shot.is_none()) {
                    tracing::info!("a report sent");
                    let order = about.order(self.report.picked);
                    self.requests.push(WorldRequest::game(order));
                }
                self.report.close(tree);
            }
            ReportNotify::Closed => self.report.close(tree),
        }
        true
    }

    /// Opens shot page `page` (an index into [`SHOT_PAGES`]).
    pub(super) fn report_shot(&mut self, page: usize) {
        let server = page == SHOT_SERVER;
        let name: Vec<u16> = SHOT_NAME.encode_utf16().collect();
        self.report.picked = if server {
            Reason::Leeching
        } else {
            Reason::VerbalAbuse
        };
        self.report_open(&name, server);
        self.report.shot = Some(page);
    }

    /// Closes the shot page's window.
    pub(super) fn report_close_shot(&mut self, tree: &mut Tree) {
        self.report.close(tree);
    }
}

#[cfg(test)]
mod tests;
