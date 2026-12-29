//! The Monument to Devotion's minipets in the
//! Completion window's Hall of Monuments (`CompletionWindow.cpp`,
//! `e5189c58c`):
//!
//! | here | GWToolbox |
//! |---|---|
//! | [`NAMES`] | `CompletionWindow_Constants.h` 207–339 `encoded_minipet_names` (the English names from its comments) |
//! | [`in_dialog`] | `OnCycleDisplayedMinipetsButton` 337–361: the devotion pedestal's "Miniatures on display" body with its "Cycle displayed minipets" button: the names after each `\x2\x102\x2` / `\x2\x109\x2` marker (`RunsAfter` 44–55) are the character's dedicated minipets |
//! | [`lines`] | `Draw` 2575–2615: the minipets sorted by name, each with its dedicated mark |
//! | [`dedicated`] | `OnSendDialog` 389–414: a button sent in the Hall names the minipet |
//!
//! The record is the character's `minipets_unlocked` bit array (by
//! [`NAMES`] index), [`super::CharacterCompletion::minipets`].
//!
//! Source: table and rules transcribed from GWToolbox++
//! `CompletionWindow.cpp` / `CompletionWindow_Constants.h`.

use crate::npc_dialog::Dialog;
use crate::ui_strings::WireText;

/// `encoded_minipet_names` (encoded name, English name), in GWToolbox's
/// order (the bit index; never reordered).
pub const NAMES: [(&[u16], &str); 124] = [
    (&[0x8101, 0x730C], "Aatxe"),
    (&[0x8102, 0x4509], "Abyssal"),
    (&[0x8101, 0x682F], "Asura"),
    (&[0x8102, 0x450A], "Black Beast of Aaaaarrrrrrggghhh"),
    (&[0x8102, 0x2176, 0xA5D1, 0x8A87, 0x6C96], "Black Moa Chick"),
    (&[0x8101, 0x3E8, 0xB1EC, 0xA471, 0xA12], "Bone Dragon"),
    (&[0x8102, 0x5387, 0x8E7B, 0xC70D, 0x6A66], "Brown Rabbit"),
    (&[0x8101, 0x3F2, 0xA392, 0x9F0A, 0x2FD5], "Burning Titan"),
    (&[0x8102, 0x4515], "Cave Spider"),
    (&[0x8102, 0x3F68, 0xB9DD, 0x9EEE, 0x73A7], "Celestial Dog"),
    (
        &[0x8102, 0x3F62, 0xF4D2, 0xB3A7, 0x50D9],
        "Celestial Dragon",
    ),
    (&[0x8102, 0x3F64, 0x91D1, 0xFF08, 0x1406], "Celestial Horse"),
    (&[0x8102, 0x3F66, 0xC842, 0x9CB3, 0xF11], "Celestial Monkey"),
    (&[0x8102, 0x3F5F, 0xEAB3, 0x9E25, 0x22C9], "Celestial Ox"),
    (&[0x8102, 0x3F5D, 0x82A5, 0xCB19, 0x49F7], "Celestial Pig"),
    (
        &[0x8102, 0x3F61, 0xD886, 0xC8C6, 0x70BD],
        "Celestial Rabbit",
    ),
    (&[0x8102, 0x3F5E, 0xA749, 0x8783, 0x5EE0], "Celestial Rat"),
    (
        &[0x8102, 0x3F67, 0xA65A, 0xEF3A, 0x7E4F],
        "Celestial Rooster",
    ),
    (&[0x8102, 0x3F65, 0xF85B, 0xEFA1, 0x5929], "Celestial Sheep"),
    (&[0x8102, 0x3F63, 0xBF56, 0xE485, 0x37B7], "Celestial Snake"),
    (&[0x8102, 0x3F60, 0xB396, 0xABEF, 0x3CA6], "Celestial Tiger"),
    (&[0x8102, 0x3272], "Ceratadon"),
    (&[0x8101, 0x3E9, 0xDD98, 0xBEEE, 0x5ABA], "Charr Shaman"),
    (&[0x8102, 0x4514], "Cloudtouched Simian"),
    (&[0x8101, 0x76DD], "Destroyer of Flesh"),
    (&[0x8102, 0x5945], "Dredge Brute"),
    (&[0x8103, 0x6F9], "Ecclesiate Xun Rao"),
    (&[0x8101, 0x7303], "Elf"),
    (&[0x8101, 0x730B], "Fire Imp"),
    (&[0x8102, 0x450E], "Forest Minotaur"),
    (&[0x8102, 0x450B], "Freezie"),
    (&[0x8101, 0x3E7, 0xFB88, 0xF384, 0x7D78], "Fungal Wallow"),
    (&[0x8102, 0x122E], "Grawl"),
    (&[0x8101, 0x2EA1, 0xAECB, 0x8321, 0x55B2], "Gray Giant"),
    (
        &[0x8101, 0x66FD, 0xB774, 0x8AC7, 0x4878],
        "Greased Lightning",
    ),
    (&[0x8102, 0x7446], "Guild Lord"),
    (&[0x8101, 0x7300], "Gwen"),
    (&[0x8102, 0x5385, 0xB5F4, 0xDD41, 0x6DE], "Gwen Doll"),
    (&[0x8101, 0x7308], "Harpy Ranger"),
    (&[0x8101, 0x7307], "Heket Warrior"),
    (&[0x8101, 0x3EC, 0xC067, 0xCE23, 0x645C], "Hydra"),
    (&[0x8102, 0x450C], "Irukandji"),
    (&[0x8101, 0xF80, 0xE0F2, 0xABE6, 0x2AB1], "Island Guardian"),
    (&[0x8101, 0x3ED, 0xF9DD, 0xCFE6, 0x144F], "Jade Armor"),
    (&[0x8101, 0x7309], "Juggernaught"),
    (&[0x8101, 0x3F3, 0x870C, 0xA10D, 0xB74], "Jungle Troll"),
    (&[0x8101, 0xF7C, 0xB5D7, 0xEC6E, 0x4FF3], "Kanaxai"),
    (&[0x8101, 0x3EE, 0xFEE1, 0x8908, 0xA80], "Kirin"),
    (&[0x8101, 0x7305], "Koss"),
    (&[0x8101, 0x9BC], "Kuunavang"),
    (&[0x8103, 0xAF7, 0xCFC2, 0x99A2, 0x3DDC], "Legionnaire"),
    (&[0x8101, 0x7302], "Lich"),
    (&[0x8101, 0xF81, 0x9D3D, 0xF28A, 0x2F4E], "Longhair Yeti"),
    (&[0x8101, 0xF7D, 0xBCAD, 0xF3B9, 0xC22], "Naga Raincaller"),
    (&[0x8101, 0x3EB, 0xFBB9, 0xF538, 0x2C8], "Necrid Horseman"),
    (&[0x8102, 0x4510], "Nornbear"),
    (&[0x8102, 0x450D], "Mad King Thorn"),
    (&[0x8102, 0x5CC5], "Mad King's Guard"),
    (&[0x8101, 0x39EF, 0xC406, 0xC4C7, 0x7D88], "Mallyx"),
    (&[0x8101, 0x7306], "Mandragor Imp"),
    (&[0x8103, 0x6F8], "Minister Reiko"),
    (&[0x8102, 0x450F], "Mursaat"),
    (&[0x8101, 0xF7E, 0x95BD, 0xB2B4, 0x51E7], "Oni"),
    (&[0x8102, 0x4511], "Ooze"),
    (&[0x8101, 0x7304], "Palawa Joko"),
    (&[0x8101, 0xF7F, 0x8670, 0x899E, 0x3C46], "Panda"),
    (&[0x8101, 0x66FC, 0xC207, 0xBD26, 0x40CB], "Pig"),
    (&[0x8101, 0x3C78], "Polar Bear"),
    (&[0x8101, 0x3EF, 0xE477, 0xD632, 0x3AC], "Prince Rurik"),
    (&[0x8102, 0x4512], "Raptor"),
    (&[0x8102, 0x4513], "Roaring Ether"),
    (&[0x8101, 0x3F0, 0x98B5, 0xB78C, 0x1EBD], "Shiro"),
    (&[0x8101, 0x6BB6], "Shiro'ken Assassin"),
    (&[0x8101, 0x3F4, 0x9D9B, 0xEDB3, 0x3EA7], "Siege Turtle"),
    (&[0x8101, 0x3F1, 0xCAA4, 0xC7B1, 0x77B8], "Temple Guardian"),
    (&[0x8101, 0x730D], "Thorn Wolf"),
    (&[0x8101, 0x5EE0], "Varesh"),
    (&[0x8101, 0x6BB7], "Vizu"),
    (&[0x8101, 0x7301], "Water Djinn"),
    (
        &[0x8101, 0x3EA, 0xB3F6, 0xFFBA, 0x1293],
        "Whiptail Devourer",
    ),
    (&[0x8102, 0x4516], "White Rabbit"),
    (&[0x8101, 0x730A], "Wind Rider"),
    (&[0x8102, 0x5944], "Word of Madness"),
    (&[0x8102, 0x5389, 0xD54E, 0xE94E, 0x5120], "Yakkington"),
    (&[0x8101, 0x6BB8], "Zhed Shadowhoof"),
    (&[0x8102, 0x5946], "Terrorweb Dryder"),
    (&[0x8102, 0x5947], "Abomination"),
    (&[0x8102, 0x5948], "Krait Neoss"),
    (&[0x8102, 0x5949], "Desert Griffon"),
    (&[0x8102, 0x594A], "Kveldulf"),
    (&[0x8102, 0x594B], "Quetzal Sly"),
    (&[0x8102, 0x594C], "Jora"),
    (&[0x8102, 0x594D], "Flowstone Elemental"),
    (&[0x8102, 0x594E], "Nian"),
    (&[0x8102, 0x594F], "Dagnar Stoneplate"),
    (&[0x8102, 0x5950], "Flame Djinn"),
    (&[0x8102, 0x5952], "Eye of Janthir"),
    (&[0x8102, 0x5CC6], "Smite Crawler"),
    (&[0x8102, 0x5E49], "Dhuum"),
    (&[0x8102, 0x6505], "Seer"),
    (&[0x8102, 0x6506], "Siege Devourer"),
    (&[0x8102, 0x6507], "Shard Wolf"),
    (&[0x8102, 0x6508], "Fire Drake"),
    (&[0x8102, 0x6509], "Summit Giant Herder"),
    (&[0x8102, 0x650A], "Ophil Nahualli"),
    (&[0x8102, 0x650B], "Cobalt Scabara"),
    (&[0x8102, 0x650C], "Scourge Manta"),
    (&[0x8102, 0x650D], "Ventari"),
    (&[0x8102, 0x650E], "Oola"),
    (&[0x8102, 0x650F], "Candysmith Marley"),
    (&[0x8102, 0x6510], "Zhu Hanuku"),
    (&[0x8102, 0x6511], "King Adelbern"),
    (&[0x8102, 0x6512], "M.O.X"),
    (&[0x8102, 0x6799], "Salma"),
    (&[0x8102, 0x679A], "Livia"),
    (&[0x8102, 0x679B], "Evennia"),
    (&[0x8102, 0x679C], "Confessor Isaiah"),
    (&[0x8102, 0x679D], "Confessor Dorian"),
    (&[0x8102, 0x679E], "Peacekeeper Enforcer"),
    (&[0x8102, 0x7526], "High Priest Zhang"),
    (&[0x8102, 0x7527], "Ghostly Priest"),
    (&[0x8102, 0x7528], "Rift Warden"),
    (
        &[0x8103, 0xA3B, 0xEEC0, 0xD3AD, 0x6648],
        "World-Famous Racing Beetle",
    ),
    (&[0x8101, 0x6730], "Ghostly Hero (need)"),
];

