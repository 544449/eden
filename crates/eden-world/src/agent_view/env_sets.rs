//! The offline set's `EDEN_*` parsers and previews: `EDEN_AGENTS`' kinds and
//! held items, `EDEN_CLICK`'s pixel, and the Armory, bundle and cape previews
//! with the weapons they put in hand.
//!
//! The pieces' rules are `eden_client`'s.

use eden_client::agent_model::AgentKind;
use eden_client::agent_model::ground_item::ItemDye;
use eden_client::agent_model::synthetic::{SyntheticAgents, demo_scene};
use eden_client::armory::{EQUIP_SLOTS, Slots};
use eden_client::world::AgentId;

use super::offline_set::{ARMORY_ENV, BUNDLE_ENV, CAPE_ENV};

/// `EDEN_ARMORY` (**OURS**, the Armory's offline hook; a headless shot of a
/// preview): the set's local player — its first player kind — wears each
/// `+`-separated `<label>[@d1.d2.d3.d4]` (the `/armory` names,
/// `eden_client::armory::Catalog::find`, or `0x<model>` for any piece the
/// Armory lists, unnamed ones included; dye colour values) over its
/// own pieces, in order, with the client's costume override
/// (`armory::preview_worn`). Nothing is sent; an unknown label is reported
/// and skipped. The weapons among the pieces come back in their equip slots
/// (the set's player has none of its own): [`equip_weapons`] links them.
pub(super) fn armory_preview(mut kinds: Vec<AgentKind>, text: &str) -> (Vec<AgentKind>, Slots) {
    use eden_client::armory::{
        Catalog, CostumeSets, DyeColor, PieceKind, appearance_profession, piece_data, preview_worn,
    };
    let mut weapons: Slots = [None; EQUIP_SLOTS];
    // With the Armory's unnamed pieces, so a headless shot can wear one by
    // its `0x<model>` (`Catalog::find`).
    let catalog = match Catalog::labelled() {
        Ok(catalog) => eden_base::armory_view::with_unnamed(catalog),
        Err(error) => {
            eden_base::report(&format_args!("{ARMORY_ENV}: {error}; no preview"));
            return (kinds, weapons);
        }
    };
    let costumes = CostumeSets::client();
    let Some(AgentKind::Player { appearance, worn }) = kinds
        .iter_mut()
        .find(|k| matches!(k, AgentKind::Player { .. }))
    else {
        eden_base::report(&format_args!(
            "{ARMORY_ENV}: no player in the set; no preview"
        ));
        return (kinds, weapons);
    };
    let profession = appearance_profession(*appearance);
    let pieces: Vec<_> = text
        .split('+')
        .map(str::trim)
        .filter(|item| !item.is_empty())
        .filter_map(|item| {
            let (label, dyes) = item.split_once('@').unwrap_or((item, ""));
            let mut chosen = [DyeColor::None; 4];
            for (slot, value) in chosen.iter_mut().zip(dyes.split('.')) {
                *slot = value
                    .parse()
                    .ok()
                    .and_then(DyeColor::from_value)
                    .unwrap_or_default();
            }
            let piece = catalog.find(profession, label.trim());
            if piece.is_none() {
                eden_base::report(&format_args!(
                    "{ARMORY_ENV}: no piece {label:?} for profession {profession}; skipped"
                ));
            }
            piece.map(|p| piece_data(p, chosen))
        })
        .collect();
    eden_base::report(&format_args!(
        "{ARMORY_ENV}: {} piece(s) previewed on the local player (profession {profession})",
        pieces.len()
    ));
    *worn = preview_worn(worn, profession, &pieces, &catalog, &costumes);
    for piece in &pieces {
        if let Some(kind) = PieceKind::from_item_type(piece.item_type)
            && kind.is_weapon()
            && let Some(held) = weapons.get_mut(kind.slot().index())
        {
            *held = Some(*piece);
        }
    }
    (kinds, weapons)
}

