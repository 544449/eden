//! The client's account-create screen, opened by the login screen's "Create
//! Account or Add Access Key" link.
//!
//! | Here | Client (and the forms file 96337) |
//! |---|---|
//! | [`Page::Choose`] | state 1, the first: `Login` (default text style 8, strings `0xa0`–`0xa2`), `BtnNext`, `BtnCancel`, title `0x4e` |
//! | [`Page::Key`] | state 0: `CdKey`, `BtnEnterNext`, `BtnCancel`, title `0x8f` |
//! | buttons | Next / Cancel: strings `0x1c` / `0x18` |
//! | placement | forms `[ActCreate-Base]` (`TopBarText`, the buttons, `Login` / `CdKey` at the screen-scaled `400, 305`), `[ActCreate-CreateLogin]` (`Header`, `BorderAdd` / `BtnAdd`, `BorderCreate` / `BtnCreate`, `Auth`), `[ActCtlLogin]` (`Auth`'s labels and edits) |
//! | banner | the banner (`[ActCreate-CreateLogin]` 85, 5, 512 x 64): file 192400 at `{512, 64}` |
//! | key page | `[ActCdKey]` (640 x 435): five key-group edits (110 wide) with `TxtSeparator` dashes at y 310 |
//!
//! Assumed: the two choices are exclusive (a radio pair, neither checked at
//! first); "Create a new \[game\] account." leads to the key page (state 0);
//! the existing-account branch's Next is the portal login. Not drawn: the
//! banner (its art is not known), the background art's colour adjust, the
//! remember boxes of `[ActCtlLogin]`.
//!
//! **Sends**: the key page's Next asks
//! for `CtoA 28` ([`AccountCreateEvent::CheckKey`]); its answer is
//! [`AccountCreateDialog::key_answer`]. Still disabled: Next on the
//! existing-account choice (a login) and the accepted page's send (`CtoA 30`
//! / `3` need the password hash). The account name, the password and the
//! key are content: never logged, never written.

use std::cell::Cell;

use eden_client::ui_forms::UiForms;
use eden_client::ui_strings::StringKey;

use super::super::layout::{FramePosition, frame_flags};
use super::super::measure::{Measure, string_size};
use super::super::skills_window::parts::BOX_ART;
use super::super::skin;
use super::super::strings::TextSlot;
use super::super::text::{self as game_ui_text, LabelText, LayoutFlags, SlotValue, TextRequest};
use super::super::widgets::button::ButtonState;
use super::super::widgets::check_box::CheckBox;
use super::super::widgets::edit_box::{CredentialEdit, EditBox, PASSWORD_MAX_CHAR_COUNT};
use super::super::widgets::label::Label;
use super::super::{
    Blend, Control, DrawList, FrameEvent, FrameId, FrameSpec, FrameView, Notify, Rect, Resources,
    TextSource, Tree, Unit,
};
use super::key_entry::KeyEntry;
use super::login::{ACCOUNT_MAX_CHAR_COUNT, account_invalid, string_ids as login_ids};

/// The client's string ids.
pub mod text {
    /// State 1's title.
    pub const TITLE_CHOOSE: u32 = 0x4e;
    /// State 0's title.
    pub const TITLE_KEY: u32 = 0x8f;
    /// The heading ("Please choose between the following options:").
    pub const HEADING: u32 = 0xa0;
    /// "Add the Access Key to an existing \[game\] account."
    pub const EXISTING: u32 = 0xa1;
    /// "Create a new \[game\] account."
    pub const CREATE: u32 = 0xa2;
    /// The next button's text.
    pub const NEXT: u32 = 0x1c;
    /// The cancel button's text.
    pub const CANCEL: u32 = 0x18;
    /// The previous button's text.
    pub const PREV: u32 = 0x1b;
    /// State 5's title ("Create Account").
    pub const TITLE_ACCEPTED: u32 = 0x124;
    /// State 2's title.
    pub const TITLE_EMAIL: u32 = 0x4c;
    /// The create button's text.
    pub const CREATE_BUTTON: u32 = 0x1bf;
    /// The e-mail page: `EmailPolicyText` (style 8), `EmailAgeText` (style 8),
    /// `EmailExplain`, then the labels `EmailText`, `EmailVerifyText`,
    /// `PasswordText`, `PasswordVerifyText`.
    pub const EMAIL_TEXTS: [u32; 7] = [0x36, 0x135a3, 0x7ac5, 0x37, 0x38, 0xac, 0x39];
    /// The check rows' texts, `ErrorEmail`,
    /// `ErrorEmailVerify`, `ErrorPassword` (its `%num1%` is 7) and
    /// `ErrorPasswordVerify`.
    pub const CHECK_TEXTS: [u32; 4] = [0x34, 0x81, 0x129, 0x35];
    /// `ErrorPassword`'s `%num1%`.
    pub const PASSWORD_MIN: u32 = 7;
    /// The region buttons `BtnAmerica`, `BtnEurope`, `BtnKorea`, `BtnJapan`, `BtnChina`.
    pub const REGIONS: [u32; 5] = [0x3e, 0x3f, 0x41, 0x40, 0x881f];
    /// The header per region button, in [`REGIONS`]' order (codes `0x10`,
    /// `0x12`, `0x13`, `0x14`, `0x11`).
    pub const REGION_HEADERS: [u32; 5] = [0x7ac6, 0x7ac7, 0x7a04, 0x7a05, 0x8820];
    /// `AmEuExplain2`: string `0x6d2b` with the account site's URL.
    pub const ACCOUNT_SITE_LINE: u32 = 0x6d2b;
}

/// [`text::ACCOUNT_SITE_LINE`]'s `%str1%` and its link: the account site, which
/// a click opens.
pub const ACCOUNT_SITE: &str = "https://account.arena.net";
/// The China button's index in [`text::REGIONS`]: it hides the key entry and
/// [`text::ACCOUNT_SITE_LINE`].
const CHINA: usize = 4;

