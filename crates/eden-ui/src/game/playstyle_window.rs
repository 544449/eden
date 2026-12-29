//! GWToolbox's Playstyle Restrictions window
//! (`Windows/PlaystyleRestrictionsWindow.cpp` d67747b9b `Draw` 641-712,
//! `DrawCampaignOrder`, `DrawIdList`) over
//! `eden_client::qol::playstyle::Profile`: the profile's name / author /
//! notes boxes and "Enforce this profile", then its rules under collapsing
//! section headers ("Campaign progression" open by default, `Heroes`,
//! `Skills`, "Items and equipment", `Storage`: `CollapsingHeader`), the
//! campaign order with Up / Down while "Enforce campaign order" is on, the
//! number boxes and the comma-separated id boxes.
//!
//! One column on the shared form metrics (`super::form`): a labelled box is a
//! form row (the native button height, the edit on the button's rows), a check
//! box row is [`Form::check_h`] (a label that must wrap takes two lines), a
//! section header is the client's group header
//! (`skills_window::parts::GroupHeader`, as the Info window's
//! `CollapsingHeader`s). The column is as wide as its longest label
//! ([`PlaystyleWindow::measure`]); the window follows its open sections and is
//! cut to the screen less `SCREEN_MARGIN` above and below, its body scrolling
//! (as the Hotkeys window's).
//!
//! **OURS**: the attribute list's arrow buttons for the arrows; no help marks;
//! no file dialogs (Eden keeps its own copy, written by the host); the window's
//! height follows its content (GWToolbox: 480 x 640 at first use). A box's
//! typed text goes into the profile as it is typed: a number box keeps the old
//! value until it reads as a number, an id box reads as `DrawIdList`.
//!
//! Source: layout from GWToolbox++ `PlaystyleRestrictionsWindow.cpp`.

use eden_client::completion::data::campaign;
use eden_client::eden_text::EdenText;
use eden_client::qol::playstyle::{Profile, join_ids, parse_ids};
use eden_client::ui_strings::StringKey;

use super::form::{CHECK_GAP, Form, Grow, LABEL_W, Placed, ROW_GAP};
use super::skills_window::parts::{GroupHeader, HEADER_H};
use super::strings::{StringState, TextSlot};
use super::text::{self, LabelText, LayoutFlags, TextRequest};
use super::widgets::check_box::{CHECK_GAP as BOX_GAP, CHECK_SIZE, CheckBox};
use super::widgets::edit_box::EditBox;
use super::widgets::label::Label;
use super::widgets::scroll_bar::{BAR_WIDTH, CONTENT_GAP, HIDE_SLACK};
use super::widgets::scroll_view::ScrollView;
use super::widgets::window_frame::{self, Window, client_border};
use super::{
    Control, FrameId, FrameSpec, Notify, Rect, Resources, TextSource, Tree, UiScale, Unit,
};

/// The window's frame name.
pub const FRAME_NAME: &str = "EdenPlaystyleRestrictions";
/// The column's least width (`SetNextWindowSize(480, 640)`).
const COLUMN_W: Unit = 480.0;
/// A labelled box's least edit width (**OURS**).
const EDIT_MIN_W: Unit = 160.0;
/// The window's distance from the screen's top and bottom when cut to it
/// (the Hotkeys window's, **OURS**).
const SCREEN_MARGIN: Unit = 24.0;
/// The least client height a grip leaves (**OURS**): the body scrolls.
const MIN_CLIENT_H: Unit = 160.0;
/// The sections, in `Draw`'s order: (name, open by default).
const SECTIONS: [(EdenText, bool); 5] = [
    (EdenText::PlaystyleCampaignSection, true),
    (EdenText::PlaystyleHeroesSection, false),
    (EdenText::PlaystyleSkillsSection, false),
    (EdenText::PlaystyleItemsSection, false),
    (EdenText::PlaystyleStorageSection, false),
];

/// A box of the profile.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Field {
    /// "Profile name" (64).
    Name,
    /// "Author" (64).
    Author,
    /// "Notes" (256).
    Notes,
    /// "Minimum level for gated areas".
    MinLevel,
    /// "Maximum heroes in party".
    MaxHeroes,
    /// "Always-allowed heroes".
    HeroAllow,
    /// "Never-allowed heroes".
    HeroBlock,
    /// "Blocked item model ids".
    BlockedModels,
}

impl Field {
    const fn label(self) -> EdenText {
        match self {
            Self::Name => EdenText::PlaystyleName,
            Self::Author => EdenText::PlaystyleAuthor,
            Self::Notes => EdenText::PlaystyleNotes,
            Self::MinLevel => EdenText::PlaystyleMinLevel,
            Self::MaxHeroes => EdenText::PlaystyleMaxHeroes,
            Self::HeroAllow => EdenText::PlaystyleHeroAllow,
            Self::HeroBlock => EdenText::PlaystyleHeroBlock,
            Self::BlockedModels => EdenText::PlaystyleBlockedModels,
        }
    }

    /// The box's most characters (`InputText`'s buffer less its zero).
    const fn max_chars(self) -> u32 {
        match self {
            Self::Name | Self::Author => 63,
            Self::MinLevel | Self::MaxHeroes => 10,
            Self::Notes | Self::HeroAllow | Self::HeroBlock | Self::BlockedModels => 255,
        }
    }

