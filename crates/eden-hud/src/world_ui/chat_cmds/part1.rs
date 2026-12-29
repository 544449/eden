//! GWToolbox's chat commands part 1 in the world
//! (`eden_client::qol::chat_commands`' rules; `ChatCommands.cpp`).
//! The command marks what it asks
//! for; the next frame with the tree and the strings answers it
//! ([`super::super::WorldUi::chat_cmds_part1_frame`]):
//!
//! - `/enter`: outside the scroll outposts, the party window's own mission
//!   button press (`CtoS 165 {1}`, through the completed-mission prompt as a
//!   click is: GWCA's `EnterChallenge` clicks the `PartyMission` button); in
//!   them, `/enter fow|uw` uses the scroll (`CtoS 126`).
//! - `/button <label>…`: each label's frame (GWCA `GetFrameByLabel`, the
//!   authored names Eden's frames carry) clicked, as its parent sees a click.
//! - `/chat <tab>`: the chat starts a message on that tab.
//! - `/duncan`: one party line (`CtoS 100`, `'#'`), once the quest's name
//!   and status text have decoded. **Logged without its text** (the decoded
//!   quest name, as `/quest`'s lines).
//! - `/tb`: Eden's GWToolbox switches (`EdenPref::MainWindow`, the windows);
//!   `/tb reset` puts the main window and Options back at their default
//!   places, `/tb reset all` (OURS) every window, after a yes/no box.
//!
//! Eden-original glue; the rules are `eden_client::qol::chat_commands`'.

use eden_client::agent_text::filter::MissionMap;
use eden_client::agent_text::names::wire_name;
use eden_client::chat::ChatTab;
use eden_client::eden_text::EdenText;
use eden_client::inventory::ItemOrder;
use eden_client::options::{EdenPref, PrefId};
use eden_client::qol::chat_commands::{
    self, BUTTON_SYNTAX, CHAT_TAB_SYNTAX, EnterInputs, EnterPlan, TB_SYNTAX, TbCommand,
    ToggleAction, duncan, enter,
};
use eden_client::salvage::{CONFIRM_NO, CONFIRM_YES};
use eden_client::session::flow::PartyCommand;
use eden_client::ui_strings::{StringKey, StringService, WireHandle};
use eden_feeds::wire_release::release_all;
use eden_ui::game::dlg_msg::{MsgBox, SLOT_NO, SLOT_YES};
use eden_ui::game::strings::{StringState, plain_text};
use eden_ui::game::{Notify, Resources, Tree};

use super::super::{WorldRequest, WorldUi};
use eden_feeds::ui_content::Content;

/// `/duncan`'s decodes in flight.
#[derive(Debug)]
struct DuncanWait {
    /// [`duncan::NAME`]'s handle (`None`: it did not validate).
    name: Option<WireHandle>,
    /// The quest's status text: `None` without the quest, `Some(None)` with
    /// no text yet (every step open, as `ParseQuestObjectives` returns none).
    #[allow(clippy::option_option, reason = "not composed / none / a handle")]
    objectives: Option<Option<WireHandle>>,
}

/// What the part-1 commands asked for, answered next frame.
#[derive(Debug, Default)]
#[allow(clippy::struct_excessive_bools, reason = "one flag per command asked")]
pub(crate) struct Part1Host {
    /// `/enter`: the mission button press.
    enter: bool,
    /// `/button`'s labels, in order.
    buttons: Vec<String>,
    /// `/chat`'s tab.
    tab: Option<ChatTab>,
    /// `/duncan` asked (its keys are submitted with the strings).
    duncan: bool,
    /// `/duncan`'s decodes.
    duncan_wait: Option<DuncanWait>,
    /// `/tb reset`.
    reset: bool,
    /// `/tb reset all`: the question to open, its box, and its answer (yes:
    /// `true`).
    reset_all: bool,
    reset_box: Option<MsgBox>,
    reset_answer: Option<bool>,
}

/// The `/tb reset all` box's identity (**OURS**).
const RESET_NAME: &str = "EdenResetPlacesPrompt";
/// The box's shot page.
pub(crate) const RESET_SHOT_PAGE: &str = "tb_reset_all";

/// A decoded key's plain text: `None` while pending; empty when it failed
/// or there is none.
fn decoded(res: &mut Resources, handle: Option<WireHandle>) -> Option<String> {
    let Some(h) = handle else {
        return Some(String::new());
    };
    match res.strings().get(StringKey::Wire(h)) {
        StringState::Pending => None,
        StringState::Ready(text) => Some(plain_text(&text)),
        StringState::Failed(_) => Some(String::new()),
    }
}

