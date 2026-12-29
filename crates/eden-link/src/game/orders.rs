//! [`GameLink`]'s orders: each makes one `CtoS` on the session and writes it.

use super::{
    Action, CreateCharacter, GameLink, GameSession, GameSessionError, ItemOrder, LinkError,
    MapPoint, ProfessionPreview, Shared, SkillId, SkillKey,
};

/// The wire's two coordinates of `point`; its plane travels beside them.
const fn coord(point: MapPoint) -> eden_network::game::typed::Coord {
    eden_network::game::typed::Coord {
        x: point.x,
        y: point.y,
    }
}

impl GameLink {
    /// Makes one order on the session and writes what it answers.
    pub(super) fn send(
        &self,
        order: impl FnOnce(&mut GameSession) -> Result<Vec<Action>, GameSessionError>,
    ) -> Result<(), LinkError> {
        let mut state = self.shared.lock();
        let actions = order(&mut state.session)?;
        self.shared.pump(&mut state, actions);
        Shared::stopped_if_failed(&state)
    }

    /// Sends `CtoS 99 AbortRequest`: the cinematic skip button. Only on the
    /// player's own press, never automatically; the server decides
    /// (`254 Abort`).
    ///
    /// # Errors
    ///
    /// [`LinkError::Session`] outside `InWorld`; a transport failure.
    pub fn cinematic_abort(&self) -> Result<(), LinkError> {
        self.send(|session| session.cinematic_abort())
    }

    /// The player's text language from now on: `CtoS 148` at once with the
    /// connection up, else what the load names (`GameSession::set_language`).
    ///
    /// # Errors
    ///
    /// A transport failure (latched as for every send).
    pub fn set_language(&self, language: Option<u8>) -> Result<(), LinkError> {
        self.send(|session| session.set_language(language))
    }

    /// Sends `CtoS 146`, the next prefetch batch for `mask`
    /// (`GameSession::request_prefetch_batch`).
    ///
    /// # Errors
    ///
    /// [`LinkError::Session`] outside `InWorld`; a transport failure.
    pub fn request_prefetch_batch(&self, mask: &[u8]) -> Result<(), LinkError> {
        self.send(|session| session.request_prefetch_batch(mask))
    }

    /// Sends `CtoS 147`, one mission's manifest
    /// (`GameSession::request_prefetch_manifest`).
    ///
    /// # Errors
    ///
    /// As [`Self::request_prefetch_batch`].
    pub fn request_prefetch_manifest(&self, mission: u16) -> Result<(), LinkError> {
        self.send(|session| session.request_prefetch_manifest(mission))
    }

    /// Sends `CtoS 175`, the party signal (the ready menu).
    ///
    /// # Errors
    ///
    /// [`LinkError::Session`] outside `InWorld`; a transport failure.
    pub fn party_signal(&self, ready: bool) -> Result<(), LinkError> {
        self.send(|session| session.party_signal(ready))
    }

    /// Sends a skill cast: `CtoS 70 OrderSkill`, or `39 OrderAttackSkill`
    /// when `attack`. `target` 0 is none.
    ///
    /// # Errors
    ///
    /// [`LinkError::Session`] outside `InWorld`; a transport failure.
    pub fn order_skill(
        &self,
        skill: u32,
        copy: u32,
        target: u32,
        alert: bool,
        attack: bool,
    ) -> Result<(), LinkError> {
        use eden_network::game::ctos::SkillOrder;
        use eden_network::game::typed::AgentId;
        let order = SkillOrder {
            key: SkillKey {
                skill: SkillId(skill),
                copy,
            },
            target: AgentId(target),
            alert,
        };
        self.send(|session| session.order_skill(order, attack))
    }

    /// Sends an item order (`CtoS 105`/`108`/`114`/`117`/`126`).
    ///
    /// # Errors
    ///
    /// [`LinkError::Session`] outside `InWorld`; a transport failure.
    pub fn item_order(&self, order: ItemOrder) -> Result<(), LinkError> {
        self.send(|session| session.item_order(order))
    }

    /// Sends `CtoS 161`, inviting a player by name.
    ///
    /// # Errors
    ///
    /// [`LinkError::Session`] outside `InWorld` or for a name over the bound;
    /// a transport failure.
    pub fn party_invite_name(&self, name: &[u16]) -> Result<(), LinkError> {
        self.send(|session| session.party_invite_name(name))
    }

    /// Sends `CtoS 165`, entering the outpost's mission: `selection` is
    /// `SELECT_MISSION_ASK` from the start button, `SELECT_MISSION_COMMIT`
    /// from the warning dialog.
    ///
    /// # Errors
    ///
    /// [`LinkError::Session`] outside `InWorld`; a transport failure.
    pub fn party_select_mission(&self, selection: u32) -> Result<(), LinkError> {
        self.send(|session| session.party_select_mission(selection))
    }

