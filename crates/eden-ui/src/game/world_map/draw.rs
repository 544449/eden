//! What the frame draws and the mouse it queues: the host's data for one
//! map picture, and what a cached layer of it moves by.

use crate::game::layer::LayerKey;
use crate::game::{Blend, Rect, TextureRef, Unit};
use eden_client::maps::overlay::SurfaceLine;
use eden_client::ui_strings::StringKey;
use std::sync::Arc;

/// The player icon's side, frame units.
pub const ICON_SIDE: Unit = 32.0;
/// The icon's texture.
pub const ICON_TEXTURE: u32 = 23_867;

/// One textured quad, frame-local, **y up** (`[x0, y0, x1, y1]`, `y0` the
/// bottom), as `eden_client::maps::world_map::draw::TileQuad` has it.
#[derive(Clone, Debug, PartialEq)]
pub struct MapQuad {
    /// The texture.
    pub texture: TextureRef,
    /// The rect.
    pub frame: [f32; 4],
    /// `[u0, v0, u1, v1]`, `v0` the top row.
    pub uv: [f32; 4],
    /// Straight RGBA.
    pub colour: [u8; 4],
    /// The exploration alpha over the quad, or `None` (all explored).
    pub fog: Option<FogGrid>,
    /// The material's op: 7 (alpha) for the tiles, 4 (src-alpha add) for a
    /// location icon layer's list op, 15 for the
    /// detail and cloud-shadow models (`eden_client::maps::clouds`).
    pub blend: Blend,
}

/// The exploration alpha at the corners of a `cells[0] × cells[1]` grid laid
/// over a quad (the alpha grid creation's vertex alpha):
/// `(cells[0] + 1) · (cells[1] + 1)` bytes, row-major, the top row first.
/// It multiplies the quad's alpha and is interpolated across each cell.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct FogGrid {
    /// Cells across and down.
    pub cells: [u32; 2],
    /// The corner alphas.
    pub alpha: Vec<u8>,
}

/// The player icon.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct MapIcon {
    /// Its texture.
    pub texture: TextureRef,
    /// Its bottom-left corner, frame-local, y up.
    pub at: [f32; 2],
    /// Message `0x59`'s two rows over the quad's own UV (`u, v` in `0..1`).
    pub uv: [[f32; 4]; 2],
    /// Opacity, `0..=1`.
    pub alpha: f32,
}

/// The mission map's player arrow: the compass's arrow mesh, one unit per frame unit, through rows
/// `u`, `v` (y up) about `at`.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct MapArrow {
    /// Its texture (23867).
    pub texture: TextureRef,
    /// The pivot, frame-local, y up.
    pub at: [f32; 2],
    /// Row `U`.
    pub u: [f32; 2],
    /// Row `V`.
    pub v: [f32; 2],
}

/// A textured square over the tiles: a mission-map marker, flag or quest
/// point (`eden_client::maps::mission_map::layers`). Op 7 (alpha).
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct MapSprite {
    /// The texture.
    pub texture: TextureRef,
    /// The centre, frame-local, y up.
    pub at: [f32; 2],
    /// The side, frame units.
    pub side: f32,
    /// Counter-clockwise turn, radians (y up).
    pub angle: f32,
    /// `[u0, v0, u1, v1]`, `v0` the top row.
    pub uv: [f32; 4],
    /// Straight RGBA.
    pub colour: [u8; 4],
}

/// A filled disc with a rim over the tags: GWToolbox's
/// locked-area highlight (`DrawLockedAreaHighlights`: `AddCircleFilled` in
/// the colour, `AddCircle` in it at full alpha).
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct MapDisc {
    /// The centre, frame-local, y up.
    pub at: [f32; 2],
    /// The radius, frame units.
    pub radius: f32,
    /// The fill, straight RGBA; the rim is it at full alpha.
    pub colour: [u8; 4],
}

/// A triangle list in one draw, a colour per
/// vertex, frame-local, y up (GWToolbox's minimap symbols:
/// `eden_client::maps::compass::symbols`).
#[derive(Clone, Debug, Default, PartialEq)]
pub struct MapMesh {
    /// Positions, three per triangle.
    pub positions: Vec<[f32; 2]>,
    /// Straight RGBA, one per position.
    pub colours: Vec<[u8; 4]>,
}

/// A textured triangle strip over the tiles, frame-local, y up: the
/// Factions frontier (`eden_client::maps::world_map::frontier`). Op 7 (alpha),
/// white with each vertex's alpha.
#[derive(Clone, Debug, PartialEq)]
pub struct MapStrip {
    /// The texture.
    pub texture: TextureRef,
    /// Positions.
    pub positions: Vec<[f32; 2]>,
    /// Texture coordinates.
    pub uv: Vec<[f32; 2]>,
    /// Vertex alphas.
    pub alpha: Vec<u8>,
    /// Triangle list.
    pub indices: Vec<u32>,
}

