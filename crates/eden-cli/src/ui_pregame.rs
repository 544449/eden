//! The pregame: the screens (login, character select) on the game frame tree
//! over the pregame 3D backdrop. **The default
//! launch** (it replaced the old egui card grid);
//! `EDEN_UI_PREGAME` only picks the opening screen.
//!
//! ```text
//! [EDEN_UI_PREGAME=1|login|charselect|create] [EDEN_GAME_DAT=<archive>] [EDEN_GAME_EXE=<game exe>] eden-cli
//! EDEN_UI_PREGAME_SHOT=<dir> [EDEN_GAME_DAT=<archive>] eden-cli
//! ```
//!
//! The window is `ui_demo`'s host (keys, IME, clipboard, strings, F5/F6/F7/F8,
//! PgUp/PgDn, Ctrl+Shift+H) with [`PregameContent`] built into the tree. The
//! shot writes `pregame_{login,charselect,delete}_s{-1..4}.png` and a
//! `…_probe.txt` beside each, as `EDEN_UI_SHOT` does for the demo.
//!
//! # The flow: the screens emit events, `flow` decides
//!
//! `eden_ui::game::screens::PregameUi` builds one screen at a time and turns the
//! tree's notifies into `PregameEvent`s; the switch is decided in `flow`.
//!
//! | Event | Does |
//! |---|---|
//! | `LoginClicked` | → character select, fixture roster |
//! | `PlayClicked` | → Play: the backdrop alone and one log line (the slot index) |
//! | `LogoutClicked` | → login (also `Esc` on character select: Logout is its cancel button) |
//! | `SelectionChanged` | the backdrop's character follows the ring |
//! | `SelectionCleared` | an empty card: the backdrop's character is removed |
//! | `DeleteConfirmed` | the offline server deletes the card: the list shrinks and an empty card takes its place |
//! | anything else | nothing |
//!
//! `Esc` on Play returns to character select; a session's Play goes on into
//! the world the shell hosts in the same window (`shell`). **On login it does nothing**, as
//! the client's (re-login), so this mode is closed with the
//! window's close button. The phone's Back closes Eden there
//! ([`back_quits`]).
//!
//! # What this mode never does
//!
//! - **No network.** Assets come only through
//!   `PregameLoader::open_container_then_legacy(None, EDEN_GAME_DAT)`: Eden's
//!   container (read through the dependency table it recorded), the archive
//!   behind it, either alone, and no network arm. **With `EDEN_GAME_DAT` unset
//!   the container is read alone**; with no
//!   container either there is no scene (the placeholder faces, no
//!   backdrop) and never a fall-back to the file service. `main.rs`
//!   opens no runtime and no map chain for this mode.
//! - **No credential leaves `eden-ui`.** The account and password live in the
//!   login screen's edits and die with the screen (a switch removes its
//!   frames). This file never reads them, logs them or keeps them, and reads
//!   no `-email`/`-password`. The probe prints `TextSource` tags only.
//! - **Never reads the archive file id 3** (the saved e-mail and the LOCAL prefs):
//!   the chapter is a demo constant (Ch4, the client default), not the
//!   stored pref. No slot order is persisted.
//! - **Fixture roster only**: `PregameModel::demo()`, synthetic names. Log
//!   lines name a card by index at most, never by name.
//!
//! # The 3D
//!
//! The backdrop is the chapter's scene, decoded through `pregame_scene`'s
//! loaders, rig, field of view and clear colour (the old `EDEN_PREGAME_3D`
//! window's, kept when that window was removed), held as UI viewport
//! scene [`BACKDROP`](eden_ui::game::screens::BACKDROP): each
//! screen's full-screen `ViewportFrame` puts it first in paint order. On
//! login it stands **without** a character; on character select and Play the
//! selected card's character stands in it. The ring's card faces are 128²
//! render targets (`CardThumbnails`, `ui-viewport`), keyed by
//! `viewport::card_scene`.
//!
//! The camera is the client's pregame orbit camera
//! (Ch4 has no environment camera): on login offset `(-50, 75)`, yaw
//! orbiting at 0.01 rad/s; on character select pitch 0.019, offset
//! `(0, 35)`, yaw 0; distance 100 and 75° in both, every channel on a 1 s
//! critically damped spring, so a switch glides. The anchor, and where the
//! character stands, is the chapter's character placement (action point
//! `0x8ebf`, `PregameLoader::character_placement`). **Pending**: the
//! character-select height fit to the character; and Ch1 (not the demo's
//! chapter, [`DEMO_CHAPTER_PREF`]): its placement (an animated sequence; Eden
//! anchors on the character's feet there) and its login view, the
//! environment's director camera, which Eden does not model: it orbits there
//! too.
//!
//! Eden-original; no reference-project provenance.

#[cfg(test)]
use crate::game_tables::card_frame_mesh_from;
pub(crate) use crate::game_tables::{FileState, exe_tables, start_exe_tables};
use crate::game_tables::{end_exe_tables, start_exe_tables_from};
pub(crate) use crate::run_env::PREGAME_SHOT_ENV;
use std::process::ExitCode;

#[cfg(test)]
use eden_client::ui_card_mesh::CardFrameMesh;
use eden_client::ui_forms::UiForms;
use eden_client::ui_strings::{Language, StringKey};
use eden_client::{CharacterCard, CharacterName};
use eden_render::RenderError;
use eden_render::ui_viewport::UiViewports;
use eden_ui::game::GameSceneTexture;
use eden_ui::game::card_ring::CardRing;
use eden_ui::game::screens::char_create;
use eden_ui::game::screens::char_create::cards::ArtCards;
use eden_ui::game::screens::char_select::{NameGuard, SortOrder};
use eden_ui::game::screens::{PregameEvent, PregameModel, PregameUi, Screen};
use eden_ui::game::viewport::card_index;
use eden_ui::game::{DrawList, GameInput, Notify, Rect, Resources, Tree};

use crate::pregame_scene::chapter_clear_colour;
use crate::ui_demo::{Content, PhoneBack, ViewportFrameInput, WindowSpec, run_game_window};
use crate::ui_flow::{self, FlowCommand, FlowMode, FlowRefusal};
use crate::ui_viewport_scene::CardThumbnails;
use backdrop::{Backdrop, CreateLook, create_doll_card, create_slot_card};
use camera::{CameraMode, PregameMouse};
pub(crate) use eden_base::flow_mode::mock_flow;
use eden_client::session::flow::GameJoin;
use eden_ui::game::screens::loading::LoadingProgress;
use session::SessionScreens;
use shot::{SHOT_DOWNLOAD, SHOT_PAGES, SHOT_SERVER, SHOT_STEMS, STILL_SETTLE, ShotPage};

/// Opens the window: `1` or `login` at the login screen, `charselect` at
/// character select.
pub(crate) const PREGAME_ENV: &str = "EDEN_UI_PREGAME";

/// The offline creation outcome: unset or `ok` creates; a number rejects
/// with that code (25, 29, 31). Synthetic.
const CREATE_OUTCOME_ENV: &str = "EDEN_UI_CREATE_OUTCOME";
/// `EDEN_PREGAME_CHAPTER=1..4` (dev): the chapter the backdrop draws,
/// over the stored `PregameScene` pref, so a headless shot can pick it.
const CHAPTER_ENV: &str = "EDEN_PREGAME_CHAPTER";

/// [`CHAPTER_ENV`]'s pref value: chapter `1..=4` as `PregameScene` `0..=3`;
/// `None` (the stored pref) for anything else.
fn chapter_override(value: Option<&str>) -> Option<u32> {
    let chapter: u32 = value?.trim().parse().ok()?;
    (1..=4)
        .contains(&chapter)
        .then(|| chapter.saturating_sub(1))
}
/// `EDEN_PREGAME_DIRECTOR=1` (dev, off by default): Chapter 1's login
/// draws through its director camera (`eden_client::scene::camera`) instead of
/// the orbit.
const DIRECTOR_ENV: &str = "EDEN_PREGAME_DIRECTOR";

/// The Options' presses the screens play: each favor sound "Play" is
/// `file`, when set (`FavorTracker` plays its file id the same way).
fn favor_previews(pressed: Vec<eden_ui::game::options::pages::Action>, file: u32) -> Vec<u32> {
    use eden_ui::game::options::pages::Action;
    pressed
        .into_iter()
        .filter(|&a| a == Action::FavorSoundPlay && file != 0)
        .map(|_| file)
        .collect()
}

