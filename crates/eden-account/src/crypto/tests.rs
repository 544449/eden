use super::{
    CLIENT_KEY_BLOB_LEN, CryptoError, DH_VALUE_LEN, DhParams, KeyExchange, Limbs, Odd,
    PrivateExponent, Rc4, Rc4Key, SERVER_MASK_LEN, SessionCiphers, limbs_from_le, limbs_to_le,
    mod_exp, whiten_rc4_key,
};

/// The modulus in the form [`mod_exp`] takes it. `DhParams::new` does this
/// on the production path; the two tests that call `mod_exp` directly
/// build their own group and have to do it themselves.
fn odd_modulus(bytes: &[u8; DH_VALUE_LEN]) -> Odd<Limbs> {
    Odd::new(limbs_from_le(bytes)).expect("the test moduli are odd by construction")
}

// -- fixtures ----------------------------------------------------------
//
// SYNTHETIC. `N` is a 512-bit prime generated for these tests and `B` is
// `g^b mod N` for the private `b` below. They belong to no client build
// and must never be used to talk to anything. The module docs' "runtime
// config, not constants" rule is about the production path; this is the
// other side of the same rule -- a real blob in a test file is a constant
// that gets copied.
//
// `TEST_A` and `TEST_S_LOW20` were computed by Python's `pow`, an
// implementation with nothing in common with `crypto-bigint`'s.

/// A synthetic 512-bit prime modulus, little-endian.
const TEST_N: [u8; DH_VALUE_LEN] = [
    0x83, 0xe2, 0xee, 0xa0, 0xf1, 0x4f, 0xdf, 0xcd, 0x99, 0x1d, 0xd5, 0xb7, 0x56, 0xb9, 0xfe, 0xc4,
    0x07, 0xf6, 0x61, 0xdb, 0x0f, 0xb1, 0x6d, 0xf1, 0x4f, 0x30, 0xb3, 0xa0, 0x17, 0x84, 0xe5, 0x42,
    0x98, 0xfa, 0xbe, 0xd4, 0x62, 0x6d, 0x38, 0xc9, 0xa9, 0xe3, 0xfb, 0x55, 0xe3, 0xa1, 0x70, 0x97,
    0x1d, 0x01, 0x59, 0xaa, 0x2a, 0xc2, 0x8c, 0x86, 0xc5, 0x1d, 0x7d, 0x75, 0xe9, 0xaf, 0x7a, 0xa9,
];

/// `B = 4^b mod N` for [`TEST_SERVER_PRIVATE`], little-endian.
const TEST_B: [u8; DH_VALUE_LEN] = [
    0x1f, 0x3e, 0x72, 0xd0, 0x0c, 0x46, 0xc0, 0xbf, 0x22, 0xab, 0x57, 0xca, 0x42, 0xc1, 0x32, 0xef,
    0xed, 0xb0, 0xdf, 0xd6, 0xd5, 0x74, 0xe7, 0x7d, 0x95, 0xa0, 0x5e, 0x03, 0x12, 0x17, 0x14, 0xd1,
    0xc1, 0x5c, 0xfe, 0x04, 0xb3, 0xf2, 0x12, 0x34, 0x60, 0x7f, 0x7c, 0x84, 0xac, 0x19, 0x2b, 0xcb,
    0x72, 0x3e, 0xad, 0xa7, 0x13, 0x0d, 0xad, 0xce, 0x2e, 0xe4, 0x7c, 0x2f, 0x0a, 0xb0, 0xed, 0x75,
];

/// The client's private exponent `r` for the vectors below, little-endian.
const TEST_R: [u8; DH_VALUE_LEN] = [
    0x18, 0xf8, 0xe3, 0x99, 0x37, 0xd1, 0xb5, 0x82, 0xb1, 0xcf, 0x85, 0xfd, 0x18, 0xf5, 0x1b, 0x30,
    0x2e, 0x81, 0xde, 0xd0, 0xc5, 0xd8, 0x29, 0xca, 0xc9, 0xa8, 0x0a, 0x55, 0xd8, 0x2a, 0x65, 0x7b,
    0xde, 0x6d, 0x0e, 0x5f, 0x91, 0xdc, 0x95, 0x6e, 0xf1, 0xff, 0x22, 0x6b, 0x4b, 0xef, 0x10, 0xce,
    0x9d, 0x29, 0x95, 0x6a, 0x24, 0x10, 0x54, 0xdd, 0xa1, 0xfd, 0xda, 0x55, 0xfd, 0x9c, 0xb2, 0x35,
];

