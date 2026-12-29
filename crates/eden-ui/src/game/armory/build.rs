//! The window's frames and their projection of the view.

use super::super::skills_window::parts::GroupHeader;
use super::super::text::{LabelText, LayoutFlags};
use super::super::widgets::button::{Button, ButtonSkin};
use super::super::widgets::check_box::CheckBox;
use super::super::widgets::drop_list::DropList;
use super::super::widgets::edit_box::EditBox;
use super::super::widgets::label::Label;
use super::super::widgets::scroll_view::ScrollView;
use super::super::widgets::window_frame::{self, Window};
use super::super::{
    Control, DrawList, FrameId, FrameSpec, FrameView, Rect, Resources, TextSource, Tree,
    ViewportFrame,
};
use super::swatch::{ArrowFrame, ResultFrame, SwatchFrame, mix_word};
use super::tiles::TileGrid;
use super::tip::HoverTip;
use super::{
    ARMORY_DOLL, ArmoryWindow, DEFAULT_RECT, DYE_NONE, FRAME_NAME, MIN_SIZE, SectionFrames,
    WARNING_COLOUR, WINDOW_STYLE, eden_caption, eden_label, key_text, section_shown, style,
    tree_caption,
};
use super::{ArmorySection, ArmoryView, DyeTarget};
use eden_client::eden_text::EdenText;
use eden_client::ui_strings::StringKey;
use std::cell::{Cell, RefCell};

/// A label with Eden's string `text`.
fn eden_text_label(tree: &mut Tree, parent: FrameId, text: EdenText) -> FrameId {
    label(tree, parent, eden_label(text, None))
}

/// A label showing `text`.
pub(super) fn label(tree: &mut Tree, parent: FrameId, text: LabelText) -> FrameId {
    let id = tree.add(
        parent,
        FrameSpec::new(
            Rect::default(),
            Box::new(Label::new(
                text,
                TextSource::Runtime,
                u32::MAX,
                0,
                LayoutFlags(LayoutFlags::V_CENTRE),
            )),
        ),
    );
    tree.set_mouse_enabled(id, false);
    id
}

/// The search box's hint drawn clipped to its rect, as GWToolbox's
/// `InputTextWithHint` clips it to the box (`ImGui` renders the hint inside the
/// frame's clip rect) - never hidden for its width.
#[derive(Debug)]
struct SearchHint(Label);

impl Control for SearchHint {
    fn kind(&self) -> &'static str {
        "armory_search_hint"
    }

    fn draw(&self, view: &FrameView<'_>, out: &mut DrawList, res: &mut Resources) {
        let clip = super::super::text::client_clip(view).intersect(view.scale.to_device(view.rect));
        out.with_clip(clip, |o| self.0.draw(view, o, res));
    }
}

/// A the button with Eden's string `text`.
fn text_button(tree: &mut Tree, parent: FrameId, text: EdenText) -> FrameId {
    tree.add(
        parent,
        FrameSpec::new(
            Rect::default(),
            Box::new(Button::new(
                eden_label(text, None),
                TextSource::Runtime,
                ButtonSkin::Standard,
            )),
        ),
    )
}

/// A swatch.
fn swatch(tree: &mut Tree, parent: FrameId) -> FrameId {
    tree.add(
        parent,
        FrameSpec::new(
            Rect::default(),
            Box::new(SwatchFrame {
                dye: DYE_NONE,
                open: false,
            }),
        ),
    )
}

/// A label showing the string `key`.
fn key_label(tree: &mut Tree, parent: FrameId, key: Option<StringKey>) -> FrameId {
    label(tree, parent, key_text(key))
}

/// One section's frames to `s` (section `si`; `labels` the list's mode).
fn project_section(
    tree: &mut Tree,
    frames: &mut SectionFrames,
    s: &ArmorySection,
    si: usize,
    picker: Option<DyeTarget>,
    labels: bool,
) {
    let shown = section_shown(s);
    for id in [
        frames.caption,
        frames.none,
        frames.header,
        frames.arrow,
        frames.result,
    ] {
        tree.set_visible(id, shown);
    }
    for (i, &id) in frames.dyes.iter().enumerate() {
        tree.set_visible(id, shown);
        if let Some(sw) = tree.control_mut::<SwatchFrame>(id) {
            sw.dye = s.dyes.get(i).copied().unwrap_or(DYE_NONE);
            sw.open = picker == Some(DyeTarget::Section(si, i));
        }
    }
    if let Some(r) = tree.control_mut::<ResultFrame>(frames.result) {
        r.word = mix_word(s.dyes);
    }
    let count = s.tiles.len().saturating_add(s.guessed.len());
    let was = frames
        .view
        .tiles
        .len()
        .saturating_add(frames.view.guessed.len());
    if was != count || frames.view.open != s.open {
        set_header(tree, frames.header, tree_caption(s.caption, count), s.open);
    }
    let was = (frames.view.guessed.len(), frames.view.guessed_open);
    if was != (s.guessed.len(), s.guessed_open) {
        let name = eden_caption(EdenText::ArmoryGuessed, s.guessed.len());
        set_header(tree, frames.guessed_header, name, s.guessed_open);
    }
    let was = (frames.view.unnamed.len(), frames.view.unnamed_open);
    if was != (s.unnamed.len(), s.unnamed_open) {
        let name = eden_caption(EdenText::ArmoryUnnamed, s.unnamed.len());
        set_header(tree, frames.unnamed_header, name, s.unnamed_open);
    }
    let grid_shown = shown && s.open;
    let guessed_shown = grid_shown && !s.guessed.is_empty();
    let unnamed_shown = grid_shown && !s.unnamed.is_empty();
    tree.set_visible(frames.grid, grid_shown);
    tree.set_visible(frames.guessed_header, guessed_shown);
    tree.set_visible(frames.hint, guessed_shown && s.guessed_open);
    tree.set_visible(frames.guessed_grid, guessed_shown && s.guessed_open);
    tree.set_visible(frames.unnamed_header, unnamed_shown);
    tree.set_visible(frames.unnamed_grid, unnamed_shown && s.unnamed_open);
    for (grid, tiles) in [
        (frames.grid, &s.tiles),
        (frames.guessed_grid, &s.guessed),
        (frames.unnamed_grid, &s.unnamed),
    ] {
        if let Some(g) = tree.control_mut::<TileGrid>(grid) {
            if g.tiles != *tiles {
                g.tiles.clone_from(tiles);
            }
            g.labels = labels;
        }
    }
    if frames.view != *s {
        frames.view = s.clone();
    }
}

