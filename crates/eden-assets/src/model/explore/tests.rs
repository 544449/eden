use super::*;

/// An old `0x1C` geometry: header with `flags`, 2 shaders, 2 base entries,
/// then `rest`.
fn old_geometry(flags: u32, rest: &[u8]) -> Vec<u8> {
    let mut g = vec![0_u8; OLD_HEADER_LEN];
    g[0] = *OLD_VERSIONS.start();
    g[FLAGS_AT..FLAGS_AT + 4].copy_from_slice(&flags.to_le_bytes());
    g[0x0C] = 0xAB;
    g[SHADER_COUNT_AT] = 2;
    g[MATERIAL_BASE_COUNT_AT] = 2;
    g.extend_from_slice(&[1, 2, 3, 4, 5, 6, 7, 8, 9, 10]);
    g.extend_from_slice(&[11, 12, 13, 14, 15, 16, 17, 18, 19, 20, 21, 22]);
    g.extend_from_slice(rest);
    g
}

/// **a `0x1C` geometry becomes `0x26`: the header gains a zero `u32`
/// at `+0x10` and loses its zero tail, the flags shift right by two, each
/// shader record gains three zero bytes after its fourth, the material base
/// three zero columns after its fourth, the cloth block is skipped and its
/// flag cleared, the rest is copied.** Fails with any of those moved.
#[test]
fn an_old_geometry_becomes_the_current_layout() {
    let mut rest = vec![0x10, 0, 0, 0, 2, 0, 0, 0];
    rest.extend_from_slice(&[0xEE; 0x10]);
    rest.extend_from_slice(&[0x77, 0x66]);
    let out = upgrade_old_geometry(&old_geometry(0x80, &rest)).expect("converts");
    let mut want = vec![
        CURRENT_VERSION,
        0,
        0,
        0,
        0,
        0,
        0,
        0,
        0,
        0,
        0,
        0,
        0xAB,
        0,
        0,
        0,
    ];
    want.extend_from_slice(&[0; 4]);
    let mut counts = vec![0_u8; OLD_HEADER_USED - SPLIT_AT];
    counts[SHADER_COUNT_AT - SPLIT_AT] = 2;
    counts[MATERIAL_BASE_COUNT_AT - SPLIT_AT] = 2;
    want.extend_from_slice(&counts);
    want.extend_from_slice(&[1, 2, 3, 4, 0, 0, 0, 5, 6, 7, 8, 9, 0, 0, 0, 10]);
    want.extend_from_slice(&[
        11, 12, 13, 14, 15, 16, 17, 18, 0, 0, 0, 0, 0, 0, 19, 20, 21, 22,
    ]);
    want.extend_from_slice(&[0x77, 0x66]);
    assert_eq!(out, want);
    assert!(upgrade_old_geometry(&old_geometry(0x80, &[0x10, 0, 0, 0])).is_err());
    let mut current = old_geometry(0x20, &[]);
    current[0] = CURRENT_VERSION;
    assert!(upgrade_old_geometry(&current).is_err());
}

/// **an old geoset gains a zero `flags` word, its `f32` normals are
/// packed, its `f32` UVs become fraction + run-length bases, and its `u32`
/// group tables narrow**; the result expands through the current bloat. Fails
/// with the header left at 7 words or the UVs left as floats.
#[test]
fn an_old_geoset_expands_through_the_bloat() {
    let mut geosets = 1_u32.to_le_bytes().to_vec();
    // material, index, vertex, UV-set, group, transform, seam counts.
    for w in [0_u32, 3, 3, 1, 1, 1, 0] {
        geosets.extend_from_slice(&w.to_le_bytes());
    }
    for i in [0_u16, 1, 2] {
        geosets.extend_from_slice(&i.to_le_bytes());
    }
    for f in [0.0_f32, 0.0, 0.0, 1.0, 0.0, 0.0, 0.0, 1.0, 0.0] {
        geosets.extend_from_slice(&f.to_le_bytes());
    }
    for _ in 0..3 {
        for f in [0.0_f32, 0.0, -1.0] {
            geosets.extend_from_slice(&f.to_le_bytes());
        }
    }
    for f in [0.25_f32, 1.5, 0.75, 1.5, 2.0, 0.0] {
        geosets.extend_from_slice(&f.to_le_bytes());
    }
    for w in [3_u32, 1, 0] {
        geosets.extend_from_slice(&w.to_le_bytes());
    }
    let out = upgrade_old_geometry(&old_geometry(0x20, &geosets)).expect("converts");
    let expanded = crate::model::bloat::expand_geometry(&out).expect("expands");
    assert_ne!(expanded.len(), 0);
}

