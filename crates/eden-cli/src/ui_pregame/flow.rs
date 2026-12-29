//! The flow: the screen switch and the events that decide it (the delete
//! and the creation applied to the offline roster).

use std::sync::Arc;

use eden_ui::game::screens::char_select::slot_order_after_delete;
use eden_ui::game::screens::{PregameEvent, Screen};
use eden_ui::game::{Resources, Tree};

use super::backdrop::{CreateLook, create_slot_card};
use super::{
    CARD_ERROR_RENAME, CREATE_OUTCOME_ENV, Chooser, PregameContent, Selection,
    card_error_blocks_play, district_prefs, mock_flow, opens_creation, url_launch,
};
use crate::ui_flow::{self, FlowCommand};

impl PregameContent {
    /// Switches to `to` (or rebuilds it) and joins the new screen up.
    pub(super) fn switch(&mut self, tree: &mut Tree, res: &mut Resources, to: Screen) {
        // So does the bug report, a login's.
        self.bug.close(tree, res);
        // The pregame Options dialog belongs to the screen it opened over.
        self.options.close(tree);
        let from = self.ui.screen();
        // The MOTD's items now (the MOTD's text build runs at the
        // login screen's create), none without a location.
        if to == Screen::Login {
            self.model.motd = if self.motd_location {
                let now = std::time::SystemTime::now()
                    .duration_since(std::time::UNIX_EPOCH)
                    .map_or(0, |d| d.as_secs());
                eden_client::login_motd::items(now)
            } else {
                Vec::new()
            };
            // The MOTD file's items first, for the text
            // language (the text language) and the login's territory
            // (the location); none without a location.
            self.model.motd_file = if self.motd_location {
                let language = u32::from(res.strings().language().0);
                let territory = self.model.roster.territory();
                crate::motd_cache::read().map_or_else(Vec::new, |file| {
                    eden_client::login_motd::file_items(&file, language, territory)
                })
            } else {
                Vec::new()
            };
        }
        // The territory pick selects preference 4
        // (`model.district_territory`: the login's blob, or a pick since);
        // with an unusable one and a closest territory the build writes the
        // closest (never yet: Eden makes no geo lookup).
        if to == Screen::CharSelect {
            let choice = eden_ui::game::screens::char_select::territory_choice(
                self.model.roster.territory(),
                self.model.district_territory,
                self.model.closest_territory,
            );
            if let Some(c) = choice.filter(|c| c.write) {
                let ui = u32::from(res.strings().language().0);
                let language =
                    eden_ui::game::screens::char_select::territory_language(c.chosen, ui);
                self.set_district_prefs(c.chosen, language);
            }
        }
        self.ui
            .switch(tree, res, self.forms.as_ref(), to, &self.model);
        if let Some(selection) = self.select_after_build.take() {
            self.selected = match selection {
                Selection::Card(slot) => Some(slot),
                Selection::Nothing => None,
            };
        } else if to == Screen::Play {
            // Play keeps the played card standing until the loading screen
            // (card 0 must not flash here). From the creation
            // screen the new character has no card yet: nobody, never the
            // card selected before the create.
            if from != Screen::CharSelect && from != Screen::Play {
                self.selected = None;
            }
        } else if from != Screen::Play {
            self.selected = Some(0);
        }
        self.built(tree, res);
        // No characters and the account not restricted → a click on
        // `CharCreate`. A live session's first such build only (assumed: once;
        // the offline empty shot page stays).
        if to == Screen::CharSelect
            && self.flow.is_some()
            && !self.auto_created
            && opens_creation(&self.model)
        {
            self.auto_created = true;
            self.next = Some(Screen::CreateType);
        }
    }

    /// The selection is the character-select screen's while it is up: a
    /// re-sort or a rebuild re-selects a character without an event.
    /// Kept as it was on Play.
    pub(super) fn follow_screen(&mut self) {
        if let Some(screen) = self.ui.char_select() {
            self.selected = screen.selected();
        }
    }

