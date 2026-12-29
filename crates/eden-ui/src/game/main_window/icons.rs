//! The main window's icon sheet (**OURS**: an empty button icon, with each
//! window's or widget's icon composed on it in the client's style).
//!
//! The client's Start menu icons ([`ICON_ART`], 18 icons × 4 state cells of
//! `24 × 24`, `start_menu` module docs) are each a symbol on one tile. The
//! sheet has **no blank tile** (72 cells, all with a symbol), so Eden makes
//! one per state from the client's own texels:
//!
//! 1. per texel, the median over the 18 icons of that state — the tile's
//!    rim, which no symbol covers in most icons, comes out clean;
//! 2. inside the rim the symbols differ too much for a median, so the
//!    inside is filled from the band just inside the rim (`BAND` texels
//!    into the `TILE`-texel tile, which sits in the cell's top-left
//!    corner; smoothed along its length over `SMOOTH` texels each way): each
//!    texel is the mean of the four band texels straight left, right, above
//!    and below it, weighted by `1 / (distance + ½)`.
//!
//! One symbol (a Font Awesome 5 Free glyph, GWToolbox's `Icon()` of each
//! window, rasterized at run time by epaint at `DRAWN` texels: `draw`)
//! is then put on each state's tile (`compose`),
//! shaded like the client's own symbols, and the sheet
//! is staged once as a UI image under [`SHEET_KEY`]: `CELL`-texel cells,
//! `COLUMNS` across (normal, highlighted, pressed, both — the client's
//! state order), one row per [`Symbol`].
//!
//! Source: Eden's own; the tile's texels are the client's, read at run
//! time; the symbols are drawn from two third-party fonts kept in the
//! repository (`crates/eden-ui/fonts/`): Font Awesome Free 5.15.4 Solid by
//! @fontawesome, <https://fontawesome.com> — the font SIL OFL 1.1, the icons
//! CC BY 4.0 — and, for the two-letter tiles, Source Sans Pro Regular (Adobe,
//! SIL OFL 1.1); both unpacked from the copies GWToolbox++ builds with.

use std::sync::Arc;

use eden_client::ui_art::UiImage;
use egui::epaint::FontColorTransferFunction;
use egui::epaint::text::{FontData, FontDefinitions, Fonts, TextOptions};
use egui::{Color32, FontFamily, FontId};

use super::super::Resources;
use super::super::skin::ImageCell;
use super::super::start_menu::ICON_ART;

/// The staged sheet's image key: above every archive file id and the
/// guild-tabard keys (`0xE000_0000`, `0xE100_0000` + a packed colour),
/// below `eden_client::tabard::UI_KEY_BASE`.
pub const SHEET_KEY: u32 = 0xE200_0000;
/// The recoloured caption expander's key
/// ([`stage_expander`]).
pub const EXPANDER_KEY: u32 = SHEET_KEY + 1;
/// Bare Font Awesome glyphs, white with their coverage as alpha, one
/// [`GLYPH_CELL`]-texel cell each in [`Glyph`]'s order ([`stage_glyphs`]).
pub const GLYPHS_KEY: u32 = SHEET_KEY + 2;
/// A glyph cell's side, texels.
pub const GLYPH_CELL: u32 = 32;
/// The glyph's ink's longer side in its cell, texels (centred).
const GLYPH_INK: usize = 26;

/// A bare glyph of [`GLYPHS_KEY`]'s sheet.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Glyph {
    /// `play` (U+F04B, GWToolbox's `ICON_FA_PLAY`).
    Play,
    /// `stop` (U+F04D, `ICON_FA_STOP`).
    Stop,
    /// `check` (U+F00C, `ICON_FA_CHECK`).
    Check,
    /// `times` (U+F00D, `ICON_FA_TIMES`).
    Times,
    /// `cog` (U+F013, `ICON_FA_COG`): a toolbox window's settings button.
    Cog,
    /// `camera` (U+F030, `ICON_FA_CAMERA`): a toolbox window's screenshot
    /// button.
    Camera,
    /// `undo` (U+F0E2, `ICON_FA_UNDO`): the playbook editor's reset and
    /// its map's view reset.
    Undo,
    /// `save` (U+F0C7, `ICON_FA_SAVE`): the playbook editor's save.
    Save,
    /// `edit` (U+F044, `ICON_FA_EDIT`): a playbook row's edit.
    Edit,
    /// `trash` (U+F1F8, `ICON_FA_TRASH`): a playbook row's delete.
    Trash,
    /// `arrow-up` (U+F062, `ICON_FA_ARROW_UP`): a row's move up.
    ArrowUp,
    /// `arrow-down` (U+F063, `ICON_FA_ARROW_DOWN`): a row's move down.
    ArrowDown,
    /// `exclamation` (U+F12A, `ICON_FA_EXCLAMATION`): a slider's reset waits
    /// for its second click.
    Exclamation,
    /// `sun` (U+F185): Day and Night's clock by day.
    Sun,
    /// `moon` (U+F186): Day and Night's clock at night.
    Moon,
}

impl Glyph {
    /// Every glyph, in the sheet's order.
    pub const ALL: [Self; 15] = [
        Self::Play,
        Self::Stop,
        Self::Check,
        Self::Times,
        Self::Cog,
        Self::Camera,
        Self::Undo,
        Self::Save,
        Self::Edit,
        Self::Trash,
        Self::ArrowUp,
        Self::ArrowDown,
        Self::Exclamation,
        Self::Sun,
        Self::Moon,
    ];

    /// Its Font Awesome code point.
    const fn text(self) -> &'static str {
        match self {
            Self::Play => "\u{f04b}",
            Self::Stop => "\u{f04d}",
            Self::Check => "\u{f00c}",
            Self::Times => "\u{f00d}",
            Self::Cog => "\u{f013}",
            Self::Camera => "\u{f030}",
            Self::Undo => "\u{f0e2}",
            Self::Save => "\u{f0c7}",
            Self::Edit => "\u{f044}",
            Self::Trash => "\u{f1f8}",
            Self::ArrowUp => "\u{f062}",
            Self::ArrowDown => "\u{f063}",
            Self::Exclamation => "\u{f12a}",
            Self::Sun => "\u{f185}",
            Self::Moon => "\u{f186}",
        }
    }

    /// Its cell on the sheet.
    #[must_use]
    pub fn cell(self) -> ImageCell {
        ImageCell {
            index: self as u32,
            cell: [GLYPH_CELL; 2],
            sheet: [GLYPH_CELL.saturating_mul(side(Self::ALL.len())), GLYPH_CELL],
        }
    }
}

