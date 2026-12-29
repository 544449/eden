//! GWToolbox's profession and skill pickers (`Utils/ProfessionPicker.cpp`,
//! `Utils/SkillPicker.cpp` at `048730134`): a grid of icons, a click picks or
//! drops one (a pick is framed gold, the rest dimmed), "Clear", and "N
//! selected" under it. The skill picker adds the search box (a name's
//! lowercase holds the term), the grouping (by profession: each by
//! attribute, title, then name; by campaign: each under its name) and the
//! profession and campaign filters. The rules are
//! `eden_client::qol::skill_picker`'s; the host gives the skills (the
//! playable ones) and takes the picks.
//!
//! Built from the client's parts: the captioned window, the edit box, drop
//! lists (the filters as drop lists of check boxes), standard buttons, the
//! skill image frame's icon ([`draw_skill_icon`]) and the party window's
//! profession icons. **OURS**: each picker is its own window (GWToolbox's
//! popups under a preview field); the filters are two drop lists of check
//! boxes in the window (GWToolbox's filter popup); the skill under the
//! pointer is the host's for the client's skill tip
//! ([`SkillPicker::hovered_skill`]; GWToolbox draws its own tooltip); no
//! hover frame.
//!
//! Source: layout and behaviour from GWToolbox++ (MIT).

use std::cell::RefCell;

use eden_client::eden_text::EdenText;
use eden_client::qol::skill_picker::{self as rules, Choice, Filters, Organise};
use eden_client::ui_strings::StringKey;

use super::layout::frame_flags;
use super::skillbar::slot::draw_skill_icon;
use super::strings::{StringState, TextSlot, plain_text};
use super::text::{self, LabelText, LayoutFlags};
use super::tree::input::{Swipe, Swipes};
use super::widgets::button::{self, Button, ButtonSkin};
use super::widgets::drop_list::DropList;
use super::widgets::edit_box::EditBox;
use super::widgets::glide::{Ends, Glide};
use super::widgets::label::Label;
use super::widgets::window_frame::{self, Window, client_border, style};
use super::{
    Blend, Control, DrawList, FrameEvent, FrameId, FrameSpec, FrameView, Notify, Rect, Resources,
    TextSource, Tree, Unit,
};

/// `ProfessionPicker`'s `grid_icon_size`.
pub const PROFESSION_SIDE: Unit = 32.0;
/// `grid_columns`.
pub const PROFESSION_COLUMNS: usize = 5;
/// `SkillPicker`'s `grid_icon_size`.
pub const SKILL_SIDE: Unit = 40.0;
/// `popup_width`, `popup_height` (the skill picker's).
const SKILL_SIZE: [Unit; 2] = [540.0, 440.0];
/// `ItemSpacing` (**OURS** value).
const GAP: Unit = 4.0;
/// A group head's and the count's line.
const LINE_H: Unit = 20.0;
/// `search_width`.
const SEARCH_W: Unit = 200.0;
/// A drop list's width (**OURS**).
const DROP_W: Unit = 150.0;
/// A button's width (**OURS**).
const BUTTON_W: Unit = 90.0;
/// The space under the caption (**OURS**).
const TOP_PAD: Unit = 6.0;
/// The pick's frame (`IM_COL32(255, 200, 60, 255)`), 2 wide.
const PICKED: [u8; 4] = [255, 200, 60, 255];
/// The rest's dimming (`IM_COL32(0, 0, 0, 110)`).
const DIMMED: [u8; 4] = [0, 0, 0, 110];
/// `TextDisabled` (**OURS** value).
const MUTED: [u8; 4] = [160, 160, 160, 255];
/// The text (`ImGuiCol_Text`).
const TEXT: [u8; 4] = [0xff; 4];
/// A captioned, closable, resizable window.
const WINDOW_STYLE: u32 = style::CAPTION | style::BUTTON_AREA | super::window_styles::GWTB.style;
/// The windows' top-left (**OURS**).
const ORIGIN: [Unit; 2] = [320.0, 120.0];
/// Anchored at the client area's top-left.
const TOP_LEFT: u32 = frame_flags::LEFT | frame_flags::TOP;
/// The ten professions, in GWToolbox's order (ids 1-10).
const PROFESSIONS: std::ops::RangeInclusive<u8> = 1..=10;
/// The campaigns of the filter (`campaigns[]`: Core .. Bonus Mission Pack).
const CAMPAIGNS: u32 = 6;

