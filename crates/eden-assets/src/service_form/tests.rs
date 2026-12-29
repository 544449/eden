//! `bloat_service_form`: one test per the file bloat arm.

#![allow(clippy::indexing_slicing, reason = "fixtures of known sizes")]

use super::{ServiceFormError, StoredForm, bloat_service_form};
use crate::map::bloat::ModelCollision;
use crate::map::{ChunkId, MAGIC, write_container};
use crate::texture::atex_write::encode_atex;
use crate::texture::{AtexImage, DEFAULT_DIMENSION_CAP, TextureFormat};

fn run(served: &[u8]) -> Result<StoredForm, ServiceFormError> {
    let mut models = |_: u32| None::<ModelCollision>;
    bloat_service_form(served, &mut models, None)
}

fn riff(kind: u8) -> Vec<u8> {
    let mut b = MAGIC.to_vec();
    b.push(kind);
    b.extend_from_slice(&[0; 8]);
    b
}

/// **A served ATEX is replaced by its whole chain** (the ATEX image bloat).
#[test]
fn service_form_texture_replaces_stream_0() {
    let level = vec![0u8; 4 * 16];
    let served = encode_atex(TextureFormat::Dxt5, 8, 8, &[&level]);
    let Ok(StoredForm::Replace(stored)) = run(&served) else {
        panic!("an ATEX is replaced");
    };
    let image = AtexImage::parse(&stored, DEFAULT_DIMENSION_CAP).expect("parses");
    assert_eq!(image.desc().levels, 4, "8x8 has four levels");
}

/// **A served map keeps stream 0 and gains stream 1** (the map file bloat).
#[test]
fn service_form_map_writes_stream_1() {
    let chunk = ChunkId::from_raw(9 | 1 << 28);
    let served = write_container(3, &[(chunk, &[9][..])]).expect("small");
    assert!(matches!(
        run(&served),
        Ok(StoredForm::Beside { stream: 1, .. })
    ));
}

/// **A model gets stream 2** or its own refusal.
#[test]
fn service_form_model_writes_stream_2() {
    for kind in [2, 5] {
        let r = run(&riff(kind));
        assert!(
            matches!(
                r,
                Ok(StoredForm::Beside { stream: 2, .. }) | Err(ServiceFormError::Model(_))
            ),
            "{r:?}"
        );
    }
}

/// **What the client leaves alone, and what it asserts on.**
#[test]
fn service_form_pass_through_and_refusals() {
    assert_eq!(run(b"OggS...."), Ok(StoredForm::Unchanged));
    assert_eq!(run(b"AT"), Ok(StoredForm::Unchanged));
    assert_eq!(run(&riff(8)), Ok(StoredForm::Unchanged));
    // An ATTX that will not load as a 256x256 DXT3 tile is stored as served.
    assert_eq!(run(b"ATTX0000"), Ok(StoredForm::Unchanged));
    for kind in [1, 4, 6, 7, 9] {
        assert_eq!(run(&riff(kind)), Err(ServiceFormError::RiffType(kind)));
    }
}

/// **A model file with no `0x0BB8` keeps its skeleton** (the model decompressor
/// expands every model file): stream 2 is `bloat_skeleton`'s, not a refusal.
#[test]
fn service_form_skeleton_only_model_writes_stream_2() {
    let mut bb9 = [0u8; 0x2C];
    bb9[..4].copy_from_slice(&0x26u32.to_le_bytes());
    let served = write_container(2, &[(ChunkId::from_raw(0x0BB9), &bb9[..])]).expect("small");
    let want = crate::model::bloat::bloat_skeleton(&served).expect("expands");
    assert_eq!(
        run(&served),
        Ok(StoredForm::Beside {
            stream: 2,
            bytes: want
        })
    );
}
