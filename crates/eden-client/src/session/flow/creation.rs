//! Character creation: the creation instance and its link, the preview, the
//! create, and the offline demo's.

use super::{
    Appearance, AuthTransport, CREATION_DYE_SLOTS, CharacterCard, Clock, CreateRequest,
    CreatedOnServer, CreationPreview, CreationRun, Flow, FlowError, FlowFailure, FlowStage,
    FlowUpdate, GameIoError, GameTransport, PortalSignIn, PregameCharacters,
    RedirectClientResponse,
};

/// The code of Eden's own create refusal: a create the flow cannot send — no
/// creation instance is ready ([`Flow::create`] off [`FlowStage::Creating`], or
/// [`Flow::create_offline`] on a real link), or a request the client could not
/// have built (an appearance word its readers refuse, flags past the three
/// boxes, a name the wire cannot carry). The default error format shows it as
/// its generic text (`0x4f8`; `crate::net_error`).
pub const CREATE_NOT_BUILT: u32 = 0;

/// `CtoS 96`'s chapter byte on a role-play creation's entry send: `3`, the
/// creation context's default chapter, in every role-play create.
/// Eden's create screen starts its context
/// at chapter 0 and announces `max(1)`, so the entry send takes the
/// client's value instead.
pub const CREATION_ENTRY_CHAPTER: u8 = 3;

/// Every `createFlags` bit the create attempt can build (`0x1`/`0x2`/`0x4`).
const CREATE_FLAGS_ALL: u32 = 0x7;

