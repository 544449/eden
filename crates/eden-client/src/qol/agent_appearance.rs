//! GWToolbox's Agent
//! Appearance rules — which rules match an agent and the marker each of the
//! five layers ends with (`AgentAppearanceWindow.{h,cpp}`, `e5189c58c`).
//!
//! | Here | GWToolbox |
//! |---|---|
//! | [`Rule`] | `RuleSettings` (`.h` 79-109) |
//! | [`Rules::compile`] | `RebuildRuleMatchers` (`.cpp` 876-941): inactive, other-map and outpost-only rules dropped; each rule's required / rejected flags and relations; one bucket per agent type |
//! | [`Rules::matches`] | `RefreshMatches`' loop (`.cpp` 362-382) over a [`MatchKey`] |
//! | [`resolve`] | `ResolveAppearance` (`.cpp` 409-455): layer 0 the defaults, each matching rule's set properties on its layer unless resolved or stopped, layers 1-4 inheriting layer 0, the damaged-enemy modifier |
//!
//! **Not here:** the name pattern (`match_name`: GWToolbox decodes the agent's
//! name asynchronously; a rule with one never matches here), the hidden dead
//! spirits (model files `0x22A34`, `0x2D0E4`, `0x2D07E`), the agent inputs
//! ([`MatchKey`] is the caller's), the window and the minimap / name tag
//! drawing.
//!
//! (upstream `30110f7a6`): a rule's `enc_name`
//! matches the agent's encoded name exactly ([`MatchKey::enc_name`]); the
//! spirit defaults are by encoded name ([`SPIRITS`], no model ids).
//!
//! (upstream `ec1649b4a`): the locked chest gadget states are gone; a gadget
//! rule's [`Rule::targettable`] tests `GetAgentMatchesFlags(agent,
//! TargetFilter::Gadgets)` ([`flag::TARGETTABLE`]), the chest defaults match the
//! chest's encoded name with it; a rule's border thickness has its own override
//! ([`Rule::override_border_thickness`], so 0 removes the border).
//!
//! Source: rules transcribed from GWToolbox++ `AgentAppearanceWindow.cpp`.
//! The spirits' encoded names decode to the spirits' names in the client's
//! strings (`client_ids`).

pub mod marks;
pub mod rules_file;

/// `LayerCount`.
pub const LAYERS: usize = 5;

/// `Shape_e`.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum Shape {
    /// `Shape_None` (-1): not set.
    #[default]
    None,
    /// `Tear`.
    Tear,
    /// `Circle`.
    Circle,
    /// `Quad`.
    Quad,
    /// `Star`. (`LegacyBigCircle`, the file's 3, reads as [`Self::Circle`].)
    Star,
}

/// `CircleStyle`: how a [`Shape::Circle`] marker draws.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct CircleStyle {
    /// `filled` (on): the whole disc; off, a ring.
    pub filled: bool,
    /// `line_thickness` (5): the ring's width, when not filled.
    pub line_thickness: f32,
}

impl Default for CircleStyle {
    fn default() -> Self {
        Self {
            filled: true,
            line_thickness: CIRCLE_LINE_THICKNESS,
        }
    }
}

/// `CircleStyle::line_thickness`'s default.
pub const CIRCLE_LINE_THICKNESS: f32 = 5.0;
/// The line thickness slider's maximum (`SliderFloat(…, 0.f, 100.f)`).
pub const CIRCLE_LINE_MAX: f32 = 100.0;

/// `AllAgentTypes`: every [`AgentType`]'s [`type_bit`].
pub const ALL_AGENT_TYPES: u32 = 0x3E;

/// `TypeBit`: `1 << AgentType` (Any 1, Item 2, Gadget 3, NPC 4, Player 5).
#[must_use]
pub const fn type_bit(kind: AgentType) -> u32 {
    1 << match kind {
        AgentType::Any => 1,
        AgentType::Item => 2,
        AgentType::Gadget => 3,
        AgentType::Npc => 4,
        AgentType::Player => 5,
    }
}

/// `AllegianceBit`: `1 << allegiance` ([`allegiance`]).
#[must_use]
pub const fn allegiance_bit(allegiance: u8) -> u32 {
    if allegiance < 32 { 1 << allegiance } else { 0 }
}

/// `GW::Constants::Language::Unknown`: a rule's name matches in the
/// client's own language.
pub const LANGUAGE_UNKNOWN: u8 = 0xFF;
/// `language_values`: the language row's values (Current, English, Korean,
/// French, German, Italian, Spanish, Traditional Chinese, Japanese,
/// Polish, Russian; `GW::Constants::Language`).
pub const LANGUAGES: [u8; 11] = [LANGUAGE_UNKNOWN, 0, 1, 2, 3, 4, 5, 6, 8, 9, 10];
/// `allegiance_choices`' values, in the window's order (Ally, Neutral,
/// Enemy, Spirit/Pet, Minion, NPC/Minipet).
pub const ALLEGIANCES: [u8; 6] = [
    allegiance::ALLY,
    allegiance::NEUTRAL,
    allegiance::ENEMY,
    allegiance::SPIRIT_PET,
    allegiance::MINION,
    allegiance::NPC_MINIPET,
];
/// `agent_type_choices`, in the window's order (Item, Gadget, NPC, Player,
/// Other).
pub const TYPE_CHOICES: [AgentType; 5] = [
    AgentType::Item,
    AgentType::Gadget,
    AgentType::Npc,
    AgentType::Player,
    AgentType::Any,
];

/// `AgentType`.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum AgentType {
    /// `Any` (1).
    Any,
    /// `Item`.
    Item,
    /// `Gadget`.
    Gadget,
    /// `NPC` (the default).
    #[default]
    Npc,
    /// `Player`.
    Player,
}

/// A three-way state (`CombatState`, `WeaponState`; and the multi-select
/// masks' 1 / 2 / either).
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum Tri {
    /// Required.
    Yes,
    /// Rejected.
    No,
    /// Either (the default).
    #[default]
    Either,
}

/// `TargetState`.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum TargetState {
    /// `EitherTarget`.
    #[default]
    Either,
    /// `Targeted`.
    Targeted,
    /// `NotTargeted`.
    NotTargeted,
    /// `Marked`.
    Marked,
}

