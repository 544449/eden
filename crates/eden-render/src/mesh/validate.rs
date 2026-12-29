//! The pure checks every upload runs over untrusted geoset bytes.

use eden_assets::model::MeshDesc;

use super::{U32_BYTES, VEC2_BYTES, VEC3_BYTES};
use crate::error::RenderError;

/// Bytes of `vertices` the draw actually reads.
pub(super) fn vertex_bytes_used(desc: MeshDesc) -> Result<usize, RenderError> {
    usize::try_from(desc.vertex_count)
        .ok()
        .and_then(|count| count.checked_mul(usize::from(desc.stride.get())))
        .ok_or(RenderError::MeshBufferTooSmall {
            what: "vertices",
            expected: usize::MAX,
            actual: 0,
        })
}

/// Each attribute of `desc` within its stride, checked against its own
/// width ([`validate_mesh`]'s first rule after the index width).
fn check_attributes(desc: &MeshDesc) -> Result<(), RenderError> {
    // Each attribute checked against ITS OWN width. The texcoord is two
    // floats, not three, so folding it into the `VEC3_BYTES` loop would
    // refuse a legal layout whose texcoord ends exactly at the stride — which
    // `gr_fvf 0x0107` does: 28 + 8 = 36.
    let stride = desc.stride.get();
    for (offset, width) in [
        (Some(desc.position_offset), VEC3_BYTES),
        (
            desc.normal_offset.map(std::num::NonZeroU16::get),
            VEC3_BYTES,
        ),
        (
            desc.texcoord0_offset.map(std::num::NonZeroU16::get),
            VEC2_BYTES,
        ),
        (
            desc.texcoord1_offset.map(std::num::NonZeroU16::get),
            VEC2_BYTES,
        ),
        (
            desc.texcoord2_offset.map(std::num::NonZeroU16::get),
            VEC2_BYTES,
        ),
        (
            desc.texcoord3_offset.map(std::num::NonZeroU16::get),
            VEC2_BYTES,
        ),
        // Texcoord sets 4 and 5 (attributes 9-10).
        (
            desc.texcoord4_offset.map(std::num::NonZeroU16::get),
            VEC2_BYTES,
        ),
        (
            desc.texcoord5_offset.map(std::num::NonZeroU16::get),
            VEC2_BYTES,
        ),
        // The tangent frame (attributes 7-8, `dx9s.vert`).
        (
            desc.tangent_offset.map(std::num::NonZeroU16::get),
            VEC3_BYTES,
        ),
        (
            desc.bitangent_offset.map(std::num::NonZeroU16::get),
            VEC3_BYTES,
        ),
        // The group index is one u32, so it too is checked against its own
        // width: `gr_fvf 0x0107` puts it at 12 in a stride of 36, and a layout
        // whose group ended exactly at the stride would be refused by a
        // `VEC3_BYTES` check.
        (desc.group_offset.map(std::num::NonZeroU16::get), U32_BYTES),
    ]
    .into_iter()
    .filter_map(|(offset, width)| Some((offset?, width)))
    {
        if offset.checked_add(width).is_none_or(|end| end > stride) {
            return Err(RenderError::AttributePastStride { offset, stride });
        }
    }
    Ok(())
}

