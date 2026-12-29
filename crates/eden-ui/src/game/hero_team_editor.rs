//! GWToolbox's Hero Builds
//! team editor window as GWToolbox d67747b9b draws it (`Utils/TeamBuild.cpp`
//! `DrawHeroBuildsContent` 892-1250 and `DrawEditWindow` 1254-1376), over the
//! model `eden_client::qol::builds::edit`.
//!
//! | Here | GWToolbox (`TeamBuild.cpp` d67747b9b) |
//! |---|---|
//! | a row's label | 923-926: `"P"` for the player's slot, `"#n"` counting the heroes |
//! | a view row | 961-975: the build's name, under it its bar's icons (`DrawSkillbar`, `row_height` squares; nothing when the code does not decode) |
//! | the row's icon buttons | 977-1043, at `btns_start` (`min_row_width = row_height * 15` less the buttons): Send (the chat icon of 0x22EA6), Load (`LoadFromTemplate`, cell 2 of 0x40D6B; a blank square when it cannot load), the edit toggle, the "more options" menu (`ICON_FA_ELLIPSIS_V`) |
//! | the build menu | 1044-1093: "View build" and "Copy build code", "Move up" / "Move down" (not for the player's slot, never across it) and "Delete build" |
//! | the player's edited row | 1193-1214: "Pcons:", under it the Pcons window's pcons, each its item's image in a square of two text lines, wrapping at the row's width, the build's on `build_edit_pcon_enabled_color`; a press toggles it |
//! | an edited row | 932-958 and 1096-1189: one row at a time (`editing_build_idx_`); a name box, a code box beside the buttons, and for a hero the hero list, the panel and behaviour buttons and `n/8` (its skills popup: `skill_px = 48`, a press toggles a skill's disabled bit) |
//! | above the rows | `DrawEditWindow` 1275-1276: "Hero Build Name" and "Group" boxes, their labels right of them |
//! | under the rows | 1225-1246: "Add Player Slot" / "Add Hero Slot" while they apply; 1291-1336: Up / Down (the team in the list), Duplicate, Delete (asks), the Mode list ("Don't change", "Normal Mode", "Hard Mode"), Close at the right; 1342-1364: "Send Teambuild code in chat" (disabled while `ChatCodeTooLong`), "Copy Teambuild code" (`eden_client::qol::builds::team_code`), "Send all builds in chat" (asks) |
//!
//! **OURS**: the client's captioned window sized to its rows
//! (`ImGuiWindowFlags_AlwaysAutoResize`); `row_height` is the client's native button height (one
//! text line and the button border, as `ImGui`'s two text lines); the edit toggle, the panel and
//! behaviour buttons draw words for GWToolbox's Font Awesome icons, each as wide as its longest
//! label; the edit toggle of the edited row is the green skin (`ImGuiCol_ButtonActive`); a hero
//! row's hero name stands right of its build name over the buttons (GWToolbox: `"name (hero)"`);
//! "Delete build" deletes at once (GWToolbox asks); a team-level confirm (Delete, "Send all") is
//! a one-entry menu under its button (GWToolbox: `ConfirmButton`'s popup); Close follows "Mode"
//! (GWToolbox: at the row's right); the pcons are the Pcons window's cells (no button frame, no
//! help mark after "Pcons:"; the tip is the pcon's abbreviation, GWToolbox's its chat name).
//! Where Load cannot load a player build but a roster card has its primary, the
//! `ManageTemplates` icon takes Load's place, tip "Reroll to \<name\> and load build", its press
//! confirmed by the one-entry menu (GWToolbox `IconButtonConfirm`, "Are you sure?";
//! `TeamBuild.cpp` d67747b9b 995-1001) and then [`EditorAction::Load`]. The boxes' text is read
//! back by the host ([`HeroTeamEditor::edited`]); a structural change rebuilds the rows.
//!
//! Source: layout from GWToolbox++ `TeamBuild.cpp`; the icon sheets'
//! file ids and cells from its `GuiUtils.cpp` (`TEMPLATE_ICONS_FILE_ID`,
//! `GW_BUTTON_ICONS_FILE_ID`, `IconButton`).

use eden_client::eden_text::EdenText;
use eden_client::pcons::Pcon;
use eden_client::ui_art::RichText;
use eden_client::ui_strings::StringKey;

use super::alcohol::plain;
use super::form::{Form, ROW_GAP};
use super::pcons::{ENABLED_BG, PconCell, cell_control};
use super::skills_window::menu::{MenuItem, MenuKind, MenuPopup};
use super::skills_window::parts::ImageList;
use super::skin::{self, ImageCell};
use super::strings::{StringState, TextSlot};
use super::text::{self, LabelText, LayoutFlags, TextRequest};
use super::widgets::button::{BORDER_SUM, Button, ButtonSkin, ButtonState};
use super::widgets::drop_list::DropList;
use super::widgets::edit_box::EditBox;
use super::widgets::label::Label;
use super::widgets::scroll_bar::{BAR_WIDTH, CONTENT_GAP, HIDE_SLACK};
use super::widgets::scroll_view::ScrollView;
use super::widgets::window_frame::{Window, client_border};

use super::skillbar::slot::draw_skill_icon;
use super::{
    Blend, Control, DrawList, FrameEvent, FrameId, FrameSpec, FrameView, Nonclient, Notify, Rect,
    Resources, TextSource, Tree, UiScale, Unit,
};

/// The window's frame name.
pub const FRAME_NAME: &str = "EdenHeroTeamEditor";
/// The window's distance from the screen's top
/// and bottom when cut to it (the Hotkeys window's, **OURS**).
const SCREEN_MARGIN: Unit = 24.0;
/// `min_row_width = row_height * 15.f`.
const ROW_HEIGHTS: Unit = 15.0;
/// The row label's width ("#8"), in text heights (assumed).
const LABEL_LINES: Unit = 1.6;
/// The skills popup's icon side, px (`skill_px = 48`).
const SKILL_PX: f32 = 48.0;
/// A disabled skill's dimming (`IM_COL32(0, 0, 0, 140)`).
const DISABLED_TINT: [u8; 4] = [0, 0, 0, 140];
/// A bar's slots.
const BAR: usize = 8;
/// A pcon cell's side in text lines (`skill_h = CalcTextSize(" ").y * 2`;
/// each cell its item's image, so GWToolbox's size).
const PCON_LINES: Unit = 2.0;
/// The name and code boxes' most characters (`char name[128]`, `code[128]`).
const TEXT_CHARS: u32 = 128;
/// `TEMPLATE_ICONS_FILE_ID`: 23-texel icons on a 128 x 64 sheet, two cells
/// per icon (`base = icon * 2`).
const TEMPLATE_ICONS: ImageList = ImageList {
    file: 0x4_0D6B,
    cell: [23, 23],
    sheet: [128, 64],
};
/// `GwButtonIcon::LoadFromTemplate` (1): cell `1 * 2`.
const LOAD_CELL: u32 = 2;
/// `GwButtonIcon::ManageTemplates` (3): cell `3 * 2`.
const MANAGE_CELL: u32 = 6;
/// Its opaque texels (the decoded art: columns 4..=20, rows 3..=21).
const MANAGE_INK: [Unit; 4] = [4.0, 3.0, 21.0, 22.0];
/// The load icon's opaque texels in its cell, `[x0, y0, x1, y1]` (end
/// exclusive; the decoded art): columns 5..=21 of 23, so the cell's
/// centre is 2 texels left of the arrow's.
const LOAD_INK: [Unit; 4] = [5.0, 3.0, 22.0, 19.0];
/// The chat icon's opaque texels (columns 2..=37, rows 2..=27).
const CHAT_INK: [Unit; 4] = [2.0, 2.0, 38.0, 28.0];
/// An icon's margin inside a button's drawn body, a share of the body's
/// height (**OURS**).
const ICON_MARGIN: Unit = 0.2;
/// The menu button's three dots: one dot is this share of the body's
/// height; dots and gaps alike, five dots tall (**OURS**).
const DOT_SHARE: Unit = 0.1;
/// `GW_BUTTON_ICONS_FILE_ID`: the chat icon, 40 x 32 at the top-left of a
/// 64 x 64 sheet.
const CHAT_ICON: ImageList = ImageList {
    file: 0x2_2EA6,
    cell: [40, 32],
    sheet: [64, 64],
};
/// The build menu's values.
const MENU_UP: u32 = 0;
/// "Move down".
const MENU_DOWN: u32 = 1;
/// "Delete build".
const MENU_DELETE: u32 = 2;
/// "View build".
const MENU_VIEW: u32 = 3;
/// "Copy build code".
const MENU_COPY: u32 = 4;

/// One slot as the window shows it.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct SlotView {
    /// The build's name (the player's text).
    pub name: String,
    /// Its template code.
    pub code: String,
    /// The hero drop list's choice (`None`: the player's slot, no list).
    pub hero: Option<usize>,
    /// `show_panel`.
    pub panel: bool,
    /// `behavior` (0 Fight, 1 Guard, 2 Avoid Combat).
    pub behavior: u32,
    /// `disabled_skills`, one bit per bar slot.
    pub disabled: u8,
    /// The code's bar: each slot's icon file and elite flag (`None`: empty).
    pub skills: [Option<(Option<u32>, bool)>; BAR],
    /// The Load icon shows (the build loads on its target).
    pub load: bool,
    /// The roster card Load rerolls to (shown while
    /// [`Self::load`] is not).
    pub reroll: Option<RerollTo>,
    /// The player's pcons row while edited
    /// (the Pcons window's order, `enabled`: the build names it; empty for
    /// a hero's row).
    pub pcons: Vec<PconCell>,
}

/// A roster card (its name is drawn, never read).
#[derive(Clone, Debug)]
pub struct RerollTo {
    /// The roster.
    pub roster: std::sync::Arc<eden_client::PregameCharacters>,
    /// The card.
    pub slot: usize,
}

impl PartialEq for RerollTo {
    fn eq(&self, other: &Self) -> bool {
        std::sync::Arc::ptr_eq(&self.roster, &other.roster) && self.slot == other.slot
    }
}

impl Eq for RerollTo {}

