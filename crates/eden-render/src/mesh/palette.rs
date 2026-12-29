//! The transform palette: how one draw's per-group matrices reach the vertex
//! stage, and the arithmetic `mesh.vert` performs on them.
//!
//! # What a palette is, and what it is NOT
//!
//! A geoset splits into `1..N` **groups**; each group names `1..=4` skeleton
//! transform ids; the Gr layer collapses each group's matrices into one by
//! componentwise unweighted mean (`eden_assets::model::combine`). What arrives here is
//! the *result* of that collapse: **one matrix per group, in group order,
//! densely, with no gaps** — and the vertex attribute at
//! [`MeshDesc::group_offset`](eden_assets::model::MeshDesc::group_offset) is
//! that same group index.
//!
//! **It is NOT indexed by transform id, and that is the one thing an
//! implementation can get catastrophically wrong.**
//! Group indices are window-relative: uploading the whole model's palette
//! and indexing it with a raw group index is wrong. Under a
//! bone-indexed build every vertex whose `group != transform_ids[group][0]`
//! draws at the wrong bone, which is nearly all of them: the picture is a
//! shredded character rather than a subtly wrong one.
//!
//!
//! # Why one buffer for the whole scene rather than one per draw
//!
//! Every posed part's palette is concatenated into a single `std430` storage
//! buffer ([`PaletteRows`]), written once per pose and read by every pass
//! that draws the part: the colour passes (set 1 binding 0), the shadow maps
//! and prepasses, the silhouettes, the reflection. Each draw names its own
//! window ([`PaletteWindow`]) with a base and a count. That is what makes
//! set 1 a **constant** of the pass — bound once per draw from one descriptor
//! set, whether or not the draw has a palette — instead of a per-draw
//! descriptor.
//!
//! The pass's single palette buffer is a valid set 1 for every draw, so the
//! no-palette case binds the same complete set that a skinned draw does and
//! selects the `pc.model` path with `pal.x == 0`.
//!
//! # The `+1` bias on the base, which is not decoration
//!
//! [`Pal::x`](Pal) is *the first row triple **plus one***. Zero means **no
//! palette**, and the vertex stage falls through to `pc.model`. Without the
//! bias the first palette in the buffer sits at base `0` and is
//! indistinguishable from *"this draw has none"* — so the first skinned part in
//! every frame would silently draw unskinned. That is the single likeliest
//! defect in this file and `each_draw_names_its_own_window` checks it.
//!
//! The per-vertex group→matrix lookup clamps that index against the count
//! actually uploaded.

use vulkano::buffer::Subbuffer;

use crate::{device::RenderDevice, error::RenderError};

/// One palette slot: **three rows of a 3×4**, translation in each row's `.w`,
/// with the implicit fourth row `(0, 0, 0, 1)`.
///
/// The same twelve floats in the same order as [`Transform`](super::Transform)
/// and as `eden_compat::Mat3x4`, so **nothing converts at the seam**
/// — `eden-client` composes a `Vec<[[f32; 4]; 3]>` and hands the slice
/// straight over.
///
/// A bare array and not a named struct, deliberately: this crate may not name
/// `eden-compat`, `eden-client` may not name this crate, and a `core` array is the
/// one type both can spell. That is why the seam
/// set stays at three and gains nothing for the palette.
pub type PaletteMatrix = [[f32; 4]; 3];

/// `vec4`s one [`PaletteMatrix`] occupies in the storage buffer.
///
/// Three, not four: the fourth row is implicit.
pub(crate) const ROWS_PER_MATRIX: usize = 3;

/// The push-constant word `mesh.vert` reads: `.x` the biased base, `.y` the
/// group count, `.zw` unused.
///
/// A `uvec4` and not a `uvec2` because std140 aligns a push-constant member to
/// 16 bytes anyway, so the two spare lanes cost nothing.
pub(crate) type Pal = [u32; 4];

/// The `Pal` a draw with no palette carries: **all zero**, so `pal.x == 0`
/// selects `mesh.vert`'s `pc.model` branch.
pub(crate) const NO_PALETTE: Pal = [0; 4];

/// Posed palettes in one device buffer, and each one's window.
#[derive(Debug)]
pub struct PaletteRows {
    rows: Subbuffer<[[f32; 4]]>,
    pal: Vec<Pal>,
}

/// One palette's place in its [`PaletteRows`]: what a draw or a caster reads.
#[derive(Debug, Clone, Copy)]
pub struct PaletteWindow<'a> {
    /// The buffer the window is in.
    pub(crate) rows: &'a Subbuffer<[[f32; 4]]>,
    /// The vertex stage's word: never [`NO_PALETTE`].
    pub(crate) pal: Pal,
}

