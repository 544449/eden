//! Decrypting one record's payload, for a record whose coded string carried a
//! non-zero 64-bit security field.

//!
//!
//! The field is read as a little-endian `u64` and an RC4 key is generated from
//! it: the 8 bytes are spread over a 20-byte buffer and mixed with five
//! SHA-1-shaped rounds (the SHA-1 initial state folded into the constants).
//! The key (20 bytes) then decrypts the `size - 6` payload bytes with RC4,
//! `i`/`j` from 0. The plaintext takes the same raw-UTF-16 / bit-unpack test
//! and codecs as an unencrypted payload ([`crate::decode`]).
//!
//! Every routine above is plain RC4 except the key generation's mixing,
//! which is specific to the game.
//!
//! Source: cross-checked against `Py4GW Reforged` `string_table.py` `_decode_entry` (nothing
//! taken).

/// The key generation's output: a 20-byte RC4 key.
pub(crate) const KEY_BYTES: usize = 20;

/// The security field as the decrypt hands it to the key generation: 8 bytes.
const PASSWORD_BYTES: usize = 8;

/// The RC4 state size.
const STATE: usize = 256;

/// The key generation for 8 password bytes: `out[i] = password[i % 8]` for the
/// 20 bytes (a password longer than 20 would fold in by XOR; 8 never does),
/// then the five mixing rounds over the buffer as five little-endian words.
#[expect(
    clippy::many_single_char_names,
    reason = "the five SHA-1-shaped round registers, named as in the round"
)]
pub(crate) fn key(password: u64) -> [u8; KEY_BYTES] {
    let bytes = password.to_le_bytes();
    let mut buf = [0u8; KEY_BYTES];
    for (i, b) in buf.iter_mut().enumerate() {
        *b = bytes.get(i % PASSWORD_BYTES).copied().unwrap_or(0);
    }
    let mut w = [0u32; 5];
    for (word, chunk) in w.iter_mut().zip(buf.as_chunks::<4>().0.iter()) {
        *word = chunk
            .first_chunk::<4>()
            .map_or(0, |c| u32::from_le_bytes(*c));
    }
    let [w0, w1, w2, w3, w4] = w;
    let a = w0.wrapping_add(0x9fb4_98b3);
    let a30 = a.rotate_right(2);
    let b = w1.wrapping_add(a.rotate_left(5)).wrapping_add(0x66b0_cd0d);
    let b30 = b.rotate_right(2);
    let c = w2
        .wrapping_add((a & 0x2222_2222) ^ 0x7bf3_6ae2)
        .wrapping_add(b.rotate_left(5))
        .wrapping_add(0xf33d_5697);
    let d = w3
        .wrapping_add((b & (a30 ^ 0x59d1_48c0)) ^ 0x59d1_48c0)
        .wrapping_add(c.rotate_left(5))
        .wrapping_add(0xd675_e47b);
    let e = w0
        .wrapping_add(w4)
        .wrapping_add((c & (b30 ^ a30)) ^ a30)
        .wrapping_add(d.rotate_left(5))
        .wrapping_add(0xb453_c259);
    let out = [
        e,
        w1.wrapping_add(d),
        c.rotate_right(2).wrapping_add(w2),
        b30.wrapping_add(w3),
        w4.wrapping_add(a30),
    ];
    let mut key = [0u8; KEY_BYTES];
    for (chunk, word) in key.as_chunks_mut::<4>().0.iter_mut().zip(out) {
        chunk.copy_from_slice(&word.to_le_bytes());
    }
    key
}

/// RC4 over `data` with `key`: the key schedule (key byte `i % len`), then the
/// keystream combined in by exclusive or. An empty key leaves the data as is.
pub(crate) fn rc4(key: &[u8], data: &[u8]) -> Vec<u8> {
    if key.is_empty() {
        return data.to_vec();
    }
    let mut s = [0u8; STATE];
    for (i, v) in s.iter_mut().enumerate() {
        *v = u8::try_from(i).unwrap_or(0);
    }
    let mut j = 0u8;
    for i in 0..STATE {
        let at = i.checked_rem(key.len()).unwrap_or(0);
        let k = key.get(at).copied().unwrap_or(0);
        j = j
            .wrapping_add(s.get(i).copied().unwrap_or(0))
            .wrapping_add(k);
        s.swap(i, usize::from(j));
    }
    let (mut i, mut j) = (0u8, 0u8);
    data.iter()
        .map(|&byte| {
            i = i.wrapping_add(1);
            let si = s.get(usize::from(i)).copied().unwrap_or(0);
            j = j.wrapping_add(si);
            s.swap(usize::from(i), usize::from(j));
            let sj = s.get(usize::from(i)).copied().unwrap_or(0);
            let t = si.wrapping_add(sj);
            byte ^ s.get(usize::from(t)).copied().unwrap_or(0)
        })
        .collect()
}

#[cfg(test)]
mod tests {
    use super::{key, rc4};

    /// The published RC4 vector (`Key` / `Plaintext`).
    #[test]
    fn rc4_matches_the_published_vector() {
        let out = rc4(b"Key", b"Plaintext");
        assert_eq!(out, [0xBB, 0xF3, 0x16, 0xE8, 0xD9, 0x40, 0xAF, 0x0A, 0xD3]);
        assert_eq!(rc4(b"Key", &out), b"Plaintext");
    }

    /// The key generation is a pure function of the password and differs per password.
    #[test]
    fn the_key_depends_on_every_password_byte() {
        let base = key(0x0102_0304_0506_0708);
        for shift in (0..64).step_by(8) {
            assert_ne!(key(0x0102_0304_0506_0708 ^ (1 << shift)), base);
        }
        assert_eq!(key(0x0102_0304_0506_0708), base);
    }
}