/// Stages [`GLYPHS_KEY`]'s sheet once (Eden's own font: no client art).
#[allow(
    clippy::arithmetic_side_effects,
    clippy::indexing_slicing,
    clippy::cast_possible_truncation,
    clippy::cast_sign_loss,
    clippy::integer_division,
    reason = "texel maths inside the cells; coverage to a byte"
)]
pub fn stage_glyphs(res: &mut Resources) {
    if res.image(GLYPHS_KEY).is_some() || res.pixels(GLYPHS_KEY).is_some() {
        return;
    }
    let cell = GLYPH_CELL as usize;
    let width = cell * Glyph::ALL.len();
    let mut rgba = vec![0_u8; width * cell * 4];
    let mut fonts = fonts();
    for (n, glyph) in Glyph::ALL.into_iter().enumerate() {
        let ink = fit(&mut fonts, ICON_FAMILY, glyph.text(), GLYPH_INK);
        let [w, h] = ink.size;
        let (left, top) = (
            n * cell + (cell - w.min(cell)) / 2,
            (cell - h.min(cell)) / 2,
        );
        for y in 0..h.min(cell) {
            for x in 0..w.min(cell) {
                let at = ((top + y) * width + left + x) * 4;
                let a = (ink.cover[y * w + x].clamp(0.0, 1.0) * 255.0).round() as u8;
                rgba[at..at + 4].copy_from_slice(&[0xff, 0xff, 0xff, a]);
            }
        }
    }
    res.insert_image(UiImage {
        file_id: GLYPHS_KEY,
        width: side(width),
        height: GLYPH_CELL,
        rgba: Arc::from(rgba),
    });
}
/// A cell's side, texels (the client's icon cell).
const CELL: usize = 24;
/// State cells per icon: normal, highlighted, pressed, both.
const STATES: usize = 4;
/// The staged sheet's columns, the
/// four states and the same four with the flag row's placed glow
/// ([`glow`]; the state number plus [`GLOW`]); other symbols repeat.
/// Plus one disabled cell ([`DISABLED`]).
const COLUMNS: usize = STATES * 2 + 1;
/// Added to a state for its glowing cell ([`Symbol::cell`]).
pub const GLOW: u32 = 4;
/// The disabled cell's state ([`Symbol::cell`]): the normal tile greyed
/// (`grey`).
pub const DISABLED: u32 = 8;
/// The client sheet: its side, its icons, its cells per row.
const SOURCE_SIDE: u32 = 256;
const SOURCE_ICONS: usize = 18;
const SOURCE_PER_ROW: usize = 10;
/// The tile's side inside its cell: texels `0..TILE` each way are the
/// tile, the cell's last three columns and rows are empty.
const TILE: usize = 21;
/// The clean band's distance from the tile's edge, texels.
const BAND: usize = 3;
/// The symbol box's corner in the cell (each symbol fitted to the tile's
/// face): the face is texels
/// `BAND..=TILE − 1 − BAND` (15 a side, centre 10). Client symbols span
/// the whole tile: the symbol is
/// [`DRAWN`] texels a side, so its outline reaches the band as the client's
/// symbols do. One
/// texel bigger in every direction: `[2, 2]`, the box reaching into the
/// band.
const SYMBOL_AT: [usize; 2] = [2, 2];
/// The drawn symbol's side, texels: each glyph is rasterized at this size, its
/// ink's longer side this many texels, no resampling (see [`SYMBOL_AT`]).
const DRAWN: usize = 17;
/// The hero flag row's symbols keep their own box: [`ROW_DRAWN`] texels a side
/// at the old `[3, 3]`, i.e. [`ROW_INSET`] inside the [`DRAWN`] box.
const ROW_DRAWN: usize = 15;
#[allow(clippy::integer_division, reason = "DRAWN - ROW_DRAWN is even")]
const ROW_INSET: usize = (DRAWN - ROW_DRAWN) / 2;
/// The two fonts ([module docs](self)) and their families in [`fonts`].
const ICON_FONT: &[u8] = include_bytes!("../../../fonts/fa-solid-900.ttf");
const TEXT_FONT: &[u8] = include_bytes!("../../../fonts/SourceSansPro-Regular.ttf");
const ICON_FAMILY: &str = "eden-main-icons";
const TEXT_FAMILY: &str = "eden-main-letters";
/// The size, px, a glyph is first drawn at to measure its ink.
const MEASURE: f32 = 128.0;
/// Each retry while a glyph's ink is still over [`DRAWN`] draws it this much
/// smaller, at most [`FIT_TRIES`] times.
const SHRINK: f32 = 0.97;
const FIT_TRIES: usize = 8;
/// The band is smoothed over this many texels each way.
const SMOOTH: usize = 4;
/// Font Awesome's `flag`.
const FLAG: &str = "\u{f024}";
/// (one big flag with the client's
/// marks under its banner, as the compass's own flag buttons, the archive
/// 256681): the flag row's flag, texels a side, at the box's top-left.
const FLAG_SIDE: usize = 13;
/// The hero number's ink height, texels, at the box's bottom-right (the
/// client's numbers sit under the banner, right of the pole).
const NUMBER_SIDE: usize = 7;
/// Flag all's three dots (an A: one top-centre, two below left / right,
/// the client's party mark), each [`DOT`] texels a side: their top-left
/// corners in the box.
const DOTS: [[usize; 2]; 3] = [[11, 10], [9, 13], [13, 13]];
const DOT: usize = 2;
/// The flags' fills, top and bottom row, and their outline (after the client's
/// compass buttons, archive file 256681: flag all a dark green, the heroes' a
/// lighter yellowish green).
const FLAG_ALL_GREEN: [[f32; 3]; 2] = [[32.0, 156.0, 38.0], [8.0, 72.0, 12.0]];
const HERO_GREEN: [[f32; 3]; 2] = [[178.0, 226.0, 40.0], [110.0, 150.0, 4.0]];
const FLAG_DARK: [f32; 3] = [4.0, 8.0, 2.0];
/// The placed glow ([`glow`]): its colour, reach in texels and strength.
const GLOW_GREEN: [f32; 3] = [96.0, 255.0, 64.0];
/// The active clear's disc behind its white X ([`cancel_disc`]), as the
/// client's cancel (256681 cells 24–26: a red disc about 12 px across with a 7
/// px white X, red 205,34,34 in its middle, 155,28,27 at its edge): its fill at
/// the top and bottom, its diameter and the X's ink side, texels.
const CANCEL_RED: [[f32; 3]; 2] = [[220.0, 44.0, 40.0], [150.0, 24.0, 22.0]];
const CANCEL_DISC: f32 = 15.0;
const CANCEL_X_SIDE: usize = 9;
/// A disabled tile ([`grey`]): its colour pulled this far to its grey,
/// then darkened by [`DISABLED_DIM`].
const DISABLED_GREY: f32 = 0.85;
const DISABLED_DIM: f32 = 0.6;
const GLOW_RADIUS: usize = 4;
const GLOW_ALPHA: f32 = 1.0;
/// The marks (dots, numbers): white.
const MARK_WHITE: [[f32; 3]; 2] = [[255.0, 255.0, 255.0], [232.0, 232.0, 232.0]];
/// The compass frame art the flag row's tiles take their colours from
/// ([`ColourMap`]): the rose's bezel, its first layer.
const COMPASS_ART: u32 = eden_client::maps::compass::ROSE_LAYERS[0].file;
/// A texel counts (tile or compass art) from this alpha.
const OPAQUE: u8 = 128;

