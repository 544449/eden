//! GWToolbox's Day and Night window: "Mod effects" and "Advanced", "Reset"
//! with its question, then the short page (the hour's card, sky, atmosphere,
//! image quality) or the seven advanced ones behind tabs; while there is
//! something to say, a status line under the scrolled page.
//!
//! What it shows is one table ([`table`]). A device that draws the map's baked
//! shade only has no rows for shadows, and a page without rows has no tab.
//!
//! It reads the options and reports what a press asks ([`DayNightAction`]);
//! the host writes them. The clock's rows are actions of their own, since
//! setting the clock needs the time.
//!
//! **OURS**: built from the client's controls as Eden's other GWToolbox
//! windows are; help stands in the row's tip in place of a "(?)", and the
//! chosen profile's summary in "Performance"'s (GWToolbox has one per list
//! entry); the card's sun and moon are glyphs. The status stands
//! at the bottom, over a line (GWToolbox: above the page): it takes its height
//! from the end of the view, so no row moves when it comes or changes. When it
//! goes, only a page scrolled further than it then can be comes down.
//! GWToolbox's line under the clock, on a map that keeps its own time, is left
//! out: the status says it, and so do the tips of the clock's greyed rows.
//!
//! Source: GWToolbox++ `Windows/GwForeverWindow.cpp` (MIT): layout, labels
//! and what each control does.

use eden_client::day_night::rows::fires_can_shade;
use eden_client::eden_text::{self, EdenText};
use eden_client::options::{Domain, EdenPref, OptionsPrefs, PrefId, spec};
use eden_client::ui_art::RichText;
use eden_client::ui_strings::{Language, StringKey};

use super::dlg_msg::{MsgBox, SLOT_NO, SLOT_YES};
use super::form::{Grow, Placed};
use super::layout::{FramePosition, frame_flags};
use super::main_window::icons::{GLYPHS_KEY, Glyph, stage_glyphs};
use super::materials::{SEPARATOR, add_separator};
use super::measure::{Measure, label_size};
use super::options::values::generation;
use super::text::{self, LabelText, LayoutFlags, TextRequest};
use super::widgets::button::{Button, ButtonSkin, LABEL_DISABLED};
use super::widgets::check_box::CheckBox;
use super::widgets::drop_list::{self, DropList, DropListPopup};
use super::widgets::label::Label;
use super::widgets::reset_slider::{ResetSlider, SliderSpec};
use super::widgets::scroll_bar::{BAR_WIDTH, CONTENT_GAP};
use super::widgets::scroll_view::ScrollView;
use super::widgets::tab::{Tab, tab_cells};
use super::widgets::tooltip::draw_line_tip;
use super::widgets::window_frame::{self, Window, client_border};
use super::{
    Blend, Control, DrawList, FrameEvent, FrameId, FrameSpec, FrameView, Notify, Rect, Resources,
    TextSource, Tree, Unit, skin,
};

mod table;

use table::{Item, Kind, NORMAL, Needs, PAGES, Row, stored};
pub use table::{PROFILES, Profile, defaults, profile_of, shown};

/// The window's frame name.
pub const FRAME_NAME: &str = "EdenDayNight";
/// The question's frame name.
pub const ASK_NAME: &str = "EdenDayNightReset";
/// The window's style word: a caption and a close box.
pub const WINDOW_STYLE: u32 = super::salvage::WINDOW_STYLE;
/// The client width (**OURS**: GWToolbox opens it 520 wide, its names right
/// of the controls).
pub const WIDTH: Unit = 620.0;
/// The client height it opens with (**OURS**: GWToolbox's 480 and the room
/// of a status line).
pub const HEIGHT: Unit = 520.0;
/// A form row and the step between rows, as the weather window's.
const LINE_H: Unit = 32.0;
const GAP: Unit = super::form::ROW_GAP;
const PITCH: Unit = LINE_H + super::form::BUTTON_STACK_GAP;
/// The label column (**OURS**).
const LABEL_W: Unit = 240.0;
/// "Reset" and the card's box (**OURS**).
const RESET_W: Unit = 130.0;
const CYCLE_W: Unit = 180.0;
const TAB_H: Unit = 26.0;
/// The hour's card (`GetFrameHeight() * 1.8`).
const CARD_H: Unit = 40.0;
/// Above and below the status line's text (**OURS**).
const STATUS_PAD: Unit = 4.0;
/// The least client height on a small screen.
const MIN_VISIBLE: Unit = 240.0;
/// `kMuted`, the status lines' colour.
const MUTED: [u8; 4] = [166, 186, 199, 255];
/// The card's fill, text, sun and moon.
const CARD_FILL: [u8; 4] = [23, 43, 54, 255];
const CARD_TEXT: [u8; 4] = [240, 246, 244, 255];
const SUN: [u8; 4] = [251, 202, 119, 255];
const MOON: [u8; 4] = [193, 219, 253, 255];
/// The edges the body and the status keep when the window is resized.
const FILL: u32 = frame_flags::LEFT | frame_flags::RIGHT | frame_flags::TOP | frame_flags::BOTTOM;
const FOOT: u32 = frame_flags::LEFT | frame_flags::RIGHT | frame_flags::BOTTOM;
/// The clock mode that runs the cycle, as stored.
const CYCLE: u32 = 1;

/// What the map does with the time of day.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum MapSky {
    /// No map is loaded.
    #[default]
    Waiting,
    /// It keeps its own sky and hour whatever the settings.
    Own,
    /// It has a day.
    Day,
}

