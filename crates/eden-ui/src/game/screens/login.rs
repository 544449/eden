//! The login screen, assembled on the frame tree: the whole-screen login frame, its
//! `Login` dialog, and the dialog's account and password panel.
//!
//! - [`LoginScreen::frame`]: placed by form `[ActFrLogin]`; it draws the logo itself
//! - [`LoginScreen::dialog`]: the login dialog (captionless: its title `0xad` is set, not drawn);
//!   form `[ActDlgLogin]`
//! - [`LoginScreen::panel`]: form `[ActCtlLogin]`
//! - [`LoginScreen::event`]: `BtnLogin` (the default button, so Enter too) and the links
//!
//! Every frame keeps its form child code and frame name, so the forms
//! file places it ([`LoginScreen::place`], `forms::place_form`). With no
//! forms file the same form numbers are applied by hand (`Pending: form` marks them).
//!
//! **The two fields**: the account is an
//! ordinary [`EditBox`] (63 characters; invalid e-mail characters are kept and
//! marked red, [`account_invalid`]; one `*` each under pref flag `0x6b`,
//! [`LoginScreen::set_account_hidden`]); the password is a [`CredentialEdit`]
//! (100 characters, one `*` each). **Wired take-and-zero:** Log In emits
//! [`PregameEvent::LoginClicked`], and a session flow then reads both fields
//! through [`LoginScreen::take_credentials`] (a one-time code: the
//! `super::second_factor` dialog), which moves the text out as `eden_core`'s
//! redacted types and zeroes the password field. That is the only exit: nothing
//! is logged, persisted or copied, and the archive fileId 3 (the saved e-mail)
//! is never read. Without a flow nothing reads them.
//!
//! **`BtnLogin`** is enabled as the client's validity test says
//! ([`LoginScreen::refresh`]), through the tree's credential gate: the
//! button draws disabled and takes no click or Enter, and every dump shows
//! its enabled state only as "credential-gated", so the password's
//! emptiness leaves nowhere.
//!
//! **Deviations.**
//! - The enable is re-sent once per `PregameUi::events` call (once per
//!   frame), not on each keystroke as the client does: a key that
//!   fills the password and an Enter in the same frame's input see the old
//!   state, so that Enter goes to the edit. One frame of lag; nothing leaks.
//! - **The two check boxes** ([`LoginScreen::remember_event`],
//!   [`LoginScreen::restore`]): `BtnRemember` is flag `0x2d` `EmailAddress`,
//!   `BtnRememberPass` flag `0x5f` `SavePassword`, coupled as
//!   the client couples them. `BtnRememberPass` is offered only where the
//!   platform keeps credentials, as the client's: the shell drops it otherwise
//!   ([`LoginScreen::drop_remember_pass`]). With it checked the shell disables
//!   `EditPassword`, keeps it empty and fetches the saved credential
//!   ([`LoginScreen::wait_for_stored_password`]); when the answer arrives the
//!   edit is enabled again in every case, and a saved password for the account
//!   in `EditAccount` (ASCII case aside) is held by the shell while the edit
//!   shows eight asterisks, never the password nor its length
//!   ([`LoginScreen::show_stored_password`]). Log In then signs in with the
//!   held account and password; the asterisks are never sent. The player's
//!   change of either edit's text ([`LoginScreen::typed_in`]) or unticking the
//!   box forgets the held password and empties the edit
//!   ([`LoginScreen::forget_shown_password`]). All of this is the client's.
//!   **Eden's choices**: Eden keeps its own entry in the OS store, never the
//!   game client's; unticking the box while the fetch is still waiting gives
//!   the edit back at once and calls the fetch off.
//! - `DrpTerritory` / `TxtTerritory` show only for language 7 or install
//!   territory 5 / 6: hidden for English / America, so not built.
//! - The login screen's links work:
//!   `BtnForgot` and `UrlSupport` raise
//!   [`PregameEvent::UrlLaunch`] with the client's URL ([`link_urls`]); the
//!   shell hands it to the OS browser. `BtnCreate`
//!   opens the account-create dialog (`super::account_create`). `BtnNetDiag` opens Eden's
//!   bug report ([`PregameEvent::BugReport`], OURS: the client runs its network diagnostics).
//! - **No `HideUi`** (OURS: no hide-UI on the login screen): the
//!   client has a Hide UI button there; Eden does not.
//!   The root's Ctrl+Shift+H is not this control and is unchanged.
//! - The MOTD is `super::motd`: client-built, not the network's.
//! - A failed sign-in's error box ([`login_error_text`]) is `PregameUi`'s
//!   (`show_login_error`): the client's box with its icon and one OK, sized to
//!   its message (`char_create::name::ErrorDialog`).
//! - The caps-lock tip is a dialog child ([`LoginScreen::caps_tip`]), not a child of
//!   the edit: the tree clips a draw to its ancestors, and the tip hangs
//!   below the panel.

use eden_client::ui_forms::UiForms;
use eden_client::ui_strings::StringKey;

use super::PregameEvent;
use crate::game::forms::{SafeZone, place_form};
use crate::game::layout::FramePosition;
use crate::game::layout::frame_flags::{BOTTOM, LEFT, RIGHT, TOP};
use crate::game::measure::{self, Measure};
use crate::game::skin;
use crate::game::text::{LabelText, LayoutFlags, effect};
use crate::game::widgets::button::{Button, ButtonSkin};
use crate::game::widgets::check_box::{CHECK_GAP, CHECK_SIZE, CheckBox};
use crate::game::widgets::edit_box::{
    CAPS_TIP_INSET, CapsLockTip, CredentialEdit, EditBox, PASSWORD_MAX_CHAR_COUNT,
};
use crate::game::widgets::label::Label;
use crate::game::widgets::text_button::{LINK_GOLD, TextButton};
use crate::game::widgets::tooltip;
use crate::game::widgets::window_frame::Window;
use crate::game::{
    Blend, Control, CursorKind, DrawList, FrameEvent, FrameId, FrameSpec, FrameView, Notify, Rect,
    Resources, SystemCursor, TextSource, Tree, Unit,
};

/// The coded text ids. Nothing English is written here.
pub mod string_ids {
    /// The dialog's title and `BtnLogin`: "Log In".
    pub const LOGIN: u32 = 0xad;
    /// `BtnCreate`.
    pub const CREATE: u32 = 0xae;
    /// `BtnForgot`.
    pub const FORGOT: u32 = 0xb1;
    /// `BtnNetDiag`.
    pub const NET_DIAG: u32 = 0x1_4352;
    /// `TxtAccount`.
    pub const ACCOUNT: u32 = 0xab;
    /// `TxtPassword`.
    pub const PASSWORD: u32 = 0xac;
    /// `BtnRemember`.
    pub const REMEMBER: u32 = 0xaf;
    /// `BtnRememberPass`: "Remember _Password".
    pub const REMEMBER_PASS: u32 = 0x1_36cf;
    /// `OptionsBtn`.
    pub const OPTIONS: u32 = 0x541;
    /// `UrlSupport`.
    pub const SUPPORT: u32 = 0xe6a4;
}

