//! GWToolbox's "Gather Inventories" on the Account
//! Inventory window (`AccountInventoryWindow.cpp` 2050–2054, `Draw`
//! 2000–2009; rules in `eden_client::account_inv::gather`).
//!
//! - **The button** is under the window's list only while
//!   `EdenAccountInvGather` is on (off by default, **OURS**: GWToolbox always
//!   draws it); its press asks first (`ConfirmDialog`, a yes / no box). In
//!   an explorable area a second box asks as the Reroll window's does
//!   (`RerollWindow.cpp` `Draw` 522–527).
//! - **The scan**: each character is played as a reroll with no travel back
//!   and no rejoin (`WorldRequest::Gather`: the shell's Character Select,
//!   `CtoS 8`, then the screens' Play). Before each switch, and at the end,
//!   the snapshot is written (the next world reads it back: **OURS**; GWToolbox
//!   writes once, at the end). The next world gets the scan back
//!   (`WorldUi::set_gather`) once the screens played its character.
//! - While it runs a box says so; its Cancel stops it (GWToolbox's
//!   "Abort!": nothing more is sent). The end and a timeout are local chat
//!   lines (`Log::Info` / `Log::Warning`).
//!
//! Nothing is sent without the player's press and yes. No name is logged:
//! the scan holds card indices.
//!
//! Source: GWToolbox++ `Windows/AccountInventoryWindow.cpp` (`origin/dev`
//! `090f4ef59`).

use std::time::Instant;

use eden_client::account_inv::gather::{Gather, Seen, Step};
use eden_client::agent_text::filter::MissionMap;
use eden_client::chat::CommType;
use eden_client::eden_text::{EdenText, template};
use eden_client::item_drop::text::CANCEL;
use eden_client::options::{EdenPref, PrefId};
use eden_client::salvage::{CONFIRM_NO, CONFIRM_YES};
use eden_client::ui_strings::{Language, StringKey};
use eden_ui::game::dlg_msg::{MsgBox, SLOT_NO, SLOT_YES};
use eden_ui::game::{Notify, Tree};

use super::super::{WorldRequest, WorldUi};
use eden_base::world_types::PlayedCard;

/// The boxes' identities (**OURS**).
pub const PROMPT_NAME: &str = "EdenGatherPrompt";
pub const BUSY_NAME: &str = "EdenGatherBusy";

/// Which question a yes / no box asks.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Ask {
    /// The button's `ConfirmDialog`.
    Gather,
    /// "You're currently in an explorable area…".
    Explorable,
}

/// The scan in this world, its boxes and what was pressed since the last
/// frame.
#[derive(Debug, Default)]
pub struct GatherHost {
    /// The account's characters and the one playing (the shell's last Play).
    roster: Option<PlayedCard>,
    scan: Option<Gather>,
    prompt: Option<(MsgBox, Ask)>,
    busy: Option<MsgBox>,
    /// The window's button.
    pressed: bool,
    /// A box's answer: which, yes.
    answer: Option<(Ask, bool)>,
    /// The busy box's Cancel.
    cancelled: bool,
    /// Snapshots read in this world.
    pub captures: u32,
    /// The chat lines written (tests).
    #[cfg(any(test, feature = "test-support"))]
    pub lines: Vec<EdenText>,
}

impl GatherHost {
    /// A notify on the button or a box; `true` when taken.
    pub(super) fn on_notify(&mut self, button: bool, notify: Notify) -> bool {
        if button {
            self.pressed = true;
            return true;
        }
        if let Some((b, ask)) = self.prompt.as_ref()
            && b.owns(notify)
        {
            self.answer = Some((*ask, b.pressed(notify) == Some(SLOT_YES)));
            return true;
        }
        if self.busy.as_ref().is_some_and(|b| b.owns(notify)) {
            self.cancelled = true;
            return true;
        }
        false
    }

    /// Whether a scan runs in this world.
    pub const fn running(&self) -> bool {
        self.scan.is_some()
    }
}

impl WorldUi {
    /// The shell's hand-off when a world is shown: a scan in flight is kept
    /// only when the screens played its reroll (`played`), else it stops.
    pub fn gather_hand_off(scan: Option<Gather>, played: bool) -> Option<Gather> {
        let scan = scan?;
        if !played {
            tracing::info!("gather inventories: the reroll was not played; stopped");
            return None;
        }
        Some(scan)
    }

    /// The account's characters (the roster of the last Play) and, from
    /// `Self::gather_hand_off`, the scan this world's character continues.
    pub fn set_gather(&mut self, roster: Option<PlayedCard>, scan: Option<Gather>) {
        let host = &mut self.account_inv.gather;
        host.roster = roster;
        host.scan = scan.map(|mut s| {
            s.arrived(Instant::now());
            s
        });
    }

    /// A yes / no box asking `ask`.
    fn gather_ask(&mut self, tree: &mut Tree, ask: Ask) {
        let text = match ask {
            Ask::Gather => EdenText::AccountInvGatherPrompt,
            Ask::Explorable => EdenText::RerollExplorablePrompt,
        };
        let buttons = [(SLOT_YES, CONFIRM_YES), (SLOT_NO, CONFIRM_NO)];
        let b = MsgBox::open(
            tree,
            PROMPT_NAME,
            StringKey::Eden { text, num: None },
            &buttons,
        );
        self.account_inv.gather.prompt = Some((b, ask));
    }

