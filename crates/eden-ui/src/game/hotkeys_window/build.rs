//! The window's frames, in child order.

use super::super::skills_window::parts::{BOX_BORDER, BorderBox};
use super::super::text::{LabelText, LayoutFlags, effect};
use super::super::widgets::button::{Button, ButtonSkin};
use super::super::widgets::check_box::CheckBox;
use super::super::widgets::drop_list::DropList;
use super::super::widgets::edit_box::EditBox;
use super::super::widgets::label::Label;
use super::super::widgets::map_picker::{MapCatalog, MapPicker, PickerSpec};
use super::super::widgets::scroll_view::ScrollView;
use super::super::widgets::window_frame::{self, Window, client_border};
use super::super::{Control, FrameId, FrameSpec, Rect, TextSource, Tree, Unit};
use super::fit::{SCREEN_MARGIN, set_least};
use super::key;
use super::model::{
    ACTION_ROWS, BUFF_PRESETS, FLAGS, HotkeysView, INSTANCES, MOVE_TYPES, PARTS, PET_BEHAVIORS,
    TARGET_TYPES, TOGGLE_TARGETS, USE_BY,
};
use super::rows::PieceLines;
use super::{
    ACTION_W, CAPTION_H, CHANNEL_W, DROP_H, FRAME_NAME, FREED_ROWS, HotkeysWindow, INSTANCE_W,
    LINE_GAP, LINE_H, LIST_H, MAP_LABEL_W, MIN_SIZE, MIN_W, PAD, ROW_H, SIZE, WINDOW_STYLE,
};
use eden_client::eden_text::EdenText;

/// The editor's frames.
#[derive(Debug)]
pub(super) struct Editor {
    pub(super) capture: FrameId,
    pub(super) keys: FrameId,
    pub(super) clear: FrameId,
    pub(super) channel: FrameId,
    pub(super) value: FrameId,
    pub(super) flags: Vec<FrameId>,
    pub(super) instance: FrameId,
    /// "Include maps" and "Exclude maps" beside it (GWToolbox's
    /// `MapPicker`s).
    pub(super) maps: MapPicker,
    pub(super) maps_exclude: MapPicker,
    /// "Only trigger in selected maps:" / "Don't trigger in selected maps:"
    /// above them.
    pub(super) maps_captions: [FrameId; 2],
    /// The character names.
    pub(super) names: FrameId,
    /// The NPC range gate's distance and NPC id.
    pub(super) range: [FrameId; 2],
    /// The label.
    pub(super) label: FrameId,
    pub(super) professions: Vec<FrameId>,
    pub(super) delete: FrameId,
    /// The target type list, where the channel list is.
    pub(super) target: FrameId,
    /// Duplicate, Move up, Move down, beside Delete.
    pub(super) duplicate: FrameId,
    pub(super) up: FrameId,
    pub(super) down: FrameId,
    /// Run, after them.
    pub(super) run: FrameId,
    /// The number fields, where the value field is.
    pub(super) parts: [FrameId; PARTS],
    /// `Move`'s type list, where the channel list is.
    pub(super) move_type: FrameId,
    /// `CommandPet`'s behaviour list, there too.
    pub(super) pet: FrameId,
    /// A `Toggle`'s target list (`ImGui::Combo("Toggle")`),
    /// there too.
    pub(super) toggle: FrameId,
    /// The kind's name field, placed per kind
    /// on the value's row ([`name_rects`]).
    pub(super) name: FrameId,
    /// …: Drop/Use Buff's "Skill" list ([`BUFF_PRESETS`]), where the
    /// channel list is, as wide as the instance list.
    pub(super) buff: FrameId,
    /// Use Item's "Use By" list ([`USE_BY`]), where the
    /// channel list is, as wide as the instance list.
    pub(super) use_by: FrameId,
    /// Action's "Actions" list ([`ACTION_ROWS`]),
    /// there too ([`ACTION_W`]).
    pub(super) action: FrameId,
    /// The chosen item's name, after the "Equip
    /// By" list.
    pub(super) equip_name: FrameId,
    /// …: its "Edit" button (opens the picker), at the row's right.
    pub(super) equip_edit: FrameId,
    /// The "Hotkey Group" combo and its "New Group" button, before the
    /// label on its row (`TBHotkey.cpp` 526-550).
    pub(super) group: FrameId,
    pub(super) new_group: FrameId,
}