    /// Sends `CtoS 155`, the party's hard mode.
    ///
    /// # Errors
    ///
    /// [`LinkError::Session`] outside `InWorld`; a transport failure.
    pub fn party_hard_mode(&self, on: bool) -> Result<(), LinkError> {
        self.send(|session| session.party_hard_mode(on))
    }

    /// Sends `CtoS 169`, removing the member `player`.
    ///
    /// # Errors
    ///
    /// [`LinkError::Session`] outside `InWorld`; a transport failure.
    pub fn party_remove(&self, player: u32) -> Result<(), LinkError> {
        self.send(|session| session.party_remove(player))
    }

    /// Sends `CtoS 162`, leaving the party.
    ///
    /// # Errors
    ///
    /// [`LinkError::Session`] outside `InWorld`; a transport failure.
    pub fn party_leave(&self) -> Result<(), LinkError> {
        self.send(|session| session.party_leave())
    }

    /// Sends the creation preview: `CtoS 96`, then seven `CtoS 132`
    /// (`GameSession::preview_profession`).
    ///
    /// # Errors
    ///
    /// [`LinkError::Session`] outside `CreationReady`; a transport failure.
    pub fn preview_profession(&self, preview: &ProfessionPreview) -> Result<(), LinkError> {
        self.send(|session| session.preview_profession(preview))
    }

    /// Sends `CtoS 139`, the create (`GameSession::create_character`).
    /// `392` or `395` answers it:
    /// [`Self::created_character`], [`Self::creation_rejection`].
    ///
    /// # Errors
    ///
    /// [`LinkError::Session`] outside `CreationReady` (a create already
    /// outstanding included); a transport failure.
    pub fn create_character(&self, request: &CreateCharacter) -> Result<(), LinkError> {
        self.send(|session| session.create_character(request))
    }

    /// Sends `CtoS 62`, the player's move order, in the world only.
    ///
    /// # Errors
    ///
    /// [`LinkError::Session`] outside `InWorld`; a transport failure.
    pub fn move_to(&self, point: MapPoint) -> Result<(), LinkError> {
        self.send(|session| session.move_to(coord(point), point.plane))
    }

    /// Sends `CtoS 61`, the player's directional move (`GameSession::move_dir`):
    /// where it stood, the walk's `delta`, and the move type.
    ///
    /// # Errors
    ///
    /// As [`Self::move_to`].
    pub fn move_dir(
        &self,
        point: MapPoint,
        delta: [f32; 2],
        move_type: u32,
    ) -> Result<(), LinkError> {
        let [x, y] = delta;
        let delta = eden_network::game::typed::Coord { x, y };
        self.send(|session| session.move_dir(coord(point), point.plane, delta, move_type))
    }

    /// Sends `CtoS 71`, where the player stopped (`GameSession::stop_at`).
    ///
    /// # Errors
    ///
    /// As [`Self::move_to`].
    pub fn stop_at(&self, point: MapPoint) -> Result<(), LinkError> {
        self.send(|session| session.stop_at(coord(point), point.plane))
    }

    /// Sends `CtoS 64`, the player turning in place
    /// (`GameSession::order_rotate`).
    ///
    /// # Errors
    ///
    /// As [`Self::move_to`].
    pub fn order_rotate(&self, angle: f32, rate: f32) -> Result<(), LinkError> {
        self.send(|session| session.order_rotate(angle, rate))
    }

    /// Sends a fieldless `CtoS`: `12` or `13` only, the view tracker's
    /// stall/recovery notices — pass `eden-client`'s `StallNotice::opcode()`.
    /// The composition root is the only caller; the link keeps no timer.
    ///
    /// # Errors
    ///
    /// [`LinkError::Session`] for any other opcode or outside `InWorld`; a
    /// transport failure.
    pub fn send_fieldless(&self, opcode: u16) -> Result<(), LinkError> {
        self.send(|session| session.send_fieldless(opcode))
    }

    /// Sends `CtoS 100`, a chat line (`GameSession::send_chat`): the
    /// composed text and the agent id of a `/` line. The text is content and
    /// is never logged.
    ///
    /// # Errors
    ///
    /// [`LinkError::Session`] outside `InWorld` or for a text of 138 units or
    /// more (nothing sent, the link stays up); a transport failure.
    pub fn send_chat(&self, agent: u32, text: &[u16]) -> Result<(), LinkError> {
        self.send(|session| session.send_chat(agent, text))
    }

    /// Starts leaving the game server: `CtoS 8` (`GameSession::leave`), or a
    /// close before the keys. **Does not wait**: the server's close stops the
    /// link ([`Self::phase`] `Stopped`), and the caller bounds the wait and
    /// then calls [`Self::disconnect`], as retail's 4 s timer does
    /// (on leaving the game).
    ///
    /// # Errors
    ///
    /// A transport failure (latched as for every send).
    pub fn leave(&self) -> Result<(), LinkError> {
        self.send(|session| Ok(session.leave()))
    }
}
