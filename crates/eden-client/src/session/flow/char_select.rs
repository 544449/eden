//! Character select's calls: Play, delete, rename, Edit Account's keys, and the
//! roster they are made on.

use super::{
    AuthTransport, CharacterCard, CharacterName, Clock, Directive, Flow, FlowError, FlowStage,
    FlowUpdate, GameTransport, PlayRefusal, PortalSignIn, PregameCharacters, Session, SessionError,
};

impl<P, A, G, C> Flow<P, A, G, C>
where
    P: PortalSignIn,
    A: AuthTransport,
    G: GameTransport,
    C: Clock,
{
    /// Play the character at roster `index`.
    ///
    /// # Errors
    ///
    /// [`FlowError::OutOfOrder`] off character select;
    /// [`FlowError::NoSuchCharacter`] past the roster;
    /// [`FlowError::MapPastZoneTable`] for a card whose map has no zone row.
    pub fn play(&mut self, index: usize) -> Result<(), FlowError> {
        self.play_with_status(index, u32::from(crate::friends::status::ONLINE))
    }

    /// The screens' current preferences 4/3 for the next Play
    /// (`Session::set_district_prefs`); `None` reads the login blob's.
    pub fn set_district_prefs(&mut self, prefs: Option<(u32, u32)>) {
        if let Some(session) = self.session.as_mut() {
            session.set_district_prefs(prefs);
        }
    }

    /// [`Self::play`] with the character select's
    /// status override pick (`Session::play_with_status`).
    ///
    /// # Errors
    ///
    /// As [`Self::play`].
    pub fn play_with_status(&mut self, index: usize, status: u32) -> Result<(), FlowError> {
        if self.stage == FlowStage::CharSelect
            && let Some(record) = self.reconnect_for(index)
        {
            return self.reconnect(index, record, status);
        }
        let played = self.roster_call(
            index,
            "a play",
            |session, index| session.play_with_status(index, status),
            FlowStage::Joining,
        );
        if played.is_err() && self.stage == FlowStage::CharSelect {
            self.updates.push_back(FlowUpdate::PlayNotSent);
        }
        played
    }

    /// Delete the character at roster `index` (the typed-name guard is the
    /// screen's, before this call).
    ///
    /// # Errors
    ///
    /// As [`Self::play`].
    pub fn delete(&mut self, index: usize) -> Result<(), FlowError> {
        self.roster_call(
            index,
            "a delete",
            Session::delete_character,
            FlowStage::Deleting,
        )
    }

    /// Rename the character at roster `index` to
    /// `name` (the typed units), free (`CtoA 42`) or `paid` (`CtoA 55`);
    /// [`FlowUpdate::Renamed`] tells the end.
    ///
    /// # Errors
    ///
    /// [`FlowError::OutOfOrder`] off character select, for a name that is not
    /// UTF-16, or when the session refuses.
    pub fn rename(&mut self, index: usize, name: &[u16], paid: bool) -> Result<(), FlowError> {
        const WHAT: &str = "a rename";
        let (true, Some(session), Ok(name)) = (
            self.stage == FlowStage::CharSelect,
            self.session.as_mut(),
            String::from_utf16(name),
        ) else {
            return Err(FlowError::OutOfOrder { what: WHAT });
        };
        match session.rename_character(index, &name, paid) {
            Ok(directives) => {
                self.run_or_fail(directives);
                Ok(())
            }
            Err(_) => Err(FlowError::OutOfOrder { what: WHAT }),
        }
    }

    /// Edit Account's key check on the logged-in link (`CtoA 28`);
    /// [`FlowUpdate::AccessKey`] tells the answer. One send. The key is
    /// account data: never logged.
    ///
    /// # Errors
    ///
    /// [`FlowError::OutOfOrder`] off character select or when the session
    /// refuses; [`FlowUpdate::KeyNotSent`] tells it.
    pub fn check_key(&mut self, key: &str) -> Result<(), FlowError> {
        self.key_call(false, |s| s.check_key(key))
    }

    /// Edit Account's Add Key (`CtoA 30`, `force` after the overlap box's
    /// yes); [`FlowUpdate::KeyAdded`] tells the answer. One send, no retry:
    /// a key is spent for good.
    ///
    /// # Errors
    ///
    /// As [`Self::check_key`].
    pub fn add_key(&mut self, key: &str, force: bool) -> Result<(), FlowError> {
        self.key_call(true, |s| s.add_key(key, force))
    }

    /// One logged-in key send (`add`, else the check) at character select;
    /// a refusal is [`FlowUpdate::KeyNotSent`].
    pub(super) fn key_call(
        &mut self,
        add: bool,
        call: impl FnOnce(&mut Session) -> Result<Vec<Directive>, SessionError>,
    ) -> Result<(), FlowError> {
        let what = if add { "an add key" } else { "a key check" };
        let made = match self.session.as_mut() {
            Some(session) if self.stage == FlowStage::CharSelect => call(session).ok(),
            _ => None,
        };
        let Some(directives) = made else {
            self.updates.push_back(FlowUpdate::KeyNotSent { add });
            return Err(FlowError::OutOfOrder { what });
        };
        self.run_or_fail(directives);
        Ok(())
    }

    /// The character-select screen was built (call on every build, as the
    /// client's frame asks for the promotion bits each time: `CtoA 53`).
    /// Nothing off character select.
    pub fn char_select_shown(&mut self) {
        if self.stage != FlowStage::CharSelect {
            return;
        }
        let Some(session) = self.session.as_mut() else {
            return;
        };
        match session.char_select_built() {
            Ok(directives) => {
                let asked = !directives.is_empty();
                if self.run_or_fail(directives) && asked {
                    self.expect_answer();
                }
            }
            Err(error) => self.fail(Self::session_failure(&error)),
        }
    }

    pub(super) fn roster_call(
        &mut self,
        index: usize,
        what: &'static str,
        call: impl FnOnce(&mut Session, usize) -> Result<Vec<Directive>, SessionError>,
        next: FlowStage,
    ) -> Result<(), FlowError> {
        if self.stage != FlowStage::CharSelect {
            return Err(FlowError::OutOfOrder { what });
        }
        let Some(session) = self.session.as_mut() else {
            return Err(FlowError::OutOfOrder { what });
        };
        let directives = match call(session, index) {
            Ok(directives) => directives,
            Err(SessionError::NoSuchCharacter { index, count }) => {
                return Err(FlowError::NoSuchCharacter { index, count });
            }
            Err(SessionError::MapPastZoneTable { map_id }) => {
                return Err(FlowError::MapPastZoneTable { map_id });
            }
            Err(_) => return Err(FlowError::OutOfOrder { what }),
        };
        self.set_stage(next);
        match self.run(directives) {
            Ok(()) if next == FlowStage::Joining => self.expect_answer(),
            Ok(()) => {}
            Err(failure) => self.fail(failure),
        }
        Ok(())
    }

    /// The server refused a Play (the select's or the instance request's `AtoC 3`):
    /// the session is back at character select with nothing pending, the
    /// screens are told the net error and which request it closed (back to
    /// character select with its error box).
    pub(super) fn play_refused(&mut self, error: u32, refused: PlayRefusal) {
        tracing::warn!(
            error,
            "session flow: the play was refused; back to character select"
        );
        if let Some(session) = self.session.as_mut() {
            session.play = None;
            session.state = super::super::SessionState::Pregame;
        }
        self.play_created = None;
        self.set_stage(FlowStage::CharSelect);
        self.updates
            .push_back(FlowUpdate::PlayRefused { error, refused });
    }

    pub(super) fn push_roster(&mut self) {
        if let Some(roster) = self.session.as_ref().and_then(Session::roster_snapshot) {
            self.updates.push_back(FlowUpdate::Roster(Box::new(roster)));
            let current = self.session.as_ref().and_then(Session::current_slot);
            self.updates
                .push_back(FlowUpdate::CurrentCharacter(current));
        }
    }

    /// The roster with the cards a written summary changed, when `stage` is
    /// the screen that shows them.
    pub(super) fn show_written_summary(&mut self, stage: FlowStage) {
        if stage == FlowStage::CharSelect
            && let Some(session) = self.session.as_mut()
            && session.take_summary_written()
        {
            self.push_roster();
        }
    }
}