/// The screen's code under the login screen (Eden's).
pub const CODE: u32 = 0x1a;
/// Next's style (Assumed: as the character create's `StateButtonNext`).
pub const NEXT_STYLE: u32 = 0x4_4000;
/// Cancel's style (Assumed: as the character create's).
pub const CANCEL_STYLE: u32 = 0x4_2000;
/// The page's default text style 8: Header2, gold.
pub const PAGE_STYLE: u32 = 8;
/// The heading's colour: style 9 `BannerSub`'s gold `0xebd7a0` at the page's
/// style 8 size (Assumed: the heading is gold, the labels cream).
pub const HEADING_GOLD: [u8; 4] = [0xeb, 0xd7, 0xa0, 0xff];
/// The banner's art (512 x 64, the heroes on a red sky, framed).
pub const BANNER_ART: u32 = 192_400;
/// The two e-mail edits' maximum length.
pub const EMAIL_MAX_CHAR_COUNT: u32 = 0x40;

/// The forms the screen reads.
mod form {
    /// The screen.
    pub(super) const BASE: &str = "ActCreate-Base";
    /// Page 1.
    pub(super) const CREATE_LOGIN: &str = "ActCreate-CreateLogin";
    /// Page 1's `Auth`.
    pub(super) const CTL_LOGIN: &str = "ActCtlLogin";
    /// The key page (`CdKey`).
    pub(super) const CD_KEY: &str = "ActCdKey";
    /// The e-mail page (`Email`).
    pub(super) const CR_EMAIL: &str = "ActCrEmail";
}

/// A control's form rect, `x, y, w, h` (design units), with the retail
/// value as the fallback when the forms file is not had.
pub(super) fn ctl(
    forms: Option<&UiForms>,
    form: &'static str,
    name: &'static str,
    retail: [i16; 4],
) -> [Unit; 4] {
    let control = forms
        .and_then(|f| f.form(form))
        .and_then(|f| f.control(name));
    let rect = match control {
        Some(control) => [
            control.pos[0],
            control.pos[1],
            i16::try_from(control.size[0]).unwrap_or(i16::MAX),
            i16::try_from(control.size[1]).unwrap_or(i16::MAX),
        ],
        None => retail,
    };
    rect.map(Unit::from)
}

/// A form's `DefSize`, with the retail value as the fallback.
pub(super) fn def_size(forms: Option<&UiForms>, form: &'static str, retail: [u16; 2]) -> [Unit; 2] {
    forms
        .and_then(|f| f.form(form))
        .map_or(retail, |f| f.def_size)
        .map(Unit::from)
}

/// A text row's height where the form gives size 0, design units.
const TEXT_H: Unit = 20.0;

/// Which page is up.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Page {
    /// State 1: add the key to an existing account, or create one.
    Choose,
    /// State 0: the access key.
    Key,
    /// The key is known. Shown as state 5: its title `0x124`, `BtnPrev` and
    /// `BtnAddKey`; its create-or-add page content is not built; its `BtnAddKey`
    /// goes on to [`Self::Email`] (Assumed).
    Accepted,
    /// State 2, `Email` (`[ActCrEmail]`): the new account's e-mail and
    /// password, `BtnCreate` (disabled: `CtoA 3` needs the password hash and a
    /// live permit) and `BtnPrev`.
    Email,
}

/// What a notify did.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum AccountCreateEvent {
    /// Cancel: close the screen.
    Cancel,
    /// `SiteLine`'s click: open [`ACCOUNT_SITE`].
    OpenAccountSite,
    /// The key page's Next (`BtnEnterNext`): check
    /// the key ([`AccountCreateDialog::take_key`]).
    CheckKey,
}

/// The screen frame: draws nothing of its own (the login screen's scene
/// and bottom bar stay under it).
#[derive(Debug)]
struct Screen;

impl Control for Screen {
    fn kind(&self) -> &'static str {
        "account_create"
    }

    fn draw(&self, _view: &FrameView<'_>, _out: &mut DrawList, _res: &mut Resources) {}
}

/// The page frame (`CdKey`, the create-or-add page, `Email`, `Login`): the pregame
/// panel (`fileId 164437`, [`art::pregame_panel`]) over the frame, its client
/// inset by [`art::PANEL_MARGINS`]. Assumed: the page's controls lie in that
/// client area, so the panel is the page grown by the margins.
///
/// [`art::pregame_panel`]: super::char_create::art::pregame_panel
/// [`art::PANEL_MARGINS`]: super::char_create::art::PANEL_MARGINS
#[derive(Debug, Default)]
pub(super) struct PageFrame {
    /// The page's background art, if it has one ([`page_art`]).
    art: Option<PageArt>,
}

/// The key page's and the e-mail page's background art (files 191400 and
/// 191398), hue and saturation adjusted, drawn op 7 on content layer 1 over a
/// band 380 high at the frame's top, its width the frame's less 8 on the right.
#[derive(Clone, Copy, Debug, PartialEq)]
struct PageArt {
    file: u32,
    /// `[hue, saturation]`.
    shift: [f32; 2],
}

impl PageFrame {
    /// A page with background art: `file` through the colour adjust `shift`
    /// (`[hue, saturation]`).
    pub(super) const fn with_art(file: u32, shift: [f32; 2]) -> Self {
        Self {
            art: Some(PageArt { file, shift }),
        }
    }
}

/// The art band's height and its right inset.
const ART_BAND: [Unit; 2] = [380.0, 8.0];

/// The background art of `page` (only the key and e-mail pages have one).
fn page_art(page: Page) -> Option<PageArt> {
    match page {
        Page::Key => Some(PageArt {
            file: 191_400,
            shift: [0.0, 1.0],
        }),
        Page::Email => Some(PageArt {
            file: 191_398,
            shift: [-3.0, 1.0],
        }),
        Page::Choose | Page::Accepted => None,
    }
}

impl Control for PageFrame {
    fn kind(&self) -> &'static str {
        "account_create_page"
    }

    fn draw(&self, view: &FrameView<'_>, out: &mut DrawList, res: &mut Resources) {
        use super::char_create::art::{PANEL_MARGINS, pregame_panel};
        let page = view.rect;
        let [left, top, right, bottom] = PANEL_MARGINS.map(|v| v * view.scale.px_per_unit);
        let outer = Rect::new(
            page.x - left,
            page.y - top,
            page.w + left + right,
            page.h + top + bottom,
        );
        pregame_panel(out, res, outer, view.scale, 0xff);
        let Some(art) = self.art else {
            return;
        };
        let Some((tex, _)) = res.image_hue_adjusted(art.file, art.shift) else {
            return;
        };
        let [band, inset] = ART_BAND.map(|v| v * view.scale.px_per_unit);
        let rect = Rect::new(page.x, page.y, (page.w - inset).max(0.0), band);
        out.push_quad(
            view.scale.to_device(rect),
            [0.0, 0.0, 1.0, 1.0],
            tex,
            [0xff; 4],
            Blend::Alpha,
        );
    }
}