/// What a row's tile shows. The discriminant is the sheet's row.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum Symbol {
    /// The bare tile.
    #[default]
    Blank,
    /// `list`: Builds.
    List,
    /// `users`: Hero Builds, Account Inventory, Reroll.
    Users,
    /// `globe-europe`: Travel.
    Globe,
    /// `balance-scale`: Trade.
    Scale,
    /// `calendar-alt`: Daily Quests.
    Calendar,
    /// `cogs`: Settings.
    Cogs,
    /// `book`: Completion.
    Book,
    /// `birthday-cake`: Pcons.
    Cake,
    /// `keyboard`: Hotkeys.
    Keyboard,
    /// `clipboard`: Notepad.
    Clipboard,
    /// `bullseye`: Objectives.
    Bullseye,
    /// `bars`: Damage.
    Bars,
    /// `coins`: Drop Tracker.
    Coins,
    /// `copy`: Enemy Window.
    Copy,
    /// `shopping-cart`: Market.
    Cart,
    /// `feather-alt`: Material Prices.
    Feather,
    /// `eye`: the Observer windows.
    Eye,
    /// `people-arrows`: Party Search.
    People,
    /// `table`: Party Statistics.
    Table,
    /// `percentage`: the Health widget.
    Percent,
    /// `ruler`: the Distance widget.
    Ruler,
    /// `skull`: the Exploitable Corpses and Vanquish widgets.
    Skull,
    /// `clock`: the Clock widget.
    Clock,
    /// `stopwatch`: the Timer and Latency widgets.
    Stopwatch,
    /// `pray`: the Favor widget.
    Pray,
    /// `chart-bar`: the Title Tracker widget.
    Chart,
    /// `beer`: the Alcohol widget.
    Beer,
    /// "Se": the Server Info widget (no `Icon()`: its name's two letters).
    LettersSe,
    /// A dark green `flag` with three
    /// white dots under it, the hero flag row's flag all
    /// (`super::super::hero_flags`).
    FlagAll,
    /// `times`: the hero flag row's clear.
    Times,
    /// A lighter green `flag` with the hero's number "1".."7" under it: the
    /// hero flag row's heroes.
    Hero1,
    /// See [`Self::Hero1`].
    Hero2,
    /// See [`Self::Hero1`].
    Hero3,
    /// See [`Self::Hero1`].
    Hero4,
    /// See [`Self::Hero1`].
    Hero5,
    /// See [`Self::Hero1`].
    Hero6,
    /// See [`Self::Hero1`].
    Hero7,
    /// `crosshairs`: Target Info.
    Crosshairs,
    /// `box`: Packet Logger.
    Box,
    /// `info-circle`: Info.
    InfoCircle,
    /// `door-open`: Door Monitor.
    DoorOpen,
    /// `tachometer-alt`: Performance.
    Tachometer,
    /// `lock-open`: String Decoder.
    LockOpen,
    ///The
    /// mission map's Vanquish skull, a `skull` in the hero flag row's
    /// colours and size.
    SkullRow,
    /// `cloud-sun`: Day and Night.
    CloudSun,
}

impl Symbol {
    /// Every one, in sheet-row order.
    pub const ALL: [Self; 46] = [
        Self::Blank,
        Self::List,
        Self::Users,
        Self::Globe,
        Self::Scale,
        Self::Calendar,
        Self::Cogs,
        Self::Book,
        Self::Cake,
        Self::Keyboard,
        Self::Clipboard,
        Self::Bullseye,
        Self::Bars,
        Self::Coins,
        Self::Copy,
        Self::Cart,
        Self::Feather,
        Self::Eye,
        Self::People,
        Self::Table,
        Self::Percent,
        Self::Ruler,
        Self::Skull,
        Self::Clock,
        Self::Stopwatch,
        Self::Pray,
        Self::Chart,
        Self::Beer,
        Self::LettersSe,
        Self::FlagAll,
        Self::Times,
        Self::Hero1,
        Self::Hero2,
        Self::Hero3,
        Self::Hero4,
        Self::Hero5,
        Self::Hero6,
        Self::Hero7,
        Self::Crosshairs,
        Self::Box,
        Self::InfoCircle,
        Self::DoorOpen,
        Self::Tachometer,
        Self::LockOpen,
        Self::SkullRow,
        Self::CloudSun,
    ];

    /// Hero `n`'s number tile (1..=7); `None` past them.
    #[must_use]
    pub const fn hero(n: u8) -> Option<Self> {
        Some(match n {
            1 => Self::Hero1,
            2 => Self::Hero2,
            3 => Self::Hero3,
            4 => Self::Hero4,
            5 => Self::Hero5,
            6 => Self::Hero6,
            7 => Self::Hero7,
            _ => return None,
        })
    }

    /// What it is drawn from: the font family and the text (a Font Awesome
    /// code point, from GWToolbox's `IconsFontAwesome5.h`; a widget without
    /// an `Icon()` its name's first two letters, as GWToolbox's
    /// `ToolboxUIElement::DrawBreakoutButton`); none for the bare tile.
    fn glyph(self) -> Option<(&'static str, &'static str)> {
        let icon = match self {
            Self::Blank => return None,
            Self::LettersSe => return Some((TEXT_FAMILY, "Se")),
            // At [`FLAG_SIDE`], their marks over it ([`marks`]).
            Self::FlagAll
            | Self::Hero1
            | Self::Hero2
            | Self::Hero3
            | Self::Hero4
            | Self::Hero5
            | Self::Hero6
            | Self::Hero7 => FLAG,
            Self::Times => "\u{f00d}",
            Self::List => "\u{f03a}",
            Self::Users => "\u{f0c0}",
            Self::Globe => "\u{f7a2}",
            Self::Scale => "\u{f24e}",
            Self::Calendar => "\u{f073}",
            Self::Cogs => "\u{f085}",
            Self::Book => "\u{f02d}",
            Self::Cake => "\u{f1fd}",
            Self::Keyboard => "\u{f11c}",
            Self::Clipboard => "\u{f328}",
            Self::Bullseye => "\u{f140}",
            Self::Bars => "\u{f0c9}",
            Self::Coins => "\u{f51e}",
            Self::Copy => "\u{f0c5}",
            Self::Cart => "\u{f07a}",
            Self::Feather => "\u{f56b}",
            Self::Eye => "\u{f06e}",
            Self::People => "\u{e068}",
            Self::Table => "\u{f0ce}",
            Self::Percent => "\u{f541}",
            Self::Ruler => "\u{f545}",
            Self::Skull | Self::SkullRow => "\u{f54c}",
            Self::Clock => "\u{f017}",
            Self::Stopwatch => "\u{f2f2}",
            Self::Pray => "\u{f683}",
            Self::Chart => "\u{f080}",
            Self::Beer => "\u{f0fc}",
            Self::Crosshairs => "\u{f05b}",
            Self::Box => "\u{f466}",
            Self::InfoCircle => "\u{f05a}",
            Self::DoorOpen => "\u{f52b}",
            Self::Tachometer => "\u{f3fd}",
            Self::LockOpen => "\u{f3c1}",
            Self::CloudSun => "\u{f6c4}",
        };
        Some((ICON_FAMILY, icon))
    }

    /// A hero's number, drawn under its flag ([`marks`]).
    const fn number(self) -> Option<&'static str> {
        Some(match self {
            Self::Hero1 => "1",
            Self::Hero2 => "2",
            Self::Hero3 => "3",
            Self::Hero4 => "4",
            Self::Hero5 => "5",
            Self::Hero6 => "6",
            Self::Hero7 => "7",
            _ => return None,
        })
    }

    /// The hero flag row's tiles, which take the compass's colours
    /// ([`ColourMap`]).
    const fn on_compass_row(self) -> bool {
        matches!(self, Self::FlagAll | Self::Times | Self::SkullRow) || self.number().is_some()
    }

    /// The flag's fill, for the row's flags.
    const fn green(self) -> Option<[[f32; 3]; 2]> {
        match self {
            Self::FlagAll => Some(FLAG_ALL_GREEN),
            _ if self.number().is_some() => Some(HERO_GREEN),
            _ => None,
        }
    }

    /// The symbol's cell for `state` (0 normal, 1 highlighted, 2 pressed,
    /// 3 both; plus [`GLOW`] for the row flags' placed glow) in the staged
    /// sheet.
    #[must_use]
    pub fn cell(self, state: u32) -> ImageCell {
        let row = Self::ALL.iter().position(|&s| s == self).unwrap_or(0);
        let (states, rows) = (side(COLUMNS), side(Self::ALL.len()));
        ImageCell {
            index: side(row).saturating_mul(states).saturating_add(state),
            cell: [side(CELL); 2],
            sheet: [
                side(CELL).saturating_mul(states),
                side(CELL).saturating_mul(rows),
            ],
        }
    }
}

