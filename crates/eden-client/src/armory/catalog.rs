//! The piece catalog: GWToolbox's labelled pieces (`pieces.tsv`) and the
//! worn-armour composite items of the archive file 13290 they do not name.
//!
//! # `pieces.tsv`
//!
//! UTF-8, LF, `#` lines are comments. Seven tab-separated columns: kind
//! ([`PieceKind::tsv_name`]), profession (`none` or [`PROFESSION_NAMES`]),
//! campaign ([`Campaign::tsv_name`]), material (decimal `u8`), model (`0x`
//! hex), flags (`0x` hex), label (the rest of the line, non-empty). A row
//! that does not parse refuses the whole file, naming its line — the file is
//! Eden's own, so a bad row is a bug, not input to tolerate. A weapon kind
//! ending in [`GUESSED`] is GWToolbox's (or, in Eden's own rows, Eden's)
//! guess of the type
//! ([`Catalog::type_guessed`]).
//!
//! # Derived pieces
//!
//! `Composite::CompositeItem.flags` (`item.rs`): bits 22..=26 are the
//! composite type, bits 18..=21 the profession (GWToolbox's `class_flags >>
//! 0x12 & 0xF`). Types 14..=19 are the worn armour ([`kind_of_composite_type`]).
//! The race whose list holds the item is its campaign ([`campaign_of_race`]).
//!
//! A costume body is filed as a Warrior chest and a festival hat as a
//! Warrior headpiece; [`CostumeSets`] tells them apart, as the client does.

use std::path::Path;

use eden_assets::composite::layout::{CHAR_PROFESSIONS, COMPOSITE_TYPES};
use eden_assets::composite::{COMPOSITE_DATA_FILE_ID, CompositeData};
use eden_store::LegacyArchiveSource;

use super::{
    ARMOR_FLAGS, Campaign, CostumeSets, MAX_PROFESSION, PROFESSION_NAMES, Piece, PieceKind,
};

/// The embedded table.
const TABLE: &str = include_str!("pieces.tsv");

/// The TSV's comment marker.
const COMMENT: char = '#';
/// The TSV's columns.
const COLUMNS: usize = 7;
/// The TSV's "no profession".
const NO_PROFESSION: &str = "none";
/// A kind's suffix for a type GWToolbox guessed from a shared rig hash
/// (its "Discovered" weapons marked `// guess`; no model
/// feature tells the type).
const GUESSED: char = '?';

/// The flags word's composite type: bits 22..=26.
const TYPE_SHIFT: u32 = 22;
/// See [`TYPE_SHIFT`].
const TYPE_MASK: u32 = 0x1F;
/// The flags word's profession: bits 18..=21.
const PROFESSION_SHIFT: u32 = 18;
/// See [`PROFESSION_SHIFT`].
const PROFESSION_MASK: u32 = 0xF;

/// Composite type 14: boots.
const COMPOSITE_BOOTS: u32 = 14;
/// Composite type 15: chest.
const COMPOSITE_CHEST: u32 = 15;
/// Composite type 16: gloves.
const COMPOSITE_GLOVES: u32 = 16;
/// Composite type 17: headpiece.
const COMPOSITE_HEAD: u32 = 17;
/// Composite type 18: leggings.
const COMPOSITE_LEGS: u32 = 18;
/// Composite type 19: headpiece.
const COMPOSITE_HEAD_ALT: u32 = 19;

/// Why the table did not parse.
#[derive(Clone, Debug, thiserror::Error, PartialEq, Eq)]
#[non_exhaustive]
pub enum CatalogError {
    /// A row is malformed.
    #[error("pieces.tsv line {line}: {why}")]
    Row {
        /// 1-based line number.
        line: usize,
        /// What is wrong.
        why: &'static str,
    },
    /// The archive or its composite data would not read.
    #[error("the archive's composite data: {0}")]
    Archive(String),
}

/// The piece list (module docs).
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Catalog {
    pieces: Vec<Piece>,
    /// The models whose kind is a guess ([`GUESSED`]).
    guessed: std::collections::BTreeSet<u32>,
}