/// The dark ground inside a rounded box (OURS: the client's is not known;
/// [`BOX_ART`]'s own body is nearly clear), inset by [`FILL_INSET`] so it stays
/// inside the art's rounded corners (a full-rect fill drew square corners past
/// the art's alpha).
const PANEL_FILL: [u8; 4] = [0, 0, 0, 0xc0];
/// [`PANEL_FILL`]'s inset, units: the art's corner radius.
const FILL_INSET: Unit = 3.0;

/// A rounded box: [`PANEL_FILL`] inset by [`FILL_INSET`], then [`BOX_ART`]
/// over it with its alpha.
fn dark_box(out: &mut DrawList, res: &mut Resources, r: Rect, scale: &super::super::UiScale) {
    let i = FILL_INSET * scale.px_per_unit;
    let fill = Rect::new(
        r.x + i,
        r.y + i,
        (r.w - 2.0 * i).max(0.0),
        (r.h - 2.0 * i).max(0.0),
    );
    skin::solid(out, fill, scale, PANEL_FILL);
    skin::nine_slice(out, res, BOX_ART, r, scale, [0xff; 4], Blend::Alpha);
}

/// A panel (`BorderAdd` / `BorderCreate`): [`dark_box`] over its rect.
#[derive(Debug)]
pub(super) struct Panel;

impl Control for Panel {
    fn kind(&self) -> &'static str {
        "border_box"
    }

    fn draw(&self, view: &FrameView<'_>, out: &mut DrawList, res: &mut Resources) {
        dark_box(out, res, view.rect, view.scale);
    }
}

/// The banner (512 x 64): [`BANNER_ART`], drawn whole (UV 0..1, size `{512,
/// 64}`); its rounded frame is in the art.
#[derive(Debug)]
struct Banner;

impl Control for Banner {
    fn kind(&self) -> &'static str {
        "account_create_banner"
    }

    fn draw(&self, view: &FrameView<'_>, out: &mut DrawList, res: &mut Resources) {
        skin::image(
            out,
            res,
            BANNER_ART,
            None,
            view.rect,
            view.scale,
            [255; 4],
            Blend::Alpha,
        );
    }
}

/// The e-mail page's check icons: 32² cells in 64²; cells 0 / 1 a check (dim,
/// bright), 2 / 3 a stop.
pub const CHECK_ART: u32 = 157_942;

/// An `Error*Img` icon: [`CHECK_ART`] cell 1 when its rule holds, 3 when not.
#[derive(Debug)]
struct CheckIcon {
    ok: bool,
}

impl Control for CheckIcon {
    fn kind(&self) -> &'static str {
        "image"
    }

    fn draw(&self, view: &FrameView<'_>, out: &mut DrawList, res: &mut Resources) {
        let list = super::super::skills_window::parts::ImageList {
            file: CHECK_ART,
            cell: [32, 32],
            sheet: [64, 64],
        };
        list.draw(if self.ok { 1 } else { 3 }, view.rect, view, out, res);
    }
}

/// The e-mail address check: the lower-cased text, every unit one of `a`–`z`,
/// `0`–`9`, `+ -. @ _`, matching the pattern `"*@*.*"`: text, one `@`, text, a
/// `.`, text. Assumed: each `*` takes at least one unit and the last unit is a
/// letter.
pub fn email_valid(units: &[u16]) -> bool {
    let lower: Vec<u16> = units
        .iter()
        .map(|&u| match u {
            0x41..=0x5a => u | 0x20,
            _ => u,
        })
        .collect();
    let char_ok =
        |u: u16| matches!(u, 0x61..=0x7a | 0x30..=0x39 | 0x2b | 0x2d | 0x2e | 0x40 | 0x5f);
    if lower.is_empty() || !lower.iter().all(|&u| char_ok(u)) {
        return false;
    }
    let mut parts = lower.split(|&u| u == 0x40);
    let (Some(local), Some(domain), None) = (parts.next(), parts.next(), parts.next()) else {
        return false;
    };
    let Some(dot) = domain.iter().rposition(|&u| u == 0x2e) else {
        return false;
    };
    !local.is_empty()
        && dot > 0
        && dot < domain.len().saturating_sub(1)
        && lower.last().is_some_and(|&u| matches!(u, 0x61..=0x7a))
}

/// `AmEuExplain2`: a multi-line text with the account site's link; a click opens it
/// (OURS: the whole line takes the click, the client's takes its `<a>` run).
#[derive(Debug)]
pub(super) struct SiteLine {
    id: u32,
    text: LabelText,
    state: ButtonState,
}

impl SiteLine {
    fn new() -> Self {
        Self::with_text(text::ACCOUNT_SITE_LINE)
    }

    /// The same control over string `id` (Edit Account's `PlayNCExplain`).
    pub(super) fn with_text(id: u32) -> Self {
        Self {
            id,
            text: LabelText::client(id),
            state: ButtonState::default(),
        }
    }
}

impl Control for SiteLine {
    fn kind(&self) -> &'static str {
        "label"
    }

    fn text_source(&self) -> TextSource {
        TextSource::Authored(self.id)
    }

    fn draw(&self, view: &FrameView<'_>, out: &mut DrawList, res: &mut Resources) {
        let Some((now, generation)) = self.text.resolve(res) else {
            return;
        };
        let slots = [SlotValue::Authored(ACCOUNT_SITE)];
        let req = TextRequest {
            text: now.rich(),
            rect: view.rect,
            style: u32::MAX,
            extra_effects: 0,
            colour: None,
            flags: LayoutFlags(0),
            hovered_anchor: None,
            slots: &slots,
            frame: view.id,
            generation,
        };
        game_ui_text::frame_text(out, res, &req, view);
    }

    fn event(&mut self, view: &FrameView<'_>, ev: FrameEvent) -> Option<Notify> {
        self.state
            .on(ev, view.enabled)
            .then_some(Notify::Activated(view.id))
    }
}

