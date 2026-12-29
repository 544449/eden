//! What the world's windows send: on the game link (chat, party, movement,
//! skills, items) and on the account link (status, friends, district counts,
//! redirects).

use super::{
    AuthTransport, Clock, Directive, Flow, FlowError, FlowFailure, FlowStage, FlowUpdate,
    GameIoError, GameTransport, InstanceAsk, MoveCommand, NO_ACCOUNT_LINK, PartyCommand,
    PortalSignIn, SENT_RING_SLOTS, SentChat, Session, SessionError, StallNotice, told,
};

impl<P, A, G, C> Flow<P, A, G, C>
where
    P: PortalSignIn,
    A: AuthTransport,
    G: GameTransport,
    C: Clock,
{
    /// The drawn world's stall notice (`World::advance_view`'s answer), sent
    /// on the game link. A send that fails is a game-link failure.
    ///
    /// # Errors
    ///
    /// [`FlowError::OutOfOrder`] outside the world; nothing is sent.
    pub fn send_stall_notice(&mut self, notice: StallNotice) -> Result<(), FlowError> {
        self.on_game_link("a stall notice")?;
        if let Err(error) = self.game.send_stall_notice(notice) {
            self.link_lost(FlowFailure::GameIo(error));
        }
        Ok(())
    }

    /// The chat window's line (`CtoS 100`), composed by `crate::chat::compose`,
    /// sent on the game link. A refused line changes nothing; a send that fails
    /// is a game-link failure.
    ///
    /// # Errors
    ///
    /// [`FlowError::OutOfOrder`] outside the world, or when the link refused
    /// the line; nothing is sent.
    pub fn send_chat(&mut self, agent: u32, text: &[u16]) -> Result<(), FlowError> {
        const WHAT: &str = "a chat message";
        self.on_game_link(WHAT)?;
        match self.game.send_chat(agent, text) {
            Ok(()) => {
                // The line goes into the 16-slot ring first.
                if let Some(slot) = self.sent_ring.get_mut(self.sent_next) {
                    *slot = Some(SentChat(text.to_vec()));
                }
                self.sent_next = self.sent_next.saturating_add(1);
                if self.sent_next >= SENT_RING_SLOTS {
                    self.sent_next = 0;
                }
                Ok(())
            }
            Err(GameIoError::Refused) => Err(FlowError::OutOfOrder { what: WHAT }),
            Err(error) => {
                self.link_lost(FlowFailure::GameIo(error));
                Ok(())
            }
        }
    }

    /// The party window's command (the ready menu, Leave), sent on the game
    /// link; membership changes only when the server answers.
    ///
    /// # Errors
    ///
    /// As [`Self::send_chat`].
    pub fn send_party(&mut self, command: PartyCommand) -> Result<(), FlowError> {
        self.game_send("a party command", |game| game.send_party(command))
    }

    /// The cinematic skip button: `CtoS 99`, sent on the game link.
    ///
    /// # Errors
    ///
    /// As [`Self::send_party`].
    pub fn send_cinematic_abort(&mut self) -> Result<(), FlowError> {
        self.game_send(
            "a cinematic skip",
            super::transport::GameTransport::send_cinematic_abort,
        )
    }

    /// The friends window's status selector: `CtoA 14 SetPlayerStatus` on
    /// the account link (`Session::set_player_status`), in the world only.
    ///
    /// # Errors
    ///
    /// [`FlowError::OutOfOrder`] outside the world or with no session.
    pub fn set_player_status(&mut self, status: u32) -> Result<(), FlowError> {
        self.account_send("a player status", |s| s.set_player_status(status))
    }

    /// The player's text language: told to the login server at every login
    /// from here on (nothing when English), and at once on a standing link
    /// when it differs from the last one told (`Session::set_language`).
    /// Then the game server, by [`GameTransport::set_language`]. A language
    /// the client never tells ([`told`]) sends neither anything.
    pub fn set_language(&mut self, language: u32) {
        let told = told(language);
        if told.is_some() {
            self.language = language;
            let sent = match self.session.as_mut().map(|s| s.set_language(language)) {
                Some(Ok(directives)) => self.run(directives),
                Some(Err(error)) => Err(Self::session_failure(&error)),
                None => Ok(()),
            };
            if let Err(failure) = sent {
                self.fail(failure);
            }
        }
        self.game.set_language(told);
    }

    /// The friends window's add / remove / move / rename: `CtoA 26` / `12` /
    /// `27` on the account link (`Session::send_friend`), in the world only.
    /// The answer comes back in [`FlowUpdate::Friends`].
    ///
    /// # Errors
    ///
    /// [`FlowError::OutOfOrder`] outside the world or with no session.
    pub fn send_friend(&mut self, send: &crate::friends::FriendSend) -> Result<(), FlowError> {
        self.account_send("a friend request", |s| s.send_friend(send))
    }

    /// A district list's open: `CtoA 11 QueryInstanceCount` on the account
    /// link (`Session::query_instance_count`), in the world only. The
    /// answer comes back as [`FlowUpdate::DistrictCounts`].
    ///
    /// # Errors
    ///
    /// [`FlowError::OutOfOrder`] outside the world or with no session.
    pub fn query_instance_count(
        &mut self,
        mission: u32,
        territory: i32,
        game_type: u32,
    ) -> Result<(), FlowError> {
        self.account_send("an instance count query", |s| {
            s.query_instance_count(mission, territory, game_type)
        })
    }

    /// The observer's leave (the map select while observing):
    /// `CtoA 41` on the account link (`Session::redirect_mission`), in the
    /// world only. Its `AtoC 9` leaves this game link (`CtoS 8`) and joins
    /// the next ([`FlowStage::Joining`], then its `InWorld`).
    ///
    /// # Errors
    ///
    /// [`FlowError::OutOfOrder`] outside the world or with no session.
    pub fn redirect_mission(
        &mut self,
        to: crate::maps::world_map::district::District,
    ) -> Result<(), FlowError> {
        const WHAT: &str = "an in-game redirect";
        self.on_game_link(WHAT)?;
        let ask = InstanceAsk {
            opcode: eden_account::msg::ctoa::opcode::REQUEST_GAME_INSTANCE,
            map_id: to.mission,
            district: to.district,
            asked_again: false,
        };
        self.ask_redirect(ask, WHAT, |s| s.redirect_mission(to))
    }

    /// The guild hall while observing: `CtoA 37` on the account link
    /// (`Session::redirect_guild_hall`), in the world only; then as
    /// [`Self::redirect_mission`]. `CtoS 176` is the connected, not-observing
    /// branch only.
    ///
    /// # Errors
    ///
    /// [`FlowError::OutOfOrder`] outside the world or with no session.
    pub fn redirect_guild_hall(&mut self, guild: eden_account::msg::Guid) -> Result<(), FlowError> {
        const WHAT: &str = "an in-game redirect";
        self.on_game_link(WHAT)?;
        let ask = InstanceAsk {
            opcode: eden_account::msg::ctoa::opcode::REQUEST_GUILD_HALL,
            map_id: 0,
            district: 0,
            asked_again: false,
        };
        self.ask_redirect(ask, WHAT, |s| s.redirect_guild_hall(guild))
    }

    /// An in-game redirect's request on the account link. With that link
    /// lost the world stays and shows the net error instead.
    pub(super) fn ask_redirect(
        &mut self,
        ask: InstanceAsk,
        what: &'static str,
        request: impl FnOnce(&mut Session) -> Result<Vec<Directive>, SessionError>,
    ) -> Result<(), FlowError> {
        if !self.account_down {
            self.session_request(what, request)?;
        }
        if self.account_down {
            self.updates.push_back(FlowUpdate::RedirectRefused {
                error: NO_ACCOUNT_LINK,
                ask,
            });
        }
        Ok(())
    }

    /// The controlled agent's movement order (the walk's `CtoS 61`/`71`/`64`,
    /// a click's `62`), sent on the game link: the existing sends the world
    /// model's orders name (`crate::world::control`).
    ///
    /// # Errors
    ///
    /// As [`Self::send_party`].
    pub fn send_move(&mut self, command: MoveCommand) -> Result<(), FlowError> {
        self.game_send("a movement order", |game| game.send_move(command))
    }

    /// The skillbar's command (a cast), sent on the game link.
    ///
    /// # Errors
    ///
    /// As [`Self::send_chat`].
    pub fn send_skill(
        &mut self,
        command: crate::skillbar::SkillbarCommand,
    ) -> Result<(), FlowError> {
        self.game_send("a skill command", |game| game.send_skill(command))
    }

    /// An inventory order, sent on the game link.
    ///
    /// # Errors
    ///
    /// As [`Self::send_chat`].
    pub fn send_item(&mut self, command: crate::inventory::ItemOrder) -> Result<(), FlowError> {
        self.game_send("an item order", |game| game.send_item(command))
    }

    /// The game link is up and the world is drawn.
    fn on_game_link(&self, what: &'static str) -> Result<(), FlowError> {
        if !self.game_up || !matches!(self.stage, FlowStage::InWorld(_)) {
            return Err(FlowError::OutOfOrder { what });
        }
        Ok(())
    }

    /// One send on the game link, in the world.
    fn game_send(
        &mut self,
        what: &'static str,
        send: impl FnOnce(&mut G) -> Result<(), GameIoError>,
    ) -> Result<(), FlowError> {
        self.on_game_link(what)?;
        let result = send(&mut self.game);
        self.sent_result(result, what)
    }

    /// One request of the session's on the account link, its directives run.
    fn session_request(
        &mut self,
        what: &'static str,
        request: impl FnOnce(&mut Session) -> Result<Vec<Directive>, SessionError>,
    ) -> Result<(), FlowError> {
        let directives = self
            .session
            .as_mut()
            .and_then(|s| request(s).ok())
            .ok_or(FlowError::OutOfOrder { what })?;
        self.run_or_fail(directives);
        Ok(())
    }

    /// [`Self::session_request`] from the world.
    fn account_send(
        &mut self,
        what: &'static str,
        request: impl FnOnce(&mut Session) -> Result<Vec<Directive>, SessionError>,
    ) -> Result<(), FlowError> {
        if !matches!(self.stage, FlowStage::InWorld(_)) {
            return Err(FlowError::OutOfOrder { what });
        }
        self.session_request(what, request)
    }

    /// A game-link send's outcome: a refusal is an error and changes
    /// nothing; a failed send is a lost game link ([`Self::link_lost`]).
    pub(super) fn sent_result(
        &mut self,
        sent: Result<(), GameIoError>,
        what: &'static str,
    ) -> Result<(), FlowError> {
        match sent {
            Ok(()) => Ok(()),
            Err(GameIoError::Refused) => Err(FlowError::OutOfOrder { what }),
            Err(error) => {
                self.link_lost(FlowFailure::GameIo(error));
                Ok(())
            }
        }
    }

    /// On `StoC 262` (an ignored line) the ring's line at `ring_index` goes out
    /// again on the account link as `CtoA 17`. Retail first asks for a server
    /// error; Eden has no such state and sends.
    pub(super) fn resend(&mut self, ring_index: u32) {
        let Some(SentChat(units)) = usize::try_from(ring_index)
            .ok()
            .and_then(|i| self.sent_ring.get(i))
            .and_then(Option::clone)
        else {
            return;
        };
        let Ok(text) = String::from_utf16(&units) else {
            return;
        };
        let Some(directives) = self.session.as_mut().and_then(|s| s.send_text(&text).ok()) else {
            return;
        };
        self.run_or_fail(directives);
    }
}