/// `A = 4^r mod N`, computed by Python's `pow`. Little-endian.
const TEST_A: [u8; DH_VALUE_LEN] = [
    0x46, 0xe9, 0x41, 0x75, 0x15, 0x18, 0x65, 0x89, 0xda, 0x34, 0x45, 0x52, 0xf1, 0xe6, 0x9d, 0x8b,
    0x0f, 0x08, 0x76, 0x19, 0x75, 0xbf, 0xa3, 0xda, 0x1d, 0xe6, 0x80, 0xa7, 0x57, 0x7e, 0x3a, 0xd4,
    0x2c, 0x47, 0xc7, 0x36, 0xbe, 0xea, 0xf3, 0x69, 0x2e, 0x6b, 0x2e, 0xf4, 0xb7, 0x1b, 0xca, 0x4f,
    0xc0, 0xf9, 0x34, 0x56, 0xac, 0xe8, 0xe8, 0x5c, 0xac, 0xaa, 0x8b, 0x97, 0xf0, 0x49, 0xf2, 0x73,
];

/// The 20 least-significant bytes of `S = B^r mod N`, by Python's `pow`.
const TEST_S_LOW20: [u8; SERVER_MASK_LEN] = [
    0x6d, 0xf8, 0x01, 0xd4, 0x0d, 0x19, 0x69, 0xec, 0x44, 0xd2, 0xd5, 0xfa, 0x37, 0x8c, 0xaa, 0x89,
    0x60, 0x57, 0xee, 0xa7,
];

/// The server's private exponent, so one test can play the other side.
const TEST_SERVER_PRIVATE: [u8; DH_VALUE_LEN] = [
    0xc4, 0xd4, 0xc5, 0x63, 0x8b, 0xa7, 0xdc, 0x43, 0xef, 0x89, 0xa3, 0x31, 0x51, 0x1d, 0xba, 0xb9,
    0xc4, 0xd3, 0x89, 0xb0, 0x0e, 0x9b, 0x07, 0x1d, 0xe1, 0x7f, 0x1c, 0x38, 0x7d, 0xf1, 0xb6, 0xf8,
    0x26, 0x6f, 0xa3, 0x87, 0xd9, 0xa4, 0x63, 0x13, 0xb1, 0x16, 0x43, 0xc7, 0xf6, 0x9a, 0x03, 0xc0,
    0xa7, 0x30, 0xdf, 0x07, 0xe7, 0x18, 0x0e, 0x5e, 0x74, 0x96, 0x93, 0xb3, 0x08, 0x4b, 0x47, 0xa5,
];

/// Widens a small integer into the 64-byte little-endian form the API
/// takes, for the small-modulus vectors where a 512-bit literal would hide
/// the number being asserted.
fn wide(value: u64) -> [u8; DH_VALUE_LEN] {
    let mut out = [0u8; DH_VALUE_LEN];
    out[..8].copy_from_slice(&value.to_le_bytes());
    out
}

fn params() -> DhParams {
    DhParams::new(&TEST_N, 4, &TEST_B).expect("synthetic parameters are well formed")
}

/// The first `len` bytes of a cipher's outbound keystream, taken by
/// enciphering zeros. Lets two keyings be compared for equality without
/// naming a key outside this module.
fn outbound_keystream(ciphers: &mut SessionCiphers, len: usize) -> Vec<u8> {
    let mut buf = vec![0u8; len];
    ciphers.encrypt_outbound(&mut buf);
    buf
}

/// A deterministic byte sweep. The house generator would do, but
/// `eden-account` has no `eden-compat` edge and must not grow one for a test;
/// this is a plain LCG whose only requirement is that it varies every byte.
fn sweep_keys(count: u32) -> impl Iterator<Item = [u8; SERVER_MASK_LEN]> {
    (0..count).map(|seed| {
        let mut state = seed.wrapping_mul(2_654_435_761).wrapping_add(1);
        let mut key = [0u8; SERVER_MASK_LEN];
        for byte in &mut key {
            state = state.wrapping_mul(1_664_525).wrapping_add(1_013_904_223);
            *byte = (state >> 24) as u8;
        }
        key
    })
}

