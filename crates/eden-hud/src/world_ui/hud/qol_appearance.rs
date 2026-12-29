//! The Agent Appearance window's host
//! (`eden_ui::game::agent_appearance_window`, `EdenPref::AgentAppearanceWindow`,
//! off): the rules from the rules file (`maps_hud::dots::appearance_rules`), each
//! edit applied and saved (`rules_file::to_json`, the same file), and the
//! compass's compiled rules dropped so it reads them again
//! (`maps_hud::dots::APPEARANCE_GENERATION`).
//!
//! A rule's row is `Label`: its name, else GWToolbox's `DefaultLabel`
//! (the type with its relation and identifier, allegiance, profession, the
//! set states, Outpost, Name tag, the names, the target state, joined by
//! commas within 64 characters), in the shown language with the window's own
//! texts; a new rule is `RuleSettings`' defaults
//! (`CustomAgent()`: an active rule of every type, `f286acaf6`).
//! The defaults block edits its prefs
//! (`qol::agent_appearance::defaults`), which the compass reads as layer 0.
//! The filter (the list's rows) and the preview
//! layer of the compass's target (`maps_hud::dots::APPEARANCE_TARGET`).
//! The row's encoded name part is the
//! name decoded by the string service (GWToolbox's `DefaultLabel`; the
//! "Encoded name" box keeps the hex words, as GWToolbox's does).
//! Clone, the rule list's drag, the bulk actions (on the rules the filter
//! shows) and the files: "Export rules..." writes GWToolbox's bare array
//! (`WriteRuleFile`), "Import rules..." appends a file's rules
//! (`ImportRules`; `rules_file::parse_import`).

use eden_feeds::wire_release::release_all;
use std::collections::{BTreeMap, BTreeSet};

use eden_client::eden_text::{EdenText, template};
use eden_client::options::{EdenPref, OptionsPrefs, PrefId};
use eden_client::qol::agent_appearance::{
    ALL_AGENT_TYPES, ALLEGIANCES, AgentType, LANGUAGES, Relation, Rule, Shape, TYPE_CHOICES,
    TargetState, Tri, allegiance_bit, copy_bulk_fields, move_rule, type_bit,
};
use eden_client::ui_strings::{Language, StringKey, StringService, WireHandle};
use eden_ui::game::agent_appearance_window::{
    AppearanceAction, AppearanceView, AppearanceWindow, BulkAction, DefaultsView, PreviewView,
    RuleView,
};
use eden_ui::game::{Resources, Tree};

use super::super::WorldUi;

/// `Shape` in the window's `SHAPES` order (Inherit first).
const SHAPES: [Shape; 5] = [
    Shape::None,
    Shape::Tear,
    Shape::Circle,
    Shape::Quad,
    Shape::Star,
];
/// The Default Shape rows' `Shape_e` numbers (Tear, Circle, Square, Star;
/// 3, the old big circle, shows as a circle).
const DEFAULT_SHAPES: [u32; 4] = [0, 1, 2, 4];

/// `TargetState` in the window's Target row order.
const TARGETS: [TargetState; 4] = [
    TargetState::Either,
    TargetState::Targeted,
    TargetState::NotTargeted,
    TargetState::Marked,
];
/// A state row (Boss / Dead / Quest, `ec1649b4a` Combat / Weapon /
/// Targettable too: Any, yes, no).
const MASK_ROWS: [Tri; 3] = [Tri::Either, Tri::Yes, Tri::No];

/// The window, its rules and the actions since the last frame.
#[derive(Debug, Default)]
pub(crate) struct QolAppearance {
    window: Option<AppearanceWindow>,
    actions: Vec<AppearanceAction>,
    rules: Option<Vec<Rule>>,
    /// Whether the rules' file did not read: then not saved over.
    held: eden_base::saved_file::Held,
    selected: Option<usize>,
    /// The filter (GWToolbox's `group_filter`,
    /// not saved) and the preview layer (`preview_layer`, not saved).
    filter: String,
    preview_layer: usize,
    /// The rules' encoded names in the
    /// string service (until decoded) and decoded (`enc_name_label`).
    names: BTreeMap<Vec<u16>, WireHandle>,
    decoded: BTreeMap<Vec<u16>, String>,
    /// The professions' names in the game's language (`GetProfessionName`),
    /// by `ProfessionByte`; empty until decoded.
    professions: Vec<String>,
    /// The language [`Self::decoded`] and [`Self::professions`] are in and the
    /// rows are written in; `None` (English) before the first frame.
    language: Option<Language>,
}

/// What a rule's row is written with.
#[derive(Clone, Copy)]
struct RowTexts<'a> {
    /// The encoded names' texts, by units.
    decoded: &'a BTreeMap<Vec<u16>, String>,
    /// The professions' names, by `ProfessionByte`.
    professions: &'a [String],
    language: Language,
}

impl QolAppearance {
    /// A notify of the window's.
    pub(crate) fn on_notify(&mut self, tree: &mut Tree, n: eden_ui::game::Notify) -> bool {
        let Some(w) = self.window.as_mut() else {
            return false;
        };
        match w.notify(tree, n) {
            Some(action) => {
                self.actions.push(action);
                true
            }
            None => false,
        }
    }

