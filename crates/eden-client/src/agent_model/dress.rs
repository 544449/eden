//! A player agent's worn pieces from its equipment and the item stream: what
//! the client's composite applies for each equipped item.
//!
//! **The client's road**: the character record's equip set
//! (`110 EquipInitPlayer` / `111 EquipUpdate`, slots in the character's
//! equip-slot order, mapped to the item equip slots: [`EquipSlot::from_char_slot`]) →
//! the agent is notified → its view equips `(slot, item)`: slots 0 and 1 are wielded
//! (a separate weapon model — **not implemented**), every other slot sets
//! `(composite, slot, item, 0)` on the composite → the player composite refreshes the
//! slot, which reads the item's `ItemData` and, **only when its flags carry bit
//! `0x4`**, sets `(data.fileId, data.color, flags, data.material)` — the composite
//! item id is the item's file id, its dye the item's colour word and material. That
//! is exactly the piece the character summary carries (`WornPiece`), so a live player
//! dresses through the same resolver as the pregame card.
//!
//! **The costume override** (applied when an item is set on the composite;
//! `crate::armory::CostumeSets`): a costume body in slot 7 puts its set's piece
//! for the character's profession in slots 2, 3, 5 and 6, a festival hat in
//! slot 8 its piece in slot 4, whether or not the slot holds an item. The
//! overridden slot takes the costume's material and colour (setting the item
//! reads them from slot 7's / 8's slot item data). The costume's own record
//! shares the overridden piece's component (setting an item on the player
//! composite keeps one component per component table entry `[flags >> 22]`, the
//! last set wins) and refreshing the costume pieces sets the body slots after
//! it, so a costume slot whose override applied is not passed on.
//!
//! **The cape** is no equip slot ([`shown_cape`]): applying the team shows the
//! agent's guild's tabard on the composite, unless `72 CapeVisUpdate` hid it.
//!
//! **A doll's hidden slots** ([`doll_pieces`]): the character model's item apply empties
//! slot 4, 7 or 8 by its last argument's bits; the guild emblemer's preview
//! hides both costume slots ([`tabard_override_hidden`]).
//!
//! **Not here**: the weapons (the wield step); the world agent's helm / costume
//! visibility (the player's stat visibility bits, not tracked: every world
//! player shows both).

use eden_assets::composite::emblem::GuildTabard;
use eden_assets::composite::{PieceDye, WornPiece};

use crate::armory::{CostumeSets, EquipSlot};
use crate::inventory::{FILE_ID_MASK, ItemData};

/// `ItemData.flags` bit `0x4`: the item is a composite piece.
pub const ITEM_FLAG_COMPOSITE: u32 = 0x4;

/// The equip slots that are wielded, not composited (the view's equip:
/// slot 0 the weapon, 1 the offhand).
pub const WIELDED_SLOTS: usize = 2;

/// One worn piece, as a player kind carries it.
pub type Worn = WornPiece;

/// Composite item `item_id` dyed `color` in `material` (a viewer's own
/// player, `EDEN_AGENTS`).
#[must_use]
pub const fn piece(item_id: u16, color: u16, material: u8) -> Worn {
    WornPiece {
        item_id,
        dye: Some(PieceDye { color, material }),
    }
}

/// The equip slot of a costume body (`ItemSlot::CostumeBody`).
const COSTUME_BODY_SLOT: usize = 7;
/// The equip slot of a costume headpiece (`ItemSlot::CostumeHead`).
const COSTUME_HEAD_SLOT: usize = 8;

/// The auras a player's costume slots link, `[body, hat]`:
/// equipping links slot 7's body set's `EAura` and slot 8's hat set's, by the
/// item's file id ([`CostumeSets::body_aura`] / [`CostumeSets::hat_aura`]). The
/// client's own items, never the Armory's preview: the link is the equip's.
#[must_use]
pub fn costume_auras(slots: &[Option<ItemData>], costumes: &CostumeSets) -> [Option<u32>; 2] {
    let file = |slot: usize| {
        slots
            .get(slot)
            .copied()
            .flatten()
            .map_or(0, |d| d.file_id & FILE_ID_MASK)
    };
    [
        costumes.body_aura(file(COSTUME_BODY_SLOT)),
        costumes.hat_aura(file(COSTUME_HEAD_SLOT)),
    ]
}