/// `PlayerRelation`.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum Relation {
    /// `AnyRelation`.
    #[default]
    Any,
    /// `Self`.
    Me,
    /// `Other`: not self.
    Other,
    /// `Friend`.
    Friend,
    /// `Guild`.
    Guild,
    /// `MyParty`.
    MyParty,
    /// `InParty`.
    InParty,
}

/// `RuleSettings`.
#[derive(Clone, Debug, PartialEq)]
#[allow(clippy::struct_excessive_bools, reason = "the rule's switches")]
pub struct Rule {
    /// `active` (on).
    pub active: bool,
    /// `name` (the editor's label; matching ignores it).
    pub name: String,
    /// `group` (the editor's folder).
    pub group: String,
    /// `map_ids` (empty: any).
    pub map_ids: Vec<u32>,
    /// `combat_state`.
    pub combat: Tri,
    /// `weapon_state`.
    pub weapon: Tri,
    /// `allegiances`: [`allegiance_bit`]s, several per rule (0: any).
    pub allegiances: u32,
    /// `dead_states`.
    pub dead: Tri,
    /// `quest_states`.
    pub quest: Tri,
    /// `boss_states`.
    pub boss: Tri,
    /// `color` (ARGB).
    pub color: u32,
    /// `color_text`.
    pub color_text: u32,
    /// `shape` (applied only with [`Self::override_shape`]).
    pub shape: Shape,
    /// `circle`: how the shape draws when it is a circle.
    pub circle: CircleStyle,
    /// `override_shape`.
    pub override_shape: bool,
    /// `override_brightness`.
    pub override_brightness: bool,
    /// `brightness` (-1 black .. 0 as is .. 1 white).
    pub brightness: f32,
    /// `scale` (applied only with [`Self::override_scale`] and above 0).
    pub scale: f32,
    /// `override_scale`.
    pub override_scale: bool,
    /// `agent_types`: [`type_bit`]s, several per rule ([`ALL_AGENT_TYPES`]: any).
    pub agent_types: u32,
    /// `identifier` (model id, gadget id or player number; 0 any; only a rule
    /// of one item, gadget or NPC type uses it).
    pub identifier: u32,
    /// `match_name` (empty: none; not matched here, see the module docs).
    pub match_name: String,
    /// `match_language`: the language the name is decoded in for
    /// `match_name` ([`LANGUAGE_UNKNOWN`]: the client's).
    pub match_language: u8,
    /// (`3d274ecd3`): `enc_name`, the agent's
    /// encoded name a rule matches exactly (empty: any name).
    pub enc_name: Vec<u16>,
    /// `target_state`.
    pub target: TargetState,
    /// `player_relation`.
    pub relation: Relation,
    /// `outpost_only`.
    pub outpost_only: bool,
    /// `ec1649b4a`: `targettable_states` (gadget rules): the game lets the
    /// player target it (a closed locked chest) or not.
    pub targettable: Tri,
    /// `profession` (0 none).
    pub profession: u8,
    /// `border_color`.
    pub border_color: u32,
    /// `border_thickness` (applied only with [`Self::override_border_thickness`]).
    pub border_thickness: f32,
    /// `ec1649b4a`: `override_border_thickness`.
    pub override_border_thickness: bool,
    /// `override_color`.
    pub override_color: bool,
    /// `override_text_color`.
    pub override_text_color: bool,
    /// `override_border_color`.
    pub override_border_color: bool,
    /// `stop_processing_rules`.
    pub stop: bool,
    /// `selectable` (on): off, the agent is not clickable on the compass
    /// while this rule matches its layer 0, and no rule on this rule's layer
    /// sees it targeted or marked (spirit ranges).
    pub selectable: bool,
    /// `layer` (0..[`LAYERS`]).
    pub layer: usize,
}

impl Default for Rule {
    fn default() -> Self {
        Self {
            active: true,
            name: String::new(),
            group: String::new(),
            map_ids: Vec::new(),
            combat: Tri::Either,
            weapon: Tri::Either,
            allegiances: 0,
            dead: Tri::Either,
            quest: Tri::Either,
            boss: Tri::Either,
            color: 0,
            color_text: 0,
            shape: Shape::None,
            circle: CircleStyle::default(),
            override_shape: false,
            override_brightness: false,
            brightness: 0.0,
            scale: 0.0,
            override_scale: false,
            agent_types: ALL_AGENT_TYPES,
            identifier: 0,
            match_name: String::new(),
            match_language: LANGUAGE_UNKNOWN,
            enc_name: Vec::new(),
            target: TargetState::Either,
            relation: Relation::Any,
            outpost_only: false,
            targettable: Tri::Either,
            profession: 0,
            border_color: 0,
            border_thickness: 0.0,
            override_border_thickness: false,
            override_color: false,
            override_text_color: false,
            override_border_color: false,
            stop: false,
            selectable: true,
            layer: 0,
        }
    }
}

impl Rule {
    /// `EffectiveTypes`: the types the rule can match, its mask narrowed by
    /// the conditions only some types have (a relation: players; a living
    /// condition: NPCs and players; a targettable state: gadgets).
    #[must_use]
    pub fn effective_types(&self) -> u32 {
        let living = self.allegiances != 0
            || self.dead != Tri::Either
            || self.quest != Tri::Either
            || self.boss != Tri::Either
            || self.profession != 0
            || self.combat != Tri::Either
            || self.weapon != Tri::Either;
        let mut types = self.agent_types;
        if self.relation != Relation::Any {
            types &= type_bit(AgentType::Player);
        }
        if living {
            types &= type_bit(AgentType::Npc) | type_bit(AgentType::Player);
        }
        if self.targettable != Tri::Either {
            types &= type_bit(AgentType::Gadget);
        }
        types
    }
}