    fn texts(&self) -> RowTexts<'_> {
        RowTexts {
            decoded: &self.decoded,
            professions: &self.professions,
            language: self.language.unwrap_or(Language::ENGLISH),
        }
    }

    /// The rules the filter shows, by index
    /// (`matches_filter`, `.cpp` 749-751: the label or the group holds the
    /// text, case folded).
    fn shown(&self) -> Vec<usize> {
        let f = self.filter.to_lowercase();
        let rules = self.rules.as_deref().unwrap_or_default();
        (0..rules.len())
            .filter(|&i| {
                rules.get(i).is_some_and(|r| {
                    f.is_empty()
                        || row(r, self.texts()).to_lowercase().contains(&f)
                        || r.group.to_lowercase().contains(&f)
                })
            })
            .collect()
    }

    /// `target`: the compass's target ([`eden_maps::maps_hud::dots::APPEARANCE_TARGET`]).
    fn view(
        &self,
        prefs: &OptionsPrefs,
        target: Option<&(u32, usize, eden_client::qol::agent_appearance::Appearance)>,
    ) -> AppearanceView {
        use eden_client::qol::agent_appearance::{defaults, preview_lines};
        let rules = self.rules.as_deref().unwrap_or_default();
        let shown = self.shown();
        AppearanceView {
            rows: shown
                .iter()
                .filter_map(|&i| rules.get(i))
                .map(|r| row(r, self.texts()))
                .collect(),
            selected: self.selected.and_then(|i| {
                let at = shown.iter().position(|&s| s == i)?;
                Some((at, rule_view(rules.get(i)?)))
            }),
            defaults: defaults_view(prefs),
            filter: self.filter.clone(),
            preview: PreviewView {
                layer: self.preview_layer,
                lines: preview_lines(
                    target.map(|(id, n, a)| (*id, *n, a)),
                    self.preview_layer,
                    defaults::from_prefs(prefs).size,
                    self.texts().language,
                ),
            },
        }
    }

    /// One action; `true` when the rules changed.
    fn apply(&mut self, action: AppearanceAction) -> bool {
        let shown = self.shown();
        let rules = self.rules.get_or_insert_with(Vec::new);
        let selected = self.selected.filter(|&i| i < rules.len());
        match action {
            // A row of the filtered list.
            AppearanceAction::Select(i) => {
                self.selected = shown.get(i).copied();
                false
            }
            AppearanceAction::Filter(text) => {
                self.filter = text.chars().take(63).collect();
                let shown = self.shown();
                if self.selected.is_none_or(|i| !shown.contains(&i)) {
                    self.selected = shown.first().copied();
                }
                false
            }
            // `Draw` 783-797, 812-815: the rule
            // swaps with its neighbour in the whole list.
            AppearanceAction::MoveUp | AppearanceAction::MoveDown => {
                let Some(i) = selected else {
                    return false;
                };
                let j = if action == AppearanceAction::MoveUp {
                    i.checked_sub(1)
                } else {
                    i.checked_add(1).filter(|&j| j < rules.len())
                };
                let Some(j) = j else {
                    return false;
                };
                rules.swap(i, j);
                self.selected = Some(j);
                true
            }
            // `Draw` 820-827: `DeleteRules` + `SeedDefaults`, the filter
            // cleared (the defaults block's prefs: the host).
            AppearanceAction::RestoreDefaults => {
                *rules = eden_client::qol::agent_appearance::default_rules(100.0);
                self.filter.clear();
                self.selected = (!rules.is_empty()).then_some(0);
                true
            }
            AppearanceAction::PreviewLayer(l) => {
                self.preview_layer = l.min(eden_client::qol::agent_appearance::LAYERS - 1);
                false
            }
            AppearanceAction::Add => {
                rules.push(Rule::default());
                self.selected = Some(rules.len().saturating_sub(1));
                true
            }
            AppearanceAction::Delete => {
                let Some(i) = selected else {
                    return false;
                };
                rules.remove(i);
                self.selected = (!rules.is_empty()).then(|| i.min(rules.len().saturating_sub(1)));
                true
            }
            // `clone_from`: the copy after its rule, then selected.
            AppearanceAction::Clone => {
                let Some(copy) = selected.and_then(|i| rules.get(i)).cloned() else {
                    return false;
                };
                let at = selected.map_or(0, |i| i.saturating_add(1));
                rules.insert(at, copy);
                self.selected = Some(at);
                true
            }
            // The table's drag (`reorder_to`), rows as shown: the rule
            // takes the dropped row's place in the whole list; the
            // selection stays on its rule.
            AppearanceAction::Reorder(from, to) => {
                let (Some(&f), Some(&t)) = (shown.get(from), shown.get(to)) else {
                    return false;
                };
                if f == t {
                    return false;
                }
                move_rule(rules, f, t);
                self.selected = selected.map(|s| moved_index(s, f, t));
                true
            }
            // The bulk popup's Enable / Disable (`active` of each).
            AppearanceAction::Bulk(on @ (BulkAction::Enable | BulkAction::Disable)) => {
                set_active(rules, &shown, on == BulkAction::Enable)
            }
            AppearanceAction::Bulk(BulkAction::CopyLook) => copy_look(rules, &shown, selected),
            // The files are the frame's (`WorldUi::qol_appearance`).
            AppearanceAction::Closed
            | AppearanceAction::Export
            | AppearanceAction::Import
            | AppearanceAction::Bulk(BulkAction::Export) => false,
            other => {
                let Some(r) = selected.and_then(|i| rules.get_mut(i)) else {
                    return false;
                };
                edit(r, other)
            }
        }
    }

    /// `ExportRules`' file: every rule, or (the bulk Export) the rules
    /// the filter shows.
    fn export_text(&self, shown_only: bool) -> String {
        use eden_client::qol::agent_appearance::rules_file;
        let rules = self.rules.as_deref().unwrap_or_default();
        if !shown_only {
            return rules_file::to_export_json(rules);
        }
        let shown: Vec<Rule> = self
            .shown()
            .iter()
            .filter_map(|&i| rules.get(i).cloned())
            .collect();
        rules_file::to_export_json(&shown)
    }

    /// `ImportRules`' `AppendRules`: `new` after the rules; the first of
    /// them selected. Whether any came.
    fn append(&mut self, new: Vec<Rule>) -> bool {
        if new.is_empty() {
            return false;
        }
        let rules = self.rules.get_or_insert_with(Vec::new);
        let first = rules.len();
        rules.extend(new);
        self.selected = Some(first);
        true
    }

    /// "Export rules..." (`shown_only`: the bulk Export): the OS's save
    /// dialog, then the file; nothing in a test build (no dialog).
    fn export_file(&self, shown_only: bool) {
        if cfg!(any(test, feature = "test-support")) {
            return;
        }
        let text = self.export_text(shown_only);
        let Some(path) =
            eden_platform::picker::save_file(EXPORT_TITLE, RULES_FILE, RULES_FILTER, "json")
        else {
            return;
        };
        if let Err(error) = eden_client::setup::settings::write_atomic(&path, text.as_bytes()) {
            eden_base::report(&format_args!("{}: {error}", path.display()));
        }
    }

    /// "Import rules...": the OS's open dialog, then the file's rules
    /// appended (a file that will not read is reported); whether any came.
    /// Nothing in a test build (no dialog).
    fn import_file(&mut self) -> bool {
        use eden_client::qol::agent_appearance::rules_file;
        if cfg!(any(test, feature = "test-support")) {
            return false;
        }
        let Some(path) = eden_platform::picker::open_file(IMPORT_TITLE, RULES_FILTER, "json")
        else {
            return false;
        };
        let read = std::fs::read_to_string(&path)
            .map_err(|e| e.to_string())
            .and_then(|text| rules_file::parse_import(&text).map_err(|e| e.to_string()));
        match read {
            Ok(rules) => self.append(rules),
            Err(error) => {
                eden_base::report(&format_args!(
                    "{}: appearance rules not imported: {error}",
                    path.display()
                ));
                false
            }
        }
    }
}

/// `SaveFileDialog`'s default name for exported rules, and the dialogs'
/// titles and filter.
const RULES_FILE: &str = "agent_appearance_rules.json";
const EXPORT_TITLE: &str = "Export appearance rules";
const IMPORT_TITLE: &str = "Import appearance rules";
const RULES_FILTER: &str = "Appearance rules";

/// The bulk popup's Enable / Disable: `active` of each shown rule set to
/// `on`; whether one changed.
fn set_active(rules: &mut [Rule], shown: &[usize], on: bool) -> bool {
    let mut changed = false;
    for &i in shown {
        if let Some(r) = rules.get_mut(i) {
            changed |= r.active != on;
            r.active = on;
        }
    }
    changed
}

/// "Bulk edit..." as Eden's: the selected rule's look on each shown rule;
/// whether one changed.
fn copy_look(rules: &mut [Rule], shown: &[usize], selected: Option<usize>) -> bool {
    let Some(from) = selected.and_then(|i| rules.get(i)).cloned() else {
        return false;
    };
    let mut changed = false;
    for &i in shown {
        if let Some(r) = rules.get_mut(i) {
            let before = r.clone();
            copy_bulk_fields(&from, r);
            changed |= *r != before;
        }
    }
    changed
}

/// Where the rule at `at` ends after the rule at `from` moved to `to`
/// ([`move_rule`]).
fn moved_index(at: usize, from: usize, to: usize) -> usize {
    if at == from {
        to
    } else if from < at && at <= to {
        at.saturating_sub(1)
    } else if to <= at && at < from {
        at.saturating_add(1)
    } else {
        at
    }
}

