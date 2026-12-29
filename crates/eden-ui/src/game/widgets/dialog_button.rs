//! The dialog option button: an option of the NPC dialog with its icon and
//! outline ([`DialogButton`]).

use super::WHITE;
use crate::game::skin::{self, ImageCell};
use crate::game::text::{self, LabelText, LayoutFlags, TextRequest};
use crate::game::widgets::button::ButtonState;
use crate::game::{
    Blend, Control, DrawList, FrameEvent, FrameView, Notify, Rect, Resources, TextSource, Unit,
};

// ---- dialog option button -----------------------------------------------------

/// The NPC dialog's large icon list: 26 cells of 32×32 in 256×128.
pub const ICONS_LARGE: u32 = 144_536;
/// The small icon list: 22 cells of 16×16 in 128×64.
pub const ICONS_SMALL: u32 = 144_537;

/// One dialog icon: a cell of the large or the small list.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct DialogIcon {
    /// `true`: [`ICONS_LARGE`] (32×32); `false`: [`ICONS_SMALL`] (16×16).
    pub large: bool,
    /// Cell index, row-major.
    pub cell: u32,
}

impl DialogIcon {
    /// The icon's native size in frame units: its cell size.
    pub const fn size(self) -> Unit {
        if self.large { 32.0 } else { 16.0 }
    }

    /// The image-list cell to draw.
    pub const fn image_cell(self) -> (u32, ImageCell) {
        if self.large {
            (
                ICONS_LARGE,
                ImageCell {
                    index: self.cell,
                    cell: [32, 32],
                    sheet: [256, 128],
                },
            )
        } else {
            (
                ICONS_SMALL,
                ImageCell {
                    index: self.cell,
                    cell: [16, 16],
                    sheet: [128, 64],
                },
            )
        }
    }
}

/// The icon cell per dialog icon type, 0..=28: types with bit
/// set in `0x17ffefff` take `cells[type]` of the list at `lists[type]` (one
/// large, one small).
const ICON_CELLS: [u8; 29] = [
    20, 12, 14, 2, 16, 8, 10, 6, 22, 18, 24, 0, 0, 10, 12, 2, 0, 2, 4, 20, 18, 6, 8, 4, 10, 12, 14,
    0, 16,
];
/// `true` where the type's list is the large one.
const ICON_LARGE: [bool; 29] = [
    true, true, true, true, true, true, true, true, true, true, true, false, false, false, false,
    false, true, true, false, false, false, false, false, true, false, false, false, false, false,
];

/// The icon type whose option shows a skill (the option's skill), not an
/// image-list cell.
pub const SKILL_ICON_KIND: u32 = 0x1b;

/// The skill image of a [`SKILL_ICON_KIND`] option, as the host resolves
/// the skill (drawn as the template bar's icons).
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct DialogSkill {
    /// The icon file (the skill icon file id); `None` draws the empty slot.
    pub icon: Option<u32>,
    /// The elite border.
    pub elite: bool,
}

/// The icon's size an option of icon `kind` reserves: an image-list cell's
/// ([`dialog_icon`]), the skill image's 32, else none.
pub fn dialog_icon_size(kind: u32) -> Option<Unit> {
    dialog_icon(kind)
        .map(DialogIcon::size)
        .or_else(|| (kind == SKILL_ICON_KIND).then_some(DIALOG_ICON_SLOT))
}

/// The icon for a dialog button of icon `kind`. `None` for a type with no
/// icon (bit clear in `0x17ffefff`) and for [`SKILL_ICON_KIND`], whose
/// option draws a skill image ([`DialogSkill`]) instead.
pub fn dialog_icon(kind: u32) -> Option<DialogIcon> {
    if kind > 0x1c || (0x17ff_efff_u32 >> kind) & 1 == 0 {
        return None;
    }
    let i = usize::try_from(kind).ok()?;
    Some(DialogIcon {
        large: *ICON_LARGE.get(i)?,
        cell: u32::from(*ICON_CELLS.get(i)?),
    })
}

/// The default text style of a dialog option's text: Body face, soft shadow,
/// `#ffeab8`.
pub const DIALOG_BUTTON_STYLE: u32 = 3;
/// The text style of a hovered option.
pub const DIALOG_BUTTON_STYLE_HOVER: u32 = 5;

/// The option's look for a hover state: `(outline art, text style, icon
/// cell)`. Hover swaps the outline, the text style, and the icon
/// cell's low bit (`(idx & ~1) | hovered`): each icon's
/// hovered picture is the next cell.
pub fn dialog_button_look(
    icon: Option<DialogIcon>,
    hovered: bool,
) -> (Option<u32>, u32, Option<u32>) {
    let (outline, style) = if hovered {
        (DIALOG_OUTLINE_HOVER, DIALOG_BUTTON_STYLE_HOVER)
    } else {
        (DIALOG_OUTLINE, DIALOG_BUTTON_STYLE)
    };
    let cell = icon.map(|i| (i.cell & !1) | u32::from(hovered));
    (Some(outline), style, cell)
}

/// The option's outline, a 32×32 nine-slice over the button rect: idle and
/// hovered.
pub const DIALOG_OUTLINE: u32 = 134_696;
/// Hovered outline.
pub const DIALOG_OUTLINE_HOVER: u32 = 134_698;

/// The gap between icon and text.
pub const DIALOG_ICON_GAP: Unit = 4.0;

