//! The Name page: the name entry (English), the beta boxes (`Modes`), the
//! camera help, and the creation error dialog ([`ErrorDialog`]).
//!
//! | Here | Client |
//! |---|---|
//! | [`NameFrames`] | label `0x167` style 7 colour `0xffffeab8`, then the edit, top-down with a 4-unit gap |
//! | [`NameFrames::update`] | the rule checks and the explanation |
//! | [`NAME_SOUND`] | a name change: 175334, then Create's enable |
//! | the beta boxes | the client's order Reforged, Dhuum, Melandru; `PvE` only; a 4-unit column |
//! | the camera help | text `0x1b6` white effect `0x10`, image 175120 64×128 |
//! | [`ErrorDialog`] | the client's creation error box (OK `0x17`) |
//!
//! Eden's divergences, recorded: the CJK and Korean name entry is not built;
//! the edit marks bad units through its validator; the beta boxes have no
//! tooltips and no icons; the error text omits `0x4d8`'s "(Code=NNN)" and its
//! `%str1%` stays empty; a code other than 25/29/31 shows the default text
//! ([`error_text`]). The line heights are the lines' native heights, measured
//! ([`NameFrames::measure`]; stand-ins until the strings land).
//!
//! **Typed text**: the edit's units stay in `eden-ui`; the check returns bits
//! and counts; [`NameFrames::created_name`] is the one place a name leaves,
//! into a redacted `CharacterName`, for the offline demo's new card only.

use std::cell::Cell;

use eden_client::CharacterName;
use eden_client::ui_strings::StringKey;

use super::super::super::layout::{FramePosition, frame_flags};
use super::super::super::measure::{self, Measure};
use super::super::super::skin;
use super::super::super::strings::{Shown, StringState, TextSlot, shown};
use super::super::super::text::{LabelText, LayoutFlags, TextRequest, effect, frame_text};
use super::super::super::ui_art::RichText;
use super::super::super::widgets::button::{self, Button, ButtonSkin};
use super::super::super::widgets::check_box::{self, CheckBox};
use super::super::super::widgets::edit_box::{self, EditBox, EditStyle};
use super::super::super::widgets::label::Label;
use super::super::super::widgets::window_frame::{self, Window};
use super::super::super::{
    Blend, Control, DrawList, FrameEvent, FrameId, FrameSpec, FrameView, Notify, Rect, Resources,
    TextSource, Tree, UiScale, UiSound, Unit,
};
use super::super::char_select::text_height;
use super::art;
use super::context::flag;
use super::name_rules::{self, NameCheck, fail};

/// The creator's change sound.
pub const NAME_SOUND: UiSound = UiSound { file_id: 175_334 };
/// The name edit's style for a character name: it capitalises each word (the
/// guild tag's style is `0x922300`).
pub const EDIT_STYLE: u32 = 0x92_e300;
/// The gap between the name heading and the creator.
pub const GAP: Unit = 4.0;
/// The page's width (`[CharCreate-StateName]` `Name = 20,84,410,0,lzt`).
pub const WIDTH: Unit = 410.0;
/// The entry's default text height; its lines are spaced by halves and wholes
/// of it: the Body line at the default scale (the default text style).
/// [`NameFrames::layout`] takes it at the tree's scale ([`text_h`]).
pub const TEXT_H: Unit = 12.0;

/// [`TEXT_H`] at `scale`.
pub fn text_h(scale: &UiScale) -> Unit {
    text_height(u32::MAX, scale)
}
/// A rule check's tick, one image-list cell.
pub const RULE_ICON: Unit = 32.0;
/// The rule-check image list (`fileId 157942`): 32² cells in 64², pass cell 1,
/// fail cell 3.
pub const RULE_ICONS: u32 = 157_942;
/// The rule-check cells: pass, fail.
pub const RULE_PASS: u32 = 1;
/// See [`RULE_PASS`].
pub const RULE_FAIL: u32 = 3;
/// The beta boxes' icons (`fileId 386816`): 64² cells in 256 × 64.
pub const MODE_ICONS: u32 = 386_816;
/// A mode icon's cell by mode-icon id.
pub const MODE_ICON_CELLS: [u32; 4] = [2, 3, 0, 1];
/// The slot a beta box keeps between its tick and its label for the icon:
/// `2 · gap + glyph` = 26, so the label starts 44 in and the box's native size
/// is `[text + 44, max(text, 18)]`.
pub const MODE_ICON_SLOT: Unit = 2.0 * check_box::CHECK_GAP + check_box::CHECK_SIZE;
/// The beta boxes' stand-in native size until a label lands.
const MODE_STAND_IN: [Unit; 2] = [236.0, check_box::CHECK_SIZE];
/// The colour of the name heading.
pub const HEADING_COLOUR: [u8; 4] = [0xff, 0xea, 0xb8, 0xff];