/// `(child code, frame name)` per level.
pub mod frames {
    /// The login screen's children (`[ActFrLogin]`).
    pub mod screen {
        /// The nav-bar strip.
        pub const BOTTOM_BAR: (u32, &str) = (0, "BottomBar");
        /// The Hide UI check button. Not built.
        pub const HIDE_UI: (u32, &str) = (1, "HideUi");
        /// The login dialog.
        pub const LOGIN: (u32, &str) = (0xb, "Login");
        /// The Options button, text `0x541`.
        pub const OPTIONS_BTN: (u32, &str) = (5, "OptionsBtn");
        /// The message of the day.
        pub const MOTD: (u32, &str) = (4, "Motd");
        /// OURS: the logo's hit rect (the client's logo is content, not a
        /// child, and takes no click).
        pub const EDEN_LOGO: (u32, &str) = (0xe0, "EdenLogo");
    }
    /// `ActDlgLogin`'s children.
    pub mod dialog {
        /// The panel (hosting `ActCtlLogin`).
        pub const LOGIN: (u32, &str) = (1, "Login");
        /// The image button, the default.
        pub const BTN_LOGIN: (u32, &str) = (2, "BtnLogin");
        /// Text button.
        pub const BTN_CREATE: (u32, &str) = (3, "BtnCreate");
        /// Text button.
        pub const BTN_FORGOT: (u32, &str) = (6, "BtnForgot");
        /// Text button.
        pub const BTN_NET_DIAG: (u32, &str) = (9, "BtnNetDiag");
        /// The support link.
        pub const URL_SUPPORT: (u32, &str) = (8, "UrlSupport");
    }
    /// `ActCtlLogin`'s children, in creation order.
    pub mod panel {
        /// Static text.
        pub const TXT_ACCOUNT: (u32, &str) = (0, "TxtAccount");
        /// The account edit, max `0x40`.
        pub const EDIT_ACCOUNT: (u32, &str) = (1, "EditAccount");
        /// Check button.
        pub const BTN_REMEMBER: (u32, &str) = (2, "BtnRemember");
        /// Static text.
        pub const TXT_PASSWORD: (u32, &str) = (3, "TxtPassword");
        /// The password edit (masked), max `0x65`.
        pub const EDIT_PASSWORD: (u32, &str) = (4, "EditPassword");
        /// Check button, only with platform credential storage (desktop:
        /// always).
        pub const BTN_REMEMBER_PASS: (u32, &str) = (5, "BtnRememberPass");
    }
}

/// The account field's max char count: 63 characters.
pub const ACCOUNT_MAX_CHAR_COUNT: u32 = 0x40;

/// What `EditPassword` shows while a saved password is held: eight
/// asterisks whatever the password's length, as the client sets it. Display
/// only: Log In never sends it.
pub const STORED_PASSWORD_MASK: &str = "********";

/// One row of the client's logo table (desktop).
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct LogoRow {
    /// The texture's `fileId`.
    pub file: u32,
    /// Its size, frame units (not scaled with the screen).
    pub size: [Unit; 2],
    /// How far its top edge sits above the login frame's top (negative:
    /// below).
    pub y_offset: Unit,
}

/// A [`LogoRow`] of `file`, `width × height`, `y_offset`.
const fn logo(file: u32, width: Unit, height: Unit, y_offset: Unit) -> LogoRow {
    LogoRow {
        file,
        size: [width, height],
        y_offset,
    }
}

/// The eight rows, in the table's order.
pub const LOGOS: [LogoRow; 8] = [
    logo(134_737, 512.0, 128.0, -18.0),
    logo(164_309, 512.0, 256.0, 0.0),
    logo(199_311, 512.0, 256.0, 26.0),
    logo(164_311, 512.0, 256.0, 33.0),
    logo(229_241, 512.0, 256.0, 33.0),
    logo(300_841, 512.0, 256.0, 33.0),
    logo(382_140, 512.0, 256.0, 33.0),
    logo(387_619, 512.0, 256.0, 33.0),
];

/// The client's row: 6, the "Reforged" logo (its other picks are by
/// language and April 1).
pub const CLIENT_LOGO: usize = 6;
/// **OURS**: a click on the logo cycles all eight rows in
/// table order, wrapping; a fresh profile starts at row 0 and the row shown
/// is saved (`EdenPref::LoginLogo`).
pub const DEFAULT_LOGO: usize = 0;

/// The client's default logo, `fileId 382140` (row [`CLIENT_LOGO`]).
pub const LOGO: u32 = LOGOS[CLIENT_LOGO].file;
/// Its size, frame units.
pub const LOGO_SIZE: [Unit; 2] = LOGOS[CLIENT_LOGO].size;
/// Its `yOffset`.
pub const LOGO_RISE: Unit = LOGOS[CLIENT_LOGO].y_offset;

/// A saved row: itself when it names a row, else [`DEFAULT_LOGO`].
#[must_use]
pub const fn logo_row(saved: u32) -> usize {
    if (saved as usize) < LOGOS.len() {
        saved as usize
    } else {
        DEFAULT_LOGO
    }
}

/// [`logo_row`] for a row index: itself when it names a row, else
/// [`DEFAULT_LOGO`].
#[must_use]
pub const fn logo_row_at(row: usize) -> usize {
    if row < LOGOS.len() { row } else { DEFAULT_LOGO }
}

/// Row `row`'s entry ([`logo_row_at`]).
fn logo_at(row: usize) -> &'static LogoRow {
    LOGOS.get(logo_row_at(row)).unwrap_or(&LOGOS[DEFAULT_LOGO])
}

/// The row after `row`, wrapping.
#[must_use]
pub const fn next_logo_row(row: usize) -> usize {
    let next = logo_row_at(row).saturating_add(1);
    if next < LOGOS.len() { next } else { 0 }
}

/// Where `row` draws for a login frame at `frame` (top-down): centred at the
/// texture's own size, its top edge `yOffset` above the frame's top.
#[must_use]
pub fn logo_rect(row: usize, frame: Rect) -> Rect {
    let LogoRow {
        size: [w, h],
        y_offset,
        ..
    } = *logo_at(row);
    Rect::new(frame.x + (frame.w - w) * 0.5, frame.y - y_offset, w, h)
}

/// `[ActFrLogin]`'s design size; the dialog's native size, `[ActDlgLogin]`'s
/// 410×338 plus the client border; and the panel's native size. The client's panel is
/// **300×100**, its form `[ActCtlLogin]`'s `DefSize`; its children past 100
/// (`BtnRememberPass` at 122) still draw and hit there. Eden keeps 145
/// (divergence): its hit test reaches a child only inside its parent's rect,
/// and the panel draws nothing, so only the hit area grows.
const SCREEN_DESIGN: [Unit; 2] = [1024.0, 768.0];
const DIALOG_SIZE: [Unit; 2] = [438.0, 364.0];
/// The same under pref flag `0x71` (the mobile interface): `[ActDlgLoginMobile]`'s
/// `DefSize` 410 × 238 plus the same border.
const DIALOG_SIZE_MOBILE: [Unit; 2] = [438.0, 264.0];
/// `[ActFrLoginMobile]` `Login=0,123,0,0,ht`: the dialog's top.
const MOBILE_LOGIN_TOP: Unit = 123.0;
/// The `Motd` panel against the `Login` dialog in the
/// client's `[ActFrLogin]` rows (both centre-relative in x, both `t`): centre
/// to centre `(540 + 380/2) − 310 = 420` right, top to top `190 − 200 = −10`.
const MOTD_FROM_LOGIN: [Unit; 2] = [(540.0 + 380.0 / 2.0) - 310.0, 190.0 - 200.0];
const PANEL_SIZE: [Unit; 2] = [300.0, 145.0];
/// Stand-ins for the heights the forms leave native, until
/// [`LoginScreen::place`] measures the text (a string not yet landed keeps
/// them). `OptionsBtn`'s 32 is its form's.
const TEXT_H: Unit = 16.0;
/// `TxtAccount` / `TxtPassword`'s text style.
pub const LABEL_STYLE: u32 = 8;
/// `BtnLogin`'s button style: the default button.
const LOGIN_STYLE: u32 = 0x44_4002;
const BUTTON_H: Unit = 32.0;
/// `TxtAccount` / `TxtPassword`'s form width.
const LABEL_W: Unit = 297.0;
/// A skinned button's height beyond its label: the client border's top 9 and
/// bottom 11 ([`crate::game::widgets::button::native_size`]).
const BUTTON_BORDER_H: Unit = crate::game::widgets::button::BORDER_SUM[1];

