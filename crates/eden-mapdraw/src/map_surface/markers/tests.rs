#![allow(
    clippy::expect_used,
    clippy::indexing_slicing,
    clippy::arithmetic_side_effects,
    clippy::cast_precision_loss,
    clippy::cast_possible_truncation,
    clippy::cast_sign_loss
)]

use eden_client::char_bar::{ARROW_TEXTURE, BAR_TEXTURE, BarSize, BarState, bar_mesh};
use eden_render::agent_markers::MarkerTexture;

use super::{texture_of, vertices};

/// A foe's consider colour.
const FOE: u32 = 0xFFFF_0000;

#[test]
fn the_two_file_ids_name_the_two_images() {
    assert_eq!(texture_of(BAR_TEXTURE), Some(MarkerTexture::Bar));
    assert_eq!(texture_of(ARROW_TEXTURE), Some(MarkerTexture::Arrow));
    assert_eq!(texture_of(9089), None);
}

#[test]
fn the_vertices_are_copied_field_for_field() {
    let mesh = bar_mesh(
        7,
        &BarState::default(),
        BarSize::default(),
        [1.0, 2.0, 3.0],
        [0.6, 0.8],
        FOE,
    );
    let copied = vertices(&mesh);
    assert_eq!(copied.len(), mesh.vertices.len());
    for (have, want) in copied.iter().zip(&mesh.vertices) {
        assert_eq!(
            (have.position, have.uv0, have.uv1),
            (want.position, want.uv0, want.uv1)
        );
    }
}
