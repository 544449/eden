use super::*;

/// A stage-1 map container holding one props chunk.
fn map_with(props: &[u8]) -> Vec<u8> {
    let mut f = b"ffna".to_vec();
    f.push(3);
    f.extend_from_slice(&PROPS_STAGE1.to_le_bytes());
    f.extend_from_slice(&u32::try_from(props.len()).unwrap_or(0).to_le_bytes());
    f.extend_from_slice(props);
    f
}

fn props(version: u8, records: &[&[u8]]) -> Vec<u8> {
    let mut p = PROPS_SIGNATURE.to_vec();
    p.push(version);
    p.push(0);
    p.extend_from_slice(&u16::try_from(records.len()).unwrap_or(0).to_le_bytes());
    for r in records {
        p.extend_from_slice(r);
    }
    p.extend_from_slice(&[4, 0, 0, 0xFF]);
    p
}

/// A version-15 record gains flags `0` and no footprint; the header says
/// `0x11`; the tag-4 section and terminator are kept.
#[test]
fn a_float_old_record_becomes_the_current_layout() {
    let record: Vec<u8> = (1..=18).collect();
    let out = upgrade_old_props(&map_with(&props(0x0F, &[&record]))).expect("converts");
    let mut want = record.clone();
    want.extend_from_slice(&[0, 0]);
    assert_eq!(out, map_with(&props(0x11, &[&want])));
}

/// **a version-13 position `q` becomes `f32 (q − 32768) · 1.5`**; name, euler
/// and scale are kept, flags and footprint `0` added. Fails with any other zero
/// or step.
#[test]
fn a_quantised_record_becomes_world_units() {
    let mut record = vec![7, 0];
    for q in [0_u16, 32768, 65535] {
        record.extend_from_slice(&q.to_le_bytes());
    }
    record.extend_from_slice(&[1, 2, 3, 127]);
    let out = upgrade_old_props(&map_with(&props(0x0D, &[&record]))).expect("converts");
    let mut want = vec![7, 0];
    for x in [-49152.0_f32, 0.0, 49150.5] {
        want.extend_from_slice(&x.to_le_bytes());
    }
    want.extend_from_slice(&[1, 2, 3, 127, 0, 0]);
    assert_eq!(out, map_with(&props(0x11, &[&want])));
}

/// **a version-10 path's `u8` count and `i16` points in units of 4 become
/// version 12's `u16` count, `f32` points and a zero tag 14**; the sequence is
/// kept; version 12 is left alone; a cut chunk is refused. Fails with another
/// unit or tag 14 left out.
#[test]
fn a_version_10_path_becomes_version_12() {
    let mut v10 = PATH_MAGIC.to_vec();
    v10.extend_from_slice(&[PATH_V10, 9, 0, 0, 0, PATH_TAG_STARTS, 1]);
    v10.extend_from_slice(&(-3_i16).to_le_bytes());
    v10.extend_from_slice(&5_i16.to_le_bytes());
    v10.push(TAG_END);
    let mut v12 = PATH_MAGIC.to_vec();
    v12.extend_from_slice(&[PATH_V12, 9, 0, 0, 0, PATH_TAG_STARTS, 1, 0]);
    v12.extend_from_slice(&(-12.0_f32).to_le_bytes());
    v12.extend_from_slice(&20.0_f32.to_le_bytes());
    v12.extend_from_slice(&[14, 0, 0, 0, 0, 0, TAG_END]);
    assert_eq!(upgrade_path_chunk(&v10), Ok(Some(v12.clone())));
    assert_eq!(upgrade_path_chunk(&v12), Ok(None));
    assert_eq!(
        upgrade_path_chunk(v10.get(..14).unwrap_or_default()),
        Err(ExploreError::Path)
    );
}

