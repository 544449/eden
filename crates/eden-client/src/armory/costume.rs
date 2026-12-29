//! The client's costume override: which piece a costume body in slot 7, or
//! a festival hat in slot 8, puts in a body slot or the head.
//!
//! The override, per slot:
//!
//! ```text
//! prof = the agent's profession ; 0 or > 10: no override
//! slot 2, 3, 5, 6 (chest, legs, boots, gloves):
//!   set = the body set of fileId(slot 7's item) ; the Warrior row's chest set
//!   ? the body composite at (set, {5:0, 3:1, 6:2, 2:3}[slot], prof - 1) : 0
//!   slot 4 (head): set = the hat set of fileId(slot 8's item) ; the Warrior
//!   row's hat set ? the hat composite at (set, prof - 1) : 0
//! ```
//!
//! The tables are committed ([`super::costume_tables`], [`CostumeSets::client`]).
//! GWToolbox's `GetFileIdsForCostume` matches a costume on
//! **any** row of a set; the client matches the Warrior row only, and so
//! does this. A set of zeros (a placeholder) never matches.
//!
//! **The auras**: the client also links each set's aura on the agent while slot
//! 7's body / slot 8's hat is worn (`0x2C` none): [`CostumeSets::body_aura`] /
//! [`CostumeSets::hat_aura`]. The Divine Halo's glowing ring is that aura (aura
//! row 42, model 368336), not its piece.

use eden_exedata::idiom::{
    COSTUME_BODY_PIECES, COSTUME_PROFESSIONS, CostumeAuras, CostumeBodySet, CostumeHatSet,
    CostumeTables, NO_COSTUME_AURA,
};

use super::EquipSlot;

/// The body-table column of the chest: the body set id lookup matches
/// a costume on it.
const CHEST_PIECE: usize = 3;
/// The profession row the set lookups match on: Warrior, 0-based.
const MATCH_ROW: usize = 0;

/// The client's costume tables (module docs).
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct CostumeSets {
    body: Vec<CostumeBodySet>,
    hats: Vec<CostumeHatSet>,
    /// Each set's aura ([`Self::body_aura`]); empty: none links.
    auras: CostumeAuras,
}

impl From<CostumeTables> for CostumeSets {
    fn from(tables: CostumeTables) -> Self {
        Self {
            body: tables.body,
            hats: tables.hats,
            auras: CostumeAuras::default(),
        }
    }
}

impl CostumeSets {
    /// The client's tables with their auras ([`super::costume_tables`]).
    #[must_use]
    pub fn client() -> Self {
        use super::costume_tables as t;
        Self {
            body: t::COSTUME_BODY.to_vec(),
            hats: t::COSTUME_HAT.to_vec(),
            auras: CostumeAuras {
                body: t::BODY_AURAS.to_vec(),
                hats: t::HAT_AURAS.to_vec(),
            },
        }
    }

    /// The tables with each set's aura (`auras.body` / `auras.hats` index
    /// the sets 0-based).
    #[must_use]
    pub fn with_auras(mut self, auras: CostumeAuras) -> Self {
        self.auras = auras;
        self
    }

    /// The aura a costume body links: `None` for no set or
    /// [`NO_COSTUME_AURA`].
    #[must_use]
    pub fn body_aura(&self, model: u32) -> Option<u32> {
        let aura = *self.auras.body.get(self.body_set(model)?)?;
        (aura != NO_COSTUME_AURA).then_some(aura)
    }

    /// The aura a festival hat links: the Divine Halo's is aura 42. `None` for
    /// no set or [`NO_COSTUME_AURA`].
    #[must_use]
    pub fn hat_aura(&self, model: u32) -> Option<u32> {
        let aura = *self.auras.hats.get(self.hat_set(model)?)?;
        (aura != NO_COSTUME_AURA).then_some(aura)
    }

    /// The auras a doll wearing composite pieces `worn` shows (**OURS**: the
    /// client's doll links none, only a world agent's equip update does): each
    /// body set any of whose pieces (any profession's row) is worn, and each
    /// hat set whose hat is, once, body sets first. The doll holds the
    /// overridden pieces, not the costume items, so a set is matched on every
    /// row.
    #[must_use]
    pub fn worn_auras(&self, worn: impl IntoIterator<Item = u32>) -> Vec<u32> {
        let worn: Vec<u32> = worn.into_iter().filter(|&w| w != 0).collect();
        let body = self
            .body
            .iter()
            .zip(&self.auras.body)
            .filter_map(|(set, &aura)| {
                set.iter()
                    .flatten()
                    .any(|piece| worn.contains(piece))
                    .then_some(aura)
            });
        let hats = self
            .hats
            .iter()
            .zip(&self.auras.hats)
            .filter_map(|(set, &aura)| set.iter().any(|hat| worn.contains(hat)).then_some(aura));
        let mut out = Vec::new();
        for aura in body.chain(hats) {
            if aura != NO_COSTUME_AURA && !out.contains(&aura) {
                out.push(aura);
            }
        }
        out
    }

