//! The info panel's district list: the entry text the closed list shows.
//!
//! | Rule |
//! |---|
//! | The panel starts the list at district 0 of the preferred district type of `m` |
//! | The preferred district type: pref 4 territory, pref 3 language; a territory past 6 falls back to the current, then the home territory; a language past 10, or not an outpost language of the territory, falls back to the mission's language, then the territory's outpost language for it; a type `0x13` zone goes international (`-2`) when the home territory may travel there |
//! | A territory's outpost language for `(t, l)`: Europe (2) maps `l < 11` through its table; every other territory answers 0 |
//! | The list's first entry: `0x10a3f` with `%str1%` = the region and language, `%str2%` = `0x10a3b`; district `n` entries use `0x10a3d` (`%num1%` = n) |
//! | Region and language: `-2` → `0x10a44` alone; `0` → `0x10a41`, `2` → `0x10a43`, each with the chosen language; `1`, `3`, `4` → `0x10a42` with language 1, 6, 8; `5`, `6` → `0x10a42` with 7; the pair is `0x10a40` (`%str1%` region, `%str2%` the language's name) |
//! | A language's name: a table of 18 entries, the "no string" id past it |
//!
//! **The open list**:
//! [`populate`], [`Entry`], [`find`],
//! [`all_exact`] here; the district counts in [`counts`]; the control's
//! state machine in [`shortcuts`]; the "other district" dialog's lists in
//! [`dialog`].
//!
//! | Rule |
//! |---|
//! | An entry's user value: `territory << 24 \| language << 16 \| type << 12 \| district` (signed bytes) |
//! | The entries, in order: the origin's region-language (type 0); districts `1..=n` (type 3), `n` = the counted districts of the origin's language (at least 1; 1 without a record); the origin's district when past `n`; the selection when it differs; the origin territory's other outpost languages that are English or the permanent language (type 0); unless [`all_exact`]: the home territory's preferred region (from international) or international (type 0), then `0x10a45` (type 2, the dialog) |
//! | [`all_exact`]: a type `0x13` zone the home territory may take international; else no travelable territory (order 0, 2, 1, 4, 3, 6, 5, −2) has an outpost language other than the origin's pair |
//! | [`find`]: last to first, by type; type 0/1 match territory + language, 3 also the district, 2 matches any |
//! | Travel `(home, t)`: home `< 7`; `−2` unless home is 5 or 6; else both `< 7` in one group (0–4 one group, 5 and 6 each their own) |
//! | A territory's outpost languages: Europe 0, 2, 3, 4, 5, 9, 10; else 0 |
//!
//! **Play's request** ([`play_district`]): from character select it takes [`preferred_district`]
//! when the home territory may travel to `t`, else `{-3, -1}`; a mission handed in (on character
//! create) is `{-3, -1}` too; `-3` is sent as the current territory. Prefs 3/4 are the account
//! blob's (`AtoC 22`; written by the client in an outpost: pref 3 the mission's language, pref 4
//! the current territory); home and current are the login `AtoC 17`'s territory.
//!
//! **OURS:** the world map's panel still seeds territory 0
//! ([`EDEN_DISTRICT`]). Assumed: the closed list shows the first entry for
//! district 0.

pub mod counts;
pub mod dialog;
pub mod shortcuts;

use crate::ui_strings::StringKey;

/// Territory -2, international.
pub const INTERNATIONAL: i32 = -2;
/// The list's first-entry template (`%str1%` region, `%str2%` the rest).
pub const ENTRY: u32 = 0x10a3f;
/// The first entry's `%str2%`.
pub const ENTRY_ANY: u32 = 0x10a3b;
/// The region-and-language pair (`%str1%`, `%str2%`).
pub const REGION_LANGUAGE: u32 = 0x10a40;
/// International.
pub const REGION_INTERNATIONAL: u32 = 0x10a44;
/// Territory 0's region.
pub const REGION_0: u32 = 0x10a41;
/// Territories 1 and 3–6's region.
pub const REGION_1: u32 = 0x10a42;
/// Territory 2's region.
pub const REGION_2: u32 = 0x10a43;