/// The client strings.
pub mod text {
    /// "Character Name".
    pub const HEADING: u32 = 0x167;
    /// The English guideline.
    pub const GUIDELINE: u32 = 0x498;
    /// "…may use up to %num1% more character(s)."
    pub const VACANT: u32 = 0x493;
    /// "…maximum number of characters allowed."
    pub const AT_MAX: u32 = 0x494;
    /// "This name is using too many characters."
    pub const TOO_MANY: u32 = 0x495;
    /// Rule `0x1` pass / fail (`%num1%` = the maximum).
    pub const MAX_PASS: u32 = 0x49c;
    /// See [`MAX_PASS`].
    pub const MAX_FAIL: u32 = 0x49b;
    /// Rule `0x2` pass / fail (`%num1%` = the minimum).
    pub const MIN_PASS: u32 = 0x49e;
    /// See [`MIN_PASS`].
    pub const MIN_FAIL: u32 = 0x49d;
    /// Rule `0x30` pass / fail.
    pub const CHARSET_PASS: u32 = 0x4ae;
    /// See [`CHARSET_PASS`].
    pub const CHARSET_FAIL: u32 = 0x4ad;
    /// The camera help.
    pub const CAMERA_HELP: u32 = 0x1b6;
    /// "OK".
    pub const OK: u32 = 0x17;
}

/// The camera help's image.
pub const CAMERA_HELP_ART: u32 = 175_120;

/// The beta boxes, top to bottom (the client's order): label, context flag
/// and mode-icon id.
pub const MODES: [(u32, u32, u8); 3] = [
    (0x137b0, flag::REFORGED, 3),
    (0x137ae, flag::DHUUM, 0),
    (0x13806, flag::MELANDRU, 1),
];

/// A creation rejection's text: 25, 29 and 31 have their own; any other code
/// takes the error's default text (`eden_client::net_error`; a composed text
/// shows its outer string only).
pub const fn error_text(code: u32) -> u32 {
    use eden_client::net_error;
    match code {
        25 => 0x4f9,
        29 => 0x4fa,
        31 => 0x4fb,
        _ => match net_error::default_text(code) {
            Some(id) => id,
            None => match net_error::composite_text(code) {
                Some((outer, _)) => outer,
                None => net_error::DEFAULT_TEXT,
            },
        },
    }
}

/// The edit's validator: the units the America name check marks bad, and every
/// unit past the read buffer. The edit has no cap: its maximum stays `0xffff`.
fn mark_bad(units: &[u16]) -> Vec<bool> {
    let check = name_rules::validate_character_name(units);
    (0..units.len())
        .map(|i| i >= name_rules::READ_UNITS || check.bad.is_bad(i))
        .collect()
}

/// A line of client text whose key changes, with an optional pass/fail mark.
///
/// A new key's string is asked of the service and lands frames later; until
/// it does, the line keeps drawing the last text that landed (the slot's
/// hold, `strings` module doc) and that text's mark, as the client never shows
/// a blank line. Eden's: without the hold, every keystroke on the Name page
/// blanked the rule lines.
///
/// **One slot for every key**: its band generation only grows, so a new
/// count never reuses the last count's band (the cache keys bands by frame,
/// generation and run position, never text). A fresh slot per key restarted
/// at generation 1 and kept drawing "14" after "13" landed.
#[derive(Debug)]
pub struct KeyLine {
    slot: TextSlot,
    style: u32,
    colour: Option<[u8; 4]>,
    mark: Option<bool>,
    /// The mark that came with the last key that landed, drawn with the
    /// held text while the current key is pending.
    #[allow(
        clippy::option_option,
        reason = "outer: whether a key landed; inner: that key's optional mark"
    )]
    landed_mark: Cell<Option<Option<bool>>>,
    /// Its native height as [`Self::measure`] last found it.
    native_h: Option<Unit>,
}

/// The gap between a rule's tick and its text: none on desktop. The tick, then
/// the text, both left and centred vertically.
const MARK_GAP: Unit = 0.0;

impl KeyLine {
    /// A line showing `key` in `style`.
    pub fn new(key: StringKey, style: u32, colour: Option<[u8; 4]>) -> Self {
        Self {
            slot: TextSlot::new(key),
            style,
            colour,
            mark: None,
            landed_mark: Cell::new(None),
            native_h: None,
        }
    }

    /// Measures its native height at `width` (the frame's native size): the
    /// text wrapped there, and for a rule check the tick and the text side by
    /// side, `max(32, text)`, no gap. Keeps the last height while the current
    /// key is pending.
    pub fn measure(&mut self, res: &mut Resources, scale: &UiScale, width: Unit) {
        let width = if self.mark.is_some() {
            width - RULE_ICON - MARK_GAP
        } else {
            width
        };
        let Some((text, _)) = shown(&self.slot, res.strings()) else {
            return;
        };
        let [_, h] = measure::text_size(
            res,
            scale,
            text.rich(),
            &[],
            Measure::wrapped(self.style, width.max(1.0)),
        );
        self.native_h = Some(if self.mark.is_some() {
            h.max(RULE_ICON)
        } else {
            h
        });
    }

    /// The height [`Self::measure`] found, if any.
    pub fn native_height(&self) -> Option<Unit> {
        self.native_h
    }

    /// Shows `key` with `mark`.
    pub fn set(&mut self, key: StringKey, mark: Option<bool>) {
        self.slot.set_key(key);
        self.mark = mark;
    }

