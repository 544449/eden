// Test scaffolding only. The float comparisons are exact on purpose: every
// value asserted below is either a literal from the client's own table or
// an exactly-representable product of one, so an epsilon would hide a
// copying error rather than tolerate a rounding difference. The
// casts build expectations from loop counters under 300.
#![allow(
    clippy::float_cmp,
    clippy::cast_precision_loss,
    clippy::integer_division
)]

use super::*;

/// FNV-1a 64 over every ring's height, radius and `v` bits.
fn ring_digest(rings: impl IntoIterator<Item = [f32; 3]>) -> u64 {
    rings
        .into_iter()
        .flatten()
        .flat_map(|v| v.to_bits().to_le_bytes())
        .fold(0xcbf2_9ce4_8422_2325, |h, b| {
            (h ^ u64::from(b)).wrapping_mul(0x0100_0000_01b3)
        })
}

/// Both ring tables (this module's and `sky::shell`'s) keep their bytes,
/// whichever way they are built. **Fails if** a ring value changes in either.
#[test]
fn the_ring_tables_keep_their_bytes() {
    let here = ring_digest(RINGS.iter().map(|r| [r.height, r.radius, r.v]));
    let shell = ring_digest(
        crate::map::sky::shell::RINGS
            .iter()
            .map(|r| [r.height_frac, r.radius_frac, r.v]),
    );
    assert_eq!([here, shell], [16_817_116_783_774_006_172; 2]);
}

/// The last row is *not* `1/512`, and rounding it there is the plausible
/// corruption.
#[test]
fn the_pole_v_is_just_under_one_over_512_and_not_equal_to_it() {
    let pole = RINGS[RINGS.len() - 1].v;
    assert_eq!(pole.to_bits(), 0x3AFF_FBCE);
    assert!(pole < 1.0 / 512.0, "pole v {pole} should sit under 1/512");
}

/// The divisor is the quad count, not the segment count. Stated once in
/// each register and pinned so the two cannot drift apart.
#[test]
fn the_angle_divisor_is_the_quad_count_not_the_segment_count() {
    assert_eq!(ANGLE_DIVISOR, f32::from(QUAD_COUNT));
    assert_eq!(QUAD_COUNT, 23);
    assert_ne!(ANGLE_DIVISOR, f32::from(SEGMENT_COUNT));
}

#[test]
fn the_full_shell_has_264_vertices_and_1380_indices() {
    let shell = SkyShell::build(1.0, ShellKind::Full);
    assert_eq!(shell.vertices().len(), 264);
    assert_eq!(shell.indices().len(), 1380);

    // The counts stated two ways: the literals above, and the client's own
    // derivations. 0x8a is the per-band reservation the client allocates.
    assert_eq!(
        shell.vertices().len(),
        usize::from(FULL_RING_COUNT * SEGMENT_COUNT)
    );
    assert_eq!(
        shell.indices().len(),
        usize::from((FULL_RING_COUNT - 1) * 0x8a)
    );
    assert_eq!(shell.indices().len() / 3, 460, "triangles");
}

#[test]
fn the_wall_only_shell_has_six_rings_and_no_lid() {
    let shell = SkyShell::build(1.0, ShellKind::WallOnly);
    assert_eq!(shell.vertices().len(), 144);
    assert_eq!(shell.indices().len(), 690);

    // The remap takes the wall's v from 1.0 down to exactly 0.0, which is
    // what makes it a whole texture rather than the top three quarters of
    // one. Ring 5's table v is 0.25, and (0.25 - 0.25) / 0.75 == 0.0.
    assert_eq!(shell.vertices()[0].texcoord[1], 1.0);
    assert_eq!(
        shell.vertices()[5 * usize::from(SEGMENT_COUNT)].texcoord[1],
        0.0
    );
}

