use super::{
    SEQUENCE_ACTIVATED, SEQUENCE_DEACTIVATED, SEQUENCE_ZERO, create_sequence, find_sequence,
    state_sequence,
};

/// **A gadget state word's sequence and flags**, on these words: a stand gets `0x0b` then `9`,
/// the idle stands `0`, the lever `4` and `3`. Fails if both arms read the same play bit, or
/// the loop bit is ignored.
#[test]
fn a_gadget_state_word_picks_its_sequence_and_flags() {
    let deactivated: &[u32] = &[SEQUENCE_DEACTIVATED, SEQUENCE_ZERO];
    let activated: &[u32] = &[SEQUENCE_ACTIVATED];
    // Idle: the deactivated clip's last frame, held.
    assert_eq!(state_sequence(0), (deactivated, 7));
    // Activate, looping, played from the start / from its end.
    assert_eq!(state_sequence(0x0b), (activated, 0));
    assert_eq!(state_sequence(0x09), (activated, 3));
    // The lever: `4` plays the deactivate clip once; `3` the activate once.
    assert_eq!(state_sequence(0x04), (deactivated, 4));
    assert_eq!(state_sequence(0x03), (activated, 4));
}

/// **A gadget's sequence choice**: the id's sequence, else the next candidate; at create the
/// deactivated id, else the first.
#[test]
fn a_gadget_finds_its_sequence_by_id() {
    let table = [SEQUENCE_ZERO, SEQUENCE_ACTIVATED];
    assert_eq!(
        find_sequence(&table, &[SEQUENCE_DEACTIVATED, SEQUENCE_ZERO]),
        Some(0)
    );
    assert_eq!(find_sequence(&table, &[SEQUENCE_ACTIVATED]), Some(1));
    assert_eq!(find_sequence(&[SEQUENCE_ZERO], &[SEQUENCE_ACTIVATED]), None);
    assert_eq!(
        create_sequence(&[SEQUENCE_ACTIVATED, SEQUENCE_DEACTIVATED]),
        Some(1)
    );
    assert_eq!(create_sequence(&[SEQUENCE_ACTIVATED]), Some(0));
    assert_eq!(create_sequence(&[]), None);
}