/// Whether [`DIRECTOR_ENV`] turns the director camera on: exactly `1`.
fn director_on(value: Option<&str>) -> bool {
    value.is_some_and(|v| v.trim() == "1")
}
/// A shot's login logo row (0..=7; unset or bad: 0). Read
/// only with [`PREGAME_SHOT_ENV`]; a live run takes `EdenLoginLogo`.
const LOGO_SHOT_ENV: &str = "EDEN_UI_PREGAME_LOGO";
/// The UI texture id the backdrop's offscreen slot is sampled
/// under. Bit 61: apart from egui's managed ids, the game layer's (bit 63) and
/// the in-game shot's backdrop (bit 62).
const BACKDROP_TEXTURE: eden_render::UiTextureId = eden_render::UiTextureId(1 << 61);
/// The aspect the scene effects' clock is handed (`PropClock::animate` culls
/// only posed props with it, and the pregame has none).
const EFFECTS_ASPECT: f32 = 16.0 / 9.0;
/// The pregame layout file's name in Eden's local data directory
/// (`crate::launcher::profile`; its own file, apart from the demo's).
/// Neither login field is ever written to it.
const LAYOUT_FILE: &str = "eden-ui-pregame-layout.txt";
/// The archive the backdrop is decoded from.
const GAME_DAT_ENV: &str = "EDEN_GAME_DAT";

/// The demo's `PregameScene`: `3`, Chapter 4, the client's default.
/// Its character stands at the placement (action
/// point `0x8ebf`, ~17,500 units above the origin) and it has no environment
/// camera, so the orbit camera is the client's. Ch1 (`0`) would need its
/// director camera and its placement. The scene drawn is the Options window's
/// `PregameScene` (General → "Pregame Scene:", [`PregameContent::chapter_pref`]),
/// read when the backdrop loads; this is its LOCAL default, which the shots and
/// tests use.
const DEMO_CHAPTER_PREF: u32 = 3;

/// The delete dialog's typed-name compare: `eden-client`'s, and
/// never any other function.
const DELETE_GUARD: NameGuard = CharacterName::matches_typed;

/// The screen `EDEN_UI_PREGAME`'s value asks for; `None` for any other value
/// (the pregame then opens on login).
pub(crate) fn requested(value: &std::ffi::OsStr) -> Option<Screen> {
    match value.to_str()? {
        "1" | "login" => Some(Screen::Login),
        "charselect" => Some(Screen::CharSelect),
        "create" => Some(Screen::CreateType),
        _ => None,
    }
}

/// What `EDEN_FLOW` asks of this build. A headless shot never runs a session
/// flow (nothing from a shot may reach Play's world, which needs the shell's
/// window).
pub(crate) fn flow_request(
    shot: bool,
    value: Option<&std::ffi::OsStr>,
) -> Option<Result<FlowMode, FlowRefusal>> {
    if shot {
        return None;
    }
    ui_flow::requested(value)
}

/// A selection a switch applies instead of card 0.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Selection {
    /// This roster slot.
    Card(usize),
    /// No card (a held name that is gone, `session::reselect`).
    Nothing,
}

impl From<Option<usize>> for Selection {
    fn from(slot: Option<usize>) -> Self {
        slot.map_or(Self::Nothing, Self::Card)
    }
}

/// What the account chooser does after the input.
enum Chooser {
    /// Opens with these game accounts, in the portal's order.
    Open(Vec<eden_client::session::flow::AccountAlias>),
    /// Closes; the `Login` dialog comes back.
    Close,
}

/// The pregame screens over the backdrop: the shell's half of the flow.
#[allow(
    clippy::struct_excessive_bools,
    reason = "independent pregame switches"
)]
pub(crate) struct PregameContent {
    /// Where a login link's URL goes (the OS browser;
    /// a stand-in in tests).
    urls: Box<dyn url_launch::UrlLaunch>,
    ui: PregameUi,
    model: PregameModel,
    /// A switch an event asked for, applied after the input
    /// ([`Content::after_input`]).
    next: Option<Screen>,
    /// The shot page the next switch builds: a still picture (the ring's
    /// flip-in intro ended at once; the shot's frames carry no time), its
    /// delete dialog open or not. `None` in the window.
    page: Option<ShotPage>,
    /// The forms file, kept for every rebuild and re-placement (fileId 96337).
    forms: Option<UiForms>,
    /// The roster slot the ring selected (UI state); `None` once an
    /// empty card is picked. The ring starts at 0 on every build.
    selected: Option<usize>,
    /// The backdrop, once loaded into the viewports.
    backdrop: Option<Backdrop>,
    /// The character-select card faces (`ui-viewport`).
    thumbnails: CardThumbnails,
    /// The ring's faces were switched to their render targets.
    faces_live: bool,
    /// Every card face the ring asked for last frame is there.
    faces_ready: bool,
    /// A dropped pack's toast, and the phone's first Back's.
    pack_toast: crate::options::lists::PackToast,
    /// The phone's two Backs that end Eden from the login screen.
    back_twice: crate::launcher::back::BackTwice,
    /// Put the camera at rest in the current mode at the next frame (the
    /// first frame, and every shot page).
    snap_camera: bool,
    /// A shot is running (set by the first shot page): card faces are waited
    /// for, so every still has them. The window never waits.
    shooting: bool,
    /// The shot page draws the caption buttons
    /// ([`ShotPage::caption`]; the window's come from the scene).
    shot_caption: bool,
    /// The shot's clicks so far ([`Self::press`]).
    presses: u32,
    /// A confirmed delete's roster slot, applied after the input
    /// ([`Self::apply_delete`]).
    deleting: Option<usize>,
    /// The creation screen's scene camera mode (`PregameEvent::PreviewCamera`);
    /// 0 on the type picker.
    create_camera: u8,
    /// The creation preview's look (`PregameEvent::PreviewAppearance`): the
    /// create-slot character the backdrop stands while `Doll` shows.
    create_look: Option<CreateLook>,
    /// The creation dolls' targets (mechanism B from
    /// `char_create::CREATE_SCENE_BASE`): the Sex cards and the expanded
    /// picker's faces, each a starter-clothed look, cached by look.
    create_dolls: create_dolls::CreateDolls,
    /// A `CreateRequested` to answer after the input ([`Self::apply_create`]).
    creating: Option<(u32, u8)>,
    /// Edit Account asked for its site link (this request number) with no
    /// session: answered after the input as a request that was never sent.
    site_link_offline: Option<u32>,
    /// Edit Account's key send with no session (`true` the add): told as not
    /// sent after the input.
    key_offline: Option<bool>,
    /// What the next switch selects instead of card 0: the card a create
    /// just added ([`Self::apply_create`]), or the card found by name
    /// (`session::reselect`).
    select_after_build: Option<Selection>,
    /// The empty roster's character select has opened creation once.
    auto_created: bool,
    /// The account typed at Log In, until the login succeeds or fails
    /// ([`Self::login_succeeded`]). Content: never logged.
    login_account: Option<Vec<u16>>,
    /// A failure's error box for the login screen (`login_error::text`),
    /// opened after the input, once the login screen is up.
    login_error: Option<StringKey>,
    /// The second-factor dialog to open (`Some(Some(auth
    /// type))`) or close (`Some(None)`) after the input.
    #[allow(clippy::option_option, reason = "not asked / no code / a code")]
    second_factor: Option<Option<u32>>,
    /// The EULA dialog to open (`Some(Some(row))`) or
    /// close (`Some(None)`) after the input.
    #[allow(clippy::option_option, reason = "not asked / close / open")]
    eula: Option<Option<eden_client::eula::Eula>>,
    /// The forced rename to open for a roster card
    /// (`Some(Some(slot))`) or close (`Some(None)`) after the input.
    #[allow(clippy::option_option, reason = "not asked / close / open")]
    rename_dialog: Option<Option<(usize, bool)>>,
    /// The validation dialog to open
    /// (`Some(true)`) or close (`Some(false)`) after the input.
    validation: Option<bool>,
    /// The reconnect prompt to open (`Some(true)`,
    /// kept until character select shows it) or close (`Some(false)`).
    reconnect_offer: Option<bool>,
    /// The timed prompt's start (its
    /// countdown runs from it); `None` for the untimed one.
    reconnect_timed: Option<std::time::Instant>,
    /// A refused rename brings the dialog's buttons back.
    rename_refused: bool,
    /// The account chooser to open or close after the input.
    choose_account: Option<Chooser>,
    /// The client has a location (the auth user-location message,
    /// the auth link's `AtoC 1`), so the login screen's MOTD lists its items.
    /// Never cleared, as the client's flag is not. Assumed: set at the first
    /// login success, which `AtoC 1` precedes on the same link.
    motd_location: bool,
    /// A session's Play of this slot: its loading screen opens after the
    /// switch to the Play screen (`begin_play_loading`).
    play_loading: Option<usize>,
    /// `EDEN_FLOW`: the session flow the screens drive instead of the
    /// fixture roster and the offline server (`ui_flow`).
    flow: Option<SessionScreens>,
    /// The map-change loading screen (`loading`), from a session's join.
    loading: loading::LoadingHost,
    /// The pregame Options dialog (`crate::options`): the
    /// login screen's `OptionsBtn` and F11 open it.
    options: crate::options::OptionsHost,
    /// The Options' "Export settings..." picker (`crate::share_host`).
    share: crate::share_host::ShareHost,
    /// The `PregameScene` the backdrop was loaded with (its clear colour).
    chapter_drawn: u32,
    /// GWToolbox's Obfuscator on the character select, while
    /// on (`eden_client::qol::hide_names`).
    hide_names: Option<eden_client::qol::hide_names::HideNames>,
    /// The `StatusOverride` pick as the last input left it
    /// (`online_status`), what a Play sends.
    picked_status: u32,
    /// The scene's `DnStat` light (`[UiPregame] DnStat`):
    /// no game server here, so no light and no address, the tip the frame
    /// rate alone.
    net_status: crate::world_ui::hud::qol_net_status::NetStatusHost,
    /// The saved password: the OS store's worker and what is kept of it
    /// between Log In and the sign-in's end (`credentials`).
    credentials: credentials::CredentialHost,
    /// Eden's bug report over the login screen.
    bug: bug::BugHost,
}