/// Unknown versions are refused; a current map comes back unchanged.
#[test]
fn unknown_versions_are_refused() {
    assert_eq!(
        upgrade_old_props(&map_with(&props(0x0C, &[]))),
        Err(ExploreError::Version(0x0C))
    );
    let current = map_with(&props(0x11, &[]));
    assert_eq!(upgrade_old_props(&current), Ok(current.clone()));
    let short = map_with(&props(0x0E, &[&[1, 2, 3]]));
    assert_eq!(upgrade_old_props(&short), Err(ExploreError::Malformed));
}

/// A one-symbol table (`0x200`, the zero coefficient, code `0`) and one
/// block's 64 sub-blocks: DC `dc_bits` raw, fifteen 1-bit zero symbols.
fn table_and_subs(w: &mut Writer, dc_bits: u32) -> (usize, usize) {
    let from = w.bits;
    w.write(0, COUNT_WIDTH_BITS); // count width 1
    w.write(1, 1); // one code of length 1
    w.write(0, 17); // none longer
    w.write(0x200, SYMBOL_BITS);
    let table = (from, w.bits);
    for sub in 0..64 {
        w.write(sub, dc_bits);
        w.write(0, 15);
    }
    table
}

/// A stage-1 terrain chunk `blocks_x` 32x32 blocks across, one down:
/// version, header, an optional extra four bytes, the heightfield `stream`, a
/// tile map, a variation map, then `shadows` (from the shadow tag to the end
/// tag).
fn terrain(version: u8, blocks_x: u8, extra: &[u8], stream: &[u8], shadows: &[u8]) -> Vec<u8> {
    let mut t = TERRAIN_SIGNATURE.to_vec();
    t.extend_from_slice(&[
        version,
        0,
        0x88,
        0x60,
        0,
        blocks_x.saturating_sub(1),
        0x40,
        0x25,
        0x21,
        0x53,
        0x7F,
    ]);
    t.extend_from_slice(extra);
    t.push(TAG_HEIGHTS);
    t.extend_from_slice(stream);
    t.push(TAG_TILES);
    t.extend(std::iter::repeat_n(7, BLOCK_CELLS * usize::from(blocks_x)));
    t.push(TAG_VARIATION);
    t.extend(std::iter::repeat_n(
        0,
        (BLOCK_CELLS >> 2) * usize::from(blocks_x),
    ));
    t.extend_from_slice(shadows);
    t
}

/// The current shadow section of `blocks` unshadowed blocks.
fn unshadowed(blocks: usize) -> Vec<u8> {
    let mut s = vec![TAG_SHADOW];
    for _ in 0..blocks {
        s.extend_from_slice(&[0; 4 + SHADOW_MASK_LEN]);
    }
    s.push(TAG_END);
    s
}

/// An old-style shadow section: one map-wide run.
const OLD_SHADOWS: [u8; 8] = [TAG_SHADOW, 0x20, 0x88, 0, 0, 0xFF, 0x8A, TAG_END];

fn map_with_terrain(chunk: &[u8]) -> Vec<u8> {
    let mut f = b"ffna".to_vec();
    f.push(3);
    f.extend_from_slice(&TERRAIN_STAGE1.to_le_bytes());
    f.extend_from_slice(&u32::try_from(chunk.len()).unwrap_or(0).to_le_bytes());
    f.extend_from_slice(chunk);
    f
}

