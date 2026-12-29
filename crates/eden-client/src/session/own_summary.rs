//! `CtoA 9 CharacterSetData`: the played character's summary, written when it
//! leaves a place, so that the next Play starts there and its card shows the
//! level, look and armor it has now.
//!
//! The client writes it on every leave: a logout (before `CtoA 14 {0}`) and
//! each change of instance, with the place **left**; and only when something
//! differs from the record it holds. `AtoC 3` answers on the transaction, and
//! on success the card takes the new record.
//!
//! It overwrites an account's data, so Eden is stricter than the client:
//!
//! - it starts from the record the server sent for this very character, or the
//!   last one the server took ([`SummaryRecord::rewritten`]); without one, as
//!   for a character created in this session, it writes nothing;
//! - it writes nothing while any part of the state is unknown;
//! - a record the server refused is not sent a second time.
//!
//! Nothing here prints a record, a name or a state.

use std::fmt;

use eden_account::msg::ctoa::CharacterSetData;
use eden_account::msg::summary::{LivePiece, LivePlace, LiveSummary, NotWritten, SummaryRecord};
use eden_account::msg::{CtoA, Guid, NET_SUCCESS, PieceDye};

use super::{Directive, Session, play};
use crate::agent_model::dress::ITEM_FLAG_COMPOSITE;
use crate::armory::{CostumeSets, EQUIP_SLOTS, EquipSlot};
use crate::instance::ZoneKinds;
use crate::inventory::{FILE_ID_MASK, ItemData};
use crate::qol::beta_modes::{Badge, BetaModes};

/// The mission-map kind of an explorable area or a mission.
const EXPLORABLE_MAP: u32 = 1;
/// The zone kind that is no place to come back to.
const NO_PLACE_KIND: u32 = 0;
/// A guild hall's zone kind.
const GUILD_HALL_KIND: u32 = 4;
/// The zone flag of a place a character does not come back to: the record
/// keeps the one before.
const FLAG_KEEPS_PLACE: u32 = 0x400;
/// The item flag of a dye in item colours: without it a piece's material is
/// written as 0.
const ITEM_FLAG_DYED: u32 = 0x2000_0000;
/// The material a dyed piece without one is written with.
const PLAIN_MATERIAL: u8 = 0x2B;
/// The record's order of the pieces.
const PIECE_ORDER: [EquipSlot; 5] = [
    EquipSlot::Head,
    EquipSlot::Chest,
    EquipSlot::Gloves,
    EquipSlot::Legs,
    EquipSlot::Boots,
];

/// The played character as the server has told it, at a leave.
#[derive(Clone, PartialEq, Eq)]
pub struct OwnCharacter {
    /// The mission id of the instance left.
    pub mission: u32,
    /// Its mission-map kind.
    pub map: u32,
    /// The player only watched it.
    pub observer: bool,
    /// Its start token, if told.
    pub start_token: Option<u32>,
    /// The packed appearance word.
    pub appearance: u32,
    /// The level.
    pub level: u8,
    /// The secondary profession.
    pub secondary: u8,
    /// The headgear is shown.
    pub helm_shown: bool,
    /// The three modes.
    pub modes: BetaModes,
    /// The equipment by [`EquipSlot`], as equipped, not as drawn; `None` for
    /// a slot the server told empty.
    pub slots: [Option<ItemData>; EQUIP_SLOTS],
    /// The character's own guild, when the hall it is in is that guild's.
    pub own_hall: Option<Guid>,
}

impl fmt::Debug for OwnCharacter {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str("OwnCharacter([redacted])")
    }
}