/// `MatchKey`'s flag bits.
pub mod flag {
    /// Dead.
    pub const DEAD: u32 = 1;
    /// Has a quest.
    pub const QUEST: u32 = 2;
    /// In combat stance.
    pub const COMBAT: u32 = 4;
    /// Targeted (or the auto target).
    pub const TARGETED: u32 = 8;
    /// Marked (`/marktarget`).
    pub const MARKED: u32 = 16;
    /// Holds a weapon.
    pub const WEAPON: u32 = 32;
    /// `ec1649b4a` `FlagTargettable`: a gadget the player can target
    /// (`GetAgentMatchesFlags(agent, TargetFilter::Gadgets)`): a gadget
    /// whose selectable bits pass (`select_guard::gadget_pickable`).
    pub const TARGETTABLE: u32 = 64;
    /// Boss glow.
    pub const BOSS: u32 = 256;
}

/// `MatchKey`'s relation bits.
pub mod relation {
    /// The controlled character.
    pub const ME: u32 = 1;
    /// A friend.
    pub const FRIEND: u32 = 2;
    /// A guild member.
    pub const GUILD: u32 = 4;
    /// In my party.
    pub const MY_PARTY: u32 = 8;
    /// In a party.
    pub const IN_PARTY: u32 = 16;
}

/// One agent's facts (`RefreshMatches`' `MatchKey`).
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct MatchKey {
    /// Its type (never [`AgentType::Any`]).
    pub kind: AgentType,
    /// Model id (item), gadget id or player number (living).
    pub identifier: u32,
    /// Allegiance (`None` for no living).
    pub allegiance: Option<u8>,
    /// Primary profession (0 none).
    pub profession: u8,
    /// [`flag`] bits.
    pub flags: u32,
    /// [`relation`] bits (players).
    pub relations: u32,
    /// The agent's encoded name as [`enc_name_hash`] (0: not known).
    pub enc_name: u64,
}

/// One compiled rule (`CompiledRule`).
#[derive(Clone, Copy, Debug)]
struct Compiled {
    rule: usize,
    identifier: u32,
    /// [`enc_name_hash`] of the rule's `enc_name` (0: any name).
    enc_name: u64,
    required_flags: u32,
    rejected_flags: u32,
    required_relations: u32,
    rejected_relations: u32,
}

/// The rules compiled for one map (`rule_buckets`).
#[derive(Clone, Debug, Default)]
pub struct Rules {
    rules: Vec<Rule>,
    buckets: [Vec<Compiled>; 5],
}

const fn bucket(kind: AgentType) -> usize {
    match kind {
        AgentType::Any => 0,
        AgentType::Item => 1,
        AgentType::Gadget => 2,
        AgentType::Npc => 3,
        AgentType::Player => 4,
    }
}

const fn relation_bits(r: Relation) -> u32 {
    match r {
        Relation::Any => 0,
        Relation::Me | Relation::Other => relation::ME,
        Relation::Friend => relation::FRIEND,
        Relation::Guild => relation::GUILD,
        Relation::MyParty => relation::MY_PARTY,
        Relation::InParty => relation::IN_PARTY,
    }
}

impl Rules {
    /// `RebuildRuleMatchers` for `map` (`in_outpost`: an outpost instance).
    #[must_use]
    pub fn compile(rules: Vec<Rule>, map: u32, in_outpost: bool) -> Self {
        let mut buckets: [Vec<Compiled>; 5] = Default::default();
        for (i, rule) in rules.iter().enumerate() {
            if !rule.active
                || (!rule.map_ids.is_empty() && !rule.map_ids.contains(&map))
                || (rule.outpost_only && !in_outpost)
                || rule.layer >= LAYERS
            {
                continue;
            }
            let types = rule.effective_types();
            // The identifier only on a rule of exactly one item, gadget or NPC type.
            let identified = types.is_power_of_two()
                && types
                    & (type_bit(AgentType::Item)
                        | type_bit(AgentType::Gadget)
                        | type_bit(AgentType::Npc))
                    != 0;
            let mut c = Compiled {
                rule: i,
                identifier: if identified { rule.identifier } else { 0 },
                enc_name: enc_name_hash(&rule.enc_name),
                required_flags: 0,
                rejected_flags: 0,
                required_relations: 0,
                rejected_relations: 0,
            };
            for (state, bit) in [
                (rule.dead, flag::DEAD),
                (rule.quest, flag::QUEST),
                (rule.boss, flag::BOSS),
                (rule.combat, flag::COMBAT),
                (rule.weapon, flag::WEAPON),
                (rule.targettable, flag::TARGETTABLE),
            ] {
                match state {
                    Tri::Yes => c.required_flags |= bit,
                    Tri::No => c.rejected_flags |= bit,
                    Tri::Either => {}
                }
            }
            match rule.target {
                TargetState::Targeted => c.required_flags |= flag::TARGETED,
                TargetState::NotTargeted => c.rejected_flags |= flag::TARGETED,
                TargetState::Marked => c.required_flags |= flag::MARKED,
                TargetState::Either => {}
            }
            if rule.relation == Relation::Other {
                c.rejected_relations = relation_bits(rule.relation);
            } else {
                c.required_relations = relation_bits(rule.relation);
            }
            for kind in [
                AgentType::Any,
                AgentType::Item,
                AgentType::Gadget,
                AgentType::Npc,
                AgentType::Player,
            ] {
                if types & type_bit(kind) == 0 {
                    continue;
                }
                if let Some(b) = buckets.get_mut(bucket(kind)) {
                    b.push(c);
                }
            }
        }
        Self { rules, buckets }
    }

    /// A matched rule's place in the rule list (`AppearanceRule::index`).
    #[must_use]
    pub fn index_of(&self, rule: &Rule) -> Option<usize> {
        self.rules.iter().position(|r| std::ptr::eq(r, rule))
    }

    /// `RefreshMatches`: the rules matching `key`, in rule order. A rule
    /// with a name pattern never matches here (module docs).
    #[must_use]
    pub fn matches(&self, key: &MatchKey) -> Vec<&Rule> {
        self.matches_selectable(key).0
    }