/// A grid entry's picture.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum PickIcon {
    /// A skill's icon file and its elite frame.
    Skill {
        /// The icon file.
        file: Option<u32>,
        /// Elite (the gold frame cell).
        elite: bool,
    },
    /// A profession's icon.
    Profession(u8),
}

/// One grid entry.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct PickItem {
    /// The id picked (a skill or profession id).
    pub id: u32,
    /// Its picture.
    pub icon: PickIcon,
    /// Its name (the search and the name order).
    pub name: Option<StringKey>,
    /// Its profession (0: none).
    pub profession: u8,
    /// Its campaign.
    pub campaign: u32,
    /// Its attribute.
    pub attribute: u8,
    /// Its title.
    pub title: u8,
}

/// One drawn cell: its rect (frame-local) and its id.
type Cell = (Rect, u32);

/// The icon grid.
#[derive(Debug)]
struct Grid {
    items: Vec<PickItem>,
    selected: Vec<u32>,
    side: Unit,
    /// A fixed column count (the professions'), else as many as fit.
    columns: Option<usize>,
    organise: Organise,
    filters: Filters,
    /// The search term, lowercase.
    search: String,
    /// The scroll, units.
    scroll: Unit,
    glide: Glide,
    /// The last draw's cells, for a press and the pointer.
    cells: RefCell<Vec<Cell>>,
    /// The content's height at the last draw.
    content_h: RefCell<Unit>,
    generation: u32,
}

impl Grid {
    fn new(items: Vec<PickItem>, selected: &[u32], side: Unit, columns: Option<usize>) -> Self {
        Self {
            items,
            selected: selected.to_vec(),
            side,
            columns,
            organise: Organise::Profession,
            filters: Filters::default(),
            search: String::new(),
            scroll: 0.0,
            glide: Glide::default(),
            cells: RefCell::new(Vec::new()),
            content_h: RefCell::new(0.0),
            generation: 0,
        }
    }

    /// The furthest scroll: the content's end at the view's bottom.
    fn most(&self, view: &FrameView<'_>) -> Unit {
        (*self.content_h.borrow() - view.rect.h).max(0.0)
    }

    /// The content `by` units on, clamped.
    fn scroll_by(&mut self, view: &FrameView<'_>, by: Unit) -> Ends {
        let most = self.most(view);
        let next = (self.scroll + by).clamp(0.0, most);
        if (next - self.scroll).abs() > f32::EPSILON {
            self.scroll = next;
            self.generation = self.generation.wrapping_add(1);
        }
        [next <= 0.0, next >= most]
    }

    /// The groups to draw: item indices, by GWToolbox's rules over the names
    /// landed so far (a pending name reads empty).
    fn groups(&self, res: &mut Resources) -> Vec<(u32, Vec<usize>)> {
        let name =
            |res: &mut Resources, key: Option<StringKey>| match key.map(|k| res.strings().get(k)) {
                Some(StringState::Ready(t)) => plain_text(&t),
                _ => String::new(),
            };
        let mut named: Vec<(String, usize)> = self
            .items
            .iter()
            .enumerate()
            .map(|(i, it)| (name(res, it.name), i))
            .collect();
        named.sort();
        let choices: Vec<Choice> = named
            .iter()
            .filter_map(|(n, i)| {
                let it = self.items.get(*i)?;
                Some(Choice {
                    id: it.id,
                    name: n.clone(),
                    profession: it.profession,
                    campaign: it.campaign,
                    elite: matches!(it.icon, PickIcon::Skill { elite: true, .. }),
                    attribute: it.attribute,
                    title: it.title,
                })
            })
            .collect();
        rules::grid(&choices, self.organise, &self.filters, &self.search)
            .into_iter()
            .map(|(key, members)| {
                let items = members
                    .into_iter()
                    .filter_map(|m| named.get(m).map(|(_, i)| *i))
                    .collect();
                (key, items)
            })
            .collect()
    }
}

