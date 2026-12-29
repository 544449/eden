//! GWToolbox's Reroll window (`Windows/RerollWindow.cpp` `Draw`
//! 546–629, sorted at 573, `origin/dev` `090f4ef59`): the account's characters as buttons
//! in two columns, sorted by name, the current one disabled; a click asks
//! the host for that character ([`RerollWindow::on_notify`]). Without a
//! character list it says where to get one.
//!
//! The names are the roster's (`CharacterName`), drawn by [`CardName`] as
//! the glyph call's argument, never bound, as the character select draws
//! them. The host only sees a roster index.
//!
//! GWToolbox's three check boxes (`Draw`
//! 561-563, "Travel to same location after rerolling", "Re-join your party
//! after rerolling", "Return to original character on fail") are in the
//! window under the hint, above the buttons, with a character list only
//! (`EdenPref::RerollTravelBack` / `RerollRejoinParty` /
//! `RerollReturnOnFail`; GWToolbox's settings panel has none of them, so no
//! Options rows). **OURS**: no profession icon nor covenant sprite on the buttons; no
//! excluded-names list. The window's place is Eden's (GWToolbox's first-use
//! width 300, centred).
//!
//! Source: layout and behaviour from GWToolbox++ (MIT).

use std::sync::Arc;

use eden_client::PregameCharacters;
use eden_client::ui_art::{Break, RichText, RunContent, RunStyle, TextRun};
use eden_client::ui_strings::StringKey;

use super::form::Form;
use super::layout::frame_flags;
use super::strings::TextSlot;
use super::text::{self, LabelText, LayoutFlags, SlotValue, TextRequest, effect};
use super::tree::spec::Nonclient;
use super::widgets::button::{Button, ButtonSkin, LABEL_COLOUR, LABEL_DISABLED};
use super::widgets::label::Label;
use super::widgets::window_frame::{Window, client_border, style};
use super::{
    Control, DrawList, FrameId, FrameSpec, FrameView, Notify, Rect, Resources, TextSource, Tree,
    Unit,
};

/// GWToolbox's first-use width (`SetNextWindowSize(ImVec2(300, 0))`).
pub const WIDTH: Unit = 300.0;
/// The gap between rows and columns (the shared form's).
const GAP: Unit = super::form::ROW_GAP;
///Button rows step by their drawn
/// bodies (`super::form::BUTTON_STACK_GAP`).
const BUTTON_GAP: Unit = super::form::BUTTON_STACK_GAP;
/// The hint's lines (it wraps at the window's width).
const HINT_LINES: Unit = 2.0;
/// The space above the hint, under the caption (**OURS**).
const TOP_PAD: Unit = 8.0;
/// A captioned, closable window.
pub const WINDOW_STYLE: u32 = style::CAPTION | style::BUTTON_AREA | style::resizable([true, true]);
/// The window's top-left (**OURS**).
const ORIGIN: [Unit; 2] = [440.0, 180.0];
/// The window's identity.
pub const IDENTITY: &str = "QolReroll";

/// A roster card's name over its button (mouse-disabled: the button takes
/// the click), centred, greyed with the button.
#[derive(Debug)]
pub struct CardName {
    roster: Arc<PregameCharacters>,
    slot: usize,
    line: RichText,
}

impl CardName {
    fn new(roster: Arc<PregameCharacters>, slot: usize) -> Self {
        Self {
            roster,
            slot,
            line: RichText {
                runs: vec![TextRun {
                    content: RunContent::Slot(0),
                    style: RunStyle::default(),
                    break_before: Break::None,
                    indent: 0,
                    bullet: false,
                }],
                anchors: Vec::new(),
            },
        }
    }

    /// The roster index it names.
    #[must_use]
    pub const fn slot(&self) -> usize {
        self.slot
    }
}