// -- RC4 ---------------------------------------------------------------

/// Textbook RC4 with a variable-length key, written independently of
/// [`Rc4`]: different container, different index arithmetic, no shared
/// lines. It is the bridge between the published vectors -- whose keys are
/// 3, 4 and 6 bytes -- and the module's cipher, whose key is always
/// exactly 20, and it is anchored to those vectors by the test below
/// before anything is asserted against it.
fn textbook_rc4(key: &[u8], buf: &mut [u8]) {
    let mut sbox: Vec<usize> = (0..256).collect();
    let mut j = 0_usize;
    for i in 0..256 {
        j = (j + sbox[i] + usize::from(key[i % key.len()])) % 256;
        sbox.swap(i, j);
    }
    let (mut i, mut j) = (0_usize, 0_usize);
    for byte in buf.iter_mut() {
        i = (i + 1) % 256;
        j = (j + sbox[i]) % 256;
        sbox.swap(i, j);
        *byte ^= sbox[(sbox[i] + sbox[j]) % 256] as u8;
    }
}

/// Anchors the reference to the three published RC4 vectors, so that the next
/// test's agreement means something. Proves the reference's KSA and PRGA are
/// textbook.
#[test]
fn the_reference_rc4_matches_the_published_vectors() {
    for (key, plain, expected) in [
        (
            &b"Key"[..],
            &b"Plaintext"[..],
            &[0xBB, 0xF3, 0x16, 0xE8, 0xD9, 0x40, 0xAF, 0x0A, 0xD3][..],
        ),
        (
            &b"Wiki"[..],
            &b"pedia"[..],
            &[0x10, 0x21, 0xBF, 0x04, 0x20][..],
        ),
        (
            &b"Secret"[..],
            &b"Attack at dawn"[..],
            &[
                0x45, 0xA0, 0x1F, 0x64, 0x5F, 0xC3, 0x5B, 0x38, 0x35, 0x52, 0x54, 0x4B, 0x9B, 0xF5,
            ][..],
        ),
    ] {
        let mut buf = plain.to_vec();
        textbook_rc4(key, &mut buf);
        assert_eq!(buf, expected, "published RC4 vector for key {key:?}");
    }
}

/// The module's cipher is that same textbook RC4, at the one key length it
/// is ever given.
///
/// The link's key is always exactly 20 bytes, so `key[i mod 20]` over a
/// 20-byte key *is* the textbook KSA and this comparison is exact. It says
/// nothing about shorter keys, and deliberately so: a shorter client key is
/// **zero-padded, not repeated** -- a case Eden never reaches and must not be
/// tested as though it did.
#[test]
fn the_module_cipher_is_textbook_rc4_at_a_twenty_byte_key() {
    let payload: Vec<u8> = (0..=255_u8).chain(0..=255_u8).collect();
    for key in sweep_keys(64) {
        let mut ours = payload.clone();
        Rc4::new(&Rc4Key::new(key)).apply(&mut ours);

        let mut theirs = payload.clone();
        textbook_rc4(&key, &mut theirs);

        assert_eq!(ours, theirs, "key {key:?}");
    }
}

/// Proves the direction model: the send context is a
/// clone of the freshly-keyed receive context, so the two start identical
/// and diverge only as each consumes keystream. Both halves matter --
/// identical key, independent position.
#[test]
fn the_two_directions_share_a_key_and_keep_separate_positions() {
    let mut ciphers = SessionCiphers::new(&[0x11; SERVER_MASK_LEN]);

    // Same key: what one direction enciphers the other deciphers, as long
    // as both are at position zero.
    let mut outbound = b"opcode 1".to_vec();
    ciphers.encrypt_outbound(&mut outbound);
    ciphers.decrypt_inbound(&mut outbound);
    assert_eq!(&outbound[..], b"opcode 1");

    // Independent positions: both are now at byte 8, so a second round
    // trip still works, while a *fresh* receive state does not decipher it.
    let mut second = b"opcode 2".to_vec();
    ciphers.encrypt_outbound(&mut second);
    let from_fresh = {
        let mut fresh = SessionCiphers::new(&[0x11; SERVER_MASK_LEN]);
        let mut copy = second.clone();
        fresh.decrypt_inbound(&mut copy);
        copy
    };
    assert_ne!(
        &from_fresh[..],
        b"opcode 2",
        "the keystream position must advance"
    );
    ciphers.decrypt_inbound(&mut second);
    assert_eq!(&second[..], b"opcode 2");
}

