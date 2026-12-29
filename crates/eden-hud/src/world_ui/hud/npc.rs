//! The interaction dialog (`eden_client::npc_dialog`, `eden_ui::game::npc_dialog`):
//! the link's `126`–`129` / `266`–`268` into the session, the window
//! following it, and the option clicked out as the reply — `CtoS 59` from an
//! NPC's dialog, `CtoS 83` from a gadget's. **Real sends**,
//! one tracing line each.
//!
//! Eden-original glue; the rules are `eden_client::npc_dialog`'s.

use eden_client::game_order::GameOrder;
use eden_client::npc_dialog::{
    DialogMode, DialogUpdate, ICON_URL, NpcDialogs, OPTION_CLOSE, url_ask,
};
use eden_client::options::flag;
use eden_client::ui_forms::UiForms;
use eden_client::ui_strings::{StringKey, StringService, WireHandle};
use eden_feeds::wire_release::release_all;
use eden_link::game::{InteractMessage, InteractSource, ItemMessage};
use eden_ui::game::dlg_msg::AskBox;
use eden_ui::game::npc_dialog::{NO_ANCHOR_ID, NpcDialog};
use eden_ui::game::skill_place::SkillPlace;
use eden_ui::game::{Notify, Tree};

// GWToolbox's `/dialog`.
mod queue;

impl crate::world_ui::WorldUi {
    /// Closes the interaction dialog and the party offer on a mouse-down (a
    /// left press on the game view during a look) or a key-down (a walk key the
    /// walk took); nothing is sent. Not the merchant window.
    pub fn close_interaction_dialogs(&mut self, tree: &mut Tree) {
        if self.hud.npc.open_dialog().is_some() {
            self.hud.npc.reset();
        }
        self.party_context_close(tree);
    }

    /// Whether the click's pick-type test admits `agent`
    /// (`eden_client::qol::select_guard`); an agent not typed this frame is
    /// left to the agent view's own guard.
    pub fn qol_may_select(&self, agent: u32) -> bool {
        use eden_client::qol::select_guard::selectable;
        self.agent_types()
            .get(&agent)
            .is_none_or(|t| selectable(self.observer(), &t.ty, t.object))
    }

    /// This frame's left clicks on agents (`eden_world::agent_view::selection::take_agent_clicks`):
    /// each one's default world action (`eden_client::world_action`), sent —
    /// `57` talk, `63` pick up, `81` use, `51` follow (real
    /// sends), each after the agent selection's viewpoint half
    /// (`WorldUi::viewpoint`: `CtoS 68` / `66`, the observer's follow). The
    /// selection itself is the agent view's. Each
    /// click carries its double flag; a single click acts only with pref flag
    /// `0x15` set (the Options box "Double-click to Attack/Interact" clear,
    /// `eden_client::world_action`), read per click. A foe is attacked (`38`)
    /// with the Interact key's weapon test (`super::calls::ITEM_FLAG_ATTACKS`,
    /// no bundle held), else followed. Not built: the walk to a point for a
    /// dead agent.
    pub fn world_clicks(&mut self, clicks: &[(u32, bool)]) {
        use eden_client::target_bar::status::DEAD;
        use eden_client::world_action::{self as wa, Target, WorldAction};
        let own = self.targeting.own();
        let alive = own.is_some_and(|o| {
            self.party_host
                .stats()
                .get(o)
                .is_none_or(|h| h.status & DEAD == 0)
        });
        // The default world action's enemy rule, as the Interact key's.
        let armed = !self.hud.holds_bundle()
            && self
                .inventory_host
                .weapon_flags()
                .is_some_and(|flags| flags & super::super::calls::ITEM_FLAG_ATTACKS != 0);
        let single_click_acts = self
            .options
            .prefs()
            .flag(eden_client::options::flag::DOUBLE_CLICK_DISABLED);
        for &(agent, double) in clicks {
            // No viewpoint order or action (`57` talk, `38`
            // attack, `51` follow ...) names an agent the click's
            // the pick-type test refuses.
            if !self.qol_may_select(agent) {
                tracing::info!(
                    agent,
                    "world click: refused by the pick-type test (no action)"
                );
                continue;
            }
            // The agent selection's viewpoint half on every click, then the
            // action.
            self.viewpoint(agent);
            let henchman = self.party_host.is_henchman(agent);
            let Some(kind) = self.targeting.world_target(agent, henchman) else {
                tracing::info!(
                    agent,
                    "world click: not in the targeting snapshot (no action)"
                );
                continue;
            };
            let target = Target {
                kind,
                // The instance type: the instance's type (offline the
                // viewer's explorable stand-in).
                outpost: self
                    .name_context
                    .map
                    .unwrap_or(eden_base::world_types::VIEWER_MAP)
                    == eden_client::agent_text::filter::MissionMap::Outpost,
                attack_weapon: Some(armed),
            };
            // Ctrl on a double click.
            let call = u8::from(wa::calls(double, self.alert_held()));
            let order = match wa::click_action(
                target,
                double,
                alive,
                own == Some(agent),
                single_click_acts,
            ) {
                Some(WorldAction::Attack) => {
                    tracing::info!(agent, "world click: CtoS 38 OrderAttack sent");
                    GameOrder::Attack { agent, call }
                }
                Some(WorldAction::Interact) => {
                    tracing::info!(agent, "world click: CtoS 57 OrderInteract sent");
                    GameOrder::Interact { agent, call }
                }
                Some(WorldAction::Pickup) => {
                    tracing::info!(agent, "world click: CtoS 63 OrderPickup sent");
                    GameOrder::Pickup { agent, call }
                }
                Some(WorldAction::Use) => {
                    tracing::info!(agent, "world click: CtoS 81 OrderUse sent");
                    GameOrder::Use { agent, call }
                }
                Some(WorldAction::Follow)
                    if matches!(kind, wa::TargetKind::Living { dead: false, .. }) =>
                {
                    tracing::info!(agent, "world click: CtoS 51 OrderFollow sent");
                    GameOrder::Follow { agent }
                }
                other => {
                    // Why, at info.
                    tracing::info!(
                        agent,
                        ?other,
                        ?kind,
                        double,
                        single_click_acts,
                        alive,
                        is_self = own == Some(agent),
                        "world click: no action built"
                    );
                    continue;
                }
            };
            // The player's attack / interact / pickup / use / follow orders each
            // remove the client control before the send: the server
            // walks the player to the agent, and the drawn copy follows it.
            self.requests
                .push(eden_feeds::world_request::WorldRequest::StopClientControl);
            self.requests
                .push(eden_feeds::world_request::WorldRequest::game(order));
        }
    }
}