/// The `/ 23.0` divisor, asserted in the two halves that together exclude
/// `/ 24.0`.
///
/// Does it fail a correct decode? No: the client divides by 23.0, so vertex
/// 23 is at `2*pi` and its `u` is `1 - 1 = 0`. Does it catch the wrong one?
/// Yes, and both halves are needed — under `/ 24.0` the position check
/// fails *and* `u` at i=23 is `1/24`, so a variant that somehow kept one
/// property would still trip the other.
#[test]
fn the_seam_vertex_closes_the_ring_positionally_and_opens_it_in_u() {
    let shell = SkyShell::build(1000.0, ShellKind::Full);
    let first = shell.vertices()[0];
    let seam = shell.vertices()[usize::from(QUAD_COUNT)];

    assert!(
        (first.position[0] - seam.position[0]).abs() < 1e-3,
        "seam x {} should coincide with vertex 0's {}",
        seam.position[0],
        first.position[0]
    );
    assert!(
        (first.position[1] - seam.position[1]).abs() < 1e-3,
        "seam y {} should coincide with vertex 0's {}",
        seam.position[1],
        first.position[1]
    );

    assert_eq!(first.texcoord[0], 1.0, "vertex 0 carries u = 1");
    assert_eq!(seam.texcoord[0], 0.0, "the seam vertex carries u = 0");
}

/// `u` decreases as azimuth increases. A caller reconstructing `u` from
/// `atan2` gets the mirror of this, and the mirror is invisible in the
/// silhouette — so it has to be asserted here or not at all.
#[test]
fn u_decreases_while_azimuth_increases() {
    let shell = SkyShell::build(1.0, ShellKind::Full);
    let ring = &shell.vertices()[..usize::from(SEGMENT_COUNT)];

    for (i, vertex) in ring.iter().enumerate() {
        let expected = 1.0 - i as f32 / ANGLE_DIVISOR;
        assert_eq!(vertex.texcoord[0], expected, "u at segment {i}");
    }
    for pair in ring.windows(2) {
        assert!(
            pair[1].texcoord[0] < pair[0].texcoord[0],
            "u must fall monotonically"
        );
    }

    // And the azimuth genuinely rises across the same span: segment 6 is
    // near a quarter turn, so its y is positive and its x has fallen.
    assert!(ring[6].position[1] > 0.0, "sin(ang) rises first");
    assert!(ring[6].position[0] < ring[0].position[0]);
}

/// `x = cos`, `y = sin` — the easy swap. Vertex 0 is at angle 0, so a `cos` x is `+R` and a `sin` y
/// is `0`. Swapping them makes this fail immediately.
#[test]
fn segment_zero_sits_on_positive_x_because_x_is_cosine() {
    let shell = SkyShell::build(1000.0, ShellKind::Full);
    let first = shell.vertices()[0];
    assert!(
        (first.position[0] - 1000.0).abs() < 1e-3,
        "x should be cos(0) * R = R, got {}",
        first.position[0]
    );
    assert!(
        first.position[1].abs() < 1e-3,
        "y should be sin(0) * R = 0, got {}",
        first.position[1]
    );
}

/// Up is `-Z`: the base ring sits at `z = 0` and everything else is below
/// it in the stored sign. This is Eden's world space, so a
/// positive z here would mean a conversion crept in.
#[test]
fn the_shell_is_built_along_negative_z_with_the_base_ring_at_zero() {
    let shell = SkyShell::build(1000.0, ShellKind::Full);
    assert!(shell.vertices().iter().all(|v| v.position[2] <= 0.0));

    for v in &shell.vertices()[..usize::from(SEGMENT_COUNT)] {
        assert_eq!(v.position[2], 0.0, "the base rim is at world z = 0");
    }
    // Ring 5 is the first lid ring, at full height.
    assert_eq!(
        shell.vertices()[5 * usize::from(SEGMENT_COUNT)].position[2],
        -1000.0
    );
}

