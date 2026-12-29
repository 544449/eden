//! The mesh pass's pictures — synthetic fixtures and the retail character, drawn
//! headless — and every assertion behind them.
//!
//! Every assertion here is a **floor**, and the instrument is still a human
//! opening the BMP.
//!
//! # Where each of these actually runs — stated, not assumed
//!
//! | Group | Needs a GPU | Needs the archive | In CI |
//! |---|---|---|---|
//! | the ink and framing helpers' own tests | no | no | **run** |
//! | the synthetic-geometry tests | yes | no | **compile, run, and SKIP** |
//! | the retail picture | yes | yes | `#[ignore]`d, never runs |
//!
//! A machine with **no Vulkan loader and no software rasteriser**, and without
//! `EDEN_REQUIRE_VULKAN` set, still passes:
//! [`device_or_skip`](crate::gpu_tests::device_or_skip) takes the quiet branch
//! there and prints `SKIPPED -- NOT A PASS`. Every GPU test in this crate is
//! in that position.
//!
//! # What is deliberately NOT asserted
//!
//! * **"Taller than wide."** The game's bind pose is not known, and a T-pose makes
//!   arm span ≈ height, so a **correct** decode would fail — and the obvious repair
//!   to a failing assertion is to change what it points at. The ratio is
//!   **printed**; the assertion is written afterwards, with the measured number
//!   beside it, or not at all.
//! * **A plausibility band, a per-part bbox ratio, or any cross-part reference.**
//!   All three are invariant under the whole layout-error class: every part
//!   goes through one `VertexLayout`, so a layout defect is *uniform* and
//!   cancels in any ratio between parts. A ratio cannot see the defect it
//!   divides out.
//! * **A silhouette bbox tightened into an anatomy claim.** The framing bounds
//!   are derived from the measured box, so they check the *camera*, and
//!   saying so is what keeps them from being read as a claim about people.

//! # One module-level allow, and why it is not a blanket
//!
//! Everything in this file is test scaffolding: pixel counting, fixture
//! packing and framebuffer arithmetic over small literal extents, where an
//! overflow or a truncating divide would be a bug in the TEST rather than a
//! parse hazard. `clippy.toml` already grants unwrap/expect/indexing inside
//! `#[test]` functions, but scopes that grant to the test functions
//! themselves — and most of the code here is in helpers those functions call.
//! The same allow, and the same reasoning, as
//! the `eden-assets` retail tests.
#![allow(
    clippy::arithmetic_side_effects,
    clippy::integer_division,
    clippy::cast_precision_loss,
    clippy::cast_possible_truncation,
    clippy::cast_sign_loss,
    clippy::indexing_slicing,
    reason = "test scaffolding over literal extents; see the note above"
)]

use std::f32::consts::FRAC_PI_6;

use eden_assets::model::MeshDesc;

use crate::camera::{Camera, frame_bounding_box};
use crate::device::RenderDevice;
use crate::gpu_tests::{device_or_skip, write_bmp};
use crate::light::{CLEAR_COLOUR, PART_COLOURS};
use crate::mesh::{GpuMesh, MeshDraw, MeshPass};
use crate::offscreen::OffscreenTarget;

mod geometry;
mod shading;
mod texels;

/// A channel value above which a pixel counts as drawn.
///
/// **Restated here rather than shared from `eden-cli`'s `grid_shot`** (the
/// egui card grid's harness, since removed; this is now the one copy), on the
/// precedent this crate already sets for `EDEN_REQUIRE_VULKAN`: exposing a
/// test gate from another crate's public API to save fifteen lines would put
/// scaffolding in a library's surface. This is not two copies of one fact —
/// the two thresholds are each derived from their own crate's own clear
/// colour and would not move together.
const INK_THRESHOLD: u8 = 32;

/// The game's world up, as the composition root supplies it.
const GAME_UP: [f32; 3] = [0.0, 0.0, -1.0];

