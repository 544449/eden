// Test scaffolding only: the `as f32` casts build synthetic vertex
// coordinates from loop indices, and the exact float comparisons assert
// Eden's rounding, where an epsilon would defeat the test.
#![allow(clippy::cast_precision_loss, clippy::float_cmp)]

use super::{
    MAX_ZONE_VERTICES, TAG_TERMINATOR, ZONES_MAGIC, ZONES_VERSION, ZonesChunk, ZonesError,
};

/// Builds one zone record with `n` vertices.
fn zone_record(zone_def: u32, seed: u8, place_param: f32, verts: &[[f32; 2]]) -> Vec<u8> {
    let mut b = Vec::new();
    b.extend_from_slice(&zone_def.to_le_bytes());
    b.push(seed);
    b.extend_from_slice(&place_param.to_le_bytes());
    b.extend_from_slice(&u32::try_from(verts.len()).unwrap().to_le_bytes());
    for v in verts {
        b.extend_from_slice(&v[0].to_le_bytes());
        b.extend_from_slice(&v[1].to_le_bytes());
    }
    b.extend_from_slice(&u32::MAX.to_le_bytes());
    for r in [1_i32, 2, 3, 4] {
        b.extend_from_slice(&r.to_le_bytes());
    }
    b
}

/// A whole payload: header plus a tag-3 sub-record holding `records`.
fn payload(count: u32, records: &[u8]) -> Vec<u8> {
    let mut b = ZONES_MAGIC.to_le_bytes().to_vec();
    b.extend_from_slice(&ZONES_VERSION.to_le_bytes());
    b.push(3);
    // The declared size covers only the count -- the documented trap.
    b.extend_from_slice(&4u32.to_le_bytes());
    b.extend_from_slice(&count.to_le_bytes());
    b.extend_from_slice(records);
    b
}

#[test]
fn a_header_only_payload_decodes_to_no_zones() {
    let mut b = ZONES_MAGIC.to_le_bytes().to_vec();
    b.extend_from_slice(&ZONES_VERSION.to_le_bytes());
    let c = ZonesChunk::parse(&b).unwrap();
    assert_eq!(c.zones, []);
    assert_eq!(c.dropped_oversize, 0);
    assert_eq!(b.len(), super::MIN_PAYLOAD_LEN);
}

#[test]
fn the_seed_is_the_byte_at_offset_four() {
    let rec = zone_record(1, 14, 0.0, &[[0.0, 0.0], [1.0, 0.0], [1.0, 1.0]]);
    // Offset 4 within the record is the seed byte.
    assert_eq!(rec[4], 14);
    let c = ZonesChunk::parse(&payload(1, &rec)).unwrap();
    assert_eq!(c.zones.len(), 1);
    assert_eq!(c.zones[0].seed, 14);
    assert_eq!(c.zones[0].zone_def, 1);
    assert_eq!(c.zones[0].polygon.len(), 3);
    assert_eq!(c.zones[0].bitmap_index, u32::MAX);
    assert_eq!(c.zones[0].rect, [1, 2, 3, 4]);
}

#[test]
fn two_zones_are_read_back_to_back() {
    let mut recs = zone_record(1, 3, 10.0, &[[0.0, 0.0], [1.0, 0.0], [1.0, 1.0]]);
    recs.extend(zone_record(2, 9, -20.0, &[[5.0, 5.0], [6.0, 5.0]]));
    let c = ZonesChunk::parse(&payload(2, &recs)).unwrap();
    assert_eq!(c.zones.len(), 2);
    assert_eq!(c.zones[0].seed, 3);
    assert_eq!(c.zones[1].seed, 9);
    assert_eq!(c.zones[1].zone_def, 2);
    assert_eq!(c.zones[1].polygon, vec![[5.0, 5.0], [6.0, 5.0]]);
}

#[test]
fn the_place_param_is_rounded_the_way_the_client_rounds_it() {
    let rec = zone_record(0, 0, 12.6, &[]);
    let c = ZonesChunk::parse(&payload(1, &rec)).unwrap();
    assert_eq!(c.zones[0].place_param, 13.0);

    // Rounding is half away from zero, not floor(x + 0.5).
    let rec = zone_record(0, 0, -2.5, &[]);
    let c = ZonesChunk::parse(&payload(1, &rec)).unwrap();
    assert_eq!(c.zones[0].place_param, -3.0);
}

