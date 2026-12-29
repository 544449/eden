//! The toolbox list window: GWToolbox's Enemy Window
//! (`Windows/EnemyWindow.cpp`), and the same window for the Duping, Target
//! Info and observer player / target lists. The Enemy rules are
//! `eden_client::qol::enemies`'; this module draws what the composition
//! root hands it and reports the player's clicks.
//!
//! - [`ListWindow`]: a movable, resizable window of rows, each a health
//!   bar with a text over it and two right columns (`DrawEnemies`' table: selection, HP, Regen 70,
//!   Last Casted 40), in one frame filling the client rect: only the rows that
//!   fit are drawn, each text cut to its rect (GWToolbox's row clips it);
//!   a press on a shown row selects its agent ([`Notify::SelectAgent`], the
//!   name tags' path); a row marked as a link ([`ListWindow::set_links`])
//!   lights under the pointer and reports its press
//!   ([`ListWindow::link_clicked`]).
//! - [`ListWindow::set_expander`]: a row with the client's group expander
//!   (Target Info's "Advanced"), its press a link's.
//! - [`ListWindow::add_button`]: a button under the last row, scrolling
//!   with the rows (Target Info's "View More on Guild Wars Wiki").
//!
//! **OURS**: GWToolbox's windows are `ImGui` windows; Eden draws them in
//! the client's look: the window chrome is the client's captioned window,
//! an enemy's bar is the client's native health bar
//! (`party::bar::draw_health_bar`, skin by status; GWToolbox's
//! blue "casting" fill is not drawn), another row's track a translucent
//! black, the selected row's highlight is
//! `ImGuiCol_Header`'s default colour, and text uses the frame's default
//! style. A row with a
//! native bar is drawn as a party window member (`party::bar`): rows at the
//! party's pitch ([`super::party::bar::BAR_HEIGHT`]), the name inside the
//! bar at the party's label band and colours (dead grey, selected gold),
//! the hover / selected ring, and the status dots docked at the bar's right
//! where the party window shows effects, in place of GWToolbox's triangles.
//!
//! Source: behaviour transcribed from GWToolbox++ `EnemyWindow.cpp`
//! (`origin/dev` `090f4ef59`).

use std::cell::{Cell, RefCell};

use eden_client::ui_art::{Break, RichText, RunContent, RunStyle, TextRun};
use eden_client::ui_strings::StringKey;

use super::layout::{WindowKey, frame_flags};
use super::skills_window::parts::{EXPAND_ART, ImageList};
use super::strings::{StringState, TextSlot, slot_values};
use super::text::{self, LabelText, LayoutFlags, SlotValue, TextRequest, effect};
use super::tree::spec::Nonclient;
use super::widgets::button::{Button, ButtonSkin};
use super::widgets::window_frame::{Window, client_border, style};
use super::{
    Control, DrawList, FrameEvent, FrameId, FrameSpec, FrameView, Notify, Rect, Resources,
    TextSource, Tree, Unit, skin,
};

/// `Selectable("", …, ImVec2(0, 23))`: one row's height.
pub const ROW_H: Unit = 23.0;
/// The Regen column (`TableSetupColumn("Regen", …, 70)`).
pub const REGEN_W: Unit = 70.0;
/// The Last Casted column (`…, 40`).
pub const LAST_W: Unit = 40.0;
/// The text's inset, a fraction of the bar's width (`avail.x * 0.025`).
pub const TEXT_INSET: f32 = 0.025;
/// The window's default rect (**OURS** place; GWToolbox's first-use width
/// 300).
pub const DEFAULT_RECT: Rect = Rect::new(560.0, 120.0, 300.0, 200.0);
/// The room kept between the Enemy Window and the
/// party window (**OURS**).
pub const PARTY_GAP: Unit = 4.0;

/// The Enemy Window's first place on a
/// `screen`: GWToolbox's (`EnemyWindow::Draw`: `SetNextWindowCenter`,
/// 300 wide, at first use), kept clear of the party window `party` and the
/// Bonds strip `bonds` ([`clear_of`]), kept on screen.
#[must_use]
pub fn first_rect(
    screen: [Unit; 2],
    party: Option<Rect>,
    bonds: Option<Rect>,
    widgets: &[Rect],
) -> Rect {
    let [w, h] = [DEFAULT_RECT.w, DEFAULT_RECT.h];
    let r = Rect::new((screen[0] - w) * 0.5, (screen[1] - h) * 0.5, w, h);
    let r = party.map_or(r, |p| clear_of(r, p, bonds, widgets, screen));
    super::tree::spec::keep_in_view(r, screen)
}