/// The shot dialog's body: "Party Formation" (`eden_ui::game::party::TITLE`
/// is templated, so the Search string). Invented.
const SHOT_BODY: u32 = 0xe1d2;
/// The shot dialog's options: (icon type, string): Enter Mission, Leave,
/// Cancel. Invented.
const SHOT_OPTIONS: [(u32, u32); 3] = [(0x0b, 0x7acd), (0x0f, 0x4bc), (0x13, 0x18)];

impl crate::world_ui::WorldUi {
    /// The in-game shot's NPC dialog (`crate::ingame_shot`): seeded and
    /// projected at once.
    /// The skill hover shot page's frame: the dialog follows its session, the
    /// skill images, the pointer over the skill option.
    pub fn npc_hover_shot(&mut self, tree: &mut Tree, service: &mut StringService) {
        if !self.hud.npc.hover_shot {
            return;
        }
        self.hud
            .npc
            .frame(tree, self.forms.as_ref(), service, |_| None);
        self.npc_skill_images(tree);
    }

    pub fn seed_shot_npc(&mut self, tree: &mut Tree, service: &mut StringService) {
        self.hud.npc.seed_shot();
        self.hud
            .npc
            .frame(tree, self.forms.as_ref(), service, |_| None);
    }

    /// The open dialog's skill options (icon type
    /// `0x1b`) show the skill their word names, from the skill table
    /// (the skill's icon file id, the elite border from the row).
    pub(super) fn npc_skill_images(&mut self, tree: &mut Tree) {
        let Some((window, _)) = self.hud.npc.window.as_ref() else {
            return;
        };
        if !window.has_skill_options() {
            return;
        }
        let table = self.skill_host.table();
        window.skill_images(tree, |word| {
            let id = eden_client::skill::SkillId(word);
            eden_ui::game::widgets::dialog_button::DialogSkill {
                icon: table.icon_file(id, false, false),
                elite: table.row(id).is_some_and(|r| r.is_elite()),
            }
        });
    }
}

/// The skill place dialog's shot page (an **invented** offer of skill
/// [`PLACE_SHOT_SKILL`]).
pub const PLACE_SHOT_PAGE: &str = "hud_skill_place";
/// The shot page's offered skill.
const PLACE_SHOT_SKILL: u32 = 288;
/// The shot page's picked slot (the mark and the marker over it).
const PLACE_SHOT_PICK: usize = 1;
/// The shot page's slot under the pointer (grown).
const PLACE_SHOT_HOVER: usize = 4;

/// The NPC dialog with a skill option under the pointer (an **invented**
/// dialog: the shot body, a skill option of [`PLACE_SHOT_SKILL`] and the
/// shot's "Leave").
pub const SKILL_HOVER_SHOT_PAGE: &str = "hud_npc_skill_hover";

impl NpcHost {
    /// The skill place shot page: the invented offer.
    pub(crate) const fn want_place_shot(&mut self) {
        self.place_offer = Some(PLACE_SHOT_SKILL);
        self.place_shot = true;
    }

    /// The skill hover shot page: a dialog with a skill option, hovered
    /// each shot frame.
    pub(crate) fn want_skill_hover_shot(&mut self) {
        use eden_ui::game::widgets::dialog_button::SKILL_ICON_KIND;
        let coded = eden_client::npc_dialog::string_units;
        let mut updates = vec![
            DialogUpdate::Data {
                units: coded(SHOT_BODY),
            },
            DialogUpdate::Finalize {
                mode: DialogMode::Interact,
                agent: 0,
            },
            DialogUpdate::Button {
                icon: SKILL_ICON_KIND,
                units: coded(SHOT_OPTIONS[0].1),
                id: 0x80,
                skill: PLACE_SHOT_SKILL,
            },
        ];
        let (icon, text) = SHOT_OPTIONS[2];
        updates.push(DialogUpdate::Button {
            icon,
            units: coded(text),
            id: 0x81,
            skill: eden_client::qol::dialog::bounty::NO_SKILL,
        });
        for u in updates {
            self.dirty |= self.dialogs.apply(u);
        }
        self.hover_shot = true;
    }

