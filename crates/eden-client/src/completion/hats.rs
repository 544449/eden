//! GWToolbox's festival hats in the Completion
//! window (`CompletionWindow.cpp`, `e5189c58c`):
//!
//! | here | GWToolbox |
//! |---|---|
//! | [`NAMES`], [`WINTERSDAY`], [`DRAGON_FESTIVAL`] | `CompletionWindow_Constants.h` 62–107 `encoded_festival_hat_names`, `wintersday_index`, `dragon_festival_index` |
//! | [`in_dialog`] | `OnFestivalHatButton` 364–385: the Festival Hat Keeper's "Which festival hat would you like me to make you?" with its "Let's talk about something else" button: every button naming a hat (`wcsstr`) marks it collected |
//! | [`lines`] | `Draw` 2450–2530: Halloween / Wintersday / Dragon Festival, "(n of m collected)", `hide_collected_hats` leaves a collected hat out |
//!
//! The record is the character's `festival_hats` bit array (by [`NAMES`]
//! index, `ArrayBoolSet`), [`super::CharacterCompletion::hats`].
//!
//! Source: table and rules transcribed from GWToolbox++
//! `CompletionWindow.cpp` / `CompletionWindow_Constants.h`.

use crate::npc_dialog::Dialog;

/// `encoded_festival_hat_names`, in GWToolbox's order.
pub const NAMES: [&[u16]; 39] = [
    // Halloween
    &[0x8102, 0x5C2B, 0xB7F4, 0xC976, 0x5CE1], // Charr hat
    &[0x8101, 0x5EBF, 0xE584, 0x8367, 0x5830], // Furious pumpkin crown
    &[0x8102, 0x6E5B, 0x9CE4, 0xF433, 0x7437], // Furrocious ears
    &[0x8102, 0x34F7, 0xD06F, 0x9B03, 0x1D89], // Mummy mask
    &[0x8102, 0x34F6, 0x9A67, 0xE2B0, 0x19A6], // Lupine mask
    &[0x245D, 0xCD3B, 0xC2E1, 0x2AC3],         // Pumpkin crown
    &[0x8102, 0x7F39, 0xEDE6, 0xF160, 0x552],  // Reapers hood
    &[0x8102, 0x34F8, 0xE9FE, 0x9F4D, 0x4B4A], // Scarecrow Mask
    &[0x8102, 0x5C2A, 0xBF3B, 0x9294, 0x717F], // Skeleton face paint
    &[0x8102, 0x6E5C, 0xE744, 0xE51D, 0x549D], // Spectercles
    &[0x8102, 0x7F3A, 0xD2B3, 0xE31C, 0x8F1],  // Tricorne
    &[0x8101, 0x5EC0, 0xD174, 0xBB32, 0x1697], // Wicked hat
    &[0x8102, 0x4997, 0x8F3A, 0xB679, 0x3196], // Zombie face paint
    // Wintersday
    &[0x8102, 0x6E5D],                         // Demonic horns
    &[0x8102, 0x6E16],                         // Divine halo
    &[0x8103, 0x1E6, 0xCA8E, 0xFEBE, 0x13F1],  // Festive winter hood
    &[0x8101, 0x60FF, 0xD57C, 0xEE89, 0x1B58], // Freezie crown
    &[0x8101, 0x6100, 0xE654, 0xF2D6, 0x4A8],  // Great horns of grenth
    &[0x8102, 0x34F3, 0xA758, 0x90C4, 0x16B6], // Grentch Cap
    &[0x2481, 0x821F, 0xD73C, 0x4CD2],         // Horns of Grenth
    &[0x8102, 0x34F1, 0xDF5B, 0xCBEB, 0x51B3], // Ice crown
    &[0x8102, 0x5EA2, 0xF571, 0xCFCB, 0x35A6], // Ice shard crest
    &[0x8101, 0x60FE, 0xDE91, 0x9A0C, 0x158B], // Jesters cap
    &[0x8102, 0x34F4, 0xB9A7, 0x8ED1, 0x23ED], // Rudi mask
    &[0x8102, 0x5EA3, 0xBF84, 0xA60F, 0xC33],  // Snow crystal crest
    &[0x8103, 0x1E9, 0xDD16, 0x9987, 0x490C],  // Stylish black scarf
    &[0x8103, 0x1E7, 0xDD75, 0xA264, 0x4968],  // Stylish red striped scarf
    &[0x8103, 0x1E8, 0xDBFA, 0xB129, 0x3687],  // Stylish white striped scarf
    &[0x8101, 0x6101, 0xCAC9, 0xC13F, 0x5086], // Stylish yule cap
    &[0x8102, 0x34F2, 0xBED1, 0xD377, 0x12A0], // Wreath crown
    &[0x2482, 0x81E2, 0xEE52, 0x471F],         // Yule cap
    // Dragon Festival
    &[0x8102, 0x216A, 0xF512, 0xCE87, 0x46F],  // Demon mask
    &[0x8101, 0x151F, 0x918F, 0xB47E, 0x36CA], // Dragon mask
    &[0x8102, 0x4669, 0xAC2E, 0xFF9A, 0x29A4], // Grasping mask
    &[0x8102, 0x5A95, 0xB979, 0xA70E, 0x1639], // Imperial dragon mask
    &[0x8101, 0x66FE, 0xE888, 0xCFB3, 0x1F77], // Lion mask
    &[0x8102, 0x7699, 0x94D7, 0xAEA5, 0x2431], // Mirthful dragon mask
    &[0x8102, 0x6901, 0x8F3A, 0xC47B, 0x4E1A], // Sinister dragon mask
    &[0x8101, 0x3DE, 0xE3E9, 0xAFAA, 0x152],   // Tengu mask
];
/// `wintersday_index`: where the Wintersday hats start.
pub const WINTERSDAY: usize = 13;
/// `dragon_festival_index`: where the Dragon Festival hats start.
pub const DRAGON_FESTIVAL: usize = 31;

