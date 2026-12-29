//! `idiom::client_key`: the key blob, found by the search bytes. Made-up images for every
//! refusal; the retail builds in one `#[ignore]` test (set `EDEN_GAME_EXE_DIR` to the directory
//! holding them).

use crate::idiom::{self, CLIENT_KEY_BLOB_LEN, ClientKeyError};
use crate::pe::PeImage;

use super::malformed::{PeBuilder, SCN_CODE_EXEC_READ, SCN_INIT_READ};

const IMAGE_BASE: u32 = 0x0040_0000;
const TEXT_RVA: u32 = 0x1000;
const RDATA_RVA: u32 = 0x2000;
const DATA_RVA: u32 = 0x3000;
/// `.data`: initialised, readable, **writable**.
const SCN_INIT_READ_WRITE: u32 = 0xC000_0040;

/// The bytes the search looks for around `blob_va`, spelled out here because pinning them is the
/// point.
fn get_client_key(blob_va: u32) -> Vec<u8> {
    let mut out = vec![
        0x55, 0x8B, 0xEC, 0x8B, 0x45, 0x08, 0xC7, 0x00, 0x88, 0, 0, 0, 0xB8,
    ];
    out.extend_from_slice(&blob_va.to_le_bytes());
    out.extend_from_slice(&[0x5D, 0xC3]);
    out
}

/// A blob with `version` and a recognisable body.
fn blob(version: u32) -> Vec<u8> {
    let mut out = version.to_le_bytes().to_vec();
    out.extend_from_slice(&4u32.to_le_bytes());
    out.extend((0..CLIENT_KEY_BLOB_LEN - 8).map(|i| u8::try_from(i % 251).unwrap_or(0) ^ 0x5A));
    out
}

/// `functions` copies of them in `.text`, each naming `target`; the blob in `.rdata` and a second
/// copy in writable `.data`.
fn image(functions: usize, target: u32, version: u32) -> Vec<u8> {
    let mut code = vec![0xCC; 16];
    for _ in 0..functions {
        code.extend_from_slice(&get_client_key(target));
        code.extend_from_slice(&[0xCC; 13]);
    }
    PeBuilder::new()
        .section(*b".text\0\0\0", TEXT_RVA, SCN_CODE_EXEC_READ, code)
        .section(*b".rdata\0\0", RDATA_RVA, SCN_INIT_READ, blob(version))
        .section(
            *b".data\0\0\0",
            DATA_RVA,
            SCN_INIT_READ_WRITE,
            blob(version),
        )
        .build()
}

const RDATA_BLOB: u32 = IMAGE_BASE + RDATA_RVA;
const DATA_BLOB: u32 = IMAGE_BASE + DATA_RVA;

#[test]
fn one_body_yields_its_blob() {
    let bytes = image(1, RDATA_BLOB, 1);
    let pe = PeImage::parse(&bytes).unwrap();
    let key = idiom::client_key(&pe).expect("one body, a constant version-1 blob");
    assert_eq!(key.as_bytes().as_slice(), blob(1).as_slice());
}

#[test]
fn no_body_is_not_found() {
    let bytes = image(0, RDATA_BLOB, 1);
    let pe = PeImage::parse(&bytes).unwrap();
    assert_eq!(idiom::client_key(&pe), Err(ClientKeyError::NotFound));
}

/// Two places refuse even when both name the same address (the `build_id` rule: a second match
/// means the search stopped identifying).
#[test]
fn two_bodies_are_ambiguous_even_when_they_agree() {
    let bytes = image(2, RDATA_BLOB, 1);
    let pe = PeImage::parse(&bytes).unwrap();
    assert_eq!(
        idiom::client_key(&pe),
        Err(ClientKeyError::Ambiguous { sites: 2 })
    );
}