#[test]
fn a_zone_over_the_vertex_cap_is_dropped_not_rejected() {
    let n = usize::try_from(MAX_ZONE_VERTICES).unwrap() + 1;
    let verts: Vec<[f32; 2]> = (0..n).map(|i| [i as f32, 0.0]).collect();
    let mut recs = zone_record(1, 5, 0.0, &verts);
    recs.extend(zone_record(2, 6, 0.0, &[[0.0, 0.0]]));

    let c = ZonesChunk::parse(&payload(2, &recs)).unwrap();
    assert_eq!(c.dropped_oversize, 1);
    assert_eq!(
        c.zones.len(),
        1,
        "the oversize zone is consumed and dropped"
    );
    assert_eq!(
        c.zones[0].seed, 6,
        "the record after an oversize zone must still decode, which only \
         happens if the oversize record was consumed in full"
    );
}

#[test]
fn exactly_the_cap_is_kept() {
    let n = usize::try_from(MAX_ZONE_VERTICES).unwrap();
    let verts: Vec<[f32; 2]> = (0..n).map(|i| [i as f32, 0.0]).collect();
    let c = ZonesChunk::parse(&payload(1, &zone_record(1, 5, 0.0, &verts))).unwrap();
    assert_eq!(c.dropped_oversize, 0);
    assert_eq!(c.zones.len(), 1);
}

/// Builds one tag-1 definition record: header, then the nine parallel
/// arrays in file order.
///
/// Written struct-of-arrays on purpose. A helper that took a list of
/// layer structs and emitted them packed would encode the *wrong*
/// layout, and every test using it would agree with a wrong parser --
/// which is precisely the reading error this record invites.
/// One layer as a test fixture writes it: impostor class, radius, second
/// radius, density, scale variance, distribution, then its models as
/// `(cdf, flags)` pairs.
type LayerSpec<'a> = (u32, f32, f32, f32, f32, u8, &'a [(f32, u32)]);