/// `r` moved left of the party
/// window and the Bonds strip beside it (Eden's party window sits at the
/// right; as far as x 0) when it covers either; still
/// over the strip there (no room left of it), under the strip instead when
/// that clears the party window and fits the `screen`.
/// Still over a shown qol widget (`widgets`: the
/// Exploitable Corpses line in the left column), the nearest place made of
/// the widgets' and the screen's edges that clears them all, the party
/// window and the strip and fits the screen; where it was when none does.
#[must_use]
pub fn clear_of(
    r: Rect,
    party: Rect,
    bonds: Option<Rect>,
    widgets: &[Rect],
    screen: [Unit; 2],
) -> Rect {
    let hits = |a: Rect, b: Rect| {
        a.x < b.right() + PARTY_GAP
            && b.x < a.right() + PARTY_GAP
            && a.y < b.bottom()
            && b.y < a.bottom()
    };
    let all = bonds.map_or(party, |b| {
        let (x, y) = (party.x.min(b.x), party.y.min(b.y));
        Rect::new(
            x,
            y,
            party.right().max(b.right()) - x,
            party.bottom().max(b.bottom()) - y,
        )
    });
    let mut r = r;
    if hits(r, all) {
        r.x = (all.x - PARTY_GAP - r.w).max(0.0);
    }
    if let Some(b) = bonds
        && hits(r, b)
        && !hits(r, party)
    {
        let below = Rect {
            y: b.bottom() + PARTY_GAP,
            ..r
        };
        if below.bottom() <= screen[1] {
            r = below;
        }
    }
    if !widgets.iter().any(|&w| hits(r, w)) {
        return r;
    }
    let all: Vec<Rect> = widgets
        .iter()
        .copied()
        .chain([party])
        .chain(bonds)
        .collect();
    let max = [(screen[0] - r.w).max(0.0), (screen[1] - r.h).max(0.0)];
    let mut xs = vec![r.x, 0.0];
    let mut ys = vec![r.y, 0.0, max[1]];
    for t in &all {
        xs.extend([t.x - PARTY_GAP - r.w, t.right() + PARTY_GAP]);
        ys.extend([t.y - PARTY_GAP - r.h, t.bottom() + PARTY_GAP]);
    }
    let nearest = |taken: &[Rect]| {
        let mut best: Option<(Rect, Unit)> = None;
        for &y in ys.iter().filter(|&&y| (0.0..=max[1]).contains(&y)) {
            for &x in xs.iter().filter(|&&x| (0.0..=max[0]).contains(&x)) {
                let at = Rect { x, y, ..r };
                let d = (x - r.x).powi(2) + (y - r.y).powi(2);
                if best.is_none_or(|(_, b)| d < b) && !taken.iter().any(|&t| hits(at, t)) {
                    best = Some((at, d));
                }
            }
        }
        best.map(|(at, _)| at)
    };
    // With no room beside the party window
    // (it covers it anyway), still clear of the widgets and the
    // strip.
    let others: Vec<Rect> = widgets.iter().copied().chain(bonds).collect();
    nearest(&all).or_else(|| nearest(&others)).unwrap_or(r)
}
/// Its least size (**OURS**).
pub const MIN_SIZE: [Unit; 2] = [160.0, 60.0];
/// Resizable both ways.
const RESIZE_BOTH: [bool; 2] = [true, true];
/// A captioned, closable, resizable window.
pub const WINDOW_STYLE: u32 = style::CAPTION | style::BUTTON_AREA | style::resizable(RESIZE_BOTH);
/// The bar's track (**OURS**).
pub const TRACK: [u8; 4] = [0, 0, 0, 96];
/// A selected row's highlight (`ImGuiCol_Header`, 0.26, 0.59, 0.98, 0.31).
pub const SELECTED: [u8; 4] = [66, 150, 250, 79];
/// A link row's fill under the pointer (**OURS**).
const LINK_LIT: [u8; 4] = [0xff, 0xff, 0xff, 0x28];
/// An expander row's sign: its side and its left inset, and where the row's
/// text starts (the client's group header's).
const EXPANDER: [Unit; 3] = [16.0, 1.0, 18.0];
/// The gap above the button under the rows (**OURS**).
const BUTTON_GAP: Unit = 4.0;
/// The right columns' text colour (`ImGuiCol_Text`).
pub const COLUMN_COLOUR: [u8; 4] = [0xff; 4];
/// A right column's text inset (**OURS**, `ImGui`'s cell padding).
const COLUMN_PAD: Unit = 4.0;
/// The client's regen arrow, cell 1 of its rate arrows
/// (`super::stat_globe::ARROW_ART`, 31522: the rate arrows), drawn one per pip
/// in the Regen column in place of GWToolbox's `>` text.
pub const REGEN_ARROWS: (u32, u32) = (super::stat_globe::ARROW_ART, 1);

/// One piece of a row's text.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Piece {
    /// Literal text.
    Plain(String),
    /// A client string or a coded name, by key (drawn once it lands).
    Key(StringKey),
}

/// One row.
#[derive(Clone, Debug, PartialEq)]
pub struct ListRow {
    /// The agent a press selects.
    pub agent: Option<u32>,
    /// The manual target is this row's agent.
    pub selected: bool,
    /// The bar's fill fraction and colour.
    pub bar: Option<(f32, [u8; 4])>,
    /// The client's native health bar in place of `bar`
    /// (`party::bar::draw_health_bar`: the party bar's fill by status, its
    /// cap and frame).
    pub health: Option<super::party::bar::BarFill>,
    /// The text over the bar.
    pub text: Vec<Piece>,
    /// Its colour (a row without a native bar).
    pub colour: [u8; 4],
    /// The Regen column's pips (the health regen pips, GWToolbox's `>` each),
    /// drawn as the client's regen arrows ([`REGEN_ARROWS`]); 0 for none (a
    /// list window's own first column).
    pub pips: u32,
    /// The Regen and Last Casted columns.
    pub columns: [String; 2],
}