    /// The key shown.
    pub fn key(&self) -> StringKey {
        self.slot.key()
    }

    /// The mark shown.
    pub fn mark(&self) -> Option<bool> {
        self.mark
    }

    /// The text to draw (the slot holds the last landed one while the key is
    /// pending) and the mark: the last landed key's, or the current one
    /// before anything landed.
    fn refresh(&self, res: &mut Resources) -> (Option<(Shown, u32)>, Option<bool>) {
        if !matches!(res.strings().get(self.slot.key()), StringState::Pending) {
            self.landed_mark.set(Some(self.mark));
        }
        let mark = self.landed_mark.get().unwrap_or(self.mark);
        (shown(&self.slot, res.strings()), mark)
    }
}

impl Control for KeyLine {
    fn kind(&self) -> &'static str {
        "key_line"
    }

    fn text_source(&self) -> TextSource {
        match self.slot.key() {
            StringKey::Id(id) | StringKey::Numbered { id, .. } => TextSource::Authored(id),
            _ => TextSource::None,
        }
    }

    fn draw(&self, view: &FrameView<'_>, out: &mut DrawList, res: &mut Resources) {
        let (text, mark) = self.refresh(res);
        let mut r = view.rect;
        if let Some(pass) = mark {
            let m = Rect::new(r.x, r.y + (r.h - RULE_ICON) * 0.5, RULE_ICON, RULE_ICON);
            let cell = skin::ImageCell {
                index: if pass { RULE_PASS } else { RULE_FAIL },
                cell: [32, 32],
                sheet: [64, 64],
            };
            skin::image(
                out,
                res,
                RULE_ICONS,
                Some(cell),
                m,
                view.scale,
                [255; 4],
                Blend::Alpha,
            );
            // The text at its native size, centred vertically.
            let skip = RULE_ICON + MARK_GAP;
            r = Rect::new(r.x + skip, r.y, (r.w - skip).max(0.0), r.h);
        }
        let flags = if mark.is_some() {
            LayoutFlags::V_CENTRE
        } else {
            0
        };
        let Some((text, generation)) = text else {
            return;
        };
        let req = TextRequest {
            text: text.rich(),
            rect: r,
            style: self.style,
            extra_effects: 0,
            colour: self.colour,
            flags: LayoutFlags(flags),
            hovered_anchor: None,
            slots: &[],
            frame: view.id,
            generation,
        };
        frame_text(out, res, &req, &FrameView::new(view.id, r, view.scale));
    }
}

/// A fixed image (`CameraHelp`'s help), or one cell of an image list (the
/// error dialog's icon).
#[derive(Debug)]
pub struct ImageFrame {
    art: u32,
    cell: Option<skin::ImageCell>,
}

impl ImageFrame {
    /// Cell `index` of a 64² image list four cells wide (the
    /// message-box icons, [`ERROR_ICONS`]).
    #[must_use]
    pub const fn cell(art: u32, index: u32) -> Self {
        Self {
            art,
            cell: Some(skin::ImageCell {
                index,
                cell: [64, 64],
                sheet: [256, 64],
            }),
        }
    }
}

impl Control for ImageFrame {
    fn kind(&self) -> &'static str {
        "image"
    }

    fn draw(&self, view: &FrameView<'_>, out: &mut DrawList, res: &mut Resources) {
        skin::image(
            out,
            res,
            self.art,
            self.cell,
            view.rect,
            view.scale,
            [255; 4],
            Blend::Alpha,
        );
    }
}

/// The line heights until their strings land: heading, edit, guideline,
/// explanation, three rules (each a tick high). Each line then takes its
/// native height: the heading and the texts measured wrapped at the page's
/// inner width ([`KeyLine::measure`]), the edit [`edit_box::native_height`].
const HEIGHTS: [Unit; 7] = [24.0, 26.0, 60.0, 20.0, RULE_ICON, RULE_ICON, RULE_ICON];
/// The lines top-down with the gap above each, in fixed units and in creator
/// text heights ([`text_h`]): 4 after the heading; the edit, half a text
/// height, the explanation, a whole one, the guideline, then half a one above
/// each rule check.
const ORDER: [(usize, Unit, Unit); 7] = [
    (0, 0.0, 0.0),
    (1, GAP, 0.0),
    (3, 0.0, 0.5),
    (2, 0.0, 1.0),
    (4, 0.0, 0.5),
    (5, 0.0, 0.5),
    (6, 0.0, 0.5),
];
/// The camera help's children are placed by form `CharCreate-CameraHelp` inside
/// the pregame panel, so these `lt` rows sit in the panel's client rect
/// ([`art::PANEL_MARGINS`]): `TxtHelp = 100,10,180,150,lt`.
const HELP_TEXT: [Unit; 4] = [100.0, 10.0, 180.0, 150.0];
/// `ImgHelp = 0,0,64,128,lt` (the same form).
const HELP_IMAGE: [Unit; 4] = [0.0, 0.0, 64.0, 128.0];

/// Sets `id`'s rect when it changed.
fn set_rect(tree: &mut Tree, id: FrameId, r: Rect) {
    if tree.rect(id) != Some(r) {
        tree.set_rect(id, r);
    }
}

