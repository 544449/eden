use super::{UiBlend, UiMesh, UiRect, UiTextureId, UiVertex, clamp_to_pixels, validate_mesh};

const VERTEX: UiVertex = UiVertex {
    position: [0.0, 0.0],
    tex_coord: [0.0, 0.0],
    color: [255, 255, 255, 255],
};

fn mesh<'a>(vertices: &'a [UiVertex], indices: &'a [u32]) -> UiMesh<'a> {
    UiMesh {
        texture: UiTextureId(0),
        clip_rect: UiRect::covering([64, 64]),
        vertices,
        indices,
        blend: UiBlend::Premultiplied,
    }
}

#[test]
fn a_mesh_whose_indices_address_vertices_is_accepted() {
    assert!(validate_mesh(&mesh(&[VERTEX; 3], &[0, 1, 2])).is_ok());
}

#[test]
fn an_out_of_range_index_is_rejected() {
    // The invariant the `draw_indexed` SAFETY comment rests on. Without
    // this the GPU reads past the vertex buffer, which is undefined
    // behaviour and not a visible artefact.
    let err = validate_mesh(&mesh(&[VERTEX; 3], &[0, 1, 3]))
        .expect_err("index 3 does not address a vertex of 3");
    assert!(err.to_string().contains('3'), "{err}");
}

#[test]
fn any_index_into_an_empty_mesh_is_rejected() {
    assert!(validate_mesh(&mesh(&[], &[0])).is_err());
    assert!(validate_mesh(&mesh(&[], &[])).is_ok());
}

#[test]
fn a_clip_rect_is_clamped_into_the_framebuffer() {
    let rect = UiRect {
        min: [-40.0, -40.0],
        max: [500.0, 500.0],
    };
    let scissor = rect.to_scissor([64, 32]);
    assert_eq!(scissor.offset, [0, 0]);
    assert_eq!(scissor.extent, [64, 32]);
}

#[test]
fn a_fractional_clip_rect_rounds_outwards() {
    let rect = UiRect {
        min: [1.4, 2.6],
        max: [10.2, 20.9],
    };
    let scissor = rect.to_scissor([64, 64]);
    assert_eq!(scissor.offset, [1, 2]);
    assert_eq!(scissor.extent, [10, 19]);
}

#[test]
fn an_inverted_clip_rect_yields_an_empty_scissor_not_an_underflow() {
    let rect = UiRect {
        min: [30.0, 30.0],
        max: [10.0, 10.0],
    };
    let scissor = rect.to_scissor([64, 64]);
    assert_eq!(scissor.extent, [0, 0]);
}

#[test]
fn nan_and_infinity_clamp_rather_than_escaping_the_framebuffer() {
    assert_eq!(clamp_to_pixels(f32::NAN, 64), 0);
    assert_eq!(clamp_to_pixels(f32::NEG_INFINITY, 64), 0);
    assert_eq!(clamp_to_pixels(f32::INFINITY, 64), 64);

    let rect = UiRect {
        min: [f32::NAN, f32::NAN],
        max: [f32::INFINITY, f32::INFINITY],
    };
    let scissor = rect.to_scissor([64, 32]);
    assert_eq!(scissor.offset, [0, 0]);
    assert_eq!(scissor.extent, [64, 32]);
}

#[test]
fn ui_vertex_matches_epaint_s_layout() {
    // `epaint::Vertex` is `#[repr(C)] { pos: Pos2, uv: Pos2, color: Color32 }`
    // -- two `f32` pairs and four `u8` -- which is 20 bytes, aligned to 4.
    // Read against epaint 0.36.1 (`mesh.rs`), unchanged from 0.33.
    assert_eq!(core::mem::size_of::<UiVertex>(), 20);
    assert_eq!(core::mem::align_of::<UiVertex>(), 4);

    // This assertion is NOT licence to reinterpret a `&[epaint::Vertex]` as a
    // `&[UiVertex]`: epaint's `unity` feature selects a second `Vertex`
    // declaration ordered `pos, color, uv`. Same size, same alignment, uv and
    // colour swapped -- so a size check passes and every glyph samples the
    // wrong texel. The adapter must copy field by name, which is what
    // `eden-cli`'s does; matching the layout buys a cheap copy, not a cast.
}
