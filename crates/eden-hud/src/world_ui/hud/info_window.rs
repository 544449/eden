//! GWToolbox's Info window (`Windows/InfoWindow.{h,cpp}`,
//! `upstream/dev`): the window and its sections Camera, Player, Target, Map,
//! Dialog and Enemy count, hidden by default (`EdenInfoWindow`), its close box
//! turning its switch off. Drawn in the client's look
//! (`eden_ui::game::info_window`).
//!
//! | here | GWToolbox |
//! |---|---|
//! | [`camera`] | "Camera" (`Draw` 1141–1148): position, look-at target, yaw / pitch, field of view, "Copy camera" ([`camera_line`]) |
//! | [`agent`] | `DrawAgentInfo` (337–487): agent id, x / y, model / player id, then "Advanced" |
//! | [`map`] | `DrawMapInfo` (151–218): ids, type, file id, name / description, then "Advanced" |
//! | [`dialog`] | "Dialog" (1169–1191): the body, the last reply, each option |
//! | [`enemies`] | "Enemy count" (1255–1294) |
//! | `EdenInfoShow*` | `Settings::show_player`, `show_target`, `show_map`, `show_dialog`, `show_mobcount`, `show_item`, `show_quest` (all on) |
//! | `lookup` | Lookup Map, Hovered Skill, Lookup Skill, Hovered Item, Item, Quest, Quoted Item |
//! | `debug` | Resign Log, Account Features, the message logs, props, textures, Frame Finder |
//! | [`top`] | `Draw` 1104–1138: the widget toggles (`show_widgets`), "Open Xunlai Chest" (`show_open_chest`) |
//! | the other rows | the dialog's "Send" (`Draw` 1179), the resign log's "Send" (`DrawResignlog` 502), "Player Info" / "Effects" (`DrawAgentInfo` 390–413), the map's "Mission Complete?", "Thumbnail ID", "Map Pos", "Calculated Pos" (`DrawMapInfo` 196–214), the quest's "Quest Entry:" (`GetQuestEntryGroupName`) |
//!
//! The words are GWToolbox's own (English, as its window). A coded string
//! (`EncInfoField`) shows as its words with every literal (a name) as
//! `<name>` (`WireText::redacted_words`, **OURS**: a coded string is
//! sealed; GWToolbox prints every unit). Yaw and pitch come from the eye and
//! the look-at point (Eden's camera is not the client's `GW::Camera`). **Not
//! reached** (Eden holds no such value here; the field is left out): name
//! properties, visual effects, attack speeds, model state, the skill. Width /
//! height (the pick cylinder), the weapon's item type, the animation state /
//! sequence / scale / length, the NPC skin / adjustment / appearance / coded
//! name. **Not built:** the target's world-map position, Hall of Monuments (a
//! web fetch). Speed, plane, the NPC file / flags, Guild Info, Buffs, the map
//! district and boundaries, a ground item's Item Info (the session's world
//! through `eden_world::agent_view::hud::info_agent_facts`).
//!
//! A button's or check box's press is keyed
//! ([`Items::button`], [`Items::check`]) with a number (a dialog id, a
//! player, a widget) and acted on at the next frame.
//!
//! Source: GWToolbox++ `InfoWindow.{h,cpp}`
//! (`upstream/dev`); GWCA `Constants.h` ranges, `AgentIDs.h` `DoA` ids.

use eden_feeds::wire_release::release_all;
use std::collections::BTreeSet;

use eden_client::agent_text::filter::LIVING_TYPE_WORD;
use eden_client::npc_dialog::Dialog;
use eden_client::options::{EdenPref, PrefId};
use eden_client::qol::travel::Here;
use eden_client::ui_missions::MissionNames;
use eden_client::ui_strings::{StringKey, StringService, WireHandle, WireText};
use eden_ui::game::info_window::{InfoItem, InfoWindow};
use eden_ui::game::{Notify, Resources, Tree};

use super::super::WorldUi;
use super::super::targeting::AgentFacts;

mod debug;
mod lookup;

/// `ModelID::DoA::SoulTormentor`, `VeilSoulTormentor` (GWCA `AgentIDs.h`).
const SOUL_TORMENTORS: [u32; 2] = [5256, 5232];
/// "Only in Domain of Anguish, within 1400 range".
const SOUL_RANGE_SQ: f32 = 1400.0 * 1400.0;
/// `MapID::Domain_of_Anguish`.
const DOMAIN_OF_ANGUISH: u32 = eden_client::completion::data::DOMAIN_OF_ANGUISH;
/// The model id's type tag (`0x2000_0000` NPC, `0x3000_0000` player).
const TAG_MASK: u32 = eden_client::target_bar::MODEL_TAG_MASK;

/// An NPC dialog's generation and option count (an appended option keeps the
/// generation).
type DialogKey = (u32, usize);

/// The window and its open headers.
#[derive(Debug, Default)]
pub(super) struct InfoWindowHost {
    window: Option<InfoWindow>,
    /// The headers open (`CollapsingHeader` / `TreeNodeEx`), by key.
    open: BTreeSet<&'static str>,
    /// Each shown item's header or button key, and its number.
    keys: Vec<Option<(&'static str, u32)>>,
    /// Headers pressed since the last frame (item index).
    pressed: Vec<usize>,
    /// The mission table (`GW::Map::GetMapInfo`).
    missions: Option<MissionNames>,
    /// The open dialog's option texts: its generation and option count (an
    /// appended option keeps the generation) and their handles.
    dialog_texts: Option<(DialogKey, Vec<Option<WireHandle>>)>,
    /// `last_hovered_skill_id`, `last_hovered_item_id`.
    last_skill: u32,
    last_item: u32,
    /// The shown items' coded names, by item.
    item_names: ShownTexts<u32>,
    /// The shown items' English names.
    en_names: eden_client::item_name::ItemNames,
    /// The props near the target, from the view.
    props: Vec<(u32, f32, [f32; 2])>,
    /// The shown agents' facts from the session's world
    /// ([`WorldUi::set_info_facts`]).
    facts: std::collections::BTreeMap<u32, eden_world::agent_view::hud::InfoAgentFacts>,
    /// Each shown guild's name (0) and tag (1), by index.
    guild_texts: ShownTexts<(u16, u8)>,
    /// Each shown title, by player number.
    title_texts: ShownTexts<u16>,
    /// Each shown NPC class's coded name, by tagged model id.
    class_texts: ShownTexts<u32>,
}

/// Coded texts submitted once, by what they name, until the window goes.
type ShownTexts<K> = std::collections::BTreeMap<K, (WireText, WireHandle)>;

/// The wire of `key`'s text. A text that changed (an identified item,
/// another player under the number) is submitted anew, the old one released.
fn shown_text<K: Ord>(
    texts: &mut ShownTexts<K>,
    service: &mut StringService,
    key: K,
    text: WireText,
) -> WireHandle {
    if let Some((shown, handle)) = texts.get(&key)
        && *shown == text
    {
        return *handle;
    }
    let handle = service.submit_wire(text.clone());
    if let Some((_, old)) = texts.insert(key, (text, handle)) {
        service.release(old);
    }
    handle
}

/// Gives every text of `texts` back.
fn release_texts<K: Ord>(texts: &mut ShownTexts<K>, service: &mut StringService) {
    for (_, handle) in std::mem::take(texts).into_values() {
        service.release(handle);
    }
}

impl InfoWindowHost {
    /// A notify on the window: a map picker's, or a header pressed; `true`
    /// when taken.
    pub(super) fn on_notify(&mut self, tree: &mut Tree, notify: Notify) -> bool {
        if self
            .window
            .as_mut()
            .is_some_and(|w| w.on_picker_notify(tree, notify))
        {
            return true;
        }
        let Some(i) = self.window.as_ref().and_then(|w| w.on_notify(notify)) else {
            return false;
        };
        self.pressed.push(i);
        true
    }

