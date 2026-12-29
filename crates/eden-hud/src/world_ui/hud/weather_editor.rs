//! GWToolbox's weather settings window
//! (`eden_ui::game::weather_window`) on the world UI, over the weather
//! document (`eden_client::weather::doc`, `eden_world::map_weather`).
//!
//! - **The window** follows `EdenWeatherWindow` (hidden by default); its close
//!   box turns the switch off.
//! - **The document**: read from `weather.json` when the window opens; each
//!   edit goes to the map's weather ([`WeatherEditorHost::take_edited`], the
//!   weather's inputs), which applies the Options rows over it and saves it.
//! - **The paired rows**: an edit of a condition's "Enabled" or of a climate
//!   entry that has an Options row writes that row too,
//!   so the rows and the document agree.
//! - **Not clamped while typed**: the window shows what was typed; the map's
//!   copy takes `OnSettingsLoaded`'s clamps.
//!
//! Eden-original glue; the fields are GWToolbox's `WeatherCondition`
//! (`WeatherModule.cpp` d67747b9b 62-88, 1411-1497).

use eden_client::eden_text::EdenText;
use eden_client::options::{EdenPref, PrefId};
use eden_client::weather::climate::{CLIMATES, ClimateEntry, ClimateProfile};
use eden_client::weather::condition::{Condition, FloorDecal, Precip, default_conditions};
use eden_client::weather::{
    CHANCE_ROWS, Climate, FOG, OTHER_CONDITIONS, SANDSTORM, WeatherPrefs, climate_row,
};
use eden_ui::game::weather_window::{
    EditorAction, EditorView, EntryRow, FieldRow, Kind, Value, WeatherEditor,
};
use eden_ui::game::{Notify, Tree};

use super::super::WorldUi;

/// "Type" (1416).
const TYPES: &[EdenText] = &[EdenText::WeatherEditorRain, EdenText::WeatherEditorSnow];
/// "Floor decal" (1442), with Eden's "Automatic" first (`kDecalAuto`).
const DECALS: &[EdenText] = &[
    EdenText::WeatherEditorDecalAuto,
    EdenText::WeatherEditorDecalNone,
    EdenText::WeatherEditorDecalSplash,
    EdenText::WeatherEditorDecalSettle,
];
/// GWToolbox's new entry's chance ("Add condition", `{front().name, 0.3f}`).
const NEW_WEIGHT: f32 = 0.3;

/// The fields in the window's order: label and control.
const FIELDS: [(EdenText, Kind); 29] = [
    (EdenText::WeatherEditorEnabled, Kind::Check),
    (EdenText::WeatherEditorName, Kind::Text),
    (EdenText::WeatherEditorType, Kind::Pick(TYPES)),
    (EdenText::WeatherEditorDensity, Kind::Text),
    (EdenText::WeatherEditorRange, Kind::Text),
    (EdenText::WeatherEditorHeight, Kind::Text),
    (EdenText::WeatherEditorDropSize, Kind::Text),
    (EdenText::WeatherEditorFallSpeed, Kind::Text),
    (EdenText::WeatherEditorWindTilt, Kind::Text),
    (EdenText::WeatherEditorWindCamera, Kind::Check),
    (EdenText::WeatherEditorCentreCamera, Kind::Check),
    (EdenText::WeatherEditorDrift, Kind::Text),
    (EdenText::WeatherEditorFloorDecal, Kind::Pick(DECALS)),
    (EdenText::WeatherEditorDecalChance, Kind::Text),
    (EdenText::WeatherEditorTint, Kind::Colour),
    (EdenText::WeatherEditorOvercast, Kind::Text),
    (EdenText::WeatherEditorOvercastTint, Kind::Colour),
    (EdenText::WeatherEditorCloudCover, Kind::Check),
    (EdenText::WeatherEditorCloudBase, Kind::Text),
    (EdenText::WeatherEditorCloudTop, Kind::Text),
    (EdenText::WeatherEditorCloudRadius, Kind::Text),
    (EdenText::WeatherEditorCloudDensity, Kind::Text),
    (EdenText::WeatherEditorCloudSize, Kind::Text),
    (EdenText::WeatherEditorCloudSpeed, Kind::Text),
    (EdenText::WeatherEditorCloudTint, Kind::Colour),
    (EdenText::WeatherEditorSounds, Kind::Text),
    (EdenText::WeatherEditorSoundMin, Kind::Text),
    (EdenText::WeatherEditorSoundMax, Kind::Text),
    (EdenText::WeatherEditorSound3d, Kind::Check),
];

