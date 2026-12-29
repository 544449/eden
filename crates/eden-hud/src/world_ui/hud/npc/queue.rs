//! GWToolbox's `/dialog` (`eden_client::qol::dialog`) on the
//! NPC host. The typed command queues ids (talking to the selected NPC
//! first when no dialog is open, `CmdDialog`); each frame the queue answers
//! the open dialog with one of its own options, through the dialog's reply
//! (`CtoS 59` / `83`, as a click); when the server closes the dialog with
//! ids still queued, the last speaker is talked to again if within
//! `Range::Area` (`OnDialogClosedByServer`, `DialogModule.cpp` 100–110).
//!
//! Every send follows the player's own `/dialog` and stops 3 s after it
//! (`TIMEOUT_MS`): an empty queue sends nothing.
//!
//! **Deviation:** GWToolbox's `last_agent_id` is set when the dialog frame is
//! destroyed, after its `ResetDialog` has already zeroed the speaker on a sent
//! reply (`DialogModule.cpp` 86–98, 140); Eden keeps the last dialog's speaker.
//!
//! Source: GWToolbox++ (MIT). The area radius is the client's; GWCA uses 322.

use std::time::Instant;

use eden_client::chat::CommType;
use eden_client::eden_text::{EdenText, template};
use eden_client::game_order::GameOrder;
use eden_client::npc_dialog::{DialogUpdate, NpcDialogs};
use eden_client::qol::dialog::bounty::BountyFacts;
use eden_client::qol::dialog::{self, DialogCommand, DialogQueue};
use eden_client::ui_strings::Language;
use eden_client::ui_strings::WireText;

use super::NpcHost;
use crate::world_ui::WorldUi;

use eden_feeds::world_request::WorldRequest;

/// The area radius, game units: the client's skill-table radius; GWToolbox/GWCA use 322
/// (`Range::Area`).
pub(crate) const AREA_RANGE: f32 = 312.0;

/// `/dialog`'s state on the host.
#[derive(Debug)]
pub(super) struct Shortcuts {
    queue: DialogQueue,
    epoch: Instant,
    /// The last dialog's speaker (`last_agent_id`).
    speaker: Option<u32>,
    /// The server closed the dialog since the last frame.
    server_closed: bool,
    /// The chat's language for the syntax lines.
    language: Option<Language>,
    /// The open dialog's speaker and its coded name
    /// (`GetAgentEncName`, from the session's world).
    speaker_name: Option<(u32, WireText)>,
}

impl Default for Shortcuts {
    fn default() -> Self {
        Self {
            queue: DialogQueue::default(),
            epoch: Instant::now(),
            speaker: None,
            server_closed: false,
            language: None,
            speaker_name: None,
        }
    }
}

impl Shortcuts {
    /// Whole ms since the host began.
    fn now(&self) -> u64 {
        u64::try_from(self.epoch.elapsed().as_millis()).unwrap_or(u64::MAX)
    }

    /// One update into the session: a finalize that leaves no dialog open is
    /// the server's close (`kDialogBody` with no body); one that opens a
    /// dialog names its speaker. `true` when the open dialog changed.
    pub(super) fn apply(&mut self, dialogs: &mut NpcDialogs, update: DialogUpdate) -> bool {
        let finalize = matches!(update, DialogUpdate::Finalize { .. });
        let changed = dialogs.apply(update);
        if finalize {
            match dialogs.open() {
                Some(open) => self.speaker = Some(open.agent),
                None => self.server_closed = true,
            }
        }
        changed
    }

    /// The text language as the last frame saw it (English before one).
    pub(super) fn language(&self) -> Language {
        self.language.unwrap_or(Language(0))
    }

    /// `OnDialogSent`, for a reply the player clicked.
    pub(super) fn sent(&mut self, option: u32) {
        self.queue.sent(option);
    }
}

impl NpcHost {
    /// `Update`: one queued id the open dialog offers, answered as its click
    /// is (`on_notify`); the window closes with the session's dialog.
    pub(super) fn dialog_step(&mut self, now_ms: u64, effects: &[u32]) {
        // `AcceptFirstAvailableBounty`'s speaker and effects.
        let open = self.dialogs.open();
        let speaker = self
            .shortcuts
            .speaker_name
            .as_ref()
            .filter(|(agent, _)| open.is_some_and(|d| d.agent == *agent))
            .map(|(_, name)| name);
        let has_effect = |skill: u32| effects.contains(&skill);
        let facts = BountyFacts {
            speaker,
            has_effect: &has_effect,
        };
        let Some(option) = self.shortcuts.queue.update_with(open, Some(facts), now_ms) else {
            return;
        };
        let Some(r) = self.respond(option) else {
            return;
        };
        self.send_response(r.mode, option, "/dialog");
        self.shortcuts.sent(option);
        self.dirty = true;
    }

