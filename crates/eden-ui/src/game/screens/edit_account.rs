//! The client's Edit Account screen (character select's `EditAcct`): a
//! stepped full screen over the pregame scene, its states table-driven.
//!
//! - [`first_state`]: the first state by billing (character select's style 0).
//! - [`text::TITLES`]: the title per state ([`title_of`]), on `TopBarText`: the
//!   text control with the title band, white, shadowed, text style 8
//!   (character creation's [`TitleFrame`]).
//! - The two pages' frames carry background art: `TypeExplainText` param 8
//!   ([`TYPE_ART`]), `Content` param 1 ([`CONTENT_ART`]).
//! - [`mask`]: the child table's state masks; a child shows in a state whose bit
//!   its mask has.
//! - [`form_of`]: the form per state (the forms file 96337, [`form`]).
//! - The type page: `TypeExplainText`, the radios `TypeAccountNameBtn`,
//!   `TypePasswordBtn`, `TypeAddressBtn`, `TypeKeysBtn`, `Border`, `PlayNCExplain`.
//! - The content page: state [`state::CONTENT`] ("View Content Rights"), `Content`
//!   (`[ActEdContent]`, [`content`]) with `BtnPrev`.
//!
//! A radio only sets the next state ([`radio_next`]), which enables Next.
//! Next on Password, Address or Account Name opens the support site and
//! stays ([`launches_support`]); on Keys it steps to the content page, whose
//! Back returns. `PlayNCExplain`'s click opens the account site. Cancel
//! closes the screen (character select returns). Next on Manage Account or
//! Account Deletion steps to state [`state::MANAGE`] / [`state::DELETE`] and
//! asks the shell for the portal's account-site link
//! ([`EditAccountEvent::SiteLink`]); the screen shows "Connecting..." until
//! the answer, then goes back to the type page ([`EditAccountDialog::site_link_ended`]).
//!
//! The key path ([`keys`]): the content page's `AddKey` steps to state
//! [`state::KEY`] (`CdKey`, the shared [`super::key_entry::KeyEntry`],
//! `BtnKeyNext`, Back), whose Next asks for the key check ([`EditAccountEvent::CheckKey`]); a
//! known key steps to state [`state::KEY_INFO`] (`KeyInfo`, `BtnAddKey`,
//! Cancel), whose Add Key asks for the add ([`EditAccountEvent::AddKey`]).
//! One send per press: Next and Add Key stay disabled while an answer is
//! out.
//!
//! Not built: the time cards, the store line's link, the platform privacy page
//! (billing 17 / 18 take the account-site page: Eden has no platform check),
//! Cancel's 0.25 s fade. **OURS**: billing 8's five choices stand in the panel
//! ([`PLAY_NC_RADIOS`]); the client draws Manage Account and Account Deletion
//! on top of each other in the bottom left corner, where the other forms
//! without them still put them ([`CORNER_RADIOS`], apart). The radios are drawn
//! as check boxes, as the client draws them. **OURS**: the title and the
//! buttons draw over the pages, so at a large interface size, where the content
//! page reaches them, they stay readable and usable.
//!
//! **Sends nothing** but the site-link request and the key path's two asks:
//! the other choices reach no server; the two sites are fixed URLs. Billing,
//! content bits and features are account data: never logged. The site link
//! never enters this crate. The key is account data: never logged, shown
//! only in its own edits, cleared when the key path is left or done.

use std::cell::Cell;
use std::fmt::Write as _;

use eden_client::PregameCharacters;
use eden_client::ui_forms::{UiForm, UiForms};
use eden_client::ui_strings::StringKey;

use super::super::chat::{BORDER_ART, CLIENT_BORDER};
use super::super::forms::plain::PlainForms;
use super::super::forms::{SafeZone, bind_children};
use super::super::layout::{FramePosition, frame_flags};
use super::super::measure::{Measure, string_size};
use super::super::skin;
use super::super::strings::TextSlot;
use super::super::text::{LabelText, LayoutFlags};
use super::super::widgets::check_box::CheckBox;
use super::super::widgets::label::Label;
use super::super::widgets::scroll_bar::{BAR_WIDTH, CONTENT_GAP};
use super::super::widgets::scroll_view::ScrollView;
use super::super::{
    Blend, Control, DrawList, FrameId, FrameSpec, FrameView, Notify, Rect, Resources, TextSource,
    Tree, Unit,
};
use super::account_create::{
    CANCEL_STYLE, HEADING_GOLD, NEXT_STYLE, PAGE_STYLE, PageFrame, Panel, SiteLine,
};
use super::char_create::state_bar::TitleFrame;

pub mod content;
pub mod keys;

