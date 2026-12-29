//! What a tag says: the agent's coded name, which answers, in order:
//!
//! 1. the player's own override name — not
//!    done;
//! 2. the agent's own name, when it has one: the server's `155
//!    MonsterUniqueName` ([`NameBook::set_unique`]);
//! 3. a hero's encoded name id ([`NameBook::set_heroes`],
//!    [`hero_name`]; a mercenary hero's own name is not done);
//! 4. by the agent's model tag: an NPC's class name (the `86` record's encoded name), or a
//!    player's: template `0xaa9` around the `89` record's text ([`player_name`]).
//!
//! The name then gets a player's guild tag ([`guild_template`], [`guild_tagged`]); a dead
//! non-player's is wrapped in template `0x7eb` (not done: no death state here).
//!
//! **A name is personal data**: [`NameBook`]'s `Debug` prints
//! counts only, and the units leave only as a sealed [`WireText`].

use std::collections::BTreeMap;

use eden_text::{TERM_FINAL, TERM_INTERMEDIATE, encode_u32};

use crate::agent_model::AgentKind;
use crate::chat::line::valid;
use crate::ui_strings::WireText;

/// The template of a player's name (`0xaa9`).
pub const PLAYER_NAME_TEMPLATE: u32 = 0xaa9;

/// The literal wrapper (`0x108 0x107 <text> 0x1`).
pub const LITERAL_TEMPLATE: u32 = 0x8;

/// The literal `%str1%` parameter.
const STR1_LITERAL: u16 = 0x107;

/// `template` with `text` as its literal `%str1%`, terminated; `None` when the result does not
/// validate.
fn literal(template: u32, text: &[u16]) -> Option<WireText> {
    let mut units = encode_u32(template);
    units.push(STR1_LITERAL);
    units.extend_from_slice(text);
    units.extend([TERM_INTERMEDIATE, TERM_FINAL]);
    valid(&units).then(|| WireText::from_wire(units))
}

/// A hero's coded name from its hero data row's name string (`crate::party::hero_name_ids`).
#[must_use]
pub fn hero_name(name_id: u32) -> Option<WireText> {
    let mut units = encode_u32(name_id);
    units.push(TERM_FINAL);
    valid(&units).then(|| WireText::from_wire(units))
}

/// A player's coded name from its `89` record's text.
#[must_use]
pub fn player_name(text: &[u16]) -> Option<WireText> {
    literal(PLAYER_NAME_TEMPLATE, text)
}

/// `template` with a coded name as its `%str1%` segment (`0x10A`) and `num` as `%num1%`
/// (`0x101`), as the trade window names its partner; `None` when the result does not validate.
#[must_use]
pub fn naming(template: u32, name: &WireText, num: Option<u32>) -> Option<WireText> {
    /// `%num1%`.
    const NUM1: u16 = 0x101;
    let inner = name.units();
    let inner = match inner.split_last() {
        Some((&TERM_FINAL, rest)) => rest,
        _ => inner,
    };
    let mut units = encode_u32(template);
    units.push(eden_text::PARAM_SEGMENT_FIRST);
    units.extend_from_slice(inner);
    units.push(TERM_INTERMEDIATE);
    if let Some(n) = num {
        units.push(NUM1);
        units.extend(encode_u32(n));
    }
    units.push(TERM_FINAL);
    valid(&units).then(|| WireText::from_wire(units))
}

/// `template` with two coded names as `%str1%` and `%str2%`, as the upgrade window's prompt
/// (`0xcca7`, the component's and the target's names); `None` when the result does not
/// validate.
#[must_use]
pub fn naming_two(template: u32, first: &WireText, second: &WireText) -> Option<WireText> {
    /// `%str2%`.
    const STR2_SEGMENT: u16 = 0x10B;
    let inner = |w: &WireText| -> Vec<u16> {
        let units = w.units();
        match units.split_last() {
            Some((&TERM_FINAL, rest)) => rest.to_vec(),
            _ => units.to_vec(),
        }
    };
    let mut units = encode_u32(template);
    units.push(eden_text::PARAM_SEGMENT_FIRST);
    units.extend(inner(first));
    units.push(TERM_INTERMEDIATE);
    units.push(STR2_SEGMENT);
    units.extend(inner(second));
    units.extend([TERM_INTERMEDIATE, TERM_FINAL]);
    valid(&units).then(|| WireText::from_wire(units))
}