/// Each district language's name string, by language; `None`: the language
/// has no name.
const LANGUAGE_NAMES: [Option<u32>; 18] = [
    Some(0xa03),
    Some(0xa04),
    Some(0xa05),
    Some(0xa06),
    Some(0xa07),
    Some(0xa08),
    Some(0xa09),
    Some(0xa0a),
    Some(0xe1c3),
    Some(0xac93),
    Some(0xe59d),
    None,
    None,
    None,
    None,
    None,
    None,
    Some(0xa0c),
];

/// A district entry's `%str2%`: the "District %num1%" tail.
pub const DISTRICT_N: u32 = 0x10a3d;
/// The type-2 entry: the "other district" entry's string.
pub const OTHER: u32 = 0x10a45;

/// A language's name: the "no string" id ([`crate::ui_strings::NO_STRING`]) past the
/// table and for its empty entries.
#[must_use]
pub fn language_name(language: u32) -> u32 {
    usize::try_from(language)
        .ok()
        .and_then(|i| LANGUAGE_NAMES.get(i).copied().flatten())
        .unwrap_or(crate::ui_strings::NO_STRING)
}

/// The `(region, language)` pair, or the
/// region alone for international; `None` where the client refuses.
#[must_use]
pub fn region_language(territory: i32, language: u32) -> Option<(u32, Option<u32>)> {
    let (region, language) = match territory {
        INTERNATIONAL => return Some((REGION_INTERNATIONAL, None)),
        0 => (REGION_0, language),
        2 => (REGION_2, language),
        1 => (REGION_1, 1),
        3 => (REGION_1, 6),
        4 => (REGION_1, 8),
        5 | 6 => (REGION_1, 7),
        _ => return None,
    };
    Some((region, Some(language_name(language))))
}

/// The closed list's text for `{territory, language}` and district 0: the
/// first entry. International has no pair template: its `%str1%` is the
/// region string alone, which a [`StringKey::Nested`] carries.
#[must_use]
pub fn first_entry(territory: i32, language: u32) -> Option<StringKey> {
    match region_language(territory, language)? {
        (region, None) => StringKey::nested(ENTRY, &[region, ENTRY_ANY]),
        (region, Some(name)) => Some(StringKey::NestedPair {
            id: ENTRY,
            inner: REGION_LANGUAGE,
            inner_strs: [region, name],
            tail: ENTRY_ANY,
        }),
    }
}

/// Eden's preferred district (module docs, OURS): territory 0, language 0.
pub const EDEN_DISTRICT: (i32, u32) = (0, 0);

/// The territories travel takes (`< 7`).
pub const TERRITORIES: i32 = 7;
/// The languages a count record holds.
pub const LANGUAGES: usize = 11;
/// Travel's groups by home territory.
const TRAVEL_GROUP: [u32; 7] = [0, 0, 0, 0, 0, 6, 7];
/// Europe's outpost languages.
pub const EUROPE_LANGUAGES: [u32; 7] = [0, 2, 3, 4, 5, 9, 10];
/// Every other territory's.
const OTHER_LANGUAGES: [u32; 1] = [0];
/// Europe.
pub const EUROPE: i32 = 2;
/// The territories [`populate`] and [`all_exact`]
/// walk, in order.
const WALK_ORDER: [i32; 8] = [0, 2, 1, 4, 3, 6, 5, INTERNATIONAL];
/// The kind of a zone whose list stops at the exact entries ([`all_exact`]).
pub const KIND_INTERNATIONAL: u32 = 0x13;

/// Whether `home` may travel to `to`.
#[must_use]
pub fn can_travel(home: i32, to: i32) -> bool {
    let group = |t: i32| usize::try_from(t).ok().and_then(|i| TRAVEL_GROUP.get(i));
    let Some(home_group) = group(home) else {
        return false;
    };
    if to == INTERNATIONAL {
        return !matches!(home, 5 | 6);
    }
    group(to).is_some_and(|g| g == home_group)
}

