//! A section's pieces (the tile grid) and a tile's menu.

use super::super::inventory::{SlotItem, draw_slot, style as image_style};
use super::super::text::{LabelText, LayoutFlags};
use super::super::ui_art::RichText;
use super::super::widgets::drop_list::{DropList, DropListPopup};
use super::super::widgets::label::Label;
use super::super::{
    ButtonEvent, Control, DrawList, FrameEvent, FrameId, FrameView, MouseButton, Notify, Rect,
    Resources, TextSource, Tree, UiSound, Unit, skin,
};
use super::{ArmoryNotify, ArmoryTile, PieceList};
use super::{ArmoryWindow, LABEL_ROW, SOUND_PRESS, TILE, eden_label, inside};
use eden_client::eden_text::EdenText;
use std::cell::Cell;

const TILE_PITCH: [Unit; 2] = [41.0, 50.0];

/// The art's rise above a tile (the image's model is `10/9` its height).
pub(super) const TILE_TOP: Unit = 6.0;

/// A labels-mode row's fill when worn (GWToolbox's `IM_COL32(0, 0x99, 0, …)`, faint).
const WORN_FILL: [u8; 4] = [0x00, 0x99, 0x00, 0x50];

/// A tile's menu's width (`250.0f`).
const TILE_MENU_W: Unit = 250.0;

/// The tile menu's rows in order; an unnamed piece's has the first alone.
const TILE_MENU: [EdenText; 2] = [EdenText::ArmoryCopyCommand, EdenText::GuildWarsWiki];

/// A section's pieces: icon tiles (the item image on the bag slot's grid),
/// or label rows; only on-screen tiles draw (and decode). A right click asks
/// the window for the tile's menu.
#[derive(Debug, Default)]
pub(super) struct TileGrid {
    pub(super) tiles: Vec<ArmoryTile>,
    pub(super) labels: bool,
    /// The tile under the pointer at the last draw (for the tip).
    pub(super) hovered: Cell<Option<usize>>,
    pub(super) sounds: Vec<UiSound>,
    /// The tile right-clicked and where (absolute), for its menu.
    pub(super) menu: Option<(usize, [Unit; 2])>,
}

impl TileGrid {
    /// Tiles per row at width `w`.
    pub(super) fn columns(w: Unit) -> usize {
        #[allow(
            clippy::cast_possible_truncation,
            clippy::cast_sign_loss,
            reason = "a few dozen, floored, non-negative"
        )]
        let n = (w / TILE_PITCH[0]).floor().max(1.0) as usize;
        n
    }

    /// The grid's height for `count` tiles at width `w`.
    pub(super) fn height(count: usize, labels: bool, w: Unit) -> Unit {
        #[allow(clippy::cast_precision_loss, reason = "a list")]
        let h = if labels {
            count as Unit * LABEL_ROW
        } else {
            count.div_ceil(Self::columns(w)) as Unit * TILE_PITCH[1]
        };
        h
    }

    /// Tile `i`'s rect, frame-local: the slot (or the label row).
    pub(super) fn tile(&self, i: usize, w: Unit) -> Rect {
        #[allow(clippy::cast_precision_loss, reason = "a list")]
        if self.labels {
            return Rect::new(0.0, i as Unit * LABEL_ROW, w, LABEL_ROW);
        }
        let cols = Self::columns(w);
        #[allow(clippy::cast_precision_loss, reason = "a list")]
        let (col, row) = (
            i.checked_rem(cols).unwrap_or(0) as Unit,
            i.checked_div(cols).unwrap_or(0) as Unit,
        );
        Rect::new(
            col * TILE_PITCH[0],
            TILE_TOP + row * TILE_PITCH[1],
            TILE[0],
            TILE[1],
        )
    }

    pub(super) fn at(&self, p: [Unit; 2], w: Unit) -> Option<usize> {
        (0..self.tiles.len()).find(|&i| inside(self.tile(i, w), p))
    }
}

impl Control for TileGrid {
    fn kind(&self) -> &'static str {
        "armory_tiles"
    }

    fn draw(&self, view: &FrameView<'_>, out: &mut DrawList, res: &mut Resources) {
        let r = view.rect;
        let o = [r.x, r.y];
        self.hovered.set(
            view.pointer
                .filter(|&p| inside(view.clip, p))
                .and_then(|p| self.at([p[0] - r.x, p[1] - r.y], r.w)),
        );
        for (i, t) in self.tiles.iter().enumerate() {
            let cell = self.tile(i, r.w).translate(o);
            // Only what the scroll view shows.
            if cell.y + cell.h < view.clip.y || cell.y > view.clip.y + view.clip.h {
                continue;
            }
            if self.labels {
                if t.worn {
                    skin::solid(out, cell, view.scale, WORN_FILL);
                }
                Label::new(
                    LabelText::Authored(RichText::from_text(&t.name)),
                    TextSource::Runtime,
                    u32::MAX,
                    0,
                    LayoutFlags(LayoutFlags::V_CENTRE),
                )
                .draw(&FrameView::new(view.id, cell, view.scale), out, res);
                continue;
            }
            let (model, dye) = t.icon;
            let item = SlotItem {
                file_id: model,
                quantity: 1,
                flags: dye.flags,
                color: dye.color,
                material: dye.material,
                highlight: None,
                rarity_border: false,
            };
            let lit = t.worn || self.hovered.get() == Some(i);
            let style = if lit { image_style::LIT } else { 0 };
            draw_slot(Some(&item), None, style, cell, out, res, view.scale);
        }
    }

    fn event(&mut self, view: &FrameView<'_>, ev: FrameEvent) -> Option<Notify> {
        let FrameEvent::Press(p) = ev else {
            return None;
        };
        let i = self.at(p, view.rect.w)?;
        self.sounds.push(SOUND_PRESS);
        Some(Notify::Selected {
            id: view.id,
            index: u32::try_from(i).ok()?,
        })
    }

    fn button(&mut self, view: &FrameView<'_>, ev: ButtonEvent) -> Option<Notify> {
        if ev.button == MouseButton::Secondary && !ev.pressed && ev.inside {
            let i = self.at(ev.pos, view.rect.w)?;
            let at = [view.rect.x + ev.pos[0], view.rect.y + ev.pos[1]];
            self.menu = Some((i, at));
        }
        None
    }

    fn take_sounds(&mut self, out: &mut Vec<UiSound>) {
        out.append(&mut self.sounds);
    }

    fn takes_other_buttons(&self) -> bool {
        true
    }
}