impl PregameContent {
    /// [`ui_demo::Build`](crate::ui_demo::Build) for the pregame over the
    /// fixture roster, at the screen `EDEN_UI_PREGAME` names (login by
    /// default). A session flow is the shell's ([`run_ui_pregame`]).
    pub(crate) fn build(
        tree: &mut Tree,
        res: &mut Resources,
        forms: Option<UiForms>,
    ) -> Box<dyn Content> {
        let start = std::env::var_os(PREGAME_ENV)
            .as_deref()
            .and_then(requested)
            .unwrap_or(Screen::Login);
        Box::new(Self::new(tree, res, forms, start))
    }

    fn new(tree: &mut Tree, res: &mut Resources, forms: Option<UiForms>, start: Screen) -> Self {
        let mut model = PregameModel::demo();
        (model.missions, model.card_frame) = exe_tables();
        Self::with_model(tree, res, forms, start, model)
    }

    /// [`Self::new`] on a model already read.
    fn with_model(
        tree: &mut Tree,
        res: &mut Resources,
        forms: Option<UiForms>,
        start: Screen,
        mut model: PregameModel,
    ) -> Self {
        let options = crate::options::OptionsHost::load();
        model.mobile = options.prefs().flag(eden_client::options::flag::MOBILE_HUD);
        let ui = PregameUi::new(tree, res, forms.as_ref(), start, &model, DELETE_GUARD);
        let mut content = Self {
            urls: Box::new(url_launch::OsBrowser),
            ui,
            model,
            next: None,
            page: None,
            forms,
            selected: Some(0),
            backdrop: None,
            // The client's card art under each face (the character card's background).
            thumbnails: CardThumbnails::with_art(res),
            faces_live: false,
            faces_ready: false,
            pack_toast: crate::options::lists::PackToast::default(),
            back_twice: crate::launcher::back::BackTwice::default(),
            snap_camera: true,
            shooting: false,
            shot_caption: false,
            presses: 0,
            deleting: None,
            create_camera: 0,
            create_look: None,
            create_dolls: create_dolls::CreateDolls::with_art(res),
            creating: None,
            site_link_offline: None,
            key_offline: None,
            select_after_build: None,
            auto_created: false,
            login_account: None,
            login_error: None,
            second_factor: None,
            eula: None,
            rename_dialog: None,
            validation: None,
            reconnect_offer: None,
            reconnect_timed: None,
            rename_refused: false,
            choose_account: None,
            motd_location: false,
            play_loading: None,
            flow: None,
            loading: loading::LoadingHost::default(),
            options,
            share: crate::share_host::ShareHost::default(),
            chapter_drawn: DEMO_CHAPTER_PREF,
            hide_names: None,
            picked_status: u32::from(eden_client::friends::status::ONLINE),
            net_status: crate::world_ui::hud::qol_net_status::NetStatusHost::default(),
            credentials: credentials::CredentialHost::new(credentials::system_store()),
            bug: bug::BugHost::default(),
        };
        content.loading.mobile = content.model.mobile;
        content.built(tree, res);
        content
    }

    /// The scene the backdrop draws: the Options window's `PregameScene`
    /// ([`DEMO_CHAPTER_PREF`] unless the user or the imported
    /// prefs chose another). A change takes effect when the backdrop next
    /// loads.
    fn chapter_pref(&self) -> u32 {
        use eden_client::options::{PrefId, value};
        chapter_override(std::env::var(CHAPTER_ENV).ok().as_deref()).unwrap_or_else(|| {
            self.options
                .prefs()
                .get(PrefId::Value(value::PREGAME_SCENE))
        })
    }

    /// A login screen just built takes its check boxes from the remember-account
    /// and remember-password flags and, with the first, the remembered account
    /// (`LoginScreen::restore`). A shot shows neither: no personal data in
    /// a picture.
    fn restore_login(&mut self, tree: &mut Tree) {
        use eden_client::options::{EdenPref, PrefId, flag};
        let Some(login) = self.ui.login().copied() else {
            return;
        };
        let shot = std::env::var_os(PREGAME_SHOT_ENV).is_some();
        // The saved logo row.
        let logo = if shot {
            std::env::var(LOGO_SHOT_ENV)
                .ok()
                .and_then(|v| v.trim().parse().ok())
                .unwrap_or_default()
        } else {
            self.options.pref(PrefId::Eden(EdenPref::LoginLogo))
        };
        login.set_logo(tree, logo);
        if shot {
            return;
        }
        let remember = self.options.pref(PrefId::Flag(flag::EMAIL_ADDRESS)) != 0;
        let remember_pass = self.options.pref(PrefId::Flag(flag::SAVE_PASSWORD)) != 0;
        // `-email` presets the account first (its order against the remembered account is assumed).
        let account = match COMMAND_LINE_ACCOUNT.get().and_then(Option::as_ref) {
            Some(account) => account.clone(),
            None if remember => self.options.remembered_account(),
            None => Vec::new(),
        };
        login.restore(tree, remember, remember_pass, &account);
        self.restore_password(tree, login, remember_pass);
        // The account-create screen's preset.
        self.ui
            .set_remembered_account(self.options.remembered_account());
    }

    /// The saved password at the login screen's build. The remember-password
    /// box is offered only where the platform keeps credentials: gone where
    /// the worker said none, hidden until it has answered. With
    /// remember-password on, the password edit stands disabled and empty until
    /// the saved credential's answer, fetched once storage is known
    /// ([`Self::credentials_frame`]).
    fn restore_password(
        &mut self,
        tree: &mut Tree,
        login: eden_ui::game::screens::login::LoginScreen,
        remember_pass: bool,
    ) {
        let storage = self.credentials.storage();
        match storage {
            Some(false) => {
                login.drop_remember_pass(tree);
                return;
            }
            None => tree.set_visible(login.remember_pass, false),
            Some(true) => {}
        }
        if remember_pass {
            login.wait_for_stored_password(tree);
            if storage == Some(true) {
                self.credentials.request_read();
            }
        }
    }

