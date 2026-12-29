//! The explorer's Effect viewer index (**OURS**: the client has no effect
//! list): every effect and aura id with its model file, and the skills that
//! name each effect.
//!
//! - An **effect** is an index into the effect table (read from the game executable,
//!   [`crate::agent_model::cast::EffectTable::from_exe`]): an archive model
//!   file, with a tame-content variant. An **aura** is an index into the aura
//!   table (`EffectTable::auras`), a model file alone.
//! - A skill names up to six effects ([`crate::skill::SkillRecord::effects`]),
//!   by role ([`SkillRole`]). The caster overhead word is the warmup's caster
//!   effect; the other roles carry GWCA's field names (assumed: in play the
//!   server sends those effects).
//! - **Uses** ([`Uses`], the census): which maps place a model file as a
//!   prop, which labelled weapons are it, and how many particle clouds and
//!   lightning records each file carries. A prop or weapon model with an
//!   emitter and no table record is listed as a **model** entry.
//!
//! Built at run time from the tables Eden reads; nothing is cached on disk.

use std::collections::{BTreeMap, BTreeSet};

use crate::skill::SkillId;

pub mod census;
pub mod compose;
pub mod structure;
#[cfg(test)]
mod tests;

/// Which table an entry is from.
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub enum EffectKind {
    /// The effect table.
    Effect,
    /// The aura table.
    Aura,
    /// A prop or weapon model with emitters (no table record; id = file).
    Model,
}

impl EffectKind {
    /// The row's word for it.
    #[must_use]
    pub const fn as_str(self) -> &'static str {
        match self {
            Self::Effect => "effect",
            Self::Aura => "aura",
            Self::Model => "model",
        }
    }
}

/// One table record with a model.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct EffectEntry {
    /// Its table.
    pub kind: EffectKind,
    /// Its id: the record's index.
    pub id: u32,
    /// The model file.
    pub file: u32,
    /// The tame-content model file (`0`: none; auras have none).
    pub tame_file: u32,
}

/// Where a skill names an effect: its record's six effect words, in order.
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub enum SkillRole {
    /// On the caster at the warmup.
    CasterOverhead,
    /// On the caster's body.
    CasterBody,
    /// On the target's body.
    TargetBody,
    /// Over the target's head.
    TargetOverhead,
    /// The first projectile.
    Projectile1,
    /// The second projectile.
    Projectile2,
}

impl SkillRole {
    /// The six, in the record's order.
    pub const ALL: [Self; crate::skill::EFFECT_COUNT] = [
        Self::CasterOverhead,
        Self::CasterBody,
        Self::TargetBody,
        Self::TargetOverhead,
        Self::Projectile1,
        Self::Projectile2,
    ];

    /// A short label.
    #[must_use]
    pub const fn as_str(self) -> &'static str {
        match self {
            Self::CasterOverhead => "caster overhead",
            Self::CasterBody => "caster body",
            Self::TargetBody => "target body",
            Self::TargetOverhead => "target overhead",
            Self::Projectile1 => "projectile 1",
            Self::Projectile2 => "projectile 2",
        }
    }
}

/// One skill's use of an effect.
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord)]
pub struct SkillUse {
    /// The skill.
    pub skill: SkillId,
    /// The word naming the effect.
    pub role: SkillRole,
}

/// What the kind filter keeps.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum KindFilter {
    /// Both tables.
    #[default]
    All,
    /// That table only.
    Only(EffectKind),
}

impl KindFilter {
    fn keeps(self, kind: EffectKind) -> bool {
        match self {
            Self::All => true,
            Self::Only(only) => only == kind,
        }
    }
}

/// What the "used by" filter keeps.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum UsedBy {
    /// Everything.
    #[default]
    Any,
    /// Effects a skill names.
    Skill,
    /// Model files a map places as a prop.
    Prop,
    /// Model files a labelled weapon is.
    Item,
}

/// A model file's emitters.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct Emitters {
    /// Particle clouds.
    pub clouds: usize,
    /// Lightning records.
    pub bolts: usize,
    /// The clouds' emitters.
    pub emitters: usize,
    /// Of them, those spawning on a parent model's vertices (none on a
    /// model drawn alone).
    pub vertex_emitters: usize,
}