/// The frames the shell and the tests address.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct LoginScreen {
    /// The login frame: the whole screen; draws the logo.
    pub frame: FrameId,
    /// OURS: the logo's hit rect (`LogoHit`); a click cycles the logo.
    pub logo: FrameId,
    /// The `Login` dialog.
    pub dialog: FrameId,
    /// The account and password panel.
    pub panel: FrameId,
    /// `BtnLogin`: the default button (Enter).
    pub login: FrameId,
    /// `OptionsBtn`.
    pub options: FrameId,
    /// `BtnCreate`, `BtnForgot`, `BtnNetDiag`, `UrlSupport`.
    pub links: [FrameId; 4],
    /// `TxtAccount`, `TxtPassword`.
    pub labels: [FrameId; 2],
    /// `EditAccount` ([`EditBox`]).
    pub account: FrameId,
    /// `EditPassword` ([`CredentialEdit`]).
    pub password: FrameId,
    /// `BtnRemember`.
    pub remember: FrameId,
    /// `BtnRememberPass`.
    pub remember_pass: FrameId,
    /// The password's caps-lock tip ([`CapsLockTip`]): a dialog child kept
    /// at the password's top right ([`LoginScreen::place`]).
    pub caps_tip: FrameId,
    /// Pref flag `0x71` at the build: the `…Mobile` forms, no `Motd`.
    pub mobile: bool,
}

impl LoginScreen {
    /// The logo row shown.
    #[must_use]
    pub fn logo_row(&self, tree: &mut Tree) -> usize {
        tree.control_mut::<LoginFrame>(self.frame)
            .map_or(DEFAULT_LOGO, |f| f.logo)
    }

    /// Shows logo `row` (a saved value: out of range is [`DEFAULT_LOGO`]),
    /// its hit rect following.
    pub fn set_logo(&self, tree: &mut Tree, row: u32) {
        let row = logo_row(row);
        if let Some(f) = tree.control_mut::<LoginFrame>(self.frame) {
            f.logo = row;
        }
        let size = tree.rect(self.frame).map_or([0.0; 2], |r| [r.w, r.h]);
        tree.set_position(
            self.logo,
            FramePosition::from_rect(logo_hit_rect(row, size), size, TOP),
        );
    }

    /// A click on the logo: the next row (wrapping), shown; returned for the
    /// shell to save.
    pub fn cycle_logo(&self, tree: &mut Tree) -> usize {
        let next = next_logo_row(self.logo_row(tree));
        self.set_logo(tree, u32::try_from(next).unwrap_or(u32::MAX));
        next
    }

    /// The event a tree notify raises: `BtnLogin` activating, by a click or
    /// by Enter through the default button, is
    /// [`PregameEvent::LoginClicked`]; a link's click is
    /// [`PregameEvent::UrlLaunch`] with its URL ([`link_urls`]), `BtnNetDiag`'s
    /// [`PregameEvent::BugReport`].
    pub fn event(&self, notify: &Notify) -> Option<PregameEvent> {
        let [_create, forgot, diag, support] = self.links;
        match *notify {
            Notify::Activated(id) if id == self.login => Some(PregameEvent::LoginClicked),
            Notify::Activated(id) if id == forgot => {
                Some(PregameEvent::UrlLaunch(link_urls::FORGOT))
            }
            Notify::Activated(id) if id == diag => Some(PregameEvent::BugReport),
            Notify::Activated(id) if id == support => {
                Some(PregameEvent::UrlLaunch(link_urls::SUPPORT))
            }
            _ => None,
        }
    }

    /// A check box's toggle, coupled as the client does: `BtnRemember` off also
    /// clears `0x5f` and unchecks `BtnRememberPass`; `BtnRememberPass` on also
    /// sets `0x2d` and checks `BtnRemember`. Both flags go to the shell
    /// ([`PregameEvent::RememberChanged`]), which saves them at once.
    pub fn remember_event(&self, tree: &mut Tree, notify: &Notify) -> Option<PregameEvent> {
        let other = match *notify {
            Notify::CheckedOff(id) if id == self.remember => Some((self.remember_pass, false)),
            Notify::CheckedOn(id) if id == self.remember_pass => Some((self.remember, true)),
            Notify::CheckedOn(id) | Notify::CheckedOff(id)
                if id == self.remember || id == self.remember_pass =>
            {
                None
            }
            _ => return None,
        };
        if let Some((id, on)) = other
            && let Some(check) = tree.control_mut::<CheckBox>(id)
        {
            check.set_checked(on);
        }
        let checked = |tree: &mut Tree, id| {
            tree.control_mut::<CheckBox>(id)
                .is_some_and(|c| c.checked())
        };
        let password = checked(tree, self.remember_pass);
        // Unticked while the saved credential is still being fetched: the
        // password edit is given back (the shell calls the fetch off).
        if !password && self.waits_for_stored_password(tree) {
            self.show_stored_password(tree, false);
        }
        Some(PregameEvent::RememberChanged {
            account: checked(tree, self.remember),
            password,
        })
    }

    /// Whether `notify` is the player's change of the account or password
    /// text (`EditChanged`): while a saved password is held, the shell then
    /// forgets it and empties the password edit ([`Self::forget_shown_password`]).
    /// Text set from code raises no notify, so the mask never counts.
    #[must_use]
    pub fn typed_in(&self, notify: &Notify) -> bool {
        matches!(*notify, Notify::EditChanged(id) if id == self.account || id == self.password)
    }

    /// From the screen's creation until the saved credential's answer:
    /// `EditPassword` disabled and empty, the focus off it.
    pub fn wait_for_stored_password(&self, tree: &mut Tree) {
        if let Some(edit) = tree.control_mut::<CredentialEdit>(self.password) {
            edit.clear();
        }
        if tree.key_focus() == Some(self.password) {
            tree.set_key_focus(Some(self.account));
        }
        tree.set_enabled(self.password, false);
        self.refresh(tree);
    }

    /// Whether the saved credential's answer is still awaited
    /// (`EditPassword` disabled).
    #[must_use]
    pub fn waits_for_stored_password(&self, tree: &Tree) -> bool {
        tree.rect(self.password).is_some() && !tree.is_enabled(self.password)
    }