/// The wall keeps radius R while the lid collapses to a point. This is the
/// cylinder-not-dome claim, in the one form that distinguishes them: a
/// dome's radius would shrink from ring 1 onward.
#[test]
fn rings_zero_to_five_are_a_wall_and_five_to_ten_are_a_flat_lid() {
    let shell = SkyShell::build(1000.0, ShellKind::Full);
    let radius_of = |r: usize| {
        let v = shell.vertices()[r * usize::from(SEGMENT_COUNT)];
        v.position[0].hypot(v.position[1])
    };

    for r in 0..=5 {
        assert!(
            (radius_of(r) - 1000.0).abs() < 1e-2,
            "wall ring {r} should keep the full radius, got {}",
            radius_of(r)
        );
    }
    for r in 5..RINGS.len() {
        assert_eq!(
            shell.vertices()[r * usize::from(SEGMENT_COUNT)].position[2],
            -1000.0,
            "lid ring {r} should sit at full height"
        );
    }
    assert!(radius_of(10) < 1e-3, "the lid closes to a point");
    for r in 6..RINGS.len() {
        assert!(radius_of(r) < radius_of(r - 1), "the lid collapses at {r}");
    }
}

/// The baked haze weight, at the two ends and in its clamped case.
#[test]
fn the_vertex_grey_is_the_baked_haze_weight_with_a_low_clamp() {
    // v = 1 at the base rim: (1 - 1)^2 * 255 = 0, clamped up to 1.
    assert_eq!(ShellVertex::haze_diffuse(1.0), 0xFF01_0101);
    // v = 0 would be 255 exactly.
    assert_eq!(ShellVertex::haze_diffuse(0.0), 0xFFFF_FFFF);
    // The pole's v is ~0.00195, so 255 * (1 - v)^2 is 254.00..., which
    // truncates to 254 = 0xFE. Not 255: the client truncates rather than
    // rounds, and the pole is not quite the zenith.
    assert_eq!(ShellVertex::haze_diffuse(RINGS[10].v), 0xFFFE_FEFE);

    let shell = SkyShell::build(1.0, ShellKind::Full);
    assert!(
        shell
            .vertices()
            .iter()
            .all(|v| v.diffuse >> 24 == 0xFF && v.diffuse & 0xFF != 0),
        "alpha is always 0xFF and the grey is never clamped to zero"
    );
}

/// Every index addresses a real vertex, and every vertex is addressed. The
/// second half is what would catch an off-by-one in the band loop that left
/// the top or bottom ring orphaned.
#[test]
fn every_index_is_in_range_and_every_vertex_is_used() {
    for kind in [ShellKind::Full, ShellKind::WallOnly] {
        let shell = SkyShell::build(1.0, kind);
        let mut seen = vec![false; shell.vertices().len()];
        for &i in shell.indices() {
            let i = usize::from(i);
            assert!(i < shell.vertices().len(), "index {i} out of range");
            seen[i] = true;
        }
        // The seam vertex of each ring IS referenced -- it is quad 22's
        // `jn`. So there are no unused vertices at all.
        assert!(
            seen.iter().all(|&s| s),
            "{kind:?}: {} vertices are never referenced",
            seen.iter().filter(|&&s| !s).count()
        );
    }
}

/// The winding. Checked on the first and last quads of the first band, where
/// the arithmetic is readable.
#[test]
fn the_first_quad_winds_the_way_the_client_writes_it() {
    let shell = SkyShell::build(1.0, ShellKind::Full);
    // r0 = 0, r1 = 24, j = 0, jn = 1
    assert_eq!(&shell.indices()[..6], &[0, 25, 1, 0, 24, 25]);
    // The last quad of the first band: j = 22, jn = 23.
    assert_eq!(&shell.indices()[22 * 6..23 * 6], &[22, 47, 23, 22, 46, 47]);
}