/// The composite type in an item's flags word.
#[must_use]
pub const fn composite_type_of_flags(flags: u32) -> u32 {
    (flags >> TYPE_SHIFT) & TYPE_MASK
}

/// The profession in an item's flags word (0 none).
#[must_use]
pub const fn profession_of_flags(flags: u32) -> u8 {
    #[allow(clippy::cast_possible_truncation, reason = "masked to four bits")]
    let profession = ((flags >> PROFESSION_SHIFT) & PROFESSION_MASK) as u8;
    profession
}

/// The armour kind a worn-armour composite type is (module docs).
#[must_use]
pub const fn kind_of_composite_type(composite_type: u32) -> Option<PieceKind> {
    match composite_type {
        COMPOSITE_BOOTS => Some(PieceKind::Boots),
        COMPOSITE_CHEST => Some(PieceKind::Chest),
        COMPOSITE_GLOVES => Some(PieceKind::Gloves),
        COMPOSITE_HEAD | COMPOSITE_HEAD_ALT => Some(PieceKind::Head),
        COMPOSITE_LEGS => Some(PieceKind::Legs),
        _ => None,
    }
}

/// The campaign of composite race `race` (module docs): 0 Prophecies, 1
/// Factions, 2 Nightfall, 3 Eye of the North. Core pieces are filed under
/// races 0..=2, so Core comes only from the labels.
#[must_use]
pub const fn campaign_of_race(race: usize) -> Option<Campaign> {
    match race {
        0 => Some(Campaign::Prophecies),
        1 => Some(Campaign::Factions),
        2 => Some(Campaign::Nightfall),
        3 => Some(Campaign::EyeOfTheNorth),
        _ => None,
    }
}

/// The material a derived piece is dyed in:
/// the commonest material of the labelled armour of its profession and
/// campaign, else of its profession, else none (0: undyed). The material is the
/// server's item data, not in the archive; the labelled pieces cluster by
/// profession and campaign (`pieces.tsv`), so the cluster's is the likeliest.
#[derive(Debug, Default)]
struct Materials {
    /// Material counts by profession and campaign.
    by_campaign: std::collections::BTreeMap<(u8, Campaign), std::collections::BTreeMap<u8, usize>>,
    /// Material counts by profession.
    by_profession: std::collections::BTreeMap<u8, std::collections::BTreeMap<u8, usize>>,
}

impl Materials {
    /// The labelled armour's materials (weapons and material 0 left out).
    fn of_labelled(pieces: &[Piece]) -> Self {
        let mut out = Self::default();
        for p in pieces
            .iter()
            .filter(|p| !p.kind.is_weapon() && p.material != 0)
        {
            for counts in [
                out.by_campaign
                    .entry((p.profession, p.campaign))
                    .or_default(),
                out.by_profession.entry(p.profession).or_default(),
            ] {
                let n = counts.entry(p.material).or_default();
                *n = n.saturating_add(1);
            }
        }
        out
    }

    /// The commonest of `counts` (the lowest material on a tie).
    fn mode(counts: &std::collections::BTreeMap<u8, usize>) -> Option<u8> {
        counts
            .iter()
            .max_by(|a, b| a.1.cmp(b.1).then(b.0.cmp(a.0)))
            .map(|(&m, _)| m)
    }

    /// A derived piece's material.
    fn of(&self, profession: u8, campaign: Campaign) -> u8 {
        self.by_campaign
            .get(&(profession, campaign))
            .and_then(Self::mode)
            .or_else(|| self.by_profession.get(&profession).and_then(Self::mode))
            .unwrap_or(0)
    }
}

/// `0x`-prefixed hex.
fn hex(text: &str) -> Option<u32> {
    u32::from_str_radix(text.strip_prefix("0x")?, 16).ok()
}

/// A profession column.
fn profession(text: &str) -> Option<u8> {
    if text == NO_PROFESSION {
        return Some(0);
    }
    let index = PROFESSION_NAMES.iter().position(|&n| n == text)?;
    u8::try_from(index).ok()?.checked_add(1)
}