/// The window, its document and the actions since the last frame.
#[derive(Debug, Default)]
pub(crate) struct WeatherEditorHost {
    window: Option<WeatherEditor>,
    /// The document as edited (read when the window opens).
    doc: Option<WeatherPrefs>,
    selected: usize,
    climate: usize,
    /// The rows' "follow map" and forced climate, this frame.
    follow: bool,
    /// The "hide the map's own rain and snow" row, this frame.
    hide_map_own: bool,
    forced: Option<Climate>,
    actions: Vec<EditorAction>,
    /// The edited lists, for the map's weather.
    edited: Option<(Vec<Condition>, Vec<ClimateProfile>)>,
    /// The condition the map's weather shows, by name (fed each frame).
    showing: Option<String>,
    /// A ticked or unticked `active` box: the condition's name and on, for
    /// the map's weather.
    activate: Option<(String, bool)>,
}

/// A float as the boxes show it.
fn num(f: f32) -> String {
    format!("{f}")
}

/// A share (0..=1) as the boxes show it, percent.
fn pct(f: f32) -> String {
    format!("{}", (f * 1000.0).round() / 10.0)
}

/// `c`'s field values, in [`FIELDS`]' order.
fn values(c: &Condition) -> [Value; 29] {
    let t = Value::Text;
    let decal = match c.floor_decal {
        None => 0,
        Some(FloorDecal::None) => 1,
        Some(FloorDecal::Splash) => 2,
        Some(FloorDecal::Settle) => 3,
    };
    let sounds = c
        .sounds
        .iter()
        .map(|s| format!("{s:X}"))
        .collect::<Vec<_>>()
        .join(" ");
    [
        Value::On(c.enabled),
        t(c.name.clone()),
        Value::Pick(usize::from(c.precip == Precip::Snow)),
        t(c.density.to_string()),
        t(num(c.spread_radius)),
        t(num(c.column_height)),
        t(num(c.drop_size)),
        t(num(c.fall_speed)),
        t(num(c.wind_tilt)),
        Value::On(c.wind_camera_relative),
        Value::On(c.center_on_camera),
        t(c.drift.map_or_default(num)),
        Value::Pick(decal),
        t(pct(c.splash_chance)),
        Value::Colour(c.tint),
        t(pct(c.ambient)),
        Value::Colour(c.overcast_tint),
        Value::On(c.cloud.is_on()),
        t(num(c.cloud.base)),
        t(num(c.cloud.top)),
        t(num(c.cloud.radius)),
        t(c.cloud.density.to_string()),
        t(num(c.cloud.size)),
        t(num(c.cloud.speed)),
        Value::Colour(c.cloud.tint),
        t(sounds),
        t(num(c.sound_interval.0)),
        t(num(c.sound_interval.1)),
        Value::On(c.sound_3d),
    ]
}

fn parse_f32(text: &str) -> Option<f32> {
    text.trim().parse::<f32>().ok().filter(|f| f.is_finite())
}

fn parse_u8(text: &str) -> Option<u8> {
    text.trim().parse::<u8>().ok()
}

