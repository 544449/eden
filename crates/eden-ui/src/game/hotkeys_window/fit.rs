//! The form at the window's size: its least width and where each frame goes.

use super::super::skills_window::parts::BOX_BORDER;
use super::super::strings::StringState;
use super::super::text::{TextRequest, effect};
use super::super::widgets::edit_box::EditBox;
use super::super::widgets::scroll_bar::{BAR_WIDTH, CONTENT_GAP, HIDE_SLACK};
use super::super::widgets::scroll_view::ScrollView;
use super::super::widgets::window_frame::client_border;
use super::super::widgets::{drop_list, edit_box};
use super::super::{FrameId, Rect, Resources, Tree, Unit, text};
use super::key;
use super::kind_row::{
    PROMPTED_KINDS, field_text_w, label_row, name_rects, part_prompts, value_prompt,
};
use super::model::{
    ACTION_ROWS, BUFF_PRESETS, EditorKind, FLAGS, INSTANCES, MOVE_TYPES, PET_BEHAVIORS,
    TARGET_TYPES, TOGGLE_TARGETS, USE_BY,
};
use super::{
    BUTTON_SIDES, CHECK_SIDES, HotkeysWindow, LIST_H, MIN_W, PAD, ROW_H, SIZE, WINDOW_STYLE,
};
use eden_client::eden_text::EdenText;
use eden_client::ui_strings::StringKey;

/// An edit box's sides around its text ([`edit_box::BORDER`]'s left and
/// right) and a unit to spare.
pub(super) const EDIT_SIDES: Unit = edit_box::BORDER[0] + edit_box::BORDER[2] + 1.0;

/// The room an oversized window leaves above and below
/// it (**OURS**).
pub(super) const SCREEN_MARGIN: Unit = 24.0;
/// `window`'s least client size `least`, cut to the
/// screen (less [`SCREEN_MARGIN`] above and below): the body scrolls the rest.
pub(super) fn set_least(tree: &mut Tree, window: FrameId, least: [Unit; 2]) {
    let [left, top, right, bottom] = client_border(WINDOW_STYLE);
    let screen = tree.rect(tree.root()).unwrap_or_default();
    let room = [screen.w, (screen.h - 2.0 * SCREEN_MARGIN).max(0.0)];
    tree.set_min_size(
        window,
        [
            (left + least[0] + right).min(room[0]),
            (top + least[1] + bottom).min(room[1]),
        ],
    );
}