/// A check box with Eden's string `text`.
fn check_box(tree: &mut Tree, parent: FrameId, text: EdenText, on: bool) -> FrameId {
    let check = CheckBox::new(eden_label(text, None), TextSource::Runtime, on);
    tree.add(parent, FrameSpec::new(Rect::default(), Box::new(check)))
}

/// A sub-tree's header: its caption and whether it is open.
fn set_header(tree: &mut Tree, header: FrameId, name: LabelText, open: bool) {
    if let Some(h) = tree.control_mut::<GroupHeader>(header) {
        h.name = name;
        h.open = open;
    }
}

impl ArmoryWindow {
    /// Opens the window at [`DEFAULT_RECT`], locked `lt`.
    #[allow(clippy::too_many_lines, reason = "one window's frames")]
    pub fn open(tree: &mut Tree, view: &ArmoryView) -> Self {
        let screen = tree.scale().screen;
        let size = [
            DEFAULT_RECT.w.max(MIN_SIZE[0]).min(screen[0]),
            DEFAULT_RECT.h.max(MIN_SIZE[1]).min(screen[1]),
        ];
        let anchor =
            super::super::layout::frame_flags::LEFT | super::super::layout::frame_flags::TOP;
        let rect = super::super::layout::dialog_default(
            DEFAULT_RECT,
            anchor,
            super::super::layout::DIALOG_DESIGN,
            screen,
            size,
        );
        // Resizable both ways; the floor as the open size's.
        let window = window_frame::add_toolbox_window(
            tree,
            rect,
            Box::new(Window::new(
                eden_label(EdenText::ArmoryTitle, None),
                TextSource::Runtime,
                WINDOW_STYLE,
                [0; 4],
            )),
            MIN_SIZE,
            FRAME_NAME,
        );
        tree.set_toolbox_look(window);
        let add = |tree: &mut Tree, parent: FrameId, control: Box<dyn Control>| {
            tree.add(parent, FrameSpec::new(Rect::default(), control))
        };
        let status = key_label(tree, window, None);
        let profession = key_label(tree, window, view.profession);
        let same_colour = check_box(tree, window, EdenText::ArmorySameColour, view.same_colour);
        let reset = text_button(tree, window, EdenText::ArmoryReset);
        let colours = eden_text_label(tree, window, EdenText::ArmoryColours);
        let global = std::array::from_fn(|_| swatch(tree, window));
        let global_arrow = add(tree, window, Box::new(ArrowFrame));
        let global_result = add(tree, window, Box::<ResultFrame>::default());
        let campaign = add(
            tree,
            window,
            Box::new(DropList::new(
                view.campaigns.iter().map(|&c| key_text(Some(c))).collect(),
                TextSource::Runtime,
                view.campaign,
            )),
        );
        let mut edit = EditBox::new();
        edit.set_tab_stop(true);
        let search = add(tree, window, Box::new(edit));
        let search_hint = tree.add(
            window,
            FrameSpec::new(
                Rect::default(),
                Box::new(SearchHint({
                    let mut l = Label::new(
                        eden_label(EdenText::ArmorySearchHint, None),
                        TextSource::Runtime,
                        u32::MAX,
                        0,
                        LayoutFlags(LayoutFlags::V_CENTRE | LayoutFlags::NO_WRAP),
                    );
                    l.set_colour(Some(super::super::widgets::edit_box::TEXT_DISABLED));
                    l
                })),
            ),
        );
        tree.set_mouse_enabled(search_hint, false);
        let labels = check_box(tree, window, EdenText::ArmoryShowLabels, view.labels);
        let list = add(tree, window, Box::new(ScrollView::new(0.0)));
        // The match block heads the scrolled list (it never pushes the window's
        // top rows out of a short window). OURS: the wheel scrolls the list
        // over its rows too.
        tree.set_wheel_catch(list, true);
        let sections = view
            .sections
            .iter()
            .map(|s| {
                let header = |tree: &mut Tree, text: LabelText| {
                    add(
                        tree,
                        list,
                        Box::new(GroupHeader {
                            name: text,
                            open: false,
                            fixed: false,
                        }),
                    )
                };
                SectionFrames {
                    caption: key_label(tree, list, Some(s.caption.key())),
                    dyes: std::array::from_fn(|_| swatch(tree, list)),
                    arrow: add(tree, list, Box::new(ArrowFrame)),
                    result: add(tree, list, Box::<ResultFrame>::default()),
                    // Eden's: the client's "None" strings name a sort order or
                    // a filter level.
                    none: text_button(tree, list, EdenText::ArmoryNone),
                    header: header(tree, tree_caption(s.caption, 0)),
                    grid: add(tree, list, Box::<TileGrid>::default()),
                    guessed_header: header(tree, eden_caption(EdenText::ArmoryGuessed, 0)),
                    hint: eden_text_label(tree, list, EdenText::ArmoryGuessedHint),
                    guessed_grid: add(tree, list, Box::<TileGrid>::default()),
                    unnamed_header: header(tree, eden_caption(EdenText::ArmoryUnnamed, 0)),
                    unnamed_grid: add(tree, list, Box::<TileGrid>::default()),
                    view: ArmorySection {
                        caption: s.caption,
                        ..ArmorySection::default()
                    },
                }
            })
            .collect();
        let preview = add(
            tree,
            window,
            Box::new(ViewportFrame::new(ARMORY_DOLL, true)),
        );
        let style_view = add(tree, window, Box::new(ScrollView::new(0.0)));
        let style = style::StyleFrames::build(tree, style_view);
        // Last, over everything.
        let tip = add(tree, window, Box::<HoverTip>::default());
        tree.set_mouse_enabled(tip, false);
        tree.set_visible(tip, false);
        let mut out = Self {
            window,
            status,
            status_text: None,
            profession,
            profession_text: view.profession,
            same_colour,
            reset,
            colours,
            global,
            global_arrow,
            global_result,
            match_popup: Cell::new(None),
            campaign,
            search,
            search_hint,
            labels,
            list,
            sections,
            preview,
            style,
            style_view,
            picker_popup: Cell::new(None),
            open_picker: None,
            menu: RefCell::new(None),
            picked: RefCell::new(None),
            tip,
            show_labels: view.labels,
            laid_out: Cell::new([0.0; 2]),
            wrapped: Cell::new([0.0; 2]),
        };
        // Its saved place and size, then the layout over it.
        super::super::toolbox::place(tree, window, super::super::toolbox::key::ARMORY);
        out.update(tree, view);
        tree.raise_top_level(window);
        out
    }