/// The agent aura notifies `(agent, aura, on)` from linked auras `old`
/// to `new` ([`costume_auras`]): per slot whose aura changed, the old one
/// off, then the new one on (the client's order).
#[must_use]
pub fn costume_aura_changes(old: [Option<u32>; 2], new: [Option<u32>; 2]) -> Vec<(u32, bool)> {
    old.into_iter()
        .zip(new)
        .filter(|(was, now)| was != now)
        .flat_map(|(was, now)| {
            was.map(|a| (a, false))
                .into_iter()
                .chain(now.map(|a| (a, true)))
        })
        .collect()
}

/// The worn pieces of a player of `profession` whose equip slots hold
/// `slots` (item ids, 0 = empty), each item's data from `item`: see
/// [`dressed_pieces`].
#[must_use]
pub fn worn_pieces(
    slots: &[u32],
    item: impl Fn(u32) -> Option<ItemData>,
    profession: u8,
    costumes: &CostumeSets,
) -> Vec<WornPiece> {
    let data: Vec<Option<ItemData>> = slots
        .iter()
        .map(|&id| (id != 0).then(|| item(id)).flatten())
        .collect();
    dressed_pieces(&data, profession, costumes)
}

/// The worn pieces of a player of `profession` whose equip slots hold
/// `slots` (each slot's item data, `None` empty or unknown): the composite
/// slots' items flagged composite, in slot order, with the costume override
/// (module docs) on slots 2..=6. An item whose file id does not fit a
/// composite id (`u16`) is left out.
#[must_use]
pub fn dressed_pieces(
    slots: &[Option<ItemData>],
    profession: u8,
    costumes: &CostumeSets,
) -> Vec<WornPiece> {
    let held = |slot: usize| slots.get(slot).copied().flatten();
    let file = |slot: usize| held(slot).map_or(0, |d| d.file_id & FILE_ID_MASK);
    let piece = |item_id: u32, data: ItemData| {
        Some(WornPiece {
            item_id: u16::try_from(item_id & FILE_ID_MASK).ok()?,
            dye: Some(PieceDye {
                color: data.color,
                material: data.material,
            }),
        })
    };
    let (costume_body, costume_head) = (file(COSTUME_BODY_SLOT), file(COSTUME_HEAD_SLOT));
    let mut covered = [false; 2];
    let mut worn = Vec::new();
    for slot in WIELDED_SLOTS..slots.len() {
        let costume = EquipSlot::from_index(slot)
            .and_then(|s| costumes.override_for(s, profession, costume_body, costume_head))
            .map(|id| {
                let from = if slot == EquipSlot::Head.index() {
                    COSTUME_HEAD_SLOT
                } else {
                    COSTUME_BODY_SLOT
                };
                if let Some(flag) = covered.get_mut(from.wrapping_sub(COSTUME_BODY_SLOT)) {
                    *flag = true;
                }
                (id, held(from).unwrap_or_default())
            });
        // A costume slot whose override applied shares the overridden
        // piece's component and is set before it (module docs): not passed
        // on. Slots 2..=6 come first, so `covered` is final here.
        let replaced = slot
            .checked_sub(COSTUME_BODY_SLOT)
            .and_then(|i| covered.get(i))
            .copied()
            .unwrap_or(false);
        let shown = costume.or_else(|| {
            held(slot)
                .filter(|data| data.flags & ITEM_FLAG_COMPOSITE != 0 && !replaced)
                .map(|data| (data.file_id, data))
        });
        if let Some((id, data)) = shown {
            worn.extend(piece(id, data));
        }
    }
    worn
}

/// The guild tabard lookup hands out a guild's tabard only
/// when its record's `GuildRecord::level` is above this.
pub const TABARD_LEVEL_FLOOR: u32 = 0x13;

/// A guild record's cape as `288`/`289` carry it: five bytes, a word, a byte.
pub type WireCape = ([u8; 5], u16, u8);

/// The wire cape's seven words (`GuildTabard`): the three guild colours, the
/// background and the pattern, then the emblem and the dye.
#[must_use]
pub fn tabard_from_wire((bytes, emblem, dye): WireCape) -> GuildTabard {
    let [
        background_colour,
        pattern_colour,
        emblem_colour,
        background,
        pattern,
    ] = bytes.map(u32::from);
    GuildTabard {
        background_colour,
        pattern_colour,
        emblem_colour,
        background,
        pattern,
        emblem: u32::from(emblem),
        dye: u32::from(dye),
    }
}

