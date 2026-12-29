//! The hover tip and the texts it shows.

use super::super::text::LabelText;
use super::super::ui_art::RichText;
use super::super::widgets::edit_box::EditBox;
use super::super::{Control, DrawList, FrameView, Rect, Resources, Tree};
use super::DYE_SLOTS;
use super::swatch::{ResultFrame, SwatchFrame};
use super::tiles::TileGrid;
use super::{ArmoryWindow, DYE_BITS, DYE_MASK, DYE_NONE, GAP, ITEM_COLORS, eden_label};
use eden_client::eden_text::EdenText;

/// The dye names, by dye colour index.
pub(super) const DYE_NAMES: [u32; ITEM_COLORS as usize] = [
    0x86c, 0x86d, 0x86e, 0x86f, 0x870, 0x871, 0x872, 0x873, 0x874, 0x875, 0x876, 0xcfef, 0xd191,
    0x1_689e,
];

/// `dye`'s name line (the dye-name table); none for no dye.
fn dye_name(dye: u8) -> Option<TipLine> {
    (dye != DYE_NONE)
        .then(|| DYE_NAMES.get(usize::from(dye)).copied())
        .flatten()
        .map(TipLine::Client)
}

/// One tip line.
#[derive(Clone, Debug, PartialEq, Eq)]
pub(super) enum TipLine {
    /// Runtime text (a piece's caption, a command).
    Text(String),
    /// A client string (a dye's name).
    Client(u32),
    /// One of Eden's strings (GWToolbox's or Eden's tip text),
    /// `%num1%` = `num`.
    Eden(EdenText, Option<u32>),
}

impl TipLine {
    pub(super) fn eden(text: EdenText) -> Self {
        Self::Eden(text, None)
    }
}

/// The hover tip: the frame spans the window's client area and draws
/// [`super::super::widgets::tooltip::draw_label_tip_in`], which measures and places the
/// lines in the same paint: right of the hovered rect, left of it when that side runs
/// out, kept inside the area.
#[derive(Debug, Default)]
pub(super) struct HoverTip {
    pub(super) lines: Vec<TipLine>,
    /// The hovered rect (absolute).
    pub(super) owner: Option<Rect>,
}

impl TipLine {
    /// The line as a label.
    pub(super) fn label(&self) -> LabelText {
        match self {
            Self::Text(t) => LabelText::Authored(RichText::from_text(t)),
            &Self::Client(id) => LabelText::client(id),
            &Self::Eden(text, num) => eden_label(text, num),
        }
    }
}

impl Control for HoverTip {
    fn kind(&self) -> &'static str {
        "armory_tip"
    }

    fn draw(&self, view: &FrameView<'_>, out: &mut DrawList, res: &mut Resources) {
        let Some(owner) = self.owner else {
            return;
        };
        let placement = super::super::widgets::tooltip::TipPlacement {
            anchor: super::super::widgets::tooltip::side::RIGHT
                | super::super::widgets::tooltip::side::TOP,
            pivot: super::super::widgets::tooltip::side::LEFT
                | super::super::widgets::tooltip::side::TOP,
            offset: [GAP, 0.0],
        };
        let labels: Vec<LabelText> = self.lines.iter().map(TipLine::label).collect();
        super::super::widgets::tooltip::draw_label_tip_in(
            out, res, view.scale, owner, &placement, view.rect, &labels,
        );
    }
}

impl ArmoryWindow {
    /// The per-frame hover tip (GWToolbox's hover texts): the hovered
    /// tile's caption and command, else "None"'s, Reset's or "Use same
    /// colour"'s; and the search hint over the empty, unfocused box.
    pub fn frame(&self, tree: &mut Tree) {
        // A grip drag resizes the frame live: re-lay the columns out.
        #[allow(clippy::float_cmp, reason = "a re-layout on any size change")]
        if tree
            .rect(self.window)
            .is_some_and(|r| [r.w, r.h] != self.laid_out.get())
        {
            self.layout(tree);
        }
        let typed = tree
            .control_mut::<EditBox>(self.search)
            .is_some_and(|e| !e.typed_units().is_empty());
        let hint = !typed && tree.key_focus() != Some(self.search);
        tree.set_visible(self.search_hint, hint);
        self.open_asked_menu(tree);
        // No tip under the open menu.
        let menu = self.menu_open(tree);
        let tip = self
            .tile_tip(tree)
            .or_else(|| self.control_tip(tree))
            .filter(|_| tree.visible(self.window) && !menu);
        let Some((anchor, lines)) = tip else {
            tree.set_visible(self.tip, false);
            return;
        };
        let Some(win) = tree.abs_rect(self.window) else {
            return;
        };
        if let Some(t) = tree.control_mut::<HoverTip>(self.tip) {
            t.lines = lines;
            t.owner = Some(anchor);
        }
        // The window's client area: the tip places itself inside it.
        let [left, top, right, bottom] = tree.content_inset(self.window);
        let area = Rect::new(left, top, win.w - left - right, win.h - top - bottom);
        tree.set_rect(self.tip, area);
        tree.set_visible(self.tip, true);
    }