/// A small count as texels.
fn side(n: usize) -> u32 {
    u32::try_from(n).unwrap_or(u32::MAX)
}

/// One tile: `CELL × CELL` straight RGBA, row-major.
type Tile = Vec<[f32; 4]>;

/// The middle of `values` (the mean of the two middle ones of an even
/// count); 0 for none.
#[allow(clippy::integer_division, reason = "the middle index")]
fn median(values: &mut [f32]) -> f32 {
    values.sort_by(f32::total_cmp);
    let mid = values.len() / 2;
    match (values.get(mid), values.len() % 2) {
        (Some(&m), 1) => m,
        (Some(&m), _) => values
            .get(mid.wrapping_sub(1))
            .map_or(m, |&l| f32::midpoint(l, m)),
        (None, _) => 0.0,
    }
}

/// The client sheet's blank tile for `state` (module docs); `None` when the
/// sheet is not the client's `256 × 256` (a texture pack's of another size).
#[allow(
    clippy::arithmetic_side_effects,
    clippy::indexing_slicing,
    clippy::integer_division,
    reason = "cell maths inside the checked 256 x 256 sheet and the 24 x 24 tile"
)]
fn blank(sheet: &UiImage, state: usize) -> Option<Tile> {
    let width = usize::try_from(SOURCE_SIDE).ok()?;
    if [sheet.width, sheet.height] != [SOURCE_SIDE; 2] || sheet.rgba.len() != width * width * 4 {
        return None;
    }
    let texel = |icon: usize, x: usize, y: usize, k: usize| {
        let cell = icon * STATES + state;
        let (cx, cy) = (cell % SOURCE_PER_ROW * CELL, cell / SOURCE_PER_ROW * CELL);
        f32::from(sheet.rgba[((cy + y) * width + cx + x) * 4 + k])
    };
    // 1: the median tile.
    let mut tile: Tile = vec![[0.0; 4]; CELL * CELL];
    for (i, out) in tile.iter_mut().enumerate() {
        for (k, channel) in out.iter_mut().enumerate() {
            let mut samples: Vec<f32> = (0..SOURCE_ICONS)
                .map(|icon| texel(icon, i % CELL, i / CELL, k))
                .collect();
            *channel = median(&mut samples);
        }
    }
    // 2: the band's four sides, smoothed along their length.
    let far = TILE - 1 - BAND;
    let smooth = |at: &dyn Fn(usize) -> [f32; 4]| -> Vec<[f32; 4]> {
        (0..CELL)
            .map(|i| {
                if !(BAND..=far).contains(&i) {
                    return at(i);
                }
                let (lo, hi) = (i.saturating_sub(SMOOTH).max(BAND), (i + SMOOTH).min(far));
                std::array::from_fn(|k| {
                    let mut near: Vec<f32> = (lo..=hi).map(|j| at(j)[k]).collect();
                    median(&mut near)
                })
            })
            .collect()
    };
    let left = smooth(&|y| tile[y * CELL + BAND]);
    let right = smooth(&|y| tile[y * CELL + far]);
    let top = smooth(&|x| tile[BAND * CELL + x]);
    let bottom = smooth(&|x| tile[far * CELL + x]);
    let weight =
        |distance: usize| 1.0 / (f32::from(u8::try_from(distance).unwrap_or(u8::MAX)) + 0.5);
    for y in BAND..=far {
        for x in BAND..=far {
            let ends = [
                (weight(x - BAND), left[y]),
                (weight(far - x), right[y]),
                (weight(y - BAND), top[x]),
                (weight(far - y), bottom[x]),
            ];
            let total: f32 = ends.iter().map(|(w, _)| w).sum();
            tile[y * CELL + x] =
                std::array::from_fn(|k| ends.iter().map(|(w, c)| w * c[k]).sum::<f32>() / total);
        }
    }
    Some(tile)
}

/// A state's symbol colours: the fill at the symbol's top and bottom row,
/// and its outline and shadow.
#[derive(Clone, Copy, Debug)]
struct Tones {
    top: [f32; 3],
    bottom: [f32; 3],
    dark: [f32; 3],
}

/// A texel is part of a client symbol when its brightness is this far from
/// the blank's (0..=255).
const TONE_STEP: f32 = 24.0;
/// The fewest texels a colour is read from; with fewer the state keeps
/// [`FILL`] / [`DARK`].
const TONE_MIN: usize = 64;

// `a` to `b` by `t`: `lerp`, the shared helper.
use eden_client::lerp::lerp3 as mix;

/// A small texel count as a float.
fn unit(n: usize) -> f32 {
    f32::from(u8::try_from(n).unwrap_or(u8::MAX))
}

/// The value `quarters / 4` of the way up `values`; 0 for none.
#[allow(
    clippy::arithmetic_side_effects,
    clippy::integer_division,
    reason = "an index inside the list"
)]
fn quartile(values: &mut [f32], quarters: usize) -> f32 {
    values.sort_by(f32::total_cmp);
    let at = values.len().saturating_sub(1) * quarters / 4;
    values.get(at).copied().unwrap_or(0.0)
}

impl Tones {
    /// Eden's own numbers ([`FILL`] at the symbol's top and bottom row,
    /// [`DARK`]): for a sheet whose symbols cannot be told from its tiles.
    #[allow(
        clippy::arithmetic_side_effects,
        reason = "the symbol box's rows inside the 24 x 24 cell"
    )]
    fn fallback(state: usize) -> Self {
        let [top, bottom] = FILL.get(state).copied().unwrap_or_default();
        let row = |y: usize| mix(top, bottom, unit(y) / unit(CELL - 1));
        Self {
            top: row(SYMBOL_AT[1]),
            bottom: row(SYMBOL_AT[1] + DRAWN - 1),
            dark: DARK,
        }
    }

    /// (symbols adapt to the
    /// pack's colours too): `state`'s colours from the client sheet's own
    /// 18 symbols — the face texels that differ from the `blank` by
    /// [`TONE_STEP`], the lighter ones in the face's upper and lower half
    /// (their median, a channel at a time) the fill's top and bottom, the
    /// darker ones (their lower quartile) the outline.
    #[allow(
        clippy::arithmetic_side_effects,
        clippy::indexing_slicing,
        clippy::integer_division,
        reason = "cell maths inside the 256 x 256 sheet, texels read checked"
    )]
    fn of(sheet: &UiImage, blank: &Tile, state: usize) -> Self {
        let width = usize::try_from(SOURCE_SIDE).unwrap_or(0);
        let far = TILE - 1 - BAND;
        let light = |c: &[f32]| c.iter().take(3).sum::<f32>() / 3.0;
        // A list per channel: the lighter texels above and below, the darker.
        let mut lists: [[Vec<f32>; 3]; 3] = Default::default();
        for icon in 0..SOURCE_ICONS {
            let cell = icon * STATES + state;
            let (cx, cy) = (cell % SOURCE_PER_ROW * CELL, cell / SOURCE_PER_ROW * CELL);
            for (y, x) in (BAND..=far).flat_map(|y| (BAND..=far).map(move |x| (y, x))) {
                let at = ((cy + y) * width + cx + x) * 4;
                let (Some(px), Some(under)) = (sheet.rgba.get(at..at + 3), blank.get(y * CELL + x))
                else {
                    continue;
                };
                let px: Vec<f32> = px.iter().map(|&v| f32::from(v)).collect();
                let step = light(&px) - light(under);
                let which = if step > TONE_STEP {
                    usize::from(y * 2 > BAND + far)
                } else if step < -TONE_STEP {
                    2
                } else {
                    continue;
                };
                for (list, v) in lists[which].iter_mut().zip(px) {
                    list.push(v);
                }
            }
        }
        let own = Self::fallback(state);
        let mut read = |which: usize, quarters: usize, or: [f32; 3]| {
            let lists = &mut lists[which];
            if lists.iter().any(|l| l.len() < TONE_MIN) {
                return or;
            }
            let mut out = or;
            for (o, list) in out.iter_mut().zip(lists.iter_mut()) {
                *o = quartile(list, quarters);
            }
            out
        };
        Self {
            top: read(0, 2, own.top),
            bottom: read(1, 2, own.bottom),
            dark: read(2, 1, own.dark),
        }
    }
}

