//! The pregame screens assembled on the frame tree.
//!
//! | Module | What it is |
//! |---|---|
//! | [`login`] | the login screen |
//! | [`char_select`] | the character-select screen (the select frame) |
//! | [`create_type`] | the character-type picker |
//! | [`char_create`] | the creation screen |
//! | this module | [`Screen`], [`PregameEvent`], [`PregameModel`], [`BACKDROP`] |
//!
//! **A screen never switches itself**: it turns the tree's notifies
//! into [`PregameEvent`]s and the shell decides. A switch destroys the old
//! screen's frames ([`super::Tree::set_screen`]), so no edit buffer outlives
//! it.

use std::any::Any;
use std::cell::RefCell;
use std::sync::Arc;
use std::sync::atomic::{AtomicU32, Ordering};

use eden_client::PregameCharacters;
use eden_client::eden_text::EdenText;
use eden_client::session::access_key::AddKeyOutcome;
use eden_client::ui_card_mesh::CardFrameMesh;
use eden_client::ui_forms::UiForms;
use eden_client::ui_missions::MissionNames;
use eden_client::ui_strings::StringKey;

use super::card_ring::CardRing;
use super::layout::frame_flags;
use super::strings::{LanguageChanged, TextLanded};
use super::text::LabelText;
use super::viewport::ViewportFrame;
use super::widgets::button::{Button, ButtonSkin};
use super::{
    Control, DrawList, FrameId, FrameSpec, FrameView, Notify, Rect, Resources, TextSource, Tree,
    ViewportId,
};
use char_create::name::ErrorDialog;

pub mod char_create;
pub mod char_delete;
pub mod char_select;
pub mod create_type;
pub mod loading;
pub mod login;
pub mod logout;
// The second-factor dialog.
pub mod second_factor;
// The account-create dialog and the game-account chooser.
pub mod account_create;
pub mod choose_account;
pub mod key_entry;
// Character select's Edit Account.
pub mod edit_account;
// The login screen's message of the day.
pub mod motd;
// The login's "connecting" box with Cancel.
pub mod net_cancel;
// The EULA dialog.
pub mod eula;
// The forced rename.
pub mod rename;
// The login's "Confirm Email Address".
pub mod validation_error;
// The reconnect prompt.
pub mod reconnect;

use char_create::CharCreateScreen;
use char_select::{CharSelectScreen, NameGuard};
use create_type::CreateTypeScreen;
use login::LoginScreen;

/// A pre-game dialog's button: the client's string `id` on a button of
/// `style`, child `code`, anchored at the client area's top-left.
fn anchored_button(tree: &mut Tree, parent: FrameId, id: u32, style: u32, code: u32) -> FrameId {
    let b = tree.add_anchored(
        parent,
        FrameSpec::new(
            Rect::default(),
            Box::new(
                Button::new(
                    LabelText::client(id),
                    TextSource::Authored(id),
                    ButtonSkin::of_style(style),
                )
                .with_style(style),
            ),
        ),
        frame_flags::LEFT | frame_flags::TOP,
    );
    tree.set_identity(b, Some(code), None);
    b
}

/// The pregame screens.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum Screen {
    /// `ActDlgLogin`.
    Login,
    /// The select frame, the ring.
    CharSelect,
    /// The character-type picker.
    CreateType,
    /// The creation screen, the six creation states.
    CharCreate,
    /// The stub after Play: the backdrop only, no game-UI frames.
    Play,
}

/// What a screen asks the shell for. `Copy`, and carries no text and no
/// credential: a slot index is not a name. Exhaustive on purpose:
/// a new variant must fail to compile in every shell that matches on it,
/// never fall into a wildcard arm.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum PregameEvent {
    /// `BtnLogin`, or Enter through its default button.
    LoginClicked,
    /// A login link: the shell hands this URL to the OS browser
    /// (`login::link_urls`).
    UrlLaunch(&'static str),
    /// `BtnNetDiag`: Eden's bug report.
    BugReport,
    /// The account-create screen's key page asked
    /// for the key check: the shell reads the key
    /// ([`PregameUi::take_access_key`]) and answers
    /// ([`PregameUi::access_key_answer`]). No key here.
    AccessKeyCheck,
    /// The account-create screen closed: a key
    /// check's link ends.
    AccountCreateClosed,
    /// The second-factor dialog's OK ("Log In"): the shell
    /// reads the code ([`PregameUi::take_second_factor`]). No code here.
    SecondFactorSubmit,
    /// The second-factor dialog's Cancel.
    SecondFactorCancel,
    /// The account chooser's OK: the alias at `index` of the
    /// portal's order (`Flow::choose_account`'s). An index, never a name.
    AccountChosen {
        /// The alias's index in the portal's order.
        index: usize,
    },
    /// The account chooser's Cancel.
    AccountChooseCancel,
    /// The "connecting" box's Cancel ([`net_cancel`]): stop the
    /// sign-in (the net client's cancel).
    ConnectingCancel,
    /// The EULA dialog's Accept ([`eula`]).
    EulaAccept,
    /// The EULA dialog's Decline.
    EulaDecline,
    /// The forced rename's OK: the shell reads the typed name
    /// ([`PregameUi::rename_units`]) for roster `slot`.
    RenameSubmit {
        /// The roster card.
        slot: usize,
        /// The paid rename (`CtoA 55`).
        paid: bool,
    },
    /// The forced rename's Cancel.
    RenameCancel,
    /// The e-mail validation dialog's resend.
    ValidationResend,
    /// Its continue.
    ValidationContinue,
    /// Its Cancel (the logout).
    ValidationLogout,
    /// The reconnect prompt's Yes ([`reconnect`]).
    ReconnectYes,
    /// Its No.
    ReconnectNo,
    /// Character select's `CurrTerritory` pick: preferences 4
    /// (`territory`) and 3 (`language`).
    TerritoryPicked {
        /// Preference 4.
        territory: u32,
        /// Preference 3.
        language: u32,
    },
    /// `Play` (`PlayNoChar` never emits: it is disabled with no roster).
    PlayClicked {
        /// The roster slot (arrival order).
        slot: usize,
    },
    /// `Logout`.
    LogoutClicked,
    /// The ring's selection changed.
    SelectionChanged {
        /// The roster slot.
        slot: usize,
    },
    /// The player picked an empty slot: no character is selected, and the backdrop's character
    /// is removed.
    SelectionCleared,
    /// The delete dialog's Delete, after the typed-name guard.
    DeleteConfirmed {
        /// The roster slot.
        slot: usize,
    },
    /// `CharCreate` / `CharCreateNoChar`, or a double click on an empty
    /// slot: the shell opens [`Screen::CreateType`].
    CreateClicked,
    /// The type picker's `Next`, or a card activated: card 1 is a `PvP`-only
    /// character.
    CreateTypeChosen {
        /// Card 1 was chosen.
        pvp: bool,
    },
    /// The type picker's `Back`.
    CreateTypeBack,
    /// `StateCancel` on the first creation state.
    CreateCancelled,
    /// The creation screen's scene camera mode changed: 0 login-like, 1 full body, 2
    /// close-up, 3 as character select.
    PreviewCamera {
        /// The pregame camera id.
        mode: u8,
    },
    /// `StateCreate` with a valid name. **Carries no name**: the shell answers with
    /// `CharCreateScreen::create_rejected`, or on success takes the name through
    /// `CharCreateScreen::created_name` for the offline new card.
    CreateRequested {
        /// The appearance pack.
        appearance: u32,
        /// The wire `createFlags` (Reforged 0x1, Dhuum 0x2, Melandru 0x4).
        flags: u8,
    },
    /// The creation look changed: the shell stands the create-slot character of
    /// `appearance`, wearing the client's starter clothing of `chapter` dyed
    /// `dye` (a stand-in for the server's creation items). No name.
    PreviewAppearance {
        /// The appearance pack.
        appearance: u32,
        /// The campaign (1..=3) whose starter clothing is worn.
        chapter: u8,
        /// The starter dye (dye colour index).
        dye: u8,
    },
    /// `EditAcct`: the screens open Edit Account themselves
    /// ([`PregameUi::show_edit_account`]); nothing for the shell.
    EditAccountClicked,
    /// Edit Account's Manage Account / Account Deletion: the shell asks the
    /// portal for the account-site link and answers with
    /// [`PregameUi::site_link_answer`], giving `request` back. No link here.
    AccountSiteLink {
        /// The screens' number for this request: only its own answer is
        /// taken (an abandoned request's never is).
        request: u32,
        /// Account Deletion (the link with its redirect).
        delete: bool,
    },
    /// Edit Account's key page Next: the shell takes the key
    /// ([`PregameUi::take_edit_account_key`]), sends the key check once and
    /// answers with [`PregameUi::edit_key_checked`].
    EditKeyCheck,
    /// Edit Account's Add Key (`force` after the overlap box's Yes): the
    /// shell takes the key, sends the add once and answers with
    /// [`PregameUi::edit_key_added`].
    EditKeyAdd {
        /// The add's flag.
        force: bool,
    },
    /// `CharRename`: a no-op for now.
    RenameClicked,
    /// A login check box toggled (`LoginScreen::remember_event`): flags
    /// `0x2d` `EmailAddress` and `0x5f` `SavePassword` as they now stand.
    RememberChanged {
        /// `BtnRemember`.
        account: bool,
        /// `BtnRememberPass`.
        password: bool,
    },
}

