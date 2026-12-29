//! GWToolbox's Hall of Monuments read
//! (`Modules/HallOfMonumentsModule.{h,cpp}`, `e5189c58c`): a character's
//! page on [`HOM_HOST`] carries its `legacy_bits` code, a base64 bit string
//! of the five monuments' dedications, which the Completion window lists
//! (`CompletionWindow.cpp` `DrawHallOfMonuments` 2537–2720, "Hide unlocked
//! achievements" 2569). Sans-IO: the URL, the code's extraction, its decode
//! and the entries' names; the composition root fetches.
//!
//! | here | GWToolbox |
//! |---|---|
//! | [`hom_url`] | `AsyncGetAccountAchievements` 291–300: `https://hom.guildwars2.com/character/<EscapeUrl(UcWords(name))>` |
//! | [`legacy_bits`] | 314–323: the value after the first `legacy_bits":"` that is not empty |
//! | [`decode`] | `DecodeHomCode` 61–282: base64 (`_Base64ToValue`) to bits, 6 per character, least significant first; resilience at bit 0, fellowship 32, honor 64, valor 128, devotion 192 (7 bits a rarity) |
//! | [`Hom::points`] | the per-monument point rules of the same function |
//! | [`ARMOR`], [`COMPANIONS`], [`TITLES`], [`WEAPONS`] | `CompletionWindow.cpp` 1391–1501 and `ValorDetail` (`HallOfMonumentsModule.h`), in bit order |
//!
//! **Assumed**: `EscapeUrl` as percent-encoding (unreserved bytes kept); the
//! real page is not fetched in the tests (no live network): the extraction
//! follows GWToolbox's string search and the tests use a written fixture of
//! that shape.
//!
//! Source: transcribed from GWToolbox++ (MIT).

/// The Hall of Monuments' web host.
pub const HOM_HOST: &str = "hom.guildwars2.com";
/// The largest page accepted, bytes (**OURS**).
pub const MAX_PAGE: usize = 512 * 1024;
/// The longest code read (`hom_code[128]`).
pub const MAX_CODE: usize = 127;

/// `ResilienceDetail`, the armor sets (`CompletionWindow.cpp` 1391–1410).
pub const ARMOR: [&str; 20] = [
    "Elite Canthan Armor",
    "Elite Exotic Armor",
    "Elite Kurzick Armor",
    "Elite Luxon Armor",
    "Imperial Ascended Armor",
    "Ancient Armor",
    "Elite Sunspear Armor",
    "Vabbian Armor",
    "Primeval Armor",
    "Asuran Armor",
    "Norn Armor",
    "Silver Eagle Armor",
    "Monument Armor",
    "Obsidian Armor",
    "Granite Citadel Elite Armor",
    "Granite Citadel Exclusive Armor",
    "Granite Citadel Ascended Armor",
    "Marhan's Grotto Elite Armor",
    "Marhan's Grotto Exclusive Armor",
    "Marhan's Grotto Ascended Armor",
];

/// `FellowshipDetail`, the companions (1414–1443).
pub const COMPANIONS: [&str; 30] = [
    "Zenmai",
    "Norgu",
    "Goren",
    "Zhed Shadowhoof",
    "General Morgahn",
    "Margrid The Sly",
    "Tahlkora",
    "Razah",
    "Master Of Whispers",
    "Koss",
    "Dunkoro",
    "Melonni",
    "Acolyte Jin",
    "Acolyte Sousuke",
    "Vekk",
    "Livia",
    "Hayda",
    "Ogden Stonehealer",
    "Pyre Fierceshot",
    "Jora",
    "Kahmu",
    "Xandra",
    "Anton",
    "Gwen",
    "Animal Companion",
    "Black Moa",
    "Imperial Phoenix",
    "Black Widow Spider",
    "Olias",
    "MOX",
];

/// Each of [`COMPANIONS`]' hero number (`crate::party::hero_name_ids`); 0 for
/// a pet, whose Hall name is not in the client's strings.
const COMPANION_HEROES: [usize; 30] = [
    13, 1, 2, 10, 11, 12, 3, 15, 4, 6, 7, 9, 5, 8, 26, 21, 22, 27, 19, 18, 23, 25, 20, 24, 0, 0, 0,
    0, 14, 16,
];