/// One piece of what a row's text was drawn from.
#[derive(Clone, Debug, PartialEq, Eq)]
enum Sig {
    Plain(String),
    Key(StringKey, u32),
    /// The width it was fitted to (a resize refits it).
    Width(u32),
}

/// One drawn text of a row (its name line, or a column): what it was drawn
/// from, its band generation, and its fit (the width it was fitted to, the
/// characters kept).
#[derive(Clone, Debug, Default)]
struct Part {
    sig: Option<Vec<Sig>>,
    generation: u32,
    fit: Option<(u32, usize)>,
}

/// The texts a row draws: the name line and the two columns.
const PARTS: usize = 3;

/// The rows' frame: one frame filling the window's client rect, drawing
/// the rows that fit it (so none leaves the window at any size).
#[derive(Debug, Default)]
struct ListFrame {
    rows: Vec<ListRow>,
    /// Per row, its texts' state.
    parts: RefCell<Vec<[Part; PARTS]>>,
    /// The last band generation handed out: each changed text takes the
    /// next, so a band key is never reused.
    issued: Cell<u32>,
    /// The rows whose press is a link's ([`ListWindow::set_links`]).
    links: Vec<usize>,
    /// The row with an expander, and whether it is open
    /// ([`ListWindow::set_expander`]).
    expander: Option<(usize, bool)>,
}

impl ListFrame {
    /// The band generation of row `row`'s text `part` drawn from `sig`
    /// (a new one when it changed), and its kept fit.
    fn part(&self, row: usize, part: usize, sig: Vec<Sig>) -> (u32, Option<(u32, usize)>) {
        let mut parts = self.parts.borrow_mut();
        if parts.len() <= row {
            parts.resize_with(row.saturating_add(1), Default::default);
        }
        let Some(p) = parts.get_mut(row).and_then(|r| r.get_mut(part)) else {
            return (0, None);
        };
        if p.sig.as_ref() != Some(&sig) {
            let next = self.issued.get().wrapping_add(1);
            self.issued.set(next);
            *p = Part {
                sig: Some(sig),
                generation: next,
                fit: None,
            };
        }
        (p.generation, p.fit)
    }

    /// Keeps row `row`'s text `part`'s fit.
    fn keep_fit(&self, row: usize, part: usize, fit: (u32, usize)) {
        if let Some(p) = self
            .parts
            .borrow_mut()
            .get_mut(row)
            .and_then(|r| r.get_mut(part))
        {
            p.fit = Some(fit);
        }
    }
}