    /// GWToolbox's `SendDialog(dialog_id)` for the
    /// open dialog's `option`, sent as its click is; `false` (nothing sent)
    /// when the open dialog has no such option.
    pub(super) fn auto_reply(&mut self, option: u32) -> bool {
        let Some(r) = self.respond(option) else {
            return false;
        };
        self.send_response(r.mode, option, "locked chest");
        self.dirty = true;
        true
    }

    /// The server's close since the last frame, with ids still queued: the
    /// speaker to talk to again.
    fn closed_with_queue(&mut self) -> Option<u32> {
        let closed = std::mem::take(&mut self.shortcuts.server_closed);
        (closed && !self.shortcuts.queue.is_empty())
            .then_some(self.shortcuts.speaker)
            .flatten()
    }

    #[cfg(test)]
    pub(crate) fn queued_dialogs(&self) -> Vec<u32> {
        self.shortcuts.queue.ids().collect()
    }
}

impl WorldUi {
    /// GWToolbox's `/dialog` typed into the chat: answered here, never sent
    /// as a line. `false`: not `/dialog`.
    pub fn dialog_command(&mut self, typed: &[u16]) -> bool {
        let Some(command) = dialog::parse_command(typed) else {
            return false;
        };
        // `IsMapReady`: not while observing.
        if self.observer() {
            return true;
        }
        match command {
            DialogCommand::Syntax => {
                let language = self.hud.npc.shortcuts.language.unwrap_or(Language(0));
                for text in [EdenText::DialogSyntax, EdenText::DialogSyntaxTake] {
                    self.dialog_line(template(text, language));
                }
            }
            DialogCommand::Send(id) => {
                let now = self.hud.npc.shortcuts.now();
                self.dialog_send(id, now);
            }
        }
        true
    }

    /// The locked chest's key / lockpick option
    /// answered at once (`world_ui::auto_sends`); `false`: not offered.
    pub(in crate::world_ui) fn dialog_auto_reply(&mut self, option: u32) -> bool {
        self.hud.npc.auto_reply(option)
    }

    /// The chat's language as the last frame saw it (the
    /// syntax lines of `world_ui::chat_cmds`).
    pub(in crate::world_ui) fn chat_language(&self) -> Language {
        self.seen_language().unwrap_or(Language(0))
    }

    /// The language as the last frame saw it; `None` before the first.
    pub(in crate::world_ui) const fn seen_language(&self) -> Option<Language> {
        self.hud.npc.shortcuts.language
    }

    /// The dialog's replies since the last call (tests).
    #[cfg(test)]
    pub(in crate::world_ui) fn take_npc_orders(&mut self) -> Vec<GameOrder> {
        self.hud.npc.take_orders()
    }

    /// `CmdDialog`'s queueing at `now_ms`: with no dialog open, the selected
    /// agent is talked to first when it is an NPC within `Range::Area`.
    pub(in crate::world_ui) fn dialog_send(&mut self, id: u32, now_ms: u64) {
        if self.hud.npc.dialogs.open().is_none()
            && let Some(target) = self.selected.filter(|&t| self.dialog_npc_near(t))
        {
            self.dialog_interact(target);
        }
        self.hud.npc.shortcuts.queue.send(id, now_ms);
    }

    /// Each frame, before the window follows the session: the speaker talked
    /// to again after the server's close, then one queued reply.
    pub(in crate::world_ui) fn dialog_shortcuts(&mut self, language: Language) {
        self.hud.npc.shortcuts.language = Some(language);
        let now = self.hud.npc.shortcuts.now();
        self.dialog_frame(now);
    }

    /// [`Self::dialog_shortcuts`] at `now_ms`.
    pub(in crate::world_ui) fn dialog_frame(&mut self, now_ms: u64) {
        if let Some(speaker) = self.hud.npc.closed_with_queue()
            && self.dialog_within_area(speaker)
        {
            self.dialog_interact(speaker);
        }
        // The player's effects (`GetPlayerEffectBySkillId`).
        let effects: Vec<u32> = self
            .effect_host
            .effects()
            .iter()
            .map(|(skill, _)| skill.0)
            .collect();
        self.hud.npc.dialog_step(now_ms, &effects);
    }

