//! GWToolbox's Observer Export window
//! (`Windows/ObserverExportWindow.cpp` `Draw` 768–889, `origin/dev`
//! `090f4ef59`): "Match Information" (the "Match Type" combo, "MAT Round"
//! for a MAT match, the "Match Date" box: the file's `match_type`,
//! `mat_round`, `match_date`) and the "Export to JSON (Version 1.0)"
//! button; a click asks the host to write the match file
//! ([`ObserverExportWindow::handle`]).
//!
//! **OURS**: the combos and box are form rows, a label column on the left
//! (`ImGui` puts the label on the right). Not built: the Version 0.1 button
//! (the legacy layout) and the GWRank.com upload with its API key / endpoint
//! settings (a send to an outside service; Eden sends nothing here). The
//! window's place is Eden's (GWToolbox's first-use size 300 × 250, centred).
//!
//! Source: layout and behaviour from GWToolbox++ (MIT).

use eden_client::ui_art::RichText;

use super::form::Form;
use super::layout::{FramePosition, frame_flags};
use super::text::{LabelText, LayoutFlags};
use super::widgets::button::{Button, ButtonSkin};
use super::widgets::drop_list::{DropList, DropListPopup, route};
use super::widgets::edit_box::EditBox;
use super::widgets::label::Label;
use super::widgets::window_frame::{self, Window, client_border, style};
use super::{FrameId, FrameSpec, Notify, Rect, TextSource, Tree, Unit};

/// GWToolbox's first-use width (`SetNextWindowSize(ImVec2(300, 250))`).
pub const WIDTH: Unit = 300.0;
/// The space around the button (**OURS**).
const PAD: Unit = 8.0;
/// A captioned, closable window.
pub const WINDOW_STYLE: u32 = style::CAPTION | style::BUTTON_AREA | style::resizable([true, true]);
/// The window's top-left (**OURS**).
const ORIGIN: [Unit; 2] = [460.0, 200.0];
/// The window's identity.
pub const IDENTITY: &str = "QolObserverExport";
/// The children keep the client area's top-left.
const ANCHOR: u32 = frame_flags::LEFT | frame_flags::TOP;

/// The window's texts (the host's, resolved) and the stored match
/// information.
#[derive(Clone, Debug, Default)]
pub struct ExportTexts {
    /// The caption.
    pub title: String,
    /// The export button.
    pub export: String,
    /// "Match Information".
    pub heading: String,
    /// "Match Type".
    pub match_type: String,
    /// "MAT Round".
    pub mat_round: String,
    /// "Match Date".
    pub date: String,
    /// "Select...": a combo with no pick.
    pub select: String,
}

/// The stored match information: the picks (0 none, else a choice's
/// index + 1) and the date's text.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct MatchInfo {
    /// "Match Type" (`MATCH_TYPES`).
    pub match_type: u32,
    /// "MAT Round" (`MAT_ROUNDS`).
    pub mat_round: u32,
    /// "Match Date".
    pub date: String,
}

/// What a notify did ([`ObserverExportWindow::handle`]).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum ExportEvent {
    /// The export button: write the file.
    Export,
    /// A pick or the date changed (`ObserverExportWindow::info`).
    Changed,
    /// Nothing for the host.
    None,
}

/// The "Match Date" box's longest text (`char date_buf[64]`, 63).
const DATE_CHARS: u32 = 63;
/// The label column's width in lines (**OURS**: "Match Date" fits).
const LABEL_LINES: Unit = 6.0;
/// A combo's least width in lines (**OURS**: "Qualification Stage" fits).
const COMBO_LINES: Unit = 12.0;

/// The label column's width.
fn label_w(form: Form) -> Unit {
    form.line_h * LABEL_LINES
}

/// The content's least width: GWToolbox's, or the rows' at a large scale.
fn min_width(form: Form) -> Unit {
    WIDTH.max(2.0f32.mul_add(PAD, form.line_h * (LABEL_LINES + COMBO_LINES)))
}

/// The match information's frames.
#[derive(Clone, Copy, Debug)]
struct InfoFrames {
    heading: FrameId,
    type_label: FrameId,
    type_list: FrameId,
    round_label: FrameId,
    round_list: FrameId,
    date_label: FrameId,
    date: FrameId,
}