/// The day the window shows.
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct Now {
    /// The map.
    pub map: MapSky,
    /// The hour, `0..24`.
    pub hour: f32,
    /// Toward the sun or the moon; Z up, length 1.
    pub light: [f32; 3],
    /// The map has branches across its sky.
    pub canopy: bool,
}

/// What a press asked.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum DayNightAction {
    /// The close box.
    Closed,
    /// These settings, as the options store them.
    Set(Vec<(EdenPref, u32)>),
    /// Every setting at its default ([`defaults`]).
    Reset,
    /// The clock's mode, day length or hour set to this stored value: the
    /// clock is set with it.
    Clock(EdenPref, u32),
    /// The card's "3-hour cycle" ticked or not.
    ThreeHours(bool),
}

/// Whether `pref` sets the clock.
const fn sets_clock(pref: EdenPref) -> bool {
    matches!(
        pref,
        EdenPref::DayNightClockMode | EdenPref::DayNightCycleMinutes | EdenPref::DayNightFixedHour
    )
}

/// "Change the time of day".
fn changes_time(prefs: &OptionsPrefs) -> bool {
    stored(prefs, EdenPref::DayNightChangeTime) != 0
}

/// The status line; `None` while all runs.
fn status(prefs: &OptionsPrefs, now: &Now) -> Option<EdenText> {
    if stored(prefs, EdenPref::DayNight) == 0 {
        return Some(EdenText::DayNightWindowOff);
    }
    match now.map {
        MapSky::Waiting => Some(EdenText::DayNightWindowWaiting),
        MapSky::Own => Some(EdenText::DayNightWindowOwnSky),
        MapSky::Day if !changes_time(prefs) => Some(EdenText::DayNightWindowGameSky),
        MapSky::Day => None,
    }
}

/// Whether `needs` are there.
fn there(needs: Needs, prefs: &OptionsPrefs, now: &Now) -> bool {
    let sky = now.map != MapSky::Own;
    let on = |pref| stored(prefs, pref) != 0;
    match needs {
        Needs::Nothing => true,
        Needs::Sky => sky,
        Needs::Day => {
            let drawn = [
                EdenPref::DayNightReplaceSky,
                EdenPref::DayNightClouds,
                EdenPref::DayNightSunAndMoon,
            ];
            sky && (drawn.into_iter().any(on) || changes_time(prefs))
        }
        Needs::Time => sky && changes_time(prefs),
    }
}

/// Why the row of `pref` has nothing to switch on this map and with these
/// settings, where its other rows work.
fn nothing_to_switch(pref: EdenPref, prefs: &OptionsPrefs, now: &Now) -> Option<EdenText> {
    let on = |pref| stored(prefs, pref) != 0;
    match pref {
        EdenPref::DayNightMapClouds | EdenPref::DayNightMapCanopy
            if on(EdenPref::DayNightReplaceSky) =>
        {
            Some(EdenText::DayNightWindowSkyReplaced)
        }
        EdenPref::DayNightMapClouds if on(EdenPref::DayNightClouds) => {
            Some(EdenText::DayNightWindowCloudsInPlace)
        }
        EdenPref::DayNightMapCanopy if !now.canopy => Some(EdenText::DayNightWindowNoCanopy),
        _ => None,
    }
}

/// The settings among [`shown`] whose rows are greyed now because they change
/// nothing.
pub fn idle(prefs: &OptionsPrefs, now: &Now, shadows: bool) -> impl Iterator<Item = EdenPref> {
    table::rows(shadows)
        .filter(|row| {
            !there(row.needs, prefs, now)
                || nothing_to_switch(row.pref, prefs, now).is_some()
                || row.under.iter().any(|&pref| stored(prefs, pref) == 0)
        })
        .map(|row| row.pref)
}

/// The hour's name.
fn phase(hour: f32) -> EdenText {
    if !(5.0..21.0).contains(&hour) {
        EdenText::DayNightWindowNight
    } else if hour < 8.0 {
        EdenText::DayNightWindowDawn
    } else if hour < 18.0 {
        EdenText::DayNightWindowDay
    } else {
        EdenText::DayNightWindowDusk
    }
}

/// `value` rounded to a whole number from 0 up.
#[allow(
    clippy::cast_possible_truncation,
    clippy::cast_sign_loss,
    reason = "minutes or hundredths of one day"
)]
fn whole(value: f32) -> u32 {
    value.max(0.0) as u32
}

const fn key(text: EdenText) -> StringKey {
    StringKey::Eden { text, num: None }
}

fn eden_labels(texts: &[EdenText]) -> Vec<LabelText> {
    texts.iter().map(|&t| LabelText::eden(t)).collect()
}

/// A line the window composes: the card, or where the sun stands.
#[derive(Debug)]
enum Readout {
    /// The hour.
    Card(f32),
    /// Toward the light.
    Sun([f32; 3]),
}

impl Readout {
    fn text(&self, language: Language) -> String {
        match *self {
            Self::Card(hour) => {
                let minutes = whole(hour * 60.0) % 1440;
                let (h, m) = (minutes.div_euclid(60), minutes % 60);
                let phase = eden_text::template(phase(hour), language);
                format!("{h:02}:{m:02}   {phase}")
            }
            Self::Sun([x, y, z]) => {
                let direction = y.atan2(x).to_degrees().rem_euclid(360.0);
                let height = z.clamp(-1.0, 1.0).asin().to_degrees();
                // Whole degrees, and never "-0".
                let [direction, height] =
                    [direction, height].map(|v| format!("{:.0}", v.round() + 0.0));
                let text = EdenText::DayNightWindowSunLine;
                eden_text::resolve_words(text, [0; 3], [&direction, &height], language)
            }
        }
    }
}