impl OwnCharacter {
    /// The armor as the record has it: a costume's or a festival hat's piece
    /// where one is worn, with its dye. `None` for a piece whose id no record
    /// can hold.
    fn pieces(&self, costumes: &CostumeSets) -> Option<Vec<LivePiece>> {
        let held = |slot: EquipSlot| self.slots.get(slot.index()).copied().flatten();
        let file = |item: ItemData| item.file_id & FILE_ID_MASK;
        let worn = |slot| held(slot).map_or(0, file);
        let (body, hat) = (worn(EquipSlot::CostumeBody), worn(EquipSlot::CostumeHead));
        let profession = crate::armory::appearance_profession(self.appearance);
        let mut pieces = Vec::with_capacity(PIECE_ORDER.len());
        for slot in PIECE_ORDER {
            let shown = match costumes.override_for(slot, profession, body, hat) {
                Some(id) => {
                    let from = if slot == EquipSlot::Head {
                        EquipSlot::CostumeHead
                    } else {
                        EquipSlot::CostumeBody
                    };
                    held(from).map(|item| (id, item, true))
                }
                None => held(slot)
                    .filter(|item| item.flags & ITEM_FLAG_COMPOSITE != 0)
                    .map(|item| (file(item), item, item.flags & ITEM_FLAG_DYED != 0)),
            };
            let Some((id, item, dyed)) = shown.filter(|(id, ..)| *id != 0) else {
                continue;
            };
            let material = match (dyed, item.material) {
                (false, _) => 0,
                (true, 0) => PLAIN_MATERIAL,
                (true, material) => material,
            };
            let color = item.color;
            pieces.push((u16::try_from(id).ok()?, PieceDye { color, material }));
        }
        Some(pieces)
    }

    /// Where the character comes back to; `None` for a place the record does
    /// not take (its old one stays).
    fn place(&self, zones: &ZoneKinds) -> Result<Option<LivePlace>, Kept> {
        let zone = zones.kind(self.mission).zip(zones.flags(self.mission));
        let (Some((kind, flags)), Ok(outpost)) = (zone, u16::try_from(self.mission)) else {
            return Err(Kept::For("the place is not known"));
        };
        let stays =
            self.map == EXPLORABLE_MAP || kind == NO_PLACE_KIND || flags & FLAG_KEEPS_PLACE != 0;
        Ok((!stays).then_some(LivePlace {
            outpost,
            start_token: self.start_token,
            guild_hall: self.own_hall.filter(|_| kind == GUILD_HALL_KIND),
        }))
    }

    /// `held`, this character's last record, with this state in it; `None`
    /// when nothing differs.
    ///
    /// # Errors
    ///
    /// [`Kept`]: a part is not known, or the state cannot be `held`'s
    /// character's.
    pub fn record(
        &self,
        held: &SummaryRecord,
        zones: &ZoneKinds,
        costumes: &CostumeSets,
    ) -> Result<Option<SummaryRecord>, Kept> {
        if self.observer {
            return Err(Kept::For("only watching"));
        }
        let place = self.place(zones)?;
        let pieces = self
            .pieces(costumes)
            .ok_or(Kept::For("a piece's id does not fit"))?;
        Ok(held.rewritten(&LiveSummary {
            place,
            appearance_word: self.appearance,
            level: self.level,
            secondary_profession: self.secondary,
            helm_shown: self.helm_shown,
            dhuums_covenant: self.modes.has(Badge::DhuumsCovenant),
            reforged: self.modes.has(Badge::Reforged),
            melandrus_accord: self.modes.has(Badge::MelandrusAccord),
            pieces: &pieces,
        })?)
    }
}