/// The full-screen scene slot drawn before every UI draw of a screen:
/// each screen's first child is a `ViewportFrame` on it. The one definition
/// is [`super::viewport::PREGAME_WORLD`].
pub const BACKDROP: ViewportId = super::viewport::PREGAME_WORLD;

/// Account facts the character-select screen shows or hides.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
#[allow(clippy::struct_excessive_bools)] // independent account facts, not a mode
pub struct Restrictions {
    /// Shows `TxtAcctRestrict` and disables Play, Create and the status list:
    /// the account has no chapter (the PvM and PvP chapter masks both 0). Its
    /// text is picked by billing state and features.
    pub account_restricted: bool,
    /// `CharRename` enabled; `false` = disabled and zero-sized.
    pub rename_available: bool,
    /// Creates `Purchase`.
    pub store_promotion: bool,
}

/// What the pregame screens show: the seam between `eden-client`'s snapshot
/// and the UI. The selection is not here: the ring owns it.
#[derive(Debug, Clone)]
pub struct PregameModel {
    /// `eden_client`'s owned snapshot. A name's only
    /// reader, `as_str_for_glyph`, is called in `eden-ui` as the argument of
    /// the glyph call. `Arc` so the ring can hold it read-only.
    pub roster: Arc<PregameCharacters>,
    /// Slot capacity for `SlotCount`: the login's
    /// (`PregameCharacters::slot_capacity`: feature 1's count plus 2), set by
    /// the session shell; the fixture's is synthetic.
    pub capacity: Option<u32>,
    /// What the account may do.
    pub restrictions: Restrictions,
    /// Mission (outpost) → name string id, for the location line.
    /// Empty in the fixture; the shell puts the table opened from the exe.
    pub missions: MissionNames,
    /// The ring's card-frame mesh, read from the game executable at run time, handed to
    /// every character-select build. Empty in the
    /// fixture (the ring's parametric fallback); the shell puts the mesh
    /// opened from the exe.
    pub card_frame: CardFrameMesh,
    /// The ACCT `SlotOrder` pref's bytes (preference-string id `1`): byte `i` is 1 + the display
    /// position of the `i`-th character in name order, read by `Sort`'s "None". Empty on every
    /// live run (Eden reads no prefs), which "None" takes as name order.
    pub slot_order: Vec<u8>,
    /// What character creation starts from.
    pub creation: CreationModel,
    /// The login screen's MOTD items
    /// (`eden_client::login_motd::items`), read by each login build. Empty
    /// until the client has a location, so empty in the fixture.
    pub motd: Vec<eden_client::login_motd::MotdItem>,
    /// The MOTD file's items (fileId 10,
    /// `login_motd::file_items`), listed before [`Self::motd`].
    pub motd_file: Vec<eden_client::login_motd::FileItem>,
    /// Preference 4 (`DistrictLastVisitedTerritory`), which
    /// character select's `CurrTerritory` selects (0 when unset, as the
    /// client's zeroed pref store).
    pub district_territory: u32,
    /// The geo lookup's closest territory, which
    /// `CurrTerritory` marks "(Closest)"; `None` until known (Eden makes no
    /// geo lookup yet).
    pub closest_territory: Option<u32>,
    /// Pref flag `0x71` (`MobileHud`, the mobile interface), read by each
    /// login and loading build: their `…Mobile` forms.
    pub mobile: bool,
}

/// Character creation's inputs: server data in the client, synthetic in the
/// offline demo (no live connection).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct CreationModel {
    /// The type the shell chose ([`PregameEvent::CreateTypeChosen`]): a
    /// `PvP`-only character. Read by each creation-screen build.
    pub pvp: bool,
    /// The PvM chapter mask: `StoC` 380. Bit `1 << chapter`.
    pub chapter_mask_pvm: u8,
    /// The PvP chapter mask.
    pub chapter_mask_pvp: u8,
    /// The seed for the client's random picks: `EDEN_UI_CREATE_SEED`,
    /// default 1.
    pub seed: u64,
}

impl CreationModel {
    /// `StoC 380 ChapterMask`'s four values as
    /// the creation screens read them: `(pvm, pvp) = (v0 | v2, v1)`.
    #[must_use]
    pub const fn chapter_masks(values: [u8; 4]) -> (u8, u8) {
        let [v0, v1, v2, _] = values;
        (v0 | v2, v1)
    }

    /// The demo's: `0x0e` for both types (all three campaigns, both cards;
    /// synthetic, `StoC` 380), seed 1, a roleplaying character.
    pub const DEMO: Self = Self {
        pvp: false,
        chapter_mask_pvm: 0x0e,
        chapter_mask_pvp: 0x0e,
        seed: 1,
    };
}

impl Default for CreationModel {
    fn default() -> Self {
        Self::DEMO
    }
}

impl PregameModel {
    /// The fixture: [`crate::demo::demo_characters`] (synthetic names only),
    /// capacity `len + 2` (synthetic), no restrictions, and the demo's
    /// in-memory `SlotOrder` ([`crate::demo::demo_slot_order`]).
    pub fn demo() -> Self {
        let roster = crate::demo::demo_characters();
        let len = u32::try_from(roster.characters().len()).unwrap_or(u32::MAX);
        Self {
            roster: Arc::new(roster),
            capacity: Some(len.saturating_add(2)),
            restrictions: Restrictions::default(),
            missions: MissionNames::empty(),
            card_frame: CardFrameMesh::empty(),
            slot_order: crate::demo::demo_slot_order(),
            creation: CreationModel::DEMO,
            motd: Vec::new(),
            motd_file: Vec::new(),
            district_territory: 0,
            closest_territory: None,
            mobile: false,
        }
    }

    /// No characters: a valid state; the screen shows `PlayNoChar` /
    /// `CharCreateNoChar`.
    pub fn empty() -> Self {
        Self {
            roster: Arc::new(PregameCharacters::from_login(2, 8, Vec::new())),
            capacity: Some(2),
            restrictions: Restrictions::default(),
            missions: MissionNames::empty(),
            card_frame: CardFrameMesh::empty(),
            slot_order: Vec::new(),
            creation: CreationModel::DEMO,
            motd: Vec::new(),
            motd_file: Vec::new(),
            district_territory: 0,
            closest_territory: None,
            mobile: false,
        }
    }
}

/// The screen frame: full-screen, draws nothing, and lets the pointer through
/// to what is under its children. It hears [`TextLanded`] and
/// [`LanguageChanged`] and marks the screen's placement stale, since its
/// text-sized frames measure their strings ([`super::measure`]).
#[derive(Debug, Default)]
struct ScreenFrame {
    stale: bool,
}

impl Control for ScreenFrame {
    fn draw(&self, _: &FrameView<'_>, _: &mut DrawList, _: &mut Resources) {}
    fn message(&mut self, _: &FrameView<'_>, msg: &dyn Any) -> Option<Notify> {
        if msg.is::<TextLanded>() || msg.is::<LanguageChanged>() {
            self.stale = true;
        }
        None
    }
    fn kind(&self) -> &'static str {
        "screen"
    }
}

/// The screen that is up.
#[derive(Debug)]
enum Built {
    Login(LoginScreen),
    CharSelect(CharSelectScreen),
    CreateType(CreateTypeScreen),
    CharCreate(Box<CharCreateScreen>),
    Play,
}