/// The direction from the subject's centre toward the eye: level, and
/// **perpendicular to `GAME_UP`**, which `frame_bounding_box` enforces. A
/// top-down camera would make a correctly decoded standing figure wider than
/// tall on screen.
///
/// **`+Y` puts the eye in FRONT of the subject.** The game's pregame bind pose faces
/// game north, so this axis is what makes a character's face and chest visible
/// rather than its shoulder blades.
///
/// `[0.0, -1.0, 0.0]` would take every picture from BEHIND the character.
/// `eden-cli` has its own copy at `+Y`; `grep VIEW_AXIS` finds both.
///
/// **No assertion in this file could see the difference.** Every check here —
/// silhouette extent, luminance spread, depth
/// ordering, textured fraction — is invariant under a 180° yaw, which is
/// exactly the transformation that separates the two values. The mirror hazard
/// of a mirrored render does not reach this either: **a back is not a
/// mirrored front**, so the discriminating instrument is *"can you see a
/// face"* — an eye, not an assertion.
const VIEW_AXIS: [f32; 3] = [0.0, 1.0, 0.0];

/// The vertical field of view these tests frame with. **A test parameter, and
/// not a game value.**
///
/// Nothing here depends on the value: every frustum number reaching `camera.rs`
/// is a parameter, and none of 30°, 75°, 1000 or 48000 is hardcoded anywhere in
/// the crate.
const FOV: f32 = FRAC_PI_6;

/// Every check is a share of the frame, its middle or the whole of it, so the
/// pictures are small.
const EXTENT: [u32; 2] = [128, 128];

/// One vertex of the synthetic fixtures: position and normal, stride 24.
type Vertex = ([f32; 3], [f32; 3]);

// ---------------------------------------------------------------------------
// Reading a rendered image
// ---------------------------------------------------------------------------

/// What one render tells us, measured from the image alone.
#[derive(Debug, Clone, Copy)]
struct Ink {
    inked: usize,
    total: usize,
    min_x: u32,
    max_x: u32,
    min_y: u32,
    max_y: u32,
    above_middle: usize,
    below_middle: usize,
    min_luminance: u16,
    max_luminance: u16,
    /// How many distinct luminance values the inked region holds.
    ///
    /// **This is the discriminator, and it separates three states from one
    /// image with no golden and no invented constant:** `inked == 0` is
    /// *nothing drew*; `inked > 0` with `distinct_luminance == 1` is *drew,
    /// but unshaded*; `inked > 0` with more is *shaded*. The ambient floor
    /// removes the black frame but **converts it into a uniformly ambient
    /// one**, which is exactly what a correct flat render looks like — so the
    /// floor alone removes the symptom and not the ambiguity. This number is
    /// what removes the ambiguity.
    ///
    /// **Named limit: a single flat triangle, or any geometry with one surface
    /// normal, legitimately has one luminance.** So an assertion on it must be
    /// scoped to a subject that cannot — a multi-part curved character — and
    /// must say so, or it fails on something correct later.
    distinct_luminance: usize,
}

impl Ink {
    fn fraction(self) -> f64 {
        if self.total == 0 {
            0.0
        } else {
            self.inked as f64 / self.total as f64
        }
    }

    fn width(self) -> u32 {
        self.max_x.saturating_sub(self.min_x).saturating_add(1)
    }

    fn height(self) -> u32 {
        self.max_y.saturating_sub(self.min_y).saturating_add(1)
    }
}

fn is_ink(texel: [u8; 4]) -> bool {
    texel[0].max(texel[1]).max(texel[2]) > INK_THRESHOLD
}

/// Sums the ink of one readback. Luminance is the plain channel sum, which is
/// all a *variance* claim needs — a weighted one would add a constant nobody
/// measured.
fn measure(pixels: &[u8], extent: [u32; 2]) -> Ink {
    let mut ink = Ink {
        inked: 0,
        total: (extent[0] as usize) * (extent[1] as usize),
        min_x: u32::MAX,
        max_x: 0,
        min_y: u32::MAX,
        max_y: 0,
        above_middle: 0,
        below_middle: 0,
        min_luminance: u16::MAX,
        max_luminance: 0,
        distinct_luminance: 0,
    };
    let mut seen = std::collections::BTreeSet::new();
    let middle = extent[1] / 2;
    for y in 0..extent[1] {
        for x in 0..extent[0] {
            let texel = crate::gpu_tests::texel(pixels, extent, x, y);
            if !is_ink(texel) {
                continue;
            }
            ink.inked += 1;
            ink.min_x = ink.min_x.min(x);
            ink.max_x = ink.max_x.max(x);
            ink.min_y = ink.min_y.min(y);
            ink.max_y = ink.max_y.max(y);
            if y < middle {
                ink.above_middle += 1;
            } else {
                ink.below_middle += 1;
            }
            let luminance = u16::from(texel[0]) + u16::from(texel[1]) + u16::from(texel[2]);
            ink.min_luminance = ink.min_luminance.min(luminance);
            ink.max_luminance = ink.max_luminance.max(luminance);
            seen.insert(luminance);
        }
    }
    ink.distinct_luminance = seen.len();
    ink
}

