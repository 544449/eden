//! The hero flag button row (**OURS**):
//! flag all, one button per active hero (up to seven) and clear, on the
//! mission map's bottom-right border and under the compass
//! (`eden_client::maps::compass::flags::row_buttons`). The client's compass has
//! buttons for the party and heroes 1–3 only;
//! GWToolbox's minimap has a per-hero row (`Minimap.cpp`).
//!
//! Each button is a main-window tile ([`super::main_window::icons`]: the
//! client's tile from the archive, a Font Awesome / Source Sans Pro symbol drawn
//! at run time) at the placed icon's size ([`PLACED_SIZE`]), in the
//! compass's colours (`icons::ColourMap`): a dark green
//! flag over three white dots for flag all, a lighter green flag over the
//! hero's white number, `times` for clear. Under the compass only with
//! `EdenPref::CompassFlagRow` on (the host's call), just under the bezel
//! ([`COMPASS_GAP`]), or along its lower rim ([`HeroFlagRow::place_arc`]).
//! A tile is highlighted under the pointer, its flag
//! is pressed and glows green while placed, and it is pressed while its
//! flag is being placed; the clear is greyed and deaf with no flag placed
//! and a white X on a red disc while one is (the client's
//! cancel). On the mobile interface the row and the arc both stand apart from
//! the compass, on larger tiles ([`HeroFlagRow::place_in`]).
//! The arc draws under the compass ([`keep_under`]). The host turns a click into the client's
//! compass button behaviour (`Flagging::row_click`).

use eden_client::maps::compass::flags::{ButtonHit, row_buttons};

use super::layout::frame_flags;
use super::main_window::draw_symbol;
use super::main_window::icons::{DISABLED, GLOW, Symbol};
use super::mission_map::MissionMapWindow;
use super::mobile_hud::flags::grid;
use super::start_menu::{ICON_ART_BELOW, PLACED_SIZE};
use super::{
    ButtonEvent, Control, DrawList, FrameEvent, FrameId, FrameSpec, FrameView, MouseButton, Notify,
    Rect, Resources, Tree, Unit,
};

/// A tile's side and the step between tiles: the placed icon's.
pub const TILE: Unit = PLACED_SIZE[0];
/// The row's top this far under the bezel's bottom
/// (`super::compass::bezel_bottom`), units.
pub const COMPASS_GAP: Unit = 2.0;
/// The most buttons a row has: all, seven heroes, clear.
pub const MAX_BUTTONS: usize = 9;

/// Raises `over`'s top-level frame when `under`'s draws above it (a press on a
/// tile raises the row), so `under` draws first. Nothing while the order holds.
pub fn keep_under(tree: &mut Tree, under: FrameId, over: FrameId) {
    let kids = tree.children(tree.root());
    let at = |f: FrameId| kids.iter().position(|k| *k == f);
    if at(under) > at(over) {
        tree.raise_top_level(over);
    }
}

/// A small count as units.
fn unit(n: usize) -> Unit {
    f32::from(u8::try_from(n).unwrap_or(u8::MAX))
}

/// The row's width for `buttons` buttons.
#[must_use]
pub fn row_width(buttons: usize) -> Unit {
    TILE * f32::from(u8::try_from(buttons).unwrap_or(u8::MAX))
}

/// A button's symbol.
fn symbol(button: ButtonHit) -> Symbol {
    match button {
        ButtonHit::Flag(0) => Symbol::FlagAll,
        ButtonHit::Flag(n) => Symbol::hero(n).unwrap_or(Symbol::Blank),
        ButtonHit::Cancel => Symbol::Times,
    }
}

/// What a tile shows besides the pointer.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct TileState {
    /// Its flag is placed (it glows; the clear: some flag is, red).
    pub placed: bool,
    /// Its flag is being placed (pressed).
    pub placing: bool,
    /// Greyed and deaf (the clear with no flag placed).
    pub disabled: bool,
}

/// One button.
#[derive(Debug)]
struct FlagTile {
    button: ButtonHit,
    state: TileState,
    /// Clicked since the last take; `Some(true)` when its press was the
    /// second of a double click.
    clicked: Option<bool>,
    /// The press held now is the second of a double click.
    double: bool,
}