impl Control for Readout {
    fn kind(&self) -> &'static str {
        "readout"
    }

    fn draw(&self, view: &FrameView<'_>, out: &mut DrawList, res: &mut Resources) {
        let r = view.rect;
        let (rect, colour) = if let Self::Card(hour) = *self {
            skin::solid(out, r, view.scale, CARD_FILL);
            stage_glyphs(res);
            let (glyph, colour) = if (6.0..20.0).contains(&hour) {
                (Glyph::Sun, SUN)
            } else {
                (Glyph::Moon, MOON)
            };
            let side = r.h * 0.5;
            let at = Rect::new(r.x + side * 0.5, r.y + side * 0.5, side, side);
            let cell = Some(glyph.cell());
            let blend = Blend::Alpha;
            skin::image(out, res, GLYPHS_KEY, cell, at, view.scale, colour, blend);
            let text = Rect::new(r.x + r.h, r.y, (r.w - r.h).max(0.0), r.h);
            (text, CARD_TEXT)
        } else {
            (r, LABEL_DISABLED)
        };
        let shown = self.text(res.strings().language());
        let rich = RichText::from_text(&shown);
        let req = TextRequest {
            text: &rich,
            rect,
            style: u32::MAX,
            extra_effects: 0,
            colour: Some(colour),
            flags: LayoutFlags(LayoutFlags::V_CENTRE | LayoutFlags::NO_WRAP),
            hovered_anchor: None,
            slots: &[],
            frame: view.id,
            generation: generation(&shown),
        };
        text::frame_text(out, res, &req, view);
    }
}

/// A row's name, with the row's help as its tip.
#[derive(Debug)]
struct Name {
    label: Label,
    tip: Vec<StringKey>,
}

impl Control for Name {
    fn kind(&self) -> &'static str {
        "label"
    }

    fn text_source(&self) -> TextSource {
        self.label.text_source()
    }

    fn draw(&self, view: &FrameView<'_>, out: &mut DrawList, res: &mut Resources) {
        self.label.draw(view, out, res);
        if view.hovered && !self.tip.is_empty() {
            draw_line_tip(out, res, view.scale, view.rect, &self.tip);
        }
    }

    fn event(&mut self, view: &FrameView<'_>, ev: FrameEvent) -> Option<Notify> {
        self.label.event(view, ev)
    }
}

/// A row's control.
#[derive(Clone, Copy, Debug)]
enum Made {
    Check(FrameId),
    Pick(FrameId),
    Slider(ResetSlider),
}

/// A row on the open page.
#[derive(Debug)]
struct Shown {
    row: &'static Row,
    name: Option<FrameId>,
    made: Made,
    /// The value and whether it can be changed, as last shown; `None`: to be
    /// shown again.
    last: Option<(u32, bool)>,
}

/// The body's frames.
#[derive(Debug, Default)]
struct Parts {
    /// Every frame in the body, where it lies at the opening width.
    all: Vec<Placed>,
    effects: Option<FrameId>,
    advanced: Option<FrameId>,
    reset: Option<FrameId>,
    /// Each tab and its page's place in [`PAGES`].
    tabs: Vec<(FrameId, usize)>,
    rows: Vec<Shown>,
    card: Option<FrameId>,
    three_hours: Option<FrameId>,
    sun: Option<FrameId>,
    /// "Performance"'s name and list, and the profile last shown.
    performance: Option<(FrameId, FrameId)>,
    #[allow(clippy::option_option, reason = "none shown yet / no profile / one")]
    profile: Option<Option<usize>>,
}

/// What decides which frames the body has.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
struct Shape {
    /// The advanced page; `None`: the short one.
    page: Option<usize>,
    clock_mode: u32,
    placed_sun: bool,
}

/// The open window.
#[derive(Debug)]
pub struct DayNightWindow {
    /// The window.
    pub window: FrameId,
    /// The scrolled body.
    body: FrameId,
    /// The status line, under the body, the line over it, and what it says;
    /// `None`: both are hidden and the body has their room.
    status: FrameId,
    rule: FrameId,
    said: Option<EdenText>,
    /// The status text's height at the window's width.
    said_h: Unit,
    /// Whether the device draws shadows of its own.
    shadows: bool,
    /// The advanced page chosen, in [`PAGES`].
    page: usize,
    parts: Parts,
    shape: Shape,
    /// "Reset"'s question.
    ask: Option<MsgBox>,
    /// The client width it opened at, the rows' design width.
    design_w: Unit,
    /// How much wider the rows were last laid.
    laid: Option<Unit>,
    /// The screen it was cut to, units.
    screen: [Unit; 2],
}

/// Puts a page's controls into the body, one row under the other.
struct Builder<'a> {
    tree: &'a mut Tree,
    body: FrameId,
    parts: Parts,
    prefs: &'a OptionsPrefs,
    /// The rows' width and the next one's top.
    w: Unit,
    y: Unit,
}