impl Emitters {
    /// It draws something of its own.
    #[must_use]
    pub const fn any(self) -> bool {
        self.clouds > 0 || self.bolts > 0
    }

    /// Of `clouds`, `bolts` (from the file's tables).
    #[must_use]
    pub fn of(clouds: Option<&eden_assets::particles::ParticleClouds>, bolts: usize) -> Self {
        let (clouds, emitters, vertex_emitters) = clouds.map_or((0, 0, 0), |t| {
            let vertex = t
                .emitters
                .iter()
                .filter(|e| e.shape == eden_assets::particles::EmitterShape::ModelVertices)
                .count();
            (t.clouds.len(), t.emitters.len(), vertex)
        });
        Self {
            clouds,
            bolts,
            emitters,
            vertex_emitters,
        }
    }

    /// Only clouds, every emitter on a parent's vertices: nothing shows on
    /// a model drawn alone.
    #[must_use]
    pub const fn vertex_only(self) -> bool {
        self.bolts == 0 && self.emitters > 0 && self.vertex_emitters == self.emitters
    }
}

/// [`EffectIndex::blank_counts`].
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct BlankCounts {
    /// Effect and aura entries.
    pub entries: usize,
    /// Their file did not read.
    pub unread: usize,
    /// No cloud, no lightning.
    pub no_emitters: usize,
    /// Every emitter on a parent's vertices.
    pub vertex_only: usize,
}

/// The census's links, by model file.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Uses {
    /// The maps placing the file as a prop, with the instance count, by map.
    pub maps: BTreeMap<u32, Vec<(u32, usize)>>,
    /// The labelled weapons that are the file.
    pub items: BTreeMap<u32, Vec<String>>,
    /// Each read file's emitters (a file that would not read is absent).
    pub emitters: BTreeMap<u32, Emitters>,
}

/// What the search box asks for.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Query {
    /// Nothing typed: every entry.
    All,
    /// Decimal digits: the entries whose id or file, in decimal, starts with
    /// them.
    Decimal(String),
    /// `0x` then hex digits (lowercase): the same in hex.
    Hex(String),
    /// `s<skill id>`: the effects that skill names.
    Skill(u32),
    /// `m<map file id>`: the files that map places.
    Map(u32),
    /// Any other text (lowercase): the entries a skill whose name holds it
    /// names, and the files a weapon whose label holds it is.
    Text(String),
    /// A prefix with no number after it (`s`, `m`, `0x` with a non-hex
    /// digit): nothing matches.
    Invalid,
}

impl Query {
    /// Parses the search box.
    #[must_use]
    pub fn parse(text: &str) -> Self {
        let text = text.trim();
        if text.is_empty() {
            return Self::All;
        }
        let numbered = |prefix: char| {
            let upper = prefix.to_ascii_uppercase();
            let rest = text
                .strip_prefix(prefix)
                .or_else(|| text.strip_prefix(upper))?;
            let rest = rest.trim();
            rest.chars()
                .next()
                .is_some_and(|c| c.is_ascii_digit())
                .then_some(rest)
        };
        if let Some(rest) = numbered('s') {
            return parse_number(rest).map_or(Self::Invalid, Self::Skill);
        }
        if let Some(rest) = numbered('m') {
            return parse_number(rest).map_or(Self::Invalid, Self::Map);
        }
        if let Some(hex) = text.strip_prefix("0x").or_else(|| text.strip_prefix("0X")) {
            return if hex.is_empty() {
                Self::All
            } else if hex.chars().all(|c| c.is_ascii_hexdigit()) {
                Self::Hex(hex.to_ascii_lowercase())
            } else {
                Self::Invalid
            };
        }
        if text.chars().all(|c| c.is_ascii_digit()) {
            return Self::Decimal(text.to_owned());
        }
        Self::Text(text.to_lowercase())
    }
}

/// A decimal or `0x` hex number.
fn parse_number(text: &str) -> Option<u32> {
    match text.strip_prefix("0x").or_else(|| text.strip_prefix("0X")) {
        Some(hex) => u32::from_str_radix(hex, 16).ok(),
        None => text.parse().ok(),
    }
}