    /// The open dialog's speaker's coded name from the
    /// session's world, read when the speaker changes.
    pub(in crate::world_ui) fn dialog_speaker_name(
        &mut self,
        world: &eden_session::session_world::SessionWorld,
    ) {
        let npc = &mut self.hud.npc;
        let Some(agent) = npc.dialogs.open().map(|d| d.agent) else {
            npc.shortcuts.speaker_name = None;
            return;
        };
        if npc
            .shortcuts
            .speaker_name
            .as_ref()
            .is_some_and(|(a, _)| *a == agent)
        {
            return;
        }
        npc.shortcuts.speaker_name = world.coded_name(agent).map(|name| (agent, name));
    }

    /// `GetTargetAsAgentLiving` with `Allegiance::Npc_Minipet`, within
    /// `Range::Area` of the controlled agent.
    fn dialog_npc_near(&self, agent: u32) -> bool {
        use eden_client::agent_text::filter::Relation;
        use eden_client::world_action::TargetKind;
        matches!(
            self.targeting.world_target(agent, false),
            Some(TargetKind::Living {
                relation: Some(Relation::Npc),
                ..
            })
        ) && self.dialog_within_area(agent)
    }

    /// `GetDistance(me, agent) < Range::Area`.
    fn dialog_within_area(&self, agent: u32) -> bool {
        let Some(me) = self.targeting.own() else {
            return false;
        };
        let (Some(a), Some(b)) = (self.targeting.position(me), self.targeting.position(agent))
        else {
            return false;
        };
        (a[0] - b[0]).hypot(a[1] - b[1]) < AREA_RANGE
    }

    /// `GW::Agents::InteractAgent`: `CtoS 57`, after the client-control removal
    /// as every player order.
    fn dialog_interact(&mut self, agent: u32) {
        tracing::info!(agent, "/dialog: CtoS 57 OrderInteract sent");
        self.requests.push(WorldRequest::StopClientControl);
        self.requests
            .push(WorldRequest::game(GameOrder::Interact { agent, call: 0 }));
    }

    /// `Log::Warning`: a local line, never sent (`ChatCommands.cpp` 2368).
    fn dialog_line(&mut self, text: &str) {
        self.chat.system_text(CommType::Global.wire(), text);
    }
}

#[cfg(test)]
mod tests {
    use eden_client::game_order::GameOrder;
    use eden_client::npc_dialog::{DialogMode, DialogUpdate, string_units};

    use crate::world_ui::WorldUi;

    fn u(s: &str) -> Vec<u16> {
        s.encode_utf16().collect()
    }

    /// The NPC's dialog opens with `options` (icon, id).
    fn open(ui: &mut WorldUi, options: &[(u32, u32)]) {
        let npc = &mut ui.hud.npc;
        let mut updates = vec![
            DialogUpdate::Data {
                units: string_units(0x100),
            },
            DialogUpdate::Finalize {
                mode: DialogMode::Interact,
                agent: 7,
            },
        ];
        updates.extend(options.iter().map(|&(icon, id)| DialogUpdate::Button {
            icon,
            units: Vec::new(),
            id,
            skill: eden_client::qol::dialog::bounty::NO_SKILL,
        }));
        for update in updates {
            npc.shortcuts.apply(&mut npc.dialogs, update);
        }
    }

    /// GWToolbox's `kSendDialog` hook finds the sent button by its id: the
    /// button `/dialog` answers keeps its text for the Completion window,
    /// once. Fails when `respond` does not keep it.
    #[test]
    fn a_sent_button_keeps_its_text_once() {
        let mut ui = WorldUi::default();
        open(&mut ui, &[]);
        let npc = &mut ui.hud.npc;
        let button = DialogUpdate::Button {
            icon: 1,
            units: string_units(0x200),
            id: 0x85,
            skill: eden_client::qol::dialog::bounty::NO_SKILL,
        };
        npc.shortcuts.apply(&mut npc.dialogs, button);
        let shown = npc
            .dialogs
            .open()
            .and_then(|d| d.options.first()?.text.clone());
        assert!(shown.is_some(), "the button's text validated");
        ui.dialog_send(0x85, 0);
        ui.dialog_frame(10);
        let sent = ui.hud.npc.take_sent_texts();
        assert_eq!(sent.first(), shown.as_ref());
        assert_eq!(sent.len(), 1);
        assert!(ui.hud.npc.take_sent_texts().is_empty(), "once");
    }