/// A frame drawing the pregame panel over its rect: `Name`, `CameraHelp` and
/// `Modes`.
#[derive(Debug, Default)]
pub struct PanelFrame;

impl Control for PanelFrame {
    fn kind(&self) -> &'static str {
        "pregame_panel"
    }

    fn draw(&self, view: &FrameView<'_>, out: &mut DrawList, res: &mut Resources) {
        if view.rect.w > 0.0 && view.rect.h > 0.0 {
            art::pregame_panel(out, res, view.rect, view.scale, u8::MAX);
        }
    }
}

/// The mode toggle: a check button, its mode icon and its label, left to right.
///
/// The icon is a square as high as the box, centred in [`MODE_ICON_SLOT`]
/// after the tick, at the box's top.
#[derive(Debug)]
pub struct ModeToggle {
    check: CheckBox,
    icon: u8,
    label: Label,
    label_id: u32,
    /// Its native size as [`NameFrames::measure`] last found it.
    native: Option<[Unit; 2]>,
}

impl ModeToggle {
    /// A box labelled `label` with mode icon `icon` (mode-icon id).
    pub fn new(label: u32, icon: u8) -> Self {
        Self {
            check: CheckBox::new(RichText::default(), TextSource::Authored(label), false),
            icon,
            label: Label::new(
                LabelText::client(label),
                TextSource::Authored(label),
                u32::MAX,
                0,
                LayoutFlags(LayoutFlags::V_CENTRE),
            ),
            label_id: label,
            native: None,
        }
    }

    /// Whether it is ticked.
    pub fn checked(&self) -> bool {
        self.check.checked()
    }

    /// Measures its native size: the label on one line (as a check button
    /// measures, soft shadow and mnemonic), plus the tick and the icon slot,
    /// at least a tick high. Keeps the last size while the label is pending.
    fn measure(&mut self, res: &mut Resources, scale: &UiScale) {
        let m = Measure::line(u32::MAX).effects(effect::SOFT_SHADOW | effect::MNEMONIC);
        if let Some([w, h]) = measure::string_size(res, scale, self.label_id, m) {
            self.native = Some([
                w + check_box::CHECK_SIZE + MODE_ICON_SLOT,
                h.max(check_box::CHECK_SIZE),
            ]);
        }
    }
}

impl Control for ModeToggle {
    fn kind(&self) -> &'static str {
        "mode_toggle"
    }

    fn text_source(&self) -> TextSource {
        self.check.text_source()
    }

    fn draw(&self, view: &FrameView<'_>, out: &mut DrawList, res: &mut Resources) {
        let (glyph, rest) = check_box::check_rects(view.rect);
        let cell = skin::ImageCell {
            index: check_box::check_cell(view.enabled, self.check.checked(), false),
            cell: [21, 21],
            sheet: [128, 32],
        };
        skin::image(
            out,
            res,
            check_box::CHECK_GLYPHS,
            Some(cell),
            glyph,
            view.scale,
            [255; 4],
            Blend::Alpha,
        );
        let side = view.rect.h;
        let icon = Rect::new(
            view.rect.x + check_box::CHECK_SIZE + (MODE_ICON_SLOT - side) * 0.5,
            view.rect.y,
            side,
            side,
        );
        if let Some(&index) = MODE_ICON_CELLS.get(usize::from(self.icon)) {
            let cell = skin::ImageCell {
                index,
                cell: [64, 64],
                sheet: [256, 64],
            };
            skin::image(
                out,
                res,
                MODE_ICONS,
                Some(cell),
                icon,
                view.scale,
                [255; 4],
                Blend::Alpha,
            );
        }
        let skip = check_box::CHECK_SIZE + MODE_ICON_SLOT;
        let text = Rect::new(
            view.rect.x + skip,
            rest.y,
            (view.rect.w - skip).max(0.0),
            rest.h,
        );
        self.label
            .draw(&FrameView::new(view.id, text, view.scale), out, res);
    }

    fn event(&mut self, view: &FrameView<'_>, ev: FrameEvent) -> Option<Notify> {
        self.check.event(view, ev)
    }
}

/// The Name page's frames.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct NameFrames {
    /// Heading, edit, guideline, explanation, three rules, under `Name`.
    pub lines: Vec<FrameId>,
    /// The edit box.
    pub edit: Option<FrameId>,
    /// The beta boxes under `Modes` (none for a `PvP` character), with their
    /// context flags.
    pub modes: Vec<(FrameId, u32)>,
    /// The camera help's text and image.
    pub help: Vec<FrameId>,
}