/// Why the record stays as it is.
#[derive(Debug, thiserror::Error)]
pub enum Kept {
    /// Something Eden does not know or does not write for.
    #[error("{0}")]
    For(&'static str),
    /// The state does not fit the record.
    #[error(transparent)]
    State(#[from] NotWritten),
}

/// The summaries of a session: each character's record and the one on the wire.
#[derive(Clone, Debug, Default)]
pub(super) struct Summaries {
    /// By card, parallel to `Session::names`; `None` for one that cannot be
    /// written again.
    pub(super) records: Vec<Option<SummaryRecord>>,
    /// The write on the wire.
    out: Option<PendingSummary>,
    /// The last record the server refused.
    refused: Option<SummaryRecord>,
    /// A card changed since [`Session::take_summary_written`].
    written: bool,
}

#[derive(Clone, Debug)]
struct PendingSummary {
    trans: u32,
    /// The card; a delete moves it ([`Summaries::removed`]).
    index: usize,
    record: SummaryRecord,
}

impl Summaries {
    /// The card at `index` is gone; the ones after it move down one.
    pub(super) fn removed(&mut self, index: usize) {
        if index < self.records.len() {
            self.records.remove(index);
        }
        self.out = self.out.take().filter(|out| out.index != index);
        if let Some(out) = self.out.as_mut().filter(|out| out.index > index) {
            out.index = out.index.saturating_sub(1);
        }
    }
}

impl Session {
    /// Writes the played character's record as `own` tells it, before the
    /// leave's other messages; empty when nothing is to be written (module
    /// docs). A write still unanswered counts as taken.
    pub fn write_summary(&mut self, own: &OwnCharacter, costumes: &CostumeSets) -> Vec<Directive> {
        match self.summary_message(own, costumes) {
            Ok(directives) => directives,
            Err(why) => {
                tracing::info!(%why, "character summary: not written");
                Vec::new()
            }
        }
    }

    fn summary_message(
        &mut self,
        own: &OwnCharacter,
        costumes: &CostumeSets,
    ) -> Result<Vec<Directive>, Kept> {
        let index = self.played().ok_or(Kept::For("no Play"))?;
        let out = self.summaries.out.as_ref().filter(|out| out.index == index);
        let held = out.map(|out| &out.record).or_else(|| {
            let record = self.summaries.records.get(index)?;
            record.as_ref()
        });
        let held = held.ok_or(Kept::For("no record of this character to start from"))?;
        let zones = self.zone_kinds.as_ref().ok_or(Kept::For("no zone table"))?;
        let Some(record) = own.record(held, zones, costumes)? else {
            return Ok(Vec::new());
        };
        if self.summaries.refused.as_ref() == Some(&record) {
            return Err(Kept::For("the server refused this record"));
        }
        let name = self.names.get(index).ok_or(Kept::For("no name"))?;
        let trans = self.next_trans;
        let message = CtoA::CharacterSetData(CharacterSetData {
            trans,
            name,
            summary: record.bytes(),
        });
        let bytes = self
            .encoded(&message)
            .map_err(|_| Kept::For("it does not encode"))?;
        self.next_trans = Self::after(self.next_trans);
        tracing::info!("character summary: written (CtoA 9)");
        self.summaries.out = Some(PendingSummary {
            trans,
            index,
            record,
        });
        Ok(vec![self.encrypted(bytes)])
    }

    /// The write's `AtoC 3`: on success the card, its Play and the record to
    /// start from next are the new ones; on an error nothing changes.
    pub(super) fn on_summary_written(&mut self, trans: u32, error: u32) -> bool {
        let Some(out) = self.summaries.out.take_if(|out| out.trans == trans) else {
            return false;
        };
        if error != NET_SUCCESS {
            tracing::warn!(error, "character summary: refused; the old one stays");
            self.summaries.refused = Some(out.record);
            return true;
        }
        self.summaries.refused = None;
        let Some(name) = self.names.get(out.index) else {
            return true;
        };
        if let Ok(summary) = eden_account::msg::CharacterSummary::parse(out.record.bytes()) {
            let card = Self::card_from(name, 0, &summary);
            if let Some(view) = self.pregame.as_mut() {
                self.summaries.written |= view.replace(out.index, card);
            }
            if let Some(place) = self.places.get_mut(out.index) {
                *place = play::Place::of(&summary);
            }
        }
        if let Some(record) = self.summaries.records.get_mut(out.index) {
            *record = Some(out.record);
        }
        true
    }

    /// Whether a card has changed by a written record since the last call.
    pub const fn take_summary_written(&mut self) -> bool {
        std::mem::replace(&mut self.summaries.written, false)
    }
}