impl WorldUi {
    /// `CmdEnterMission` (`chat_commands::enter_plan`).
    pub(super) fn cmd_enter(&mut self, arg: Option<&str>) {
        let inputs = EnterInputs {
            outpost: self.name_context.map == Some(MissionMap::Outpost),
            map: self.alcohol.mission(),
            flags: Some(self.party_host.mission_flags()),
            leader: self.party_host.is_leader(),
        };
        // The countdown's cancel (`party->flag & 0x8`).
        let entering = self.auto_sends.defeat.entering();
        match chat_commands::enter_or_cancel(chat_commands::enter_plan(inputs, arg), entering) {
            EnterPlan::Line(line) => self.cmd_text(line),
            EnterPlan::Scroll(model) => self.enter_scroll(model),
            EnterPlan::Enter => {
                tracing::info!("/enter: the mission button pressed");
                self.chat_cmds_part1.enter = true;
            }
            EnterPlan::Cancel => self.cmd_enter_cancel(),
        }
    }

    /// `UseItemByModelId(item, 1, 4) || UseItemByModelId(item, 8, 16)`: the
    /// first item of `model` in the carried bags, else in storage panes
    /// 1–9, used (`CtoS 126`).
    fn enter_scroll(&mut self, model: u32) {
        let item = enter::CARRIED_SLOTS
            .chain(enter::STORAGE_SLOTS)
            .flat_map(|bag| self.inventory_host.bag_contents(bag).0)
            .find(|&id| {
                self.inventory_host
                    .item(id)
                    .and_then(|it| it.high.as_ref())
                    .is_some_and(|h| h.model_id == model)
            });
        match item {
            Some(item) => {
                tracing::info!(model, "/enter: scroll used (CtoS 126)");
                self.requests
                    .push(WorldRequest::Item(ItemOrder::Use { item }));
            }
            None => self.cmd_text(enter::NO_SCROLL),
        }
    }

    /// `CmdButtonPress`: no label, the syntax line; else each label for the
    /// next frame.
    pub(super) fn cmd_button(&mut self, labels: Vec<String>) {
        if labels.is_empty() {
            self.cmd_text(BUTTON_SYNTAX);
            return;
        }
        self.chat_cmds_part1.buttons.extend(labels);
    }

    /// `CmdChatTab`: a tab for the next frame, else the syntax line.
    pub(super) fn cmd_chat_tab(&mut self, tab: Option<ChatTab>) {
        match tab {
            Some(tab) => self.chat_cmds_part1.tab = Some(tab),
            None => self.cmd_text(CHAT_TAB_SYNTAX),
        }
    }

    /// `CmdDuncan`: the line is composed once its texts decode.
    pub(super) fn cmd_duncan(&mut self) {
        self.chat_cmds_part1.duncan = true;
    }

    /// `CmdTB` over Eden's switches.
    pub(super) fn cmd_tb(&mut self, command: TbCommand) {
        match command {
            TbCommand::Main(action) => self.tb_switch(EdenPref::MainWindow, action),
            TbCommand::Windows { name, action } => {
                for pref in chat_commands::matching_windows(Some(&name)) {
                    self.tb_switch(pref, action);
                }
            }
            TbCommand::Reset => self.chat_cmds_part1.reset = true,
            TbCommand::ResetAll => self.chat_cmds_part1.reset_all = true,
            // The profiles: the settings share's file (`eden_feeds::share_host`).
            TbCommand::Save(name) => self.share.ask_save(name),
            TbCommand::Load(name) => self.share.ask_load(name),
            TbCommand::NotPorted => self.cmd_line(EdenText::CmdTbNotPorted),
            TbCommand::Syntax => self.cmd_text(TB_SYNTAX),
        }
    }

    /// One switch set by `action`.
    fn tb_switch(&mut self, pref: EdenPref, action: ToggleAction) {
        let id = PrefId::Eden(pref);
        let shown = self.options.prefs().get(id) != 0;
        let on = chat_commands::toggled(action, shown);
        self.options.set_pref(id, u32::from(on));
    }

    /// Each frame with the tree and the strings: the part-1 commands'
    /// answers (the module docs).
    pub(in super::super) fn chat_cmds_part1_frame(
        &mut self,
        tree: &mut Tree,
        res: &mut Resources,
        service: &mut StringService,
    ) {
        if std::mem::take(&mut self.chat_cmds_part1.enter) {
            // `EnterChallenge`: the button's click, so the prompt holds it
            // as it holds a click.
            let commands = self.enter_prompt_filter(tree, vec![PartyCommand::EnterMission]);
            self.requests
                .extend(commands.into_iter().map(WorldRequest::Party));
        }
        if let Some(tab) = self.chat_cmds_part1.tab.take() {
            tracing::info!(?tab, "/chat: the tab's message started");
            self.chat.start_tab(tree, tab);
        }
        for label in std::mem::take(&mut self.chat_cmds_part1.buttons) {
            self.press_label(tree, res, &label);
        }
        self.duncan_frame(res, service);
        self.tb_reset_frame(tree);
    }