    /// Each frame: the worker's answers. Storage answered: the box is shown
    /// (and an awaited saved password fetched) or dropped (and the password
    /// edit given back). A read answered: the password edit is enabled in
    /// every case; a saved password is held, and the edit shows the mask,
    /// only when its account is not empty and equals the account edit's text
    /// (ASCII case aside) and the password is not empty. With the screen gone,
    /// or the edit given back while the read still waits (the box unticked),
    /// nothing is held and the read (a keyring's prompt) is called off.
    fn credentials_frame(&mut self, tree: &mut Tree) {
        use credentials::Polled;
        let login = self.ui.login().copied();
        while let Some(answer) = self.credentials.poll() {
            let Some(login) = login else {
                continue;
            };
            match answer {
                Polled::Storage(true) => {
                    tree.set_visible(login.remember_pass, true);
                    if login.waits_for_stored_password(tree) {
                        self.credentials.request_read();
                    }
                }
                Polled::Storage(false) => {
                    login.drop_remember_pass(tree);
                    if login.waits_for_stored_password(tree) {
                        login.show_stored_password(tree, false);
                    }
                }
                Polled::Read(read) => {
                    if !login.waits_for_stored_password(tree) {
                        continue;
                    }
                    let typed = login
                        .account_units(tree)
                        .map_or_default(|units| String::from_utf16_lossy(&units));
                    let held = read.filter(|c| {
                        !c.account.is_empty()
                            && c.account.eq_ignore_ascii_case(&typed)
                            && credentials::copy_password(&c.password).is_some()
                    });
                    login.show_stored_password(tree, held.is_some());
                    self.credentials.stored = held;
                }
            }
        }
        match login {
            None => {
                self.credentials.stored = None;
                self.credentials.cancel_read();
            }
            Some(login) if !login.waits_for_stored_password(tree) => {
                self.credentials.cancel_read();
            }
            Some(_) => {}
        }
    }

    /// The login screen shows the saved row (the Options slider's change too).
    /// A shot keeps its own row.
    fn sync_logo(&self, tree: &mut Tree) {
        use eden_client::options::{EdenPref, PrefId};
        let Some(login) = self.ui.login().copied() else {
            return;
        };
        if std::env::var_os(PREGAME_SHOT_ENV).is_some() {
            return;
        }
        let saved = self.options.pref(PrefId::Eden(EdenPref::LoginLogo));
        if login.logo_row(tree) != eden_ui::game::screens::login::logo_row(saved) {
            login.set_logo(tree, saved);
        }
    }

    /// At a login's success: the remembered account is the one typed, or nothing
    /// without remember-account (`OptionsHost::remember_account`). What the
    /// territory pick writes, the territory then the language preference, saved
    /// to the account as the client does. A pair outside that domain is refused
    /// whole. Play reads the two live ([`Self::district_prefs`]).
    fn set_district_prefs(&mut self, territory: u32, language: u32) {
        use eden_client::options::{PrefId, save, value};
        let territory_id = PrefId::Value(value::DISTRICT_LAST_TERRITORY);
        let language_id = PrefId::Value(value::DISTRICT_LAST_LANGUAGE);
        let admits = |id, v| save::range(id).is_some_and(|r| r.range.admits(v));
        if !(admits(territory_id, territory) && admits(language_id, language)) {
            tracing::warn!(
                territory,
                language,
                "pregame ui: territory pick out of domain; refused"
            );
            return;
        }
        self.options.set_pref(territory_id, territory);
        self.options.set_pref(language_id, language);
        self.model.district_territory = territory;
    }

    /// The territory and language preferences as the model holds
    /// them now (a pick, Eden's file, else the login's blob; 0 unset), what
    /// Play's district reads.
    fn district_prefs(&self) -> (u32, u32) {
        district_prefs(&self.options)
    }

    pub(super) fn login_succeeded(&mut self) {
        self.motd_location = true;
        if let Some(account) = self.login_account.take() {
            self.options.remember_account(&account);
        }
    }

    /// Each frame: the Obfuscator follows its switches (a
    /// change reshuffles, as GWToolbox's `Reset`); the character select
    /// shows its names.
    fn hide_names_frame(&mut self, tree: &mut Tree) {
        use eden_client::qol::QolPrefs;
        use eden_client::qol::hide_names::HideNames;
        let prefs = QolPrefs::from_prefs(self.options.prefs()).hide_names;
        let own_name = self.options.lists().hide_names_own().to_owned();
        let own: Vec<u16> = own_name.encode_utf16().collect();
        let want = prefs.enabled.then_some(prefs);
        if want != self.hide_names.as_ref().map(HideNames::prefs)
            || self
                .hide_names
                .as_ref()
                .is_some_and(|h| h.own_name() != own)
        {
            let seed = eden_client::player_stats::filetime_now();
            self.hide_names = want.map(|p| HideNames::new(p, seed).with_own_name(&own_name));
        }
        if let Some(screen) = self.ui.char_select_mut() {
            screen.set_hidden_names(tree, self.hide_names.as_mut());
        }
    }