impl NameFrames {
    /// Builds the page under `name`, the boxes under `modes` (`PvE` only) and
    /// the camera help under `help`.
    pub fn build(tree: &mut Tree, [name, modes, help]: [FrameId; 3], pvp: bool) -> Self {
        let mut lines = Vec::new();
        let mut edit = None;
        for i in 0..HEIGHTS.len() {
            let control: Box<dyn Control> = match i {
                0 => Box::new(KeyLine::new(
                    StringKey::Id(text::HEADING),
                    7,
                    Some(HEADING_COLOUR),
                )),
                1 => {
                    let mut e = EditBox::new();
                    e.set_style(EditStyle::from_bits(EDIT_STYLE));
                    e.set_validator(Some(mark_bad));
                    Box::new(e)
                }
                2 => Box::new(KeyLine::new(StringKey::Id(text::GUIDELINE), u32::MAX, None)),
                _ => Box::new(KeyLine::new(StringKey::Id(0), u32::MAX, None)),
            };
            let id = tree.add(
                name,
                FrameSpec::new(Rect::new(0.0, 0.0, WIDTH, 20.0), control),
            );
            tree.set_identity(id, Some(u32::try_from(i).unwrap_or(0)), None);
            if i == 1 {
                edit = Some(id);
            } else {
                tree.set_mouse_enabled(id, false);
            }
            lines.push(id);
        }
        let mut boxes = Vec::new();
        if !pvp {
            for (label, ctx_flag, icon) in MODES {
                let id = tree.add(
                    modes,
                    FrameSpec::new(
                        Rect::new(0.0, 0.0, MODE_STAND_IN[0], MODE_STAND_IN[1]),
                        Box::new(ModeToggle::new(label, icon)),
                    ),
                );
                boxes.push((id, ctx_flag));
            }
        }
        let [l, t, _, _] = art::PANEL_MARGINS;
        let [help_x, help_y, help_w, help_h] = HELP_TEXT;
        let [image_x, image_y, image_w, image_h] = HELP_IMAGE;
        let help_text = tree.add(
            help,
            FrameSpec::new(
                Rect::new(l + help_x, t + help_y, help_w, help_h),
                Box::new(
                    Label::new(
                        LabelText::client(text::CAMERA_HELP),
                        TextSource::Authored(text::CAMERA_HELP),
                        u32::MAX,
                        0x10,
                        LayoutFlags(0),
                    )
                    .with_colour([255; 4]),
                ),
            ),
        );
        let help_image = tree.add(
            help,
            FrameSpec::new(
                Rect::new(l + image_x, t + image_y, image_w, image_h),
                Box::new(ImageFrame {
                    art: CAMERA_HELP_ART,
                    cell: None,
                }),
            ),
        );
        for id in [help_text, help_image] {
            tree.set_mouse_enabled(id, false);
        }
        let out = Self {
            lines,
            edit,
            modes: boxes,
            help: vec![help_text, help_image],
        };
        out.update(tree, &name_rules::validate_character_name(&[]));
        out
    }

    /// The page's layout inside the panel's margins: the lines top-down in
    /// `name` (`ORDER`), the boxes 4 apart in `modes`, and both frames' heights
    /// to their content (their forms give 0).
    pub fn layout(&self, tree: &mut Tree, [name, modes]: [FrameId; 2]) {
        let [left, top, right, bottom] = art::PANEL_MARGINS;
        let inner = WIDTH - left - right;
        let scale = *tree.scale();
        let h = text_h(&scale);
        let mut at = top;
        for (i, gap, gap_h) in ORDER {
            let (Some(&id), Some(&stand_in)) = (self.lines.get(i), HEIGHTS.get(i)) else {
                continue;
            };
            let height = if Some(id) == self.edit {
                edit_box::native_height(&scale)
            } else {
                tree.control_mut::<KeyLine>(id)
                    .and_then(|l| l.native_height())
                    .unwrap_or(stand_in)
            };
            at += gap + gap_h * h;
            set_rect(tree, id, Rect::new(left, at, inner, height));
            at += height;
        }
        let name_h = at + bottom;
        // The boxes' column: the panel's left and bottom margins (8 and 14) are
        // gaps on top of the content rect, and the frame's native size is the
        // layout's plus the margins.
        let (gap_x, gap_y) = (left, bottom);
        let mut at = top + gap_y;
        let mut modes_w: Unit = 0.0;
        for (n, &(id, _)) in self.modes.iter().enumerate() {
            if n > 0 {
                at += GAP;
            }
            let [w, h] = tree
                .control_mut::<ModeToggle>(id)
                .and_then(|t| t.native)
                .unwrap_or(MODE_STAND_IN);
            set_rect(tree, id, Rect::new(left + gap_x, at, w, h));
            at += h;
            modes_w = modes_w.max(w);
        }
        let modes_h = if self.modes.is_empty() {
            0.0
        } else {
            at + bottom
        };
        for (id, width, height) in [
            (name, WIDTH, name_h),
            (modes, gap_x + modes_w + left + right, modes_h),
        ] {
            if let Some(cur) = tree.rect(id) {
                set_rect(tree, id, Rect::new(cur.x, cur.y, width, height));
            }
        }
    }

    /// Measures the text lines' native heights in the current language and
    /// scale, for the next [`Self::layout`] (a line whose string is pending
    /// keeps its last height, or its stand-in).
    pub fn measure(&self, tree: &mut Tree, res: &mut Resources) {
        let [left, _, right, _] = art::PANEL_MARGINS;
        let inner = WIDTH - left - right;
        let scale = *tree.scale();
        for &id in &self.lines {
            if let Some(line) = tree.control_mut::<KeyLine>(id) {
                line.measure(res, &scale, inner);
            }
        }
        for &(id, _) in &self.modes {
            if let Some(toggle) = tree.control_mut::<ModeToggle>(id) {
                toggle.measure(res, &scale);
            }
        }
    }