impl Control for FlagTile {
    fn kind(&self) -> &'static str {
        "hero_flag_tile"
    }

    fn draw(&self, view: &FrameView<'_>, out: &mut DrawList, res: &mut Resources) {
        // The client's cells: hover, placed and both apart (`flag_cell`);
        // placed is the glow.
        // A placed flag's tile is pressed, as the
        // client's placed cells are darker; hover keeps its highlight.
        let placed_flag = self.state.placed && matches!(self.button, ButtonHit::Flag(_));
        let pressed = view.pressed || self.state.placing || placed_flag;
        let state = if self.state.disabled {
            DISABLED
        } else {
            u32::from(view.hovered)
                | if pressed { 2 } else { 0 }
                | if self.state.placed { GLOW } else { 0 }
        };
        // The art under the tile grows with a larger tile.
        let Rect { x, y, w, h } = view.rect;
        let art = Rect::new(x, y, w, h * (TILE + ICON_ART_BELOW) / TILE - ICON_ART_BELOW);
        draw_symbol(view, out, res, symbol(self.button), state, art);
    }

    fn event(&mut self, view: &FrameView<'_>, ev: FrameEvent) -> Option<Notify> {
        match ev {
            FrameEvent::Release { .. } if self.state.disabled => None,
            FrameEvent::Release { inside } => {
                if inside {
                    let double = self.clicked.unwrap_or(false) | self.double;
                    self.clicked = Some(double);
                }
                inside.then_some(Notify::Activated(view.id))
            }
            _ => None,
        }
    }

    fn button(&mut self, _view: &FrameView<'_>, ev: ButtonEvent) -> Option<Notify> {
        // The press comes after its `FrameEvent::Press`, the release after
        // its `FrameEvent::Release`: the flag is read there before it changes.
        if ev.button == MouseButton::Primary && ev.pressed {
            self.double = ev.double;
        }
        None
    }
}

/// The row's frame: draws nothing and takes no point of its own, so the
/// map under its empty part keeps its mouse.
#[derive(Debug, Default)]
struct RowFrame {
    /// GWToolbox's "Hero flagging" "Background"
    /// (`hero_flag_controls_background`, RGBA), drawn behind the row; none
    /// without an alpha.
    background: Option<[u8; 4]>,
}

impl Control for RowFrame {
    fn kind(&self) -> &'static str {
        "hero_flag_row"
    }

    fn claims_point(&self, _local: [Unit; 2], _size: [Unit; 2]) -> bool {
        false
    }

    /// Only the tiles (its children) take a press: the row's empty part
    /// lets it reach the map or the world under it.
    fn hit_test(&self, _local: [Unit; 2], _size: [Unit; 2]) -> bool {
        false
    }

    fn draw(&self, view: &FrameView<'_>, out: &mut DrawList, _: &mut Resources) {
        if let Some(c) = self.background.filter(|c| c[3] != 0) {
            super::skin::solid(out, view.rect, view.scale, c);
        }
    }
}

/// Where the tiles sit in the row's frame.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Align {
    /// Against its right edge (the mission map's bottom-right border).
    Right,
    /// Centred (under the compass).
    Centre,
}

/// An open row: its frame and its tiles, left to right.
#[derive(Debug)]
pub struct HeroFlagRow {
    /// The row's frame ([`MAX_BUTTONS`] tiles wide, one high).
    pub frame: FrameId,
    align: Align,
    tiles: Vec<(FrameId, ButtonHit)>,
    /// The compass circle's centre in the frame and its
    /// radius (the bezel's bottom), when the tiles follow its rim
    /// ([`Self::place_arc`]).
    arc: Option<([Unit; 2], Unit)>,
    /// The tiles side by side and their side, when the row has a place of
    /// its own ([`Self::place_in`]).
    grid: Option<(usize, Unit)>,
}

impl HeroFlagRow {
    /// A row in `parent`'s content at `at` (top-left, content-relative),
    /// keeping the edges `anchor` names ([`super::layout::frame_flags`]);
    /// without one a plain rect the host moves ([`Self::place`]).
    pub fn open(
        tree: &mut Tree,
        parent: FrameId,
        at: [Unit; 2],
        anchor: Option<u32>,
        align: Align,
    ) -> Self {
        let rect = Rect::new(at[0], at[1], row_width(MAX_BUTTONS), TILE);
        let spec = FrameSpec::new(rect, Box::new(RowFrame::default()));
        let frame = match anchor {
            Some(flags) => tree.add_anchored(parent, spec, flags),
            None => tree.add(parent, spec),
        };
        Self {
            frame,
            align,
            tiles: Vec::new(),
            arc: None,
            grid: None,
        }
    }

    /// A row on the mission map's bottom-right border: its map's corner,
    /// kept there through a resize.
    pub fn on_mission_map(tree: &mut Tree, window: &MissionMapWindow) -> Self {
        let [w, h] = tree.content_size(window.content);
        Self::open(
            tree,
            window.content,
            [w - row_width(MAX_BUTTONS), h - TILE],
            Some(frame_flags::RIGHT | frame_flags::BOTTOM),
            Align::Right,
        )
    }

    /// The colour drawn behind the row (RGBA;
    /// alpha 0: none).
    pub fn set_background(&self, tree: &mut Tree, colour: [u8; 4]) {
        let want = (colour[3] != 0).then_some(colour);
        if let Some(f) = tree.control_mut::<RowFrame>(self.frame)
            && f.background != want
        {
            f.background = want;
        }
    }

