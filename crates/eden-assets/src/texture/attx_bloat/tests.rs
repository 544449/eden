use super::*;

/// The gate: anything but a 256×256 `DXT3` is stored as served; so is
/// malformed input.
#[test]
fn only_a_256_dxt3_tile_bloats() {
    let atex = |fmt: &[u8; 4], w: u16| {
        let mut f = b"ATTX".to_vec();
        f.extend_from_slice(fmt);
        f.extend_from_slice(&w.to_le_bytes());
        f.extend_from_slice(&w.to_le_bytes());
        f
    };
    assert_eq!(bloat_attx(b"ATTX0000"), None);
    assert_eq!(bloat_attx(&atex(b"DXT3", 128)), None);
    assert_eq!(bloat_attx(&atex(b"DXT5", 256)), None);
}

/// The blend's weights sum to the colour (the product table's pairs), and an
/// opaque or clear source block replaces or keeps the destination.
#[test]
fn blend_weights_and_trivial_alphas() {
    for k in 0..16 {
        for x in 0..256 {
            assert_eq!(weigh(k, x) + weigh(15 - k, x), x, "k {k} x {x}");
        }
    }
    let dst: [u8; 16] = core::array::from_fn(|i| u8::try_from(i * 7).unwrap_or(0));
    let mut opaque = [0x5Au8; 16];
    opaque[..8].fill(0xFF);
    let mut out = dst;
    blend_block(&mut out, &opaque);
    assert_eq!(out, opaque);
    let mut clear = opaque;
    clear[..8].fill(0);
    let mut out = dst;
    blend_block(&mut out, &clear);
    assert_eq!(out, dst);
}

/// The rotated copy is its own inverse (a 180° turn).
#[test]
fn rotation_twice_is_identity() {
    let level: Vec<u8> = (0..256 * BLOCK)
        .map(|i| u8::try_from(i % 251).unwrap_or(0))
        .collect();
    assert_eq!(rotated(&rotated(&level)), level);
    assert_ne!(rotated(&level), level);
}