/// The index: the entries in table order (effects, then auras, then models
/// by file) and each effect's skill uses.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct EffectIndex {
    entries: Vec<EffectEntry>,
    skill_uses: BTreeMap<u32, Vec<SkillUse>>,
    uses: Uses,
    /// Skill id -> its English name, when read.
    skill_names: BTreeMap<u32, String>,
    /// The skills with an effect word, for the composites, by id.
    skills: Vec<compose::SkillListing>,
}

impl EffectIndex {
    /// From the effect table's `(id, file, tame file)` records, the aura
    /// table's, and each skill's six effect words. A record with no model
    /// (file `0`) is left out; a skill word is an effect when it is not `0`
    /// and below the effect table's length (the table's length is "none").
    pub fn build(
        effects: impl IntoIterator<Item = (u32, u32, u32)>,
        auras: impl IntoIterator<Item = (u32, u32, u32)>,
        skills: impl IntoIterator<Item = (SkillId, [u32; crate::skill::EFFECT_COUNT])>,
    ) -> Self {
        let mut entries: Vec<EffectEntry> = effects
            .into_iter()
            .map(|(id, file, tame_file)| EffectEntry {
                kind: EffectKind::Effect,
                id,
                file,
                tame_file,
            })
            .collect();
        let limit = u32::try_from(entries.len()).unwrap_or(u32::MAX);
        entries.extend(auras.into_iter().map(|(id, file, _)| EffectEntry {
            kind: EffectKind::Aura,
            id,
            file,
            tame_file: 0,
        }));
        entries.retain(|e| e.file != 0);
        let mut skill_uses: BTreeMap<u32, Vec<SkillUse>> = BTreeMap::new();
        for (skill, words) in skills {
            for (role, effect) in SkillRole::ALL.into_iter().zip(words) {
                if effect != 0 && effect < limit {
                    skill_uses
                        .entry(effect)
                        .or_default()
                        .push(SkillUse { skill, role });
                }
            }
        }
        Self {
            entries,
            skill_uses,
            uses: Uses::default(),
            skill_names: BTreeMap::new(),
            skills: Vec::new(),
        }
    }

    /// Adds the skills' names (skill id -> name).
    #[must_use]
    pub fn with_skill_names(mut self, names: BTreeMap<u32, String>) -> Self {
        self.skill_names = names;
        self
    }

    /// Adds the skills a composite is made of (those with no effect word are
    /// left out), by id.
    #[must_use]
    pub fn with_skills(mut self, skills: impl IntoIterator<Item = compose::SkillListing>) -> Self {
        self.skills = skills
            .into_iter()
            .filter(|s| s.shape.effects.iter().any(|&w| w != 0))
            .collect();
        self.skills.sort_by_key(|s| s.id);
        self
    }

    /// The skills with an effect word, by id.
    #[must_use]
    pub fn skills(&self) -> &[compose::SkillListing] {
        &self.skills
    }

    /// Skill `id`'s listing.
    #[must_use]
    pub fn skill(&self, id: u32) -> Option<&compose::SkillListing> {
        self.skills
            .binary_search_by_key(&id, |s| s.id)
            .ok()
            .and_then(|at| self.skills.get(at))
    }

    /// Skill `id`'s name, when read.
    #[must_use]
    pub fn skill_name(&self, id: u32) -> Option<&str> {
        self.skill_names.get(&id).map(String::as_str)
    }

    /// Adds the census: replaces the uses and the model entries, one per prop
    /// or weapon file with an emitter that no table record names.
    #[must_use]
    pub fn with_uses(mut self, uses: Uses) -> Self {
        self.entries.retain(|e| e.kind != EffectKind::Model);
        let tables: BTreeSet<u32> = self
            .entries
            .iter()
            .flat_map(|e| [e.file, e.tame_file])
            .collect();
        let models: BTreeSet<u32> = uses
            .maps
            .keys()
            .chain(uses.items.keys())
            .copied()
            .filter(|file| !tables.contains(file))
            .filter(|file| uses.emitters.get(file).is_some_and(|e| e.any()))
            .collect();
        self.entries
            .extend(models.into_iter().map(|file| EffectEntry {
                kind: EffectKind::Model,
                id: file,
                file,
                tame_file: 0,
            }));
        self.uses = uses;
        self
    }

    /// The census has been added.
    #[must_use]
    pub fn has_uses(&self) -> bool {
        !self.uses.emitters.is_empty()
    }