/// `EDEN_BUNDLE` (**OURS**, the offline repro of a carried flag): slot 0
/// holds a bundle (item type 6, item link 1) of model file `text`,
/// as `111 EquipUpdate` leaves a flag carrier's slot.
pub(super) fn bundle_preview(weapons: &mut Slots, text: &str) {
    use eden_client::agent_model::wield::item_type;
    use eden_client::inventory::ItemData;
    // `<file>[.<hex flags>.<hex colour>.<material>]`, the
    // bundle's dye (none by default).
    let mut fields = text.trim().split('.');
    let file_id = fields.next().and_then(|f| f.parse::<u32>().ok());
    let hex = |text: &str| u32::from_str_radix(text.trim_start_matches("0x"), 16).ok();
    let dye = match (fields.next(), fields.next(), fields.next()) {
        (None, _, _) => Some((0, ItemDye::NONE.color, 0)),
        (Some(flags), Some(colour), Some(material)) => hex(flags)
            .zip(
                hex(colour)
                    .and_then(|c| u16::try_from(c).ok())
                    .zip(material.parse::<u8>().ok()),
            )
            .map(|(flags, (colour, material))| (flags, colour, material)),
        _ => None,
    };
    let (Some(file_id), Some((flags, color, material))) = (file_id, dye) else {
        eden_base::report(&format_args!(
            "{BUNDLE_ENV}: wants <file>[.<hex flags>.<hex colour>.<material>]; got {text:?}"
        ));
        return;
    };
    if let Some(held) = weapons.first_mut() {
        *held = Some(ItemData {
            file_id,
            item_type: item_type::BUNDLE,
            material,
            color,
            value: 0,
            flags,
        });
    }
}

/// `EDEN_CAPE` (**OURS**, the offline repro of a live guild cape): every
/// player of `set` shows the cape `text` names, as `dress::shown_cape` gives
/// a guilded live player one (`AgentKinds::set_cape`).
pub(super) fn cape_preview(set: &mut SyntheticAgents, text: &str) {
    use eden_client::agent_model::dress::tabard_from_wire;
    if let Some(seed) = parse_random_cape(text) {
        let players = set.players();
        for (index, &AgentId(agent)) in (0_u64..).zip(&players) {
            set.kinds_mut()
                .set_cape(agent, Some(random_cape(seed, index)));
        }
        eden_base::report(&format_args!(
            "{CAPE_ENV}: {} player(s) show random capes, seed {seed}",
            players.len()
        ));
        return;
    }
    let Some(wire) = parse_wire_cape(text) else {
        eden_base::report(&format_args!(
            "{CAPE_ENV}: wants b0.b1.b2.b3.b4.emblem.dye or random[:<seed>]; got {text:?}"
        ));
        return;
    };
    let tabard = tabard_from_wire(wire);
    let players = set.players();
    for &AgentId(agent) in &players {
        set.kinds_mut().set_cape(agent, Some(tabard));
    }
    eden_base::report(&format_args!(
        "{CAPE_ENV}: {} player(s) show {tabard:?}",
        players.len()
    ));
}

/// `EDEN_CAPE=random` / `random:<seed>` (**OURS**): each player its own cape.
const CAPE_RANDOM: &str = "random";
/// The seed of a bare `EDEN_CAPE=random`.
const CAPE_RANDOM_SEED: u64 = 1;
/// The cape dyes: `tabard[6]` `1..=13` loads the dye overlay
/// (`eden_assets::composite::emblem::dye_shift`), `0` none.
const CAPE_DYES: u32 = 13;
/// `SplitMix64`'s increment and its two finaliser multipliers.
const SPLITMIX_GAMMA: u64 = 0x9E37_79B9_7F4A_7C15;
const SPLITMIX_MUL_A: u64 = 0xBF58_476D_1CE4_E5B9;
const SPLITMIX_MUL_B: u64 = 0x94D0_49BB_1331_11EB;

/// The seed of `random` / `random:<seed>`, `None` for any other text.
fn parse_random_cape(text: &str) -> Option<u64> {
    let text = text.trim();
    if text == CAPE_RANDOM {
        return Some(CAPE_RANDOM_SEED);
    }
    text.strip_prefix(CAPE_RANDOM)?
        .strip_prefix(':')?
        .trim()
        .parse()
        .ok()
}