/// The client's string ids.
pub mod text {
    /// The title per state, 0..=28.
    pub const TITLES: [u32; super::state::COUNT] = [
        0x8f, 0x90, 0x93, 0x92, 0x50, 0x94, 0x50, 0x50, 0x50, 0x50, 0x50, 0x13af0, 0x13af0, 0x95,
        0x94, 0x8f, 0x153, 0x153, 0x95, 0x95, 0x95, 0xb90a, 0x95, 0x97, 0x96, 0x98, 0x99, 0x9a,
        0x9a,
    ];
    /// The title shown on [`super::state::PLAY_NC`] in place of its table
    /// entry `0x99` ("Edit Account (`NCsoft`)" in the archive): **OURS**: the
    /// client shows "Edit Account".
    pub const PLAY_NC_TITLE: u32 = 0x95;
    /// `TypeExplainText` (style 8).
    pub const EXPLAIN: u32 = 0x88;
    /// `TypeAccountNameBtn`.
    pub const ACCOUNT_NAME: u32 = 0x89;
    /// `TypeAddressBtn`.
    pub const ADDRESS: u32 = 0x8a;
    /// `TypeKeysBtn`.
    pub const KEYS: u32 = 0x8b;
    /// `TypePasswordBtn`.
    pub const PASSWORD: u32 = 0x8c;
    /// `ManageAccount`.
    pub const MANAGE: u32 = 0x13aef;
    /// `DeleteAccount`.
    pub const DELETE: u32 = 0x13b13;
    /// `PlayNCExplain`, its one link the account site.
    pub const PLAY_NC_EXPLAIN: u32 = 0xa057;
    /// `BtnNext`.
    pub const NEXT: u32 = 0x1c;
    /// `BtnCancel`.
    pub const CANCEL: u32 = 0x18;
    /// `BtnPrev` ("< Back").
    pub const PREV: u32 = 0x1b;
    /// The content page's `AddKey` and `BtnAddKey`: "Add Access Key".
    pub const ADD_KEY: u32 = 0x7ac9;
    /// The add's success box: "The Access Key has been added to your account."
    pub const KEY_ADDED: u32 = 0x51;
}

/// The states this screen enters (the client has [`state::COUNT`]).
pub mod state {
    /// The state holder's size.
    pub const COUNT: usize = 29;
    /// The key page (`CdKey`, `BtnKeyNext`, Back), from the content page.
    pub const KEY: u8 = 0;
    /// The key page again, after a refused add.
    pub const KEY_AGAIN: u8 = 1;
    /// A known key (`KeyInfo`, `BtnAddKey`, Cancel).
    pub const KEY_INFO: u8 = 0xf;
    /// `KeyInfo`'s allowed next: the add (never entered; it enables Add Key).
    pub const ADD: u8 = 0x1d;
    /// Manage Account's request for the site link.
    pub const MANAGE: u8 = 0xb;
    /// Account Deletion's request for the site link.
    pub const DELETE: u8 = 0xc;
    /// Billing 5 / 11: `ActEdit-TypeDefault`.
    pub const TYPE_DEFAULT: u8 = 0x12;
    /// Every billing not named here: `ActEdit-TypeAccountSite`.
    pub const ACCOUNT_SITE: u8 = 0x13;
    /// Billing 10 / 12: `ActEdit-Base` with the content.
    pub const BASE_BILLING: u8 = 0x15;
    /// `ActEdit-TypeDefault`, the second (not a first state).
    pub const TYPE_DEFAULT_B: u8 = 0x16;
    /// Billing 9: `ActEdit-TypeNCCoin`.
    pub const NC_COIN_9: u8 = 0x17;
    /// Billing 4 / 13: `ActEdit-TypeNCCoin`.
    pub const NC_COIN: u8 = 0x18;
    /// `ActEdit-TypeNCCoin`, the third (not a first state).
    pub const NC_COIN_B: u8 = 0x19;
    /// Billing 8: `ActEdit-TypePlayNC`.
    pub const PLAY_NC: u8 = 0x1a;
    /// The content page, reached by Keys (with Back).
    pub const CONTENT: u8 = 0x1b;
}

/// The child table's state masks (bit `1 << state`).
pub mod mask {
    /// `TopBarText`, `BottomBar`: every state.
    pub const ALL: u32 = 0x1fff_ffff;
    /// `BtnCancel`.
    pub const CANCEL: u32 = 0x17ff_8000;
    /// `BtnNext`.
    pub const NEXT: u32 = 0x07de_0002;
    /// `BtnPrev`.
    pub const PREV: u32 = 0x0800_47ff;
    /// `TypeExplainText`, `TypeKeysBtn`.
    pub const EXPLAIN: u32 = 0x07dc_0000;
    /// `TypeAccountNameBtn`.
    pub const ACCOUNT_NAME: u32 = 0x0044_0000;
    /// `TypePasswordBtn`, `TypeAddressBtn`, `PlayNCExplain`.
    pub const PASSWORD: u32 = 0x07c4_0000;
    /// `Border`.
    pub const BORDER: u32 = 0x07fc_0000;
    /// `Content`.
    pub const CONTENT: u32 = 0x1820_0000;
    /// `CdKey`, `BtnKeyNext`.
    pub const CD_KEY: u32 = 0x3;
    /// `KeyInfo`, `BtnAddKey` (and `Campaigns`).
    pub const KEY_INFO: u32 = 0x8000;
}