/// `run`'s characters, a slot's filled (the draw's own value).
fn run_chars(run: &TextRun, slots: &[SlotValue<'_>]) -> Vec<char> {
    match &run.content {
        RunContent::Text(chars) => chars.clone(),
        RunContent::Slot(i) => match slots.get(usize::from(*i)) {
            Some(SlotValue::Glyphs(s) | SlotValue::Authored(s)) => s.chars().collect(),
            None => Vec::new(),
        },
    }
}

/// `rich`'s first `keep` characters on one line, its slots filled, each in
/// its own run's colour.
fn cut(rich: &RichText, slots: &[SlotValue<'_>], keep: usize) -> RichText {
    let mut left = keep;
    let mut runs = Vec::with_capacity(rich.runs.len());
    for run in &rich.runs {
        let mut chars = run_chars(run, slots);
        chars.truncate(left);
        left = left.saturating_sub(chars.len());
        if !chars.is_empty() {
            runs.push(TextRun {
                content: RunContent::Text(chars),
                style: RunStyle {
                    colour: run.style.colour,
                    ..RunStyle::default()
                },
                break_before: Break::None,
                indent: 0,
                bullet: false,
            });
        }
    }
    RichText {
        runs,
        anchors: Vec::new(),
    }
}

/// `req`'s text kept to `req.rect`'s width: as it is when it fits, else the
/// longest leading run of its characters that does (GWToolbox's row clips
/// it). `cached`: a fit kept for this width; returns the text, its slots'
/// use, and the fit to keep.
fn fit_text(
    res: &mut Resources,
    req: &TextRequest<'_>,
    scale: &super::UiScale,
    cached: Option<(u32, usize)>,
) -> (Option<RichText>, (u32, usize)) {
    let width_key = req.rect.w.to_bits();
    let runs = req.text.runs.iter();
    let chars = runs
        .map(|run| run_chars(run, req.slots).len())
        .sum::<usize>();
    let keep = match cached {
        Some((w, n)) if w == width_key => n,
        _ => {
            let width = |res: &mut Resources, n: usize| {
                let rich = cut(req.text, req.slots, n);
                let probe = TextRequest {
                    text: &rich,
                    rect: req.rect,
                    style: req.style,
                    extra_effects: req.extra_effects,
                    colour: req.colour,
                    flags: req.flags,
                    hovered_anchor: None,
                    slots: &[],
                    frame: req.frame,
                    generation: req.generation,
                };
                text::measure(res, &probe, scale)[0]
            };
            if text::measure(res, req, scale)[0] <= req.rect.w {
                chars.saturating_add(1)
            } else {
                // The longest fitting prefix: `width` grows with `n`.
                let (mut lo, mut hi) = (0, chars);
                while lo < hi {
                    let mid = lo.saturating_add(hi.saturating_sub(lo).div_ceil(2));
                    if width(res, mid) <= req.rect.w {
                        lo = mid;
                    } else {
                        hi = mid.saturating_sub(1);
                    }
                }
                lo
            }
        }
    };
    // `chars + 1`: the whole text fits as it is.
    let fitted = (keep <= chars).then(|| cut(req.text, req.slots, keep));
    (fitted, (width_key, keep))
}

/// The pieces as one text and its slots, when every key has landed (also
/// the Hotkeys window's rows).
pub(crate) fn compose<'a>(
    pieces: &[Piece],
    texts: &'a [Option<std::sync::Arc<eden_client::ui_strings::UiText>>],
) -> Option<(RichText, Vec<SlotValue<'a>>)> {
    let mut rich = RichText::default();
    let mut slots = Vec::new();
    for (piece, text) in pieces.iter().zip(texts) {
        match piece {
            Piece::Plain(s) => rich.runs.extend(RichText::from_text(s).runs),
            Piece::Key(_) => {
                let text = text.as_ref()?;
                let base = u8::try_from(slots.len()).ok()?;
                for run in &text.rich().runs {
                    let mut run = run.clone();
                    if let RunContent::Slot(i) = &mut run.content {
                        *i = i.checked_add(base)?;
                    }
                    rich.runs.push(run);
                }
                slots.extend(slot_values(text));
            }
        }
    }
    Some((rich, slots))
}

/// The HP column's width: the row less the two right columns.
fn bar_w(rect: Rect) -> Unit {
    (rect.w - REGEN_W - LAST_W).max(0.0)
}

/// The rows' pitch: the party bar's
/// height when they show native bars, else GWToolbox's row.
fn pitch(rows: &[ListRow]) -> Unit {
    if rows.iter().any(|r| r.health.is_some()) {
        super::party::bar::BAR_HEIGHT
    } else {
        ROW_H
    }
}

/// How many whole rows of `pitch` a list of height `h` holds.
fn rows_fitting(h: Unit, pitch: Unit) -> usize {
    #[allow(
        clippy::cast_possible_truncation,
        clippy::cast_sign_loss,
        reason = "a non-negative row count"
    )]
    let n = (h / pitch.max(1.0)).floor().max(0.0) as usize;
    n
}

/// A native bar `bar`'s name band (after
/// the party's label inset, before its dots).
fn party_band(bar: Rect, fill: super::party::bar::BarFill) -> Rect {
    use super::party::bar::{dots_rect, health_dots, label_band, label_left};
    let left = label_left(bar);
    let right = health_dots(fill).map_or(bar.right() - DOCK_RIGHT, |d| dots_rect(bar, &d).1);
    label_band(bar, left, right)
}

/// Where a row's name line draws: its band, colour and layout.
#[derive(Clone, Copy, Debug)]
struct NameLine {
    band: Rect,
    colour: [u8; 4],
    flags: LayoutFlags,
}

/// The name band's right trim without dots.
const DOCK_RIGHT: Unit = 4.0;

/// Draws `req`, fitted to its rect (`fit_text`), keeping the fit.
fn draw_fitted(
    list: &ListFrame,
    at: (usize, usize),
    req: &TextRequest<'_>,
    cached: Option<(u32, usize)>,
    out: &mut DrawList,
    res: &mut Resources,
    view: &FrameView<'_>,
) {
    if req.rect.w <= 0.0 {
        return;
    }
    let (fitted, fit) = fit_text(res, req, view.scale, cached);
    list.keep_fit(at.0, at.1, fit);
    match fitted {
        None => {
            let _ = text::frame_text(out, res, req, view);
        }
        Some(rich) => {
            let cut = TextRequest {
                text: &rich,
                rect: req.rect,
                style: req.style,
                extra_effects: req.extra_effects,
                colour: req.colour,
                flags: req.flags,
                hovered_anchor: None,
                slots: &[],
                frame: req.frame,
                generation: req.generation,
            };
            let _ = text::frame_text(out, res, &cut, view);
        }
    }
}