    /// A live session's create events:
    /// the picker's choice asks for the creation instance and the create
    /// screen opens on the flow's `Creating` (`session.rs`); the look and
    /// the cancel go to the flow too, then the offline rules run on (the
    /// preview, the screen switch). `true`: the event is done. The mock
    /// session creates offline, as before.
    fn decide_live_create(&mut self, event: PregameEvent) -> bool {
        let Some(flow) = self.flow.as_mut() else {
            return false;
        };
        match event {
            PregameEvent::CreateTypeChosen { pvp } => {
                self.model.creation.pvp = pvp;
                self.create_look = None;
                flow.ask(FlowCommand::CreateBegin { pvp });
                true
            }
            PregameEvent::CreateTypeBack | PregameEvent::CreateCancelled => {
                flow.link.send(FlowCommand::CreateCancel);
                false
            }
            PregameEvent::PreviewAppearance {
                appearance,
                chapter,
                dye,
            } => {
                flow.link.send(FlowCommand::CreatePreview {
                    appearance,
                    chapter,
                    dye,
                });
                false
            }
            _ => false,
        }
    }

    /// The shell's rules for one event. With a session flow, Log In,
    /// Log Out, Play and Delete go to it and the screens follow its updates
    /// ([`Self::follow_flow`]).
    #[allow(
        clippy::too_many_lines,
        reason = "one dispatch over every pregame event"
    )]
    pub(super) fn decide(&mut self, event: PregameEvent) {
        // The URL launch, with or without a session.
        if let PregameEvent::UrlLaunch(url) = event {
            url_launch::launch_login_link(self.urls.as_mut(), url);
            return;
        }
        if event == PregameEvent::BugReport {
            self.bug.ask();
            return;
        }
        if let Some(flow) = self.flow.as_mut() {
            match event {
                // The credentials are read after the input, with the tree.
                PregameEvent::LoginClicked => {
                    flow.submit_login = true;
                    return;
                }
                PregameEvent::LogoutClicked => {
                    // The client clears `LastLoginMethod` and
                    // `PlatformAutoLogin` before the logout notify.
                    {
                        use eden_client::options::{PrefId, flag, value};
                        self.options
                            .set_pref(PrefId::Value(value::LAST_LOGIN_METHOD), 0);
                        self.options
                            .set_pref(PrefId::Flag(flag::PLATFORM_AUTO_LOGIN), 0);
                    }
                    flow.ask(FlowCommand::SignOut);
                    flow.awaiting_code = false;
                    self.next = Some(Screen::Login);
                    return;
                }
                PregameEvent::PlayClicked { slot } => {
                    // The card's own network error code: non-zero shows the
                    // net-error box and does not play. Assumed: the pending
                    // sentinel is not an error.
                    if let Some(error) = self
                        .model
                        .roster
                        .characters()
                        .get(slot)
                        .map(|c| c.error)
                        .filter(|&e| card_error_blocks_play(e))
                    {
                        // `0x6b` opens the forced
                        // rename.
                        if error == CARD_ERROR_RENAME {
                            self.rename_dialog = Some(Some((slot, false)));
                        } else {
                            self.login_error =
                                Some(eden_ui::game::screens::login::net_error_text(error));
                        }
                        return;
                    }
                    // The `StatusOverride` pick (`online_status`).
                    let status = self.picked_status;
                    // Preferences 4/3 live (`district_prefs`; the
                    // fields, as `flow` holds `self.flow`).
                    let district = Some(district_prefs(&self.options));
                    flow.link.status.borrow_mut().sent =
                        u8::try_from(eden_client::session::play::login_status(status)).ok();
                    flow.ask(FlowCommand::PlayWith {
                        slot,
                        status,
                        district,
                    });
                    // For the screens rebuilt after the world (`reselect`).
                    flow.link.played.replace(Some(ui_flow::PlayedCard {
                        roster: Arc::clone(&self.model.roster),
                        index: slot,
                    }));
                    // Kept for a refused Play's way back (`session.rs`).
                    self.selected = Some(slot);
                    // The loading screen at once (as the client):
                    // opened after the switch (`after_input`).
                    self.play_loading = Some(slot);
                    self.next = Some(Screen::Play);
                    return;
                }
                PregameEvent::DeleteConfirmed { slot } => {
                    flow.ask(FlowCommand::Delete(slot));
                    return;
                }
                // The code is read after the input, with the
                // tree (`session::submit`).
                PregameEvent::SecondFactorSubmit => {
                    flow.submit_code = true;
                    return;
                }
                // The key is read after the input
                // (`session::submit`); a closed screen ends its link.
                PregameEvent::AccessKeyCheck => {
                    flow.submit_key = true;
                    return;
                }
                // Edit Account's key check and add: the key is read after
                // the input (`session::submit`), sent once.
                PregameEvent::EditKeyCheck => {
                    flow.edit_key = Some(None);
                    return;
                }
                PregameEvent::EditKeyAdd { force } => {
                    flow.edit_key = Some(Some(force));
                    return;
                }
                PregameEvent::AccountCreateClosed => {
                    flow.ask(FlowCommand::EndAccessKeyCheck);
                    return;
                }
                // The secondary auth frame's Cancel: the flow leaves the prompt
                // (`Flow::cancel`) and the login dialog comes back.
                PregameEvent::SecondFactorCancel => {
                    flow.ask(FlowCommand::CancelCode);
                    return;
                }
                // The chooser's OK and Cancel close it and bring
                // the `Login` dialog back at once; the pick goes to the portal,
                // a Cancel ends the attempt.
                PregameEvent::AccountChosen { index } => {
                    flow.ask(FlowCommand::ChooseAccount(index));
                    self.choose_account = Some(Chooser::Close);
                    return;
                }
                PregameEvent::AccountChooseCancel => {
                    flow.ask(FlowCommand::CancelCode);
                    self.choose_account = Some(Chooser::Close);
                    return;
                }
                // The "connecting" box's Cancel stops the sign-in; the box goes
                // with it.
                PregameEvent::ConnectingCancel => {
                    flow.ask(FlowCommand::CancelCode);
                    flow.connecting_at = None;
                    return;
                }
                // The eula frame's notify 7 / 8 to the login.
                PregameEvent::EulaAccept => {
                    flow.ask(FlowCommand::AcceptEula);
                    return;
                }
                PregameEvent::EulaDecline => {
                    flow.ask(FlowCommand::DeclineEula);
                    return;
                }
                // The dialog's three ways on.
                PregameEvent::ValidationResend => {
                    flow.ask(FlowCommand::EmailResend);
                    return;
                }
                PregameEvent::ValidationContinue => {
                    flow.ask(FlowCommand::EmailContinue);
                    return;
                }
                PregameEvent::ValidationLogout => {
                    flow.ask(FlowCommand::EmailLogout);
                    return;
                }
                PregameEvent::ReconnectYes | PregameEvent::ReconnectNo => {
                    let yes = matches!(event, PregameEvent::ReconnectYes);
                    flow.ask(FlowCommand::ReconnectAnswer(yes));
                    self.reconnect_offer = Some(false);
                    self.reconnect_timed = None;
                    return;
                }
                // OK's name is taken after the
                // input (`session::submit`); Cancel closes it.
                PregameEvent::RenameSubmit { slot, paid } => {
                    flow.submit_rename = Some((slot, paid));
                    return;
                }
                // `CharRename` opens the paid
                // rename for the selected card.
                PregameEvent::RenameClicked => {
                    if self.model.restrictions.rename_available
                        && let Some(slot) = self.selected
                    {
                        self.rename_dialog = Some(Some((slot, true)));
                    }
                    return;
                }
                PregameEvent::RenameCancel => {
                    self.rename_dialog = Some(None);
                    return;
                }
                // Edit Account's site link: one request on the flow's
                // thread, answered by `FlowUpdate::AccountSiteLink`.
                PregameEvent::AccountSiteLink { request, delete } => {
                    flow.ask(FlowCommand::AccountSiteLink { request, delete });
                    return;
                }
                _ => {}
            }
            if !mock_flow() && self.decide_live_create(event) {
                return;
            }
        }
        match event {
            // Handled at the top (`url_launch`, `bug`).
            PregameEvent::UrlLaunch(_) | PregameEvent::BugReport => {}
            // No session: the login succeeds at once.
            PregameEvent::LoginClicked => {
                self.login_succeeded();
                self.next = Some(Screen::CharSelect);
            }
            PregameEvent::LogoutClicked => self.next = Some(Screen::Login),
            // The slot is an index, never a name; no session exists here.
            PregameEvent::PlayClicked { slot } => {
                tracing::info!(slot, "pregame ui: play requested; this mode has no session");
                self.selected = Some(slot);
                self.next = Some(Screen::Play);
            }
            PregameEvent::SelectionChanged { slot } => self.selected = Some(slot),
            // An empty card: nobody stands.
            PregameEvent::SelectionCleared => self.selected = None,
            // The slot is an index, never a name; nothing is sent.
            PregameEvent::DeleteConfirmed { slot } => {
                tracing::info!(
                    slot,
                    "pregame ui: delete confirmed; the offline server answers"
                );
                self.deleting = Some(slot);
            }
            // Character creation (offline).
            PregameEvent::CreateClicked => self.next = Some(Screen::CreateType),
            PregameEvent::CreateTypeBack | PregameEvent::CreateCancelled => {
                self.next = Some(Screen::CharSelect);
            }
            PregameEvent::CreateTypeChosen { pvp } => {
                self.model.creation.pvp = pvp;
                self.create_look = None;
                self.next = Some(Screen::CharCreate);
            }
            PregameEvent::PreviewCamera { mode } => self.create_camera = mode,
            // The appearance word and flags only; no name.
            PregameEvent::CreateRequested { appearance, flags } => {
                if self.flow.is_some() && !mock_flow() {
                    tracing::info!(
                        flags,
                        "pregame ui: create requested; the game server answers"
                    );
                } else {
                    tracing::info!(
                        flags,
                        "pregame ui: create requested; the offline server answers"
                    );
                }
                self.creating = Some((appearance, flags));
            }
            PregameEvent::PreviewAppearance {
                appearance,
                chapter,
                dye,
            } => {
                self.create_look = Some(CreateLook {
                    appearance,
                    chapter,
                    dye,
                });
            }
            // No-ops, each named, the kind only. No catch-all: a new
            // `PregameEvent` does not compile until decided. Pref flags `0x2d`
            // / `0x5f` set at once.
            PregameEvent::RememberChanged { account, password } => {
                use eden_client::options::{PrefId, flag};
                self.options
                    .set_pref(PrefId::Flag(flag::EMAIL_ADDRESS), u32::from(account));
                self.options
                    .set_pref(PrefId::Flag(flag::SAVE_PASSWORD), u32::from(password));
            }
            // The territory pick:
            // Pref value 4 `= t` and pref value 3 `= language`, account
            // preferences (saved as every Options change is).
            PregameEvent::TerritoryPicked {
                territory,
                language,
            } => self.set_district_prefs(territory, language),
            // No session: no portal session to ask; the screen gets the
            // failure after the input.
            PregameEvent::AccountSiteLink { request, .. } => {
                self.site_link_offline = Some(request);
            }
            // No session: nothing is sent; the screen is told after the input.
            PregameEvent::EditKeyCheck => self.key_offline = Some(false),
            PregameEvent::EditKeyAdd { .. } => self.key_offline = Some(true),
            PregameEvent::EditAccountClicked
            | PregameEvent::RenameClicked
            // No session: no portal asks for a code or offers accounts.
            | PregameEvent::SecondFactorSubmit
            | PregameEvent::SecondFactorCancel
            // No session: no key check (the screen's Next stays waiting).
            | PregameEvent::AccessKeyCheck
            | PregameEvent::AccountCreateClosed
            | PregameEvent::AccountChosen { .. }
            | PregameEvent::AccountChooseCancel
            | PregameEvent::ConnectingCancel
            | PregameEvent::EulaAccept
            | PregameEvent::EulaDecline
            | PregameEvent::ValidationResend
            | PregameEvent::ValidationContinue
            | PregameEvent::ValidationLogout
            | PregameEvent::ReconnectYes
            | PregameEvent::ReconnectNo
            | PregameEvent::RenameSubmit { .. }
            | PregameEvent::RenameCancel => {
                tracing::debug!(kind = ?event, "pregame ui: nothing to do");
            }
        }
    }

    /// A confirmed delete of roster slot `slot`, answered by the offline
    /// server as a session's `AtoC 3` would be (no socket), always
    /// with success: `SlotOrder` is saved from the old list (the rest keep
    /// their places), the card leaves the roster the screen shows (created
    /// cards included), and the screen runs `DeleteCharacter`'s local half,
    /// which re-selects the current character or nothing. A slot past the list
    /// sends nothing. The backdrop follows the selection; the card faces
    /// re-render for the new list (the `sync`).
    pub(super) fn apply_delete(&mut self, tree: &mut Tree, slot: usize) {
        let Some(roster) = self.model.roster.without(slot) else {
            return;
        };
        let slots = self
            .model
            .capacity
            .and_then(|c| usize::try_from(c).ok())
            .unwrap_or_else(|| self.model.roster.characters().len());
        self.model.slot_order =
            slot_order_after_delete(&self.model.roster, &self.model.slot_order, slots, slot);
        self.model.roster = Arc::new(roster);
        if let Some(screen) = self.ui.char_select_mut() {
            screen.character_deleted(tree, &self.model, slot);
        }
        self.follow_screen();
    }

    /// The offline server's answer to a create (no socket).
    /// `EDEN_UI_CREATE_OUTCOME` = `ok` (the default) or a numeric rejection
    /// code (25, 29, 31). On success the new card joins the roster **in memory
    /// only** (never persisted, no `SlotOrder` write), carrying the typed name
    /// the screen hands over once, the look and its starter clothing; character
    /// select comes back with it selected. A rejection re-enables the screen
    /// with its dialog. A live session's create goes to the flow
    /// (`Flow::create`), whose server answers; the outcome variable is the
    /// offline server's only.
    pub(super) fn apply_create(&mut self, tree: &mut Tree, appearance: u32, flags: u8) {
        let live = self.flow.is_some() && !mock_flow();
        let code = std::env::var(CREATE_OUTCOME_ENV)
            .ok()
            .and_then(|v| v.trim().parse::<u32>().ok())
            .filter(|&c| c != 0 && !live);
        let Some(screen) = self.ui.char_create_mut() else {
            return;
        };
        if let Some(code) = code {
            tracing::info!(code, "pregame ui: the offline server rejects the create");
            screen.create_rejected(tree, code);
            return;
        }
        let Some(name) = screen.created_name(tree) else {
            screen.create_rejected(tree, 0);
            return;
        };
        // The mock session's server answers (`Flow::create_offline`): the
        // card must be in the session's roster, or its Play and Delete are
        // refused as past the list. Its roster update brings character select.
        let units = if self.flow.is_some() {
            let Some(units) = screen.created_units(tree) else {
                screen.create_rejected(tree, 0);
                return;
            };
            Some(units)
        } else {
            None
        };
        let look = self.create_look.unwrap_or(CreateLook {
            appearance,
            chapter: 1,
            dye: eden_client::ui_creation::STARTER_DYES[0],
        });
        let mut card = create_slot_card(CreateLook { appearance, ..look });
        card.name = name;
        card.is_pvp = self.model.creation.pvp;
        if card.is_pvp {
            card.campaign = 0;
        }
        if live {
            tracing::info!(flags, "pregame ui: create sent to the game server");
        } else {
            tracing::info!(
                flags,
                "pregame ui: the offline server creates the character"
            );
        }
        let index = self.model.roster.characters().len();
        if let (Some(flow), Some(name)) = (self.flow.as_mut(), units) {
            // Offline, the grown roster brings character select; live, `392`
            // plays the new character (`Flow::create`).
            if mock_flow() {
                flow.created = Some(index);
            }
            flow.ask(FlowCommand::Create { name, card, flags });
            self.create_look = None;
            return;
        }
        self.model.roster = Arc::new(self.model.roster.with_created(card));
        self.select_after_build = Some(Selection::Card(index));
        self.create_look = None;
        self.next = Some(Screen::CharSelect);
    }
}
