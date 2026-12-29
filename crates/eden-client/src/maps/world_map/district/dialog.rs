//! The "other district" dialog, opened by the list's type-2 entry: three drop
//! lists — region, language, district — and OK / Cancel.
//!
//! | Rule |
//! |---|
//! | Region codes: territory 0 → 0, 6 → 1, 5 → 2, 1/3/4 → 3, 2 → 4, −2 → 5; names 0 `0x10a41`, 1–3 `0x10a42`, 4 `0x10a43`, 5 `0x10a44` |
//! | Regions: the codes of the travelable territories (and 5 when international is), listed in the order 0, 4, 3, 1, 2, 5; the previous choice is kept, else the current territory's |
//! | Languages: the outpost languages of the region's travelable territories, Asia's mapped (1 → 1, 3 → 6, 4 → 8, 5/6 → 7), in ascending order, text the language's name; international lists its one; the previous choice is kept, else the first |
//! | The language list shows except for international |
//! | Districts: "any" (`0x10a3b`, 0), then 1..=n (`0x10a3d`), n as the list's; the asked district when past n; the previous choice kept, else "any" |
//! | The choice: region → territory (3 by language: 1 → 1, 6 → 3, 8 → 4), language the territory's outpost language for `(t, l)`, district the value |
//! | A list is enabled while not waiting and it has two or more entries |
//! | Opening the district list asks for counts as the shortcuts list does |

use super::counts::{CountStatus, DistrictCounts};
use super::{
    District, ENTRY_ANY, INTERNATIONAL, ListContext, REGION_0, REGION_1, REGION_2,
    REGION_INTERNATIONAL, TERRITORIES, can_travel, language_name, outpost_language,
    outpost_languages,
};

/// The international region code.
pub const REGION_CODE_INTERNATIONAL: u32 = 5;
/// The regions' list order.
const REGION_ORDER: [u32; 6] = [0, 4, 3, 1, 2, REGION_CODE_INTERNATIONAL];

/// A territory's region code; `None` where it asserts.
#[must_use]
pub const fn region_of(territory: i32) -> Option<u32> {
    match territory {
        0 => Some(0),
        1 | 3 | 4 => Some(3),
        2 => Some(4),
        5 => Some(2),
        6 => Some(1),
        INTERNATIONAL => Some(REGION_CODE_INTERNATIONAL),
        _ => None,
    }
}

/// A region code's name.
#[must_use]
pub const fn region_name(region: u32) -> Option<u32> {
    match region {
        0 => Some(REGION_0),
        1..=3 => Some(REGION_1),
        4 => Some(REGION_2),
        REGION_CODE_INTERNATIONAL => Some(REGION_INTERNATIONAL),
        _ => None,
    }
}

/// The language the region-and-language text and the dialog use for a
/// territory: Asia's fixed, else as given.
#[must_use]
pub const fn shown_language(territory: i32, language: u32) -> u32 {
    match territory {
        1 => 1,
        3 => 6,
        4 => 8,
        5 | 6 => 7,
        _ => language,
    }
}

/// The region list's codes, in order.
#[must_use]
pub fn regions(home: i32) -> Vec<u32> {
    let mut bits = 0u32;
    for t in 0..TERRITORIES {
        if can_travel(home, t)
            && let Some(code) = region_of(t)
        {
            bits |= 1 << code;
        }
    }
    if can_travel(home, INTERNATIONAL) {
        bits |= 1 << REGION_CODE_INTERNATIONAL;
    }
    REGION_ORDER
        .into_iter()
        .filter(|&r| bits & (1 << r) != 0)
        .collect()
}

/// The language list's languages for `region`, in order.
#[must_use]
pub fn languages(region: u32, home: i32) -> Vec<u32> {
    if region == REGION_CODE_INTERNATIONAL {
        return outpost_languages(INTERNATIONAL)
            .iter()
            .take(1)
            .copied()
            .collect();
    }
    let mut bits = 0u32;
    for t in (0..TERRITORIES).rev() {
        if region_of(t) == Some(region) && can_travel(home, t) {
            for &l in outpost_languages(t) {
                bits |= 1u32.checked_shl(shown_language(t, l)).unwrap_or(0);
            }
        }
    }
    (0..u32::BITS).filter(|&l| bits & (1 << l) != 0).collect()
}