impl ListFrame {
    /// One row in `r`.
    #[allow(clippy::too_many_lines, reason = "`DrawEnemies`' one row")]
    fn draw_row(
        &self,
        index: usize,
        row: &ListRow,
        r: Rect,
        view: &FrameView<'_>,
        out: &mut DrawList,
        res: &mut Resources,
    ) {
        if let Some(fill) = row.health {
            self.draw_party_row(index, row, fill, r, view, out, res);
            self.draw_columns(index, row, r, view, out, res);
            return;
        }
        if row.selected {
            skin::solid(out, r, view.scale, SELECTED);
        }
        let bar_w = bar_w(r);
        let bar = Rect::new(r.x, r.y + 2.0, bar_w, r.h - 4.0);
        if let Some((fraction, colour)) = row.bar {
            skin::solid(out, bar, view.scale, TRACK);
            let fill = Rect::new(bar.x, bar.y, bar.w * fraction.clamp(0.0, 1.0), bar.h);
            skin::solid(out, fill, view.scale, colour);
        }
        // `WriteEnemyName` at `pos1`, cut to the HP column (**OURS**):
        // centred on the row by its cap band,
        // not GWToolbox's `progressBarPos.y + 3` (a fixed drop that sat 13 px
        // high at s4).
        // (**OURS**): a text line with no bar,
        // marks or columns (Target Info's, the windows' headings) is cut to
        // the row, not to an empty HP column.
        let plain = row.bar.is_none() && row.pips == 0 && row.columns.iter().all(String::is_empty);
        let text_w = if plain { r.w } else { bar_w };
        let left = bar_w * TEXT_INSET;
        let name_rect = Rect::new(r.x + left, r.y, (text_w - left).max(0.0), r.h);
        let line = NameLine {
            band: name_rect,
            colour: row.colour,
            flags: LayoutFlags(LayoutFlags::V_CENTRE | LayoutFlags::NO_WRAP),
        };
        self.draw_name(index, row, &line, view, out, res);
        self.draw_columns(index, row, r, view, out, res);
    }

    /// A row with a native bar, drawn as a
    /// party window member (`party::bar`): the bar across the HP column at
    /// the party's height, the hover / selected ring, the status dots at its
    /// right, the name in the party's label band and colours.
    #[allow(clippy::too_many_arguments, reason = "one row's draw inputs")]
    fn draw_party_row(
        &self,
        index: usize,
        row: &ListRow,
        fill: super::party::bar::BarFill,
        r: Rect,
        view: &FrameView<'_>,
        out: &mut DrawList,
        res: &mut Resources,
    ) {
        use super::party::bar::{
            draw_health_bar, draw_member_dots, draw_ring, is_dead, name_colour,
        };
        let bar = Rect::new(r.x, r.y, bar_w(r), r.h);
        let hovered = view.pointer.is_some_and(|p| bar.hit(p));
        draw_health_bar(out, res, bar, fill, view.scale);
        draw_ring(out, res, bar, [hovered, row.selected], view.scale);
        draw_member_dots(out, res, bar, fill, view.scale);
        let line = NameLine {
            band: party_band(bar, fill),
            colour: name_colour(is_dead(fill), row.selected),
            flags: LayoutFlags(LayoutFlags::V_CENTRE | LayoutFlags::NO_WRAP),
        };
        self.draw_name(index, row, &line, view, out, res);
    }

    /// Row `index`'s name line (`line`, cut to its band).
    fn draw_name(
        &self,
        index: usize,
        row: &ListRow,
        line: &NameLine,
        view: &FrameView<'_>,
        out: &mut DrawList,
        res: &mut Resources,
    ) {
        let NameLine {
            band,
            colour,
            flags,
        } = *line;
        let texts: Vec<_> = row
            .text
            .iter()
            .map(|p| match p {
                Piece::Key(key) => match res.strings().get(*key) {
                    StringState::Ready(t) => Some(t),
                    _ => None,
                },
                Piece::Plain(_) => None,
            })
            .collect();
        let mut sig: Vec<Sig> = row
            .text
            .iter()
            .map(|p| match p {
                Piece::Plain(s) => Sig::Plain(s.clone()),
                Piece::Key(k) => Sig::Key(*k, res.strings().version(*k)),
            })
            .collect();
        sig.push(Sig::Width(band.w.to_bits()));
        let (generation, cached) = self.part(index, 0, sig);
        let Some((rich, slots)) = compose(&row.text, &texts) else {
            return;
        };
        let req = TextRequest {
            text: &rich,
            rect: band,
            style: text::DEFAULT_STYLE,
            extra_effects: effect::SHADOW,
            colour: Some(colour),
            flags,
            hovered_anchor: None,
            slots: &slots,
            frame: view.id,
            generation,
        };
        draw_fitted(self, (index, 0), &req, cached, out, res, view);
    }

    /// The row's Regen and Last Casted columns right of its bar.
    fn draw_columns(
        &self,
        index: usize,
        row: &ListRow,
        r: Rect,
        view: &FrameView<'_>,
        out: &mut DrawList,
        res: &mut Resources,
    ) {
        let bar_w = bar_w(r);
        let regen = Rect::new(
            r.x + bar_w + COLUMN_PAD,
            r.y,
            (REGEN_W - COLUMN_PAD).min(r.x + r.w - (r.x + bar_w) - COLUMN_PAD),
            r.h,
        );
        regen_arrows(row.pips, regen, view, out, res);
        // The Regen and Last Casted columns, each cut to its column and to
        // the row's right edge.
        let lefts = [r.x + bar_w, r.x + bar_w + REGEN_W];
        let widths = [REGEN_W, LAST_W];
        for (column_at, column) in row.columns.iter().enumerate() {
            let (Some(&left), Some(&width)) = (lefts.get(column_at), widths.get(column_at)) else {
                continue;
            };
            let rect = Rect::new(
                left + COLUMN_PAD,
                r.y,
                (width - COLUMN_PAD).min(r.x + r.w - left - COLUMN_PAD),
                r.h,
            );
            let part = column_at.saturating_add(1);
            let sig = vec![Sig::Plain(column.clone()), Sig::Width(rect.w.to_bits())];
            let (generation, cached) = self.part(index, part, sig);
            if column.is_empty() {
                continue;
            }
            let rich = RichText::from_text(column);
            let req = TextRequest {
                text: &rich,
                rect,
                style: text::DEFAULT_STYLE,
                extra_effects: effect::SHADOW,
                colour: Some(COLUMN_COLOUR),
                flags: LayoutFlags(LayoutFlags::V_CENTRE | LayoutFlags::NO_WRAP),
                hovered_anchor: None,
                slots: &[],
                frame: view.id,
                generation,
            };
            draw_fitted(self, (index, part), &req, cached, out, res, view);
        }
    }
}