    /// The skill place and skill hover shot pages' dialogs closed (the
    /// page's end); the next frame releases the texts.
    pub(super) fn close_shot(&mut self, tree: &mut Tree) {
        self.place_offer = None;
        self.place_shot = false;
        if let Some((w, _)) = self.place.take() {
            w.close(tree);
        }
        if std::mem::take(&mut self.hover_shot) {
            self.dialogs.clear();
            if let Some((w, _)) = self.window.take() {
                w.close(tree);
            }
        }
    }

    /// The hover shot page's pointer over the skill option.
    /// Moved there once the window shows (its texts landed): the tree
    /// re-tests hover only on a pointer move to a new point.
    fn hover_shot_frame(&self, tree: &mut Tree) {
        if self.hover_shot
            && let Some((w, _)) = self.window.as_ref()
            && tree.visible(w.window)
            && w.hovered_skill(tree).is_none()
        {
            let _ = w.hover_option(tree, 0);
        }
    }
}

impl crate::world_ui::WorldUi {
    /// `StoC 130`'s skill place dialog: opened for a new offer (a later offer
    /// replaces it) from the client's form, the offered skill and the player's
    /// bar; its description pane follows the skill's texts. `owned` is Eden's
    /// learned set.
    pub(super) fn skill_place_frame(
        &mut self,
        tree: &mut Tree,
        res: &mut eden_ui::game::Resources,
    ) {
        use eden_ui::game::skill_place::{SLOTS, SkillPlace, SkillPlaceView};
        use eden_ui::game::widgets::dialog_button::DialogSkill;
        if let Some(skill) = self.hud.npc.place_offer.take()
            && let Some(forms) = self.forms.as_ref()
        {
            if let Some((w, _)) = self.hud.npc.place.take() {
                w.close(tree);
            }
            let player = self.party_host.controlled().unwrap_or(0);
            let ids = self.skill_host.bar_skill_ids(player);
            let table = self.skill_host.table();
            let image = |word: u32| {
                let id = eden_client::skill::SkillId(word);
                DialogSkill {
                    icon: (word != 0)
                        .then(|| table.icon_file(id, false, false))
                        .flatten(),
                    elite: table.row(id).is_some_and(|r| r.is_elite()),
                }
            };
            let mut bar = [DialogSkill::default(); SLOTS];
            for (slot, &word) in bar.iter_mut().zip(&ids) {
                *slot = image(word);
            }
            let owned = self
                .skills
                .player_learned()
                .is_some_and(|l| l.contains(&skill));
            let view = SkillPlaceView {
                owned,
                offered: image(skill),
                bar,
            };
            if let Some(mut w) = SkillPlace::open(tree, forms, &view) {
                if std::mem::take(&mut self.hud.npc.place_shot) {
                    let _ = w.notify(tree, Notify::Activated(w.slots[PLACE_SHOT_PICK]));
                    if let Some(r) = tree.abs_rect(w.slots[PLACE_SHOT_HOVER]) {
                        tree.input(eden_ui::game::GameInput::PointerMoved([
                            r.x + r.w * 0.5,
                            r.y + r.h * 0.5,
                        ]));
                    }
                }
                self.hud.npc.place = Some((w, skill));
            } else {
                tracing::warn!(skill, "skill place: no GmSkillPlace form");
            }
        }
        // The pane follows the texts as they land (the description after
        // the name), each frame while open.
        let Some((w, skill)) = self.hud.npc.place.as_mut() else {
            return;
        };
        let Some(rect) = w.info_rect(tree) else {
            return;
        };
        let scale = *tree.scale();
        let host = &mut self.skill_host;
        if let Some(text) = self.skills.panel_tip(
            eden_client::skillbar::SkillId(*skill),
            rect.w,
            || host.data(),
            res,
            &scale,
        ) {
            w.show_info(tree, text);
        }
    }
}

/// The session and its window.
#[derive(Debug, Default)]
pub(crate) struct NpcHost {
    dialogs: NpcDialogs,
    /// The open window and the dialog generation it shows.
    window: Option<(NpcDialog, u32)>,
    /// The window's body and option texts, released when it closes.
    handles: Vec<WireHandle>,
    /// Whether the session changed since the last frame.
    dirty: bool,
    /// Replies since the last call.
    orders: Vec<GameOrder>,
    /// Pages a URL option asked for since the last call.
    urls: Vec<String>,
    /// The URL option waiting for the client's "open
    /// your browser?" box.
    ask: Option<UrlAsk>,
    /// The asking is off for a page / for a wiki page (the client's flags
    /// `ASK_URL`, `ASK_WIKI_URL`, inverted: a new host asks).
    no_ask: [bool; 2],
    /// The asking flags the box's tick switched off, since the last call.
    ask_off: Vec<u8>,
    /// `/dialog`'s queue (`queue`).
    shortcuts: queue::Shortcuts,
    /// The last reply sent (`DialogModule::OnDialogSent`'s
    /// `last_dialog_id`), for the Info window.
    last_sent: Option<u32>,
    /// The sent buttons' texts since the last call (GWToolbox's
    /// `kSendDialog` hook finding the button by its id), for the
    /// Completion window's dedications.
    sent_texts: Vec<eden_client::ui_strings::WireText>,
    /// `StoC 130 InteractPlaceSkill`'s skill, waiting for the skill place
    /// dialog (`skill_place_frame`).
    place_offer: Option<u32>,
    /// The open skill place dialog and its offered skill.
    place: Option<(SkillPlace, u32)>,
    /// The skill hover shot page is up (`want_skill_hover_shot`).
    hover_shot: bool,
    /// The skill place shot page: pick [`PLACE_SHOT_PICK`] and hover
    /// [`PLACE_SHOT_HOVER`] once the dialog opens.
    place_shot: bool,
}