impl HotkeysWindow {
    /// The least width keeps every text button (the Add
    /// buttons, the keys' and the bottom row's) as wide as its label on one
    /// line (a wrapped label is taller than its button), and
    /// every flag's check box its label. Each frame with the
    /// resources; a change sets the least size, widens the window to it and
    /// lays the form again.
    #[allow(clippy::too_many_lines, reason = "one measure per row kind")]
    pub fn measure(&mut self, tree: &mut Tree, res: &mut Resources) {
        let scale = *tree.scale();
        let e = &self.editor;
        let buttons: Vec<(FrameId, StringKey, Unit)> = [(self.create, EdenText::HotkeysCreate)]
            .into_iter()
            .chain([
                (e.capture, EdenText::HotkeysSetKeys),
                (e.clear, EdenText::HotkeysClearKeys),
                (e.delete, EdenText::HotkeysDelete),
                (e.duplicate, EdenText::HotkeysDuplicate),
                (e.up, EdenText::HotkeysMoveUp),
                (e.down, EdenText::HotkeysMoveDown),
                (e.run, EdenText::HotkeysRun),
                (e.new_group, EdenText::HotkeysNewGroup),
            ])
            .map(|(id, t)| (id, key(t), BUTTON_SIDES))
            // Each check box's label on one line beside its box.
            .chain(
                e.flags
                    .iter()
                    .zip(FLAGS)
                    .map(|(&id, (_, t))| (id, key(t), CHECK_SIDES)),
            )
            // The profession boxes' client names too (a long one wrapped
            // in its fifth at the narrowest width).
            .chain(
                e.professions
                    .iter()
                    .zip(self.view.professions)
                    .filter(|&(_, name)| name != 0)
                    .map(|(&id, name)| (id, StringKey::Id(name), CHECK_SIDES)),
            )
            .collect();
        // The largest share of the width a label asks for over its button's.
        let mut k: Unit = 0.0;
        for (id, key, sides) in buttons {
            let Some(&(_, design)) = self.design.iter().find(|&&(d, _)| d == id) else {
                continue;
            };
            // A client name counts once it lands (measured every frame); a
            // failed one draws its digits.
            let s = match res.strings().get(key) {
                StringState::Ready(s) => s,
                StringState::Pending if matches!(key, StringKey::Eden { .. }) => return,
                StringState::Pending | StringState::Failed(_) => continue,
            };
            let rich = s.rich().clone();
            let req = TextRequest {
                text: &rich,
                rect: Rect::default(),
                style: u32::MAX,
                extra_effects: effect::SOFT_SHADOW | effect::MNEMONIC,
                colour: None,
                // One line: the button's own flags wrap at the request's
                // zero width, which measures the widest word.
                flags: super::super::widgets::button::TAB_LABEL_FLAGS,
                hovered_anchor: None,
                slots: &[],
                // The button's own style (its font).
                frame: id,
                generation: 0,
            };
            // The label rect's sides (`button::label_rect`, 10 + 10, one
            // more when pushed) and a unit to spare.
            let need = text::measure(res, &req, &scale)[0] + sides;
            if design.w > 0.0 {
                k = k.max(need / design.w);
            }
        }
        // The label column: its widest list row, the Dialog Name prompt.
        let [l, _, r, _] = drop_list::DROP_BAR_BORDER;
        let column: [(FrameId, &[EdenText], Unit); 4] = [
            (e.target, &TARGET_TYPES.map(|(t, _)| t), l + r + 1.0),
            (e.move_type, &MOVE_TYPES, l + r + 1.0),
            (e.pet, &PET_BEHAVIORS, l + r + 1.0),
            (e.name, &[EdenText::HotkeysDialogNamePrompt], EDIT_SIDES),
        ];
        let mut label_w: Unit = 0.0;
        for (frame, texts, sides) in column {
            for &t in texts {
                let Some(tw) = field_text_w(res, &scale, t, frame) else {
                    return;
                };
                label_w = label_w.max(tw + sides);
            }
        }
        let label_changed = (label_w - self.label_w).abs() >= 0.5;
        self.label_w = label_w;
        // Every field's text whole: a field's width is affine in the form
        // scale (its share less fixed gaps), so its least scale is where
        // the line through its widths at `k` and `k + 1` meets its need.
        let mut widths: Vec<(EdenText, Unit)> = Vec::new();
        k = k.max((MIN_W - 2.0 * PAD) / (SIZE[0] - 2.0 * PAD));
        let now = self.texted_fields(k);
        let next = self.texted_fields(k + 1.0);
        let mut grow = k;
        for ((w, t, sides, frame), (w1, ..)) in now.into_iter().zip(next) {
            let text_w = if let Some(&(_, tw)) = widths.iter().find(|&&(s, _)| s == t) {
                tw
            } else {
                let Some(tw) = field_text_w(res, &scale, t, frame) else {
                    return;
                };
                widths.push((t, tw));
                tw
            };
            let (need, slope) = (text_w + sides, w1 - w);
            if w < need && slope > 0.0 {
                grow = grow.max(k + (need - w) / slope);
            }
        }
        // A field's prompt only grows the form while the window still shows it
        // whole on the screen (GWToolbox's rows are shares of the window and
        // clip a long hint); past that the buttons and flags alone set it, so
        // the check boxes' second column is not scrolled off the window.
        let [left, _, right, _] = client_border(WINDOW_STYLE);
        let screen_w = tree.rect(tree.root()).map_or(Unit::MAX, |s| s.w);
        let room = screen_w - left - right - BAR_WIDTH - CONTENT_GAP;
        let room_k = (room - 2.0 * PAD) / (SIZE[0] - 2.0 * PAD);
        k = grow.min(room_k.max(k));
        let least = (2.0 * PAD + (SIZE[0] - 2.0 * PAD) * k).max(MIN_W).ceil();
        if (least - self.least_w).abs() < 0.5 {
            if label_changed {
                self.relayout(tree);
            }
            return;
        }
        self.least_w = least;
        set_least(tree, self.window, [least, self.least_h()]);
        let want = (left + least + right).min(screen_w);
        if let Some(r) = tree.rect(self.window)
            && r.w < want
        {
            tree.set_window_rect(self.window, Rect::new(r.x, r.y, want, r.h));
        }
        self.relayout(tree);
    }