#[test]
fn an_unknown_version_is_refused() {
    let bytes = image(1, RDATA_BLOB, 2);
    let pe = PeImage::parse(&bytes).unwrap();
    assert_eq!(
        idiom::client_key(&pe),
        Err(ClientKeyError::UnknownVersion { version: 2 })
    );
}

/// A writable target's bytes in the file are only its starting value, and an address outside the
/// image is no blob at all.
#[test]
fn a_writable_or_unmapped_target_is_refused() {
    for target in [DATA_BLOB, IMAGE_BASE + 0x0010_0000, RDATA_BLOB + 8] {
        let bytes = image(1, target, 1);
        let pe = PeImage::parse(&bytes).unwrap();
        assert_eq!(
            idiom::client_key(&pe),
            Err(ClientKeyError::Unbacked { va: target }),
            "{target:#x}"
        );
    }
}

/// A match with a length other than `0x88` is something else.
#[test]
fn a_body_with_another_length_is_not_the_function() {
    let mut code = vec![0xCC; 16];
    let mut body = get_client_key(RDATA_BLOB);
    body[8] = 0x80;
    code.extend_from_slice(&body);
    let bytes = PeBuilder::new()
        .section(*b".text\0\0\0", TEXT_RVA, SCN_CODE_EXEC_READ, code)
        .section(*b".rdata\0\0", RDATA_RVA, SCN_INIT_READ, blob(1))
        .build();
    let pe = PeImage::parse(&bytes).unwrap();
    assert_eq!(idiom::client_key(&pe), Err(ClientKeyError::NotFound));
}

/// No blob byte reaches `Debug` or an error's text.
#[test]
fn debug_and_errors_carry_no_key_byte() {
    let bytes = image(1, RDATA_BLOB, 1);
    let pe = PeImage::parse(&bytes).unwrap();
    let key = idiom::client_key(&pe).unwrap();
    let rendered = format!("{key:?} {key:#?}");
    assert!(rendered.contains("136"), "{rendered}");
    // 0x5A ^ 0 = 90, the body's first byte; no byte list is printed at all.
    assert!(
        !rendered.contains("90") && !rendered.contains(", "),
        "{rendered}"
    );
    for e in [
        ClientKeyError::NotFound,
        ClientKeyError::Ambiguous { sites: 2 },
        ClientKeyError::Unbacked { va: RDATA_BLOB },
        ClientKeyError::UnknownVersion { version: 2 },
    ] {
        // No byte list: the blob's body starts 90, 91 (0x5A, 0x5B).
        let rendered = format!("{e} {e:?}");
        assert!(!rendered.contains("90, 91"), "{rendered}");
    }
}

/// The retail executables the search matches (`super::retail`; an older build without it is
/// passed over): each yields one version-1 blob and a build id, and executables of different
/// build ids have different blobs. At least one matches.
#[test]
#[ignore = "needs the retail executables; set EDEN_GAME_EXE_DIR"]
fn every_retail_build_yields_its_own_blob_and_build_id() {
    let Some(files) = super::retail::executables() else {
        return;
    };
    let mut blobs = Vec::new();
    for path in &files {
        let file = path.display();
        let bytes = super::retail::read(path);
        let pe = PeImage::parse(&bytes).unwrap();
        let key = match idiom::client_key(&pe) {
            Ok(key) => key,
            Err(ClientKeyError::NotFound) => {
                println!("{file}: no client-key getter");
                continue;
            }
            Err(e) => panic!("{file}: {e}"),
        };
        let build = idiom::build_id(&pe).unwrap_or_else(|| panic!("{file}: no build id"));
        blobs.push((build, key.into_bytes()));
    }
    assert!(!blobs.is_empty(), "no executable has the client-key getter");
    for (i, (a_build, a)) in blobs.iter().enumerate() {
        for (b_build, b) in blobs.iter().skip(i + 1) {
            if a_build != b_build {
                assert_ne!(a, b, "builds {a_build} and {b_build} share a blob");
            }
        }
    }
}