/// The forms the screen reads.
pub mod form {
    /// The base: the title, the buttons, `Content`.
    pub const BASE: &str = "ActEdit-Base";
    /// States `0x12`, `0x16`.
    pub const TYPE_DEFAULT: &str = "ActEdit-TypeDefault";
    /// State `0x13`.
    pub const ACCOUNT_SITE: &str = "ActEdit-TypeAccountSite";
    /// States `0x17`..=`0x19`.
    pub const NC_COIN: &str = "ActEdit-TypeNCCoin";
    /// State `0x1a`.
    pub const PLAY_NC: &str = "ActEdit-TypePlayNC";
    /// The content page.
    pub const CONTENT: &str = "ActEdContent";
}

/// Eden's own layout, for a run without the archive.
pub(in crate::game) static PLAIN: PlainForms = PlainForms::new(
    "\
[ActEdit-Base] 800 600
26 . TopBarText:240 .
*
460 . Content+CdKey+KeyInfo~:~540 .
*
30 . BtnPrev+BtnCancel~:120 BtnNext+BtnKeyNext+BtnAddKey~:120
[ActEdit-TypeDefault] 800 600
26 . TopBarText:240 .
*
80 . TypeExplainText:640 .
10 . TypeExplainText+Border:640 .
34 . TypeExplainText+Border:20 TypeAccountNameBtn~:614 .
34 . TypeExplainText+Border:20 TypePasswordBtn~:614 .
34 . TypeExplainText+Border:20 TypeAddressBtn~:614 .
34 . TypeExplainText+Border:20 TypeKeysBtn~:614 .
60 . TypeExplainText:20 PlayNCExplain~:614 .
*
30 . BtnCancel~:120 BtnNext~:120
[ActEdit-TypeAccountSite] 800 600
26 . TopBarText:240 .
*
80 . TypeExplainText:640 .
10 . TypeExplainText+Border:640 .
34 . TypeExplainText+Border:20 ManageAccount~:614 .
34 . TypeExplainText+Border:20 TypeKeysBtn~:614 .
34 . TypeExplainText+Border:20 DeleteAccount~:614 .
*
30 . BtnCancel~:120 BtnNext~:120
[ActEdit-TypeNCCoin] 800 600
26 . TopBarText:240 .
*
80 . TypeExplainText:640 .
34 . TypeExplainText:20 TypePasswordBtn~:614 .
34 . TypeExplainText:20 TypeAddressBtn~:614 .
34 . TypeExplainText:20 TypeKeysBtn~:614 .
60 . TypeExplainText:20 PlayNCExplain~:614 .
*
30 . BtnCancel~:120 BtnNext~:120
[ActEdit-TypePlayNC] 800 600
26 . TopBarText:240 .
*
340 . TypeExplainText:640 .
60 . TypeExplainText:20 PlayNCExplain~:614 .
*
30 . BtnCancel~:120 BtnNext~:120
[ActEdContent] 540 460
40
40 .:4 TextMajor~ .:4
100 ListMajor
40 .:4 TextMinor~ .:4
100 ListMinor
40 .:4 TextStore+ChinaBilling~ .:4
*
30 . AddKey~:150",
);

/// A text row's height where the form gives size 0, design units.
const TEXT_H: Unit = 20.0;
/// A list row's pitch (**OURS**: the list's row height is not known; the
/// client's rows stand about this far apart at 100 %).
pub const ROW_H: Unit = 17.0;
/// The buttons' own height.
const BUTTON_H: Unit = 32.0;
/// `TopBarText`'s own size.
const TITLE_SIZE: [Unit; 2] = [226.0, 23.0];
/// The content page's `DefSize`, its own size under `ActEdit-Base`.
const CONTENT_SIZE: [Unit; 2] = [540.0, 460.0];

/// The first state for `billing` (character select opens with style 0).
/// Billing 17 / 18 take [`state::ACCOUNT_SITE`]: their own page needs a
/// platform privacy check Eden does not have.
#[must_use]
pub const fn first_state(billing: u32) -> u8 {
    match billing {
        4 | 13 => state::NC_COIN,
        5 | 11 => state::TYPE_DEFAULT,
        8 => state::PLAY_NC,
        9 => state::NC_COIN_9,
        10 | 12 => state::BASE_BILLING,
        _ => state::ACCOUNT_SITE,
    }
}

/// The title Eden shows in state `s`: [`text::TITLES`], but
/// [`text::PLAY_NC_TITLE`] on [`state::PLAY_NC`].
#[must_use]
pub fn title_of(s: u8) -> u32 {
    if s == state::PLAY_NC {
        return text::PLAY_NC_TITLE;
    }
    text::TITLES
        .get(usize::from(s))
        .copied()
        .unwrap_or_default()
}

/// `TypeExplainText`'s art (background art param 8): its art table's first file
/// (the red sky over a city) through the colour adjust row 2, `[hue,
/// saturation]`.
pub const TYPE_ART: (u32, [f32; 2]) = (191_398, [-1.6, 0.46]);
/// `Content`'s art (param 1): the table's second file (the heroes before a
/// sunset), colour adjust row 3.
pub const CONTENT_ART: (u32, [f32; 2]) = (191_400, [0.0, 1.0]);

/// The form of state `s`.
#[must_use]
pub const fn form_of(s: u8) -> &'static str {
    match s {
        state::TYPE_DEFAULT | state::TYPE_DEFAULT_B => form::TYPE_DEFAULT,
        state::ACCOUNT_SITE => form::ACCOUNT_SITE,
        state::NC_COIN_9..=state::NC_COIN_B => form::NC_COIN,
        state::PLAY_NC => form::PLAY_NC,
        _ => form::BASE,
    }
}