    /// The saved credential's answer arrived: `EditPassword` is enabled in
    /// every case; with a saved password held (`held`) it shows
    /// [`STORED_PASSWORD_MASK`] (never the password, nor its length), else it
    /// is empty. Then Log In's state follows.
    pub fn show_stored_password(&self, tree: &mut Tree, held: bool) {
        if let Some(edit) = tree.control_mut::<CredentialEdit>(self.password) {
            if held {
                edit.set_text_for_shot(STORED_PASSWORD_MASK);
            } else {
                edit.clear();
            }
        }
        tree.set_enabled(self.password, true);
        self.refresh(tree);
    }

    /// The held saved password is forgotten (the player typed, or unticked
    /// the box): the mask goes and `EditPassword` is empty.
    pub fn forget_shown_password(&self, tree: &mut Tree) {
        self.show_stored_password(tree, false);
    }

    /// Where the platform keeps no credentials: the remember-password box is
    /// not offered (the client offers it only where its platform has
    /// credential storage).
    pub fn drop_remember_pass(&self, tree: &mut Tree) {
        tree.remove(self.remember_pass);
    }

    /// The panel's state on opening: the boxes checked from flags `0x2d` /
    /// `0x5f`, `EditAccount` preset with the remembered account
    /// (preference-string id `0`) and the focus on the password when it is.
    /// The account's units are content: never logged.
    pub fn restore(&self, tree: &mut Tree, remember: bool, remember_pass: bool, account: &[u16]) {
        for (id, on) in [
            (self.remember, remember),
            (self.remember_pass, remember_pass),
        ] {
            if let Some(check) = tree.control_mut::<CheckBox>(id) {
                check.set_checked(on);
            }
        }
        if account.is_empty() {
            return;
        }
        if let Some(edit) = tree.control_mut::<EditBox>(self.account) {
            edit.set_text(account);
            tree.set_key_focus(Some(self.password));
        }
        self.refresh(tree);
    }

    /// Pref flag `0x6b` (`HideAccountName`, the Options box "Hide account
    /// name") on `EditAccount`: masked while set, live on the pref's change.
    /// The character screen reads no `0x6b`.
    pub fn set_account_hidden(&self, tree: &mut Tree, hidden: bool) {
        if let Some(edit) = tree.control_mut::<EditBox>(self.account) {
            edit.set_account_hidden(hidden);
        }
    }

    /// The typed account's units, for the shell to remember after a
    /// successful login (kept only with flag `0x2d`). Content: never logged.
    pub fn account_units(&self, tree: &mut Tree) -> Option<Vec<u16>> {
        tree.control_mut::<EditBox>(self.account)
            .map(|e| e.typed_units().to_vec())
    }

    /// Log In's credentials, for a session flow (`EDEN_FLOW`): the account as
    /// a redacted `LoginName` and the password moved out of its field, which
    /// is zeroed and emptied. `None` if a field is missing. Without a flow
    /// nothing calls this.
    pub fn take_credentials(
        &self,
        tree: &mut Tree,
    ) -> Option<(eden_client::session::flow::LoginName, eden_core::Password)> {
        let account = tree
            .control_mut::<EditBox>(self.account)
            .map(|e| String::from_utf16_lossy(e.typed_units()))?;
        let password = tree
            .control_mut::<CredentialEdit>(self.password)?
            .take_password();
        Some((
            eden_client::session::flow::LoginName::new(account),
            password,
        ))
    }

    /// Re-sends `BtnLogin`'s validity, as the client does on every edit change:
    /// the account is not empty, and the password is not empty (a held saved
    /// password's [`STORED_PASSWORD_MASK`] counts) or the account holds a `\`.
    /// The ONE caller of `CredentialEdit::is_empty`; the bit goes only to the
    /// tree's credential gate, which no dump shows. Call it after every input
    /// and every frame (`PregameUi::events`).
    pub fn refresh(&self, tree: &mut Tree) {
        let account = tree
            .control_mut::<EditBox>(self.account)
            .map(|e| (!e.is_empty(), e.contains(u16::from(b'\\'))));
        let password = tree
            .control_mut::<CredentialEdit>(self.password)
            .map(|p| !p.is_empty());
        let open = match (account, password) {
            (Some((true, backslash)), Some(password)) => password || backslash,
            _ => false,
        };
        tree.set_credential_gate(self.login, open);
    }

    /// Sizes the text-sized frames to their measured text (see
    /// `size_to_text`), then places the three levels by
    /// their forms (`[ActFrLogin]`, `[ActDlgLogin]`, `[ActCtlLogin]`), whose
    /// zero sizes take those native sizes. Without forms (or a section) the
    /// hand placement stays, re-sized. Call it again after every
    /// `Tree::set_scale`, resize, landed string or language switch
    /// (`PregameUi::events` does the last two). Idempotent.
    ///
    /// Under pref flag `0x71` ([`Self::mobile`]) the screen is placed by
    /// `[ActFrLogin]` and then again by `[ActFrLoginMobile]` (its rows win),
    /// the dialog by `[ActDlgLoginMobile]`; the dialog stays where the mobile
    /// row puts it (centred across, 123 from the top), not centred.
    pub fn place(&self, tree: &mut Tree, res: &mut Resources, forms: Option<&UiForms>) {
        self.size_to_text(tree, res);
        if let Some(forms) = forms {
            let mut passes = vec![(self.frame, "ActFrLogin")];
            if self.mobile {
                passes.push((self.frame, "ActFrLoginMobile"));
                passes.push((self.dialog, "ActDlgLoginMobile"));
            } else {
                passes.push((self.dialog, "ActDlgLogin"));
            }
            passes.push((self.panel, "ActCtlLogin"));
            for (parent, form) in passes {
                let _ = place_form(tree, parent, forms, form, SafeZone::NONE);
            }
        }
        if self.mobile {
            self.fit_mobile_dialog(tree);
        } else {
            self.centre_dialog(tree);
        }
        self.place_caps_tip(tree);
    }

    /// **OURS** (the mobile row at a large interface scale): a dialog whose
    /// bottom would pass the bottom bar's top (or the screen's) moves up
    /// until it ends there, never above the screen's top; one that fits
    /// stays at the row's place.
    fn fit_mobile_dialog(&self, tree: &mut Tree) {
        let Some(r) = tree.rect(self.dialog) else {
            return;
        };
        let [_, h] = tree.content_size(self.frame);
        let floor = tree
            .child(self.frame, frames::screen::BOTTOM_BAR.0)
            .and_then(|bar| tree.rect(bar))
            .map_or(h, |bar| bar.y.min(h));
        if r.y + r.h <= floor {
            return;
        }
        let y = (floor - r.h).max(0.0);
        resize(tree, self.dialog, rect(r.x, y, r.w, r.h), 0);
    }

    /// **OURS** (the dialog is always centred, whatever Eden's window size and
    /// interface scale): the dialog's centre on the login frame's, anchored to it on
    /// both axes, so a resize or a re-scale keeps it there. The client's
    /// `[ActFrLogin]` row `Login=310,200,0,0,t`
    /// centres x on 310 of 1024, 202 units left of the screen's centre, and
    /// puts the top 200 below the top edge, beside the `Motd`; at a large
    /// interface scale that ran the dialog off the left (and bottom) edge.
    fn centre_dialog(&self, tree: &mut Tree) {
        let Some(r) = tree.rect(self.dialog) else {
            return;
        };
        let [w, h] = tree.content_size(self.frame);
        let centred = rect((w - r.w) * 0.5, (h - r.h) * 0.5, r.w, r.h);
        resize(tree, self.dialog, centred, 0);
        self.motd_beside(tree, centred, [w, h]);
    }