/// `HonorDetail`, the titles (1447–1501); `None`: GWToolbox's unused bit
/// (the character-based Survivor title).
pub const TITLES: [Option<&str>; 54] = [
    Some("Eternal Champion"),
    Some("Eternal Commander"),
    Some("Eternal Skillz"),
    Some("Eternal Gladiator"),
    Some("Eternal Hero"),
    Some("Eternal Lightbringer"),
    Some("Eternal Bookah"),
    Some("Eternal Delver"),
    Some("Eternal Slayer"),
    Some("Eternal Ebon Vanguard Agent"),
    Some("Eternal Defender of Ascalon"),
    Some("Eternal Tyrian Cartographer"),
    Some("Eternal Guardian of Tyria"),
    Some("Eternal Protector of Tyria"),
    Some("Eternal Tyrian Skill Hunter"),
    Some("Eternal Tyrian Vanquisher"),
    Some("Eternal Canthan Cartographer"),
    Some("Eternal Guardian of Cantha"),
    Some("Eternal Protector of Cantha"),
    Some("Eternal Canthan Skill Hunter"),
    Some("Eternal Canthan Vanquisher"),
    Some("Eternal Savior of the Kurzicks"),
    Some("Eternal Savior of the Luxons"),
    Some("Eternal Elonian Cartographer"),
    Some("Eternal Guardian of Elona"),
    Some("Eternal Protector of Elona"),
    Some("Eternal Elonian Skill Hunter"),
    Some("Eternal Elonian Vanquisher"),
    Some("Eternal Ale Hound"),
    Some("Eternal Party Animal"),
    Some("Eternal Master of the North"),
    Some("Eternal Legendary Cartographer"),
    Some("Eternal Legendary Guardian"),
    Some("Eternal Legendary Skill Hunter"),
    Some("Eternal Legendary Vanquisher"),
    Some("Eternal Fortune"),
    Some("Eternal Sweet Tooth"),
    Some("Eternal Spearmarshal"),
    Some("Eternal Survivor"),
    None,
    Some("Eternal Treasure Hunter"),
    Some("Eternal Misfortune"),
    Some("Eternal Source of Wisdom"),
    Some("Eternal Hero of Tyria"),
    Some("Eternal Hero of Cantha"),
    Some("Eternal Hero of Elona"),
    Some("Eternal Conqueror of Sorrow's Furnace"),
    Some("Eternal Conqueror of The Deep"),
    Some("Eternal Conqueror of Urgoz's Warren"),
    Some("Eternal Conqueror of The Fissure of Woe"),
    Some("Eternal Conqueror of The Underworld"),
    Some("Eternal Conqueror of The Domain of Anguish"),
    Some("Eternal Zaishen Supporter"),
    Some("Eternal Codex Disciple"),
];

/// `ValorDetail`, the weapons (GWToolbox names them by their coded names;
/// the enum's words here).
pub const WEAPONS: [&str; 33] = [
    "Destroyer Axe",
    "Destroyer Bow",
    "Destroyer Daggers",
    "Destroyer Focus",
    "Destroyer Maul",
    "Destroyer Scepter",
    "Destroyer Scythe",
    "Destroyer Shield",
    "Destroyer Spear",
    "Destroyer Staff",
    "Destroyer Sword",
    "Tormented Axe",
    "Tormented Bow",
    "Tormented Daggers",
    "Tormented Focus",
    "Tormented Maul",
    "Tormented Scepter",
    "Tormented Scythe",
    "Tormented Shield",
    "Tormented Spear",
    "Tormented Staff",
    "Tormented Sword",
    "Oppressor Axe",
    "Oppressor Bow",
    "Oppressor Daggers",
    "Oppressor Focus",
    "Oppressor Maul",
    "Oppressor Scepter",
    "Oppressor Scythe",
    "Oppressor Shield",
    "Oppressor Spear",
    "Oppressor Staff",
    "Oppressor Sword",
];

/// Where the Tormented weapons start in [`WEAPONS`]; the others' plain names
/// are not in the client's strings.
const TORMENTED: usize = 11;
/// The Tormented weapons' client string ids, in [`WEAPONS`]' order.
const TORMENTED_NAMES: [u32; 11] = [
    67095, 67097, 67100, 67101, 67104, 67105, 67111, 67107, 67109, 67106, 67103,
];

/// `DevotionDetail`'s four rarities.
pub const DEVOTION_RARITIES: usize = 4;