/// The defaults block from its prefs: whole
/// numbers, colours as `0xAARRGGBB`.
fn defaults_view(prefs: &OptionsPrefs) -> DefaultsView {
    use eden_client::options::EdenPref as P;
    let get = |p| prefs.get(PrefId::Eden(p));
    let hex = |p| format!("0x{:08X}", get(p));
    let shape = match get(P::AppearanceDefaultShape) {
        3 => 1,
        s => DEFAULT_SHAPES.iter().position(|&d| d == s).unwrap_or(0),
    };
    DefaultsView {
        shape,
        circle_filled: get(P::AppearanceCircleFilled) != 0,
        texts: [
            get(P::AppearanceDefaultSize).to_string(),
            hex(P::AppearanceDefaultColour),
            get(P::AppearanceAgentBorder).to_string(),
            get(P::AppearanceTargetBorder).to_string(),
            hex(P::AppearanceAgentModifier),
            hex(P::AppearanceDamagedModifier),
            get(P::AppearanceCircleLine).to_string(),
        ],
    }
}

/// A defaults block action as the pref it sets and its value; `None`
/// for another action or a text that is not a value in the row's range
/// (the size from 1, the thicknesses 0 to 100, as GWToolbox's drag and
/// sliders; a fraction rounds).
fn default_edit(action: &AppearanceAction) -> Option<(EdenPref, u32)> {
    use eden_client::options::EdenPref as P;
    use eden_client::qol::agent_appearance::defaults as d;
    let whole = |text: &str, (min, max): (u32, u32)| {
        let v = text.trim().parse::<f32>().ok().filter(|v| v.is_finite())?;
        let v = v.round();
        #[allow(clippy::cast_precision_loss, reason = "bounds to 10 000")]
        let ok = v >= min as f32 && v <= max as f32;
        #[allow(
            clippy::cast_possible_truncation,
            clippy::cast_sign_loss,
            reason = "in range above"
        )]
        ok.then_some(v as u32)
    };
    match action {
        AppearanceAction::DefaultShape(s) => {
            Some((P::AppearanceDefaultShape, *DEFAULT_SHAPES.get(*s)?))
        }
        AppearanceAction::DefaultCircleFilled(on) => {
            Some((P::AppearanceCircleFilled, u32::from(*on)))
        }
        AppearanceAction::DefaultText(k, text) => match k {
            0 => Some((P::AppearanceDefaultSize, whole(text, d::SIZE_RANGE)?)),
            1 => Some((P::AppearanceDefaultColour, hex(text)?)),
            2 => Some((P::AppearanceAgentBorder, whole(text, (0, d::BORDER_MAX))?)),
            3 => Some((P::AppearanceTargetBorder, whole(text, (0, d::BORDER_MAX))?)),
            4 => Some((P::AppearanceAgentModifier, hex(text)?)),
            5 => Some((P::AppearanceDamagedModifier, hex(text)?)),
            6 => Some((P::AppearanceCircleLine, whole(text, (0, d::BORDER_MAX))?)),
            _ => None,
        },
        _ => None,
    }
}

/// An editor action on rule `r`; `true` when it changed.
fn edit(r: &mut Rule, action: AppearanceAction) -> bool {
    let before = r.clone();
    match action {
        AppearanceAction::Active(on) => r.active = on,
        AppearanceAction::Layer(l) if l < eden_client::qol::agent_appearance::LAYERS => r.layer = l,
        AppearanceAction::Selectable(on) => r.selectable = on,
        AppearanceAction::AgentType(k, on) => {
            if let Some(&t) = TYPE_CHOICES.get(k) {
                set_type(r, type_bit(t), on);
            }
        }
        AppearanceAction::Allegiance(k, on) => {
            if let Some(&a) = ALLEGIANCES.get(k) {
                let bit = allegiance_bit(a);
                r.allegiances = if on {
                    r.allegiances | bit
                } else {
                    r.allegiances & !bit
                };
            }
        }
        // `f286acaf6`: Inherit is the override off (GWToolbox's box beside
        // the combo; a shape under an unticked box draws nothing either).
        AppearanceAction::Shape(s) => {
            if let Some(&s) = SHAPES.get(s) {
                r.shape = s;
                r.override_shape = s != Shape::None;
            }
        }
        AppearanceAction::CircleFilled(on) => r.circle.filled = on,
        AppearanceAction::Edit(0, text) => {
            let t = text.trim();
            if t.is_empty() {
                r.override_color = false;
            } else if let Ok(c) =
                u32::from_str_radix(t.trim_start_matches("0x").trim_start_matches("0X"), 16)
            {
                r.color = c;
                r.override_color = true;
            }
        }
        AppearanceAction::Edit(k, text) => set_number(r, k, &text),
        AppearanceAction::State(which, row) => set_state(r, which, row),
        AppearanceAction::OutpostOnly(on) => r.outpost_only = on,
        AppearanceAction::Stop(on) => r.stop = on,
        AppearanceAction::More(which, row) => set_more(r, which, row),
        AppearanceAction::Text(which, text) => set_text(r, which, &text),
        _ => {}
    }
    *r != before
}

/// Type `bit` ticked (`on`) or not (`f286acaf6` `DrawSettings`): none left is
/// every type; the fields of a type no longer ticked are reset (profession
/// and boss without NPC, targettable without gadget, the living fields
/// without NPC or player).
fn set_type(r: &mut Rule, bit: u32, on: bool) {
    r.agent_types = if on {
        r.agent_types | bit
    } else {
        r.agent_types & !bit
    };
    if r.agent_types == 0 {
        r.agent_types = ALL_AGENT_TYPES;
    }
    if r.agent_types & type_bit(AgentType::Npc) == 0 {
        r.profession = 0;
        r.boss = Tri::Either;
    }
    if r.agent_types & type_bit(AgentType::Gadget) == 0 {
        r.targettable = Tri::Either;
    }
    if r.agent_types & (type_bit(AgentType::Npc) | type_bit(AgentType::Player)) == 0 {
        r.allegiances = 0;
        r.dead = Tri::Either;
        r.quest = Tri::Either;
        r.combat = Tri::Either;
        r.weapon = Tri::Either;
    }
}

/// The typed [`eden_ui::game::agent_appearance_window::EDITS`] row `k`
/// (scale from 0, brightness -1 to 1, line thickness 0 to 100); empty
/// turns its override off (the line thickness has none: kept).
fn set_number(r: &mut Rule, k: usize, text: &str) {
    use eden_client::qol::agent_appearance::CIRCLE_LINE_MAX;
    let t = text.trim();
    let value = t.parse::<f32>().ok().filter(|v| v.is_finite());
    match k {
        1 if t.is_empty() => r.override_scale = false,
        1 => {
            if let Some(s) = value.filter(|&s| s >= 0.0) {
                r.scale = s;
                r.override_scale = true;
            }
        }
        2 if t.is_empty() => r.override_brightness = false,
        2 => {
            if let Some(b) = value.filter(|b| (-1.0..=1.0).contains(b)) {
                r.brightness = b;
                r.override_brightness = true;
            }
        }
        3 => {
            if let Some(l) = value.filter(|l| (0.0..=CIRCLE_LINE_MAX).contains(l)) {
                r.circle.line_thickness = l;
            }
        }
        _ => {}
    }
}

/// [`eden_ui::game::agent_appearance_window::STATES`] row `which` set to
/// item `row`.
fn set_state(r: &mut Rule, which: usize, row: usize) {
    match which {
        0 => {
            if let Some(&t) = TARGETS.get(row) {
                r.target = t;
            }
        }
        1..=6 => {
            if let Some(&t) = MASK_ROWS.get(row) {
                match which {
                    1 => r.boss = t,
                    2 => r.dead = t,
                    3 => r.quest = t,
                    4 => r.combat = t,
                    5 => r.weapon = t,
                    _ => r.targettable = t,
                }
            }
        }
        _ => {}
    }
}