/// The `index`-th player's random cape under `seed`: the tabard designer's
/// own Random design (`TabardPage::random`: packed guild colours, background,
/// pattern, a valid emblem) drawn from a `SplitMix64` stream of the seed and the
/// index, then a dye `0..=CAPE_DYES`. The same seed and index give the same cape
/// on every run and machine.
pub(crate) fn random_cape(seed: u64, index: u64) -> eden_client::tabard::GuildTabard {
    use eden_client::vendor::guild_tabard::{GuildFacts, TabardPage};
    let mut state = seed ^ index.wrapping_add(1).wrapping_mul(SPLITMIX_GAMMA);
    let mut rand = || {
        state = state.wrapping_add(SPLITMIX_GAMMA);
        let mut z = state;
        z = (z ^ (z >> 30)).wrapping_mul(SPLITMIX_MUL_A);
        z = (z ^ (z >> 27)).wrapping_mul(SPLITMIX_MUL_B);
        u32::try_from((z ^ (z >> 31)) >> 32).unwrap_or(0)
    };
    let guild = GuildFacts {
        in_guild: true,
        rank: 0,
        tabard: None,
    };
    let mut cape = TabardPage::new(0, &guild, &mut rand).design();
    cape.dye = rand().checked_rem(CAPE_DYES + 1).unwrap_or(0);
    cape
}

/// `b0.b1.b2.b3.b4.emblem.dye`: a wire cape (bytes, the emblem word, a byte).
pub(crate) fn parse_wire_cape(text: &str) -> Option<eden_client::agent_model::dress::WireCape> {
    /// The wire's five leading bytes.
    const BYTES: usize = 5;
    let fields: Option<Vec<u16>> = text.split('.').map(|f| f.trim().parse().ok()).collect();
    let fields = fields?;
    let (bytes, rest) = fields.split_at_checked(BYTES)?;
    let &[emblem, dye] = rest else {
        return None;
    };
    let bytes: Option<Vec<u8>> = bytes.iter().map(|&v| u8::try_from(v).ok()).collect();
    Some((bytes?.try_into().ok()?, emblem, u8::try_from(dye).ok()?))
}

/// [`armory_preview`]'s weapons in `set`'s local player's hands: its wield
/// (`wield_of` over slots 0 and 1) and its linked items (`links_of`).
pub(super) fn equip_weapons(set: &mut SyntheticAgents, weapons: &Slots) {
    if weapons.iter().all(Option::is_none) {
        return;
    }
    let Some(AgentId(agent)) = set.local_player() else {
        eden_base::report(&format_args!(
            "{ARMORY_ENV}: no local player to hold the weapons"
        ));
        return;
    };
    equip_held(set, agent, weapons);
}

/// `weapons` in `agent`'s hands: its wield and its linked items.
pub(super) fn equip_held(set: &mut SyntheticAgents, agent: u32, weapons: &Slots) {
    use eden_client::agent_model::link::links_of;
    use eden_client::agent_model::wield::{WieldItem, wield_of};
    let held = |slot: usize| {
        let data = weapons.get(slot).copied().flatten()?;
        Some(WieldItem {
            item_type: data.item_type,
            param: 0,
        })
    };
    let kinds = set.kinds_mut();
    kinds.set_wield(agent, wield_of(held(0), held(1)));
    kinds.set_links(agent, links_of(weapons));
}

/// `px,py`: a window pixel.
pub(super) fn parse_pixel(text: &str) -> Result<[u32; 2], String> {
    let values: Option<Vec<u32>> = text.split(',').map(|v| v.trim().parse().ok()).collect();
    match values.as_deref() {
        Some(&[x, y]) => Ok([x, y]),
        _ => Err(format!("wants a pixel px,py; got {text:?}")),
    }
}