/// `template` with a table string as `%str1%` and a coded name as `%str2%`, as the Skills and
/// Attributes window's caption names its agent (`0xca3c`, `0x8c2e`); `None` when the result
/// does not validate.
#[must_use]
pub fn naming_pair(template: u32, first: u32, name: &WireText) -> Option<WireText> {
    /// `%str2%`.
    const STR2_SEGMENT: u16 = 0x10B;
    let inner = name.units();
    let inner = match inner.split_last() {
        Some((&TERM_FINAL, rest)) => rest,
        _ => inner,
    };
    let mut units = encode_u32(template);
    units.push(eden_text::PARAM_SEGMENT_FIRST);
    units.extend(encode_u32(first));
    units.push(TERM_INTERMEDIATE);
    units.push(STR2_SEGMENT);
    units.extend_from_slice(inner);
    units.extend([TERM_INTERMEDIATE, TERM_FINAL]);
    valid(&units).then(|| WireText::from_wire(units))
}

/// The guild-tag templates, each with the name a segment and the tag a literal. The colour is
/// the template's.
pub mod guild_tag {
    /// `%str1% [lbracket]%str2%[rbracket]`: an explorable, or a guild that
    /// is neither the player's nor a ranked ally.
    pub const PLAIN: u32 = 0x813;
    /// In an outpost, the player's own guild.
    pub const OWN: u32 = 0x814;
    /// In an outpost, an alliance guild of the client's alliance
    /// of rank [`ALLY_RANK_MIN`] or more.
    pub const ALLY: u32 = 0x7f41;
    /// See [`ALLY`]; a lower rank takes [`PLAIN`].
    pub const ALLY_RANK_MIN: u8 = 2;
}

/// The guild-tag template for a player whose guild is the player's own (`own`) or an alliance
/// member's of rank `ally_rank` (`None`: not in the alliance), in an outpost (`outpost`) or
/// not.
#[must_use]
pub fn guild_template(outpost: bool, own: bool, ally_rank: Option<u8>) -> u32 {
    if !outpost {
        guild_tag::PLAIN
    } else if own {
        guild_tag::OWN
    } else if ally_rank.is_some_and(|r| r >= guild_tag::ALLY_RANK_MIN) {
        guild_tag::ALLY
    } else {
        guild_tag::PLAIN
    }
}

/// `name` with the literal guild `tag` (`wchar[6]`, `288`/`289`); `None` when it does not
/// validate.
#[must_use]
pub fn guild_tagged(template: u32, name: &WireText, tag: &[u16]) -> Option<WireText> {
    use crate::guild_window::{Arg, coded_wire};
    /// `%str1%` as a segment.
    const NAME: u8 = 10;
    /// `%str2%` as a literal.
    const TAG: u8 = 8;
    coded_wire(
        template,
        &[(NAME, Arg::Coded(name.units())), (TAG, Arg::Literal(tag))],
    )
}

/// A coded name from the wire (`86`'s, `155`'s), terminated; `None` when it
/// is empty or does not validate.
#[must_use]
pub fn wire_name(coded: &[u16]) -> Option<WireText> {
    let mut units = coded.to_vec();
    if units.last() != Some(&TERM_FINAL) {
        units.push(TERM_FINAL);
    }
    (units.len() > 1 && valid(&units)).then(|| WireText::from_wire(units))
}

/// A synthetic agent's tag (the offline set, `EDEN_AGENTS`), as that variable
/// names it — the NPC model's file id, or `p` and the player's appearance word
/// in hex — in the literal wrapper. No client text.
#[must_use]
pub fn synthetic_name(kind: &AgentKind) -> Option<WireText> {
    let text = match kind {
        AgentKind::Npc { model_file_id } => model_file_id.to_string(),
        AgentKind::CompositeNpc {
            skeleton_file_id, ..
        } => format!("c{skeleton_file_id}"),
        AgentKind::Player { appearance, .. } => format!("p{appearance:x}"),
        AgentKind::GroundItem(item) => format!("i{}", item.file_id),
    };
    let units: Vec<u16> = text.encode_utf16().collect();
    literal(LITERAL_TEMPLATE, &units)
}