impl Builder<'_> {
    fn put(&mut self, rect: Rect, grow: Grow, control: Box<dyn Control>) -> FrameId {
        let id = self.tree.add(self.body, FrameSpec::new(rect, control));
        self.parts.all.push((id, rect, grow));
        id
    }

    fn check(&mut self, rect: Rect, grow: Grow, label: EdenText, tip: Option<EdenText>) -> FrameId {
        let mut check = CheckBox::new(LabelText::eden(label), TextSource::Runtime, false);
        check.set_tip(tip.map(key).into_iter().collect());
        self.put(rect, grow, Box::new(check))
    }

    fn name(&mut self, label: EdenText, tip: Option<EdenText>) -> FrameId {
        let name = Name {
            label: Label::new(
                LabelText::eden(label),
                TextSource::Runtime,
                u32::MAX,
                0,
                LayoutFlags(LayoutFlags::V_CENTRE),
            ),
            tip: tip.map(key).into_iter().collect(),
        };
        let id = self.put(
            Rect::new(GAP, self.y, LABEL_W, LINE_H),
            Grow::Keep,
            Box::new(name),
        );
        self.tree.set_mouse_enabled(id, tip.is_some());
        id
    }

    fn readout(&mut self, readout: Readout, h: Unit) -> FrameId {
        let rect = Rect::new(GAP, self.y, self.w, h);
        let id = self.put(rect, Grow::Fill, Box::new(readout));
        self.tree.set_mouse_enabled(id, false);
        id
    }

    /// The place of a control right of its name.
    fn field(&self) -> Rect {
        let w = (self.w - LABEL_W).max(LINE_H);
        Rect::new(GAP + LABEL_W, self.y, w, LINE_H)
    }

    fn push(&mut self, row: &'static Row, name: Option<FrameId>, made: Made) {
        self.parts.rows.push(Shown {
            row,
            name,
            made,
            last: None,
        });
    }

    fn check_row(&mut self, row: &'static Row, rect: Rect, grow: Grow) {
        let id = self.check(rect, grow, row.label, row.help);
        self.push(row, None, Made::Check(id));
    }

    /// `row`'s control in the field, under `name` or no name.
    fn control(&mut self, row: &'static Row, name: Option<FrameId>) {
        let rect = self.field();
        let made = match row.kind {
            Kind::Check => Made::Check(self.check(rect, Grow::Fill, row.label, row.help)),
            Kind::Pick(items) => {
                let list = DropList::new(eden_labels(items), TextSource::Runtime, 0);
                Made::Pick(self.put(rect, Grow::Fill, Box::new(list)))
            }
            Kind::Slider(unit, curve) => {
                let spec = spec(PrefId::Eden(row.pref));
                let (min, max) = match spec.map(|s| s.domain) {
                    Some(Domain::Range(min, max)) => (min, max),
                    _ => (0, 1),
                };
                let of = SliderSpec {
                    unit,
                    min,
                    max,
                    // The hour has none (`SliderFloat`).
                    default: self
                        .prefs
                        .default_of(PrefId::Eden(row.pref))
                        .filter(|_| row.pref != EdenPref::DayNightFixedHour),
                    curve,
                };
                let now = stored(self.prefs, row.pref);
                let all = &mut self.parts.all;
                Made::Slider(ResetSlider::add(self.tree, self.body, rect, of, now, all))
            }
        };
        self.push(row, name, made);
    }

    fn item(&mut self, item: &'static Item, shadows: bool) {
        let half = (self.w - GAP) * 0.5;
        let cell = |y: Unit, at: u8| {
            let x = GAP + Unit::from(at) * (half + GAP);
            (Rect::new(x, y, half, LINE_H), Grow::Share { at, of: 2 })
        };
        match item {
            Item::Heading(text) => {
                let style = super::options::HEADER_STYLE;
                let flags = LayoutFlags(LayoutFlags::V_CENTRE);
                let label =
                    Label::new(LabelText::eden(*text), TextSource::Runtime, style, 0, flags);
                let rect = Rect::new(GAP, self.y, self.w, LINE_H);
                let id = self.put(rect, Grow::Fill, Box::new(label));
                self.tree.set_mouse_enabled(id, false);
            }
            Item::Card => {
                self.parts.card = Some(self.readout(Readout::Card(0.0), CARD_H));
                let rect = Rect::new(
                    GAP + self.w - CYCLE_W,
                    self.y + (CARD_H - LINE_H) * 0.5,
                    CYCLE_W,
                    LINE_H,
                );
                let label = EdenText::DayNightWindowThreeHours;
                self.parts.three_hours = Some(self.check(rect, Grow::Right, label, None));
                self.y += CARD_H + GAP;
                return;
            }
            Item::SunLine => {
                self.parts.sun = Some(self.readout(Readout::Sun([0.0; 3]), LINE_H));
            }
            Item::Performance => {
                let help = EdenText::DayNightWindowHelpPerformance;
                let name = self.name(EdenText::DayNightWindowPerformance, Some(help));
                let list = DropList::new(Vec::<LabelText>::new(), TextSource::Runtime, 0);
                let list = self.put(self.field(), Grow::Fill, Box::new(list));
                self.parts.performance = Some((name, list));
            }
            Item::One(row) if row.kind == Kind::Check => {
                self.check_row(row, Rect::new(GAP, self.y, self.w, LINE_H), Grow::Fill);
            }
            Item::One(row) => {
                let name = self.name(row.label, row.help);
                self.control(row, Some(name));
            }
            Item::Two(a, b) => {
                let shown = [a, b].into_iter().filter(|r| r.has(shadows));
                for (row, at) in shown.zip([0, 1]) {
                    let (rect, grow) = cell(self.y, at);
                    self.check_row(row, rect, grow);
                }
            }
            Item::Switched(switch, row) => {
                let rect = Rect::new(GAP, self.y, LABEL_W, LINE_H);
                self.check_row(switch, rect, Grow::Keep);
                self.control(row, None);
            }
        }
        self.y += PITCH;
    }

    /// "Mod effects", "Advanced" and "Reset".
    fn top(&mut self) {
        let half = ((self.w - RESET_W - 2.0 * GAP) * 0.5).max(LINE_H);
        let y = self.y;
        let rect = Rect::new(GAP, y, half, LINE_H);
        self.parts.effects = Some(self.check(rect, Grow::Keep, EdenText::DayNightEffects, None));
        let rect = Rect::new(GAP + half + GAP, y, half, LINE_H);
        self.parts.advanced = Some(self.check(rect, Grow::Keep, EdenText::DayNightAdvanced, None));
        let mut reset = Button::new(
            LabelText::eden(EdenText::DayNightWindowReset),
            TextSource::Runtime,
            ButtonSkin::Standard,
        );
        reset.set_tip(Some(key(EdenText::DayNightWindowResetTip)));
        let rect = Rect::new(GAP + self.w - RESET_W, y, RESET_W, LINE_H);
        self.parts.reset = Some(self.put(rect, Grow::Right, Box::new(reset)));
        // Its whole height: the card and the tabs have no clear rows.
        self.y += LINE_H;
    }

    fn tabs(&mut self, page: usize, shadows: bool) {
        let strip = Rect::new(GAP, self.y, self.w, TAB_H);
        let shown = PAGES.iter().enumerate().filter(|(_, p)| p.has(shadows));
        let cells = tab_cells(strip, PAGES.len(), None);
        for (((at, p), rect), n) in shown.zip(cells).zip(0_u8..) {
            let tab = Tab::new(LabelText::eden(p.tab), TextSource::Runtime, at == page);
            let grow = Grow::Share { at: n, of: 7 };
            let id = self.put(rect, grow, Box::new(tab));
            self.parts.tabs.push((id, at));
        }
        self.y += TAB_H + GAP;
    }
}