impl PaletteRows {
    /// `palettes` in a buffer of their own.
    ///
    /// # Errors
    ///
    /// [`RenderError::Vulkan`] if the rows do not fit a `u32` or the buffer
    /// cannot be allocated.
    pub fn new(device: &RenderDevice, palettes: &[&[PaletteMatrix]]) -> Result<Self, RenderError> {
        Self::upload(device, None, palettes.iter().copied())
    }

    /// `palettes` written over `held`, or in a new buffer when it is too
    /// short. A held one is written behind the frame gate: a frame in flight
    /// may still read it.
    pub(crate) fn upload<'a, I>(
        device: &RenderDevice,
        held: Option<Subbuffer<[[f32; 4]]>>,
        palettes: I,
    ) -> Result<Self, RenderError>
    where
        I: IntoIterator<Item = &'a [PaletteMatrix]>,
        I::IntoIter: Clone,
    {
        let Packed { mut rows, pal } =
            pack(palettes.into_iter().map(Some)).ok_or(RenderError::Vulkan {
                context: "pack the transform palettes",
                source: "the packed palette rows do not fit a u32; a wrapped \
                         base would draw a part at another part's bones"
                    .into(),
            })?;
        let needed = u64::try_from(rows.len()).unwrap_or(u64::MAX);
        let rows = if let Some(held) = held.filter(|held| held.len() >= needed) {
            device
                .frame_gate()
                .write_prefix(&held, rows, "write the palette rows")?;
            held
        } else {
            // Room to grow: a crowd loads agent by agent.
            rows.resize(rows.len().next_power_of_two(), [0.0; 4]);
            super::palette_buffer(device, &rows)?
        };
        Ok(Self { rows, pal })
    }

    /// Palette `at`'s window, or `None` for an empty one (drawn unposed).
    #[must_use]
    pub fn window(&self, at: usize) -> Option<PaletteWindow<'_>> {
        let pal = *self.pal.get(at).filter(|&&pal| pal != NO_PALETTE)?;
        Some(PaletteWindow {
            rows: &self.rows,
            pal,
        })
    }

    /// The buffer, for the next [`PaletteRows::upload`].
    pub(crate) fn into_buffer(self) -> Subbuffer<[[f32; 4]]> {
        self.rows
    }
}

impl PaletteWindow<'_> {
    /// The window without the base's bias: its first row triple and its
    /// group count, as the shadow vertex stages read it.
    pub(crate) const fn unbiased(&self) -> [u32; 2] {
        let [biased, count, ..] = self.pal;
        [biased.saturating_sub(1), count]
    }
}

/// The one buffer `windows` are in (`None`: no window). A record binds one.
pub(crate) fn shared_rows<'a>(
    windows: impl IntoIterator<Item = Option<PaletteWindow<'a>>>,
) -> Result<Option<&'a Subbuffer<[[f32; 4]]>>, RenderError> {
    let mut windows = windows.into_iter().flatten().map(|window| window.rows);
    let first = windows.next();
    if windows.any(|rows| first != Some(rows)) {
        return Err(RenderError::Vulkan {
            context: "bind the transform palettes",
            source: "the draws' palettes are in more than one buffer".into(),
        });
    }
    Ok(first)
}

/// Every palette, concatenated, plus the window each one is read at.
#[derive(Debug, PartialEq)]
pub(crate) struct Packed {
    /// The palettes' rows, in the order given, `ROWS_PER_MATRIX` per group.
    /// **Never empty**: vulkano panics on a zero-length buffer, so palettes
    /// with no matrix still pack one row that nothing reads.
    pub(crate) rows: Vec<[f32; 4]>,
    /// One entry per palette, in the order given.
    pub(crate) pal: Vec<Pal>,
}

