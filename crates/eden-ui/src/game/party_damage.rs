//! GWToolbox's party damage meter (`PartyDamage::Draw`): one bar per party
//! member — the damage dealt against the party's best, the recent damage as
//! a strip along its bottom, the value and its share of the party's.
//! **OURS**: an Eden feature taken from GWToolbox; shown from the Options
//! (`EdenPref::DamageWindow`, hidden by default as GWToolbox's widgets). The
//! rules are `eden_client::party_damage`'s; the host feeds the rows.
//!
//! | Here | GWToolbox (`origin/dev` `090f4ef59`, `Widgets/PartyDamage.cpp`) |
//! |---|---|
//! | [`BACKGROUND`], [`DAMAGE`], [`RECENT`] | `Settings::color_background` `ARGB(76,0,0,0)`, `color_damage` `ARGB(76,0,0,0)`, `color_recent` `ARGB(205,102,153,230)` (`PartyDamage.h`) |
//! | a row | `:747`–`:790`: the background, the damage bar (`damage / max`), the recent strip 6 px high at the bottom (`recent / max_recent`), the value (`FormatValueString`) at the left and `"%.1f %%"` at the middle |
//! | bars from the right | `Settings::bars_left = true` (`DrawGradientBar` `:653`: the fill grows from the right edge) |
//! | [`DamageStyle`] | `Draw` `:651`–`:790` at `4a71cd0e8`: `bars_left`, `show_damage` (the value, share and recent strip), `show_healing` (the recent healing strip 6 px at the top, the healing value at the middle, or at the left with its share when damage is hidden, in `color_healing`), `show_dps` (`"%d/s"` at three quarters), the four colours |
//!
//! As GWToolbox (`PartyDamage : SnapsToPartyWindow`,
//! a `ToolboxWidget`: `NoTitleBar`, no close button, `WindowBg` 0;
//! `Draw` 685-706 at `d67747b9b`), it is a column snapped beside the party
//! window's health bars ([`DamageWindow::snap`]): `width` wide, left of the
//! party window, or right of it where the left has no room; a row per bar,
//! at the bar's height; no names; nothing without the party window.
//!
//! "Party window offset" and "Show on top of
//! health bars" ([`Snap`], `Draw` 685-699).
//!
//! Eden's divergences: flat colours (no ±20 gradient).
//!
//! Source: layout from GWToolbox++ `PartyDamage.{h,cpp}` (`origin/dev`
//! `090f4ef59`).

use eden_client::eden_text::EdenText;

use super::alcohol::plain;
use super::text::{self, LabelText, LayoutFlags, TextRequest};
use super::widgets::window_frame::Window;
use super::{
    Control, DrawList, FrameEvent, FrameId, FrameSpec, FrameView, Notify, Rect, Resources,
    TextSource, Tree, Unit, skin,
};

/// The frame name.
pub const FRAME_NAME: &str = "EdenPartyDamage";
/// The window's style word: the salvage dialog's (a close box).
pub const WINDOW_STYLE: u32 = super::salvage::WINDOW_STYLE;
/// The rows fill the client area.
const FILL: u32 = super::layout::frame_flags::LEFT
    | super::layout::frame_flags::RIGHT
    | super::layout::frame_flags::TOP
    | super::layout::frame_flags::BOTTOM;
/// The recent strip's height (`damage_bottom_right.y - 6`).
const STRIP: Unit = 6.0;
/// The value's left inset (`ItemSpacing.x`, `ImGui`'s default 8).
const INSET: Unit = 8.0;
/// `color_background`, `ARGB(76, 0, 0, 0)`, as RGBA.
pub const BACKGROUND: [u8; 4] = [0, 0, 0, 76];
/// `color_damage`, `ARGB(76, 0, 0, 0)`.
pub const DAMAGE: [u8; 4] = [0, 0, 0, 76];
/// `color_recent`, `ARGB(205, 102, 153, 230)`.
pub const RECENT: [u8; 4] = [102, 153, 230, 205];
/// `color_healing`, `ARGB(205, 102, 230, 102)`.
pub const HEALING: [u8; 4] = [102, 230, 102, 205];
/// The text colour, white.
const TEXT: [u8; 4] = [0xff; 4];