/// The open window.
#[derive(Debug)]
pub struct ObserverExportWindow {
    /// The window frame.
    pub window: FrameId,
    /// The "Export to JSON (Version 1.0)" button.
    pub export: FrameId,
    info: InfoFrames,
}

/// A label of `text` at `rect`, clicks passing through.
fn add_label(tree: &mut Tree, parent: FrameId, rect: Rect, text: &str) -> FrameId {
    let label = Label::new(
        LabelText::Authored(RichText::from_text(text)),
        TextSource::Runtime,
        u32::MAX,
        0,
        LayoutFlags(LayoutFlags::V_CENTRE),
    );
    let id = tree.add_anchored(parent, FrameSpec::new(rect, Box::new(label)), ANCHOR);
    tree.set_mouse_enabled(id, false);
    id
}

/// A combo of "Select..." then `choices`, `pick` selected.
fn add_combo(
    tree: &mut Tree,
    parent: FrameId,
    rect: Rect,
    select: &str,
    choices: &[&str],
    pick: u32,
) -> FrameId {
    let rows: Vec<LabelText> = std::iter::once(select)
        .chain(choices.iter().copied())
        .map(|t| LabelText::Authored(RichText::from_text(t)))
        .collect();
    let at = usize::try_from(pick)
        .ok()
        .filter(|&p| p <= choices.len())
        .unwrap_or(0);
    let list = DropList::new(rows, TextSource::Runtime, at);
    tree.add_anchored(
        parent,
        FrameSpec::new(rect, Box::new(list)),
        ANCHOR | frame_flags::RIGHT,
    )
}

impl ObserverExportWindow {
    /// Opens it with `texts` and the stored `info`.
    pub fn open(tree: &mut Tree, texts: &ExportTexts, info: &MatchInfo) -> Self {
        use eden_client::qol::observer_export::{MAT_ROUNDS, MATCH_TYPES};
        let form = Form::at(tree.scale());
        let bh = form.row_h;
        // The heading, three rows and the button (the round's row kept).
        let content = [min_width(form), PAD + form.pitch() * 4.0 + bh + PAD];
        let title = texts.title.as_str();
        let export = texts.export.as_str();
        let [left, top, right, bottom] = client_border(WINDOW_STYLE);
        let rect = Rect::new(
            ORIGIN[0],
            ORIGIN[1],
            content[0] + left + right,
            content[1] + top + bottom,
        );
        let chrome = Window::new(
            RichText::from_text(title),
            TextSource::Runtime,
            WINDOW_STYLE,
            [0; 4],
        )
        .named("observer_export_window");
        // **OURS**: sized by its grips as
        // GWToolbox's `ImGui` window is; the button takes the width.
        let window = window_frame::add_toolbox_window(
            tree,
            rect,
            Box::new(chrome),
            [content[0] + left + right, content[1] + top + bottom],
            IDENTITY,
        );
        let b = Button::new(
            LabelText::Authored(RichText::from_text(export)),
            TextSource::Runtime,
            ButtonSkin::Standard,
        );
        let export = tree.add_anchored(
            window,
            FrameSpec::new(Rect::new(PAD, PAD, WIDTH - 2.0 * PAD, bh), Box::new(b)),
            ANCHOR | frame_flags::RIGHT,
        );
        let zero = Rect::default();
        let heading = add_label(tree, window, zero, &texts.heading);
        let type_label = add_label(tree, window, zero, &texts.match_type);
        let type_list = add_combo(
            tree,
            window,
            zero,
            &texts.select,
            &MATCH_TYPES,
            info.match_type,
        );
        let round_label = add_label(tree, window, zero, &texts.mat_round);
        let round_list = add_combo(
            tree,
            window,
            zero,
            &texts.select,
            &MAT_ROUNDS,
            info.mat_round,
        );
        let date_label = add_label(tree, window, zero, &texts.date);
        let mut edit = EditBox::new();
        edit.set_max_char_count(DATE_CHARS + 1);
        let units: Vec<u16> = info.date.encode_utf16().collect();
        let _ = edit.set_text(&units);
        let date = tree.add_anchored(
            window,
            FrameSpec::new(zero, Box::new(edit)),
            ANCHOR | frame_flags::RIGHT,
        );
        let w = Self {
            window,
            export,
            info: InfoFrames {
                heading,
                type_label,
                type_list,
                round_label,
                round_list,
                date_label,
                date,
            },
        };
        w.lay(tree);
        super::toolbox::place(tree, window, super::toolbox::key::OBSERVER_EXPORT);
        w
    }

