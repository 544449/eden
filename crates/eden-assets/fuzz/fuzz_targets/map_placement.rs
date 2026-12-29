#![no_main]

use eden_assets::map::{CubeMapChunk, LightChunk, SoundChunk};
use libfuzzer_sys::fuzz_target;

// `Light`, `Sound` and `CubeMap` — the three placement chunks — behind a
// selector byte.
//
// `CubeMap` carries the deliberate divergence worth fuzzing: each record is
// followed by an inline `blob_size`-byte DDS container, and the client sums
// `cursor + blob_size` in 32 bits and lets it wrap, so a large enough size
// passes its bound check and it then reads out of bounds. Eden's `take`
// bounds the same sum with a `checked_add`. The blobs are **borrowed** from
// the payload, so the target reads each one back rather than only counting
// them — a wrapped length would surface as a slice reaching past the input.
//
// `Sound`'s name indices are the other surface: they index a table in a
// sibling chunk, so `check_name_indices` is the check that exists to stop an
// unresolved index reaching a consumer, and it is run against table lengths
// taken either side of the largest index present.
fuzz_target!(|data: &[u8]| {
    let Some((&selector, payload)) = data.split_first() else {
        return;
    };

    match selector % 3 {
        0 => {
            if let Ok(chunk) = LightChunk::parse(payload) {
                for light in &chunk.lights {
                    let _ = light.intensity();
                    let colour = light.linear_colour();
                    assert_eq!(colour.len(), 3);
                }
            }
        }
        1 => {
            let Ok(chunk) = SoundChunk::parse(payload) else {
                return;
            };
            for sound in &chunk.emitters {
                let _ = sound.is_audible();
                let _ = sound.inner_sq();
                let _ = sound.middle_sq();
                let _ = sound.outer_sq();
            }
            // `check_name_indices` must agree with a direct scan over the
            // ambient pair and every emitter's pair. The absent sentinel is
            // already `None` and is not an index.
            let all: Vec<u16> = [chunk.ambient_a, chunk.ambient_b]
                .into_iter()
                .chain(
                    chunk
                        .emitters
                        .iter()
                        .flat_map(|e| [e.name_a, e.name_b].into_iter()),
                )
                .flatten()
                .collect();
            let mut lens = vec![0usize];
            if let Some(&max) = all.iter().max() {
                let max = usize::from(max);
                lens.extend([max, max.saturating_add(1), max.saturating_add(2)]);
            }
            for len in lens {
                let all_fit = all.iter().all(|&i| usize::from(i) < len);
                assert_eq!(
                    chunk.check_name_indices(len).is_ok(),
                    all_fit,
                    "check_name_indices({len}) disagrees with a direct scan"
                );
            }
        }
        _ => {
            let Ok(chunk) = CubeMapChunk::parse(payload) else {
                return;
            };
            let mut blob_bytes = 0usize;
            for sample in &chunk.samples {
                // The borrow must lie inside the payload. Reading it back is
                // what would fault if `blob_size` had been allowed to wrap.
                let texture = sample.texture;
                assert!(texture.len() <= payload.len());
                blob_bytes = blob_bytes.saturating_add(texture.iter().fold(0usize, |n, _| n + 1));
                let _ = sample.has_dds_magic();
                assert_eq!(sample.position.len(), 3);
            }
            // Every record cost its 20-byte stride plus its blob, so the two
            // together are bounded by the payload.
            assert!(
                chunk
                    .samples
                    .len()
                    .saturating_mul(eden_assets::map::CUBE_MAP_RECORD_LEN)
                    .saturating_add(blob_bytes)
                    <= payload.len(),
                "{} samples plus {blob_bytes} blob bytes exceed {}",
                chunk.samples.len(),
                payload.len()
            );
        }
    }
});