#[allow(
    clippy::cast_precision_loss,
    clippy::cast_possible_truncation,
    clippy::cast_sign_loss,
    reason = "a grid's columns and rows"
)]
impl Control for Grid {
    fn kind(&self) -> &'static str {
        "picker_grid"
    }

    fn draw(&self, view: &FrameView<'_>, out: &mut DrawList, res: &mut Resources) {
        let r = view.rect;
        let groups = self.groups(res);
        let step = self.side + GAP;
        let columns = self
            .columns
            .unwrap_or_else(|| ((r.w + GAP) / step).floor().max(1.0) as usize);
        let mut cells = self.cells.borrow_mut();
        cells.clear();
        let mut y = -self.scroll;
        let clip = text::client_clip(view).intersect(view.scale.to_device(r));
        if groups.is_empty() {
            let key = StringKey::Eden {
                text: EdenText::PickerNoMatch,
                num: None,
            };
            if let StringState::Ready(t) = res.strings().get(key) {
                let rect = Rect::new(r.x, r.y, r.w, LINE_H);
                text::cell_text(out, res, view, t.rich(), &[], rect, MUTED, self.generation);
            }
        }
        out.with_clip(clip, |out| {
            for (key, members) in &groups {
                if self.organise == Organise::Campaign {
                    let name = eden_client::skills_window::grouping::text::CAMPAIGN
                        .get(*key as usize)
                        .copied();
                    if let Some(StringState::Ready(t)) =
                        name.map(|id| res.strings().get(StringKey::Id(id)))
                    {
                        let rect = Rect::new(r.x, r.y + y, r.w, LINE_H);
                        text::cell_text(out, res, view, t.rich(), &[], rect, TEXT, self.generation);
                    }
                    y += LINE_H;
                }
                for (n, &i) in members.iter().enumerate() {
                    let Some(item) = self.items.get(i) else {
                        continue;
                    };
                    let (row, column) = (
                        n.checked_div(columns).unwrap_or(0),
                        n.checked_rem(columns).unwrap_or(0),
                    );
                    let local = Rect::new(
                        column as Unit * step,
                        y + row as Unit * step,
                        self.side,
                        self.side,
                    );
                    cells.push((local, item.id));
                    if local.bottom() < 0.0 || local.y > r.h {
                        continue;
                    }
                    let at = Rect::new(r.x + local.x, r.y + local.y, self.side, self.side);
                    match item.icon {
                        PickIcon::Skill { file, elite } => {
                            draw_skill_icon(
                                file,
                                u32::from(elite),
                                at,
                                [0xff; 4],
                                out,
                                res,
                                view.scale,
                            );
                        }
                        PickIcon::Profession(p) => {
                            if let Some(cell) = super::world_map::profession_icon(u32::from(p)) {
                                super::skin::image(
                                    out,
                                    res,
                                    super::world_map::PROFESSION_ICONS,
                                    Some(cell),
                                    at,
                                    view.scale,
                                    [0xff; 4],
                                    Blend::Alpha,
                                );
                            }
                        }
                    }
                    if self.selected.contains(&item.id) {
                        frame(out, view, at, PICKED);
                    } else {
                        super::skin::solid(out, at, view.scale, DIMMED);
                    }
                }
                let rows = members.len().div_ceil(columns);
                y += rows as Unit * step + GAP;
            }
        });
        *self.content_h.borrow_mut() = y + self.scroll;
    }

    fn event(&mut self, view: &FrameView<'_>, ev: FrameEvent) -> Option<Notify> {
        let FrameEvent::Press([x, y]) = ev else {
            return None;
        };
        let id = self
            .cells
            .borrow()
            .iter()
            .find(|(c, _)| x >= c.x && x < c.right() && y >= c.y && y < c.bottom())
            .map(|&(_, id)| id)?;
        rules::toggle(&mut self.selected, id);
        self.generation = self.generation.wrapping_add(1);
        Some(Notify::Activated(view.id))
    }

    fn wheel(&mut self, view: &FrameView<'_>, delta: f32) -> bool {
        self.glide.stop();
        let step = self.side + GAP;
        self.scroll_by(view, if delta < 0.0 { step } else { -step });
        true
    }

    fn swipes(&self, view: &FrameView<'_>, _p: [Unit; 2]) -> Swipes {
        if self.most(view) > 0.0 {
            Swipes::Down
        } else {
            Swipes::No
        }
    }

    fn swipe(&mut self, view: &FrameView<'_>, ev: Swipe) -> bool {
        let mut glide = self.glide;
        let ran = glide.swipe(ev, 1.0, |n| self.scroll_by(view, n as Unit));
        self.glide = glide;
        ran
    }

    fn advance(&mut self, view: &FrameView<'_>, dt: f32) -> Option<Notify> {
        let mut glide = self.glide;
        glide.advance(dt, 1.0, |n| self.scroll_by(view, n as Unit));
        self.glide = glide;
        None
    }

    fn next_tick(&self) -> Option<f32> {
        self.glide.runs().then_some(0.0)
    }
}