/// The devotion dialog's body start, "Miniatures on display".
pub const DEVOTION_BODY: [u16; 5] = [0x8102, 0x2B9D, 0xDE1D, 0xB19F, 0x52DD];
/// The "Cycle displayed minipets" button's start.
pub const CYCLE_BUTTON: [u16; 5] = [0x8102, 0x2B96, 0xA802, 0xD212, 0x380C];
/// GWCA's `MapID::Hall_of_Monuments`: the only map [`dedicated`] reads in.
pub const HALL_OF_MONUMENTS: u32 = 646;
/// The dedication button's marker: the minipet's name follows it.
const DEDICATE_MARKER: [u16; 6] = [0x8102, 0x2B91, 0xDAA2, 0xD19F, 0x32DB, 0x10A];
/// The dedication name's stop.
const DEDICATE_STOP: [u16; 1] = [0x1];

/// `RunsAfter`'s (marker, stops) pairs: a name follows each marker, up to
/// any stop unit.
const MARKERS: [([u16; 3], [u16; 2]); 2] = [
    ([0x2, 0x102, 0x2], [0x102, 0x2]),
    ([0x2, 0x109, 0x2], [0x109, 0x2]),
];

/// `RunsAfter(subject, marker, stops)`: each non-empty run after `marker`
/// up to the first of `stops` (or the end); the search goes on after it.
fn runs_after<'a>(subject: &'a [u16], marker: &[u16], stops: &[u16]) -> Vec<&'a [u16]> {
    let mut out = Vec::new();
    let mut from = 0;
    while let Some(at) = subject
        .get(from..)
        .and_then(|s| s.windows(marker.len()).position(|w| w == marker))
        .and_then(|p| p.checked_add(from))
    {
        let start = at.saturating_add(marker.len());
        let rest = subject.get(start..).unwrap_or_default();
        let len = rest
            .iter()
            .position(|u| stops.contains(u))
            .unwrap_or(rest.len());
        if let Some(run) = rest.get(..len)
            && !run.is_empty()
        {
            out.push(run);
        }
        // GWToolbox: `at = end - 1`, then `find(marker, at + 1)`.
        from = start.saturating_add(len).max(at.saturating_add(1));
    }
    out
}