    /// `/tb reset` and `/tb reset all`: the first at once, the second once
    /// its box is answered yes.
    pub(in super::super) fn tb_reset_frame(&mut self, tree: &mut Tree) {
        if std::mem::take(&mut self.chat_cmds_part1.reset) {
            tracing::info!("/tb reset: the main window and Options at their places");
            self.reset_main_window(tree);
            self.options.set_pref(PrefId::Eden(EdenPref::MainWindow), 0);
            self.options_at_default(tree);
        }
        if std::mem::take(&mut self.chat_cmds_part1.reset_all) {
            self.tb_reset_confirm(tree);
        }
        if let Some(yes) = self.chat_cmds_part1.reset_answer.take() {
            self.tb_reset_close(tree);
            if yes {
                tracing::info!("/tb reset all: every window at its default place");
                self.reset_every_place(tree);
                // An open Options window follows.
                if self.options.is_open() {
                    self.options_at_default(tree);
                }
                self.cmd_line(EdenText::CmdTbResetAllDone);
            }
        }
    }

    /// Options open at its default place: it keeps none, so an open one is
    /// opened again.
    fn options_at_default(&mut self, tree: &mut Tree) {
        self.options.close(tree);
        let tab = eden_ui::game::options::pages::EDEN_TAB;
        self.options.open(tree, self.forms.as_ref(), false, tab);
    }

    /// The question before every window is moved (an open one goes first).
    pub(in super::super) fn tb_reset_confirm(&mut self, tree: &mut Tree) {
        self.tb_reset_close(tree);
        let text = StringKey::Eden {
            text: EdenText::CmdTbResetAllConfirm,
            num: None,
        };
        let buttons = [(SLOT_YES, CONFIRM_YES), (SLOT_NO, CONFIRM_NO)];
        self.chat_cmds_part1.reset_box = Some(MsgBox::open(tree, RESET_NAME, text, &buttons));
    }

    /// The open box's button in `slot`.
    #[cfg(test)]
    pub(in super::super) fn tb_reset_button(&self, slot: u32) -> Option<eden_ui::game::FrameId> {
        self.chat_cmds_part1.reset_box.as_ref()?.button(slot)
    }

    /// Closes the box unanswered.
    pub(in super::super) fn tb_reset_close(&mut self, tree: &mut Tree) {
        if let Some(open) = self.chat_cmds_part1.reset_box.take() {
            open.close(tree);
        }
        self.chat_cmds_part1.reset_answer = None;
    }

    /// A notify for the open box: its answer, for the next frame.
    pub(in super::super) fn tb_reset_notify(&mut self, n: Notify) -> bool {
        let host = &mut self.chat_cmds_part1;
        let Some(open) = host.reset_box.as_ref().filter(|b| b.owns(n)) else {
            return false;
        };
        match open.pressed(n) {
            Some(SLOT_YES) => host.reset_answer = Some(true),
            Some(SLOT_NO) => host.reset_answer = Some(false),
            _ => {}
        }
        true
    }

    /// `ButtonClick(GetFrameByLabel(label))`: the first frame whose authored
    /// name hashes as `label`, with a parent (`IsCreated` on both), clicked
    /// (`kMouseClick2` to the parent: Eden's `Activated`). None: nothing.
    fn press_label(&mut self, tree: &mut Tree, res: &mut Resources, label: &str) {
        let hash = eden_ui::game::tree::frame_name_hash(label);
        let Some(frame) = tree
            .find_by_hash(hash)
            .filter(|&f| tree.parent(f).is_some())
        else {
            tracing::info!(hash, "/button: no frame of that label");
            return;
        };
        tracing::info!(hash, "/button: the frame clicked");
        self.on_notify(tree, res, Notify::Activated(frame));
    }

    /// `/duncan`: submit the name and the quest's status text, then, once
    /// both have decoded, the party line (`SendChat('#', …)`).
    fn duncan_frame(&mut self, res: &mut Resources, service: &mut StringService) {
        if std::mem::take(&mut self.chat_cmds_part1.duncan) {
            if let Some(old) = self.chat_cmds_part1.duncan_wait.take() {
                release_all(
                    service,
                    old.name.into_iter().chain(old.objectives.flatten()),
                );
            }
            let name = wire_name(&duncan::NAME).map(|w| service.submit_wire(w));
            let objectives = self
                .quest_objectives(duncan::QUEST)
                .map(|coded| wire_name(&coded).map(|w| service.submit_wire(w)));
            self.chat_cmds_part1.duncan_wait = Some(DuncanWait { name, objectives });
        }
        let Some(wait) = self.chat_cmds_part1.duncan_wait.as_ref() else {
            return;
        };
        let (name_h, objectives_h) = (wait.name, wait.objectives);
        let Some(name) = decoded(res, name_h) else {
            return;
        };
        let done = match objectives_h {
            None => None,
            Some(h) => match decoded(res, h) {
                None => return,
                Some(text) => Some(chat_commands::duncan_done(&text)),
            },
        };
        self.chat_cmds_part1.duncan_wait = None;
        release_all(service, name_h.into_iter().chain(objectives_h.flatten()));
        let body = chat_commands::duncan_body(&name, done.as_deref());
        if let Some((agent, text)) = super::super::item_ping::party_send(&body) {
            tracing::info!("/duncan: party chat line (CtoS 100) sent");
            self.requests.push(WorldRequest::Chat { agent, text });
        }
    }
}

#[cfg(test)]
mod tests;