/// One member's row.
#[derive(Clone, Debug, PartialEq)]
pub struct DamageRow {
    /// `damage / max` over the party.
    pub part: f32,
    /// `recent / max_recent`.
    pub recent: f32,
    /// The value text (`FormatValueString`), empty with no damage.
    pub value: String,
    /// The share text (`"%.1f %%"`), empty with no damage.
    pub share: String,
    /// `recent_healing / max_recent_healing`.
    pub heal_recent: f32,
    /// The healing text (`FormatValueString`), empty with none.
    pub heal_value: String,
    /// The healing share (`"%.1f %%"`), empty with none.
    pub heal_share: String,
    /// The damage per second (`"%d/s"`), empty with no damage.
    pub dps: String,
}

/// What the rows show and in which colours (GWToolbox's
/// `PartyDamage::Settings`, read live).
#[derive(Clone, Copy, Debug, PartialEq)]
#[allow(clippy::struct_excessive_bools, reason = "independent control states")]
pub struct DamageStyle {
    /// `color_background`, `color_damage`, `color_recent`, `color_healing`,
    /// RGBA.
    pub colours: [[u8; 4]; 4],
    /// `bars_left`: the bars grow from the right edge (on), else the left.
    pub bars_left: bool,
    /// `show_damage`.
    pub show_damage: bool,
    /// `show_healing`.
    pub show_healing: bool,
    /// `show_dps`.
    pub show_dps: bool,
    /// `show_condition_dps`.
    pub show_condition_dps: bool,
}

impl Default for DamageStyle {
    /// GWToolbox's defaults (`PartyDamage.h` `Settings`).
    fn default() -> Self {
        Self {
            colours: [BACKGROUND, DAMAGE, RECENT, HEALING],
            bars_left: true,
            show_damage: true,
            show_healing: false,
            show_dps: false,
            show_condition_dps: false,
        }
    }
}

/// The rows' frame.
#[derive(Debug, Default)]
struct RowsFrame {
    rows: Vec<DamageRow>,
    /// The four conditions' damage per
    /// second (bleeding, poison, disease, burning) and the line's height
    /// above the rows (0: none).
    conditions: [u32; 4],
    condition_h: Unit,
    /// The condition lines `condition_h` holds, and
    /// the lines the last draw needed (its marks wrapped to the column's
    /// width): [`DamageWindow::snap`] makes room for them.
    condition_rows: usize,
    condition_need: std::cell::Cell<usize>,
    /// Each row's band `[top, height]` in the frame,
    /// the party window's bar's ([`DamageWindow::snap`]); `None` for a row
    /// with no bar.
    bands: Vec<Option<[Unit; 2]>>,
    style: DamageStyle,
    generation: u32,
    /// The row the last press was on ([`DamageWindow::clicked_row`]).
    clicked: Option<usize>,
}

/// A fill by `part` growing from `r`'s right edge (`bars_left`), else its
/// left (`DrawGradientBar`).
fn fill(r: Rect, part: f32, bars_left: bool) -> Rect {
    let w = r.w * part.clamp(0.0, 1.0);
    let x = if bars_left { r.right() - w } else { r.x };
    Rect::new(x, r.y, w, r.h)
}

/// `Draw` 716-731's order and colours:
/// bleeding (red), burning (orange), poison (green), disease (purple), by
/// [`eden_client::party_damage::conditions::RATES`] index.
const CONDITION_ORDER: [(usize, [u8; 4]); 4] = [
    (0, [200, 50, 50, 255]),
    (3, [255, 120, 0, 255]),
    (1, [120, 200, 80, 255]),
    (2, [200, 100, 200, 255]),
];
/// The gap after a condition's mark and after its number (`SameLine`'s 8).
const CONDITION_GAP: Unit = 8.0;
/// The condition line's height over the text's line (`+ 6.0f`).
const CONDITION_PAD: Unit = 6.0;

/// `text`'s width in the rows' style.
fn text_width(res: &mut Resources, view: &FrameView<'_>, text: &str) -> Unit {
    use super::measure::{Measure, text_size};
    let m = Measure::line(text::DEFAULT_STYLE).effects(text::effect::SHADOW);
    text_size(res, view.scale, &plain(text), &[], m)[0]
}