    /// Moves a plain row so its top centre is at `at` (parent-relative).
    pub fn place(&mut self, tree: &mut Tree, at: [Unit; 2]) {
        self.arc = None;
        self.grid = None;
        let w = row_width(MAX_BUTTONS);
        // On whole units. At a fraction the tile's
        // one-texel transparent corners fall between pixels and the cut-out
        // fills them, so the corners look square.
        let rect = Rect::new((at[0] - w * 0.5).round(), at[1].round(), w, TILE);
        if tree.rect(self.frame) != Some(rect) {
            tree.set_rect(self.frame, rect);
        }
    }

    /// The row's tiles under the compass in `compass` (its frame,
    /// parent-relative) at the row's x positions, full size and upright, each
    /// raised until its top is [`COMPASS_GAP`] under the circle through the
    /// bezel's bottom ([`super::compass::BEZEL_BOTTOM`]) over the tile's whole
    /// width, so the row follows the rim and the middle tile sits where the
    /// row's does. The frame and tiles sit on whole units (see
    /// [`Self::place`]).
    pub fn place_arc(&mut self, tree: &mut Tree, compass: Rect) {
        let c = super::compass::canvas_of(super::compass::canvas_rect(compass));
        let radius = c.side * super::compass::BEZEL_BOTTOM;
        let w = row_width(MAX_BUTTONS);
        let (x, y) = ((c.centre[0] - w * 0.5).round(), c.centre[1].round());
        self.arc = Some(([c.centre[0] - x, c.centre[1] - y], radius));
        self.grid = None;
        // One unit more for the centre's rounding.
        let rect = Rect::new(x, y, w, (radius + COMPASS_GAP + TILE).ceil() + 1.0);
        if tree.rect(self.frame) != Some(rect) {
            tree.set_rect(self.frame, rect);
        }
    }

    /// Puts the row in `at`, the mobile interface's place for it
    /// ([`super::mobile_hud::flags::place_flags`]): from its left, on the
    /// place's larger tiles, wrapped when the place is.
    pub fn place_in(&mut self, tree: &mut Tree, at: Rect) {
        self.arc = None;
        self.grid = Some(grid(at));
        if tree.rect(self.frame) != Some(at) {
            tree.set_rect(self.frame, at);
        }
    }

    /// Tile `i` of `n`'s rect in the row's frame.
    #[allow(clippy::many_single_char_names, reason = "the arc's geometry terms")]
    fn tile_rect(&self, i: usize, n: usize) -> Rect {
        if let Some((columns, side)) = self.grid {
            let (column, line) = (
                unit(i.checked_rem(columns).unwrap_or(0)),
                unit(i.checked_div(columns).unwrap_or(0)),
            );
            return Rect::new(column * side, line * side, side, side);
        }
        let (i, n) = (unit(i), unit(n));
        let all = unit(MAX_BUTTONS);
        let left = match self.align {
            Align::Right => all - n,
            Align::Centre => (all - n) * 0.5,
        };
        let x = (left + i) * TILE;
        if let Some(([cx, cy], radius)) = self.arc {
            let (a, b) = (x - cx, x + TILE - cx);
            // The circle's lowest point over the tile's width: at the edge
            // nearer the centre, or its bottom when the tile spans it.
            let d = if a <= 0.0 && b >= 0.0 {
                0.0
            } else {
                a.abs().min(b.abs())
            };
            let top = cy + (radius * radius - d * d).max(0.0).sqrt() + COMPASS_GAP;
            return Rect::new(x, top.ceil(), TILE, TILE);
        }
        Rect::new(x, 0.0, TILE, TILE)
    }

    /// The buttons for `heroes` active heroes, each with its state.
    pub fn set(&mut self, tree: &mut Tree, heroes: usize, state: impl Fn(ButtonHit) -> TileState) {
        let buttons = row_buttons(heroes);
        if self.tiles.iter().map(|t| t.1).ne(buttons.iter().copied()) {
            for (id, _) in self.tiles.drain(..) {
                tree.remove(id);
            }
            for &button in &buttons {
                let rect = Rect::new(0.0, 0.0, TILE, TILE);
                let tile = FlagTile {
                    button,
                    state: TileState::default(),
                    clicked: None,
                    double: false,
                };
                let id = tree.add(self.frame, FrameSpec::new(rect, Box::new(tile)));
                self.tiles.push((id, button));
            }
        }
        let n = self.tiles.len();
        for (i, &(id, button)) in self.tiles.iter().enumerate() {
            let rect = self.tile_rect(i, n);
            if tree.rect(id) != Some(rect) {
                tree.set_rect(id, rect);
            }
            if let Some(t) = tree.control_mut::<FlagTile>(id) {
                t.state = state(button);
            }
        }
    }