    /// [`Self::matches`] and whether the agent is selectable
    /// (`IsSelectable`: no non-selectable rule matches its layer 0). A layer
    /// a non-selectable rule matches sees the agent neither targeted nor
    /// marked (`selectable_layers`).
    #[must_use]
    pub fn matches_selectable(&self, key: &MatchKey) -> (Vec<&Rule>, bool) {
        let Some(b) = self.buckets.get(bucket(key.kind)) else {
            return (Vec::new(), true);
        };
        let matched = |c: &Compiled, flags: u32| {
            let Some(rule) = self.rules.get(c.rule) else {
                return false;
            };
            (c.identifier == 0 || c.identifier == key.identifier)
                && (c.enc_name == 0 || c.enc_name == key.enc_name)
                && (rule.allegiances == 0
                    || key
                        .allegiance
                        .is_some_and(|a| rule.allegiances & allegiance_bit(a) != 0))
                && (rule.profession == 0 || rule.profession == key.profession)
                && flags & c.required_flags == c.required_flags
                && flags & c.rejected_flags == 0
                && key.relations & c.required_relations == c.required_relations
                && key.relations & c.rejected_relations == 0
                && rule.match_name.is_empty()
        };
        let untargeted = key.flags & !(flag::TARGETED | flag::MARKED);
        let layer_of = |c: &Compiled| self.rules.get(c.rule).map_or(0, |r| r.layer);
        let mut selectable = [true; LAYERS];
        for (layer, slot) in selectable.iter_mut().enumerate() {
            *slot = !b.iter().any(|c| {
                layer_of(c) == layer
                    && self.rules.get(c.rule).is_some_and(|r| !r.selectable)
                    && matched(c, untargeted)
            });
        }
        let rules = b
            .iter()
            .filter(|c| {
                let open = selectable.get(layer_of(c)).copied().unwrap_or(true);
                matched(c, if open { key.flags } else { untargeted })
            })
            .filter_map(|c| self.rules.get(c.rule))
            .collect();
        (rules, selectable[0])
    }
}

/// `default_profession_colors` (`.cpp` 52-53), by
/// profession 0-10.
pub const PROFESSION_COLORS: [u32; 11] = [
    0xFF66_6666,
    0xFFEE_AA33,
    0xFF55_AA00,
    0xFF44_44BB,
    0xFF00_AA55,
    0xFF88_00AA,
    0xFFBB_3333,
    0xFFAA_0088,
    0xFF00_AAAA,
    0xFF99_6600,
    0xFF77_77CC,
];

/// `spirit_defaults` (`30110f7a6`): the spirits' encoded names
/// (GWToolbox `EncStrings.h` `SpiritOf*`: Extinction, Quickening Zephyr,
/// Winnowing, Frozen Soil, Symbiosis) and colours.
pub const SPIRITS: [(&[u16], u32); 5] = [
    (&[0xF8E, 0xA89B, 0xF683, 0x12CA], 0x3200_FF00),
    (&[0xF98, 0x84F2, 0xC816, 0x298E], 0x3200_00FF),
    (&[0xF8D, 0xFF3F, 0x91EC, 0x5753], 0x3200_FFFF),
    (&[0xF94, 0xA43E, 0xD09D, 0x1C53], 0x00FE_FFFF),
    (&[0xF91, 0x8757, 0xDAC2, 0x1653], 0x00FF_00FF),
];

/// An encoded name as [`MatchKey::enc_name`] carries it: FNV-1a over
/// its units, never 0 for a name (0: none), so a rule's exact comparison
/// (`EncNameIs`) is a word compare per agent.
#[must_use]
pub fn enc_name_hash(units: &[u16]) -> u64 {
    if units.is_empty() {
        return 0;
    }
    let h = units.iter().fold(0xcbf2_9ce4_8422_2325_u64, |h, &u| {
        u.to_le_bytes()
            .iter()
            .fold(h, |h, &b| (h ^ u64::from(b)).wrapping_mul(0x0100_0000_01b3))
    });
    h.max(1)
}

/// `ParseEncName`: whitespace-separated hex words (`0x815 0xAE2`, the
/// `0x` optional), each at most `0xFFFF`; `None` when a word does not parse
/// ("Invalid encoded name"); empty text is no name.
#[must_use]
pub fn parse_enc_name(text: &str) -> Option<Vec<u16>> {
    text.split_whitespace()
        .map(|w| {
            let digits = w
                .strip_prefix("0x")
                .or_else(|| w.strip_prefix("0X"))
                .unwrap_or(w);
            u16::from_str_radix(digits, 16).ok()
        })
        .collect()
}

/// A rule's encoded name as the string
/// service decodes it (`DefaultLabel`'s `enc_name_label`, an `EncString`):
/// the units ended by `TERM_FINAL`; `None` when they are no valid coded
/// string (the row keeps its hex word).
#[must_use]
pub fn enc_name_wire(units: &[u16]) -> Option<crate::ui_strings::WireText> {
    if units.is_empty() {
        return None;
    }
    let mut wire = units.to_vec();
    if wire.last() != Some(&eden_text::TERM_FINAL) {
        wire.push(eden_text::TERM_FINAL);
    }
    crate::npc_dialog::validates(&wire).then(|| crate::ui_strings::WireText::from_wire(wire))
}

/// An encoded name as the editor shows it (`0x815 0xAE2`).
#[must_use]
pub fn format_enc_name(units: &[u16]) -> String {
    units
        .iter()
        .map(|u| format!("0x{u:X}"))
        .collect::<Vec<_>>()
        .join(" ")
}

/// `GW::Constants::Range::SpiritExtended`.
pub const SPIRIT_EXTENDED: f32 = 3000.0;

/// GWCA `Allegiance`.
pub mod allegiance {
    /// `Ally_NonAttackable`.
    pub const ALLY: u8 = 1;
    /// `Neutral`.
    pub const NEUTRAL: u8 = 2;
    /// `Enemy`.
    pub const ENEMY: u8 = 3;
    /// `Spirit_Pet`.
    pub const SPIRIT_PET: u8 = 4;
    /// `Minion`.
    pub const MINION: u8 = 5;
    /// `Npc_Minipet`.
    pub const NPC_MINIPET: u8 = 6;
}

/// `AddDefaultRule(type, color, scale, shape, allegiances, dead)`: group
/// "Defaults", the colour / scale / shape overrides from what is given.
fn default_rule(
    agent_type: AgentType,
    color: Option<u32>,
    scale: f32,
    shape: Shape,
    allegiances: u32,
    dead: Tri,
) -> Rule {
    Rule {
        color: color.unwrap_or(0),
        override_color: color.is_some(),
        agent_types: if agent_type == AgentType::Any {
            ALL_AGENT_TYPES
        } else {
            type_bit(agent_type)
        },
        allegiances,
        dead,
        scale,
        override_scale: scale > 0.0,
        shape,
        override_shape: shape != Shape::None,
        group: DEFAULTS_GROUP.to_owned(),
        ..Rule::default()
    }
}