/// The sprite sits at **minus** the sun direction, at the shell radius,
/// and is `2 x half_extent` across in both axes.
///
/// Fails on dropping the sun build's negation — which puts the sun on the
/// opposite side of the sky, a picture nobody reads as a sign error because a
/// sun looks like a sun wherever it is; placing the quad at some distance other
/// than `R`; and confusing the half-extent with the full width, which halves or
/// doubles the disc.
///
/// `dir` is deliberately **not** axis-aligned, so a transposed component moves
/// the centre rather than cancelling.
#[test]
fn the_sun_sprite_sits_opposite_the_sun_at_the_shell_radius() {
    // A 3-4-5 direction in the XZ plane: unit, and no two components
    // equal, so any swap or sign slip is visible in the centre.
    let dir = [0.6, 0.0, 0.8];
    let (half, radius) = (100.0, 1000.0);
    let sprite = SunSprite::build(dir, half, radius).expect("a non-degenerate sun");
    let v = sprite.vertices();

    // The centre is the mean of the four corners: A and B cancel.
    let centre: Vec<f32> = (0..3)
        .map(|axis| v.iter().map(|c| c.position[axis]).sum::<f32>() / 4.0)
        .collect();
    for (axis, got) in centre.iter().enumerate() {
        let want = -dir[axis] * radius;
        assert!(
            (got - want).abs() < 1e-2,
            "axis {axis}: centre {got}, expected {want} -- the sprite must \
             sit at MINUS the sun direction, at the shell radius"
        );
    }

    // Full width and full height are both twice the half-extent: v0->v1
    // is 2A and v0->v2 is 2B.
    let span = |a: &ShellVertex, b: &ShellVertex| {
        (0..3)
            .map(|i| (a.position[i] - b.position[i]).powi(2))
            .sum::<f32>()
            .sqrt()
    };
    assert!((span(&v[0], &v[1]) - 2.0 * half).abs() < 1e-2, "width");
    assert!((span(&v[0], &v[2]) - 2.0 * half).abs() < 1e-2, "height");

    // The client's uv corners, in the client's vertex order.
    assert_eq!(v[0].texcoord, [0.0, 0.0]);
    assert_eq!(v[1].texcoord, [1.0, 0.0]);
    assert_eq!(v[2].texcoord, [0.0, 1.0]);
    assert_eq!(v[3].texcoord, [1.0, 1.0]);
    for corner in v {
        assert_eq!(corner.diffuse, SPRITE_DIFFUSE);
    }

    // Same layout as the shell, so one pipeline draws both.
    assert_eq!(
        sprite.vertex_bytes().len(),
        4 * usize::from(VERTEX_STRIDE.get())
    );
    assert_eq!(sprite.index_bytes().len(), 12);
    assert_eq!(sprite.mesh_desc().stride, VERTEX_STRIDE);
}

/// A sun at the zenith is refused rather than turned into `NaN`.
///
/// Fails on restoring the client's unguarded normalise — which writes four
/// non-finite positions and is undefined at the driver. The second half asserts
/// the guard is not simply refusing everything.
#[test]
fn a_sun_at_the_zenith_is_refused_instead_of_producing_nan() {
    // An exact zenith direction (0, 0, ±1), which no decoded angle gives, is
    // parallel to SPRITE_UP, so `cross(up, dir)` is the zero vector.
    assert!(SunSprite::build([0.0, 0.0, 1.0], 100.0, 1000.0).is_none());
    assert!(SunSprite::build([0.0, 0.0, -1.0], 100.0, 1000.0).is_none());
    // And a non-finite input cannot slip through either.
    assert!(SunSprite::build([0.6, 0.0, 0.8], f32::NAN, 1000.0).is_none());
    // The guard is not a blanket refusal: one degree off the zenith works,
    // and every position it produces is finite.
    let near = SunSprite::build([0.017_452, 0.0, 0.999_848], 100.0, 1000.0)
        .expect("a sun just off the zenith still builds");
    for corner in near.vertices() {
        assert!(corner.position.iter().all(|c| c.is_finite()));
    }
}