    /// Re-projects `view`.
    pub fn update(&mut self, tree: &mut Tree, view: &ArmoryView) {
        if self.status_text != view.status {
            tree.remove(self.status);
            self.status = key_label(tree, self.window, view.status);
            if let Some(l) = tree.control_mut::<Label>(self.status) {
                l.set_colour(Some(WARNING_COLOUR));
            }
            self.status_text = view.status;
        }
        if self.profession_text != view.profession {
            tree.remove(self.profession);
            self.profession = key_label(tree, self.window, view.profession);
            self.profession_text = view.profession;
        }
        if let Some(c) = tree.control_mut::<CheckBox>(self.same_colour) {
            c.set_checked(view.same_colour);
        }
        tree.set_enabled(self.reset, view.previewing);
        for (i, &id) in self.global.iter().enumerate() {
            if let Some(s) = tree.control_mut::<SwatchFrame>(id) {
                s.dye = view.global.get(i).copied().unwrap_or(DYE_NONE);
                s.open = view.picker == Some(DyeTarget::Global(i));
            }
            tree.set_visible(id, view.same_colour);
        }
        for id in [self.colours, self.global_arrow, self.global_result] {
            tree.set_visible(id, view.same_colour);
        }
        if let Some(r) = tree.control_mut::<ResultFrame>(self.global_result) {
            r.word = mix_word(view.global);
        }
        if let Some(c) = tree.control_mut::<CheckBox>(self.labels) {
            c.set_checked(view.labels);
        }
        self.show_labels = view.labels;
        for (si, (frames, s)) in self.sections.iter_mut().zip(&view.sections).enumerate() {
            project_section(tree, frames, s, si, view.picker, view.labels);
        }
        self.open_picker = view.picker;
        let picked = match view.picker {
            Some(DyeTarget::Global(i)) => view.global.get(i).copied(),
            Some(DyeTarget::Section(s, i)) => {
                view.sections.get(s).and_then(|s| s.dyes.get(i)).copied()
            }
            None => None,
        }
        .unwrap_or(DYE_NONE);
        self.style.update(tree, view.style.as_ref());
        self.layout(tree);
        // After the layout: the popup opens at its swatch's settled rect (a
        // later move closes it as stale).
        self.sync_picker(tree, picked);
    }
}