impl DayNightWindow {
    /// Opens it, with the rows for shadows if the device draws `shadows` of its
    /// own, centred, cut to the screen (its body scrolls).
    pub fn open(tree: &mut Tree, prefs: &OptionsPrefs, now: &Now, shadows: bool) -> Self {
        Self::open_at(tree, prefs, now, shadows, 0)
    }

    fn open_at(
        tree: &mut Tree,
        prefs: &OptionsPrefs,
        now: &Now,
        shadows: bool,
        page: usize,
    ) -> Self {
        let [left, top, right, bottom] = client_border(WINDOW_STYLE);
        let screen = tree.rect(tree.root()).unwrap_or_default();
        let visible = [
            WIDTH.min((screen.w - left - right).max(MIN_VISIBLE)),
            HEIGHT.min((screen.h - top - bottom).max(MIN_VISIBLE)),
        ];
        let (w, h) = (left + visible[0] + right, top + visible[1] + bottom);
        let rect = Rect::new(
            ((screen.w - w) * 0.5).max(0.0),
            ((screen.h - h) * 0.5).max(0.0),
            w,
            h,
        );
        // It resizes both ways; the least width is the rows' design width.
        let window = window_frame::add_toolbox_window(
            tree,
            rect,
            Box::new(Window::new(
                LabelText::eden(EdenText::DayNightTitle),
                TextSource::Runtime,
                WINDOW_STYLE,
                [0; 4],
            )),
            [w, top + MIN_VISIBLE.min(visible[1]) + bottom],
            FRAME_NAME,
        );
        tree.set_toolbox_look(window);
        let outer = Rect::new(0.0, 0.0, visible[0], visible[1]);
        let mut scroll = ScrollView::new(visible[1]);
        scroll.fit(outer);
        // The body follows a resize and scrolls.
        let body = tree.add_anchored(window, FrameSpec::new(outer, Box::new(scroll)), FILL);
        tree.set_wheel_catch(body, true);
        let line = Label::new(
            LabelText::eden(EdenText::DayNightWindowOff),
            TextSource::Runtime,
            u32::MAX,
            0,
            LayoutFlags(LayoutFlags::V_CENTRE),
        );
        // Placed when it has something to say (`place_status`).
        let under = Rect::new(GAP, visible[1], visible[0] - 2.0 * GAP, 0.0);
        let status = tree.add_anchored(
            window,
            FrameSpec::new(under, Box::new(line.with_colour(MUTED))),
            FOOT,
        );
        tree.set_mouse_enabled(status, false);
        let rule = add_separator(tree, window, under, FOOT);
        for id in [status, rule] {
            tree.set_shown(id, false);
        }
        let said_h = super::screens::char_select::text_height(u32::MAX, tree.scale());
        tree.raise_top_level(window);
        let mut made = Self {
            window,
            body,
            status,
            rule,
            said: None,
            said_h,
            shadows,
            page,
            parts: Parts::default(),
            shape: Shape {
                page: None,
                clock_mode: 0,
                placed_sun: false,
            },
            ask: None,
            design_w: visible[0],
            laid: None,
            screen: [screen.w, screen.h],
        };
        made.shape = made.shape_of(prefs);
        made.build(tree, prefs, now);
        // After the body: it is anchored against the first size.
        super::toolbox::place(tree, window, super::toolbox::key::DAY_NIGHT);
        made.relayout(tree);
        made
    }