/// The pregame UI on the tree: builds one screen at a time under the
/// root with [`Tree::set_screen`], so a switch destroys every frame of the
/// old one (edit buffers included), and turns the tree's notifies into
/// [`PregameEvent`]s. It never switches by itself: the shell decides.
#[derive(Debug)]
#[allow(clippy::struct_excessive_bools, reason = "independent screen switches")]
pub struct PregameUi {
    screen: Screen,
    frame: FrameId,
    built: Built,
    guard: NameGuard,
    /// [`Self::set_faces_live`], applied to every character-select build.
    faces_live: bool,
    /// [`Self::set_caption_buttons`], applied to every
    /// character-select build.
    caption_buttons: bool,
    /// A failed sign-in's error box over the login screen and its text
    /// ([`Self::show_login_error`]).
    login_error: Option<(ErrorDialog, StringKey)>,
    /// The second-factor dialog
    /// ([`Self::show_second_factor`]).
    second_factor: Option<second_factor::SecondFactorDialog>,
    /// The account chooser ([`Self::show_choose_account`]).
    choose_account: Option<choose_account::ChooseAccountDialog>,
    /// The account-create dialog, opened by the
    /// login's `BtnCreate` ([`Self::show_account_create`]).
    account_create: Option<account_create::AccountCreateDialog>,
    /// Edit Account over character select
    /// ([`Self::show_edit_account`]) and the select frame's children it hid.
    edit_account: Option<(edit_account::EditAccountDialog, RefCell<Vec<FrameId>>)>,
    /// Edit Account's "Connecting..." box while its site link is asked for
    /// (a child of the Edit Account screen).
    site_link: Option<net_cancel::NetCancelDialog>,
    /// The number of the last site-link request: while the box is up, the
    /// one answer it waits for.
    site_link_request: u32,
    /// Edit Account's wait box while a key check or add is out (a child of
    /// the screen). Its Cancel only drops the box: the send is out.
    key_wait: Option<net_cancel::NetCancelDialog>,
    /// Edit Account's overlap box (a root child).
    overlap: Option<reconnect::ReconnectDialog>,
    /// The error box carries the add's success: its OK closes Edit Account.
    close_edit_after_box: bool,
    /// An add is out: its answer is told even with Edit Account closed.
    add_out: bool,
    /// [`Self::set_remembered_account`].
    remembered_account: Vec<u16>,
    /// The login screen's MOTD, built with it from
    /// [`PregameModel::motd`].
    motd: Option<motd::Motd>,
    /// The sign-in's "connecting" box ([`Self::open_connecting`]).
    connecting: Option<net_cancel::NetCancelDialog>,
    /// The EULA dialog ([`Self::show_eula`]).
    eula: Option<eula::EulaDialog>,
    /// The forced rename ([`Self::show_rename`]).
    rename: Option<rename::RenameDialog>,
    /// The e-mail validation dialog ([`Self::show_validation`]).
    validation: Option<validation_error::ValidationErrorDialog>,
    /// The reconnect prompt ([`Self::show_reconnect`]).
    reconnect: Option<reconnect::ReconnectDialog>,
}

/// The login error box's frame name (Eden's).
pub const LOGIN_ERROR_NAME: &str = "LoginError";
/// Its frame code (Eden's, as [`LOGIN_ERROR_NAME`]).
const LOGIN_ERROR_CODE: u32 = 0x12;

/// Site-link requests numbered so far, across every [`PregameUi`] of the run:
/// screens rebuilt while an abandoned request is still out (up to the
/// portal's 60 s) never take its answer for a new one's.
static SITE_LINK_REQUESTS: AtomicU32 = AtomicU32::new(0);

/// Hides every shown child of the select frame `frame` but the scene and
/// `keep` (Edit Account itself), adding each to `hidden` so its close shows
/// it again. Run at the open and after every placement, which may show a
/// child again (the measured `Sort`).
fn hide_select_children(
    tree: &mut Tree,
    frame: FrameId,
    keep: Option<FrameId>,
    hidden: &RefCell<Vec<FrameId>>,
) {
    let children: Vec<FrameId> = tree.children(frame).to_vec();
    for c in children {
        if Some(c) == keep || !tree.visible(c) || tree.control_mut::<ViewportFrame>(c).is_some() {
            continue;
        }
        tree.set_visible(c, false);
        let mut list = hidden.borrow_mut();
        if !list.contains(&c) {
            list.push(c);
        }
    }
}

/// Closes `open` while the tree still has it.
fn close_live(tree: &mut Tree, open: ErrorDialog) {
    if tree.rect(open.window).is_some() {
        open.close(tree);
    }
}

impl PregameUi {
    /// Builds `start`. `guard` is the delete dialog's typed-name compare:
    /// passed on unchanged; the shell passes
    /// [`char_select::guard_unavailable`] until `matches_typed` exists.
    pub fn new(
        tree: &mut Tree,
        res: &mut Resources,
        forms: Option<&UiForms>,
        start: Screen,
        model: &PregameModel,
        guard: NameGuard,
    ) -> Self {
        let mut ui = Self {
            screen: start,
            frame: tree.root(),
            built: Built::Play,
            guard,
            faces_live: false,
            caption_buttons: false,
            login_error: None,
            second_factor: None,
            choose_account: None,
            account_create: None,
            edit_account: None,
            site_link: None,
            site_link_request: 0,
            key_wait: None,
            overlap: None,
            close_edit_after_box: false,
            add_out: false,
            remembered_account: Vec::new(),
            motd: None,
            connecting: None,
            eula: None,
            rename: None,
            validation: None,
            reconnect: None,
        };
        ui.switch(tree, res, forms, start, model);
        ui
    }

    /// A failed sign-in's error box over the login screen, `text` its
    /// message (`login::login_error_text`): the client's message box with the
    /// "!" icon and one OK, sized to its message
    /// (`char_create::name::ErrorDialog`: `max(text + 86, button, 330)` ×
    /// `max(max(text + 10, 56) + 14 + button, 130)`), measured now and again
    /// when its strings land ([`Self::place`]). Assumed: the login's net-error
    /// box is the same box as the character create's. A box already up is
    /// replaced. The same box over character select carries a refused Play's
    /// error (`login::net_error_text`). Off those two screens nothing opens.
    pub fn show_login_error(&mut self, tree: &mut Tree, res: &mut Resources, text: StringKey) {
        if !matches!(self.screen, Screen::Login | Screen::CharSelect) {
            return;
        }
        if let Some((open, _)) = self.login_error.take() {
            close_live(tree, open);
        }
        let error = ErrorDialog::open_text(tree, text, (LOGIN_ERROR_CODE, LOGIN_ERROR_NAME));
        error.relayout(tree, res);
        self.login_error = Some((error, text));
    }

    /// The login error box's text, while the box is up.
    pub fn login_error(&self, tree: &Tree) -> Option<StringKey> {
        self.login_error
            .as_ref()
            .filter(|(open, _)| tree.rect(open.window).is_some())
            .map(|&(_, text)| text)
    }

    /// Whether a login error box was opened and not closed through
    /// [`Self::events`] (Escape may have taken it: [`Self::login_error`]).
    pub fn login_error_up(&self) -> bool {
        self.login_error.is_some()
    }

    /// The login error box's OK, while the box is up.
    pub fn login_error_ok(&self, tree: &Tree) -> Option<FrameId> {
        self.login_error(tree)?;
        self.login_error.as_ref().map(|(open, _)| open.ok)
    }

    /// The login dialog's login: the `Login` dialog
    /// disabled and the "connecting" box created, hidden until
    /// [`Self::show_connecting`] (its 3 s timer, [`net_cancel::SHOW_AFTER`]).
    /// One already open stays. Nothing off the login screen.
    pub fn open_connecting(&mut self, tree: &mut Tree, res: &mut Resources) {
        let Built::Login(l) = &self.built else {
            return;
        };
        if self.connecting.is_some() {
            return;
        }
        let (dialog, frame) = (l.dialog, l.frame);
        tree.set_enabled(dialog, false);
        self.connecting = Some(net_cancel::NetCancelDialog::open(tree, res, frame));
    }

    /// The "connecting" box's timer fired: it shows.
    pub fn show_connecting(&self, tree: &mut Tree, res: &mut Resources) {
        if let Some(d) = &self.connecting
            && tree.rect(d.window).is_some()
        {
            d.show(tree, res);
        }
    }

    /// The sign-in ended (or was cancelled): the box goes and the
    /// `Login` dialog is enabled again.
    pub fn close_connecting(&mut self, tree: &mut Tree) {
        if let Some(d) = self.connecting.take()
            && tree.rect(d.window).is_some()
        {
            d.close(tree);
        }
        if let Built::Login(l) = &self.built {
            tree.set_enabled(l.dialog, true);
        }
    }