impl Control for CardName {
    fn kind(&self) -> &'static str {
        "reroll_name"
    }

    fn text_source(&self) -> TextSource {
        TextSource::Runtime
    }

    fn draw(&self, view: &FrameView<'_>, out: &mut DrawList, res: &mut Resources) {
        let Some(card) = self.roster.characters().get(self.slot) else {
            return;
        };
        let slots = [SlotValue::Glyphs(card.name.as_str_for_glyph())];
        let req = TextRequest {
            text: &self.line,
            rect: view.rect,
            style: u32::MAX,
            extra_effects: effect::SOFT_SHADOW,
            colour: Some(if view.enabled {
                LABEL_COLOUR
            } else {
                LABEL_DISABLED
            }),
            flags: LayoutFlags(
                LayoutFlags::H_CENTRE | LayoutFlags::V_CENTRE | LayoutFlags::NO_WRAP,
            ),
            hovered_anchor: None,
            slots: &slots,
            frame: view.id,
            generation: 0,
        };
        text::frame_text(out, res, &req, view);
    }
}

/// The open window.
#[derive(Debug)]
pub struct RerollWindow {
    /// The window frame.
    pub window: FrameId,
    /// The character buttons and the roster index each plays, in the drawn
    /// order (sorted by name).
    buttons: Vec<(FrameId, usize)>,
    /// Each button's name frame.
    names: Vec<FrameId>,
    /// The hint's text (measured by
    /// [`Self::fit_hint`]).
    hint: StringKey,
    /// The three check boxes ([`SWITCHES`]), with a
    /// character list.
    checks: Vec<FrameId>,
}

/// The window's check boxes' labels, in `Draw`'s
/// order (561-563); [`RerollWindow::switched`] names them by this index.
pub const SWITCHES: [eden_client::eden_text::EdenText; 3] = [
    eden_client::eden_text::EdenText::OptionsRerollTravelBack,
    eden_client::eden_text::EdenText::OptionsRerollRejoinParty,
    eden_client::eden_text::EdenText::OptionsRerollReturnOnFail,
];

/// The roster's indices sorted by name (`std::ranges::sort` on
/// `wstring_view`: an ordinal compare, `CharacterName::sorts_at_or_before`).
#[must_use]
pub fn name_order(roster: &PregameCharacters) -> Vec<usize> {
    let mut order: Vec<_> = roster
        .characters()
        .iter()
        .map(|card| &card.name)
        .enumerate()
        .collect();
    order.sort_by(
        |&(_, a), &(_, b)| match (a.sorts_at_or_before(b), b.sorts_at_or_before(a)) {
            (true, true) => std::cmp::Ordering::Equal,
            (true, false) => std::cmp::Ordering::Less,
            _ => std::cmp::Ordering::Greater,
        },
    );
    order.into_iter().map(|(i, _)| i).collect()
}