/// A location tag's name label (`eden_client::maps::world_map::draw::TagLabel`,
/// whose table holds the rules), placed by `label_rect`.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct MapLabel {
    /// The tag's centre (the location), frame-local, y up.
    pub at: [f32; 2],
    /// The icon's native size; `None` when the tag has no icon.
    pub icon: Option<[f32; 2]>,
    /// The name's string id.
    pub name: u32,
    /// Text style 7 or 8.
    pub style: u32,
    /// `0xff00ff00` (the selected quest's map) rather than the style's.
    pub green: bool,
    /// The tags' fade, `0..=1`.
    pub alpha: f32,
}

/// A hovered marker's tip: a text tip whose top-left sits `(32, 32)` right of
/// and below the pointer (at `(10, 10, {x + 32, y − 32})`, y up).
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct MapTip {
    /// The pointer, frame-local, top-down, whole units.
    pub at: [i32; 2],
    /// The marker's name.
    pub key: StringKey,
    /// Further lines under it (an elite marker's map and note).
    pub more: [Option<StringKey>; 2],
    /// The tip's owner, frame-local, top-down: placed at the default record
    /// (the tip's set position: its top-right corner, the tip's bottom-left on
    /// it). `None`: the pointer-following placement at [`Self::at`].
    pub owner: Option<Rect>,
    /// A profession id (1-10) whose icon
    /// goes in front of the first line ([`profession_icon`]); `None`: text
    /// only.
    pub profession: Option<u32>,
}

/// The party window's profession icons, one
/// image list (file 387039, an ATEX DXT5 1024×64 sheet of 64×64 cells).
pub const PROFESSION_ICONS: u32 = 387_039;
/// The cell per profession id 0-10.
pub const PROFESSION_ICON_CELLS: [u32; 11] = [10, 9, 7, 4, 5, 3, 2, 0, 8, 6, 1];

/// The image-list cell of `profession`'s icon; `None` past the table.
#[must_use]
pub fn profession_icon(profession: u32) -> Option<crate::game::skin::ImageCell> {
    let index = *PROFESSION_ICON_CELLS.get(usize::try_from(profession).ok()?)?;
    Some(crate::game::skin::ImageCell {
        index,
        cell: [64, 64],
        sheet: [1024, 64],
    })
}

impl MapTip {
    /// The icon in front of the first line, as the tip draws it.
    pub(super) fn icon(&self) -> Option<(u32, crate::game::skin::ImageCell)> {
        self.profession
            .and_then(profession_icon)
            .map(|cell| (PROFESSION_ICONS, cell))
    }

    /// Its lines, top first.
    pub(super) fn lines(&self) -> Vec<StringKey> {
        std::iter::once(self.key)
            .chain(self.more.iter().flatten().copied())
            .collect()
    }
}

/// Quads the host hands again unchanged while they hold,
/// equal by pointer (a frame's compare of thousands of quads is skipped).
#[derive(Clone, Debug, Default)]
pub struct SharedQuads(pub Arc<[MapQuad]>);

impl PartialEq for SharedQuads {
    fn eq(&self, other: &Self) -> bool {
        Arc::ptr_eq(&self.0, &other.0)
    }
}

/// How far two places may disagree and still be one move,
/// frame units.
const MOVE_EPSILON: f32 = 1e-2;

/// The one offset every item of `new` is `old`'s moved by (`place` reads an
/// item's place, `same` compares the rest), or `None`.
fn moved<T>(
    new: &[T],
    old: &[T],
    place: impl Fn(&T) -> [f32; 2],
    same: impl Fn(&T, &T) -> bool,
) -> Option<[f32; 2]> {
    if new.len() != old.len() {
        return None;
    }
    let (first_new, first_old) = (new.first()?, old.first()?);
    let [a, b] = [place(first_new), place(first_old)];
    let d = [a[0] - b[0], a[1] - b[1]];
    new.iter()
        .zip(old)
        .all(|(n, o)| {
            let [pn, po] = [place(n), place(o)];
            (pn[0] - po[0] - d[0]).abs() < MOVE_EPSILON
                && (pn[1] - po[1] - d[1]).abs() < MOVE_EPSILON
                && same(n, o)
        })
        .then_some(d)
}