/// **an old heightfield is reframed, bits copied** - the one DC predictor and
/// one table repeated per block beside the block's own AC predictor, each block
/// aligned; terrain `0x0F`'s extra four header bytes dropped and the version
/// made `0x11`; a current heightfield comes back unchanged. Fails with the old
/// framing passed through (the bloat reads a table where the AC predictors sit)
/// or the sub-block bits changed.
#[test]
fn an_old_heightfield_is_reframed_bit_for_bit() {
    let (dc, ac) = (0x0064_u32 << 4 | 3, 0_u32);
    let mut old = Writer::default();
    old.write(dc, PREDICTOR_BITS);
    old.write(ac, PREDICTOR_BITS);
    old.align();
    table_and_subs(&mut old, 4);
    old.align();
    let mut current = Writer::default();
    current.write(dc, PREDICTOR_BITS);
    current.write(ac, PREDICTOR_BITS);
    current.align();
    table_and_subs(&mut current, 4);
    current.align();
    // One block: the two framings differ only in where the AC predictor
    // sits, which for one block is nowhere; the version and extra bytes do.
    // The old shadow run becomes unshadowed blocks.
    let got = upgrade_old_terrain(&map_with_terrain(&terrain(
        0x0F,
        1,
        &[0xE8, 0xFF, 1, 0],
        &old.bytes,
        &OLD_SHADOWS,
    )))
    .expect("converts");
    assert_eq!(
        got,
        map_with_terrain(&terrain(0x11, 1, &[], &current.bytes, &unshadowed(1)))
    );
    // A current one-block heightfield is the same bits, and a current shadow
    // section is kept: unchanged.
    let mut shadows = unshadowed(1);
    if let Some(len) = shadows.get_mut(1) {
        *len = 2;
    }
    shadows.splice(5..5, [9, 9]);
    let current_map = map_with_terrain(&terrain(0x11, 1, &[], &current.bytes, &shadows));
    assert_eq!(
        upgrade_old_terrain(&current_map).expect("reads"),
        current_map
    );
}

/// Two blocks: the old stream's one table serves both, and each block's AC
/// predictor moves to its block.
#[test]
fn two_old_blocks_each_get_the_table_and_their_ac_predictor() {
    let dc = 0x0064_u32 << 4 | 3;
    let (ac0, ac1) = (0x0001_u32 << 4, 0x0002_u32 << 4);
    let mut old = Writer::default();
    old.write(dc, PREDICTOR_BITS);
    old.write(ac0, PREDICTOR_BITS);
    old.write(ac1, PREDICTOR_BITS);
    old.align();
    table_and_subs(&mut old, 4);
    for sub in 0..64 {
        old.write(sub, 4);
        old.write(0, 15);
    }
    old.align();
    let mut current = Writer::default();
    for ac in [ac0, ac1] {
        current.write(dc, PREDICTOR_BITS);
        current.write(ac, PREDICTOR_BITS);
        current.align();
        table_and_subs(&mut current, 4);
        current.align();
    }
    let chunk = terrain(0x11, 2, &[], &old.bytes, &unshadowed(2));
    let want = terrain(0x11, 2, &[], &current.bytes, &unshadowed(2));
    let got = upgrade_old_terrain(&map_with_terrain(&chunk)).expect("converts");
    assert_eq!(got, map_with_terrain(&want));
}

/// **a version-9 zone gains `q = 0x8000` after its seed**; tags 1, 2 and the
/// end are kept, tag 3's size grows by 2 per zone, and the version becomes 10.
/// Any other version is left alone. Fails with `q` put anywhere else, or the
/// size kept.
#[test]
fn a_version_9_zone_gains_place_zero() {
    let zones = |version: u8, zone: &[u8]| {
        let mut z = ZONES_SIGNATURE.to_vec();
        z.push(version);
        z.extend_from_slice(&[ZONES_TAG_DEFS, 4, 0, 0, 0, 0, 0, 0, 0]);
        z.extend_from_slice(&[ZONES_TAG_2, 1, 0, 0, 0, 0x55]);
        let len = u32::try_from(zone.len() + 4).unwrap_or(0);
        z.push(ZONES_TAG_ZONES);
        z.extend_from_slice(&len.to_le_bytes());
        z.extend_from_slice(&1_u32.to_le_bytes());
        z.extend_from_slice(zone);
        z.extend_from_slice(&[0xFF, 0, 0, 0, 0]);
        z
    };
    let xy: Vec<u8> = (0..24).collect();
    let mut v9 = vec![2, 0, 0, 0, 7, 3, 0, 0, 0];
    v9.extend_from_slice(&xy);
    let mut v10 = vec![2, 0, 0, 0, 7, 0x00, 0x80, 3, 0, 0, 0];
    v10.extend_from_slice(&xy);
    assert_eq!(
        upgrade_zones_chunk(&zones(9, &v9)),
        Ok(Some(zones(10, &v10)))
    );
    assert_eq!(upgrade_zones_chunk(&zones(10, &v10)), Ok(None));
    assert_eq!(
        upgrade_zones_chunk(&zones(9, &v9[..12])),
        Err(ExploreError::Zones)
    );
}

