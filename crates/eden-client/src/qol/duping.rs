//! GWToolbox's Duping window (`Windows/DupingWindow.cpp`,
//! `DupingWindow.h`, `e5189c58c`): in the Domain of Anguish, the Soul, Water
//! and Mind Tormentors near the observed agent — a count of each, and, below
//! each kind's health threshold, a row per tormentor with its health, its
//! regeneration pips, how often it cast Call to the Torment ("duped") and how
//! long ago.
//!
//! | here | `DupingWindow.cpp` |
//! |---|---|
//! | [`kind_of`] | `Draw`'s `switch (living->player_number)` 226–249 (GWCA `ModelID::DoA`) |
//! | [`max_hp`] | `GetAgentMaxHP` 36–54: the record's, else a tormentor's 840 (1080 in hard mode) |
//! | [`DupingTracker::update`] | `Draw` 199–273: outside the Domain of Anguish the lists clear; each living enemy tormentor within `range` is counted; at or under its kind's threshold it is kept, and a Call to the Torment cast more than 5 s after the last counts a dupe; those not seen go; each list sorted (`OrderDupeInfo` 69–82) |
//! | [`DupingTracker::hidden`] | the `hide_when_nothing` tests 189–192 and 275–284 |
//! | [`crate::qol::enemies::regen_pips`] | `GetHealthRegenPips` 56–66 and the column's `0 < pips < 11` |
//!
//! Nothing here sends; a row's click selects its agent (`ChangeTarget`).
//!
//! Source: behaviour transcribed from GWToolbox++ `DupingWindow.cpp`;
//! model, map and skill numbers from GWCA `Constants`.

use crate::eden_text::{EdenText, resolve_words, template};
use crate::ui_strings::Language;

/// GWCA `MapID::Domain_of_Anguish`; the client names map 474 "Gate of Anguish" (`client_ids`).
pub const DOMAIN_OF_ANGUISH: u32 = 474;
/// `SkillID::Call_to_the_Torment`.
pub const CALL_TO_THE_TORMENT: u32 = 1454;
/// A dupe counts again only this long after the last, ms.
pub const DUPE_GAP_MS: u64 = 5000;
/// `range`'s default (`1600.f`) and its drag bound.
pub const RANGE_DEFAULT: u32 = 1600;
/// See [`RANGE_DEFAULT`].
pub const RANGE_MAX: u32 = 5000;
/// The thresholds' defaults, percent: souls `0.6`, waters `0.5`, minds `0`.
pub const THRESHOLD_DEFAULTS: [u32; 3] = [60, 50, 0];
/// A tormentor's max health when the record has none (normal, hard mode).
pub const TORMENTOR_MAX_HP: [u32; 2] = [840, 1080];
/// `OrderDupeInfo`'s health above which the pips order.
const PIPS_ORDER_HP: f32 = 0.35;

/// A tormentor kind, in the window's order.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Kind {
    /// Soul Tormentor (and its Veil kin).
    Soul,
    /// Water Tormentor.
    Water,
    /// Mind Tormentor.
    Mind,
}

impl Kind {
    /// The three, in the window's order.
    pub const ALL: [Self; 3] = [Self::Soul, Self::Water, Self::Mind];

    /// Its index in [`Self::ALL`].
    #[must_use]
    pub const fn index(self) -> usize {
        match self {
            Self::Soul => 0,
            Self::Water => 1,
            Self::Mind => 2,
        }
    }

    /// Its section label and counter word.
    #[must_use]
    pub const fn label(self) -> EdenText {
        match self {
            Self::Soul => EdenText::DupingSouls,
            Self::Water => EdenText::DupingWaters,
            Self::Mind => EdenText::DupingMinds,
        }
    }
}

/// The kind of NPC model `model` (`player_number`), if a tormentor.
#[must_use]
pub const fn kind_of(model: u32) -> Option<Kind> {
    match model {
        5256 | 5232 => Some(Kind::Soul),
        5257 | 5233 => Some(Kind::Water),
        5255 | 5231 => Some(Kind::Mind),
        _ => None,
    }
}