/// `pips` regen arrows ([`REGEN_ARROWS`]) left to right in `column`, at the
/// client's text height (as the rate arrows beside the stat bars' numbers) and
/// centred on the row's height, on whole device pixels; the ones past the
/// column are not drawn.
fn regen_arrows(
    pips: u32,
    column: Rect,
    view: &FrameView<'_>,
    out: &mut DrawList,
    res: &mut Resources,
) {
    use super::stat_globe::{ARROW_CELL, ARROW_SHEET};
    if pips == 0 || column.w <= 0.0 {
        return;
    }
    let unit = view.scale.px_per_unit.max(f32::EPSILON);
    let th = super::stat_globe::default_text_height(res, view.scale).min(column.h);
    if th <= 0.0 {
        return;
    }
    let cell_h = (th * unit).round().max(1.0);
    #[allow(clippy::cast_precision_loss, reason = "a texel count")]
    let cell_w = (cell_h * ARROW_CELL[0] as f32 / ARROW_CELL[1] as f32)
        .round()
        .max(1.0);
    let y = (column.y * unit + (column.h * unit - cell_h) * 0.5).round();
    let mut x = (column.x * unit).round();
    let right = (column.x + column.w) * unit;
    let (art, index) = REGEN_ARROWS;
    for _ in 0..pips {
        if x + cell_w > right + 0.5 {
            break;
        }
        let cell = skin::ImageCell {
            index,
            cell: ARROW_CELL,
            sheet: ARROW_SHEET,
        };
        let at = Rect::new(x / unit, y / unit, cell_w / unit, cell_h / unit);
        skin::image(
            out,
            res,
            art,
            Some(cell),
            at,
            view.scale,
            [0xff; 4],
            super::Blend::Alpha,
        );
        x += cell_w;
    }
}

impl Control for ListFrame {
    fn kind(&self) -> &'static str {
        "qol_list_rows"
    }

    /// The rows that fit the frame, top first.
    fn draw(&self, view: &FrameView<'_>, out: &mut DrawList, res: &mut Resources) {
        let r = view.rect;
        let pitch = pitch(&self.rows);
        for (index, row) in self.rows.iter().enumerate().take(rows_fitting(r.h, pitch)) {
            #[allow(clippy::cast_precision_loss, reason = "a handful of rows")]
            let top = r.y + pitch * index as Unit;
            let at = Rect::new(r.x, top, r.w, pitch);
            if self.links.contains(&index)
                && view.pointer.is_some_and(|p| at.hit(p) && view.clip.hit(p))
            {
                skin::solid(out, at, view.scale, LINK_LIT);
            }
            let mut line = at;
            if let Some((_, open)) = self.expander.filter(|&(row, _)| row == index) {
                let [side, inset, text] = EXPANDER;
                let sign = Rect::new(at.x + inset, at.y + (at.h - side) * 0.5, side, side);
                let lit = view.pointer.is_some_and(|p| at.hit(p) && view.clip.hit(p));
                let art = ImageList {
                    file: EXPAND_ART,
                    cell: [16, 16],
                    sheet: [32, 32],
                };
                let cell = u32::from(open)
                    .saturating_mul(2)
                    .saturating_add(u32::from(lit));
                art.draw(cell, sign, view, out, res);
                line = Rect::new(at.x + text, at.y, (at.w - text).max(0.0), at.h);
            }
            self.draw_row(index, row, line, view, out, res);
        }
    }

    /// A press on a shown row: `Selectable` → `ChangeTarget(living)`; on a
    /// link row, its index.
    fn event(&mut self, view: &FrameView<'_>, ev: FrameEvent) -> Option<Notify> {
        let FrameEvent::Press([_, y]) = ev else {
            return None;
        };
        let pitch = pitch(&self.rows);
        let index = rows_fitting(y + pitch, pitch).checked_sub(1)?;
        if index >= rows_fitting(view.rect.h, pitch) {
            return None;
        }
        if self.links.contains(&index) {
            return Some(Notify::Selected {
                id: view.id,
                index: u32::try_from(index).ok()?,
            });
        }
        self.rows
            .get(index)?
            .agent
            .map(|agent| Notify::SelectAgent { agent })
    }
}

