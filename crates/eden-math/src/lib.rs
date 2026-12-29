//! Generic mathematical primitives. Mathematically well-behaved by design.
//!
//! Client *compatibility* semantics live in `eden-compat`, not here. Do not
//! bend this crate to reproduce quirks.
//!
//! # The one documented exception: [`geometry`]
//!
//! [`geometry`] holds the client's own segment/line/circle primitives,
//! matching the client bit for bit. That looks like a violation of the paragraph
//! above and is a deliberate, bounded exception, for a plain reason: these routines all return
//! **discrete** results, so tolerance is meaningless: the fix is not a looser epsilon but
//! reproducing the comparison operator, operand order and literal threshold exactly. A
//! "mathematically well-behaved" segment intersection that disagrees with the client about which
//! side of an edge a point falls on is not better behaved; it is wrong in a way the player can see.
//!
//! The rule that survives is the narrower one: this crate reproduces client
//! *comparisons*, and `eden-compat` reproduces client *arithmetic quirks* — the
//! integer table `sqrt`, the `+INF` sentinels, the deliberate
//! non-renormalisation. Anything needing those belongs in `eden-compat`.
//!
//! [`Vec3`] also carries Eden's own general vector maths (`dot`, `cross`,
//! `length`, `normalize`, `+`, `-`, `* f32`, unary `-`). Those are the ordinary
//! case of the paragraph at the top, not client-exact routines; they sit on the
//! type that lives in [`geometry`] and say so there.
//!
//! # The ordinary case: [`matrix`]
//!
//! [`matrix`] is what this crate looks like when the paragraph at the top
//! applies. Nothing in it mirrors the client, it follows no client evaluation
//! model, and it carries no coordinate convention — it is kept a separate
//! module from [`geometry`] for exactly that reason: a `Mat4`
//! living inside the documented exception would read as another thing taken
//! from the client. It does fix an *algebra* convention, because a matrix type
//! that leaves one implicit is unusable; the module states and tests
//! that convention.
//!
//! [`v3`] is the same ordinary case for plain `[f32; 3]` arrays: one fixed
//! expression per helper, no fused multiply-add.

pub mod geometry;
pub mod matrix;
pub mod v3;

pub use geometry::{
    Circle, Vec2, Vec3, closest_point_to_segment, dist_sq_from_segment,
    dist_sq_from_segment_with_t, intersect_line_circle, intersect_segments,
};
pub use matrix::{LookAtError, Mat4, look_at};