    /// The frames `prefs` ask for.
    fn shape_of(&self, prefs: &OptionsPrefs) -> Shape {
        let has = |at: &usize| PAGES.get(*at).is_some_and(|p| p.has(self.shadows));
        let page = Some(self.page)
            .filter(has)
            .or_else(|| (0..PAGES.len()).find(has))
            .filter(|_| stored(prefs, EdenPref::DayNightAdvanced) != 0);
        Shape {
            page,
            clock_mode: stored(prefs, EdenPref::DayNightClockMode),
            placed_sun: stored(prefs, EdenPref::DayNightPlaceSun) != 0,
        }
    }

    /// Shows `prefs` and `now`: other rows rebuild the body, otherwise each
    /// control takes its value.
    pub fn update(&mut self, tree: &mut Tree, prefs: &OptionsPrefs, now: &Now) {
        let shape = self.shape_of(prefs);
        if shape == self.shape {
            self.fill(tree, prefs, now);
            return;
        }
        let turned = shape.page != self.shape.page;
        self.shape = shape;
        for (id, ..) in std::mem::take(&mut self.parts.all) {
            tree.remove(id);
        }
        if turned && let Some(s) = tree.control_mut::<ScrollView>(self.body) {
            s.set_pos(0);
        }
        self.build(tree, prefs, now);
    }

    fn build(&mut self, tree: &mut Tree, prefs: &OptionsPrefs, now: &Now) {
        let w = (self.design_w - BAR_WIDTH - CONTENT_GAP - 2.0 * GAP).max(LABEL_W);
        let mut b = Builder {
            tree,
            body: self.body,
            parts: Parts::default(),
            prefs,
            w,
            y: GAP,
        };
        b.top();
        let items = match self.shape.page {
            Some(at) => {
                b.tabs(at, self.shadows);
                PAGES.get(at).map_or(NORMAL, |p| p.items)
            }
            None => NORMAL,
        };
        let mut heading = None;
        for item in items {
            if matches!(item, Item::Heading(_)) {
                heading = Some(item);
                continue;
            }
            if item.has(self.shadows) && item.rows().all(|r| r.when.holds(prefs)) {
                if let Some(heading) = heading.take() {
                    b.item(heading, self.shadows);
                }
                b.item(item, self.shadows);
            }
        }
        // The last row's whole rect, which is taller than its pitch.
        let height = b.y - PITCH + LINE_H + GAP;
        self.parts = b.parts;
        if let Some(s) = tree.control_mut::<ScrollView>(self.body) {
            s.set_content_height(height);
        }
        self.fill(tree, prefs, now);
        self.laid = None;
        self.relayout(tree);
    }

    /// Each control takes its value.
    fn fill(&mut self, tree: &mut Tree, prefs: &OptionsPrefs, now: &Now) {
        let said = status(prefs, now);
        if self.said != said {
            self.said = said;
            if let Some((text, l)) = said.zip(tree.control_mut::<Label>(self.status)) {
                l.set_key(key(text));
            }
            self.place_status(tree);
        }
        let on = |pref| stored(prefs, pref) != 0;
        let minutes = spec(PrefId::Eden(EdenPref::DayNightCycleMinutes)).map(|s| s.default);
        let three_hours = stored(prefs, EdenPref::DayNightClockMode) == CYCLE
            && Some(stored(prefs, EdenPref::DayNightCycleMinutes)) == minutes;
        for (id, on) in [
            (self.parts.effects, on(EdenPref::DayNight)),
            (self.parts.advanced, on(EdenPref::DayNightAdvanced)),
            (self.parts.three_hours, three_hours),
        ] {
            if let Some(c) = id.and_then(|id| tree.control_mut::<CheckBox>(id)) {
                c.set_checked(on);
            }
        }
        for (id, shown) in [
            (self.parts.card, Readout::Card(now.hour)),
            (self.parts.sun, Readout::Sun(now.light)),
        ] {
            if let Some(r) = id.and_then(|id| tree.control_mut::<Readout>(id)) {
                *r = shown;
            }
        }
        let day = there(Needs::Day, prefs, now);
        for shown in &mut self.parts.rows {
            let row = shown.row;
            let idle = nothing_to_switch(row.pref, prefs, now);
            // The hour is the one that runs, not the one last set.
            let value = if row.pref == EdenPref::DayNightFixedHour {
                whole((now.hour * 100.0).round()).min(2399)
            } else if idle.is_some_and(|why| why != EdenText::DayNightWindowNoCanopy) {
                // Hidden, whatever was chosen.
                0
            } else {
                stored(prefs, row.pref)
            };
            let enabled = row.under.iter().all(|&pref| on(pref))
                && there(row.needs, prefs, now)
                && idle.is_none()
                && (row.pref != EdenPref::DayNightFireShadows || fires_can_shade(prefs, day));
            if shown.last == Some((value, enabled)) {
                continue;
            }
            shown.last = Some((value, enabled));
            match shown.made {
                Made::Check(id) => {
                    if let Some(c) = tree.control_mut::<CheckBox>(id) {
                        c.set_checked(value != 0);
                    }
                    tree.set_enabled(id, enabled);
                }
                Made::Pick(id) => {
                    if let Some(d) = tree.control_mut::<DropList>(id) {
                        d.set_selected(usize::try_from(value).unwrap_or(0));
                    }
                    tree.set_enabled(id, enabled);
                }
                Made::Slider(s) => s.set(tree, value, enabled),
            }
            if let Some(n) = shown.name.and_then(|id| tree.control_mut::<Name>(id)) {
                n.label.set_colour((!enabled).then_some(LABEL_DISABLED));
            }
        }
        // Said here once more: the foot is far from the rows.
        if let Some(id) = self.parts.three_hours {
            tree.set_enabled(id, there(Needs::Time, prefs, now));
        }
        self.fill_tips(tree, prefs, now);
        self.fill_performance(tree, prefs);
        if self.ask.as_ref().is_some_and(|a| !a.is_live(tree)) {
            self.ask = None;
        }
    }