    /// `Login` and `Motd` hidden, the
    /// EULA dialog opened with `text` (`None`: it would not load). One
    /// already open stays. Nothing off the login screen.
    pub fn show_eula(&mut self, tree: &mut Tree, res: &mut Resources, text: Option<&str>) {
        let Built::Login(l) = &self.built else {
            return;
        };
        if self.eula.is_some() {
            return;
        }
        let (dialog, frame) = (l.dialog, l.frame);
        tree.set_visible(dialog, false);
        if let Some(motd) = tree.child(frame, login::frames::screen::MOTD.0) {
            tree.set_visible(motd, false);
        }
        self.eula = Some(eula::EulaDialog::open(tree, res, frame, text));
    }

    /// The EULA dialog closed (a decline's logout): `Login` and `Motd`
    /// shown again.
    pub fn close_eula(&mut self, tree: &mut Tree) {
        let Some(d) = self.eula.take() else {
            return;
        };
        if tree.rect(d.window).is_some() {
            d.close(tree);
        }
        if let Built::Login(l) = &self.built {
            tree.set_visible(l.dialog, true);
            if let Some(motd) = tree.child(l.frame, login::frames::screen::MOTD.0) {
                tree.set_visible(motd, true);
            }
        }
    }

    /// The `ValidationError` dialog over the login screen, `Login` and `Motd`
    /// hidden. Nothing off the login screen or with one open.
    pub fn show_validation(&mut self, tree: &mut Tree) {
        let Built::Login(l) = &self.built else {
            return;
        };
        if self.validation.is_some() {
            return;
        }
        let (dialog, frame) = (l.dialog, l.frame);
        tree.set_visible(dialog, false);
        if let Some(motd) = tree.child(frame, login::frames::screen::MOTD.0) {
            tree.set_visible(motd, false);
        }
        self.validation = Some(validation_error::ValidationErrorDialog::open(tree, frame));
    }

    /// The e-mail validation dialog closed: `Login` and `Motd` back.
    pub fn close_validation(&mut self, tree: &mut Tree) {
        let Some(d) = self.validation.take() else {
            return;
        };
        if tree.rect(d.window).is_some() {
            d.close(tree);
        }
        if let Built::Login(l) = &self.built {
            tree.set_visible(l.dialog, true);
            if let Some(motd) = tree.child(l.frame, login::frames::screen::MOTD.0) {
                tree.set_visible(motd, true);
            }
        }
    }

    /// The reconnect prompt over character
    /// select (untimed). `false` (nothing
    /// opened) off character select: the caller keeps the offer until it is
    /// shown. One already open stays.
    pub fn show_reconnect(&mut self, tree: &mut Tree, timed: bool) -> bool {
        if !matches!(self.built, Built::CharSelect(_)) {
            return false;
        }
        if self.reconnect.is_none() {
            self.reconnect = Some(if timed {
                reconnect::ReconnectDialog::open_timed(tree)
            } else {
                reconnect::ReconnectDialog::open(tree)
            });
        }
        true
    }

    /// The timed prompt's seconds left.
    pub fn reconnect_countdown(&self, tree: &mut Tree, seconds: u32) {
        if let Some(d) = self.reconnect.as_ref() {
            d.countdown(tree, seconds);
        }
    }

    /// The reconnect prompt closed (answered).
    pub fn close_reconnect(&mut self, tree: &mut Tree) {
        if let Some(d) = self.reconnect.take()
            && tree.rect(d.window).is_some()
        {
            d.close(tree);
        }
    }

    /// The e-mail validation dialog, while open (a probe).
    pub fn validation(&self) -> Option<&validation_error::ValidationErrorDialog> {
        self.validation.as_ref()
    }

    /// The rename frame over character select for
    /// roster card `slot` of `model`'s roster (Play with card error
    /// `0x6b`). One already open is replaced. Nothing off
    /// character select.
    pub fn show_rename(&mut self, tree: &mut Tree, model: &PregameModel, slot: usize) {
        self.show_rename_as(tree, model, slot, false);
    }

    /// [`Self::show_rename`], or with `paid`
    /// the paid rename (`CharRename`'s click).
    pub fn show_rename_as(
        &mut self,
        tree: &mut Tree,
        model: &PregameModel,
        slot: usize,
        paid: bool,
    ) {
        let Built::CharSelect(cs) = &self.built else {
            return;
        };
        let frame = cs.frame;
        self.close_rename(tree);
        self.rename = Some(rename::RenameDialog::open_as(
            tree,
            frame,
            std::sync::Arc::clone(&model.roster),
            slot,
            paid,
        ));
    }

    /// The forced rename closed (Cancel, or the rename done).
    pub fn close_rename(&mut self, tree: &mut Tree) {
        if let Some(d) = self.rename.take()
            && tree.rect(d.window).is_some()
        {
            d.close(tree);
        }
    }

    /// A refused rename: the dialog stays, its buttons back.
    pub fn rename_refused(&self, tree: &mut Tree) {
        if let Some(d) = &self.rename {
            d.refused(tree);
        }
    }

    /// After [`PregameEvent::RenameSubmit`], the typed name's units
    /// (content: never logged).
    pub fn rename_units(&self, tree: &mut Tree) -> Option<Vec<u16>> {
        self.rename.as_ref()?.typed_units(tree)
    }

    /// The forced rename, while open (a probe).
    pub fn rename(&self) -> Option<&rename::RenameDialog> {
        self.rename.as_ref()
    }

    /// The EULA dialog, while open (a probe).
    pub fn eula(&self) -> Option<&eula::EulaDialog> {
        self.eula.as_ref()
    }

    /// The "connecting" box, while open (a probe).
    pub fn connecting(&self) -> Option<&net_cancel::NetCancelDialog> {
        self.connecting.as_ref()
    }

    /// The second-factor dialog over the login screen, the `Login` dialog
    /// hidden first; an open one is replaced. Nothing off the login screen.
    pub fn show_second_factor(&mut self, tree: &mut Tree, res: &mut Resources, auth_type: u32) {
        let Built::Login(l) = &self.built else {
            return;
        };
        let dialog = l.dialog;
        self.close_second_factor(tree);
        tree.set_visible(dialog, false);
        let d = second_factor::SecondFactorDialog::open(tree, self.frame, auth_type);
        d.relayout(tree, res);
        self.second_factor = Some(d);
    }

    /// Closes the dialog and shows the `Login` dialog again.
    pub fn close_second_factor(&mut self, tree: &mut Tree) {
        if let Some(d) = self.second_factor.take()
            && tree.rect(d.window).is_some()
        {
            d.close(tree);
        }
        if let Built::Login(l) = &self.built {
            tree.set_visible(l.dialog, true);
        }
    }

    /// The open dialog (a probe).
    pub fn second_factor(&self) -> Option<&second_factor::SecondFactorDialog> {
        self.second_factor.as_ref()
    }

    /// After [`PregameEvent::SecondFactorSubmit`], the code
    /// moved out of the dialog's field and its "Remember this network".
    pub fn take_second_factor(&self, tree: &mut Tree) -> Option<(eden_core::OtpCode, bool)> {
        let d = self.second_factor.as_ref()?;
        Some((d.take_code(tree)?, d.remember(tree)))
    }

    /// The account chooser over the login screen with one row per alias of
    /// `names` (the portal's order); the `Login` dialog hidden first. An open
    /// one is replaced. Nothing off the login screen.
    pub fn show_choose_account(&mut self, tree: &mut Tree, res: &mut Resources, names: &[String]) {
        let Built::Login(l) = &self.built else {
            return;
        };
        let (dialog, frame) = (l.dialog, l.frame);
        self.close_choose_account(tree);
        tree.set_visible(dialog, false);
        let d = choose_account::ChooseAccountDialog::open(tree, frame, names);
        d.relayout(tree, res);
        self.choose_account = Some(d);
    }

    /// Closes the chooser and shows the `Login` dialog again
    /// (after both the pick and Cancel).
    pub fn close_choose_account(&mut self, tree: &mut Tree) {
        if let Some(d) = self.choose_account.take()
            && tree.rect(d.window).is_some()
        {
            d.close(tree);
        }
        if let Built::Login(l) = &self.built {
            tree.set_visible(l.dialog, true);
        }
    }