// -- the whitening -----------------------------------------------------

/// Headquarter's `arc4_hash`: the same transform written as five SHA-1
/// compression rounds over SHA-1's initial state (the module docs' `Source:`
/// note). It is a **reference**, not the implementation: it shares no lines with
/// `whiten_rc4_key`, so the test compares two separate writings of one function.
// `a`..`f` are SHA-1's own state names, and the whole value of this reference
// is that it can be read against the published round function line by
// line. Renaming them would make it a different-looking function that a
// reviewer has to re-derive rather than recognise.
#[allow(clippy::many_single_char_names)]
fn sha1_round_reference(key: &[u8; SERVER_MASK_LEN]) -> [u8; SERVER_MASK_LEN] {
    let mut input = [0u32; 5];
    for (word, chunk) in input.iter_mut().zip(key.as_chunks::<4>().0.iter()) {
        let mut buf = [0u8; 4];
        buf.copy_from_slice(chunk);
        *word = u32::from_le_bytes(buf);
    }
    let (mut a, mut b, mut c, mut d, mut e) = (
        0x6745_2301_u32,
        0xEFCD_AB89_u32,
        0x98BA_DCFE_u32,
        0x1032_5476_u32,
        0xC3D2_E1F0_u32,
    );

    let mut f = d ^ (b & (c ^ d));
    e = e
        .wrapping_add(input[0])
        .wrapping_add(a.rotate_left(5))
        .wrapping_add(f)
        .wrapping_add(0x5A82_7999);
    b = b.rotate_left(30);
    f = c ^ (a & (b ^ c));
    d = d
        .wrapping_add(input[1])
        .wrapping_add(e.rotate_left(5))
        .wrapping_add(f)
        .wrapping_add(0x5A82_7999);
    a = a.rotate_left(30);
    f = b ^ (e & (a ^ b));
    c = c
        .wrapping_add(input[2])
        .wrapping_add(d.rotate_left(5))
        .wrapping_add(f)
        .wrapping_add(0x5A82_7999);
    e = e.rotate_left(30);
    f = b ^ c ^ d;
    e = e
        .wrapping_add(input[3])
        .wrapping_add(a.rotate_left(5))
        .wrapping_add(f)
        .wrapping_add(0x6ED9_EBA1);
    b = b.rotate_left(30);
    f = a ^ b ^ c;
    d = d
        .wrapping_add(input[4])
        .wrapping_add(e.rotate_left(5))
        .wrapping_add(f)
        .wrapping_add(0x6ED9_EBA1);
    a = a.rotate_left(30);

    let out = [
        input[0].wrapping_add(a),
        input[1].wrapping_add(b),
        input[2].wrapping_add(c),
        input[3].wrapping_add(d),
        input[4].wrapping_add(e),
    ];
    let mut bytes = [0u8; SERVER_MASK_LEN];
    for (chunk, word) in bytes.as_chunks_mut::<4>().0.iter_mut().zip(out.iter()) {
        chunk.copy_from_slice(&word.to_le_bytes());
    }
    bytes
}

/// The zero-key self-check, **and its limit**. Word 0 is `0x16745230` and word
/// 1 is `0x9EFCDAB8` (= `-0x61032548`), the client's two constants -- and both
/// forms agree on those two words, so they alone cannot detect the
/// transposition.
#[test]
fn whitening_reproduces_the_known_zero_key_vector() {
    let out = whiten_rc4_key(&[0u8; SERVER_MASK_LEN]);
    assert_eq!(
        out,
        [
            0x30, 0x52, 0x74, 0x16, 0xb8, 0xda, 0xfc, 0x9e, 0x62, 0x31, 0x8d, 0x15, 0x53, 0xad,
            0x7a, 0x24, 0xd8, 0xe1, 0x2d, 0xc4,
        ]
    );
    assert_eq!(&out[0..4], &0x1674_5230_u32.to_le_bytes());
    assert_eq!(&out[4..8], &0x6103_2548_u32.wrapping_neg().to_le_bytes());
}