impl Session {
    /// The roster slot whose `AtoC 7` `Guid` is the account's current
    /// character (`AtoC 17`), if one is.
    #[must_use]
    pub fn current_slot(&self) -> Option<usize> {
        let current = self.current_character?;
        self.guids.iter().position(|&guid| guid == Some(current))
    }

    /// A copy of the roster for a screen on another thread.
    ///
    /// [`CharacterName`] is deliberately not `Clone`; this module holds the
    /// names in the clear already (the parent's "one thing held in the
    /// clear"), so it mints new ones rather than adding a copy path to the
    /// redacted type. `None` before the login completed.
    #[must_use]
    pub fn roster_snapshot(&self) -> Option<PregameCharacters> {
        let view = self.pregame.as_ref()?;
        let mut copy = PregameCharacters::from_login(
            view.territory(),
            view.billing(),
            view.access_features().to_vec(),
        )
        .with_labels(view.labels().clone())
        .with_login_extras_of(view);
        for (card, name) in view.characters().iter().zip(&self.names) {
            copy.push(CharacterCard {
                name: CharacterName::new(name.clone()),
                error: card.error,
                last_outpost: card.last_outpost,
                campaign: card.campaign,
                level: card.level,
                is_pvp: card.is_pvp,
                helm_shown: card.helm_shown,
                has_guild: card.has_guild,
                primary_profession: card.primary_profession,
                secondary_profession: card.secondary_profession,
                appearance_word: card.appearance_word,
                worn: card.worn.clone(),
                dye: card.dye.clone(),
                beta_modes: card.beta_modes,
            });
        }
        Some(copy)
    }
}