    /// After a build (`PregameUi` has placed it measured): the ring is on
    /// [`Self::selected`] (0 on a fresh build, kept onto Play and on the way
    /// back from it, the new card after a create), a shot's ring has its intro
    /// finished and the shot's delete page opens its dialog, its prompt
    /// measured as the `CharDelete` click does (the stand-in size until the
    /// string has landed: a cold run's first level). A shot's empty page
    /// snaps the view onto the last character and presses the first empty
    /// card beside it, as the player does (a programmatic select of an empty
    /// card clears instead). The card faces (`viewport::card_scene`)
    /// are the screen's own.
    #[allow(
        clippy::too_many_lines,
        reason = "one built screen's shot-page steps in order, each a line or two"
    )]
    fn built(&mut self, tree: &mut Tree, res: &mut Resources) {
        self.restore_login(tree);
        // GWToolbox's `OverrideDefaultOnlineStatus`.
        self.status_built(tree);
        let cards = self.model.roster.characters().len();
        let page = self.page.take();
        if let Some(p) = page {
            self.shot_caption = p.caption;
            self.ui.set_caption_buttons(tree, p.caption);
        }
        let selected = self.selected;
        let mut press = None;
        if let Some(screen) = self.ui.char_select_mut() {
            // Both Create buttons stay as the screen sets them: a live session
            // creates through the flow, the offline (mock) one through the
            // offline screens ([`mock_flow`]).
            if selected != screen.selected() {
                screen.select(tree, selected);
            }
            if let Some(p) = page.filter(|p| p.sort != SortOrder::None) {
                screen.set_sort(tree, p.sort);
            }
            // A still is the screen at rest: the
            // create fade-in done (and the page's own press reaches it).
            if page.is_some() {
                screen.finish_fade(tree);
            }
            let frame = tree.abs_rect(screen.ring);
            if let Some(p) = page
                && let Some(ring) = tree.control_mut::<CardRing>(screen.ring)
            {
                // A still: the selection's scroll snapped, not glided.
                let snap = if p.empty_pressed {
                    cards
                        .checked_sub(1)
                        .and_then(|last| ring.order().get(last).copied())
                } else {
                    selected
                };
                if let Some(card) = snap {
                    ring.select(card, false);
                }
                ring.finish_intro();
                // The empty card's face, found by its slot, never a fixed
                // point; a card edge-on (no width) is missed.
                press = frame
                    .filter(|_| p.empty_pressed)
                    .and_then(|frame| {
                        ring.places(frame)
                            .into_iter()
                            .find(|c| c.index == cards && c.face.w > 1.0)
                    })
                    .map(|c| (c.index, c.face));
            }
            if page.is_some_and(|p| p.delete_open) && cards > 0 {
                screen.open_delete_measured(tree, res, 0);
            }
        }
        if let Some((card, face)) = press {
            self.press(tree, res, card, face);
        }
        self.built_create(tree, page);
        if let Some(percent) = page.and_then(|p| p.loading) {
            let download = page.is_some_and(|p| p.loading_download);
            self.shot_loading(tree, res, percent, download);
        }
        if let Some(error) = page.and_then(|p| p.login_error) {
            let text = eden_ui::game::screens::login::login_error_text(error);
            self.ui.show_login_error(tree, res, text);
        }
        if let Some(auth_type) = page.and_then(|p| p.second_factor) {
            self.ui.show_second_factor(tree, res, auth_type);
        }
        if page.is_some_and(|p| p.bug_report) {
            self.bug.open_shot(tree, res);
        }
        if page.is_some_and(|p| p.account_create) {
            self.ui.show_account_create(tree, self.forms.as_ref());
        }
        if page.is_some_and(|p| p.account_create_key) {
            self.ui.account_create_key_page(tree);
        }
        if page.is_some_and(|p| p.account_create_email) {
            self.ui.account_create_email_page(tree);
        }
        if page.is_some_and(|p| p.account_create_errors) {
            self.ui.account_create_email_errors(tree);
        }
        if page.is_some_and(|p| p.edit_account) {
            let account = shot::shot_account();
            self.ui
                .show_edit_account(tree, res, self.forms.as_ref(), &account);
        }
        if page.is_some_and(|p| p.edit_account_content) {
            self.ui.edit_account_content(tree, res, self.forms.as_ref());
        }
        if page.is_some_and(|p| p.edit_account_key) {
            self.ui
                .edit_account_key_page(tree, res, self.forms.as_ref());
        }
        // Every character-select build asks the server for the promotion bits,
        // as the client does (`CtoA 53`).
        if let Some(flow) = self.flow.as_ref()
            && self.ui.char_select().is_some()
        {
            flow.link.send(FlowCommand::CharSelectShown);
        }
        // A still shows the screen at rest: its fades and springs done,
        // after every input notify was decided (the client's order).
        // The MOTD page too (its fade in, 0.25 s).
        let motd = page.is_some_and(|p| p.motd);
        if page.is_some() && (self.ui.char_select().is_some() || motd) {
            let ticked = tree.advance(STILL_SETTLE);
            self.feed(tree, res, &ticked);
        }
        self.follow_screen();
    }

    /// Texture packs dropped on the pregame window, installed at the top of the
    /// pack list as the game window's drop does (`OptionsHost::install_mods`);
    /// each one reported (the pregame has no chat). The last file's line (the
    /// game's chat line, `crate::options::lists::drop_line`) as the window's
    /// toast.
    pub(crate) fn files_dropped(
        &mut self,
        tree: &mut Tree,
        paths: &[std::path::PathBuf],
        language: eden_client::ui_strings::Language,
    ) {
        let refused = self.options.install_mods(tree, paths);
        for path in paths.iter().filter(|p| !refused.contains(p)) {
            crate::report(&format_args!(
                "mods: {} installed at the top of the list",
                path.display()
            ));
        }
        if let Some(path) = paths.last() {
            let line = crate::options::lists::drop_line(language, path, &refused);
            self.pack_toast.show(tree, &line);
        }
    }

    /// The phone's Back at `now` on the bare login screen: the first press
    /// shows its text, the second in time ends Eden.
    fn back_exit(
        &mut self,
        tree: &mut Tree,
        res: &mut Resources,
        now: std::time::Instant,
    ) -> PhoneBack {
        use crate::launcher::back::{AGAIN_WITHIN, again_text};
        if self.back_twice.press(now) {
            return PhoneBack::Exit;
        }
        let line = again_text(res.strings().language());
        self.pack_toast
            .show_for(tree, &line, AGAIN_WITHIN.as_secs_f32());
        PhoneBack::Asked
    }

    fn begin_play_loading(&mut self, tree: &mut Tree, res: &mut Resources, slot: usize) {
        let map_id = self
            .model
            .roster
            .characters()
            .get(slot)
            .map_or(0, |c| u32::from(c.last_outpost));
        let join = GameJoin {
            map_id,
            mission_map: None,
            server: None,
            territory: None,
            prebuilt: false,
        };
        let spec = loading::spec_for(join, &self.model.missions);
        let forms = self.forms.as_ref();
        self.loading
            .begin(tree, res, forms, &spec, LoadingProgress::CONNECTING);
    }

    /// The loading page's still: the screen for the fixture roster's first
    /// character's outpost, [`SHOT_SERVER`] in the corner and Eden's map load
    /// at `percent`, or (`download`) the download track's [`SHOT_DOWNLOAD`].
    /// No session: the join is the shot's own.
    fn shot_loading(&mut self, tree: &mut Tree, res: &mut Resources, percent: u8, download: bool) {
        let map_id = self
            .model
            .roster
            .characters()
            .first()
            .map_or(0, |c| u32::from(c.last_outpost));
        let join = GameJoin {
            map_id,
            mission_map: None,
            server: Some(SHOT_SERVER),
            territory: None,
            prebuilt: false,
        };
        let spec = loading::spec_for(join, &self.model.missions);
        let [done, waiting, bytes, rate] = SHOT_DOWNLOAD.1;
        let still = if download {
            LoadingProgress::download(done, waiting, bytes, rate)
        } else {
            LoadingProgress {
                percent,
                ..LoadingProgress::map_load(0.0)
            }
        };
        let forms = self.forms.as_ref();
        self.loading.begin(tree, res, forms, &spec, still);
    }

    /// After a creation build: the camera takes the screen's mode (0 on the
    /// type picker); a shot's picker has its cards upright at once, and a
    /// shot's creation page steps to its state (the camera follows).
    fn built_create(&mut self, tree: &mut Tree, page: Option<ShotPage>) {
        if let Some(picker) = self.ui.create_type() {
            self.create_camera = 0;
            if page.is_some()
                && let Some(cards) = tree.control_mut::<ArtCards>(picker.cards)
            {
                cards.select_mut().finish_intro();
            }
        }
        let forms = self.forms.as_ref();
        let Some(screen) = self.ui.char_create_mut() else {
            return;
        };
        if let Some(state) = page.and_then(|p| p.create_state) {
            let _ = screen.set_state(tree, forms, state);
            screen.finish_intros(tree);
        }
        self.create_camera = screen.camera_mode();
    }

    /// One click (a single press, never a double click) on card `card` at
    /// the centre of `rect` (absolute frame units) through the tree's input,
    /// the pointer then gone, its notifies decided at once. The shot's only
    /// press: never on the login screen.
    fn press(&mut self, tree: &mut Tree, res: &mut Resources, card: usize, rect: Rect) {
        tracing::info!(card, "pregame ui: the shot presses an empty card");
        self.presses = self.presses.saturating_add(1);
        let d = tree.scale().to_device(rect);
        let pos = [d.x + d.w * 0.5, d.y + d.h * 0.5];
        let mut notifies = tree.input(GameInput::PointerMoved(pos));
        for pressed in [true, false] {
            notifies.extend(tree.input(GameInput::PointerButton {
                pos,
                primary: true,
                pressed,
            }));
        }
        notifies.extend(tree.input(GameInput::PointerLeft));
        self.feed(tree, res, &notifies);
    }

    /// The events `notifies` raise, decided in order.
    fn feed(&mut self, tree: &mut Tree, res: &mut Resources, notifies: &[Notify]) {
        // The list as the player left it, before a Play.
        self.picked_status = self.status_pick(tree);
        // A held saved password is forgotten, and the mask goes, when the
        // player changes the account or password text or unticks a remember
        // box (unticking "remember account" unticks the password's too).
        if let Some(login) = self.ui.login().copied()
            && self.credentials.stored.is_some()
            && notifies.iter().any(|n| {
                login.typed_in(n)
                    || matches!(*n, Notify::CheckedOff(id)
                        if id == login.remember || id == login.remember_pass)
            })
        {
            self.credentials.stored = None;
            login.forget_shown_password(tree);
        }
        for event in self
            .ui
            .events(tree, res, notifies, &self.model, self.forms.as_ref())
        {
            // The account a successful login remembers.
            if event == PregameEvent::LoginClicked {
                self.login_account = self
                    .ui
                    .login()
                    .copied()
                    .and_then(|login| login.account_units(tree));
            }
            self.decide(event);
        }
    }

    /// The card the backdrop should stand: the selected one off the login
    /// screen (none with an empty card picked), none on it.
    fn wanted_character(&self) -> Option<usize> {
        match self.ui.screen() {
            // Creation: no character stands. Pending: the create slot's preview.
            Screen::Login | Screen::CreateType | Screen::CharCreate => None,
            // A session's Play is under the loading screen: nobody stands
            // (`begin_play_loading`).
            Screen::Play if self.flow.is_some() => None,
            // Edit Account: nobody stands until it closes.
            Screen::CharSelect if self.ui.edit_account().is_some() => None,
            Screen::CharSelect | Screen::Play => self.selected,
        }
    }

    /// The create-slot character to stand: the creation look, while the
    /// creation screen shows `Doll`. It wears the
    /// client's starter clothing of its chapter, dyed with the starter dye.
    /// A stand-in: client starter clothing, not the server's creation items. No
    /// name: the card's name is empty.
    fn preview_card(&self) -> Option<CharacterCard> {
        let look = self.create_look?;
        if !self
            .ui
            .char_create()
            .is_some_and(eden_ui::game::screens::char_create::CharCreateScreen::shows_doll)
        {
            return None;
        }
        Some(create_slot_card(look))
    }

    /// The camera mode for the screen that is up.
    fn camera_mode(&self) -> CameraMode {
        match self.ui.screen() {
            Screen::Login => CameraMode::Login,
            Screen::CharSelect | Screen::Play => CameraMode::CharSelect,
            Screen::CreateType | Screen::CharCreate => CameraMode::create(self.create_camera),
        }
    }
}