impl RerollWindow {
    /// Opens it: `title`; with `roster` (the account's characters and the
    /// one playing) the `hint` and one button per character, the playing
    /// one disabled; without, the `no_characters` line only.
    #[allow(clippy::too_many_lines, reason = "one window's parts, in order")]
    pub fn open(
        tree: &mut Tree,
        title: &str,
        [hint, no_characters]: [StringKey; 2],
        roster: Option<(Arc<PregameCharacters>, Option<usize>)>,
        switches: [bool; 3],
    ) -> Self {
        // The buttons are form rows, the hint two of
        // the form's lines (`super::form`).
        let form = Form::at(tree.scale());
        let (bh, line_h) = (form.row_h, (HINT_LINES * form.line_h).ceil());
        let half = (WIDTH - GAP) * 0.5;
        let order = roster.as_ref().map_or_default(|(r, _)| name_order(r));
        let rows = order.len().div_ceil(2);
        #[allow(clippy::cast_precision_loss, reason = "a handful of rows")]
        let grid_h = if rows == 0 {
            0.0
        } else {
            rows as Unit * (bh + BUTTON_GAP) - BUTTON_GAP
        };
        // The boxes under the hint (a list only).
        let check_pitch = form.check_pitch(1);
        #[allow(clippy::cast_precision_loss, reason = "three boxes")]
        let checks_h = if roster.is_some() {
            check_pitch * SWITCHES.len() as Unit
        } else {
            0.0
        };
        let top = TOP_PAD + line_h + GAP + checks_h;
        let content = [WIDTH, top + grid_h];
        let [left, top_border, right, bottom] = client_border(WINDOW_STYLE);
        let rect = Rect::new(
            ORIGIN[0],
            ORIGIN[1],
            content[0] + left + right,
            content[1] + top_border + bottom,
        );
        let chrome = Window::new(
            RichText::from_text(title),
            TextSource::Runtime,
            WINDOW_STYLE,
            [0; 4],
        )
        .named("reroll_window");
        // **OURS**: sized by its grips as GWToolbox's
        // `ImGui` window is; the two columns share the width (`relayout`).
        let window = super::widgets::window_frame::add_window(
            tree,
            rect,
            Box::new(chrome),
            Nonclient::new(
                Rect::new(0.0, 0.0, 0.0, top_border),
                super::window_styles::WindowKind::Toolbox,
                [MIN_W + left + right, content[1] + top_border + bottom],
            ),
            None,
            IDENTITY,
        );
        let line = if roster.is_some() {
            hint
        } else {
            no_characters
        };
        let label = Label::new(
            LabelText::Client(TextSlot::new(line)),
            TextSource::Runtime,
            u32::MAX,
            effect::SOFT_SHADOW,
            LayoutFlags(LayoutFlags::V_CENTRE),
        );
        let hint_frame = tree.add_anchored(
            window,
            FrameSpec::new(Rect::new(0.0, TOP_PAD, WIDTH, line_h), Box::new(label)),
            ANCHOR | frame_flags::RIGHT,
        );
        tree.set_mouse_enabled(hint_frame, false);
        let mut checks = Vec::new();
        if roster.is_some() {
            let box_h = form.check_h(1);
            for (i, (&label, on)) in SWITCHES.iter().zip(switches).enumerate() {
                #[allow(clippy::cast_precision_loss, reason = "three boxes")]
                let y = TOP_PAD + line_h + GAP + check_pitch * i as Unit;
                let b = super::widgets::check_box::CheckBox::new(
                    LabelText::eden(label),
                    TextSource::Runtime,
                    on,
                );
                checks.push(tree.add_anchored(
                    window,
                    FrameSpec::new(Rect::new(0.0, y, WIDTH, box_h), Box::new(b)),
                    ANCHOR | frame_flags::RIGHT,
                ));
            }
        }
        let mut buttons = Vec::with_capacity(order.len());
        let mut names = Vec::with_capacity(order.len());
        if let Some((roster, current)) = roster {
            for (i, &slot) in order.iter().enumerate() {
                // Two columns, left then right (GWToolbox's `idx % 2`).
                let x = if i % 2 == 1 { half + GAP } else { 0.0 };
                #[allow(clippy::cast_precision_loss, reason = "a handful of rows")]
                let y = top + (i >> 1) as Unit * (bh + BUTTON_GAP);
                let b = Button::new(
                    LabelText::Authored(RichText::from_text("")),
                    TextSource::Runtime,
                    ButtonSkin::Standard,
                );
                let id = tree.add_anchored(
                    window,
                    FrameSpec::new(Rect::new(x, y, half, bh), Box::new(b)),
                    ANCHOR,
                );
                let name = tree.add(
                    id,
                    FrameSpec::new(
                        Rect::new(0.0, 0.0, half, bh),
                        Box::new(CardName::new(Arc::clone(&roster), slot)),
                    ),
                );
                tree.set_mouse_enabled(name, false);
                names.push(name);
                // `is_current_char`: `ImGuiItemFlags_Disabled`.
                if current == Some(slot) {
                    tree.set_enabled(id, false);
                }
                buttons.push((id, slot));
            }
        }
        super::toolbox::place(tree, window, super::toolbox::key::REROLL);
        let out = Self {
            window,
            buttons,
            names,
            hint: line,
            checks,
        };
        out.relayout(tree);
        out
    }