/// Eden's own fill at the tile's top and bottom, per state: cream, gold
/// when highlighted, dimmer when pressed (after the client's sheet).
/// [`Tones::of`] reads the sheet instead; these stand in when it cannot.
const FILL: [[[f32; 3]; 2]; STATES] = [
    [[245.0, 236.0, 210.0], [176.0, 158.0, 120.0]],
    [[255.0, 246.0, 176.0], [236.0, 184.0, 48.0]],
    [[205.0, 195.0, 170.0], [132.0, 116.0, 86.0]],
    [[240.0, 222.0, 150.0], [196.0, 150.0, 40.0]],
];
/// Eden's own outline and shadow colour (as [`FILL`]), and how strong each
/// is.
const DARK: [f32; 3] = [38.0, 28.0, 14.0];
const OUTLINE: f32 = 0.8;
const SHADOW: f32 = 0.6;
/// [`compose`]'s strengths: the outline, the shadow one texel down and
/// right, and one two texels down and right.
const SHADE: [f32; 3] = [OUTLINE, SHADOW, 0.0];
/// (hero numbers and flags drop
/// darker shadows): the flag row's flags and marks, a full one-texel
/// shadow and a second, softer one a texel further.
const ROW_SHADE: [f32; 3] = [0.9, 1.0, 0.7];

/// `mask`'s coverage (0..=1) at cell texel `(x, y)`: the [`DRAWN`]-texel
/// mask sits at [`SYMBOL_AT`], texel for texel; 0 outside it.
fn coverage(mask: &[f32], x: i32, y: i32) -> f32 {
    let local = |v: i32, corner: usize| {
        i64::from(v)
            .checked_sub(i64::try_from(corner).unwrap_or(0))
            .and_then(|d| usize::try_from(d).ok())
            .filter(|&m| m < DRAWN)
    };
    let [left, top] = SYMBOL_AT;
    match (local(x, left), local(y, top)) {
        (Some(mx), Some(my)) => my
            .checked_mul(DRAWN)
            .and_then(|row| mask.get(row.saturating_add(mx)))
            .copied()
            .unwrap_or(0.0),
        _ => 0.0,
    }
}

/// The two symbol fonts as epaint's rasterizer, its atlas alpha the plain
/// coverage (no transfer curve) and glyphs on whole texels.
fn fonts() -> Fonts {
    let mut definitions = FontDefinitions::empty();
    for (name, bytes) in [(ICON_FAMILY, ICON_FONT), (TEXT_FAMILY, TEXT_FONT)] {
        definitions
            .font_data
            .insert(name.to_owned(), Arc::new(FontData::from_static(bytes)));
        definitions
            .families
            .insert(FontFamily::Name(name.into()), vec![name.to_owned()]);
    }
    let options = TextOptions {
        color_transfer_function: FontColorTransferFunction::Off,
        subpixel_binning: false,
        ..TextOptions::default()
    };
    Fonts::new(options, definitions)
}

/// A rasterized text cut to its ink: its size, texels, and coverage
/// (0..=1), row-major.
struct Ink {
    size: [usize; 2],
    cover: Vec<f32>,
}

/// `text` in `family` at `size` px, each glyph's atlas bitmap placed where
/// epaint's tessellator puts it (`glyph.pos + uv_rect.offset`, rounded),
/// cut to the texels with any coverage.
#[allow(
    clippy::arithmetic_side_effects,
    clippy::indexing_slicing,
    clippy::cast_possible_truncation,
    clippy::cast_sign_loss,
    clippy::cast_possible_wrap,
    clippy::many_single_char_names,
    reason = "texel maths inside the atlas rects epaint returned and the canvas they size"
)]
fn ink(fonts: &mut Fonts, family: &str, text: &str, size: f32) -> Ink {
    let galley = fonts.with_pixels_per_point(1.0).layout_no_wrap(
        text.to_owned(),
        FontId::new(size, FontFamily::Name(family.into())),
        Color32::WHITE,
    );
    let atlas = fonts.texture_atlas().image();
    // Each glyph: its corner on the canvas and its atlas rect.
    let patches: Vec<([i32; 2], [usize; 2], [usize; 2])> = galley
        .rows
        .iter()
        .flat_map(|row| row.glyphs.iter())
        .filter(|glyph| !glyph.uv_rect.is_nothing())
        .map(|glyph| {
            let at = glyph.pos + glyph.uv_rect.offset;
            (
                [at.x.round() as i32, at.y.round() as i32],
                glyph.uv_rect.min.map(usize::from),
                glyph.uv_rect.max.map(usize::from),
            )
        })
        .collect();
    let low = |k: usize| patches.iter().map(|p| p.0[k]).min().unwrap_or(0);
    let high = |k: usize| {
        patches
            .iter()
            .map(|p| p.0[k] + (p.2[k] - p.1[k]) as i32)
            .max()
            .unwrap_or(0)
    };
    let corner = [low(0), low(1)];
    let [w, h] = [0, 1].map(|k| (high(k) - corner[k]).max(0) as usize);
    let mut canvas = vec![0.0_f32; w * h];
    for (at, min, max) in &patches {
        for v in min[1]..max[1] {
            for u in min[0]..max[0] {
                let x = (at[0] - corner[0]) as usize + u - min[0];
                let y = (at[1] - corner[1]) as usize + v - min[1];
                let a = atlas
                    .pixels()
                    .get(v * atlas.resolution()[0] + u)
                    .map_or(0.0, |p| f32::from(p.a()) / 255.0);
                let c = &mut canvas[y * w + x];
                *c = (*c + a).min(1.0);
            }
        }
    }
    // Cut to the ink.
    let inked = |x: usize, y: usize| canvas[y * w + x] > 0.0;
    let cols: Vec<usize> = (0..w).filter(|&x| (0..h).any(|y| inked(x, y))).collect();
    let rows: Vec<usize> = (0..h).filter(|&y| (0..w).any(|x| inked(x, y))).collect();
    let (Some(&x0), Some(&x1), Some(&y0), Some(&y1)) =
        (cols.first(), cols.last(), rows.first(), rows.last())
    else {
        return Ink {
            size: [0, 0],
            cover: Vec::new(),
        };
    };
    let size = [x1 - x0 + 1, y1 - y0 + 1];
    let cover = (y0..=y1)
        .flat_map(|y| (x0..=x1).map(move |x| (x, y)))
        .map(|(x, y)| canvas[y * w + x])
        .collect();
    Ink { size, cover }
}