impl Content for PregameContent {
    fn on_notify(&mut self, tree: &mut Tree, res: &mut Resources, notify: Notify) {
        let notify = self.options.on_notify(tree, notify);
        // The Options row's change shows at once.
        self.sync_logo(tree);
        let Some(notify) = notify else {
            return;
        };
        if self.bug.notify(notify) || self.share.notify(notify) {
            return;
        }
        // A click on the logo shows the next row and saves it.
        if let Notify::Activated(id) = notify
            && let Some(login) = self.ui.login().copied()
            && login.logo == id
        {
            use eden_client::options::{EdenPref, PrefId};
            let row = login.cycle_logo(tree);
            self.options.set_pref(
                PrefId::Eden(EdenPref::LoginLogo),
                u32::try_from(row).unwrap_or_default(),
            );
            return;
        }
        // `OptionsBtn`: the pregame Options dialog.
        if let Notify::Activated(id) = notify
            && self.ui.login().is_some_and(|login| login.options == id)
        {
            let forms = self.forms.as_ref();
            self.options
                .action(tree, forms, eden_ui::game::options::ACTION_OPEN, true);
            return;
        }
        self.feed(tree, res, &[notify]);
    }

    fn ui_scale_request(&mut self) -> Option<eden_ui::game::UiScaleLevel> {
        self.options.scale_request()
    }

    fn ui_scale_chosen(&mut self, level: eden_ui::game::UiScaleLevel) {
        self.options.set_interface_size(level);
    }

    fn language_request(&mut self) -> Option<Language> {
        self.options.language_request()
    }

    fn language_chosen(&mut self, language: Language) {
        self.options.set_language(language);
    }

    /// The Options' favor sound "Play" (the world's `favor_poll`): its file,
    /// when set. "Check Now" needs a map, so the screens drop it. The
    /// "Export settings..." press opens the share picker at the next frame.
    fn take_previews(&mut self) -> Vec<u32> {
        use eden_client::options::{EdenPref, PrefId};
        use eden_ui::game::options::pages::Action;
        let file = self.options.pref(PrefId::Eden(EdenPref::FavorSoundFile));
        let pressed = self.options.take_pressed();
        if pressed.contains(&Action::ShareExport) {
            self.share.press();
        }
        if pressed.contains(&Action::ShareImport) {
            self.share.press_import();
        }
        if pressed.contains(&Action::ShareImportToolbox) {
            self.share.press_toolbox();
        }
        if pressed.contains(&Action::ShareUndo) {
            self.share.press_undo();
        }
        favor_previews(pressed, file)
    }

    /// F11 (the Options action's default key) opens the pregame Options dialog.
    fn key_first(
        &mut self,
        tree: &mut Tree,
        _res: &mut Resources,
        key: &eden_ui::game::KeyEvent,
        ui_key: Option<u8>,
    ) -> bool {
        self.options
            .default_key(tree, self.forms.as_ref(), key, ui_key, true)
    }

    fn take_screenshot_request(&mut self) -> bool {
        self.bug.take_asked()
    }

    fn screenshot(
        &mut self,
        tree: &mut Tree,
        res: &mut Resources,
        shot: Result<eden_render::Screenshot, String>,
    ) {
        // Gone to another screen meanwhile: no report.
        if let Some(login) = self.ui.login().copied() {
            self.bug.open(tree, res, &login, shot);
        }
    }

    fn escape(&mut self) -> bool {
        match self.ui.screen() {
            // A session's Play is the game's to end, not a key's.
            Screen::Play if self.flow.is_some() => true,
            Screen::Play => {
                self.next = Some(Screen::CharSelect);
                true
            }
            // Nothing: the client's login screen ignores Esc (re-login). On
            // character select the tree already took it (Logout is the
            // cancel button); one that reaches here is taken as nothing too.
            _ => true,
        }
    }

    fn back(&mut self, tree: &mut Tree, res: &mut Resources) -> PhoneBack {
        let login = self.ui.login().map(|l| l.dialog);
        let quits = login.is_some_and(|login| {
            let ready = tree.shown(login) && tree.is_enabled(login);
            back_quits(ready, tree.back_closes())
        });
        if !quits {
            self.back_undone(tree);
            return PhoneBack::Escape;
        }
        self.back_exit(tree, res, std::time::Instant::now())
    }

    fn back_undone(&mut self, tree: &mut Tree) {
        if self.back_twice.take_back() {
            self.pack_toast.hide(tree);
        }
    }