/// The open screen.
#[derive(Debug)]
pub struct AccountCreateDialog {
    /// The screen frame.
    pub window: FrameId,
    page: Page,
    /// The page frame (`Login` / `CdKey`).
    content: FrameId,
    /// The banner.
    banner: FrameId,
    title: FrameId,
    heading: FrameId,
    panels: [FrameId; 2],
    /// The two choices: existing, create.
    pub choices: [FrameId; 2],
    labels: [FrameId; 2],
    /// The account name ([`EditBox`]).
    pub account: FrameId,
    /// The password ([`CredentialEdit`]).
    pub password: FrameId,
    /// The access key entry, `[ActCdKey]` ([`KeyEntry`]).
    pub key: KeyEntry,
    /// The region buttons, in [`text::REGIONS`]' order.
    pub regions: [FrameId; 5],
    /// `AmEuExplain2` (`SiteLine`).
    pub site_line: FrameId,
    /// Next.
    pub next: FrameId,
    /// Cancel.
    pub cancel: FrameId,
    /// `BtnPrev` (state 5).
    pub prev: FrameId,
    /// A key check is out (Next disabled until its answer).
    checking: bool,
    /// [`text::EMAIL_TEXTS`]' labels.
    email_texts: [FrameId; 7],
    /// `EmailEdit`, `EmailVerifyEdit` ([`EditBox`], 0x40), `PasswordEdit`,
    /// `PasswordVerifyEdit` ([`CredentialEdit`]).
    email_edits: [FrameId; 4],
    /// `[ActCrEmail]`'s `Border`.
    email_border: FrameId,
    /// The four check rows (text, icon).
    checks: [(FrameId, FrameId); 4],
    /// `BtnCreate` (disabled).
    create: FrameId,
    /// `EmailPolicyText` / `EmailAgeText`'s heights. Their form height is 0, so
    /// the client's text control takes its native (wrapped) height;
    /// [`Self::measure`] keeps them.
    texts_h: Cell<[Unit; 2]>,
    /// Both heights were measured from landed strings; a landing or a language
    /// change ([`Self::remeasure`]) clears it.
    measured: Cell<bool>,
}

fn add(tree: &mut Tree, parent: FrameId, control: Box<dyn Control>) -> FrameId {
    tree.add_anchored(
        parent,
        FrameSpec::new(Rect::default(), control),
        frame_flags::LEFT | frame_flags::TOP,
    )
}

fn label(tree: &mut Tree, parent: FrameId, id: u32, flags: u32, style: u32) -> FrameId {
    let f = add(
        tree,
        parent,
        Box::new(Label::new(
            LabelText::Client(TextSlot::new(StringKey::Id(id))),
            TextSource::Authored(id),
            style,
            0,
            LayoutFlags(flags),
        )),
    );
    tree.set_mouse_enabled(f, false);
    f
}

fn check(tree: &mut Tree, parent: FrameId, id: u32) -> FrameId {
    add(
        tree,
        parent,
        Box::new(CheckBox::new(
            LabelText::client(id),
            TextSource::Authored(id),
            false,
        )),
    )
}

/// A nav button, labelled as plain text as the character create's
/// (`char_create::nav_button`: `0x1b` "< Back" keeps its `<`).
fn button(tree: &mut Tree, parent: FrameId, id: u32, style: u32) -> FrameId {
    add(tree, parent, super::char_create::nav_button(id, style))
}

/// The account name's edit box, preset with `account`.
fn account_edit(tree: &mut Tree, parent: FrameId, account: &[u16]) -> FrameId {
    let mut edit = EditBox::new();
    edit.set_max_char_count(ACCOUNT_MAX_CHAR_COUNT);
    edit.set_validator(Some(account_invalid));
    let _ = edit.set_text(account);
    add(tree, parent, Box::new(edit))
}

/// A plain edit box of at most `max` characters.
fn edit_box(tree: &mut Tree, parent: FrameId, max: u32) -> FrameId {
    let mut edit = EditBox::new();
    edit.set_max_char_count(max);
    add(tree, parent, Box::new(edit))
}

/// One of [`text::EMAIL_TEXTS`]' labels.
fn email_text(tree: &mut Tree, parent: FrameId, id: u32) -> FrameId {
    let (style, flags) = match id {
        0x36 | 0x135a3 => (PAGE_STYLE, 0),
        0x7ac5 => (0, 0),
        // The field labels end at their x (`tr`): right-aligned.
        _ => (0, LayoutFlags::RIGHT | LayoutFlags::V_CENTRE),
    };
    label(tree, parent, id, flags, style)
}

/// One of [`text::CHECK_TEXTS`]' error rows and its icon.
fn check_row(tree: &mut Tree, parent: FrameId, id: u32) -> (FrameId, FrameId) {
    let key = if id == text::CHECK_TEXTS[2] {
        StringKey::numbered(id, &[text::PASSWORD_MIN]).unwrap_or(StringKey::Id(id))
    } else {
        StringKey::Id(id)
    };
    let row = add(
        tree,
        parent,
        Box::new(Label::new(
            LabelText::Client(TextSlot::new(key)),
            TextSource::Authored(id),
            0,
            0,
            LayoutFlags(LayoutFlags::V_CENTRE),
        )),
    );
    tree.set_mouse_enabled(row, false);
    let icon = add(tree, parent, Box::new(CheckIcon { ok: false }));
    tree.set_mouse_enabled(icon, false);
    (row, icon)
}

