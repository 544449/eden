//! Page tabs ([`Tab`], art 134721 / 134722) and the strip's
//! cells ([`tab_cells`]).

use super::button::{ButtonState, TAB_LABEL_FLAGS, draw_label, label_request};
use crate::game::skin;
use crate::game::text::{self, LabelText, TextRequest};
use crate::game::{
    Blend, Control, DrawList, FrameEvent, FrameId, FrameView, Notify, Rect, Resources, TextSource,
    UiScale, Unit,
};

/// Page tab, checked.
pub const TAB_CHECKED: u32 = 134_721;
/// Page tab, not checked.
pub const TAB_UNCHECKED: u32 = 134_722;

/// The tab label rect inside a tab rect (top-down frame units).
///
/// The client border is `{16, 4, 16, 12}` when checked and `{16, 2, 16, 14}`
/// when not, y-up `{left, bottom, right, top}`: the unchecked label sits 2
/// units lower.
pub fn tab_label_rect(rect: Rect, checked: bool) -> Rect {
    let (bottom, top) = if checked { (4.0, 12.0) } else { (2.0, 14.0) };
    Rect {
        x: rect.x + 16.0,
        y: rect.y + top,
        w: rect.w - 32.0,
        h: rect.h - top - bottom,
    }
}

/// A page tab. Clicking an unchecked tab checks it
/// and notifies [`Notify::CheckedOn`]. Unchecking the siblings is the
/// parent's job, as it is for the client's radio buttons.
#[derive(Debug)]
pub struct Tab {
    label: LabelText,
    source: TextSource,
    checked: bool,
    state: ButtonState,
}

impl Tab {
    /// A tab with an authored label or a client string.
    pub fn new(label: impl Into<LabelText>, source: TextSource, checked: bool) -> Self {
        Self {
            label: label.into(),
            source,
            checked,
            state: ButtonState::default(),
        }
    }

    /// Whether it is the selected tab.
    pub fn checked(&self) -> bool {
        self.checked
    }

    /// Selects or deselects it.
    pub fn set_checked(&mut self, checked: bool) {
        self.checked = checked;
    }

    /// Shows the client string `key` (the label's slot kept while it is
    /// the same key).
    pub fn set_label_key(&mut self, key: eden_client::ui_strings::StringKey) {
        match &mut self.label {
            LabelText::Client(slot) if slot.key() == key => {}
            label => label.set_client(key),
        }
    }

    /// Its native width: the label's
    /// width plus the client border's two sides ([`tab_label_rect`]); `None`
    /// while the label's string is pending.
    pub fn native_width(
        &self,
        res: &mut Resources,
        scale: &UiScale,
        frame: FrameId,
    ) -> Option<Unit> {
        let (now, generation) = self.label.resolve(res)?;
        let req = TextRequest {
            generation,
            extra_effects: super::button::label_effects(&self.label),
            ..label_request(now.rich(), frame, Rect::default(), true)
        };
        Some(text::measure(res, &req, scale)[0] + 2.0 * TAB_SIDE)
    }
}

/// The tab cells across `strip` (the page's size,
/// one row): each tab at `min(native, cap)` from the left, gap 0. The cap
/// starts unbounded; while the capped widths overflow the strip it drops to
/// the widest width still under it, and to `strip / n` once that is the
/// larger — so the widest tabs shrink first and the narrow keep their size
/// (`tab_cap`). Without every native width yet: `n` equal cells.
#[must_use]
pub fn tab_cells(strip: Rect, n: usize, widths: Option<&[Unit]>) -> Vec<Rect> {
    let count = u16::try_from(n).map_or(1.0, f32::from).max(1.0);
    let widths = widths.filter(|w| w.len() == n);
    let cap = widths.map(|w| tab_cap(w, strip.w));
    let mut x = strip.x;
    (0..n)
        .map(|i| {
            let w = widths
                .and_then(|w| w.get(i).copied())
                .zip(cap)
                .map_or(strip.w / count, |(w, cap)| w.min(cap));
            let cell = Rect::new(x, strip.y, w, strip.h);
            x += w;
            cell
        })
        .collect()
}

/// [`tab_cells`]' cap for native `widths` in `avail`:
/// `sum(min(w, cap)) <= avail` ends the loop; else `below` = the widest `w <
/// cap`, and `cap = avail / n` if `below` is under that, else `below`.
fn tab_cap(widths: &[Unit], avail: Unit) -> Unit {
    let n = u16::try_from(widths.len()).map_or(1.0, f32::from).max(1.0);
    let mut cap = Unit::INFINITY;
    loop {
        let sum: Unit = widths.iter().map(|w| w.min(cap)).sum();
        if sum <= avail {
            return cap;
        }
        let below = widths
            .iter()
            .copied()
            .filter(|&w| w < cap)
            .fold(0.0, Unit::max);
        let share = avail / n;
        if below < share {
            return share;
        }
        cap = below;
    }
}

/// The tab's client border on the left and on the right.
pub const TAB_SIDE: Unit = 16.0;

impl Control for Tab {
    fn kind(&self) -> &'static str {
        "tab"
    }

    fn text_source(&self) -> TextSource {
        self.source
    }

    fn draw(&self, view: &FrameView<'_>, out: &mut DrawList, res: &mut Resources) {
        // The same rect for both states. An unselected tab looks shorter only
        // because 134722's own top rows are clear.
        let art = if self.checked {
            TAB_CHECKED
        } else {
            TAB_UNCHECKED
        };
        skin::nine_slice(out, res, art, view.rect, view.scale, [255; 4], Blend::Alpha);
        // The label: soft shadow, white, or 0xffa0a0a0 when disabled.
        let rect = tab_label_rect(view.rect, self.checked);
        draw_label(out, res, view, &self.label, rect, TAB_LABEL_FLAGS);
    }

    fn event(&mut self, view: &FrameView<'_>, ev: FrameEvent) -> Option<Notify> {
        if !self.state.on(ev, view.enabled) {
            return None;
        }
        if self.checked {
            Some(Notify::Activated(view.id))
        } else {
            self.checked = true;
            Some(Notify::CheckedOn(view.id))
        }
    }
}
