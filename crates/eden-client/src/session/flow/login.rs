//! The login screen's calls up to character select: the portal's steps, the
//! account-create screen's key check, the EULA and e-mail dialogs.

use super::{
    AuthTransport, Blocked, Clock, Flow, FlowError, FlowFailure, FlowStage, FlowUpdate,
    GameTransport, LoginName, OtpCode, Password, PortalError, PortalSignIn, Progress, Session,
    SessionEvent, SessionState, SiteLinkJob,
};

impl<P, A, G, C> Flow<P, A, G, C>
where
    P: PortalSignIn,
    A: AuthTransport,
    G: GameTransport,
    C: Clock,
{
    /// Log In. The credentials are dropped when this returns.
    ///
    /// # Errors
    ///
    /// [`FlowError::OutOfOrder`] off the login screen.
    pub fn sign_in(&mut self, login: LoginName, password: Password) -> Result<(), FlowError> {
        if !matches!(self.stage, FlowStage::Login { .. }) {
            return Err(FlowError::OutOfOrder { what: "a sign-in" });
        }
        let progress = self.portal.sign_in(&login, &password);
        drop(password);
        drop(login);
        self.on_portal(progress);
        Ok(())
    }

    /// The one-time code. The code is dropped when this returns.
    /// `allowlist_ip`: the second-factor dialog's "Remember this network".
    /// A refusal, a rejected code included, ends the
    /// attempt at the login screen (the module doc).
    ///
    /// # Errors
    ///
    /// [`FlowError::OutOfOrder`] unless the portal asked for one.
    pub fn submit_second_factor(
        &mut self,
        otp: OtpCode,
        allowlist_ip: bool,
    ) -> Result<(), FlowError> {
        if !matches!(self.stage, FlowStage::SecondFactor { .. }) {
            return Err(FlowError::OutOfOrder {
                what: "a one-time code",
            });
        }
        let progress = self.portal.submit_second_factor(&otp, allowlist_ip);
        drop(otp);
        self.on_portal(progress);
        Ok(())
    }

    /// The game account chooser's pick.
    ///
    /// # Errors
    ///
    /// [`FlowError::OutOfOrder`] unless the portal offered a choice.
    pub fn choose_account(&mut self, index: usize) -> Result<(), FlowError> {
        if !matches!(self.stage, FlowStage::ChooseAccount { .. }) {
            return Err(FlowError::OutOfOrder {
                what: "an account choice",
            });
        }
        let progress = self.portal.choose_account(index);
        self.on_portal(progress);
        Ok(())
    }

    /// The account-create screen's key check: an auth link without a login,
    /// `CtoA 28` on its first `AtoC 1`; [`FlowUpdate::AccessKey`] reports the
    /// answer. A check already open is ended first. The key is account data:
    /// never logged.
    ///
    /// # Errors
    ///
    /// [`FlowError::OutOfOrder`] off the login screen.
    pub fn check_access_key(&mut self, key: &str) -> Result<(), FlowError> {
        if !matches!(self.stage, FlowStage::Login { .. }) {
            return Err(FlowError::OutOfOrder {
                what: "an access key check",
            });
        }
        self.end_access_key_check();
        let Ok(mut config) = (self.link_config)() else {
            self.fail(FlowFailure::LinkConfig);
            return Ok(());
        };
        config.language = self.language;
        let mut session = Session::new(config)
            .with_first_transaction(self.next_trans)
            .with_journal(self.journal.clone());
        let started = session.begin_access_key_check(key);
        self.session = Some(session);
        self.run_answer(started);
        Ok(())
    }

    /// Edit Account's Manage Account (`delete` false) or Account Deletion
    /// (`delete` true): the portal's account-site link request on the
    /// signed-in session, Account Deletion's link with the client's redirect
    /// appended. The caller runs it on a thread of its own (it may take the
    /// portal's operation budget, and this thread keeps the account link
    /// alive) and reports it as [`FlowUpdate::AccountSiteLink`]. One request,
    /// no retry. Off character select, or with no session, the job sends
    /// nothing and fails with `PortalError::OperationOutOfOrder`, so the
    /// screen always gets an answer.
    pub fn site_link_job(&self, delete: bool) -> SiteLinkJob {
        let job = matches!(self.stage, FlowStage::CharSelect)
            .then(|| self.portal.site_link_job())
            .flatten();
        let Some(job) = job else {
            return Box::new(|| {
                Err(PortalError::OperationOutOfOrder {
                    what: "an account-site link off character select",
                })
            });
        };
        Box::new(move || {
            job().map(|link| {
                if delete {
                    link.with_delete_redirect()
                } else {
                    link
                }
            })
        })
    }

    /// The account-create screen closed: a key
    /// check's link signs out (`CtoA 14`, `CtoA 13`) and is dropped. Nothing
    /// without one.
    pub fn end_access_key_check(&mut self) {
        let Some(session) = self.session.as_mut() else {
            return;
        };
        if !matches!(
            session.state(),
            SessionState::AccessKeyCheckSent | SessionState::AccessKeyChecked
        ) {
            return;
        }
        let directives = session.sign_out().unwrap_or_default();
        let _ = self.run(directives);
        self.session = None;
    }

    /// Leaves the one-time-code prompt or the chooser for the login screen,
    /// with no failure. For the prompt this is the client's own behaviour.
    ///
    /// Also the "connecting" box's Cancel while the auth link connects, keys
    /// and logs in: the link is dropped, no goodbye (nothing is logged in yet),
    /// and the login screen comes back with no failure. **Divergence:** the
    /// portal sign-in runs synchronously on the worker, so a Cancel during it
    /// applies once it returns (to the stage it reached: the prompt, the
    /// chooser or the link).
    pub fn cancel(&mut self) {
        match self.stage {
            FlowStage::SecondFactor { .. } | FlowStage::ChooseAccount { .. } => {
                self.set_stage(FlowStage::Login { failure: None });
            }
            FlowStage::Connecting => {
                self.teardown();
                self.set_stage(FlowStage::Login { failure: None });
            }
            _ => {}
        }
    }

    /// The EULA dialog's Accept (`CtoA 38`), then character select. Nothing off
    /// [`FlowStage::Eula`].
    pub fn accept_eula(&mut self) {
        let FlowStage::Eula(eula) = self.stage else {
            return;
        };
        let sent = self
            .session
            .as_mut()
            .map(|session| session.accept_eula(eula.version));
        match sent {
            Some(Ok(directives)) => {
                if self.run_or_fail(directives) {
                    self.set_stage(FlowStage::CharSelect);
                }
            }
            Some(Err(error)) => self.fail(Self::session_failure(&error)),
            None => {}
        }
    }

    /// Past the e-mail validation dialog: the EULA check, then character
    /// select.
    pub fn email_continue(&mut self) {
        if self.stage == FlowStage::EmailValidation {
            self.enter_past_email();
        }
    }

    /// The dialog's resend (`CtoA 23`); the answer continues or
    /// reports [`FlowUpdate::EmailResendRefused`].
    pub fn email_resend(&mut self) {
        if self.stage != FlowStage::EmailValidation {
            return;
        }
        if let Some(answer) = self.session.as_mut().map(Session::resend_email) {
            self.run_answer(answer);
        }
    }

    /// The dialog's Cancel: signed out, the login screen.
    pub fn email_logout(&mut self) {
        if self.stage == FlowStage::EmailValidation {
            self.sign_out();
        }
    }

    /// The EULA dialog's Decline: signed out, the login screen.
    pub fn decline_eula(&mut self) {
        if matches!(self.stage, FlowStage::Eula(_)) {
            self.sign_out();
        }
    }

    /// Leg A's answer.
    pub(super) fn on_portal(&mut self, progress: Result<Progress, PortalError>) {
        match progress {
            Ok(Progress::Blocked(Blocked::SupplySecondFactor { method })) => {
                self.set_stage(FlowStage::SecondFactor { method });
            }
            Ok(Progress::Blocked(Blocked::ChooseGameAccount { count })) => {
                self.updates
                    .push_back(FlowUpdate::GameAccounts(self.portal.account_choices()));
                self.set_stage(FlowStage::ChooseAccount { count });
            }
            Ok(Progress::Complete(signed_in)) => {
                let Ok(mut config) = (self.link_config)() else {
                    return self.fail(FlowFailure::LinkConfig);
                };
                config.language = self.language;
                let mut session = Session::new(config)
                    .with_first_transaction(self.next_trans)
                    .with_journal(self.journal.clone())
                    .with_zone_kinds(self.zone_kinds.clone());
                let started = session.handle(SessionEvent::PortalSignedIn(signed_in));
                self.session = Some(session);
                self.set_stage(FlowStage::Connecting);
                self.run_answer(started);
            }
            Err(error) => self.fail(FlowFailure::Portal(error)),
        }
    }

    /// Log Out: `CtoA 14`, `CtoA 13`, close both links; the login screen.
    /// From the world, `CtoS 8` first, as the client leaves the game before the
    /// account goodbye. **Divergence:** retail's 4 s timer keeps that socket
    /// until the server closes it; Eden closes it with the account link.
    pub fn sign_out(&mut self) {
        // Before the goodbye (also on the program's exit).
        self.flush_prefs_now();
        self.write_summary();
        if self.game_up {
            if self.stage != FlowStage::LeavingWorld {
                // Best effort, as the goodbye below.
                let _ = self.game.leave();
            }
            // A deliberate leave, as [`Self::left_world`]'s.
            self.reconnect = None;
            self.delete_persisted();
        }
        if let Some(session) = self.session.as_mut()
            && let Ok(directives) = session.sign_out()
        {
            // The goodbye is best effort: a send that fails here changes
            // nothing about where the flow goes.
            let _ = self.run(directives);
        }
        self.teardown();
        self.set_stage(FlowStage::Login { failure: None });
    }
}