    /// The check of what is typed now.
    pub fn check(&self, tree: &mut Tree) -> NameCheck {
        self.edit
            .and_then(|id| tree.control_mut::<EditBox>(id))
            .map_or_else(
                || name_rules::validate_character_name(&[]),
                |e| name_rules::validate_character_name(e.typed_units()),
            )
    }

    /// The rules and the explanation for `check`.
    pub fn update(&self, tree: &mut Tree, check: &NameCheck) {
        let failed = check.failed;
        let max = u32::try_from(name_rules::MAX_LEN).unwrap_or(0);
        let min = u32::try_from(name_rules::MIN_LEN).unwrap_or(0);
        let vacant = u32::try_from(check.vacant).unwrap_or(0);
        let explanation = if failed & fail::TOO_LONG != 0 {
            StringKey::Id(text::TOO_MANY)
        } else if vacant == 0 {
            StringKey::Id(text::AT_MAX)
        } else {
            StringKey::numbered(text::VACANT, &[vacant]).unwrap_or(StringKey::Id(text::VACANT))
        };
        let rule = |pass: bool, ok: u32, bad: u32, num: Option<u32>| {
            let id = if pass { ok } else { bad };
            let key = num
                .and_then(|n| StringKey::numbered(id, &[n]))
                .unwrap_or(StringKey::Id(id));
            (key, Some(pass))
        };
        let rows = [
            (explanation, None),
            rule(
                failed & fail::TOO_LONG == 0,
                text::MAX_PASS,
                text::MAX_FAIL,
                Some(max),
            ),
            rule(
                failed & fail::TOO_SHORT == 0,
                text::MIN_PASS,
                text::MIN_FAIL,
                Some(min),
            ),
            rule(
                failed & (fail::CHARSET | fail::DIGIT) == 0,
                text::CHARSET_PASS,
                text::CHARSET_FAIL,
                None,
            ),
        ];
        for (&id, (key, mark)) in self.lines.iter().skip(3).zip(rows) {
            if let Some(line) = tree.control_mut::<KeyLine>(id) {
                line.set(key, mark);
            }
        }
    }

    /// The beta box `id`'s context flag.
    pub fn mode_flag(&self, id: FrameId) -> Option<u32> {
        self.modes.iter().find(|(m, _)| *m == id).map(|&(_, f)| f)
    }

    /// The typed name as the offline demo's new card carries it: the edit's
    /// units into a redacted [`CharacterName`], never logged, persisted or
    /// shown in `Debug`. `None` unless the check passes.
    pub fn created_name(&self, tree: &mut Tree) -> Option<CharacterName> {
        let edit = tree.control_mut::<EditBox>(self.edit?)?;
        let units = edit.typed_units();
        if !name_rules::validate_character_name(units).valid() {
            return None;
        }
        Some(CharacterName::new(String::from_utf16_lossy(units)))
    }

    /// The typed name's units, as `CtoS 139` would carry them, for the
    /// offline session's create (`Flow::create_offline`): content, never
    /// logged. `None` unless the check passes.
    pub fn created_units(&self, tree: &mut Tree) -> Option<Vec<u16>> {
        let edit = tree.control_mut::<EditBox>(self.edit?)?;
        let units = edit.typed_units();
        name_rules::validate_character_name(units)
            .valid()
            .then(|| units.to_vec())
    }
}

/// The creation error dialog: the message and OK, modal and centred, as frame
/// `0x12` under the screen.
///
/// A captionless box (border `[14, 10, 14, 16]`):
/// - parts: the "!" cell of [`ERROR_ICONS`]; the message (left, top, wrapping);
///   one button, "OK" (default and cancel; at least 4.5 × label height wide).
/// - size, content units: the message is first measured 314 wide (400 wide
///   with the icon); the button at least 120 wide; the icon 56² at the top
///   left, 10 after it; 14 above the button; 10 at the top and 20 at the right.
///   The box is `max(text + 86, button, 330)` × `max(text + 10, 56) + 14 +
///   button`, at least 130 high.
/// - placement: the button at the bottom right, the icon at the top left, the
///   message at `(66, 10)` wrapped at `w − 86`.
#[derive(Debug, PartialEq, Eq)]
pub struct ErrorDialog {
    /// The window.
    pub window: FrameId,
    /// OK.
    pub ok: FrameId,
    /// The message.
    message: FrameId,
    /// The icon.
    icon: FrameId,
    /// The message's string.
    text: StringKey,
}