    /// Each row's tip: its help, and why it is greyed.
    fn fill_tips(&self, tree: &mut Tree, prefs: &OptionsPrefs, now: &Now) {
        for shown in &self.parts.rows {
            let row = shown.row;
            if row.needs == Needs::Nothing {
                continue;
            }
            let why = self.said.filter(|_| !there(row.needs, prefs, now));
            let help = if why.is_none() {
                nothing_to_switch(row.pref, prefs, now).or(row.help)
            } else {
                row.help
            };
            let tip: Vec<StringKey> = help.into_iter().chain(why).map(key).collect();
            // A check box is its own name.
            if let Made::Check(id) = shown.made {
                if let Some(c) = tree.control_mut::<CheckBox>(id)
                    && c.tip() != tip
                {
                    c.set_tip(tip);
                }
                continue;
            }
            let Some(id) = shown.name else { continue };
            let Some(n) = tree.control_mut::<Name>(id) else {
                continue;
            };
            if n.tip != tip {
                let tells = !tip.is_empty();
                n.tip = tip;
                tree.set_mouse_enabled(id, tells);
            }
        }
    }

    /// "Performance": the profiles, and "Custom" while none fits.
    fn fill_performance(&mut self, tree: &mut Tree, prefs: &OptionsPrefs) {
        let Some((name, list)) = self.parts.performance else {
            return;
        };
        let profile = profile_of(prefs, self.shadows);
        if self.parts.profile == Some(profile) {
            return;
        }
        self.parts.profile = Some(profile);
        let mut items: Vec<EdenText> = PROFILES.iter().map(|p| p.name).collect();
        if profile.is_none() {
            items.push(EdenText::DayNightWindowCustom);
        }
        if let Some(d) = tree.control_mut::<DropList>(list) {
            d.set_items(eden_labels(&items), profile.unwrap_or(PROFILES.len()));
        }
        if let Some(n) = tree.control_mut::<Name>(name) {
            let summary = profile.and_then(|at| PROFILES.get(at)).map(|p| p.summary);
            n.tip = std::iter::once(EdenText::DayNightWindowHelpPerformance)
                .chain(summary)
                .map(key)
                .collect();
        }
    }

    /// The status over the window's lower edge and the body's view down to
    /// it, or to the edge while there is nothing to say. The rows stay: only
    /// the view's end moves.
    fn place_status(&mut self, tree: &mut Tree) {
        let Some(c) = super::toolbox::client(tree, self.window, WINDOW_STYLE) else {
            return;
        };
        let shown = self.said.is_some();
        let room = if shown {
            SEPARATOR + STATUS_PAD + self.said_h + STATUS_PAD
        } else {
            0.0
        };
        let view = Rect::new(0.0, 0.0, c.w, (c.h - room).max(0.0));
        let (x, w) = (GAP, (c.w - 2.0 * GAP).max(0.0));
        let text = Rect::new(x, view.h + SEPARATOR + STATUS_PAD, w, self.said_h);
        let size = [c.w, c.h];
        for (id, rect, edges) in [
            (self.body, view, FILL),
            (self.rule, Rect::new(x, view.h, w, SEPARATOR), FOOT),
            (self.status, text, FOOT),
        ] {
            tree.set_position(id, FramePosition::from_rect(rect, size, edges));
        }
        for id in [self.status, self.rule] {
            tree.set_shown(id, shown);
        }
        if let Some(s) = tree.control_mut::<ScrollView>(self.body) {
            s.fit(view);
        }
    }

    /// Each frame while it shows: the status text's height at the window's
    /// width, one line or two.
    pub fn measure(&mut self, tree: &mut Tree, res: &mut Resources) {
        let Some((said, c)) =
            self.said
                .zip(super::toolbox::client(tree, self.window, WINDOW_STYLE))
        else {
            return;
        };
        let scale = *tree.scale();
        let how = Measure::wrapped(u32::MAX, (c.w - 2.0 * GAP).max(0.0));
        let size = label_size(res, &scale, &LabelText::eden(said), &[], how);
        if let Some([_, h]) = size
            && (h - self.said_h).abs() > 0.01
        {
            self.said_h = h;
            self.place_status(tree);
        }
    }

    /// The rows at the window's width; nothing moves until it changes.
    pub fn relayout(&mut self, tree: &mut Tree) {
        let Some(c) = super::toolbox::client(tree, self.window, WINDOW_STYLE) else {
            return;
        };
        let extra = (c.w - self.design_w).max(0.0);
        if self.laid != Some(extra) {
            self.laid = Some(extra);
            super::form::lay(tree, &self.parts.all, extra);
        }
    }

    /// After the screen or the interface size changed, built again cut to
    /// the new screen, at its old place as far as that is on it.
    pub fn refit(&mut self, tree: &mut Tree, prefs: &OptionsPrefs, now: &Now) {
        let screen = tree.rect(tree.root()).unwrap_or_default();
        if (screen.w - self.screen[0]).abs() < 0.01 && (screen.h - self.screen[1]).abs() < 0.01 {
            self.relayout(tree);
            return;
        }
        let at = tree.rect(self.window);
        let new = Self::open_at(tree, prefs, now, self.shadows, self.page);
        std::mem::replace(self, new).close(tree);
        if let (Some(at), Some(r)) = (at, tree.rect(self.window)) {
            let kept = super::tree::spec::keep_in_view(
                Rect::new(at.x, at.y, r.w, r.h),
                [screen.w, screen.h],
            );
            if kept != r {
                tree.set_rect(self.window, kept);
            }
        }
    }