/// An open list window: the chrome and its rows' frame.
#[derive(Debug)]
pub struct ListWindow {
    /// The window frame.
    pub window: FrameId,
    /// The rows' frame: the view's width, every row tall.
    pub list: FrameId,
    /// The client area's scrolling view, the rows' parent
    /// (rows past the window's bottom scroll, none is cut).
    view: FrameId,
    /// Where Eden last put the window (top-left)
    /// while it keeps it clear of the root's `Party` window; `None` once the
    /// player moved it from there, or for another list window.
    clear_at: Cell<Option<[Unit; 2]>>,
    /// The interface scale (`px_per_unit` bits) it was last kept clear at:
    /// a new scale re-places it.
    cleared_at: Cell<Option<u32>>,
    /// The party window (with the Bonds strip) it was
    /// last kept clear of: a change (the strip shown) re-places it.
    cleared_of: RefCell<Option<ClearedOf>>,
    /// The button under the rows ([`Self::add_button`]).
    button: Option<FrameId>,
}

/// What the Enemy Window was last kept clear of: the party window, the
/// Bonds strip and the shown qol widgets.
type ClearedOf = (Rect, Option<Rect>, Vec<Rect>);

/// The root's shown `Party` window's rect;
/// with the Bonds strip (`QolBonds`) while that is shown,
/// so the Enemy Window clears both.
fn party_rect(tree: &Tree) -> Option<(Rect, Option<Rect>)> {
    let root = tree.root();
    let shown = |name| {
        tree.find_child_by_name(root, name)
            .filter(|&f| tree.shown(f))
            .and_then(|f| tree.rect(f))
            .filter(|r| r.w > 0.0 && r.h > 0.0)
    };
    let party = shown("Party")?;
    Some((party, shown("QolBonds")))
}

impl ListWindow {
    /// Opens an empty window titled `title`, named `name`, keyed `key`:
    /// at its saved place and size ([`super::toolbox::place`]), else at
    /// [`DEFAULT_RECT`]. Its
    /// size is only ever the player's (or the default): it never grows to
    /// its text; a long name or value is cut to its column, rows past its
    /// bottom scroll (as the Enemy Window).
    pub fn open(tree: &mut Tree, title: &str, name: &'static str, key: WindowKey) -> Self {
        let w = Self::open_at(tree, title, name, DEFAULT_RECT);
        super::toolbox::place(tree, w.window, key);
        w
    }

    /// [`Self::open`] at `rect`.
    fn open_at(tree: &mut Tree, title: &str, name: &'static str, rect: Rect) -> Self {
        let chrome = Window::new(
            RichText::from_text(title),
            TextSource::Runtime,
            WINDOW_STYLE,
            [0; 4],
        )
        .named("qol_list_window");
        let window = super::widgets::window_frame::add_window(
            tree,
            rect,
            Box::new(chrome),
            Nonclient::new(
                Rect::new(0.0, 0.0, 0.0, client_border(WINDOW_STYLE)[1]),
                super::window_styles::WindowKind::Toolbox,
                MIN_SIZE,
            ),
            None,
            name,
        );
        tree.set_toolbox_look(window);
        let [w, h] = tree.content_size(window);
        let view = tree.add_anchored(
            window,
            FrameSpec::new(
                Rect::new(0.0, 0.0, w, h),
                Box::new(super::widgets::scroll_view::ScrollView::new(0.0)),
            ),
            frame_flags::LEFT | frame_flags::RIGHT | frame_flags::TOP | frame_flags::BOTTOM,
        );
        let list = tree.add(
            view,
            FrameSpec::new(Rect::new(0.0, 0.0, w, h), Box::new(ListFrame::default())),
        );
        Self {
            window,
            list,
            view,
            clear_at: Cell::new(None),
            cleared_at: Cell::new(None),
            cleared_of: RefCell::new(None),
            button: None,
        }
    }

    /// Adds a button labelled `text` under the last row, hidden until
    /// [`Self::show_button`]; its press is `Notify::Activated` of its frame
    /// ([`Self::button_pressed`]).
    pub fn add_button(&mut self, tree: &mut Tree, text: StringKey) {
        let button = Button::new(
            LabelText::Client(TextSlot::new(text)),
            TextSource::Runtime,
            ButtonSkin::Standard,
        );
        let id = tree.add(self.view, FrameSpec::new(Rect::default(), Box::new(button)));
        tree.set_visible(id, false);
        self.button = Some(id);
    }

    /// Shows or hides the button (placed at the next [`Self::set`]).
    pub fn show_button(&self, tree: &mut Tree, shown: bool) {
        if let Some(id) = self.button {
            tree.set_visible(id, shown);
        }
    }

    /// `n` is the button's press.
    #[must_use]
    pub fn button_pressed(&self, n: Notify) -> bool {
        self.button.is_some_and(|id| n == Notify::Activated(id))
    }

    /// The rows (by index) whose press is a link's.
    pub fn set_links(&self, tree: &mut Tree, links: Vec<usize>) {
        if let Some(c) = tree.control_mut::<ListFrame>(self.list) {
            c.links = links;
        }
    }

    /// The row (by index) with the client's group expander, open or not;
    /// its press is a link's when [`Self::set_links`] names it.
    pub fn set_expander(&self, tree: &mut Tree, row: Option<(usize, bool)>) {
        if let Some(c) = tree.control_mut::<ListFrame>(self.list) {
            c.expander = row;
        }
    }