/// The guild case of applying the team: the tabard the composite shows, `None`
/// for none.
///
/// `hidden` is the flag `72 CapeVisUpdate {agent, 0}` sets (the view's cape
/// show; the constructor clears it, so a cape shows until then). `guild` is the
/// agent's guild index (`159`'s character notify `0x1E`/`0x1F`); `record` gives
/// a guild's level and cape, the guild tabard lookup.
///
/// Not here: the team-colour arm (map flag `0x40000` with a team colour:
/// shown even when hidden and without a guild).
#[must_use]
pub fn shown_cape(
    hidden: bool,
    guild: u16,
    record: impl FnOnce(u16) -> Option<(u32, WireCape)>,
) -> Option<GuildTabard> {
    if hidden || guild == 0 {
        return None;
    }
    let (level, cape) = record(guild)?;
    (level > TABARD_LEVEL_FLOOR).then(|| tabard_from_wire(cape))
}

/// A doll's hidden parts (set by `0x61` (set vis): `(old & !mask) | value`):
/// bit 1 the cape, 2 the helm (slot 4), 4 the costume body (slot 7), 8 the
/// costume head (slot 8). Applying the items hands the slot bits to the
/// character model, which empties a hidden slot (sets `(slot, 0, 0)` on the
/// composite).
pub mod doll_vis {
    /// The cape.
    pub const CAPE: u32 = 0x1;
    /// The helm (equip slot 4).
    pub const HELM: u32 = 0x2;
    /// The costume body (equip slot 7).
    pub const COSTUME_BODY: u32 = 0x4;
    /// The costume head (equip slot 8).
    pub const COSTUME_HEAD: u32 = 0x8;
}

/// The doll frame's visibility flags while a tabard
/// override is set (the tabard override message, the guild
/// emblemer's preview): the cape shows, both costume slots are hidden (the
/// armour shows), the helm keeps the player's setting (`player`, the same
/// bits from the player's stat visibility bits).
#[must_use]
pub const fn tabard_override_hidden(player: u32) -> u32 {
    (player & doll_vis::HELM) | doll_vis::COSTUME_BODY | doll_vis::COSTUME_HEAD
}

/// The pieces a doll with `hidden` parts ([`doll_vis`]) wears over `slots`:
/// [`dressed_pieces`] with each hidden slot emptied first, as
/// the character model's item apply empties it. A hidden costume body therefore leaves
/// the armour under it, and no costume override applies.
#[must_use]
pub fn doll_pieces(
    slots: &[Option<ItemData>],
    hidden: u32,
    profession: u8,
    costumes: &CostumeSets,
) -> Vec<WornPiece> {
    let emptied = [
        (doll_vis::HELM, EquipSlot::Head),
        (doll_vis::COSTUME_BODY, EquipSlot::CostumeBody),
        (doll_vis::COSTUME_HEAD, EquipSlot::CostumeHead),
    ];
    let mut slots = slots.to_vec();
    for (bit, slot) in emptied {
        if hidden & bit != 0
            && let Some(held) = slots.get_mut(slot.index())
        {
            *held = None;
        }
    }
    dressed_pieces(&slots, profession, costumes)
}

#[cfg(test)]
mod tests {
    use super::{ITEM_FLAG_COMPOSITE, worn_pieces};
    use crate::armory::CostumeSets;
    use crate::inventory::ItemData;
    use eden_assets::composite::{PieceDye, WornPiece};

    /// A chest item: file id `0x80000294`, colour 5, material 1, flags
    /// `0x30001106`.
    fn chest() -> ItemData {
        ItemData {
            file_id: 0x8000_0294,
            item_type: 0x13,
            material: 1,
            color: 5,
            value: 0,
            flags: 0x3000_1106,
        }
    }