/// `symbol`'s coverage, [`DRAWN`] texels a side, row-major: drawn at the
/// size that makes its ink's longer side [`DRAWN`] texels (measured at
/// [`MEASURE`], then [`SHRINK`]ing while a texel over), centred; none for
/// the bare tile.
#[allow(
    clippy::arithmetic_side_effects,
    clippy::indexing_slicing,
    clippy::integer_division,
    reason = "the ink is at most DRAWN a side when placed; texels outside the box are skipped"
)]
fn draw(fonts: &mut Fonts, symbol: Symbol) -> Option<Vec<f32>> {
    let (family, text) = symbol.glyph()?;
    let mut mask = vec![0.0; DRAWN * DRAWN];
    if symbol.green().is_some() {
        let flag = fit(fonts, family, text, FLAG_SIDE);
        stamp(&mut mask, &flag, [ROW_INSET, ROW_INSET]);
        return Some(mask);
    }
    let side = if symbol == Symbol::Times {
        CANCEL_X_SIDE
    } else if symbol.on_compass_row() {
        ROW_DRAWN
    } else {
        DRAWN
    };
    let drawn = fit(fonts, family, text, side);
    let [w, h] = drawn.size;
    let at = [DRAWN.saturating_sub(w) / 2, DRAWN.saturating_sub(h) / 2];
    stamp(&mut mask, &drawn, at);
    Some(mask)
}

/// The white marks over a row flag ([`DRAWN`]-texel mask): flag all's
/// three [`DOTS`], a hero's number at the box's bottom-right
/// ([`NUMBER_SIDE`] texels of ink); none for the other symbols.
#[allow(
    clippy::arithmetic_side_effects,
    clippy::indexing_slicing,
    reason = "the dots inside the 17-texel box"
)]
fn marks(fonts: &mut Fonts, symbol: Symbol) -> Option<Vec<f32>> {
    let mut mask = vec![0.0; DRAWN * DRAWN];
    if symbol == Symbol::FlagAll {
        for [x, y] in DOTS.map(|[x, y]| [x + ROW_INSET, y + ROW_INSET]) {
            for (dy, dx) in (0..DOT).flat_map(|dy| (0..DOT).map(move |dx| (dy, dx))) {
                mask[(y + dy) * DRAWN + x + dx] = 1.0;
            }
        }
        return Some(mask);
    }
    let number = fit(fonts, TEXT_FAMILY, symbol.number()?, NUMBER_SIDE);
    let [w, h] = number.size;
    stamp(
        &mut mask,
        &number,
        [
            (ROW_INSET + ROW_DRAWN).saturating_sub(w),
            (ROW_INSET + ROW_DRAWN).saturating_sub(h),
        ],
    );
    Some(mask)
}

/// (the compass art's colour
/// scheme on the tiles): per-channel histogram matching — each channel's
/// value goes to the compass art's value at the same rank (CDF) — built
/// from the normal state's blank tile and the rose bezel's opaque texels,
/// and applied to every state, so the states keep their order of
/// brightness. Chosen over a mean / spread (Reinhard) transfer because it
/// carries the bezel's whole tone curve (its dark rim and bright edge), not
/// two moments; it is monotone, so the tile's shading keeps its shape.
struct ColourMap {
    lut: [[f32; 256]; 3],
}

impl ColourMap {
    /// The map from `tile`'s colours to `art`'s; `None` when either has no
    /// opaque texel.
    #[allow(
        clippy::cast_possible_truncation,
        clippy::cast_sign_loss,
        clippy::cast_precision_loss,
        clippy::indexing_slicing,
        reason = "byte-valued channels and ranks inside the lists; k < 3 < 4"
    )]
    fn new(tile: &Tile, art: &UiImage) -> Option<Self> {
        let mut lut = [[0.0; 256]; 3];
        for (k, out) in lut.iter_mut().enumerate() {
            let mut from: Vec<f32> = tile
                .iter()
                .filter(|t| t[3] >= f32::from(OPAQUE))
                .map(|t| t[k])
                .collect();
            let mut to: Vec<f32> = art
                .rgba
                .as_chunks::<4>()
                .0
                .iter()
                .filter(|p| p[3] >= OPAQUE)
                .filter_map(|p| p.get(k).map(|&v| f32::from(v)))
                .collect();
            if from.is_empty() || to.is_empty() {
                return None;
            }
            from.sort_by(f32::total_cmp);
            to.sort_by(f32::total_cmp);
            let last = to.len().saturating_sub(1) as f32;
            for (v, o) in out.iter_mut().enumerate() {
                let below = from.partition_point(|&f| f <= v as f32);
                let rank = below as f32 / from.len() as f32;
                *o = to
                    .get((rank * last).round() as usize)
                    .copied()
                    .unwrap_or(0.0);
            }
        }
        Some(Self { lut })
    }

    /// One colour through the map.
    #[allow(
        clippy::cast_possible_truncation,
        clippy::cast_sign_loss,
        clippy::indexing_slicing,
        reason = "a channel rounded and clamped to a byte; k < 3"
    )]
    fn rgb(&self, c: [f32; 3]) -> [f32; 3] {
        std::array::from_fn(|k| {
            let v = c[k].round().clamp(0.0, 255.0) as usize;
            self.lut[k].get(v).copied().unwrap_or(c[k])
        })
    }

    /// A tile through the map, its alpha kept.
    fn tile(&self, tile: &Tile) -> Tile {
        tile.iter()
            .map(|t| {
                let [r, g, b] = self.rgb([t[0], t[1], t[2]]);
                [r, g, b, t[3]]
            })
            .collect()
    }
}

/// `text` drawn at the size that makes its ink's longer side `side` texels
/// (measured at [`MEASURE`], then [`SHRINK`]ing while a texel over).
#[allow(clippy::similar_names, reason = "side (texels) and size (font px)")]
fn fit(fonts: &mut Fonts, family: &str, text: &str, side: usize) -> Ink {
    let measured = ink(fonts, family, text, MEASURE);
    let longest = |ink: &Ink| ink.size[0].max(ink.size[1]);
    let mut size = MEASURE * unit(side) / unit(longest(&measured).max(1)).max(1.0);
    let mut drawn = ink(fonts, family, text, size);
    for _ in 0..FIT_TRIES {
        if longest(&drawn) <= side {
            break;
        }
        size *= SHRINK;
        drawn = ink(fonts, family, text, size);
    }
    drawn
}

/// `ink` onto the [`DRAWN`]-texel `mask` with its corner at `at`, the
/// greater coverage kept; texels past the box are skipped.
#[allow(
    clippy::arithmetic_side_effects,
    clippy::indexing_slicing,
    reason = "the loops stop at the box's and the ink's sides"
)]
fn stamp(mask: &mut [f32], ink: &Ink, at: [usize; 2]) {
    let [w, h] = ink.size;
    let [left, top] = at;
    for y in 0..h.min(DRAWN.saturating_sub(top)) {
        for x in 0..w.min(DRAWN.saturating_sub(left)) {
            let m = &mut mask[(top + y) * DRAWN + left + x];
            *m = m.max(ink.cover[y * w + x]);
        }
    }
}