    /// The account-create dialog (`account_create`) over the login screen, on
    /// its first page, the account name preset from the login panel's. The
    /// `Login` dialog is hidden while it is up (as for the chooser). An open
    /// one is replaced.
    pub fn show_account_create(&mut self, tree: &mut Tree, forms: Option<&UiForms>) {
        let Built::Login(l) = &self.built else {
            return;
        };
        let (dialog, frame, options) = (l.dialog, l.frame, l.options);
        // The remembered account, as in the client; else what the login field
        // holds.
        let account = if self.remembered_account.is_empty() {
            l.account_units(tree).unwrap_or_default()
        } else {
            self.remembered_account.clone()
        };
        self.close_account_create(tree);
        tree.set_visible(dialog, false);
        tree.set_visible(options, false);
        let d = account_create::AccountCreateDialog::open(tree, frame, forms, &account);
        self.account_create = Some(d);
    }

    /// The remembered account (preference-string id `0`) the
    /// account-create screen presets. Content: never logged.
    pub fn set_remembered_account(&mut self, account: Vec<u16>) {
        self.remembered_account = account;
    }

    /// Closes the dialog and shows the `Login`
    /// dialog again.
    pub fn close_account_create(&mut self, tree: &mut Tree) {
        if let Some(d) = self.account_create.take()
            && tree.rect(d.window).is_some()
        {
            d.close(tree);
        }
        if let Built::Login(l) = &self.built {
            tree.set_visible(l.dialog, true);
            tree.set_visible(l.options, true);
        }
    }

    /// The open screen on its key page (a shot
    /// page's way in).
    pub fn account_create_key_page(&mut self, tree: &mut Tree) {
        if let Some(d) = self.account_create.as_mut() {
            d.show_key_page(tree);
        }
    }

    /// The open screen on its e-mail page (a shot
    /// page's way in).
    pub fn account_create_email_page(&mut self, tree: &mut Tree) {
        if let Some(d) = self.account_create.as_mut() {
            d.show_email_page(tree);
        }
    }

    /// The e-mail page with invented,
    /// mismatched entries (a shot page's way in).
    pub fn account_create_email_errors(&mut self, tree: &mut Tree) {
        if let Some(d) = self.account_create.as_mut() {
            d.show_email_page_with(
                tree,
                [
                    "name@example.invalid",
                    "other@example.invalid",
                    "short",
                    "shorx",
                ],
            );
        }
    }

    /// The key page's key, after
    /// [`PregameEvent::AccessKeyCheck`]. Account data: never logged.
    pub fn take_access_key(&self, tree: &mut Tree) -> Option<String> {
        self.account_create.as_ref().map(|d| d.take_key(tree))
    }

    /// The key check's answer: `None` is a known
    /// key (the next page), `Some(error)` a refusal, shown in the login's
    /// error box with that network error code's text.
    pub fn access_key_answer(
        &mut self,
        tree: &mut Tree,
        res: &mut Resources,
        refused: Option<u32>,
    ) {
        let Some(d) = self.account_create.as_mut() else {
            return;
        };
        d.key_answer(tree, refused.is_none());
        if let Some(error) = refused {
            self.show_login_error(tree, res, login::login_error_text(error));
        }
    }

    /// The open dialog (a probe).
    pub fn account_create(&self) -> Option<&account_create::AccountCreateDialog> {
        self.account_create.as_ref()
    }

    /// Edit Account over character select for `account` (the login's
    /// roster: billing, content bits, features), on its first state. The
    /// select frame's children are hidden while it is up, all but the
    /// scene. An open one is replaced. Nothing off character select.
    pub fn show_edit_account(
        &mut self,
        tree: &mut Tree,
        res: &mut Resources,
        forms: Option<&UiForms>,
        account: &PregameCharacters,
    ) {
        let Built::CharSelect(cs) = &self.built else {
            return;
        };
        let frame = cs.frame;
        self.close_edit_account(tree);
        let hidden = RefCell::new(Vec::new());
        hide_select_children(tree, frame, None, &hidden);
        let d = edit_account::EditAccountDialog::open(tree, res, frame, forms, account);
        self.edit_account = Some((d, hidden));
    }

    /// Closes Edit Account; character select's children show again.
    pub fn close_edit_account(&mut self, tree: &mut Tree) {
        // Children of the screen: they go with it.
        self.site_link = None;
        self.key_wait = None;
        self.close_edit_after_box = false;
        if let Some(o) = self.overlap.take()
            && tree.rect(o.window).is_some()
        {
            o.close(tree);
        }
        let Some((d, hidden)) = self.edit_account.take() else {
            return;
        };
        if tree.rect(d.window).is_some() {
            d.close(tree);
        }
        for c in hidden.into_inner() {
            if tree.rect(c).is_some() {
                tree.set_visible(c, true);
            }
        }
    }

    /// Edit Account, while open (a probe).
    pub fn edit_account(&self) -> Option<&edit_account::EditAccountDialog> {
        self.edit_account.as_ref().map(|(d, _)| d)
    }

    /// Edit Account's "Connecting..." box, while it waits (a probe).
    pub fn site_link_box(&self) -> Option<&net_cancel::NetCancelDialog> {
        self.site_link.as_ref()
    }

    /// The site link's request went out: the "Connecting..." box over Edit
    /// Account (text `0x156`), shown at once.
    fn open_site_link_box(&mut self, tree: &mut Tree, res: &mut Resources) {
        let Some((d, _)) = &self.edit_account else {
            return;
        };
        let window = d.window;
        self.drop_site_link_box(tree);
        let b = net_cancel::NetCancelDialog::open(tree, res, window);
        b.show(tree, res);
        self.site_link = Some(b);
    }

    fn drop_site_link_box(&mut self, tree: &mut Tree) {
        if let Some(b) = self.site_link.take()
            && tree.rect(b.window).is_some()
        {
            b.close(tree);
        }
    }

    /// The shell's answer to [`PregameEvent::AccountSiteLink`] number
    /// `request`: `None` the link came, `Some(error)` it failed with that
    /// network error code. The box goes and the screen returns to its type
    /// page; a failure opens the error box once, with no retry. Returns whether
    /// the link is still wanted: `false` for an answer nothing waits for (its
    /// box was cancelled, the screen closed, a later request waits), which
    /// changes nothing and shows nothing; the shell then opens nothing.
    pub fn site_link_answer(
        &mut self,
        tree: &mut Tree,
        res: &mut Resources,
        forms: Option<&UiForms>,
        request: u32,
        error: Option<u32>,
    ) -> bool {
        if self.site_link.is_none() || request != self.site_link_request {
            return false;
        }
        self.drop_site_link_box(tree);
        if let Some((d, _)) = self.edit_account.as_mut() {
            d.site_link_ended(tree, forms);
        }
        match error {
            None => true,
            Some(error) => {
                self.show_login_error(tree, res, login::net_error_text(error));
                false
            }
        }
    }

    /// Edit Account's key, for the check or the add it asked for. Account
    /// data: never logged; the shell zeroes it after the one send.
    pub fn take_edit_account_key(&self, tree: &mut Tree) -> Option<String> {
        let (d, _) = self.edit_account.as_ref()?;
        d.awaits_key().then(|| d.take_key(tree))
    }

    /// Whether Edit Account waits for a key answer.
    pub fn edit_account_awaits_key(&self) -> bool {
        self.edit_account
            .as_ref()
            .is_some_and(|(d, _)| d.awaits_key())
    }

    /// Edit Account's wait box (assumed to be the "Connecting..." box), shown at once.
    fn open_key_wait(&mut self, tree: &mut Tree, res: &mut Resources) {
        let Some((d, _)) = &self.edit_account else {
            return;
        };
        let window = d.window;
        self.drop_key_wait(tree);
        let b = net_cancel::NetCancelDialog::open(tree, res, window);
        b.show(tree, res);
        self.key_wait = Some(b);
    }

    fn drop_key_wait(&mut self, tree: &mut Tree) {
        if let Some(b) = self.key_wait.take()
            && tree.rect(b.window).is_some()
        {
            b.close(tree);
        }
    }

    /// The key check's answer for Edit Account (`None` known, `Some(error)`
    /// refused): the wait box goes; known steps to the key's page, a
    /// refusal opens the error box with that network error's text.
    pub fn edit_key_checked(
        &mut self,
        tree: &mut Tree,
        res: &mut Resources,
        forms: Option<&UiForms>,
        refused: Option<u32>,
    ) {
        self.drop_key_wait(tree);
        if let Some((d, _)) = self.edit_account.as_mut() {
            d.key_checked(tree, forms, refused.is_none());
        }
        if let Some(error) = refused {
            self.show_login_error(tree, res, login::net_error_text(error));
        }
    }