/// A territory's outpost languages.
#[must_use]
pub fn outpost_languages(territory: i32) -> &'static [u32] {
    if territory == EUROPE {
        &EUROPE_LANGUAGES
    } else {
        &OTHER_LANGUAGES
    }
}

/// A territory's outpost language for `(t, l)`: Europe
/// keeps its own languages, everything else is 0.
#[must_use]
pub fn outpost_language(territory: i32, language: u32) -> u32 {
    if territory == EUROPE && EUROPE_LANGUAGES.contains(&language) {
        language
    } else {
        0
    }
}

/// The preferred district type's inputs besides the mission.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct PreferredInputs {
    /// Pref 4 (`options::value::DISTRICT_LAST_TERRITORY`), the
    /// stored word.
    pub pref_territory: u32,
    /// Pref 3 (`options::value::DISTRICT_LAST_LANGUAGE`).
    pub pref_language: u32,
    /// The current territory.
    pub current: i32,
    /// The home territory.
    pub home: i32,
    /// The mission's language.
    pub mission_language: u32,
    /// The mission's kind, when the tables know it.
    pub kind: Option<u32>,
}

/// The preferred district type of `m`: pref 4's
/// territory, past 6 (signed) the current one, past 6 again the home one;
/// pref 3's language unless it is not one of the territory's outpost
/// languages, then the territory's outpost language for the mission's
/// language; a kind-`0x13` zone international when the home
/// territory may travel there.
#[must_use]
pub fn preferred_district(inputs: PreferredInputs) -> (i32, u32) {
    let mut territory = inputs.pref_territory.cast_signed();
    if territory >= TERRITORIES {
        territory = inputs.current;
        if territory >= TERRITORIES {
            territory = inputs.home;
        }
    }
    // `language > 10 || outpost_language(t, language) != language`: an
    // outpost language of `t` is always `< 11`, so the second test is both.
    let mut language = inputs.pref_language;
    if outpost_language(territory, language) != language {
        language = outpost_language(territory, inputs.mission_language);
    }
    if inputs.kind == Some(KIND_INTERNATIONAL) && can_travel(inputs.home, INTERNATIONAL) {
        territory = INTERNATIONAL;
        language = outpost_language(INTERNATIONAL, language);
    }
    (territory, language)
}

/// The mission's territory "the current one"; the current territory replaces it before the request
/// is built.
pub const TERRITORY_CURRENT: i32 = -3;
/// The mission's language "any", sent as is.
pub const LANGUAGE_ANY: i32 = -1;

/// `CtoA 41`'s `{territory, language}` for a Play: from character select (`preferred` `Some`),
/// [`preferred_district`]'s pair when the home territory may travel to its territory; otherwise —
/// and for a mission handed in, as character create hands the new character's map (`None`) —
/// `{`[`TERRITORY_CURRENT`]`, `[`LANGUAGE_ANY`]`}`, i.e. the current territory and `-1`.
#[must_use]
pub fn play_district(preferred: Option<PreferredInputs>, current: i32) -> (i32, i32) {
    let travel = preferred.and_then(|inputs| {
        let (territory, language) = preferred_district(inputs);
        can_travel(inputs.home, territory).then(|| (territory, language.cast_signed()))
    });
    let (territory, language) = travel.unwrap_or((TERRITORY_CURRENT, LANGUAGE_ANY));
    let territory = if territory == TERRITORY_CURRENT {
        current
    } else {
        territory
    };
    (territory, language)
}

/// A district selector value: `{mission, territory, language, district}`
/// (district 0 = any).
#[derive(Clone, Copy, Debug, PartialEq, Eq, Default)]
pub struct District {
    /// The mission.
    pub mission: u32,
    /// The territory (−2 international).
    pub territory: i32,
    /// The language.
    pub language: u32,
    /// The district number; 0 = any.
    pub district: u32,
}