/// The fraction of texels that are byte-identical between two readbacks.
fn identical_fraction(a: &[u8], b: &[u8]) -> f64 {
    if a.len() != b.len() || a.is_empty() {
        return 0.0;
    }
    let same = a
        .as_chunks::<4>()
        .0
        .iter()
        .zip(b.as_chunks::<4>().0.iter())
        .filter(|(x, y)| x == y)
        .count();
    same as f64 / (a.len() / 4) as f64
}

// ---------------------------------------------------------------------------
// Synthetic geometry
// ---------------------------------------------------------------------------

/// The descriptor for the fixtures below: position at 0, normal at 12,
/// stride 24.
fn synthetic_desc(vertex_count: u32, index_count: u32, with_normal: bool) -> MeshDesc {
    MeshDesc {
        // The synthetic fixtures are position + normal and carry no texcoord:
        // they exercise the geometry path, and a texture on a hand-written
        // prism would test the fixture rather than the decode.
        // Forced by `MeshDesc` gaining the terrain blend's texcoord sets 1 and
        // 2. NOT an omission and not a degradation:
        // this fixture carries NO texcoord at all, as the line above says, so
        // there is no set for 1 and 2 to be additional to. The mesh pass could
        // not read them anyway -- `vertex_input_state` binds three attributes
        // and `mesh.vert` declares three locations, which
        // `the_mesh_pass_ignores_texcoord_sets_1_and_2_in_both_the_key_and_the_input`
        // asserts.
        normal_offset: if with_normal {
            std::num::NonZeroU16::new(12)
        } else {
            None
        },
        ..MeshDesc::bare(
            vertex_count,
            std::num::NonZeroU16::new(24).expect("24 is not zero"),
            index_count,
        )
    }
}

fn pack(vertices: &[Vertex]) -> Vec<u8> {
    let mut out = Vec::with_capacity(vertices.len() * 24);
    for (position, normal) in vertices {
        for value in position.iter().chain(normal) {
            out.extend_from_slice(&value.to_le_bytes());
        }
    }
    out
}

fn pack_indices(indices: &[u16]) -> Vec<u8> {
    indices.iter().flat_map(|i| i.to_le_bytes()).collect()
}

/// An axis-aligned box as eight corners with cube-corner normals and twelve
/// triangles.
///
/// Corner normals rather than face normals because eight shared vertices
/// cannot carry six face directions — and because a cube-corner normal has no
/// zero component, so a misread cannot land on a plausible small value.
fn box_mesh(min: [f32; 3], max: [f32; 3]) -> (Vec<Vertex>, Vec<u16>) {
    let mut vertices = Vec::with_capacity(8);
    for corner in 0..8u16 {
        let position = [
            if corner & 1 == 0 { min[0] } else { max[0] },
            if corner & 2 == 0 { min[1] } else { max[1] },
            if corner & 4 == 0 { min[2] } else { max[2] },
        ];
        let signs = [
            if corner & 1 == 0 { -1.0 } else { 1.0 },
            if corner & 2 == 0 { -1.0 } else { 1.0 },
            if corner & 4 == 0 { -1.0 } else { 1.0 },
        ];
        let unit = 1.0 / 3.0_f32.sqrt();
        vertices.push((
            position,
            [signs[0] * unit, signs[1] * unit, signs[2] * unit],
        ));
    }
    #[rustfmt::skip]
    let indices = vec![
        0, 1, 3, 0, 3, 2, // -z
        4, 6, 7, 4, 7, 5, // +z
        0, 4, 5, 0, 5, 1, // -y
        2, 3, 7, 2, 7, 6, // +y
        0, 2, 6, 0, 6, 4, // -x
        1, 5, 7, 1, 7, 3, // +x
    ];
    (vertices, indices)
}