    /// The add's answer: the wait box goes; added opens the success box,
    /// whose OK closes the screen; the overlap opens its Yes / No box; another
    /// refusal opens the error box; a lost link says the result is not
    /// known. With the screen closed (or no longer waiting) an add that was
    /// out is still told, in the same boxes. Nothing while no add is out.
    pub fn edit_key_added(
        &mut self,
        tree: &mut Tree,
        res: &mut Resources,
        forms: Option<&UiForms>,
        outcome: AddKeyOutcome,
    ) {
        use edit_account::keys::KeyAddAnswer;
        self.drop_key_wait(tree);
        let was_out = std::mem::take(&mut self.add_out);
        let answer = self
            .edit_account
            .as_mut()
            .and_then(|(d, _)| d.key_added(tree, forms, outcome));
        let answer = match (answer, was_out) {
            (Some(a), _) => a,
            (None, false) => return,
            (None, true) => match outcome {
                AddKeyOutcome::Added => KeyAddAnswer::Added,
                AddKeyOutcome::Unknown => KeyAddAnswer::Unknown,
                AddKeyOutcome::Refused { error } => KeyAddAnswer::Refused(error),
            },
        };
        match answer {
            KeyAddAnswer::Added => {
                self.show_login_error(tree, res, StringKey::Id(edit_account::text::KEY_ADDED));
                // Its OK closes the screen, when it is up.
                self.close_edit_after_box = self.edit_account.is_some();
            }
            KeyAddAnswer::Overlap => {
                if let Some(o) = self.overlap.take()
                    && tree.rect(o.window).is_some()
                {
                    o.close(tree);
                }
                self.overlap = Some(reconnect::ReconnectDialog::open_question(
                    tree,
                    login::net_error_text(edit_account::keys::OVERLAP),
                    (edit_account::keys::OVERLAP_CODE, "DlgOverlap"),
                ));
            }
            KeyAddAnswer::Refused(error) => {
                self.show_login_error(tree, res, login::net_error_text(error));
            }
            KeyAddAnswer::Unknown => {
                let text = StringKey::Eden {
                    text: EdenText::EditKeyUnknown,
                    num: None,
                };
                self.show_login_error(tree, res, text);
            }
        }
    }

    /// A key send the flow refused (nothing went out; the add's `add`): the
    /// wait box goes, the screen is usable again and says so.
    pub fn edit_key_not_sent(
        &mut self,
        tree: &mut Tree,
        res: &mut Resources,
        forms: Option<&UiForms>,
        add: bool,
    ) {
        self.drop_key_wait(tree);
        if add {
            self.add_out = false;
        }
        if let Some((d, _)) = self.edit_account.as_mut() {
            d.key_not_sent(tree, forms);
        }
        let text = StringKey::Eden {
            text: EdenText::EditKeyNotSent,
            num: None,
        };
        self.show_login_error(tree, res, text);
    }

    /// Edit Account's wait box, while up (a probe).
    pub fn key_wait_box(&self) -> Option<&net_cancel::NetCancelDialog> {
        self.key_wait.as_ref()
    }

    /// Edit Account's overlap box, while up (a probe).
    pub fn overlap_box(&self) -> Option<&reconnect::ReconnectDialog> {
        self.overlap.as_ref()
    }

    /// Edit Account on its key page (a shot page's way in).
    pub fn edit_account_key_page(
        &mut self,
        tree: &mut Tree,
        res: &mut Resources,
        forms: Option<&UiForms>,
    ) {
        if let Some((d, _)) = self.edit_account.as_mut() {
            d.show_key_page(tree, res, forms);
        }
    }

    /// Edit Account on its content page (a shot page's way in).
    pub fn edit_account_content(
        &mut self,
        tree: &mut Tree,
        res: &mut Resources,
        forms: Option<&UiForms>,
    ) {
        if let Some((d, _)) = self.edit_account.as_mut() {
            d.show_content(tree, res, forms);
        }
    }

    /// The login screen's MOTD (a probe).
    pub fn motd(&self) -> Option<&motd::Motd> {
        self.motd.as_ref()
    }

    /// The open chooser (a probe).
    pub fn choose_account(&self) -> Option<&choose_account::ChooseAccountDialog> {
        self.choose_account.as_ref()
    }

    /// The screen that is up.
    pub fn screen(&self) -> Screen {
        self.screen
    }

    /// The screen frame (the root's bottom child).
    pub fn frame(&self) -> FrameId {
        self.frame
    }

    /// The login screen's frames, while it is up.
    pub fn login(&self) -> Option<&LoginScreen> {
        match &self.built {
            Built::Login(l) => Some(l),
            _ => None,
        }
    }

    /// The character-select screen, while it is up.
    pub fn char_select(&self) -> Option<&CharSelectScreen> {
        match &self.built {
            Built::CharSelect(cs) => Some(cs),
            _ => None,
        }
    }

    /// As [`Self::char_select`], mutable (e.g. `set_face` for a landed card).
    pub fn char_select_mut(&mut self) -> Option<&mut CharSelectScreen> {
        match &mut self.built {
            Built::CharSelect(cs) => Some(cs),
            _ => None,
        }
    }

    /// The character-type picker, while it is up.
    pub fn create_type(&self) -> Option<&CreateTypeScreen> {
        match &self.built {
            Built::CreateType(ct) => Some(ct),
            _ => None,
        }
    }

    /// The creation screen, while it is up.
    pub fn char_create(&self) -> Option<&CharCreateScreen> {
        match &self.built {
            Built::CharCreate(cc) => Some(cc.as_ref()),
            _ => None,
        }
    }

    /// As [`Self::char_create`], mutable (a shot page steps its state).
    pub fn char_create_mut(&mut self) -> Option<&mut CharCreateScreen> {
        match &mut self.built {
            Built::CharCreate(cc) => Some(cc.as_mut()),
            _ => None,
        }
    }

    /// Destroys the current screen (every root child, so its dialogs and
    /// buffers go with it) and builds `to`. The login screen and the Play
    /// stub get the [`BACKDROP`] scene as the screen frame's first child;
    /// the character-select builder adds its own under the select frame.
    pub fn switch(
        &mut self,
        tree: &mut Tree,
        res: &mut Resources,
        forms: Option<&UiForms>,
        to: Screen,
        model: &PregameModel,
    ) {
        let guard = self.guard;
        let faces_live = self.faces_live;
        let caption_buttons = self.caption_buttons;
        // A root child: the switch below destroys it.
        self.login_error = None;
        // A child of the screen frame, destroyed with it.
        self.second_factor = None;
        // Children of the login screen, destroyed with it.
        self.choose_account = None;
        self.account_create = None;
        // A child of the select frame, destroyed with it, its boxes with it.
        self.edit_account = None;
        self.site_link = None;
        self.key_wait = None;
        self.close_edit_after_box = false;
        if let Some(o) = self.overlap.take()
            && tree.rect(o.window).is_some()
        {
            o.close(tree);
        }
        self.motd = None;
        self.connecting = None;
        self.eula = None;
        self.rename = None;
        self.validation = None;
        // A root child: the switch below destroys it.
        self.reconnect = None;
        let mut built = Built::Play;
        let (frame, _releases) = tree.set_screen(
            FrameSpec::new(Rect::default(), Box::<ScreenFrame>::default()),
            |tree, frame| {
                tree.set_mouse_enabled(frame, false);
                tree.subscribe::<TextLanded>(frame);
                tree.subscribe::<LanguageChanged>(frame);
                // The other screens add their own under their screen frame.
                if matches!(to, Screen::Login | Screen::Play) {
                    add_backdrop(tree, frame);
                }
                built = match to {
                    Screen::Login => {
                        Built::Login(login::build_login(tree, res, frame, forms, model.mobile))
                    }
                    Screen::CreateType => {
                        Built::CreateType(create_type::build_create_type(tree, frame, forms, model))
                    }
                    Screen::CharCreate => Built::CharCreate(Box::new(
                        char_create::build_char_create(tree, res, frame, forms, model),
                    )),
                    Screen::CharSelect => {
                        let mut cs = char_select::build_char_select(tree, res, frame, forms, model);
                        cs.set_guard(guard);
                        cs.set_caption_buttons(tree, caption_buttons);
                        if let Some(ring) = tree.control_mut::<CardRing>(cs.ring) {
                            ring.set_faces_live(faces_live);
                            ring.set_frame_mesh(model.card_frame.clone());
                        }
                        Built::CharSelect(cs)
                    }
                    Screen::Play => Built::Play,
                };
            },
        );
        self.screen = to;
        self.frame = frame;
        self.built = built;
        // The message of the day on the login screen.
        if let Built::Login(l) = &self.built
            && let Some(frame) = tree.child(l.frame, login::frames::screen::MOTD.0)
        {
            self.motd = Some(motd::Motd::show(
                tree,
                res,
                frame,
                &model.motd_file,
                &model.motd,
            ));
        }
        // Strings already in the store land nothing, so a rebuild measures
        // here rather than waiting for a `TextLanded`.
        self.place(tree, res, forms);
    }