    /// Its text from `p`.
    #[must_use]
    pub fn text(self, p: &Profile) -> String {
        match self {
            Self::Name => p.profile_name.clone(),
            Self::Author => p.author.clone(),
            Self::Notes => p.notes.clone(),
            Self::MinLevel => p.min_level_for_gated_areas.to_string(),
            Self::MaxHeroes => p.max_party_heroes.to_string(),
            Self::HeroAllow => join_ids(&p.hero_allow_list),
            Self::HeroBlock => join_ids(&p.hero_block_list),
            Self::BlockedModels => join_ids(&p.blocked_item_model_ids),
        }
    }

    /// `text` typed into it, into `p`; `true` when `p` changed.
    pub fn apply(self, p: &mut Profile, text: &str) -> bool {
        let number = |old: &mut u32| match text.trim().parse::<u32>() {
            Ok(v) if v != *old => {
                *old = v;
                true
            }
            _ => false,
        };
        let replace = |old: &mut String| {
            let changed = old != text;
            text.clone_into(old);
            changed
        };
        let ids = |old: &mut Vec<u32>| {
            let read = parse_ids(text);
            let changed = *old != read;
            *old = read;
            changed
        };
        match self {
            Self::Name => replace(&mut p.profile_name),
            Self::Author => replace(&mut p.author),
            Self::Notes => replace(&mut p.notes),
            Self::MinLevel => number(&mut p.min_level_for_gated_areas),
            Self::MaxHeroes => number(&mut p.max_party_heroes),
            Self::HeroAllow => ids(&mut p.hero_allow_list),
            Self::HeroBlock => ids(&mut p.hero_block_list),
            Self::BlockedModels => ids(&mut p.blocked_item_model_ids),
        }
    }
}

/// A check box of the profile.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Flag {
    /// "Enforce campaign order".
    CampaignOrder,
    /// "Also require the previous campaign's titles maxed".
    TitlesMaxed,
    /// "Missions count only when done in Hard Mode too".
    HardMode,
    /// "Missions also need their bonus objective".
    Bonuses,
    /// "Missions must be done in story order".
    StoryOrder,
    /// "Require titles before leaving pre-Searing".
    PreSearing,
    /// "Heroes limited to unlocked campaigns".
    HeroCampaigns,
    /// "Lock hero skillbars".
    LockHeroBars,
    /// "Skills limited to unlocked campaigns".
    SkillCampaigns,
    /// "One attribute line only".
    OneAttribute,
    /// "Lock the skillbar entirely".
    LockBar,
    /// "No elite tomes".
    NoEliteTomes,
    /// "No consumables".
    NoConsumables,
    /// "No scrolls".
    NoScrolls,
    /// "Lockpicks in Hard Mode only".
    LockpicksHardMode,
    /// "No buying major/superior runes".
    NoRunes,
    /// "No buying Zaishen Coins".
    NoZaishenCoins,
    /// "No Xunlai Chest".
    NoXunlai,
}

impl Flag {
    const fn label(self) -> EdenText {
        match self {
            Self::CampaignOrder => EdenText::PlaystyleCampaignOrder,
            Self::TitlesMaxed => EdenText::PlaystyleTitlesMaxed,
            Self::HardMode => EdenText::PlaystyleHardMode,
            Self::Bonuses => EdenText::PlaystyleBonuses,
            Self::StoryOrder => EdenText::PlaystyleStoryOrder,
            Self::PreSearing => EdenText::PlaystylePreSearing,
            Self::HeroCampaigns => EdenText::PlaystyleHeroCampaigns,
            Self::LockHeroBars => EdenText::PlaystyleLockHeroBars,
            Self::SkillCampaigns => EdenText::PlaystyleSkillCampaigns,
            Self::OneAttribute => EdenText::PlaystyleOneAttribute,
            Self::LockBar => EdenText::PlaystyleLockBar,
            Self::NoEliteTomes => EdenText::PlaystyleNoEliteTomes,
            Self::NoConsumables => EdenText::PlaystyleNoConsumables,
            Self::NoScrolls => EdenText::PlaystyleNoScrolls,
            Self::LockpicksHardMode => EdenText::PlaystyleLockpicksHardMode,
            Self::NoRunes => EdenText::PlaystyleNoRunes,
            Self::NoZaishenCoins => EdenText::PlaystyleNoZaishenCoins,
            Self::NoXunlai => EdenText::PlaystyleNoXunlai,
        }
    }

    /// Its switch in `p`.
    pub fn slot(self, p: &mut Profile) -> &mut bool {
        match self {
            Self::CampaignOrder => &mut p.enforce_campaign_order,
            Self::TitlesMaxed => &mut p.require_campaign_titles_maxed,
            Self::HardMode => &mut p.require_hard_mode,
            Self::Bonuses => &mut p.require_mission_bonuses,
            Self::StoryOrder => &mut p.block_mission_skipping,
            Self::PreSearing => &mut p.gate_presearing_exit,
            Self::HeroCampaigns => &mut p.restrict_heroes_to_unlocked_campaigns,
            Self::LockHeroBars => &mut p.lock_hero_skillbars,
            Self::SkillCampaigns => &mut p.restrict_skills_to_unlocked_campaigns,
            Self::OneAttribute => &mut p.single_attribute_line,
            Self::LockBar => &mut p.lock_skillbar,
            Self::NoEliteTomes => &mut p.block_elite_tomes,
            Self::NoConsumables => &mut p.block_consumables,
            Self::NoScrolls => &mut p.block_scrolls,
            Self::LockpicksHardMode => &mut p.lockpicks_hard_mode_only,
            Self::NoRunes => &mut p.block_purchased_runes,
            Self::NoZaishenCoins => &mut p.block_zaishen_coin_purchase,
            Self::NoXunlai => &mut p.block_xunlai_chest,
        }
    }
}