    /// How many body sets and hat sets the build has.
    #[must_use]
    pub fn counts(&self) -> (usize, usize) {
        (self.body.len(), self.hats.len())
    }

    /// The body set whose Warrior chest is `model` (0-based).
    #[must_use]
    pub fn body_set(&self, model: u32) -> Option<usize> {
        if model == 0 {
            return None;
        }
        self.body.iter().position(|set| {
            set.get(MATCH_ROW)
                .and_then(|row| row.get(CHEST_PIECE))
                .is_some_and(|&chest| chest == model)
        })
    }

    /// The hat set whose Warrior hat is `model` (0-based).
    #[must_use]
    pub fn hat_set(&self, model: u32) -> Option<usize> {
        if model == 0 {
            return None;
        }
        self.hats
            .iter()
            .position(|set| set.get(MATCH_ROW).is_some_and(|&hat| hat == model))
    }

    /// Whether `model` is any profession's piece of any body set — a body
    /// piece the Armory previews without taking the costume off (GWToolbox
    /// `IsCostumeFileId`, which searches every row).
    #[must_use]
    pub fn contains_body_piece(&self, model: u32) -> bool {
        model != 0
            && self
                .body
                .iter()
                .flatten()
                .flatten()
                .any(|&piece| piece == model)
    }

    /// Whether `model` is any profession's hat of any hat set (a festival
    /// hat as some profession wears it).
    #[must_use]
    pub fn contains_hat_piece(&self, model: u32) -> bool {
        model != 0 && self.hats.iter().flatten().any(|&hat| hat == model)
    }

    /// The body-table column of a body slot: boots 0, legs 1, gloves 2, chest
    /// 3.
    const fn body_column(slot: EquipSlot) -> Option<usize> {
        match slot {
            EquipSlot::Boots => Some(0),
            EquipSlot::Legs => Some(1),
            EquipSlot::Gloves => Some(2),
            EquipSlot::Chest => Some(CHEST_PIECE),
            _ => None,
        }
    }

    /// The 0-based table row of profession id `profession` (1..=10).
    fn row(profession: u8) -> Option<usize> {
        let row = usize::from(profession).checked_sub(1)?;
        (row < COSTUME_PROFESSIONS).then_some(row)
    }

    /// What `slot` shows instead of its own item for a character of
    /// `profession`, given the composite ids of the costume body (slot 7)
    /// and costume head (slot 8) it wears (0 = none): the client's costume
    /// override (module docs). `None` = no override.
    #[must_use]
    pub fn override_for(
        &self,
        slot: EquipSlot,
        profession: u8,
        costume_body: u32,
        costume_head: u32,
    ) -> Option<u32> {
        let row = Self::row(profession)?;
        let piece = if slot == EquipSlot::Head {
            let set = self.hats.get(self.hat_set(costume_head)?)?;
            *set.get(row)?
        } else {
            let column = Self::body_column(slot)?;
            let set = self.body.get(self.body_set(costume_body)?)?;
            *set.get(row)?.get(column)?
        };
        (piece != 0).then_some(piece)
    }
}

const _: () = assert!(CHEST_PIECE < COSTUME_BODY_PIECES);

#[cfg(test)]
#[allow(clippy::arithmetic_side_effects, reason = "fixture words under 0x2100")]
pub(crate) mod fixture {
    use super::CostumeSets;
    use eden_exedata::idiom::{COSTUME_BODY_PIECES, COSTUME_PROFESSIONS, CostumeTables};

    /// A Warrior-row costume chest / hat (the fixture's set 1).
    pub(crate) const COSTUME: u32 = 0x9e5;
    /// See [`COSTUME`].
    pub(crate) const HAT: u32 = 0x9e3;

    /// Two body sets (the second a placeholder of zeros) and one hat set:
    /// body piece `0x1000 + prof * 0x10 + column`, hat `0x2000 + prof`, with
    /// the Warrior row's chest and hat [`COSTUME`] / [`HAT`].
    pub(crate) fn sets() -> CostumeSets {
        let mut set = [[0u32; COSTUME_BODY_PIECES]; COSTUME_PROFESSIONS];
        for (row, pieces) in (0u32..).zip(set.iter_mut()) {
            for (column, piece) in (0u32..).zip(pieces.iter_mut()) {
                *piece = 0x1000 + row * 0x10 + column;
            }
        }
        set[0][3] = COSTUME;
        let mut hats = [0u32; COSTUME_PROFESSIONS];
        for (row, hat) in (0u32..).zip(hats.iter_mut()) {
            *hat = 0x2000 + row;
        }
        hats[0] = HAT;
        CostumeSets::from(CostumeTables {
            body: vec![set, [[0; COSTUME_BODY_PIECES]; COSTUME_PROFESSIONS]],
            hats: vec![hats],
        })
    }
}