/// Field `k` of `c` set to `v` (a text that does not read changes
/// nothing); `true` when it changed.
#[allow(clippy::too_many_lines, reason = "one arm per field")]
#[allow(
    clippy::many_single_char_names,
    reason = "the condition, field, value and text"
)]
fn set(c: &mut Condition, k: usize, v: &Value) -> bool {
    let before = c.clone();
    let text = match v {
        Value::Text(t) => t.as_str(),
        _ => "",
    };
    let f = parse_f32(text);
    let share = f.map(|p| p / 100.0);
    // GWToolbox's `0xAARRGGBB` (the colour field's hex edit).
    let colour = u32::from_str_radix(
        text.trim()
            .trim_start_matches("0x")
            .trim_start_matches("0X"),
        16,
    )
    .ok();
    match (k, v) {
        (0, Value::On(on)) => c.enabled = *on,
        (1, Value::Text(t)) => c.name.clone_from(t),
        (2, Value::Pick(i)) => c.precip = if *i == 1 { Precip::Snow } else { Precip::Rain },
        (3, _) => c.density = parse_u8(text).unwrap_or(c.density),
        (4, _) => c.spread_radius = f.unwrap_or(c.spread_radius),
        (5, _) => c.column_height = f.unwrap_or(c.column_height),
        (6, _) => c.drop_size = f.unwrap_or(c.drop_size),
        (7, _) => c.fall_speed = f.unwrap_or(c.fall_speed),
        (8, _) => c.wind_tilt = f.unwrap_or(c.wind_tilt),
        (9, Value::On(on)) => c.wind_camera_relative = *on,
        (10, Value::On(on)) => c.center_on_camera = *on,
        (11, _) if text.trim().is_empty() => c.drift = None,
        (11, _) => c.drift = f.or(c.drift),
        (12, Value::Pick(i)) => {
            c.floor_decal = match i {
                1 => Some(FloorDecal::None),
                2 => Some(FloorDecal::Splash),
                3 => Some(FloorDecal::Settle),
                _ => None,
            };
        }
        (13, _) => c.splash_chance = share.unwrap_or(c.splash_chance),
        (14, _) => c.tint = colour.unwrap_or(c.tint),
        (15, _) => c.ambient = share.unwrap_or(c.ambient),
        (16, _) => c.overcast_tint = colour.unwrap_or(c.overcast_tint),
        // 1459-1462: on, a default fog band; off, top = base.
        (17, Value::On(true)) if !c.cloud.is_on() => {
            c.cloud.base = 0.0;
            c.cloud.top = 1000.0;
        }
        (17, Value::On(false)) => c.cloud.top = c.cloud.base,
        (18, _) => c.cloud.base = f.unwrap_or(c.cloud.base),
        (19, _) => c.cloud.top = f.unwrap_or(c.cloud.top),
        (20, _) => c.cloud.radius = f.unwrap_or(c.cloud.radius),
        (21, _) => c.cloud.density = parse_u8(text).unwrap_or(c.cloud.density),
        (22, _) => c.cloud.size = f.unwrap_or(c.cloud.size),
        (23, _) => c.cloud.speed = f.unwrap_or(c.cloud.speed),
        (24, _) => c.cloud.tint = colour.unwrap_or(c.cloud.tint),
        (25, _) => {
            let ids: Option<Vec<u32>> = text
                .split_whitespace()
                .map(|s| {
                    let s = s.trim_start_matches("0x").trim_start_matches("0X");
                    u32::from_str_radix(s, 16).ok()
                })
                .collect();
            if let Some(ids) = ids {
                c.sounds = ids;
            }
        }
        (26, _) => c.sound_interval.0 = f.unwrap_or(c.sound_interval.0),
        (27, _) => c.sound_interval.1 = f.unwrap_or(c.sound_interval.1),
        (28, Value::On(on)) => c.sound_3d = *on,
        _ => {}
    }
    *c != before
}

/// The pref of condition `name`'s "Enabled" row.
fn enabled_pref(name: &str) -> Option<EdenPref> {
    const OTHERS: [EdenPref; 5] = [
        EdenPref::WeatherHeavyRain,
        EdenPref::WeatherLightRain,
        EdenPref::WeatherSnow,
        EdenPref::WeatherAshfall,
        EdenPref::WeatherBlizzard,
    ];
    if name.eq_ignore_ascii_case(FOG) {
        return Some(EdenPref::WeatherFog);
    }
    if name.eq_ignore_ascii_case(SANDSTORM) {
        return Some(EdenPref::WeatherSandstorm);
    }
    let at = OTHER_CONDITIONS
        .iter()
        .position(|o| o.eq_ignore_ascii_case(name))?;
    OTHERS.get(at).copied()
}

/// The pref of a climate entry's chance row (`CHANCE_ROWS`' order).
fn chance_pref(profile: &ClimateProfile, name: &str) -> Option<EdenPref> {
    const PREFS: [EdenPref; 13] = [
        EdenPref::WeatherChanceTemperateLightRain,
        EdenPref::WeatherChanceTemperateHeavyRain,
        EdenPref::WeatherChanceTemperateFog,
        EdenPref::WeatherChanceTropicalHeavyRain,
        EdenPref::WeatherChanceTropicalLightRain,
        EdenPref::WeatherChanceTropicalFog,
        EdenPref::WeatherChanceAridLightRain,
        EdenPref::WeatherChanceDesertousLightRain,
        EdenPref::WeatherChanceDesertousSandstorm,
        EdenPref::WeatherChanceMountainousSnow,
        EdenPref::WeatherChanceMountainousBlizzard,
        EdenPref::WeatherChanceVolcanicAshfall,
        EdenPref::WeatherChanceVolcanicFog,
    ];
    let at = CHANCE_ROWS
        .iter()
        .position(|&(c, n, _)| c == profile.climate && n.eq_ignore_ascii_case(name))?;
    PREFS.get(at).copied()
}