/// A 2-unit frame round `r` in `colour` (`AddRect(…, 2.f)`).
fn frame(out: &mut DrawList, view: &FrameView<'_>, r: Rect, colour: [u8; 4]) {
    const W: Unit = 2.0;
    for edge in [
        Rect::new(r.x, r.y, r.w, W),
        Rect::new(r.x, r.bottom() - W, r.w, W),
        Rect::new(r.x, r.y, W, r.h),
        Rect::new(r.right() - W, r.y, W, r.h),
    ] {
        super::skin::solid(out, edge, view.scale, colour);
    }
}

/// "N selected" (`TextDisabled("%zu selected")`), the grid's count.
#[derive(Debug)]
struct Count(u32);

impl Control for Count {
    fn kind(&self) -> &'static str {
        "picker_count"
    }

    fn draw(&self, view: &FrameView<'_>, out: &mut DrawList, res: &mut Resources) {
        let key = StringKey::Eden {
            text: EdenText::PickerSelected,
            num: Some(self.0),
        };
        if let StringState::Ready(t) = res.strings().get(key) {
            text::cell_text(out, res, view, t.rich(), &[], view.rect, MUTED, self.0);
        }
    }
}

/// A client string as a label.
fn client(id: u32) -> LabelText {
    LabelText::Client(TextSlot::new(StringKey::Id(id)))
}

/// The frames every picker has.
#[derive(Debug)]
struct Parts {
    window: FrameId,
    grid: FrameId,
    clear: FrameId,
    count: FrameId,
}