    /// The `Motd` panel keeps the client's relation to the dialog, the two
    /// `[ActFrLogin]` rows `Login=310,200,0,0,t` and `Motd=540,190,380,0,t`
    /// (both centre-relative in x): its centre [`MOTD_FROM_LOGIN`]`[0]` right
    /// of the dialog's, its top [`MOTD_FROM_LOGIN`]`[1]` from the dialog's,
    /// anchored to the centre so a resize keeps it. Only where that fits the
    /// screen.
    ///
    /// **OURS**: where it does not fit (a large interface scale, a narrow
    /// window) the panel is hidden rather than left at its form row's place,
    /// which with the dialog centred lies over it. Every [`Self::place`] (each
    /// resize and re-scale) decides again.
    fn motd_beside(&self, tree: &mut Tree, dialog: Rect, [w, h]: [Unit; 2]) {
        let Some(motd) = tree.find_child_by_name(self.frame, frames::screen::MOTD.1) else {
            return;
        };
        let Some(m) = tree.rect(motd) else {
            return;
        };
        let centre = dialog.x + dialog.w * 0.5 + MOTD_FROM_LOGIN[0];
        let beside = rect(centre - m.w * 0.5, dialog.y + MOTD_FROM_LOGIN[1], m.w, m.h);
        let fits = beside.x >= dialog.right()
            && beside.right() <= w
            && beside.y >= 0.0
            && beside.bottom() <= h;
        if fits {
            resize(tree, motd, beside, 0);
        }
        tree.set_visible(motd, fits);
    }

    /// The frame's native size for the frames whose form size is zero on an
    /// axis, measured in the current language and scale ([`measure`]). A
    /// string that has not landed keeps its stand-in; its landing re-places.
    /// A skinned button's native size is its one-line text plus the client border
    /// ([`crate::game::widgets::button::native_size`]); an unskinned check button's
    /// (`BtnRemember*`) is the text, then `+ 4 + 18` wide and at
    /// least 18 high, with no client border.
    fn size_to_text(&self, tree: &mut Tree, res: &mut Resources) {
        let scale = *tree.scale();
        let plain = Measure::line(u32::MAX);
        let button = plain.effects(effect::SOFT_SHADOW | effect::MNEMONIC);
        let mut size = |id: u32, m: Measure| measure::string_size(res, &scale, id, m);
        // `Txt*=3,y,297,0`: the width is the form's, the height native.
        let labels = [string_ids::ACCOUNT, string_ids::PASSWORD]
            .map(|id| size(id, Measure::line(LABEL_STYLE)).map(|[_, h]| [LABEL_W, h]));
        let links = [
            string_ids::CREATE,
            string_ids::FORGOT,
            string_ids::NET_DIAG,
            string_ids::SUPPORT,
        ]
        .map(|id| size(id, plain));
        let [remember, remember_pass] =
            [string_ids::REMEMBER, string_ids::REMEMBER_PASS].map(|id| {
                size(id, button).map(|[w, h]| [CHECK_SIZE + CHECK_GAP + w, h.max(CHECK_SIZE)])
            });
        // `BtnLogin=0,145,100,0`.
        let login = size(string_ids::LOGIN, button).map(|[_, h]| [100.0, h + BUTTON_BORDER_H]);
        let fixed = self
            .labels
            .into_iter()
            .zip(labels)
            .chain(self.links.into_iter().zip(links))
            .chain([
                (self.remember, remember),
                (self.remember_pass, remember_pass),
                (self.login, login),
            ]);
        for (id, native) in fixed {
            if let (Some([w, h]), Some(r)) = (native, tree.rect(id)) {
                resize(tree, id, rect(r.x, r.y, w, h), LEFT | TOP);
            }
        }
    }

    /// Keeps the caps-lock tip frame's right edge [`CAPS_TIP_INSET`] in
    /// from the password field's right and its top at the field's top
    /// (the edit's size); the tip wraps at 200 and draws right-aligned in
    /// it.
    fn place_caps_tip(&self, tree: &mut Tree) {
        let (Some(pw), Some(dialog)) = (tree.abs_rect(self.password), tree.abs_rect(self.dialog))
        else {
            return;
        };
        let w = tooltip::max_width(tooltip::style::NARROW);
        let right = pw.right() - CAPS_TIP_INSET - dialog.x;
        let r = rect(right - w, pw.y - dialog.y, w, CAPS_TIP_HEIGHT);
        tree.set_rect(self.caps_tip, r);
    }
}

/// The caps-lock tip frame's height: room for its four wrapped lines
/// at 200. Its draw is clipped by the dialog, not by this rect. The client sizes the tip
/// natively at a 200 width; Eden reserves the height.
const CAPS_TIP_HEIGHT: Unit = 80.0;

/// Whether each typed unit is an invalid e-mail character: the client accepts,
/// after lower-casing, `a`–`z`, `0`–`9`, `+ - . @ _ ; \`. Invalid units are
/// kept and drawn red, never refused. The lower-casing folds ASCII only.
pub fn account_invalid(units: &[u16]) -> Vec<bool> {
    units
        .iter()
        .map(|&u| {
            let c = if (0x41..=0x5a).contains(&u) {
                u | 0x20
            } else {
                u
            };
            let ok = (0x61..=0x7a).contains(&c)
                || (0x30..=0x39).contains(&c)
                || [0x2b, 0x2d, 0x2e, 0x40, 0x5f, 0x3b, 0x5c].contains(&c);
            !ok
        })
        .collect()
}

/// The login dialog's account check, as a yes / no. The client's pattern is
/// `"*@*"` (no `.` needed in the domain); `;` and `\` pass, and `\` reads as
/// the `@`. So: the lower-cased text, every unit `a`–`z`, `0`–`9`, `+ - . @ _ ;
/// \`, exactly one `@` (or `\`) with text on both sides, and a last unit that
/// is a letter or a digit. The client's other rules (`.` / `@` neighbours) are
/// not followed in full.
pub fn login_account_valid(units: &[u16]) -> bool {
    let lower: Vec<u16> = units
        .iter()
        .map(|&u| match u {
            0x41..=0x5a => u | 0x20,
            0x5c => 0x40,
            _ => u,
        })
        .collect();
    let char_ok = |u: u16| {
        matches!(
            u,
            0x61..=0x7a | 0x30..=0x39 | 0x2b | 0x2d | 0x2e | 0x40 | 0x5f | 0x3b
        )
    };
    if lower.is_empty() || !lower.iter().all(|&u| char_ok(u)) {
        return false;
    }
    let mut parts = lower.split(|&u| u == 0x40);
    let (Some(local), Some(domain), None) = (parts.next(), parts.next(), parts.next()) else {
        return false;
    };
    !local.is_empty()
        && !domain.is_empty()
        && lower
            .last()
            .is_some_and(|&u| matches!(u, 0x61..=0x7a | 0x30..=0x39))
}