/// A decoded zenith sun (angle byte 64 or 192) has a cosine of about
/// `-4.4e-8`, not zero, so its sprite is built, as the client builds it, with
/// finite vertices. Fails if the zenith refusal is widened past an exact zero.
#[test]
fn a_decoded_zenith_sun_is_built_as_the_client_builds_it() {
    for raw in [64, 192] {
        let record = crate::map::sky::GlobalRecord {
            selectors: crate::map::sky::Selectors::default(),
            sun_angle_raw: raw,
        };
        let sprite = SunSprite::build(record.sun_direction(), 100.0, 1000.0)
            .unwrap_or_else(|| panic!("angle byte {raw}"));
        for corner in sprite.vertices() {
            assert!(corner.position.iter().all(|c| c.is_finite()), "{raw}");
        }
    }
}

/// The byte image: stride, total size, and the field offsets the client
/// writes at. A renderer binds against these numbers, so they are asserted
/// against the buffer rather than against the constants alone.
#[test]
fn the_vertex_bytes_have_the_clients_layout_and_stride() {
    let shell = SkyShell::build(1000.0, ShellKind::Full);
    let bytes = shell.vertex_bytes();
    let stride = usize::from(VERTEX_STRIDE.get());
    assert_eq!(bytes.len(), 264 * stride);
    assert_eq!(shell.index_bytes().len(), 1380 * 2);

    let float_at = |at: u16| {
        let at = usize::from(at);
        f32::from_le_bytes(bytes[at..at + 4].try_into().unwrap())
    };
    let colour_at = |at: u16| {
        let at = usize::from(at);
        u32::from_le_bytes(bytes[at..at + 4].try_into().unwrap())
    };

    // Vertex 0: position at +0x00, diffuse at +0x0c, texcoord at +0x10.
    assert!((float_at(POSITION_OFFSET) - 1000.0).abs() < 1e-3);
    assert!(float_at(POSITION_OFFSET + 4).abs() < 1e-3);
    assert_eq!(float_at(POSITION_OFFSET + 8), 0.0);
    assert_eq!(colour_at(DIFFUSE_OFFSET), 0xFF01_0101);
    assert_eq!(float_at(TEXCOORD0_OFFSET), 1.0);
    assert_eq!(float_at(TEXCOORD0_OFFSET + 4), 1.0);

    // And vertex 1 begins exactly one stride later, with u one step down.
    assert_eq!(
        float_at(VERTEX_STRIDE.get() + TEXCOORD0_OFFSET),
        1.0 - 1.0 / ANGLE_DIVISOR
    );
}

#[test]
fn the_mesh_desc_describes_the_bytes_that_were_produced() {
    let shell = SkyShell::build(1.0, ShellKind::Full);
    let desc = shell.mesh_desc();
    assert_eq!(desc.vertex_count, 264);
    assert_eq!(desc.index_count, 1380);
    assert_eq!(desc.stride.get(), 0x18);
    assert_eq!(desc.position_offset, 0);
    assert_eq!(desc.normal_offset, None);
    assert_eq!(desc.texcoord0_offset.map(NonZeroU16::get), Some(0x10));
    assert_eq!(desc.index_width, 2);

    assert_eq!(
        shell.vertex_bytes().len(),
        desc.vertex_count as usize * usize::from(desc.stride.get())
    );
    assert_eq!(
        shell.index_bytes().len(),
        desc.index_count as usize * usize::from(desc.index_width)
    );
}

/// The radius scales positions and touches nothing else — the property that
/// makes "build at 1.0 and scale in the transform" equivalent to building
/// at R, which is what the cloud shell's `0.5 + 0.5 * s` needs.
#[test]
fn radius_scales_positions_and_leaves_uv_and_colour_alone() {
    let unit = SkyShell::build(1.0, ShellKind::Full);
    let scaled = SkyShell::build(2500.0, ShellKind::Full);

    for (u, s) in unit.vertices().iter().zip(scaled.vertices()) {
        for axis in 0..3 {
            assert!(
                (u.position[axis] * 2500.0 - s.position[axis]).abs() < 1e-1,
                "axis {axis} should scale linearly with the radius"
            );
        }
        assert_eq!(u.texcoord, s.texcoord);
        assert_eq!(u.diffuse, s.diffuse);
    }
    assert_eq!(unit.indices(), scaled.indices());
}