impl WeatherEditorHost {
    /// A notify of the window's.
    pub(crate) fn on_notify(&mut self, tree: &mut Tree, n: Notify) -> bool {
        let Some(w) = self.window.as_mut() else {
            return false;
        };
        if !w.owns(tree, n) {
            return false;
        }
        if let Some(a) = w.notify(tree, n) {
            self.actions.push(a);
        }
        true
    }

    /// The condition the map's weather shows (`None`: clear).
    pub(crate) fn set_showing(&mut self, name: Option<String>) {
        self.showing = name;
    }

    /// The `active` box's ask, once, for the map's weather.
    pub(crate) fn take_activate(&mut self) -> Option<(String, bool)> {
        self.activate.take()
    }

    /// The edited lists, once, for the map's weather.
    pub(crate) fn take_edited(&mut self) -> Option<(Vec<Condition>, Vec<ClimateProfile>)> {
        self.edited.take()
    }

    fn view(&self) -> EditorView {
        let Some(doc) = self.doc.as_ref() else {
            return EditorView::default();
        };
        let fields = doc.conditions.get(self.selected).map_or_default(|c| {
            FIELDS
                .iter()
                .zip(values(c))
                .map(|(&(label, kind), value)| FieldRow { label, kind, value })
                .collect()
        });
        let profile = doc.climates.get(self.climate);
        let entries: Vec<EntryRow> = profile.map_or_default(|p| {
            p.entries
                .iter()
                .map(|e| EntryRow {
                    condition: doc
                        .conditions
                        .iter()
                        .position(|c| c.name == e.condition)
                        .unwrap_or(0),
                    chance: pct(e.weight),
                })
                .collect()
        });
        // 1586-1588: "Clear weather: %.1f%%", tenths.
        let sum: f32 = profile.map_or(0.0, |p| p.entries.iter().map(|e| e.weight.max(0.0)).sum());
        #[allow(
            clippy::cast_possible_truncation,
            clippy::cast_sign_loss,
            reason = "0..=1000 tenths"
        )]
        let clear = ((1.0 - sum).max(0.0) * 1000.0).round() as u32;
        let shown = doc.conditions.get(self.selected);
        EditorView {
            conditions: doc.conditions.iter().map(|c| c.name.clone()).collect(),
            selected: self.selected,
            // 1398-1399: the box, greyed while automatic weather (by map or
            // a forced climate) owns it or the condition is disabled.
            active: shown.is_some_and(|c| self.showing.as_deref() == Some(c.name.as_str())),
            active_enabled: !self.follow
                && self.forced.is_none()
                && shown.is_some_and(|c| c.enabled),
            fields,
            climates: doc
                .climates
                .iter()
                .map(|p| p.climate.name().to_owned())
                .collect(),
            climate: self.climate,
            follow: self.follow,
            hide_map_own: self.hide_map_own,
            forced: profile.is_some_and(|p| self.forced == Some(p.climate)),
            entries,
            clear,
            addable: CLIMATES
                .iter()
                .filter(|c| !doc.climates.iter().any(|p| p.climate == **c))
                .map(|c| c.name().to_owned())
                .collect(),
        }
    }

    /// One action on the document; the pref writes it asks; `true` when
    /// the document changed.
    #[allow(clippy::too_many_lines, reason = "one arm per action")]
    fn apply(&mut self, action: &EditorAction, prefs: &mut Vec<(EdenPref, u32)>) -> bool {
        let Some(doc) = self.doc.as_mut() else {
            return false;
        };
        let at = self.selected.min(doc.conditions.len().saturating_sub(1));
        match action {
            EditorAction::Closed => false,
            // 1399-1401: one condition at a time; the map's weather turns
            // the rest off.
            EditorAction::Active(on) => {
                if let Some(c) = doc.conditions.get(at) {
                    self.activate = Some((c.name.clone(), *on));
                    self.showing = on.then(|| c.name.clone());
                }
                false
            }
            EditorAction::HideMapOwn(on) => {
                prefs.push((EdenPref::WeatherHideMapOwn, u32::from(*on)));
                false
            }
            // 1538-1541: following the map clears the forced climate.
            EditorAction::Follow(on) => {
                prefs.push((EdenPref::WeatherAuto, u32::from(*on)));
                prefs.push((EdenPref::WeatherClimate, 0));
                false
            }
            // 1553-1555: forced, automatic weather on that climate; unticked,
            // automatic weather off.
            EditorAction::Force(on) => {
                let climate = doc.climates.get(self.climate).map(|p| p.climate);
                let forced = climate.filter(|_| *on);
                prefs.push((EdenPref::WeatherAuto, 0));
                prefs.push((EdenPref::WeatherClimate, climate_row(forced)));
                false
            }
            EditorAction::Select(i) => {
                self.selected = *i;
                false
            }
            EditorAction::Climate(i) => {
                self.climate = *i;
                false
            }
            EditorAction::AddCondition => {
                doc.conditions.push(Condition::default());
                self.selected = doc.conditions.len().saturating_sub(1);
                true
            }
            EditorAction::Duplicate => {
                let Some(mut copy) = doc.conditions.get(at).cloned() else {
                    return false;
                };
                copy.name.push_str(" copy");
                let to = at.saturating_add(1);
                doc.conditions.insert(to, copy);
                self.selected = to;
                true
            }
            EditorAction::Remove => {
                if at >= doc.conditions.len() {
                    return false;
                }
                // Climate entries name their condition: a removed one's go
                // with it (unless another condition bears the name).
                let gone = doc.conditions.remove(at).name;
                if !doc.conditions.iter().any(|c| c.name == gone) {
                    for p in &mut doc.climates {
                        p.entries.retain(|e| e.condition != gone);
                    }
                }
                doc.active = None;
                self.selected = at.min(doc.conditions.len().saturating_sub(1));
                true
            }
            EditorAction::Reset => {
                doc.conditions = default_conditions();
                doc.active = None;
                self.selected = 0;
                true
            }
            EditorAction::Field(k, v) => {
                // Climate entries name their condition: a rename carries
                // them along (unless another condition bears the old name).
                let shared = |doc: &WeatherPrefs, name: &str| {
                    doc.conditions
                        .iter()
                        .enumerate()
                        .any(|(i, c)| i != at && c.name == name)
                };
                let old = doc.conditions.get(at).map(|c| c.name.clone());
                let carry = old.as_deref().is_some_and(|o| !shared(doc, o));
                let Some(c) = doc.conditions.get_mut(at) else {
                    return false;
                };
                let changed = set(c, *k, v);
                if changed
                    && *k == 1
                    && carry
                    && let Some(old) = old
                {
                    let new = c.name.clone();
                    for e in doc.climates.iter_mut().flat_map(|p| p.entries.iter_mut()) {
                        if e.condition == old {
                            e.condition.clone_from(&new);
                        }
                    }
                }
                let Some(c) = doc.conditions.get(at) else {
                    return false;
                };
                if changed
                    && *k == 0
                    && let Some(p) = enabled_pref(&c.name)
                {
                    prefs.push((p, u32::from(c.enabled)));
                }
                changed
            }
            EditorAction::AddClimate(i) => {
                let missing: Vec<_> = CLIMATES
                    .iter()
                    .filter(|c| !doc.climates.iter().any(|p| p.climate == **c))
                    .copied()
                    .collect();
                let Some(&climate) = missing.get(*i) else {
                    return false;
                };
                doc.climates.push(ClimateProfile {
                    climate,
                    entries: Vec::new(),
                });
                self.climate = doc.climates.len().saturating_sub(1);
                true
            }
            EditorAction::RemoveClimate => {
                if self.climate >= doc.climates.len() {
                    return false;
                }
                doc.climates.remove(self.climate);
                self.climate = self.climate.min(doc.climates.len().saturating_sub(1));
                true
            }
            EditorAction::AddEntry => {
                let name = doc.conditions.first().map_or_default(|c| c.name.clone());
                let Some(p) = doc.climates.get_mut(self.climate) else {
                    return false;
                };
                p.entries.push(ClimateEntry {
                    condition: name,
                    weight: NEW_WEIGHT,
                });
                true
            }
            EditorAction::RemoveEntry(i) => {
                let Some(p) = doc.climates.get_mut(self.climate) else {
                    return false;
                };
                if *i >= p.entries.len() {
                    return false;
                }
                p.entries.remove(*i);
                true
            }
            EditorAction::EntryCondition(i, row) => {
                let Some(name) = doc.conditions.get(*row).map(|c| c.name.clone()) else {
                    return false;
                };
                let Some(e) = doc
                    .climates
                    .get_mut(self.climate)
                    .and_then(|p| p.entries.get_mut(*i))
                else {
                    return false;
                };
                e.condition = name;
                true
            }
            EditorAction::EntryChance(i, text) => {
                let Some(p) = doc.climates.get_mut(self.climate) else {
                    return false;
                };
                let Some(pct) = parse_f32(text) else {
                    return false;
                };
                let weight = (pct / 100.0).clamp(0.0, 1.0);
                let Some(e) = p.entries.get_mut(*i) else {
                    return false;
                };
                e.weight = weight;
                let name = e.condition.clone();
                if let Some(pref) = chance_pref(p, &name) {
                    #[allow(
                        clippy::cast_possible_truncation,
                        clippy::cast_sign_loss,
                        reason = "0..=1000 tenths"
                    )]
                    prefs.push((pref, (weight * 1000.0).round() as u32));
                }
                true
            }
        }
    }
}