    /// The link row `n` pressed.
    #[must_use]
    pub fn link_clicked(&self, n: Notify) -> Option<usize> {
        match n {
            Notify::Selected { id, index } if id == self.list => usize::try_from(index).ok(),
            _ => None,
        }
    }

    /// [`Self::open`] as the Enemy Window: first at
    /// [`first_rect`] (the default size) clear of the root's `Party` window,
    /// then its saved place and size ([`super::toolbox::key::ENEMIES`]),
    /// itself moved clear when it covers the party window; once the player
    /// drags it, where they put it. Its
    /// size is only ever the player's (or the default), as [`Self::open`]'s.
    pub fn open_enemies(tree: &mut Tree, title: &str, name: &'static str) -> Self {
        let (party, bonds) = party_rect(tree).unzip();
        let widgets = super::line_widget::shown_rects(tree);
        let first = first_rect(tree.scale().screen, party, bonds.flatten(), &widgets);
        let w = Self::open_at(tree, title, name, first);
        super::toolbox::place(tree, w.window, super::toolbox::key::ENEMIES);
        if let Some(r) = tree.rect(w.window) {
            w.clear_at.set(Some([r.x, r.y]));
        }
        w
    }

    /// Shows `rows`, top first (those that fit the window are drawn).
    pub fn set(&mut self, tree: &mut Tree, rows: Vec<ListRow>) {
        if let Some(c) = tree.control_mut::<ListFrame>(self.list) {
            c.rows = rows;
        }
        self.fit(tree);
    }

    /// The window stays on the screen (its size the player's) and its
    /// rows' frame follows its rows (`Self::sync_view`). [`Self::set`]
    /// calls it; a host that sets its rows only on a change calls it each
    /// frame, the shot harness after a level change.
    pub fn fit(&self, tree: &mut Tree) {
        let Some(win) = tree.rect(self.window) else {
            return;
        };
        let screen = tree.scale().screen;
        // An unplaced Enemy Window that meets a new
        // interface scale moves left when it would cover the party window
        // (as far as x 0).
        let scale = tree.scale().px_per_unit.to_bits();
        let rescaled = self.cleared_at.replace(Some(scale)) != Some(scale);
        // With the shown QoL widgets.
        let widgets = super::line_widget::shown_rects(tree);
        let party = party_rect(tree).map(|(p, b)| (p, b, widgets));
        let shifted = self.cleared_of.replace(party.clone()) != party;
        // Moved by the player since Eden last put it: theirs from now on.
        let ours = self
            .clear_at
            .get()
            .filter(|at| (at[0] - win.x).abs() < 0.5 && (at[1] - win.y).abs() < 0.5);
        if ours.is_none() {
            self.clear_at.set(None);
        }
        let mut next = Rect::new(win.x, win.y, win.w, win.h.min(screen[1]));
        if (rescaled || shifted)
            && ours.is_some()
            && let Some((p, b, ws)) = &party
        {
            next = clear_of(next, *p, *b, ws, screen);
        }
        let kept = super::tree::spec::keep_in_view(next, screen);
        if kept != win {
            tree.set_window_rect(self.window, kept);
        }
        if ours.is_some() {
            self.clear_at.set(Some([kept.x, kept.y]));
        }
        self.sync_view(tree);
    }

    /// The view scrolls over every row; the rows' frame is
    /// the view's content width and every row tall (at least the view).
    fn sync_view(&self, tree: &mut Tree) {
        use super::widgets::scroll_view::ScrollView;
        let Some(r) = tree.rect(self.view) else {
            return;
        };
        let Some(frame) = tree.control_mut::<ListFrame>(self.list) else {
            return;
        };
        #[allow(clippy::cast_precision_loss, reason = "a few dozen rows")]
        let content = frame.rows.len() as Unit * pitch(&frame.rows);
        let button = self.button.filter(|&id| tree.visible(id));
        let button_h = super::widgets::button::native_height(tree.scale());
        let all = button.map_or(content, |_| content + BUTTON_GAP + button_h);
        let Some(v) = tree.control_mut::<ScrollView>(self.view) else {
            return;
        };
        v.set_content_height(all);
        v.fit(r);
        let w = v.content_rect(r).w;
        // With the button under them, the rows' frame ends at the last row.
        let list_h = button.map_or(content.max(r.h), |_| content);
        tree.set_rect(self.list, Rect::new(0.0, 0.0, w, list_h));
        if let Some(id) = button {
            tree.set_rect(id, Rect::new(0.0, content + BUTTON_GAP, w, button_h));
        }
    }

    /// The rows as set (a probe for tests and shots).
    pub fn rows(&self, tree: &mut Tree) -> Vec<ListRow> {
        tree.control_mut::<ListFrame>(self.list)
            .map_or_default(|c| c.rows.clone())
    }

    /// The window was closed (close box or Escape) since the last call.
    pub fn take_closed(&self, tree: &mut Tree) -> bool {
        tree.take_closed(self.window)
    }

    /// Removes the window.
    pub fn close(self, tree: &mut Tree) {
        tree.remove(self.window);
    }
}

#[cfg(test)]
mod tests;
