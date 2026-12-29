#![no_main]

use eden_compress::decompress_into;
use libfuzzer_sys::fuzz_target;

// The single highest-value fuzz target in the project, and the highest-value fuzzing surface in the file-service
// subsystem. It is the one parser here a remote peer drives directly: the
// wire delivers the archive representation unchanged, so every byte
// below can arrive from a hostile or MITM-ed file server.
//
// Both halves of the input are attacker-controlled in reality, so both are
// drawn from the fuzz input: the compressed bytes, and the
// destination length. The length is the one `eden-network` takes from
// `FileInfoResponse.outputBytes` and `eden-container` from the MFT.
//
// What a finding looks like:
//
//   * a panic or an out-of-bounds access -- the obvious one;
//   * a **hang**. Termination is part of what
//     this target asserts, and that a `StepBudgetExceeded` error is a *pass*
//     while a hang is a finding. libFuzzer's `-timeout` reports it.
//
// The destination is capped at 64 KiB rather than taken raw: a 4 GiB length
// would spend the whole fuzzing budget in `vec![0; n]` instead of in the
// decoder, and the length's own bound is the caller's job, enforced by
// `eden-network`'s type-5 handler and `eden-container`'s index, neither of
// which is under test here.
fuzz_target!(|data: &[u8]| {
    let Some((&low, rest)) = data.split_first() else {
        return;
    };
    let Some((&high, src)) = rest.split_first() else {
        return;
    };
    let output_len = usize::from(u16::from_le_bytes([low, high]));

    let mut dst = vec![0u8; output_len];
    let _ = decompress_into(src, &mut dst, None);

    // Determinism, checked here as well as in the property tests: the decoder
    // reuses two multi-kilobyte tree structures and one scratch buffer across
    // blocks, so state left over from a previous block would show up as two
    // different answers to the same question. A fuzzer reaches tree shapes
    // quickcheck will not.
    let mut again = vec![0xFFu8; output_len];
    let first = decompress_into(src, &mut dst, None);
    let second = decompress_into(src, &mut again, None);
    assert_eq!(first, second, "decode is not deterministic");
    if first.is_ok() {
        assert_eq!(dst, again, "same input decoded to different bytes");
    }

    // The nibble-1 delta branch, forced rather than waited for.
    //
    // Left to chance the format nibble selects this branch in one input in
    // sixteen, and the branch is where the stream chooses a **signed** position
    // into a buffer the decoder does not own. Eden bounds both ends of that
    // position and every decoded symbol, and this is what tries to get past
    // those bounds.
    //
    // Forcing the nibble instead of adding a header byte keeps every existing
    // corpus entry meaning what it meant. The base is drawn from the input's own
    // bytes for the same reason: a real base is a *structured* buffer the
    // fuzzer can steer, and taking one from the input costs no corpus layout.
    let mut delta = src.to_vec();
    if let Some(byte) = delta.get_mut(3) {
        *byte = (*byte & 0x0F) | 0x10;
    }
    // `decompress_into` treats equal lengths as the stored case, so the
    // destination has to be longer than the input for the branch to be reached
    // at all.
    let mut delta_dst = vec![0u8; output_len.max(delta.len().saturating_add(1))];
    let base = &src[..src.len() / 2];
    let with_base = decompress_into(&delta, &mut delta_dst, Some(base));

    // A delta with no base must be refused by name, never decoded against an
    // implicit empty buffer.
    let mut no_base_dst = vec![0u8; delta_dst.len()];
    if decompress_into(&delta, &mut no_base_dst, None).is_ok() {
        assert!(
            delta.len() < 4,
            "a delta stream decoded with no base supplied"
        );
    }

    // Determinism again, on the branch that carries the cursor state: three
    // trees and a signed old-source cursor persist across every symbol, so
    // leftover state would show up here and nowhere else.
    let mut delta_again = vec![0xFFu8; delta_dst.len()];
    let repeat = decompress_into(&delta, &mut delta_again, Some(base));
    assert_eq!(with_base, repeat, "delta decode is not deterministic");
    if with_base.is_ok() {
        assert_eq!(
            delta_dst, delta_again,
            "same delta decoded to different bytes"
        );
    }
});