/// A URL option's page until the box is answered: the stashed option, the page,
/// whether it is a wiki's, and the box once it is open.
#[derive(Debug)]
struct UrlAsk {
    option: u32,
    url: String,
    wiki: bool,
    window: Option<AskBox>,
}

/// The box's identity in Eden's tree.
const URL_ASK_NAME: &str = "UrlAsk";

/// The "open your browser?" box for a `wiki` page or another, its body
/// `text` (`eden_ui::game::dlg_msg::AskBox`; texts `npc_dialog::url_ask`).
pub(super) fn open_url_ask(tree: &mut Tree, text: StringKey) -> AskBox {
    AskBox::open(
        tree,
        URL_ASK_NAME,
        url_ask::CHILD,
        text,
        url_ask::CHECK,
        &[url_ask::OPEN, url_ask::DECLINE],
    )
}

impl NpcHost {
    /// The client's two "ask before opening" flags.
    pub(crate) const fn set_url_asks(&mut self, page: bool, wiki: bool) {
        self.no_ask = [!page, !wiki];
    }

    /// The asking flags (`eden_client::options::flag`) the box's tick
    /// switched off since the last call.
    pub(crate) fn take_ask_off(&mut self) -> Vec<u8> {
        std::mem::take(&mut self.ask_off)
    }

    /// The box's answer, when `n` is one: opening queues the page (and a
    /// ticked box switches its flag off), and either way the stashed option
    /// replies. Assumed: Escape or its close box declines.
    fn url_answer(&mut self, tree: &mut Tree, n: Notify) -> bool {
        let Some(w) = self.ask.as_ref().and_then(|a| a.window.as_ref()) else {
            return false;
        };
        if !w.owns(n) {
            return false;
        }
        let closed = matches!(n, Notify::EscapeClosed(_) | Notify::CloseClicked(_));
        let pressed = w.pressed(n);
        if pressed.is_none() && !closed {
            // The check box's tick.
            return true;
        }
        let Some(UrlAsk {
            option,
            url,
            wiki,
            window: Some(w),
        }) = self.ask.take()
        else {
            return true;
        };
        if pressed == Some(url_ask::OPEN.0) {
            if w.checked(tree) {
                self.ask_off.push(if wiki {
                    flag::ASK_WIKI_URL
                } else {
                    flag::ASK_URL
                });
            }
            self.urls.push(url);
        }
        w.close(tree);
        self.commit(tree, option, false, false);
        true
    }

    /// The option's reply and the dialog's close.
    fn commit(&mut self, tree: &mut Tree, option: u32, anchor: bool, bottom: bool) {
        // Another option answered while the box waited: the box goes.
        if let Some(w) = self.ask.take().and_then(|a| a.window) {
            w.close(tree);
        }
        let reply = if option == OPTION_CLOSE && !bottom {
            None
        } else if anchor {
            if option == NO_ANCHOR_ID {
                tracing::warn!("dialog: the answer has no id");
            }
            self.dialogs.respond_anchor(option)
        } else {
            self.respond(option)
        };
        if let Some(r) = reply {
            self.send_response(r.mode, option, "dialog");
            self.shortcuts.sent(option);
        }
        // The window closes; the next frame releases its texts.
        if let Some((w, _)) = self.window.take() {
            w.close(tree);
        }
    }

    /// The open dialog's skill option under the pointer (its skill tip,
    /// `crate::world_ui::WorldUi::paint_over`, as the skill capture's rows).
    pub(crate) fn hovered_skill(
        &self,
        tree: &Tree,
    ) -> Option<(eden_client::skill::SkillId, eden_ui::game::FrameId)> {
        let (word, frame) = self.window.as_ref()?.0.hovered_skill(tree)?;
        Some((eden_client::skill::SkillId(word), frame))
    }

    /// The open dialog, for GWToolbox's speech.
    pub(crate) const fn open_dialog(&self) -> Option<&eden_client::npc_dialog::Dialog> {
        self.dialogs.open()
    }

    /// One item-feed message.
    pub(crate) fn pump(&mut self, m: &ItemMessage) {
        let ItemMessage::Interact(m) = m else {
            return;
        };
        let mode = |s: &InteractSource| match s {
            InteractSource::Gadget => DialogMode::Use,
            _ => DialogMode::Interact,
        };
        let update = match m {
            InteractMessage::Data { text, .. } => DialogUpdate::Data {
                units: text.0.clone(),
            },
            InteractMessage::Finalize { source, agent } => DialogUpdate::Finalize {
                mode: mode(source),
                agent: *agent,
            },
            InteractMessage::Button {
                icon,
                text,
                id,
                word,
                ..
            } => {
                // The trace for an option drawn with no label: its size and
                // whether it validates as coded text, never its content.
                tracing::info!(
                    icon,
                    id,
                    units = text.0.len(),
                    coded = eden_client::npc_dialog::validates(&text.0),
                    "dialog option (StoC 126/266)"
                );
                // The same in the run's log at the default
                // filter.
                eden_base::report::ui_demo_report(&format_args!(
                    "npc dialog: option icon {icon:#x} id {id:#x}, {} text units",
                    text.0.len()
                ));
                DialogUpdate::Button {
                    icon: u32::from(*icon),
                    units: text.0.clone(),
                    id: *id,
                    // The skill word (`qol::dialog::bounty`).
                    skill: *word,
                }
            }
            InteractMessage::PlaceSkill { agent, value } => {
                // The offer opens the skill place dialog (`skill_place_frame`).
                tracing::info!(agent, value, "StoC 130 InteractPlaceSkill");
                self.place_offer = Some(u32::from(*value));
                return;
            }
            _ => return,
        };
        self.dirty |= self.shortcuts.apply(&mut self.dialogs, update);
    }

