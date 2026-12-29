#![expect(
    clippy::arithmetic_side_effects,
    clippy::cast_possible_truncation,
    reason = "test scaffolding over small literal layouts"
)]

use super::{Dx9sError, pass_cull_words};

/// An `.amat` v4 file of `(tag, payload)` chunks.
fn amat(chunks: &[(&[u8; 4], Vec<u8>)]) -> Vec<u8> {
    let mut out = b"AMAT".to_vec();
    out.extend_from_slice(&4_u32.to_le_bytes());
    for (tag, payload) in chunks {
        out.extend_from_slice(*tag);
        out.extend_from_slice(&(payload.len() as u32).to_le_bytes());
        out.extend_from_slice(payload);
    }
    out
}

fn put(buf: &mut Vec<u8>, at: usize, value: u32) {
    if buf.len() < at + 4 {
        buf.resize(at + 4, 0);
    }
    buf[at..at + 4].copy_from_slice(&value.to_le_bytes());
}

/// A `DX9S` chunk (tag included) with one technique whose passes carry
/// `words` at `+0x30`, and `pad` junk bytes before each record so no
/// self-relative offset is the trivial 4.
fn dx9s_chunk(words: &[u32], pad: usize) -> Vec<u8> {
    let mut c = b"DX9S".to_vec();
    put(&mut c, 0x04, 0); // len, patched below
    put(&mut c, 0x18, 1); // technique count
    let table = 0x20 + pad;
    put(&mut c, 0x1C, (table - 0x1C) as u32);
    let tech = table + 4 + pad;
    put(&mut c, table, (tech - table) as u32);
    c.resize(tech + 0x18, 0xEE);
    c[tech..tech + 4].copy_from_slice(b"TECH");
    put(&mut c, tech + 0x10, words.len() as u32);
    let passes = tech + 0x18 + pad;
    put(&mut c, tech + 0x14, (passes - (tech + 0x14)) as u32);
    let first = passes + 4 * words.len() + pad;
    for (i, word) in words.iter().enumerate() {
        let slot = passes + 4 * i;
        let record = first + 0x34 * i;
        put(&mut c, slot, (record - slot) as u32);
        c.resize(record + 0x34, 0xEE);
        c[record..record + 4].copy_from_slice(b"PASS");
        put(&mut c, record + 0x2C, 0xDEAD_BEEF); // not the cull word
        put(&mut c, record + 0x30, *word);
    }
    let len = (c.len() - 8) as u32;
    put(&mut c, 0x04, len);
    c
}

/// The payload of a chunk built by [`dx9s_chunk`] (tag and length stripped).
fn payload(chunk: &[u8]) -> Vec<u8> {
    chunk[8..].to_vec()
}

#[test]
fn each_pass_of_technique_0_yields_its_plus_0x30_word() {
    for pad in [0, 3, 16] {
        let file = amat(&[
            (b"GRMT", vec![0; 8]),
            (b"DX9S", payload(&dx9s_chunk(&[1, 2, 0], pad))),
        ]);
        assert_eq!(
            pass_cull_words(&file).unwrap(),
            Some(vec![1, 2, 0]),
            "pad {pad}"
        );
    }
}

#[test]
fn no_dx9s_chunk_or_no_technique_is_none_not_an_error() {
    assert_eq!(
        pass_cull_words(&amat(&[(b"GRMT", vec![0; 8])])).unwrap(),
        None
    );
    let mut chunk = dx9s_chunk(&[1], 0);
    put(&mut chunk, 0x18, 0);
    assert_eq!(
        pass_cull_words(&amat(&[(b"DX9S", payload(&chunk))])).unwrap(),
        None
    );
}

#[test]
fn malformed_input_is_refused_by_name() {
    assert_eq!(pass_cull_words(b"NOPE\x04\0\0\0"), Err(Dx9sError::NotAmat));
    assert!(pass_cull_words(b"AMA").is_err());

    // A pass record without its magic.
    let mut chunk = dx9s_chunk(&[1], 0);
    let at = chunk.len() - 0x34;
    chunk[at..at + 4].copy_from_slice(b"XXXX");
    assert_eq!(
        pass_cull_words(&amat(&[(b"DX9S", payload(&chunk))])),
        Err(Dx9sError::BadRecord)
    );

    // A technique table pointing past the chunk.
    let mut chunk = dx9s_chunk(&[1], 0);
    put(&mut chunk, 0x1C, 0x1000);
    assert!(pass_cull_words(&amat(&[(b"DX9S", payload(&chunk))])).is_err());

    // A negative self-relative offset before the chunk start.
    let mut chunk = dx9s_chunk(&[1], 0);
    put(&mut chunk, 0x1C, (-0x100_i32).cast_unsigned());
    assert_eq!(
        pass_cull_words(&amat(&[(b"DX9S", payload(&chunk))])),
        Err(Dx9sError::OutsideChunk)
    );

    // A pass count the chunk cannot hold.
    let mut chunk = dx9s_chunk(&[1], 0);
    let tech = 0x24;
    put(&mut chunk, tech + 0x10, 0x4000_0000);
    assert!(pass_cull_words(&amat(&[(b"DX9S", payload(&chunk))])).is_err());

    // A chunk length overrunning the file.
    let mut file = amat(&[(b"DX9S", payload(&dx9s_chunk(&[1], 0)))]);
    file.truncate(file.len() - 1);
    assert!(pass_cull_words(&file).is_err());
}