    fn has(&self, id: FrameId) -> bool {
        self.parts.all.iter().any(|f| f.0 == id)
    }

    /// Whether `n` is one of its parts', its lists' or its question's.
    pub fn owns(&self, tree: &mut Tree, n: Notify) -> bool {
        if self.ask.as_ref().is_some_and(|a| a.owns(n)) {
            return true;
        }
        let (Notify::Activated(id)
        | Notify::CheckedOn(id)
        | Notify::CheckedOff(id)
        | Notify::CloseClicked(id)) = n
        else {
            return false;
        };
        id == self.window
            || self.has(id)
            || tree
                .control_mut::<DropListPopup>(id)
                .is_some_and(|p| self.has(p.owner()))
    }

    /// The list `n` picked a row of, with the row.
    fn picked(&self, tree: &mut Tree, n: Notify) -> Option<(FrameId, usize)> {
        let Notify::Activated(id) = n else {
            return None;
        };
        let list = tree
            .control_mut::<DropListPopup>(id)
            .map_or(id, |p| p.owner());
        if !self.has(list) {
            return None;
        }
        tree.control_mut::<DropList>(list)?;
        let Some(Notify::Activated(owner)) = drop_list::route(tree, n) else {
            return None;
        };
        let at = tree.control_mut::<DropList>(owner)?.selected();
        Some((owner, at))
    }

    /// The row whose control `id` belongs to, set to `value`.
    fn set_row(&mut self, id: FrameId, value: u32) -> Option<DayNightAction> {
        let shown = self.parts.rows.iter_mut().find(|r| match r.made {
            Made::Check(c) | Made::Pick(c) => c == id,
            Made::Slider(s) => s.owns(id),
        })?;
        // Shown again whatever the options make of it.
        shown.last = None;
        let pref = shown.row.pref;
        Some(if sets_clock(pref) {
            DayNightAction::Clock(pref, value)
        } else {
            DayNightAction::Set(vec![(pref, value)])
        })
    }

    fn checked(&mut self, id: FrameId, on: bool) -> Option<DayNightAction> {
        let value = u32::from(on);
        let one = |pref| Some(DayNightAction::Set(vec![(pref, value)]));
        if let Some(&(_, at)) = self.parts.tabs.iter().find(|t| t.0 == id) {
            self.page = at;
            return None;
        }
        let id = Some(id);
        if id == self.parts.effects {
            one(EdenPref::DayNight)
        } else if id == self.parts.advanced {
            one(EdenPref::DayNightAdvanced)
        } else if id == self.parts.three_hours {
            Some(DayNightAction::ThreeHours(on))
        } else {
            self.set_row(id?, value)
        }
    }

    /// A notify on its parts.
    pub fn notify(&mut self, tree: &mut Tree, n: Notify) -> Option<DayNightAction> {
        if let Some(ask) = self.ask.take_if(|a| a.owns(n)) {
            let reset = ask.pressed(n) == Some(SLOT_YES);
            ask.close(tree);
            return reset.then_some(DayNightAction::Reset);
        }
        if let Some((list, at)) = self.picked(tree, n) {
            if self.parts.performance.is_some_and(|p| p.1 == list) {
                self.parts.profile = None;
                let profile = PROFILES.get(at)?;
                return Some(DayNightAction::Set(
                    profile.settings(self.shadows).collect(),
                ));
            }
            return self.set_row(list, u32::try_from(at).ok()?);
        }
        match n {
            Notify::CloseClicked(id) if id == self.window => Some(DayNightAction::Closed),
            Notify::CheckedOn(id) => self.checked(id, true),
            Notify::CheckedOff(id) => self.checked(id, false),
            Notify::Activated(id) if Some(id) == self.parts.reset => {
                if self.ask.is_none() {
                    self.ask = Some(ask_reset(tree));
                }
                None
            }
            Notify::Activated(id) => {
                let slider = self.parts.rows.iter().find_map(|r| match r.made {
                    Made::Slider(s) if s.owns(id) => Some(s),
                    _ => None,
                })?;
                let value = slider.notify(tree, n)?;
                self.set_row(id, value)
            }
            _ => None,
        }
    }

    /// Turns to the advanced page `at` (a shot page's); the next
    /// [`Self::update`] shows it.
    pub fn turn_to(&mut self, at: usize) {
        self.page = at;
    }

    /// Removes it, and its question.
    pub fn close(self, tree: &mut Tree) {
        if let Some(ask) = self.ask {
            ask.close(tree);
        }
        tree.remove(self.window);
    }
}

/// "Reset"'s question.
fn ask_reset(tree: &mut Tree) -> MsgBox {
    let button = |slot, text| (slot, LabelText::eden(text), TextSource::Runtime);
    MsgBox::open_lines(
        tree,
        ASK_NAME,
        (LabelText::eden(EdenText::DayNightWindowResetAsk), 2),
        &[
            button(SLOT_NO, EdenText::ShareCancel),
            button(SLOT_YES, EdenText::DayNightWindowReset),
        ],
    )
}

#[cfg(test)]
mod tests;
