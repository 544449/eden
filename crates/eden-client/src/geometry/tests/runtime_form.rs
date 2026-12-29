//! Which containers the runtime form expands, keeps or refuses.

use std::sync::Arc;

use eden_assets::map::{ChunkId, write_container};
use eden_assets::material::GEOMETRY_CHUNK_ID;
use eden_assets::model::{SKELETON_CHUNK_ID, TEXTURE_TABLE_CHUNK_ID};

use super::super::RuntimeForm;
use super::super::runtime_form::{DOWNLOAD_GEOMETRY_CHUNK_ID, DOWNLOAD_SKELETON_CHUNK_ID};

/// [`super::super::runtime_form::runtime_form`] over owned fixture bytes.
pub(super) fn runtime_form(container: Vec<u8>) -> Result<RuntimeForm, &'static str> {
    super::super::runtime_form::runtime_form(1, Arc::from(container.into_boxed_slice()))
}

fn container(chunks: &[(u32, &[u8])]) -> Vec<u8> {
    let chunks: Vec<_> = chunks
        .iter()
        .map(|&(id, bytes)| (ChunkId::from_raw(id), bytes))
        .collect();
    write_container(eden_assets::model::MODEL_RIFF_TYPE, &chunks)
        .expect("a small container is writable")
}

/// The renderable form is not a fixed point of the transform, and a head stream
/// that is already the form is served as it is. A file with neither form is left
/// to the caller's own parse: a skeleton file is a well-formed FFNA container
/// with no geometry chunk, and `report_no_geometry` says so.
#[test]
fn a_container_that_needs_no_expanding_is_left_alone() {
    let cases: [(&str, &[(u32, &[u8])]); 3] = [
        ("a renderable container", &[(GEOMETRY_CHUNK_ID, &[0; 16])]),
        (
            "a runtime skeleton beside a download one",
            &[
                (SKELETON_CHUNK_ID, &[0; 16]),
                (DOWNLOAD_SKELETON_CHUNK_ID, &[0; 4]),
            ],
        ),
        ("neither form", &[(TEXTURE_TABLE_CHUNK_ID, &[0; 4])]),
    ];
    for (case, chunks) in cases {
        assert!(
            matches!(runtime_form(container(chunks)), Ok(RuntimeForm::Served(_))),
            "{case}"
        );
    }
}

/// A download form that will not expand refuses the model with a reason naming
/// the form, rather than falling through to "no skeleton" or "no geometry
/// chunk".
#[test]
fn a_download_form_that_will_not_expand_is_refused() {
    for (chunk, bytes, form) in [
        (DOWNLOAD_SKELETON_CHUNK_ID, &[1u8, 2, 3, 4][..], "0x0BB9"),
        (DOWNLOAD_GEOMETRY_CHUNK_ID, &[0u8; 8][..], "0x0BB8"),
    ] {
        let refusal = runtime_form(container(&[(chunk, bytes)])).expect_err(form);
        assert!(
            refusal.contains(form),
            "the reason names the form that refused: {refusal}"
        );
    }
}