/// Checks a descriptor and its bytes, and decodes the indices.
///
/// Separate from the upload, and pure, so that every refusal has a CPU test
/// that runs in CI rather than only where a GPU exists.
pub(super) fn validate_mesh(
    desc: MeshDesc,
    vertices: &[u8],
    indices: &[u8],
) -> Result<Vec<u16>, RenderError> {
    if desc.index_width != 2 {
        return Err(RenderError::UnsupportedIndexWidth {
            width: desc.index_width,
        });
    }

    check_attributes(&desc)?;

    // **A zero-length buffer is REFUSED, because vulkano PANICS on one.**
    // `Buffer::from_iter` reaches `new_unsized`, whose own docs say *"Panics
    // if `len` is zero"*. `Geoset::lod_range(Lod::L1)` yields an empty range
    // whenever the LOD1 index count is `0`, and `GeosetError::ZeroCount` does
    // not guard that -- so a descriptor with nothing to draw is reachable
    // from the format. Every path over archive bytes must answer what happens
    // on malformed input, and *"panics"* is the wrong answer even when today's
    // caller cannot ask the question.
    if desc.vertex_count == 0 {
        return Err(RenderError::EmptyMesh { what: "vertices" });
    }
    if desc.index_count == 0 {
        return Err(RenderError::EmptyMesh { what: "indices" });
    }

    let needed = vertex_bytes_used(desc)?;
    if vertices.len() < needed {
        return Err(RenderError::MeshBufferTooSmall {
            what: "vertices",
            expected: needed,
            actual: vertices.len(),
        });
    }

    let index_bytes = usize::try_from(desc.index_count)
        .ok()
        .and_then(|count| count.checked_mul(2))
        .ok_or(RenderError::MeshBufferTooSmall {
            what: "indices",
            expected: usize::MAX,
            actual: indices.len(),
        })?;
    if indices.len() < index_bytes {
        return Err(RenderError::MeshBufferTooSmall {
            what: "indices",
            expected: index_bytes,
            actual: indices.len(),
        });
    }

    if !desc.index_count.is_multiple_of(3) {
        // Not refused: the driver draws floor(n / 3) triangles, and both
        // `geoset.rs`'s own docs and the client describe one
        // triangle list spanning all groups. There is no known input that
        // produces this; if one appears it is a decode finding, which is what
        // this line is for.
        tracing::warn!(
            index_count = desc.index_count,
            "index count is not a multiple of three; the last partial triangle \
             will not be drawn"
        );
    }

    // Little-endian decode -- correct on aarch64 too -- AND the bounds check the `draw_indexed` SAFETY comment rests
    // on, in one pass over the bytes.
    let mut decoded = Vec::with_capacity(usize::try_from(desc.index_count).unwrap_or(0));
    for chunk in indices
        .get(..index_bytes)
        .unwrap_or_default()
        .as_chunks::<2>()
        .0
    {
        let mut pair = [0u8; 2];
        pair.copy_from_slice(chunk);
        let index = u16::from_le_bytes(pair);
        if u32::from(index) >= desc.vertex_count {
            return Err(RenderError::MeshIndexOutOfRange {
                index: u32::from(index),
                vertex_count: desc.vertex_count,
            });
        }
        decoded.push(index);
    }

    Ok(decoded)
}

/// The buffer half of the sky shell's and the water disc's checks, after
/// their own index width and layout checks: neither buffer empty, the vertex
/// block long enough for `vertex_count * stride`, the index block long enough
/// for `index_count` 16-bit indices, and every index inside `vertex_count`.
/// Returns the decoded indices. Both halves of the `draw_indexed` soundness
/// argument; neither implies the other.
pub(crate) fn u16_mesh_buffers(
    desc: MeshDesc,
    vertices: &[u8],
    indices: &[u8],
) -> Result<Vec<u16>, RenderError> {
    // A zero-length buffer is refused because vulkano panics on one; see
    // `validate_mesh`, which carries the citation.
    if desc.vertex_count == 0 {
        return Err(RenderError::EmptyMesh { what: "vertices" });
    }
    if desc.index_count == 0 {
        return Err(RenderError::EmptyMesh { what: "indices" });
    }

    let needed = usize::try_from(desc.vertex_count)
        .ok()
        .and_then(|count| count.checked_mul(usize::from(desc.stride.get())))
        .ok_or(RenderError::MeshBufferTooSmall {
            what: "vertices",
            expected: usize::MAX,
            actual: vertices.len(),
        })?;
    if vertices.len() < needed {
        return Err(RenderError::MeshBufferTooSmall {
            what: "vertices",
            expected: needed,
            actual: vertices.len(),
        });
    }

    let index_bytes = usize::try_from(desc.index_count)
        .ok()
        .and_then(|count| count.checked_mul(2))
        .ok_or(RenderError::MeshBufferTooSmall {
            what: "indices",
            expected: usize::MAX,
            actual: indices.len(),
        })?;
    // `get` rather than a slice index, so a descriptor that outruns its bytes
    // is the error above rather than a panic. The length test and the read are
    // one expression, which is the point: two of them can disagree.
    let Some(used) = indices.get(..index_bytes) else {
        return Err(RenderError::MeshBufferTooSmall {
            what: "indices",
            expected: index_bytes,
            actual: indices.len(),
        });
    };

    let pairs = used.as_chunks::<2>().0.iter();
    let mut decoded = Vec::with_capacity(pairs.len());
    for pair in pairs {
        let index = u16::from_le_bytes(*pair);
        if u32::from(index) >= desc.vertex_count {
            return Err(RenderError::MeshIndexOutOfRange {
                index: u32::from(index),
                vertex_count: desc.vertex_count,
            });
        }
        decoded.push(index);
    }
    Ok(decoded)
}