    /// Every edit prompt's and fixed list row's field at the form scale `k`
    /// (as [`Self::relayout`] and [`name_rects`] place them): its width, its
    /// text, the field's sides around the text, its frame. Each kind's
    /// value, number fields and name ([`PROMPTED_KINDS`]); the maps, names,
    /// range and label boxes; the lists' rows. The channel rows are one
    /// character, the group combo's rows typed names: not measured.
    fn texted_fields(&self, k: Unit) -> Vec<(Unit, EdenText, Unit, FrameId)> {
        let at = |id: FrameId| {
            self.design
                .iter()
                .find(|&&(d, _)| d == id)
                .map(|&(_, r)| Rect::new(PAD + (r.x - PAD) * k, r.y, r.w * k, r.h))
        };
        let ed = &self.editor;
        let mut out = Vec::new();
        let mut edit = |r: Option<Rect>, t: EdenText, frame: FrameId| {
            if let Some(r) = r {
                out.push((r.w, t, EDIT_SIDES, frame));
            }
        };
        let fixed = [
            (ed.names, EdenText::HotkeysPlayerNamesPrompt),
            (ed.range[0], EdenText::HotkeysNpcRangePrompt),
            (ed.range[1], EdenText::HotkeysRangeNpcPrompt),
            (ed.label, EdenText::HotkeysLabelPrompt),
        ];
        for (frame, t) in fixed {
            edit(at(frame), t, frame);
        }
        let (v, channel) = (at(ed.value), at(ed.channel));
        let (v, channel) = (v.unwrap_or_default(), channel.unwrap_or_default());
        let parts = ed.parts.map(|p| at(p).unwrap_or_default());
        let (channel, v, parts) = label_row(channel, v, parts, self.label_w);
        for kind in PROMPTED_KINDS {
            let wide = if matches!(kind, EditorKind::Item { .. } | EditorKind::EquipItem { .. }) {
                ed.use_by
            } else {
                ed.buff
            };
            let wide = at(wide).unwrap_or_default();
            let (value_at, parts_at, name_at, name) = name_rects(v, parts, kind, [wide, channel]);
            let (_, value_on, prompt) = value_prompt(kind);
            if value_on {
                edit(Some(value_at), prompt, ed.value);
            }
            for ((r, t), &frame) in parts_at.iter().zip(part_prompts(kind)).zip(&ed.parts) {
                if let Some(t) = t {
                    edit(Some(*r), t, frame);
                }
            }
            if let (Some(r), Some(t)) = (name_at, name) {
                edit(Some(r), t, ed.name);
            }
        }
        let [l, _, r, _] = drop_list::DROP_BAR_BORDER;
        // (The label column's lists fit by its width, `label_w`.)
        let lists: [(FrameId, &[EdenText]); 5] = [
            (ed.toggle, &TOGGLE_TARGETS),
            (ed.buff, &BUFF_PRESETS.map(|(t, _)| t)),
            (ed.use_by, &USE_BY),
            (ed.action, &ACTION_ROWS),
            (ed.instance, &INSTANCES),
        ];
        for (frame, rows) in lists {
            if let Some(rect) = at(frame) {
                out.extend(rows.iter().map(|&t| (rect.w, t, l + r + 1.0, frame)));
            }
        }
        out
    }

    /// The least form height: the design's with the list at three rows.
    pub(super) fn least_h(&self) -> Unit {
        let list_h = self
            .design
            .iter()
            .find(|&&(id, _)| id == self.list)
            .map_or(LIST_H, |&(_, r)| r.h);
        self.design_h - list_h + 3.0 * ROW_H
    }