/// One line of the window.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Line {
    /// Section `0`'s collapsing header.
    Heading(usize),
    /// A check box.
    Check(Flag),
    /// A labelled box.
    Edit(Field),
    /// The campaign order's entry `0` with its arrows.
    Campaign(usize),
    /// "Enforce this profile" (`settings.enforce`, not the
    /// profile's: the host keeps it, [`PlaystyleWindow::set_enforce`]).
    Enforce,
}

/// `Draw`'s lines for `p` with the sections `open`, in GWToolbox's order.
fn lines(p: &Profile, open: [bool; 5]) -> Vec<Line> {
    use Line::{Check, Edit, Heading};
    let mut out = vec![
        Edit(Field::Name),
        Edit(Field::Author),
        Edit(Field::Notes),
        Line::Enforce,
    ];
    let section = |out: &mut Vec<Line>, i: usize, body: &[Line]| {
        out.push(Heading(i));
        if open.get(i).copied().unwrap_or(false) {
            out.extend_from_slice(body);
        }
    };
    let mut campaign = vec![Check(Flag::CampaignOrder)];
    if p.enforce_campaign_order {
        campaign.extend((0..p.campaign_order.len()).map(Line::Campaign));
        campaign.push(Check(Flag::TitlesMaxed));
    }
    campaign.extend([
        Check(Flag::HardMode),
        Check(Flag::Bonuses),
        Check(Flag::StoryOrder),
        Check(Flag::PreSearing),
        Edit(Field::MinLevel),
    ]);
    section(&mut out, 0, &campaign);
    section(
        &mut out,
        1,
        &[
            Check(Flag::HeroCampaigns),
            Edit(Field::MaxHeroes),
            Check(Flag::LockHeroBars),
            Edit(Field::HeroAllow),
            Edit(Field::HeroBlock),
        ],
    );
    section(
        &mut out,
        2,
        &[
            Check(Flag::SkillCampaigns),
            Check(Flag::OneAttribute),
            Check(Flag::LockBar),
            Check(Flag::NoEliteTomes),
        ],
    );
    section(
        &mut out,
        3,
        &[
            Check(Flag::NoConsumables),
            Check(Flag::NoScrolls),
            Check(Flag::LockpicksHardMode),
            Check(Flag::NoRunes),
            Check(Flag::NoZaishenCoins),
            Edit(Field::BlockedModels),
        ],
    );
    section(&mut out, 4, &[Check(Flag::NoXunlai)]);
    out
}

/// Every labelled box.
const FIELDS: [Field; 8] = [
    Field::Name,
    Field::Author,
    Field::Notes,
    Field::MinLevel,
    Field::MaxHeroes,
    Field::HeroAllow,
    Field::HeroBlock,
    Field::BlockedModels,
];

/// Every check box.
const FLAGS: [Flag; 18] = [
    Flag::CampaignOrder,
    Flag::TitlesMaxed,
    Flag::HardMode,
    Flag::Bonuses,
    Flag::StoryOrder,
    Flag::PreSearing,
    Flag::HeroCampaigns,
    Flag::LockHeroBars,
    Flag::SkillCampaigns,
    Flag::OneAttribute,
    Flag::LockBar,
    Flag::NoEliteTomes,
    Flag::NoConsumables,
    Flag::NoScrolls,
    Flag::LockpicksHardMode,
    Flag::NoRunes,
    Flag::NoZaishenCoins,
    Flag::NoXunlai,
];

/// `GuiUtils::SwapWithNeighbour`: entry `i` moved up or down one.
fn swap(order: &mut [u32], i: usize, up: bool) -> bool {
    let j = if up {
        i.checked_sub(1)
    } else {
        i.checked_add(1)
    };
    match j {
        Some(j) if j < order.len() && i < order.len() => {
            order.swap(i, j);
            true
        }
        _ => false,
    }
}

const fn eden_key(text: EdenText) -> StringKey {
    StringKey::Eden { text, num: None }
}

/// The labels' measured widths ([`PlaystyleWindow::measure`]).
#[derive(Clone, Debug, Default, PartialEq)]
struct Measured {
    /// The widest box label.
    edit_label: Unit,
    /// Each check box label's width, by its text.
    checks: Vec<(EdenText, Unit)>,
}

impl Measured {
    fn check(&self, text: EdenText) -> Unit {
        self.checks
            .iter()
            .find(|(t, _)| *t == text)
            .map_or(0.0, |&(_, w)| w)
    }
}

/// The column's measures: the label column and the column, units.
#[derive(Clone, Copy, Debug)]
struct Columns {
    label_w: Unit,
    column: Unit,
}

/// What a notify did.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum PlaystyleAction {
    /// The profile changed (write it).
    Changed,
    /// The close box.
    Close,
    /// "Enforce this profile" ticked or cleared.
    Enforce(bool),
}

/// The open window.
#[derive(Debug)]
pub struct PlaystyleWindow {
    /// The window.
    pub window: FrameId,
    /// The scrolled body over the client area, the
    /// controls' parent.
    scroll: FrameId,
    /// The body's frames, where they lie in the least column.
    frames: Vec<Placed>,
    checks: Vec<(FrameId, Flag)>,
    edits: Vec<(FrameId, Field)>,
    arrows: Vec<(FrameId, usize, bool)>,
    /// The section headers and which are open.
    headers: Vec<(FrameId, usize)>,
    open: [bool; 5],
    /// The "Enforce this profile" box and its state.
    enforce: (Option<FrameId>, bool),
    /// What a rebuild depends on: the order shown and its entries.
    shape: (bool, Vec<u32>),
    measured: Option<Measured>,
    /// The profile last laid out (a measured relayout's).
    profile: Profile,
    /// The size the last layout gave it from its content.
    sized: Option<[Unit; 2]>,
    /// The window size the body was last fitted to.
    fitted: Option<[Unit; 2]>,
    /// The body's content height.
    content_h: Unit,
    /// The least column's width, the rows' design width.
    column: Unit,
}