#[test]
fn whitening_agrees_with_the_sha1_round_reference() {
    for key in sweep_keys(4096) {
        assert_eq!(
            whiten_rc4_key(&key),
            sha1_round_reference(&key),
            "key {key:?}"
        );
    }
}

// -- modular arithmetic ------------------------------------------------

/// Known answers from Python's `pow`, on a small prime so the expected
/// values stay legible. Proves the exponent's byte order and the two
/// little-endian conversions either side of `crypto-bigint`, independently
/// of anything protocol-shaped.
///
/// The Montgomery reduction and the `R` / `R²` precomputation are the
/// bigint crate's; what this test guards is the seam: a modexp fed a
/// big-endian exponent, or handed back big-endian bytes, passes nothing here.
#[test]
fn modexp_matches_independent_known_answers() {
    let modulus = odd_modulus(&wide(0xFFFF_FFFB));
    for (base, exponent, expected) in [
        (4_u64, 1_u64, 0x4_u64),
        (4, 2, 0x10),
        (4, 12_345, 0xB4CA_304A),
        (4, 0xDEAD_BEEF, 0xF899_8E3C),
        (3, 67_890, 0x9A23_3937),
    ] {
        let result = mod_exp(&limbs_from_le(&wide(base)), &wide(exponent), &modulus);
        assert_eq!(
            limbs_to_le(&result),
            wide(expected),
            "{base}^{exponent} mod 0xFFFFFFFB"
        );
    }
}

/// The full-width known-answer test: `A = g^r mod N` and `S = B^r mod N`
/// at 512 bits, against values Python computed. This is what says the
/// eight-limb path is right, not merely self-consistent.
#[test]
fn the_exchange_matches_full_width_known_answers() {
    let exchange = KeyExchange::start(&params(), &PrivateExponent::new(TEST_R));
    assert_eq!(exchange.client_public().as_le_bytes(), &TEST_A);
    assert_eq!(exchange.shared_secret.0, TEST_S_LOW20);
}

/// The load-bearing one: the RC4 key comes from
/// the shared secret `S`, **never** from the sent client public `A`.
///
/// Proved by interoperation rather than by inspection. The simulated peer
/// knows only what the server knows -- the group, its own private `b`, and
/// the `A` that crossed the wire -- and never sees `r` or `S`. It picks
/// the session key, masks it as `E = key XOR S`, and the client recovers
/// it. A client that keyed from `A`, from an unwhitened key, or from the
/// wrong 20 bytes of `S` fails here.
///
/// **What this test cannot catch, stated so it is not read as more than it
/// is: a wrong whitening.** Both sides run `whiten_rc4_key`, so a defect
/// inside it cancels and this test still passes. A derivation wrong on both
/// sides of a round trip is invisible to the round trip. The whitening is
/// guarded by `whitening_agrees_with_the_sha1_round_reference`.
#[test]
fn the_session_key_comes_from_the_shared_secret_and_interoperates() {
    let exchange = KeyExchange::start(&params(), &PrivateExponent::new(TEST_R));

    // --- the peer's side, computed only from `A` and `b` ---
    let client_public = limbs_from_le(exchange.client_public().as_le_bytes());
    let peer_secret = limbs_to_le(&mod_exp(
        &client_public,
        &TEST_SERVER_PRIVATE,
        &odd_modulus(&TEST_N),
    ));
    let chosen_key: [u8; SERVER_MASK_LEN] = core::array::from_fn(|i| (i as u8).wrapping_mul(7));
    let mask: [u8; SERVER_MASK_LEN] = core::array::from_fn(|i| chosen_key[i] ^ peer_secret[i]);

    // The peer keys from the value it chose, whitened. It never learns
    // `S[0..20]` from the client; it computes the same one.
    let mut peer = SessionCiphers::new(&chosen_key);
    let mut client = exchange.accept_server_mask(&mask);

    let plain = b"AUTH_CMSG 2 {build, guid}";
    let mut wire = plain.to_vec();
    client.encrypt_outbound(&mut wire);
    assert_ne!(&wire[..], &plain[..]);
    peer.decrypt_inbound(&mut wire);
    assert_eq!(
        &wire[..],
        &plain[..],
        "the peer must recover the client's plaintext"
    );

    // And the negative: keying from the client public instead of the
    // shared secret produces a different session entirely.
    let wrong: [u8; SERVER_MASK_LEN] = core::array::from_fn(|i| mask[i] ^ TEST_A[i]);
    let mut wrong_ciphers = SessionCiphers::new(&wrong);
    assert_ne!(
        outbound_keystream(&mut wrong_ciphers, 32),
        outbound_keystream(&mut peer, 32),
        "keying from A must not coincide with keying from S"
    );
}