/// `RELATIONS` in the window's relation row order.
const RELATIONS: [Relation; 7] = [
    Relation::Any,
    Relation::Me,
    Relation::Other,
    Relation::Friend,
    Relation::Guild,
    Relation::MyParty,
    Relation::InParty,
];

/// The right column's drop list `which` set to item `row`: relation,
/// profession (0 any), the name's language (`LANGUAGES`).
fn set_more(r: &mut Rule, which: usize, row: usize) {
    match which {
        0 => {
            if let Some(&t) = RELATIONS.get(row) {
                r.relation = t;
            }
        }
        1 => {
            if let Ok(p) = u8::try_from(row).map(|p| p.min(10)) {
                r.profession = p;
            }
        }
        _ => {
            if let Some(&l) = LANGUAGES.get(row) {
                r.match_language = l;
            }
        }
    }
}

/// `0x…` hex as an ARGB colour.
fn hex(text: &str) -> Option<u32> {
    let t = text.trim();
    u32::from_str_radix(t.trim_start_matches("0x").trim_start_matches("0X"), 16).ok()
}

/// The right column's text `which`: identifier, match name, map ids,
/// border colour (empty: no override), border thickness (`ec1649b4a`:
/// empty: no override, as the colours), text colour;
/// the encoded name (kept as it was while the text does not parse,
/// `ParseEncName`).
fn set_text(r: &mut Rule, which: usize, text: &str) {
    match which {
        0 => {
            if let Ok(id) = text.trim().parse::<u32>() {
                r.identifier = id;
            } else if text.trim().is_empty() {
                r.identifier = 0;
            }
        }
        1 => r.match_name = text.chars().take(128).collect(),
        2 => r.map_ids = eden_client::qol::hotkeys::map_list(text),
        3 | 5 => {
            let (colour, on) = if which == 3 {
                (&mut r.border_color, &mut r.override_border_color)
            } else {
                (&mut r.color_text, &mut r.override_text_color)
            };
            if text.trim().is_empty() {
                *on = false;
            } else if let Some(c) = hex(text) {
                *colour = c;
                *on = true;
            }
        }
        4 => {
            if text.trim().is_empty() {
                r.override_border_thickness = false;
            } else if let Ok(t) = text.trim().parse::<f32>()
                && t.is_finite()
                && (0.0..=100.0).contains(&t)
            {
                r.border_thickness = t;
                r.override_border_thickness = true;
            }
        }
        6 => {
            if let Some(units) = eden_client::qol::agent_appearance::parse_enc_name(text) {
                r.enc_name = units;
            }
        }
        7 => text.clone_into(&mut r.name),
        8 => text.clone_into(&mut r.group),
        _ => {}
    }
}

/// `AgentTypeName` (`f286acaf6`): the ticked types joined, a player with a
/// relation `Player (<relation>)`; `None` with every type ticked.
fn type_part(r: &Rule, texts: RowTexts<'_>) -> Option<String> {
    use eden_ui::game::agent_appearance_window::{MORE, TYPES};
    if r.agent_types == ALL_AGENT_TYPES {
        return None;
    }
    let word = |t| template(t, texts.language);
    let relation = RELATIONS
        .iter()
        .position(|&t| t == r.relation)
        .filter(|&i| i > 0)
        .and_then(|i| MORE[0].1.get(i))
        .map(|&t| word(t));
    let names: Vec<String> = TYPE_CHOICES
        .iter()
        .zip(TYPES.map(word))
        .filter(|&(&t, _)| r.agent_types & type_bit(t) != 0)
        .map(|(&t, name)| match relation {
            Some(rel) if t == AgentType::Player => format!("{name} ({rel})"),
            _ => name.to_owned(),
        })
        .collect();
    let mut part = if names.is_empty() {
        word(EdenText::DropGroupNone).to_owned()
    } else {
        names.join(", ")
    };
    if r.identifier != 0 {
        part = format!("{part} #{}", r.identifier);
    }
    Some(part)
}

/// A rule's row (`Label`): its name, else `DefaultLabel`.
fn row(r: &Rule, texts: RowTexts<'_>) -> String {
    use eden_ui::game::agent_appearance_window::ALLEGIANCES as ALLEGIANCE_NAMES;
    let word = |t| template(t, texts.language);
    if !r.name.is_empty() {
        return r.name.clone();
    }
    let mut parts: Vec<String> = Vec::new();
    parts.extend(type_part(r, texts));
    // `AllegianceLabel`: the ticked allegiances joined.
    let allegiances: Vec<&str> = ALLEGIANCES
        .iter()
        .zip(ALLEGIANCE_NAMES.map(word))
        .filter(|&(&a, _)| r.allegiances & allegiance_bit(a) != 0)
        .map(|(_, name)| name)
        .collect();
    if !allegiances.is_empty() {
        parts.push(allegiances.join(", "));
    }
    // `GetProfessionName`: the game's name, the English one until it decodes.
    let profession = usize::from(r.profession);
    if profession > 0 {
        let name = texts.professions.get(profession).filter(|n| !n.is_empty());
        parts.push(name.cloned().unwrap_or_else(|| {
            eden_client::qol::skill_export::profession_name(u32::from(r.profession)).to_owned()
        }));
    }
    for (state, yes, no) in [
        (
            r.boss,
            EdenText::AppearanceBossYes,
            EdenText::AppearanceBossNo,
        ),
        (
            r.dead,
            EdenText::AppearanceDeadYes,
            EdenText::AppearanceDeadNo,
        ),
        (
            r.quest,
            EdenText::AppearanceQuestYes,
            EdenText::AppearanceQuestNo,
        ),
        (
            r.targettable,
            EdenText::AppearanceTargettableYes,
            EdenText::AppearanceTargettableNo,
        ),
    ] {
        match state {
            Tri::Yes => parts.push(word(yes).to_owned()),
            Tri::No => parts.push(word(no).to_owned()),
            Tri::Either => {}
        }
    }
    if r.outpost_only {
        parts.push(word(EdenText::FactionOutpost).to_owned());
    }
    if r.override_text_color {
        parts.push(word(EdenText::AppearanceNameTag).to_owned());
    }
    // The encoded name decoded, quoted and cut to 32 characters. Until it is
    // decoded (or when it cannot be): its first word and an ellipsis, where
    // GWToolbox shows nothing.
    if let Some(name) = texts.decoded.get(&r.enc_name) {
        parts.push(format!("\"{}\"", shorten(name)));
    } else if let Some(first) = r.enc_name.first() {
        let more = if r.enc_name.len() > 1 { "\u{2026}" } else { "" };
        parts.push(format!("\"0x{first:X}{more}\""));
    }
    if !r.match_name.is_empty() {
        parts.push(format!("\"{}\"", shorten(&r.match_name)));
    }
    let target = match r.target {
        TargetState::Targeted => Some(EdenText::AppearanceTargeted),
        TargetState::NotTargeted => Some(EdenText::AppearanceNotTargeted),
        TargetState::Marked => Some(EdenText::AppearanceMarkedShort),
        TargetState::Either => None,
    };
    parts.extend(target.map(|t| format!("[{}]", word(t))));
    // Joined by ", ", a part left out when it would pass 64 characters.
    let mut label = String::new();
    let length = |s: &str| s.chars().count();
    for part in parts {
        if label.is_empty() {
            label = part;
        } else if length(&label).saturating_add(length(&part)) <= LABEL_MAX - 2 {
            label = format!("{label}, {part}");
        }
    }
    if label.is_empty() {
        word(EdenText::AppearanceAny).to_owned()
    } else {
        label
    }
}

/// `DefaultLabel`'s bound on the joined parts (characters, not bytes, so a
/// language outside ASCII keeps as many parts as English).
const LABEL_MAX: usize = 64;
/// `DefaultLabel`'s `max_name_length`, in characters too.
const NAME_MAX: usize = 32;