    /// Stacks the rows from the top at the window's width: "MAT Round" only
    /// for a MAT match, the rows under it moving up without it (`Draw`
    /// 769).
    fn lay(&self, tree: &mut Tree) {
        let form = Form::at(tree.scale());
        let size = tree.content_size(self.window);
        let inner = size[0] - 2.0 * PAD;
        let label = label_w(form);
        let control_x = PAD + label;
        let control_w = (inner - label).max(0.0);
        let f = self.info;
        let mat = self.info_now(tree).match_type
            == u32::try_from(eden_client::qol::observer_export::MAT_TYPE + 1).unwrap_or(0);
        let wide = ANCHOR | frame_flags::RIGHT;
        let mut put = |id, rect, flags| {
            tree.set_position(id, FramePosition::from_rect(rect, size, flags));
        };
        let mut y = PAD;
        put(f.heading, form.row(PAD, y, inner), wide);
        y += form.pitch();
        put(f.type_label, form.row(PAD, y, label), ANCHOR);
        put(f.type_list, form.row(control_x, y, control_w), wide);
        y += form.pitch();
        if mat {
            put(f.round_label, form.row(PAD, y, label), ANCHOR);
            put(f.round_list, form.row(control_x, y, control_w), wide);
            y += form.pitch();
        }
        put(f.date_label, form.row(PAD, y, label), ANCHOR);
        put(f.date, form.edit(form.row(control_x, y, control_w)), wide);
        y += form.pitch();
        put(self.export, form.row(PAD, y, inner), wide);
        tree.set_visible(f.round_label, mat);
        tree.set_visible(f.round_list, mat);
    }

    /// The picks and the date as they stand.
    #[must_use]
    pub fn info_now(&self, tree: &mut Tree) -> MatchInfo {
        let mut pick = |id| {
            tree.control_mut::<DropList>(id)
                .map_or(0, |d| u32::try_from(d.selected()).unwrap_or(0))
        };
        let match_type = pick(self.info.type_list);
        let mat_round = pick(self.info.round_list);
        let date = tree
            .control_mut::<EditBox>(self.info.date)
            .map_or_default(|e| String::from_utf16_lossy(e.typed_units()));
        MatchInfo {
            match_type,
            mat_round,
            date,
        }
    }

    /// Whether `notify` is this window's: its combos, their open lists,
    /// the date box or the button.
    #[must_use]
    pub fn owns(&self, tree: &mut Tree, notify: Notify) -> bool {
        let (Notify::Activated(id) | Notify::Selected { id, .. } | Notify::EditChanged(id)) =
            notify
        else {
            return false;
        };
        let owner = tree
            .control_mut::<DropListPopup>(id)
            .map_or(id, |p| p.owner());
        let f = self.info;
        [self.export, f.type_list, f.round_list, f.date].contains(&owner)
    }

    /// One of its notifies ([`Self::owns`]): a combo opened, closed or
    /// picked (a new match type shows or hides "MAT Round"), the date
    /// typed, the button pressed.
    pub fn handle(&self, tree: &mut Tree, notify: Notify) -> ExportEvent {
        if notify == Notify::Activated(self.export) {
            return ExportEvent::Export;
        }
        if notify == Notify::EditChanged(self.info.date) {
            return ExportEvent::Changed;
        }
        match route(tree, notify) {
            Some(Notify::Activated(id)) if id == self.info.type_list => {
                self.lay(tree);
                ExportEvent::Changed
            }
            Some(Notify::Activated(id)) if id == self.info.round_list => ExportEvent::Changed,
            _ => ExportEvent::None,
        }
    }