impl RowsFrame {
    /// `Draw` 716-731: along the top, each condition with damage, a mark in
    /// its colour then `"%d/s"` (a square mark stands for GWToolbox's Font
    /// Awesome drop / fire / skull icons).
    fn draw_conditions(&self, out: &mut DrawList, res: &mut Resources, view: &FrameView<'_>) {
        let r = view.rect;
        let rows = self.condition_rows.max(1);
        #[allow(clippy::cast_precision_loss, reason = "a few lines")]
        let h = self.condition_h / rows as Unit;
        let mark = (h * 0.5).round();
        let shown: Vec<(u32, [u8; 4], Unit)> = CONDITION_ORDER
            .iter()
            .filter_map(|&(c, colour)| {
                let dps = self.conditions.get(c).copied().filter(|&d| d > 0)?;
                Some((dps, colour, text_width(res, view, &format!("{dps}/s"))))
            })
            .collect();
        // A condition past the column's right goes to the next line (an
        // `ImGui` window clips it; Eden's widget clips nothing).
        let mut x = r.x;
        let mut top = r.y;
        let mut need = 1_usize;
        for (dps, colour, w) in shown {
            if x > r.x && x + mark + CONDITION_GAP * 0.5 + w > r.right() {
                x = r.x;
                top += h;
                need = need.saturating_add(1);
            }
            let y = top + (h - mark) * 0.5;
            skin::solid(out, Rect::new(x, y, mark, mark), view.scale, colour);
            x += mark + CONDITION_GAP * 0.5;
            let text = format!("{dps}/s");
            let at = Rect::new(x, top, w + CONDITION_GAP, h);
            Self::text(
                out,
                res,
                view,
                &plain(&text),
                at,
                (0, TEXT),
                self.generation,
            );
            x += w + CONDITION_GAP;
        }
        self.condition_need.set(need);
    }

    /// Row `i`'s band `[top, height]` in the frame: its bar's.
    fn band(&self, i: usize) -> Option<[Unit; 2]> {
        self.bands.get(i).copied().flatten()
    }

    #[allow(clippy::too_many_arguments, reason = "one line's inputs")]
    fn text(
        out: &mut DrawList,
        res: &mut Resources,
        view: &FrameView<'_>,
        rich: &eden_client::ui_art::RichText,
        rect: Rect,
        (flags, colour): (u32, [u8; 4]),
        generation: u32,
    ) {
        let req = TextRequest {
            text: rich,
            rect,
            style: text::DEFAULT_STYLE,
            extra_effects: text::effect::SHADOW,
            colour: Some(colour),
            flags: LayoutFlags(flags | LayoutFlags::NO_WRAP | LayoutFlags::V_CENTRE),
            hovered_anchor: None,
            slots: &[],
            frame: view.id,
            generation,
        };
        let clip = text::client_clip(view).intersect(view.scale.to_device(rect));
        out.with_clip(clip, |l| {
            let _ = text::text(l, res, &req, view.scale);
        });
    }
}

impl Control for RowsFrame {
    fn kind(&self) -> &'static str {
        "eden_party_damage"
    }

    /// Not clipped (GWToolbox's `ImGui`
    /// window clips): the condition line wraps to
    /// the column's width, and a column narrower than one condition shows it
    /// whole; each row's text is clipped to its own bar.
    fn clips_self(&self) -> bool {
        false
    }

    fn draw(&self, view: &FrameView<'_>, out: &mut DrawList, res: &mut Resources) {
        let (strip, inset) = (STRIP, INSET);
        let r = view.rect;
        if self.condition_h > 0.0 {
            self.draw_conditions(out, res, view);
        }
        for (i, row) in self.rows.iter().enumerate() {
            let Some([top, row_h]) = self.band(i) else {
                continue;
            };
            let y = r.y + top;
            let bar = Rect::new(r.x, y, r.w, row_h);
            let st = self.style;
            let [background, damage, recent, healing] = st.colours;
            skin::solid(out, bar, view.scale, background);
            skin::solid(out, fill(bar, row.part, st.bars_left), view.scale, damage);
            if st.show_damage && row.recent > 0.0 {
                let s = Rect::new(bar.x, bar.bottom() - strip, bar.w, strip);
                skin::solid(out, fill(s, row.recent, st.bars_left), view.scale, recent);
            }
            if st.show_healing && row.heal_recent > 0.0 {
                let s = Rect::new(bar.x, bar.y, bar.w, strip);
                let f = fill(s, row.heal_recent, st.bars_left);
                skin::solid(out, f, view.scale, healing);
            }
            let g = self.generation;
            let left = Rect::new(bar.x + inset, y, bar.w / 2.0 - inset, row_h);
            let middle = Rect::new(bar.x + bar.w / 2.0, y, bar.w / 2.0, row_h);
            let mut put = |text: &str, at: Rect, colour: [u8; 4]| {
                if !text.is_empty() {
                    Self::text(out, res, view, &plain(text), at, (0, colour), g);
                }
            };
            if st.show_damage {
                put(&row.value, left, TEXT);
                if !st.show_healing && !row.value.is_empty() {
                    put(&row.share, middle, TEXT);
                }
                if st.show_dps && !row.value.is_empty() {
                    let at = Rect::new(bar.x + bar.w * 0.75, y, bar.w / 4.0, row_h);
                    put(&row.dps, at, TEXT);
                }
            }
            if st.show_healing {
                put(
                    &row.heal_value,
                    if st.show_damage { middle } else { left },
                    healing,
                );
                if !st.show_damage && !row.heal_value.is_empty() {
                    put(&row.heal_share, middle, healing);
                }
            }
        }
    }

    /// A press on a row (`IsMouseClicked` in its rect,
    /// `PartyDamage::Draw` 796) activates the rows, the row kept.
    fn event(&mut self, view: &FrameView<'_>, ev: FrameEvent) -> Option<Notify> {
        let FrameEvent::Press([_, y]) = ev else {
            return None;
        };
        let row = (0..self.rows.len()).find(|&i| {
            self.band(i)
                .is_some_and(|[top, h]| (top..top + h).contains(&y))
        })?;
        self.clicked = Some(row);
        Some(Notify::Activated(view.id))
    }
}

