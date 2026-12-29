#![no_main]

use eden_assets::map::{Locations, LocationsFraming, MapParameters, Mission};
use libfuzzer_sys::fuzz_target;

// The three small `Mission` / `Locations` / `MapParameters` payloads, behind a
// selector byte so libFuzzer can keep a specialised corpus entry per parser
// rather than spending two thirds of its executions on a magic that cannot
// match.
//
// `Locations` is the reason the selector has four arms rather than three: the
// chunk ships in **both** sub-record framings and neither the tag nor the
// container determines which, so the framing is a caller-supplied parameter
// and both arms are reachable from a real file. A parser correct under one
// framing and not the other would otherwise never be fuzzed in its second
// mode.
fuzz_target!(|data: &[u8]| {
    let Some((&selector, payload)) = data.split_first() else {
        return;
    };

    match selector & 3 {
        0 => {
            if let Ok(mission) = Mission::parse(payload) {
                assert!(mission.consumed_bytes <= payload.len());
                // The three lists are bounded by the payload, not by their
                // declared counts.
                assert_eq!(
                    mission.start_count(),
                    mission.starts.iter().map(Vec::len).sum::<usize>()
                );
                assert!(
                    mission
                        .start_count()
                        .saturating_mul(eden_assets::map::metadata::MISSION_PLAIN_RECORD_LEN)
                        <= payload.len()
                );
                for list in &mission.starts {
                    for start in list {
                        let _ = start.label_chars();
                    }
                }
            }
        }
        1 | 2 => {
            let framing = if selector & 3 == 1 {
                LocationsFraming::Sized
            } else {
                LocationsFraming::BareTag
            };
            if let Ok(locations) = Locations::parse(payload, framing) {
                let total: usize = locations.sets.iter().map(Vec::len).sum();
                assert_eq!(locations.is_empty(), total == 0);
                assert!(
                    total.saturating_mul(eden_assets::map::metadata::LOCATIONS_RECORD_LEN)
                        <= payload.len(),
                    "{total} points cannot fit in {} bytes",
                    payload.len()
                );
            }
        }
        _ => {
            if let Ok(params) = MapParameters::parse(payload) {
                // The world rect is four raw `f32`; `contains` must be total
                // over NaN and the infinities rather than assuming an
                // ordered rect.
                let r = params.rect;
                for x in [r.min_x, r.max_x, f32::NAN, f32::INFINITY, 0.0] {
                    for y in [r.min_y, r.max_y, f32::NAN, f32::NEG_INFINITY, 0.0] {
                        let _ = r.contains(x, y);
                    }
                }
            }
        }
    }
});