    /// The composite slots' flagged items become pieces with their dyes, in
    /// slot order; the wielded slots, empty slots, unknown items and items
    /// without the composite bit do not.
    #[test]
    fn the_composite_slots_items_are_the_worn_pieces() {
        const WEAPON: u32 = 0xce;
        const CHEST: u32 = 0xd0;
        const PLAIN: u32 = 0xd1;
        const UNKNOWN: u32 = 0xd2;
        let item = |id| match id {
            WEAPON | CHEST => Some(chest()),
            PLAIN => Some(ItemData {
                flags: chest().flags & !ITEM_FLAG_COMPOSITE,
                ..chest()
            }),
            _ => None,
        };
        let worn = worn_pieces(
            &[WEAPON, WEAPON, CHEST, 0, PLAIN, UNKNOWN],
            item,
            1,
            &CostumeSets::default(),
        );
        assert_eq!(
            worn,
            [WornPiece {
                item_id: 0x294,
                dye: Some(PieceDye {
                    color: 5,
                    material: 1
                }),
            }]
        );
    }

    /// **A FESTIVAL HAT LINKS ITS SET'S AURA** (the
    /// Divine Halo's ring is aura 42): slot 8's hat links the hat set's aura,
    /// slot 7's body the body set's, by file id; a set with `0x2C` links none;
    /// taking the hat off turns its aura off, and swapping turns the old off
    /// before the new on. Fails if the aura is never derived from the equip (no
    /// ring), the two slots are crossed, or an unequip leaves the ring on.
    #[test]
    fn a_costume_hat_links_its_sets_aura() {
        use crate::armory::costume_fixture::{COSTUME, HAT, sets};
        use eden_exedata::idiom::{CostumeAuras, NO_COSTUME_AURA};
        let sets = sets().with_auras(CostumeAuras {
            body: vec![41, NO_COSTUME_AURA],
            hats: vec![42],
        });
        let data = |file_id| ItemData {
            file_id,
            item_type: 0,
            material: 0,
            color: 0,
            value: 0,
            flags: chest().flags,
        };
        let mut slots = [None; 9];
        assert_eq!(super::costume_auras(&slots, &sets), [None, None]);
        slots[8] = Some(data(HAT));
        let hat = super::costume_auras(&slots, &sets);
        assert_eq!(hat, [None, Some(42)]);
        slots[7] = Some(data(COSTUME));
        let both = super::costume_auras(&slots, &sets);
        assert_eq!(both, [Some(41), Some(42)]);
        assert_eq!(super::costume_aura_changes([None, None], hat), [(42, true)]);
        assert_eq!(
            super::costume_aura_changes(hat, [None, None]),
            [(42, false)]
        );
        assert_eq!(
            super::costume_aura_changes([Some(40), Some(42)], both),
            [(40, false), (41, true)]
        );
        let same = super::costume_aura_changes(both, both);
        assert!(same.is_empty(), "{same:?}");
        // A hat that is no set's Warrior hat links nothing.
        slots[8] = Some(data(0x2003));
        assert_eq!(super::costume_auras(&slots, &sets)[1], None);
    }

    /// **THE COSTUME OVERRIDE IS THE CLIENT'S** (the costume override refresh):
    /// a Monk in a costume body wears the set's Monk pieces in the four body
    /// slots, dyed as the costume, over or without its own chest, and not the
    /// costume's own (Warrior) record; a Warrior's chest is the costume
    /// record itself, once; a festival hat gives the Monk head piece; no
    /// profession, no override. Fails if the override is dropped: the own chest
    /// and the Warrior record come back.
    #[test]
    fn a_costume_dresses_the_body_in_the_professions_pieces() {
        use crate::armory::costume_fixture::{COSTUME, HAT, sets};
        let data = |file_id, material, color| ItemData {
            file_id,
            item_type: 0,
            material,
            color,
            value: 0,
            flags: chest().flags,
        };
        let dyed = |item_id, material, color| WornPiece {
            item_id,
            dye: Some(PieceDye { color, material }),
        };
        let (monk, warrior) = (3, 1);
        let mut slots = [None; 9];
        slots[2] = Some(data(0x294, 1, 5));
        slots[7] = Some(data(COSTUME, 7, 0x32));
        let sets = sets();
        let worn = super::dressed_pieces(&slots, monk, &sets);
        assert_eq!(
            worn,
            [
                dyed(0x1023, 7, 0x32),
                dyed(0x1021, 7, 0x32),
                dyed(0x1020, 7, 0x32),
                dyed(0x1022, 7, 0x32),
            ]
        );
        let worn = super::dressed_pieces(&slots, warrior, &sets);
        assert_eq!(
            worn.iter()
                .filter(|p| u32::from(p.item_id) == COSTUME)
                .count(),
            1
        );
        let mut hat = [None; 9];
        hat[8] = Some(data(HAT, 4, 0x55));
        assert_eq!(
            super::dressed_pieces(&hat, monk, &sets),
            [dyed(0x2002, 4, 0x55)]
        );
        let plain = super::dressed_pieces(&slots, 0, &sets);
        assert_eq!(
            plain
                .iter()
                .map(|p| u32::from(p.item_id))
                .collect::<Vec<_>>(),
            [0x294, COSTUME]
        );
    }