    /// The "Match Type" combo.
    #[must_use]
    pub const fn type_list(&self) -> FrameId {
        self.info.type_list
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
mod tests {
    use super::*;

    fn tree() -> Tree {
        crate::game::test_support::stepped_tree([1280, 800])
    }

    fn texts() -> ExportTexts {
        ExportTexts {
            title: "Observer Export".into(),
            export: "Export".into(),
            heading: "Match Information".into(),
            match_type: "Match Type".into(),
            mat_round: "MAT Round".into(),
            date: "Match Date".into(),
            select: "Select...".into(),
        }
    }

    fn open(t: &mut Tree, match_type: u32) -> ObserverExportWindow {
        let info = MatchInfo {
            match_type,
            mat_round: 2,
            date: "2026-12-05".into(),
        };
        ObserverExportWindow::open(t, &texts(), &info)
    }

    /// The button's click is the export, nothing else is; the close box
    /// raises the flag once. Fails when `handle` answers `Export` for any
    /// `Activated`.
    #[test]
    fn the_button_asks_for_the_export() {
        let mut t = tree();
        let w = open(&mut t, 0);
        assert!(w.owns(&mut t, Notify::Activated(w.export)));
        assert_eq!(
            w.handle(&mut t, Notify::Activated(w.export)),
            ExportEvent::Export
        );
        assert!(!w.owns(&mut t, Notify::Activated(w.window)));
        assert_eq!(
            w.handle(&mut t, Notify::Activated(w.window)),
            ExportEvent::None
        );
        assert!(!w.owns(&mut t, Notify::CloseClicked(w.window)));
        assert!(!w.take_closed(&mut t));
        let inside = t.rect(w.export).expect("the button");
        assert!(inside.w > 0.0 && inside.h > 0.0);
        // A form row.
        assert!((inside.h - Form::at(t.scale()).row_h).abs() < 1e-3);
        w.close(&mut t);
    }

    /// The grip sizes it and the button takes the new width.
    /// Fails with `resizable: [false, false]` or the button without `RIGHT`.
    #[test]
    fn its_grip_sizes_it_and_the_button_follows() {
        let mut t = tree();
        let w = open(&mut t, 0);
        let b = t.rect(w.export).expect("the button");
        let [before, after] = crate::game::toolbox::drag_grip(&mut t, w.window, [120.0, 40.0]);
        assert!((after.w - before.w - 120.0).abs() < 1e-3, "{after:?}");
        let grown = t.rect(w.export).expect("the button");
        assert!((grown.w - b.w - 120.0).abs() < 1e-3, "{grown:?}");
    }

    /// The stored picks and date come back as opened; "MAT Round" shows
    /// only for a MAT match and the rows under it close up without it.
    /// Fails when `lay` ignores the match type or the hidden round's row stays
    /// in the stack.
    #[test]
    fn mat_round_shows_only_for_a_mat_match() {
        let mut t = tree();
        let w = open(&mut t, 4);
        assert_eq!(
            w.info_now(&mut t),
            MatchInfo {
                match_type: 4,
                mat_round: 2,
                date: "2026-12-05".into()
            }
        );
        assert!(t.visible(w.info.round_list));
        let with = t.rect(w.info.date).expect("the date").y;
        w.close(&mut t);
        let w = open(&mut t, 1);
        assert!(!t.visible(w.info.round_list));
        let without = t.rect(w.info.date).expect("the date").y;
        let pitch = Form::at(t.scale()).pitch();
        assert!((with - without - pitch).abs() < 1e-3, "{with} {without}");
    }

    /// A pick in the type combo's open list is a change, and picking MAT
    /// shows the round. Fails when `handle` does not re-lay.
    #[test]
    fn picking_mat_shows_the_round() {
        let mut t = tree();
        let w = open(&mut t, 0);
        assert!(!t.visible(w.info.round_list));
        if let Some(d) = t.control_mut::<DropList>(w.info.type_list) {
            d.set_selected(4);
        }
        let n = Notify::Selected {
            id: w.info.type_list,
            index: 4,
        };
        assert!(w.owns(&mut t, n));
        assert_eq!(w.handle(&mut t, n), ExportEvent::Changed);
        assert!(t.visible(w.info.round_list));
        assert!(w.owns(&mut t, Notify::EditChanged(w.info.date)));
        assert_eq!(
            w.handle(&mut t, Notify::EditChanged(w.info.date)),
            ExportEvent::Changed
        );
    }
}