    /// The hovered tile's absolute rect, caption and command.
    fn tile_tip(&self, tree: &mut Tree) -> Option<(Rect, Vec<TipLine>)> {
        self.sections.iter().find_map(|s| {
            s.grids().into_iter().find_map(|(grid, list)| {
                let at = tree.abs_rect(grid)?;
                let g = tree.control_mut::<TileGrid>(grid)?;
                let i = g.hovered.get()?;
                let cell = g.tile(i, at.w).translate([at.x, at.y]);
                let tile = s.tiles(list).get(i)?;
                Some((
                    cell,
                    vec![
                        TipLine::Text(tile.name.clone()),
                        TipLine::Text(tile.command.clone()),
                    ],
                ))
            })
        })
    }

    /// The hovered "None", Reset, "Use same colour", dye slot or mix: its
    /// absolute rect and text.
    fn control_tip(&self, tree: &mut Tree) -> Option<(Rect, Vec<TipLine>)> {
        let hovered = tree.hovered()?;
        let rows = std::iter::once((&self.global, self.global_result))
            .chain(self.sections.iter().map(|s| (&s.dyes, s.result)));
        let mut lines = None;
        for (dyes, result) in rows {
            if let Some(i) = dyes.iter().position(|&d| d == hovered) {
                // "Dye Slot #", then the dye's name.
                let dye = tree
                    .control_mut::<SwatchFrame>(hovered)
                    .map_or(DYE_NONE, |s| s.dye);
                let slot = u32::try_from(i.saturating_add(1)).unwrap_or(u32::MAX);
                let mut l = vec![TipLine::Eden(EdenText::ArmoryDyeSlotTip, Some(slot))];
                l.extend(dye_name(dye));
                lines = Some(l);
                break;
            }
            if hovered == result {
                // "Result", then each dye of the mix (the dye slot's update tip
                // names a dye colour's every non-zero nibble).
                let word = tree
                    .control_mut::<ResultFrame>(hovered)
                    .map_or(0, |r| r.word);
                let mut l = vec![TipLine::eden(EdenText::ArmoryResultTip)];
                l.extend((0..DYE_SLOTS).filter_map(|i| {
                    let shift = u32::try_from(i).ok()?.checked_mul(DYE_BITS)?;
                    dye_name(u8::try_from(word.checked_shr(shift)? & u16::from(DYE_MASK)).ok()?)
                }));
                lines = Some(l);
                break;
            }
        }
        let lines = match lines {
            Some(l) => l,
            None if hovered == self.reset => vec![TipLine::eden(EdenText::ArmoryResetTip)],
            None if hovered == self.same_colour => [
                EdenText::ArmorySameColourTip1,
                EdenText::ArmorySameColourTip2,
            ]
            .map(TipLine::eden)
            .to_vec(),
            None => {
                let s = self.sections.iter().find(|s| s.none == hovered)?;
                vec![
                    TipLine::eden(EdenText::ArmoryEmptySlotTip),
                    TipLine::Text(s.view.none_command.clone()),
                ]
            }
        };
        Some((tree.abs_rect(hovered)?, lines))
    }

    /// A shot page's hover: the pointer on section `section`'s dye swatch
    /// `dye` (`None`: its Result swatch) and its tip shown.
    pub fn hover_for_shot(&self, tree: &mut Tree, section: usize, dye: Option<usize>) {
        let target = self.sections.get(section).and_then(|s| match dye {
            Some(i) => s.dyes.get(i).copied(),
            None => Some(s.result),
        });
        let Some(r) = target.and_then(|id| tree.abs_rect(id)) else {
            return;
        };
        let k = tree.scale().px_per_unit;
        let centre = [(r.x + r.w * 0.5) * k, (r.y + r.h * 0.5) * k];
        let _ = tree.input(super::super::GameInput::PointerMoved(centre));
        self.frame(tree);
    }
}
