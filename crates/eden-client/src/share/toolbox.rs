//! `GWToolbox`'s own settings read as an import ([`ImportPlan`]): the same
//! window shows it, the same backup and undo cover it.
//!
//! - **Read** ([`folder`]): the settings folder's files, both the newer JSON
//!   ones (`modules/<module>.json`, `builds.json`, …) and the older `.ini`
//!   ones. A key the JSON has wins over the `.ini`'s, as `GWToolbox` reads
//!   them. Nothing is ever written there.
//! - **Taken** ([`Toolbox::plan`]): what the player changed. A setting still at
//!   `GWToolbox`'s default stays as it is in Eden, and so does everything of
//!   a module that is switched off there. [`table::ROWS`] names each setting's
//!   Eden option and how its value converts; [`SHOWN`] the widgets; the rest
//!   are Eden's lists and files ([`lists`]).
//! - **Never taken**: a password, a key or a token (no row names one), a
//!   character's or an account's own settings, and the switches that need one
//!   of those.
//!
//! **Parsing** (the files are the user's, so untrusted): the minimum valid
//! input is an empty folder (an empty plan); each file is read to its cap
//! ([`folder`]), JSON through the bounded reader ([`json`]); a file, a line or
//! a value that does not read is left out, never fatal; every value is brought
//! into its option's domain, every list into its own bounds
//! ([`crate::qol::lists::normalise`]).
//!
//! Source: the files, sections, keys and defaults transcribed from
//! `GWToolbox++` (`SettingsDoc.h`, `SettingsRegistry.cpp`, each module's
//! `Settings`; MIT).

pub mod folder;
mod ini;
mod lists;
mod table;
#[cfg(test)]
mod tests;

use std::collections::BTreeMap;

use self::ini::Ini;
use super::{ImportPlan, Mark, Part, PrefChange, ShareFile, pref_mark};
use crate::options::{Domain, EdenPref, OptionsPrefs, PrefId, spec};
use crate::qol::builds::json::{self, Value};
use crate::qol::lists::{ListId, Lists, Row as ListRow, defaults, normalise};
use crate::qol::widget_layout::{WidgetLayout, WidgetPlace};

/// How a value becomes Eden's.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum As {
    /// A check box.
    Switch,
    /// A check box that means the opposite here.
    Reversed,
    /// A number, rounded.
    Number,
    /// A number times this (a part of one kept as percent).
    Times(u16),
    /// A number plus this (a signed one kept unsigned).
    Plus(u16),
    /// The nearest of the option's own choices (a text size).
    Nearest,
    /// A colour.
    Colour,
}

/// One setting: `section` and `key` in the files, Eden's option, how it
/// converts, and `GWToolbox`'s default in Eden's units where it is not Eden's.
#[derive(Clone, Copy, Debug)]
struct Row {
    section: &'static str,
    key: &'static str,
    pref: EdenPref,
    how: As,
    theirs: Option<u32>,
}

/// Each widget's section and the option that shows it.
const SHOWN: [(&str, EdenPref); 19] = [
    ("Active Quest Info", EdenPref::ActiveQuestWidget),
    ("Alcohol", EdenPref::AlcoholWidget),
    ("Bonds", EdenPref::Bonds),
    ("Bounty Kill Tracker", EdenPref::BountyKillTracker),
    ("Clock", EdenPref::ClockWidget),
    ("Damage", EdenPref::DamageWindow),
    ("Distance", EdenPref::DistanceWidget),
    ("Effect Durations", EdenPref::EffectDurations),
    ("Exploitable Corpses", EdenPref::CorpseWidget),
    ("FPS", EdenPref::FpsWidget),
    ("Favor Overlay", EdenPref::FavorWidget),
    ("Gold", EdenPref::GoldWidget),
    ("Health", EdenPref::HealthWidget),
    ("Latency", EdenPref::LatencyWidget),
    ("Skill Monitor", EdenPref::SkillMonitorWidget),
    ("Skillbar", EdenPref::SkillRecharge),
    ("Timer", EdenPref::TimerWidget),
    ("Title Tracker", EdenPref::TitleTracker),
    ("Vanquish", EdenPref::VanquishWidget),
];

/// The widgets whose place is taken: the window's name in `GWToolbox`'s
/// layout, the widget's in Eden's ([`crate::qol::widget_layout`]).
pub const PLACES: [(&str, &str); 9] = [
    ("Alcohol", "EdenAlcohol"),
    ("Distance", "QolDistance"),
    ("Exploitable Corpses", "QolCorpses"),
    ("Favor Overlay", "EdenFavor"),
    ("Health", "QolHealth"),
    ("Latency", "LatencyWidget"),
    ("Timer", "TimerWidget"),
    ("Title Tracker", "EdenTitleTracker"),
    ("Vanquish", "VanquishWidget"),
];