/// `mask` ([`draw`]) on `tile` for `state`: its coverage filled top to bottom with
/// `tones`' fill, a one-texel outline of their dark around it and a shadow
/// one (and two) texels down and right, `shade` their strengths ([`SHADE`]),
/// as the client's symbols sit on their tiles; a pressed state's symbol is
/// one texel down and right.
#[allow(
    clippy::arithmetic_side_effects,
    clippy::integer_division,
    reason = "texel offsets inside the 24 x 24 cell"
)]
fn compose(
    tile: &Tile,
    mask: Option<&[f32]>,
    state: usize,
    tones: &Tones,
    shade: [f32; 3],
) -> Tile {
    let Some(mask) = mask else {
        return tile.clone();
    };
    let pressed = i32::from(state >= 2);
    let cover = |x: i32, y: i32| coverage(mask, x - pressed, y - pressed);
    let mut out = tile.clone();
    for (i, texel) in out.iter_mut().enumerate() {
        let x = i32::try_from(i % CELL).unwrap_or(0);
        let y = i32::try_from(i / CELL).unwrap_or(0);
        let own = cover(x, y);
        let mut around: f32 = 0.0;
        for (dx, dy) in (-1..=1).flat_map(|dy| (-1..=1).map(move |dx| (dx, dy))) {
            around = around.max(cover(x + dx, y + dy));
        }
        let [outline, near, far] = shade;
        let dark = (around * outline)
            .max(cover(x - 1, y - 1) * near)
            .max(cover(x - 2, y - 2) * far)
            * (1.0 - own);
        // The fill runs from the symbol's top row to its bottom row.
        let down = (f32::from(u8::try_from(y).unwrap_or(0)) - unit(SYMBOL_AT[1])) / unit(DRAWN - 1);
        let fill = mix(tones.top, tones.bottom, down.clamp(0.0, 1.0));
        for ((channel, fill), shade) in texel.iter_mut().zip(fill).zip(tones.dark) {
            let under = *channel * (1.0 - dark) + shade * dark;
            *channel = under * (1.0 - own) + fill * own;
        }
    }
    out
}

/// The sheet from the client's icon sheet: one row per [`Symbol`], its four
/// state cells across.
#[allow(
    clippy::arithmetic_side_effects,
    clippy::indexing_slicing,
    clippy::integer_division,
    reason = "cell maths inside the sheet this function sizes"
)]
fn sheet(source: &UiImage, compass: Option<&UiImage>) -> Option<UiImage> {
    let blanks: Vec<Tile> = (0..STATES)
        .map(|state| blank(source, state))
        .collect::<Option<_>>()?;
    let map = compass.and_then(|art| ColourMap::new(&blanks[0], art));
    let compass_blanks: Vec<Tile> = match &map {
        Some(map) => blanks.iter().map(|t| map.tile(t)).collect(),
        None => blanks.clone(),
    };
    let (width, height) = (CELL * COLUMNS, CELL * Symbol::ALL.len());
    let mut rgba = vec![0_u8; width * height * 4];
    let tones: Vec<Tones> = blanks
        .iter()
        .enumerate()
        .map(|(state, tile)| Tones::of(source, tile, state))
        .collect();
    let mut fonts = fonts();
    for (row, symbol) in Symbol::ALL.into_iter().enumerate() {
        let mask = draw(&mut fonts, symbol);
        let marks = marks(&mut fonts, symbol);
        let row_blanks = if symbol.on_compass_row() {
            &compass_blanks
        } else {
            &blanks
        };
        for ((state, tile), tones) in row_blanks.iter().enumerate().zip(&tones) {
            let tones = match (symbol.green(), &map) {
                (Some([top, bottom]), _) => Tones {
                    top,
                    bottom,
                    dark: FLAG_DARK,
                },
                (None, Some(map)) if symbol.on_compass_row() => Tones {
                    top: map.rgb(tones.top),
                    bottom: map.rgb(tones.bottom),
                    dark: map.rgb(tones.dark),
                },
                _ => *tones,
            };
            let white = Tones {
                top: MARK_WHITE[0],
                bottom: MARK_WHITE[1],
                dark: FLAG_DARK,
            };
            let shade = if symbol.green().is_some() {
                ROW_SHADE
            } else {
                SHADE
            };
            // Glow, then the flag's shadow and fill, then its marks; the
            // active clear: its red disc, then a white X.
            let (glowing, glow_tones) = match (&mask, symbol.green()) {
                (Some(m), Some(_)) => (glow(tile, m, state, GLOW_GREEN), tones),
                _ if symbol == Symbol::Times => (cancel_disc(tile, state), white),
                _ => (tile.clone(), tones),
            };
            for (column, under, tones) in [
                (state, tile, &tones),
                (state + STATES, &glowing, &glow_tones),
            ] {
                let tile = compose(under, mask.as_deref(), state, tones, shade);
                let tile = match &marks {
                    Some(m) => compose(&tile, Some(m), state, &white, ROW_SHADE),
                    None => tile,
                };
                if column == 0 {
                    put(&mut rgba, width, STATES * 2, row, &grey(&tile));
                }
                put(&mut rgba, width, column, row, &tile);
            }
        }
    }
    Some(UiImage {
        file_id: SHEET_KEY,
        width: side(width),
        height: side(height),
        rgba: Arc::from(rgba),
    })
}

/// `tile` with the active clear's red disc
/// ([`CANCEL_RED`], [`CANCEL_DISC`] across, its edge anti-aliased) centred
/// on the row's symbol box; a pressed state's disc moves with its X.
#[allow(
    clippy::arithmetic_side_effects,
    clippy::integer_division,
    reason = "texel offsets inside the 24 x 24 cell"
)]
fn cancel_disc(tile: &Tile, state: usize) -> Tile {
    let pressed = unit(usize::from(state >= 2));
    let centre = unit(SYMBOL_AT[0] + ROW_INSET) + unit(ROW_DRAWN) * 0.5 + pressed;
    let radius = CANCEL_DISC * 0.5;
    let mut out = tile.clone();
    for (i, texel) in out.iter_mut().enumerate() {
        let (x, y) = (unit(i % CELL) + 0.5, unit(i / CELL) + 0.5);
        let d = ((x - centre).powi(2) + (y - centre).powi(2)).sqrt();
        let a = (radius - d + 0.5).clamp(0.0, 1.0);
        let down = ((y - centre) / CANCEL_DISC + 0.5).clamp(0.0, 1.0);
        let red = mix(CANCEL_RED[0], CANCEL_RED[1], down);
        for (channel, c) in texel.iter_mut().zip(red) {
            *channel = *channel * (1.0 - a) + c * a;
        }
    }
    out
}

/// `tile` greyed: each texel pulled [`DISABLED_GREY`] of the way to its
/// grey and darkened by [`DISABLED_DIM`], its alpha kept.
fn grey(tile: &Tile) -> Tile {
    tile.iter()
        .map(|t| {
            let g = (t[0] + t[1] + t[2]) / 3.0;
            let c = |v: f32| (v + (g - v) * DISABLED_GREY) * DISABLED_DIM;
            [c(t[0]), c(t[1]), c(t[2]), t[3]]
        })
        .collect()
}

/// `tile` into the sheet's cell at `column`, `row`.
#[allow(
    clippy::arithmetic_side_effects,
    clippy::indexing_slicing,
    clippy::integer_division,
    reason = "cell maths inside the sheet `sheet` sized"
)]
fn put(rgba: &mut [u8], width: usize, column: usize, row: usize, tile: &Tile) {
    for (i, texel) in tile.iter().enumerate() {
        let (x, y) = (column * CELL + i % CELL, row * CELL + i / CELL);
        let at = (y * width + x) * 4;
        for (k, &value) in texel.iter().enumerate() {
            #[allow(
                clippy::cast_possible_truncation,
                clippy::cast_sign_loss,
                reason = "a channel, rounded and clamped to a byte"
            )]
            let byte = value.round().clamp(0.0, 255.0) as u8;
            rgba[at + k] = byte;
        }
    }
}

