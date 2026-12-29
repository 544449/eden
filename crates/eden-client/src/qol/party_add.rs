//! GWToolbox's `/addhero` and `/addhenchman` (`Modules/ChatCommands.cpp`
//! `CmdAddHero` 1456-1484, `CmdAddHenchman` 1429-1454, their helpers
//! `CanAddToParty` 1360-1363, `AddPartyMemberByName` 1367-1413,
//! `FindProfessionMatch` 1418-1427).
//!
//! | GWToolbox | Eden |
//! |---|---|
//! | `CanAddToParty`: an outpost, the leader, fewer members than the map's `max_party_size` | [`can_add_to_party`] |
//! | `FindProfessionMatch(search)`: the first profession whose English or localised name contains the search | [`find_profession`] |
//! | every hero / henchman of that primary profession added | the caller, with [`find_profession`] |
//! | `AddPartyMemberByName`: once every name decoded (1 s), the name (lowercased) containing the search earliest, a shorter one on a tie | [`best_match`] |
//! | `GW::PartyMgr::AddHero(hero)` / `AddHenchman(agent)` | `CtoS 30 HeroActivate {EHero}` (`GameOrder::HeroActivate`) / `CtoS 159 {agent}` (`PartyCommand::InviteHenchman`) |
//!
//! Both arms run, as GWToolbox's: a search that names a profession adds every
//! member of it AND the best name match.
//!
//! Source: behaviour transcribed from GWToolbox++.

#[cfg(test)]
mod tests;

/// `profession_names` (1415-1416), by `ProfessionByte` (0 = none).
pub const PROFESSION_NAMES: [&str; 11] = [
    "",
    "warrior",
    "ranger",
    "monk",
    "necromancer",
    "mesmer",
    "elementalist",
    "assassin",
    "ritualist",
    "paragon",
    "dervish",
];

/// `CanAddToParty`.
#[must_use]
pub const fn can_add_to_party(outpost: bool, leader: bool, (size, max): (usize, usize)) -> bool {
    outpost && leader && size < max
}

/// `FindProfessionMatch(search)` (`search` lowercased): the profession
/// (1-10) whose English name or name in the game's language (`localised`,
/// by `ProfessionByte`, lowercased here; empty while undecoded) contains it
/// first, `None` for none (an empty search matches the warrior, as `wcsstr`
/// does).
#[must_use]
pub fn find_profession(search: &str, localised: &[String]) -> Option<u8> {
    PROFESSION_NAMES
        .iter()
        .enumerate()
        .skip(1)
        .find(|&(i, name)| {
            name.contains(search)
                || localised
                    .get(i)
                    .is_some_and(|l| !l.is_empty() && l.to_lowercase().contains(search))
        })
        .and_then(|(i, _)| u8::try_from(i).ok())
}

/// `AddPartyMemberByName`'s pick over `(id, decoded name)`: the name whose
/// lowercase holds `search` at the lowest position, the shorter name on a
/// tie, the first such otherwise; `None` when none holds it.
#[must_use]
pub fn best_match(search: &str, names: &[(u32, String)]) -> Option<u32> {
    let mut best: Option<(usize, usize, u32)> = None;
    for (id, name) in names {
        let Some(pos) = name.to_lowercase().find(search) else {
            continue;
        };
        let len = name.chars().count();
        let better = best.is_none_or(|(p, l, _)| pos < p || (pos == p && len < l));
        if better {
            best = Some((pos, len, *id));
        }
    }
    best.map(|(_, _, id)| id)
}

/// The names [`best_match`] picks their own hero or henchman by, for the
/// chat's suggestions; `offer`: only these ids. A name with a profession in
/// it would add that whole profession.
#[must_use]
pub fn values(
    names: &[(u32, String)],
    offer: impl Fn(u32) -> bool,
) -> Vec<crate::qol::command_list::Value> {
    names
        .iter()
        .filter(|(id, name)| {
            let typed = name.to_lowercase();
            !typed.is_empty()
                && offer(*id)
                && find_profession(&typed, &[]).is_none()
                && best_match(&typed, names) == Some(*id)
        })
        .map(|(_, name)| crate::qol::command_list::Value::new(name.as_str()))
        .collect()
}