/// The client keeps the *least-significant* 20 bytes of `S`, so a secret
/// shorter than 20 bytes leaves the tail zero. Exercised with a small
/// modulus, where `S` is at most four bytes and the sixteen zeros are
/// therefore load-bearing rather than incidental.
#[test]
fn a_short_shared_secret_is_zero_padded_at_the_top() {
    let small = DhParams::new(&wide(0xFFFF_FFFB), 4, &wide(0x1234_5678))
        .expect("a small odd modulus is a valid group");
    let exchange = KeyExchange::start(&small, &PrivateExponent::new(TEST_R));

    let secret = exchange.shared_secret.0;
    assert_ne!(
        &secret[0..4],
        &[0, 0, 0, 0],
        "the low bytes carry the secret"
    );
    assert_eq!(&secret[4..20], &[0u8; 16], "the tail must stay zeroed");
}

// -- drawing a live exponent -------------------------------------------

/// A drawn exponent is 512 bits wide, all of them written, and two draws
/// differ.
///
/// **This is a smoke test against a stuck or partially-wired source, and
/// it is not a randomness test. Do not strengthen it into one.** Three
/// bugs are in scope and each is a wiring bug with a ~2⁻²⁵⁶ false-failure
/// rate, not a statistical one: a source that returns a constant, a `fill`
/// handed a truncated slice so only the low half is written, and a
/// constructor that forgets to call the source at all. Testing the
/// *quality* of the OS CSPRNG's output is neither this module's job nor
/// achievable from three samples, and an assertion that tried would be a
/// flaky test dressed as a security control.
#[test]
fn a_drawn_exponent_is_512_bits_wide_and_two_draws_differ() {
    let first = PrivateExponent::random().expect("the OS entropy source must be available");
    let second = PrivateExponent::random().expect("the OS entropy source must be available");

    assert_eq!(DH_VALUE_LEN * 8, 512, "the exponent is a 512-bit value");
    assert_eq!(first.0.len(), DH_VALUE_LEN);

    // Both halves, not just the value as a whole: a `fill` over a
    // truncated slice writes the low 256 bits and leaves the top zero,
    // which an all-zero check on the whole array does not see.
    assert_ne!(&first.0[..32], &[0u8; 32][..], "the low half is unwritten");
    assert_ne!(&first.0[32..], &[0u8; 32][..], "the top half is unwritten");

    assert_ne!(first.0, second.0, "two draws from a stuck source");
}

/// The drawn value redacts exactly like a supplied one.
///
/// Asserted by **equality** rather than by searching the rendering for
/// key bytes, and that is deliberate: the sibling test can search because
/// its bytes are `0xAB`/`0xCD`/`0xEF`, while a drawn byte of `0xED`
/// renders as the `ed` inside the word *redacted* and would fail a hex
/// search on a correct implementation. Equality is the stronger assertion
/// anyway — it admits nothing else in the string at all.
#[test]
fn a_drawn_exponent_never_prints_its_bytes() {
    let exponent = PrivateExponent::random().expect("the OS entropy source must be available");
    assert_eq!(format!("{exponent:?}"), "[redacted DH private exponent]");
    assert_eq!(exponent.to_string(), "[redacted]");

    let exchange = KeyExchange::start(&params(), &exponent);
    assert_eq!(
        format!("{exchange:?}"),
        "KeyExchange { client_public: .., shared_secret: [redacted] }"
    );
}

// -- parameter validation ----------------------------------------------

/// The client's blob layout, round-tripped: version and
/// generator words, then two 64-byte little-endian values in that order.
/// Reading `N` and `B` the wrong way round is the failure this pins the offsets
/// against.
#[test]
fn the_key_blob_decodes_at_its_fixed_offsets() {
    let mut blob = [0u8; CLIENT_KEY_BLOB_LEN];
    blob[0..4].copy_from_slice(&1_u32.to_le_bytes());
    blob[4..8].copy_from_slice(&4_u32.to_le_bytes());
    blob[8..72].copy_from_slice(&TEST_N);
    blob[72..136].copy_from_slice(&TEST_B);

    let decoded = DhParams::from_client_key_blob(&blob).expect("well-formed blob");
    assert_eq!(decoded, params());
    assert_eq!(decoded.generator(), 4);
}