/// The large icon cell's size, frame units (the skill image's too).
pub const DIALOG_ICON_SLOT: Unit = 32.0;
/// How far inside the option rect its icon and text sit: the option's
/// client border, 4 on every side. A 16-unit icon's row is 24 tall and its
/// text starts 24 in.
pub const DIALOG_OUTLINE_INSET: Unit = 4.0;
/// A large-icon option's height: a 32-unit icon plus the border above and
/// below.
pub const DIALOG_BUTTON_HEIGHT: Unit = DIALOG_ICON_SLOT + 2.0 * DIALOG_OUTLINE_INSET;

/// The dialog option's layout: the icon at the
/// left, centred vertically, and the text after it, trimmed by
/// [`DIALOG_ICON_GAP`]. Without an icon the text takes the whole
/// rect. Returns `(icon rect, text rect)`.
///
/// The icon takes its own cell size. So a 16-unit icon's text starts
/// `4 + 16 + 4` in and a 32-unit icon's `4 + 32 + 4`.
pub fn dialog_button_rects(r: Rect, icon: Option<DialogIcon>) -> (Option<Rect>, Rect) {
    dialog_button_layout(r, icon.map(DialogIcon::size))
}

/// [`dialog_button_rects`] for an icon `size` units square (an image-list
/// cell or the skill image, [`dialog_icon_size`]); `None`: no icon.
pub fn dialog_button_layout(r: Rect, size: Option<Unit>) -> (Option<Rect>, Rect) {
    let Some(s) = size else {
        return (None, r);
    };
    let m = DIALOG_OUTLINE_INSET;
    let icon_rect = Rect {
        x: r.x + m,
        y: r.y + (r.h - s) / 2.0,
        w: s,
        h: s,
    };
    let taken = m + s + DIALOG_ICON_GAP;
    let text = Rect {
        x: r.x + taken,
        y: r.y,
        w: (r.w - taken).max(0.0),
        h: r.h,
    };
    (Some(icon_rect), text)
}

/// An NPC dialog option: an icon from
/// the dialog icon lists and a line of text in style 3, over a thin nine-slice
/// outline (134696, 134698 hovered). Click on release notifies
/// [`Notify::Activated`]. Hover: [`dialog_button_look`].
#[derive(Debug)]
pub struct DialogButton {
    label: LabelText,
    source: TextSource,
    icon: Option<DialogIcon>,
    /// A [`SKILL_ICON_KIND`] option's skill image (empty until the host
    /// sets it).
    skill: Option<DialogSkill>,
    state: ButtonState,
}

impl DialogButton {
    /// An option with a label (authored, or a client string such as the
    /// server's coded option text) and the icon of icon type `kind`.
    pub fn new(label: impl Into<LabelText>, source: TextSource, kind: u32) -> Self {
        Self {
            label: label.into(),
            source,
            icon: dialog_icon(kind),
            skill: (kind == SKILL_ICON_KIND).then(DialogSkill::default),
            state: ButtonState::default(),
        }
    }

    /// Its icon, if its type has one.
    pub fn icon(&self) -> Option<DialogIcon> {
        self.icon
    }

    /// Its skill image, if it is a [`SKILL_ICON_KIND`] option.
    pub fn skill(&self) -> Option<DialogSkill> {
        self.skill
    }

    /// Sets a [`SKILL_ICON_KIND`] option's skill image; other options have none
    /// and ignore it.
    pub fn set_skill(&mut self, skill: DialogSkill) {
        if let Some(s) = self.skill.as_mut() {
            *s = skill;
        }
    }
}

impl Control for DialogButton {
    fn kind(&self) -> &'static str {
        "dialog_button"
    }

    fn text_source(&self) -> TextSource {
        self.source
    }

    fn draw(&self, view: &FrameView<'_>, out: &mut DrawList, res: &mut Resources) {
        let hovered = view.enabled && self.state.hovered;
        let (outline, style, icon_cell) = dialog_button_look(self.icon, hovered);
        if let Some(art) = outline {
            // The thin shaded outline.
            skin::nine_slice(out, res, art, view.rect, view.scale, WHITE, Blend::Alpha);
        }
        let size = self
            .icon
            .map(DialogIcon::size)
            .or(self.skill.map(|_| DIALOG_ICON_SLOT));
        let (icon_rect, text_rect) = dialog_button_layout(view.rect, size);
        if let (Some(skill), Some(rect)) = (self.skill, icon_rect) {
            crate::game::skillbar::slot::draw_skill_icon(
                skill.icon,
                u32::from(skill.elite),
                rect,
                WHITE,
                out,
                res,
                view.scale,
            );
        }
        if let (Some(icon), Some(rect), Some(index)) = (self.icon, icon_rect, icon_cell) {
            let (list, mut cell) = icon.image_cell();
            cell.index = index;
            skin::image(
                out,
                res,
                list,
                Some(cell),
                rect,
                view.scale,
                WHITE,
                Blend::Alpha,
            );
        }
        let Some((now, generation)) = self.label.resolve(res) else {
            return;
        };
        let slots = now.slots();
        let req = TextRequest {
            text: now.rich(),
            rect: text_rect,
            style,
            extra_effects: 0,
            colour: None,
            flags: LayoutFlags(LayoutFlags::V_CENTRE),
            hovered_anchor: None,
            slots: &slots,
            frame: view.id,
            generation,
        };
        text::frame_text(out, res, &req, view);
    }

    fn event(&mut self, view: &FrameView<'_>, ev: FrameEvent) -> Option<Notify> {
        self.state
            .on(ev, view.enabled)
            .then_some(Notify::Activated(view.id))
    }
}