    /// Input `label`'s typed number, if one.
    fn typed(&self, tree: &mut Tree, label: &str) -> Option<u32> {
        let w = self.window.as_ref()?;
        w.input(tree, label).trim().parse().ok()
    }

    fn release(&mut self, service: &mut StringService) {
        release_texts(&mut self.item_names, service);
        self.en_names.release(service);
        release_texts(&mut self.class_texts, service);
        release_texts(&mut self.guild_texts, service);
        release_texts(&mut self.title_texts, service);
        self.set_dialog(None, service);
    }

    /// The open dialog's option texts: submitted when it changed, the old
    /// ones released. The window's other texts stay.
    fn set_dialog(&mut self, dialog: Option<&Dialog>, service: &mut StringService) {
        let key = dialog.map(|d| (d.generation, d.options.len()));
        if self.dialog_texts.as_ref().map(|(k, _)| *k) == key {
            return;
        }
        if let Some((_, handles)) = self.dialog_texts.take() {
            release_all(service, handles.into_iter().flatten());
        }
        self.dialog_texts = dialog.zip(key).map(|(d, key)| {
            let texts = d.options.iter().map(|o| o.text.clone());
            let handles = texts.map(|t| t.map(|t| service.submit_wire(t))).collect();
            (key, handles)
        });
    }
}

/// The items built for one frame, with each header's key.
#[derive(Default)]
struct Items {
    items: Vec<InfoItem>,
    keys: Vec<Option<(&'static str, u32)>>,
}

impl Items {
    /// A header; whether it is open.
    fn header(&mut self, open: &BTreeSet<&'static str>, key: &'static str, title: &str) -> bool {
        let is_open = open.contains(key);
        self.items.push(InfoItem::Header {
            title: title.to_owned(),
            open: is_open,
        });
        self.keys.push(Some((key, 0)));
        is_open
    }

    /// `InfoField(label, value)`.
    fn field(&mut self, label: &str, value: impl Into<String>) {
        self.items.push(InfoItem::Field {
            label: label.to_owned(),
            value: value.into(),
        });
        self.keys.push(None);
    }