/// `1` for the default set, else a comma list of NPC model file ids and
/// `p<hex>` player appearance words.
pub(super) fn parse_kinds(text: &str) -> Result<Vec<AgentKind>, String> {
    let text = text.trim();
    if text == "1" {
        return Ok(demo_scene::demo_kinds());
    }
    let kinds: Result<Vec<AgentKind>, String> = text
        .split(',')
        .map(str::trim)
        // The held items are [`parse_held`]'s.
        .map(|item| item.split_once('#').map_or(item, |(kind, _)| kind))
        .map(|item| {
            if let Some(rest) = item.strip_prefix('p') {
                // `p<hex>[@<item>.<color>.<material>+…]`: a player, dressed
                // in composite items with their dyes (`agent_model::dress`).
                let (hex, worn) = rest.split_once('@').unwrap_or((rest, ""));
                let worn: Option<Vec<eden_client::agent_model::dress::Worn>> = worn
                    .split('+')
                    .filter(|piece| !piece.is_empty())
                    .map(|piece| {
                        let mut fields = piece.split('.').map(str::parse::<u16>);
                        let item_id = fields.next()?.ok()?;
                        let color = fields.next()?.ok()?;
                        let material = u8::try_from(fields.next()?.ok()?).ok()?;
                        Some(eden_client::agent_model::dress::piece(
                            item_id, color, material,
                        ))
                    })
                    .collect();
                u32::from_str_radix(hex.trim_start_matches("0x"), 16)
                    .ok()
                    .zip(worn)
                    .map(|(appearance, worn)| AgentKind::Player { appearance, worn })
                    .ok_or_else(|| {
                        format!(
                            "{item:?} is not p<hex appearance word>[@<item>.<color>.<material>+…]"
                        )
                    })
            } else if let Some(rest) = item.strip_prefix('c') {
                // `c<skeleton>:<part>+<part>`: a composite monster.
                let (skeleton, parts) = rest.split_once(':').unwrap_or((rest, ""));
                let parts: Option<Vec<u32>> = parts.split('+').map(|p| p.parse().ok()).collect();
                skeleton
                    .parse()
                    .ok()
                    .zip(parts.filter(|p| !p.is_empty()))
                    .map(|(skeleton_file_id, parts)| AgentKind::CompositeNpc {
                        skeleton_file_id,
                        parts,
                    })
                    .ok_or_else(|| format!("{item:?} is not c<skeleton>:<part>+<part>"))
            } else if let Some(rest) = item.strip_prefix('i') {
                // `i<file>[.<hex flags>]`, a ground item (its
                // sparkle shows, `view_qol`); `[.<hex colour>
                // [.<material>]]`, its dye (none by default).
                let mut fields = rest.split('.');
                let file = fields.next().unwrap_or("");
                let hex = |text: &str| u32::from_str_radix(text.trim_start_matches("0x"), 16).ok();
                let flags = fields.next().map_or(Some(0), hex);
                let dye = flags.and_then(|flags| {
                    let none = if flags
                        & eden_client::agent_model::ground_item::ITEM_FLAG_DYE_NIBBLES
                        == 0
                    {
                        u32::from(ItemDye::NONE.color)
                    } else {
                        0
                    };
                    let color = u16::try_from(fields.next().map_or(Some(none), hex)?).ok()?;
                    let material = fields.next().map_or(Some(0), |m| m.parse().ok())?;
                    Some((flags, color, material))
                });
                file.parse()
                    .ok()
                    .zip(dye)
                    .map(|(file_id, (flags, color, material))| {
                        AgentKind::GroundItem(eden_client::agent_model::ground_item::GroundItem {
                            file_id,
                            flags,
                            color,
                            material,
                            sex: 0,
                        })
                    })
                    .ok_or_else(|| {
                        format!("{item:?} is not i<file>[.<hex flags>[.<hex colour>[.<material>]]]")
                    })
            } else {
                item.parse::<u32>()
                    .ok()
                    .filter(|&id| id != 0)
                    .map(|model_file_id| AgentKind::Npc { model_file_id })
                    .ok_or_else(|| format!("{item:?} is not a model file id"))
            }
        })
        .collect();
    kinds.and_then(|k| {
        if k.is_empty() {
            Err("names no agent".to_owned())
        } else {
            Ok(k)
        }
    })
}

/// The items each entry of an `EDEN_AGENTS` list holds, one row per entry
/// (`None`: nothing named; empty for the default set): a player's
/// `#<item type>.<file id>.<material>.<color>.<hex flags>`, `+`-joined, each
/// in its weapon kind's hand.
pub(super) fn parse_held(text: &str) -> Result<Vec<Option<Slots>>, String> {
    use eden_client::armory::PieceKind;
    use eden_client::inventory::ItemData;
    fn piece(text: &str) -> Option<ItemData> {
        let mut fields = text.split('.');
        let item = ItemData {
            item_type: fields.next()?.parse().ok()?,
            file_id: fields.next()?.parse().ok()?,
            material: fields.next()?.parse().ok()?,
            color: fields.next()?.parse().ok()?,
            value: 0,
            flags: u32::from_str_radix(fields.next()?, 16).ok()?,
        };
        fields.next().is_none().then_some(item)
    }
    if text.trim() == "1" {
        return Ok(Vec::new());
    }
    text.split(',')
        .map(str::trim)
        .map(|item| {
            let Some((kind, held)) = item.split_once('#') else {
                return Ok(None);
            };
            if !kind.starts_with('p') {
                return Err(format!("{item:?}: only a player holds items"));
            }
            let mut slots: Slots = [None; EQUIP_SLOTS];
            for text in held.split('+').filter(|p| !p.is_empty()) {
                let parsed = piece(text).and_then(|data| {
                    let kind = PieceKind::from_item_type(data.item_type)?;
                    // A headpiece too: a link when not composite-flagged.
                    (kind.is_weapon() || kind == PieceKind::Head)
                        .then_some((kind.slot().index(), data))
                });
                let (slot, data) = parsed.ok_or_else(|| {
                    format!(
                        "{text:?} is not <weapon or head item type>.<file>.<material>.<color>.<hex flags>"
                    )
                })?;
                if let Some(held) = slots.get_mut(slot) {
                    *held = Some(data);
                }
            }
            Ok(Some(slots))
        })
        .collect()
}