    /// A local chat line (`Log::Info` / `Log::Warning`).
    fn gather_line(&mut self, tree: &Tree, text: EdenText) {
        let language = Language(u8::try_from(tree.scale().inputs.language).unwrap_or(0));
        #[cfg(any(test, feature = "test-support"))]
        self.account_inv.gather.lines.push(text);
        self.chat
            .system_text(CommType::Global.wire(), template(text, language));
    }

    /// `GatherAllInventories`: the scan from the playing character.
    fn gather_begin(&mut self) {
        let host = &mut self.account_inv.gather;
        let Some(roster) = host.roster.as_ref() else {
            return;
        };
        let tables = eden_maps::maps_hud::map_tables();
        let flags = |m: u16| tables.zone(u32::from(m)).map(|z| z.flags);
        host.scan = Gather::begin(
            roster.roster.characters(),
            roster.index,
            &flags,
            Instant::now(),
        );
        if let Some(s) = host.scan.as_ref() {
            tracing::info!(characters = s.remaining(), "gather inventories: started");
        }
    }

    /// The window's button by its switch (the shot page draws it whatever
    /// the switch); whether it is on.
    pub(super) fn gather_button(&mut self, tree: &mut Tree) -> bool {
        let on = self.account_inv.shot
            || self
                .options
                .prefs()
                .get(PrefId::Eden(EdenPref::AccountInvGather))
                != 0;
        if let Some(w) = self.account_inv.window.as_mut() {
            let label = on.then_some(StringKey::Eden {
                text: EdenText::AccountInvGather,
                num: None,
            });
            w.set_button(tree, label);
        }
        on
    }

    /// Each frame, after the snapshot: the button, the answers, the busy
    /// box, and the scan's step.
    pub(super) fn gather_frame(&mut self, tree: &mut Tree, instance: MissionMap) {
        let on = self.gather_button(tree);
        let host = &mut self.account_inv.gather;
        let pressed = std::mem::take(&mut host.pressed) && on && !host.running();
        if pressed && host.prompt.is_none() {
            self.gather_ask(tree, Ask::Gather);
        }
        if let Some((ask, yes)) = self.account_inv.gather.answer.take() {
            if let Some((b, _)) = self.account_inv.gather.prompt.take() {
                b.close(tree);
            }
            match (ask, yes) {
                (Ask::Gather, true) if instance == MissionMap::Explorable => {
                    self.gather_ask(tree, Ask::Explorable);
                }
                (Ask::Gather | Ask::Explorable, true) => self.gather_begin(),
                _ => {}
            }
        }
        if std::mem::take(&mut self.account_inv.gather.cancelled)
            && self.account_inv.gather.scan.take().is_some()
        {
            tracing::info!("gather inventories: cancelled");
        }
        self.gather_busy(tree);
        self.gather_step(tree, instance);
    }

    /// The busy box while a scan runs.
    fn gather_busy(&mut self, tree: &mut Tree) {
        let host = &mut self.account_inv.gather;
        match (host.running(), host.busy.is_some()) {
            (true, false) => {
                host.busy = Some(MsgBox::open(
                    tree,
                    BUSY_NAME,
                    StringKey::Eden {
                        text: EdenText::AccountInvGatherBusy,
                        num: None,
                    },
                    &[(SLOT_NO, CANCEL)],
                ));
            }
            (false, true) => {
                if let Some(b) = host.busy.take() {
                    b.close(tree);
                }
            }
            _ => {}
        }
    }

    /// The scan's step: a switch writes the snapshot and asks the shell;
    /// the end writes it and says so; a timeout says so.
    fn gather_step(&mut self, tree: &mut Tree, instance: MissionMap) {
        let host = &mut self.account_inv;
        let Some(scan) = host.gather.scan.as_mut() else {
            return;
        };
        let seen = Seen {
            ready: instance != MissionMap::Loading && host.character.is_some(),
            playing: host.gather.roster.as_ref().map(|r| r.index),
            captured: host.gather.captures > 0,
        };
        match scan.step(seen, Instant::now()) {
            Some(Step::Switch(slot)) => {
                host.save_inventory();
                if let Some(scan) = host.gather.scan.take() {
                    tracing::info!(slot, left = scan.remaining(), "gather inventories: next");
                    self.requests.push(WorldRequest::Gather {
                        slot,
                        scan: Box::new(scan),
                    });
                }
            }
            Some(Step::Done) => {
                host.save_inventory();
                host.gather.scan = None;
                tracing::info!("gather inventories: completed");
                self.gather_line(tree, EdenText::AccountInvGatherDone);
            }
            Some(Step::TimedOut) => {
                host.gather.scan = None;
                tracing::warn!("gather inventories: timed out");
                self.gather_line(tree, EdenText::AccountInvGatherTimeout);
            }
            None => {}
        }
        self.gather_busy(tree);
    }
}
