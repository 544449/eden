//! The game link's life: the join, the map changes, what it streams, the
//! leave and the loss.

use super::{
    AuthTransport, Clock, Duration, Flow, FlowError, FlowFailure, FlowStage, FlowUpdate,
    GAME_LEAVE_WAIT, GameHandoff, GameJoin, GameRedirect, GameTransport, GameUpdate,
    MAX_GAME_UPDATES_PER_PUMP, PortalSignIn, RECONNECT_REWRITE, RedirectClientResponse, Session,
    SessionState, redirect_territory,
};

impl<P, A, G, C> Flow<P, A, G, C>
where
    P: PortalSignIn,
    A: AuthTransport,
    G: GameTransport,
    C: Clock,
{
    /// `AtoC 9`: open the game link — a Play's, or the creation instance's
    /// ([`Self::connect_creation`]).
    pub(super) fn connect_game(
        &mut self,
        redirect: RedirectClientResponse,
    ) -> Result<(), FlowFailure> {
        let Some(session) = self.session.as_ref() else {
            return Err(FlowFailure::AuthProtocol);
        };
        if session.state() == SessionState::CreationInstance {
            self.connect_creation(redirect);
            return Ok(());
        }
        if session.state() != SessionState::PlayInstance {
            return Ok(());
        }
        let handoff = session
            .game_handoff()
            .ok_or(FlowFailure::HandoffIncomplete)?;
        // A reconnect joins the kept instance, whose mission map is known.
        let mission_map = self
            .reconnect
            .filter(|r| r.redirect == handoff.redirect)
            .and_then(|r| r.mission_map);
        // The account join's territory is its request's (`play_district`);
        // a reconnect keeps the current one.
        let territory = Some(session.current_territory());
        self.announce_join(&handoff.redirect, mission_map, territory);
        // A created character's Play: the creator connection is still up,
        // and the game join leaves it first (`CtoS 8`). So does an in-game
        // redirect (`Session::redirect_mission`).
        if self.game_up {
            self.write_summary();
            let _ = self.game.leave();
        }
        // The in-game redirect leaves the world for the next load, as a
        // `421` does.
        if matches!(self.stage, FlowStage::InWorld(_)) {
            self.set_stage(FlowStage::Joining);
        }
        self.creator_link = false;
        self.prefs_save.game_joined();
        self.game.connect(&handoff).map_err(FlowFailure::GameIo)?;
        self.game_up = true;
        self.keep_reconnect(handoff.redirect, mission_map, handoff.character_guid);
        Ok(())
    }

    /// The join, for the loading screen (`kMapChange`); `mission_map` is a
    /// game redirect's mission map id (`None` for the account join).
    pub(super) fn announce_join(
        &mut self,
        redirect: &RedirectClientResponse,
        mission_map: Option<u32>,
        territory: Option<i32>,
    ) {
        self.updates.push_back(FlowUpdate::GameJoin(GameJoin {
            map_id: redirect.map_id,
            mission_map,
            server: redirect.address.socket_addr().map(|a| a.ip().octets()),
            territory,
            prebuilt: self.session.as_ref().is_some_and(Session::current_is_pvp),
        }));
    }

    /// `StoC 421` on the game link: the server hands the player to another
    /// instance — every in-game map change. `CtoS 8`
    /// goes out on the old link in the same tick, the join is announced for
    /// the loading screen, and the next instance is joined with the
    /// redirect's address and tokens and the session's two `Guid`s. The
    /// account link is not asked: no `CtoA 41`, no `AtoC 9`. The stage goes
    /// back to [`FlowStage::Joining`], then the next `StoC 405`'s
    /// [`FlowStage::InWorld`].
    ///
    /// Not modelled: the client can store the redirect for later instead.
    pub(super) fn redirect(&mut self, to: GameRedirect) {
        let Some(handoff) = self.session.as_ref().and_then(Session::game_handoff) else {
            return self.fail(FlowFailure::HandoffIncomplete);
        };
        let mission_map = to.mission_map;
        let territory = redirect_territory(to.territory);
        let to = to.handoff();
        // The current territory set: the next Play's `-3` reads it.
        if let (Some(t), Some(session)) = (territory, self.session.as_mut()) {
            session.set_current_territory(t);
        }
        self.write_summary();
        // The old link is over either way: a failed `CtoS 8` changes nothing.
        let _ = self.game.leave();
        self.announce_join(&to, Some(mission_map), territory);
        self.set_stage(FlowStage::Joining);
        let next = GameHandoff {
            redirect: to,
            ..handoff
        };
        self.prefs_save.game_joined();
        if let Err(error) = self.game.connect(&next) {
            return self.fail(FlowFailure::GameIo(error));
        }
        self.keep_reconnect(to, Some(mission_map), next.character_guid);
    }

    pub(super) fn pump_game(&mut self) {
        if !self.game_up {
            return;
        }
        if self.stage == FlowStage::LeavingWorld {
            return self.pump_leave();
        }
        // The reconnect refresh timer: the record stays fresh while the link
        // is up (the client every 60 s; here every pump).
        let now = self.clock.now();
        if let Some(record) = self.reconnect.as_mut() {
            record.refreshed = now;
        }
        if self
            .persist_written
            .is_some_and(|at| now.saturating_duration_since(at) >= RECONNECT_REWRITE)
        {
            self.write_persisted();
        }
        for _ in 0..MAX_GAME_UPDATES_PER_PUMP {
            match self.game.poll(Duration::ZERO) {
                Ok(Some(GameUpdate::MapLoad(entry))) => {
                    self.reconnecting = false;
                    self.join_unloaded = false;
                    self.set_stage(FlowStage::InWorld(entry));
                }
                Ok(Some(GameUpdate::World(message))) => {
                    self.updates.push_back(FlowUpdate::World(message));
                }
                Ok(Some(GameUpdate::Redirect(to))) => {
                    self.redirect(to);
                    // A failed redirect tore both links down.
                    if !self.game_up {
                        return;
                    }
                }
                Ok(Some(GameUpdate::ErrorRedirect { mission })) => self.error_redirect(mission),
                Ok(Some(GameUpdate::Undelivered { ring_index })) => self.resend(ring_index),
                Ok(Some(GameUpdate::CharPrefs { key, blob })) => self.on_char_prefs(key, blob),
                Ok(Some(GameUpdate::CreationReady)) => {
                    if self.stage == FlowStage::CreateJoining {
                        self.set_stage(FlowStage::Creating);
                    }
                }
                Ok(Some(GameUpdate::CreationRejected { code })) => self.on_creation_rejected(code),
                Ok(Some(GameUpdate::Created(created))) => {
                    if self.creating.is_some_and(|run| run.submitted) {
                        self.on_created(&created);
                    }
                }
                // The creator link ending ends the creation, not the session;
                // after `392` it has nothing left to do.
                Ok(Some(GameUpdate::Closed)) | Err(_) if self.creator_link => {
                    if self.creating.is_some() {
                        return self.end_creation(false);
                    }
                    self.drop_game_link();
                    self.creator_link = false;
                    return;
                }
                Ok(Some(GameUpdate::Closed)) => {
                    return self.link_lost(FlowFailure::GameDisconnected);
                }
                Ok(None) => return,
                Err(error) => return self.link_lost(FlowFailure::GameIo(error)),
            }
        }
    }

    /// `401 ErrorRedirect {mission}`, during the load or in the world: the client
    /// asks `CtoA 41 {trans, gameType, mission, 0, current territory, −1}` on the
    /// account link; the game type is looked up as a Play's
    /// (`Session::play_game_type`). The game link stays up; the answer's `AtoC 9`
    /// leaves it (`CtoS 8`) and joins the next instance ([`Self::connect_game`]), the
    /// same path as the observer's leave ([`Self::redirect_mission`]). A request the
    /// session refuses (no Play instance) is logged and the link left as it is.
    pub(super) fn error_redirect(&mut self, mission: u32) {
        use crate::maps::world_map::district::{District, LANGUAGE_ANY, TERRITORY_CURRENT};
        tracing::warn!(
            mission,
            "session flow: StoC 401 ErrorRedirect: the game redirects to the mission"
        );
        let to = District {
            mission,
            territory: TERRITORY_CURRENT,
            language: LANGUAGE_ANY.cast_unsigned(),
            district: 0,
        };
        match self.session.as_mut().map(|s| s.redirect_mission(to)) {
            Some(Ok(directives)) => {
                if self.run_or_fail(directives) && self.account_down {
                    // The instance has no other way on.
                    self.fail(FlowFailure::AuthDisconnected);
                }
            }
            Some(Err(error)) => {
                tracing::warn!(
                    ?error,
                    "session flow: the 401 redirect could not be requested"
                );
            }
            None => tracing::warn!("session flow: a 401 with no session"),
        }
    }

    /// Leaves the world for character select, as the client's logout dialog's
    /// "Character Select": `CtoS 8` on the game link and
    /// [`FlowStage::LeavingWorld`]; on the server's close, or after
    /// [`GAME_LEAVE_WAIT`] on the injected clock, the link is closed and `CtoA
    /// 14 {0}` goes out on the account link, which stays up
    /// (`Session::leave_game`), with [`FlowStage::CharSelect`]. The roster the
    /// screens hold stands; the next Play is an ordinary one.
    ///
    /// # Errors
    ///
    /// [`FlowError::OutOfOrder`] outside the world; nothing changes.
    pub fn leave_world(&mut self) -> Result<(), FlowError> {
        if !self.game_up || !matches!(self.stage, FlowStage::InWorld(_)) {
            return Err(FlowError::OutOfOrder {
                what: "a world leave",
            });
        }
        // While the character's link is still up.
        self.flush_prefs_now();
        if !self.game_up {
            // The flush failed the links; nothing to leave.
            return Ok(());
        }
        self.set_stage(FlowStage::LeavingWorld);
        if self.game.leave().is_err() {
            // Nothing will answer a leave that never went out.
            self.left_world();
            return Ok(());
        }
        self.leave_due = self.clock.now().checked_add(GAME_LEAVE_WAIT);
        Ok(())
    }

    /// [`FlowStage::LeavingWorld`]: the server's close (or a broken link)
    /// ends it, and so does [`GAME_LEAVE_WAIT`]. What else arrives meanwhile
    /// is for a world already left, and is dropped.
    pub(super) fn pump_leave(&mut self) {
        for _ in 0..MAX_GAME_UPDATES_PER_PUMP {
            match self.game.poll(Duration::ZERO) {
                // A redirect ends this connection too: the leave is done.
                Ok(Some(GameUpdate::Closed | GameUpdate::Redirect(_))) | Err(_) => {
                    return self.left_world();
                }
                Ok(Some(
                    GameUpdate::MapLoad(_)
                    | GameUpdate::World(_)
                    | GameUpdate::Undelivered { .. }
                    | GameUpdate::ErrorRedirect { .. }
                    | GameUpdate::CharPrefs { .. }
                    | GameUpdate::CreationReady
                    | GameUpdate::CreationRejected { .. }
                    | GameUpdate::Created(_),
                )) => {}
                Ok(None) => break,
            }
        }
        if self.leave_due.is_some_and(|due| self.clock.now() >= due) {
            self.left_world();
        }
    }

    /// The played character's summary, before its instance is left. Best
    /// effort: a write that cannot go out leaves the record as it was, and
    /// the leave goes on.
    pub(super) fn write_summary(&mut self) {
        let Some(costumes) = self.summary_write.as_ref() else {
            return;
        };
        if !self.game_up || self.creator_link {
            return;
        }
        let Some(own) = self.game.own_character() else {
            tracing::info!("character summary: not written; not everything of it was told");
            return;
        };
        let session = self.session.as_mut();
        let directives = session.map(|s| s.write_summary(&own, costumes));
        if let Err(failure) = self.run(directives.unwrap_or_default()) {
            tracing::warn!(%failure, "character summary: the write did not go out");
        }
    }

    /// The game server is left: its link closed, then `CtoA 14 {0}` and
    /// character select on the same account link.
    pub(super) fn left_world(&mut self) {
        self.leave_due = None;
        self.write_summary();
        self.drop_game_link();
        // A deliberate leave: nothing to reconnect to.
        self.reconnect = None;
        self.delete_persisted();
        if self.account_down {
            return self.fail(FlowFailure::AuthDisconnected);
        }
        let left = self.session.as_mut().map(Session::leave_game);
        let Some(Ok(directives)) = left else {
            return self.fail(FlowFailure::AuthProtocol);
        };
        self.set_stage(FlowStage::CharSelect);
        self.run_or_fail(directives);
    }

    /// The game link closed or broke (`failure`).
    /// In the world (not a reconnect already running) the account link stays
    /// and the flow is back at character select: with a kept record for an
    /// instance the game server is left (`CtoA 14 {0}`,
    /// Assumed: the client keeps its game frame and reconnects from the record;
    /// Eden's reconnect is Play's arm from character select) and the timed
    /// prompt is offered; an outpost keeps no record, and
    /// [`FlowUpdate::GameLinkLost`] says why the world is gone. With the
    /// account link lost too, or before the map, the login screen comes with
    /// the reason; an instance's record on disk then offers the reconnect at
    /// the next login. Eden's link carries no net error. Assumed: a close in
    /// the world counts as the reconnectable 5.
    pub(super) fn link_lost(&mut self, failure: FlowFailure) {
        if self.account_down {
            return self.fail(FlowFailure::AuthDisconnected);
        }
        let played = matches!(self.stage, FlowStage::InWorld(_)) && !self.reconnecting;
        if !played || self.session.is_none() {
            return self.fail(failure);
        }
        let offer = self.reconnect.is_some();
        self.leave_due = None;
        self.drop_game_link();
        let left = self.session.as_mut().map(Session::leave_game);
        let Some(Ok(directives)) = left else {
            return self.fail(FlowFailure::GameDisconnected);
        };
        tracing::info!(%failure, offer, "session flow: the game link was lost in the world");
        self.set_stage(FlowStage::CharSelect);
        if let Err(failure) = self.run(directives) {
            return self.fail(failure);
        }
        self.lost_link = offer;
        self.updates.push_back(if offer {
            FlowUpdate::ReconnectOfferTimed
        } else {
            FlowUpdate::GameLinkLost
        });
    }
}