    #[allow(clippy::too_many_lines, reason = "one frame's steps, in their order")]
    fn after_input(&mut self, tree: &mut Tree, res: &mut Resources) {
        self.pack_toast.frame(tree);
        self.bug.frame(tree, res);
        // The ring's own events raise no notify: drained once per frame.
        self.feed(tree, res, &[]);
        self.credentials_frame(tree);
        self.submit(tree);
        self.follow_flow(tree, res);
        if let Some(request) = self.site_link_offline.take() {
            use eden_client::session::flow::PortalError;
            let never_sent = PortalError::OperationOutOfOrder {
                what: "an account-site link with no session",
            };
            self.site_link_answered(tree, res, request, Err(never_sent));
        }
        if let Some(add) = self.key_offline.take() {
            self.ui
                .edit_key_not_sent(tree, res, self.forms.as_ref(), add);
        }
        self.loading.frame(tree, res);
        self.options.frame(tree, res);
        // The settings share's picker (the button read at `take_previews`).
        if self
            .ui
            .login()
            .is_some_and(|login| tree.shown(login.dialog))
        {
            self.share.offer_toolbox(tree);
        }
        self.share.frame(tree, &mut self.options);
        // "Hide account name" on the login's account, live.
        if let Some(login) = self.ui.login().copied() {
            use eden_client::options::{PrefId, flag};
            let hidden = self.options.pref(PrefId::Flag(flag::HIDE_ACCOUNT_NAME)) != 0;
            login.set_account_hidden(tree, hidden);
        }
        // GWToolbox's store-message switch on character select.
        {
            use eden_client::options::{EdenPref, PrefId};
            let hidden = self.options.pref(PrefId::Eden(EdenPref::HideStorePromo)) != 0;
            if let Some(screen) = self.ui.char_select_mut() {
                screen.set_store_hidden(tree, hidden);
            }
        }
        // GWToolbox's Obfuscator on the character select.
        self.hide_names_frame(tree);
        if let Some(slot) = self.deleting.take() {
            self.apply_delete(tree, slot);
        }
        if let Some((appearance, flags)) = self.creating.take() {
            self.apply_create(tree, appearance, flags);
        }
        if let Some(screen) = self.next.take() {
            self.switch(tree, res, screen);
        }
        // A reroll plays its character at once (`session.rs`).
        if self.reroll_play()
            && let Some(screen) = self.next.take()
        {
            self.switch(tree, res, screen);
        }
        if let Some(slot) = self.play_loading.take()
            && self.ui.screen() == Screen::Play
        {
            self.begin_play_loading(tree, res, slot);
        }
        // After the switch, which would destroy it.
        match self.second_factor.take() {
            Some(Some(auth_type)) => self.ui.show_second_factor(tree, res, auth_type),
            Some(None) => self.ui.close_second_factor(tree),
            None => {}
        }
        // The account chooser. The aliases leave their redacted
        // type here, for the dialog's rows and nothing else.
        match self.choose_account.take() {
            Some(Chooser::Open(rows)) => {
                let names: Vec<String> = rows
                    .iter()
                    .map(|alias| alias.as_str_for_chooser().to_owned())
                    .collect();
                self.ui.show_choose_account(tree, res, &names);
            }
            Some(Chooser::Close) => self.ui.close_choose_account(tree),
            None => {}
        }
        // The sign-in's "connecting" box.
        self.sync_connecting(tree, res);
        // The EULA dialog, after the switch.
        // The forced rename (after the switch, which would destroy it).
        match self.rename_dialog.take() {
            Some(Some((slot, paid))) => self.ui.show_rename_as(tree, &self.model, slot, paid),
            Some(None) => self.ui.close_rename(tree),
            None => {}
        }
        if std::mem::take(&mut self.rename_refused) {
            self.ui.rename_refused(tree);
        }
        match self.validation.take() {
            Some(true) => self.ui.show_validation(tree),
            Some(false) => self.ui.close_validation(tree),
            None => {}
        }
        // The timed prompt's countdown.
        if let Some(at) = self.reconnect_timed {
            let left = u64::from(eden_ui::game::screens::reconnect::TIMED_SECONDS)
                .saturating_sub(at.elapsed().as_secs());
            self.ui
                .reconnect_countdown(tree, u32::try_from(left).unwrap_or(0));
        }
        // The reconnect prompt, once character select is up.
        match self.reconnect_offer {
            Some(true) => {
                if self.ui.show_reconnect(tree, self.reconnect_timed.is_some()) {
                    self.reconnect_offer = None;
                }
            }
            Some(false) => {
                self.ui.close_reconnect(tree);
                self.reconnect_offer = None;
            }
            None => {}
        }
        match self.eula.take() {
            Some(Some(eula)) => {
                let language = u32::from(res.strings().language().0);
                let dat = crate::launcher::profile::game_dat();
                let text = eden_client::setup::profile::game_source(None, dat.as_deref())
                    .ok()
                    .and_then(|source| {
                        eden_client::eula::load_text(&*source, eula.file_id(language))
                    });
                self.ui.show_eula(tree, res, text.as_deref());
            }
            Some(None) => self.ui.close_eula(tree),
            None => {}
        }
        if let Some(text) = self.login_error.take() {
            self.ui.show_login_error(tree, res, text);
        }
        // The scene's `DnStat` light.
        self.net_status.frame(tree, None, None);
        self.follow_screen();
        // The body-scale frame's height range.
        let mode = self.camera_mode();
        if let (Some(backdrop), Some(screen)) = (self.backdrop.as_ref(), self.ui.char_create_mut())
        {
            let range = backdrop.camera.doll_height_range(mode, backdrop.standing);
            screen.set_height_range(tree, range);
        }
        // The ring's faces sample their render targets once there is an
        // archive to render them from; without one they stay
        // placeholders. Kept across switches by `PregameUi`. Off again when
        // a new renderer has no backdrop: a frame that samples a target
        // nobody built does not draw at all.
        let live = self.backdrop.is_some();
        if live != self.faces_live {
            self.ui.set_faces_live(tree, live);
            self.faces_live = live;
        }
        // The cards flip in with their faces on, not blank first.
        let characters = !self.model.roster.characters().is_empty();
        if let Some(screen) = self.ui.char_select_mut() {
            screen.hold_intro(tree, live && characters && !self.faces_ready);
        }
    }

    fn animating(&self) -> bool {
        // The login camera orbits and every channel springs. A
        // session's flow thread answers with no input to wake the window.
        self.backdrop.is_some()
            // The timed reconnect prompt counts down.
            || self.reconnect_timed.is_some()
            || self.loading.is_up()
            || self.pack_toast.is_up()
            || self
                .flow
                .as_ref()
                .is_some_and(session::SessionScreens::wants_frames)
    }

    /// `F5`: the current screen rebuilt at its defaults.
    fn reset(&mut self, tree: &mut Tree, res: &mut Resources) {
        let screen = self.ui.screen();
        self.switch(tree, res, screen);
    }

    fn rescaled(&mut self, tree: &mut Tree, res: &mut Resources) {
        self.ui.place(tree, res, self.forms.as_ref());
        self.loading.resize(tree, res, self.forms.as_ref());
    }

    fn caption_buttons(&mut self, tree: &mut Tree, shown: bool) {
        self.ui.set_caption_buttons(tree, shown);
    }

    fn paint_over(&mut self, tree: &Tree, out: &mut DrawList, res: &mut Resources) {
        // The shot page: the buttons as the scene draws them.
        if self.shot_caption {
            eden_ui::game::widgets::caption_buttons::CaptionButtons::default().draw(
                tree.scale(),
                out,
                res,
            );
        }
    }

    fn load_viewports(&mut self, viewports: Option<&mut UiViewports>) {
        let Some(viewports) = viewports else {
            report(&format_args!(
                "the renderer has no viewport pass; no backdrop"
            ));
            return;
        };
        self.chapter_drawn = self.chapter_pref();
        match Backdrop::load(viewports, self.chapter_drawn, &self.model.roster) {
            Ok(backdrop) => self.backdrop = backdrop,
            Err(error) => report(&format_args!("the backdrop will not load: {error}")),
        }
    }

    fn new_renderer(&mut self) {
        // The next one stands the right character again at its first frame.
        self.backdrop = None;
        self.thumbnails.new_renderer();
        self.create_dolls.new_renderer();
        // The new backdrop's camera starts at rest in the current mode.
        self.snap_camera = true;
    }

    fn feed_viewports(
        &mut self,
        viewports: &mut UiViewports,
        frame: &ViewportFrameInput<'_>,
    ) -> Result<(), RenderError> {
        let wanted = self.wanted_character();
        let mode = self.camera_mode();
        let snap = std::mem::take(&mut self.snap_camera);
        let preview = self.preview_card();
        let creating = matches!(self.ui.screen(), Screen::CreateType | Screen::CharCreate);
        // The creation dolls (the Sex cards, the expanded picker's options)
        // take the creation scenes; every other card scene is the ring's.
        // They need no backdrop, and creation asks for them without one.
        let (dolls_asked, ring_asked): (Vec<GameSceneTexture>, Vec<GameSceneTexture>) = frame
            .scene_textures
            .iter()
            .partition(|r| card_index(r.id).is_some_and(|i| i >= char_create::CREATE_SCENE_BASE));
        let (dolls, prefetch) = self
            .ui
            .char_create()
            .map_or_else(Default::default, |s| (s.create_dolls(), s.prefetch_dolls()));
        if creating {
            self.create_dolls.sync(
                viewports,
                &dolls_asked,
                &dolls,
                &prefetch,
                &create_doll_card,
                self.shooting,
            )?;
        } else {
            // Off creation no doll is kept and the worker stops;
            // re-entering builds them again.
            self.create_dolls.leave(viewports);
        }
        // The `MobileHud` preference lets the left button
        // turn too.
        let mouse = PregameMouse {
            left_turns: self
                .options
                .prefs()
                .flag(eden_client::options::flag::MOBILE_HUD),
        };
        let Some(backdrop) = self.backdrop.as_mut() else {
            return Ok(());
        };
        // In every mode, not creation only.
        backdrop.camera.user_input(mode, frame.events, mouse);
        if let Some(card) = preview {
            backdrop.stand_create(viewports, &card)?;
            backdrop.aim(viewports, frame.viewports, mode, (frame.dt, snap));
            return Ok(());
        }
        // The ring's card targets, decoded off-thread; a
        // shot waits for every card it asks for, the window never does.
        // First: a new roster drops the preload's index-keyed characters
        // before one is stood. The cards are lit as the stage
        // character (the chapter's character zone) and animated each frame.
        self.thumbnails
            .set_chapter(viewports, Some(self.chapter_drawn));
        self.thumbnails.set_standing(wanted);
        self.thumbnails.sync(
            viewports,
            &ring_asked,
            self.model.roster.characters(),
            self.shooting,
        )?;
        self.faces_ready = !ring_asked.is_empty() && self.thumbnails.answered(&ring_asked);
        self.thumbnails.animate(
            viewports,
            (frame.dt, backdrop.shot_time),
            backdrop.effects.wind_force(),
        );
        // The card stands as the preload decoded it, on the preload's idle.
        let thumbnails = &self.thumbnails;
        backdrop.stand(viewports, &self.model.roster, wanted, |card| {
            thumbnails.preloaded(card)
        })?;
        backdrop.aim(viewports, frame.viewports, mode, (frame.dt, snap));
        Ok(())
    }