/// (a green fluorescent glow around
/// the flag while it is placed, as the client's placed button, 256681's
/// row 2): `mask`'s coverage spread [`GLOW_RADIUS`] texels, fading out, in
/// [`GLOW_GREEN`] over `tile`; the flag's shadow and fill go on top
/// ([`compose`]). A pressed state's glow moves with its symbol.
#[allow(
    clippy::arithmetic_side_effects,
    clippy::integer_division,
    reason = "texel offsets inside the 24 x 24 cell"
)]
fn glow(tile: &Tile, mask: &[f32], state: usize, colour: [f32; 3]) -> Tile {
    let pressed = i32::from(state >= 2);
    let reach = i32::try_from(GLOW_RADIUS).unwrap_or(0);
    let mut out = tile.clone();
    for (i, texel) in out.iter_mut().enumerate() {
        let x = i32::try_from(i % CELL).unwrap_or(0) - pressed;
        let y = i32::try_from(i / CELL).unwrap_or(0) - pressed;
        let mut g: f32 = 0.0;
        for dy in -reach..=reach {
            for dx in -reach..=reach {
                let d = f32::from(u8::try_from(dx * dx + dy * dy).unwrap_or(u8::MAX)).sqrt();
                let fade = (1.0 - d / (unit(GLOW_RADIUS) + 1.0)).max(0.0);
                g = g.max(coverage(mask, x + dx, y + dy) * fade);
            }
        }
        let a = g * GLOW_ALPHA;
        for (channel, c) in texel.iter_mut().zip(colour) {
            *channel = *channel * (1.0 - a) + c * a;
        }
    }
    out
}

/// Stages the sheet when it is not there yet (the client's sheet read and
/// composed once); a no-op without the client's art.
pub fn stage(res: &mut Resources) {
    if res.image(SHEET_KEY).is_some() || res.pixels(SHEET_KEY).is_some() {
        return;
    }
    let compass = res.pixels(COMPASS_ART);
    if let Some(made) = res
        .pixels(ICON_ART)
        .and_then(|source| sheet(&source, compass.as_deref()))
    {
        res.insert_image(made);
    }
}

/// `rgba` bytes as texels.
fn texels(rgba: &[u8]) -> Vec<[f32; 4]> {
    rgba.as_chunks::<4>()
        .0
        .iter()
        .map(|p| p.map(f32::from))
        .collect()
}

/// The Toolbox caption's collapse button art, staged
/// under [`EXPANDER_KEY`]: the group header's expander sheet (`expand`, 32 x
/// 32, 16 x 16 cells `open · 2 + hovered`) with each column's colours
/// matched to the caption's close box (`title`, `TITLE_BUTTONS`: cell 0
/// normal, 1 hovered) by `ToneMap`. Its dash and shading keep their
/// shape. A no-op without the client's art.
pub fn stage_expander(res: &mut Resources, expand: u32, title: u32) {
    if res.image(EXPANDER_KEY).is_some() || res.pixels(EXPANDER_KEY).is_some() {
        return;
    }
    let (Some(source), Some(close)) = (res.pixels(expand), res.pixels(title)) else {
        return;
    };
    if let Some(made) = recolour_expander(&source, &close) {
        res.insert_image(made);
    }
}

/// [`stage_expander`]'s picture: column `c` of `source` mapped to cell `c`
/// of `close`'s 16-texel row.
#[allow(
    clippy::arithmetic_side_effects,
    clippy::cast_possible_truncation,
    clippy::cast_sign_loss,
    clippy::indexing_slicing,
    clippy::integer_division,
    reason = "cell maths inside the two sheets, checked against their sizes; bytes rounded and clamped"
)]
fn recolour_expander(source: &UiImage, close: &UiImage) -> Option<UiImage> {
    const SIDE: usize = 16;
    let (w, h) = (source.width as usize, source.height as usize);
    let cw = close.width as usize;
    if w < 2 * SIDE || h < 2 * SIDE || cw < 2 * SIDE || (close.height as usize) < SIDE {
        return None;
    }
    let reference = texels(&close.rgba);
    let column = |list: &[[f32; 4]], stride: usize, x0: usize, rows: usize| -> Vec<[f32; 4]> {
        (0..rows)
            .flat_map(|y| (x0..x0 + SIDE).map(move |x| y * stride + x))
            .filter_map(|i| list.get(i).copied())
            .collect()
    };
    let mut rgba = source.rgba.to_vec();
    for c in 0..2 {
        let map = ToneMap::new(&column(&reference, cw, c * SIDE, SIDE))?;
        for y in 0..2 * SIDE {
            for x in c * SIDE..(c + 1) * SIDE {
                let i = (y * w + x) * 4;
                let Some(px) = rgba.get_mut(i..i + 3) else {
                    continue;
                };
                let rgb = map.colour(luma([f32::from(px[0]), f32::from(px[1]), f32::from(px[2])]));
                for (o, v) in px.iter_mut().zip(rgb) {
                    *o = v.round().clamp(0.0, 255.0) as u8;
                }
            }
        }
    }
    Some(UiImage {
        file_id: EXPANDER_KEY,
        width: source.width,
        height: source.height,
        rgba: Arc::from(rgba),
    })
}

/// Rec. 601 luma of a colour, 0..=255.
fn luma([r, g, b]: [f32; 3]) -> f32 {
    0.299f32.mul_add(r, 0.587f32.mul_add(g, 0.114 * b))
}

/// A reference's colour by brightness. Its opaque
/// texels sorted by luma; a brightness `l` takes the mean colour of the
/// texels whose luma is nearest `l`. Chosen over [`ColourMap`]'s
/// per-channel matching, which fringes a blue source mapped to an olive
/// one (each channel's ranks fall on different texels): one brightness
/// axis keeps the source's shading and takes the reference's hues.
struct ToneMap {
    /// `(luma, rgb)`, sorted by luma.
    texels: Vec<(f32, [f32; 3])>,
}

impl ToneMap {
    /// Texels averaged either side of the nearest.
    const SPREAD: usize = 3;

    /// `None` without an opaque texel.
    fn new(reference: &[[f32; 4]]) -> Option<Self> {
        let mut texels: Vec<(f32, [f32; 3])> = reference
            .iter()
            .filter(|t| t[3] >= f32::from(OPAQUE))
            .map(|&[r, g, b, _]| (luma([r, g, b]), [r, g, b]))
            .collect();
        if texels.is_empty() {
            return None;
        }
        texels.sort_by(|a, b| a.0.total_cmp(&b.0));
        Some(Self { texels })
    }

    /// The reference's colour at brightness `l`.
    #[allow(clippy::cast_precision_loss, reason = "a handful of texels")]
    fn colour(&self, l: f32) -> [f32; 3] {
        let at = self.texels.partition_point(|t| t.0 < l);
        let lo = at.saturating_sub(Self::SPREAD);
        let hi = at.saturating_add(Self::SPREAD).min(self.texels.len());
        let near = self.texels.get(lo..hi).unwrap_or_default();
        let n = near.len().max(1) as f32;
        let mean = near.iter().fold([0.0; 3], |mut sum, t| {
            for (s, v) in sum.iter_mut().zip(t.1) {
                *s += v / n;
            }
            sum
        });
        // Keep the source's brightness, the reference's hue.
        let scale = if luma(mean) > 0.0 {
            l / luma(mean)
        } else {
            1.0
        };
        mean.map(|v| v * scale)
    }
}