/// A type-page radio.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Radio {
    /// `TypeAccountNameBtn`.
    AccountName,
    /// `TypePasswordBtn`.
    Password,
    /// `TypeAddressBtn`.
    Address,
    /// `TypeKeysBtn`.
    Keys,
    /// `ManageAccount`.
    Manage,
    /// `DeleteAccount`.
    Delete,
}

impl Radio {
    /// In the dialog's order.
    pub const ALL: [Self; 6] = [
        Self::AccountName,
        Self::Password,
        Self::Address,
        Self::Keys,
        Self::Manage,
        Self::Delete,
    ];

    /// Its frame name (the form's control).
    #[must_use]
    pub const fn name(self) -> &'static str {
        match self {
            Self::AccountName => "TypeAccountNameBtn",
            Self::Password => "TypePasswordBtn",
            Self::Address => "TypeAddressBtn",
            Self::Keys => "TypeKeysBtn",
            Self::Manage => "ManageAccount",
            Self::Delete => "DeleteAccount",
        }
    }

    const fn text(self) -> u32 {
        match self {
            Self::AccountName => text::ACCOUNT_NAME,
            Self::Password => text::PASSWORD,
            Self::Address => text::ADDRESS,
            Self::Keys => text::KEYS,
            Self::Manage => text::MANAGE,
            Self::Delete => text::DELETE,
        }
    }

    const fn mask(self) -> u32 {
        match self {
            Self::AccountName => mask::ACCOUNT_NAME,
            Self::Password | Self::Address => mask::PASSWORD,
            Self::Keys | Self::Manage | Self::Delete => mask::EXPLAIN,
        }
    }
}

/// Billing 8's five choices in the panel (**OURS**, `ActEdit-TypePlayNC`
/// names three): `(radio, y)` at x 120, width 400, lock `s`.
pub const PLAY_NC_RADIOS: [(Radio, i16); 5] = [
    (Radio::Password, 200),
    (Radio::Address, 250),
    (Radio::Keys, 300),
    (Radio::Manage, 350),
    (Radio::Delete, 400),
];
/// The x and width of [`PLAY_NC_RADIOS`].
const PLAY_NC_RADIO_X_W: [i16; 2] = [120, 400];

/// Where Manage Account and Account Deletion stand on a form that does not
/// name them: the bottom left corner as the client draws them, but one over
/// the other (**OURS**), `(radio, y)` at x 0, lock `lb`.
pub const CORNER_RADIOS: [(Radio, i16); 2] = [(Radio::Manage, 545), (Radio::Delete, 568)];
/// The name of the form [`EditAccountDialog`] builds from [`PLAY_NC_RADIOS`]
/// or [`CORNER_RADIOS`].
const OURS_FORM: &str = "EdenEditAccountRadios";

/// The next state a click on `radio` sets in state `s`.
#[must_use]
pub const fn radio_next(radio: Radio, s: u8) -> u8 {
    match (radio, s) {
        (Radio::Password | Radio::Address, state::BASE_BILLING) => 4,
        (Radio::Password | Radio::Address, state::NC_COIN_9) => 7,
        (Radio::Password | Radio::Address, state::NC_COIN) => 6,
        (Radio::Password, state::NC_COIN_B) => 9,
        (Radio::Password, _) => 3,
        (Radio::Address, state::NC_COIN_B) => 8,
        (Radio::Address, state::PLAY_NC) => 10,
        (Radio::Address, _) => 2,
        (Radio::AccountName | Radio::Manage | Radio::Delete, state::TYPE_DEFAULT_B) => 5,
        (Radio::AccountName, _) => 0xe,
        (Radio::Keys, _) => state::CONTENT,
        (Radio::Manage, _) => state::MANAGE,
        (Radio::Delete, _) => state::DELETE,
    }
}

/// Whether Next towards `next` opens the support site instead of stepping
/// (the old in-client change pages).
#[must_use]
pub const fn launches_support(next: u8) -> bool {
    matches!(next, 2..=10 | 0xe)
}

/// Whether `mask` shows in state `s`.
const fn shows(mask: u32, s: u8) -> bool {
    mask & (1 << (s & 31)) != 0
}

/// What a notify asks of the pregame shell.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum EditAccountEvent {
    /// Cancel: close the screen.
    Cancel,
    /// Next on Password, Address or Account Name: the support site.
    OpenSupport,
    /// `PlayNCExplain`'s link: the account site.
    OpenAccountSite,
    /// Next on Manage Account or Account Deletion: the portal's account-site
    /// link, Account Deletion's (`delete`) with its redirect.
    SiteLink {
        /// Account Deletion.
        delete: bool,
    },
    /// The key page's Next: check the key ([`EditAccountDialog::take_key`]).
    CheckKey,
    /// Add Key (`force` after the overlap box's Yes): add the key.
    AddKey {
        /// The add's flag: 1 after the overlap was confirmed.
        force: bool,
    },
}