/// The seeded rules' group.
pub const DEFAULTS_GROUP: &str = "Defaults";

/// `match_name` of the seeded spirit marker (any agent named like a spirit).
pub const SPIRIT_NAME_PATTERN: &str = "/Spirit/";

/// `PlaceSpiritRange`: a spirit's range ring: layer 1, the extended spirit
/// range as its scale (over `base`, `BaseMarkerSize`), not selectable.
pub fn place_spirit_range(rule: &mut Rule, base: f32) {
    rule.layer = 1;
    rule.scale = SPIRIT_EXTENDED / base;
    rule.override_scale = true;
    rule.selectable = false;
}

/// `CopyBulkField` over every `BulkField` but `Active` (the bulk Enable /
/// Disable set that): the group, layer, stop, selectable, the three colours,
/// border thickness, shape (with the circle style), scale and brightness,
/// each with its override flag, from `from` to `to`.
pub fn copy_bulk_fields(from: &Rule, to: &mut Rule) {
    to.group.clone_from(&from.group);
    to.layer = from.layer;
    to.stop = from.stop;
    to.selectable = from.selectable;
    (to.color, to.override_color) = (from.color, from.override_color);
    (to.color_text, to.override_text_color) = (from.color_text, from.override_text_color);
    (to.border_color, to.override_border_color) = (from.border_color, from.override_border_color);
    (to.border_thickness, to.override_border_thickness) =
        (from.border_thickness, from.override_border_thickness);
    (to.shape, to.circle, to.override_shape) = (from.shape, from.circle, from.override_shape);
    (to.scale, to.override_scale) = (from.scale, from.override_scale);
    (to.brightness, to.override_brightness) = (from.brightness, from.override_brightness);
}

/// The rule list's drag (`std::rotate`): the rule at `from` moved to `to`,
/// the ones between shifted by one. Out of range: nothing moves.
pub fn move_rule(rules: &mut [Rule], from: usize, to: usize) {
    if from < to {
        if let Some(run) = rules.get_mut(from..=to) {
            run.rotate_left(1);
        }
    } else if let Some(run) = rules.get_mut(to..=from) {
        run.rotate_right(1);
    }
}

/// `SeedDefaults`' first rules: the spirit marker (by name), then each
/// spirit's range ring ([`SPIRITS`], [`place_spirit_range`]).
fn spirit_rules(out: &mut Vec<Rule>, base: f32) {
    out.push(Rule {
        match_name: SPIRIT_NAME_PATTERN.to_owned(),
        ..default_rule(AgentType::Npc, None, 0.0, Shape::Circle, 0, Tri::No)
    });
    for (enc_name, color) in SPIRITS {
        let mut rule = Rule {
            active: color >> 24 != 0,
            enc_name: enc_name.to_vec(),
            stop: true,
            ..default_rule(AgentType::Npc, Some(color), 0.0, Shape::Circle, 0, Tri::No)
        };
        place_spirit_range(&mut rule, base);
        out.push(rule);
    }
}

/// `SeedDefaults` (`f286acaf6`): the rules a profile starts with (no
/// `appearance_rules` saved, or "reset to defaults"), `base_size` the
/// window's marker size (`BaseMarkerSize`, 100). `Tri::No` on `dead` is
/// GWToolbox's `Alive`.
#[must_use]
pub fn default_rules(base_size: f32) -> Vec<Rule> {
    use allegiance::{ALLY, ENEMY, MINION, NPC_MINIPET, SPIRIT_PET};
    let mut out = Vec::new();
    let base = if base_size.is_finite() && base_size > 0.0 {
        base_size
    } else {
        100.0
    };
    spirit_rules(&mut out, base);
    npc_rules(&mut out);
    out.push(Rule {
        target: TargetState::Targeted,
        border_color: 0xFFFF_FF00,
        override_border_color: true,
        ..default_rule(AgentType::Any, None, 0.0, Shape::None, 0, Tri::Either)
    });
    out.push(Rule {
        target: TargetState::Marked,
        ..default_rule(
            AgentType::Any,
            Some(0xFFFF_FC00),
            1.0,
            Shape::None,
            0,
            Tri::Either,
        )
    });
    out.push(Rule {
        boss: Tri::Yes,
        ..default_rule(AgentType::Npc, None, 1.25, Shape::None, 0, Tri::Either)
    });
    boss_rules(&mut out);
    out.push(default_rule(
        AgentType::Npc,
        Some(0xFFF0_0000),
        1.0,
        Shape::None,
        allegiance_bit(ENEMY),
        Tri::Either,
    ));
    out.push(Rule {
        quest: Tri::Yes,
        ..default_rule(
            AgentType::Npc,
            Some(0xFF99_FF99),
            1.0,
            Shape::None,
            allegiance_bit(ALLY)
                | allegiance_bit(NPC_MINIPET)
                | allegiance_bit(SPIRIT_PET)
                | allegiance_bit(MINION),
            Tri::Either,
        )
    });
    out.push(Rule {
        override_brightness: true,
        brightness: DEAD_BRIGHTNESS,
        ..default_rule(AgentType::Any, None, 0.0, Shape::None, 0, Tri::Yes)
    });
    out.push(default_rule(
        AgentType::Item,
        Some(0xFF00_00F0),
        0.25,
        Shape::Quad,
        0,
        Tri::Either,
    ));
    out.push(default_rule(
        AgentType::Gadget,
        Some(0xFF00_00C8),
        0.5,
        Shape::Quad,
        0,
        Tri::Either,
    ));
    for (color, relation) in [(0xFFFF_8000, Relation::Me), (0xFF00_B300, Relation::Other)] {
        out.push(Rule {
            relation,
            ..default_rule(
                AgentType::Player,
                Some(color),
                1.0,
                Shape::None,
                0,
                Tri::Either,
            )
        });
    }
    out
}

