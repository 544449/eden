use super::*;

fn pick(record: u16, weight: f32) -> CloudPick {
    CloudPick {
        key: CloudKey::Volume(record),
        record,
        weight,
    }
}

fn volume(index: u16, record: u16, weight: f32) -> CloudPick {
    CloudPick {
        key: CloudKey::Volume(index),
        record,
        weight,
    }
}

fn defaults(record: u16, weight: f32) -> CloudPick {
    CloudPick {
        key: CloudKey::Defaults,
        record,
        weight,
    }
}

/// A square of half-side 10 at the origin: weight 1 there with no feather,
/// `100 / feather²` with one.
fn square(feather_sq: f32) -> ZoneShape {
    ZoneShape::Polygon(
        vec![[-10.0, -10.0], [10.0, -10.0], [10.0, 10.0], [-10.0, 10.0]],
        feather_sq,
    )
}

fn zones(volumes: Vec<(ZoneShape, Option<u16>)>) -> CloudZones {
    CloudZones {
        defaults: Some(0),
        volumes,
        speeds: vec![1.0; 4],
        cut_sources: Vec::new(),
    }
}

fn close(got: Option<CloudPick>, want: CloudPick) {
    let got = got.expect("a pick");
    assert_eq!((got.key, got.record), (want.key, want.record));
    assert!(
        (got.weight - want.weight).abs() < 1e-6,
        "{got:?} vs {want:?}"
    );
}

/// Three ranked weights 0.2, 0.5, 0.3 keep 0.5 and 0.3, scaled to 0.625 and
/// 0.375.
#[test]
fn past_two_the_two_heaviest_are_kept_and_scaled() {
    let [a, b] = rank(vec![pick(1, 0.2), pick(2, 0.5), pick(3, 0.3)]);
    let (a, b) = (a.expect("first"), b.expect("second"));
    assert_eq!((a.record, b.record), (2, 3));
    assert!((a.weight - 0.625).abs() < 1e-6, "{}", a.weight);
    assert!((b.weight - 0.375).abs() < 1e-6, "{}", b.weight);
}

/// Two entries are sorted, not scaled; one stays as it is.
#[test]
fn two_or_fewer_are_not_scaled() {
    assert_eq!(
        rank(vec![pick(1, 0.25), pick(2, 1.0)]),
        [Some(pick(2, 1.0)), Some(pick(1, 0.25))]
    );
    assert_eq!(rank(vec![pick(4, 1.0)]), [Some(pick(4, 1.0)), None]);
    assert_eq!(rank(Vec::new()), [None, None]);
}

/// Altitude 1000 with the eye at z -1250 fades by 0.5: opacity 1 and weight
/// 1 give alpha trunc(0.25 * 255) = 63.
#[test]
fn the_alpha_byte_truncates_the_faded_product() {
    let f = fade(-1250.0, 1000.0);
    assert!((f - 0.5).abs() < 1e-6, "{f}");
    assert_eq!(alpha_byte(f, 1.0, 1.0), 63);
    assert_eq!(alpha_byte(1.0, 1.0, 1.0), 255);
    assert_eq!(alpha_byte(0.0, 1.0, 1.0), 0);
    assert_eq!(alpha_byte(fade(-5000.0, 1000.0), 1.0, 0.5), 127);
}

/// The scroll rate is the weighted sum of the kept clouds' speeds.
#[test]
fn the_scroll_rate_weighs_each_kept_cloud() {
    let zones = CloudZones {
        defaults: Some(0),
        volumes: Vec::new(),
        speeds: vec![2.0, 4.0],
        cut_sources: Vec::new(),
    };
    let rate = zones.scroll_rate(&[Some(pick(0, 0.75)), Some(pick(1, 0.25))]);
    assert!((rate - 2.5).abs() < 1e-6, "{rate}");
    assert_eq!(zones.at([0.0, 0.0]), [Some(defaults(0, 1.0)), None]);
}

/// Two full-weight volumes: T = 2, each 0.5, with different own clouds or
/// with the same cloud record, which stays two entries.
#[test]
fn a_total_above_one_is_scaled_and_entries_are_keyed_by_volume() {
    for (first, second) in [(1, 2), (3, 3)] {
        let zones = zones(vec![
            (square(0.0), Some(first)),
            (square(0.0), Some(second)),
        ]);
        let [a, b] = zones.at([0.0, 0.0]);
        close(a, volume(0, first, 0.5));
        close(b, volume(1, second, 0.5));
    }
    // Volumes without their own cloud merge into the defaults' entry.
    let zones = zones(vec![(square(0.0), None), (square(0.0), None)]);
    let [a, b] = zones.at([0.0, 0.0]);
    close(a, defaults(0, 1.0));
    assert!(b.is_none());
}

/// Volumes summing to 0.4 add the defaults at 0.6 and are not scaled.
#[test]
fn a_total_below_one_adds_the_defaults_unscaled() {
    // 100 / 250 = 0.4 at the centre.
    let zones = zones(vec![(square(250.0), Some(2))]);
    let [a, b] = zones.at([0.0, 0.0]);
    close(a, defaults(0, 0.6));
    close(b, volume(0, 2, 0.4));
}

/// Cuts: first per altitude, only non-zero bands with a texture, at most
/// five; a sixth distinct altitude gets no cut.
#[test]
fn cuts_are_keyed_by_altitude_and_capped_at_five() {
    // record -> (altitude, band); record 9 has no texture.
    let cloud = |record: u16| match record {
        9 => None,
        0 => Some((500.0, 0.0)),
        r => Some((f32::from(r.div_euclid(2)) * 1000.0, 0.25)),
    };
    let sources = [0, 9, 2, 3, 4, 6, 8, 10, 12];
    let slots = cut_altitudes(&sources, &cloud);
    // 2 and 3 share altitude 1000: 2 registers it. 12 is the sixth altitude.
    assert_eq!(
        slots,
        [
            (1000.0, 2),
            (2000.0, 4),
            (3000.0, 6),
            (4000.0, 8),
            (5000.0, 10)
        ]
    );
    assert_eq!(slots.len(), MAX_CUTS);
}