/// A picker window `content` wide over a grid `grid_h` tall under `top`
/// units of rows, with Clear and the count under the grid.
fn open_parts(
    tree: &mut Tree,
    (title, name): (EdenText, &'static str),
    (content_w, top, grid_h): (Unit, Unit, Unit),
    grid: Grid,
) -> Parts {
    let bh = button::native_height(tree.scale());
    let foot_y = top + grid_h + GAP;
    let content = [content_w, foot_y + bh];
    let [left, top_border, right, bottom] = client_border(WINDOW_STYLE);
    let rect = Rect::new(
        ORIGIN[0],
        ORIGIN[1],
        content[0] + left + right,
        content[1] + top_border + bottom,
    );
    let chrome = Window::new(
        LabelText::eden(title),
        TextSource::Runtime,
        WINDOW_STYLE,
        [0; 4],
    )
    .named("picker_window");
    let window =
        window_frame::add_toolbox_window(tree, rect, Box::new(chrome), [rect.w, rect.h], name);
    let count = u32::try_from(grid.selected.len()).unwrap_or(u32::MAX);
    let grid = tree.add_anchored(
        window,
        FrameSpec::new(Rect::new(0.0, top, content_w, grid_h), Box::new(grid)),
        TOP_LEFT | frame_flags::RIGHT | frame_flags::BOTTOM,
    );
    tree.set_wheel_catch(grid, true);
    let bottom_left = frame_flags::LEFT | frame_flags::BOTTOM;
    let clear = tree.add_anchored(
        window,
        FrameSpec::new(
            Rect::new(0.0, foot_y, BUTTON_W, bh),
            Box::new(Button::new(
                LabelText::eden(EdenText::PickerClear),
                TextSource::Runtime,
                ButtonSkin::Standard,
            )),
        ),
        bottom_left,
    );
    let count = tree.add_anchored(
        window,
        FrameSpec::new(
            Rect::new(BUTTON_W + GAP, foot_y, content_w - BUTTON_W - GAP, bh),
            Box::new(Count(count)),
        ),
        bottom_left,
    );
    Parts {
        window,
        grid,
        clear,
        count,
    }
}

impl Parts {
    /// A grid click or Clear: the picks after it; `None` when `notify` is
    /// not this picker's.
    fn on_notify(&self, tree: &mut Tree, notify: Notify) -> Option<Vec<u32>> {
        let Notify::Activated(id) = notify else {
            return None;
        };
        if id != self.grid && id != self.clear {
            return None;
        }
        let grid = tree.control_mut::<Grid>(self.grid)?;
        if id == self.clear {
            grid.selected.clear();
        }
        grid.generation = grid.generation.wrapping_add(1);
        let picks = grid.selected.clone();
        let n = u32::try_from(picks.len()).unwrap_or(u32::MAX);
        if let Some(c) = tree.control_mut::<Count>(self.count) {
            c.0 = n;
        }
        Some(picks)
    }

    fn selected(&self, tree: &mut Tree) -> Vec<u32> {
        tree.control_mut::<Grid>(self.grid)
            .map_or_default(|g| g.selected.clone())
    }
}

/// The open profession picker.
#[derive(Debug)]
pub struct ProfessionPicker {
    parts: Parts,
}

impl ProfessionPicker {
    /// Opens it with `selected` picked.
    pub fn open(tree: &mut Tree, selected: &[u32]) -> Self {
        let items = PROFESSIONS
            .map(|p| PickItem {
                id: u32::from(p),
                icon: PickIcon::Profession(p),
                name: None,
                // One group, in GWToolbox's order.
                profession: 0,
                campaign: 0,
                attribute: 0,
                title: 0,
            })
            .collect();
        #[allow(clippy::cast_precision_loss, reason = "five columns, two rows")]
        let w = PROFESSION_COLUMNS as Unit * (PROFESSION_SIDE + GAP);
        let h = 2.0 * (PROFESSION_SIDE + GAP);
        let grid = Grid::new(items, selected, PROFESSION_SIDE, Some(PROFESSION_COLUMNS));
        let parts = open_parts(
            tree,
            (EdenText::PickerProfessionsTitle, "QolProfessionPicker"),
            (w.max(2.0 * BUTTON_W + GAP), TOP_PAD, h),
            grid,
        );
        Self { parts }
    }

    /// The window frame.
    #[must_use]
    pub const fn window(&self) -> FrameId {
        self.parts.window
    }

    /// The picks after a click or Clear; `None` when `notify` is not this
    /// picker's.
    pub fn on_notify(&self, tree: &mut Tree, notify: Notify) -> Option<Vec<u32>> {
        self.parts.on_notify(tree, notify)
    }

    /// The picks.
    pub fn selected(&self, tree: &mut Tree) -> Vec<u32> {
        self.parts.selected(tree)
    }

    /// The window was closed since the last call.
    pub fn take_closed(&self, tree: &mut Tree) -> bool {
        tree.take_closed(self.parts.window)
    }

    /// Removes it.
    pub fn close(self, tree: &mut Tree) {
        tree.remove(self.parts.window);
    }
}

/// The open skill picker.
#[derive(Debug)]
pub struct SkillPicker {
    parts: Parts,
    search: FrameId,
    organise: FrameId,
    professions: FrameId,
    campaigns: FrameId,
}

impl SkillPicker {
    /// Opens it over `items` (the playable skills) with `selected` picked.
    pub fn open(tree: &mut Tree, items: Vec<PickItem>, selected: &[u32]) -> Self {
        let bh = button::native_height(tree.scale());
        let edit_h = 20.0;
        let row2 = TOP_PAD + bh + GAP;
        let top = row2 + bh + GAP;
        let grid_h = SKILL_SIZE[1] - top - bh - GAP;
        let grid = Grid::new(items, selected, SKILL_SIDE, None);
        let parts = open_parts(
            tree,
            (EdenText::PickerSkillsTitle, "QolSkillPicker"),
            (SKILL_SIZE[0], top, grid_h),
            grid,
        );
        let window = parts.window;
        let mut e = EditBox::new();
        e.set_max_char_count(32);
        let search = tree.add_anchored(
            window,
            FrameSpec::new(
                Rect::new(0.0, TOP_PAD + (bh - edit_h) * 0.5, SEARCH_W, edit_h),
                Box::new(e),
            ),
            TOP_LEFT,
        );
        let l = Label::new(
            LabelText::eden(EdenText::PickerSearch),
            TextSource::Runtime,
            u32::MAX,
            0,
            LayoutFlags(LayoutFlags::V_CENTRE | LayoutFlags::NO_WRAP),
        );
        tree.add_anchored(
            window,
            FrameSpec::new(Rect::new(SEARCH_W + GAP, TOP_PAD, 120.0, bh), Box::new(l)),
            TOP_LEFT,
        );
        let organise = tree.add_anchored(
            window,
            FrameSpec::new(
                Rect::new(SKILL_SIZE[0] - DROP_W, TOP_PAD, DROP_W, bh),
                Box::new(DropList::new(
                    vec![
                        LabelText::eden(EdenText::PickerByProfession),
                        LabelText::eden(EdenText::PickerByCampaign),
                    ],
                    TextSource::Runtime,
                    0,
                )),
            ),
            TOP_LEFT,
        );
        let mut profession_items = vec![LabelText::eden(EdenText::PickerNoProfession)];
        profession_items.extend(
            PROFESSIONS.map(|p| client(eden_client::labels::profession_string_id(p).unwrap_or(0))),
        );
        let professions = tree.add_anchored(
            window,
            FrameSpec::new(
                Rect::new(0.0, row2, DROP_W * 1.5, bh),
                Box::new(DropList::flags(
                    profession_items,
                    TextSource::Runtime,
                    0,
                    LabelText::eden(EdenText::PickerAllProfessions),
                )),
            ),
            TOP_LEFT,
        );
        let campaign_items: Vec<LabelText> = eden_client::skills_window::grouping::text::CAMPAIGN
            .iter()
            .take(CAMPAIGNS as usize)
            .map(|&id| client(id))
            .collect();
        let campaigns = tree.add_anchored(
            window,
            FrameSpec::new(
                Rect::new(DROP_W * 1.5 + GAP, row2, DROP_W * 1.5, bh),
                Box::new(DropList::flags(
                    campaign_items,
                    TextSource::Runtime,
                    0,
                    LabelText::eden(EdenText::PickerAllCampaigns),
                )),
            ),
            TOP_LEFT,
        );
        Self {
            parts,
            search,
            organise,
            professions,
            campaigns,
        }
    }

    /// The skills' pictures again: `icon` answers a skill's file.
    pub fn set_icons(&self, tree: &mut Tree, icon: impl Fn(u32) -> Option<u32>) {
        if let Some(g) = tree.control_mut::<Grid>(self.parts.grid) {
            for item in &mut g.items {
                if let PickIcon::Skill { file, .. } = &mut item.icon {
                    *file = icon(item.id);
                }
            }
        }
    }

    /// The search term, the grouping and the filters into the grid; call
    /// each frame.
    pub fn sync(&self, tree: &mut Tree) {
        let search = tree
            .control_mut::<EditBox>(self.search)
            .map_or_default(|e| String::from_utf16_lossy(e.typed_units()).to_lowercase());
        let organise = match tree
            .control_mut::<DropList>(self.organise)
            .map(|d| d.selected())
        {
            Some(1) => Organise::Campaign,
            _ => Organise::Profession,
        };
        let bits = |tree: &mut Tree, id| {
            tree.control_mut::<DropList>(id)
                .and_then(|d| d.checks())
                .unwrap_or(0)
        };
        let set = |bits: u32, count: u32| {
            (0..count)
                .filter(|i| bits & (1 << i) != 0)
                .collect::<Vec<u32>>()
        };
        let filters = Filters {
            professions: set(bits(tree, self.professions), 11)
                .into_iter()
                .filter_map(|p| u8::try_from(p).ok())
                .collect(),
            campaigns: set(bits(tree, self.campaigns), CAMPAIGNS),
        };
        if let Some(g) = tree.control_mut::<Grid>(self.parts.grid)
            && (g.search != search || g.organise != organise || g.filters != filters)
        {
            g.search = search;
            g.organise = organise;
            g.filters = filters;
            g.scroll = 0.0;
            g.generation = g.generation.wrapping_add(1);
        }
    }

    /// The window frame.
    #[must_use]
    pub const fn window(&self) -> FrameId {
        self.parts.window
    }

    /// The picks after a click or Clear; `None` when `notify` is not this
    /// picker's.
    pub fn on_notify(&self, tree: &mut Tree, notify: Notify) -> Option<Vec<u32>> {
        self.parts.on_notify(tree, notify)
    }

    /// The picks.
    pub fn selected(&self, tree: &mut Tree) -> Vec<u32> {
        self.parts.selected(tree)
    }

    /// The skill under the pointer and its icon's rect (absolute), for the
    /// client's skill tip.
    pub fn hovered_skill(&self, tree: &mut Tree) -> Option<(u32, Rect)> {
        if tree.hovered()? != self.parts.grid {
            return None;
        }
        let [px, py] = tree.pointer()?;
        let area = tree.abs_rect(self.parts.grid)?;
        let (x, y) = (px - area.x, py - area.y);
        let grid = tree.control_mut::<Grid>(self.parts.grid)?;
        let cells = grid.cells.borrow();
        let &(c, id) = cells
            .iter()
            .find(|(c, _)| x >= c.x && x < c.right() && y >= c.y && y < c.bottom())?;
        Some((id, Rect::new(area.x + c.x, area.y + c.y, c.w, c.h)))
    }

    /// The window was closed since the last call.
    pub fn take_closed(&self, tree: &mut Tree) -> bool {
        tree.take_closed(self.parts.window)
    }

    /// Removes it.
    pub fn close(self, tree: &mut Tree) {
        tree.remove(self.parts.window);
    }
}

#[cfg(test)]
mod tests;