impl AccountCreateDialog {
    /// Opens over `parent` (the login screen's frame), on [`Page::Choose`], its
    /// account name preset with `account` (the remembered account).
    pub fn open(
        tree: &mut Tree,
        parent: FrameId,
        forms: Option<&UiForms>,
        account: &[u16],
    ) -> Self {
        // Not modal: a
        // modal frame takes every press, the caption strip's included
        // (`window_chrome::game_takes`); the login dialog is hidden under it.
        let spec = FrameSpec::new(Rect::default(), Box::new(Screen));
        let window = tree.add(parent, spec);
        tree.set_identity(window, Some(CODE), None);
        let title = label(
            tree,
            window,
            text::TITLE_CHOOSE,
            LayoutFlags::H_CENTRE | LayoutFlags::V_CENTRE,
            PAGE_STYLE,
        );
        let content = add(tree, window, Box::new(PageFrame::default()));
        let banner = add(tree, content, Box::new(Banner));
        let panels = [
            add(tree, content, Box::new(Panel)),
            add(tree, content, Box::new(Panel)),
        ];
        let heading = label(tree, content, text::HEADING, 0, PAGE_STYLE);
        if let Some(l) = tree.control_mut::<Label>(heading) {
            l.set_colour(Some(HEADING_GOLD));
        }
        let choices = [
            check(tree, content, text::EXISTING),
            check(tree, content, text::CREATE),
        ];
        let v = LayoutFlags::V_CENTRE;
        let labels = [
            label(tree, content, login_ids::ACCOUNT, v, PAGE_STYLE),
            label(tree, content, login_ids::PASSWORD, v, PAGE_STYLE),
        ];
        let account = account_edit(tree, content, account);
        let password = add(
            tree,
            content,
            Box::new(CredentialEdit::new(PASSWORD_MAX_CHAR_COUNT)),
        );
        let key = KeyEntry::new(tree, content);
        let regions = text::REGIONS.map(|id| check(tree, content, id));
        let site_line = add(tree, content, Box::new(SiteLine::new()));
        let next = button(tree, window, text::NEXT, NEXT_STYLE);
        let cancel = button(tree, window, text::CANCEL, CANCEL_STYLE);
        let prev = button(tree, window, text::PREV, CANCEL_STYLE);
        let create = button(tree, window, text::CREATE_BUTTON, NEXT_STYLE);
        let email_border = add(tree, content, Box::new(Panel));
        let email_texts = text::EMAIL_TEXTS.map(|id| email_text(tree, content, id));
        let checks = text::CHECK_TEXTS.map(|id| check_row(tree, content, id));
        let email_edits = [
            edit_box(tree, content, EMAIL_MAX_CHAR_COUNT),
            edit_box(tree, content, EMAIL_MAX_CHAR_COUNT),
            add(
                tree,
                content,
                Box::new(CredentialEdit::new(PASSWORD_MAX_CHAR_COUNT)),
            ),
            add(
                tree,
                content,
                Box::new(CredentialEdit::new(PASSWORD_MAX_CHAR_COUNT)),
            ),
        ];
        tree.raise_top_level(window);
        let mut dialog = Self {
            window,
            page: Page::Choose,
            content,
            banner,
            title,
            heading,
            panels,
            choices,
            labels,
            account,
            password,
            key,
            regions,
            site_line,
            next,
            cancel,
            prev,
            checking: false,
            email_texts,
            email_edits,
            email_border,
            checks,
            create,
            texts_h: Cell::new([3.0 * TEXT_H, 2.0 * TEXT_H]),
            measured: Cell::new(false),
        };
        dialog.show(tree, Page::Choose);
        dialog.place(tree, forms);
        dialog
    }

    /// The page up.
    #[must_use]
    pub const fn page(&self) -> Page {
        self.page
    }

    /// Whether "Create a new [game] account." is the choice.
    fn creating(&self, tree: &mut Tree) -> bool {
        tree.control_mut::<CheckBox>(self.choices[1])
            .is_some_and(|c| c.checked())
    }

    /// The state update for `page`: its children shown, the rest hidden; the
    /// send buttons disabled (no send).
    fn show(&mut self, tree: &mut Tree, page: Page) {
        self.page = page;
        if let Some(frame) = tree.control_mut::<PageFrame>(self.content) {
            frame.art = page_art(page);
        }
        let choose = page == Page::Choose;
        let key = page == Page::Key;
        for id in [self.banner, self.heading, self.account, self.password]
            .into_iter()
            .chain(self.panels)
            .chain(self.choices)
            .chain(self.labels)
        {
            tree.set_visible(id, choose);
        }
        for id in self.key.texts.into_iter().chain(self.regions) {
            tree.set_visible(id, key);
        }
        if key {
            // The territory's button clicked (America for territory -2, -1, 0
            // and 3; Eden's install is America's).
            self.set_region(tree, 0);
        } else {
            self.key.set_entry_visible(tree, false);
            tree.set_visible(self.site_line, false);
        }
        let email = page == Page::Email;
        for id in self
            .email_texts
            .into_iter()
            .chain(self.email_edits)
            .chain([self.email_border])
            .chain(self.checks.iter().flat_map(|&(a, b)| [a, b]))
        {
            tree.set_visible(id, email);
        }
        self.show_wrapped_texts(tree);
        if email {
            self.validate(tree);
        }
        // States 5 and 2 show `BtnPrev` where the others show `BtnCancel`;
        // state 2 shows `BtnCreate` where the others show the next button.
        let back = matches!(page, Page::Accepted | Page::Email);
        tree.set_visible(self.cancel, !back);
        tree.set_visible(self.prev, back);
        tree.set_visible(self.next, !email);
        tree.set_visible(self.create, email);
        tree.set_enabled(self.create, false);
        let title = match page {
            Page::Choose => text::TITLE_CHOOSE,
            Page::Key => text::TITLE_KEY,
            Page::Accepted => text::TITLE_ACCEPTED,
            Page::Email => text::TITLE_EMAIL,
        };
        if let Some(l) = tree.control_mut::<Label>(self.title) {
            l.set_key(StringKey::Id(title));
        }
        let next = match page {
            Page::Choose => self.creating(tree),
            Page::Key => self.key_filled(tree),
            Page::Accepted => true,
            Page::Email => false,
        };
        tree.set_enabled(self.next, next);
        let focus = match page {
            Page::Choose => Some(self.account),
            Page::Key => self.key.groups.first().copied(),
            Page::Accepted => None,
            Page::Email => Some(self.email_edits[0]),
        };
        tree.set_key_focus(focus);
    }

    /// The five groups' lengths sum to 25 before the key goes on.
    fn key_filled(&self, tree: &mut Tree) -> bool {
        !self.checking && self.key.filled(tree)
    }

    /// The key as `CtoA 28` sends it: the five groups joined, no dashes.
    /// Account data: never logged.
    pub fn take_key(&self, tree: &mut Tree) -> String {
        self.key.key(tree)
    }

    /// The key check's answer: known goes to [`Page::Accepted`]; refused
    /// re-enables Next (the caller shows the error box).
    pub fn key_answer(&mut self, tree: &mut Tree, known: bool) {
        self.checking = false;
        if known {
            self.show(tree, Page::Accepted);
        } else {
            let next = self.key_filled(tree);
            tree.set_enabled(self.next, next);
        }
    }