    /// The in-game shot's dialog (`EDEN_UI_INGAME_NPC`, **invented**): a
    /// body and three options, client strings coded by id.
    fn seed_shot(&mut self) {
        let coded = eden_client::npc_dialog::string_units;
        let mut updates = vec![
            DialogUpdate::Data {
                units: coded(SHOT_BODY),
            },
            DialogUpdate::Finalize {
                mode: DialogMode::Interact,
                agent: 0,
            },
        ];
        for (i, (icon, text)) in (0u32..).zip(SHOT_OPTIONS) {
            updates.push(DialogUpdate::Button {
                icon,
                units: coded(text),
                id: 0x80 | i,
                skill: eden_client::qol::dialog::bounty::NO_SKILL,
            });
        }
        for u in updates {
            self.dirty |= self.dialogs.apply(u);
        }
    }

    /// The window follows the session: a new dialog opens a new window, new
    /// options are added, a closed dialog closes it.
    /// `name_of`: an agent's coded name as the tags have it (the speaker's
    /// line).
    pub(crate) fn frame(
        &mut self,
        tree: &mut Tree,
        forms: Option<&UiForms>,
        service: &mut StringService,
        name_of: impl Fn(u32) -> Option<StringKey>,
    ) {
        // A window an option click closed (`on_notify`) gives its texts back.
        if self.window.is_none() {
            release_all(service, self.handles.drain(..));
        }
        // The asked URL's box opens here (its wiki body
        // is a coded string); it goes with the dialog.
        if self.window.is_none() || self.dialogs.open().is_none() {
            if let Some(w) = self.ask.take().and_then(|a| a.window) {
                w.close(tree);
            }
        } else if let Some(ask) = self.ask.as_mut().filter(|a| a.window.is_none()) {
            let wire = eden_client::npc_dialog::url_ask_wiki_body().filter(|_| ask.wiki);
            let text = wire.map_or(StringKey::Id(url_ask::BODY), |w| {
                let handle = service.submit_wire(w);
                self.handles.push(handle);
                StringKey::Wire(handle)
            });
            ask.window = Some(open_url_ask(tree, text));
        }
        // The speaker's name, whenever it lands.
        if let (Some((w, _)), Some(open)) = (self.window.as_mut(), self.dialogs.open()) {
            w.set_speaker(tree, name_of(open.agent));
        }
        if !std::mem::take(&mut self.dirty) {
            return;
        }
        let Some(open) = self.dialogs.open() else {
            if let Some((w, _)) = self.window.take() {
                w.close(tree);
            }
            release_all(service, self.handles.drain(..));
            return;
        };
        if self
            .window
            .as_ref()
            .is_some_and(|&(_, g)| g != open.generation)
            && let Some((w, _)) = self.window.take()
        {
            w.close(tree);
        }
        if self.window.is_none() {
            release_all(service, self.handles.drain(..));
        }
        let Self {
            window, handles, ..
        } = self;
        let mut key = |t: &Option<eden_client::ui_strings::WireText>,
                       service: &mut StringService| {
            t.clone().map_or(StringKey::Id(0), |w| {
                let handle = service.submit_wire(w);
                handles.push(handle);
                StringKey::Wire(handle)
            })
        };
        let (window, _) = window.get_or_insert_with(|| {
            let body = key(&open.body, service);
            (NpcDialog::open(tree, forms, body), open.generation)
        });
        for o in open.options.iter().skip(window.option_count()) {
            let label = key(&o.text, service);
            window.add_option(tree, o.icon, label, o.id, o.skill);
        }
        window.set_speaker(tree, name_of(open.agent));
    }

    /// The open window measures its body and places itself
    /// (`NpcDialog::layout`).
    pub(crate) fn layout(&mut self, tree: &mut Tree, res: &mut eden_ui::game::Resources) {
        if let Some((w, _)) = self.window.as_mut() {
            w.layout(tree, res);
        }
        // The hover shot page's pointer, once the window shows.
        self.hover_shot_frame(tree);
        if let Some(w) = self.ask.as_mut().and_then(|a| a.window.as_mut()) {
            w.layout(tree, res);
        }
    }