impl<P, A, G, C> Flow<P, A, G, C>
where
    P: PortalSignIn,
    A: AuthTransport,
    G: GameTransport,
    C: Clock,
{
    /// The offline demo's create: `name` (the typed units) wearing `card`'s
    /// look joins the roster when the auth transport creates without a wire
    /// message ([`AuthTransport::create_offline`]: the mock server only), and
    /// the new roster follows. A real link has no offline create (its create
    /// is [`Self::create`]): it refuses and nothing changes.
    ///
    /// # Errors
    ///
    /// [`FlowError::OutOfOrder`] off character select, for a name that is not
    /// UTF-16, or when the transport refuses.
    pub fn create_offline(&mut self, name: &[u16], card: &CharacterCard) -> Result<(), FlowError> {
        const WHAT: &str = "an offline create";
        let (true, Some(session), Ok(name)) = (
            self.stage == FlowStage::CharSelect,
            self.session.as_mut(),
            String::from_utf16(name),
        ) else {
            return Err(FlowError::OutOfOrder { what: WHAT });
        };
        let Some(summary) = self.auth.create_offline(&name, card) else {
            // A real link: no offline create (`CREATE_NOT_BUILT`'s docs);
            // the screen is told rather than left waiting.
            self.refuse_create();
            return Err(FlowError::OutOfOrder { what: WHAT });
        };
        if session.adopt_offline_character(name, &summary).is_err() {
            return Err(FlowError::OutOfOrder { what: WHAT });
        }
        self.push_roster();
        Ok(())
    }

    /// The type picker's choice: `CtoA 41 {trans, 11, 0, 0, territory, 0}` and
    /// [`FlowStage::CreateJoining`]; `AtoC 9` opens the creator link
    /// ([`GameTransport::connect_creation`]) and its `394` gives
    /// [`FlowStage::Creating`]. The territory is the login `AtoC 17`'s. On the
    /// mock server ([`AuthTransport::creates_offline`]) nothing is sent and the
    /// stage stays: its create is [`Self::create_offline`].
    ///
    /// # Errors
    ///
    /// [`FlowError::OutOfOrder`] off character select.
    pub fn begin_create(&mut self, pvp: bool) -> Result<(), FlowError> {
        const WHAT: &str = "a creation instance";
        if self.stage != FlowStage::CharSelect {
            return Err(FlowError::OutOfOrder { what: WHAT });
        }
        if self.auth.creates_offline() {
            return Ok(());
        }
        let Some(session) = self.session.as_mut() else {
            return Err(FlowError::OutOfOrder { what: WHAT });
        };
        let territory = session.pregame().map_or(0, PregameCharacters::territory);
        let directives = session
            .request_creation_instance(territory)
            .map_err(|_| FlowError::OutOfOrder { what: WHAT })?;
        tracing::info!(
            pvp,
            "session flow: creation instance requested (CtoA 41 {{11}})"
        );
        self.creating = Some(CreationRun {
            pvp,
            submitted: false,
            previewed: None,
        });
        self.set_stage(FlowStage::CreateJoining);
        self.run_or_fail(directives);
        Ok(())
    }

    /// The create screen's look changed (`PregameEvent::PreviewAppearance`):
    /// the preview `CtoS 96` + seven `CtoS 132` when its `(chapter,
    /// profession)` changed (sent on entry, on each campaign pick and on each
    /// profession pick). The chapter byte is `0` for `PvP`,
    /// [`CREATION_ENTRY_CHAPTER`] on a role-play entry send, then the screen's
    /// chapter; every slot takes `dye`, the creation context's one starter dye
    /// until the Body page (which follows every profession pick).
    /// **Divergence:** re-picking the campaign the screen already announces
    /// sends nothing (retail re-sends). On the mock server, and with nothing
    /// changed, nothing is sent.
    ///
    /// # Errors
    ///
    /// [`FlowError::OutOfOrder`] off [`FlowStage::Creating`], while a create
    /// is outstanding, for a word the client refuses, or when the link refused;
    /// nothing is sent.
    pub fn send_creation_preview(
        &mut self,
        appearance: u32,
        chapter: u8,
        dye: u8,
    ) -> Result<(), FlowError> {
        const WHAT: &str = "a creation preview";
        if self.auth.creates_offline() {
            return Ok(());
        }
        let creating = self.creating.filter(|run| !run.submitted);
        let (FlowStage::Creating, Some(mut run), Ok(look)) =
            (self.stage, creating, Appearance::from_word(appearance))
        else {
            return Err(FlowError::OutOfOrder { what: WHAT });
        };
        let profession = look.profession.index();
        if run.previewed == Some((chapter, profession)) {
            return Ok(());
        }
        let wire_chapter = match (run.pvp, run.previewed) {
            (true, _) => 0,
            (false, None) => CREATION_ENTRY_CHAPTER,
            (false, Some(_)) => chapter,
        };
        let sent = self.game.send_creation_preview(CreationPreview {
            chapter: wire_chapter,
            profession,
            colors: [dye; CREATION_DYE_SLOTS],
        });
        if sent.is_ok() {
            run.previewed = Some((chapter, profession));
            self.creating = Some(run);
        }
        self.creation_sent(sent, WHAT)
    }

    /// Create: `CtoS 139` on the creator link with the typed name, the screen's
    /// appearance word and the beta boxes' `createFlags`. The server answers
    /// `392` (the character is selected and played: the stage goes to
    /// [`FlowStage::Joining`]) or `395` ([`FlowUpdate::CreateRefused`] with its
    /// code, the stage stays).
    ///
    /// The client does not re-validate the name here (the Name page gates the
    /// button); what is checked here is what the client could not have built:
    /// an appearance word the client refuses (race `3`, profession `11..`;
    /// `Appearance::from_word`), flags past the three boxes, flags on a `PvP`
    /// create (the client clears them), and — in the link — a name the wire's
    /// `wchar_t[20]` cannot carry. Each is [`FlowUpdate::CreateRefused`] with
    /// [`CREATE_NOT_BUILT`] and sends nothing. On the mock server this is
    /// [`Self::create_offline`].
    ///
    /// # Errors
    ///
    /// [`FlowError::OutOfOrder`] off [`FlowStage::Creating`], with a create
    /// outstanding, or refused as above.
    pub fn create(
        &mut self,
        name: &[u16],
        card: &CharacterCard,
        flags: u8,
    ) -> Result<(), FlowError> {
        const WHAT: &str = "a create";
        if self.auth.creates_offline() {
            return self.create_offline(name, card);
        }
        let creating = self.creating.filter(|run| !run.submitted);
        let (FlowStage::Creating, Some(run)) = (self.stage, creating) else {
            self.refuse_create();
            return Err(FlowError::OutOfOrder { what: WHAT });
        };
        let flags = u32::from(flags);
        let buildable = Appearance::from_word(card.appearance_word).is_ok()
            && flags & !CREATE_FLAGS_ALL == 0
            && !(run.pvp && flags != 0);
        if !buildable {
            self.refuse_create();
            return Err(FlowError::OutOfOrder { what: WHAT });
        }
        let sent = self.game.send_create(&CreateRequest {
            name: name.to_vec(),
            appearance: card.appearance_word,
            flags,
        });
        if sent.is_ok() {
            tracing::info!(flags, "session flow: CtoS 139 CreateCharacter sent");
            self.creating = Some(CreationRun {
                submitted: true,
                ..run
            });
        } else if sent == Err(GameIoError::Refused) {
            self.refuse_create();
        }
        self.creation_sent(sent, WHAT)
    }

    /// Leaves the create screen without a character: `CtoS 8` on the creator
    /// link, the link closed, [`FlowStage::CharSelect`] on the same account
    /// link. **Divergence:** retail's leave waits up to 4 s for the server's
    /// close; Eden closes at once. Nothing outside the two creation stages.
    pub fn cancel_create(&mut self) {
        if matches!(self.stage, FlowStage::CreateJoining | FlowStage::Creating) {
            self.end_creation(true);
        }
    }

    /// Eden's own refusal of a create ([`CREATE_NOT_BUILT`]).
    fn refuse_create(&mut self) {
        self.updates.push_back(FlowUpdate::CreateRefused {
            code: CREATE_NOT_BUILT,
        });
    }

    /// A creator-link send's outcome: a refusal is an error and changes
    /// nothing; a failed send ends the creation ([`Self::end_creation`]).
    pub(super) fn creation_sent(
        &mut self,
        sent: Result<(), GameIoError>,
        what: &'static str,
    ) -> Result<(), FlowError> {
        match sent {
            Ok(()) => Ok(()),
            Err(GameIoError::Refused) => Err(FlowError::OutOfOrder { what }),
            Err(error) => {
                tracing::info!(%error, "session flow: the creation instance failed");
                self.end_creation(false);
                Ok(())
            }
        }
    }

    /// The creation instance is over without a character: the creator link
    /// left (`CtoS 8`, when `leave`) and closed, the account link back at
    /// character select ([`Session::leave_creation`]).
    pub(super) fn end_creation(&mut self, leave: bool) {
        self.creating = None;
        self.creator_link = false;
        if self.game_up {
            if leave {
                // Best effort: the link closes either way.
                let _ = self.game.leave();
            }
            self.drop_game_link();
        }
        if let Some(session) = self.session.as_mut() {
            // Only the two creation states admit it; any other is left as is.
            let _ = session.leave_creation();
        }
        self.set_stage(FlowStage::CharSelect);
    }

    /// `392` on the creator link: `CtoA 10` with the server's name, the card
    /// joins the roster, and [`FlowStage::Joining`]; the select's `AtoC 3`
    /// plays it ([`Self::follow_session`]).
    pub(super) fn on_created(&mut self, created: &CreatedOnServer) {
        let Some(session) = self.session.as_mut() else {
            return;
        };
        let index = session.pregame().map_or(0, |view| view.characters().len());
        match session.select_created_character(&created.name, &created.summary) {
            Ok(directives) => {
                tracing::info!(
                    map_id = created.map_id,
                    "session flow: the character was created (StoC 392); CtoA 10"
                );
                self.creating = None;
                self.play_created = Some(index);
                self.set_stage(FlowStage::Joining);
                self.run_or_fail(directives);
            }
            // A name or summary the account link cannot carry: the game
            // server's data is unusable.
            Err(_) => self.fail(FlowFailure::GameIo(GameIoError::Stream)),
        }
    }

    /// `AtoC 9` on the creation request: the creator link, its header's
    /// `Guid`s from [`Session::creation_handoff`] and its last word the
    /// picker's `PvP` choice. A link that cannot be opened ends the creation
    /// at character select; the account link stays up.
    pub(super) fn connect_creation(&mut self, redirect: RedirectClientResponse) {
        let handoff = self
            .session
            .as_ref()
            .and_then(|session| session.creation_handoff(redirect));
        let pvp = self.creating.is_some_and(|run| run.pvp);
        let Some(handoff) = handoff else {
            return self.end_creation(false);
        };
        self.prefs_save.game_joined();
        match self.game.connect_creation(&handoff, pvp) {
            Ok(()) => {
                self.game_up = true;
                self.creator_link = true;
            }
            Err(error) => {
                tracing::info!(%error, "session flow: the creation instance could not be joined");
                self.end_creation(false);
            }
        }
    }

    /// `395`: the screen re-enables with the client's text for `code`.
    pub(super) fn on_creation_rejected(&mut self, code: u32) {
        if let Some(run) = self.creating.as_mut().filter(|run| run.submitted) {
            tracing::info!(code, "session flow: the create was refused (StoC 395)");
            run.submitted = false;
            self.updates.push_back(FlowUpdate::CreateRefused { code });
        }
    }
}