    /// The region set for region button `i`: it checked and the rest not, the
    /// header re-texted, the key entry and [`SiteLine`] shown except for
    /// China.
    fn set_region(&mut self, tree: &mut Tree, i: usize) {
        for (j, &c) in self.regions.iter().enumerate() {
            if let Some(b) = tree.control_mut::<CheckBox>(c) {
                b.set_checked(i == j);
            }
        }
        if let (Some(&header), Some(l)) = (
            text::REGION_HEADERS.get(i),
            tree.control_mut::<Label>(self.key.texts[0]),
        ) {
            l.set_key(StringKey::Id(header));
        }
        let entry = i != CHINA;
        self.key.set_entry_visible(tree, entry);
        tree.set_visible(self.site_line, entry);
    }

    /// Places the screen by the client's forms: the buttons at the screen's
    /// bottom right, the title at its top, the page centred at the
    /// screen-scaled `Login` point.
    pub fn place(&self, tree: &mut Tree, forms: Option<&UiForms>) {
        use form::{BASE, CREATE_LOGIN, CTL_LOGIN};
        let flags = frame_flags::LEFT | frame_flags::TOP;
        let screen = tree.rect(tree.root()).unwrap_or_default();
        let root = tree.content_size(tree.root());
        let full = Rect::new(0.0, 0.0, screen.w, screen.h);
        tree.set_position(self.window, FramePosition::from_rect(full, root, flags));
        let size = [screen.w, screen.h];
        let base = def_size(forms, BASE, [800, 600]);
        // `b` / `r` locks: the distance to the bottom-right corner kept.
        let br = |[x, y, w, h]: [Unit; 4]| {
            Rect::new(screen.w - (base[0] - x), screen.h - (base[1] - y), w, h)
        };
        let next = br(ctl(forms, BASE, "BtnNext", [668, 566, 120, 32]));
        let cancel = br(ctl(forms, BASE, "BtnCancel", [544, 566, 120, 32]));
        let prev = br(ctl(forms, BASE, "BtnPrev", [544, 566, 120, 32]));
        let [tx, ty, tw, th] = ctl(forms, BASE, "TopBarText", [255, 0, 286, 23]);
        // `t`: the top kept, the x centred as the screen widens.
        let title = Rect::new(tx + (screen.w - base[0]) * 0.5, ty, tw, th);
        let page = def_size(forms, CREATE_LOGIN, [650, 380]);
        // `s`: the point scales with the screen; size 0 is the page's own.
        let [lx, ly, _, _] = ctl(forms, BASE, "Login", [400, 305, 0, 0]);
        let at = [lx * screen.w / base[0], ly * screen.h / base[1]];
        let content = Rect::new(
            (at[0] - page[0] * 0.5).trunc(),
            (at[1] - page[1] * 0.5).trunc(),
            page[0],
            page[1],
        );
        for (id, r) in [
            (self.title, title),
            (self.content, content),
            (self.next, next),
            (self.cancel, cancel),
            (self.prev, prev),
            (
                self.create,
                br(ctl(forms, BASE, "BtnCreate", [668, 566, 120, 32])),
            ),
        ] {
            tree.set_position(id, FramePosition::from_rect(r, size, flags));
        }
        let rect = |[x, y, w, h]: [Unit; 4]| Rect::new(x, y, w, h);
        let border_add = ctl(forms, CREATE_LOGIN, "BorderAdd", [0, 120, 325, 252]);
        let border_create = ctl(forms, CREATE_LOGIN, "BorderCreate", [335, 120, 315, 252]);
        let btn_add = ctl(forms, CREATE_LOGIN, "BtnAdd", [15, 125, 300, 40]);
        let btn_create = ctl(forms, CREATE_LOGIN, "BtnCreate", [350, 125, 290, 40]);
        let [hx, hy, _, _] = ctl(forms, CREATE_LOGIN, "Header", [5, 95, 0, 0]);
        let banner = ctl(forms, CREATE_LOGIN, "ImgBanner", [85, 5, 512, 64]);
        let [ax, ay, _, _] = ctl(forms, CREATE_LOGIN, "Auth", [10, 180, 0, 0]);
        // `Auth` is the login control at its own `DefSize` (`[ActCtlLogin]`).
        let auth = |[x, y, w, h]: [Unit; 4]| Rect::new(ax + x, ay + y, w, h);
        let [txt_acc, edit_acc, txt_pw, edit_pw] = [
            ("TxtAccount", [3, 0, 297, 0]),
            ("EditAccount", [0, 21, 300, 20]),
            ("TxtPassword", [3, 75, 297, 0]),
            ("EditPassword", [0, 95, 300, 20]),
        ]
        .map(|(name, retail)| {
            let [x, y, w, h] = ctl(forms, CTL_LOGIN, name, retail);
            auth([x, y, w, if h > 0.0 { h } else { TEXT_H }])
        });
        self.place_email(tree, forms, page);
        self.place_key(tree, forms, page);
        for (id, r) in [
            (self.banner, rect(banner)),
            (self.heading, Rect::new(hx, hy, page[0] - hx, TEXT_H)),
            (self.panels[0], rect(border_add)),
            (self.panels[1], rect(border_create)),
            (self.choices[0], rect(btn_add)),
            (self.choices[1], rect(btn_create)),
            (self.labels[0], txt_acc),
            (self.account, edit_acc),
            (self.labels[1], txt_pw),
            (self.password, edit_pw),
        ] {
            tree.set_position(id, FramePosition::from_rect(r, page, flags));
        }
    }

