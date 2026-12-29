//! Which image the map-change loading screen shows: one of 27 `.dat`
//! textures, picked by the destination map's region.
//!
//! The client takes the destination's region
//! ([`crate::ui_missions::MissionNames::region`]); a region in `1..=26` selects
//! that entry of a fixed table of encoded file names, anything else entry 0.
//! There is no randomness and no campaign rule.
//!
//! The table is kept as the client stores it — two-`wchar_t` encoded names —
//! and decoded with the client's path-to-file-id rule, so a transcription slip
//! cannot hide behind a plausible file id.

/// The encoded names `(n0, n1)`, entry 0 (the default) then regions 1–26.
#[rustfmt::skip]
pub const LOADING_SCREEN_NAMES: [[u16; 2]; 27] = [
    [0x1168, 0x0102], // default
    [0x116e, 0x0102], [0x1172, 0x0102], [0x1174, 0x0102], [0x1170, 0x0102], // 1..=4
    [0x116a, 0x0102], [0x1176, 0x0102], [0x116c, 0x0102], [0x85a9, 0x0102], // 5..=8
    [0x85a3, 0x0102], [0x85a7, 0x0102], [0x85a5, 0x0102], [0x26b8, 0x0103], // 9..=12
    [0x26b6, 0x0103], [0x26b2, 0x0103], [0x26b4, 0x0103], [0x26ba, 0x0103], // 13..=16
    [0x5a40, 0x0104], [0x5a46, 0x0104], [0x5a42, 0x0104], [0x5a44, 0x0104], // 17..=20
    [0x8128, 0x0104], [0x2bd2, 0x0105], [0x2bcc, 0x0105], [0x2bd0, 0x0105], // 21..=24
    [0x2bce, 0x0105], [0xa8c7, 0x0105], // 25..=26
];

/// The highest region with its own screen: every entry after the default.
#[expect(clippy::cast_possible_truncation, reason = "a 27-entry table")]
pub const LAST_REGION: u32 = (LOADING_SCREEN_NAMES.len() - 1) as u32;

/// The path-to-file-id base: a name's value is `n0 + n1 · 0xff00` less this.
const NAME_BASE: u32 = 0x00ff_00ff;
/// The path-to-file-id weight of the second character.
const NAME_STEP: u32 = 0xff00;

/// The path-to-file-id for a two-character name:
/// `n0 + n1 · 0xff00 − 0xff00ff`; `None` for a pair that is no file id
/// (below the base).
#[must_use]
pub fn decode_name([n0, n1]: [u16; 2]) -> Option<u32> {
    u32::from(n1)
        .checked_mul(NAME_STEP)?
        .checked_add(u32::from(n0))?
        .checked_sub(NAME_BASE)
}

/// The 27 file ids, entry 0 then regions 1–26.
#[must_use]
pub fn loading_screens() -> [u32; 27] {
    LOADING_SCREEN_NAMES.map(|name| decode_name(name).unwrap_or(0))
}

/// The screen for a destination whose region is `region`: entries 1–26 for
/// regions 1–26, entry 0 (`134761`) for anything else, and for `None` (no
/// table: Eden could not read the exe).
#[must_use]
pub fn loading_screen_file(region: Option<u32>) -> u32 {
    let index = region
        .filter(|r| (1..=LAST_REGION).contains(r))
        .and_then(|r| usize::try_from(r).ok())
        .unwrap_or(0);
    let [default, ..] = LOADING_SCREEN_NAMES;
    LOADING_SCREEN_NAMES
        .get(index)
        .copied()
        .and_then(decode_name)
        .or_else(|| decode_name(default))
        .unwrap_or(0)
}

#[cfg(test)]
mod tests {
    use super::{loading_screen_file, loading_screens};

    /// The loading screens' table, spelled out: a pin that
    /// the decoded names are the documented file ids, in region order.
    const DOCUMENTED: [u32; 27] = [
        134_761, 134_767, 134_771, 134_773, 134_769, 134_763, 134_775, 134_765, 164_522, 164_516,
        164_520, 164_518, 205_497, 205_495, 205_491, 205_493, 205_499, 283_969, 283_975, 283_971,
        283_973, 293_929, 337_363, 337_357, 337_361, 337_359, 369_352,
    ];

    #[test]
    fn the_decoded_names_are_the_documented_files() {
        assert_eq!(loading_screens(), DOCUMENTED);
        assert_eq!(super::decode_name([0, 0]), None, "below the base");
    }

    /// Every screen (sizes are pins), the
    /// two bands and the red bar fill fetch from Eden's container (read-only,
    /// no network arm) and parse as textures of the listed sizes.
    #[test]
    #[ignore = "requires Eden's container (`eden-cli -image`); read-only"]
    fn the_art_is_in_the_container_at_its_listed_sizes() {
        use eden_assets::texture::dds::DdsImage;
        use eden_assets::texture::{AtexImage, DEFAULT_DIMENSION_CAP};

        let chain = match eden_store::bootstrap_container_then_legacy(None, None) {
            Ok(chain) => chain,
            Err(error) => {
                println!("SKIPPED -- NOT A PASS: the container will not open ({error:?})");
                return;
            }
        };
        let source = chain.source().as_ref();
        let size = |id: u32| {
            let bytes = crate::geometry::fetch(source, id)
                .unwrap_or_else(|e| panic!("{id} will not fetch: {e:?}"));
            if let Ok(atex) = AtexImage::parse(&bytes, DEFAULT_DIMENSION_CAP) {
                let d = atex.desc();
                (u32::from(d.width), u32::from(d.height))
            } else {
                let dds = DdsImage::parse(&bytes).unwrap_or_else(|e| panic!("{id}: {e:?}"));
                (dds.width, dds.height)
            }
        };
        for id in loading_screens() {
            let want = if id == 369_352 {
                (512, 512)
            } else {
                (1024, 512)
            };
            assert_eq!(size(id), want, "{id}");
        }
        assert_eq!(size(205_453), (8, 32), "the bottom band");
        assert_eq!(size(205_455), (512, 128), "the top bar");
        assert_eq!(size(205_420), (256, 16), "the red fill");
    }

    #[test]
    fn regions_one_to_26_pick_their_entry_and_everything_else_the_default() {
        for region in 1..=26_u32 {
            let want = usize::try_from(region).ok().and_then(|i| DOCUMENTED.get(i));
            assert_eq!(Some(&loading_screen_file(Some(region))), want, "{region}");
        }
        for other in [None, Some(0), Some(27), Some(28), Some(u32::MAX)] {
            assert_eq!(loading_screen_file(other), 134_761, "{other:?}");
        }
    }
}
