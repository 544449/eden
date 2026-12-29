//! The account link's half of character creation.
//!
//! ```text
//!   Pregame ── request_creation_instance ──▶ CtoA 41 {map type 11}
//!   CreationInstanceRequested ◀── AtoC 9 ──▶ Directive::ConnectGame
//!   CreationInstanceRequested ◀── AtoC 3 (an error) ── Pregame, InstanceRefused
//!   CreationInstance (the game link runs 393 … 392; eden-network)
//!                ── select_created_character ──▶ CtoA 10 {392's name}
//!   CharacterSelectSent ◀── AtoC 3 ── Pregame (the existing select edge)
//!   Pregame ── play_created ──▶ {CtoA 14 {1}, CtoA 41} (play.rs's Play)
//!   CreationInstance* ── leave_creation ──▶ Pregame (nothing sent here)
//! ```
//!
//! The creator link's header takes [`Session::creation_handoff`]: the
//! account `Guid` and the **current character's**.
//!
//! # What the client does
//!
//! - **`CtoA 41`.** The map type is 11. The fifth word
//!   (`RequestGameInstance::territory`, Headquarter's `district`) is a
//!   **territory**, and the sixth a language, `0` here. The territory is a
//!   caller input: `AtoC 17 AccountInfo` carries the account's.
//! - **`AtoC 9`** answers it; the game link is opened from it.
//! - **`AtoC 3`** with a net error refuses it: the client asks again only for a
//!   guild hall or a mission other than 0, so this request goes straight to the
//!   error box, as a refused Play's.
//! - **`CtoA 10`.** The client selects with the name **from `StoC 392`**, not
//!   the one typed; on that transaction's success the client logs the character
//!   in.
//!
//! # What is not here
//!
//! - **Leaving the create screen's link.** The client's cancel sends `CtoS 8`
//!   to leave the game (the driver's); this link sends nothing
//!   ([`Session::leave_creation`]).
//! - **The game link.** `eden-network`'s `GameSession` holds it; this crate
//!   may not name that crate, so `392`'s name and summary arrive
//!   here as plain slices.
//!
//! # Personal data
//!
//! The created name joins the module's private name list exactly as an
//! `AtoC 7` name does (the parent module's "one thing this module holds in the
//! clear"); no error or directive carries it.

use eden_account::msg::atoc::RedirectClientResponse;
use eden_account::msg::ctoa::{CharacterSelect, RequestGameInstance};
use eden_account::msg::{CtoA, Guid, NET_SUCCESS};

use super::play::{GameHandoff, InstanceAsk, Place, REQUEST_GAME_INSTANCE};
use super::{Directive, Session, SessionError, SessionState};

/// `CtoA 41`'s map type for the character-creation instance.
pub const CREATION_MAP_TYPE: u32 = 11;
/// Its district word.
const CREATION_DISTRICT: u32 = 0;
/// The creation's request, as its refusal tells it.
pub(super) const CREATION_ASK: InstanceAsk = InstanceAsk {
    opcode: REQUEST_GAME_INSTANCE,
    map_id: 0,
    district: CREATION_DISTRICT,
    asked_again: false,
};

impl Session {
    /// Asks for the character-creation instance: `CtoA 41 {map type 11}`.
    ///
    /// `territory` is the account's (see the module docs); the other three
    /// words are zero.
    ///
    /// # Errors
    ///
    /// [`SessionError::OutOfOrder`] outside [`SessionState::Pregame`].
    pub fn request_creation_instance(
        &mut self,
        territory: u32,
    ) -> Result<Vec<Directive>, SessionError> {
        Self::admit(
            self.state == SessionState::Pregame,
            "a character-creation request",
        )?;
        let trans = self.next_trans;
        let bytes = self.encoded(&CtoA::RequestGameInstance(RequestGameInstance {
            trans,
            map_type: CREATION_MAP_TYPE,
            map_id: 0,
            region: CREATION_DISTRICT,
            territory,
            language: 0,
        }))?;
        self.next_trans = Self::after(self.next_trans);
        self.creation_trans = trans;
        self.state = SessionState::CreationInstanceRequested;
        Ok(vec![self.encrypted(bytes)])
    }

    /// Selects the character the game link reported in `StoC 392`:
    /// `CtoA 10` with that name, and the character joins the roster.
    ///
    /// `name_units` and `summary` are `392`'s name and summary as
    /// `eden-network`'s `CreatedCharacter` hands them out. The completion is
    /// the existing select edge: `AtoC 3` on this transaction returns to
    /// [`SessionState::Pregame`].
    ///
    /// # Errors
    ///
    /// [`SessionError::OutOfOrder`] outside [`SessionState::CreationInstance`];
    /// [`SessionError::CreatedName`] for a name that is not UTF-16;
    /// [`SessionError::Summary`] for a summary that does not parse. Nothing
    /// changes on an error.
    pub fn select_created_character(
        &mut self,
        name_units: &[u16],
        summary: &[u8],
    ) -> Result<Vec<Directive>, SessionError> {
        Self::admit(
            self.state == SessionState::CreationInstance,
            "a created-character selection",
        )?;
        let name = String::from_utf16(name_units).map_err(|_| SessionError::CreatedName)?;
        let card = Self::card(&name, 0, summary)?;
        let trans = self.next_trans;
        let select = CharacterSelect { trans, name: &name };
        let bytes = self.encoded(&CtoA::CharacterSelect(select))?;
        self.next_trans = Self::after(self.next_trans);
        self.select_trans = trans;
        if let Some(view) = self.pregame.as_mut() {
            view.push(card);
        }
        self.names.push(name);
        // `392` carries no `Guid` this crate sees; a Play takes the re-select
        // `AtoC 17`'s (`play.rs`).
        self.guids.push(None);
        self.places.push(Place::Outpost);
        self.summaries.records.push(None);
        self.play = None;
        self.state = SessionState::CharacterSelectSent;
        Ok(vec![self.encrypted(bytes)])
    }