/// Concatenates the palettes and computes the window of each.
///
/// Returns `None` only when the packed row count does not fit a `u32`, which
/// needs 68 GB of palette and is refused rather than wrapped: a wrapped base
/// would draw a character at another character's bones, silently.
pub(crate) fn pack<'a, I>(palettes: I) -> Option<Packed>
where
    I: IntoIterator<Item = Option<&'a [PaletteMatrix]>>,
    I::IntoIter: Clone,
{
    // Sized once: growing the rows per palette re-copied them (a crowd's
    // frame is hundreds of KB).
    let palettes = palettes.into_iter();
    let total: usize = palettes.clone().flatten().map(<[_]>::len).sum();
    let mut rows: Vec<[f32; 4]> = Vec::with_capacity(total.saturating_mul(ROWS_PER_MATRIX).max(1));
    let mut pal: Vec<Pal> = Vec::with_capacity(palettes.size_hint().0);
    // Counted rather than derived from `rows.len()`, so the base is never one
    // integer division away from being three times wrong.
    let mut next_triple: u32 = 0;

    for palette in palettes {
        // An EMPTY palette is `NO_PALETTE` and not a zero-width window: the
        // shader's clamp floors at 0, so a real base with a count of 0 would
        // read the next draw's first triple. See the test of the same name.
        let Some(matrices) = palette.filter(|matrices| !matrices.is_empty()) else {
            pal.push(NO_PALETTE);
            continue;
        };

        let count = u32::try_from(matrices.len()).ok()?;
        // `+ 1`: zero means "no palette", so the first palette's base is 1.
        pal.push([next_triple.checked_add(1)?, count, 0, 0]);
        next_triple = next_triple.checked_add(count)?;
        rows.extend(matrices.iter().flatten().copied());
    }

    // vulkano panics on a zero-length buffer, and a frame of terrain, sky and
    // props is exactly that. The padding row is never read: every `pal` in
    // such a frame is `NO_PALETTE`.
    if rows.is_empty() {
        rows.push([0.0; 4]);
    }
    Some(Packed { rows, pal })
}

/// The row index `mesh.vert` computes for a vertex whose group attribute reads
/// `group`, under this draw's `pal`.
///
/// **A mirror of the GLSL, and its purpose is to be asserted against literals
/// rather than against the shader.** A mirror shares any error with the thing
/// it mirrors, so this cannot on its own prove the shader right — that is what
/// the GPU test is for. What it does buy is a CPU check that the *packing* and
/// the *lookup* agree, which is where a rotation-by-one hides.
///
/// **`#[cfg(test)]`, and deliberately so.** Nothing in the renderer computes
/// this — the vertex stage does. A copy compiled into the shipped build would
/// be a second implementation of an index nobody reads, and the next reader
/// would have to work out which of the two was authoritative.
#[cfg(test)]
pub(crate) fn row_index(pal: Pal, group: u32) -> Option<usize> {
    let [biased_base, count, ..] = pal;
    // `0` is "no palette" and is the reason for the bias; a base of 0 is a
    // real first palette, and `checked_sub` is what keeps the two apart.
    let base = biased_base.checked_sub(1)?;
    // Against `pal.y`, NOT against the buffer length: a draw whose group count
    // shrank must read its own last row rather than the next draw's first.
    let last = count.saturating_sub(1);
    let triple = base.checked_add(group.min(last))?;
    usize::try_from(triple).ok()?.checked_mul(ROWS_PER_MATRIX)
}

#[cfg(test)]
#[allow(
    clippy::float_cmp,
    reason = "every value below is a small integer, exact in f32; a tolerance \
              would let a rotated or bone-indexed palette pass, which is the \
              one thing these tests exist to catch"
)]
mod tests {
    use super::{NO_PALETTE, PaletteMatrix, ROWS_PER_MATRIX, pack, row_index};