/// [`default_rules`]' `npc_defaults`: allegiance, quest state
/// (`1 << NotQuestGiver`: no quest), colour, scale.
fn npc_rules(out: &mut Vec<Rule>) {
    use allegiance::{ALLY, MINION, NEUTRAL, NPC_MINIPET, SPIRIT_PET};
    for (a, quest, color, scale) in [
        (NEUTRAL, Tri::Either, 0xFF00_00DC, 1.0),
        (ALLY, Tri::No, 0xFF00_B300, 1.0),
        (NPC_MINIPET, Tri::No, 0xFF99_FF99, 1.0),
        (SPIRIT_PET, Tri::No, 0xFF60_8000, 1.0),
        (MINION, Tri::No, 0xFF00_8060, 0.5),
    ] {
        out.push(Rule {
            quest,
            ..default_rule(
                AgentType::Npc,
                Some(color),
                scale,
                Shape::None,
                allegiance_bit(a),
                Tri::Either,
            )
        });
    }
}

/// [`default_rules`]' enemy bosses, one per profession in its colour.
fn boss_rules(out: &mut Vec<Rule>) {
    for (p, &color) in PROFESSION_COLORS.iter().enumerate().skip(1) {
        out.push(Rule {
            profession: u8::try_from(p).unwrap_or(0),
            boss: Tri::Yes,
            ..default_rule(
                AgentType::Npc,
                Some(color),
                0.0,
                Shape::None,
                allegiance_bit(allegiance::ENEMY),
                Tri::Either,
            )
        });
    }
}

/// The seeded "dead" rule's brightness: half as bright.
pub const DEAD_BRIGHTNESS: f32 = -0.5;

/// `MarkerAppearance`.
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct Marker {
    /// `shape`.
    pub shape: Shape,
    /// `color`.
    pub color: u32,
    /// `border_color`.
    pub border_color: u32,
    /// `border_thickness`.
    pub border_thickness: f32,
    /// `size`.
    pub size: f32,
    /// `circle`: how a circle draws.
    pub circle: CircleStyle,
    /// `brightness` (already applied to the colours by [`resolve`]).
    pub brightness: f32,
}

/// `AgentAppearance`.
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct Appearance {
    /// The layers' markers.
    pub layers: [Marker; LAYERS],
    /// The layers a rule touched (bit per layer; layer 0 always).
    pub active_layers: u8,
    /// The first matching rule's text colour that overrides it.
    pub name_tag_color: Option<u32>,
    /// `ResolveAppearance`'s return, the rules
    /// that supplied the first override of a property, the name tag colour,
    /// or stopped their layer.
    pub applied: usize,
}

/// The window's defaults (`default_shape`, `color_default`, the two border
/// thicknesses, `BaseMarkerSize`, `color_agent_damaged_modifier`).
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Defaults {
    /// `default_shape`.
    pub shape: Shape,
    /// `color_default` (`0xFFFFFFFF`).
    pub color: u32,
    /// `agent_border_thickness` (0).
    pub agent_border: f32,
    /// `target_border_thickness` (50).
    pub target_border: f32,
    /// `BaseMarkerSize`.
    pub size: f32,
    /// `color_agent_damaged_modifier` (`0x00505050`).
    pub damaged_modifier: u32,
    /// `default_circle` (`default_circle_filled`, `default_circle_line_thickness`).
    pub circle: CircleStyle,
}

/// The defaults block's prefs and their
/// GWToolbox defaults (`.cpp` 153-159, `ResetAppearanceSettings` 703-712).
/// The size and the two thicknesses are whole numbers here (GWToolbox's
/// floats show `%.0f`); the shape is `Shape_e`'s number (Tear 0 .. Star 4,
/// GWToolbox's persisted `default_shape`).
pub mod defaults {
    use crate::options::{EdenPref, OptionsPrefs, PrefId};

    /// `size_default`.
    pub const SIZE: u32 = 100;
    /// The size's bounds: `DragFloat`'s minimum 1; **OURS** the maximum
    /// (GWToolbox's drag has none).
    pub const SIZE_RANGE: (u32, u32) = (1, 10_000);
    /// `default_shape` (`Tear`).
    pub const SHAPE: u32 = 0;
    /// `color_default`.
    pub const COLOR: u32 = 0xFFFF_FFFF;
    /// `agent_border_thickness`.
    pub const AGENT_BORDER: u32 = 0;
    /// `target_border_thickness`.
    pub const TARGET_BORDER: u32 = 50;
    /// The thicknesses' slider maximum (`SliderFloat(…, 0.f, 100.f)`).
    pub const BORDER_MAX: u32 = 100;
    /// `color_agent_modifier` (the minimap marker's shading; no reader in
    /// Eden yet: the compass draws the client's dots).
    pub const AGENT_MODIFIER: u32 = 0x001E_1E1E;
    /// `color_agent_damaged_modifier`.
    pub const DAMAGED_MODIFIER: u32 = 0x0050_5050;
    /// `default_circle.filled` (on).
    pub const CIRCLE_FILLED: u32 = 1;
    /// `default_circle.line_thickness` (whole numbers here, as the borders).
    pub const CIRCLE_LINE: u32 = 5;

    /// The block's prefs, in the window's order.
    pub const PREFS: [EdenPref; 9] = [
        EdenPref::AppearanceDefaultSize,
        EdenPref::AppearanceDefaultShape,
        EdenPref::AppearanceDefaultColour,
        EdenPref::AppearanceAgentBorder,
        EdenPref::AppearanceTargetBorder,
        EdenPref::AppearanceAgentModifier,
        EdenPref::AppearanceDamagedModifier,
        EdenPref::AppearanceCircleFilled,
        EdenPref::AppearanceCircleLine,
    ];