/// The client's own gate: it starts encryption only for version 1.
#[test]
fn a_key_blob_with_an_unknown_version_is_rejected() {
    let mut blob = [0u8; CLIENT_KEY_BLOB_LEN];
    blob[0..4].copy_from_slice(&2_u32.to_le_bytes());
    blob[4..8].copy_from_slice(&4_u32.to_le_bytes());
    blob[8..72].copy_from_slice(&TEST_N);
    blob[72..136].copy_from_slice(&TEST_B);

    assert_eq!(
        DhParams::from_client_key_blob(&blob),
        Err(CryptoError::UnsupportedKeyBlobVersion { version: 2 })
    );
}

/// The four arithmetic preconditions, checked rather than assumed.
#[test]
fn malformed_parameters_are_rejected_by_predicate() {
    let mut even = TEST_N;
    even[0] &= 0xFE;
    assert_eq!(
        DhParams::new(&even, 4, &TEST_B),
        Err(CryptoError::EvenModulus)
    );

    assert_eq!(
        DhParams::new(&wide(1), 4, &wide(1)),
        Err(CryptoError::ModulusTooSmall)
    );

    for bad_generator in [0, 1] {
        assert_eq!(
            DhParams::new(&TEST_N, bad_generator, &TEST_B),
            Err(CryptoError::GeneratorOutOfRange)
        );
    }
    // g >= N, on a modulus small enough for a u32 generator to reach.
    assert_eq!(
        DhParams::new(&wide(9), 11, &wide(3)),
        Err(CryptoError::GeneratorOutOfRange)
    );

    assert_eq!(
        DhParams::new(&TEST_N, 4, &wide(0)),
        Err(CryptoError::ServerPublicOutOfRange)
    );
    assert_eq!(
        DhParams::new(&TEST_N, 4, &TEST_N),
        Err(CryptoError::ServerPublicOutOfRange)
    );
}

// -- redaction ---------------------------------------------------------

/// Every type here that holds key material renders as a redaction marker
/// and never as its bytes -- checked as text and as hex, the two forms a
/// payload could leak in. [`crate`]'s canonical table's last row, made
/// mechanical.
///
/// The compile-time half of the guarantee cannot be asserted from inside
/// and is stated instead: `SharedSecret` and `Rc4Key` are not `pub`, so no
/// code outside this file can name them, and none of the three secret
/// types has an accessor, a `Deref` or an `Into<Inner>`.
#[test]
fn no_rendering_of_key_material_contains_its_bytes() {
    let exponent = PrivateExponent::new([0xAB; DH_VALUE_LEN]);
    let exchange = KeyExchange::start(&params(), &PrivateExponent::new(TEST_R));
    let public = *exchange.client_public();
    let ciphers = exchange.accept_server_mask(&[0xCD; SERVER_MASK_LEN]);

    let renderings = [
        format!("{exponent:?}"),
        exponent.to_string(),
        format!("{ciphers:?}"),
        format!("{:?}", Rc4Key::new([0xEF; SERVER_MASK_LEN])),
        format!("{:?}", KeyExchange::start(&params(), &exponent)),
    ];
    for rendering in &renderings {
        for byte in [0xAB_u8, 0xCD, 0xEF] {
            assert!(
                !rendering.contains(&format!("{byte:02x}")),
                "{rendering} leaked a key byte"
            );
            assert!(
                !rendering.contains(&format!("{byte}")),
                "{rendering} leaked a key byte"
            );
        }
        assert!(
            rendering.contains("redacted"),
            "{rendering} is not marked redacted"
        );
    }
    assert_eq!(format!("{exponent:?}"), "[redacted DH private exponent]");
    assert_eq!(exponent.to_string(), "[redacted]");

    // The public value is deliberately *not* redacted: it goes on the wire
    // in the clear, and pretending otherwise would be a lie in a log.
    assert!(format!("{public:?}").contains("ClientPublic"));
}