#[cfg(test)]
mod tests {
    use super::parse_kinds;
    use eden_client::agent_model::AgentKind;

    /// `EDEN_CAPE=random[:seed]`: fails on a cape drawn from time or OS entropy
    /// (two runs differ), a field past the designer's range, or every player
    /// the same cape. The seeds are fixed.
    #[test]
    fn random_capes_repeat_per_seed_and_stay_in_range() {
        use super::{CAPE_DYES, parse_random_cape, random_cape};
        use eden_client::vendor::guild_tabard::{
            BACKGROUNDS, BRIGHTNESSES, GUILD_COLOURS, PATTERNS, valid_emblems,
        };
        const PLAYERS: u64 = 100;
        assert_eq!(parse_random_cape("random"), Some(1));
        assert_eq!(parse_random_cape("random:42"), Some(42));
        assert_eq!(parse_random_cape("1.2.3.4.5.6.7"), None);
        let run = |seed| {
            (0..PLAYERS)
                .map(|i| random_cape(seed, i))
                .collect::<Vec<_>>()
        };
        let first = run(42);
        assert_eq!(first, run(42), "the same seed, the same capes");
        assert_ne!(first, run(43), "another seed, other capes");
        let packed = GUILD_COLOURS * BRIGHTNESSES;
        for cape in &first {
            assert!(
                cape.background < BACKGROUNDS && cape.pattern < PATTERNS,
                "{cape:?}"
            );
            assert!(cape.emblem < valid_emblems(), "{cape:?}");
            for colour in [
                cape.background_colour,
                cape.pattern_colour,
                cape.emblem_colour,
            ] {
                assert!(colour < packed, "{cape:?}");
            }
            assert!(cape.dye <= CAPE_DYES, "{cape:?}");
            assert!(
                cape.dye == 0 || eden_assets::composite::emblem::dye_shift(cape.dye).is_some(),
                "{cape:?}"
            );
        }
        let emblems: std::collections::BTreeSet<u32> = first.iter().map(|c| c.emblem).collect();
        assert!(emblems.len() > 10, "varied: {} emblems", emblems.len());
    }

    #[test]
    fn the_agent_list_parses_ids_and_players_and_refuses_the_rest() {
        let kinds = parse_kinds("270415, p100000, c285886:285890+1").expect("parses");
        assert_eq!(
            kinds,
            vec![
                AgentKind::Npc {
                    model_file_id: 270_415
                },
                AgentKind::Player {
                    appearance: 0x10_0000,
                    worn: Vec::new()
                },
                AgentKind::CompositeNpc {
                    skeleton_file_id: 285_886,
                    parts: vec![285_890, 1]
                },
            ]
        );
        assert_eq!(
            parse_kinds("1").expect("the default set").len(),
            1 + eden_client::agent_model::synthetic::demo_scene::STRESS_NPC_MODELS.len()
                + eden_client::agent_model::synthetic::demo_scene::STRESS_WORN.len()
                + eden_client::agent_model::synthetic::demo_scene::STRESS_COMPOSITE.len()
                + eden_client::agent_model::synthetic::DEFAULT_NPC_MODELS.len()
        );
        assert!(parse_kinds("0").is_err());
        assert!(parse_kinds("pzz").is_err());
        assert!(parse_kinds("").is_err());
        assert!(parse_kinds("12,,3").is_err());
    }
}