    /// A click on an option: the reply is queued and the dialog closes.
    /// `true` when taken.
    pub(crate) fn on_notify(&mut self, tree: &mut Tree, n: Notify) -> bool {
        if self.url_answer(tree, n) {
            return true;
        }
        if self.place_answer(tree, n) {
            return true;
        }
        // The close box: the window closes, nothing is sent. Assumed: the
        // session stays; its next update opens the window again.
        if self.window.as_ref().is_some_and(|(w, _)| w.closed(n)) {
            if let Some((w, _)) = self.window.take() {
                w.close(tree);
            }
            return true;
        }
        let Some((option, anchor, bottom)) = self
            .window
            .as_ref()
            .and_then(|(w, _)| Some((w.notify(n)?, w.from_anchor(n), w.from_bottom(n))))
        else {
            return false;
        };
        // Option `0x80` only closes; an anchor's option replies with its own
        // id. For a bottom button `0x80` is a reply like any other. A URL
        // option (icon `0x1c`, a url id in its last word) opens that page
        // first; its reply is committed either way. While the page's asking
        // flag is set the client asks first — nothing is sent and the dialog
        // stays until the box is answered (`url_answer`).
        if !anchor
            && !bottom
            && let Some(url) = self
                .dialogs
                .open()
                .and_then(|d| d.options.iter().find(|o| o.id == option))
                .filter(|o| o.icon == ICON_URL && o.skill != 0)
                .and_then(|o| {
                    let language = u32::from(self.shortcuts.language().0);
                    eden_client::client_urls::url(o.skill, language)
                })
        {
            let wiki = eden_client::client_urls::is_wiki_related(&url);
            let [no_page, no_wiki] = self.no_ask;
            if !(if wiki { no_wiki } else { no_page }) {
                // A second URL click replaces the box.
                if let Some(w) = self.ask.take().and_then(|a| a.window) {
                    w.close(tree);
                }
                self.ask = Some(UrlAsk {
                    option,
                    url,
                    wiki,
                    window: None,
                });
                return true;
            }
            self.urls.push(url);
        }
        self.commit(tree, option, anchor, bottom);
        true
    }

    /// The skill place dialog's notify: a slot pick, Equip (`CtoS 60 {slot}`)
    /// or Cancel / the close box / Escape (`CtoS 60 {0xFFFFFFFF}`), each
    /// closing it.
    fn place_answer(&mut self, tree: &mut Tree, n: Notify) -> bool {
        use eden_ui::game::skill_place::{NO_SLOT, SkillPlaceAction};
        let Some((place, _)) = self.place.as_mut() else {
            return false;
        };
        let Some(action) = place.notify(tree, n) else {
            return false;
        };
        let slot = match action {
            SkillPlaceAction::Picked(_) => return true,
            SkillPlaceAction::Equip(slot) => slot,
            SkillPlaceAction::Cancel => NO_SLOT,
        };
        tracing::info!(slot, "skill place: CtoS 60 OrderInteractSetHotKey sent");
        self.orders
            .push(GameOrder::InteractSetHotKey { value: slot });
        if let Some((w, _)) = self.place.take() {
            w.close(tree);
        }
        true
    }

    /// The replies since the last call.
    pub(crate) fn take_orders(&mut self) -> Vec<GameOrder> {
        for order in &self.orders {
            if let GameOrder::InteractResponse { option } | GameOrder::UseResponse { option } =
                order
            {
                self.last_sent = Some(*option);
            }
        }
        std::mem::take(&mut self.orders)
    }

    /// Answers the open dialog's button `option`, its text kept for
    /// [`Self::take_sent_texts`].
    fn respond(&mut self, option: u32) -> Option<eden_client::npc_dialog::DialogResponse> {
        let text = self
            .dialogs
            .open()
            .and_then(|d| d.options.iter().find(|o| o.id == option))
            .and_then(|o| o.text.clone());
        let reply = self.dialogs.respond(option)?;
        self.sent_texts.extend(text);
        Some(reply)
    }

    /// The reply's order for `option`, as `mode` sends it; `from` names the
    /// asker in the log.
    fn send_response(&mut self, mode: DialogMode, option: u32, from: &str) {
        self.orders.push(match mode {
            DialogMode::Interact => {
                tracing::info!(option, "{from}: CtoS 59 OrderInteractResponse sent");
                GameOrder::InteractResponse { option }
            }
            DialogMode::Use => {
                tracing::info!(option, "{from}: CtoS 83 OrderUseResponse sent");
                GameOrder::UseResponse { option }
            }
        });
    }

    /// The sent buttons' texts since the last call.
    pub(crate) fn take_sent_texts(&mut self) -> Vec<eden_client::ui_strings::WireText> {
        std::mem::take(&mut self.sent_texts)
    }

    /// The last reply sent (`LastDialogId`), 0 before one.
    pub(crate) fn last_sent(&self) -> u32 {
        self.last_sent.unwrap_or(0)
    }

    /// The pages URL options asked for since the last call,
    /// for the view's opener (`eden_session::web_cmds`, `MapsHud::open_web`).
    pub(crate) fn take_urls(&mut self) -> Vec<String> {
        std::mem::take(&mut self.urls)
    }

    /// A new instance: the session goes, and the window with the next frame.
    pub(crate) fn reset(&mut self) {
        self.dialogs.clear();
        self.dirty = true;
    }
}

#[cfg(test)]
mod tests {
    use eden_client::ui_strings::StringService;
    use eden_ui::game::Tree;

    use super::NpcHost;
    use crate::world_ui::test_support::stepped_1280x720 as tree;