    /// A palette slot whose twelve components are all distinct **and distinct
    /// from every other slot's**, so that a rotation by one, a reversal, a
    /// bone-indexed build and a per-table collapse all disagree with the right
    /// answer on every component.
    ///
    /// The fixture is chosen against the property under test rather than for
    /// convenience: a palette of identical or near-identical matrices — the
    /// shape a hand-written fixture takes by default — makes a rotation
    /// invisible.
    fn slot(group: u32) -> PaletteMatrix {
        let mut m: PaletteMatrix = [[0.0; 4]; 3];
        let mut k = 0.0_f32;
        for row in &mut m {
            for cell in row {
                #[expect(
                    clippy::cast_precision_loss,
                    reason = "group indices 0..4 are exact in f32; test scaffolding"
                )]
                let base = (group as f32) * 100.0;
                *cell = base + k + 1.0;
                k += 1.0;
            }
        }
        m
    }

    /// **THE PACKED ROWS ARE IN GROUP ORDER, DENSELY, WITH NO GAPS.**
    ///
    /// The invariant that is the whole
    /// correctness argument: palette slot `g` holds group `g`'s collapse, and
    /// the vertex attribute at `group_offset` is that same `g`.
    ///
    /// Fails on: reversing the uploaded palette; rotating it by one — the
    /// single likeliest upload bug, and the one invisible to any check
    /// comparing groups *to each other* (a relative check is blind to a uniform
    /// defect); writing four rows per matrix instead of three; transposing a
    /// matrix on the way in. The check is **absolute**: each group's twelve
    /// floats are compared against the literal that was handed over, not
    /// against its neighbours.
    #[test]
    fn the_packed_rows_are_in_group_order() {
        let palette = [slot(0), slot(1), slot(2)];
        let packed = pack([Some(palette.as_slice())]).expect("three slots fit a u32");

        assert_eq!(packed.rows.len(), 3 * ROWS_PER_MATRIX);
        for (g, want) in palette.iter().enumerate() {
            let at = g * ROWS_PER_MATRIX;
            assert_eq!(
                packed.rows.get(at..at + ROWS_PER_MATRIX),
                Some(want.as_slice()),
                "group {g}'s three rows must sit at 3*{g}, in row order"
            );
        }
        // The control that makes the assertions above discriminating: three
        // slots that happened to be equal would pass under a reversal too.
        assert_ne!(palette[0], palette[1]);
        assert_ne!(palette[1], palette[2]);
    }

    /// **EACH DRAW NAMES ITS OWN WINDOW: base, then count, and a draw with no
    /// palette consumes no rows.**
    ///
    /// Fails on: a base that does not advance — every draw would read the first
    /// draw's bones, which is a uniform defect and passes any check comparing
    /// groups within one draw. A base advanced by the *group* count rather than
    /// the row count — off by a factor of three. A `pal.y` holding the row
    /// count rather than the group count — the shader's clamp is then three
    /// times too permissive and reads into the next draw's window. A no-palette
    /// draw that still advanced the base.
    #[test]
    fn each_draw_names_its_own_window() {
        let first = [slot(0), slot(1)];
        let second = [slot(2), slot(3), slot(4)];
        let packed = pack([Some(first.as_slice()), None, Some(second.as_slice())])
            .expect("five slots fit a u32");

        assert_eq!(packed.rows.len(), 5 * ROWS_PER_MATRIX);
        assert_eq!(
            packed.pal,
            vec![[1, 2, 0, 0], NO_PALETTE, [3, 3, 0, 0]],
            "draw 0 owns triples 0..2 (biased base 1), draw 2 owns triples \
             2..5 (biased base 3), and the draw between them owns none"
        );
    }

    /// **AN EMPTY PALETTE IS *NO PALETTE*, NOT A ZERO-WIDTH WINDOW.**
    ///
    /// `Some(&[])` is expressible at the call site and its natural encoding —
    /// a real base with `pal.y == 0` — is a **bounds hole**: the shader's
    /// `last = pal.y > 0 ? pal.y - 1 : 0` yields 0, so the draw reads the row
    /// triple at its own base, which belongs to whichever draw was packed
    /// next, or is past the end of the buffer entirely.
    ///
    /// Fails on: encoding an empty palette as `[base + 1, 0, 0, 0]`.
    #[test]
    fn an_empty_palette_is_treated_as_no_palette() {
        let after = [slot(3)];
        let packed = pack([Some([].as_slice()), Some(after.as_slice())]).expect("one slot fits");

        assert_eq!(
            packed.pal.first(),
            Some(&NO_PALETTE),
            "an empty palette must select `pc.model`, not a zero-width window"
        );
        assert_eq!(row_index(NO_PALETTE, 0), None);
        assert_eq!(
            packed.pal.get(1).map(|p| p[0]),
            Some(1),
            "and it must consume no rows, so the next draw still starts at 0"
        );
    }

    /// **A FRAME IN WHICH NO DRAW CARRIES A PALETTE STILL ALLOCATES A ROW.**
    ///
    /// vulkano's `Buffer::from_iter` reaches `new_unsized`, whose own docs say
    /// *"Panics if `len` is zero"* — the same hazard `validate_mesh` refuses an
    /// empty geoset over. Every existing picture in this crate is such a frame:
    /// terrain, the sky shell, the props and every `mesh_picture_tests` fixture pass
    /// `group_offset: None`, so a packer that returned an empty buffer for
    /// them would panic the whole renderer on the first frame.
    ///
    /// Fails on: returning `rows` empty when nothing has a palette.
    #[test]
    fn a_frame_with_no_palette_still_allocates_a_row() {
        let packed = pack([None, None]).expect("nothing to pack");
        assert!(
            !packed.rows.is_empty(),
            "vulkano panics on a zero-length buffer; the padding row is never \
             read, because every `pal` here is NO_PALETTE"
        );
        assert_eq!(packed.pal, vec![NO_PALETTE, NO_PALETTE]);
    }
}
