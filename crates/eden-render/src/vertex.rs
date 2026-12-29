//! The two vertex layouts, and the one lint they force.
//!
//! vulkano's `Vertex` derive counts a field's elements by dividing its size by
//! the format's block size. The workspace sets `clippy::integer_division` to
//! warn -- it is a real hazard in the parsers, where a truncating divide becomes
//! an out-of-bounds read -- and the lint fires on the `derive` token itself, so
//! an `#[allow]` on the struct does not reach it: the attribute's own span is
//! resolved against the *enclosing* scope. A module-level allow is the smallest
//! thing that works, and putting both vertex types in one module is what keeps
//! it from covering any hand-written arithmetic.
#![allow(
    clippy::integer_division,
    reason = "vulkano's `Vertex` derive; see the module docs"
)]

use vulkano::{buffer::BufferContents, pipeline::graphics::vertex_input::Vertex};

/// A vertex of the offscreen quad.
///
/// Positions are already in normalised device coordinates; the quad proves the
/// pipeline, not a camera.
#[derive(Debug, Clone, Copy, BufferContents, Vertex)]
#[repr(C)]
pub(crate) struct QuadVertex {
    #[format(R32G32_SFLOAT)]
    pub(crate) position: [f32; 2],
    #[format(R32G32_SFLOAT)]
    pub(crate) tex_coord: [f32; 2],
}

/// A vertex of a UI mesh. Layout-compatible with `epaint::Vertex`.
#[derive(Debug, Clone, Copy, PartialEq, BufferContents, Vertex)]
#[repr(C)]
pub struct UiVertex {
    /// Position in framebuffer pixels, origin top-left.
    #[format(R32G32_SFLOAT)]
    pub position: [f32; 2],
    /// Texture coordinate, `0.0..=1.0`.
    #[format(R32G32_SFLOAT)]
    pub tex_coord: [f32; 2],
    /// Premultiplied sRGBA.
    #[format(R8G8B8A8_UNORM)]
    pub color: [u8; 4],
}