/// The points of the met conditions in `parts` (`(met, points)`).
fn tally(parts: &[(bool, u32)]) -> u32 {
    parts.iter().filter(|&&(met, _)| met).map(|&(_, p)| p).sum()
}

/// The five monuments, in the window's order (`DrawHallOfMonuments`).
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub enum Monument {
    /// Minipets (`devotion`).
    Devotion,
    /// Weapons (`valor`).
    Valor,
    /// Armor (`resilience`).
    Resilience,
    /// Heroes and pets (`fellowship`).
    Fellowship,
    /// Titles (`honor`).
    Honor,
}

impl Monument {
    /// In the window's order.
    pub const ALL: [Self; 5] = [
        Self::Devotion,
        Self::Valor,
        Self::Resilience,
        Self::Fellowship,
        Self::Honor,
    ];

    /// `<Monument>Points::TotalAvailable`.
    #[must_use]
    pub const fn total_points(self) -> u32 {
        match self {
            Self::Honor => 18,
            _ => 8,
        }
    }

    /// The monument's English name (GWToolbox's headers).
    #[must_use]
    pub const fn name(self) -> &'static str {
        match self {
            Self::Devotion => "Devotion",
            Self::Valor => "Valor",
            Self::Resilience => "Resilience",
            Self::Fellowship => "Fellowship",
            Self::Honor => "Honor",
        }
    }

    /// The client string with its name; `None` for the two that have none,
    /// shown as [`Self::name`].
    #[must_use]
    pub const fn name_id(self) -> Option<u32> {
        match self {
            Self::Devotion => Some(56215),
            Self::Valor => Some(56220),
            Self::Resilience => Some(55062),
            Self::Fellowship | Self::Honor => None,
        }
    }

    /// The client string id of [`Self::entries`]' name `index`, where the
    /// client has one.
    #[must_use]
    pub fn entry_id(self, index: usize) -> Option<u32> {
        match self {
            Self::Valor => TORMENTED_NAMES.get(index.checked_sub(TORMENTED)?).copied(),
            Self::Fellowship => {
                let hero = *COMPANION_HEROES.get(index)?;
                crate::party::hero_name_ids()
                    .get(hero)
                    .copied()
                    .filter(|_| hero != 0)
            }
            Self::Devotion | Self::Resilience | Self::Honor => None,
        }
    }

    /// Its entries' names, in bit order (`None`: a bit not listed);
    /// Devotion lists no entries (its minipets are not decoded in Eden).
    #[must_use]
    pub fn entries(self) -> Vec<Option<&'static str>> {
        match self {
            Self::Devotion => Vec::new(),
            Self::Valor => WEAPONS.iter().map(|&n| Some(n)).collect(),
            Self::Resilience => ARMOR.iter().map(|&n| Some(n)).collect(),
            Self::Fellowship => COMPANIONS.iter().map(|&n| Some(n)).collect(),
            Self::Honor => TITLES.to_vec(),
        }
    }
}

/// A decoded code (`HallOfMonumentsAchievements`' details).
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Hom {
    /// The code read (`hom_code`).
    pub code: String,
    /// `resilience_detail`.
    pub resilience: Vec<bool>,
    /// `fellowship_detail`.
    pub fellowship: Vec<bool>,
    /// `honor_detail`.
    pub honor: Vec<bool>,
    /// `valor_detail`.
    pub valor: Vec<bool>,
    /// `devotion_detail`: minipets dedicated per rarity.
    pub devotion: [u32; DEVOTION_RARITIES],
}

/// `_Base64ToValue`.
fn base64_value(c: u8) -> Option<u8> {
    match c {
        b'A'..=b'Z' => c.checked_sub(b'A'),
        b'a'..=b'z' => c.checked_sub(b'a')?.checked_add(26),
        b'0'..=b'9' => c.checked_sub(b'0')?.checked_add(52),
        b'+' => Some(62),
        b'/' => Some(63),
        _ => None,
    }
}