/// The cloud sheet's ring alphas, centre to rim: `trunc((1 - t^2) * 255)` with
/// `t = r / 6`, every vertex of a ring alike.
#[test]
fn the_cloud_sheet_ring_alphas_fall_from_255_to_0() {
    let sheet = CloudSheet::build();
    assert_eq!(sheet.vertices.len(), usize::from(SHEET_VERTEX_COUNT));
    assert_eq!(sheet.indices.len(), SHEET_INDEX_COUNT as usize);
    assert_eq!(sheet.vertices[0].diffuse, 0xFFFF_FFFF, "the centre vertex");
    let rings: Vec<Vec<u32>> = sheet.vertices[1..]
        .chunks(usize::from(SEGMENT_COUNT))
        .map(|ring| ring.iter().map(|v| v.diffuse).collect())
        .collect();
    let alphas: Vec<u32> = rings.iter().map(|ring| ring[0] >> 24).collect();
    assert_eq!(alphas, [255, 247, 226, 191, 141, 77, 0]);
    for ring in &rings {
        assert!(
            ring.iter()
                .all(|&d| d == ring[0] && d & 0x00FF_FFFF == 0x00FF_FFFF)
        );
    }
}

/// Vertex 25 (ring 1, step 0) lies on +x at `f32(28072 / 6)` with uv `(1/12, 0)`.
#[test]
fn cloud_sheet_vertex_25_is_ring_1_on_positive_x() {
    let sheet = CloudSheet::build();
    let v = sheet.vertices[25];
    assert_eq!(v.position, [4_678.667, 0.0, 0.0]);
    assert_eq!(v.texcoord, [(1.0_f32 / 6.0) * 0.5, 0.0]);
    assert!((v.texcoord[0] - 0.083_333_3).abs() < 1e-7);
}

/// Every ring vertex's angle is `(q + q) * pi` with `q = j / 23`, each step rounded
/// to `f32`, and its position and uv are the ring's radius and uv radius times
/// the `f32` cosine and sine; step 23 repeats step 0's position (the uv seam).
#[test]
fn cloud_sheet_angles_double_the_step_fraction_then_scale_by_pi() {
    let sheet = CloudSheet::build();
    for r in 0..SHEET_RING_COUNT {
        let ring_frac = f32::from(r) / 6.0;
        let (radius, uvr) = (ring_frac * 28072.0, ring_frac * 0.5);
        for j in 0..SEGMENT_COUNT {
            let step_frac = f32::from(j) / 23.0;
            let angle = (step_frac + step_frac) * std::f32::consts::PI;
            let (sin, cos) = (angle.sin(), angle.cos());
            let v = sheet.vertices[1 + usize::from(r * SEGMENT_COUNT + j)];
            assert_eq!(
                v.position,
                [radius * cos, radius * sin, 0.0],
                "ring {r} step {j}"
            );
            assert_eq!(v.texcoord, [uvr * cos, uvr * sin], "ring {r} step {j}");
        }
        let ring = 1 + usize::from(r * SEGMENT_COUNT);
        let (first, seam) = (sheet.vertices[ring], sheet.vertices[ring + 23]);
        assert!((first.position[0] - seam.position[0]).abs() <= radius * 1e-6);
        assert!((first.position[1] - seam.position[1]).abs() <= radius * 1e-6);
    }
}

/// The centre fan, then six bands of two triangles per quad.
#[test]
fn cloud_sheet_indices_are_the_fan_then_the_bands() {
    let sheet = CloudSheet::build();
    assert_eq!(&sheet.indices[..6], &[0, 1, 2, 0, 2, 3]);
    assert_eq!(&sheet.indices[69..72], &[0, 24, 1]);
    assert_eq!(&sheet.indices[72..78], &[1, 26, 2, 1, 25, 26]);
    assert_eq!(&sheet.indices[894..], &[143, 168, 144, 143, 167, 168]);
}