/// The document as the window first shows it: `weather.json`, else
/// GWToolbox's defaults.
fn load() -> WeatherPrefs {
    let mut doc = WeatherPrefs::default();
    eden_mapdraw::weather_doc::load_document(&mut doc, &mut eden_base::saved_file::Held::default());
    doc
}

/// The shot pages' window: the defaults, Heavy Rain and Temperate shown;
/// `end`: scrolled to the climates, Temperate forced.
pub(crate) fn shot_window(tree: &mut Tree, end: bool) -> WeatherEditor {
    let host = WeatherEditorHost {
        doc: Some(WeatherPrefs::default()),
        forced: end.then_some(Climate::Temperate),
        ..WeatherEditorHost::default()
    };
    let w = WeatherEditor::open(tree, &host.view());
    if end {
        w.scroll_to_end(tree);
    }
    w
}

impl WorldUi {
    /// The conditions `/weather` turns on, for the chat's suggestions.
    pub(in crate::world_ui) fn suggested_conditions(
        &mut self,
    ) -> Vec<eden_client::qol::command_list::Value> {
        let rows = eden_mapdraw::weather_doc::rows(self.options.prefs());
        let doc = self.hud.weather_editor.doc.get_or_insert_with(load);
        doc.apply_rows(&rows);
        doc.values()
    }