/// [`moved`] for quads: their corner moves; size, art and fog stay.
#[allow(clippy::float_cmp, reason = "the same item: bit-equal art fields")]
fn moved_quads(new: &[MapQuad], old: &[MapQuad]) -> Option<[f32; 2]> {
    moved(
        new,
        old,
        |q| [q.frame[0], q.frame[1]],
        |n, o| {
            (n.frame[2] - n.frame[0] - (o.frame[2] - o.frame[0])).abs() < MOVE_EPSILON
                && (n.frame[3] - n.frame[1] - (o.frame[3] - o.frame[1])).abs() < MOVE_EPSILON
                && n.texture == o.texture
                && n.uv == o.uv
                && n.colour == o.colour
                && n.blend == o.blend
                && n.fog == o.fog
        },
    )
}

impl LayerKey for Vec<MapQuad> {
    fn moved_by(&self, built: &Self) -> Option<[f32; 2]> {
        moved_quads(self, built)
    }
}

impl LayerKey for Vec<MapSprite> {
    #[allow(clippy::float_cmp, reason = "the same item: bit-equal art fields")]
    fn moved_by(&self, built: &Self) -> Option<[f32; 2]> {
        moved(
            self,
            built,
            |s| s.at,
            |n, o| {
                n.texture == o.texture
                    && n.side == o.side
                    && n.angle == o.angle
                    && n.uv == o.uv
                    && n.colour == o.colour
            },
        )
    }
}

impl LayerKey for Vec<MapLabel> {
    #[allow(clippy::float_cmp, reason = "the same item: bit-equal art fields")]
    fn moved_by(&self, built: &Self) -> Option<[f32; 2]> {
        moved(
            self,
            built,
            |l| l.at,
            |n, o| {
                n.icon == o.icon
                    && n.name == o.name
                    && n.style == o.style
                    && n.green == o.green
                    && n.alpha == o.alpha
            },
        )
    }
}

impl LayerKey for SharedQuads {
    fn moved_by(&self, built: &Self) -> Option<[f32; 2]> {
        moved_quads(&self.0, &built.0)
    }
}

/// The pathing map on a map frame: `draw`'s points (already cut) placed at
/// `p · scale + offset`, frame-local, y up. A pan moves `offset` only, so the
/// cached layer moves instead of being drawn again.
#[derive(Clone, Debug)]
pub struct MapPathing {
    /// The projected, clipped map.
    pub draw: Arc<eden_client::maps::pathing_overlay::draw::PathingDraw>,
    /// Frame units per unit of `draw`, per axis.
    pub scale: [f32; 2],
    /// Where `draw`'s origin lands.
    pub offset: [f32; 2],
    /// The ground's ramp image, with the height gradient.
    pub ramp: Option<TextureRef>,
}

impl MapPathing {
    /// `p` placed, frame-local.
    #[must_use]
    pub fn place(&self, p: [f32; 2]) -> [f32; 2] {
        [
            p[0] * self.scale[0] + self.offset[0],
            p[1] * self.scale[1] + self.offset[1],
        ]
    }
}

impl PartialEq for MapPathing {
    #[allow(clippy::float_cmp, reason = "the same placement: bit-equal")]
    fn eq(&self, other: &Self) -> bool {
        Arc::ptr_eq(&self.draw, &other.draw)
            && self.scale == other.scale
            && self.offset == other.offset
            && self.ramp == other.ramp
    }
}

impl LayerKey for MapPathing {
    fn moved_by(&self, built: &Self) -> Option<[f32; 2]> {
        let same_scale = (0..2).all(|i| {
            let (a, b) = (self.scale.get(i), built.scale.get(i));
            a.zip(b)
                .is_some_and(|(a, b)| (a - b).abs() <= f32::EPSILON * a.abs().max(1.0))
        });
        (Arc::ptr_eq(&self.draw, &built.draw) && same_scale && self.ramp == built.ramp).then(|| {
            [
                self.offset[0] - built.offset[0],
                self.offset[1] - built.offset[1],
            ]
        })
    }
}