    /// `StoC 130 InteractPlaceSkill` is an offer for
    /// the skill place dialog; a slot pick sends nothing, Equip sends
    /// `CtoS 60 {slot}` and Cancel `{0xFFFFFFFF}`, each closing the dialog.
    /// Fails when the offer is dropped, a pick is sent, or the wrong slot or no
    /// cancel value is sent.
    #[test]
    fn a_place_skill_offer_answers_ctos_60() {
        use eden_client::game_order::GameOrder;
        use eden_link::game::{InteractMessage, ItemMessage};
        use eden_ui::game::Notify;
        use eden_ui::game::skill_place::{NO_SLOT, SkillPlace, SkillPlaceView};
        let mut tree = tree();
        let mut host = NpcHost::default();
        host.pump(&ItemMessage::Interact(InteractMessage::PlaceSkill {
            agent: 7,
            value: 288,
        }));
        assert_eq!(host.place_offer, Some(288));
        let forms = eden_client::ui_forms::UiForms::parse(
            b"[GmSkillPlace]\nDefSize=390,440\nSkillIcon1=10,302,44,44,t\nBtnEquip=110,440,140,0,br\nBtnCancel=250,440,140,0,br\n",
        )
        .expect("forms");
        let view = SkillPlaceView {
            owned: true,
            ..SkillPlaceView::default()
        };
        let open = |tree: &mut Tree| SkillPlace::open(tree, &forms, &view).expect("the dialog");
        let w = open(&mut tree);
        let (slot, equip) = (w.slots[2], w.equip);
        host.place = Some((w, 288));
        assert!(host.on_notify(&mut tree, Notify::Activated(slot)));
        assert!(host.take_orders().is_empty(), "a pick sends nothing");
        assert!(host.on_notify(&mut tree, Notify::Activated(equip)));
        assert_eq!(
            host.take_orders(),
            [GameOrder::InteractSetHotKey { value: 2 }]
        );
        assert!(host.place.is_none(), "closed");
        let w = open(&mut tree);
        let cancel = w.cancel;
        host.place = Some((w, 288));
        assert!(host.on_notify(&mut tree, Notify::Activated(cancel)));
        assert_eq!(
            host.take_orders(),
            [GameOrder::InteractSetHotKey { value: NO_SLOT }]
        );
    }

    /// The dialog's body and options are wire texts: kept while the window
    /// shows them, released when it closes (a new instance here), so a
    /// session of dialogs does not fill `MAX_WIRES` and push out others.
    #[test]
    fn a_closed_dialog_releases_its_texts() {
        let mut tree = tree();
        let mut service = StringService::unavailable();
        let mut host = NpcHost::default();
        host.seed_shot();
        host.frame(&mut tree, None, &mut service, |_| None);
        assert_eq!(service.wires(), 4, "the body and three options");
        host.reset();
        host.frame(&mut tree, None, &mut service, |_| None);
        assert_eq!(service.wires(), 0);
    }