    /// Each frame: the window by its switch, its actions applied, the
    /// paired rows written, the edited lists kept for the map's weather.
    pub(in crate::world_ui) fn weather_editor(&mut self, tree: &mut Tree) {
        let shown = self
            .options
            .prefs()
            .get(PrefId::Eden(EdenPref::WeatherWindow))
            != 0;
        let host = &mut self.hud.weather_editor;
        if !shown {
            if let Some(w) = host.window.take() {
                w.close(tree);
            }
            host.actions.clear();
            return;
        }
        // The Options rows over the document (an edit there shows here).
        let rows = eden_mapdraw::weather_doc::rows(self.options.prefs());
        host.doc.get_or_insert_with(load).apply_rows(&rows);
        host.follow = rows.auto_weather && rows.climate.is_none();
        host.forced = rows.climate;
        host.hide_map_own = rows.hide_map_own;
        let mut changed = false;
        let mut closed = false;
        let mut prefs = Vec::new();
        for action in std::mem::take(&mut host.actions) {
            closed |= action == EditorAction::Closed;
            changed |= host.apply(&action, &mut prefs);
        }
        if changed && let Some(doc) = host.doc.as_ref() {
            host.edited = Some((doc.conditions.clone(), doc.climates.clone()));
        }
        for (pref, v) in prefs {
            self.options.set_pref(PrefId::Eden(pref), v);
        }
        let host = &mut self.hud.weather_editor;
        if closed {
            if let Some(w) = host.window.take() {
                w.close(tree);
            }
            self.options
                .set_pref(PrefId::Eden(EdenPref::WeatherWindow), 0);
            return;
        }
        let view = host.view();
        match host.window.as_mut() {
            Some(w) => {
                // Cut to the screen again after
                // an interface size change.
                w.refit(tree);
                w.update(tree, &view);
            }
            None => host.window = Some(WeatherEditor::open(tree, &view)),
        }
    }
}