/// The screen frame and `BottomBar`: the pregame bottom bar's art over the
/// screen (the same art as character select's).
#[derive(Debug)]
struct Screen;

impl Control for Screen {
    fn kind(&self) -> &'static str {
        "edit_account"
    }

    fn draw(&self, view: &FrameView<'_>, out: &mut DrawList, res: &mut Resources) {
        skin::nav_bar(out, res, view.rect, view.scale);
    }
}

/// `ListMajor` / `ListMinor`: the rounded list box, its rows in a scrolling
/// view inside the client border.
#[derive(Debug)]
struct ListFrame;

impl Control for ListFrame {
    fn kind(&self) -> &'static str {
        "content_list"
    }

    fn draw(&self, view: &FrameView<'_>, out: &mut DrawList, res: &mut Resources) {
        skin::nine_slice(
            out,
            res,
            BORDER_ART,
            view.rect,
            view.scale,
            [0xff; 4],
            Blend::Alpha,
        );
    }
}

/// One content list: its box, its view and the rows.
#[derive(Debug)]
struct List {
    frame: FrameId,
    view: FrameId,
    rows: Vec<FrameId>,
}

/// The open screen.
#[derive(Debug)]
pub struct EditAccountDialog {
    /// The screen frame.
    pub window: FrameId,
    /// The state up.
    state: u8,
    /// The state holder's next state per state (`None` = none).
    next: [Option<u8>; state::COUNT],
    /// Its previous state per state.
    previous: [Option<u8>; state::COUNT],
    title: FrameId,
    explain: FrameId,
    border: FrameId,
    /// The radios, in [`Radio::ALL`]'s order.
    pub radios: [FrameId; 6],
    /// `PlayNCExplain`.
    pub play_nc: FrameId,
    /// `BtnNext`.
    pub next_button: FrameId,
    /// `BtnCancel`.
    pub cancel: FrameId,
    /// `BtnPrev`.
    pub prev: FrameId,
    /// `Content`.
    pub content: FrameId,
    /// `TextMajor`, `TextMinor`.
    headings: [FrameId; 2],
    lists: [List; 2],
    /// The two headings' wrapped heights (their form height is 0).
    headings_h: Cell<[Unit; 2]>,
    /// The key path's frames.
    pub keys: keys::KeyFrames,
}

/// Adds a frame of its own size `size`, named `name` (the form binds it).
fn add(
    tree: &mut Tree,
    parent: FrameId,
    name: Option<&'static str>,
    size: [Unit; 2],
    control: Box<dyn Control>,
) -> FrameId {
    let id = tree.add_anchored(
        parent,
        FrameSpec::new(Rect::new(0.0, 0.0, size[0], size[1]), control),
        frame_flags::LEFT | frame_flags::TOP,
    );
    tree.set_identity(id, None, name);
    id
}

fn label(id: u32, style: u32, flags: u32) -> Box<Label> {
    Box::new(Label::new(
        LabelText::Client(TextSlot::new(StringKey::Id(id))),
        TextSource::Authored(id),
        style,
        0,
        LayoutFlags(flags),
    ))
}

/// A content list with one row per line of `lines`.
fn list(tree: &mut Tree, parent: FrameId, name: &'static str, lines: Vec<StringKey>) -> List {
    let frame = add(
        tree,
        parent,
        Some(name),
        [540.0, 100.0],
        Box::new(ListFrame),
    );
    let height = ROW_H * Unit::from(u16::try_from(lines.len()).unwrap_or(u16::MAX));
    let view = add(
        tree,
        frame,
        None,
        [0.0; 2],
        Box::new(ScrollView::new(height)),
    );
    tree.set_wheel_catch(view, true);
    let one_line = LayoutFlags(LayoutFlags::V_CENTRE | LayoutFlags::NO_WRAP);
    let rows = lines
        .into_iter()
        .map(|key| {
            let row = add(
                tree,
                view,
                None,
                [0.0, ROW_H],
                Box::new(Label::new(
                    LabelText::Client(TextSlot::new(key)),
                    TextSource::None,
                    0,
                    0,
                    one_line,
                )),
            );
            tree.set_mouse_enabled(row, false);
            row
        })
        .collect();
    List { frame, view, rows }
}