/// `text` as a tag in the literal wrapper (the viewer's dev agent explorer
/// names its agents so). No client text.
#[must_use]
pub fn literal_name(text: &str) -> Option<WireText> {
    let units: Vec<u16> = text.encode_utf16().collect();
    literal(LITERAL_TEMPLATE, &units)
}

/// The names the tags read: the class tables by tagged model id and the agents' own names.
///
/// A gadget's name (the target bar's): the gadget record's own name (`275 SetName`, kept with
/// the agents' own names) else its class's (`263 Class`), the class tables kept apart by the
/// untagged class id. Assumed: the gadget agent's class id is `32`'s model field.
#[derive(Clone, Default)]
pub struct NameBook {
    class: BTreeMap<u32, WireText>,
    unique: BTreeMap<u32, WireText>,
    heroes: BTreeMap<u32, WireText>,
    gadget_class: BTreeMap<u32, WireText>,
}

impl std::fmt::Debug for NameBook {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("NameBook")
            .field("class", &self.class.len())
            .field("unique", &self.unique.len())
            .field("heroes", &self.heroes.len())
            .field("gadget_class", &self.gadget_class.len())
            .finish()
    }
}

impl NameBook {
    /// The class record for tagged model id `model_id` (`86`, `89`): its
    /// name, or `None` to forget it (`90`, or a name that did not validate).
    pub fn set_class(&mut self, model_id: u32, name: Option<WireText>) {
        match name {
            Some(name) => self.class.insert(model_id, name),
            None => self.class.remove(&model_id),
        };
    }

    /// Tagged model id `model_id`'s class name (`86`'s, `89`'s).
    #[must_use]
    pub fn class_name(&self, model_id: u32) -> Option<WireText> {
        self.class.get(&model_id).cloned()
    }

    /// Agent `agent`'s own name (`155`); `None` forgets it.
    pub fn set_unique(&mut self, agent: u32, name: Option<WireText>) {
        match name {
            Some(name) => self.unique.insert(agent, name),
            None => self.unique.remove(&agent),
        };
    }

    /// Every agent's own name, its agent in the instance yet or not.
    pub fn unique_names(&self) -> impl Iterator<Item = (u32, &WireText)> {
        self.unique.iter().map(|(&agent, name)| (agent, name))
    }

    /// Forgets every agent's own name (a new instance; the class tables
    /// stay, as the kinds do).
    pub fn clear_unique(&mut self) {
        self.unique.clear();
    }

    /// The heroes' agents and their names (the party table's `450
    /// HeroAdd`s), replacing the last set.
    pub fn set_heroes(&mut self, heroes: impl IntoIterator<Item = (u32, WireText)>) {
        self.heroes = heroes.into_iter().collect();
    }

    /// The coded name for an agent tagged `model_id`: its own name, else a hero's, else its
    /// class's.
    #[must_use]
    pub fn coded_name(&self, agent: u32, model_id: u32) -> Option<WireText> {
        self.unique
            .get(&agent)
            .or_else(|| self.heroes.get(&agent))
            .or_else(|| self.class.get(&model_id))
            .cloned()
    }

    /// Gadget class `class`'s name (`263`); `None` forgets it.
    pub fn set_gadget_class(&mut self, class: u32, name: Option<WireText>) {
        match name {
            Some(name) => self.gadget_class.insert(class, name),
            None => self.gadget_class.remove(&class),
        };
    }

    /// A gadget's name: its own, else its class's.
    #[must_use]
    pub fn gadget_name(&self, agent: u32, class: u32) -> Option<WireText> {
        self.unique
            .get(&agent)
            .or_else(|| self.gadget_class.get(&class))
            .cloned()
    }
}