    /// [`Self::place`]'s e-mail page (`[ActCrEmail]`) in `page`.
    fn place_email(&self, tree: &mut Tree, forms: Option<&UiForms>, page: [Unit; 2]) {
        const CHECKS: [(&str, &str, [i16; 4], [i16; 4]); 4] = [
            (
                "ErrorEmail",
                "ErrorEmailImg",
                [80, 250, 0, 0],
                [40, 245, 25, 25],
            ),
            (
                "ErrorEmailVerify",
                "ErrorEmailVerifyImg",
                [80, 275, 0, 0],
                [40, 270, 25, 25],
            ),
            (
                "ErrorPassword",
                "ErrorPasswordImg",
                [80, 300, 0, 0],
                [40, 295, 25, 25],
            ),
            (
                "ErrorPasswordVerify",
                "ErrorPasswordVerifyImg",
                [80, 325, 0, 0],
                [40, 320, 25, 25],
            ),
        ];
        let flags = frame_flags::LEFT | frame_flags::TOP;
        let [policy_h, age_h] = self.texts_h.get();
        // `[ActCrEmail]` (640 x 320) centred in
        // the page, as `CdKey`.
        let email_page = def_size(forms, form::CR_EMAIL, [640, 320]);
        let email_at = [
            (page[0] - email_page[0]) * 0.5,
            (page[1] - email_page[1]) * 0.5,
        ];
        let email_rect = |name: &'static str, retail: [i16; 4], h: Unit| {
            let [x, y, w, fh] = ctl(forms, form::CR_EMAIL, name, retail);
            Rect::new(
                email_at[0] + x,
                email_at[1] + y,
                w,
                if fh > 0.0 { fh } else { h },
            )
        };
        // `tr` labels with size 0: their right edge at x, as wide as 240.
        let right_label = |name: &'static str, retail: [i16; 4]| {
            let r = email_rect(name, retail, TEXT_H);
            Rect::new(r.x - 240.0, r.y, 240.0, r.h)
        };
        let email_pos: [Rect; 7] = [
            email_rect("EmailPolicyText", [0, 20, 640, 0], policy_h),
            email_rect("EmailAgeText", [0, 360, 640, 0], age_h),
            {
                let r = email_rect("EmailExplain", [10, 100, 0, 0], TEXT_H);
                Rect::new(r.x, r.y, email_page[0] - 20.0, r.h)
            },
            right_label("EmailText", [250, 125, 0, 0]),
            right_label("EmailVerifyText", [250, 155, 0, 0]),
            right_label("PasswordText", [250, 185, 0, 0]),
            right_label("PasswordVerifyText", [250, 215, 0, 0]),
        ];
        for (&id, r) in self.email_texts.iter().zip(email_pos) {
            tree.set_position(id, FramePosition::from_rect(r, page, flags));
        }
        let edits = [
            email_rect("EmailEdit", [260, 125, 350, 0], TEXT_H),
            email_rect("EmailVerifyEdit", [260, 155, 350, 0], TEXT_H),
            email_rect("PasswordEdit", [260, 185, 350, 0], TEXT_H),
            email_rect("PasswordVerifyEdit", [260, 215, 350, 0], TEXT_H),
        ];
        for (&id, r) in self.email_edits.iter().zip(edits) {
            tree.set_position(id, FramePosition::from_rect(r, page, flags));
        }
        for (&(row, icon), (row_name, icon_name, row_retail, icon_retail)) in
            self.checks.iter().zip(CHECKS)
        {
            let r = email_rect(row_name, row_retail, TEXT_H);
            let r = Rect::new(r.x, r.y, email_page[0] - r.x - 10.0, r.h);
            tree.set_position(row, FramePosition::from_rect(r, page, flags));
            let i = email_rect(icon_name, icon_retail, 25.0);
            tree.set_position(icon, FramePosition::from_rect(i, page, flags));
        }
        tree.set_position(
            self.email_border,
            FramePosition::from_rect(
                email_rect("Border", [25, 80, 615, 275], TEXT_H),
                page,
                flags,
            ),
        );
    }

    /// [`Self::place`]'s key page (`[ActCdKey]`) in `page`.
    fn place_key(&self, tree: &mut Tree, forms: Option<&UiForms>, page: [Unit; 2]) {
        const REGIONS: [(&str, [i16; 4]); 5] = [
            ("BtnAmerica", [110, 130, 200, 0]),
            ("BtnEurope", [110, 160, 200, 0]),
            ("BtnKorea", [110, 190, 200, 0]),
            ("BtnJapan", [410, 130, 200, 0]),
            ("BtnChina", [410, 160, 200, 0]),
        ];
        let flags = frame_flags::LEFT | frame_flags::TOP;
        // The key page is `[ActCdKey]` at its own size, centred as `Login`.
        self.key.place(tree, forms, page);
        let key_page = KeyEntry::page_size(forms);
        let key_at = [(page[0] - key_page[0]) * 0.5, (page[1] - key_page[1]) * 0.5];
        let key_rect = |name: &'static str, retail: [i16; 4]| {
            let [x, y, w, h] = ctl(forms, form::CD_KEY, name, retail);
            Rect::new(
                key_at[0] + x,
                key_at[1] + y,
                w,
                if h > 0.0 { h } else { TEXT_H },
            )
        };
        let wide = |name: &'static str, retail: [i16; 4]| {
            let r = key_rect(name, retail);
            Rect::new(r.x, r.y, r.w, 2.0 * TEXT_H)
        };
        tree.set_position(
            self.site_line,
            FramePosition::from_rect(wide("AmEuExplain2", [10, 370, 620, 0]), page, flags),
        );
        for (&id, (name, retail)) in self.regions.iter().zip(REGIONS) {
            // Size 0 in the form: the button's own; a check box and its label.
            let r = key_rect(name, retail);
            let r = Rect::new(r.x, r.y, if r.w > 0.0 { r.w } else { 200.0 }, r.h);
            tree.set_position(id, FramePosition::from_rect(r, page, flags));
        }
    }

    /// The e-mail page's two size-0 texts at their wrapped heights (the
    /// client's text control native size); a change places the page again.
    /// Called with each [`Self::place`] (`screens::Screens::place`).
    pub fn measure(&self, tree: &mut Tree, res: &mut Resources, forms: Option<&UiForms>) {
        if self.measured.get() {
            return;
        }
        let scale = *tree.scale();
        // Both are the form's full width (`[ActCrEmail]`, 640).
        let [_, _, w, _] = ctl(forms, form::CR_EMAIL, "EmailPolicyText", [0, 20, 640, 0]);
        let old = self.texts_h.get();
        let mut new = old;
        let mut both = true;
        for (h, id) in new
            .iter_mut()
            .zip([text::EMAIL_TEXTS[0], text::EMAIL_TEXTS[1]])
        {
            match string_size(res, &scale, id, Measure::wrapped(PAGE_STYLE, w)) {
                Some([_, mh]) if mh > 0.0 => *h = mh,
                _ => both = false,
            }
        }
        self.measured.set(both);
        if new.map(f32::to_bits) != old.map(f32::to_bits) {
            self.texts_h.set(new);
            self.place(tree, forms);
        }
        self.show_wrapped_texts(tree);
    }

    /// `EmailPolicyText` and `EmailAgeText` show on the e-mail page only once
    /// measured, never at their stand-in heights (they jumped once the strings
    /// landed).
    fn show_wrapped_texts(&self, tree: &mut Tree) {
        let shown = self.page == Page::Email && self.measured.get();
        for &id in self.email_texts.iter().take(2) {
            tree.set_visible(id, shown);
        }
    }

    /// A string landed or the language changed: the next [`Self::measure`]
    /// measures again.
    pub fn remeasure(&self) {
        self.measured.set(false);
    }

    /// Whether `n` is one of its frames' notifies.
    #[must_use]
    pub fn owns(&self, n: Notify) -> bool {
        let (Notify::Activated(id)
        | Notify::CheckedOn(id)
        | Notify::CheckedOff(id)
        | Notify::EditChanged(id)) = n
        else {
            return false;
        };
        [self.next, self.cancel, self.prev, self.site_line].contains(&id)
            || self.key.groups.contains(&id)
            || self.email_edits.contains(&id)
            || self.choices.contains(&id)
            || self.regions.contains(&id)
    }

    /// A notify: a choice unchecks the other (Assumed: a radio pair) and sets
    /// Next; Next on "create" goes to the key page; Cancel closes.
    pub fn notify(&mut self, tree: &mut Tree, n: Notify) -> Option<AccountCreateEvent> {
        if let Notify::CheckedOn(id) | Notify::CheckedOff(id) = n
            && let Some(i) = self.regions.iter().position(|&c| c == id)
        {
            self.set_region(tree, i);
            return None;
        }
        if let Notify::CheckedOn(id) | Notify::CheckedOff(id) = n
            && let Some(i) = self.choices.iter().position(|&c| c == id)
        {
            for (j, &c) in self.choices.iter().enumerate() {
                if let Some(b) = tree.control_mut::<CheckBox>(c) {
                    b.set_checked(i == j);
                }
            }
            let next = self.creating(tree);
            tree.set_enabled(self.next, next);
            return None;
        }
        if let Notify::EditChanged(id) = n
            && self.email_edits.contains(&id)
        {
            self.validate(tree);
            return None;
        }
        if let Notify::EditChanged(id) = n
            && self.key.edit_changed(tree, id)
        {
            let next = self.key_filled(tree);
            tree.set_enabled(self.next, next);
            return None;
        }
        let Notify::Activated(id) = n else {
            return None;
        };
        if id == self.next && self.page == Page::Choose && self.creating(tree) {
            self.show(tree, Page::Key);
            return None;
        }
        if id == self.next && self.page == Page::Key && self.key_filled(tree) {
            self.checking = true;
            tree.set_enabled(self.next, false);
            return Some(AccountCreateEvent::CheckKey);
        }
        if id == self.prev && self.page == Page::Accepted {
            self.show(tree, Page::Key);
            return None;
        }
        if id == self.next && self.page == Page::Accepted {
            self.show(tree, Page::Email);
            return None;
        }
        if id == self.prev && self.page == Page::Email {
            self.show(tree, Page::Accepted);
            return None;
        }
        if id == self.site_line {
            return Some(AccountCreateEvent::OpenAccountSite);
        }
        (id == self.cancel).then_some(AccountCreateEvent::Cancel)
    }

    /// The key page, as Next on "create" shows it (a shot page's way in).
    pub fn show_key_page(&mut self, tree: &mut Tree) {
        if let Some(b) = tree.control_mut::<CheckBox>(self.choices[1]) {
            b.set_checked(true);
        }
        self.show(tree, Page::Key);
    }

    /// The e-mail page (a shot page's way in).
    pub fn show_email_page(&mut self, tree: &mut Tree) {
        self.show(tree, Page::Email);
    }

    /// The e-mail page with invented,
    /// mismatched entries typed (a shot page's way in; nothing real).
    pub fn show_email_page_with(&mut self, tree: &mut Tree, entries: [&str; 4]) {
        self.show(tree, Page::Email);
        for (&id, s) in self.email_edits.iter().take(2).zip(entries) {
            if let Some(e) = tree.control_mut::<EditBox>(id) {
                let _ = e.set_text(&s.encode_utf16().collect::<Vec<_>>());
            }
        }
        for (&id, s) in self
            .email_edits
            .iter()
            .skip(2)
            .zip(entries.into_iter().skip(2))
        {
            if let Some(e) = tree.control_mut::<CredentialEdit>(id) {
                e.set_text_for_shot(s);
            }
        }
        self.validate(tree);
    }

    /// On an edit's change: each row's icon a check when its rule holds, a stop
    /// when not (cell 1 / 3 of [`CHECK_ART`]; all 3 at create):
    /// - e-mail: a valid address ([`email_valid`]);
    /// - retype e-mail: the e-mail valid and both equal;
    /// - password: longer than 6;
    /// - retype password: Assumed as the e-mail's: complex and both equal.
    fn validate(&self, tree: &mut Tree) {
        let units = |tree: &mut Tree, id| {
            tree.control_mut::<EditBox>(id)
                .map_or_default(|e| e.typed_units().to_vec())
        };
        let email = units(tree, self.email_edits[0]);
        let verify = units(tree, self.email_edits[1]);
        let email_ok = email_valid(&email);
        let verify_ok = email_ok && email == verify;
        let (password_ok, password_same) = {
            let [a, b] = [self.email_edits[2], self.email_edits[3]];
            let long = tree
                .control_mut::<CredentialEdit>(a)
                .is_some_and(|e| e.longer_than(6));
            let digest = |tree: &mut Tree, id| {
                tree.control_mut::<CredentialEdit>(id)
                    .map(|e| e.text_digest())
            };
            let same = digest(tree, a).is_some() && digest(tree, a) == digest(tree, b);
            (long, same)
        };
        let oks = [
            email_ok,
            verify_ok,
            password_ok,
            password_ok && password_same,
        ];
        for (&(_, icon), ok) in self.checks.iter().zip(oks) {
            if let Some(c) = tree.control_mut::<CheckIcon>(icon) {
                c.ok = ok;
            }
        }
    }

    /// Closes it.
    pub fn close(self, tree: &mut Tree) {
        tree.remove(self.window);
    }
}