/// An open tile menu.
#[derive(Clone, Debug)]
pub(super) struct TileMenu {
    pub(super) popup: FrameId,
    /// The tile's grid, the popup's owner.
    pub(super) grid: FrameId,
    /// The tile's `/armory` command.
    pub(super) command: String,
    /// Its name.
    pub(super) name: String,
}

impl ArmoryWindow {
    /// Whether a tile's menu is open.
    pub(super) fn menu_open(&self, tree: &Tree) -> bool {
        self.menu
            .borrow()
            .as_ref()
            .is_some_and(|m| tree.popup_of(m.grid) == Some(m.popup))
    }

    /// The menu of the tile right-clicked since the last frame, opened.
    pub(super) fn open_asked_menu(&self, tree: &mut Tree) {
        for s in &self.sections {
            for (grid, list) in s.grids() {
                let asked = tree
                    .control_mut::<TileGrid>(grid)
                    .and_then(|g| g.menu.take());
                if let Some((i, at)) = asked
                    && let Some(tile) = s.tiles(list).get(i)
                {
                    self.open_menu(tree, (grid, list), tile, at);
                }
            }
        }
    }

    /// `ArmorItemContextMenu`: `tile`'s menu at `at` (absolute), kept on
    /// screen.
    fn open_menu(
        &self,
        tree: &mut Tree,
        (grid, list): (FrameId, PieceList),
        tile: &ArmoryTile,
        at: [Unit; 2],
    ) {
        let rows = if list == PieceList::Unnamed { 1 } else { 2 };
        let items: Vec<LabelText> = TILE_MENU
            .iter()
            .take(rows)
            .map(|&text| eden_label(text, None))
            .collect();
        let popup = DropList::new(items, TextSource::Runtime, usize::MAX).popup(grid);
        let size = [TILE_MENU_W, popup.check_height()];
        let Some(id) = tree.open_popup(grid, size, Box::new(popup)) else {
            return;
        };
        let r = Rect::new(at[0], at[1], size[0], size[1]);
        tree.set_rect(
            id,
            super::super::tree::spec::keep_in_view(r, tree.scale().screen),
        );
        *self.menu.borrow_mut() = Some(TileMenu {
            popup: id,
            grid,
            command: tile.command.clone(),
            name: tile.name.clone(),
        });
    }

    /// The tile menu's pick by `n`, the menu closed; `None` for another
    /// notify.
    pub(super) fn menu_pick(&self, tree: &mut Tree, n: Notify) -> Option<ArmoryNotify> {
        let menu = self
            .menu
            .borrow_mut()
            .take_if(|m| n == Notify::Activated(m.popup))?;
        let row = tree
            .control_mut::<DropListPopup>(menu.popup)
            .and_then(DropListPopup::take_picked);
        tree.close_popup(menu.popup);
        let (text, pick) = match row.and_then(|r| TILE_MENU.get(r)) {
            Some(EdenText::ArmoryCopyCommand) => (menu.command, ArmoryNotify::Copy),
            Some(EdenText::GuildWarsWiki) => (menu.name, ArmoryNotify::Wiki),
            _ => return Some(ArmoryNotify::Consumed),
        };
        *self.picked.borrow_mut() = Some(text);
        Some(pick)
    }

    /// The text of the tile menu's pick ([`ArmoryNotify::Copy`],
    /// [`ArmoryNotify::Wiki`]), once.
    pub fn take_pick(&self) -> Option<String> {
        self.picked.borrow_mut().take()
    }

    /// A shot page's menu: section `section`'s first named tile's, open over
    /// it.
    pub fn menu_for_shot(&self, tree: &mut Tree, section: usize) {
        let Some(s) = self.sections.get(section) else {
            return;
        };
        if let (Some(r), Some(tile)) = (tree.abs_rect(s.grid), s.tiles(PieceList::Known).first()) {
            let at = [r.x + TILE[0] * 0.5, r.y + TILE[1] * 0.5];
            self.open_menu(tree, (s.grid, PieceList::Known), tile, at);
        }
    }
}
