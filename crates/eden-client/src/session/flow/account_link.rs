//! The account link: its pump and heartbeat, the session's events and
//! directives, the stage that follows, and its loss.

use super::{
    ACCOUNT_ANSWER_WAIT, AccountId, AccountPrefs, AuthTransport, Clock, DeleteOutcome, Directive,
    Duration, Flow, FlowFailure, FlowStage, FlowUpdate, GameTransport, HEARTBEAT_INTERVAL, Instant,
    LinkEnding, PlayRefusal, PortalSignIn, Received, Session, SessionError, SessionEvent,
    SessionState, VecDeque, link_log,
};

impl<P, A, G, C> Flow<P, A, G, C>
where
    P: PortalSignIn,
    A: AuthTransport,
    G: GameTransport,
    C: Clock,
{
    /// The account link's part of [`Self::pump`].
    pub(super) fn pump_account(&mut self, wait: Duration) {
        let now = self.clock.now();
        if self.heartbeat_due.is_some_and(|due| now >= due) {
            self.heartbeat_due = now.checked_add(HEARTBEAT_INTERVAL);
            let timestamp = self.timestamp(now);
            self.feed(SessionEvent::PingDue { timestamp });
        }
        match self.auth.receive(wait) {
            Ok(Received::Bytes(bytes)) => {
                self.answer_due = None;
                self.link_times.last_in = Some(self.clock.now());
                // `AtoC 1`'s immediate ping carries the OS time of this read.
                let os_time = self.timestamp(self.clock.now());
                if let Some(session) = self.session.as_mut() {
                    session.set_os_time(os_time);
                }
                self.feed(SessionEvent::Received(&bytes));
            }
            // A link that died without a word: no close, no reset.
            Ok(Received::Nothing) => {
                if self.answer_due.is_some_and(|due| now >= due) {
                    self.account_lost(FlowFailure::AuthDisconnected, LinkEnding::Silent);
                }
            }
            Ok(Received::Closed(error)) => {
                self.account_lost(FlowFailure::AuthDisconnected, LinkEnding::Closed(error));
            }
            Err(error) => self.account_lost(FlowFailure::AuthIo(error), LinkEnding::Io(error)),
        }
    }

    /// A request the account server always answers is out.
    pub(super) fn expect_answer(&mut self) {
        self.answer_due = self.clock.now().checked_add(ACCOUNT_ANSWER_WAIT);
    }

    /// The account link is gone. A game goes on without it, silently, as the
    /// client's does: only what needs that link fails, and leaving the world
    /// leads to the login screen with the reason ([`Self::left_world`],
    /// [`Self::link_lost`]). Anywhere else the login screen comes now, so no
    /// character select stands whose Play cannot work.
    pub(super) fn account_lost(&mut self, failure: FlowFailure, ending: LinkEnding) {
        let session = self.session.as_ref();
        let loss = link_log::LinkLoss {
            ending,
            now: self.clock.now(),
            times: self.link_times,
            opcodes: session.map_or((None, None), Session::last_opcodes),
            heartbeat_due: self.heartbeat_due,
        };
        if !self.in_game() {
            tracing::warn!("session flow: the account link was lost: {loss}");
            return self.fail(failure);
        }
        tracing::warn!("session flow: the account link was lost; the game goes on: {loss}");
        self.auth.disconnect();
        self.account_down = true;
        self.heartbeat_due = None;
        self.answer_due = None;
    }

    /// A played character's game link is up: its load, the world, its leave.
    pub(super) const fn in_game(&self) -> bool {
        self.game_up
            && !self.creator_link
            && matches!(
                self.stage,
                FlowStage::Joining | FlowStage::InWorld(_) | FlowStage::LeavingWorld
            )
    }

    /// The ping's OS millisecond time `| 1`: milliseconds since the flow
    /// began, on the injected clock — **a divergence**: retail sends the OS
    /// uptime tick, and a count from process start is implausibly small.
    pub(super) fn timestamp(&self, now: Instant) -> u32 {
        let ms = now.saturating_duration_since(self.started).as_millis();
        u32::try_from(ms & u128::from(u32::MAX)).unwrap_or(0) | 1
    }

    /// One event into the session, its directives run, the stage followed.
    pub(super) fn feed(&mut self, event: SessionEvent<'_>) {
        let Some(session) = self.session.as_mut() else {
            return;
        };
        match session.handle(event) {
            Ok(directives) => {
                let friends = session.take_friend_events();
                if !friends.is_empty() {
                    self.updates.push_back(FlowUpdate::Friends(friends));
                }
                if let Some((error, ask)) = session.take_redirect_refusal() {
                    self.updates
                        .push_back(FlowUpdate::RedirectRefused { error, ask });
                }
                let counts = session.take_district_counts();
                if !counts.is_empty() {
                    self.updates.push_back(FlowUpdate::DistrictCounts(counts));
                }
                let whispers = session.take_whispers();
                if !whispers.is_empty() {
                    self.updates.push_back(FlowUpdate::Whispers(whispers));
                }
                let texts = session.take_system_texts();
                if !texts.is_empty() {
                    self.updates.push_back(FlowUpdate::SystemTexts(texts));
                }
                if let Some(outcome) = session.take_access_key_outcome() {
                    self.updates.push_back(FlowUpdate::AccessKey(outcome));
                }
                if let Some(outcome) = session.take_add_key_outcome() {
                    self.updates.push_back(FlowUpdate::KeyAdded(outcome));
                }
                // The rename's end (the roster
                // after the session's borrow ends, below).
                let renamed = session.take_rename_outcome();
                // The resend's answer.
                let resent = session.take_resend_reply();
                // `AtoC 38`'s bit 0 is character select's `Purchase` button.
                if let Some(bits) = session.take_promotion_bits() {
                    self.updates
                        .push_back(FlowUpdate::StorePromotion(bits & 1 != 0));
                }
                // The server's MOTD file, for the driver to
                // keep as the client keeps fileId 10.
                if let Some(file) = session.take_motd() {
                    self.updates.push_back(FlowUpdate::Motd(file));
                }
                if let Err(failure) = self.run(directives) {
                    return self.fail(failure);
                }
                match resent {
                    Some(0) => self.email_continue(),
                    Some(error) => self
                        .updates
                        .push_back(FlowUpdate::EmailResendRefused { error }),
                    None => {}
                }
                if let Some(outcome) = renamed {
                    self.updates.push_back(FlowUpdate::Renamed(outcome));
                    if matches!(outcome, super::super::RenameOutcome::Renamed { .. }) {
                        self.push_roster();
                    }
                }
                self.follow_session();
            }
            // A Play's select or instance request refused (`AtoC 3`): the
            // account link stays, character select comes back.
            Err(SessionError::SelectRefused { error }) if self.stage == FlowStage::Joining => {
                self.play_refused(error, PlayRefusal::Select);
            }
            Err(SessionError::InstanceRefused { error, ask })
                if self.stage == FlowStage::Joining =>
            {
                self.play_refused(error, PlayRefusal::Instance(ask));
            }
            // The creation's: no creator link was opened.
            Err(SessionError::InstanceRefused { error, ask })
                if self.stage == FlowStage::CreateJoining =>
            {
                self.end_creation(false);
                self.updates.push_back(FlowUpdate::PlayRefused {
                    error,
                    refused: PlayRefusal::Instance(ask),
                });
            }
            Err(error) => self.fail(Self::session_failure(&error)),
        }
    }

    /// Carries out the session's directives, in order.
    pub(super) fn run(&mut self, directives: Vec<Directive>) -> Result<(), FlowFailure> {
        let mut queue: VecDeque<Directive> = directives.into();
        while let Some(directive) = queue.pop_front() {
            match directive {
                Directive::Connect => {
                    self.auth.connect().map_err(FlowFailure::AuthIo)?;
                    self.link_times = link_log::LinkTimes {
                        opened: Some(self.clock.now()),
                        ..link_log::LinkTimes::default()
                    };
                    let session = self.session.as_mut().ok_or(FlowFailure::AuthProtocol)?;
                    let more = session
                        .handle(SessionEvent::Connected)
                        .map_err(|error| Self::session_failure(&error))?;
                    queue.extend(more);
                }
                Directive::Send(_) if self.account_down => {
                    tracing::debug!("session flow: no account link; a request is dropped");
                }
                Directive::Send(bytes) => {
                    if let Err(error) = self.auth.send(&bytes) {
                        let failure = FlowFailure::AuthIo(error);
                        if !self.in_game() {
                            return Err(failure);
                        }
                        self.account_lost(failure, LinkEnding::Io(error));
                    } else {
                        self.link_times.last_out = Some(self.clock.now());
                    }
                }
                Directive::DisableNagling => self.auth.disable_nagling(),
                Directive::ArmHeartbeat => {
                    self.heartbeat_due = self.clock.now().checked_add(HEARTBEAT_INTERVAL);
                }
                Directive::Disconnect => self.auth.disconnect(),
                Directive::ConnectGame(redirect) => self.connect_game(redirect)?,
            }
        }
        Ok(())
    }

    /// The stage the session's state implies, and the roster and delete
    /// updates that go with it.
    pub(super) fn follow_session(&mut self) {
        let Some(session) = self.session.as_mut() else {
            return;
        };
        let deleted = session.take_delete_outcome();
        let state = session.state();
        self.show_written_summary(self.stage);
        match (self.stage, state) {
            (FlowStage::Connecting, SessionState::Pregame) => {
                // The login prefs: the account's dirty bit is cleared at login.
                self.prefs_save.clear();
                if let Some(guid) = self.session.as_ref().and_then(Session::account_guid) {
                    let id = AccountId(*guid.as_bytes());
                    self.updates.push_back(FlowUpdate::Account(id));
                }
                if let Some(blob) = self.session.as_ref().and_then(Session::account_prefs) {
                    let prefs = AccountPrefs(blob.to_vec());
                    self.updates.push_back(FlowUpdate::AccountPrefs(prefs));
                }
                self.push_roster();
                // The reconnect prompt's test at login completion.
                self.offer_persisted();
                // The EULA-or-continue step before character
                // select.
                // The client opens the validation dialog first for status 2 /
                // 3.
                let session = self.session.as_ref();
                if session.is_some_and(Session::email_validation_due) {
                    self.set_stage(FlowStage::EmailValidation);
                } else {
                    self.enter_past_email();
                }
            }
            (FlowStage::Deleting, SessionState::Pregame) => {
                // The outcome first, then the shrunk roster: a screen keeps
                // its slot order from the old list (`slot_order_after_delete`).
                if let Some(outcome) = deleted {
                    self.updates.push_back(FlowUpdate::Deleted(outcome));
                    if matches!(outcome, DeleteOutcome::Deleted { .. }) {
                        self.push_roster();
                    }
                }
                self.set_stage(FlowStage::CharSelect);
            }
            // The created character's select completed: the new roster, then
            // its Play.
            (FlowStage::Joining, SessionState::Pregame) => {
                let Some(index) = self.play_created.take() else {
                    return;
                };
                self.push_roster();
                let played = self
                    .session
                    .as_mut()
                    .map(|session| session.play_created(index));
                if let Some(answer) = played {
                    self.run_answer(answer);
                }
            }
            (_, SessionState::Stopped) => self.fail(FlowFailure::AuthDisconnected),
            _ => {}
        }
    }
}
