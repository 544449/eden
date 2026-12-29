//! The world UI's input: the notifies its windows send, the keys it sees
//! before the tree, the bound key actions on the game view, the selection
//! a click makes and the held name / alert keys.

use eden_client::keybinds::KeySlot;
use eden_client::qol::message_log::Source;
use eden_client::skillbar::keys::{ALERT, SUPPRESS_ACTIONS};
use eden_ui::game::screens::logout::LogoutChoice;
use eden_ui::game::{KeyEvent, Notify, Resources, Tree};

use eden_world::agent_view::input::ObserverPick;

use super::{VIEWER_MAP, WorldRequest, WorldUi, calls, start_menu, storage_click, targeting};

impl WorldUi {
    /// A bound client key action's press on the game view, past the chat
    /// (`key_first`'s tail; also a `GWKey` hotkey's
    /// `Keypress(action)`). `true` when something took it.
    #[allow(clippy::too_many_lines, reason = "one arm per key action")]
    pub fn key_action(&mut self, tree: &mut Tree, action: u16, repeat: bool, shift: bool) -> bool {
        // A playing cinematic swallows every game key (a hotkey's `Keypress`
        // too).
        if self.cinematic_playing() {
            return true;
        }
        if matches!(
            action,
            eden_ui::game::options::ACTION_OPEN
                | eden_ui::game::options::ACTION_OPEN_INTERFACE
                | eden_ui::game::options::ACTION_SEARCH
        ) {
            if !repeat {
                self.options
                    .action(tree, self.forms.as_ref(), action, false);
            }
            return true;
        }
        if !repeat && self.menu_closes(tree, action) {
            return true;
        }
        self.arm_alert();
        let pinning = self
            .options
            .prefs()
            .flag(eden_client::options::flag::DIALOG_PINNING);
        // The party window's key (the party toggle) shows or
        // hides it in a detached view.
        if action == eden_ui::game::party::observe::TITLE_HOTKEY_ACTION
            && !repeat
            && !self.observer()
            && self.explore_party_key()
        {
            return true;
        }
        // The Party Search window shares the key in an outpost.
        if action == eden_ui::game::party_list_window::TOGGLE_ACTION
            && self.party_list_key(tree, repeat)
        {
            return true;
        }
        // The party toggle's own-party arm (the observing arm is the
        // HUD's).
        if action == eden_ui::game::party::observe::TITLE_HOTKEY_ACTION && !self.observer() {
            if !repeat {
                self.party_host.toggle(tree);
            }
            return true;
        }
        if self.hud.key(tree, action, repeat, pinning) {
            return true;
        }
        // The minion list's toggle (`hud::minions`), the toggle's key after
        // its title.
        if action == eden_ui::game::party_minions::TOGGLE_ACTION {
            if !repeat {
                let hotkey = self
                    .binds
                    .as_ref()
                    .and_then(|b| eden_feeds::skills_feed::hotkey_label(b, action));
                self.hud.minions.key(tree, action, pinning, hotkey);
            }
            return true;
        }
        if action == calls::INTERACT {
            if !repeat {
                self.interact();
            }
            return true;
        }
        // The Help window.
        if action == eden_ui::game::help_window::TOGGLE_ACTION {
            if !repeat {
                self.help_toggle(tree);
            }
            return true;
        }
        // `K` (Skills and Attributes) and `H` (the Hero window, `0x8a`).
        if action == eden_client::skills_window::TOGGLE_ACTION
            || action == eden_ui::game::hero_window::TOGGLE_ACTION
        {
            if !repeat {
                self.skills_key(tree, action, self.party_host.controlled());
            }
            return true;
        }
        // `TargetNearestEnemy`, `TargetNextEnemy`… (`targeting`).
        if !repeat
            && let Some(select) = self.targeting.action(
                action,
                shift,
                self.name_context.map.unwrap_or(VIEWER_MAP),
                self.hud.observer(),
            )
        {
            match select {
                // Lazy chest looting (`hud::lazy_chest`).
                targeting::Select::Agent(agent) => {
                    let agent = self.qol_lazy_chest(action, agent);
                    self.selections.push(agent);
                    self.follow_target_key(agent);
                }
                targeting::Select::Clear => {
                    if let Some(agent) = self.selected {
                        self.hud_deselect(agent);
                    }
                }
            }
            return true;
        }
        if action == eden_feeds::inventory_feed::TOGGLE_ALL_BAGS {
            if !repeat {
                self.inventory_host.toggle_bags(tree, self.forms.as_ref());
            }
            return true;
        }
        if action == eden_feeds::inventory_feed::CLOSE_ALL_PANELS {
            if !repeat {
                self.inventory_host.close_all(tree);
                // The close-UI key (`close_ui`): every other dialog.
                self.close_all_pending = true;
            }
            return true;
        }
        if let Some(bag) = eden_feeds::inventory_feed::OPEN_BAGS
            .iter()
            .position(|&a| a == action)
        {
            if !repeat {
                self.inventory_host.open_bag(tree, self.forms.as_ref(), bag);
            }
            return true;
        }
        if action == eden_feeds::inventory_feed::TOGGLE_INVENTORY {
            if !repeat {
                self.inventory_host
                    .toggle_equipment(tree, self.forms.as_ref());
            }
            return true;
        }
        let is_skill =
            eden_client::skillbar::keys::skill_key(eden_client::keybinds::KeyAction(action))
                .is_some();
        if is_skill {
            let heroes = self.party_host.my_heroes();
            if let Some(command) = self
                .skill_host
                .key(tree, action, repeat, self.selected, &heroes)
            {
                self.push_skill(command);
            }
        }
        is_skill
    }