impl PlaystyleWindow {
    /// Opens it centred over `p`.
    #[must_use]
    pub fn open(tree: &mut Tree, p: &Profile) -> Self {
        let [left, top, _, _] = client_border(super::builds::WINDOW_STYLE);
        let window = window_frame::add_toolbox_window(
            tree,
            Rect::new(0.0, 0.0, 1.0, 1.0),
            Box::new(Window::new(
                LabelText::eden(EdenText::PlaystyleTitle),
                TextSource::Runtime,
                super::builds::WINDOW_STYLE,
                [0; 4],
            )),
            [0.0, 0.0],
            FRAME_NAME,
        );
        tree.set_toolbox_look(window);
        let scroll = tree.add(
            window,
            FrameSpec::new(
                Rect::new(left, top, 1.0, 1.0),
                Box::new(ScrollView::new(1.0)),
            ),
        );
        tree.set_wheel_catch(scroll, true);
        let mut out = Self {
            window,
            scroll,
            frames: Vec::new(),
            checks: Vec::new(),
            edits: Vec::new(),
            arrows: Vec::new(),
            headers: Vec::new(),
            open: SECTIONS.map(|(_, open)| open),
            enforce: (None, false),
            shape: (false, Vec::new()),
            measured: None,
            profile: Profile::default(),
            sized: None,
            fitted: None,
            content_h: 0.0,
            column: 0.0,
        };
        out.rebuild(tree, p);
        super::form::centre(tree, window);
        super::toolbox::place(tree, window, super::toolbox::key::PLAYSTYLE);
        tree.raise_top_level(window);
        out
    }

    /// Follows `p`: rebuilt when the campaign order shown changed (a typed
    /// character keeps its box and focus).
    pub fn update(&mut self, tree: &mut Tree, p: &Profile) {
        if self.shape == (p.enforce_campaign_order, p.campaign_order.clone()) {
            // Kept current, so a rebuild after the labels are measured again
            // shows (and saves on from) what the player has typed.
            if self.profile != *p {
                p.clone_into(&mut self.profile);
            }
            self.follow_size(tree);
        } else {
            self.rebuild(tree, p);
        }
    }

    /// Resized by its grip: the body follows (nothing while the size holds).
    pub fn follow_size(&mut self, tree: &mut Tree) {
        if tree.rect(self.window).map(|r| [r.w, r.h]) != self.fitted {
            self.fit_view(tree);
        }
    }

    /// The "Enforce this profile" box shows `on`.
    pub fn set_enforce(&mut self, tree: &mut Tree, on: bool) {
        self.enforce.1 = on;
        if let Some(id) = self.enforce.0
            && let Some(b) = tree.control_mut::<CheckBox>(id)
            && b.checked() != on
        {
            b.set_checked(on);
        }
    }

    /// Each frame with the resources: the labels'
    /// widths, once they have landed; a change lays the window out again.
    pub fn measure(&mut self, tree: &mut Tree, res: &mut Resources) {
        let scale = *tree.scale();
        let frame = self.window;
        let mut width = |t: EdenText| -> Option<Unit> {
            let StringState::Ready(s) = res.strings().get(eden_key(t)) else {
                return None;
            };
            let rich = s.rich().clone();
            let req = TextRequest {
                text: &rich,
                rect: Rect::default(),
                style: u32::MAX,
                extra_effects: 0,
                colour: None,
                flags: LayoutFlags(LayoutFlags::NO_WRAP),
                hovered_anchor: None,
                slots: &[],
                frame,
                generation: 0,
            };
            Some(text::measure(res, &req, &scale)[0].ceil())
        };
        let mut edit_label: Unit = 0.0;
        for f in FIELDS {
            let Some(w) = width(f.label()) else {
                return;
            };
            edit_label = edit_label.max(w);
        }
        let mut checks = Vec::new();
        for t in FLAGS
            .iter()
            .map(|f| f.label())
            .chain([EdenText::OptionsPlaystyleEnforce])
        {
            let Some(w) = width(t) else {
                return;
            };
            checks.push((t, w));
        }
        self.set_measured(tree, Measured { edit_label, checks });
    }

    /// The labels' measured widths ([`Self::measure`]).
    fn set_measured(&mut self, tree: &mut Tree, measured: Measured) {
        if self.measured.as_ref() != Some(&measured) {
            self.measured = Some(measured);
            let p = self.profile.clone();
            // At its default place it is centred at the measured size.
            let centred = super::form::at_default(tree, super::toolbox::key::PLAYSTYLE);
            if centred {
                self.sized = None;
            }
            self.rebuild(tree, &p);
            if centred {
                super::form::centre(tree, self.window);
                self.follow_size(tree);
            }
        }
    }

    /// The label column and the column at `scale`: wide enough for the
    /// longest label (box or check box), at least [`COLUMN_W`], inside
    /// `room`.
    fn columns(&self, scale: &UiScale, room: Unit) -> Columns {
        let form = Form::at(scale);
        // Before the texts land: an estimate of the longest labels.
        let (edit_label, check_label) = self.measured.as_ref().map_or(
            (30.0 * 0.6 * form.line_h, 52.0 * 0.6 * form.line_h),
            |m| {
                let widest = m.checks.iter().map(|&(_, w)| w).fold(0.0, Unit::max);
                (m.edit_label, widest)
            },
        );
        let label_w = (edit_label + 2.0 * ROW_GAP).max(LABEL_W).ceil();
        let want = COLUMN_W
            .max(label_w + EDIT_MIN_W)
            .max(CHECK_SIZE + BOX_GAP + check_label + 2.0)
            .ceil();
        let column = want.min(room).max(1.0);
        Columns {
            label_w: label_w.min(column * 0.6).floor(),
            column,
        }
    }