    /// The offline demo's create, answered by the mock server with no wire
    /// message (`Flow::create_offline`; a live create runs the creation
    /// instance instead, `Flow::create`): the character joins the roster as
    /// [`Self::select_created_character`] adds it, minus the `CtoA 10`. Its
    /// first Play sends that select (no `Guid` here, `play.rs`), as retail
    /// selects after every create.
    ///
    /// # Errors
    ///
    /// As [`Self::select_created_character`], outside [`SessionState::Pregame`].
    pub(in crate::session) fn adopt_offline_character(
        &mut self,
        name: String,
        summary: &[u8],
    ) -> Result<(), SessionError> {
        Self::admit(self.state == SessionState::Pregame, "an offline create")?;
        let card = Self::card(&name, 0, summary)?;
        let Some(view) = self.pregame.as_mut() else {
            return Err(SessionError::OutOfOrder {
                what: "an offline create",
            });
        };
        view.push(card);
        self.names.push(name);
        self.guids.push(None);
        self.places.push(Place::Outpost);
        self.summaries.records.push(None);
        Ok(())
    }

    /// What the creation instance's game connect needs, from `AtoC 9` on the
    /// creation transaction; `None` otherwise or before the login's `AtoC 17`.
    ///
    /// The header's two `Guid`s are the account's and the **current
    /// character's**, which the login and re-select `AtoC 17` set; the creation
    /// request names no character. Eden has it as the latest `AtoC 17`'s, zero
    /// without one. **Divergence:** the client also zeroes it when it deletes
    /// the current character; Eden's delete does not.
    #[must_use]
    pub fn creation_handoff(&self, redirect: RedirectClientResponse) -> Option<GameHandoff> {
        if self.state != SessionState::CreationInstance || redirect.trans != self.creation_trans {
            return None;
        }
        Some(GameHandoff {
            redirect,
            account_guid: self.account_guid?,
            character_guid: self.current_character.unwrap_or(Guid::new([0; 16])),
        })
    }

    /// The creation instance was left without a character (the screen's
    /// cancel, or its link failing): back to [`SessionState::Pregame`] on this
    /// link, nothing sent here (the game link's `CtoS 8` is the driver's). A
    /// late `AtoC 9` on the creation transaction is then counted like any
    /// unwanted message.
    ///
    /// # Errors
    ///
    /// [`SessionError::OutOfOrder`] outside the two creation states.
    pub fn leave_creation(&mut self) -> Result<(), SessionError> {
        Self::admit(
            matches!(
                self.state,
                SessionState::CreationInstanceRequested | SessionState::CreationInstance
            ),
            "a creation leave",
        )?;
        self.state = SessionState::Pregame;
        Ok(())
    }

    /// Plays the character [`Self::select_created_character`] added, once
    /// its select completed: `{CtoA 14 {1}, CtoA 41}` for its outpost, with
    /// no second `CtoA 10`. The client sets the created character current and
    /// logs it in with `392`'s map: `14 {1}` + `41` right after the select's
    /// `AtoC 3`. The card's `Guid` is the select's re-select `AtoC 17`'s
    /// (`play.rs`).
    ///
    /// `CtoA 41`'s second word is the zone's game type, as for any Play
    /// (`play.rs`). **A divergence**: the map is the card's `lastOutpost` from
    /// the summary, Assumed: equal to `392`'s map.
    ///
    /// # Errors
    ///
    /// [`SessionError::OutOfOrder`] off [`SessionState::Pregame`] or with no
    /// re-select `AtoC 17`; [`SessionError::NoSuchCharacter`] past the
    /// roster.
    pub fn play_created(&mut self, index: usize) -> Result<Vec<Directive>, SessionError> {
        let Some(current) = self
            .current_character
            .filter(|_| self.state == SessionState::Pregame)
        else {
            return Err(SessionError::OutOfOrder {
                what: "a created character's play",
            });
        };
        let count = self.guids.len();
        let Some(slot) = self.guids.get_mut(index) else {
            return Err(SessionError::NoSuchCharacter { index, count });
        };
        if slot.is_none() {
            *slot = Some(current);
        }
        // The client logs a created character in with status 4.
        self.play_as(index, true, super::retail::PLAYER_STATUS_ONLINE)
    }

    /// `AtoC 3` refusing the creation's `CtoA 41`: no `AtoC 9` follows, so the
    /// request ends here, back at [`SessionState::Pregame`], for the caller to
    /// raise as [`SessionError::InstanceRefused`]. `false`: not that refusal.
    pub(super) fn on_creation_refused(&mut self, trans: u32, error: u32) -> bool {
        if self.state != SessionState::CreationInstanceRequested
            || trans != self.creation_trans
            || error == NET_SUCCESS
        {
            return false;
        }
        tracing::warn!(error, "creation: CtoA 41 refused");
        self.state = SessionState::Pregame;
        true
    }

    /// `AtoC 9` on the creation transaction (or a Play's, `play.rs`): hand the
    /// game server to the driver. On any other transaction, or in any other
    /// state, it is counted like every unwanted message.
    pub(super) fn on_redirect(&mut self, response: RedirectClientResponse) -> Vec<Directive> {
        if let Some(out) = self.on_play_redirect(response) {
            return out;
        }
        if self.state == SessionState::CreationInstanceRequested
            && response.trans == self.creation_trans
        {
            self.state = SessionState::CreationInstance;
            return vec![Directive::ConnectGame(response)];
        }
        self.dropped = self.dropped.saturating_add(1);
        Vec::new()
    }
}