    /// The selection a world click makes, and its viewpoint half
    /// ([`Self::viewpoint`]).
    pub(super) fn select_agent(&mut self, agent: u32) {
        // Not even the viewpoint order (`hud::npc`).
        if !self.qol_may_select(agent) {
            return;
        }
        self.selections.push(agent);
        self.viewpoint(agent);
    }

    /// The observer mission map's dot press: the agent is selected (and the
    /// viewpoint ordered, `CtoS 66` / `68`); a double click acts as a party
    /// bar's double click: selected, then the world click's action.
    pub fn map_dot_pick(&mut self, flags: u32, agent: u32) {
        use eden_client::maps::mission_map::layers::DOT_PICK_DOUBLE;
        if flags == DOT_PICK_DOUBLE {
            self.selections.push(agent);
            self.world_clicks(&[(agent, true)]);
        } else {
            self.select_agent(agent);
        }
    }

    /// An agent selection's viewpoint half (`targeting::viewpoint`): `CtoS 68
    /// {player}` or `CtoS 66 {agent}`, whose `172` the observer camera follows
    /// (`hud::observer`).
    pub fn viewpoint(&mut self, agent: u32) {
        use eden_client::game_order::GameOrder;
        let party = &self.party_host;
        let controlled = party.controlled();
        let facts = targeting::ViewpointFacts {
            observer: self.hud.observer(),
            me: controlled.and_then(|a| party.player_of(a)),
            controlled,
            own_dead: self.targeting.own_dead(),
        };
        let command = match targeting::viewpoint(agent, party.player_of(agent), &facts, party) {
            Some(targeting::Viewpoint::Player(player)) => {
                tracing::info!(player, "viewpoint (CtoS 68) sent");
                GameOrder::SetViewpointPlayer { player }
            }
            Some(targeting::Viewpoint::Agent(agent)) => {
                tracing::info!(agent, "viewpoint (CtoS 66) sent");
                GameOrder::SetViewpointAgent { agent }
            }
            None => return,
        };
        self.observer_choice = facts.observer.then_some(ObserverPick::Agent(agent));
        self.requests.push(WorldRequest::game(command));
    }

    /// The viewpoint the viewer chose since the last call. `free`: the
    /// observer's free camera flies.
    pub fn observer_choice(&mut self, free: bool) -> Option<ObserverPick> {
        self.observer_free = free;
        let auto = self.observer_auto_ticked();
        self.observer_choice
            .take()
            .or(auto.then_some(ObserverPick::Auto))
    }

    /// A key's or the pad's target ends the observer's free camera as a click
    /// does, so it orders the viewpoint too; the client's orders none.
    pub fn follow_target_key(&mut self, agent: u32) {
        if self.observer_free {
            self.viewpoint(agent);
        }
    }