/// The dialog's code under the screen frame.
pub const ERROR_CODE: u32 = 0x12;
/// The message-box icons: 64² cells in 256 × 64: "!", "?", a gift.
pub const ERROR_ICONS: u32 = 144_535;
/// The message box's metrics.
pub mod msg_box {
    use super::Unit;
    /// The width the query starts from, plus the icon's 40.
    pub const BASE_W: Unit = 400.0;
    /// The icon's side.
    pub const ICON: Unit = 56.0;
    /// Trimmed after the icon (left).
    pub const ICON_GAP: Unit = 10.0;
    /// Trimmed above the buttons without an edit.
    pub const BUTTON_GAP: Unit = 14.0;
    /// Trimmed at the top.
    pub const TOP: Unit = 10.0;
    /// Trimmed at the right with the icon.
    pub const RIGHT: Unit = 20.0;
    /// A button's minimum width.
    pub const BUTTON_MIN_W: Unit = 120.0;
    /// The answer's floor.
    pub const MIN: [Unit; 2] = [330.0, 130.0];
    /// The OK button's style word (`0x446300`).
    pub const OK_STYLE: u32 = 0x44_6300;
    /// The left of the message: the icon and its gap.
    pub const TEXT_X: Unit = ICON + ICON_GAP;
}

/// The message box's size query and placement for one button: `text` measures the
/// message wrapped at a width, `ok` is the button's native size. Returns the content
/// size and the icon, message and OK rects, content-relative and top-down.
fn error_layout(mut text: impl FnMut(Unit) -> [Unit; 2], ok: [Unit; 2]) -> ([Unit; 2], [Rect; 3]) {
    use msg_box::{BASE_W, BUTTON_GAP, BUTTON_MIN_W, ICON, MIN, RIGHT, TEXT_X, TOP};
    let ok_w = ok[0].max(BUTTON_MIN_W);
    let [tw, th] = text(BASE_W - TEXT_X - RIGHT);
    let w = (tw + TEXT_X + RIGHT).max(ok_w).max(MIN[0]);
    let h = ((th + TOP).max(ICON) + BUTTON_GAP + ok[1]).max(MIN[1]);
    let [pw, ph] = text((w - TEXT_X - RIGHT).max(1.0));
    let rects = [
        Rect::new(0.0, 0.0, ICON, ICON),
        Rect::new(TEXT_X, TOP, pw, ph),
        Rect::new(w - ok_w, h - ok[1], ok_w, ok[1]),
    ];
    ([w, h], rects)
}

/// OK's native size from its label's (`None` while pending: one line high).
fn ok_native(label: Option<[Unit; 2]>, scale: &UiScale) -> [Unit; 2] {
    let label = label.unwrap_or([0.0, text_height(u32::MAX, scale)]);
    button::native_size(label, msg_box::OK_STYLE, 0.0)
}

impl ErrorDialog {
    /// Opens the dialog for rejection `code` over everything, at its size
    /// before the strings land ([`Self::relayout`] then measures them).
    pub fn open(tree: &mut Tree, code: u32) -> Self {
        Self::open_text(
            tree,
            StringKey::Id(error_text(code)),
            (ERROR_CODE, "CharCreateError"),
        )
    }