    /// `/dialog` is answered here and never goes out as a line; an
    /// open dialog is answered with the queued id through the dialog's own
    /// `CtoS 59`, once; with nothing typed, nothing is sent, and the queue
    /// ends 3 s after the command.
    ///
    /// Fails when the frame does not call `dialog_step`.
    #[test]
    fn dialog_answers_only_after_the_players_command() {
        let mut ui = WorldUi::default();
        open(&mut ui, &[(0x1, 0x84), (0x2, 0x85)]);
        for now in [0, 100, 5_000] {
            ui.dialog_frame(now);
            assert!(ui.hud.npc.take_orders().is_empty(), "nothing typed");
        }
        assert!(!ui.dialog_command(&u("/dialogs 1")), "not ours");
        assert!(ui.dialog_command(&u("/dialog")), "the syntax lines");
        assert_eq!(ui.hud.npc.queued_dialogs(), [0_u32; 0]);
        ui.dialog_send(0x85, 10_000);
        ui.dialog_frame(10_010);
        assert_eq!(
            ui.hud.npc.take_orders(),
            [GameOrder::InteractResponse { option: 0x85 }]
        );
        ui.dialog_frame(10_020);
        assert!(ui.hud.npc.take_orders().is_empty(), "once");
        assert!(ui.take_requests().is_empty(), "no line, no interact");
        // Queued with no dialog open: dropped after 3 s, nothing sent.
        ui.dialog_send(0x84, 20_000);
        ui.dialog_frame(23_001);
        open(&mut ui, &[(0x1, 0x84)]);
        ui.dialog_frame(23_002);
        assert!(ui.hud.npc.take_orders().is_empty(), "timed out");
    }

    /// `OnDialogClosedByServer`: the server's close with ids still queued
    /// names the last speaker (talked to again when within `Range::Area`);
    /// with nothing queued it names no one.
    ///
    /// Fails when the close is not recorded (`server_closed` never set).
    #[test]
    fn a_server_close_with_a_queue_names_the_speaker() {
        let mut ui = WorldUi::default();
        open(&mut ui, &[(0x1, 0x84)]);
        let close = |ui: &mut WorldUi| {
            let npc = &mut ui.hud.npc;
            npc.shortcuts.apply(
                &mut npc.dialogs,
                DialogUpdate::Finalize {
                    mode: DialogMode::Interact,
                    agent: 0,
                },
            );
        };
        close(&mut ui);
        assert_eq!(ui.hud.npc.closed_with_queue(), None, "nothing queued");
        open(&mut ui, &[(0x1, 0x84)]);
        ui.hud.npc.shortcuts.queue.send(0x86, 0);
        close(&mut ui);
        assert_eq!(ui.hud.npc.closed_with_queue(), Some(7));
        assert_eq!(ui.hud.npc.closed_with_queue(), None, "once");
    }

    /// `/dialog take` at the Luxon priest (no quest, no tick option)
    /// answers with the priest's chain through the dialog's own `CtoS 59`;
    /// a speaker other than the open dialog's is not taken as the priest;
    /// nothing goes out without the command. Catches the bounty not reached
    /// from the frame, or a stale speaker's name used.
    #[test]
    fn take_at_the_priest_answers_with_the_chain() {
        use eden_client::qol::dialog::bounty::{LUXON_PRIEST, priest_name};
        let mut ui = WorldUi::default();
        open(&mut ui, &[(0x1, 0x85), (0x1, 0x99)]);
        ui.hud.npc.shortcuts.speaker_name = Some((8, priest_name(LUXON_PRIEST)));
        ui.dialog_send(0, 0);
        ui.dialog_frame(1);
        ui.dialog_frame(2);
        assert!(ui.hud.npc.take_orders().is_empty(), "another speaker");

        let mut ui = WorldUi::default();
        open(&mut ui, &[(0x1, 0x85), (0x1, 0x99)]);
        ui.hud.npc.shortcuts.speaker_name = Some((7, priest_name(LUXON_PRIEST)));
        ui.dialog_frame(0);
        assert!(ui.hud.npc.take_orders().is_empty(), "nothing typed");
        ui.dialog_send(0, 10);
        ui.dialog_frame(11);
        ui.dialog_frame(12);
        assert_eq!(
            ui.hud.npc.take_orders(),
            [GameOrder::InteractResponse { option: 0x85 }]
        );
    }
}