    /// A HUD or hero bar slot press (`eden_feeds::skill_feed::BarPress`): its send, or the
    /// Skills window toggled for the slot's agent (as `K` toggles it).
    fn skill_press(&mut self, tree: &mut Tree, press: eden_feeds::skill_feed::BarPress) {
        use eden_feeds::skill_feed::BarPress;
        match press {
            BarPress::Nothing => {}
            BarPress::Send(command) => self.push_skill(command),
            BarPress::ToggleSkillsWindow(agent) => {
                let action = eden_client::skills_window::TOGGLE_ACTION;
                self.skills_key(tree, action, Some(agent));
            }
        }
    }

    /// The Skills window's key `action` for `agent`'s bar.
    pub(super) fn skills_key(&mut self, tree: &mut Tree, action: u16, agent: Option<u32>) {
        let skill_host = &mut self.skill_host;
        let open = eden_feeds::skills_feed::SkillsOpen {
            pinning: self
                .options
                .prefs()
                .flag(eden_client::options::flag::DIALOG_PINNING),
            binds: self.binds.as_ref(),
        };
        self.skills
            .key(tree, action, agent, open, || skill_host.data());
    }

    /// A skillbar send; a cast that dropped client control
    /// (`SkillHost::take_stop_client_control`) drops it first, as
    /// the skill order does before its send.
    pub(super) fn push_skill(&mut self, command: eden_client::skillbar::SkillbarCommand) {
        if self.skill_host.take_stop_client_control() {
            self.requests.push(WorldRequest::StopClientControl);
        }
        self.skill_host.log_order(&command);
        self.requests.push(WorldRequest::Skill(command));
    }

    /// A key went down or up: its bound action, if it is Alt's `0x89` or
    /// Control's `0x94`, flips its name filter while held. Never takes the key.
    pub fn name_key(&mut self, ui_key: u8, pressed: bool) {
        let action = KeySlot::new(ui_key)
            .zip(self.binds.as_ref())
            .and_then(|(slot, binds)| binds.action(slot));
        if let Some(action) = action {
            self.filter.key(action.0, pressed);
        }
        for (keys, held) in [
            (&mut self.alert_keys, ALERT),
            (&mut self.suppress_keys, SUPPRESS_ACTIONS),
        ] {
            calls::held_key(keys, held, ui_key, action, pressed);
        }
        self.held_mods.key(ui_key, pressed);
    }

    /// The window lost the focus: no key-up will come.
    pub fn release_name_keys(&mut self) {
        self.filter.release_all();
        self.alert_keys.clear();
        self.suppress_keys.clear();
        self.held_mods = storage_click::HeldMods::default();
    }

    /// The modifiers a compass press reads (Ctrl as
    /// the alert key, the alert-allowed test).
    pub fn compass_mods(&self) -> eden_client::maps::compass::click_keys::Mods {
        eden_client::maps::compass::click_keys::Mods {
            ctrl: self.alert_held(),
            shift: self.held_mods.shift_held(),
            alt: self.held_mods.alt_held(),
        }
    }

    /// The alert-allowed test ([`calls::alert_held`]).
    pub(super) fn alert_held(&self) -> bool {
        calls::alert_held(&self.alert_keys, self.observer())
    }

    /// The alert hold for the presses and keys about to be dispatched: the
    /// weapon bar's call (`37`) and the skill cast's flag (`70`/`39`).
    fn arm_alert(&mut self) {
        let alert = self.alert_held();
        self.hud.set_alert(alert, self.party_host.controlled());
        self.skill_host.set_alert(alert);
        self.skill_host.set_suppress(!self.suppress_keys.is_empty());
        // GWToolbox's shorthand weapon ping (on by default).
        let shorthand = self.options.prefs().get(eden_client::options::PrefId::Eden(
            eden_client::options::EdenPref::ShorthandItemPing,
        )) != 0;
        self.hud.set_shorthand_ping(shorthand);
    }