    /// Re-places the current screen by its forms, re-measuring every
    /// text-sized frame ([`super::measure`]): call after every
    /// [`Tree::set_scale`] and every window resize. [`Self::events`] also calls it
    /// once a string lands or the language changes. Idempotent.
    pub fn place(&self, tree: &mut Tree, res: &mut Resources, forms: Option<&UiForms>) {
        if let Some(s) = tree.control_mut::<ScreenFrame>(self.frame) {
            s.stale = false;
        }
        match &self.built {
            Built::CharSelect(cs) => {
                cs.place_measured(tree, res, forms);
                // The headings wrap by language; what the placement showed
                // again stays hidden under it.
                if let Some((d, hidden)) = &self.edit_account
                    && tree.rect(d.window).is_some()
                {
                    hide_select_children(tree, cs.frame, Some(d.window), hidden);
                    d.relayout(tree, res, forms);
                }
            }
            Built::Login(l) => {
                l.place(tree, res, forms);
                // The method text wraps by language.
                if let Some(d) = &self.second_factor
                    && tree.rect(d.window).is_some()
                {
                    d.relayout(tree, res);
                }
                // The header wraps by language; the box follows
                // the screen's height.
                if let Some(d) = &self.choose_account
                    && tree.rect(d.window).is_some()
                {
                    d.relayout(tree, res);
                }
                if let Some(d) = &self.account_create
                    && tree.rect(d.window).is_some()
                {
                    d.place(tree, forms);
                    // A landing or a language change: measured again.
                    d.remeasure();
                    d.measure(tree, res, forms);
                }
                // The MOTD's texts wrap by language.
                if let Some(m) = &self.motd {
                    m.layout(tree, res);
                }
            }
            Built::CreateType(ct) => ct.place(tree, forms),
            Built::CharCreate(cc) => {
                cc.measure(tree, res);
                cc.place(tree, forms);
            }
            Built::Play => {}
        }
        self.place_boxes(tree, res);
    }

    /// [`Self::place`]'s boxes that stand over either screen or are placed
    /// by the screen's size alone: each open one is centred and measured
    /// again, hidden or shown as it is.
    fn place_boxes(&self, tree: &mut Tree, res: &mut Resources) {
        // Escape may have closed one behind its handle.
        let up = |tree: &Tree, window: FrameId| tree.rect(window).is_some();
        if let Some((d, _)) = &self.login_error
            && up(tree, d.window)
        {
            d.relayout(tree, res);
        }
        for d in [&self.connecting, &self.site_link, &self.key_wait]
            .into_iter()
            .flatten()
        {
            if up(tree, d.window) {
                d.relayout(tree, res);
            }
        }
        for d in [&self.reconnect, &self.overlap].into_iter().flatten() {
            if up(tree, d.window) {
                d.layout(tree);
            }
        }
        if let Some(d) = &self.eula
            && up(tree, d.window)
        {
            d.relayout(tree, res);
        }
        if let Some(d) = &self.rename
            && up(tree, d.window)
        {
            d.layout(tree);
        }
        if let Some(d) = &self.validation
            && up(tree, d.window)
        {
            d.layout(tree);
        }
    }

    /// Whether a [`TextLanded`] or [`LanguageChanged`] came since the last
    /// [`Self::place`].
    pub fn placement_stale(&self, tree: &mut Tree) -> bool {
        tree.control_mut::<ScreenFrame>(self.frame)
            .is_some_and(|s| s.stale)
    }

    /// The events the notifies of one `Tree::input` / `Tree::key` /
    /// `Tree::text` / `Tree::advance` call raise. Every notify goes to the
    /// screen (an edit change drives the delete guard, an Escape-close shuts
    /// the dialog); then the ring's own queue is drained. Last, a placement
    /// made stale by a landed string or a language switch is redone
    /// ([`Self::place`]), so native sizes follow the text.
    pub fn events(
        &mut self,
        tree: &mut Tree,
        res: &mut Resources,
        notifies: &[Notify],
        model: &PregameModel,
        forms: Option<&UiForms>,
    ) -> Vec<PregameEvent> {
        let out = self.screen_events(tree, res, notifies, model, forms);
        if self.placement_stale(tree) {
            self.place(tree, res, forms);
        }
        // The account-create page's size-0 texts follow their strings even when
        // nothing lands (already in the store); once both are measured this is
        // a flag test.
        if let Some(d) = &self.account_create
            && tree.rect(d.window).is_some()
        {
            d.measure(tree, res, forms);
        }
        out
    }