/// Where the column goes beside the bars.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Snap {
    /// `Settings::width`, units.
    pub width: Unit,
    /// `user_offset`, units (negative: from the right).
    pub offset: Unit,
    /// `overlay_party_window`: over the bars, inside the party window.
    pub overlay: bool,
}

impl Snap {
    /// `Draw` 685-699: the column's left for `bars`' bounds.
    #[must_use]
    pub fn x(&self, bars: Rect) -> Unit {
        let off = self.offset.abs();
        if self.overlay {
            if self.offset < 0.0 {
                bars.right() - off - self.width
            } else {
                bars.x + off
            }
        } else {
            let left = bars.x - off - self.width;
            if left < 0.0 || self.offset < 0.0 {
                bars.right() + off
            } else {
                left
            }
        }
    }
}

/// The open window.
#[derive(Debug)]
pub struct DamageWindow {
    /// The window.
    pub window: FrameId,
    rows: FrameId,
}

impl DamageWindow {
    /// Opens it, hidden until [`Self::snap`] places it beside the party
    /// window's bars.
    #[must_use]
    pub fn open(tree: &mut Tree, rows: &[DamageRow], bar_px: f32) -> Self {
        let rect = Rect::new(0.0, 0.0, bar_px, 1.0);
        let mut chrome = Window::new(
            LabelText::eden(EdenText::DamageTitle),
            TextSource::Runtime,
            WINDOW_STYLE,
            [0; 4],
        );
        // A widget (`NoTitleBar`, no close button,
        // `WindowBg` 0): no chrome, and locked (GWToolbox's widgets start
        // `lock_move = lock_size`), so no caption or grips.
        chrome.set_bare(true);
        let spec = FrameSpec::new(rect, Box::new(chrome));
        let root = tree.root();
        let window = tree.add(root, spec);
        tree.set_identity(window, None, Some(FRAME_NAME));
        tree.set_content_inset(window, [0.0; 4]);
        tree.set_visible(window, false);
        let frame = tree.add_anchored(
            window,
            FrameSpec::new(rect, Box::new(RowsFrame::default())),
            FILL,
        );
        let out = Self {
            window,
            rows: frame,
        };
        out.update(tree, rows);
        out
    }