    #[allow(
        clippy::too_many_lines,
        reason = "one dispatch over the windows' notifies"
    )]
    pub(super) fn on_notify_input(&mut self, tree: &mut Tree, res: &mut Resources, notify: Notify) {
        // The UI message log's tap.
        self.hud.log_message(Source::Ui, &notify);
        if let Notify::SelectAgent { agent } = notify {
            // An outpost's roster bar press is also the
            // member selection (an agent not in the roster: nothing).
            self.party_host.select_member(tree, agent);
            self.select_agent(agent);
            return;
        }
        // The Playbooks widget's and window's buttons.
        if self.playbook_notify(tree, notify) {
            return;
        }
        // The Vanquish widget's Ctrl+click.
        if self.timers_click(notify) {
            return;
        }
        // The Timer, damage, statistics and Health Ctrl+clicks.
        if self.ctrl_prints_click(tree, notify) {
            return;
        }
        // The mobile interface's buttons (`mobile`).
        if self.mobile_notify(tree, res, notify) {
            return;
        }
        // The Start menu's button, rows and placed icons (`start_menu`).
        let dragging = self
            .options
            .prefs()
            .flag(eden_client::options::flag::START_MENU_DRAGGING);
        let notify =
            match self
                .start_menu
                .on_notify(tree, res, notify, self.binds.as_ref(), dragging)
            {
                start_menu::MenuNotify::Pass(n) => n,
                start_menu::MenuNotify::Consumed => return,
                start_menu::MenuNotify::Run(item) => {
                    self.run_start_menu_item(tree, res, item);
                    return;
                }
            };
        // A name tag's left press: selected, then the world click's action (a
        // tag click does not pick up an item).
        if let Notify::ClickAgent { agent, double } = notify {
            self.party_host.select_member(tree, agent);
            self.selections.push(agent);
            self.world_clicks(&[(agent, double)]);
            return;
        }
        // A party bar's double click: selected, then the default world action a
        // world click sends.
        if let Notify::ActAgent { agent } = notify {
            // The viewpoint half rides the world click's (one `68`/`66`).
            self.selections.push(agent);
            self.world_clicks(&[(agent, true)]);
            return;
        }
        // The HUD health / energy bars (`hud::stats`): the alert reads the
        // hold as of this press.
        if let Some((stat, agent)) = self.hud.stat_pressed(tree, notify) {
            self.stat_press(stat, agent);
            return;
        }
        // A skill monitor row: `CtoS 36` with the alert hold, else nothing.
        if let Some(skill) = self.hud.monitor_pressed(tree, notify) {
            self.monitor_press(skill);
            return;
        }
        // The cinematic's skip button: `CtoS 99` (`cinematic`).
        if self.cinematic.on_notify(tree, notify) {
            self.requests.push(WorldRequest::CinematicSkip);
            return;
        }
        // A countdown's Cancel (`CtoS 163`), Enter or tournament button.
        if self.mission_clock_notify(tree, notify) {
            return;
        }
        // The defeat dialog's button (`CtoS 167`) or close box.
        if self.party_context_notify(tree, notify) {
            return;
        }
        if self.redirect_dialog_notify(tree, notify) {
            return;
        }
        // A dialogue's close box.
        if self.agent_dialogue.on_notify(tree, notify) {
            return;
        }
        // An unlock blurb's close box.
        if self.unlock_blurb.on_notify(tree, notify) {
            return;
        }
        let Some(notify) = self.options.on_notify(tree, notify) else {
            self.apply_options(tree);
            return;
        };
        self.arm_alert();
        if self.titles.on_notify(notify)
            || self.gwtb_notify(notify)
            || self.help_notify(tree, notify)
            || self.party_list_notify(tree, notify)
            || self.report_notify(tree, notify)
            // A book container's page let go (it reads the bag slots).
            || self.book_drop_notify(tree, notify)
        {
            return;
        }
        if self.hud.on_notify(tree, notify, self.selected) {
            // The level-up button asks for the Skills window.
            if self.hud.take_open_skills() {
                let controlled = self.party_host.controlled();
                let skill_host = &mut self.skill_host;
                let open = eden_feeds::skills_feed::SkillsOpen {
                    pinning: self
                        .options
                        .prefs()
                        .flag(eden_client::options::flag::DIALOG_PINNING),
                    binds: self.binds.as_ref(),
                };
                self.skills
                    .show(tree, controlled, open, || skill_host.data());
            }
            return;
        }
        let Some(notify) = self.skills.on_notify(tree, notify) else {
            return;
        };
        let Some(notify) = self.armory.on_notify(tree, notify) else {
            return;
        };
        if let Notify::CloseClicked(frame) = notify
            && self.inventory_host.close_clicked(tree, frame)
        {
            return;
        }
        self.inventory_host.set_shift(self.held_mods.shift_held());
        let Some(notify) = self
            .inventory_host
            .on_notify(tree, self.forms.as_ref(), notify)
        else {
            // GWToolbox's Ctrl+click storage moves.
            self.qol_item_clicks(tree);
            return;
        };
        let Some(notify) = self.party_host.on_notify(tree, notify) else {
            // The hero picker's adds (`CtoS 30`, as `/addhero`).
            for hero in self.party_host.take_hero_adds() {
                self.add_hero(hero);
            }
            if self.party_host.take_search() {
                self.party_list_open(tree);
            }
            // The commander buttons open or close their panels.
            for agent in self.party_host.take_commander_toggles() {
                self.hud.toggle_hero_panel(tree, agent);
            }
            // The pet buttons open or close their pets' panels.
            for pet in self.party_host.take_pet_toggles() {
                self.hud.toggle_pet_panel(pet);
            }
            if self.party_host.take_redirect_cancel() {
                self.cmd_enter_cancel();
            }
            self.send_party_commands(tree);
            return;
        };
        if let Some((hero, hot_key)) = self.hud.hero_skill_pressed(notify) {
            let press = self.skill_host.press_hero(hero, hot_key, self.selected);
            self.skill_press(tree, press);
            return;
        }
        let notify = match self.skill_host.on_notify(tree, notify, self.selected) {
            Ok(press) => {
                self.skill_press(tree, press);
                return;
            }
            Err(notify) => notify,
        };
        self.chat.on_notify(tree, notify);
        if let Some(url) = self.chat.take_clicked_link(tree) {
            tracing::info!("chat: a web link clicked, queued for the browser");
            self.web.open_link(url);
        }
        if let Some(name) = self.chat.take_target_name(tree) {
            self.chat_target_player(tree, &name);
        }
        if let Some(t) = self.chat.take_clicked_template(tree) {
            // The Code dialog of the link's type.
            let template_type = match t.kind() {
                eden_client::template::TemplateType::Skill => eden_ui::game::templates::TYPE_SKILL,
                eden_client::template::TemplateType::Equipment => {
                    eden_ui::game::templates::TYPE_EQUIPMENT
                }
            };
            self.skills
                .show_template(tree, template_type, t.code(), t.name());
        }
        let Some(choice) = self.dialog.as_ref().and_then(|d| d.choice(notify)) else {
            // The world map's check boxes (the elite filter
            // panel) notify `CheckedOn` / `CheckedOff`, not `Activated`.
            if let Notify::Activated(_) | Notify::CheckedOn(_) | Notify::CheckedOff(_) = notify {
                self.unclaimed.push(notify);
            }
            return;
        };
        if let Some(dialog) = self.dialog.take() {
            dialog.close(tree);
        }
        match choice {
            LogoutChoice::ReturnToGame => {}
            LogoutChoice::CharacterSelect => self.requests.push(WorldRequest::CharacterSelect),
            LogoutChoice::LogOut => self.requests.push(WorldRequest::LogOut),
        }
    }

    /// The chat's keys, the bound action read from the
    /// viewer's binds.
    #[allow(clippy::too_many_lines, reason = "one arm per chat key")]
    pub(super) fn key_first_input(
        &mut self,
        tree: &mut Tree,
        _res: &mut Resources,
        key: &KeyEvent,
        ui_key: Option<u8>,
    ) -> bool {
        // The Options window's armed key box takes the next key; its search
        // field takes Up / Down / Escape.
        if self.options.search_key(tree, key)
            || (key.pressed && !key.repeat && self.options.capture_key(tree, ui_key))
        {
            return true;
        }
        // GWToolbox's hotkeys see the key first (`WndProc`).
        if self.qol_hotkey_key(tree, key, ui_key) {
            return true;
        }
        // Esc drops a skill carried from the Skills window's list, or ends a
        // kit's tool drag (assumed).
        if key.pressed
            && key.key == eden_ui::game::UiKey::Escape
            && (self.skills.cancel_carry() || self.inventory_host.cancel_tool(tree))
        {
            return true;
        }
        // Space presses the world map panel's Travel: a default / cancel
        // button's Enter, Escape or Space beats every game action and the
        // opaque map's key-down never sees it: the tree takes the key.
        if key.pressed && tree.registered_key_target(key.key).is_some() {
            return false;
        }
        // A button's mnemonic (registered as the button's hot key) does too.
        if key.pressed && tree.mnemonic_target(key.key, key.mods).is_some() {
            return false;
        }
        let action = ui_key
            .and_then(KeySlot::new)
            .zip(self.binds.as_ref())
            .and_then(|(slot, binds)| binds.action(slot))
            .map(|a| a.0);
        // While the world map is opaque every game key is swallowed but the
        // other windows' and its own toggle
        // (`maps_hud::world::OPAQUE_MAP_ACTIONS`). A focused control and a
        // modal frame come first, and Escape reaches the map's Close.
        if self.world_map_opaque
            && key.pressed
            && key.key != eden_ui::game::UiKey::Escape
            && tree.key_focus().is_none()
            && tree.modal().is_none()
            && !action.is_some_and(|a| {
                eden_maps::maps_hud::world::OPAQUE_MAP_ACTIONS
                    .contains(&eden_client::keybinds::KeyAction(a))
            })
        {
            return true;
        }
        // While a cinematic plays every key is swallowed (Enter's chat toggle
        // too); a focused control and a modal frame come first.
        if key.pressed
            && tree.key_focus().is_none()
            && tree.modal().is_none()
            && self.cinematic_playing()
        {
            return true;
        }
        // The chat's Shift registrations are raw keys (`keys::raw_key`):
        // Shift+1 reaches it as `1`, not as the `!` the layout gives.
        let chat_key = KeyEvent {
            key: ui_key
                .and_then(eden_ui::game::chat::keys::raw_key)
                .unwrap_or(key.key),
            ..*key
        };
        let used = self.chat.key(tree, &chat_key, action);
        // GWToolbox's command aliases first.
        let sent = self.chat.take_sent();
        for line in self.qol_alias_lines(sent) {
            // GWToolbox's `/age2` and `/resettimer`, never sent.
            if self.timers_command(&line.typed) {
                continue;
            }
            // GWToolbox's `/dialog`, never sent.
            if self.dialog_command(&line.typed) {
                continue;
            }
            // GWToolbox's `/hideme`, never sent.
            if self.qol_command(&line.typed) {
                continue;
            }
            // GWToolbox's chat commands, never sent.
            if self.chat_command(&line.typed) {
                continue;
            }
            // GWToolbox's Twitch whisper, to the channel instead.
            if line.tab == eden_client::chat::ChatTab::Whisper
                && self.twitch_whisper(&line.name, &line.typed)
            {
                continue;
            }
            if let Some(text) = eden_feeds::chat_feed::armory_line(&line) {
                self.requests.push(WorldRequest::Armory(text));
            } else if let Some(page) = eden_feeds::chat_feed::wiki_line(&line) {
                self.web.open_wiki(page);
            } else if eden_feeds::chat_feed::help_line(&line) {
                self.help_open(tree);
            } else if let Some(name) = eden_feeds::chat_feed::report_line(&line) {
                self.report_open(name, false);
            } else if let Some((agent, text)) =
                eden_feeds::chat_feed::compose_line(&line, self.selected)
            {
                // A whisper to a swapped name, to the real one.
                let text = self.qol_whisper(text);
                // GWToolbox's `auto_url`.
                let text = if self.options.pref(eden_client::options::PrefId::Eden(
                    eden_client::options::EdenPref::ChatAutoUrl,
                )) != 0
                {
                    eden_client::qol::auto_url::rewrite(&text).unwrap_or(text)
                } else {
                    text
                };
                // The pending whisper.
                self.offline_whisper_sent(&text);
                self.requests.push(WorldRequest::Chat { agent, text });
                // GWToolbox's market purchase report
                // (`OnSendChatMessage`: a whisper to the order's player).
                if line.tab == eden_client::chat::ChatTab::Whisper {
                    let _ = self.market_whisper_sent(&line.name);
                }
            }
        }
        if used || !key.pressed || tree.key_focus().is_some() || tree.modal().is_some() {
            return used;
        }
        // `UseSkill1..8`: the bar's cast.
        let Some(action) = action else {
            return false;
        };
        self.key_action(tree, action, key.repeat, key.mods.shift)
    }
}
