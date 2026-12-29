//! The music-cue table: each server music cue's `(event kind, parameter)`,
//! the music-system ids the music director plays it as
//! (`eden_audio::music_director`). The cue is the index.

/// `(event kind, parameter)` by cue, cue 0 first.
pub const MUSIC_CUES: [(u32, u32); 23] = [
    (4, 0x3060_a72d),
    (4, 0x3000_0644),
    (4, 0xdec2_04ed),
    (4, 0x3014_55b5),
    (4, 0x8f9f_524f),
    (4, 0x3897_1acc),
    (4, 0x38ad_32da),
    (4, 0x746f_4345),
    (4, 0x8f71_26fe),
    (4, 0x9cf5_cebb),
    (4, 0x3002_8b4e),
    (4, 0xf87c_e8ba),
    (4, 0x36e8_942e),
    (4, 0x3003_4c44),
    (4, 0x3007_9165),
    (4, 0x300b_d686),
    (4, 0x36f1_28d3),
    (4, 0x3fc4_0204),
    (4, 0x4896_db35),
    (4, 0x5169_b466),
    (4, 0x5a3c_8d97),
    (4, 0x5443_e1cd),
    (0, 0x3000_074b),
];

#[cfg(test)]
mod tests {
    use super::MUSIC_CUES;

    /// Every cue but the last is a kind-4 event; the last is kind 0; no
    /// parameter repeats. Catches a row dropped or doubled.
    #[test]
    fn the_last_cue_alone_is_kind_zero() {
        let (last, rest) = MUSIC_CUES.split_last().expect("cues");
        assert_eq!(last.0, 0);
        assert!(rest.iter().all(|&(kind, _)| kind == 4));
        for (i, (_, p)) in MUSIC_CUES.iter().enumerate() {
            let same = MUSIC_CUES.iter().filter(|(_, q)| q == p).count();
            assert_eq!(same, 1, "cue {i}");
        }
    }
}