    /// A small button keyed `key` (`btn:…`);
    /// with `arg`, `after` beside it.
    fn button(&mut self, label: &str, after: &str, (key, arg): (&'static str, u32)) {
        self.items.push(InfoItem::Button {
            label: label.to_owned(),
            after: after.to_owned(),
            wide: false,
        });
        self.keys.push(Some((key, arg)));
    }

    /// A button across the view (`Button(label, {-1, 0})`).
    fn wide_button(&mut self, label: &str, key: &'static str) {
        self.items.push(InfoItem::Button {
            label: label.to_owned(),
            after: String::new(),
            wide: true,
        });
        self.keys.push(Some((key, 0)));
    }

    /// A check box (`Checkbox`) keyed `key` (`chk:…`), `arg`.
    fn check(&mut self, label: &str, on: bool, (key, arg): (&'static str, u32)) {
        self.items.push(InfoItem::Check {
            label: label.to_owned(),
            on,
        });
        self.keys.push(Some((key, arg)));
    }

    /// An input (`InputInt`).
    fn input(&mut self, label: &str) {
        self.items.push(InfoItem::Input {
            label: label.to_owned(),
        });
        self.keys.push(None);
    }

    /// GWToolbox's `MapPicker`.
    fn map_picker(&mut self, label: &str) {
        self.items.push(InfoItem::MapPicker {
            label: label.to_owned(),
        });
        self.keys.push(None);
    }

    /// `ImGui::Text`.
    fn text(&mut self, text: impl Into<String>) {
        self.items.push(InfoItem::Text(text.into()));
        self.keys.push(None);
    }

    /// `FileIdField(label, id)`: the id's coded units, then its value.
    fn file_id(&mut self, label: &str, id: u32) {
        self.field(
            label,
            units_text(&eden_client::npc_dialog::string_units(id)),
        );
        self.field(&format!("{label} (File ID)"), format!("0x{id:X}"));
    }
}

/// `GetIdsFromFileId`: the file id's two coded units.
fn file_hash(id: u32) -> [u32; 2] {
    let n = id.saturating_sub(1);
    [
        n.rem_euclid(0xff00).saturating_add(0x100),
        n.div_euclid(0xff00).saturating_add(0x100),
    ]
}

/// `EncInfoField`'s text: each unit as `0x%X `.
fn units_text(units: &[u16]) -> String {
    use std::fmt::Write as _;
    units.iter().fold(String::new(), |mut out, u| {
        let _ = write!(out, "0x{u:X} ");
        out
    })
}

/// "Camera": `position`, `look_at_target`, yaw / pitch (from the two points).
fn camera(out: &mut Items, cam: Option<eden_client::pick::PickCamera>) {
    let Some(c) = cam else {
        return;
    };
    let [ex, ey, ez] = c.eye;
    let [tx, ty, tz] = c.target;
    out.field("Position", format!("{ex:.2}, {ey:.2}, {ez:.2}"));
    out.field("Target", format!("{tx:.2}, {ty:.2}, {tz:.2}"));
    let [dx, dy, dz] = [tx - ex, ty - ey, tz - ez];
    let yaw = dy.atan2(dx);
    let pitch = (-dz).atan2(dx.hypot(dy));
    out.field("Yaw/Pitch", format!("{yaw:.2}, {pitch:.2}"));
    let fov = c.fov_y_radians.to_degrees();
    out.field("Field of view", format!("{fov:.1} degrees"));
    out.button("Copy camera", "", ("btn:camera_copy", 0));
}

/// "Copy camera"'s line: the map, the eye, the look-at target and the
/// vertical field of view in degrees.
fn camera_line(map: u32, c: &eden_client::pick::PickCamera) -> String {
    let [ex, ey, ez] = c.eye;
    let [tx, ty, tz] = c.target;
    let fov = c.fov_y_radians.to_degrees();
    format!("map {map} eye {ex:.2} {ey:.2} {ez:.2} target {tx:.2} {ty:.2} {tz:.2} fov {fov:.1}")
}

/// One of [`AgentView::effects`]: effect id, attribute level, skill,
/// seconds left.
pub(super) type EffectRow = (u32, i32, u32, Option<f32>);

/// What [`agent`] shows of one agent.
pub(super) struct AgentView {
    pub(super) id: u32,
    pub(super) facts: Option<AgentFacts>,
    /// Its type-tagged model id.
    pub(super) model: Option<u32>,
    /// A player's character: its player number.
    pub(super) player: Option<u32>,
    pub(super) name: Option<String>,
    pub(super) level: u32,
    pub(super) professions: (u8, u8),
    /// The observing agent's `x, y` (the distance).
    pub(super) from: Option<[f32; 2]>,
    /// The player's world-map position (the Player section only).
    pub(super) world_map: Option<[f32; 2]>,
    /// The controlled agent's effects (`is_player`'s
    /// "Effects"): effect id, attribute level, skill, seconds left.
    pub(super) effects: Option<Vec<EffectRow>>,
    /// The session world's facts (speed, plane, NPC class,
    /// guild).
    pub(super) world: eden_world::agent_view::hud::InfoAgentFacts,
    /// The controlled agent's upkeeps (`is_player`'s
    /// "Buffs"): skill, target.
    pub(super) buffs: Option<Vec<(u32, u32)>>,
    /// Its guild's decoded name and tag.
    pub(super) guild: Option<(String, String)>,
    /// A ground item's reservation owner.
    pub(super) owner: Option<u32>,
    /// A player's displayed title, decoded.
    pub(super) title: Option<String>,
    /// Its NPC class's name (`86`'s), decoded.
    pub(super) class_name: Option<String>,
}

/// [`agent`]'s node keys: "Player Info", "Effects",
/// "Advanced".
struct AgentKeys {
    player: &'static str,
    guild: &'static str,
    effects: &'static str,
    buffs: &'static str,
    advanced: &'static str,
}

/// [`agent`]'s "Player Info", "Guild Info", "Effects" and "Buffs" nodes.
fn agent_sections(
    out: &mut Items,
    open: &BTreeSet<&'static str>,
    keys: &AgentKeys,
    a: &AgentView,
    living: bool,
) {
    // "Player Info" (a player's character): its name
    // ("Addr" and "Current Title" are not reached).
    if a.player.is_some() && living && out.header(open, keys.player, "Player Info") {
        out.field("Name", a.name.clone().unwrap_or_default());
        // `title_tiers[active_title_tier]`'s name (`244`'s
        // tier, `243`'s row).
        if let Some(title) = &a.title {
            out.field("Current Title", title.clone());
        }
    }
    // "Guild Info" (`DrawGuildInfo`; "Addr" is n/a).
    if let Some(g) = &a.world.guild
        && out.header(open, keys.guild, "Guild Info")
    {
        let (name, tag) = a.guild.clone().unwrap_or_default();
        out.field("Name", format!("{name} [{tag}]"));
        let side = if g.faction != 0 { "Luxon" } else { "Kurzick" };
        out.field("Faction", format!("{} ({side})", g.points));
    }
    // "Effects" (the controlled agent's, `is_player`).
    if let Some(effects) = &a.effects
        && out.header(open, keys.effects, "Effects")
    {
        for &(id, level, skill, left) in effects {
            let secs = left.map_or(0.0, f32::floor);
            out.text(format!(
                "id: {id} | attrib level: {level} | skill: {skill} | duration: {secs:.0}"
            ));
        }
    }
    // "Buffs" (the controlled agent's upkeeps).
    if let Some(buffs) = &a.buffs
        && out.header(open, keys.buffs, "Buffs")
    {
        for &(skill, target) in buffs {
            if target == 0 {
                out.text(format!("id: {skill}"));
            } else {
                out.text(format!("id: {skill}  target: {target}"));
            }
        }
    }
}

/// `DrawAgentInfo`, `keys` keying its nodes.
fn agent(out: &mut Items, open: &BTreeSet<&'static str>, keys: &AgentKeys, a: &AgentView) {
    out.field("Agent ID", a.id.to_string());
    if let Some(f) = a.facts {
        out.field("X pos", format!("{:.2}", f.position[0]));
        out.field("Y pos", format!("{:.2}", f.position[1]));
    }
    if let Some([x, y]) = a.world_map {
        out.field("World Map X pos", format!("{x:.2}"));
        out.field("World Map Y pos", format!("{y:.2}"));
    }
    // `sqrt(move_x² + move_y²)` and its share of 288 (the
    // run speed), from the shown copy's velocity.
    if let Some([vx, vy]) = a.world.velocity {
        let speed = vx.hypot(vy);
        let rel = if speed > 0.0 { speed / 288.0 } else { 0.0 };
        out.field("Speed (Relative)", format!("{speed:.2} ({rel:.2}) "));
    }
    let living = a.facts.is_some_and(|f| f.type_word == LIVING_TYPE_WORD);
    if living {
        match a.player {
            Some(p) => out.field("Player ID", p.to_string()),
            None => out.field("Model ID", a.model.map_or(0, |m| m & !TAG_MASK).to_string()),
        }
    }
    agent_sections(out, open, keys, a, living);
    if !out.header(open, keys.advanced, "Advanced") {
        return;
    }
    if let Some(name) = &a.name {
        out.field("Name", name.clone());
    }
    // The point's path plane.
    if let Some(plane) = a.world.plane {
        out.field("Plane", plane.to_string());
    }
    if let Some(f) = a.facts {
        out.field("Type", format!("0x{:X}", f.type_word));
        // The drawn model's pick cylinder (assumed to be `width1` / `height1`):
        // radius and height under the scale.
        if let Some([width, height]) = a.world.bounds {
            out.field("Width", format!("{width:.6}"));
            out.field("Height", format!("{height:.6}"));
        }
        if let Some(r) = f.facing {
            out.field("Rotation", format!("{r:.6}"));
        }
        let distance = a
            .from
            .map_or(0.0, |[x, y]| (f.position[0] - x).hypot(f.position[1] - y));
        out.field("Distance", format!("{distance:.2}"));
    }
    if living {
        out.field("Primary Prof", a.professions.0.to_string());
        out.field("Secondary Prof", a.professions.1.to_string());
        out.field("Level", a.level.to_string());
        if let Some(r) = a.facts.and_then(|f| f.relation) {
            out.field("Allegiance", format!("0x{:X}", r as u32));
        }
        // The lead weapon's item type, and the drawn pose's state and
        // sequence id (Eden's animator, assumed to be GWToolbox's
        // `animation_code` / `_id`), its speed scale (as `animation_scale`) and
        // its sequence's length in seconds at the authored speed (assumed to be
        // `animation_length`; 0 at rest).
        if let Some(weapon) = a.world.weapon {
            out.field("WeaponType", weapon.to_string());
        }
        if let Some((state, sequence, scale, length)) = a.world.animation {
            out.field("Animation code", format!("0x{state:X}"));
            out.field("Animation id", format!("0x{:X}", sequence.unwrap_or(0)));
            out.field("Animation scale", format!("{scale:.3}"));
            out.field("Animation length", format!("{:.3}", length.unwrap_or(0.0)));
        }
    }
    // A ground item (`AgentItem`): its owner and item id
    // (the identity's model id is the item's).
    if a.model.is_some() && a.owner.is_some() {
        out.field("Owner", a.owner.unwrap_or(0).to_string());
        out.field("ItemId", a.model.unwrap_or(0).to_string());
    }
    // The NPC block (`86`'s file and flags, `87`'s first
    // piece); `86`'s skin, adjustment, appearance and name.
    if let Some(npc) = a.world.npc {
        out.field("NPC ID", a.model.map_or(0, |m| m & !TAG_MASK).to_string());
        out.field("NPC Model File ID", format!("0x{:X}", npc.model_file_id));
        if let Some((words, _)) = &a.world.class {
            out.field("NPC Skin File ID", format!("0x{:X}", words.skin_file_id));
            out.field("NPC Adjustment", format!("0x{:X}", words.adjustment));
            out.field("NPC Appearance", format!("0x{:X}", words.appearance));
        }
        if npc.model_file_data != 0 {
            out.field("NPC ModelFile", format!("0x{:X}", npc.model_file_data));
        }
        out.field("NPC Flags", format!("0x{:X}", npc.flags));
        if let Some(name) = &a.class_name {
            out.field("NPC Name", name.clone());
        }
    }
}

/// The session's district, map rect and loaded map file id (`InfoWindow`'s
/// `mapfile`, from `kLoadMapContext`): the "Map" section's only.
type MapSession = (Option<u32>, Option<[f32; 4]>, Option<u32>);

/// `DrawMapInfo(map_id)` with the map's `here` and table row; `complete`
/// is `GetMissionState(map, hard mode)` when the character's record is known.
fn map(
    out: &mut Items,
    open: &BTreeSet<&'static str>,
    advanced: &'static str,
    (here, complete): (Here, Option<u8>),
    (district, bounds, map_file): MapSession,
    missions: &MissionNames,
    text: &mut dyn FnMut(u32) -> Option<String>,
) {
    let m = u16::try_from(here.mission).ok();
    out.field("Map ID", here.mission.to_string());
    out.field("Map Region", here.district.0.to_string());
    // The instance id, the session's only.
    if let Some(d) = district {
        out.field("Map District", d.to_string());
    }
    out.field(
        "Map Type",
        if here.outpost {
            "Outpost"
        } else {
            "Explorable"
        },
    );
    // The loaded map's file (GWToolbox's `mapfile`), not the mission table's;
    // the session's only.
    if let Some(file) = map_file {
        out.file_id("Map File ID", file);
    }
    for (label, id) in [
        ("Name", m.and_then(|m| missions.name_id(m))),
        ("Desc", m.and_then(|m| missions.desc_id(m))),
    ] {
        let Some(id) = id.filter(|&i| i != 0) else {
            continue;
        };
        out.file_id(&format!("{label} Enc"), id);
        out.field(label, text(id).unwrap_or_default());
    }
    if !out.header(open, advanced, "Advanced") {
        return;
    }
    let Some(m) = m else {
        return;
    };
    for (label, value) in [
        ("Campaign", missions.chapter(m)),
        ("Continent", missions.continent(m)),
        ("Region", missions.region(m)),
        ("Type", missions.kind_flags(m).map(|k| k.0)),
    ] {
        if let Some(v) = value {
            out.field(label, v.to_string());
        }
    }
    if let Some(state) = complete {
        out.field("Mission Complete?", state.to_string());
    }
    if let Some((_, flags)) = missions.kind_flags(m) {
        out.field("Flags", format!("0x{flags:X}"));
    }
    if let Some(t) = missions.thumbnail(m) {
        out.field("Thumbnail ID", t.to_string());
    }
    // The map's rect (assumed the `MapContext` start / end GWToolbox prints),
    // the session map's only.
    if let Some([x0, y0, x1, y1]) = bounds {
        out.field(
            "Map Boundaries",
            format!("{x0:.0}, {y0:.0}, {x1:.0}, {y1:.0}"),
        );
    }
    if let Some(([x, y], icons)) = missions.world_map(m) {
        out.field("Map Pos", format!("{x}.00, {y}.00"));
        out.field("Calculated Pos", calculated_pos([x, y], icons));
    }
}

/// `DrawMapInfo`'s "Calculated Pos": the map position, else the first icon
/// rect's middle, else the second's (integer halves, as GWToolbox's).
fn calculated_pos(pos: [u32; 2], icons: [[u32; 4]; 2]) -> String {
    let mid = |[x0, y0, x1, y1]: [u32; 4]| {
        let half = |a: u32, b: u32| {
            let (a, b) = (i64::from(a), i64::from(b));
            // `/ 2` truncating toward zero, as GWToolbox's.
            a.saturating_add(b.saturating_sub(a).checked_div(2).unwrap_or(0))
        };
        [half(x0, x1), half(y0, y1)]
    };
    let mut p = [i64::from(pos[0]), i64::from(pos[1])];
    for rect in icons {
        if p[0] == 0 {
            p = mid(rect);
        }
    }
    format!("{}.00, {}.00", p[0], p[1])
}

/// `ToolboxUtils::GetMissionState(map, completed, bonus)`: 0 unless a
/// mission outpost (5), faction challenge (6) or dungeon; else Primary (1)
/// when completed, Expert (2) when the bonus is; in Factions and Nightfall
/// Master (4) is the bonus, Expert the completion, Primary either. A mission's
/// own map (14) reads 0, as in GWToolbox and the client's
/// hard-mode mission-complete test (types 5 and 6 only).
fn mission_state(kind: u32, campaign: u32, complete: bool, bonus: bool) -> u8 {
    use eden_client::completion::data::{campaign as c, region_type as t};
    /// GWCA `RegionType::Dungeon`.
    const DUNGEON: u32 = 18;
    if !matches!(kind, t::COOPERATIVE_MISSION | t::MISSION_OUTPOST | DUNGEON) {
        return 0;
    }
    let (primary, expert, master) = if matches!(campaign, c::FACTIONS | c::NIGHTFALL) {
        (complete || bonus, complete, bonus)
    } else {
        (complete, bonus, false)
    };
    u8::from(primary) | (u8::from(expert) << 1) | (u8::from(master) << 2)
}

/// `GetMissionState(mission, hard)` over a character's four mission bit
/// arrays (primary, secondary, hard-mode primary, hard-mode secondary).
fn record_mission_state(
    missions: &MissionNames,
    bits: &[Vec<u32>],
    mission: u32,
    hard: bool,
) -> Option<u8> {
    let m = u16::try_from(mission).ok()?;
    let (kind, _) = missions.kind_flags(m)?;
    let campaign = missions.chapter(m)?;
    let [done, bonus] =
        if hard { [2, 3] } else { [0, 1] }.map(|i| bits.get(i).is_some_and(|w| bit(w, mission)));
    Some(mission_state(kind, campaign, done, bonus))
}

/// Bit `id` of a completion bit array.
fn bit(words: &[u32], id: u32) -> bool {
    usize::try_from(id.div_euclid(32))
        .ok()
        .and_then(|i| words.get(i))
        .is_some_and(|w| w >> (id % 32) & 1 != 0)
}

/// The window's top (`Draw` 1104–1138): GWToolbox's widget
/// toggles (each enabled widget's `visible`, by `Name()`; Eden: every
/// widget, its switch) and "Open Xunlai Chest".
fn top(out: &mut Items, prefs: &eden_client::options::OptionsPrefs, [widgets, chest]: [bool; 2]) {
    if widgets {
        for (i, w) in eden_client::qol::main_window::WIDGETS.iter().enumerate() {
            let eden_client::qol::main_window::Target::Window(pref) = w.target else {
                continue;
            };
            let on = prefs.get(PrefId::Eden(pref)) != 0;
            out.check(w.name, on, ("chk:widget", u32::try_from(i).unwrap_or(0)));
        }
    }
    if chest {
        out.wide_button("Open Xunlai Chest", "btn:chest");
    }
}

/// One dialog option as [`dialog`] shows it.
pub(super) struct OptionView {
    pub(super) icon: u32,
    pub(super) encoded: String,
    pub(super) text: String,
    pub(super) id: u32,
}

/// "Dialog": the body, the last reply, the options.
fn dialog(out: &mut Items, body: Option<String>, last: u32, options: &[OptionView]) {
    out.field("Dialog Body", body.unwrap_or_default());
    out.field("Last Dialog", format!("0x{last:X}"));
    out.text("Available NPC Dialogs:");
    for o in options {
        // "Send" (`DialogModule::SendDialog`, as `/dialog`).
        out.button("Send", "", ("btn:dialog_send", o.id));
        out.field("Icon", format!("0x{:X}", o.icon));
        out.field("Encoded", o.encoded.clone());
        out.field(&o.text, format!("0x{:X}", o.id));
    }
}

/// "Enemy count": `[cast, spirit, compass, souls]`.
fn enemies(out: &mut Items, counts: [u32; 4], doa: bool) {
    let [cast, spirit, compass, souls] = counts;
    if doa {
        out.text(format!("{souls} Soul Tormentors"));
    }
    out.text(format!("{cast} foes in casting range"));
    out.text(format!("{spirit} foes in spirit range"));
    out.text(format!("{compass} foes in compass range"));
}

impl WorldUi {
    /// The buttons and check boxes pressed since the last
    /// frame (info-c's "Reset"s are `debug`'s).
    fn info_actions(&mut self, tree: &mut Tree, actions: &[(&'static str, u32)], explorable: bool) {
        use eden_client::qol::main_window::{Target, WIDGETS};
        for &(key, arg) in actions {
            match key {
                // A widget's `visible`.
                "chk:widget" => {
                    let i = usize::try_from(arg).unwrap_or(usize::MAX);
                    if let Some(Target::Window(pref)) = WIDGETS.get(i).map(|w| w.target) {
                        let on = self.options.prefs().get(PrefId::Eden(pref)) != 0;
                        self.options.set_pref(PrefId::Eden(pref), u32::from(!on));
                    }
                }
                // `OpenXunlaiWindow`: opens, as `/chest` does once the map
                // is ready (an open one stays).
                "btn:chest" => {
                    let ready =
                        self.alcohol.mission().is_some() && self.party_host.controlled().is_some();
                    if ready && !self.inventory_host.storage_shown() {
                        let _ = self.inventory_host.toggle_storage(tree);
                    }
                }
                // `DialogModule::SendDialog(id)`: as `/dialog <id>`.
                "btn:dialog_send" => {
                    let line: Vec<u16> = format!("/dialog 0x{arg:X}").encode_utf16().collect();
                    let _ = self.dialog_command(&line);
                }
                "btn:resign_send" => self.info_resign_send(arg, explorable),
                _ => {}
            }
        }
    }

    /// The agents the Info window shows (the observing and
    /// the target), while it is open, for the view's world read.
    pub fn info_agents(&self) -> Vec<u32> {
        if self.hud.info_window.window.is_none() {
            return Vec::new();
        }
        let observing = if self.hud.observer() {
            self.hud.observer_follow().map(|(a, _)| a)
        } else {
            self.party_host.controlled()
        };
        [observing, self.party_host.selected()]
            .into_iter()
            .flatten()
            .collect()
    }

    /// The shown agents' facts (`eden_world::agent_view::hud::
    /// info_agent_facts`), each frame.
    pub fn set_info_facts(
        &mut self,
        facts: Vec<(u32, eden_world::agent_view::hud::InfoAgentFacts)>,
    ) {
        self.hud.info_window.facts = facts.into_iter().collect();
    }

    /// `agent`'s guild name and tag, decoded (empty while
    /// pending); one wire pair per guild shown, released with the window.
    fn info_guild_text(
        &mut self,
        res: &mut Resources,
        service: &mut StringService,
        agent: u32,
    ) -> Option<(String, String)> {
        use eden_client::agent_text::names::wire_name;
        let g = self.hud.info_window.facts.get(&agent)?.guild.clone()?;
        let texts = &mut self.hud.info_window.guild_texts;
        let (name, tag) = (wire_name(&g.name)?, wire_name(&g.tag)?);
        let name = shown_text(texts, service, (g.index, 0), name);
        let tag = shown_text(texts, service, (g.index, 1), tag);
        let mut text =
            |h| super::travel::text_of(res, StringKey::Wire(h)).map_or_default(String::from_iter);
        Some((text(name), text(tag)))
    }

    /// `agent`'s displayed title (a player with a tier),
    /// decoded (empty while pending); its wire released with the window.
    fn info_title_text(
        &mut self,
        res: &mut Resources,
        service: &mut StringService,
        agent: u32,
    ) -> Option<String> {
        let player = u16::try_from(self.party_host.player_of(agent)?).ok()?;
        let sex = self.hud.info_window.facts.get(&agent).map_or(0, |f| f.sex);
        let (_, wire) = self.titles.player_title(player, sex)?;
        let texts = &mut self.hud.info_window.title_texts;
        let h = shown_text(texts, service, player, wire);
        super::travel::text_of(res, StringKey::Wire(h)).map(String::from_iter)
    }

    /// `agent`'s NPC class name, decoded (empty while
    /// pending); one wire per class shown, released with the window.
    fn info_class_text(
        &mut self,
        res: &mut Resources,
        service: &mut StringService,
        agent: u32,
    ) -> Option<String> {
        let model = self.name_context.identities.get(&agent)?.model_id;
        let wire = self.hud.info_window.facts.get(&agent)?.class.clone()?.1?;
        let texts = &mut self.hud.info_window.class_texts;
        let h = shown_text(texts, service, model, wire);
        Some(super::travel::text_of(res, StringKey::Wire(h)).map_or_default(String::from_iter))
    }

    /// `GetMissionState(mission, hard)` from the playing
    /// character's record (`None` while it or the table is not known).
    fn info_mission_state(&self, mission: u32, hard: bool) -> Option<u8> {
        let missions = self.hud.info_window.missions.as_ref()?;
        let record = self.completion.playing_record()?;
        record_mission_state(missions, &record.missions, mission, hard)
    }

    /// One frame of the Info window: open or closed by its switch, its
    /// header presses applied, its items rebuilt from this frame's data.
    /// `here` is the maps' instance; `world_map` the player's world-map
    /// position. The text "Copy camera" puts on the clipboard, when pressed.
    #[allow(
        clippy::too_many_lines,
        reason = "one window's sections, in GWToolbox's order"
    )]
    pub fn info_window_frame(
        &mut self,
        tree: &mut Tree,
        res: &mut Resources,
        service: &mut StringService,
        (here, world_map): (Option<Here>, Option<[f32; 2]>),
        session: MapSession,
    ) -> Option<String> {
        let get = |p| self.options.prefs().get(PrefId::Eden(p)) != 0;
        let on = get(EdenPref::InfoWindow);
        let show = [
            get(EdenPref::InfoShowPlayer),
            get(EdenPref::InfoShowTarget),
            get(EdenPref::InfoShowMap),
            get(EdenPref::InfoShowDialog),
            get(EdenPref::InfoShowMobcount),
        ];
        let show_b = [get(EdenPref::InfoShowItem), get(EdenPref::InfoShowQuest)];
        let show_resign = get(EdenPref::InfoShowResignlog);
        let show_top = [
            get(EdenPref::InfoShowWidgets),
            get(EdenPref::InfoShowOpenChest),
        ];
        if !on {
            let host = &mut self.hud.info_window;
            if let Some(w) = host.window.take() {
                w.close(tree);
            }
            host.release(service);
            // Closed, nothing records.
            for s in eden_client::qol::message_log::Source::ALL {
                self.hud.message_log.set_recording(s, false);
            }
            res.strings().record_landed(false);
            return None;
        }
        // The header presses since the last frame toggle their sections.
        let host = &mut self.hud.info_window;
        let mut actions = Vec::new();
        for i in std::mem::take(&mut host.pressed) {
            let Some(Some((key, arg))) = host.keys.get(i).copied() else {
                continue;
            };
            // A button (`btn:`) acts; a header toggles.
            // A check box (`chk:`) acts too.
            if key.starts_with("btn:") || key.starts_with("chk:") {
                actions.push((key, arg));
            } else if !host.open.remove(key) {
                host.open.insert(key);
            }
        }
        self.info_actions(tree, &actions, here.is_some_and(|h| !h.outpost));
        let copied = actions
            .iter()
            .any(|(key, _)| *key == "btn:camera_copy")
            .then(|| self.targeting.camera())
            .flatten()
            .map(|c| camera_line(here.map_or(0, |h| h.mission), &c));
        let open = self.hud.info_window.open.clone();
        let mut out = Items::default();
        top(&mut out, self.options.prefs(), show_top);
        // `GetObservingAgent()`: the observer camera's agent, else the
        // controlled one; `GetTarget()`: the manual target.
        let observing = if self.hud.observer() {
            self.hud.observer_follow().map(|(a, _)| a)
        } else {
            self.party_host.controlled()
        };
        let target = self.party_host.selected();
        let from = observing
            .and_then(|a| self.targeting.facts(a))
            .map(|f| f.position);
        if out.header(&open, "camera", "Camera") {
            camera(&mut out, self.targeting.camera());
        }
        let effects = self.effect_host.effect_rows();
        // The shown agents' guild texts.
        let guilds: Vec<(u32, (String, String))> = [observing, target]
            .into_iter()
            .flatten()
            .filter_map(|a| Some((a, self.info_guild_text(res, service, a)?)))
            .collect();
        let titles: Vec<(u32, String)> = [observing, target]
            .into_iter()
            .flatten()
            .filter_map(|a| Some((a, self.info_title_text(res, service, a)?)))
            .collect();
        let class_names: Vec<(u32, String)> = [observing, target]
            .into_iter()
            .flatten()
            .filter_map(|a| Some((a, self.info_class_text(res, service, a)?)))
            .collect();
        let view = |ui: &Self, res: &mut Resources, agent: u32, wm: Option<[f32; 2]>| {
            let identity = ui.name_context.identities.get(&agent).copied();
            let controlled = Some(agent) == ui.party_host.controlled();
            let item = identity
                .filter(|i| i.kind == eden_client::world::AgentKind::Item)
                .map(|i| i.model_id);
            AgentView {
                world: ui
                    .hud
                    .info_window
                    .facts
                    .get(&agent)
                    .cloned()
                    .unwrap_or_default(),
                buffs: controlled.then(|| ui.effect_host.buff_rows(agent)),
                guild: guilds
                    .iter()
                    .find(|(a, _)| *a == agent)
                    .map(|(_, t)| t.clone()),
                title: titles
                    .iter()
                    .find(|(a, _)| *a == agent)
                    .map(|(_, t)| t.clone()),
                class_name: class_names
                    .iter()
                    .find(|(a, _)| *a == agent)
                    .map(|(_, t)| t.clone()),
                owner: item.map(|i| ui.inventory_host.reservation_owner(i).map_or(0, u32::from)),
                id: agent,
                facts: ui.targeting.facts(agent),
                model: identity.map(|i| i.model_id),
                player: ui.party_host.player_of(agent),
                name: ui
                    .party_host
                    .name_of(agent)
                    .and_then(|k| super::travel::text_of(res, k))
                    .map(String::from_iter),
                level: ui.party_host.stats().get(agent).map_or(0, |h| h.level),
                professions: ui.party_host.professions_of(agent).unwrap_or_default(),
                from,
                world_map: wm,
                // `is_player`: the controlled agent.
                effects: (Some(agent) == ui.party_host.controlled()).then(|| {
                    effects
                        .iter()
                        .map(|&(id, level, skill, left)| (id, level, skill.0, left))
                        .collect()
                }),
            }
        };
        if show[0] && out.header(&open, "player", "Player") {
            out.field(
                "Is Typing?",
                if tree.key_focus().is_some() {
                    "Yes"
                } else {
                    "No"
                },
            );
            if let Some(a) = observing {
                let v = view(self, res, a, world_map);
                let keys = AgentKeys {
                    player: "player_info",
                    guild: "player_guild",
                    effects: "player_effects",
                    buffs: "player_buffs",
                    advanced: "player_advanced",
                };
                agent(&mut out, &open, &keys, &v);
            }
        }
        if show[1]
            && out.header(&open, "target", "Target")
            && let Some(t) = target
        {
            let v = view(self, res, t, None);
            let keys = AgentKeys {
                player: "target_player_info",
                guild: "target_guild",
                effects: "target_effects",
                buffs: "target_buffs",
                advanced: "target_advanced",
            };
            let item = v.owner.and(v.model);
            agent(&mut out, &open, &keys, &v);
            // A ground item's "Item Info" (`DrawItemInfo`;
            // after the agent's nodes, **OURS** order).
            if let Some(item) = item
                && out.header(&open, "target_item", "Item Info")
            {
                self.info_item(
                    (res, service),
                    &open,
                    &mut out,
                    item,
                    Some("target_item_advanced"),
                );
            }
        }
        let hard = self.party_host.hard_mode();
        if show[2]
            && out.header(&open, "map", "Map")
            && let Some(here) = here
        {
            let complete = self.info_mission_state(here.mission, hard);
            let missions = self
                .hud
                .info_window
                .missions
                .get_or_insert_with(|| eden_base::game_tables::exe_tables().0);
            let mut text =
                |id: u32| super::travel::text_of(res, StringKey::Id(id)).map(String::from_iter);
            map(
                &mut out,
                &open,
                "map_advanced",
                (here, complete),
                session,
                missions,
                &mut text,
            );
        }
        // "Lookup Map" (`show_map`), GWToolbox's `MapPicker`.
        if show[2] && out.header(&open, "lookup_map", "Lookup Map") {
            out.map_picker("Map");
            let typed = self
                .hud
                .info_window
                .window
                .as_ref()
                .map(|w| w.map(tree, "Map"))
                .filter(|&m| m != 0);
            let complete = typed.and_then(|m| self.info_mission_state(m, hard));
            let missions = self
                .hud
                .info_window
                .missions
                .get_or_insert_with(|| eden_base::game_tables::exe_tables().0);
            if let Some(m) = typed.filter(|&m| {
                u16::try_from(m)
                    .ok()
                    .and_then(|m| missions.name_id(m))
                    .is_some_and(|n| n != 0)
            }) {
                let base = here.unwrap_or(Here {
                    mission: 0,
                    outpost: false,
                    district: (0, 0),
                });
                let mut text =
                    |id: u32| super::travel::text_of(res, StringKey::Id(id)).map(String::from_iter);
                let looked = Here { mission: m, ..base };
                let looked = (looked, complete);
                map(
                    &mut out,
                    &open,
                    "lookup_map_advanced",
                    looked,
                    (None, None, None),
                    missions,
                    &mut text,
                );
            }
        }
        if show[3] && out.header(&open, "dialog", "Dialog") {
            let open_dialog = self.hud.npc.open_dialog().cloned();
            let last = self.hud.npc.last_sent();
            let host = &mut self.hud.info_window;
            host.set_dialog(open_dialog.as_ref(), service);
            let handles = host
                .dialog_texts
                .as_ref()
                .map_or_default(|(_, h)| h.clone());
            let options: Vec<OptionView> = open_dialog.as_ref().map_or_default(|d| {
                d.options
                    .iter()
                    .zip(handles.iter().copied().chain(std::iter::repeat(None)))
                    .map(|(o, h)| OptionView {
                        icon: o.icon,
                        encoded: o
                            .text
                            .as_ref()
                            .map_or_default(eden_client::ui_strings::WireText::redacted_words),
                        text: h
                            .and_then(|h| super::travel::text_of(res, StringKey::Wire(h)))
                            .map_or_default(String::from_iter),
                        id: o.id,
                    })
                    .collect()
            });
            let body = open_dialog
                .as_ref()
                .and_then(|d| d.body.as_ref())
                .map(eden_client::ui_strings::WireText::redacted_words);
            dialog(&mut out, body, last, &options);
        }
        self.info_window_b(tree, (res, service), &open, &mut out, show_b);
        if show[4] && out.header(&open, "enemies", "Enemy count") {
            let doa = here.is_some_and(|h| h.mission == DOMAIN_OF_ANGUISH);
            let counts = from.map_or([0; 4], |f| {
                self.targeting
                    .enemy_counts(f, &SOUL_TORMENTORS, SOUL_RANGE_SQ)
            });
            enemies(&mut out, counts, doa);
        }
        let explorable = here.is_some_and(|h| !h.outpost);
        self.info_window_c_pre(&open, &mut out, show_resign, explorable);
        // "Quoted Item" (`DrawDebugInfo`; OURS: every
        // build).
        if out.header(&open, "quoted", "Quoted Item") {
            out.text("Most recently quoted item (buy or sell) from trader");
            if let Some(id) = self.hud.vendor.quoted() {
                self.info_item((res, service), &open, &mut out, id, Some("quoted_advanced"));
            }
        }
        self.info_window_c_post(tree, res, &open, &mut out, &actions);
        let host = &mut self.hud.info_window;
        let window = host.window.get_or_insert_with(|| {
            let mut w = InfoWindow::open(tree);
            w.set_map_catalog(eden_base::game_tables::map_catalog());
            w
        });
        window.set(tree, &out.items);
        host.keys = out.keys;
        if window.take_closed(tree) {
            if let Some(w) = host.window.take() {
                w.close(tree);
            }
            host.release(service);
            self.options.set_pref(PrefId::Eden(EdenPref::InfoWindow), 0);
        }
        copied
    }
}

#[cfg(test)]
mod camera_tests {
    use eden_client::pick::PickCamera;
    use eden_ui::game::info_window::InfoItem;

    use super::{Items, camera, camera_line};

    /// The Camera section ends with the field of view in degrees and "Copy
    /// camera", whose line has the map, the eye, the target and the field of
    /// view. **Fails if** the angle is in radians or a part is missing.
    #[test]
    fn the_camera_section_shows_and_copies_the_field_of_view() {
        let c = PickCamera {
            eye: [1.0, -2.5, -300.0],
            target: [4.0, 5.0, -60.125],
            up: [0.0, 0.0, -1.0],
            fov_y_radians: std::f32::consts::FRAC_PI_3,
            aspect: 1.5,
            far: 48_000.0,
        };
        let mut out = Items::default();
        camera(&mut out, Some(c));
        assert!(out.items.iter().any(|i| matches!(
            i,
            InfoItem::Field { label, value } if label == "Field of view" && value == "60.0 degrees"
        )));
        assert_eq!(out.keys.last(), Some(&Some(("btn:camera_copy", 0))));
        assert_eq!(
            camera_line(148, &c),
            "map 148 eye 1.00 -2.50 -300.00 target 4.00 5.00 -60.12 fov 60.0"
        );
    }
}

#[cfg(test)]
mod mission_state_tests {
    use super::record_mission_state;
    use eden_client::completion::data::{campaign as c, region_type as t};
    use eden_client::ui_missions::{CHAPTER_OFFSET, MissionNames, STRIDE, TYPE_OFFSET};

    /// A mission table fixture: row `i` has `(chapter, type)` `rows[i]`.
    fn table(rows: &[(u32, u32)]) -> MissionNames {
        let mut bytes = Vec::new();
        for &(chapter, kind) in rows {
            let mut row = vec![0_u8; STRIDE];
            for (at, v) in [(CHAPTER_OFFSET, chapter), (TYPE_OFFSET, kind)] {
                if let Some(word) = row.get_mut(at..at.saturating_add(4)) {
                    word.copy_from_slice(&v.to_le_bytes());
                }
            }
            bytes.extend_from_slice(&row);
        }
        MissionNames::from_rows(&bytes).unwrap_or_default()
    }

    /// GWToolbox d67747b9b `GetMissionState` and the client's
    /// hard-mode mission-complete test count only types 5 and 6
    /// (GWToolbox also 18): inside a mission's own map (14) the line reads 0
    /// even with that map's bits set; its outpost (5) reads its state. Catches
    /// a return of 14 to the mission test.
    #[test]
    fn a_mission_map_reads_0_and_its_outpost_its_state() {
        // Map 0 a Prophecies outpost (5), map 1 its mission map (14), map 2 a
        // faction challenge (6), map 3 an explorable zone (2).
        let missions = table(&[
            (c::PROPHECIES, t::MISSION_OUTPOST),
            (c::PROPHECIES, t::MISSION_AREA),
            (c::FACTIONS, t::COOPERATIVE_MISSION),
            (c::PROPHECIES, t::EXPLORABLE_ZONE),
        ]);
        // Every map's primary and secondary bits set; hard mode none.
        let bits = [vec![0b1111], vec![0b1111], vec![0], vec![0]];
        let state = |m, hard| record_mission_state(&missions, &bits, m, hard);
        assert_eq!(state(0, false), Some(3), "outpost: primary + expert");
        assert_eq!(state(1, false), Some(0), "mission map");
        assert_eq!(
            state(2, false),
            Some(7),
            "Factions: master + expert + primary"
        );
        assert_eq!(state(3, false), Some(0), "explorable");
        assert_eq!(state(0, true), Some(0), "hard mode: no bits");
        assert_eq!(state(4, false), None, "past the table");
    }
}

#[cfg(test)]
mod map_file_tests {
    use std::collections::BTreeSet;

    use eden_client::qol::travel::Here;
    use eden_client::ui_missions::{MissionNames, STRIDE};
    use eden_ui::game::info_window::InfoItem;

    use super::{Items, map};

    /// The "Map" section's fields for `session`'s file id, over a table whose
    /// row holds a file id GWToolbox does not show (`0x1234`).
    fn fields(session_file: Option<u32>) -> Vec<(String, String)> {
        let mut row = vec![0_u8; STRIDE];
        if let Some(w) = row.get_mut(0x68..0x6c) {
            w.copy_from_slice(&0x1234_u32.to_le_bytes());
        }
        let missions = MissionNames::from_rows(&row).unwrap_or_default();
        let here = Here {
            mission: 0,
            outpost: true,
            district: (2, 3),
        };
        let mut out = Items::default();
        map(
            &mut out,
            &BTreeSet::new(),
            "map_advanced",
            (here, None),
            (None, None, session_file),
            &missions,
            &mut |_| None,
        );
        out.items
            .into_iter()
            .filter_map(|i| match i {
                InfoItem::Field { label, value } => Some((label, value)),
                _ => None,
            })
            .collect()
    }

    /// "Map File ID" is the loaded map's file
    /// (GWToolbox's `mapfile`, from `kLoadMapContext`), never the mission
    /// table's; without a loaded map there is no line. Catches a return to the
    /// table read.
    #[test]
    fn the_map_file_id_is_the_loaded_map_s() {
        let loaded = fields(Some(0x2_6c3b));
        let file = loaded
            .iter()
            .find(|(l, _)| l == "Map File ID (File ID)")
            .map(|(_, v)| v.as_str());
        assert_eq!(file, Some("0x26C3B"));
        assert!(
            fields(None)
                .iter()
                .all(|(l, _)| !l.starts_with("Map File ID"))
        );
    }
}

#[cfg(test)]
mod agent_animation_tests {
    use std::collections::BTreeSet;

    use eden_client::agent_text::filter::LIVING_TYPE_WORD;
    use eden_ui::game::info_window::InfoItem;

    use super::{AgentFacts, AgentKeys, AgentView, Items, agent};
    use eden_world::agent_view::hud::InfoAgentFacts;

    /// The living agent's "Advanced" fields for `animation`.
    fn fields(animation: Option<(u32, Option<u32>, f32, Option<f32>)>) -> Vec<(String, String)> {
        let keys = AgentKeys {
            player: "p",
            guild: "g",
            effects: "e",
            buffs: "b",
            advanced: "a",
        };
        let view = AgentView {
            id: 7,
            facts: Some(AgentFacts {
                position: [0.0, 0.0],
                z: None,
                type_word: LIVING_TYPE_WORD,
                relation: None,
                dead: false,
                facing: None,
            }),
            model: None,
            player: None,
            name: None,
            level: 1,
            professions: (0, 0),
            from: None,
            world_map: None,
            effects: None,
            world: InfoAgentFacts {
                animation,
                ..InfoAgentFacts::default()
            },
            buffs: None,
            guild: None,
            owner: None,
            title: None,
            class_name: None,
        };
        let mut out = Items::default();
        agent(&mut out, &BTreeSet::from(["a"]), &keys, &view);
        out.items
            .into_iter()
            .filter_map(|i| match i {
                InfoItem::Field { label, value } => Some((label, value)),
                _ => None,
            })
            .filter(|(l, _)| l.starts_with("Animation"))
            .collect()
    }

    /// GWToolbox 727a07bbb's four animation rows: code and id in hex, the
    /// speed scale and the clip length `%.3f`; at rest the id and the length
    /// read 0. Catches a return to "Animation speed" or a missing "Animation
    /// length".
    #[test]
    #[allow(clippy::assert_is_empty, reason = "test fixtures")]
    fn the_animation_rows_are_code_id_scale_and_length() {
        let row = |l: &str, v: &str| (l.to_owned(), v.to_owned());
        assert_eq!(
            fields(Some((0x2, Some(0x1a2b), 1.25, Some(0.8)))),
            [
                row("Animation code", "0x2"),
                row("Animation id", "0x1A2B"),
                row("Animation scale", "1.250"),
                row("Animation length", "0.800"),
            ]
        );
        assert_eq!(
            fields(Some((0, None, 1.0, None))),
            [
                row("Animation code", "0x0"),
                row("Animation id", "0x0"),
                row("Animation scale", "1.000"),
                row("Animation length", "0.000"),
            ]
        );
        assert!(fields(None).is_empty());
    }
}

#[cfg(test)]
mod shown_text_tests {
    use super::{InfoWindowHost, ShownTexts, release_texts, shown_text};
    use eden_client::agent_text::names::wire_name;
    use eden_client::npc_dialog::{Dialog, DialogMode, DialogOption};
    use eden_client::ui_strings::StringService;

    /// One id, two texts (an item identified, a player number given again):
    /// the new one is submitted and the old one released, an equal one kept.
    #[test]
    fn a_changed_text_is_submitted_again() {
        let mut service = StringService::unavailable();
        let mut texts = ShownTexts::new();
        let text = |id| wire_name(&[id]).expect("a text");
        let first = shown_text(&mut texts, &mut service, 5_u32, text(0x120));
        let same = shown_text(&mut texts, &mut service, 5, text(0x120));
        let changed = shown_text(&mut texts, &mut service, 5, text(0x121));
        assert_eq!(first, same);
        assert_ne!(first, changed);
        assert_eq!(service.wires(), 1, "the old one is released");
        release_texts(&mut texts, &mut service);
        assert_eq!(service.wires(), 0);
    }

    /// Another dialog opens while an item's name shows: the item keeps its
    /// text and the old dialog's options go. **Fails if** a dialog gives back
    /// texts that are not its own.
    #[test]
    fn a_dialog_releases_only_its_own_texts() {
        let mut service = StringService::unavailable();
        let mut host = InfoWindowHost::default();
        let text = |id| wire_name(&[id]).expect("a text");
        let dialog = |generation, ids: &[u16]| Dialog {
            mode: DialogMode::Use,
            agent: 1,
            body: None,
            options: ids
                .iter()
                .map(|&id| DialogOption {
                    icon: 0,
                    text: Some(text(id)),
                    id: 0,
                    skill: 0,
                })
                .collect(),
            generation,
        };
        shown_text(&mut host.item_names, &mut service, 5, text(0x120));
        host.set_dialog(Some(&dialog(1, &[0x130, 0x131])), &mut service);
        assert_eq!(service.wires(), 3);
        host.set_dialog(Some(&dialog(2, &[0x132])), &mut service);
        assert_eq!(service.wires(), 2, "the item's and the new option's");
        assert!(host.item_names.contains_key(&5));
        host.set_dialog(None, &mut service);
        assert_eq!(service.wires(), 1);
        host.release(&mut service);
        assert_eq!(service.wires(), 0);
    }
}