/// `OnCycleDisplayedMinipetsButton` for the open `dialog`: `Some` of the
/// minipets on display ([`NAMES`] indices, each once) when its body is the
/// devotion pedestal's and its "Cycle displayed minipets" button has
/// arrived; else `None` (the record is left alone).
#[must_use]
pub fn in_dialog(dialog: &Dialog) -> Option<Vec<usize>> {
    let body = dialog.body.as_ref()?.units();
    if !body.starts_with(&DEVOTION_BODY)
        || !dialog.options.iter().any(|o| {
            o.text
                .as_ref()
                .is_some_and(|t| t.units().starts_with(&CYCLE_BUTTON))
        })
    {
        return None;
    }
    let mut out = Vec::new();
    for (marker, stops) in &MARKERS {
        for run in runs_after(body, marker, stops) {
            if let Some(i) = NAMES.iter().position(|(n, _)| *n == run)
                && !out.contains(&i)
            {
                out.push(i);
            }
        }
    }
    Some(out)
}

/// `OnSendDialog`: the minipet ([`NAMES`] index) a sent dialog button's
/// `text` dedicates, its first name after the dedication marker; `None`
/// for any other button. The caller checks the map ([`HALL_OF_MONUMENTS`]).
#[must_use]
pub fn dedicated(text: &WireText) -> Option<usize> {
    dedicated_units(text.units())
}

/// [`dedicated`] on the button's units.
fn dedicated_units(text: &[u16]) -> Option<usize> {
    let run = runs_after(text, &DEDICATE_MARKER, &DEDICATE_STOP)
        .into_iter()
        .next()?;
    NAMES.iter().position(|(n, _)| *n == run)
}

/// `Draw`'s Devotion entries for the character's `minipets` bits: every
/// minipet by English name, sorted (GWToolbox sorts once the names are
/// decoded), with its dedicated mark and its [`NAMES`] index.
#[must_use]
pub fn lines(minipets: &[u32]) -> Vec<(&'static str, bool, usize)> {
    let mut out: Vec<(&'static str, bool, usize)> = NAMES
        .iter()
        .enumerate()
        .map(|(i, &(_, name))| {
            (
                name,
                u32::try_from(i).is_ok_and(|b| crate::maps::world_map::icons::bit(minipets, b)),
                i,
            )
        })
        .collect();
    out.sort_by(|a, b| a.0.cmp(b.0));
    out
}

#[cfg(test)]
mod tests;