/// The Festival Hat Keeper's body, "Which festival hat would you like me
/// to make you?" (its first 5 units, `wcsncmp(…, 5)`).
const KEEPER_BODY: [u16; 5] = [0x8101, 0x62E3, 0x8BAE, 0xA150, 0x1329];
/// "Let's talk about something else" (its first 5 units).
const OTHER_TOPIC: [u16; 5] = [0x8101, 0x62E2, 0xAD6D, 0x82EB, 0x4C26];

/// A festival's section.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Festival {
    /// "Halloween Hats".
    Halloween,
    /// "Wintersday Hats".
    Wintersday,
    /// "Dragon Festival Hats".
    DragonFestival,
}

impl Festival {
    /// The three, in `Draw`'s order.
    pub const ALL: [Self; 3] = [Self::Halloween, Self::Wintersday, Self::DragonFestival];

    /// Its hats' [`NAMES`] indices.
    #[must_use]
    pub const fn range(self) -> std::ops::Range<usize> {
        match self {
            Self::Halloween => 0..WINTERSDAY,
            Self::Wintersday => WINTERSDAY..DRAGON_FESTIVAL,
            Self::DragonFestival => DRAGON_FESTIVAL..NAMES.len(),
        }
    }

    /// Its name's client string id, for its heading.
    #[must_use]
    pub const fn name_id(self) -> u32 {
        match self {
            Self::Halloween => 99855,
            Self::Wintersday => 99859,
            Self::DragonFestival => 99845,
        }
    }
}

/// `wcsstr(haystack, needle)` on code units.
fn contains(haystack: &[u16], needle: &[u16]) -> bool {
    !needle.is_empty() && haystack.windows(needle.len()).any(|w| w == needle)
}

/// `OnFestivalHatButton` for the open `dialog`: the hats its buttons name
/// ([`NAMES`] indices, each once), when its body is the Festival Hat
/// Keeper's and its "Let's talk about something else" button has arrived;
/// else none.
#[must_use]
pub fn in_dialog(dialog: &Dialog) -> Vec<usize> {
    let starts = |w: &Option<crate::ui_strings::WireText>, prefix: &[u16]| {
        w.as_ref().is_some_and(|w| w.units().starts_with(prefix))
    };
    if !starts(&dialog.body, &KEEPER_BODY)
        || !dialog.options.iter().any(|o| starts(&o.text, &OTHER_TOPIC))
    {
        return Vec::new();
    }
    let mut out = Vec::new();
    for o in &dialog.options {
        let Some(text) = o.text.as_ref() else {
            continue;
        };
        // GWToolbox: the first name found in a button (`break`).
        if let Some(i) = NAMES.iter().position(|n| contains(text.units(), n))
            && !out.contains(&i)
        {
            out.push(i);
        }
    }
    out
}

/// One festival-hat line.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum HatLine {
    /// A festival's heading: hats collected of its hats.
    Header {
        /// Which.
        festival: Festival,
        /// Collected.
        done: u32,
        /// Its hats.
        total: u32,
    },
    /// One hat ([`NAMES`] index).
    Hat {
        /// Its index.
        index: usize,
        /// Collected.
        done: bool,
    },
}

/// `Draw`'s festival-hat lines for the character's `hats` bits: each
/// festival's heading and its hats; with `hide` a collected hat is left out
/// (the heading stays, as GWToolbox's collapsing header).
#[must_use]
pub fn lines(hats: &[u32], hide: bool) -> Vec<HatLine> {
    let count = |n: usize| u32::try_from(n).unwrap_or(u32::MAX);
    let mut out = Vec::new();
    for festival in Festival::ALL {
        let range = festival.range();
        let done: Vec<(usize, bool)> = range
            .clone()
            .map(|i| {
                (
                    i,
                    u32::try_from(i).is_ok_and(|b| crate::maps::world_map::icons::bit(hats, b)),
                )
            })
            .collect();
        out.push(HatLine::Header {
            festival,
            done: count(done.iter().filter(|(_, d)| *d).count()),
            total: count(range.len()),
        });
        out.extend(
            done.into_iter()
                .filter(|&(_, d)| !(hide && d))
                .map(|(index, done)| HatLine::Hat { index, done }),
        );
    }
    out
}

#[cfg(test)]
mod tests;