    /// The two columns of buttons share the window's width
    /// (GWToolbox's `avail / 2`). The host calls it every frame.
    pub fn relayout(&self, tree: &mut Tree) {
        let Some(client) = super::toolbox::client(tree, self.window, WINDOW_STYLE) else {
            return;
        };
        let half = ((client.w - GAP) * 0.5).max(0.0);
        for (i, (&(id, _), &name)) in self.buttons.iter().zip(&self.names).enumerate() {
            let Some(r) = tree.rect(id) else { continue };
            let x = if i % 2 == 1 { half + GAP } else { 0.0 };
            super::toolbox::put(tree, id, Rect::new(client.x + x, r.y, half, r.h));
            super::toolbox::put(tree, name, Rect::new(0.0, 0.0, half, r.h));
        }
    }

    ///Each frame
    /// with the resources, the window's least width holds the hint on one
    /// line (GWToolbox's `ImGui::Text`, not wrapped); a narrower window
    /// grows to it. A no-op while the hint is pending.
    pub fn fit_hint(&self, tree: &mut Tree, res: &mut super::Resources) {
        use super::measure::{Measure, label_size};
        let scale = *tree.scale();
        let text = LabelText::Client(TextSlot::new(self.hint));
        let Some([w, _]) = label_size(res, &scale, &text, &[], Measure::line(u32::MAX)) else {
            return;
        };
        let [left, _, right, _] = client_border(WINDOW_STYLE);
        let least = (w.ceil() + left + right).max(MIN_W + left + right);
        let [min_w, min_h] = tree.resize_min(self.window);
        if least > min_w + 0.5 {
            tree.set_min_size(self.window, [least, min_h]);
        }
        if let Some(r) = tree.rect(self.window)
            && r.w + 0.5 < least
        {
            tree.set_window_rect(self.window, Rect { w: least, ..r });
            self.relayout(tree);
        }
    }

    /// A tree notify on a check box: its index in
    /// [`SWITCHES`] and its new state. `None` when it is not one of them.
    #[must_use]
    pub fn switched(&self, notify: Notify) -> Option<(usize, bool)> {
        let (id, on) = match notify {
            Notify::CheckedOn(id) => (id, true),
            Notify::CheckedOff(id) => (id, false),
            _ => return None,
        };
        self.checks.iter().position(|&c| c == id).map(|i| (i, on))
    }

    /// The boxes show `switches` (the prefs, as
    /// another place may change them).
    pub fn set_switches(&self, tree: &mut Tree, switches: [bool; 3]) {
        for (&id, on) in self.checks.iter().zip(switches) {
            if let Some(c) = tree.control_mut::<super::widgets::check_box::CheckBox>(id)
                && c.checked() != on
            {
                c.set_checked(on);
            }
        }
    }

    /// The window was closed (close box or Escape) since the last call.
    pub fn take_closed(&self, tree: &mut Tree) -> bool {
        tree.take_closed(self.window)
    }

    /// The character buttons and their roster indices, in the drawn order.
    #[must_use]
    pub fn buttons(&self) -> &[(FrameId, usize)] {
        &self.buttons
    }

    /// A tree notify: a character button's click is its roster index (a
    /// disabled button raises none). `None` when it is not the window's.
    #[must_use]
    pub fn on_notify(&self, notify: Notify) -> Option<usize> {
        let Notify::Activated(id) = notify else {
            return None;
        };
        self.buttons
            .iter()
            .find(|&&(b, _)| b == id)
            .map(|&(_, slot)| slot)
    }

    /// Removes the window.
    pub fn close(self, tree: &mut Tree) {
        tree.remove(self.window);
    }
}

/// The narrowest a resize leaves the client area: GWToolbox's
/// first-use width (narrower, the hint wraps past its line).
const MIN_W: Unit = WIDTH;

/// The children keep the client area's top-left.
const ANCHOR: u32 = frame_flags::LEFT | frame_flags::TOP;

#[cfg(test)]
mod tests;