    /// Layer 0's defaults from the prefs (`BaseMarkerSize`: a size below 1
    /// is 100).
    #[must_use]
    pub fn from_prefs(prefs: &OptionsPrefs) -> super::Defaults {
        let get = |p| prefs.get(PrefId::Eden(p));
        #[allow(clippy::cast_precision_loss, reason = "whole numbers to 10 000")]
        let float = |p| get(p) as f32;
        let size = float(EdenPref::AppearanceDefaultSize);
        super::Defaults {
            shape: usize::try_from(get(EdenPref::AppearanceDefaultShape))
                .ok()
                .and_then(|i| super::rules_file::SHAPES.get(i).copied())
                .unwrap_or(super::Shape::Tear),
            color: get(EdenPref::AppearanceDefaultColour),
            agent_border: float(EdenPref::AppearanceAgentBorder),
            target_border: float(EdenPref::AppearanceTargetBorder),
            size: if size >= 1.0 { size } else { 100.0 },
            damaged_modifier: get(EdenPref::AppearanceDamagedModifier),
            circle: super::CircleStyle {
                filled: get(EdenPref::AppearanceCircleFilled) != 0,
                line_thickness: float(EdenPref::AppearanceCircleLine),
            },
        }
    }
}

const PROP_SHAPE: u32 = 1;
const PROP_COLOR: u32 = 2;
const PROP_BORDER_COLOR: u32 = 4;
const PROP_SCALE: u32 = 8;
const PROP_BORDER_THICKNESS: u32 = 16;
const PROP_BRIGHTNESS: u32 = 32;
const ALL_PROPS: u32 = 63;

fn copy(marker: &mut Marker, source: &Marker, props: u32) {
    if props & PROP_SHAPE != 0 {
        marker.shape = source.shape;
        marker.circle = source.circle;
    }
    if props & PROP_COLOR != 0 {
        marker.color = source.color;
    }
    if props & PROP_BORDER_COLOR != 0 {
        marker.border_color = source.border_color;
    }
    if props & PROP_SCALE != 0 {
        marker.size = source.size;
    }
    if props & PROP_BORDER_THICKNESS != 0 {
        marker.border_thickness = source.border_thickness;
    }
    if props & PROP_BRIGHTNESS != 0 {
        marker.brightness = source.brightness;
    }
}

/// `Colors::Sub`: each channel minus, floored at 0.
const fn sub(a: u32, b: u32) -> u32 {
    let mut out = 0u32;
    let mut shift = 0_u32;
    while shift < 32 {
        let x = (a >> shift) & 0xff;
        let y = (b >> shift) & 0xff;
        out |= x.saturating_sub(y) << shift;
        shift = shift.saturating_add(8);
    }
    out
}

/// `ApplyBrightness`: each colour channel toward black (below 0, times
/// `1 + b`) or toward white (above 0, plus `(255 - c) * b`); alpha kept.
#[must_use]
pub fn apply_brightness(color: u32, brightness: f32) -> u32 {
    if brightness == 0.0 || !brightness.is_finite() {
        return color;
    }
    let amount = brightness.clamp(-1.0, 1.0);
    let shift = |channel: u32| {
        #[allow(clippy::cast_precision_loss, reason = "a byte")]
        let value = channel as f32;
        let out = if amount < 0.0 {
            value * (1.0 + amount)
        } else {
            (255.0 - value).mul_add(amount, value)
        };
        #[allow(
            clippy::cast_possible_truncation,
            clippy::cast_sign_loss,
            reason = "0..=255, truncated as the C cast"
        )]
        let byte = out.clamp(0.0, 255.0) as u32;
        byte
    };
    let mut out = color & 0xFF00_0000;
    for at in [0_u32, 8, 16] {
        out |= shift((color >> at) & 0xff) << at;
    }
    out
}

/// `ResolveAppearance` of an agent with `matches` (in rule order);
/// `targeted` picks the target border (the caller's target AND selectable,
/// [`Rules::matches_selectable`]); `damaged_enemy` (alive, enemy, at most
/// 90 % health) darkens a colour a rule set, unless that rule is a `Marked`
/// one; then each layer's brightness shifts its colours.
#[must_use]
pub fn resolve(matches: &[&Rule], d: &Defaults, targeted: bool, damaged_enemy: bool) -> Appearance {
    resolve_in_team(matches, d, (targeted, damaged_enemy), None)
}

/// Whether `rule` gives the marker one of the colours every profile starts
/// with. Not the marked agents' one: the player marked them.
fn seeded_colour(rule: &Rule) -> bool {
    static SEEDED: std::sync::LazyLock<Vec<Rule>> =
        std::sync::LazyLock::new(|| default_rules(100.0));
    rule.layer == 0 && rule.target != TargetState::Marked && SEEDED.contains(rule)
}