#[cfg(test)]
mod tests {
    #![allow(clippy::indexing_slicing, clippy::float_cmp, reason = "test fixtures")]

    use eden_client::options::EdenPref;
    use eden_client::weather::{Climate, WeatherPrefs, climate_row};
    use eden_ui::game::weather_window::{EditorAction as A, Value};

    use super::{FIELDS, WeatherEditorHost, values};

    fn host() -> WeatherEditorHost {
        WeatherEditorHost {
            doc: Some(WeatherPrefs::default()),
            ..WeatherEditorHost::default()
        }
    }

    /// Each field reads back what was set: a number typed, a box, a pick, a
    /// colour's hex, the sounds' hex ids, an empty drift (automatic); a
    /// text that does not read changes nothing. Fails when field 4 (Range)
    /// writes the column height.
    #[test]
    fn each_field_sets_its_member() {
        let mut h = host();
        let mut prefs = Vec::new();
        let t = |s: &str| Value::Text(s.to_owned());
        for (k, v) in [
            (4, t("900")),
            (5, t("1200")),
            (11, t("5")),
            (11, t("")),
            (12, Value::Pick(2)),
            (14, t("0x80FF0000")),
            (25, t("1A2B 0x3C4D")),
            (28, Value::On(true)),
        ] {
            assert!(h.apply(&A::Field(k, v), &mut prefs), "field {k}");
        }
        assert!(!h.apply(&A::Field(4, t("far")), &mut prefs), "not a number");
        let c = &h.doc.as_ref().expect("doc").conditions[0];
        let shown = values(c);
        assert_eq!(shown.len(), FIELDS.len());
        assert_eq!(shown[4], t("900"));
        assert_eq!(shown[5], t("1200"));
        assert_eq!(shown[11], t(""));
        assert_eq!(shown[12], Value::Pick(2));
        assert_eq!(shown[14], Value::Colour(0x80FF_0000));
        assert_eq!(shown[25], t("1A2B 3C4D"));
        assert_eq!(shown[28], Value::On(true));
        assert!(prefs.is_empty(), "no paired row touched");
    }

    /// A climate entry names its condition: renaming the condition carries
    /// the entry along, and removing it drops the entry. Fails if neither
    /// touches the entries: they name a condition that no longer exists.
    #[test]
    fn climate_entries_follow_a_renamed_or_removed_condition() {
        use eden_client::weather::climate::{CLIMATES, ClimateEntry, ClimateProfile};
        let mut h = host();
        let mut prefs = Vec::new();
        let first = h.doc.as_ref().expect("doc").conditions[0].name.clone();
        h.doc.as_mut().expect("doc").climates.push(ClimateProfile {
            climate: CLIMATES[0],
            entries: vec![ClimateEntry {
                condition: first,
                weight: 0.5,
            }],
        });
        let entries = |h: &WeatherEditorHost| {
            h.doc
                .as_ref()
                .expect("doc")
                .climates
                .iter()
                .flat_map(|p| p.entries.iter().map(|e| e.condition.clone()))
                .collect::<Vec<_>>()
        };
        h.selected = 0;
        assert!(h.apply(&A::Field(1, Value::Text("Drizzle".to_owned())), &mut prefs));
        assert!(
            entries(&h).contains(&"Drizzle".to_owned()),
            "{:?}",
            entries(&h)
        );
        assert!(h.apply(&A::Remove, &mut prefs));
        assert!(
            !entries(&h).contains(&"Drizzle".to_owned()),
            "{:?}",
            entries(&h)
        );
    }