    /// `SnapsToPartyWindow` and `Draw` 685-706: the
    /// column beside the party window's `bars` (one per row, in the rows'
    /// order; `None` for a member without one), `snap.width` wide, placed
    /// by [`Snap::x`]; as high as the bars. No bar: hidden.
    pub fn snap(&self, tree: &mut Tree, bars: &[Option<Rect>], snap: Snap) {
        let width = snap.width;
        // The condition line's room above
        // the rows (`cond_h`).
        let line = super::form::Form::at(tree.scale()).line_h + CONDITION_PAD;
        let rows = tree
            .control_mut::<RowsFrame>(self.rows)
            .filter(|f| f.style.show_condition_dps)
            .map_or(0, |f| f.condition_need.get().max(1));
        #[allow(clippy::cast_precision_loss, reason = "a few lines")]
        let cond_h = line * rows as Unit;
        let shown: Vec<Rect> = bars.iter().flatten().copied().collect();
        let (Some(first), true) = (shown.first(), width > 0.0) else {
            tree.set_visible(self.window, false);
            return;
        };
        let bounds = shown.iter().fold(*first, |b, r| {
            let (x, y) = (b.x.min(r.x), b.y.min(r.y));
            Rect::new(
                x,
                y,
                b.right().max(r.right()) - x,
                b.bottom().max(r.bottom()) - y,
            )
        });
        let x = snap.x(bounds);
        let rect = Rect::new(x, bounds.y - cond_h, width, bounds.h + cond_h);
        if tree.rect(self.window) != Some(rect) {
            tree.set_rect(self.window, rect);
        }
        tree.set_visible(self.window, true);
        let bands: Vec<Option<[Unit; 2]>> = bars
            .iter()
            .map(|b| b.map(|r| [r.y - bounds.y + cond_h, r.h]))
            .collect();
        if let Some(f) = tree.control_mut::<RowsFrame>(self.rows)
            && (f.bands != bands || f.condition_rows != rows)
        {
            f.bands = bands;
            f.condition_h = cond_h;
            f.condition_rows = rows;
            f.generation = f.generation.wrapping_add(1);
        }
    }

    /// The conditions' damage per second
    /// (`eden_client::party_damage::conditions::Conditions::dps`).
    pub fn set_conditions(&self, tree: &mut Tree, dps: [u32; 4]) {
        if let Some(f) = tree.control_mut::<RowsFrame>(self.rows)
            && f.conditions != dps
        {
            f.conditions = dps;
            f.generation = f.generation.wrapping_add(1);
        }
    }

    /// Re-projects `rows`.
    pub fn update(&self, tree: &mut Tree, rows: &[DamageRow]) {
        if let Some(f) = tree.control_mut::<RowsFrame>(self.rows)
            && f.rows != rows
        {
            f.rows = rows.to_vec();
            f.generation = f.generation.wrapping_add(1);
        }
    }

    /// Whether the column takes the mouse. **OURS**: GWToolbox's
    /// `GetWinFlags()` never adds `NoInputs`, so its column catches every
    /// click; Eden's passes clicks to the world (the widgets start locked)
    /// unless Ctrl+click printing (`print_by_click`) needs them.
    pub fn set_clickable(&self, tree: &mut Tree, clickable: bool) {
        tree.set_mouse_enabled(self.window, clickable);
        tree.set_mouse_enabled(self.rows, clickable);
    }

    /// What the rows show (read live).
    pub fn set_style(&self, tree: &mut Tree, style: DamageStyle) {
        if let Some(f) = tree.control_mut::<RowsFrame>(self.rows) {
            f.style = style;
        }
    }

    /// What the rows show (tests).
    #[must_use]
    pub fn style(&self, tree: &mut Tree) -> Option<DamageStyle> {
        tree.control_mut::<RowsFrame>(self.rows).map(|f| f.style)
    }

    /// The rows it shows (tests).
    #[must_use]
    pub fn rows(&self, tree: &mut Tree) -> Vec<DamageRow> {
        tree.control_mut::<RowsFrame>(self.rows)
            .map_or_default(|f| f.rows.clone())
    }

    /// The row `n` (a press on the rows) was on, taken.
    pub fn clicked_row(&self, tree: &mut Tree, n: Notify) -> Option<usize> {
        if !matches!(n, Notify::Activated(id) if id == self.rows) {
            return None;
        }
        tree.control_mut::<RowsFrame>(self.rows)?.clicked.take()
    }

    /// Closes it.
    pub fn close(self, tree: &mut Tree) {
        tree.remove(self.window);
    }
}

#[cfg(test)]
mod snap_tests {
    #![allow(clippy::unwrap_used, reason = "test fixtures")]

    use super::*;