/// `shorten`: past [`NAME_MAX`] characters, cut to `NAME_MAX - 3` and `...`.
fn shorten(text: &str) -> String {
    if text.chars().count() <= NAME_MAX {
        return text.to_owned();
    }
    let kept: String = text.chars().take(NAME_MAX - 3).collect();
    format!("{kept}...")
}

fn rule_view(r: &Rule) -> RuleView {
    RuleView {
        active: r.active,
        selectable: r.selectable,
        layer: r.layer,
        types: TYPE_CHOICES.map(|t| r.agent_types & type_bit(t) != 0),
        allegiances: ALLEGIANCES.map(|a| r.allegiances & allegiance_bit(a) != 0),
        shape: if r.override_shape {
            SHAPES.iter().position(|&s| s == r.shape).unwrap_or(0)
        } else {
            0
        },
        circle_filled: r.circle.filled,
        edits: [
            if r.override_color {
                format!("0x{:08X}", r.color)
            } else {
                String::new()
            },
            if r.override_scale {
                r.scale.to_string()
            } else {
                String::new()
            },
            if r.override_brightness {
                r.brightness.to_string()
            } else {
                String::new()
            },
            r.circle.line_thickness.to_string(),
        ],
        states: [
            TARGETS.iter().position(|&t| t == r.target).unwrap_or(0),
            MASK_ROWS.iter().position(|&t| t == r.boss).unwrap_or(0),
            MASK_ROWS.iter().position(|&t| t == r.dead).unwrap_or(0),
            MASK_ROWS.iter().position(|&t| t == r.quest).unwrap_or(0),
            MASK_ROWS.iter().position(|&t| t == r.combat).unwrap_or(0),
            MASK_ROWS.iter().position(|&t| t == r.weapon).unwrap_or(0),
            MASK_ROWS
                .iter()
                .position(|&t| t == r.targettable)
                .unwrap_or(0),
        ],
        outpost_only: r.outpost_only,
        more: [
            RELATIONS.iter().position(|&t| t == r.relation).unwrap_or(0),
            usize::from(r.profession.min(10)),
            LANGUAGES
                .iter()
                .position(|&l| l == r.match_language)
                .unwrap_or(0),
        ],
        texts: [
            if r.identifier == 0 {
                String::new()
            } else {
                r.identifier.to_string()
            },
            r.match_name.clone(),
            r.map_ids
                .iter()
                .map(u32::to_string)
                .collect::<Vec<_>>()
                .join(", "),
            if r.override_border_color {
                format!("0x{:08X}", r.border_color)
            } else {
                String::new()
            },
            if r.override_border_thickness {
                r.border_thickness.to_string()
            } else {
                String::new()
            },
            if r.override_text_color {
                format!("0x{:08X}", r.color_text)
            } else {
                String::new()
            },
            eden_client::qol::agent_appearance::format_enc_name(&r.enc_name),
            r.name.clone(),
            r.group.clone(),
        ],
        stop: r.stop,
    }
}

/// The window as the shot page shows it: the seeded
/// rules, the first selected, an invented NPC target's readout. The
/// spirits' names as decoded (the shot has no string service; the texts
/// are what `client_ids`' retail test reads), the chest's still pending;
/// the window's own texts in `language`.
pub(crate) fn shot_window(tree: &mut Tree, language: Language) -> AppearanceWindow {
    use eden_client::qol::agent_appearance::{MatchKey, Rules, SPIRITS, default_rules, resolve};
    let rules = default_rules(100.0);
    let names = [
        "Spirit of Extinction",
        "Spirit of Quickening Zephyr",
        "Spirit of Winnowing",
        "Spirit of Frozen Soil",
        "Spirit of Symbiosis",
    ];
    let host = QolAppearance {
        rules: Some(rules.clone()),
        selected: Some(0),
        decoded: SPIRITS
            .iter()
            .zip(names)
            .map(|((units, _), n)| (units.to_vec(), n.to_owned()))
            .collect(),
        language: Some(language),
        ..QolAppearance::default()
    };
    let prefs = OptionsPrefs::new();
    let compiled = Rules::compile(rules, 0, false);
    let key = MatchKey {
        kind: AgentType::Npc,
        allegiance: Some(3),
        ..MatchKey::default()
    };
    let matched = compiled.matches(&key);
    let defaults = eden_client::qol::agent_appearance::defaults::from_prefs(&prefs);
    let target = (42, matched.len(), resolve(&matched, &defaults, true, false));
    AppearanceWindow::open(tree, &host.view(&prefs, Some(&target)))
}

impl WorldUi {
    /// Each frame: while the window is
    /// open each rule's encoded name goes to the string service and, once
    /// it resolves, its text is kept for the rows (`DefaultLabel`'s
    /// `enc_name_label`); a name no rule holds any more is released.
    pub fn qol_appearance_names(&mut self, res: &mut Resources, service: &mut StringService) {
        let host = &mut self.hud.qol_appearance;
        // Another language: every name is asked for again.
        let language = service.language();
        if host.language != Some(language) {
            host.language = Some(language);
            host.professions.clear();
            host.decoded.clear();
            release_all(service, std::mem::take(&mut host.names).into_values());
        }
        if host.window.is_some()
            && (host.professions.is_empty()
                || host.professions.iter().skip(1).any(String::is_empty))
        {
            host.professions = crate::world_ui::party_add::profession_texts(res);
        }
        let wanted: BTreeSet<&[u16]> = match (&host.window, &host.rules) {
            (Some(_), Some(rules)) => rules
                .iter()
                .map(|r| r.enc_name.as_slice())
                .filter(|u| !u.is_empty())
                .collect(),
            _ => BTreeSet::new(),
        };
        host.names.retain(|units, h| {
            let keep = wanted.contains(units.as_slice());
            if !keep {
                service.release(*h);
            }
            keep
        });
        host.decoded
            .retain(|units, _| wanted.contains(units.as_slice()));
        for units in wanted {
            if host.decoded.contains_key(units) {
                continue;
            }
            let h = if let Some(&h) = host.names.get(units) {
                h
            } else {
                let Some(wire) = eden_client::qol::agent_appearance::enc_name_wire(units) else {
                    continue;
                };
                let h = service.submit_wire(wire);
                host.names.insert(units.to_vec(), h);
                h
            };
            if let Some(text) = super::travel::text_of(res, StringKey::Wire(h)) {
                host.decoded
                    .insert(units.to_vec(), text.into_iter().collect());
                host.names.remove(units);
                service.release(h);
            }
        }
    }

    /// Each frame, once the window has laid out: its filter row at its
    /// buttons' measured widths (`AppearanceWindow::fit_filter_row`).
    pub(in crate::world_ui) fn qol_appearance_fit(&mut self, tree: &mut Tree, res: &mut Resources) {
        if let Some(w) = self.hud.qol_appearance.window.as_mut() {
            w.fit_filter_row(tree, res);
        }
    }

