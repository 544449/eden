#![no_main]

use eden_assets::particles::{CLOUD_STRIDE, EMITTER_STRIDE, OBSTACLE_BYTES, ParticleClouds};
use libfuzzer_sys::fuzz_target;

// A model's particle-cloud table, located from a whole `0x0FA0` geometry
// chunk: `hdr[0x34]` sizes the chunk's last bytes and `hdr[0x38..0x44]` gives
// the three counts, all over the archive bytes. A parse that succeeds must hold
// exactly the records the size equation allows, inside the chunk, and its
// sorted emitters must still be claimed cloud by cloud: an emitter tagged
// with a cloud that does not exist, or a slot numbered past its cloud's count,
// is the cloud emitter-transform set address a wrong sort would produce.
fuzz_target!(|data: &[u8]| {
    let Ok(table) = ParticleClouds::of_geometry_chunk(data) else {
        return;
    };
    let used = table
        .clouds
        .len()
        .saturating_mul(CLOUD_STRIDE)
        .saturating_add(table.emitters.len().saturating_mul(EMITTER_STRIDE))
        .saturating_add(table.obstacles.len().saturating_mul(OBSTACLE_BYTES));
    assert!(
        used <= data.len(),
        "{used} bytes of records in {}",
        data.len()
    );
    assert!(table.clouds.len() <= 256);
    assert_eq!(table.emitter_order.len(), table.emitters.len());

    let claimed = table
        .clouds
        .iter()
        .map(|cloud| usize::try_from(cloud.emitter_count).unwrap_or(usize::MAX))
        .fold(0_usize, usize::saturating_add);
    assert_eq!(claimed, table.emitters.len());

    // Sorted on the action-point byte, and each cloud's slots run 0, 1, ...
    // in that order, modulo 256: a slot is a `u8` advanced with
    // `wrapping_add`, as the client's own `u8` map, so a cloud's 257th
    // emitter is slot 0 again.
    let mut next = [0_usize; 256];
    let mut last_key = 0_u8;
    for (emitter, order) in table.emitters.iter().zip(&table.emitter_order) {
        let key = emitter.action_point_index.to_le_bytes()[0];
        assert!(key >= last_key, "unsorted at action point {key}");
        last_key = key;
        let cloud = usize::from(order.cloud);
        assert!(cloud < table.clouds.len(), "cloud {cloud} does not exist");
        assert_eq!(usize::from(order.slot), next[cloud] % 256);
        next[cloud] = next[cloud].saturating_add(1);
    }

    for index in 0..=table.clouds.len() {
        let run = table.obstacles_for(index);
        if index == table.clouds.len() {
            assert!(run.is_none());
        }
    }
});