/// The drop list's entry types.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum EntryKind {
    /// 0: a region and language, any district.
    RegionLanguage,
    /// 1: a region and language through the dialog ([`populate`] never adds one).
    DialogRegion,
    /// 2: the dialog ([`OTHER`]).
    Other,
    /// 3: one district of a region and language.
    District,
}

impl EntryKind {
    /// The value's type nibble.
    #[must_use]
    pub const fn code(self) -> u32 {
        match self {
            Self::RegionLanguage => 0,
            Self::DialogRegion => 1,
            Self::Other => 2,
            Self::District => 3,
        }
    }

    /// The nibble's kind; `None` where the client refuses.
    #[must_use]
    pub const fn from_code(code: u32) -> Option<Self> {
        match code {
            0 => Some(Self::RegionLanguage),
            1 => Some(Self::DialogRegion),
            2 => Some(Self::Other),
            3 => Some(Self::District),
            _ => None,
        }
    }
}

/// One drop list entry and its user value's fields.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Entry {
    /// The type.
    pub kind: EntryKind,
    /// The territory (7 on the type-2 entry).
    pub territory: i32,
    /// The language (`0x12` on the type-2 entry).
    pub language: u32,
    /// The district (type 3), else 0.
    pub district: u32,
}

/// The type-2 entry's territory (no territory).
pub const NO_TERRITORY: i32 = 7;
/// The type-2 entry's language (no language).
pub const NO_LANGUAGE: u32 = 0x12;
/// The value's district bits.
const DISTRICT_BITS: u32 = 0xfff;

impl Entry {
    /// A region-language entry.
    #[must_use]
    pub const fn region(territory: i32, language: u32) -> Self {
        Self {
            kind: EntryKind::RegionLanguage,
            territory,
            language,
            district: 0,
        }
    }

    /// A district entry.
    #[must_use]
    pub const fn district(territory: i32, language: u32, district: u32) -> Self {
        Self {
            kind: EntryKind::District,
            territory,
            language,
            district,
        }
    }

    /// The dialog's entry (value `0x07122000`).
    #[must_use]
    pub const fn other() -> Self {
        Self {
            kind: EntryKind::Other,
            territory: NO_TERRITORY,
            language: NO_LANGUAGE,
            district: 0,
        }
    }

    /// The user value the drop list stores.
    #[must_use]
    pub fn value(self) -> u32 {
        let byte = |v: i32| u32::from_le_bytes(v.to_le_bytes()) & 0xff;
        (byte(self.territory) << 24)
            | ((self.language & 0xff) << 16)
            | (self.kind.code() << 12)
            | (self.district & DISTRICT_BITS)
    }

    /// The entry's text, as [`populate`] encodes it.
    #[must_use]
    pub fn key(self) -> Option<StringKey> {
        match self.kind {
            EntryKind::Other => Some(StringKey::Id(OTHER)),
            EntryKind::District => {
                let (region, name) = region_language(self.territory, self.language)?;
                Some(StringKey::DistrictEntry {
                    id: ENTRY,
                    region,
                    pair: name.map(|name| [REGION_LANGUAGE, name]),
                    tail: DISTRICT_N,
                    num: Some(self.district),
                })
            }
            EntryKind::RegionLanguage | EntryKind::DialogRegion => {
                first_entry(self.territory, self.language)
            }
        }
    }

    /// [`find`]'s match.
    fn matches(self, kind: EntryKind, territory: i32, language: u32, district: u32) -> bool {
        if self.kind != kind {
            return false;
        }
        match kind {
            EntryKind::Other => true,
            EntryKind::RegionLanguage | EntryKind::DialogRegion => {
                self.territory == territory && self.language == language
            }
            EntryKind::District => {
                self.territory == territory
                    && self.language == language
                    && self.district & DISTRICT_BITS == district
            }
        }
    }
}