    /// The form at the window's size. Across, every control
    /// keeps its share of the width (GWToolbox's rows are fractions of
    /// `GetContentRegionAvail`); down, the list takes the height the window
    /// gains or loses and the editor under it moves with its bottom.
    pub fn relayout(&self, tree: &mut Tree) {
        let Some(c) = super::super::toolbox::client(tree, self.window, WINDOW_STYLE) else {
            return;
        };
        let Some(&(_, list)) = self.design.iter().find(|&&(id, _)| id == self.list) else {
            return;
        };
        // The form is at least its least size; what the
        // client area lacks of it, the two views scroll.
        let least = [self.least_w, self.least_h()];
        let bar = BAR_WIDTH + CONTENT_GAP;
        let mut down = least[1] > c.h + HIDE_SLACK;
        let (mut across_w, mut side, mut form_h) = (c.w, 0.0, c.h);
        for _ in 0..2 {
            across_w = if down { (c.w - bar).max(0.0) } else { c.w };
            side = if least[0] > across_w + HIDE_SLACK {
                bar
            } else {
                0.0
            };
            form_h = (c.h - side).max(least[1]);
            down = form_h + side > c.h + HIDE_SLACK;
        }
        let form_w = across_w.max(least[0]);
        let body_h = form_h + side;
        super::super::toolbox::put(tree, self.scroll, c);
        if let Some(v) = tree.control_mut::<ScrollView>(self.scroll) {
            v.set_content_height(body_h);
            v.fit(c);
        }
        let body = Rect::new(0.0, 0.0, across_w, body_h);
        super::super::toolbox::put(tree, self.body, body);
        if let Some(v) = tree.control_mut::<ScrollView>(self.body) {
            v.set_content_width(form_w);
            v.fit(body);
        }
        let x0 = PAD;
        let k = (form_w - 2.0 * PAD).max(0.0) / (SIZE[0] - 2.0 * PAD);
        let dh = form_h - self.design_h;
        let [bl, bt, br, bb] = BOX_BORDER;
        for &(id, r) in &self.design {
            let (y, h) = if id == self.frame {
                (r.y, (r.h + dh).max(0.0))
            } else if id == self.list {
                // Inside its box, below.
                continue;
            } else if r.y >= list.bottom() {
                (r.y + dh, r.h)
            } else {
                (r.y, r.h)
            };
            let at = Rect::new(x0 + (r.x - x0) * k, y, r.w * k, h);
            super::super::toolbox::put(tree, id, at);
            if id == self.frame {
                let inner = Rect::new(
                    at.x + bl,
                    at.y + bt,
                    (at.w - bl - br).max(0.0),
                    (at.h - bt - bb).max(0.0),
                );
                super::super::toolbox::put(tree, self.list, inner);
            }
        }
        self.place_label_column(tree);
        self.place_name(tree);
    }

    /// The value row's label column at its measured width ([`label_row`]):
    /// the lists in it, the value and the number fields after it.
    fn place_label_column(&self, tree: &mut Tree) {
        let ed = &self.editor;
        let (Some(ch), Some(v)) = (tree.rect(ed.channel), tree.rect(ed.value)) else {
            return;
        };
        let parts = ed.parts.map(|p| tree.rect(p).unwrap_or_default());
        let (col, value, parts) = label_row(ch, v, parts, self.label_w);
        for f in [ed.channel, ed.target, ed.move_type, ed.pet] {
            if let Some(r) = tree.rect(f) {
                super::super::toolbox::put(tree, f, Rect { w: col.w, ..r });
            }
        }
        super::super::toolbox::put(tree, ed.value, value);
        for (&p, r) in ed.parts.iter().zip(parts) {
            super::super::toolbox::put(tree, p, r);
        }
    }

    /// The selected kind's name field on the
    /// value's row ([`name_rects`]), after the rows were placed.
    fn place_name(&self, tree: &mut Tree) {
        let ed = &self.editor;
        let kind = self.view.selected.as_ref().map(|(_, e)| e.kind);
        let (Some(v), Some(kind)) = (tree.rect(ed.value), kind) else {
            tree.set_visible(ed.name, false);
            return;
        };
        let parts = ed.parts.map(|p| tree.rect(p).unwrap_or_default());
        let wide = if matches!(kind, EditorKind::Item { .. } | EditorKind::EquipItem { .. }) {
            ed.use_by
        } else {
            ed.buff
        };
        let wide = tree.rect(wide).unwrap_or_default();
        let channel = tree.rect(ed.channel).unwrap_or_default();
        let (value_at, parts_at, name_at, prompt) = name_rects(v, parts, kind, [wide, channel]);
        // `toolbox::put`: the frames' places, as `relayout` gives them.
        super::super::toolbox::put(tree, ed.value, value_at);
        for (&p, r) in ed.parts.iter().zip(parts_at) {
            super::super::toolbox::put(tree, p, r);
        }
        tree.set_visible(ed.name, name_at.is_some());
        if let Some(r) = name_at {
            super::super::toolbox::put(tree, ed.name, r);
        }
        if let Some(b) = tree.control_mut::<EditBox>(ed.name) {
            b.set_prompt(prompt.map(key));
        }
    }
}