    /// The lists: add, duplicate, remove, reset; a climate's entries added,
    /// re-pointed, given a chance (its Options row written), removed; a
    /// climate added and removed. Fails when the chance's row is not written.
    #[test]
    fn the_lists_edit_and_the_paired_rows_follow() {
        let mut h = host();
        let mut prefs = Vec::new();
        assert!(h.apply(&A::Duplicate, &mut prefs));
        let doc = |h: &WeatherEditorHost| h.doc.clone().expect("doc");
        assert_eq!(doc(&h).conditions[1].name, "Heavy Rain copy");
        assert_eq!(h.selected, 1);
        assert!(h.apply(&A::Remove, &mut prefs));
        assert!(h.apply(&A::AddCondition, &mut prefs));
        assert_eq!(
            doc(&h).conditions.last().map(|c| c.name.as_str()),
            Some("Rain")
        );
        assert!(h.apply(&A::Reset, &mut prefs));
        assert_eq!(doc(&h).conditions.len(), 7);
        // Temperate: Light Rain 1.0 % → 2.5 %, its row written.
        assert!(h.apply(&A::EntryChance(0, "2.5".to_owned()), &mut prefs));
        assert_eq!(prefs, vec![(EdenPref::WeatherChanceTemperateLightRain, 25)]);
        // "Enabled" off on Heavy Rain: its row written.
        h.selected = 0;
        assert!(h.apply(&A::Field(0, Value::On(false)), &mut prefs));
        assert_eq!(prefs.last(), Some(&(EdenPref::WeatherHeavyRain, 0)));
        assert!(h.apply(&A::AddEntry, &mut prefs));
        assert!(h.apply(&A::EntryCondition(3, 2), &mut prefs));
        assert_eq!(doc(&h).climates[0].entries[3].condition, "Snow");
        assert!(h.apply(&A::RemoveEntry(3), &mut prefs));
        assert!(h.apply(&A::RemoveClimate, &mut prefs));
        assert!(h.apply(&A::AddClimate(0), &mut prefs));
        assert_eq!(
            doc(&h).climates.last().map(|p| p.climate),
            Some(Climate::Temperate)
        );
        assert_eq!(h.view().clear, 1000, "the new climate is clear");
    }

    /// The climate tickboxes write their rows as GWToolbox's write its
    /// globals: forcing the shown climate clears "follow map"; following
    /// clears the forced climate; the view ticks the forced one only.
    /// Fails when Force writes the first climate, not the shown one.
    #[test]
    fn the_climate_boxes_write_their_rows() {
        let mut h = host();
        let mut prefs = Vec::new();
        h.climate = 2;
        let shown = h.doc.as_ref().expect("doc").climates[2].climate;
        assert!(!h.apply(&A::Force(true), &mut prefs));
        assert_eq!(
            prefs,
            vec![
                (EdenPref::WeatherAuto, 0),
                (EdenPref::WeatherClimate, climate_row(Some(shown)))
            ]
        );
        h.forced = Some(shown);
        assert!(h.view().forced);
        h.climate = 0;
        assert!(!h.view().forced, "another climate shown");
        prefs.clear();
        assert!(!h.apply(&A::HideMapOwn(false), &mut prefs));
        assert_eq!(prefs.pop(), Some((EdenPref::WeatherHideMapOwn, 0)));
        assert!(!h.apply(&A::Follow(true), &mut prefs));
        assert_eq!(
            prefs,
            vec![(EdenPref::WeatherAuto, 1), (EdenPref::WeatherClimate, 0)]
        );
    }

    /// The shown condition's `active` box: ticked asks the map's weather to
    /// show it (by name) and ticks at once; it ticks only for the condition
    /// shown now, and greys while automatic weather owns it or the condition
    /// is disabled. Fails when only "follow map" greys it (forced).
    #[test]
    #[allow(clippy::assert_is_empty, reason = "test fixtures")]
    fn the_active_box_asks_and_greys() {
        let mut h = host();
        let mut prefs = Vec::new();
        h.selected = 1;
        let name = h.doc.as_ref().expect("doc").conditions[1].name.clone();
        assert!(h.view().active_enabled);
        assert!(!h.view().active);
        assert!(!h.apply(&A::Active(true), &mut prefs));
        assert!(prefs.is_empty());
        assert_eq!(h.take_activate(), Some((name.clone(), true)));
        assert_eq!(h.take_activate(), None, "once");
        assert!(h.view().active);
        h.selected = 0;
        assert!(!h.view().active, "another condition shown");
        h.set_showing(None);
        h.selected = 1;
        assert!(!h.view().active);
        h.follow = true;
        assert!(!h.view().active_enabled, "follow map");
        h.follow = false;
        h.forced = Some(Climate::Temperate);
        assert!(!h.view().active_enabled, "a forced climate");
        h.forced = None;
        h.doc.as_mut().expect("doc").conditions[1].enabled = false;
        assert!(!h.view().active_enabled, "disabled");
    }
}