/// The last entry matching `(kind, territory, language, district)`: the
/// select's lookup.
#[must_use]
pub fn find(
    entries: &[Entry],
    kind: EntryKind,
    territory: i32,
    language: u32,
    district: u32,
) -> Option<usize> {
    entries
        .iter()
        .rposition(|e| e.matches(kind, territory, language, district))
}

/// The entry a district selects: type 3 for a district, else type 0.
#[must_use]
pub fn find_district(entries: &[Entry], d: &District) -> Option<usize> {
    let kind = if d.district == 0 {
        EntryKind::RegionLanguage
    } else {
        EntryKind::District
    };
    find(entries, kind, d.territory, d.language, d.district)
}

/// What the list reads besides its own state.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct ListContext {
    /// The home territory.
    pub home: i32,
    /// The current territory (the dialog's first region).
    pub current: i32,
    /// The permanent language.
    pub permanent_language: u32,
    /// The origin mission's kind, when the tables know it.
    pub origin_kind: Option<u32>,
}

/// Whether every district is listed as an exact entry.
#[must_use]
pub fn all_exact(origin: &District, ctx: &ListContext) -> bool {
    if ctx.origin_kind == Some(KIND_INTERNATIONAL) && can_travel(ctx.home, INTERNATIONAL) {
        return true;
    }
    WALK_ORDER.iter().all(|&t| {
        !can_travel(ctx.home, t)
            || outpost_languages(t)
                .iter()
                .all(|&l| origin.territory == t && origin.language == l)
    })
}

/// The district count [`populate`] lists for `(m, t, l)`: 1 without a
/// record, else the record's count raised to 1.
#[must_use]
pub fn listed_count(counts: &counts::DistrictCounts, now_ms: u64, d: &District) -> u32 {
    if counts.status(d.mission, d.territory, now_ms) == counts::CountStatus::None {
        1
    } else {
        counts
            .count(d.mission, d.territory, d.language)
            .unwrap_or(0)
            .max(1)
    }
}

/// The drop list's entries for `origin` (and the shown `selection`), in
/// order. See the module docs.
#[must_use]
pub fn populate(
    origin: &District,
    selection: Option<&District>,
    counts: &counts::DistrictCounts,
    now_ms: u64,
    ctx: &ListContext,
) -> Vec<Entry> {
    let (t, l) = (origin.territory, origin.language);
    let mut out = vec![Entry::region(t, l)];
    let n = listed_count(counts, now_ms, origin);
    out.extend((1..=n).map(|d| Entry::district(t, l, d)));
    if n < origin.district {
        out.push(Entry::district(t, l, origin.district));
    }
    if let Some(s) = selection
        && (s.territory != t
            || s.language != l
            || (n < s.district && s.district != origin.district))
    {
        out.push(if s.district == 0 {
            Entry::region(s.territory, s.language)
        } else {
            Entry::district(s.territory, s.language, s.district)
        });
    }
    for &lang in outpost_languages(t) {
        if lang != l && (lang == 0 || lang == ctx.permanent_language) {
            out.push(Entry::region(t, lang));
        }
    }
    if all_exact(origin, ctx) {
        return out;
    }
    if t == INTERNATIONAL {
        out.push(Entry::region(
            ctx.home,
            outpost_language(ctx.home, ctx.permanent_language),
        ));
    } else if can_travel(ctx.home, INTERNATIONAL) {
        out.push(Entry::region(
            INTERNATIONAL,
            outpost_language(INTERNATIONAL, 0),
        ));
    }
    out.push(Entry::other());
    out
}

/// The district that travel and the parent notify send: 0 where a
/// record exists and counts no district for the language, else as chosen.
#[must_use]
pub fn travel_district(counts: &counts::DistrictCounts, now_ms: u64, d: &District) -> District {
    let none = counts.status(d.mission, d.territory, now_ms) != counts::CountStatus::None
        && counts
            .count(d.mission, d.territory, d.language)
            .unwrap_or(0)
            == 0;
    District {
        district: if none { 0 } else { d.district },
        ..*d
    }
}