    /// The maps placing `file`, by map.
    #[must_use]
    pub fn maps_of(&self, file: u32) -> &[(u32, usize)] {
        self.uses.maps.get(&file).map_or(&[], Vec::as_slice)
    }

    /// The labelled weapons that are `file`.
    #[must_use]
    pub fn items_of(&self, file: u32) -> &[String] {
        self.uses.items.get(&file).map_or(&[], Vec::as_slice)
    }

    /// Of the effect and aura entries: how many there are, whose file the
    /// census did not read, whose file has no cloud and no lightning (a
    /// mesh, or nothing), and whose clouds all spawn on a parent's vertices.
    #[must_use]
    #[expect(
        clippy::arithmetic_side_effects,
        reason = "each count is at most the entry count"
    )]
    pub fn blank_counts(&self) -> BlankCounts {
        let mut counts = BlankCounts::default();
        for e in self.entries.iter().filter(|e| e.kind != EffectKind::Model) {
            counts.entries += 1;
            match self.emitters_of(e.file) {
                None => counts.unread += 1,
                Some(m) if !m.any() => counts.no_emitters += 1,
                Some(m) if m.vertex_only() => counts.vertex_only += 1,
                Some(_) => {}
            }
        }
        counts
    }

    /// `file`'s emitters, when the census read it.
    #[must_use]
    pub fn emitters_of(&self, file: u32) -> Option<Emitters> {
        self.uses.emitters.get(&file).copied()
    }

    fn used_by(&self, e: &EffectEntry, by: UsedBy) -> bool {
        let files = [e.file, e.tame_file];
        match by {
            UsedBy::Any => true,
            UsedBy::Skill => e.kind == EffectKind::Effect && self.skill_uses.contains_key(&e.id),
            UsedBy::Prop => files
                .iter()
                .any(|f| *f != 0 && self.uses.maps.contains_key(f)),
            UsedBy::Item => files
                .iter()
                .any(|f| *f != 0 && self.uses.items.contains_key(f)),
        }
    }

    /// Every entry, effects first.
    #[must_use]
    pub fn entries(&self) -> &[EffectEntry] {
        &self.entries
    }

    /// The skills naming effect `id`, by skill then role.
    #[must_use]
    pub fn skill_uses(&self, id: u32) -> &[SkillUse] {
        self.skill_uses.get(&id).map_or(&[], Vec::as_slice)
    }

    /// The entries `query` and `kind` keep, as indices into
    /// [`Self::entries`].
    #[must_use]
    pub fn search(&self, query: &Query, kind: KindFilter, by: UsedBy) -> Vec<usize> {
        let skill_effects: Vec<u32> = match query {
            Query::Skill(skill) => self
                .skill_uses
                .iter()
                .filter(|(_, uses)| uses.iter().any(|u| u.skill.0 == *skill))
                .map(|(&id, _)| id)
                .collect(),
            _ => Vec::new(),
        };
        self.entries
            .iter()
            .enumerate()
            .filter(|(_, e)| kind.keeps(e.kind) && self.used_by(e, by))
            .filter(|(_, e)| match query {
                Query::All => true,
                Query::Decimal(digits) => {
                    e.id.to_string().starts_with(digits.as_str())
                        || e.file.to_string().starts_with(digits.as_str())
                }
                Query::Hex(digits) => {
                    format!("{:x}", e.id).starts_with(digits.as_str())
                        || format!("{:x}", e.file).starts_with(digits.as_str())
                }
                Query::Skill(_) => e.kind == EffectKind::Effect && skill_effects.contains(&e.id),
                Query::Map(map) => [e.file, e.tame_file]
                    .iter()
                    .any(|f| *f != 0 && self.maps_of(*f).iter().any(|(m, _)| m == map)),
                Query::Text(text) => {
                    let skill = e.kind == EffectKind::Effect
                        && self.skill_uses(e.id).iter().any(|u| {
                            self.skill_name(u.skill.0)
                                .is_some_and(|n| n.to_lowercase().contains(text.as_str()))
                        });
                    skill
                        || [e.file, e.tame_file].iter().any(|f| {
                            *f != 0
                                && self
                                    .items_of(*f)
                                    .iter()
                                    .any(|l| l.to_lowercase().contains(text.as_str()))
                        })
                }
                Query::Invalid => false,
            })
            .map(|(i, _)| i)
            .collect()
    }
}