impl EditAccountDialog {
    /// The account edit over `parent` (character select's frame) for
    /// `account`, on its first state ([`first_state`]).
    #[allow(
        clippy::too_many_lines,
        reason = "one block per page, in the create's order"
    )]
    pub fn open(
        tree: &mut Tree,
        res: &mut Resources,
        parent: FrameId,
        forms: Option<&UiForms>,
        account: &PregameCharacters,
    ) -> Self {
        let window = tree.add(parent, FrameSpec::new(Rect::default(), Box::new(Screen)));
        let (art, shift) = TYPE_ART;
        let explain = add(
            tree,
            window,
            Some("TypeExplainText"),
            [640.0, 400.0],
            Box::new(PageFrame::with_art(art, shift)),
        );
        let explain_text = tree.add_anchored(
            explain,
            FrameSpec::new(
                Rect::new(0.0, 0.0, 640.0, 400.0),
                label(text::EXPLAIN, PAGE_STYLE, 0),
            ),
            frame_flags::LEFT | frame_flags::RIGHT | frame_flags::TOP | frame_flags::BOTTOM,
        );
        if let Some(l) = tree.control_mut::<Label>(explain_text) {
            l.set_colour(Some(HEADING_GOLD));
        }
        tree.set_mouse_enabled(explain_text, false);
        let border = add(
            tree,
            window,
            Some("Border"),
            [615.0, 200.0],
            Box::new(Panel),
        );
        let radios = Radio::ALL.map(|r| {
            let id = r.text();
            add(
                tree,
                window,
                Some(r.name()),
                [400.0, TEXT_H],
                Box::new(CheckBox::new(
                    LabelText::client(id),
                    TextSource::Authored(id),
                    false,
                )),
            )
        });
        let play_nc = add(
            tree,
            window,
            Some("PlayNCExplain"),
            [560.0, 2.0 * TEXT_H],
            Box::new(SiteLine::with_text(text::PLAY_NC_EXPLAIN)),
        );
        let (art, shift) = CONTENT_ART;
        let content = add(
            tree,
            window,
            Some("Content"),
            CONTENT_SIZE,
            Box::new(PageFrame::with_art(art, shift)),
        );
        let headings = [
            ("TextMajor", content::text::MAJOR_HEADING),
            ("TextMinor", content::text::MINOR_HEADING),
        ]
        .map(|(name, id)| {
            let f = add(
                tree,
                content,
                Some(name),
                [520.0, 2.0 * TEXT_H],
                label(id, PAGE_STYLE, 0),
            );
            tree.set_mouse_enabled(f, false);
            f
        });
        let lines = content::lists(account);
        let lists = [
            list(tree, content, "ListMajor", lines.major),
            list(tree, content, "ListMinor", lines.minor),
        ];
        let (store_name, store_text) = if content::CHINA_BILLINGS.contains(&account.billing()) {
            ("ChinaBilling", content::text::CHINA_BILLING)
        } else {
            ("TextStore", content::text::STORE)
        };
        let store = add(
            tree,
            content,
            Some(store_name),
            [520.0, 2.0 * TEXT_H],
            label(store_text, 0, 0),
        );
        tree.set_mouse_enabled(store, false);
        // Last, so they draw and take the pointer over the pages (OURS).
        let title = add(
            tree,
            window,
            Some("TopBarText"),
            TITLE_SIZE,
            Box::new(TitleFrame::new(title_of(0))),
        );
        let button = |tree: &mut Tree, name, id, style| {
            add(
                tree,
                window,
                Some(name),
                [120.0, BUTTON_H],
                super::char_create::nav_button(id, style),
            )
        };
        let next_button = button(tree, "BtnNext", text::NEXT, NEXT_STYLE);
        let cancel = button(tree, "BtnCancel", text::CANCEL, CANCEL_STYLE);
        let prev = button(tree, "BtnPrev", text::PREV, CANCEL_STYLE);
        let keys = keys::KeyFrames::new(tree, window, content, &|tree, parent, name, id| {
            add(
                tree,
                parent,
                Some(name),
                [120.0, BUTTON_H],
                super::char_create::nav_button(id, NEXT_STYLE),
            )
        });
        tree.raise_top_level(window);
        let mut dialog = Self {
            window,
            state: first_state(account.billing()),
            next: [None; state::COUNT],
            previous: [None; state::COUNT],
            title,
            explain,
            border,
            radios,
            play_nc,
            next_button,
            cancel,
            prev,
            content,
            headings,
            lists,
            headings_h: Cell::new([2.0 * TEXT_H; 2]),
            keys,
        };
        dialog.enter(tree, Some(res), forms, dialog.state);
        dialog
    }

    /// The state up.
    #[must_use]
    pub const fn state(&self) -> u8 {
        self.state
    }

    /// The next state of the state up, if any (Next is enabled with one).
    #[must_use]
    pub fn next_state(&self) -> Option<u8> {
        self.next.get(usize::from(self.state)).copied().flatten()
    }

    /// Enters state `s`: each child shown by its mask, the title set, then
    /// placed by the state's form.
    fn enter(
        &mut self,
        tree: &mut Tree,
        res: Option<&mut Resources>,
        forms: Option<&UiForms>,
        s: u8,
    ) {
        self.state = s;
        let previous = self.previous.get(usize::from(s)).copied().flatten();
        for (id, m) in [
            (self.title, mask::ALL),
            (self.explain, mask::EXPLAIN),
            (self.play_nc, mask::PASSWORD),
            // OURS: not over `BtnKeyNext` on the key page.
            (self.next_button, mask::NEXT & !mask::CD_KEY),
            (self.cancel, mask::CANCEL),
            (self.content, mask::CONTENT),
        ] {
            tree.set_visible(id, shows(m, s));
        }
        self.keys.enter(tree, s, self.next_state().is_some());
        // Shown only with a previous state.
        tree.set_visible(self.prev, shows(mask::PREV, s) && previous.is_some());
        for (&id, r) in self.radios.iter().zip(Radio::ALL) {
            tree.set_visible(id, shows(r.mask(), s));
        }
        // Enabled only with a next state.
        tree.set_enabled(self.next_button, self.next_state().is_some());
        if let Some(t) = tree.control_mut::<TitleFrame>(self.title) {
            t.set_text(title_of(s));
        }
        if let Some(res) = res {
            self.measure(tree, res);
        }
        self.place(tree, forms);
    }

    /// The two headings' wrapped heights in the current language.
    pub fn measure(&self, tree: &mut Tree, res: &mut Resources) {
        let scale = *tree.scale();
        let mut h = self.headings_h.get();
        for (out, id) in h
            .iter_mut()
            .zip([content::text::MAJOR_HEADING, content::text::MINOR_HEADING])
        {
            if let Some([_, mh]) = string_size(res, &scale, id, Measure::wrapped(PAGE_STYLE, 520.0))
                && mh > 0.0
            {
                *out = mh;
            }
        }
        self.headings_h.set(h);
    }

    /// Places the screen full size and its children by the state's form;
    /// `Border` shows only where the form places it.
    pub fn place(&self, tree: &mut Tree, forms: Option<&UiForms>) {
        let flags = frame_flags::LEFT | frame_flags::TOP;
        let screen = tree.rect(tree.root()).unwrap_or_default();
        let root = tree.content_size(tree.root());
        let full = Rect::new(0.0, 0.0, screen.w, screen.h);
        tree.set_position(self.window, FramePosition::from_rect(full, root, flags));
        let name = form_of(self.state);
        let Some(form) = PLAIN.or(forms, name).form(name) else {
            return;
        };
        let bound = bind_children(tree, self.window, form, SafeZone::NONE);
        tree.set_visible(
            self.border,
            shows(mask::BORDER, self.state) && bound.contains(&self.border),
        );
        if let Some(ours) = self.radio_layout(form, &bound) {
            bind_children(tree, self.window, &ours, SafeZone::NONE);
        }
        if tree.visible(self.content) {
            self.place_content(tree, forms);
        }
        self.keys.place(tree, forms);
    }

    /// Eden's own lines for the radios (OURS): [`PLAY_NC_RADIOS`] on billing
    /// 8, else [`CORNER_RADIOS`] where `form` left Manage Account unplaced;
    /// `None` when the form's own stand.
    fn radio_layout(&self, form: &UiForm, bound: &[FrameId]) -> Option<UiForm> {
        let manage = self
            .radios
            .get(Radio::ALL.iter().position(|&r| r == Radio::Manage)?)?;
        let [w, h] = form.def_size;
        let [x, rw] = PLAY_NC_RADIO_X_W;
        let mut ini = format!("[{OURS_FORM}]\nDefSize={w},{h}\n");
        if self.state == state::PLAY_NC {
            for (r, y) in PLAY_NC_RADIOS {
                let _ = writeln!(ini, "{}={x},{y},{rw},0,s", r.name());
            }
        } else if shows(Radio::Manage.mask(), self.state) && !bound.contains(manage) {
            for (r, y) in CORNER_RADIOS {
                let _ = writeln!(ini, "{}=0,{y},{rw},0,lb", r.name());
            }
        } else {
            return None;
        }
        UiForms::parse(ini.as_bytes())
            .ok()?
            .form(OURS_FORM)
            .cloned()
    }

    /// `[ActEdContent]` in `Content`: each heading at its wrapped height, the
    /// list under it starting below the heading's end and shortened by the
    /// same amount (**OURS**: the client lets a two-line heading run into its
    /// list).
    fn place_content(&self, tree: &mut Tree, forms: Option<&UiForms>) {
        let Some(form) = PLAIN.or(forms, form::CONTENT).form(form::CONTENT) else {
            return;
        };
        let size = tree.content_size(self.content);
        let flags = frame_flags::LEFT | frame_flags::TOP;
        let heights = self.headings_h.get();
        for (&id, h) in self.headings.iter().zip(heights) {
            let r = tree.rect(id).unwrap_or_default();
            let at = Rect::new(0.0, 0.0, r.w, h);
            tree.set_position(id, FramePosition::from_rect(at, size, flags));
        }
        let bound = bind_children(tree, self.content, form, SafeZone::NONE);
        // A form without `AddKey` leaves it hidden.
        let add_key = self.keys.content_add;
        tree.set_visible(add_key, bound.contains(&add_key));
        for (list, &heading) in self.lists.iter().zip(&self.headings) {
            let head = tree.rect(heading).unwrap_or_default();
            let mut r = tree.rect(list.frame).unwrap_or_default();
            let below = head.y + head.h - r.y;
            if below > 0.0 {
                r = Rect::new(r.x, r.y + below, r.w, (r.h - below).max(0.0));
                tree.set_position(list.frame, FramePosition::from_rect(r, size, flags));
            }
            Self::place_list(tree, list, [r.w, r.h]);
        }
    }

    /// A list's view inside its client border, its rows one under another.
    fn place_list(tree: &mut Tree, list: &List, size: [Unit; 2]) {
        let flags = frame_flags::LEFT | frame_flags::TOP;
        let [left, top, right, bottom] = CLIENT_BORDER;
        let inner = Rect::new(
            left,
            top,
            (size[0] - left - right).max(0.0),
            (size[1] - top - bottom).max(0.0),
        );
        tree.set_position(list.view, FramePosition::from_rect(inner, size, flags));
        let height = ROW_H * Unit::from(u16::try_from(list.rows.len()).unwrap_or(u16::MAX));
        let scrolls = height > inner.h;
        if let Some(v) = tree.control_mut::<ScrollView>(list.view) {
            v.set_content_height(height);
            v.fit(inner);
        }
        let w = if scrolls {
            (inner.w - BAR_WIDTH - CONTENT_GAP).max(0.0)
        } else {
            inner.w
        };
        let view_size = [inner.w, inner.h];
        let mut y = 0.0;
        for &row in &list.rows {
            tree.set_position(
                row,
                FramePosition::from_rect(Rect::new(0.0, y, w, ROW_H), view_size, flags),
            );
            y += ROW_H;
        }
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
        [self.next_button, self.cancel, self.prev, self.play_nc].contains(&id)
            || self.radios.contains(&id)
            || self.keys.owns(id)
    }

    /// A notify: a radio checks itself alone and sets the next state; Next
    /// opens the support site or steps; Back returns; the link and Cancel
    /// ask the shell.
    pub fn notify(
        &mut self,
        tree: &mut Tree,
        forms: Option<&UiForms>,
        n: Notify,
    ) -> Option<EditAccountEvent> {
        if let Notify::CheckedOn(id) | Notify::CheckedOff(id) = n
            && let Some(i) = self.radios.iter().position(|&c| c == id)
        {
            self.pick(tree, Radio::ALL.get(i).copied()?);
            return None;
        }
        if let Notify::EditChanged(id) = n {
            self.key_edited(tree, id);
            return None;
        }
        let Notify::Activated(id) = n else {
            return None;
        };
        if id == self.next_button {
            return self.step(tree, forms);
        }
        if let Some(event) = self.key_press(tree, forms, id) {
            return event;
        }
        if id == self.prev {
            if let Some(back) = self
                .previous
                .get(usize::from(self.state))
                .copied()
                .flatten()
            {
                if self.keys.on_key_page(self.state) {
                    self.keys.entry.clear(tree);
                }
                self.enter(tree, None, forms, back);
            }
            return None;
        }
        if id == self.play_nc {
            return Some(EditAccountEvent::OpenAccountSite);
        }
        (id == self.cancel).then_some(EditAccountEvent::Cancel)
    }

    /// A radio's click: it checked, its siblings not, the next state set.
    pub fn pick(&mut self, tree: &mut Tree, radio: Radio) {
        for (&id, r) in self.radios.iter().zip(Radio::ALL) {
            if let Some(b) = tree.control_mut::<CheckBox>(id) {
                b.set_checked(r == radio);
            }
        }
        if let Some(next) = self.next.get_mut(usize::from(self.state)) {
            *next = Some(radio_next(radio, self.state));
        }
        tree.set_enabled(self.next_button, true);
    }

    /// Next: the support site for the change pages, else the step.
    fn step(&mut self, tree: &mut Tree, forms: Option<&UiForms>) -> Option<EditAccountEvent> {
        let next = self.next_state()?;
        if launches_support(next) {
            return Some(EditAccountEvent::OpenSupport);
        }
        if matches!(next, state::CONTENT | state::MANAGE | state::DELETE) {
            if let Some(p) = self.previous.get_mut(usize::from(next)) {
                *p = Some(self.state);
            }
            self.enter(tree, None, forms, next);
        }
        match next {
            state::MANAGE => Some(EditAccountEvent::SiteLink { delete: false }),
            state::DELETE => Some(EditAccountEvent::SiteLink { delete: true }),
            _ => None,
        }
    }

    /// Whether the screen waits for the site link (state
    /// [`state::MANAGE`] / [`state::DELETE`]).
    #[must_use]
    pub const fn awaits_site_link(&self) -> bool {
        matches!(self.state, state::MANAGE | state::DELETE)
    }

    /// The site link's answer came (or its wait was cancelled): back to the
    /// state the request left, as the client's answer does. Nothing while
    /// no request waits.
    pub fn site_link_ended(&mut self, tree: &mut Tree, forms: Option<&UiForms>) {
        if !self.awaits_site_link() {
            return;
        }
        if let Some(back) = self
            .previous
            .get(usize::from(self.state))
            .copied()
            .flatten()
        {
            self.enter(tree, None, forms, back);
        }
    }

    /// The content page as Keys then Next shows it (a shot page's way in).
    pub fn show_content(&mut self, tree: &mut Tree, res: &mut Resources, forms: Option<&UiForms>) {
        self.pick(tree, Radio::Keys);
        if let Some(p) = self.previous.get_mut(usize::from(state::CONTENT)) {
            *p = Some(self.state);
        }
        self.enter(tree, Some(res), forms, state::CONTENT);
    }

    /// Re-measures and re-places (a resize, a landed string).
    pub fn relayout(&self, tree: &mut Tree, res: &mut Resources, forms: Option<&UiForms>) {
        self.measure(tree, res);
        self.place(tree, forms);
    }

    /// Closes it (the key's edits zero their text as they go).
    pub fn close(self, tree: &mut Tree) {
        tree.remove(self.window);
    }
}

#[cfg(test)]
mod tests;