/// `GetAgentMaxHP`: `known` when not 0, else a tormentor's.
#[must_use]
pub fn max_hp(model: u32, known: u32, hard_mode: bool) -> u32 {
    if known != 0 {
        return known;
    }
    if kind_of(model).is_some() {
        let [normal, hard] = TORMENTOR_MAX_HP;
        if hard_mode { hard } else { normal }
    } else {
        0
    }
}

/// The window's settings (`DupingWindow::Settings`).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct DupingPrefs {
    /// The window is shown.
    pub shown: bool,
    /// `hide_when_nothing` (on).
    pub hide_when_nothing: bool,
    /// `range`, game units.
    pub range: u32,
    /// `show_souls_counter`, `show_waters_counter`, `show_minds_counter`.
    pub counters: [bool; 3],
    /// `souls_threshhold`, `waters_threshhold`, `minds_threshhold`, percent.
    pub thresholds: [u32; 3],
}

impl Default for DupingPrefs {
    fn default() -> Self {
        Self {
            shown: false,
            hide_when_nothing: true,
            range: RANGE_DEFAULT,
            counters: [true; 3],
            thresholds: THRESHOLD_DEFAULTS,
        }
    }
}

/// One agent as this frame sees it.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Seen {
    /// The agent.
    pub agent: u32,
    /// Its NPC model (`player_number`).
    pub model: u32,
    /// `allegiance == Enemy`.
    pub enemy: bool,
    /// `GetIsAlive`.
    pub alive: bool,
    /// `hp`, a fraction.
    pub hp: f32,
    /// Its regeneration pips (0 none).
    pub pips: u32,
    /// The skill it is casting, if any.
    pub casting: Option<u32>,
    /// Its squared distance from the observed agent.
    pub distance_sq: f32,
}

/// One kept tormentor (`DupeInfo`), with this frame's health and pips.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Dupe {
    /// The agent.
    pub agent: u32,
    /// When it last duped, ms on the caller's clock.
    pub last_duped: Option<u64>,
    /// How often it duped.
    pub count: u32,
    /// Its health fraction.
    pub hp: f32,
    /// Its regeneration pips.
    pub pips: u32,
}

/// `souls`, `waters`, `minds` and this frame's counts.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct DupingTracker {
    lists: [Vec<Dupe>; 3],
    counts: [u32; 3],
}

/// `OrderDupeInfo`: both above 35 % health: more pips first; else more
/// health first.
fn order(a: &Dupe, b: &Dupe) -> std::cmp::Ordering {
    if a.hp > PIPS_ORDER_HP && b.hp > PIPS_ORDER_HP {
        b.pips.cmp(&a.pips)
    } else {
        b.hp.total_cmp(&a.hp)
    }
}