/// `UcWords` + `EscapeUrl` of `name`, and the page's URL.
#[must_use]
pub fn hom_url(name: &str) -> String {
    let mut words = String::with_capacity(name.len());
    let mut next_upper = true;
    for c in name.chars() {
        if c.is_whitespace() {
            next_upper = true;
            words.push(c);
        } else if next_upper && c.is_alphabetic() {
            words.extend(c.to_uppercase());
            next_upper = false;
        } else {
            words.extend(c.to_lowercase());
        }
    }
    let mut escaped = String::with_capacity(words.len());
    for b in words.bytes() {
        if b.is_ascii_alphanumeric() || matches!(b, b'-' | b'_' | b'.' | b'~') {
            escaped.push(char::from(b));
        } else {
            let _ = std::fmt::Write::write_fmt(&mut escaped, format_args!("%{b:02X}"));
        }
    }
    format!("https://{HOM_HOST}/character/{escaped}")
}

/// The first non-empty `legacy_bits":"<code>"` value in `page`.
#[must_use]
pub fn legacy_bits(page: &str) -> Option<&str> {
    const KEY: &str = r#"legacy_bits":""#;
    let mut rest = page;
    while let Some(at) = rest.find(KEY) {
        let after = rest.get(at.saturating_add(KEY.len())..)?;
        let end = after.find('"')?;
        if end > 0 {
            return after.get(..end).filter(|c| c.len() <= MAX_CODE);
        }
        rest = after;
    }
    None
}

/// `DecodeHomCode`: `None` for a character outside base64.
#[must_use]
pub fn decode(code: &str) -> Option<Hom> {
    let mut bits = Vec::with_capacity(code.len().saturating_mul(6));
    for c in code.bytes() {
        let v = base64_value(c)?;
        bits.extend((0..6).map(|i| (v >> i) & 1 == 1));
    }
    let flags = |from: usize, n: usize| -> Vec<bool> {
        (from..from.saturating_add(n))
            .map(|i| bits.get(i).copied().unwrap_or(false))
            .collect()
    };
    let mut devotion = [0_u32; DEVOTION_RARITIES];
    for (r, slot) in devotion.iter_mut().enumerate() {
        let from = r.saturating_mul(7).saturating_add(192);
        *slot = (0..7)
            .filter(|&b| bits.get(from.saturating_add(b)).copied().unwrap_or(false))
            .map(|b| 1 << b)
            .sum();
    }
    Some(Hom {
        code: code.to_owned(),
        resilience: flags(0, ARMOR.len()),
        fellowship: flags(32, COMPANIONS.len()),
        honor: flags(64, TITLES.len()),
        valor: flags(128, WEAPONS.len()),
        devotion,
    })
}

impl Hom {
    /// Whether entry `i` of `m` is dedicated (Devotion: none listed).
    #[must_use]
    pub fn done(&self, m: Monument, i: usize) -> bool {
        let list = match m {
            Monument::Devotion => return false,
            Monument::Valor => &self.valor,
            Monument::Resilience => &self.resilience,
            Monument::Fellowship => &self.fellowship,
            Monument::Honor => &self.honor,
        };
        list.get(i).copied().unwrap_or(false)
    }