/// What the frame draws. The same frame serves the mission map's content
/// (`game::mission_map`), which uses `arrow` in place of `icon`.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct WorldMapDraw {
    /// The world map's tiles, first, over the black ground: one
    /// cached layer ([`crate::game::layer::LayerCache`]); op 7 only.
    pub base: Vec<MapQuad>,
    /// Quads in draw order, over [`Self::base`].
    pub quads: Vec<MapQuad>,
    /// The location tags' layers after [`Self::quads`] (and the
    /// strips), one cached layer; ops 7 and 4 only.
    pub tags: Vec<MapQuad>,
    /// The tags' blinking layers, drawn each frame over
    /// [`Self::tags`].
    pub tag_blinks: Vec<MapQuad>,
    /// The hovered marker's tip.
    pub tip: Option<MapTip>,
    /// The world map's inset (the viewport mission): the zone icon's point,
    /// frame-local, y up, for the callout; the content then clips to the
    /// frame.
    pub inset_icon: Option<[f32; 2]>,
    /// The location tags' name labels, over everything else; one cached
    /// layer.
    pub labels: Vec<MapLabel>,
    /// Sprites over the tiles, in draw order.
    pub sprites: Vec<MapSprite>,
    /// Discs over the tags, under [`Self::sprites`] (the
    /// locked-area highlight).
    pub discs: Vec<MapDisc>,
    /// Coloured triangles over [`Self::sprites`]
    /// (the minimap's symbols).
    pub meshes: Vec<MapMesh>,
    /// Sprites after [`Self::sprites`] (the elite markers), one
    /// cached layer; op 7 only.
    pub elites: Vec<MapSprite>,
    /// The Cartographer's squares, after the quads and strips,
    /// one cached layer; op 7 only.
    pub carto: SharedQuads,
    /// The pathing map (`eden_client::maps::pathing_overlay::draw`), placed on the
    /// frame ([`MapPathing`]): over the tiles and the Cartographer, under the
    /// markers; one cached layer. **OURS** (a GWToolbox mod).
    pub pathing: Option<MapPathing>,
    /// The Vanquish overlay's static layer (`eden_client::maps::vanquish_overlay::
    /// draw::static_draw`: the fog image, the inaccessible frame, border and
    /// frontier), placed like [`Self::pathing`] and drawn under it (the
    /// pathing map over the fog); one cached layer. **OURS** (a mod).
    pub vanquish: Option<MapPathing>,
    /// Its foe markers and compass ring, frame-local (`MapPathing` at unit
    /// scale), redrawn every frame over [`Self::vanquish`].
    pub vanquish_live: Option<MapPathing>,
    /// The frontier strips, drawn before quad [`Self::strips_at`] (over the
    /// tiles and the overlay models, under the location icons).
    pub strips: Vec<MapStrip>,
    /// See [`Self::strips`]; past the quads: after them.
    pub strips_at: usize,
    /// The player icon.
    pub icon: Option<MapIcon>,
    /// The mission map's player arrow.
    pub arrow: Option<MapArrow>,
    /// Map-mod lines (`eden_client::maps::overlay::on_frame`, the quest
    /// path), frame-local, y up, over the sprites and under the player's
    /// icon or arrow. **OURS** (a GWToolbox mod).
    pub lines: Vec<SurfaceLine>,
    /// A status line at the bottom-left (GWToolbox's "Calculating path...",
    /// `WorldMapWidget.cpp:1290-1296`: `{16, bottom − 48}` in the text
    /// colour). **OURS** (a GWToolbox mod).
    pub status: Option<StringKey>,
}

/// The mouse as the frame saw it, frame-local, top-down; the host turns it
/// into the client's y-up messages.
#[derive(Clone, Copy, Debug, PartialEq)]
pub enum WorldMapInput {
    /// A button went down (`0x24`).
    Down {
        /// The client's button number.
        button: u32,
        /// Where.
        pos: [Unit; 2],
        /// The second press of a double click (flags bit 0).
        double: bool,
    },
    /// The pointer moved with `buttons` held (`0x2c`).
    Move {
        /// Where.
        pos: [Unit; 2],
        /// The held mask (bit = button number).
        buttons: u32,
    },
    /// A button went up; `buttons` are still held (`0x2e`).
    Up {
        /// The held mask.
        buttons: u32,
    },
    /// The wheel (`0x2f`), in notches.
    Wheel(f32),
    /// The gamepad cursor's stick (`0x2f` and `0x30`): to the right and up,
    /// in notches.
    Scroll([f32; 2]),
}

#[cfg(test)]
mod tests {
    use super::{PROFESSION_ICON_CELLS, profession_icon};

    /// Each profession's icon is its table cell
    /// on the 1024×64 sheet (Warrior cell 9 at x 576, Dervish cell 1 at x 64);
    /// past the table there is none.
    #[test]
    fn a_profession_names_its_icon_cell() {
        let warrior = profession_icon(1).expect("Warrior");
        assert_eq!(warrior.texels(), ([576, 0], [64, 64]));
        let dervish = profession_icon(10).expect("Dervish");
        assert_eq!(dervish.texels(), ([64, 0], [64, 64]));
        assert!(profession_icon(11).is_none());
        assert_eq!(PROFESSION_ICON_CELLS.len(), 11);
    }
}