    /// The same box for any message `text`, as the frame `(code, name)` (for other
    /// callers: the login's failed sign-in).
    pub fn open_text(tree: &mut Tree, text: StringKey, (code, name): (u32, &'static str)) -> Self {
        // The window is modal: nothing beneath takes a click.
        let window = window_frame::add_dialog(
            tree,
            tree.root(),
            Rect::default(),
            Box::new(Window::untitled()),
            true,
            (Some(code), Some(name)),
        );
        let flags = frame_flags::LEFT | frame_flags::TOP;
        let icon = tree.add_anchored(
            window,
            FrameSpec::new(
                Rect::default(),
                Box::new(ImageFrame {
                    art: ERROR_ICONS,
                    cell: Some(skin::ImageCell {
                        index: 0,
                        cell: [64, 64],
                        sheet: [256, 64],
                    }),
                }),
            ),
            flags,
        );
        tree.set_identity(icon, Some(0), None);
        let message = tree.add_anchored(
            window,
            FrameSpec::new(
                Rect::default(),
                Box::new(Label::new(
                    LabelText::Client(TextSlot::new(text)),
                    TextSource::Authored(text.id()),
                    u32::MAX,
                    0,
                    LayoutFlags(0),
                )),
            ),
            flags,
        );
        tree.set_identity(message, Some(1), None);
        for f in [icon, message] {
            tree.set_mouse_enabled(f, false);
        }
        let ok = tree.add_anchored(
            window,
            FrameSpec::new(
                Rect::default(),
                Box::new(
                    Button::new(
                        LabelText::client(text::OK),
                        TextSource::Authored(text::OK),
                        ButtonSkin::of_style(msg_box::OK_STYLE),
                    )
                    .with_style(msg_box::OK_STYLE),
                ),
            ),
            flags,
        );
        tree.set_identity(ok, Some(5), None);
        tree.raise_top_level(window);
        // The client focuses OK. The modal add already cleared the focus, and
        // Eden's buttons take none (`Control::focusable`), so this leaves it
        // clear; Enter and Escape reach OK as its default and cancel.
        tree.set_key_focus(Some(ok));
        let dialog = Self {
            window,
            ok,
            message,
            icon,
            text,
        };
        let scale = *tree.scale();
        let (size, rects) = error_layout(|_| [0.0; 2], ok_native(None, &scale));
        dialog.apply(tree, size, rects);
        dialog
    }

    /// Re-sizes the dialog to its strings as measured now (they land after
    /// the open; a language switch changes them).
    pub fn relayout(&self, tree: &mut Tree, res: &mut Resources) {
        let scale = *tree.scale();
        let label = Measure::line(u32::MAX).effects(effect::SOFT_SHADOW | effect::MNEMONIC);
        let ok = ok_native(measure::string_size(res, &scale, text::OK, label), &scale);
        let text = LabelText::Client(TextSlot::new(self.text));
        let (size, rects) = error_layout(
            |w| {
                measure::label_size(res, &scale, &text, &[], Measure::wrapped(u32::MAX, w))
                    .unwrap_or([0.0; 2])
            },
            ok,
        );
        self.apply(tree, size, rects);
    }

    /// Centres the window for a content `size` (plus the client border) and
    /// places the icon, the message and OK.
    #[allow(
        clippy::many_single_char_names,
        reason = "the border's l, t, r, b and w, h"
    )]
    fn apply(&self, tree: &mut Tree, size: [Unit; 2], [icon, message, ok]: [Rect; 3]) {
        let [l, t, r, b] = window_frame::client_border(0);
        let [w, h] = [size[0] + l + r, size[1] + t + b];
        let screen = tree.rect(tree.root()).unwrap_or_default();
        let rect = Rect::new(
            ((screen.w - w) * 0.5).trunc(),
            ((screen.h - h) * 0.5).trunc(),
            w,
            h,
        );
        let flags = frame_flags::LEFT | frame_flags::TOP;
        let root = tree.content_size(tree.root());
        if tree.rect(self.window) != Some(rect) {
            tree.set_position(self.window, FramePosition::from_rect(rect, root, flags));
        }
        for (id, r) in [(self.icon, icon), (self.message, message), (self.ok, ok)] {
            tree.set_position(id, FramePosition::from_rect(r, size, flags));
        }
    }

    /// Closes it.
    pub fn close(self, tree: &mut Tree) {
        tree.remove(self.window);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// A rule line keeps its last landed text and mark while the next
    /// key's string is pending, and skips a key that never landed.
    #[test]
    fn a_key_line_holds_its_last_text_until_the_next_lands() {
        use eden_client::ui_strings::{Landed, UiText};
        let mut res = crate::game::test_support::resources();
        let land = |res: &mut Resources, key: StringKey| {
            let epoch = res.strings().epoch();
            res.strings().land(Landed {
                key,
                epoch,
                result: Ok(std::sync::Arc::new(UiText::from_rich(RichText::plain("x")))),
            });
        };
        let [a, b, c] = [1, 2, 3].map(|n| {
            StringKey::numbered(text::VACANT, &[n]).unwrap_or(StringKey::Id(text::VACANT))
        });
        // The mark and the shown text's band generation.
        let refresh = |line: &KeyLine, res: &mut Resources| {
            let (text, mark) = line.refresh(res);
            (mark, text.map(|(_, g)| g))
        };
        let mut line = KeyLine::new(a, u32::MAX, None);
        line.set(a, Some(true));
        assert_eq!(
            refresh(&line, &mut res),
            (Some(true), None),
            "nothing held yet, no text yet"
        );
        land(&mut res, a);
        let (mark, ga) = refresh(&line, &mut res);
        assert_eq!(mark, Some(true));
        assert!(ga.is_some(), "a landed");
        line.set(b, Some(false));
        assert_eq!(
            refresh(&line, &mut res),
            (Some(true), ga),
            "a, held while b is pending"
        );
        line.set(c, None);
        assert_eq!(
            refresh(&line, &mut res),
            (Some(true), ga),
            "b never landed: a still held, a's band"
        );
        land(&mut res, c);
        let (mark, gc) = refresh(&line, &mut res);
        assert_eq!(mark, None, "c landed");
        // A stale count: c must not reuse a's band generation.
        assert!(gc > ga, "{gc:?} > {ga:?}");
    }

    #[test]
    fn the_error_texts_follow_the_codes() {
        assert_eq!(error_text(25), 0x4f9);
        assert_eq!(error_text(29), 0x4fa);
        assert_eq!(error_text(31), 0x4fb);
        assert_eq!(
            MODES.map(|(_, f, _)| f),
            [flag::REFORGED, flag::DHUUM, flag::MELANDRU]
        );
        // Reforged's flame, Dhuum's scythe, Melandru's leaf.
        assert_eq!(
            MODES.map(|(_, _, i)| MODE_ICON_CELLS[usize::from(i)]),
            [1, 2, 3]
        );
        assert_eq!(
            mark_bad(&"aBc".encode_utf16().collect::<Vec<_>>()),
            vec![true, true, false]
        );
        // No cap: units past the 32 read are all marked.
        let long: Vec<u16> = std::iter::once(u16::from(b'A'))
            .chain(std::iter::repeat_n(u16::from(b'b'), 69))
            .collect();
        let bad = mark_bad(&long);
        assert_eq!(bad.len(), 70);
        let first = bad.iter().position(|&b| b);
        assert_eq!(first, Some(name_rules::MAX_LEN), "past the maximum");
        assert!(bad.iter().skip(name_rules::MAX_LEN).all(|&b| b));
    }
}