/// The blocked account's text, over `AtoC 27`'s `value`
/// and GM reason code (`reason`): `value` 0 is `0x4f7`; else `n = max(1,
/// (value + 59) / 60)`, and past `0x2237` a permanent text by reason, otherwise a
/// timed one with `%num1%` = `n`. Assumed: reason `0x19`'s timed text is
/// `0x13fd5` (with `n`) inside `0x1363f`; Eden's keys cannot nest a numbered
/// string, so it shows the inner one alone.
#[must_use]
pub fn block_text(value: u32, reason: u32) -> StringKey {
    if value == 0 {
        return StringKey::Id(BLOCK_UNTIMED);
    }
    // `(value + 59) / 60`, at least 1.
    let n = value.div_ceil(60).max(1);
    if n > BLOCK_PERMANENT_AFTER {
        let id = match reason {
            4 => 0x523,
            5 => 0x51d,
            6 => 0x51c,
            7 => 0x51b,
            0x10 => 0x51f,
            0x11 => 0x520,
            0x12 => 0x521,
            0x13 => 0x522,
            0x14 => 0x1_3fce,
            0x1a => 0x1_3fd3,
            0x1b => 0x1_3fd2,
            0x1d | 0x1e => 0x1_57f5,
            _ => 0x51e,
        };
        return StringKey::Id(id);
    }
    let id = match reason {
        1 => 0x527,
        2 => 0x529,
        4 => 0x52a,
        5 => 0x526,
        6 => 0x525,
        7 => 0x524,
        10 => 0x528,
        0xc => 0x52c,
        0xd => 0x52d,
        0xe => 0x52e,
        0xf => 0x52f,
        0x10 => 0x530,
        0x11 => 0x531,
        0x12 => 0x532,
        0x13 => 0x533,
        0x15 => 0x535,
        0x16 => 0x536,
        0x19 => 0x1_3fd5,
        0x1c => 0x1_4fe1,
        0x1d | 0x1e => 0x1_57f5,
        _ => 0x52b,
    };
    StringKey::numbered(id, &[n]).unwrap_or(StringKey::Id(id))
}

/// The block text for a block of no length.
const BLOCK_UNTIMED: u32 = 0x4f7;
/// Past this many units (`0x2237`) a block is permanent.
const BLOCK_PERMANENT_AFTER: u32 = 0x2237;

/// The box a bad account opens, string `0x4fc`. `%str1%` (the account, or
/// `L"********"` under pref `0x6b`) stays empty, as [`login_error_text`]'s
/// `0x4fd` does: no runtime text enters the box.
#[must_use]
pub fn account_invalid_text() -> StringKey {
    StringKey::Id(ACCOUNT_INVALID_TEXT)
}

/// The login's bad-account text.
const ACCOUNT_INVALID_TEXT: u32 = 0x4fc;
/// The location text (error 8): `0x50f` with the territory's name and `0x11`.
const LOCATION_TEXT: u32 = 0x50f;
/// Its second argument's string.
const LOCATION_SECOND: u32 = 0x11;
/// The territory name for a territory it has no row for: Eden's login failure carries no
/// territory.
const TERRITORY_UNKNOWN: u32 = eden_client::ui_strings::NO_STRING;

/// The text a failed sign-in's error box shows for the network error code
/// `error`: the login's own texts, else the error's default
/// (`eden_client::net_error`; a composed text nests `inner` in `outer`).
/// Assumed: the login's errors are login-only (`0x15` "email not found", `0xf4` no
/// Gw1 account on the portal account).
///
/// No runtime text enters: `0x4fd`'s `%str1%` (the account, or
/// `L"********"` under pref `0x6b`) stays empty, so neither the account nor
/// the password reaches the box. `0x2d`'s own text needs the block's fields:
/// [`block_text`]; without them the default shows. `0x08` is `0x50f` with the
/// territory's name and `0x11`. Its `0x510` form also carries the server's
/// address, which Eden's failure does not hold, so `0x50f` only and the
/// territory unknown.
pub fn login_error_text(error: u32) -> StringKey {
    use eden_client::net_error;
    let nested =
        |outer: u32, inner: u32| StringKey::nested(outer, &[inner]).unwrap_or(StringKey::Id(outer));
    let id = match error {
        0x08 => {
            return StringKey::nested(LOCATION_TEXT, &[TERRITORY_UNKNOWN, LOCATION_SECOND])
                .unwrap_or(StringKey::Id(LOCATION_TEXT));
        }
        0x12 => 0x500,
        0x15 => 0x4fd,
        0x20 => 0x4ed,
        0xe0 => 0x1_3fcf,
        0xe1 => return nested(0x1_3fd1, 0x1_3fc8),
        0xe2 => 0x1_43b9,
        0xe3 => 0x1_5bdf,
        0xf4 => 0x1_857c,
        0xf9 => net_error::DEFAULT_TEXT,
        0xfa => 0x1_36f2,
        0xfc => 0x1_36f3,
        _ => return net_error_text(error),
    };
    StringKey::Id(id)
}

/// The default text for `error` (`eden_client::net_error`), with no context's
/// overrides: a refused Play's box on character select.
pub fn net_error_text(error: u32) -> StringKey {
    use eden_client::net_error;
    match (
        net_error::default_text(error),
        net_error::composite_text(error),
    ) {
        (Some(id), _) => StringKey::Id(id),
        (None, Some((outer, inner))) => {
            StringKey::nested(outer, &[inner]).unwrap_or(StringKey::Id(outer))
        }
        (None, None) => StringKey::Id(net_error::DEFAULT_TEXT),
    }
}

/// Net error 19 on a refused instance request.
const INSTANCE_ERROR_19: u32 = 0x13;
/// Its text when the request asked for district 0.
const INSTANCE_ERROR_19_ANY_DISTRICT: u32 = 0x509;
/// Its text when the request asked for a district.
const INSTANCE_ERROR_19_DISTRICT: u32 = 0x50a;
/// Net error 33 on a refused instance request.
const INSTANCE_ERROR_33: u32 = 0x21;
/// Its text.
const INSTANCE_ERROR_33_TEXT: u32 = 0x50b;

/// The text a refused instance request's (`CtoA 41`'s) error box shows: error
/// 19 has its own text, one for a request that asked for a district (`district
/// != 0`) and one for district 0; 33 has its own; any other error the error
/// format's default ([`net_error_text`]).
pub fn instance_error_text(error: u32, district: u32) -> StringKey {
    match error {
        INSTANCE_ERROR_19 if district != 0 => StringKey::Id(INSTANCE_ERROR_19_DISTRICT),
        INSTANCE_ERROR_19 => StringKey::Id(INSTANCE_ERROR_19_ANY_DISTRICT),
        INSTANCE_ERROR_33 => StringKey::Id(INSTANCE_ERROR_33_TEXT),
        _ => net_error_text(error),
    }
}

/// The login frame's own content: the logo row `logo`, centred, at its
/// `yOffset` ([`logo_rect`]).
#[derive(Debug)]
struct LoginFrame {
    logo: usize,
}

impl Control for LoginFrame {
    fn draw(&self, view: &FrameView<'_>, out: &mut DrawList, res: &mut Resources) {
        let r = logo_rect(self.logo, view.rect);
        let file = logo_at(self.logo).file;
        skin::image(out, res, file, None, r, view.scale, [0xff; 4], Blend::Alpha);
    }

    fn kind(&self) -> &'static str {
        "login-frame"
    }
}

/// The bottom bar: the nav-bar art, no mouse.
#[derive(Debug)]
struct BottomBar;

impl Control for BottomBar {
    fn draw(&self, view: &FrameView<'_>, out: &mut DrawList, res: &mut Resources) {
        skin::nav_bar(out, res, view.rect, view.scale);
    }

    fn kind(&self) -> &'static str {
        "bottom-bar"
    }
}