    /// The points gained at `m` (`<monument>_points_total`): each met
    /// condition's points, summed.
    #[must_use]
    pub fn points(&self, m: Monument) -> u32 {
        let count = |v: &[bool]| u32::try_from(v.iter().filter(|&&d| d).count()).unwrap_or(0);
        match m {
            Monument::Resilience => {
                let n = count(&self.resilience);
                let has = |i: usize| self.resilience.get(i).copied().unwrap_or(false);
                tally(&[
                    (n >= 1, 1),
                    (n >= 3, 1),
                    (n >= 5, 2),
                    (n >= 7, 1),
                    (has(2) || has(3), 1),
                    (has(7), 1),
                    (has(13), 1),
                ])
            }
            Monument::Fellowship => {
                let n = count(&self.fellowship);
                let has = |i: usize| self.fellowship.get(i).copied().unwrap_or(false);
                let pet = has(24) || has(25) || has(26) || has(27);
                let rare = has(25) || has(26) || has(27);
                let hero = self
                    .fellowship
                    .iter()
                    .enumerate()
                    .any(|(i, &d)| d && !(24..=27).contains(&i));
                tally(&[
                    (hero, 1),
                    (pet, 1),
                    (rare, 1),
                    (n >= 5, 2),
                    (n >= 10, 1),
                    (n >= 20, 1),
                    (n >= 30, 1),
                ])
            }
            Monument::Honor => {
                let n = count(&self.honor);
                let has = |i: usize| self.honor.get(i).copied().unwrap_or(false);
                // Eternal Champion, Commander, Gladiator, Hero, Zaishen
                // Supporter, Codex Disciple.
                let pvp = [0, 1, 3, 4, 52, 53].into_iter().any(has);
                tally(&[
                    (true, 3),
                    (n >= 1, 2),
                    (pvp, 3),
                    (n >= 5, 3),
                    (n >= 10, 1),
                    (n >= 15, 1),
                    (n >= 20, 1),
                    (n >= 25, 1),
                    (n >= 30, 1),
                    (n >= 35, 1),
                    (n >= 40, 1),
                ])
            }
            Monument::Valor => {
                let n = count(&self.valor);
                let any = |r: std::ops::RangeInclusive<usize>| {
                    r.into_iter()
                        .any(|i| self.valor.get(i).copied().unwrap_or(false))
                };
                tally(&[
                    (n >= 1, 1),
                    (n >= 5, 1),
                    (n >= 11, 2),
                    (n >= 15, 1),
                    (any(0..=10), 1),
                    (any(11..=21), 1),
                    (any(22..=32), 1),
                ])
            }
            Monument::Devotion => {
                let n: u32 = self.devotion.iter().sum();
                let any = self.devotion.iter().any(|&d| d > 0);
                tally(&[
                    (any, 1),
                    (self.devotion[2] > 0, 1),
                    (self.devotion[3] > 0, 1),
                    (any && n >= 20, 2),
                    (any && n >= 30, 1),
                    (any && n >= 40, 1),
                    (any && n >= 50, 1),
                ])
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// `bits` (least significant first, 6 a character) as GWToolbox's code.
    fn encode(bits: &[bool]) -> String {
        const TABLE: &[u8] = b"ABCDEFGHIJKLMNOPQRSTUVWXYZabcdefghijklmnopqrstuvwxyz0123456789+/";
        bits.chunks(6)
            .map(|c| {
                let v: usize = c
                    .iter()
                    .enumerate()
                    .map(|(i, &b)| usize::from(b) << i)
                    .sum();
                char::from(TABLE[v])
            })
            .collect()
    }

    /// A written page of GWToolbox's expected shape
    /// (**Assumed**) gives its code; the code's bits land on the right
    /// monuments and points; the URL is `UcWords` + escaped. **Fails if** an
    /// offset, a bit order or a point rule is wrong.
    #[test]
    fn a_hom_page_decodes_to_its_monuments() {
        let mut bits = vec![false; 222];
        for i in [2, 7, 13] {
            bits[i] = true; // Kurzick, Vabbian, Obsidian armor
        }
        bits[32 + 25] = true; // Black Moa
        bits[64] = true; // Eternal Champion
        bits[128] = true; // Destroyer Axe
        bits[192 + 7 * 3] = true; // one unique minipet
        let code = encode(&bits);
        let page = format!(r#"{{"x":{{"legacy_bits":""}},"y":{{"legacy_bits":"{code}"}}}}"#);
        let found = legacy_bits(&page).expect("a code");
        assert_eq!(found, code, "the first non-empty value");
        let hom = decode(found).expect("base64");
        assert!(hom.done(Monument::Resilience, 2) && hom.done(Monument::Resilience, 13));
        assert!(!hom.done(Monument::Resilience, 0));
        assert!(hom.done(Monument::Fellowship, 25));
        assert!(hom.done(Monument::Honor, 0));
        assert!(hom.done(Monument::Valor, 0));
        assert_eq!(hom.devotion, [0, 0, 0, 1]);
        // 3 sets: any + three + Kurzick/Luxon + Vabbian + Obsidian = 5.
        assert_eq!(hom.points(Monument::Resilience), 5);
        // A rare pet: any pet + rare pet = 2.
        assert_eq!(hom.points(Monument::Fellowship), 2);
        // Linked 3 + any 2 + a PvP statue 3 = 8.
        assert_eq!(hom.points(Monument::Honor), 8);
        // Any weapon + a Destroyer weapon = 2.
        assert_eq!(hom.points(Monument::Valor), 2);
        // Any minipet + a unique one = 2.
        assert_eq!(hom.points(Monument::Devotion), 2);
        assert_eq!(decode("ab!"), None);
        assert_eq!(
            hom_url("mia STONE"),
            "https://hom.guildwars2.com/character/Mia%20Stone"
        );
        assert_eq!(Monument::Honor.entries().len(), TITLES.len());
    }
}