    /// Each frame: the window by its switch, its actions applied and saved.
    pub(in crate::world_ui) fn qol_appearance(&mut self, tree: &mut Tree) {
        let shown = self
            .options
            .prefs()
            .get(PrefId::Eden(EdenPref::AgentAppearanceWindow))
            != 0;
        let host = &mut self.hud.qol_appearance;
        if !shown {
            if let Some(w) = host.window.take() {
                w.close(tree);
            }
            host.actions.clear();
            return;
        }
        if host.rules.is_none() {
            host.rules = Some(eden_maps::maps_hud::dots::appearance_rules(&mut host.held));
            host.selected = host.rules.as_ref().filter(|r| !r.is_empty()).map(|_| 0);
        }
        let mut changed = false;
        let mut closed = false;
        for action in std::mem::take(&mut host.actions) {
            // A defaults block edit sets its pref.
            if let Some((pref, v)) = default_edit(&action) {
                self.options.set_pref(PrefId::Eden(pref), v);
                continue;
            }
            closed |= action == AppearanceAction::Closed;
            // `ResetAppearanceSettings` (`.cpp`
            // 703-712): the defaults block back to GWToolbox's values.
            if action == AppearanceAction::RestoreDefaults {
                for pref in eden_client::qol::agent_appearance::defaults::PREFS {
                    let id = PrefId::Eden(pref);
                    if let Some(default) = self.options.prefs().default_of(id) {
                        self.options.set_pref(id, default);
                    }
                }
            }
            // The file actions, through the OS's dialogs.
            match action {
                AppearanceAction::Export => host.export_file(false),
                AppearanceAction::Bulk(BulkAction::Export) => host.export_file(true),
                AppearanceAction::Import => changed |= host.import_file(),
                _ => {}
            }
            changed |= host.apply(action);
        }
        if changed {
            let rules = host.rules.get_or_insert_default();
            eden_maps::maps_hud::dots::save_appearance_rules(&mut host.held, rules);
            host.selected = host.selected.filter(|&i| i < rules.len());
        }
        if closed {
            if let Some(w) = host.window.take() {
                w.close(tree);
            }
            self.options
                .set_pref(PrefId::Eden(EdenPref::AgentAppearanceWindow), 0);
            return;
        }
        let target = eden_maps::maps_hud::dots::APPEARANCE_TARGET
            .lock()
            .ok()
            .and_then(|t| *t);
        let view = host.view(self.options.prefs(), target.as_ref());
        match host.window.as_mut() {
            Some(w) => {
                w.update(tree, &view);
                // Cut to the screen and kept on
                // it after an interface size change.
                w.refit(tree);
            }
            None => host.window = Some(AppearanceWindow::open(tree, &view)),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::{QolAppearance, RowTexts, default_edit, defaults_view, edit, row};
    use eden_client::qol::agent_appearance::{
        ALL_AGENT_TYPES, AgentType, Rule, Shape, allegiance, allegiance_bit, type_bit,
    };
    use eden_client::ui_strings::Language;
    use eden_ui::game::agent_appearance_window::AppearanceAction as A;

    /// The rows' texts in English.
    fn en<'a>(
        decoded: &'a std::collections::BTreeMap<Vec<u16>, String>,
        professions: &'a [String],
    ) -> RowTexts<'a> {
        RowTexts {
            decoded,
            professions,
            language: Language::ENGLISH,
        }
    }

    #[test]
    fn edits_apply_to_the_selected_rule_and_rows_name_it() {
        let mut host = QolAppearance {
            rules: Some(vec![Rule::default()]),
            selected: Some(0),
            ..QolAppearance::default()
        };
        assert!(host.apply(A::Add));
        assert_eq!(host.selected, Some(1));
        assert!(host.apply(A::AgentType(4, false)), "Other unticked");
        assert!(!host.apply(A::AgentType(3, true)), "Player already ticked");
        assert!(host.apply(A::Shape(4)));
        assert!(host.apply(A::Edit(0, "0xFF00FF00".to_owned())));
        assert!(
            !host.apply(A::Edit(0, "zz".to_owned())),
            "not a colour: unchanged"
        );
        let r = &host.rules.as_ref().expect("rules")[1];
        assert_eq!(
            (
                r.agent_types,
                r.shape,
                r.override_shape,
                r.color,
                r.override_color
            ),
            (
                ALL_AGENT_TYPES & !type_bit(AgentType::Any),
                Shape::Star,
                true,
                0xFF00_FF00,
                true
            )
        );
        assert!(host.apply(A::Delete));
        assert_eq!(host.selected, Some(0));
        let mut spirit = Rule {
            identifier: 2927,
            agent_types: type_bit(AgentType::Npc),
            ..Rule::default()
        };
        assert_eq!(
            row(&spirit, en(&std::collections::BTreeMap::new(), &[])),
            "NPC #2927"
        );
        assert!(edit(&mut spirit, A::Edit(1, "1.5".to_owned())));
        assert!(spirit.override_scale);
        assert!(!edit(&mut spirit, A::Edit(1, "-1".to_owned())));
        assert!(edit(&mut spirit, A::Edit(2, "-0.5".to_owned())));
        assert!(spirit.override_brightness && (spirit.brightness + 0.5).abs() < f32::EPSILON);
        assert!(!edit(&mut spirit, A::Edit(2, "2".to_owned())), "past 1");
        assert!(edit(&mut spirit, A::Edit(2, String::new())), "override off");
        assert!(!spirit.override_brightness);
        assert!(edit(&mut spirit, A::CircleFilled(false)));
        assert!(edit(&mut spirit, A::Edit(3, "12".to_owned())));
        assert_eq!(
            (spirit.circle.filled, spirit.circle.line_thickness),
            (false, 12.0)
        );
        assert!(edit(&mut spirit, A::Selectable(false)));
        assert!(!spirit.selectable);
        // The state rows.
        assert!(edit(&mut spirit, A::State(2, 2)), "Dead state: Alive");
        assert!(edit(&mut spirit, A::State(4, 1)), "Combat: In combat");
        assert!(edit(&mut spirit, A::OutpostOnly(true)));
        assert_eq!(
            (spirit.dead, spirit.combat, spirit.outpost_only),
            (
                eden_client::qol::agent_appearance::Tri::No,
                eden_client::qol::agent_appearance::Tri::Yes,
                true
            )
        );
        assert_eq!(super::rule_view(&spirit).states, [0, 0, 2, 0, 1, 0, 0]);
        // The right column.
        assert!(edit(&mut spirit, A::Allegiance(3, true)), "Spirit/Pet");
        assert!(edit(&mut spirit, A::Allegiance(2, true)), "Enemy");
        assert_eq!(
            spirit.allegiances,
            allegiance_bit(allegiance::SPIRIT_PET) | allegiance_bit(allegiance::ENEMY)
        );
        assert_eq!(
            super::rule_view(&spirit).allegiances,
            [false, false, true, true, false, false]
        );
        assert!(edit(&mut spirit, A::Allegiance(3, false)));
        assert!(edit(&mut spirit, A::Allegiance(2, false)));
        assert_eq!(spirit.allegiances, 0);
        assert!(edit(&mut spirit, A::More(2, 4)), "Language: German");
        assert_eq!(spirit.match_language, 3);
        assert!(edit(&mut spirit, A::More(2, 0)));
        assert!(edit(&mut spirit, A::Text(3, "0xFF112233".to_owned())));
        assert!((spirit.override_border_color && spirit.border_color == 0xFF11_2233));
        assert!(edit(&mut spirit, A::Text(2, "248, 77".to_owned())));
        assert_eq!(spirit.map_ids, vec![248, 77]);
        assert!(
            !edit(&mut spirit, A::Text(4, "500".to_owned())),
            "past 100: unchanged"
        );
        assert!(edit(&mut spirit, A::Stop(true)));
        let v = super::rule_view(&spirit);
        assert_eq!(v.more, [0, 0, 0]);
        assert_eq!(v.texts[2], "248, 77");
    }