/// One TSV row, and whether its kind is a guess.
fn row(line: &str) -> Result<(Piece, bool), &'static str> {
    let columns: Vec<&str> = line.splitn(COLUMNS, '\t').collect();
    let [kind, prof, campaign, material, model, flags, label] = columns[..] else {
        return Err("not seven tab-separated columns");
    };
    if label.trim().is_empty() {
        return Err("an empty label");
    }
    let (kind, guessed) = kind
        .strip_suffix(GUESSED)
        .map_or((kind, false), |kind| (kind, true));
    let piece = Piece {
        label: Some(label.to_owned()),
        kind: PieceKind::from_tsv_name(kind).ok_or("an unknown kind")?,
        profession: profession(prof).ok_or("an unknown profession")?,
        campaign: Campaign::from_tsv_name(campaign).ok_or("an unknown campaign")?,
        material: material
            .parse()
            .map_err(|_| "a material that is not a u8")?,
        model: hex(model).ok_or("a model that is not 0x hex")?,
        flags: hex(flags).ok_or("flags that are not 0x hex")?,
    };
    if guessed && !piece.kind.is_weapon() {
        return Err("a guessed kind that is not a weapon");
    }
    Ok((piece, guessed))
}

impl Catalog {
    /// Parses a table in `pieces.tsv`'s format.
    ///
    /// # Errors
    ///
    /// [`CatalogError::Row`] for the first malformed row.
    pub fn parse(text: &str) -> Result<Self, CatalogError> {
        let rows: Vec<(Piece, bool)> = text
            .lines()
            .enumerate()
            .filter(|(_, l)| !l.is_empty() && !l.starts_with(COMMENT))
            .map(|(n, l)| {
                row(l).map_err(|why| CatalogError::Row {
                    line: n.saturating_add(1),
                    why,
                })
            })
            .collect::<Result<_, _>>()?;
        let guessed = rows
            .iter()
            .filter(|(_, guessed)| *guessed)
            .map(|(p, _)| p.model)
            .collect();
        let pieces = rows.into_iter().map(|(p, _)| p).collect();
        Ok(Self { pieces, guessed })
    }

    /// Whether `piece`'s kind is GWToolbox's guess (a `?` kind): the window
    /// lists it apart from the known ones of its kind.
    #[must_use]
    pub fn type_guessed(&self, piece: &Piece) -> bool {
        piece.kind.is_weapon() && self.guessed.contains(&piece.model)
    }

    /// GWToolbox's labelled pieces (the embedded `pieces.tsv`).
    ///
    /// # Errors
    ///
    /// As [`Catalog::parse`]; the embedded table parses (a test says so).
    pub fn labelled() -> Result<Self, CatalogError> {
        Self::parse(TABLE)
    }

    /// Adds every worn-armour composite item of `data` the catalog does not
    /// hold yet, unnamed (module docs): a costume body / festival hat (by
    /// `costumes`) as a costume of no profession, anything else as its
    /// type's armour for its flags' profession, in its profession and
    /// campaign's commonest labelled material (`Materials`). Items are
    /// added in id order.
    #[must_use]
    pub fn with_derived(mut self, data: &CompositeData, costumes: &CostumeSets) -> Self {
        let known: std::collections::BTreeSet<u32> = self.pieces.iter().map(|p| p.model).collect();
        let materials = Materials::of_labelled(&self.pieces);
        let mut race_of = std::collections::BTreeMap::new();
        for race in 0..data.race_count() {
            for profession in 0..CHAR_PROFESSIONS {
                for composite_type in 0..COMPOSITE_TYPES {
                    for &id in data.ids(race, profession, composite_type) {
                        race_of.entry(u32::from(id)).or_insert(race);
                    }
                }
            }
        }
        for (id, item) in (0u32..).zip(data.items()) {
            if id == 0 || known.contains(&id) {
                continue;
            }
            let Some(kind) = kind_of_composite_type(composite_type_of_flags(item.flags)) else {
                continue;
            };
            let profession = profession_of_flags(item.flags);
            if profession == 0 || profession > MAX_PROFESSION {
                continue;
            }
            let (kind, profession) = if costumes.body_set(id).is_some() {
                (PieceKind::Costume, 0)
            } else if costumes.hat_set(id).is_some() {
                (PieceKind::CostumeHead, 0)
            } else {
                (kind, profession)
            };
            let campaign = race_of
                .get(&id)
                .and_then(|&race| campaign_of_race(race))
                .unwrap_or(Campaign::BonusMissionPack);
            self.pieces.push(Piece {
                label: None,
                kind,
                profession,
                campaign,
                material: materials.of(profession, campaign),
                model: id,
                flags: ARMOR_FLAGS,
            });
        }
        self
    }