    /// **THE EMBLEMER'S DOLL WEARS THE ARMOUR** (the doll's visibility flags with a
    /// tabard override → the character model's item apply): both costume slots are
    /// hidden, so a Monk in a costume body wears its own chest, not the
    /// set's pieces; the helm keeps the player's bit; the cape always shows.
    /// Fails if the override keeps a costume bit off or drops the player's helm
    /// bit.
    #[test]
    fn the_tabard_preview_hides_the_costumes_not_the_armour() {
        use super::{doll_pieces, doll_vis, tabard_override_hidden};
        use crate::armory::costume_fixture::{COSTUME, HAT, sets};
        let data = |file_id, material, color| ItemData {
            file_id,
            item_type: 0,
            material,
            color,
            value: 0,
            flags: chest().flags,
        };
        let hidden = tabard_override_hidden(0);
        assert_eq!(hidden, doll_vis::COSTUME_BODY | doll_vis::COSTUME_HEAD);
        assert_eq!(hidden & doll_vis::CAPE, 0, "the cape shows");
        assert_eq!(
            tabard_override_hidden(doll_vis::HELM | doll_vis::CAPE),
            doll_vis::HELM | doll_vis::COSTUME_BODY | doll_vis::COSTUME_HEAD,
            "the player's helm bit stays, the cape bit goes"
        );
        let monk = 3;
        let mut slots = [None; 9];
        slots[2] = Some(data(0x294, 1, 5));
        slots[4] = Some(data(0x2a0, 1, 5));
        slots[7] = Some(data(COSTUME, 7, 0x32));
        slots[8] = Some(data(HAT, 4, 0x55));
        let sets = sets();
        let ids = |hidden| {
            doll_pieces(&slots, hidden, monk, &sets)
                .iter()
                .map(|p| u32::from(p.item_id))
                .collect::<Vec<_>>()
        };
        assert_eq!(ids(hidden), [0x294, 0x2a0], "the armour, no costume");
        assert_eq!(ids(hidden | doll_vis::HELM), [0x294], "a hidden helm");
        assert!(!ids(0).contains(&0x294), "unhidden, the costume covers it");
    }

    /// **THE CAPE IS THE CLIENT'S TEAM APPLY**: a guilded agent shows its
    /// guild's tabard (the wire's seven words in order) until `72` hides it;
    /// no guild, no record, or a record at or under the guild tabard lookup's
    /// floor shows none. Fails if the floor, the hide bit or the word order is
    /// dropped.
    #[test]
    fn a_guilded_agent_shows_its_guilds_tabard_until_hidden() {
        use super::{TABARD_LEVEL_FLOOR, shown_cape};
        use eden_assets::composite::emblem::GuildTabard;
        const GUILD: u16 = 7;
        const OTHER: u16 = 8;
        let cape = ([1, 2, 3, 4, 5], 0x106, 9);
        let record = |level| move |g: u16| (g == GUILD).then_some((level, cape));
        let shown = GuildTabard {
            background_colour: 1,
            pattern_colour: 2,
            emblem_colour: 3,
            background: 4,
            pattern: 5,
            emblem: 0x106,
            dye: 9,
        };
        let above = TABARD_LEVEL_FLOOR.saturating_add(1);
        assert_eq!(shown_cape(false, GUILD, record(above)), Some(shown));
        assert_eq!(shown_cape(true, GUILD, record(above)), None, "72 hid it");
        assert_eq!(shown_cape(false, 0, record(above)), None, "no guild");
        assert_eq!(shown_cape(false, OTHER, record(above)), None, "no record");
        assert_eq!(
            shown_cape(false, GUILD, record(TABARD_LEVEL_FLOOR)),
            None,
            "the guild cape lookup's floor"
        );
    }
}