    /// `DefaultLabel`'s parts in order, joined by commas; the Label box
    /// names the row, the Group box keeps the group. Catches a part dropped or
    /// out of order, the relation left off a player rule, or the Label / Group
    /// boxes not written.
    #[test]
    fn a_rule_row_is_its_label_else_default_label() {
        use eden_client::qol::agent_appearance::{Relation, TargetState, Tri};
        let mut r = Rule {
            agent_types: type_bit(AgentType::Player),
            relation: Relation::Friend,
            identifier: 7,
            allegiances: allegiance_bit(allegiance::ALLY),
            profession: 3,
            boss: Tri::No,
            dead: Tri::Yes,
            outpost_only: true,
            match_name: "Ab".to_owned(),
            target: TargetState::Marked,
            ..Rule::default()
        };
        let none = std::collections::BTreeMap::new();
        // "[Marked]" would pass 64 characters: left out.
        assert_eq!(
            row(&r, en(&none, &[])),
            "Player (Friend) #7, Ally, Monk, Not boss, Dead, Outpost, \"Ab\""
        );
        // The profession in the game's language once it has decoded.
        let mut de = vec![String::new(); 11];
        de[3] = "Mönch".to_owned();
        assert!(row(&r, en(&none, &de)).contains(", Mönch, "));
        r.outpost_only = false;
        assert!(row(&r, en(&none, &[])).ends_with("Dead, \"Ab\", [Marked]"));
        assert_eq!(row(&Rule::default(), en(&none, &[])), "Any");
        let two = Rule {
            agent_types: type_bit(AgentType::Item) | type_bit(AgentType::Gadget),
            allegiances: allegiance_bit(allegiance::ALLY) | allegiance_bit(allegiance::ENEMY),
            ..Rule::default()
        };
        assert_eq!(row(&two, en(&none, &[])), "Item, Gadget, Ally, Enemy");
        assert!(edit(&mut r, A::Text(7, "Mine".to_owned())));
        assert!(edit(&mut r, A::Text(8, "Farming".to_owned())));
        assert_eq!(
            (row(&r, en(&none, &[])).as_str(), r.group.as_str()),
            ("Mine", "Farming")
        );
        let v = super::rule_view(&r);
        assert_eq!(
            (v.texts[7].as_str(), v.texts[8].as_str()),
            ("Mine", "Farming")
        );
    }

    /// A row in another language: the window's own texts, the parts counted in
    /// characters (in bytes the Russian row would lose its last parts).
    /// Fails when `LABEL_MAX` counts bytes.
    #[test]
    fn a_rule_row_is_in_the_shown_language() {
        use eden_client::qol::agent_appearance::{Relation, TargetState, Tri};
        let r = Rule {
            agent_types: type_bit(AgentType::Player),
            relation: Relation::Friend,
            allegiances: allegiance_bit(allegiance::ENEMY),
            dead: Tri::Yes,
            override_text_color: true,
            target: TargetState::Marked,
            ..Rule::default()
        };
        let none = std::collections::BTreeMap::new();
        let mut texts = en(&none, &[]);
        texts.language = Language(10);
        assert_eq!(
            row(&r, texts),
            "Игрок (Друг), Враг, Мёртв, Табличка имени, [Отмечен]"
        );
        texts.language = Language(3);
        assert_eq!(
            row(&r, texts),
            "Spieler (Freund), Feind, Tot, Namensschild, [Markiert]"
        );
    }

    /// `DefaultLabel`: a spirit rule's row shows its encoded name decoded
    /// (`client_ids`' spirit name), quoted; a name past 32 characters is cut
    /// with `...`; before it decodes the row keeps the first hex word. Catches
    /// the decoded name ignored or uncut.
    #[test]
    fn a_rule_row_shows_its_encoded_name_decoded() {
        use eden_client::qol::agent_appearance::SPIRITS;
        let (units, _) = SPIRITS.first().copied().expect("a spirit");
        let spirit = Rule {
            enc_name: units.to_vec(),
            ..Rule::default()
        };
        let mut decoded = std::collections::BTreeMap::new();
        assert_eq!(row(&spirit, en(&decoded, &[])), "\"0xF8E\u{2026}\"");
        decoded.insert(units.to_vec(), "Spirit of Extinction".to_owned());
        assert_eq!(row(&spirit, en(&decoded, &[])), "\"Spirit of Extinction\"");
        decoded.insert(units.to_vec(), "A".repeat(40));
        assert_eq!(
            row(&spirit, en(&decoded, &[])),
            format!("\"{}...\"", "A".repeat(29))
        );
    }

    /// The block shows GWToolbox's defaults and
    /// each box sets its pref, out-of-range text none. Fails when
    /// `default_edit` takes a thickness past 100.
    #[test]
    fn appearance_defaults_edit_their_prefs() {
        use eden_client::options::{EdenPref as P, OptionsPrefs};
        let v = defaults_view(&OptionsPrefs::new());
        assert_eq!(v.shape, 0);
        assert_eq!(
            v.texts,
            [
                "100",
                "0xFFFFFFFF",
                "0",
                "50",
                "0x001E1E1E",
                "0x00505050",
                "5"
            ]
            .map(str::to_owned)
        );
        let text = |k, t: &str| default_edit(&A::DefaultText(k, t.to_owned()));
        assert_eq!(text(0, "150"), Some((P::AppearanceDefaultSize, 150)));
        assert_eq!(text(0, "0"), None, "the size is at least 1");
        assert_eq!(
            text(1, "0xFF102030"),
            Some((P::AppearanceDefaultColour, 0xFF10_2030))
        );
        assert_eq!(text(3, "12.6"), Some((P::AppearanceTargetBorder, 13)));
        assert_eq!(text(2, "101"), None, "past the slider");
        assert_eq!(text(5, "zz"), None);
        assert_eq!(
            default_edit(&A::DefaultShape(3)),
            Some((P::AppearanceDefaultShape, 4))
        );
        assert_eq!(default_edit(&A::DefaultShape(4)), None, "no fifth shape");
        assert_eq!(
            default_edit(&A::DefaultCircleFilled(false)),
            Some((P::AppearanceCircleFilled, 0))
        );
        assert_eq!(text(6, "12"), Some((P::AppearanceCircleLine, 12)));
        assert_eq!(text(6, "101"), None);
        assert_eq!(default_edit(&A::Add), None);
    }

    /// A pick in Default Color's picker sets its pref,
    /// one in the rule's Color its colour. Fails when the window does not map a
    /// picked field to its hex edit's text.
    #[test]
    fn appearance_colour_picks_write_the_pref_and_the_rule() {
        use eden_client::options::{EdenPref as P, OptionsPrefs};
        use eden_ui::game::Notify;
        use eden_ui::game::agent_appearance_window::AppearanceWindow;
        use eden_ui::game::widgets::colour_pick::{ColourButton, ColourPopup};
        let mut tree = eden_ui::game::test_support::tree([1280, 800]);
        let mut host = QolAppearance {
            rules: Some(vec![Rule::default()]),
            selected: Some(0),
            ..QolAppearance::default()
        };
        let prefs = OptionsPrefs::new();
        let w = AppearanceWindow::open(&mut tree, &host.view(&prefs, None));
        let (default_colour, rule_colour) = (w.defaults.texts[1], w.edits[0]);
        host.window = Some(w);
        let mut pick = |tree: &mut eden_ui::game::Tree, edit, value| {
            let field = tree.parent(edit).expect("the field");
            assert!(tree.control_mut::<ColourButton>(field).is_some());
            assert!(!host.on_notify(tree, Notify::Activated(field)), "opens");
            let popup = tree.popup_of(field).expect("the picker");
            if let Some(p) = tree.control_mut::<ColourPopup>(popup) {
                p.set_value(value);
            }
            assert!(host.on_notify(tree, Notify::Activated(popup)));
            host.actions.pop().expect("an action")
        };
        let a = pick(&mut tree, default_colour, 0xFF10_2030);
        assert_eq!(a, A::DefaultText(1, "0xFF102030".to_owned()));
        assert_eq!(
            default_edit(&a),
            Some((P::AppearanceDefaultColour, 0xFF10_2030))
        );
        let a = pick(&mut tree, rule_colour, 0xFF00_FF00);
        assert_eq!(a, A::Edit(0, "0xFF00FF00".to_owned()));
        assert!(host.apply(a));
        let r = &host.rules.as_ref().expect("rules")[0];
        assert_eq!((r.color, r.override_color), (0xFF00_FF00, true));
    }