    /// Catches the column not beside the party window's bars (left, or right
    /// without room), not as high as them, a row not at its bar, a title or
    /// close box drawn, or a column shown without bars.
    #[test]
    fn party_damage_snaps_beside_the_party_bars() {
        let mut t = crate::game::test_support::tree([1280, 800]);
        let w = DamageWindow::open(&mut t, &[], 100.0);
        assert!(!t.visible(w.window), "no bars yet");
        let bars = [
            Some(Rect::new(300.0, 200.0, 180.0, 18.0)),
            None,
            Some(Rect::new(300.0, 240.0, 180.0, 18.0)),
        ];
        let snap = |offset, overlay| Snap {
            width: 100.0,
            offset,
            overlay,
        };
        w.snap(&mut t, &bars, snap(0.0, false));
        assert!(t.visible(w.window));
        assert_eq!(t.rect(w.window), Some(Rect::new(200.0, 200.0, 100.0, 58.0)));
        assert_eq!(t.rect(w.rows), Some(Rect::new(0.0, 0.0, 100.0, 58.0)));
        let f = t.control_mut::<RowsFrame>(w.rows).unwrap();
        assert_eq!(f.bands, [Some([0.0, 18.0]), None, Some([40.0, 18.0])]);
        assert!(t.window_chrome_mut(w.window).unwrap().bare(), "no chrome");
        assert!(t.nonclient(w.window).is_none(), "no caption, no grips");
        // No room at the left: at the right.
        let near = [Some(Rect::new(50.0, 200.0, 180.0, 18.0))];
        w.snap(&mut t, &near, snap(0.0, false));
        assert_eq!(t.rect(w.window).map(|r| r.x), Some(230.0));
        w.snap(&mut t, &[], snap(0.0, false));
        assert!(!t.visible(w.window));
    }

    /// Catches "Show Condition DPS" on leaving no room above the rows
    /// (`cond_h`), or the rows moving off their bars.
    #[test]
    fn party_damage_condition_line_sits_above_the_rows() {
        let mut t = crate::game::test_support::tree([1280, 800]);
        let w = DamageWindow::open(&mut t, &[], 100.0);
        w.set_style(
            &mut t,
            DamageStyle {
                show_condition_dps: true,
                ..DamageStyle::default()
            },
        );
        w.set_conditions(&mut t, [12, 0, 0, 21]);
        let bars = [Some(Rect::new(300.0, 200.0, 180.0, 18.0))];
        w.snap(
            &mut t,
            &bars,
            Snap {
                width: 100.0,
                offset: 0.0,
                overlay: false,
            },
        );
        let cond_h = crate::game::form::Form::at(t.scale()).line_h + CONDITION_PAD;
        let r = t.rect(w.window).unwrap();
        assert!(
            (r.y - (200.0 - cond_h)).abs() < 0.01 && (r.h - (18.0 + cond_h)).abs() < 0.01,
            "{r:?}"
        );
        let f = t.control_mut::<RowsFrame>(w.rows).unwrap();
        assert_eq!(f.bands, [Some([cond_h, 18.0])], "the row still at its bar");
        assert_eq!(f.conditions, [12, 0, 0, 21]);
        // A draw that wrapped the line to two lines
        // gets the room for both at the next snap.
        f.condition_need.set(2);
        w.snap(
            &mut t,
            &bars,
            Snap {
                width: 100.0,
                offset: 0.0,
                overlay: false,
            },
        );
        let r = t.rect(w.window).unwrap();
        assert!((r.h - (18.0 + 2.0 * cond_h)).abs() < 0.01, "{r:?}");
    }

    /// Catches the offset or "Show on top of health bars" placing the column
    /// otherwise than `Draw` 685-699.
    #[test]
    fn party_damage_offset_and_overlay_place_as_gwtoolbox() {
        let bars = Rect::new(300.0, 200.0, 180.0, 40.0);
        let at = |offset, overlay| {
            Snap {
                width: 100.0,
                offset,
                overlay,
            }
            .x(bars)
        };
        assert_eq!(at(0.0, false), 200.0, "left of the bars");
        assert_eq!(at(20.0, false), 180.0, "further left");
        assert_eq!(at(-20.0, false), 500.0, "negative: right of the bars");
        assert_eq!(
            at(250.0, false),
            730.0,
            "no room at the left: right, offset kept"
        );
        assert_eq!(at(10.0, true), 310.0, "over the bars, from their left");
        assert_eq!(at(-10.0, true), 370.0, "over the bars, from their right");
    }
}