/// What the window shows.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct EditorView {
    /// The team's name (the caption and the name box).
    pub team: String,
    /// Its `group` (the group box).
    pub group: String,
    /// Its `mode` (0 keep, 1 normal, 2 hard).
    pub mode: u32,
    /// The hero drop list's entries (client name strings), in order.
    pub heroes: Vec<StringKey>,
    /// An entry's own text instead of its client name (a mercenary's
    /// name, `GetMercDisplayName`); shorter or empty: the client names.
    pub hero_texts: Vec<Option<String>>,
    /// Each entry's profession id (0: none,
    /// no icon), its icon before the name in the open list (GWToolbox's
    /// hero combo, `1f26e25f4`); shorter or empty: no icons.
    pub professions: Vec<u8>,
    /// The slots, top first.
    pub slots: Vec<SlotView>,
    /// "Add Player Slot" shown.
    pub add_player: bool,
    /// "Add Hero Slot" shown.
    pub add_hero: bool,
    /// `ChatCodeTooLong` (Send disabled).
    pub code_too_long: bool,
}

impl EditorView {
    /// The parts a rebuild depends on: all but the edited row's text and
    /// icons (its boxes hold them; a typed character keeps the box) and the
    /// Load icons (shown or hidden in place).
    fn shape(&self, editing: Option<usize>) -> Self {
        let mut v = self.clone();
        v.team.clear();
        v.group.clear();
        for (i, s) in v.slots.iter_mut().enumerate() {
            s.load = false;
            if Some(i) == editing {
                s.name.clear();
                s.code.clear();
                s.skills = [None; BAR];
            }
        }
        v
    }

    /// The hero list's entries: "Choose Hero", then each hero's name (a
    /// mercenary's own name where [`Self::hero_texts`] has one).
    fn hero_items(&self) -> Vec<LabelText> {
        std::iter::once(LabelText::eden(EdenText::HeroEditChooseHero))
            .chain(
                self.heroes
                    .iter()
                    .enumerate()
                    .map(|(i, &k)| match self.hero_texts.get(i) {
                        Some(Some(text)) => LabelText::Authored(plain(text)),
                        _ => LabelText::Client(TextSlot::new(k)),
                    }),
            )
            .collect()
    }

    /// Slot `i`'s hero name (`None`: the player's, or no hero chosen).
    fn hero_name(&self, i: usize) -> Option<StringKey> {
        let chosen = self.slots.get(i)?.hero?.checked_sub(1)?;
        self.heroes.get(chosen).copied()
    }
}

/// What a press asks for.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum EditorAction {
    /// Slot `0`'s hero list chose entry `1`.
    Hero(usize, usize),
    /// Slot's panel button.
    Panel(usize),
    /// Slot's behaviour button.
    Behavior(usize),
    /// Slot's "Delete build".
    Delete(usize),
    /// Slot `0`'s skill `1` toggled (`disabled_skills ^= 1 << k`).
    Skill(usize, usize),
    /// Slot's Send (`build.Send`).
    Send(usize),
    /// Slot's Load (`build.Load`).
    Load(usize),
    /// Slot's "Move up".
    MoveUp(usize),
    /// Slot's "Move down".
    MoveDown(usize),
    /// Slot's "View build" (`build.View`).
    View(usize),
    /// Slot's "Copy build code" (`build.Copy`).
    Copy(usize),
    /// The player's slot `0` toggled pcon `1`
    /// (`build.pcons` emplace / erase).
    Pcon(usize, Pcon),
    /// "Add Player Slot".
    AddPlayer,
    /// "Add Hero Slot".
    AddHero,
    /// "Close" or the close box.
    Close,
    /// The team one up the list ("Up").
    TeamUp,
    /// "Down".
    TeamDown,
    /// "Duplicate".
    Duplicate,
    /// "Delete", confirmed.
    DeleteTeam,
    /// The Mode list chose `0` (0 keep, 1 normal, 2 hard).
    Mode(u32),
    /// "Send all builds in chat", confirmed.
    SendAll,
    /// "Send Teambuild code in chat" (`Send`).
    SendCode,
    /// "Copy Teambuild code" (`Copy`).
    CopyCode,
}

/// The team's controls under the rows.
#[derive(Clone, Copy, Debug)]
struct TeamIds {
    up: FrameId,
    down: FrameId,
    duplicate: FrameId,
    delete: FrameId,
    mode: FrameId,
    send_all: FrameId,
    /// "Send Teambuild code in chat", "Copy Teambuild
    /// code".
    send_code: FrameId,
    copy_code: FrameId,
}

/// One slot's frames.
#[derive(Clone, Copy, Debug)]
struct SlotIds {
    send: FrameId,
    load: FrameId,
    /// The reroll icon, in Load's place (a view with a card).
    reroll: Option<FrameId>,
    edit: FrameId,
    menu: FrameId,
    /// The edited row's boxes.
    boxes: Option<(FrameId, FrameId)>,
    hero: Option<FrameId>,
    panel: Option<FrameId>,
    behavior: Option<FrameId>,
    skills: Option<FrameId>,
}

/// The text buttons' widths, units: each label measured plus the button
/// border ([`HeroTeamEditor::measure`]); estimates until the texts land.
#[derive(Clone, Copy, Debug, PartialEq)]
struct Widths {
    edit: Unit,
    panel: Unit,
    behavior: Unit,
    skills: Unit,
    add_player: Unit,
    add_hero: Unit,
    close: Unit,
    /// The team controls' and labels' widths.
    up: Unit,
    down: Unit,
    duplicate: Unit,
    delete: Unit,
    mode: Unit,
    send_all: Unit,
    /// The team build code.
    send_code: Unit,
    copy_code: Unit,
    /// The labels: "Mode", and the wider of the name and group labels.
    mode_label: Unit,
    team_label: Unit,
}

impl Widths {
    /// `chars` characters' estimate at `scale`.
    fn estimate(scale: &UiScale) -> Self {
        let t = Form::at(scale).line_h;
        let w = |chars: f32| (chars * 0.6 * t + BORDER_SUM[0]).ceil();
        Self {
            edit: w(4.0),
            panel: w(11.0),
            behavior: w(12.0),
            skills: w(3.0),
            add_player: w(15.0),
            add_hero: w(13.0),
            close: w(5.0),
            up: w(2.0),
            down: w(4.0),
            duplicate: w(9.0),
            delete: w(6.0),
            mode: w(12.0) + Form::at(scale).row_h,
            send_all: w(23.0),
            send_code: w(27.0),
            copy_code: w(19.0),
            mode_label: (4.0 * 0.6 * t).ceil(),
            team_label: (15.0 * 0.6 * t).ceil(),
        }
    }

    const fn all(&self) -> [Unit; 17] {
        [
            self.edit,
            self.panel,
            self.behavior,
            self.skills,
            self.add_player,
            self.add_hero,
            self.close,
            self.up,
            self.down,
            self.duplicate,
            self.delete,
            self.mode,
            self.send_all,
            self.send_code,
            self.copy_code,
            self.mode_label,
            self.team_label,
        ]
    }

    fn differs(&self, other: &Self) -> bool {
        self.all()
            .iter()
            .zip(other.all())
            .any(|(x, y)| (x - y).abs() > 0.5)
    }
}

/// The rows' measures at `scale` (the shared
/// [`Form`] rows).
#[derive(Clone, Copy, Debug)]
struct Metrics {
    form: Form,
    /// `row_height`: a form row (the client's native button height).
    h: Unit,
    /// One text line.
    text_h: Unit,
    gap: Unit,
    label_w: Unit,
    /// The rows' left (past the label).
    x0: Unit,
    /// `min_row_width`, inside the screen.
    row_w: Unit,
}

impl Metrics {
    fn new(scale: &UiScale) -> Self {
        let [left, _, right, _] = client_border(super::builds::WINDOW_STYLE);
        let form = Form::at(scale);
        let (h, text_h, gap) = (form.row_h, form.line_h, ROW_GAP);
        let label_w = (LABEL_LINES * text_h).ceil();
        // In the scrolled body (its origin at the client area's).
        let x0 = gap + label_w + gap;
        let bar = BAR_WIDTH + CONTENT_GAP;
        let room = (scale.screen[0] - left - right - x0 - gap - bar).max(h);
        Self {
            form,
            h,
            text_h,
            gap,
            label_w,
            x0,
            row_w: (ROW_HEIGHTS * h).min(room),
        }
    }

    /// The icon buttons' width and their left (`btns_start`).
    fn buttons(&self, widths: &Widths) -> (Unit, Unit) {
        let w = 3.0 * self.h + widths.edit.max(self.h) + 3.0 * self.gap;
        (w, self.x0 + self.row_w - w)
    }
}

/// One icon of the skills popup.
#[derive(Debug, Default)]
struct SkillToggle {
    icon: Option<(Option<u32>, bool)>,
    disabled: bool,
    state: ButtonState,
}

impl Control for SkillToggle {
    fn kind(&self) -> &'static str {
        "hero_skill_toggle"
    }

    fn draw(&self, view: &FrameView<'_>, out: &mut DrawList, res: &mut Resources) {
        let (icon, elite) = self.icon.unwrap_or((None, false));
        draw_skill_icon(
            icon,
            u32::from(elite),
            view.rect,
            [0xff; 4],
            out,
            res,
            view.scale,
        );
        if self.disabled {
            skin::solid(out, view.rect, view.scale, DISABLED_TINT);
        }
    }

    fn event(&mut self, view: &FrameView<'_>, ev: FrameEvent) -> Option<Notify> {
        self.state
            .on(ev, view.enabled)
            .then_some(Notify::Activated(view.id))
    }
}

/// A view row's bar (`GuiUtils::DrawSkillbar(decoded, false)`): its
/// icons as squares the rect's height, left to right.
#[derive(Debug)]
struct SkillStrip {
    icons: [Option<(Option<u32>, bool)>; BAR],
}

impl Control for SkillStrip {
    fn kind(&self) -> &'static str {
        "hero_build_bar"
    }

    fn draw(&self, view: &FrameView<'_>, out: &mut DrawList, res: &mut Resources) {
        let side = view.rect.h;
        let mut x = view.rect.x;
        for icon in self.icons {
            let (file, elite) = icon.unwrap_or((None, false));
            let at = Rect::new(x, view.rect.y, side, side);
            draw_skill_icon(file, u32::from(elite), at, [0xff; 4], out, res, view.scale);
            x += side;
        }
    }
}

/// What an icon button draws over its skin.
#[derive(Clone, Copy, Debug)]
enum Icon {
    /// A cell of an image sheet and its opaque texels: the opaque part is
    /// fitted and centred in the button's body, at the cell's aspect.
    Cell(ImageList, u32, [Unit; 4]),
    /// `ICON_FA_ELLIPSIS_V`: three dots, one above the other.
    Dots,
}

/// GWToolbox's `GuiUtils::IconButton` / `ImGui::Button(icon)`: the
/// client's button skin with an icon on it.
#[derive(Debug)]
struct IconButton {
    button: Button,
    icon: Icon,
    /// The tip naming a roster card (drawn here: the
    /// button's own tip is a string key).
    reroll_tip: Option<RerollTo>,
}