    /// The buttons clicked since the last call, in tile order, each with
    /// whether its press was the second of a double click.
    pub fn take_clicks(&self, tree: &mut Tree) -> Vec<(ButtonHit, bool)> {
        self.tiles
            .iter()
            .filter_map(|&(id, b)| {
                let double = tree
                    .control_mut::<FlagTile>(id)
                    .and_then(|t| t.clicked.take())?;
                Some((b, double))
            })
            .collect()
    }

    /// Where each button's tile is on the screen.
    pub fn tile_rects(&self, tree: &Tree) -> Vec<(ButtonHit, Rect)> {
        let rects = self.tiles.iter();
        rects
            .filter_map(|&(id, b)| Some((b, tree.abs_rect(id)?)))
            .collect()
    }

    /// Whether its frame is still in the tree.
    pub fn is_live(&self, tree: &mut Tree) -> bool {
        tree.control_mut::<RowFrame>(self.frame).is_some()
    }

    /// Removes the row.
    pub fn close(self, tree: &mut Tree) {
        tree.remove(self.frame);
    }
}

#[cfg(test)]
mod tests {
    use super::{Align, HeroFlagRow, TileState};
    use crate::game::GameInput;
    use eden_client::maps::compass::flags::ButtonHit;

    fn click(tree: &mut crate::game::Tree, at: [f32; 2]) {
        let _ = tree.input(GameInput::PointerMoved(at));
        for pressed in [true, false] {
            let _ = tree.input(GameInput::PointerButton {
                pos: at,
                primary: true,
                pressed,
            });
        }
    }

    /// A tile's click says whether its press was the second of a double
    /// click (the frame message's double-click bit): single, then double
    /// inside the tree's window, then single again after it. Fails when the
    /// tile does not read the press's flag.
    #[test]
    fn a_tile_click_carries_the_double_click() {
        let mut tree = crate::game::test_support::tree([1024, 768]);
        let root = tree.root();
        let mut row = HeroFlagRow::open(&mut tree, root, [0.0, 0.0], None, Align::Centre);
        row.set(&mut tree, 2, |_| TileState::default());
        row.place(&mut tree, [400.0, 300.0]);
        let tile = row.tiles.get(1).map(|&(id, _)| id).expect("hero 1's tile");
        let rect = tree.abs_rect(tile).expect("placed");
        let k = tree.scale().px_per_unit;
        let at = [(rect.x + rect.w / 2.0) * k, (rect.y + rect.h / 2.0) * k];
        click(&mut tree, at);
        assert_eq!(row.take_clicks(&mut tree), [(ButtonHit::Flag(1), false)]);
        let _ = tree.advance(0.2);
        click(&mut tree, at);
        assert_eq!(row.take_clicks(&mut tree), [(ButtonHit::Flag(1), true)]);
        let _ = tree.advance(1.0);
        click(&mut tree, at);
        assert_eq!(row.take_clicks(&mut tree), [(ButtonHit::Flag(1), false)]);
    }

    /// Only the tiles take a press: on the row's empty end (two tiles in a
    /// nine-tile frame) the press reaches the world; on a tile, the tile.
    /// Fails when the row frame's `hit_test` takes every point.
    #[test]
    fn the_rows_empty_part_lets_a_press_through() {
        let mut tree = crate::game::test_support::tree([1024, 768]);
        let root = tree.root();
        let mut row = HeroFlagRow::open(&mut tree, root, [0.0, 0.0], None, Align::Centre);
        row.set(&mut tree, 1, |_| TileState::default());
        row.place(&mut tree, [400.0, 300.0]);
        let frame = tree.abs_rect(row.frame).expect("placed");
        let tile = tree.abs_rect(row.tiles[0].0).expect("placed");
        let k = tree.scale().px_per_unit;
        #[allow(clippy::cast_possible_truncation, reason = "a pixel on the screen")]
        let px = |x: f32, y: f32| [(x * k) as i32, (y * k) as i32];
        let path = |at| crate::game::inspect::probe(&tree, at).0;
        let mid = frame.y + frame.h / 2.0;
        let last = row.tiles.last().map(|&(id, _)| id).expect("tiles");
        let end = tree.abs_rect(last).expect("placed");
        let empty = if tile.x - frame.x > frame.right() - end.right() {
            px(frame.x + 1.0, mid)
        } else {
            px(frame.right() - 1.0, mid)
        };
        assert!(
            tile.x - frame.x > 2.0 || frame.right() - end.right() > 2.0,
            "an empty end"
        );
        assert!(
            path(empty).iter().all(|r| r.id != row.frame),
            "the empty end passes the press"
        );
        let on_tile = px(tile.x + tile.w / 2.0, tile.y + tile.h / 2.0);
        assert_eq!(path(on_tile).last().map(|r| r.id), Some(row.tiles[0].0));
    }
}