    #[allow(
        clippy::too_many_lines,
        reason = "one arm per screen and dialog notify"
    )]
    fn screen_events(
        &mut self,
        tree: &mut Tree,
        res: &mut Resources,
        notifies: &[Notify],
        model: &PregameModel,
        forms: Option<&UiForms>,
    ) -> Vec<PregameEvent> {
        // The error box's OK (Enter and Escape press it too): the box closes
        // itself; the screen never sees it.
        let ok = self.login_error.as_ref().map(|(open, _)| open.ok);
        let mut kept = Vec::with_capacity(notifies.len());
        // The second-factor dialog's OK and Cancel.
        let mut asked = Vec::new();
        // `BtnCreate` opens the dialog; its Cancel
        // closes it. Both are the UI's own: no event.
        let (mut open_create, mut cancel_create) = (false, false);
        // Edit Account's Cancel: the UI's own, no event.
        let mut close_edit = false;
        // Its site-link request: the "Connecting..." box opens; its Cancel
        // drops the wait (the answer, when it comes, opens nothing).
        let (mut open_box, mut cancel_box) = (false, false);
        // Its key sends: the wait box opens; its Cancel only drops the box.
        let (mut open_key_wait, mut cancel_key_wait) = (false, false);
        for &n in notifies {
            if self.connecting.as_ref().is_some_and(|d| d.notify(tree, n)) {
                asked.push(PregameEvent::ConnectingCancel);
            } else if self.site_link.as_ref().is_some_and(|b| b.notify(tree, n)) {
                cancel_box = true;
            } else if self.key_wait.as_ref().is_some_and(|b| b.notify(tree, n)) {
                cancel_key_wait = true;
            } else if let Some(e) = self.overlap.as_ref().and_then(|o| o.notify(n)) {
                if let Some(o) = self.overlap.take()
                    && tree.rect(o.window).is_some()
                {
                    o.close(tree);
                }
                let yes = e == reconnect::ReconnectEvent::Yes;
                if let Some((d, _)) = self.edit_account.as_mut()
                    && let Some(edit_account::EditAccountEvent::AddKey { force }) =
                        d.overlap_answered(tree, yes)
                {
                    open_key_wait = true;
                    self.add_out = true;
                    asked.push(PregameEvent::EditKeyAdd { force });
                }
            } else if let Some((d, _)) = self.edit_account.as_mut()
                && d.owns(n)
            {
                match d.notify(tree, forms, n) {
                    Some(edit_account::EditAccountEvent::SiteLink { delete }) => {
                        open_box = true;
                        self.site_link_request = SITE_LINK_REQUESTS
                            .fetch_add(1, Ordering::Relaxed)
                            .wrapping_add(1);
                        asked.push(PregameEvent::AccountSiteLink {
                            request: self.site_link_request,
                            delete,
                        });
                    }
                    Some(edit_account::EditAccountEvent::Cancel) => close_edit = true,
                    Some(edit_account::EditAccountEvent::OpenSupport) => {
                        asked.push(PregameEvent::UrlLaunch(login::link_urls::SUPPORT));
                    }
                    Some(edit_account::EditAccountEvent::OpenAccountSite) => {
                        asked.push(PregameEvent::UrlLaunch(login::link_urls::ACCOUNT_SITE));
                    }
                    Some(edit_account::EditAccountEvent::CheckKey) => {
                        open_key_wait = true;
                        asked.push(PregameEvent::EditKeyCheck);
                    }
                    Some(edit_account::EditAccountEvent::AddKey { force }) => {
                        open_key_wait = true;
                        self.add_out = true;
                        asked.push(PregameEvent::EditKeyAdd { force });
                    }
                    None => {}
                }
            } else if let Some(d) = self.rename.as_ref()
                && d.owns(n)
            {
                match d.notify(tree, n) {
                    Some(rename::RenameEvent::Rename) => {
                        asked.push(PregameEvent::RenameSubmit {
                            slot: d.slot(),
                            paid: d.paid(),
                        });
                    }
                    Some(rename::RenameEvent::Cancel) => asked.push(PregameEvent::RenameCancel),
                    None => {}
                }
            } else if let Some(e) = self.reconnect.as_ref().and_then(|d| d.notify(n)) {
                asked.push(match e {
                    reconnect::ReconnectEvent::Yes => PregameEvent::ReconnectYes,
                    reconnect::ReconnectEvent::No => PregameEvent::ReconnectNo,
                });
            } else if let Some(e) = self.validation.as_ref().and_then(|d| d.notify(n)) {
                asked.push(match e {
                    validation_error::ValidationEvent::OpenAccountSite => {
                        PregameEvent::UrlLaunch(login::link_urls::ACCOUNT_SITE)
                    }
                    validation_error::ValidationEvent::Resend => PregameEvent::ValidationResend,
                    validation_error::ValidationEvent::Continue => PregameEvent::ValidationContinue,
                    validation_error::ValidationEvent::Logout => PregameEvent::ValidationLogout,
                });
            } else if let Some(e) = self.eula.as_ref().and_then(|d| d.notify(tree, n)) {
                asked.push(match e {
                    eula::EulaEvent::Accept => PregameEvent::EulaAccept,
                    eula::EulaEvent::Decline => PregameEvent::EulaDecline,
                });
            } else if ok.is_some_and(|ok| n == Notify::Activated(ok)) {
                if let Some((open, _)) = self.login_error.take() {
                    close_live(tree, open);
                }
            } else if let Some(e) = self.second_factor.as_ref().and_then(|d| d.notify(tree, n)) {
                asked.push(match e {
                    second_factor::SecondFactorEvent::Submit => PregameEvent::SecondFactorSubmit,
                    second_factor::SecondFactorEvent::Cancel => PregameEvent::SecondFactorCancel,
                    second_factor::SecondFactorEvent::OpenAccountSite => {
                        PregameEvent::UrlLaunch(login::link_urls::ACCOUNT_SITE)
                    }
                });
            } else if let Some(d) = self.account_create.as_mut()
                && d.owns(n)
            {
                match d.notify(tree, n) {
                    Some(account_create::AccountCreateEvent::Cancel) => {
                        cancel_create = true;
                        asked.push(PregameEvent::AccountCreateClosed);
                    }
                    Some(account_create::AccountCreateEvent::CheckKey) => {
                        asked.push(PregameEvent::AccessKeyCheck);
                    }
                    Some(account_create::AccountCreateEvent::OpenAccountSite) => {
                        asked.push(PregameEvent::UrlLaunch(login::link_urls::ACCOUNT_SITE));
                    }
                    None => {}
                }
            } else if let Built::Login(l) = &self.built
                && n == Notify::Activated(l.links[0])
            {
                open_create = true;
            } else if let Some(d) = self.choose_account.as_mut()
                && d.owns(n)
            {
                if let Some(e) = d.notify(tree, n) {
                    asked.push(match e {
                        choose_account::ChooseAccountEvent::Chosen(index) => {
                            PregameEvent::AccountChosen { index }
                        }
                        choose_account::ChooseAccountEvent::Cancel => {
                            PregameEvent::AccountChooseCancel
                        }
                    });
                }
            } else {
                kept.push(n);
            }
        }
        if cancel_create {
            self.close_account_create(tree);
        }
        if open_create {
            self.show_account_create(tree, forms);
        }
        if close_edit {
            self.close_edit_account(tree);
        }
        if open_box {
            self.open_site_link_box(tree, res);
        }
        if cancel_box {
            self.drop_site_link_box(tree);
            if let Some((d, _)) = self.edit_account.as_mut() {
                d.site_link_ended(tree, forms);
            }
        }
        if open_key_wait {
            self.open_key_wait(tree, res);
        }
        if cancel_key_wait {
            self.drop_key_wait(tree);
        }
        // The success box gone (its OK, or Escape): Edit Account closes.
        if self.close_edit_after_box && self.login_error(tree).is_none() {
            self.close_edit_account(tree);
        }
        if !asked.is_empty() {
            return asked;
        }
        let out = self.built_events(tree, res, kept, forms);
        if out.contains(&PregameEvent::EditAccountClicked) {
            self.show_edit_account(tree, res, forms, &model.roster);
        }
        out
    }

    /// [`Self::screen_events`]' second half: the notifies no dialog took,
    /// as the built screen's events.
    fn built_events(
        &mut self,
        tree: &mut Tree,
        res: &mut Resources,
        mut kept: Vec<Notify>,
        forms: Option<&UiForms>,
    ) -> Vec<PregameEvent> {
        // A MOTD item's click toggles it.
        if let Some(m) = &self.motd {
            kept.retain(|&n| !m.toggle(tree, res, n));
        }
        let notifies = &kept[..];
        match &mut self.built {
            Built::Login(l) => {
                let out = notifies
                    .iter()
                    .filter_map(|n| l.event(n).or_else(|| l.remember_event(tree, n)))
                    .collect();
                // `BtnLogin`'s validity after this input (the credential gate).
                l.refresh(tree);
                out
            }
            Built::CharSelect(cs) => {
                let mut out: Vec<PregameEvent> = notifies
                    .iter()
                    .filter_map(|n| cs.event(tree, res, n))
                    .collect();
                out.extend(cs.poll(tree));
                out
            }
            Built::CreateType(ct) => {
                let out = notifies.iter().filter_map(|n| ct.event(tree, n)).collect();
                ct.poll(tree);
                out
            }
            Built::CharCreate(cc) => {
                let mut out: Vec<PregameEvent> = notifies
                    .iter()
                    .filter_map(|n| cc.event(tree, n, forms))
                    .collect();
                out.extend(cc.poll(tree));
                out
            }
            Built::Play => Vec::new(),
        }
    }

    /// Whether the ring's cards draw their live scene textures or the
    /// placeholder (the default, `false`). Kept across switches: every
    /// character-select build takes it.
    pub fn set_faces_live(&mut self, tree: &mut Tree, live: bool) {
        self.faces_live = live;
        if let Built::CharSelect(cs) = &self.built
            && let Some(ring) = tree.control_mut::<CardRing>(cs.ring)
        {
            ring.set_faces_live(live);
        }
    }

    /// Whether the borderless window's caption buttons
    /// show (`caption_buttons::shown`); the character select's top-right group
    /// keeps clear of them (`CharSelectScreen::set_caption_buttons`). Kept
    /// across switches. The other pregame screens have no frame under them
    /// (their forms: nothing right-locked within the buttons' 20 rows).
    pub fn set_caption_buttons(&mut self, tree: &mut Tree, shown: bool) {
        self.caption_buttons = shown;
        if let Built::CharSelect(cs) = &mut self.built {
            cs.set_caption_buttons(tree, shown);
        }
    }

    /// The roster changed: the character-select screen re-feeds the ring,
    /// the info block and the button states.
    pub fn set_model(&mut self, tree: &mut Tree, model: &PregameModel) {
        if let Built::CharSelect(cs) = &mut self.built {
            cs.set_model(tree, model);
        }
    }
}

/// The full-screen [`BACKDROP`] slot, first child of `frame`, so every UI
/// draw of the screen covers it.
fn add_backdrop(tree: &mut Tree, frame: FrameId) -> FrameId {
    let size = tree.content_size(frame);
    let all = frame_flags::LEFT | frame_flags::RIGHT | frame_flags::TOP | frame_flags::BOTTOM;
    let id = tree.add_anchored(
        frame,
        FrameSpec::new(
            Rect::new(0.0, 0.0, size[0], size[1]),
            Box::new(ViewportFrame::new(BACKDROP, false)),
        ),
        all,
    );
    tree.set_mouse_enabled(id, false);
    // A scene is not UI: Hide UI leaves it drawing.
    tree.set_ui(id, false);
    id
}

#[cfg(test)]
mod tests;