    /// [`Self::with_derived`] over the composite data (file
    /// [`COMPOSITE_DATA_FILE_ID`]) of the archive at `game_dat`.
    ///
    /// # Errors
    ///
    /// [`CatalogError::Archive`] when the archive will not open or the file
    /// will not read or parse.
    pub fn with_archive(
        self,
        game_dat: &Path,
        costumes: &CostumeSets,
    ) -> Result<Self, CatalogError> {
        let archive = |e: &dyn std::fmt::Display| CatalogError::Archive(e.to_string());
        let source = LegacyArchiveSource::open(game_dat).map_err(|e| archive(&e))?;
        self.with_source(&source, costumes)
    }

    /// [`Self::with_archive`] over any game-data source.
    ///
    /// # Errors
    ///
    /// [`CatalogError::Archive`] when the file will not read or parse.
    pub fn with_source(
        self,
        source: &dyn eden_store::AssetSource,
        costumes: &CostumeSets,
    ) -> Result<Self, CatalogError> {
        let archive = |e: &dyn std::fmt::Display| CatalogError::Archive(e.to_string());
        let bytes =
            crate::geometry::fetch(source, COMPOSITE_DATA_FILE_ID).map_err(|e| archive(&e))?;
        let data = CompositeData::parse(&bytes).map_err(|e| archive(&e))?;
        Ok(self.with_derived(&data, costumes))
    }

    /// Every piece: the labelled ones in the table's order, then the
    /// derived ones.
    #[must_use]
    pub fn pieces(&self) -> &[Piece] {
        &self.pieces
    }

    /// The piece `/armory` names `label` for a character of `profession`
    /// (GWToolbox `FindArmorItem`): case-insensitive, searched in its order —
    /// the profession's armour, costumes, costume heads, weapons. The `No*`
    /// names are [`super::EquipSlot::empty_label`]'s, not pieces. `0x<model>`
    /// names a piece by its model / composite id, labelled or not (an unnamed
    /// piece's [`Piece::command_name`]).
    #[must_use]
    pub fn find(&self, profession: u8, label: &str) -> Option<&Piece> {
        let model = label
            .strip_prefix("0x")
            .or_else(|| label.strip_prefix("0X"))
            .and_then(|hex| u32::from_str_radix(hex, 16).ok());
        let named = |p: &&Piece| match model {
            Some(model) => p.model == model,
            None => p
                .label
                .as_deref()
                .is_some_and(|l| l.eq_ignore_ascii_case(label)),
        };
        let order: [&dyn Fn(&Piece) -> bool; 4] = [
            &|p| !p.kind.is_weapon() && p.profession == profession && profession != 0,
            &|p| p.kind == PieceKind::Costume,
            &|p| p.kind == PieceKind::CostumeHead,
            &|p| p.kind.is_weapon(),
        ];
        order
            .iter()
            .find_map(|group| self.pieces.iter().filter(|p| group(p)).find(named))
    }

    /// The labels [`Self::find`] takes for `profession`, for the chat's
    /// suggestions, each once.
    #[must_use]
    pub fn values(&self, profession: u8) -> Vec<crate::qol::command_list::Value> {
        let mut seen = std::collections::BTreeSet::new();
        self.pieces
            .iter()
            .filter(|p| {
                let own = p.profession == profession && profession != 0;
                let shared = matches!(p.kind, PieceKind::Costume | PieceKind::CostumeHead);
                own || shared || p.kind.is_weapon()
            })
            .filter_map(|p| p.label.as_deref())
            .filter(|l| !l.is_empty() && !l.contains('"') && seen.insert(l.to_lowercase()))
            .map(crate::qol::command_list::Value::new)
            .collect()
    }
}