/// A frame that draws nothing: the panel (one page, which draws no tab strip)
/// and the empty MOTD.
#[derive(Debug)]
struct Container(&'static str);

impl Control for Container {
    fn draw(&self, _: &FrameView<'_>, _: &mut DrawList, _: &mut Resources) {}

    fn kind(&self) -> &'static str {
        self.0
    }
}

fn rect(x: Unit, y: Unit, w: Unit, h: Unit) -> Rect {
    Rect { x, y, w, h }
}

/// Re-anchors `id` at `r` (parent-relative) by `flags`.
fn resize(tree: &mut Tree, id: FrameId, r: Rect, flags: u32) {
    let parent = tree.parent(id).unwrap_or(id);
    let size = tree.content_size(parent);
    tree.set_position(id, FramePosition::from_rect(r, size, flags));
}

/// Adds a named child with the client's code, anchored by `flags`.
/// The logo's hit rect's layer: below `BottomBar` (-1), so every child
/// keeps its hits where they overlap.
const LOGO_HIT_LAYER: i32 = -2;

/// [`logo_rect`] relative to a `size` login frame.
fn logo_hit_rect(row: usize, size: [Unit; 2]) -> Rect {
    logo_rect(row, Rect::new(0.0, 0.0, size[0], size[1]))
}

/// OURS: the logo's hit rect. It draws nothing; a click (release inside)
/// notifies `Activated`.
#[derive(Debug, Default)]
struct LogoHit {
    state: crate::game::widgets::button::ButtonState,
}

impl Control for LogoHit {
    fn draw(&self, _: &FrameView<'_>, _: &mut DrawList, _: &mut Resources) {}

    /// Its top reaches into the borderless window's drag strip, where the user
    /// drags the window; the client's logo takes no click.
    fn yields_drag_strip(&self) -> bool {
        true
    }

    fn event(&mut self, view: &FrameView<'_>, ev: FrameEvent) -> Option<Notify> {
        self.state
            .on(ev, view.enabled)
            .then_some(Notify::Activated(view.id))
    }
}

fn add(
    tree: &mut Tree,
    parent: FrameId,
    (code, name): (u32, &'static str),
    r: Rect,
    control: Box<dyn Control>,
    flags: u32,
) -> FrameId {
    let id = tree.add_anchored(parent, FrameSpec::new(r, control), flags);
    tree.set_identity(id, Some(code), Some(name));
    id
}

/// A static text frame, mouse-disabled as the client's are.
fn label(
    tree: &mut Tree,
    parent: FrameId,
    frame: (u32, &'static str),
    id: u32,
    r: Rect,
) -> FrameId {
    let text = Label::new(
        LabelText::client(id),
        TextSource::Authored(id),
        LABEL_STYLE,
        0,
        LayoutFlags(LayoutFlags::V_CENTRE | LayoutFlags::NO_WRAP),
    );
    let l = add(tree, parent, frame, r, Box::new(text), LEFT | TOP);
    tree.set_mouse_enabled(l, false);
    l
}

/// Builds the login screen under `parent` (`PregameUi`'s root-filling screen
/// frame), then places it ([`LoginScreen::place`]: measured text sizes and,
/// with `forms`, the form sections); the initial key focus is the (empty)
/// account field.
pub fn build_login(
    tree: &mut Tree,
    res: &mut Resources,
    parent: FrameId,
    forms: Option<&UiForms>,
    mobile: bool,
) -> LoginScreen {
    let whole = tree.rect(parent).unwrap_or_default();
    let all = LEFT | RIGHT | TOP | BOTTOM;
    let frame = tree.add_anchored(
        parent,
        FrameSpec::new(
            rect(0.0, 0.0, whole.w, whole.h),
            Box::new(LoginFrame { logo: DEFAULT_LOGO }),
        ),
        all,
    );
    tree.set_mouse_enabled(frame, false);
    // OURS: the logo's hit rect, first and lowest so every other child keeps
    // its hits (the logo draws behind them all).
    let logo = add(
        tree,
        frame,
        frames::screen::EDEN_LOGO,
        logo_hit_rect(DEFAULT_LOGO, [whole.w, whole.h]),
        Box::new(LogoHit::default()),
        TOP,
    );
    tree.set_layer(logo, LOGO_HIT_LAYER);

    let [dialog, options] = build_screen_children(tree, frame, [whole.w, whole.h], mobile);

    let panel = add(
        tree,
        dialog,
        frames::dialog::LOGIN,
        rect(0.0, 0.0, PANEL_SIZE[0], PANEL_SIZE[1]),
        Box::new(Container("login-panel")),
        LEFT | TOP,
    );
    // The panel is on layer −1; the dialog's other children stay at 0 (the territory row
    // is not built).
    tree.set_layer(panel, -1);
    tree.set_mouse_enabled(panel, false);
    let Panel {
        labels,
        account,
        remember,
        password,
        remember_pass,
        tip,
    } = build_panel(tree, panel);

    let login = add(
        tree,
        dialog,
        frames::dialog::BTN_LOGIN,
        rect(0.0, 145.0, 100.0, BUTTON_H),
        Box::new(
            Button::new(
                LabelText::client(string_ids::LOGIN),
                TextSource::Authored(string_ids::LOGIN),
                ButtonSkin::Primary,
            )
            .with_style(LOGIN_STYLE),
        ),
        LEFT | TOP,
    );
    // `BtnLogin` takes Enter ahead of a focused edit ([`LOGIN_STYLE`]).
    let links = build_links(tree, dialog);
    // Last, so it paints over the panel. A fixed rect (no anchor), kept in
    // place by `place_caps_tip`.
    let caps_tip = tree.add(dialog, FrameSpec::new(Rect::default(), Box::new(tip)));
    tree.set_mouse_enabled(caps_tip, false);

    let ids = LoginScreen {
        frame,
        logo,
        dialog,
        panel,
        login,
        options,
        links,
        labels,
        account,
        password,
        remember,
        remember_pass,
        caps_tip,
        mobile,
    };
    ids.place(tree, res, forms);
    tree.set_key_focus(Some(account));
    // Disabled on the empty form, as the client starts it.
    ids.refresh(tree);
    ids
}

/// The login screen's children at `[ActFrLogin]`'s numbers for a `w × h` frame
/// (the form's arithmetic at design size, `forms.rs`). Returns `[dialog,
/// OptionsBtn]`. Pending: form.
///
/// Added with these layers, less `HideUi`: the dialog, `OptionsBtn` (1), `BottomBar` (−1),
/// `Motd`. Siblings paint by layer, then creation order: the bar, the dialog, `Motd`,
/// `OptionsBtn`.
///
/// `mobile` (pref flag `0x71`): the dialog is `[ActDlgLoginMobile]`'s size at
/// `[ActFrLoginMobile]`'s `Login=0,123,0,0,ht` (centred across, 123 down), and
/// there is no `Motd`.
fn build_screen_children(
    tree: &mut Tree,
    frame: FrameId,
    [w, h]: [Unit; 2],
    mobile: bool,
) -> [FrameId; 2] {
    let [dw, _] = SCREEN_DESIGN;
    let centre_x = |x: Unit, fw: Unit| w * 0.5 - dw * 0.5 + x - fw * 0.5;
    // `Login=310,200,0,0,t`: no x lock, so centred on 310 of 1024. A
    // captionless dialog: skin 134710, no title strip, client border `[14, 10,
    // 14, 16]`.
    let dialog_rect = if mobile {
        let [lw, lh] = DIALOG_SIZE_MOBILE;
        rect((w - lw) * 0.5, MOBILE_LOGIN_TOP, lw, lh)
    } else {
        let [lw, lh] = DIALOG_SIZE;
        rect(centre_x(310.0, lw), 200.0, lw, lh)
    };
    let dialog = add(
        tree,
        frame,
        frames::screen::LOGIN,
        dialog_rect,
        Box::new(Window::new(
            LabelText::client(string_ids::LOGIN),
            TextSource::Authored(string_ids::LOGIN),
            0,
            [0; 4],
        )),
        TOP,
    );
    // `OptionsBtn=892,734,120,32,rzb`: the Options screen is not built.
    let options = add(
        tree,
        frame,
        frames::screen::OPTIONS_BTN,
        rect(w - 132.0, h - 34.0, 120.0, BUTTON_H),
        Box::new(Button::new(
            LabelText::client(string_ids::OPTIONS),
            TextSource::Authored(string_ids::OPTIONS),
            ButtonSkin::Standard,
        )),
        RIGHT | BOTTOM,
    );
    tree.set_layer(options, 1);
    // `BottomBar=0,730,1024,38,lbr`: the nav-bar art.
    let bar = add(
        tree,
        frame,
        frames::screen::BOTTOM_BAR,
        rect(0.0, h - 38.0, w, 38.0),
        Box::new(BottomBar),
        LEFT | RIGHT | BOTTOM,
    );
    tree.set_layer(bar, -1);
    tree.set_mouse_enabled(bar, false);
    // `Motd=540,190,380,0,t`: its zero height is the native size, `[Motd]`'s
    // `DefSize` 340 (the form's default size) plus the motd's 16-unit client
    // border top and bottom. The motd draws its backdrop
    // (`super::motd::MotdFrame`); its children are `super::motd::Motd`'s,
    // built after this (`PregameUi::switch`).
    if mobile {
        return [dialog, options];
    }
    let _ = add(
        tree,
        frame,
        frames::screen::MOTD,
        rect(
            centre_x(540.0 + 190.0, 380.0),
            190.0,
            380.0,
            super::motd::SIZE[1] + 2.0 * super::motd::BORDER,
        ),
        Box::new(super::motd::MotdFrame),
        TOP,
    );
    [dialog, options]
}

/// The URLs the login links open in the client.
pub mod link_urls {
    /// `BtnForgot`.
    pub const FORGOT: &str = "https://account.arena.net/password-reset";
    /// `UrlSupport`.
    pub const SUPPORT: &str = "https://help.guildwars.com/hc";
    /// Every URL a login link may open: the shell opens nothing else.
    /// (`BtnCreate` opens the account-create dialog instead; the client
    /// launches a URL there only for language 7 in territory 5 or 6.)
    pub const ALL: [&str; 4] = [FORGOT, SUPPORT, ACCOUNT_SITE, STORE];
    /// Character select's `Purchase` without the in-game shop.
    pub const STORE: &str = "http://store.guildwars.com";
    /// The account-create key page's `AmEuExplain2` link
    /// (`super::account_create::ACCOUNT_SITE`).
    pub const ACCOUNT_SITE: &str = super::super::account_create::ACCOUNT_SITE;
}

/// The four links at `20,236` / `20,262` / `20,288` / `20,314`, each with
/// the bullet and the hand cursor. Three are gold; `UrlSupport` keeps the text button's
/// blue. See [`link_urls`]. Pending: form (their widths are native).
fn build_links(tree: &mut Tree, dialog: FrameId) -> [FrameId; 4] {
    use frames::dialog as d;
    [
        (d::BTN_CREATE, string_ids::CREATE, 236.0, Some(LINK_GOLD)),
        (d::BTN_FORGOT, string_ids::FORGOT, 262.0, Some(LINK_GOLD)),
        (
            d::BTN_NET_DIAG,
            string_ids::NET_DIAG,
            288.0,
            Some(LINK_GOLD),
        ),
        (d::URL_SUPPORT, string_ids::SUPPORT, 314.0, None),
    ]
    .map(|(frame, id, y, colours)| {
        let link = TextButton::new(LabelText::client(id), TextSource::Authored(id));
        let link = match colours {
            Some(c) => link.with_colours(c),
            None => link,
        }
        .with_bullet();
        let id = add(
            tree,
            dialog,
            frame,
            rect(20.0, y, 370.0, 20.0),
            Box::new(link),
            LEFT | TOP,
        );
        // The hand cursor.
        tree.set_cursor(id, Some(CursorKind::System(SystemCursor::Hand)));
        id
    })
}

/// `ActCtlLogin`'s frames, as [`build_panel`] makes them.
struct Panel {
    labels: [FrameId; 2],
    account: FrameId,
    remember: FrameId,
    password: FrameId,
    remember_pass: FrameId,
    tip: CapsLockTip,
}

/// `ActCtlLogin`'s children in creation order, at `[ActCtlLogin]`'s
/// numbers; text-sized heights are stand-ins until [`LoginScreen::place`]
/// measures them.
fn build_panel(tree: &mut Tree, panel: FrameId) -> Panel {
    use frames::panel as p;
    let txt_account = label(
        tree,
        panel,
        p::TXT_ACCOUNT,
        string_ids::ACCOUNT,
        rect(3.0, 0.0, LABEL_W, TEXT_H),
    );
    let mut edit = EditBox::new();
    edit.set_max_char_count(ACCOUNT_MAX_CHAR_COUNT);
    edit.set_validator(Some(account_invalid));
    let account = add(
        tree,
        panel,
        p::EDIT_ACCOUNT,
        rect(0.0, 21.0, 300.0, 20.0),
        Box::new(edit),
        LEFT | TOP,
    );
    let check = CheckBox::new(
        LabelText::client(string_ids::REMEMBER),
        TextSource::Authored(string_ids::REMEMBER),
        false,
    );
    let remember = add(
        tree,
        panel,
        p::BTN_REMEMBER,
        rect(3.0, 48.0, LABEL_W, CHECK_SIZE),
        Box::new(check),
        LEFT | TOP,
    );
    let txt_password = label(
        tree,
        panel,
        p::TXT_PASSWORD,
        string_ids::PASSWORD,
        rect(3.0, 75.0, LABEL_W, TEXT_H),
    );
    // `BtnRememberPass=3,122,0,0`, created between `TxtPassword` and
    // `EditPassword` (desktop: credential storage is always present).
    let remember_pass = add(
        tree,
        panel,
        p::BTN_REMEMBER_PASS,
        rect(3.0, 122.0, LABEL_W, CHECK_SIZE),
        Box::new(CheckBox::new(
            LabelText::client(string_ids::REMEMBER_PASS),
            TextSource::Authored(string_ids::REMEMBER_PASS),
            false,
        )),
        LEFT | TOP,
    );
    let field = CredentialEdit::new(PASSWORD_MAX_CHAR_COUNT);
    let tip = field.caps_tip();
    let password = add(
        tree,
        panel,
        p::EDIT_PASSWORD,
        rect(0.0, 95.0, 300.0, 20.0),
        Box::new(field),
        LEFT | TOP,
    );
    Panel {
        labels: [txt_account, txt_password],
        account,
        remember,
        password,
        remember_pass,
        tip,
    }
}

#[cfg(test)]
pub(super) mod tests;