impl IconButton {
    fn new(icon: Icon, tip: EdenText) -> Self {
        let mut button = Button::new(
            LabelText::Authored(plain("")),
            TextSource::Runtime,
            ButtonSkin::Standard,
        );
        button.set_tip(Some(eden_key(tip)));
        Self {
            button,
            icon,
            reroll_tip: None,
        }
    }

    /// The `ManageTemplates` icon with the "Reroll to
    /// <name> and load build" tip.
    fn reroll(to: RerollTo) -> Self {
        let mut b = Self::new(
            Icon::Cell(TEMPLATE_ICONS, MANAGE_CELL, MANAGE_INK),
            EdenText::HeroEditTipReroll,
        );
        b.button.set_tip(None);
        b.reroll_tip = Some(to);
        b
    }
}

/// [`EdenText::HeroEditTipReroll`] with its
/// `%str1%` as glyph slot 0 (the card's name); `None` until it lands.
fn reroll_line(res: &mut Resources) -> Option<RichText> {
    use eden_client::ui_art::{Break, RunContent, RunStyle, TextRun};
    let StringState::Ready(t) = res.strings().get(eden_key(EdenText::HeroEditTipReroll)) else {
        return None;
    };
    let text: String = t
        .rich()
        .runs
        .iter()
        .filter_map(|r| {
            if let RunContent::Text(c) = &r.content {
                Some(c.iter().collect::<String>())
            } else {
                None
            }
        })
        .collect();
    let (before, after) = text.split_once("%str1%")?;
    let run = |content| TextRun {
        content,
        style: RunStyle::default(),
        break_before: Break::None,
        indent: 0,
        bullet: false,
    };
    Some(RichText {
        runs: vec![
            run(RunContent::Text(before.chars().collect())),
            run(RunContent::Slot(0)),
            run(RunContent::Text(after.chars().collect())),
        ],
        anchors: Vec::new(),
    })
}

impl Control for IconButton {
    fn kind(&self) -> &'static str {
        "hero_icon_button"
    }

    fn draw(&self, view: &FrameView<'_>, out: &mut DrawList, res: &mut Resources) {
        self.button.draw(view, out, res);
        let body = super::toolbox::button_body(view.rect);
        match self.icon {
            Icon::Cell(list, index, ink) => {
                let at = icon_rect(body, list.cell.map(skin::to_f32), ink);
                let cell = ImageCell {
                    index,
                    cell: list.cell,
                    sheet: list.sheet,
                };
                skin::image(
                    out,
                    res,
                    list.file,
                    Some(cell),
                    at,
                    view.scale,
                    [0xff; 4],
                    Blend::Alpha,
                );
            }
            Icon::Dots => {
                for at in dot_rects(body, view.scale.px_per_unit) {
                    skin::solid(out, at, view.scale, [0xf0, 0xf0, 0xf0, 0xff]);
                }
            }
        }
        if let Some(to) = self.reroll_tip.as_ref().filter(|_| view.hovered)
            && let Some(card) = to.roster.characters().get(to.slot)
            && let Some(line) = reroll_line(res)
        {
            let slots = [text::SlotValue::Glyphs(card.name.as_str_for_glyph())];
            super::widgets::tooltip::draw_text_tip(
                out,
                res,
                view.scale,
                view.rect,
                &super::widgets::tooltip::TipPlacement::default(),
                &line,
                &slots,
                view.id,
                0,
            );
        }
    }

    fn event(&mut self, view: &FrameView<'_>, ev: FrameEvent) -> Option<Notify> {
        self.button.event(view, ev)
    }
}

///An icon cell
/// `cell` texels with opaque texels `ink` drawn in button body `body`: the
/// opaque part fitted inside [`ICON_MARGIN`] and centred on the body, the
/// cell at its aspect around it.
fn icon_rect(body: Rect, cell: [Unit; 2], [x0, y0, x1, y1]: [Unit; 4]) -> Rect {
    let margin = body.h * ICON_MARGIN;
    let (bw, bh) = (
        (body.w - 2.0 * margin).max(1.0),
        (body.h - 2.0 * margin).max(1.0),
    );
    let (iw, ih) = ((x1 - x0).max(1.0), (y1 - y0).max(1.0));
    // Units per texel.
    let k = (bw / iw).min(bh / ih);
    let (cx, cy) = (body.x + body.w * 0.5, body.y + body.h * 0.5);
    Rect::new(
        cx - x0.midpoint(x1) * k,
        cy - y0.midpoint(y1) * k,
        cell[0] * k,
        cell[1] * k,
    )
}

///The menu
/// button's three dots in button body `body`, whole device pixels at
/// `px_per_unit`, centred on the body with a dot's gap between them.
fn dot_rects(body: Rect, px_per_unit: f32) -> [Rect; 3] {
    let k = px_per_unit.max(f32::EPSILON);
    let dot = (body.h * DOT_SHARE * k).round().max(2.0);
    let x = (body.x * k + (body.w * k - dot) * 0.5).round();
    let mid = (body.y * k + (body.h * k - dot) * 0.5).round();
    [-2.0, 0.0, 2.0].map(|step| Rect::new(x / k, (mid + step * dot) / k, dot / k, dot / k))
}

/// `n/8`: the bar's enabled skills.
fn skills_label(disabled: u8) -> String {
    let off = disabled.count_ones();
    format!("{}/8", 8_u32.saturating_sub(off))
}

const fn eden_key(text: EdenText) -> StringKey {
    StringKey::Eden { text, num: None }
}

const fn behavior_text(behavior: u32) -> EdenText {
    match behavior {
        0 => EdenText::HotkeysPetFight,
        2 => EdenText::HotkeysPetAvoid,
        _ => EdenText::HeroEditGuard,
    }
}

/// `text`'s one-line width.
fn line_width(res: &mut Resources, scale: &UiScale, rich: &RichText, frame: FrameId) -> Unit {
    let req = TextRequest {
        text: rich,
        rect: Rect::default(),
        style: u32::MAX,
        extra_effects: 0,
        colour: None,
        flags: super::widgets::button::TAB_LABEL_FLAGS,
        hovered_anchor: None,
        slots: &[],
        frame,
        generation: 0,
    };
    text::measure(res, &req, scale)[0]
}

/// The open editor.
#[derive(Debug)]
pub struct HeroTeamEditor {
    /// The window.
    pub window: FrameId,
    /// The scrolled body over the client area, the parts' parent.
    scroll: FrameId,
    frames: Vec<FrameId>,
    slots: Vec<SlotIds>,
    add_player: Option<FrameId>,
    add_hero: Option<FrameId>,
    close: Option<FrameId>,
    view: EditorView,
    /// The hero lists' open popups (set by [`HeroTeamEditor::action`]).
    lists_open: Vec<FrameId>,
    /// The slot whose skills popup is open, and its icons.
    skills_open: Option<usize>,
    toggles: Vec<FrameId>,
    /// The edited row (`editing_build_idx_`).
    editing: Option<usize>,
    /// The open build menu (or a team confirm).
    menu_open: Option<FrameId>,
    /// The edited row's hero list kept open (the shot's,
    /// [`Self::show_hero_list`]).
    show_heroes: bool,
    widths: Widths,
    /// The name and group boxes, and the team's controls.
    team_boxes: Option<(FrameId, FrameId)>,
    team: Option<TeamIds>,
    /// The edited player row's pcon cells.
    pcon_cells: Vec<(FrameId, Pcon)>,
}