    /// A check box row's lines: two when its label must wrap.
    fn check_lines(&self, text: EdenText, column: Unit) -> usize {
        let w = self.measured.as_ref().map_or(0.0, |m| m.check(text));
        if w > column - CHECK_SIZE - BOX_GAP {
            2
        } else {
            1
        }
    }

    /// Line `line`'s height.
    fn line_h(&self, form: Form, line: Line, column: Unit) -> Unit {
        match line {
            Line::Edit(_) => form.row_h,
            Line::Check(flag) => form.check_h(self.check_lines(flag.label(), column)),
            Line::Enforce => {
                form.check_h(self.check_lines(EdenText::OptionsPlaystyleEnforce, column))
            }
            Line::Heading(_) | Line::Campaign(_) => HEADER_H,
        }
    }

    /// The gap under `line`.
    const fn gap_under(line: Line) -> Unit {
        match line {
            Line::Edit(_) => ROW_GAP,
            Line::Check(_) | Line::Enforce | Line::Heading(_) | Line::Campaign(_) => CHECK_GAP,
        }
    }

    fn add(
        &mut self,
        tree: &mut Tree,
        (rect, grow): (Rect, Grow),
        control: Box<dyn Control>,
    ) -> FrameId {
        let id = tree.add(self.scroll, FrameSpec::new(rect, control));
        self.frames.push((id, rect, grow));
        id
    }

    fn label(&mut self, tree: &mut Tree, at: (Rect, Grow), text: LabelText) {
        let flags = LayoutFlags(LayoutFlags::V_CENTRE | LayoutFlags::NO_WRAP);
        let id = self.add(
            tree,
            at,
            Box::new(Label::new(text, TextSource::Runtime, u32::MAX, 0, flags)),
        );
        tree.set_mouse_enabled(id, false);
    }

