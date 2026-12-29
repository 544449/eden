#![no_main]

use eden_assets::map::MapChunks;
use libfuzzer_sys::fuzz_target;

// The FFNA map-container chunk walker. `MapChunks::parse` consumes an
// attacker-controlled 32-bit `size` per chunk record straight off the input;
// this target checks that arbitrary bytes never make it panic, allocate
// unboundedly, or read out of bounds — it must always return `Ok` or a
// structured `MapChunkError`.
fuzz_target!(|data: &[u8]| {
    let _ = MapChunks::parse(data);
});