impl HeroTeamEditor {
    /// Opens it centred.
    #[must_use]
    pub fn open(tree: &mut Tree, view: &EditorView) -> Self {
        let scale = *tree.scale();
        let [_, top, _, _] = client_border(super::builds::WINDOW_STYLE);
        let mut spec = FrameSpec::new(
            Rect::new(0.0, 0.0, 1.0, 1.0),
            Box::new(Window::new(
                LabelText::Authored(plain(&view.team)),
                TextSource::Runtime,
                super::builds::WINDOW_STYLE,
                [0; 4],
            )),
        );
        spec.nonclient = Some(Nonclient::new(
            Rect::new(0.0, 0.0, 0.0, top),
            super::window_styles::WindowKind::ToolboxFixed,
            [0.0, 0.0],
        ));
        let root = tree.root();
        let window = tree.add(root, spec);
        tree.set_identity(window, None, Some(FRAME_NAME));
        tree.set_toolbox_look(window);
        // The rows in a scrolled body (as the
        // Hotkeys window's): a window cut to a short screen scrolls.
        let [left, _, _, _] = client_border(super::builds::WINDOW_STYLE);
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
            slots: Vec::new(),
            add_player: None,
            add_hero: None,
            close: None,
            view: EditorView::default(),
            lists_open: Vec::new(),
            skills_open: None,
            toggles: Vec::new(),
            editing: None,
            menu_open: None,
            show_heroes: false,
            widths: Widths::estimate(&scale),
            team_boxes: None,
            team: None,
            pcon_cells: Vec::new(),
        };
        out.rebuild(tree, view);
        super::form::centre(tree, window);
        // Its saved place (its size stays its content's).
        super::toolbox::place(tree, window, super::toolbox::key::HERO_TEAM_EDITOR);
        tree.raise_top_level(window);
        out
    }

    /// Follows `view`: the parts are rebuilt when its shape changed (not on
    /// a typed character: the boxes keep their text and focus).
    pub fn update(&mut self, tree: &mut Tree, view: &EditorView) {
        if self.view.shape(self.editing) == view.shape(self.editing) {
            if self.view.team != view.team
                && let Some(w) = tree.control_mut::<Window>(self.window)
            {
                w.set_title(LabelText::Authored(plain(&view.team)));
            }
            self.view = view.clone();
            self.show_loads(tree);
        } else {
            self.rebuild(tree, view);
        }
    }

    /// Edits row `row` (`None`: none), as its edit toggle does.
    pub fn set_editing(&mut self, tree: &mut Tree, row: Option<usize>) {
        self.editing = row;
        self.skills_open = None;
        let view = self.view.clone();
        self.rebuild(tree, &view);
    }

    /// Each frame with the resources: the text buttons as wide as their
    /// labels (a change rebuilds the rows), the build menu as wide as its
    /// entries.
    pub fn measure(&mut self, tree: &mut Tree, res: &mut Resources) {
        self.measure_widths(tree, res);
        // The shot's hero list, open again after
        // a rebuild moved it.
        if self.show_heroes
            && let Some(list) = self.hero_list()
            && tree.popup_of(list).is_none()
        {
            let _ = super::widgets::drop_list::route(tree, Notify::Activated(list));
        }
    }

    /// The text buttons' widths and the menu's ([`Self::measure`]).
    fn measure_widths(&mut self, tree: &mut Tree, res: &mut Resources) {
        if let Some(menu) = self.menu_open
            && tree.control_mut::<MenuPopup>(menu).is_some()
        {
            MenuPopup::fit_width(tree, res, menu);
        }
        let scale = *tree.scale();
        let frame = self.window;
        // A label's width (`None` while one has not landed).
        let mut raw = |texts: &[EdenText]| -> Option<Unit> {
            let mut w: Unit = 0.0;
            for &t in texts {
                let StringState::Ready(s) = res.strings().get(eden_key(t)) else {
                    return None;
                };
                let rich = s.rich().clone();
                w = w.max(line_width(res, &scale, &rich, frame));
            }
            Some(w.ceil())
        };
        let mut texts =
            |t: &[&[EdenText]]| -> Option<Vec<Unit>> { t.iter().map(|t| raw(t)).collect() };
        let Some(labels) = texts(&[
            &[EdenText::HeroEditEdit],
            &[EdenText::HeroEditPanelShow, EdenText::HeroEditPanelHide],
            &[
                EdenText::HotkeysPetFight,
                EdenText::HeroEditGuard,
                EdenText::HotkeysPetAvoid,
            ],
            &[EdenText::HeroEditAddPlayer],
            &[EdenText::HeroEditAddHero],
            &[EdenText::HeroEditClose],
            &[EdenText::HeroEditUp],
            &[EdenText::HeroEditDown],
            &[EdenText::HeroEditDuplicate],
            &[EdenText::HeroEditDeleteTeam],
            &[
                EdenText::HeroEditModeKeep,
                EdenText::HeroEditModeNormal,
                EdenText::HeroEditModeHard,
            ],
            &[EdenText::HeroEditSendAll],
            &[EdenText::HeroEditMode],
            &[EdenText::HeroEditTeamName, EdenText::HeroEditGroup],
            &[EdenText::HeroEditSendCode],
            &[EdenText::HeroEditCopyCode],
        ]) else {
            return;
        };
        let b = |i: usize| Form::button_w(labels.get(i).copied().unwrap_or(0.0), 0.0).ceil();
        let label = |i: usize| labels.get(i).copied().unwrap_or(0.0);
        let skills = Form::button_w(line_width(res, &scale, &plain("8/8"), frame), 0.0).ceil();
        let row_h = Form::at(&scale).row_h;
        let measured = Widths {
            edit: b(0),
            panel: b(1),
            behavior: b(2),
            skills,
            add_player: b(3),
            add_hero: b(4),
            close: b(5),
            up: b(6),
            down: b(7),
            duplicate: b(8),
            delete: b(9),
            // The list's bar: its text and the drop arrow's square.
            mode: b(10) + row_h,
            send_all: b(11),
            mode_label: label(12),
            team_label: label(13),
            send_code: b(14),
            copy_code: b(15),
        };
        if measured.differs(&self.widths) {
            self.widths = measured;
            // An open build menu stays open.
            let menu_row = self
                .menu_open
                .and_then(|m| tree.control_mut::<MenuPopup>(m).map(|p| p.owner()))
                .and_then(|o| self.slots.iter().position(|s| s.menu == o));
            let view = self.view.clone();
            self.rebuild(tree, &view);
            // At its default place it is centred at the measured size.
            if super::form::at_default(tree, super::toolbox::key::HERO_TEAM_EDITOR) {
                super::form::centre(tree, self.window);
            }
            if let Some(i) = menu_row {
                self.toggle_menu(tree, i);
            }
        }
    }

    /// Row `i`'s reroll icon, when its view has a card.
    #[must_use]
    pub fn reroll_icon(&self, i: usize) -> Option<FrameId> {
        self.slots.get(i)?.reroll
    }

    /// Row `i`'s build menu, opened (the
    /// shot's).
    pub fn open_menu(&mut self, tree: &mut Tree, i: usize) {
        if self.menu_open.is_none() {
            self.toggle_menu(tree, i);
        }
    }

    /// The edited row's hero list, opened and
    /// kept open (the shot's).
    pub fn show_hero_list(&mut self, tree: &mut Tree) {
        self.show_heroes = true;
        if let Some(list) = self.hero_list()
            && tree.popup_of(list).is_none()
        {
            let _ = super::widgets::drop_list::route(tree, Notify::Activated(list));
        }
    }

    /// The edited row's hero list.
    #[must_use]
    pub fn hero_list(&self) -> Option<FrameId> {
        self.slots.iter().find_map(|s| s.hero)
    }

    /// The Load icons shown where the view says (GWToolbox's `Dummy`).
    fn show_loads(&self, tree: &mut Tree) {
        for (ids, slot) in self.slots.iter().zip(&self.view.slots) {
            tree.set_visible(ids.load, slot.load);
            if let Some(reroll) = ids.reroll {
                tree.set_visible(reroll, !slot.load);
            }
        }
    }

    #[allow(clippy::too_many_lines, reason = "one window build, top to bottom")]
    #[allow(
        clippy::many_single_char_names,
        reason = "layout metrics: m, w, h, x, y"
    )]
    fn rebuild(&mut self, tree: &mut Tree, view: &EditorView) {
        if let Some(menu) = self.menu_open.take() {
            tree.close_popup(menu);
        }
        for f in self.frames.drain(..) {
            tree.remove(f);
        }
        self.slots.clear();
        self.toggles.clear();
        self.pcon_cells.clear();
        self.view = view.clone();
        if self.editing.is_some_and(|e| e >= view.slots.len()) {
            self.editing = None;
        }
        if self.skills_open != self.editing {
            self.skills_open = None;
        }
        let scale = *tree.scale();
        let m = Metrics::new(&scale);
        let [border_l, border_t, border_r, border_b] = client_border(super::builds::WINDOW_STYLE);
        // The parts sit in the scrolled body, from its origin.
        let left = 0.0;
        let mut y = m.gap;
        // 1275-1276: the name and group boxes, their labels right of them.
        let w = self.widths;
        let row_right = m.x0 + m.row_w;
        let box_x = left + m.gap;
        let box_w = (row_right - box_x - m.gap - w.team_label).max(m.h);
        let mut team_box = |this: &mut Self, tree: &mut Tree, text: &str, label: EdenText| {
            let id = this.edit(tree, m.form.edit(m.form.row(box_x, y, box_w)), text);
            let at = Rect::new(box_x + box_w + m.gap, y, w.team_label, m.h);
            this.label(tree, at, LabelText::eden(label));
            y += m.h + m.gap;
            id
        };
        let name = team_box(self, tree, &view.team, EdenText::HeroEditTeamName);
        let group = team_box(self, tree, &view.group, EdenText::HeroEditGroup);
        self.team_boxes = Some((name, group));
        let mut heroes = 0_u32;
        let mut popup_at = None;
        for (i, slot) in view.slots.iter().enumerate() {
            let label = if slot.hero.is_none() {
                "P".to_owned()
            } else {
                heroes = heroes.saturating_add(1);
                format!("#{heroes}")
            };
            let (ids, next) = self.slot_row(tree, &m, i, &label, y);
            if self.skills_open == Some(i) {
                popup_at = Some([m.x0, next]);
            }
            self.slots.push(ids);
            y = next;
        }
        let h = m.h;
        //The
        // bottom rows step past the buttons' clear bottom band
        // (`toolbox::BUTTON_CLEAR`), so the drawn bodies sit 8 apart, not 15
        // (**OURS**).
        let step = h + m.gap - super::toolbox::BUTTON_CLEAR[1];
        let mut x = left + m.gap;
        let mut bottom_button = |this: &mut Self, tree: &mut Tree, text: EdenText, bw: Unit| {
            let id = this.button(tree, Rect::new(x, y, bw, h), LabelText::eden(text));
            x += bw + m.gap;
            id
        };
        self.add_player = view
            .add_player
            .then(|| bottom_button(self, tree, EdenText::HeroEditAddPlayer, w.add_player));
        self.add_hero = view
            .add_hero
            .then(|| bottom_button(self, tree, EdenText::HeroEditAddHero, w.add_hero));
        let mut widest = x;
        if view.add_player || view.add_hero {
            y += step;
        }
        // 1291-1336: Up, Down, Duplicate, Delete, the Mode list, Close.
        let mut x = left + m.gap;
        let mut next = |bw: Unit| {
            let r = Rect::new(x, y, bw, h);
            x += bw + m.gap;
            r
        };
        let (r_up, r_down, r_duplicate, r_delete) =
            (next(w.up), next(w.down), next(w.duplicate), next(w.delete));
        let (r_mode, r_mode_label) = (next(w.mode), next(w.mode_label));
        let modes = [
            EdenText::HeroEditModeKeep,
            EdenText::HeroEditModeNormal,
            EdenText::HeroEditModeHard,
        ]
        .map(LabelText::eden)
        .to_vec();
        let chosen = usize::try_from(view.mode.min(2)).unwrap_or(0);
        let up = self.button(tree, r_up, LabelText::eden(EdenText::HeroEditUp));
        let down = self.button(tree, r_down, LabelText::eden(EdenText::HeroEditDown));
        let duplicate = self.button(
            tree,
            r_duplicate,
            LabelText::eden(EdenText::HeroEditDuplicate),
        );
        let delete = self.button(
            tree,
            r_delete,
            LabelText::eden(EdenText::HeroEditDeleteTeam),
        );
        let list = DropList::new(modes, TextSource::Runtime, chosen);
        let mode = self.add(tree, r_mode, Box::new(list));
        self.label(tree, r_mode_label, LabelText::eden(EdenText::HeroEditMode));
        // Close right after "Mode" (OURS:
        // GWToolbox's `SameLine(avail - 40)` puts it at the row's right,
        // which left a gap at s0).
        let close_x = x;
        self.close = Some(self.button(
            tree,
            Rect::new(close_x, y, w.close, h),
            LabelText::eden(EdenText::HeroEditClose),
        ));
        widest = widest.max(close_x + w.close);
        y += step;
        // 1342-1364: under a gap (the separator) "Send Teambuild code in
        // chat" (disabled while `ChatCodeTooLong`), "Copy Teambuild code",
        // "Send all builds in chat".
        // A button past the rows' right starts a new line (OURS: ImGui's
        // `SameLine` runs on past the window, which grows).
        y += m.gap;
        let mut x = left + m.gap;
        let mut next = |bw: Unit| {
            if x > left + m.gap && x + bw > row_right {
                x = left + m.gap;
                y += step;
            }
            let r = Rect::new(x, y, bw, h);
            x += bw + m.gap;
            r
        };
        let (r_send, r_copy, r_all) = (next(w.send_code), next(w.copy_code), next(w.send_all));
        let send_code = self.button(tree, r_send, LabelText::eden(EdenText::HeroEditSendCode));
        tree.set_enabled(send_code, !view.code_too_long);
        let copy_code = self.button(tree, r_copy, LabelText::eden(EdenText::HeroEditCopyCode));
        let send_all = self.button(tree, r_all, LabelText::eden(EdenText::HeroEditSendAll));
        self.team = Some(TeamIds {
            up,
            down,
            duplicate,
            delete,
            mode,
            send_all,
            send_code,
            copy_code,
        });
        let x = [r_send, r_copy, r_all]
            .iter()
            .fold(widest, |x, r| x.max(r.x + r.w));
        let mut content_bottom = y + h + m.gap;
        if let Some(at) = popup_at {
            content_bottom = content_bottom.max(self.skills_popup(tree, at) + m.gap);
        }
        self.show_loads(tree);
        // The window follows its rows (`AlwaysAutoResize`);
        // cut to the screen less the margins,
        // the body scrolls the rest.
        let room = (scale.screen[1] - 2.0 * SCREEN_MARGIN - border_t - border_b).max(1.0);
        let scrolls = content_bottom > room + HIDE_SLACK;
        let bar = if scrolls {
            BAR_WIDTH + CONTENT_GAP
        } else {
            0.0
        };
        let client = [
            (m.x0 + m.row_w).max(x) + m.gap + bar,
            content_bottom.min(room),
        ];
        let size = [
            (border_l + client[0] + border_r).min(scale.screen[0]),
            border_t + client[1] + border_b,
        ];
        if let Some(r) = tree.rect(self.window) {
            let y = r.y.min(scale.screen[1] - SCREEN_MARGIN - size[1]).max(0.0);
            tree.set_rect(self.window, Rect::new(r.x, y, size[0], size[1]));
        }
        let view = Rect::new(border_l, border_t, client[0], client[1]);
        tree.set_rect(self.scroll, view);
        if let Some(v) = tree.control_mut::<ScrollView>(self.scroll) {
            v.set_content_height(content_bottom);
            v.fit(view);
        }
    }

    /// The edited row's eight icons under it (`BeginPopup("SkillsPopup")`);
    /// returns their bottom.
    fn skills_popup(&mut self, tree: &mut Tree, [x0, y]: [Unit; 2]) -> Unit {
        let Some(slot) = self
            .skills_open
            .and_then(|i| self.view.slots.get(i))
            .cloned()
        else {
            self.skills_open = None;
            return y;
        };
        let unit = tree.scale().px_per_unit.max(f32::EPSILON);
        let side = SKILL_PX / unit;
        let mut x = x0;
        for (k, &icon) in slot.skills.iter().enumerate() {
            let toggle = SkillToggle {
                icon,
                disabled: (slot.disabled >> k) & 1 == 1,
                state: ButtonState::default(),
            };
            let id = tree.add(
                self.scroll,
                FrameSpec::new(Rect::new(x, y, side, side), Box::new(toggle)),
            );
            self.frames.push(id);
            self.toggles.push(id);
            x += side;
        }
        y + side
    }

    fn add(&mut self, tree: &mut Tree, rect: Rect, control: Box<dyn Control>) -> FrameId {
        let id = tree.add(self.scroll, FrameSpec::new(rect, control));
        self.frames.push(id);
        id
    }

    fn button(&mut self, tree: &mut Tree, rect: Rect, label: LabelText) -> FrameId {
        let b = Button::new(label, TextSource::Runtime, ButtonSkin::Standard);
        self.add(tree, rect, Box::new(b))
    }

    fn label(&mut self, tree: &mut Tree, rect: Rect, text: LabelText) -> FrameId {
        let flags = LayoutFlags(LayoutFlags::V_CENTRE | LayoutFlags::NO_WRAP);
        let l = Label::new(text, TextSource::Runtime, u32::MAX, 0, flags);
        self.add(tree, rect, Box::new(l))
    }

    fn edit(&mut self, tree: &mut Tree, rect: Rect, text: &str) -> FrameId {
        let mut edit = EditBox::new();
        edit.set_max_char_count(TEXT_CHARS);
        let units: Vec<u16> = text.encode_utf16().collect();
        let _ = edit.set_text(&units);
        // A filled box shows its start (ImGui's `InputText`).
        edit.caret_to_start();
        self.add(tree, rect, Box::new(edit))
    }

    /// Row `i` from `y`: its frames and the next row's top.
    #[allow(clippy::too_many_lines, reason = "one row's frames, view and edit")]
    #[allow(
        clippy::many_single_char_names,
        reason = "layout metrics: m, w, h, i, y"
    )]
    fn slot_row(
        &mut self,
        tree: &mut Tree,
        m: &Metrics,
        i: usize,
        label: &str,
        y: Unit,
    ) -> (SlotIds, Unit) {
        let slot = self.view.slots.get(i).cloned().unwrap_or_default();
        let left = 0.0;
        let editing = self.editing == Some(i);
        let w = self.widths;
        let h = m.h;
        let (btns_w, btns_x) = m.buttons(&w);
        let label_h = if editing { h } else { m.text_h };
        let label_text = LabelText::Authored(plain(label));
        self.label(
            tree,
            Rect::new(left + m.gap, y, m.label_w, label_h),
            label_text,
        );
        let name_w = (btns_x - m.gap - m.x0).max(1.0);
        let mut boxes = None;
        let line_b = if editing {
            // 932-958: the name box, the code box under it.
            let at = m.form.edit(m.form.row(m.x0, y, name_w));
            let name = self.edit(tree, at, &slot.name);
            let line_b = y + h + m.gap;
            let at = m.form.edit(m.form.row(m.x0, line_b, name_w));
            let code = self.edit(tree, at, &slot.code);
            boxes = Some((name, code));
            line_b
        } else {
            // 961-975: the name, the bar's icons under it.
            let hero_name = self.view.hero_name(i);
            let name_col = if hero_name.is_some() { name_w } else { m.row_w };
            let name = LabelText::Authored(plain(&slot.name));
            self.label(tree, Rect::new(m.x0, y, name_col, m.text_h), name);
            if let Some(key) = hero_name {
                let at = Rect::new(btns_x, y, btns_w, m.text_h);
                self.label(tree, at, LabelText::Client(TextSlot::new(key)));
            }
            let line_b = y + m.text_h + m.gap;
            if slot.skills.iter().any(Option::is_some) {
                let side = h.min(name_w / 8.0);
                let at = Rect::new(m.x0, line_b + (h - side) * 0.5, side * 8.0, side);
                let strip = SkillStrip { icons: slot.skills };
                self.add(tree, at, Box::new(strip));
            }
            line_b
        };
        // 977-1043: Send, Load, the edit toggle, the menu.
        let mut x = btns_x;
        let mut next = |bw: Unit| {
            let r = Rect::new(x, line_b, bw, h);
            x += bw + m.gap;
            r
        };
        let (r_send, r_load) = (next(h), next(h));
        let (r_edit, r_menu) = (next(w.edit.max(h)), next(h));
        let chat = IconButton::new(
            Icon::Cell(CHAT_ICON, 0, CHAT_INK),
            EdenText::HeroEditTipSend,
        );
        let send = self.add(tree, r_send, Box::new(chat));
        let icon = Icon::Cell(TEMPLATE_ICONS, LOAD_CELL, LOAD_INK);
        let load = self.add(
            tree,
            r_load,
            Box::new(IconButton::new(icon, EdenText::HeroEditTipLoad)),
        );
        let reroll = slot
            .reroll
            .clone()
            .map(|to| self.add(tree, r_load, Box::new(IconButton::reroll(to))));
        let skin = if editing {
            ButtonSkin::Primary
        } else {
            ButtonSkin::Standard
        };
        let mut toggle = Button::new(
            LabelText::eden(EdenText::HeroEditEdit),
            TextSource::Runtime,
            skin,
        );
        toggle.set_tip(Some(eden_key(if editing {
            EdenText::HeroEditTipStop
        } else {
            EdenText::HeroEditTipEdit
        })));
        let edit = self.add(tree, r_edit, Box::new(toggle));
        let dots = IconButton::new(Icon::Dots, EdenText::HeroEditTipMenu);
        let menu = self.add(tree, r_menu, Box::new(dots));
        let mut ids = SlotIds {
            send,
            load,
            reroll,
            edit,
            menu,
            boxes,
            hero: None,
            panel: None,
            behavior: None,
            skills: None,
        };
        let mut bottom = line_b + h + m.gap;
        if let (true, Some(chosen)) = (editing, slot.hero) {
            // 1096-1189: the hero list, the panel and behaviour buttons, `n/8`.
            let y = bottom;
            let list_w = (m.row_w - w.panel - w.behavior - w.skills - 3.0 * m.gap).max(h);
            let items = self.view.hero_items();
            // Each hero's profession icon (the
            // party window's, `world_map::profession_icon`), none for
            // "Choose Hero".
            let icons = std::iter::once(None)
                .chain(self.view.professions.iter().map(|&p| {
                    super::world_map::profession_icon(u32::from(p))
                        .filter(|_| p != 0)
                        .map(|cell| (super::world_map::PROFESSION_ICONS, cell))
                }))
                .collect();
            let list = DropList::new(items, TextSource::Runtime, chosen).with_icons(icons);
            ids.hero = Some(self.add(tree, Rect::new(m.x0, y, list_w, h), Box::new(list)));
            let mut x = m.x0 + list_w + m.gap;
            let mut next = |bw: Unit| {
                let r = Rect::new(x, y, bw, h);
                x += bw + m.gap;
                r
            };
            let panel_text = if slot.panel {
                EdenText::HeroEditPanelShow
            } else {
                EdenText::HeroEditPanelHide
            };
            let (r_panel, r_behavior, r_skills) = (next(w.panel), next(w.behavior), next(w.skills));
            ids.panel = Some(self.button(tree, r_panel, LabelText::eden(panel_text)));
            let behavior = LabelText::eden(behavior_text(slot.behavior));
            ids.behavior = Some(self.button(tree, r_behavior, behavior));
            let label = LabelText::Authored(plain(&skills_label(slot.disabled)));
            ids.skills = Some(self.button(tree, r_skills, label));
            bottom = y + h + m.gap;
        }
        if editing && slot.hero.is_none() {
            bottom = self.pcons_row(tree, m, &slot.pcons, bottom);
        }
        (ids, bottom)
    }

    /// 1193-1214, the player's edited row:
    /// "Pcons:", under it each pcon a square of [`PCON_LINES`] text lines
    /// (GWToolbox: `CalcTextSize(" ").y * 2`), `ItemSpacing` apart, wrapping
    /// at the row's width (`StartSpacedElements`), the enabled ones on
    /// `build_edit_pcon_enabled_color`; returns the bottom.
    fn pcons_row(&mut self, tree: &mut Tree, m: &Metrics, cells: &[PconCell], y: Unit) -> Unit {
        let at = Rect::new(m.x0, y, m.row_w, m.text_h);
        self.label(tree, at, LabelText::eden(EdenText::HeroEditPcons));
        let side = (PCON_LINES * m.text_h).round();
        let top = y + m.text_h + m.gap;
        let (mut x, mut row_y) = (m.x0, top);
        for cell in cells {
            if x > m.x0 && x + side > m.x0 + m.row_w {
                x = m.x0;
                row_y += side + m.gap;
            }
            let at = Rect::new(x, row_y, side, side);
            let id = self.add(tree, at, cell_control(cell.clone(), ENABLED_BG));
            if let Some(pcon) = cell.pcon.pcon() {
                self.pcon_cells.push((id, pcon));
            }
            x += side + m.gap;
        }
        if cells.is_empty() {
            return top;
        }
        row_y + side + m.gap
    }

    /// 1044-1093: row `i`'s build menu entries (moves only for a hero row,
    /// never across the player's row).
    fn menu_items(&self, i: usize) -> Vec<MenuItem> {
        let is_player = |j: usize| self.view.slots.get(j).is_some_and(|s| s.hero.is_none());
        let len = self.view.slots.len();
        let item = |value, text, enabled| MenuItem {
            value,
            icon: 0,
            text: eden_key(text),
            enabled,
        };
        // 1045-1046: View and Copy first.
        let mut items = vec![
            item(MENU_VIEW, EdenText::HeroEditView, true),
            item(MENU_COPY, EdenText::HeroEditCopy, true),
        ];
        if !is_player(i) {
            let up = i > 0 && !is_player(i.saturating_sub(1));
            let down = i.saturating_add(1) < len && !is_player(i.saturating_add(1));
            items.push(item(MENU_UP, EdenText::HeroEditMoveUp, up));
            items.push(item(MENU_DOWN, EdenText::HeroEditMoveDown, down));
        }
        items.push(item(MENU_DELETE, EdenText::HeroEditDelete, true));
        items
    }

    /// 1041: the build menu under row `i`'s button, or closed when open.
    fn toggle_menu(&mut self, tree: &mut Tree, i: usize) {
        let Some(owner) = self.slots.get(i).map(|s| s.menu) else {
            return;
        };
        if let Some(open) = tree.popup_of(owner) {
            tree.close_popup(open);
            self.menu_open = None;
            return;
        }
        let icons = ImageList {
            file: 0,
            cell: [0, 0],
            sheet: [0, 0],
        };
        let items = self.menu_items(i);
        let popup = MenuPopup::new(MenuKind::HeroBuild, owner, items, icons, None).with_button(0.0);
        let size = popup.size();
        self.menu_open = tree.open_popup(owner, size, Box::new(popup));
    }

    /// `ConfirmButton`'s question as a one-entry menu under `owner`
    /// (its pick confirms; elsewhere closes it), or closed when open.
    fn confirm(&mut self, tree: &mut Tree, owner: FrameId, text: EdenText) {
        if let Some(open) = tree.popup_of(owner) {
            tree.close_popup(open);
            self.menu_open = None;
            return;
        }
        let items = vec![MenuItem {
            value: 0,
            icon: 0,
            text: eden_key(text),
            enabled: true,
        }];
        let icons = ImageList {
            file: 0,
            cell: [0, 0],
            sheet: [0, 0],
        };
        let popup = MenuPopup::new(MenuKind::HeroBuild, owner, items, icons, None).with_button(0.0);
        let size = popup.size();
        self.menu_open = tree.open_popup(owner, size, Box::new(popup));
    }

    /// The name and group boxes' text.
    #[must_use]
    pub fn team_texts(&self, tree: &mut Tree) -> Option<(String, String)> {
        let (name, group) = self.team_boxes?;
        let mut read = |id: FrameId| {
            tree.control_mut::<EditBox>(id)
                .map_or_default(|e| String::from_utf16_lossy(e.typed_units()))
        };
        Some((read(name), read(group)))
    }

    /// Whether `n` is one of the editor's (its parts, an open hero list or
    /// its build menu).
    #[must_use]
    pub fn owns(&self, n: Notify) -> bool {
        let (Notify::Activated(id)
        | Notify::EditChanged(id)
        | Notify::CloseClicked(id)
        | Notify::Selected { id, .. }) = n
        else {
            return false;
        };
        id == self.window
            || self.frames.contains(&id)
            || self.lists_open.contains(&id)
            || self.menu_open == Some(id)
    }

    /// A notify on its parts (the hero lists routed here).
    #[allow(clippy::too_many_lines, reason = "one match over every part's notify")]
    pub fn action(&mut self, tree: &mut Tree, n: Notify) -> Option<EditorAction> {
        if n == Notify::CloseClicked(self.window) {
            return Some(EditorAction::Close);
        }
        let routed = super::widgets::drop_list::route(tree, n);
        self.lists_open = self
            .slots
            .iter()
            .filter_map(|s| s.hero)
            .chain(self.team.map(|t| t.mode))
            .filter_map(|h| tree.popup_of(h))
            .collect();
        let Some(Notify::Activated(id)) = routed else {
            return None;
        };
        if Some(id) == self.menu_open {
            return self.menu_pick(tree, id);
        }
        if Some(id) == self.close {
            return Some(EditorAction::Close);
        }
        if Some(id) == self.add_player {
            return Some(EditorAction::AddPlayer);
        }
        if Some(id) == self.add_hero {
            return Some(EditorAction::AddHero);
        }
        if let Some(t) = self.team {
            if id == t.up {
                return Some(EditorAction::TeamUp);
            }
            if id == t.down {
                return Some(EditorAction::TeamDown);
            }
            if id == t.duplicate {
                return Some(EditorAction::Duplicate);
            }
            if id == t.send_code {
                return Some(EditorAction::SendCode);
            }
            if id == t.copy_code {
                return Some(EditorAction::CopyCode);
            }
            if id == t.mode {
                let chosen = tree.control_mut::<DropList>(id).map_or(0, |d| d.selected());
                return Some(EditorAction::Mode(u32::try_from(chosen).unwrap_or(0)));
            }
            if id == t.delete || id == t.send_all {
                let text = if id == t.delete {
                    EdenText::HeroEditConfirmDelete
                } else {
                    EdenText::HeroEditConfirmSendAll
                };
                self.confirm(tree, id, text);
                return None;
            }
        }
        if let (Some(i), Some(k)) = (self.skills_open, self.toggles.iter().position(|&t| t == id)) {
            return Some(EditorAction::Skill(i, k));
        }
        let pcon = self.pcon_cells.iter().find(|c| c.0 == id).map(|c| c.1);
        if let (Some(i), Some(pcon)) = (self.editing, pcon) {
            return Some(EditorAction::Pcon(i, pcon));
        }
        let i = self.slots.iter().position(|s| {
            [s.send, s.load, s.edit, s.menu].contains(&id)
                || [s.reroll, s.hero, s.panel, s.behavior, s.skills].contains(&Some(id))
        })?;
        let s = *self.slots.get(i)?;
        if id == s.send {
            return Some(EditorAction::Send(i));
        }
        if id == s.load {
            return Some(EditorAction::Load(i));
        }
        if Some(id) == s.reroll {
            // `IconButtonConfirm`: "Are you sure?" first.
            self.confirm(tree, id, EdenText::HeroEditConfirmReroll);
            return None;
        }
        if id == s.edit {
            let row = (self.editing != Some(i)).then_some(i);
            self.set_editing(tree, row);
            return None;
        }
        if id == s.menu {
            self.toggle_menu(tree, i);
            return None;
        }
        if Some(id) == s.skills {
            self.skills_open = if self.skills_open == Some(i) {
                None
            } else {
                Some(i)
            };
            let view = self.view.clone();
            self.rebuild(tree, &view);
            return None;
        }
        if Some(id) == s.panel {
            return Some(EditorAction::Panel(i));
        }
        if Some(id) == s.behavior {
            return Some(EditorAction::Behavior(i));
        }
        let chosen = tree.control_mut::<DropList>(id).map_or(0, |d| d.selected());
        Some(EditorAction::Hero(i, chosen))
    }

    /// A build menu entry: its action (the menu closes); a deleted row
    /// before the edited one moves the edit up with it (1082-1085).
    fn menu_pick(&mut self, tree: &mut Tree, popup: FrameId) -> Option<EditorAction> {
        let owner = tree.control_mut::<MenuPopup>(popup).map(|p| p.owner());
        let picked = tree
            .control_mut::<MenuPopup>(popup)
            .and_then(MenuPopup::take_picked);
        tree.close_popup(popup);
        self.menu_open = None;
        if let (Some(t), Some(_)) = (self.team, picked) {
            if owner == Some(t.delete) {
                return Some(EditorAction::DeleteTeam);
            }
            if owner == Some(t.send_all) {
                return Some(EditorAction::SendAll);
            }
        }
        // The reroll's confirm picked.
        if let (Some(i), Some(_)) = (
            self.slots
                .iter()
                .position(|s| s.reroll.is_some() && s.reroll == owner),
            picked,
        ) {
            return Some(EditorAction::Load(i));
        }
        let i = self.slots.iter().position(|s| Some(s.menu) == owner)?;
        match picked? {
            MENU_VIEW => Some(EditorAction::View(i)),
            MENU_COPY => Some(EditorAction::Copy(i)),
            MENU_UP => Some(EditorAction::MoveUp(i)),
            MENU_DOWN => Some(EditorAction::MoveDown(i)),
            MENU_DELETE => {
                self.editing = match self.editing {
                    Some(e) if e == i => None,
                    Some(e) if e > i => e.checked_sub(1),
                    other => other,
                };
                Some(EditorAction::Delete(i))
            }
            _ => None,
        }
    }

    /// The edited row's index and its name and code boxes' text.
    #[must_use]
    pub fn edited(&self, tree: &mut Tree) -> Option<(usize, String, String)> {
        let i = self.editing?;
        let (name, code) = self.slots.get(i)?.boxes?;
        let mut read = |id: FrameId| {
            tree.control_mut::<EditBox>(id)
                .map_or_default(|e| String::from_utf16_lossy(e.typed_units()))
        };
        Some((i, read(name), read(code)))
    }

    /// Removes it.
    pub fn close(self, tree: &mut Tree) {
        tree.remove(self.window);
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::game::{ScaleInputs, UiScaleLevel};

    fn tree_at(level: UiScaleLevel) -> Tree {
        Tree::new(UiScale::new(
            ScaleInputs::desktop(level),
            &crate::game::test_support::heights(),
            [1280, 800],
        ))
    }

    /// The open hero list draws a profession
    /// icon before each hero that has one (here the first of two), none
    /// before "Choose Hero" or a hero without a profession. **Fails if**
    /// the icons are dropped.
    #[test]
    fn the_hero_list_shows_each_hero_s_profession_icon() {
        use crate::game::widgets::drop_list::{DropList, DropListPopup};
        use crate::game::{DrawList, FrameId, FrameView};
        let mut res = crate::game::test_support::resources();
        let image = crate::game::jpeg::decode(
            super::super::world_map::PROFESSION_ICONS,
            crate::game::jpeg::GREY_8X8,
        )
        .expect("the fixture decodes");
        res.insert_image(image);
        let s = UiScale::new(
            ScaleInputs::desktop(UiScaleLevel::Normal),
            &res.heights(0),
            [800, 600],
        );
        let rect = Rect::new(0.0, 0.0, 300.0, 200.0);
        let quads = |popup: &DropListPopup, res: &mut Resources| {
            let mut out = DrawList::new(s.to_device(rect));
            let fv = FrameView {
                clip: rect,
                ..FrameView::new(FrameId(3), rect, &s)
            };
            popup.draw(&fv, &mut out, res);
            out.draws()
                .iter()
                .map(|d| d.mesh.vertices.len())
                .sum::<usize>()
        };
        let items = || {
            vec![
                LabelText::client(1),
                LabelText::client(2),
                LabelText::client(3),
            ]
        };
        let plain = DropList::new(items(), TextSource::Runtime, 0).popup(FrameId(1));
        let icon = super::super::world_map::profession_icon(1)
            .map(|c| (super::super::world_map::PROFESSION_ICONS, c));
        let with = DropList::new(items(), TextSource::Runtime, 0)
            .with_icons(vec![None, icon, None])
            .popup(FrameId(1));
        assert_eq!(quads(&with, &mut res), quads(&plain, &mut res) + 4);
    }

    /// Every pcon, the odd ones enabled.
    fn cells() -> Vec<PconCell> {
        Pcon::ALL
            .iter()
            .enumerate()
            .map(|(k, &pcon)| PconCell {
                pcon: pcon.into(),
                enabled: k % 2 == 1,
                count: None,
                icon: None,
                threshold: 0,
                storage: None,
            })
            .collect()
    }

    fn view(slots: usize) -> EditorView {
        EditorView {
            team: "Team".to_owned(),
            group: "G".to_owned(),
            mode: 2,
            heroes: vec![StringKey::Id(1), StringKey::Id(2)],
            hero_texts: Vec::new(),
            professions: vec![1, 0],
            slots: (0..slots)
                .map(|i| SlotView {
                    name: format!("b{i}"),
                    code: "OQ".to_owned(),
                    hero: (i > 0).then_some(1),
                    panel: false,
                    behavior: 1,
                    disabled: 0b10,
                    skills: [Some((Some(7), false)); BAR],
                    load: i == 1,
                    reroll: None,
                    // A hero's row too: only the player's draws them.
                    pcons: cells(),
                })
                .collect(),
            add_player: false,
            add_hero: slots < 8,
            code_too_long: false,
        }
    }

    /// At every interface size the parts sit inside the window, the window
    /// inside the screen less its margins (the body scrolls), no part overlaps another, the edits sit on their
    /// buttons' rows (`form::row_mismatches`), and an edited row makes the
    /// window taller. Catches parts past the right edge, overlapping drawn
    /// buttons or a fixed height. The hero list names a mercenary by its own
    /// name where the view has one (`GetMercDisplayName`), every other hero by
    /// its client name. Fails when `hero_texts` is ignored.
    #[test]
    fn a_mercenary_is_listed_by_its_own_name() {
        let mut v = view(1);
        v.hero_texts = vec![None, Some("Merc One".to_owned())];
        let items = v.hero_items();
        assert_eq!(items.len(), 3, "Choose Hero and two heroes");
        assert!(
            matches!(&items[1], LabelText::Client(s) if s.key() == StringKey::Id(1)),
            "a hero by its client name"
        );
        assert!(
            matches!(&items[2], LabelText::Authored(r) if *r == plain("Merc One")),
            "the mercenary by its own name"
        );
    }

    /// It opens centred at every interface size; a place the player gave it
    /// is kept by a reopen. Catches it opening at the top left, or its saved
    /// place lost.
    #[test]
    fn it_opens_centred_and_keeps_its_saved_place() {
        for level in UiScaleLevel::ALL {
            let mut t = tree_at(level);
            let e = HeroTeamEditor::open(&mut t, &view(3));
            let screen = t.scale().screen;
            let r = t.rect(e.window).expect("window");
            assert!(
                (r.x * 2.0 + r.w - screen[0]).abs() <= 2.0,
                "{level:?} {r:?}"
            );
            assert!(
                (r.y * 2.0 + r.h - screen[1]).abs() <= 2.0,
                "{level:?} {r:?}"
            );
            t.set_window_rect(e.window, Rect::new(8.0, 9.0, r.w, r.h));
            e.close(&mut t);
            let e = HeroTeamEditor::open(&mut t, &view(3));
            let again = t.rect(e.window).expect("window");
            assert!((again.x - 8.0).abs() <= 1.0 && (again.y - 9.0).abs() <= 1.0);
        }
    }

    #[test]
    fn the_editor_fits_its_parts_at_every_size() {
        for level in UiScaleLevel::ALL {
            let mut t = tree_at(level);
            let mut e = HeroTeamEditor::open(&mut t, &view(3));
            let content = |t: &mut Tree, e: &HeroTeamEditor| {
                t.control_mut::<ScrollView>(e.scroll)
                    .map(|v| v.content_height())
            };
            let short = content(&mut t, &e).expect("the body");
            // A hero's row, then the
            // player's with its pcons.
            for row in [2, 0] {
                e.set_editing(&mut t, Some(row));
                let w = t.rect(e.window).expect("window");
                let tall = content(&mut t, &e).expect("the body");
                assert!(tall > short, "{level:?}: an edited row is taller");
                assert!(
                    w.x + w.w <= t.scale().screen[0] + 0.5,
                    "{level:?}: on screen"
                );
                let bottom = t.scale().screen[1] - SCREEN_MARGIN + 0.5;
                assert!(
                    w.y + w.h <= bottom,
                    "{level:?}: inside the screen's margins"
                );
                // The edits draw on their buttons' rows.
                let mismatches = crate::game::form::row_mismatches(&t, e.window);
                assert_eq!(mismatches, Vec::<String>::new(), "{level:?}");
                let [_, _, right, _] = client_border(super::super::builds::WINDOW_STYLE);
                let rects: Vec<Rect> = e.frames.iter().map(|&f| t.rect(f).expect("part")).collect();
                for (a, ra) in rects.iter().enumerate() {
                    assert!(
                        ra.x + ra.w <= w.w - right + 0.5,
                        "{level:?}: a part past the edge"
                    );
                    for rb in &rects[a + 1..] {
                        // The bottom rows' clear bands
                        // (`toolbox::BUTTON_CLEAR`) may meet; the drawn
                        // bodies may not.
                        let [top, bottom] = super::super::toolbox::BUTTON_CLEAR;
                        let apart = ra.x + ra.w <= rb.x + 0.01
                            || rb.x + rb.w <= ra.x + 0.01
                            || ra.y + ra.h - bottom <= rb.y + top + 0.01
                            || rb.y + rb.h - bottom <= ra.y + top + 0.01;
                        assert!(apart, "{level:?}: {ra:?} overlaps {rb:?}");
                    }
                }
            }
        }
    }

    /// A primary click at `at` (device pixels): the action the editor makes
    /// of it.
    fn click(e: &mut HeroTeamEditor, t: &mut Tree, at: [f32; 2]) -> Option<EditorAction> {
        let button = |pressed| crate::game::GameInput::PointerButton {
            pos: at,
            primary: true,
            pressed,
        };
        let mut picked = None;
        for ev in [
            crate::game::GameInput::PointerMoved(at),
            button(true),
            button(false),
        ] {
            for n in t.input(ev) {
                if e.owns(n)
                    && let Some(a) = e.action(t, n)
                {
                    picked = Some(a);
                }
            }
        }
        picked
    }

    /// Clicks the open menu `k` row heights down (0.5: its first entry).
    fn click_entry(e: &mut HeroTeamEditor, t: &mut Tree, k: f32) -> Option<EditorAction> {
        let popup = e.menu_open.expect("menu open");
        let rect = t.abs_rect(popup).expect("menu rect");
        let row_h = t
            .control_mut::<MenuPopup>(popup)
            .map(|p| p.row_h())
            .expect("menu");
        let down = rect.y + super::super::skills_window::menu::INSET[1] + row_h * k;
        let px = t.scale().px_per_unit;
        click(e, t, [(rect.x + rect.w * 0.5) * px, down * px])
    }

    /// The view rows: a label per row ("P", then "#1", "#2"), the Load icon
    /// only where the build loads, the icon buttons mapped to their actions;
    /// the edit toggle edits one row at a time (its boxes, its hero list),
    /// a typed character keeps the boxes, the menu moves and deletes, the
    /// skills popup toggles. Fails when `update` rebuilds on every change (the
    /// box's frame id changes). A row with a reroll card and no Load shows the
    /// `ManageTemplates` icon in Load's place (hidden where Load shows); its
    /// press asks "Are you sure?" and the pick is that row's Load; the tip line
    /// puts the name at `%str1%`. Fails when the press returns Load at once (no
    /// confirm).
    #[test]
    #[allow(
        clippy::many_single_char_names,
        reason = "the test's tree, view and editor"
    )]
    fn a_reroll_icon_confirms_then_loads() {
        let mut t = tree_at(UiScaleLevel::Normal);
        let roster = std::sync::Arc::new(crate::demo::demo_characters());
        let mut v = view(3);
        for s in &mut v.slots {
            s.reroll = Some(RerollTo {
                roster: std::sync::Arc::clone(&roster),
                slot: 1,
            });
        }
        let mut e = HeroTeamEditor::open(&mut t, &v);
        let ids: Vec<FrameId> = e.slots.iter().filter_map(|s| s.reroll).collect();
        assert_eq!(ids.len(), 3);
        assert!(
            t.visible(ids[0]) && !t.visible(ids[1]),
            "only where Load hides"
        );
        assert_eq!(t.rect(ids[0]), t.rect(e.slots[0].load), "in Load's place");
        assert_eq!(e.action(&mut t, Notify::Activated(ids[0])), None, "asks");
        let picked = click_entry(&mut e, &mut t, 0.5);
        assert_eq!(picked, Some(EditorAction::Load(0)));
        let mut res = crate::game::test_support::resources();
        let line = reroll_line(&mut res).expect("the tip's text");
        assert!(matches!(
            line.runs.get(1).map(|r| &r.content),
            Some(eden_client::ui_art::RunContent::Slot(0))
        ));
    }

    #[test]
    #[allow(
        clippy::many_single_char_names,
        reason = "tree, editor and row handles"
    )]
    fn the_editor_maps_its_buttons_and_edits_one_row() {
        let mut t = tree_at(UiScaleLevel::Normal);
        let mut e = HeroTeamEditor::open(&mut t, &view(3));
        assert_eq!(e.slots.len(), 3);
        assert!(e.slots.iter().all(|s| s.boxes.is_none()), "view rows");
        assert!(!t.visible(e.slots[0].load) && t.visible(e.slots[1].load));
        let s1 = e.slots[1];
        let act = |e: &mut HeroTeamEditor, t: &mut Tree, id| e.action(t, Notify::Activated(id));
        assert_eq!(act(&mut e, &mut t, s1.send), Some(EditorAction::Send(1)));
        assert_eq!(act(&mut e, &mut t, s1.load), Some(EditorAction::Load(1)));
        let add = e.add_hero.expect("add hero shown");
        assert_eq!(act(&mut e, &mut t, add), Some(EditorAction::AddHero));
        assert_eq!(
            e.action(&mut t, Notify::CloseClicked(e.window)),
            Some(EditorAction::Close)
        );
        // The edit toggle: row 1's boxes and hero list, then row 2's alone.
        assert_eq!(act(&mut e, &mut t, s1.edit), None);
        assert!(e.slots[1].boxes.is_some() && e.slots[1].hero.is_some());
        assert_eq!(
            e.edited(&mut t),
            Some((1, "b1".to_owned(), "OQ".to_owned()))
        );
        let name_box = e.slots[1].boxes.expect("boxes").0;
        let mut typed = view(3);
        typed.slots[1].name = "renamed".to_owned();
        typed.slots[1].load = false;
        e.update(&mut t, &typed);
        assert_eq!(
            e.slots[1].boxes.map(|b| b.0),
            Some(name_box),
            "a typed text keeps the box"
        );
        assert!(!t.visible(e.slots[1].load), "Load hidden in place");
        let behavior = e.slots[1].behavior.expect("behaviour");
        assert_eq!(
            act(&mut e, &mut t, behavior),
            Some(EditorAction::Behavior(1))
        );
        let edit2 = e.slots[2].edit;
        assert_eq!(act(&mut e, &mut t, edit2), None);
        assert!(e.slots[1].boxes.is_none() && e.slots[2].boxes.is_some());
        assert!(e.slots[0].hero.is_none(), "the player's row has no list");
        // The skills popup on the edited row.
        let skills = e.slots[2].skills.expect("a hero's skills button");
        assert_eq!(act(&mut e, &mut t, skills), None);
        assert_eq!(e.toggles.len(), BAR);
        let third = e.toggles[2];
        assert_eq!(act(&mut e, &mut t, third), Some(EditorAction::Skill(2, 2)));
        assert_eq!(skills_label(0b10), "7/8");
        // The menu: row 1 cannot move up onto the player's row; Delete of
        // row 1 moves the edit of row 2 up to row 1.
        let menu1 = e.slots[1].menu;
        assert_eq!(act(&mut e, &mut t, menu1), None);
        let popup = e.menu_open.expect("menu open");
        assert!(e.owns(Notify::Activated(popup)));
        let enabled: Vec<bool> = e.menu_items(1).iter().map(|m| m.enabled).collect();
        assert_eq!(enabled, [true, true, false, true, true]);
        assert_eq!(
            e.menu_items(0).len(),
            3,
            "the player's row: View, Copy, Delete"
        );
        // A click on the fifth entry, "Delete build".
        let picked = click_entry(&mut e, &mut t, 4.5);
        assert_eq!(picked, Some(EditorAction::Delete(1)));
        assert_eq!(e.editing, Some(1), "the edit follows its row");
        assert!(e.menu_open.is_none());
    }

    /// The player's edited row shows its
    /// pcons (one cell each, in the view's order, wrapping inside the row)
    /// and a press toggles that pcon; a hero's edited row shows none; the
    /// build menu's View and Copy pick their actions. Fails when the cells are
    /// added for a hero's row too.
    #[test]
    fn the_player_row_toggles_pcons_and_the_menu_views_and_copies() {
        let mut t = tree_at(UiScaleLevel::Normal);
        let mut e = HeroTeamEditor::open(&mut t, &view(3));
        assert!(e.pcon_cells.is_empty(), "no row edited");
        e.set_editing(&mut t, Some(2));
        assert!(e.pcon_cells.is_empty(), "a hero's row has no pcons");
        e.set_editing(&mut t, Some(0));
        let shown: Vec<Pcon> = e.pcon_cells.iter().map(|c| c.1).collect();
        assert_eq!(shown, Pcon::ALL, "every pcon, in order");
        let rows: Vec<Unit> = e
            .pcon_cells
            .iter()
            .map(|c| t.rect(c.0).expect("cell").y)
            .collect();
        assert!(rows.first() < rows.last(), "the cells wrap");
        let (cell, pcon) = e.pcon_cells[3];
        assert_eq!(
            e.action(&mut t, Notify::Activated(cell)),
            Some(EditorAction::Pcon(0, pcon))
        );
        // The menu's first two entries.
        for (k, want) in [(0.5, EditorAction::View(1)), (1.5, EditorAction::Copy(1))] {
            let menu1 = e.slots[1].menu;
            assert_eq!(e.action(&mut t, Notify::Activated(menu1)), None);
            let picked = click_entry(&mut e, &mut t, k);
            assert_eq!(picked, Some(want));
        }
    }

    /// The name and group boxes read back and
    /// keep through a typed name (the caption follows in place); Up / Down /
    /// Duplicate / Mode map to their actions; Delete and "Send all" ask
    /// first (a one-entry menu) and act only on its pick. Fails when Delete
    /// returns its action on the press. The team code's buttons map; Send is
    /// disabled while the code is too long (fails when always enabled).
    #[test]
    #[allow(
        clippy::many_single_char_names,
        reason = "tree, editor and row handles"
    )]
    fn the_team_controls_map_and_confirm() {
        let mut t = tree_at(UiScaleLevel::Normal);
        let mut e = HeroTeamEditor::open(&mut t, &view(2));
        assert_eq!(
            e.team_texts(&mut t),
            Some(("Team".to_owned(), "G".to_owned()))
        );
        let boxes = e.team_boxes;
        let mut typed = view(2);
        typed.team = "Renamed".to_owned();
        e.update(&mut t, &typed);
        assert_eq!(e.team_boxes, boxes, "a typed name keeps the boxes");
        let team = e.team.expect("team controls");
        let act = |e: &mut HeroTeamEditor, t: &mut Tree, id| e.action(t, Notify::Activated(id));
        assert_eq!(act(&mut e, &mut t, team.up), Some(EditorAction::TeamUp));
        assert_eq!(act(&mut e, &mut t, team.down), Some(EditorAction::TeamDown));
        assert_eq!(
            act(&mut e, &mut t, team.duplicate),
            Some(EditorAction::Duplicate)
        );
        // The team code's buttons; Send disabled while
        // the code is too long.
        assert_eq!(
            act(&mut e, &mut t, team.send_code),
            Some(EditorAction::SendCode)
        );
        assert_eq!(
            act(&mut e, &mut t, team.copy_code),
            Some(EditorAction::CopyCode)
        );
        assert!(t.is_enabled(team.send_code));
        let mut long = typed.clone();
        long.code_too_long = true;
        e.update(&mut t, &long);
        let team = e.team.expect("team controls");
        assert!(!t.is_enabled(team.send_code), "too long: disabled");
        e.update(&mut t, &typed);
        let team = e.team.expect("team controls");
        assert_eq!(act(&mut e, &mut t, team.delete), None, "asks first");
        let popup = e.menu_open.expect("the confirm");
        assert_eq!(t.popup_of(team.delete), Some(popup));
        let picked = click_entry(&mut e, &mut t, 0.5);
        assert_eq!(picked, Some(EditorAction::DeleteTeam));
        assert_eq!(act(&mut e, &mut t, team.send_all), None, "asks first");
        assert!(e.menu_open.is_some());
    }

    /// The load
    /// icon's arrow and the chat icon are centred on the button's drawn body
    /// (not its rect, whose art has 4 clear rows above and 7 below), and the
    /// three dots fit the body with a margin, whole pixels, at every scale.
    /// Fails when the cell is centred instead of its opaque texels (the arrow
    /// lands 2 texels right).
    #[test]
    fn icon_buttons_centre_their_ink_on_the_body() {
        let body = crate::game::toolbox::button_body(Rect::new(100.0, 50.0, 32.0, 32.0));
        assert_eq!((body.y, body.h), (54.0, 21.0));
        let centre = |r: Rect| (r.x + r.w * 0.5, r.y + r.h * 0.5);
        let (bx, by) = centre(body);
        for (cell, ink) in [([23.0, 23.0], LOAD_INK), ([40.0, 32.0], CHAT_INK)] {
            let at = icon_rect(body, cell, ink);
            let k = at.w / cell[0];
            let [x0, y0, x1, y1] = ink;
            let drawn = Rect::new(at.x + x0 * k, at.y + y0 * k, (x1 - x0) * k, (y1 - y0) * k);
            let (dx, dy) = centre(drawn);
            assert!((dx - bx).abs() < 0.01 && (dy - by).abs() < 0.01, "{ink:?}");
            assert!(drawn.y >= body.y + 1.0 && drawn.bottom() <= body.bottom() - 1.0);
            assert!(drawn.x >= body.x + 1.0 && drawn.right() <= body.right() - 1.0);
        }
        for k in [1.0_f32, 1.25, 1.6, 2.0] {
            let dots = dot_rects(body, k);
            let (top, bottom) = (dots[0].y, dots[2].bottom());
            assert!(top >= body.y + 2.0 && bottom <= body.bottom() - 2.0, "{k}");
            let mid = top.midpoint(bottom);
            assert!((mid - by).abs() <= 1.0 / k, "{k}: centred to a pixel");
            for d in dots {
                let px = d.h * k;
                assert!((px - px.round()).abs() < 1e-3 && px >= 2.0, "{k}");
            }
        }
    }
}