    #[allow(
        clippy::float_cmp,
        reason = "a size compared with the one it was set to"
    )]
    fn rebuild(&mut self, tree: &mut Tree, p: &Profile) {
        for (f, ..) in self.frames.drain(..) {
            tree.remove(f);
        }
        self.checks.clear();
        self.edits.clear();
        self.arrows.clear();
        self.headers.clear();
        self.enforce.0 = None;
        self.shape = (p.enforce_campaign_order, p.campaign_order.clone());
        p.clone_into(&mut self.profile);
        let scale = *tree.scale();
        let form = Form::at(&scale);
        let [left, top, right, bottom] = client_border(super::builds::WINDOW_STYLE);
        let all = lines(p, self.open);
        // The window's room: the screen, less the margins above and below.
        let room = [
            (scale.screen[0] - left - right - 2.0 * ROW_GAP).max(1.0),
            (scale.screen[1] - 2.0 * SCREEN_MARGIN - top - bottom).max(1.0),
        ];
        let height = |this: &Self, column: Unit| {
            all.iter()
                .map(|&l| this.line_h(form, l, column) + Self::gap_under(l))
                .sum::<Unit>()
                + ROW_GAP
        };
        let bar = BAR_WIDTH + CONTENT_GAP;
        let mut cols = self.columns(&scale, room[0]);
        let mut content_h = height(self, cols.column);
        let scrolls = content_h > room[1] + HIDE_SLACK;
        if scrolls {
            cols = self.columns(&scale, room[0] - bar);
            content_h = height(self, cols.column);
        }
        let mut y = ROW_GAP;
        for line in all {
            let h = self.line_h(form, line, cols.column);
            self.line(tree, p, line, Rect::new(ROW_GAP, y, cols.column, h), cols);
            y += h + Self::gap_under(line);
        }
        let client = [
            2.0 * ROW_GAP + cols.column + if scrolls { bar } else { 0.0 },
            content_h.min(room[1]),
        ];
        let auto = [left + client[0] + right, top + client[1] + bottom];
        // A size the player gave it by the grip (it differs from the one
        // this last set) is kept; the least width is the least column's.
        let size = match (self.sized, tree.rect(self.window)) {
            (Some(s), Some(r)) if [r.w, r.h] != s => [r.w, r.h],
            _ => auto,
        };
        self.sized = Some(auto);
        tree.set_min_size(
            self.window,
            [auto[0], top + bottom + client[1].min(MIN_CLIENT_H)],
        );
        if let Some(r) = tree.rect(self.window) {
            let y = r.y.min(scale.screen[1] - SCREEN_MARGIN - size[1]).max(0.0);
            tree.set_rect(self.window, Rect::new(r.x, y, size[0], size[1]));
        }
        self.content_h = content_h;
        self.column = cols.column;
        self.fit_view(tree);
    }

    /// The scrolled body over the client the window has now.
    fn fit_view(&mut self, tree: &mut Tree) {
        let [left, top, right, bottom] = client_border(super::builds::WINDOW_STYLE);
        let Some(r) = tree.rect(self.window) else {
            return;
        };
        let view = Rect::new(
            left,
            top,
            (r.w - left - right).max(0.0),
            (r.h - top - bottom).max(0.0),
        );
        tree.set_rect(self.scroll, view);
        let content_h = self.content_h;
        if let Some(v) = tree.control_mut::<ScrollView>(self.scroll) {
            v.set_content_height(content_h);
            v.fit(view);
        }
        // The rows follow the width beside the bar (GWToolbox's text boxes
        // are a share of the window, its arrows at its right edge).
        let room = tree
            .control_mut::<ScrollView>(self.scroll)
            .map_or(view.w, |v| v.content_rect(view).w);
        let extra = (room - 2.0 * ROW_GAP - self.column).max(0.0);
        super::form::lay(tree, &self.frames, extra);
        self.fitted = Some([r.w, r.h]);
    }

    fn line(&mut self, tree: &mut Tree, p: &Profile, line: Line, r: Rect, cols: Columns) {
        let form = Form::at(tree.scale());
        match line {
            Line::Heading(i) => {
                let Some(&(text, _)) = SECTIONS.get(i) else {
                    return;
                };
                let header = GroupHeader {
                    name: LabelText::eden(text),
                    open: self.open.get(i).copied().unwrap_or(false),
                    fixed: false,
                };
                let id = self.add(tree, (r, Grow::Fill), Box::new(header));
                self.headers.push((id, i));
            }
            Line::Check(flag) => {
                let on = *flag.slot(&mut p.clone());
                let id = self.add(
                    tree,
                    (r, Grow::Fill),
                    Box::new(CheckBox::new(
                        LabelText::eden(flag.label()),
                        TextSource::Runtime,
                        on,
                    )),
                );
                self.checks.push((id, flag));
            }
            Line::Edit(field) => {
                let label_w = cols.label_w;
                self.label(
                    tree,
                    (Rect::new(r.x, r.y, label_w, r.h), Grow::Keep),
                    LabelText::eden(field.label()),
                );
                let mut edit = EditBox::new();
                edit.set_max_char_count(field.max_chars());
                let units: Vec<u16> = field.text(p).encode_utf16().collect();
                let _ = edit.set_text(&units);
                // The edit on the row's button rows.
                let boxed = form.edit(form.row(r.x + label_w, r.y, r.w - label_w));
                let id = self.add(tree, (boxed, Grow::Fill), Box::new(edit));
                self.edits.push((id, field));
            }
            Line::Campaign(i) => {
                // `"%d. %s"` with `Resources::GetCampaignName`.
                let name = p.campaign_order.get(i).and_then(|&c| campaign::name_id(c));
                let n = u32::try_from(i.saturating_add(1)).unwrap_or(u32::MAX);
                let key = StringKey::EdenIds {
                    text: EdenText::PlaystyleCampaignLine,
                    nums: [n, 0, 0, 0, 0],
                    ids: [name, None],
                };
                // The attribute arrow's 32-unit art
                // shrunk to the row, a square each (**OURS**).
                let side = r.h.min(super::skills_window::parts::ARROW_SIDE);
                let label_w = r.w - 2.0 * (side + ROW_GAP);
                self.label(
                    tree,
                    (Rect::new(r.x, r.y, label_w, r.h), Grow::Fill),
                    LabelText::Client(TextSlot::new(key)),
                );
                // GWToolbox's `ArrowButton`s as the client's
                // arrow buttons (the attribute list's raise / lower art).
                for (k, up) in [true, false].into_iter().enumerate() {
                    let offset = f32::from(u8::try_from(k).unwrap_or(0)) * (side + ROW_GAP);
                    let at = Rect::new(r.x + label_w + ROW_GAP + offset, r.y, side, r.h);
                    let button = super::skills_window::parts::ArrowButton {
                        raise: up,
                        number: eden_client::ui_art::RichText::default(),
                        generation: 0,
                        side,
                    };
                    let id = self.add(tree, (at, Grow::Right), Box::new(button));
                    self.arrows.push((id, i, up));
                }
            }
            Line::Enforce => {
                let id = self.add(
                    tree,
                    (r, Grow::Fill),
                    Box::new(CheckBox::new(
                        LabelText::eden(EdenText::OptionsPlaystyleEnforce),
                        TextSource::Runtime,
                        self.enforce.1,
                    )),
                );
                self.enforce.0 = Some(id);
            }
        }
    }

    /// Whether `n` is one of the window's.
    #[must_use]
    pub fn owns(&self, n: Notify) -> bool {
        let (Notify::Activated(id)
        | Notify::EditChanged(id)
        | Notify::CloseClicked(id)
        | Notify::CheckedOn(id)
        | Notify::CheckedOff(id)) = n
        else {
            return false;
        };
        id == self.window || id == self.scroll || self.frames.iter().any(|f| f.0 == id)
    }

    /// A notify on its parts, applied to `p`.
    pub fn action(
        &mut self,
        tree: &mut Tree,
        n: Notify,
        p: &mut Profile,
    ) -> Option<PlaystyleAction> {
        let changed = |c: bool| c.then_some(PlaystyleAction::Changed);
        match n {
            Notify::CloseClicked(id) if id == self.window => Some(PlaystyleAction::Close),
            Notify::CheckedOn(id) | Notify::CheckedOff(id) if self.enforce.0 == Some(id) => {
                self.enforce.1 = matches!(n, Notify::CheckedOn(_));
                Some(PlaystyleAction::Enforce(self.enforce.1))
            }
            Notify::CheckedOn(id) | Notify::CheckedOff(id) => {
                let (_, flag) = self.checks.iter().find(|(f, _)| *f == id)?;
                let on = matches!(n, Notify::CheckedOn(_));
                let slot = flag.slot(p);
                let was = std::mem::replace(slot, on);
                changed(was != on)
            }
            Notify::EditChanged(id) => {
                let (_, field) = self.edits.iter().find(|(f, _)| *f == id)?;
                let text = tree
                    .control_mut::<EditBox>(id)
                    .map(|e| String::from_utf16_lossy(e.typed_units()))?;
                changed(field.apply(p, &text))
            }
            Notify::Activated(id) => {
                // A section header opens or closes
                // its section (`CollapsingHeader`).
                if let Some(&(_, i)) = self.headers.iter().find(|(f, _)| *f == id) {
                    if let Some(open) = self.open.get_mut(i) {
                        *open = !*open;
                    }
                    self.rebuild(tree, p);
                    return None;
                }
                let &(_, i, up) = self.arrows.iter().find(|(f, _, _)| *f == id)?;
                changed(swap(&mut p.campaign_order, i, up))
            }
            _ => None,
        }
    }

    /// Removes it.
    pub fn close(self, tree: &mut Tree) {
        tree.remove(self.window);
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::game::{ScaleInputs, UiScale, UiScaleLevel};

    fn tree() -> Tree {
        crate::game::test_support::tree([1280, 800])
    }

    /// A check box, a number box and an arrow change the profile; the
    /// campaign rows follow "Enforce campaign order" (a rebuild); a number
    /// box that does not read keeps the value. Fails when `update` never
    /// rebuilds (no arrows).
    #[test]
    fn the_window_edits_the_profile() {
        let mut t = tree();
        let mut p = Profile::default();
        let mut w = PlaystyleWindow::open(&mut t, &p);
        assert!(w.arrows.is_empty(), "no order shown while it is off");
        let (order_box, _) = *w
            .checks
            .iter()
            .find(|(_, f)| *f == Flag::CampaignOrder)
            .expect("box");
        assert_eq!(
            w.action(&mut t, Notify::CheckedOn(order_box), &mut p),
            Some(PlaystyleAction::Changed)
        );
        assert!(p.enforce_campaign_order);
        w.update(&mut t, &p);
        assert_eq!(w.arrows.len(), 2 * p.campaign_order.len());
        let (down, _, _) = *w
            .arrows
            .iter()
            .find(|(_, i, up)| *i == 0 && !*up)
            .expect("arrow");
        assert_eq!(
            w.action(&mut t, Notify::Activated(down), &mut p),
            Some(PlaystyleAction::Changed)
        );
        assert_eq!(p.campaign_order, [2, 1, 3, 4]);
        assert!(Field::MaxHeroes.apply(&mut p, "3"));
        assert!(!Field::MaxHeroes.apply(&mut p, "x"), "not a number: kept");
        assert_eq!(p.max_party_heroes, 3);
        assert!(Field::HeroAllow.apply(&mut p, "5,7"));
        assert_eq!(p.hero_allow_list, [5, 7]);
        assert_eq!(
            w.action(&mut t, Notify::CloseClicked(w.window), &mut p),
            Some(PlaystyleAction::Close)
        );
    }

    /// An edit that does not change the campaign rows still reaches the
    /// window's copy, so a later rebuild starts from it. Fails if the copy
    /// changes only on a rebuild: a relayout shows the old values.
    #[test]
    fn an_edit_reaches_the_copy_a_rebuild_starts_from() {
        let mut t = tree();
        let mut p = Profile::default();
        let mut w = PlaystyleWindow::open(&mut t, &p);
        "abc".clone_into(&mut p.notes);
        w.update(&mut t, &p);
        assert_eq!(w.profile.notes, "abc");
    }

    /// Dragged wider, a box and a check row reach the wider body's edge and
    /// the arrows stay at it; a rebuild (another section open) keeps that;
    /// dragged back, every row is where it opened. Catches the rows staying in
    /// the least column.
    #[test]
    fn the_rows_follow_a_dragged_width() {
        let mut t = tree();
        let mut p = Profile {
            enforce_campaign_order: true,
            ..Profile::default()
        };
        let mut w = PlaystyleWindow::open(&mut t, &p);
        let rects = |w: &PlaystyleWindow, t: &Tree| -> Vec<_> {
            w.frames.iter().map(|f| t.rect(f.0).expect("row")).collect()
        };
        let first = rects(&w, &t);
        let three = |w: &PlaystyleWindow, t: &Tree| {
            [w.edits[0].0, w.checks[0].0, w.arrows[1].0].map(|id| t.rect(id).expect("row"))
        };
        let before = three(&w, &t);
        // Tall enough to show every row, no bar.
        let [from, to] = crate::game::toolbox::drag_grip(&mut t, w.window, [150.0, 400.0]);
        assert!((to.w - from.w - 150.0).abs() < 0.01, "{from:?} {to:?}");
        w.update(&mut t, &p);
        let wide = three(&w, &t);
        for (a, b) in before.iter().zip(&wide) {
            assert!((b.right() - a.right() - 150.0).abs() < 0.01, "{a:?} {b:?}");
        }
        assert!((wide[2].w - before[2].w).abs() < 0.01, "an arrow's width");
        let storage = |w: &PlaystyleWindow| w.headers.iter().find(|h| h.1 == 4).expect("it").0;
        for _ in 0..2 {
            let id = storage(&w);
            w.action(&mut t, Notify::Activated(id), &mut p);
            assert_eq!(three(&w, &t), wide, "a rebuild keeps the width");
        }
        crate::game::toolbox::drag_grip(&mut t, w.window, [-150.0, 0.0]);
        w.update(&mut t, &p);
        for (a, b) in first.iter().zip(rects(&w, &t)) {
            assert!(
                (a.x - b.x).abs() < 0.01 && (a.w - b.w).abs() < 0.01,
                "{a:?} {b:?}"
            );
        }
    }

    /// It opens centred and as tall as its rows (no bar while they fit), and
    /// again when its labels are measured or it is reset; a dragged size and
    /// place are kept by both and by a reopen. Catches it opening at the top
    /// left at its least height, or a saved size lost.
    #[test]
    fn it_opens_centred_and_as_tall_as_its_rows() {
        let mut t = tree();
        let p = Profile::default();
        let screen = t.scale().screen;
        let centred = |w: &PlaystyleWindow, t: &Tree| {
            let r = t.rect(w.window).expect("window");
            assert!((r.x * 2.0 + r.w - screen[0]).abs() <= 2.0, "{r:?}");
            assert!((r.y * 2.0 + r.h - screen[1]).abs() <= 2.0, "{r:?}");
            let client =
                crate::game::toolbox::client(t, w.window, super::super::builds::WINDOW_STYLE);
            let high = client.expect("client").h;
            assert!((high - w.content_h).abs() < 0.01, "{high} {}", w.content_h);
            r
        };
        let mut w = PlaystyleWindow::open(&mut t, &p);
        let first = centred(&w, &t);
        // Other label widths than the estimate's, as `measure` lands them.
        let wider = |w: &mut PlaystyleWindow, t: &mut Tree, by: Unit| {
            let checks = vec![(FLAGS[0].label(), COLUMN_W + by)];
            w.set_measured(
                t,
                Measured {
                    edit_label: 40.0,
                    checks,
                },
            );
        };
        wider(&mut w, &mut t, 200.0);
        assert!((centred(&w, &t).w - first.w).abs() > 1.0, "the width moved");
        let key = crate::game::toolbox::key::PLAYSTYLE;
        let [_, dragged] = crate::game::toolbox::drag_grip(&mut t, w.window, [60.0, 40.0]);
        w.update(&mut t, &p);
        wider(&mut w, &mut t, 190.0);
        assert_eq!(t.rect(w.window), Some(dragged), "kept by a measure");
        w.close(&mut t);
        let w = PlaystyleWindow::open(&mut t, &p);
        let r = t.rect(w.window).expect("window");
        for (a, b) in [
            (r.x, dragged.x),
            (r.y, dragged.y),
            (r.w, dragged.w),
            (r.h, dragged.h),
        ] {
            assert!((a - b).abs() <= 1.0, "a reopen: {r:?} {dragged:?}");
        }
        t.reset_window(key);
        centred(&w, &t);
    }

    /// Only "Campaign progression" opens at first;
    /// a header's press opens its section (its boxes appear) and closes it
    /// again; at every size the window lies inside the screen less its
    /// margins, its edits sit on the form rows, and a check row is a tight
    /// check box row. Catches the sections all open, a header that does not
    /// toggle, a window past the screen or button-high check rows.
    #[test]
    fn sections_collapse_and_the_window_fits_the_screen() {
        for level in UiScaleLevel::ALL {
            let mut t = Tree::new(UiScale::new(
                ScaleInputs::desktop(level),
                &crate::game::test_support::heights(),
                [1280, 800],
            ));
            let mut p = Profile::default();
            let mut w = PlaystyleWindow::open(&mut t, &p);
            assert_eq!(w.open, [true, false, false, false, false], "{level:?}");
            assert!(w.checks.iter().all(|(_, f)| *f != Flag::NoXunlai));
            let r = t.rect(w.window).expect("window");
            let screen = t.scale().screen;
            assert!(
                r.x >= 0.0 && r.right() <= screen[0] + 0.5,
                "{level:?}: {r:?}"
            );
            assert!(
                r.bottom() <= screen[1] - SCREEN_MARGIN + 0.5,
                "{level:?}: {r:?}"
            );
            let mismatches = crate::game::form::row_mismatches(&t, w.window);
            assert_eq!(mismatches, Vec::<String>::new(), "{level:?}");
            let form = Form::at(t.scale());
            let (check, _) = w.checks[0];
            assert!(
                t.rect(check).expect("check").h < form.row_h,
                "{level:?}: tight"
            );
            let storage = w.headers.iter().find(|(_, i)| *i == 4).expect("header").0;
            assert_eq!(w.action(&mut t, Notify::Activated(storage), &mut p), None);
            assert!(w.checks.iter().any(|(_, f)| *f == Flag::NoXunlai), "opened");
            let storage = w.headers.iter().find(|(_, i)| *i == 4).expect("header").0;
            w.action(&mut t, Notify::Activated(storage), &mut p);
            assert!(w.checks.iter().all(|(_, f)| *f != Flag::NoXunlai), "closed");
        }
    }

    /// "Enforce this profile" shows the host's state through a
    /// rebuild and answers with its own action, the profile untouched.
    /// Catches the box lost in a rebuild or written into the profile.
    #[test]
    fn the_enforce_box_follows_the_host() {
        let mut t = tree();
        let mut p = Profile::default();
        let mut w = PlaystyleWindow::open(&mut t, &p);
        w.set_enforce(&mut t, true);
        p.enforce_campaign_order = true;
        w.update(&mut t, &p);
        let id = w.enforce.0.expect("the box");
        assert_eq!(
            t.control_mut::<CheckBox>(id).map(|b| b.checked()),
            Some(true)
        );
        let before = p.clone();
        assert_eq!(
            w.action(&mut t, Notify::CheckedOff(id), &mut p),
            Some(PlaystyleAction::Enforce(false))
        );
        assert_eq!(p, before, "not the profile's");
    }
}