/// A quad facing the camera at a fixed `y`, spanning `half` in `x` and `z`.
fn quad_mesh(y: f32, half: f32) -> (Vec<Vertex>, Vec<u16>) {
    let normal = [0.0, -1.0, 0.0];
    let vertices = vec![
        ([-half, y, -half], normal),
        ([half, y, -half], normal),
        ([half, y, half], normal),
        ([-half, y, half], normal),
    ];
    (vertices, vec![0, 1, 2, 2, 3, 0])
}

fn upload(pass: &MeshPass, vertices: &[Vertex], indices: &[u16], with_normal: bool) -> GpuMesh {
    let desc = synthetic_desc(
        u32::try_from(vertices.len()).expect("a fixture fits u32"),
        u32::try_from(indices.len()).expect("a fixture fits u32"),
        with_normal,
    );
    pass.upload_mesh(desc, &pack(vertices), &pack_indices(indices))
        .expect("a synthetic fixture uploads")
}

/// A draw of `mesh` as the fixtures here make it: opaque, untextured, no alpha
/// test. They exercise geometry and lighting, not a material's blend state.
fn opaque_draw(mesh: &GpuMesh, base_colour: [f32; 3]) -> MeshDraw<'_> {
    MeshDraw {
        cull: crate::FaceCull::None,
        mesh,
        transform: crate::mesh::Transform::IDENTITY,
        base_colour,
        atlas: None,
        blend: None,
        alpha_test: None,
        palette: None,
        stages: None,
        depth: crate::DepthRule::OPAQUE,
        band: crate::DrawBand::OPAQUE,
        pass: 0,
        alpha: crate::DrawAlpha::FULL,
        lights: crate::NO_LIGHTS,
    }
}

fn render(
    target: &OffscreenTarget,
    pass: &mut MeshPass,
    camera: &Camera,
    draws: &[MeshDraw<'_>],
) -> Vec<u8> {
    let mut builder = target
        .begin_command_buffer()
        .expect("begin the command buffer");
    target
        .begin(&mut builder, CLEAR_COLOUR)
        .expect("begin the render pass");
    pass.record(&mut builder, target.extent(), camera, draws)
        .expect("record the mesh draws");
    target.finish(builder).expect("submit and read back")
}

/// [`render`] through the bindless path's direct-record reference
/// ([`MeshPass::set_direct_record`]: the caller's order, one `draw_indexed`
/// per draw), so a reversed list still proves the depth buffer.
fn render_direct(
    target: &OffscreenTarget,
    pass: &mut MeshPass,
    camera: &Camera,
    draws: &[MeshDraw<'_>],
) -> Vec<u8> {
    let mut builder = target
        .begin_command_buffer()
        .expect("begin the command buffer");
    target
        .begin(&mut builder, CLEAR_COLOUR)
        .expect("begin the render pass");
    pass.set_direct_record(true);
    pass.record_bindless(&mut builder, target.extent(), camera, draws)
        .expect("record the mesh draws");
    pass.set_direct_record(false);
    target.finish(builder).expect("submit and read back")
}

fn depth_target_and_pass(device: &RenderDevice) -> (OffscreenTarget, MeshPass) {
    let target = OffscreenTarget::with_depth(device, EXTENT).expect("a target with depth");
    let pass = MeshPass::new(device, target.subpass()).expect("the mesh pass builds");
    (target, pass)
}

// ---------------------------------------------------------------------------
// CPU tests — these run in CI
// ---------------------------------------------------------------------------

// ---------------------------------------------------------------------------
// GPU, synthetic geometry — these run on a workstation and SKIP in CI
// ---------------------------------------------------------------------------

// ---------------------------------------------------------------------------
// The picture: GPU + the retail archive. `#[ignore]`d, and it never runs in CI
// ---------------------------------------------------------------------------

/// The retail path, and the helpers it needs to reach the archive.
///
/// **These helpers are a second copy of
/// the `eden-assets` retail tests'**, and that is a real
/// cost rather than an oversight. The alternative is a public test-only
/// archive API on `eden-assets`, which is refused — *a
/// dev-dependency that shapes the public API is a real dependency wearing a
/// disguise* — and an integration test cannot see `vulkano`, which is why
/// the picture test lives inside the library at all. If they drift, **the
/// `eden-assets` copy is canonical**: it is the one the `eden-assets` tests
/// depend on.
///
/// `eden-container` and `eden-compress` are `[dev-dependencies]` of
/// `eden-render`, and that is load-bearing: *a test may reach the archive;
/// the renderer may not.*
mod retail;