/// One record per array of an environment chunk of `version`, with `haze`
/// and `water` as given, then tag 8 (17 zero bytes), tag 9 (no zones), `FF`.
fn environment(version: u32, haze: &[u8], water: &[u8]) -> Vec<u8> {
    let mut e = ENV_MAGIC.to_le_bytes().to_vec();
    e.extend_from_slice(&version.to_le_bytes());
    let fill = |n: usize| vec![0x11_u8; n];
    let records = [
        fill(CLOUD_RECORD_LEN),
        fill(EFFECT_RECORD_LEN),
        haze.to_vec(),
        fill(LIGHT_RECORD_LEN),
        fill(SOUND_RECORD_LEN),
        fill(SKY_RECORD_LEN_V0),
        water.to_vec(),
        fill(WIND_RECORD_LEN),
    ];
    for (tag, record) in (0_u8..).zip(records) {
        e.extend_from_slice(&[tag, 1, 0]);
        e.extend_from_slice(&record);
    }
    e.push(8);
    e.extend_from_slice(&[0; 17]);
    e.extend_from_slice(&[9, 0, 0, 0xFF]);
    e
}

/// **environment `0x0D`'s 49-byte water gains the plane height `0` at `+5` and
/// two absent textures; `0x0C`'s 48-byte water gets mode 1 in place of its
/// first four bytes, and its 20-byte haze loses the last byte**; the result
/// parses as the current chunk. Fails with the height put anywhere else or the
/// haze byte kept.
#[test]
fn old_environments_become_version_0x10() {
    let shared: Vec<u8> = (0..44).collect();
    let haze: Vec<u8> = (100..119).collect();
    let mut want_water = vec![3, 1, 0, 0, 0];
    want_water.extend_from_slice(&0.0_f32.to_le_bytes());
    want_water.extend_from_slice(&shared);
    want_water.extend_from_slice(&[0xFF; 4]);
    assert_eq!(want_water.len(), crate::map::sky::WATER_RECORD_LEN);
    let want = environment(0x10, &haze, &want_water);

    let mut v13_water = vec![3, 1, 0, 0, 0];
    v13_water.extend_from_slice(&shared);
    assert_eq!(
        upgrade_env_chunk(&environment(0x0D, &haze, &v13_water)),
        Ok(Some(want))
    );

    let mut v12_haze = haze.clone();
    v12_haze.push(0x77);
    let mut v12_water = vec![9, 9, 9, 9];
    v12_water.extend_from_slice(&shared);
    let out = upgrade_env_chunk(&environment(0x0C, &v12_haze, &v12_water))
        .expect("reads")
        .expect("converts");
    want_water.splice(..5, WATER_MODE_FLAGS);
    assert_eq!(out, environment(0x10, &haze, &want_water));
    assert!(crate::map::sky::EnvironmentChunk::parse(&out).is_ok());
    assert_eq!(upgrade_env_chunk(&out), Ok(None));
    let cut = environment(0x0D, &haze, &v13_water);
    assert_eq!(
        upgrade_env_chunk(cut.get(..60).unwrap_or_default()),
        Err(ExploreError::Environment)
    );
}

/// **mission 9 becomes mission 10 by its version byte alone**. Fails with any
/// other byte changed.
#[test]
fn mission_9_becomes_10() {
    let mut v9 = MISSION_MAGIC.to_le_bytes().to_vec();
    v9.push(MISSION_V9);
    v9.extend_from_slice(&[0x22; 30]);
    let mut v10 = v9.clone();
    if let Some(v) = v10.get_mut(4) {
        *v = MISSION_VERSION;
    }
    assert_eq!(upgrade_mission_chunk(&v9), Ok(Some(v10.clone())));
    assert_eq!(upgrade_mission_chunk(&v10), Ok(None));
}