/// The chosen district's territory for a region and a language; `None`
/// for none (7).
#[must_use]
pub const fn territory_of(region: u32, language: u32) -> Option<i32> {
    match region {
        0 => Some(0),
        1 => Some(6),
        2 => Some(5),
        3 => match language {
            1 => Some(1),
            6 => Some(3),
            8 => Some(4),
            _ => None,
        },
        4 => Some(2),
        REGION_CODE_INTERNATIONAL => Some(INTERNATIONAL),
        _ => None,
    }
}

/// The district list's count for the dialog's `(m, t, l)` (as the
/// shortcuts list's).
fn instance_count(counts: &DistrictCounts, now_ms: u64, d: &District) -> u32 {
    super::listed_count(counts, now_ms, d)
}

/// The dialog's state.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Dialog {
    /// The mission.
    pub mission: u32,
    /// Region codes and the chosen one.
    pub regions: Vec<u32>,
    /// The chosen region's index.
    pub region: Option<usize>,
    /// Languages and the chosen one.
    pub languages: Vec<u32>,
    /// The chosen language's index.
    pub language: Option<usize>,
    /// Districts (0 = any) and the chosen one.
    pub instances: Vec<u32>,
    /// The chosen district's index.
    pub instance: Option<usize>,
    /// Waiting for counts.
    pub waiting: bool,
}

/// Whether the district list may open now, or asks for counts first.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum OpenOutcome {
    /// Repopulated: open it.
    Open,
    /// Counts were asked (the update request): wait, then open.
    Wait {
        /// The mission.
        mission: u32,
        /// The territory.
        territory: i32,
    },
}

impl Dialog {
    /// The chosen value of `list` at `index`.
    fn chosen(list: &[u32], index: Option<usize>) -> Option<u32> {
        index.and_then(|i| list.get(i)).copied()
    }

    /// The chosen district; `None` while no region or language is chosen.
    #[must_use]
    pub fn selected(&self) -> Option<District> {
        let region = Self::chosen(&self.regions, self.region)?;
        let lang = Self::chosen(&self.languages, self.language)?;
        let territory = territory_of(region, lang)?;
        Some(District {
            mission: self.mission,
            territory,
            language: outpost_language(territory, lang),
            district: Self::chosen(&self.instances, self.instance).unwrap_or(0),
        })
    }

    fn populate_regions(&mut self, ctx: &ListContext) {
        let previous = Self::chosen(&self.regions, self.region);
        self.regions = regions(ctx.home);
        let want = previous.or_else(|| region_of(ctx.current));
        self.region = want.and_then(|w| self.regions.iter().rposition(|&r| r == w));
    }

    fn populate_languages(&mut self, ctx: &ListContext) {
        let previous = Self::chosen(&self.languages, self.language);
        let Some(region) = Self::chosen(&self.regions, self.region) else {
            self.languages.clear();
            self.language = None;
            return;
        };
        self.languages = languages(region, ctx.home);
        self.language = previous
            .and_then(|p| self.languages.iter().rposition(|&l| l == p))
            .or_else(|| (!self.languages.is_empty()).then_some(0));
    }

    fn populate_instances(&mut self, ensure: u32, counts: &DistrictCounts, now_ms: u64) {
        let previous = Self::chosen(&self.instances, self.instance);
        self.instances = vec![0];
        let Some(d) = self.selected() else {
            self.instance = Some(0);
            return;
        };
        let n = instance_count(counts, now_ms, &d);
        self.instances.extend(1..=n);
        if n < ensure {
            self.instances.push(ensure);
        }
        self.instance = previous
            .and_then(|p| self.instances.iter().rposition(|&v| v == p))
            .or(Some(0));
    }

    /// The dialog shows `selection`.
    #[must_use]
    pub fn open(
        selection: &District,
        counts: &DistrictCounts,
        now_ms: u64,
        ctx: &ListContext,
    ) -> Self {
        let mut d = Self {
            mission: selection.mission,
            ..Self::default()
        };
        d.populate_regions(ctx);
        if let Some(code) = region_of(selection.territory) {
            d.region = d.regions.iter().rposition(|&r| r == code).or(d.region);
        }
        d.populate_languages(ctx);
        let lang = shown_language(selection.territory, selection.language);
        d.language = d.languages.iter().rposition(|&l| l == lang).or(d.language);
        d.instances.clear();
        d.instance = None;
        d.populate_instances(selection.district, counts, now_ms);
        d.instance = d
            .instances
            .iter()
            .rposition(|&v| v == selection.district)
            .or(d.instance);
        d
    }