/// **a `0x20` geometry drops its old texture-animation (VLE key times)
/// and colour-key sections, and its particle clouds after the shaders,
/// widens a weighted material base by its seventh column, and copies its
/// geosets' current body behind a zero `flags` word**; the result expands
/// through the current bloat. Fails with any section length moved.
#[test]
fn a_0x20_geometry_drops_its_old_sections_and_expands() {
    let words = |ws: &[u32]| ws.iter().flat_map(|w| w.to_le_bytes()).collect::<Vec<u8>>();
    // Old bits 0x02 + 0x04, particle clouds (0x10), geosets (0x20).
    let mut g = old_geometry(0x36, &[]);
    g[0] = 0x20;
    g[WEIGHT_SET_COUNT_AT] = 1;
    g.truncate(OLD_HEADER_LEN);
    // Texture animations: one record, 2 keys in stream 1 (VLE 0, 1).
    g.extend_from_slice(&words(&[1, 0, 0, 0, 0, 0]));
    g.extend_from_slice(&[2, 0, 0, 0, 0, 0, 0x00, 0x01]);
    g.extend_from_slice(&[0; 24]);
    // Colour keys: one track of one key.
    g.extend_from_slice(&words(&[1, 1, 0, 0xFF00_0000]));
    // Shaders (2 × 5) and a weighted base (2 × 7).
    g.extend_from_slice(&[1, 2, 3, 4, 5, 6, 7, 8, 9, 10]);
    g.extend_from_slice(&[11, 12, 13, 14, 15, 16, 17, 18, 19, 20, 21, 22, 23, 24]);
    // Particle clouds: size 4, a, b, c, then 4 bytes.
    g.extend_from_slice(&words(&[4, 1, 1, 0, 0]));
    // One geoset: 7-word header, then the current body.
    g.extend_from_slice(&words(&[1, 0, 3, 3, 1, 1, 1, 0]));
    for i in [0_u16, 1, 2] {
        g.extend_from_slice(&i.to_le_bytes());
    }
    for _ in 0..3 {
        g.extend_from_slice(&words(&[0, 0, 0]));
        g.extend_from_slice(&[0xFF, 0x7F, 0xFF, 0x3F]);
    }
    // UV runs (1, 1), lengths 3, bases 0, fractions, group tables.
    g.extend_from_slice(&[1, 0, 1, 0, 3, 0, 3, 0, 0, 0, 0, 0]);
    g.extend_from_slice(&[0; 12]);
    g.extend_from_slice(&[3, 0, 1, 0]);
    let out = upgrade_old_geometry(&g).expect("converts");
    assert_eq!(out.get(..1), Some(&[CURRENT_VERSION][..]));
    assert_eq!(out.get(8..12), Some(&8_u32.to_le_bytes()[..]));
    let expanded = crate::model::bloat::expand_geometry(&out).expect("expands");
    assert_ne!(expanded.len(), 0);
}

/// **a `0x1C` cloth record (one leading `u32`, no `u32`
/// tables, tail `lock, soft_locks, u32 obstacles`) becomes the current
/// record with `a = [1]`, `b = [that word]` and a zero group per locked
/// vertex; the cloth is kept and expands through the current bloat.** Fails
/// with the tail or the tables left as they are.
#[test]
fn an_old_cloth_record_is_kept() {
    let words = |ws: &[u32]| ws.iter().flat_map(|w| w.to_le_bytes()).collect::<Vec<u8>>();
    let mut record = words(&[3, 2]);
    record.push(0); // flags
    record.extend_from_slice(&1.0_f32.to_le_bytes());
    record.extend_from_slice(&[2, 1, 1]); // rigidness, bend, one UV set
    record.extend_from_slice(&3_u16.to_le_bytes());
    record.extend_from_slice(&3_u32.to_le_bytes());
    record.extend_from_slice(&1_u16.to_le_bytes()); // locked
    record.extend_from_slice(&0_u16.to_le_bytes()); // soft locks
    record.extend_from_slice(&0_u32.to_le_bytes()); // obstacles
    for p in [[0.0_f32, 0.0, 0.0], [1.0, 0.0, 0.0], [0.0, 1.0, 0.0]] {
        for f in p.into_iter().chain([0.5, 0.5]) {
            record.extend_from_slice(&f.to_le_bytes());
        }
    }
    for i in [0_u16, 1, 2] {
        record.extend_from_slice(&i.to_le_bytes());
    }
    let mut cloth = words(&[u32::try_from(record.len()).expect("small"), 1]);
    cloth.extend_from_slice(&record);
    let mut g = old_geometry(0x80, &[]);
    g.extend_from_slice(&cloth);
    let out = upgrade_old_geometry(&g).expect("converts");
    assert_eq!(out.get(8..12), Some(&FLAG_CLOTH.to_le_bytes()[..]));
    // Prologue 8, record head 0x1F, then a, b and one group.
    let tables = out.len() - (8 + 0x1F + 12 + 3 * 20 + 6) + 8 + 0x1F;
    assert_eq!(out.get(tables..tables + 12), Some(&words(&[1, 3, 0])[..]));
    let expanded = crate::model::bloat::expand_geometry(&out).expect("expands");
    assert_ne!(expanded.len(), 0);
}