/// The section of the modules' own switches (`modules_ini_section`).
const MODULES: &str = "Toolbox Modules";

/// `GWToolbox`'s settings as read.
#[derive(Clone, Debug, Default)]
pub struct Toolbox {
    /// By section, then key. An `.ini` value is a string here.
    sections: BTreeMap<String, BTreeMap<String, Value>>,
    /// Lists that are files of their own (words, alerts, build orders).
    lists: Vec<(ListId, Vec<ListRow>)>,
    /// The builds, hero builds and markers, as JSON.
    files: Vec<(ShareFile, String)>,
    /// The hotkeys as Eden's file has them, and how many did not read.
    hotkeys: Option<(String, usize)>,
    /// Each window's place in the layout file, device px.
    places: BTreeMap<String, WidgetPlace>,
}

impl Toolbox {
    /// The value of `key` in `section`.
    fn get(&self, section: &str, key: &str) -> Option<&Value> {
        self.sections.get(section)?.get(key)
    }

    /// Whether the module `section` is switched on (one the switches do not
    /// name always is).
    fn on(&self, section: &str) -> bool {
        self.get(MODULES, section).and_then(switch).unwrap_or(true)
    }

    /// Whether the widget `section` is shown; `None` when the files do not
    /// say.
    fn shown(&self, section: &str) -> Option<bool> {
        let visible = self.get(section, "visible").and_then(switch)?;
        Some(visible && self.on(section))
    }

    /// What Eden takes over: against its options (`live`), lists and widget
    /// layout file (`layout`) now.
    #[must_use]
    pub fn plan(&self, live: &OptionsPrefs, own: &Lists, layout: Option<&str>) -> ImportPlan {
        let mut plan = ImportPlan::default();
        for row in table::ROWS {
            if !self.on(row.section) {
                continue;
            }
            let id = PrefId::Eden(row.pref);
            let (Some(value), Some(spec)) = (self.get(row.section, row.key), spec(id)) else {
                continue;
            };
            let Some(new) = convert(row.how, value, spec.domain) else {
                continue;
            };
            if new != row.theirs.unwrap_or(spec.default) {
                change(&mut plan, live, id, new);
            }
        }
        for (section, pref) in SHOWN {
            if let Some(shown) = self.shown(section) {
                change(&mut plan, live, PrefId::Eden(pref), u32::from(shown));
            }
        }
        for (id, rows) in lists::from_sections(self)
            .into_iter()
            .chain(self.lists.iter().map(|(id, rows)| (*id, rows.clone())))
        {
            let rows = normalise(id, rows);
            if !rows.is_empty() && !same(id, &rows, &defaults(id)) && !same(id, &rows, own.get(id))
            {
                plan.lists.push((id, rows));
            }
        }
        plan.files.clone_from(&self.files);
        if let Some((text, unread)) = &self.hotkeys
            && self.on("Hotkeys")
        {
            plan.files.push((ShareFile::Hotkeys, text.clone()));
            plan.refused = plan.refused.saturating_add(*unread);
        }
        if let Some(text) = self.layout(layout.unwrap_or_default()) {
            plan.files.push((ShareFile::WidgetLayout, text));
        }
        plan
    }

    /// Eden's widget layout file with the shown widgets' places in it, when
    /// that changes one.
    fn layout(&self, now: &str) -> Option<String> {
        let mut out = WidgetLayout::parse(now);
        let mut changed = false;
        for (theirs, ours) in PLACES {
            if self.shown(theirs) == Some(true)
                && let Some(&place) = self.places.get(theirs)
            {
                changed |= out.put(ours, place);
            }
        }
        changed.then(|| out.to_text())
    }

    /// The `.ini`'s sections as values, those the JSON lacks.
    fn fill_from(&mut self, ini: &Ini) {
        for (section, keys) in ini.sections() {
            let into = self.sections.entry(section.to_owned()).or_default();
            for (key, value) in keys.all() {
                into.entry(key.clone())
                    .or_insert_with(|| Value::String(value.clone()));
            }
        }
    }
}