impl Editor {
    pub(super) fn all(&self) -> Vec<FrameId> {
        let mut out = vec![
            self.capture,
            self.keys,
            self.clear,
            self.channel,
            self.value,
            self.instance,
            self.maps.bar,
            self.maps_exclude.bar,
            self.maps_captions[0],
            self.maps_captions[1],
            self.names,
            self.range[0],
            self.range[1],
            self.label,
            self.delete,
            self.target,
            self.duplicate,
            self.up,
            self.down,
            self.run,
        ];
        out.extend(self.parts);
        out.push(self.move_type);
        out.push(self.pet);
        out.push(self.toggle);
        out.push(self.name);
        out.push(self.buff);
        out.push(self.use_by);
        out.push(self.action);
        out.push(self.equip_name);
        out.push(self.equip_edit);
        out.push(self.group);
        out.push(self.new_group);
        out.extend(&self.flags);
        out.extend(&self.professions);
        out
    }
}

/// An edit box in form row `row` (a button's native
/// height), its drawn frame on the buttons' rows
/// (`super::super::toolbox::edit_beside_button`).
fn edit_rect(row: Rect) -> Rect {
    super::super::toolbox::edit_beside_button(row, row)
}

/// A drop list of `rows`, the first picked.
fn choice(rows: impl IntoIterator<Item = EdenText>) -> Box<dyn Control> {
    let rows = rows.into_iter().map(LabelText::eden).collect();
    Box::new(DropList::new(rows, TextSource::Runtime, 0))
}

/// A text field of at most `most` characters (`None`: the hotkeys' own limit),
/// prompted when `prompt` says.
fn field(most: Option<u32>, prompt: Option<EdenText>) -> Box<EditBox> {
    let mut b = EditBox::new();
    let own = u32::try_from(eden_client::qol::hotkeys::MAX_TEXT).unwrap_or(128);
    b.set_max_char_count(most.unwrap_or(own));
    if let Some(prompt) = prompt {
        b.set_prompt(Some(key(prompt)));
    }
    Box::new(b)
}