/// [`resolve`] of an agent whose team has the colour `team` (OURS: on a map
/// with teams GWToolbox's markers keep the rules' colours): it takes the place
/// of the default colour and of the seeded rules', and a rule of the player's
/// own still wins.
#[must_use]
pub fn resolve_in_team(
    matches: &[&Rule],
    d: &Defaults,
    (targeted, damaged_enemy): (bool, bool),
    team: Option<u32>,
) -> Appearance {
    let own_colour = team.unwrap_or(d.color);
    let mut a = Appearance {
        active_layers: 1,
        ..Appearance::default()
    };
    a.layers[0] = Marker {
        shape: d.shape,
        color: own_colour,
        border_color: own_colour,
        border_thickness: if targeted {
            d.target_border
        } else {
            d.agent_border
        },
        size: d.size,
        circle: d.circle,
        brightness: 0.0,
    };
    let mut resolved = [0u32; LAYERS];
    let mut color_rules: [Option<&Rule>; LAYERS] = [None; LAYERS];
    let mut stopped = 0u8;
    for &rule in matches {
        let tag = a.name_tag_color.is_none() && rule.override_text_color;
        if tag {
            a.name_tag_color = Some(rule.color_text);
        }
        let layer = rule.layer.min(LAYERS - 1);
        let bit = 1u8 << layer;
        if stopped & bit != 0 {
            a.applied = a.applied.saturating_add(usize::from(tag));
            continue;
        }
        let on = |b: bool, p: u32| if b { p } else { 0 };
        let set = on(rule.override_shape && rule.shape != Shape::None, PROP_SHAPE)
            | on(
                rule.override_color && !(team.is_some() && seeded_colour(rule)),
                PROP_COLOR,
            )
            | on(rule.override_border_color, PROP_BORDER_COLOR)
            | on(rule.override_scale && rule.scale > 0.0, PROP_SCALE)
            | on(rule.override_border_thickness, PROP_BORDER_THICKNESS)
            | on(rule.override_brightness, PROP_BRIGHTNESS);
        let (Some(marker), Some(done), Some(colour_rule)) = (
            a.layers.get_mut(layer),
            resolved.get_mut(layer),
            color_rules.get_mut(layer),
        ) else {
            a.applied = a.applied.saturating_add(usize::from(tag));
            continue;
        };
        let props = set & !*done;
        let source = Marker {
            shape: rule.shape,
            color: rule.color,
            border_color: rule.border_color,
            border_thickness: rule.border_thickness,
            size: d.size * rule.scale,
            circle: rule.circle,
            brightness: rule.brightness,
        };
        copy(marker, &source, props);
        if props & PROP_COLOR != 0 {
            *colour_rule = Some(rule);
        }
        *done |= props;
        if *done != 0 {
            a.active_layers |= bit;
        }
        if rule.stop {
            stopped |= bit;
        }
        a.applied = a
            .applied
            .saturating_add(usize::from(tag || props != 0 || rule.stop));
    }
    let base = a.layers[0];
    let base_rule = color_rules[0];
    let layers = a
        .layers
        .iter_mut()
        .zip(resolved)
        .zip(color_rules.iter_mut());
    for ((marker, done), colour_rule) in layers.skip(1) {
        let inherited = ALL_PROPS & !done;
        copy(marker, &base, inherited);
        if inherited & PROP_COLOR != 0 {
            *colour_rule = base_rule;
        }
    }
    for (marker, rule) in a.layers.iter_mut().zip(color_rules) {
        if damaged_enemy && rule.is_some_and(|r| r.target != TargetState::Marked) {
            marker.color = sub(marker.color, d.damaged_modifier);
        }
        marker.color = apply_brightness(marker.color, marker.brightness);
        marker.border_color = apply_brightness(marker.border_color, marker.brightness);
    }
    a
}

/// How long the character view's alert
/// keeps the combat bit (GWToolbox's `Combat` state) after its last call: the
/// view action it (re)starts lasts 4.0 s; its end clears the alert.
pub const ALERT_SECONDS: f32 = 4.0;

/// The agent a processed cast view puts in combat, as the alert's
/// callers do: an attack or skill warmup on its agent, a damage or miss
/// effect on the agent hit.
/// The other callers come from
/// `crate::casting::CastFeed::take_alerts` (execute, execute-post, spell
/// adjust, the trigger).
#[must_use]
pub const fn alerted_by(view: &crate::casting::CastView) -> Option<u32> {
    use crate::casting::CastView as V;
    match *view {
        V::SpellWarmup { agent, .. }
        | V::SkillWarmup { agent, .. }
        | V::Attack { agent, .. }
        | V::Damage { agent, .. }
        | V::Miss { agent, .. } => Some(agent),
        _ => None,
    }
}

/// The agent a cast view takes out of combat: its
/// status word with the death bit (death clears the alert).
#[must_use]
pub const fn cleared_by(view: &crate::casting::CastView) -> Option<u32> {
    match *view {
        crate::casting::CastView::Status { agent, status }
            if status & crate::agent_model::death::STATUS_DEAD != 0 =>
        {
            Some(agent)
        }
        _ => None,
    }
}

/// The window's target readout (`Draw`, `.cpp`
/// 828-861) for `layer` of the target's resolved appearance: `target` is
/// its agent id, its matching rules' count and the appearance; `base_size`
/// `BaseMarkerSize`. GWToolbox's lines, in `language`.
#[must_use]
pub fn preview_lines(
    target: Option<(u32, usize, &Appearance)>,
    layer: usize,
    base_size: f32,
    language: crate::ui_strings::Language,
) -> Vec<String> {
    use crate::eden_text::{EdenText, template};
    let text = |t| template(t, language).to_owned();
    let filled = |t, words: [&str; 2]| {
        template(t, language)
            .replace("%str1%", words[0])
            .replace("%str2%", words[1])
    };
    let Some((id, matching, a)) = target else {
        return vec![text(EdenText::QolTransmoNoTarget)];
    };
    let colour = |c: u32| {
        let alpha = f64::from(c >> 24) * 100.0 / 255.0;
        template(EdenText::AppearancePreviewAlpha, language)
            .replace("%str1%", &format!("0x{c:08X}"))
            .replace("%num1%", &format!("{alpha:.0}"))
    };
    let mut out = vec![
        template(EdenText::AppearancePreviewTarget, language)
            .replace("%num1%", &id.to_string())
            .replace("%num2%", &matching.to_string())
            .replace("%num3%", &a.applied.to_string()),
    ];
    let layer = layer.min(LAYERS - 1);
    if a.active_layers & (1u8 << layer) == 0 {
        out.push(text(EdenText::AppearancePreviewNoMarker));
    }
    let marker = a.layers.get(layer).copied().unwrap_or_default();
    let shape = match marker.shape {
        Shape::None => EdenText::DropGroupNone,
        Shape::Tear => EdenText::AppearanceShapeTear,
        Shape::Circle => EdenText::AppearanceShapeCircle,
        Shape::Quad => EdenText::AppearanceShapeSquare,
        Shape::Star => EdenText::AppearanceShapeStar,
    };
    let base = if base_size > 0.0 { base_size } else { 100.0 };
    let size = format!("{:.1} ({:.2}x)", marker.size, marker.size / base);
    out.push(filled(
        EdenText::AppearancePreviewSize,
        [&size, template(shape, language)],
    ));
    out.push(filled(
        EdenText::AppearancePreviewMarker,
        [&colour(marker.color), ""],
    ));
    if marker.color >> 24 == 0 {
        out.push(text(EdenText::AppearancePreviewNoBorder));
    } else {
        let width = format!("{:.1}", marker.border_thickness);
        out.push(filled(
            EdenText::AppearancePreviewBorder,
            [&colour(marker.border_color), &width],
        ));
    }
    out.push(a.name_tag_color.map_or_else(
        || text(EdenText::AppearancePreviewNameTagGame),
        |c| filled(EdenText::AppearancePreviewNameTag, [&colour(c), ""]),
    ));
    out
}

#[cfg(test)]
mod tests;