impl DupingTracker {
    /// `Draw`'s data pass at `now_ms`; `seen` is `None` without an observed
    /// agent.
    pub fn update(
        &mut self,
        now_ms: u64,
        in_doa: bool,
        seen: Option<&[Seen]>,
        prefs: &DupingPrefs,
    ) {
        self.counts = [0; 3];
        if !in_doa {
            self.lists = Default::default();
            return;
        }
        let Some(seen) = seen else {
            return;
        };
        #[allow(clippy::cast_precision_loss, reason = "a range in game units")]
        let range = prefs.range as f32;
        let mut kept: [Vec<u32>; 3] = Default::default();
        for s in seen {
            if !s.enemy || !s.alive || s.distance_sq > range * range {
                continue;
            }
            let Some(kind) = kind_of(s.model) else {
                continue;
            };
            let i = kind.index();
            let (Some(count), Some(&percent), Some(kept), Some(list)) = (
                self.counts.get_mut(i),
                prefs.thresholds.get(i),
                kept.get_mut(i),
                self.lists.get_mut(i),
            ) else {
                continue;
            };
            *count = count.saturating_add(1);
            #[allow(clippy::cast_precision_loss, reason = "a percent")]
            let threshold = percent.min(100) as f32 / 100.0;
            if s.hp > threshold {
                continue;
            }
            kept.push(s.agent);
            let at = if let Some(at) = list.iter().position(|d| d.agent == s.agent) {
                at
            } else {
                list.push(Dupe {
                    agent: s.agent,
                    last_duped: None,
                    count: 0,
                    hp: s.hp,
                    pips: s.pips,
                });
                list.len().saturating_sub(1)
            };
            if let Some(d) = list.get_mut(at) {
                d.hp = s.hp;
                d.pips = s.pips;
                // `TIMER_DIFF(last_duped) > 5000` (0 at the start: any time).
                if s.casting == Some(CALL_TO_THE_TORMENT)
                    && d.last_duped
                        .is_none_or(|t| now_ms.saturating_sub(t) > DUPE_GAP_MS)
                {
                    d.last_duped = Some(now_ms);
                    d.count = d.count.saturating_add(1);
                }
            }
        }
        for (list, kept) in self.lists.iter_mut().zip(&kept) {
            list.retain(|d| kept.contains(&d.agent));
            list.sort_by(order);
        }
    }

    /// `kind`'s rows, in order.
    #[must_use]
    pub fn rows(&self, kind: Kind) -> &[Dupe] {
        self.lists.get(kind.index()).map_or(&[], Vec::as_slice)
    }

    /// This frame's tormentors in range, by kind.
    #[must_use]
    pub const fn counts(&self) -> [u32; 3] {
        self.counts
    }

    /// `hide_when_nothing`: outside the Domain of Anguish, or nothing
    /// counted (with its counter shown) and no row.
    #[must_use]
    pub fn hidden(&self, prefs: &DupingPrefs, in_doa: bool) -> bool {
        if !prefs.hide_when_nothing {
            return false;
        }
        if !in_doa {
            return true;
        }
        Kind::ALL.iter().all(|&k| {
            let i = k.index();
            let counted =
                prefs.counters.get(i) == Some(&true) && self.counts.get(i).is_some_and(|&n| n > 0);
            !counted && self.lists.get(i).is_none_or(Vec::is_empty)
        })
    }
}

/// The counters' line: `"{n} Souls"` … for each shown counter, in `language`.
#[must_use]
pub fn counters_line(prefs: &DupingPrefs, counts: [u32; 3], language: Language) -> Option<String> {
    let parts: Vec<String> = Kind::ALL
        .iter()
        .filter(|k| prefs.counters.get(k.index()) == Some(&true))
        .map(|k| {
            let count = counts.get(k.index()).copied().unwrap_or(0);
            let words = [template(k.label(), language), ""];
            resolve_words(EdenText::DupingCounter, [count], words, language)
        })
        .collect();
    (!parts.is_empty()).then(|| parts.join("    "))
}

/// The last-duped column: `m:ss` since, `-` before one.
#[must_use]
pub fn since_text(d: &Dupe, now_ms: u64) -> String {
    match d.last_duped {
        Some(at) => {
            let seconds = now_ms.saturating_sub(at).checked_div(1000).unwrap_or(0);
            format!(
                "{}:{:02}",
                seconds.checked_div(60).unwrap_or(0),
                seconds.checked_rem(60).unwrap_or(0)
            )
        }
        None => "-".to_owned(),
    }
}

/// The last-duped column is highlighted for 5 s (`ARGB(205, 102, 153, 230)`).
#[must_use]
pub fn recent(d: &Dupe, now_ms: u64) -> bool {
    d.last_duped
        .is_some_and(|at| now_ms.saturating_sub(at) < DUPE_GAP_MS)
}

#[cfg(test)]
mod tests;