    fn clear(&self) -> [f32; 4] {
        chapter_clear_colour(self.chapter_drawn)
    }

    fn shot_pages(&self) -> &'static [&'static str] {
        &SHOT_STEMS
    }

    /// The page's screen, rebuilt (card 0 selected), its dialog opened.
    fn shot_page(&mut self, _tree: &mut Tree, _res: &mut Resources, page: usize) {
        if let Some(page) = SHOT_PAGES.get(page) {
            self.shooting = true;
            // The MOTD lists only after a login; every other login page
            // keeps none.
            self.motd_location = page.motd;
            self.model.mobile = page.mobile;
            self.loading.mobile = page.mobile;
            self.next = Some(page.screen);
            self.page = Some(*page);
            // A still picture: the camera at rest in the page's mode.
            self.snap_camera = true;
        }
    }

    /// The delete dialog reopens with its prompt measured: on a cold run's
    /// first level the prompt's string had not landed when the page opened
    /// it, and the stand-in size clips the prompt.
    fn shot_strings_landed(&mut self, tree: &mut Tree, res: &mut Resources) -> bool {
        let Some(screen) = self.ui.char_select_mut() else {
            return false;
        };
        let Some(slot) = screen.delete_dialog().map(|d| d.slot) else {
            return false;
        };
        screen.open_delete_measured(tree, res, slot);
        true
    }

    /// For the window's dropped texture packs ([`Self::files_dropped`]).
    fn as_any_mut(&mut self) -> Option<&mut dyn std::any::Any> {
        Some(self)
    }
}

/// Whether the phone's Back on the login screen may close Eden: the `Login`
/// dialog takes input (`ready`: no sign-in runs and no other dialog stands in
/// its place) and Back has nothing else to close (`closes`).
const fn back_quits(ready: bool, closes: bool) -> bool {
    ready && !closes
}

/// Character select with no characters on an unrestricted account goes straight
/// to creation
fn opens_creation(model: &PregameModel) -> bool {
    model.roster.characters().is_empty() && !model.restrictions.account_restricted
}

/// A card error that stops Play: any non-zero but the pending sentinel
/// (`-1`, `eden_client::pregame::CharacterCard::error`). The
/// card error whose Play opens the forced rename instead of the error box
/// (net-error text `0x4e6`).
const CARD_ERROR_RENAME: u32 = 0x6b;

const fn card_error_blocks_play(error: u32) -> bool {
    error != 0 && error != u32::MAX
}

fn report(line: &std::fmt::Arguments<'_>) {
    // Through the crate's report, so a run with no console keeps the line in its log.
    crate::report(&format_args!("ui pregame: {line}"));
}

/// Opens the pregame window and runs it until it closes.
/// `-email`'s account, set once by `main`, for
/// the login screen's `EditAccount` preset. Content: never logged.
static COMMAND_LINE_ACCOUNT: std::sync::OnceLock<Option<Vec<u16>>> = std::sync::OnceLock::new();

/// The command line's `-email` (`eden_client::AutoLogin::email`), for every
/// login screen of this process. The first call wins.
pub(crate) fn set_command_line_account(account: Option<Vec<u16>>) {
    let _ = COMMAND_LINE_ACCOUNT.set(account);
}

/// `-password`, until the first login screen signs
/// in with it ([`take_command_line_password`]). Content: never logged.
static COMMAND_LINE_PASSWORD: std::sync::Mutex<Option<eden_core::Password>> =
    std::sync::Mutex::new(None);

/// The command line's `-password` (`eden_client::Args::take_password`), set
/// once by `main`.
pub(crate) fn set_command_line_password(password: Option<eden_core::Password>) {
    if let Ok(mut slot) = COMMAND_LINE_PASSWORD.lock() {
        *slot = password;
    }
}

/// The `-password` for the auto sign-in, once per process. Assumed: once (a
/// logout back to the login screen would otherwise sign in again).
pub(super) fn take_command_line_password() -> Option<eden_core::Password> {
    COMMAND_LINE_PASSWORD.lock().ok()?.take()
}

pub(crate) fn run_ui_pregame(launch_character: Option<CharacterName>) -> ExitCode {
    match flow_request(false, std::env::var_os(ui_flow::FLOW_ENV).as_deref()) {
        // The session flow: the shell, one window for the screens and the
        // world (`shell`).
        Some(Ok(mode)) => return crate::shell::run(mode, &shell_spec(), launch_character),
        Some(Err(FlowRefusal::Unknown)) => report(&format_args!(
            "{} takes mock, mock-otp or live; the fixture roster runs instead",
            ui_flow::FLOW_ENV
        )),
        None => {}
    }
    report(&format_args!(
        "login and character select over the backdrop; no network ({} selects the \
         offline session flow)",
        ui_flow::FLOW_ENV
    ));
    run_game_window(&WindowSpec {
        title: WINDOW_TITLE,
        build: PregameContent::build,
        layout: crate::launcher::profile::data_file(LAYOUT_FILE),
    })
}

/// The pregame window's title.
const WINDOW_TITLE: &str = "Eden";

/// The screens the shell hosts over a session: the login screen, no roster
/// until the session's.
pub(crate) fn shell_spec() -> WindowSpec {
    WindowSpec {
        title: WINDOW_TITLE,
        build: PregameContent::for_session,
        layout: crate::launcher::profile::data_file(LAYOUT_FILE),
    }
}

/// Starts decoding the login screen's backdrop beside the window's opening
/// ([`backdrop_files`]). A chapter the Options change later is decoded when
/// the backdrop next loads.
pub(crate) fn start_backdrop() {
    backdrop_files::start(start_chapter());
}

/// The chapter the login screen will draw: [`CHAPTER_ENV`], else the saved one.
fn start_chapter() -> u32 {
    use eden_client::options::{PrefId, value};
    chapter_override(std::env::var(CHAPTER_ENV).ok().as_deref())
        .unwrap_or_else(|| crate::options::saved(PrefId::Value(value::PREGAME_SCENE)))
}

/// [`start_backdrop`] and [`start_exe_tables`] while a saved Live start still
/// waits in the launcher: from the archive and the program it will hand over.
/// Local reads only, on workers. What the start then finds to be another
/// archive or program is read anew.
pub(crate) fn start_login_reads(game_dat: std::path::PathBuf, exe: &std::path::Path) {
    backdrop_files::start_from(start_chapter(), game_dat);
    start_exe_tables_from(exe);
}

/// Waits until no read of [`start_login_reads`] holds a file, and drops what
/// they read: the launcher is about to change the game data.
pub(crate) fn end_login_reads() {
    backdrop_files::end();
    end_exe_tables();
}

/// Renders every screen at the six levels into `dir`. Never a session flow
/// ([`flow_request`]): [`PregameContent::build`] has none.
pub(crate) fn run_ui_pregame_shot(dir: &std::path::Path) -> ExitCode {
    crate::ui_shot::run_shot(dir, PREGAME_SHOT_ENV, PregameContent::build)
}

pub(crate) mod backdrop;
mod backdrop_files;
mod bug;
mod camera;
pub(crate) use crate::create_dolls;
/// The territory and language preferences in `options`
/// (`PregameContent::district_prefs`).
fn district_prefs(options: &crate::options::OptionsHost) -> (u32, u32) {
    use eden_client::options::{PrefId, value};
    (
        options.pref(PrefId::Value(value::DISTRICT_LAST_TERRITORY)),
        options.pref(PrefId::Value(value::DISTRICT_LAST_LANGUAGE)),
    )
}

#[cfg(test)]
mod create_tests;
mod credentials;
mod flow;
/// The screens driven by the offline session flow (`EDEN_FLOW=mock`).
#[cfg(test)]
mod flow_tests;
pub(crate) use crate::loading;
mod login_error;
mod online_status;
mod session;
mod shot;
mod url_launch;

#[cfg(test)]
mod tests;

#[cfg(test)]
mod chrome_strip;