    /// A quest offer's two answers can be clicked: the body `128`/`129` brings
    /// carries its answers as `<a=id>` anchors; each is an option the UI takes
    /// the click on, and it replies `CtoS 59` with the anchor's id — but `0x80`
    /// only closes the window. Fails when `NpcDialog::layout` runs without
    /// `sync_anchors` (no option to click).
    #[test]
    fn a_quest_offers_anchor_answer_takes_the_click_and_replies_with_its_id() {
        use eden_client::game_order::GameOrder;
        use eden_client::ui_art::{Template, rich_text};
        use eden_client::ui_strings::{Landed, StringKey, UiText};
        use eden_link::game::{InteractMessage, InteractSource, ItemMessage};
        use eden_link::guild::EncodedText;
        use eden_ui::game::GameInput;

        let units: &'static [u16] = Box::leak(
            "Bring it back?<p><a=1>Sure.</a><p><a=128>No.</a>"
                .encode_utf16()
                .collect(),
        );
        // The feed opens the dialog, its body lands, `answer` is clicked:
        // whether the UI took the click, the replies, the window left open.
        let run = |answer: u32| {
            let mut tree = tree();
            let mut res = eden_ui::game::test_support::stepped_resources();
            let mut service = StringService::unavailable();
            let mut host = NpcHost::default();
            for m in [
                InteractMessage::Data {
                    source: InteractSource::Npc,
                    text: EncodedText(eden_client::npc_dialog::string_units(0x100)),
                },
                InteractMessage::Finalize {
                    source: InteractSource::Npc,
                    agent: 7,
                },
            ] {
                host.pump(&ItemMessage::Interact(m));
            }
            host.frame(&mut tree, None, &mut service, |_| None);
            host.layout(&mut tree, &mut res);
            let epoch = res.strings().epoch();
            res.strings().land(Landed {
                key: StringKey::Wire(host.handles[0]),
                epoch,
                result: Ok(std::sync::Arc::new(UiText::from_rich(rich_text(
                    &Template::from_static(units),
                )))),
            });
            host.layout(&mut tree, &mut res);
            let frame = host
                .window
                .as_ref()
                .and_then(|(w, _)| w.option_frame(answer))
                .expect("the anchor's option");
            let r = tree
                .scale()
                .to_device(tree.abs_rect(frame).expect("its rect"));
            let pos = [r.x + r.w * 0.5, r.y + r.h * 0.5];
            let taken = tree.wants_pointer(pos);
            let mut notifies = tree.input(GameInput::PointerMoved(pos));
            for pressed in [true, false] {
                notifies.extend(tree.input(GameInput::PointerButton {
                    pos,
                    primary: true,
                    pressed,
                }));
            }
            let handled = notifies
                .into_iter()
                .filter(|&n| host.on_notify(&mut tree, n))
                .count();
            (taken, handled, host.take_orders(), host.window.is_some())
        };
        assert_eq!(
            run(1),
            (
                true,
                1,
                vec![GameOrder::InteractResponse { option: 1 }],
                false
            )
        );
        assert_eq!(run(0x80), (true, 1, Vec::new(), false), "0x80 only closes");
    }

    /// A URL option (icon `0x1c`, url id in its last word)
    /// queues the client's page for the opener and still replies with its
    /// id, once; an option of another icon, or with word 0, queues nothing.
    /// It asks first — nothing is queued or sent until
    /// the box is answered; its open button queues the page, its other one
    /// does not, and both reply. Nothing is opened here: the page is only
    /// queued.
    #[test]
    fn a_url_option_queues_the_clients_page_and_replies() {
        use eden_client::client_urls;
        use eden_client::game_order::GameOrder;
        use eden_client::npc_dialog::{DialogMode, DialogUpdate, ICON_URL, string_units, url_ask};
        use eden_ui::game::Notify;

        let run = |icon: u32, word: u32, answer: u32| {
            let mut tree = tree();
            let mut service = StringService::unavailable();
            let mut host = NpcHost::default();
            for update in [
                DialogUpdate::Data {
                    units: string_units(0x100),
                },
                DialogUpdate::Finalize {
                    mode: DialogMode::Interact,
                    agent: 7,
                },
                DialogUpdate::Button {
                    icon,
                    units: string_units(0x18),
                    id: 0x84,
                    skill: word,
                },
            ] {
                host.dirty |= host.dialogs.apply(update);
            }
            host.frame(&mut tree, None, &mut service, |_| None);
            let frame = host
                .window
                .as_ref()
                .and_then(|(w, _)| w.option_frame(0x84))
                .expect("the option");
            assert!(host.on_notify(&mut tree, Notify::Activated(frame)));
            let asked = host.ask.is_some();
            if asked {
                assert!(host.urls.is_empty() && host.orders.is_empty(), "not yet");
                host.frame(&mut tree, None, &mut service, |_| None);
                let button = host
                    .ask
                    .as_ref()
                    .and_then(|a| a.window.as_ref())
                    .and_then(|w| w.button(answer))
                    .expect("the box's button");
                assert!(host.on_notify(&mut tree, Notify::Activated(button)));
            }
            (asked, host.take_urls(), host.take_orders())
        };
        let (open, decline) = (url_ask::OPEN.0, url_ask::DECLINE.0);
        let reply = vec![GameOrder::InteractResponse { option: 0x84 }];
        // Row 4 is a wiki page.
        let wiki = client_urls::url(4, 0).expect("row 4");
        assert!(client_urls::is_wiki_related(&wiki));
        assert_eq!(run(ICON_URL, 4, open), (true, vec![wiki], reply.clone()));
        assert_eq!(
            run(ICON_URL, 4, decline),
            (true, Vec::new(), reply.clone()),
            "declined: the reply only"
        );
        let none = (false, Vec::new(), reply);
        assert_eq!(run(ICON_URL, 0, open), none, "no url id");
        assert_eq!(run(0x0b, 4, open), none, "another icon");
        assert_eq!(run(ICON_URL, 999, open), none, "past the table");
    }

    /// A world click (or a map dot's double click) on an
    /// agent whose class the client never lets select (a minipet's, class
    /// flag `0x10000`) orders nothing — no viewpoint, no talk, attack or
    /// follow — even observing; a selectable NPC still orders its viewpoint.
    /// Fails when `world_clicks` has no guard.
    #[test]
    fn a_world_click_on_an_unselectable_agent_orders_nothing() {
        use crate::world_ui::WorldUi;

        use eden_base::world_types::AgentType;
        use eden_client::agent_text::filter::{CharType, LIVING_TYPE_WORD, Relation, class_flag};
        let typed = |class_flags| AgentType {
            ty: CharType {
                type_word: LIVING_TYPE_WORD,
                relation: Some(Relation::Npc),
                class_flags,
                ..CharType::default()
            },
            party_size: 0,
            consider: 0,
            team: None,
            word: 0,
            health: 1.0,
            living: true,
            object: None,
            identifier: 0,
            profession: 0,
            boss: false,
            weapon: false,
            combat: false,
            enc_name: 0,
        };
        let mut ui = WorldUi::default();
        ui.set_instance_observer(542, 1);
        ui.agent_types.insert(0x16, typed(0x20c));
        ui.agent_types.insert(0x17, typed(class_flag::NEVER | 0xc));
        ui.world_clicks(&[(0x17, true)]);
        assert!(ui.take_requests().is_empty(), "the minipet");
        ui.world_clicks(&[(0x16, true)]);
        assert!(!ui.take_requests().is_empty(), "the NPC");
        ui.select_agent(0x17);
        assert!(ui.take_selections().is_empty(), "expected none");
        assert!(ui.take_requests().is_empty(), "expected none");
    }

    /// Input in the world (the interaction-dialog close:
    /// a game-view press or a walk key) closes the open interaction dialog
    /// and sends nothing. Fails when the close leaves the dialog.
    #[test]
    fn world_input_closes_the_interaction_dialog() {
        use crate::world_ui::WorldUi;
        let mut tree = tree();
        let mut ui = WorldUi::default();
        ui.hud.npc.seed_shot();
        assert!(ui.hud.npc.open_dialog().is_some());
        ui.close_interaction_dialogs(&mut tree);
        assert!(ui.hud.npc.open_dialog().is_none());
        assert!(ui.take_requests().is_empty(), "nothing sent");
    }
}