fn def_record(id: u32, layers: &[LayerSpec<'_>]) -> Vec<u8> {
    let mut b = Vec::new();
    let models: usize = layers.iter().map(|l| l.6.len()).sum();
    b.extend_from_slice(&id.to_le_bytes());
    b.extend_from_slice(&u32::try_from(layers.len()).unwrap().to_le_bytes());
    b.extend_from_slice(&u32::try_from(models).unwrap().to_le_bytes());
    for l in layers {
        b.extend_from_slice(&l.0.to_le_bytes());
    }
    for l in layers {
        b.extend_from_slice(&l.1.to_le_bytes());
    }
    for l in layers {
        b.extend_from_slice(&l.2.to_le_bytes());
    }
    for l in layers {
        b.extend_from_slice(&l.3.to_le_bytes());
    }
    for l in layers {
        b.extend_from_slice(&l.4.to_le_bytes());
    }
    for l in layers {
        b.push(l.5);
    }
    for l in layers {
        b.extend_from_slice(&u32::try_from(l.6.len()).unwrap().to_le_bytes());
    }
    for l in layers {
        for m in l.6 {
            b.extend_from_slice(&m.0.to_le_bytes());
        }
    }
    for l in layers {
        for m in l.6 {
            b.extend_from_slice(&m.1.to_le_bytes());
        }
    }
    b
}

/// A whole payload carrying one tag-1 sub-record holding `records`.
fn def_payload(count: u32, records: &[u8]) -> Vec<u8> {
    let mut b = ZONES_MAGIC.to_le_bytes().to_vec();
    b.extend_from_slice(&ZONES_VERSION.to_le_bytes());
    b.push(1);
    // Tag 1's declared size is honest and covers the count *and* the
    // records -- unlike tag 3's, which covers only the count.
    b.extend_from_slice(
        &u32::try_from(records.len().saturating_add(4))
            .unwrap()
            .to_le_bytes(),
    );
    b.extend_from_slice(&count.to_le_bytes());
    b.extend_from_slice(records);
    b
}

/// The fields must come off the *parallel arrays*, not off a packed
/// per-layer struct. Every layer here carries a distinct value in every
/// field, so a struct-of-arrays / array-of-structs confusion cannot
/// produce this result by coincidence.
#[test]
fn the_layer_fields_are_read_from_parallel_arrays() {
    let rec = def_record(
        7,
        &[
            (0, 8.0, 8.0, 1.5, 0.25, 3, &[(0.5, 0x20), (1.0, 0x40)]),
            (2, 80.0, 50.0, 0.5, 0.0, 4, &[(1.0, 0x800)]),
        ],
    );
    let c = ZonesChunk::parse(&def_payload(1, &rec)).unwrap();

    assert_eq!(c.defs.len(), 1);
    let d = &c.defs[0];
    assert_eq!(d.id, 7);
    assert_eq!(d.layers.len(), 2);
    assert_eq!(d.model_count(), 3);

    let a = &d.layers[0];
    assert_eq!(a.impostor_class, 0);
    assert_eq!(a.radius, 8.0);
    assert_eq!(a.radius_secondary, 8.0);
    assert_eq!(a.density, 1.5);
    assert_eq!(a.scale_variance, 0.25);
    assert_eq!(a.distribution, 3);
    assert_eq!(a.model_count(), 2);
    assert_eq!(a.model_flags, vec![0x20, 0x40]);
    assert_eq!(a.model_cdf, vec![0.5, 1.0]);

    let b = &d.layers[1];
    assert_eq!(b.impostor_class, 2);
    assert_eq!(b.radius, 80.0);
    assert_eq!(
        b.radius_secondary, 50.0,
        "the second radius is its own array and must not alias the first"
    );
    assert_eq!(b.density, 0.5);
    assert_eq!(b.distribution, 4);
    assert_eq!(b.model_count(), 1);
    assert_eq!(b.model_flags, vec![0x800]);
}

/// The name index is a single counter over the whole chunk. A per-def or
/// per-layer reset would misname every model after the first group, and
/// nothing else in the decode would notice.
#[test]
fn model_name_indices_run_continuously_across_layers_and_defs() {
    let mut recs = def_record(
        1,
        &[
            (0, 8.0, 8.0, 1.0, 0.0, 0, &[(0.5, 0), (1.0, 0)]),
            (0, 9.0, 9.0, 1.0, 0.0, 0, &[(1.0, 0)]),
        ],
    );
    recs.extend(def_record(2, &[(0, 10.0, 10.0, 1.0, 0.0, 0, &[(1.0, 0)])]));

    let c = ZonesChunk::parse(&def_payload(2, &recs)).unwrap();
    // Bases are per layer; the models inside a layer follow from it.
    let bases: Vec<u32> = c
        .defs
        .iter()
        .flat_map(|d| d.layers.iter())
        .map(|l| l.model_name_base)
        .collect();
    assert_eq!(bases, vec![0, 2, 3]);

    // Expanded per model, the indices are 0..4 with no gap and no reset.
    let idx: Vec<u32> = c
        .defs
        .iter()
        .flat_map(|d| d.layers.iter())
        .flat_map(|l| (0..u32::try_from(l.model_count()).unwrap()).map(|i| l.model_name_base + i))
        .collect();
    assert_eq!(idx, vec![0, 1, 2, 3]);
}

/// `mip` is derived from the radius, at fixed thresholds.
#[test]
fn the_mip_level_is_derived_from_the_radius() {
    let cases = [
        (2.0_f32, 0_u8),
        (9.5, 0),
        (9.6, 1),
        (19.1, 1),
        (19.2, 2),
        (38.3, 2),
        (38.4, 3),
        (76.7, 3),
        (76.8, 4),
        (300.0, 4),
    ];
    for (radius, want) in cases {
        let rec = def_record(1, &[(0, radius, radius, 1.0, 0.0, 0, &[(1.0, 0)])]);
        let c = ZonesChunk::parse(&def_payload(1, &rec)).unwrap();
        assert_eq!(c.defs[0].layers[0].mip(), want, "radius = {radius}");
    }

    // A NaN radius falls through every `<` to 4. Asserted so a later "tidy up"
    // into a range match, which would change it, fails.
    let rec = def_record(1, &[(0, f32::NAN, 0.0, 1.0, 0.0, 0, &[(1.0, 0)])]);
    let c = ZonesChunk::parse(&def_payload(1, &rec)).unwrap();
    assert_eq!(c.defs[0].layers[0].mip(), 4);
}

/// The scale range widens with variance and is halved by model flag
/// `0x800`.
#[test]
fn the_scale_range_follows_the_variance_and_the_half_range_flag() {
    let rec = def_record(1, &[(0, 20.0, 20.0, 1.0, 0.25, 0, &[(1.0, 0x800)])]);
    let c = ZonesChunk::parse(&def_payload(1, &rec)).unwrap();
    let l = &c.defs[0].layers[0];
    assert_eq!(l.scale_range(0), (0.75, 1.25));
    assert_eq!(l.scale_range(0x800), (0.75, 1.0));
}

/// The one cross-field check the format admits.
#[test]
fn a_model_count_that_disagrees_with_the_layers_is_rejected() {
    let mut rec = def_record(4, &[(0, 8.0, 8.0, 1.0, 0.0, 0, &[(1.0, 0)])]);
    // Overwrite the declared model count with a lie.
    rec[8..12].copy_from_slice(&9u32.to_le_bytes());
    assert_eq!(
        ZonesChunk::parse(&def_payload(1, &rec)).unwrap_err(),
        ZonesError::ModelCountMismatch {
            id: 4,
            declared: 9,
            summed: 1,
        }
    );
}

/// Both `u32` counts are unbounded in the format and must be refused
/// against the payload before they can size an allocation.
#[test]
fn implausible_def_counts_fail_before_allocating() {
    // A def count the window cannot hold.
    let err = ZonesChunk::parse(&def_payload(0xffff_ffff, &[])).unwrap_err();
    assert!(matches!(err, ZonesError::Cursor(_)));

    // A layer count the window cannot hold.
    let mut rec = Vec::new();
    rec.extend_from_slice(&1u32.to_le_bytes());
    rec.extend_from_slice(&0xffff_ffffu32.to_le_bytes());
    rec.extend_from_slice(&0u32.to_le_bytes());
    let err = ZonesChunk::parse(&def_payload(1, &rec)).unwrap_err();
    assert!(matches!(err, ZonesError::Cursor(_)));

    // A model count the window cannot hold. The layer array is well
    // formed and declares the same absurd total, so this reaches the
    // model bound rather than the mismatch check.
    let mut rec = Vec::new();
    rec.extend_from_slice(&1u32.to_le_bytes());
    rec.extend_from_slice(&1u32.to_le_bytes());
    rec.extend_from_slice(&0xffff_ffffu32.to_le_bytes());
    rec.extend_from_slice(&0u32.to_le_bytes()); // impostor class
    rec.extend_from_slice(&0f32.to_le_bytes()); // radius
    rec.extend_from_slice(&0f32.to_le_bytes()); // radius_secondary
    rec.extend_from_slice(&0f32.to_le_bytes()); // density
    rec.extend_from_slice(&0f32.to_le_bytes()); // variance
    rec.push(0); // distribution
    rec.extend_from_slice(&0xffff_ffffu32.to_le_bytes()); // models
    let err = ZonesChunk::parse(&def_payload(1, &rec)).unwrap_err();
    assert!(matches!(err, ZonesError::Cursor(_)));
}

/// A zero-size tag 1 means "no definitions", not a truncated record.
#[test]
fn an_empty_definition_sub_record_is_not_an_error() {
    let mut b = ZONES_MAGIC.to_le_bytes().to_vec();
    b.extend_from_slice(&ZONES_VERSION.to_le_bytes());
    b.push(1);
    b.extend_from_slice(&0u32.to_le_bytes());
    b.push(TAG_TERMINATOR);
    b.extend_from_slice(&0u32.to_le_bytes());
    let c = ZonesChunk::parse(&b).unwrap();
    assert_eq!(c.defs, []);
}

/// The model-name table, including the header it validates.
#[test]
fn the_model_name_table_reads_nul_terminated_utf16() {
    let mut b = super::ZONE_NAMES_SIGNATURES[0].to_le_bytes().to_vec();
    b.push(super::ZONE_NAMES_VERSION);
    for name in ["ab", "c"] {
        for u in name.encode_utf16() {
            b.extend_from_slice(&u.to_le_bytes());
        }
        b.extend_from_slice(&0u16.to_le_bytes());
    }
    let names = super::parse_zone_model_names(&b).unwrap();
    assert_eq!(names, vec!["ab".to_owned(), "c".to_owned()]);

    // The other accepted signature.
    let mut b2 = super::ZONE_NAMES_SIGNATURES[1].to_le_bytes().to_vec();
    b2.push(super::ZONE_NAMES_VERSION);
    assert_eq!(
        super::parse_zone_model_names(&b2).unwrap(),
        <[std::string::String; 0]>::default()
    );

    // A header that is not this table's.
    let mut bad = 0xdead_beefu32.to_le_bytes().to_vec();
    bad.push(1);
    assert!(matches!(
        super::parse_zone_model_names(&bad).unwrap_err(),
        ZonesError::BadNameTableSignature { .. }
    ));

    let mut ver = super::ZONE_NAMES_SIGNATURES[0].to_le_bytes().to_vec();
    ver.push(9);
    assert!(matches!(
        super::parse_zone_model_names(&ver).unwrap_err(),
        ZonesError::UnsupportedNameTableVersion { found: 9 }
    ));

    assert!(matches!(
        super::parse_zone_model_names(&[]).unwrap_err(),
        ZonesError::Cursor(_)
    ));
}

#[test]
fn a_bad_magic_is_rejected() {
    let mut b = 0xdead_beefu32.to_le_bytes().to_vec();
    b.extend_from_slice(&ZONES_VERSION.to_le_bytes());
    assert_eq!(
        ZonesChunk::parse(&b).unwrap_err(),
        ZonesError::BadMagic { found: 0xdead_beef }
    );
}

#[test]
fn an_unknown_version_is_rejected() {
    let mut b = ZONES_MAGIC.to_le_bytes().to_vec();
    b.extend_from_slice(&0xa0u32.to_le_bytes());
    assert_eq!(
        ZonesChunk::parse(&b).unwrap_err(),
        ZonesError::UnsupportedVersion { found: 0xa0 }
    );
}

#[test]
fn a_truncated_payload_is_a_cursor_error() {
    assert!(matches!(
        ZonesChunk::parse(&ZONES_MAGIC.to_le_bytes()).unwrap_err(),
        ZonesError::Cursor(_)
    ));
    // A record that stops mid-polygon.
    let mut rec = zone_record(1, 3, 0.0, &[[0.0, 0.0], [1.0, 1.0]]);
    rec.truncate(rec.len() - 6);
    assert!(matches!(
        ZonesChunk::parse(&payload(1, &rec)).unwrap_err(),
        ZonesError::Cursor(_)
    ));
}

/// The `u32` count is unbounded in the format; it must be refused against
/// the payload before it can size an allocation.
#[test]
fn an_implausible_zone_count_fails_before_allocating() {
    let err = ZonesChunk::parse(&payload(0xffff_ffff, &[])).unwrap_err();
    assert!(matches!(err, ZonesError::Cursor(_)));
}

/// Likewise the per-zone vertex count, which is read before the cap is
/// applied.
#[test]
fn an_implausible_vertex_count_fails_before_allocating() {
    let mut rec = Vec::new();
    rec.extend_from_slice(&1u32.to_le_bytes());
    rec.push(0);
    rec.extend_from_slice(&0f32.to_le_bytes());
    rec.extend_from_slice(&0xffff_ffffu32.to_le_bytes());
    let err = ZonesChunk::parse(&payload(1, &rec)).unwrap_err();
    assert!(matches!(err, ZonesError::Cursor(_)));
}

/// The terminator ends the walk rather than falling into the unknown-tag arm.
///
/// Retail payloads end `1, 2, 3, 4, 255`; tag `255` is the terminator,
/// declared size `0`.
///
/// This test builds the terminator explicitly rather than going through
/// `payload()`: a helper that cannot produce the failing shape cannot
/// regress-test it.
#[test]
fn the_terminator_tag_ends_the_walk_rather_than_failing_it() {
    let mut b = ZONES_MAGIC.to_le_bytes().to_vec();
    b.extend_from_slice(&ZONES_VERSION.to_le_bytes());
    // One skippable sub-record, then the terminator exactly as retail
    // frames it: tag 255, declared size 0, nothing after.
    b.push(1);
    b.extend_from_slice(&0u32.to_le_bytes());
    b.push(TAG_TERMINATOR);
    b.extend_from_slice(&0u32.to_le_bytes());

    let chunk = ZonesChunk::parse(&b).expect("the terminator must not be an error");
    assert_eq!(chunk.zones, []);
}

/// The terminator must not be mistaken for a general "accept anything"
/// relaxation: a genuinely unknown tag still fails.
#[test]
fn a_desynchronised_walk_is_reported_rather_than_followed() {
    let mut b = ZONES_MAGIC.to_le_bytes().to_vec();
    b.extend_from_slice(&ZONES_VERSION.to_le_bytes());
    b.push(200); // no such sub-record tag
    b.extend_from_slice(&0u32.to_le_bytes());
    assert_eq!(
        ZonesChunk::parse(&b).unwrap_err(),
        ZonesError::UnknownSubRecord {
            tag: 200,
            offset: 8
        }
    );
}

#[test]
fn other_sub_records_are_skipped_by_their_declared_size() {
    let mut b = ZONES_MAGIC.to_le_bytes().to_vec();
    b.extend_from_slice(&ZONES_VERSION.to_le_bytes());
    // Tag 2, not tag 1: tag 1 is the definition table and is now
    // decoded rather than skipped, so it cannot stand in for "some
    // opaque sub-record".
    b.push(2);
    b.extend_from_slice(&3u32.to_le_bytes());
    b.extend_from_slice(&[0xaa, 0xbb, 0xcc]);
    b.push(3);
    b.extend_from_slice(&4u32.to_le_bytes());
    b.extend_from_slice(&1u32.to_le_bytes());
    b.extend(zone_record(7, 12, 0.0, &[]));

    let c = ZonesChunk::parse(&b).unwrap();
    assert_eq!(c.zones.len(), 1);
    assert_eq!(c.zones[0].seed, 12);
    assert_eq!(c.zones[0].zone_def, 7);
}