/// **the old map-wide shadow plate is cut into the current blocks**: a
/// one-block plate (272 texels a side) comes back as that block's `data`, byte
/// for byte, with cell 0's bit set where its 8x8 and the ring around it are all
/// shadowed (and no other), and the end tag after it. Fails with the head not
/// skipped, `FF` read as 255, or the ring left out of the cell rule.
#[test]
fn an_old_shadow_plate_becomes_blocks() {
    let mut rows = Vec::new();
    for y in 0..SHADOW_BLOCK_SIDE {
        if (7..17).contains(&y) {
            rows.extend_from_slice(&[7, 10, SHADOW_RUN_CONTINUE, 1]);
        } else {
            rows.extend_from_slice(&[SHADOW_RUN_CONTINUE, 18]);
        }
    }
    // The old plate is one run sequence over the same texels, row-major.
    let shadowed = |t: usize| {
        let (x, y) = (t % SHADOW_BLOCK_SIDE, t.div_euclid(SHADOW_BLOCK_SIDE));
        (7..17).contains(&x) && (7..17).contains(&y)
    };
    let mut section = vec![0x20, 0, 0, 0];
    let (mut set, mut run) = (false, 0);
    for t in 0..SHADOW_BLOCK_SIDE * SHADOW_BLOCK_SIDE {
        if shadowed(t) != set {
            push_run(&mut section, run);
            (set, run) = (!set, 0);
        }
        run += 1;
    }
    push_run(&mut section, run);
    section.push(TAG_END);
    let (blocks, tail) = old_shadows(&section, 1, 1).expect("decodes");
    let mut want = u32::try_from(rows.len())
        .unwrap_or(0)
        .to_le_bytes()
        .to_vec();
    want.extend_from_slice(&rows);
    let mut cells = [0_u8; SHADOW_MASK_LEN];
    cells[0] = 0x80;
    want.extend_from_slice(&cells);
    assert_eq!(blocks, want);
    assert_eq!(tail, &[TAG_END]);
    // A plate one texel short does not decode.
    assert_eq!(
        old_shadows(section.get(..section.len() - 2).unwrap_or_default(), 1, 1),
        None
    );
}

/// One inline record of a one-byte-version environment: each field filled
/// with its tag's number plus `seed`.
fn zoned_record(fields: &[usize; 8], seed: u8) -> Vec<u8> {
    let mut r = Vec::new();
    for (tag, &len) in (0_u8..).zip(fields) {
        r.resize(r.len().saturating_add(len), tag.wrapping_add(seed));
    }
    r
}

/// **environment `0x0A` (one-byte version, inline records) becomes `0x10`**:
/// the default record is entry 0 of each array, the zone entry 1 and selects it
/// (water entry 0, the neutral one `0x0A` gets), the haze loses its 20th byte,
/// the zone keeps its centre and radii and drops its two trailing bytes; it
/// parses as the current chunk. `0x0B`'s water is converted as `0x0C`'s. A
/// chunk of the wrong length is refused. Fails with the zone selecting entry 0,
/// or the default selecting entry 1.
#[test]
fn a_zoned_environment_becomes_version_0x10() {
    let mut old = ENV_MAGIC.to_le_bytes().to_vec();
    old.push(0x0A);
    old.extend_from_slice(&zoned_record(&ZONED_FIELDS, 0x10));
    old.push(0x20); // sun
    old.push(1); // zones
    old.extend_from_slice(&zoned_record(&ZONED_FIELDS, 0x40));
    for v in [-100_i32, 200, 300, 400] {
        old.extend_from_slice(&v.to_le_bytes());
    }
    old.extend_from_slice(&[0x0E, 0]);
    let out = upgrade_env_chunk(&old).expect("reads").expect("converts");
    let env = crate::map::sky::EnvironmentChunk::parse(&out).expect("parses");
    assert_eq!(env.clouds.len(), 2);
    assert_eq!(env.waters.len(), 1);
    assert_eq!(env.defaults.sun_angle_raw, 0x20);
    let zone = env.zones.first().copied().expect("one zone");
    assert_eq!(
        (
            zone.selectors.cloud,
            zone.selectors.sky,
            zone.selectors.water
        ),
        (1, 1, 0)
    );
    assert_eq!(env.defaults.selectors.cloud, 0);
    assert_eq!(
        (
            zone.centre_x,
            zone.centre_y,
            zone.inner_radius,
            zone.outer_radius
        ),
        (-100.0, 200.0, 300, 400)
    );
    assert_eq!(
        upgrade_env_chunk(old.get(..old.len() - 1).unwrap_or_default()),
        Err(ExploreError::Environment)
    );

    let mut old_b = ENV_MAGIC.to_le_bytes().to_vec();
    old_b.push(0x0B);
    old_b.extend_from_slice(&zoned_record(&ZONED_FIELDS_WATER, 0x10));
    old_b.extend_from_slice(&[0x20, 0]);
    let out = upgrade_env_chunk(&old_b).expect("reads").expect("converts");
    let env = crate::map::sky::EnvironmentChunk::parse(&out).expect("parses");
    assert_eq!((env.waters.len(), env.zones.len()), (1, 0));
}