/// Whether `a` and `b` say the same: in any order where a list's order means
/// nothing (`GWToolbox` keeps those as sets).
fn same(id: ListId, a: &[ListRow], b: &[ListRow]) -> bool {
    let unordered = matches!(
        id,
        ListId::SpecialNpcs
            | ListId::DropsKeepYours
            | ListId::DropsKeepParty
            | ListId::DropsHideYours
            | ListId::DropsHideParty
    );
    if !unordered {
        return a == b;
    }
    let sorted = |rows: &[ListRow]| {
        let mut rows = rows.to_vec();
        rows.sort_unstable();
        rows
    };
    a.len() == b.len() && sorted(a) == sorted(b)
}

/// `id` becomes `new`, when that is a change and the option may come from
/// outside at all.
fn change(plan: &mut ImportPlan, live: &OptionsPrefs, id: PrefId, new: u32) {
    let (old, mark) = (live.get(id), pref_mark(id));
    if old != new && mark != Mark::No {
        plan.prefs.push(PrefChange {
            id,
            old,
            new,
            mark,
            part: Part::Options,
        });
    }
}

/// `value` in Eden's units, inside `domain`; `None` when it does not read.
fn convert(how: As, value: &Value, domain: Domain) -> Option<u32> {
    let whole = |v: f64| within(v.round(), domain);
    match how {
        As::Switch => switch(value).map(u32::from),
        As::Reversed => switch(value).map(|on| u32::from(!on)),
        As::Number => whole(number(value)?),
        As::Times(by) => whole(number(value)? * f64::from(by)),
        As::Plus(add) => whole(number(value)? + f64::from(add)),
        As::Nearest => {
            let Domain::Set(set) = domain else {
                return None;
            };
            let v = number(value)?;
            let off = |c: u32| (f64::from(c) - v).abs();
            // 0 is "not drawn", never the nearest of a small size.
            let zero = v <= 0.0 && set.contains(&0);
            set.iter()
                .copied()
                .filter(|&c| (c == 0) == zero)
                .min_by(|&a, &b| off(a).total_cmp(&off(b)))
        }
        As::Colour => colour(value),
    }
}

/// `v` as a value of `domain`: a range's nearer end for one outside it,
/// nothing for one its choices lack.
#[allow(
    clippy::cast_possible_truncation,
    clippy::cast_sign_loss,
    reason = "clamped to the u32 range first"
)]
fn within(v: f64, domain: Domain) -> Option<u32> {
    let (min, max) = match domain {
        Domain::Bool => (0, 1),
        Domain::Range(min, max) => (min, max),
        Domain::Set(_) => (0, u32::MAX),
    };
    if !v.is_finite() {
        return None;
    }
    let v = v.clamp(f64::from(min), f64::from(max)) as u32;
    match domain {
        Domain::Set(set) => set.contains(&v).then_some(v),
        Domain::Bool | Domain::Range(..) => Some(v),
    }
}

/// A check box: JSON's `true` / `false`, or the `.ini` library's reading of
/// a text (`t`, `y`, `1`, `on`: on; `f`, `n`, `0`, `off`: off).
fn switch(value: &Value) -> Option<bool> {
    match value {
        Value::Bool(b) => Some(*b),
        Value::String(s) => {
            let s = s.trim().to_ascii_lowercase();
            match s.as_bytes() {
                [b't' | b'y' | b'1', ..] | [b'o', b'n', ..] => Some(true),
                [b'f' | b'n' | b'0', ..] | [b'o', b'f', ..] => Some(false),
                _ => None,
            }
        }
        _ => None,
    }
}

/// A number, as JSON or as an `.ini`'s text (`0x` hexadecimal too).
fn number(value: &Value) -> Option<f64> {
    match value {
        Value::Number(n) => Some(*n),
        Value::String(s) => {
            let s = s.trim();
            match s.strip_prefix("0x").or_else(|| s.strip_prefix("0X")) {
                Some(hex) => u32::from_str_radix(hex, 16).ok().map(f64::from),
                None => s.parse().ok(),
            }
        }
        _ => None,
    }
    .filter(|n: &f64| n.is_finite())
}

/// A whole number of a list's cell; 0 when it does not read.
#[allow(clippy::cast_possible_truncation, reason = "clamped to 32 bits first")]
fn whole(value: Option<&Value>) -> i64 {
    value.and_then(number).map_or(0, |n| {
        n.round().clamp(f64::from(i32::MIN), f64::from(u32::MAX)) as i64
    })
}

/// A colour: `0xAARRGGBB` as text, or its number.
fn colour(value: &Value) -> Option<u32> {
    match value {
        Value::Number(_) => value.as_u32(),
        _ => within(number(value)?, Domain::Range(0, u32::MAX)),
    }
}
