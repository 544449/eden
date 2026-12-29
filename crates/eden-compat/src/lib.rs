//! The client's behavioural compatibility semantics.
//!
//! Where the original client is mathematically strange, this crate reproduces
//! the strangeness faithfully and says what it is.
//!
//! # Scope
//!
//! This crate holds the arithmetic whose bit-exact result feeds movement --
//! pathfinding, collision, the ground and click queries built on them, and
//! the integer table math and the client RNG those use. Exact reproductions
//! whose consumer is the renderer, animation, UI maps or asset generation
//! (the group collapse, billboards, particles, map transforms, the foliage
//! scatter) live with that consumer and keep their own golden tests; being
//! exact does not by itself place a routine here. Tolerance-permitted math
//! lives in `eden-math`.
//! The exact-required set reaches
//! **no transcendental function at all** -- movement direction is eight exact
//! integer rotations of a server-supplied vector, and the server's sync check
//! covers only position and velocity. This crate does not implement or link
//! a `sin`/`cos`/`atan2`/libm; that is not an oversight, it is the whole
//! point of the scoping.
//!
//! `glam` is forbidden here: a SIMD-oriented vector library
//! contracts differently than the scalar per-operation model below, and
//! using it would defeat the reason this crate exists.
//!
//! # The two things every routine here must get right
//!
//! **`f32` per operation on the game thread.** Every result there rounds to a 24-bit
//! significand; a routine that differs says so at its site. Code that runs **off** the game
//! thread may round at 53 bits.
//!
//! **No FMA contraction.** Rust does not fuse `*` and `+` into `mul_add` by
//! default; this crate must not do it by hand either. `mul_add` rounds the
//! product and sum together as one operation, where the client rounds twice.
//! There is no `mul_add` call in this crate.
//!
//! # Modules
//!
//! - [`table_math`]: the client's reciprocal, inverse square root and square
//!   root -- integer table lookups, not FPU operations; their tables computed at first
//!   use, equal to the client's.
//! - [`eval`]: the evaluation-model helpers above, and
//!   [`eval::within_range_sq`], the squared-distance comparison primitive
//!   -- distance and range checks in the client are squared, never rooted.
//! - [`line_math`]: the client's line intersection, Eden's one copy.
//! - [`pick`]: the click pick — the ray, the terrain grid march, the
//!   walkable-prop mesh test, the agent cylinders and their composition;
//!   exact-required.
//! - [`collision`]: agent body-blocking leaves — contact reach², time to
//!   contact, the sidestep candidate, the agent cell rectangle.

pub mod client_random;
pub mod collision;
pub mod eval;
pub mod intersect;
pub mod line_math;
pub mod pick;
pub mod table_math;

/// A client matrix's twelve floats: three rows of four, **translation in each
/// row's `.w`**, with the implicit fourth row `(0, 0, 0, 1)` (the client's
/// matrix layout is this crate's).
///
/// Deliberately a bare array rather than a named struct: `eden-assets` already
/// owns that type as `model::PoseMatrix` and this crate may not name it (the
/// dependency runs the other way -- `eden-assets -> eden-compat`). A caller
/// converts with `pose_matrix.rows`, which is the same twelve floats in the
/// same order.
///
/// **This type carries no coordinate convention** -- no axis, no handedness,
/// no up vector -- and no flags word.
pub type Mat3x4 = [[f32; 4]; 3];

pub use client_random::ClientRandom;
pub use eval::{magnitude_sq, sq, within_range_sq};
pub use line_math::intersect_lines;
pub use table_math::{table_inv, table_inv_sqrt, table_sqrt};