    /// The region list's pick: languages and districts follow. Returns the selection to show.
    pub fn pick_region(
        &mut self,
        index: usize,
        counts: &DistrictCounts,
        now_ms: u64,
        ctx: &ListContext,
    ) -> Option<District> {
        if index < self.regions.len() {
            self.region = Some(index);
        }
        self.populate_languages(ctx);
        self.populate_instances(0, counts, now_ms);
        self.selected()
    }

    /// The language list's pick.
    pub fn pick_language(
        &mut self,
        index: usize,
        counts: &DistrictCounts,
        now_ms: u64,
    ) -> Option<District> {
        if index < self.languages.len() {
            self.language = Some(index);
        }
        self.populate_instances(0, counts, now_ms);
        self.selected()
    }

    /// The district list's pick.
    pub fn pick_instance(&mut self, index: usize) -> Option<District> {
        if index < self.instances.len() {
            self.instance = Some(index);
        }
        self.selected()
    }

    /// The district list asks to open.
    pub fn on_open(&mut self, counts: &mut DistrictCounts, now_ms: u64) -> OpenOutcome {
        let Some(d) = self.selected() else {
            return OpenOutcome::Open;
        };
        if counts.status(d.mission, d.territory, now_ms) == CountStatus::Current {
            self.populate_instances(0, counts, now_ms);
            return OpenOutcome::Open;
        }
        // The update request sends only when due; the wait is set either way.
        let _ = counts.request(d.mission, d.territory, now_ms);
        self.waiting = true;
        OpenOutcome::Wait {
            mission: d.mission,
            territory: d.territory,
        }
    }

    /// The counts arrived: `true` when the district list is to open now.
    pub fn on_counts(
        &mut self,
        mission: u32,
        territory: i32,
        counts: &DistrictCounts,
        now_ms: u64,
    ) -> bool {
        let Some(d) = self.selected() else {
            return false;
        };
        if self.mission != mission || d.territory != territory || !self.waiting {
            return false;
        }
        self.waiting = false;
        self.populate_instances(0, counts, now_ms);
        true
    }

    /// OURS: the counts will not come (`DistrictCounts::lapse`): the wait
    /// clears without opening the list; the next open asks again. `true`
    /// when it cleared.
    pub fn on_unanswered(
        &mut self,
        mission: u32,
        territory: i32,
        counts: &DistrictCounts,
        now_ms: u64,
    ) -> bool {
        self.on_counts(mission, territory, counts, now_ms)
    }

    /// Whether a list of `len` entries is enabled.
    #[must_use]
    pub const fn list_enabled(&self, len: usize) -> bool {
        !self.waiting && len > 1
    }

    /// Whether the language list shows (not for international).
    #[must_use]
    pub fn languages_shown(&self) -> bool {
        Self::chosen(&self.regions, self.region) != Some(REGION_CODE_INTERNATIONAL)
    }

    /// The district list's entries' texts: "any", then "District n".
    #[must_use]
    pub fn instance_keys(&self) -> Vec<crate::ui_strings::StringKey> {
        use crate::ui_strings::StringKey;
        self.instances
            .iter()
            .map(|&d| {
                if d == 0 {
                    StringKey::Id(ENTRY_ANY)
                } else {
                    StringKey::numbered(super::DISTRICT_N, &[d])
                        .unwrap_or(StringKey::Id(super::DISTRICT_N))
                }
            })
            .collect()
    }

    /// The language list's texts.
    #[must_use]
    pub fn language_keys(&self) -> Vec<u32> {
        self.languages.iter().map(|&l| language_name(l)).collect()
    }

    /// The region list's texts.
    #[must_use]
    pub fn region_keys(&self) -> Vec<u32> {
        self.regions
            .iter()
            .filter_map(|&r| region_name(r))
            .collect()
    }
}