/// **mission 8's `u8` list counts become `u16`; light 0's `u8` count becomes
/// `u16` at version 2**. Fails with a count left one byte.
#[test]
fn mission_8_and_light_0_become_current() {
    let mut v8 = MISSION_MAGIC.to_le_bytes().to_vec();
    v8.push(MISSION_V8);
    v8.extend_from_slice(&[0x33; MISSION_VIEW_LEN]);
    let mut v10 = v8.clone();
    v10[4] = MISSION_VERSION;
    for (count, stride) in [
        (1_u8, MISSION_ORIENTED_RECORD_LEN),
        (0, MISSION_ORIENTED_RECORD_LEN),
        (2, MISSION_PLAIN_RECORD_LEN),
    ] {
        let body = vec![count + 1; usize::from(count) * stride];
        v8.push(count);
        v8.extend_from_slice(&body);
        v10.extend_from_slice(&u16::from(count).to_le_bytes());
        v10.extend_from_slice(&body);
    }
    assert_eq!(upgrade_mission_chunk(&v8), Ok(Some(v10.clone())));
    assert!(crate::map::Mission::parse(&v10).is_ok());
    assert_eq!(
        upgrade_mission_chunk(v8.get(..v8.len() - 1).unwrap_or_default()),
        Err(ExploreError::Mission)
    );

    let mut l0 = LIGHT_MAGIC.to_le_bytes().to_vec();
    l0.extend_from_slice(&[0, 1]);
    l0.extend_from_slice(&[7; LIGHT_PLACEMENT_LEN]);
    let mut l2 = LIGHT_MAGIC.to_le_bytes().to_vec();
    l2.extend_from_slice(&[LIGHT_VERSION, 1, 0]);
    l2.extend_from_slice(&[7; LIGHT_PLACEMENT_LEN]);
    assert_eq!(upgrade_light_chunk(&l0), Ok(Some(l2.clone())));
    assert_eq!(upgrade_light_chunk(&l2), Ok(None));
}

/// A tile byte past the flags table becomes type 0; the table's `n` is tag 5's,
/// walked past tag 4. Fails on every byte cleared, or the types' `n` taken.
#[test]
fn a_tile_byte_past_its_flags_table_becomes_type_zero() {
    // 4 cells, then tag 4 with n = 0 (one byte), then tag 5 with n = 3.
    let rest = [TAG_TILES, 0, 2, 3, 0xB5, 4, 0, 5, 3, 0x20, 0, 0];
    assert_eq!(tile_flags_len(&rest, 4), Some(3));
    let mut tiles = [0, 2, 3, 0xB5];
    clamp_tile_types(&mut tiles, 3);
    assert_eq!(tiles, [0, 2, 0, 0]);
}