impl HotkeysWindow {
    /// Opens it at a fixed place (**OURS**: 200, 100) at [`SIZE`].
    #[must_use]
    #[allow(clippy::too_many_lines, reason = "one window's parts, in order")]
    pub fn open(tree: &mut Tree, view: &HotkeysView) -> Self {
        let [left, top, right, bottom] = client_border(WINDOW_STYLE);
        let rect = Rect::new(200.0, 100.0, left + SIZE[0] + right, top + SIZE[1] + bottom);
        // **OURS**: sized by its grips as GWToolbox's
        // `ImGui` window is (`relayout`).
        let window = window_frame::add_toolbox_window(
            tree,
            rect,
            Box::new(Window::new(
                LabelText::eden(EdenText::HotkeysTitle),
                TextSource::Runtime,
                WINDOW_STYLE,
                [0; 4],
            )),
            [left + MIN_SIZE[0] + right, top + MIN_SIZE[1] + bottom],
            FRAME_NAME,
        );
        // The form in a scrolled body, as Agent Appearance's (scrolled each way): a
        // window cut to a small screen scrolls instead of running past its edge.
        // `relayout` sizes them.
        let scroll = tree.add(
            window,
            FrameSpec::new(
                Rect::new(left, top, SIZE[0], SIZE[1]),
                Box::new(ScrollView::new(SIZE[1])),
            ),
        );
        tree.set_wheel_catch(scroll, true);
        let body = tree.add(
            scroll,
            FrameSpec::new(
                Rect::new(0.0, 0.0, SIZE[0], SIZE[1]),
                Box::new(ScrollView::horizontal(SIZE[0])),
            ),
        );
        // Every control at the body's origin (no border offset).
        let (left, top) = (0.0, 0.0);
        let (x0, w) = (left + PAD, SIZE[0] - 2.0 * PAD);
        // A line is at least a button's native height at this scale.
        let line_h = LINE_H.max(super::super::widgets::button::native_height(tree.scale()));
        let add =
            |tree: &mut Tree, r: Rect, c: Box<dyn Control>| tree.add(body, FrameSpec::new(r, c));
        let button = |label: LabelText| -> Box<dyn Control> {
            Box::new(Button::new(
                label,
                TextSource::Runtime,
                ButtonSkin::Standard,
            ))
        };
        let mut y = top + PAD;
        // `ImGui::Button("Create Hotkey...",
        // ImVec2(GetContentRegionAvail().x, 0))` (`HotkeysWindow.cpp:381`).
        let create = add(
            tree,
            Rect::new(x0, y, w, line_h),
            button(LabelText::eden(EdenText::HotkeysCreate)),
        );
        y += line_h + PAD;
        // The list takes the rows the former Add buttons held below the first
        // (**OURS**: the window keeps its design height).
        let list_h = LIST_H + FREED_ROWS * (line_h + PAD);
        //The list in the client's
        // framed list (the Hero window's titles, the tournament window's rows):
        // the rounded box, the rows inside its client border.
        let frame = add(tree, Rect::new(x0, y, w, list_h), Box::new(BorderBox));
        let [bl, bt, br, bb] = BOX_BORDER;
        let list = add(
            tree,
            Rect::new(x0 + bl, y + bt, w - bl - br, list_h - bt - bb),
            Box::<PieceLines>::default(),
        );
        y += list_h + PAD;
        let line = |y: &mut Unit| {
            let at = *y;
            *y += line_h + LINE_GAP;
            at
        };
        //A check box row
        // is the shared form's (`super::super::form`): the box or one line, and a
        // small gap.
        let form = super::super::form::Form::at(tree.scale());
        let (check_h, check_pitch) = (form.check_h(1), form.check_pitch(1));
        let check_line = |y: &mut Unit| {
            let at = *y;
            *y += check_pitch;
            at
        };
        let l0 = line(&mut y);
        let side_w = 140.0;
        let capture = add(
            tree,
            Rect::new(x0, l0, side_w, line_h),
            button(LabelText::eden(EdenText::HotkeysSetKeys)),
        );
        let keys = add(
            tree,
            Rect::new(
                x0 + side_w + PAD,
                l0 + (line_h - ROW_H) * 0.5,
                w - 2.0 * (side_w + PAD),
                ROW_H,
            ),
            Box::<PieceLines>::default(),
        );
        tree.set_mouse_enabled(keys, false);
        let clear = add(
            tree,
            Rect::new(x0 + w - side_w, l0, side_w, line_h),
            button(LabelText::eden(EdenText::HotkeysClearKeys)),
        );
        let l1 = y;
        y += DROP_H + LINE_GAP;
        let edit_y = l1 + (DROP_H - line_h) * 0.5;
        let channel = add(
            tree,
            Rect::new(x0, l1, CHANNEL_W, DROP_H),
            Box::new(DropList::new(
                view.channels
                    .iter()
                    .map(|c| LabelText::Authored(eden_client::ui_art::RichText::from_text(c)))
                    .collect(),
                TextSource::Runtime,
                0,
            )),
        );
        let target = add(
            tree,
            Rect::new(x0, l1, CHANNEL_W, DROP_H),
            choice(TARGET_TYPES.map(|(t, _)| t)),
        );
        let value = add(
            tree,
            edit_rect(Rect::new(
                x0 + CHANNEL_W + PAD,
                edit_y,
                w - CHANNEL_W - PAD,
                line_h,
            )),
            field(None, None),
        );
        // `Move`'s type, where the channel list is.
        let move_type = add(
            tree,
            Rect::new(x0, l1, CHANNEL_W, DROP_H),
            choice(MOVE_TYPES),
        );
        let pet = add(
            tree,
            Rect::new(x0, l1, CHANNEL_W, DROP_H),
            choice(PET_BEHAVIORS),
        );
        // A `Toggle`'s target, as wide as the instance list
        // (its labels are longer than the channels').
        let toggle = add(
            tree,
            Rect::new(x0, l1, INSTANCE_W, DROP_H),
            choice(TOGGLE_TARGETS),
        );
        // Drop/Use Buff's "Skill" list.
        let buff = add(
            tree,
            Rect::new(x0, l1, INSTANCE_W, DROP_H),
            choice(BUFF_PRESETS.map(|(t, _)| t)),
        );
        // Use Item's "Use By" and Action's "Actions",
        // as wide as the instance list (so "Slot" is whole at s4).
        let use_by = add(tree, Rect::new(x0, l1, INSTANCE_W, DROP_H), choice(USE_BY));
        let action = add(
            tree,
            Rect::new(x0, l1, ACTION_W, DROP_H),
            choice(ACTION_ROWS),
        );
        // The chosen item and its Edit button.
        let equip_name = add(
            tree,
            Rect::new(
                x0 + INSTANCE_W + PAD,
                l1 + (DROP_H - ROW_H) * 0.5,
                w - INSTANCE_W - side_w - 2.0 * PAD,
                ROW_H,
            ),
            Box::<PieceLines>::default(),
        );
        tree.set_mouse_enabled(equip_name, false);
        let equip_edit = add(
            tree,
            Rect::new(x0 + w - side_w, edit_y, side_w, line_h),
            button(LabelText::eden(EdenText::HotkeysEquipEdit)),
        );
        // The number fields, after the channel slot.
        let (px, pw) = (x0 + CHANNEL_W + PAD, w - CHANNEL_W - PAD);
        #[allow(clippy::cast_precision_loss, reason = "four fields")]
        let quarter = (pw - (PARTS - 1) as Unit * PAD) / PARTS as Unit;
        let parts = [0_u8, 1, 2, 3].map(|k| {
            // The client's edit height, as the value's.
            add(
                tree,
                edit_rect(Rect::new(
                    px + (quarter + PAD) * Unit::from(k),
                    edit_y,
                    quarter,
                    line_h,
                )),
                field(Some(16), None),
            )
        });
        // The kind's name (placed per kind).
        let name = add(tree, Rect::default(), field(None, None));
        let half = (w - PAD) * 0.5;
        let mut flags = Vec::new();
        for pair in FLAGS.chunks(2) {
            let ly = check_line(&mut y);
            for (col, (_, text)) in pair.iter().enumerate() {
                #[allow(clippy::cast_precision_loss, reason = "two columns")]
                let x = x0 + (half + PAD) * col as Unit;
                flags.push(add(
                    tree,
                    Rect::new(x, ly, half, check_h),
                    Box::new(CheckBox::new(
                        LabelText::eden(*text),
                        TextSource::Runtime,
                        false,
                    )),
                ));
            }
        }
        // `TBHotkey.cpp` 625 / 630: `TextDisabled` captions above the
        // two map pickers.
        let captions_y = y;
        y += CAPTION_H;
        let l7 = y;
        y += DROP_H + LINE_GAP;
        let instance = add(
            tree,
            Rect::new(x0, l7, INSTANCE_W, DROP_H),
            choice(INSTANCES),
        );
        // The row of the instance list holds GWToolbox's two map pickers
        // (`TBHotkey.cpp` 621-631, "Include maps" and "Exclude maps",
        // several maps each); the character names and the NPC range gate's
        // two boxes on the next row.
        let maps_w = ((w - INSTANCE_W - 2.0 * PAD) / 2.0).max(0.0);
        let row2 = line(&mut y);
        let maps_x = x0 + INSTANCE_W + PAD;
        let picker = |tree: &mut Tree, x: Unit, text: EdenText, help: Option<EdenText>| {
            MapPicker::add_labelled(
                tree,
                (body, Rect::new(x, l7, maps_w, DROP_H), 0),
                (
                    MapCatalog::clone(&view.maps),
                    PickerSpec::SEVERAL,
                    Vec::new(),
                ),
                (LabelText::eden(text), MAP_LABEL_W, help),
            )
        };
        // `ShowHelp` after "Include maps" (`TBHotkey.cpp` 627).
        let help = Some(EdenText::HotkeysIncludeMapsHelp);
        let maps = picker(tree, maps_x, EdenText::HotkeysIncludeMaps, help);
        let exclude_x = maps_x + maps_w + PAD;
        let maps_exclude = picker(tree, exclude_x, EdenText::HotkeysExcludeMaps, None);
        let maps_captions = [
            (maps_x, EdenText::HotkeysIncludeMapsCaption),
            (exclude_x, EdenText::HotkeysExcludeMapsCaption),
        ]
        .map(|(x, text)| {
            let l = Label::new(
                LabelText::eden(text),
                TextSource::Runtime,
                u32::MAX,
                effect::SHADOW,
                LayoutFlags(LayoutFlags::V_CENTRE | LayoutFlags::NO_WRAP),
            )
            .with_colour(super::super::widgets::GREY);
            let id = add(
                tree,
                Rect::new(x, captions_y, maps_w, CAPTION_H),
                Box::new(l),
            );
            tree.set_mouse_enabled(id, false);
            id
        });
        // `TBHotkey.cpp` 668's "Add Player Name".
        let half_w = (w - PAD) * 0.5;
        let names = add(
            tree,
            edit_rect(Rect::new(x0, row2, half_w, line_h)),
            field(None, Some(EdenText::HotkeysPlayerNamesPrompt)),
        );
        // `TBHotkey.cpp` 602-608, "Only use this
        // within N gwinches of NPC Id: M" (OURS: two prompted boxes).
        let half = ((half_w - PAD) * 0.5).max(0.0);
        let range_x = x0 + half_w + PAD;
        let range = [
            (EdenText::HotkeysNpcRangePrompt, range_x),
            (EdenText::HotkeysRangeNpcPrompt, range_x + half + PAD),
        ]
        .map(|(prompt, x)| {
            add(
                tree,
                edit_rect(Rect::new(x, row2, half, line_h)),
                field(Some(10), Some(prompt)),
            )
        });
        // `TBHotkey.cpp` 526-550: the "Hotkey Group" combo and "New Group"
        // (a drop-list row, as the instance list's).
        let group_y = y;
        y += DROP_H + LINE_GAP;
        let group = add(
            tree,
            Rect::new(x0, group_y, INSTANCE_W, DROP_H),
            choice([EdenText::HotkeysNoGroup]),
        );
        // The row's controls are the drop list's height.
        let new_group = add(
            tree,
            Rect::new(x0 + INSTANCE_W + PAD, group_y, side_w, DROP_H),
            button(LabelText::eden(EdenText::HotkeysNewGroup)),
        );
        // `TBHotkey.cpp` 552, "Label" with the hint
        // "Use description as label", after them on their row.
        let label_x = x0 + INSTANCE_W + side_w + 2.0 * PAD;
        let label = add(
            tree,
            edit_rect(Rect::new(label_x, group_y, x0 + w - label_x, DROP_H)),
            field(None, Some(EdenText::HotkeysLabelPrompt)),
        );
        let fifth = (w - 4.0 * PAD) / 5.0;
        let mut professions = Vec::new();
        for row in view.professions.chunks(5) {
            let ly = check_line(&mut y);
            for (col, &id) in row.iter().enumerate() {
                #[allow(clippy::cast_precision_loss, reason = "five columns")]
                let x = x0 + (fifth + PAD) * col as Unit;
                professions.push(add(
                    tree,
                    Rect::new(x, ly, fifth, check_h),
                    Box::new(CheckBox::new(
                        LabelText::client(id),
                        TextSource::Authored(id),
                        false,
                    )),
                ));
            }
        }
        let l10 = line(&mut y);
        let delete = add(
            tree,
            Rect::new(x0, l10, (w - 4.0 * PAD) / 5.0, line_h),
            button(LabelText::eden(EdenText::HotkeysDelete)),
        );
        // GWToolbox's Duplicate and the two arrows, after Delete;
        // Run after them, the five in fifths.
        let fifth_w = (w - 4.0 * PAD) / 5.0;
        let after = |k: Unit| x0 + (fifth_w + PAD) * k;
        let duplicate = add(
            tree,
            Rect::new(after(1.0), l10, fifth_w, line_h),
            button(LabelText::eden(EdenText::HotkeysDuplicate)),
        );
        let up = add(
            tree,
            Rect::new(after(2.0), l10, fifth_w, line_h),
            button(LabelText::eden(EdenText::HotkeysMoveUp)),
        );
        let down = add(
            tree,
            Rect::new(after(3.0), l10, fifth_w, line_h),
            button(LabelText::eden(EdenText::HotkeysMoveDown)),
        );
        let run = add(
            tree,
            Rect::new(after(4.0), l10, w - 4.0 * (fifth_w + PAD), line_h),
            button(LabelText::eden(EdenText::HotkeysRun)),
        );
        // The form's own bottom when the scale's lines make it
        // taller than [`SIZE`]: the window holds it, and the least height
        // keeps it with a shorter list.
        let design_h = (l10 + line_h + PAD - top).max(SIZE[1]);
        let [_, top, _, bottom] = client_border(WINDOW_STYLE);
        // The list's three rows inside its box.
        let least_h = design_h - list_h + 3.0 * ROW_H + bt + bb;
        set_least(tree, window, [MIN_W, least_h]);
        // The design height is the window's DEFAULT size, so the
        // default placement (`toolbox::place` below) keeps it; it had set the
        // spec's 600 back and the least height clamped it, opening the window
        // at its minimum with no room to shrink.
        if let Some(r) = tree.rect(window) {
            tree.set_default_size(window, [r.w, top + design_h + bottom]);
        }
        let design = tree
            .children(body)
            .iter()
            .filter_map(|&id| tree.rect(id).map(|r| (id, r)))
            .collect();
        let mut out = Self {
            window,
            scroll,
            body,
            design,
            design_h,
            least_w: MIN_W,
            label_w: 0.0,
            create,
            frame,
            list,
            editor: Editor {
                capture,
                keys,
                clear,
                channel,
                value,
                flags,
                instance,
                maps,
                maps_exclude,
                maps_captions,
                names,
                range,
                label,
                professions,
                delete,
                target,
                duplicate,
                up,
                down,
                run,
                parts,
                move_type,
                pet,
                toggle,
                name,
                buff,
                use_by,
                action,
                equip_name,
                equip_edit,
                group,
                new_group,
            },
            view: HotkeysView::default(),
        };
        super::super::toolbox::place(tree, window, super::super::toolbox::key::HOTKEYS);
        // Taller than the screen less a margin, it opens
        // shorter and centred, not flush with the top;
        // cut to the screen each way, the body scrolls what the list's rows
        // cannot give up (`relayout`).
        if let (Some(screen), Some(r)) = (tree.rect(tree.root()), tree.rect(window)) {
            let fit_h = (screen.h - 2.0 * SCREEN_MARGIN).max(0.0);
            if r.h > fit_h || r.w > screen.w {
                let (w, h) = (r.w.min(screen.w), r.h.min(fit_h));
                tree.set_window_rect(
                    window,
                    Rect::new(
                        ((screen.w - w) * 0.5).max(0.0),
                        ((screen.h - h) * 0.5).max(0.0),
                        w,
                        h,
                    ),
                );
            }
        }
        out.update(tree, view);
        tree.raise_top_level(window);
        out
    }
}