    /// The filter narrows the rows by label or
    /// group, a row picks the rule under it, and a filtered-out selection
    /// moves to the first shown; the preview reads the chosen layer.
    /// Fails when `Select` takes the row as the rule's index.
    #[test]
    fn appearance_filter_picks_through_the_shown_rows() {
        use eden_client::options::OptionsPrefs;
        let mut host = QolAppearance {
            rules: Some(vec![
                Rule {
                    name: "Spirits".to_owned(),
                    ..Rule::default()
                },
                Rule {
                    name: "Bosses".to_owned(),
                    group: "Foes".to_owned(),
                    ..Rule::default()
                },
                Rule {
                    name: "Chests".to_owned(),
                    ..Rule::default()
                },
            ]),
            selected: Some(0),
            ..QolAppearance::default()
        };
        assert!(!host.apply(A::Filter("FOE".to_owned())));
        assert_eq!(host.selected, Some(1), "the spirits are hidden");
        let prefs = OptionsPrefs::new();
        let v = host.view(&prefs, None);
        assert_eq!(v.rows, ["Bosses"]);
        assert_eq!(v.selected.as_ref().map(|(i, _)| *i), Some(0));
        assert_eq!(v.preview.lines, ["No target selected"]);
        host.apply(A::Filter("s".to_owned()));
        assert_eq!(
            host.view(&prefs, None).rows,
            ["Spirits", "Bosses", "Chests"]
        );
        host.apply(A::Select(2));
        assert_eq!(host.selected, Some(2));
        host.apply(A::Filter("che".to_owned()));
        host.apply(A::Select(0));
        assert_eq!(host.selected, Some(2), "row 0 of the filtered list");
        host.apply(A::PreviewLayer(9));
        assert_eq!(host.preview_layer, 4);
    }

    /// Move up / down swap the selected rule with
    /// its neighbour (not past the ends) and keep it selected; Restore
    /// Defaults seeds GWToolbox's rules and clears the filter. Fails when
    /// `MoveUp` does not move the selection.
    #[test]
    fn appearance_move_and_restore_defaults() {
        let named = |n: &str| Rule {
            name: n.to_owned(),
            ..Rule::default()
        };
        let mut host = QolAppearance {
            rules: Some(vec![named("a"), named("b"), named("c")]),
            selected: Some(1),
            ..QolAppearance::default()
        };
        assert!(host.apply(A::MoveUp));
        assert_eq!(host.selected, Some(0));
        assert!(!host.apply(A::MoveUp), "already first");
        assert!(host.apply(A::MoveDown));
        assert!(host.apply(A::MoveDown));
        assert!(!host.apply(A::MoveDown), "already last");
        let order: Vec<_> = host
            .rules
            .as_ref()
            .expect("rules")
            .iter()
            .map(|r| r.name.clone())
            .collect();
        assert_eq!(order, ["a", "c", "b"]);
        host.apply(A::Filter("zz".to_owned()));
        assert!(host.apply(A::RestoreDefaults));
        assert_eq!(
            host.rules.as_deref(),
            Some(&eden_client::qol::agent_appearance::default_rules(100.0)[..])
        );
        assert_eq!(host.filter, "");
        assert_eq!(host.selected, Some(0));
    }

    /// Clone puts the copy after its rule and selects it; a drag moves the
    /// rule to the dropped row's place in the whole list (rows as the
    /// filter shows them) with the selection on its rule; the bulk actions
    /// touch only the shown rules; Export writes the shown or every rule;
    /// an import appends and selects the first. Catches a clone at the end, a
    /// drag by row instead of rule, the selection left on the old index, a bulk
    /// action on a hidden rule, an import replacing.
    #[test]
    fn appearance_clone_drag_bulk_and_files() {
        use eden_client::qol::agent_appearance::rules_file::parse_import;
        use eden_ui::game::agent_appearance_window::BulkAction as B;
        let named = |n: &str| Rule {
            name: n.to_owned(),
            ..Rule::default()
        };
        let order = |host: &QolAppearance| -> Vec<String> {
            host.rules
                .as_ref()
                .expect("rules")
                .iter()
                .map(|r| r.name.clone())
                .collect()
        };
        let mut host = QolAppearance {
            rules: Some(vec![named("a1"), named("b"), named("a2"), named("a3")]),
            selected: Some(0),
            ..QolAppearance::default()
        };
        assert!(host.apply(A::Clone));
        assert_eq!(order(&host), ["a1", "a1", "b", "a2", "a3"]);
        assert_eq!(host.selected, Some(1));
        assert!(host.apply(A::Delete));
        host.apply(A::Filter("a".to_owned()));
        host.selected = Some(2);
        // Shown: a1 (0), a2 (2), a3 (3); a1 dragged onto a3's row.
        assert!(host.apply(A::Reorder(0, 2)));
        assert_eq!(order(&host), ["b", "a2", "a3", "a1"]);
        assert_eq!(host.selected, Some(1), "still on a2");
        assert!(!host.apply(A::Reorder(0, 9)), "no such row");
        assert!(host.apply(A::Bulk(B::Disable)));
        let active: Vec<bool> = host
            .rules
            .as_ref()
            .expect("rules")
            .iter()
            .map(|r| r.active)
            .collect();
        assert_eq!(active, [true, false, false, false], "b is hidden");
        assert!(!host.apply(A::Bulk(B::Disable)), "no change");
        if let Some(r) = host.rules.as_mut().and_then(|r| r.get_mut(1)) {
            r.layer = 2;
        }
        assert!(host.apply(A::Bulk(B::CopyLook)));
        let layers: Vec<usize> = host
            .rules
            .as_ref()
            .expect("rules")
            .iter()
            .map(|r| r.layer)
            .collect();
        assert_eq!(layers, [0, 2, 2, 2]);
        assert!(host.apply(A::Bulk(B::Enable)));
        assert!(
            !host.apply(A::Export) && !host.apply(A::Import),
            "the frame's"
        );
        let shown = parse_import(&host.export_text(true)).expect("exported");
        assert_eq!(
            shown.iter().map(|r| r.name.as_str()).collect::<Vec<_>>(),
            ["a2", "a3", "a1"]
        );
        assert_eq!(
            parse_import(&host.export_text(false)).expect("all").len(),
            4
        );
        assert!(host.append(vec![named("new")]));
        assert_eq!(order(&host), ["b", "a2", "a3", "a1", "new"]);
        assert_eq!(host.selected, Some(4));
        assert!(!host.append(Vec::new()));
    }

    /// `moved_index`: the selection follows its rule through a drag.
    #[test]
    fn a_dragged_rules_neighbours_shift_by_one() {
        use super::moved_index;
        assert_eq!(moved_index(0, 0, 3), 3);
        assert_eq!(moved_index(2, 0, 3), 1);
        assert_eq!(moved_index(2, 3, 1), 3);
        assert_eq!(moved_index(0, 3, 1), 0);
        assert_eq!(moved_index(4, 0, 3), 4);
    }
}
