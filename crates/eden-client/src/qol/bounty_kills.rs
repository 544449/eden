//! GWToolbox's `BountyKillTrackerWidget` counting rule — a kill counter for
//! each bounty effect on the controlled character, drawn over its effect icon.
//!
//! | Here | GWToolbox (`Widgets/BountyKillTrackerWidget.cpp`) |
//! |---|---|
//! | [`title_of`] | `GetBountyTitle` |
//! | [`points_per_kill`] | `GetPointsPerKill` |
//! | [`BountyKills::update`] | `OnBountyAdded` / `OnBountyRemoved` (`kEffectAdd` / `kEffectRemove` on the controlled character) and `OnTitleProgressUpdated` (`kTitleProgressUpdated`) |
//! | [`BountyKills::clear`] | `kMapChange` |
//!
//! **Eden's divergence**: GWToolbox is event-driven; Eden's host calls
//! [`BountyKills::update`] with the controlled character's effect skills and
//! the title book's points each frame. The result is the same: a bounty is
//! kept while its effect shows, and its baseline is the title's points when it
//! first showed. Each rise of the title's points adds `delta / points_per_kill`
//! kills (the remainder is dropped, as in GWToolbox). A fall only moves the
//! baseline. GWToolbox also requires `SkillType::Bounty`. Assumed: every skill
//! [`title_of`] names is a bounty, so the list alone decides here.
//!
//! The skill ids are GWCA `Constants/Skills.h`'s `SkillID` values; the title
//! ids are [`crate::title_track::title`]'s.
//!
//! Source: rules transcribed from GWToolbox++
//! (`BountyKillTrackerWidget.cpp`) and GWCA's `SkillID` enum.

use std::collections::BTreeMap;

use crate::title_track::title;

/// GWCA `SkillID` values of the bounty effects (`Constants/Skills.h`).
#[allow(missing_docs, reason = "each is named by its GWCA enumerator")]
pub mod skill {
    pub const ASURAN_BODYGUARD: u32 = 2481;
    pub const ASURAN_BODYGUARD_RANK2: u32 = 2434;
    pub const ASURAN_BODYGUARD_RANK3: u32 = 2435;
    pub const ASURAN_BODYGUARD_RANK4: u32 = 2436;
    pub const VETERAN_ASURAN_BODYGUARD: u32 = 2548;
    pub const DWARVEN_RAIDER: u32 = 2445;
    pub const DWARVEN_RAIDER_RANK2: u32 = 2446;
    pub const DWARVEN_RAIDER_RANK3: u32 = 2447;
    pub const DWARVEN_RAIDER_RANK4: u32 = 2448;
    pub const VETERAN_DWARVEN_RAIDER: u32 = 2549;
    pub const DWARVEN_RAIDER4: u32 = 2565;
    pub const DWARVEN_RAIDER5: u32 = 2566;
    pub const DWARVEN_RAIDER6: u32 = 2567;
    pub const DWARVEN_RAIDER7: u32 = 2568;
    pub const VANGUARD_PATROL: u32 = 2457;
    pub const VANGUARD_PATROL_RANK2: u32 = 2458;
    pub const VANGUARD_PATROL_RANK3: u32 = 2459;
    pub const VANGUARD_PATROL_RANK4: u32 = 2460;
    pub const VETERAN_VANGUARD_PATROL: u32 = 2550;
    pub const VANGUARD_PATROL4: u32 = 2578;
    pub const NORN_HUNTING_PARTY: u32 = 2469;
    pub const NORN_HUNTING_PARTY_RANK2: u32 = 2470;
    pub const NORN_HUNTING_PARTY_RANK3: u32 = 2471;
    pub const NORN_HUNTING_PARTY_RANK4: u32 = 2472;
    pub const VETERAN_NORN_HUNTING_PARTY: u32 = 2551;
    pub const NORN_HUNTING_PARTY4: u32 = 2591;
    pub const NORN_HUNTING_PARTY5: u32 = 2592;
    pub const NORN_HUNTING_PARTY6: u32 = 2593;
    pub const NORN_HUNTING_PARTY7: u32 = 2594;
    /// Nightfall, Lightbringer.
    pub const LIGHTBRINGER: [u32; 7] = [1831, 1849, 2036, 2037, 1851, 2041, 2042];
    /// Nightfall, Sunspear: the Skale, Mandragor, Skree, Insect, Corsair,
    /// Plant, Undead, Monster, Elemental, Minotaur and Heket hunts and the
    /// Kournan bounties.
    pub const SUNSPEAR: [u32; 42] = [
        1790, 1835, 1836, 1791, 1840, 1841, 1852, 1792, 1828, 1793, 1829, 1830, 1794, 1842, 1971,
        1972, 1795, 1833, 1834, 1796, 1854, 1981, 1982, 1822, 1823, 1824, 1825, 1850, 1959, 1960,
        2043, 2044, 1826, 1827, 1846, 1832, 1837, 1838, 1839, 1843, 1979, 1980,
    ];
    /// Sunspear, the rest: Monolith Hunt (two) and Giant Hunt.
    pub const SUNSPEAR_REST: [u32; 3] = [1847, 1848, 1853];
    /// Factions, Kurzick: Blessing of the Kurzicks (two).
    pub const KURZICK: [u32; 2] = [593, 912];
    /// Factions, Luxon: Blessing of the Luxons.
    pub const LUXON: u32 = 1947;
}

/// `GetBountyTitle`: the title a bounty earns points in; `None` for a skill
/// that is not a tracked bounty.
#[must_use]
pub fn title_of(skill_id: u32) -> Option<u32> {
    use skill as s;
    Some(match skill_id {
        s::ASURAN_BODYGUARD
        | s::ASURAN_BODYGUARD_RANK2
        | s::ASURAN_BODYGUARD_RANK3
        | s::ASURAN_BODYGUARD_RANK4
        | s::VETERAN_ASURAN_BODYGUARD => title::ASURAN,
        s::DWARVEN_RAIDER
        | s::DWARVEN_RAIDER_RANK2
        | s::DWARVEN_RAIDER_RANK3
        | s::DWARVEN_RAIDER_RANK4
        | s::VETERAN_DWARVEN_RAIDER
        | s::DWARVEN_RAIDER4
        | s::DWARVEN_RAIDER5
        | s::DWARVEN_RAIDER6
        | s::DWARVEN_RAIDER7 => title::DELDRIMOR,
        s::VANGUARD_PATROL
        | s::VANGUARD_PATROL_RANK2
        | s::VANGUARD_PATROL_RANK3
        | s::VANGUARD_PATROL_RANK4
        | s::VETERAN_VANGUARD_PATROL
        | s::VANGUARD_PATROL4 => title::VANGUARD,
        s::NORN_HUNTING_PARTY
        | s::NORN_HUNTING_PARTY_RANK2
        | s::NORN_HUNTING_PARTY_RANK3
        | s::NORN_HUNTING_PARTY_RANK4
        | s::VETERAN_NORN_HUNTING_PARTY
        | s::NORN_HUNTING_PARTY4
        | s::NORN_HUNTING_PARTY5
        | s::NORN_HUNTING_PARTY6
        | s::NORN_HUNTING_PARTY7 => title::NORN,
        s::LUXON => title::LUXON,
        id if s::LIGHTBRINGER.contains(&id) => title::LIGHTBRINGER,
        id if s::SUNSPEAR.contains(&id) || s::SUNSPEAR_REST.contains(&id) => title::SUNSPEAR,
        id if s::KURZICK.contains(&id) => title::KURZICK,
        _ => return None,
    })
}

/// `GetPointsPerKill`: the Eye of the North ranks 2-4 earn that many points
/// a kill, every other bounty 1.
#[must_use]
pub const fn points_per_kill(skill_id: u32) -> u32 {
    use skill as s;
    match skill_id {
        s::ASURAN_BODYGUARD_RANK2
        | s::DWARVEN_RAIDER_RANK2
        | s::VANGUARD_PATROL_RANK2
        | s::NORN_HUNTING_PARTY_RANK2 => 2,
        s::ASURAN_BODYGUARD_RANK3
        | s::DWARVEN_RAIDER_RANK3
        | s::VANGUARD_PATROL_RANK3
        | s::NORN_HUNTING_PARTY_RANK3 => 3,
        s::ASURAN_BODYGUARD_RANK4
        | s::DWARVEN_RAIDER_RANK4
        | s::VANGUARD_PATROL_RANK4
        | s::NORN_HUNTING_PARTY_RANK4 => 4,
        _ => 1,
    }
}

/// `BountyState`: one active bounty.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
struct Bounty {
    title: u32,
    per_kill: u32,
    kills: u32,
    last_points: u32,
}

/// The active bounties, by skill id (`active_bounties`).
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct BountyKills {
    active: BTreeMap<u32, Bounty>,
}

impl BountyKills {
    /// One frame: `effects` are the controlled character's effect skills;
    /// `points(title)` is that title's current points, `None` while the
    /// title book has no row for it. A bounty that has appeared is added
    /// with its title's points as the baseline; one that has gone is
    /// dropped; each kept one counts the rise of its title's points.
    /// **OURS**: GWToolbox reads 0 for a missing title track. Eden waits
    /// for a reading instead (the book is empty until the title messages
    /// arrive), so a late first reading is not counted as kills.
    pub fn update(&mut self, effects: &[u32], points: impl Fn(u32) -> Option<u32>) {
        self.active.retain(|skill, _| effects.contains(skill));
        for &skill in effects {
            let Some(title) = title_of(skill) else {
                continue;
            };
            if self.active.contains_key(&skill) {
                continue;
            }
            let Some(last_points) = points(title) else {
                continue;
            };
            self.active.insert(
                skill,
                Bounty {
                    title,
                    per_kill: points_per_kill(skill),
                    kills: 0,
                    last_points,
                },
            );
        }
        for b in self.active.values_mut() {
            let Some(now) = points(b.title) else {
                continue;
            };
            if now > b.last_points {
                let delta = now.saturating_sub(b.last_points);
                b.kills = b
                    .kills
                    .saturating_add(delta.checked_div(b.per_kill).unwrap_or(0));
            }
            b.last_points = now;
        }
    }

    /// `kMapChange`: every bounty forgotten.
    pub fn clear(&mut self) {
        self.active.clear();
    }

    /// Each active bounty's skill id and kill count, by skill id.
    pub fn kills(&self) -> impl Iterator<Item = (u32, u32)> + '_ {
        self.active.iter().map(|(&s, b)| (s, b.kills))
    }

    /// No bounty is active (GWToolbox draws nothing).
    #[must_use]
    pub fn is_empty(&self) -> bool {
        self.active.is_empty()
    }
}

#[cfg(test)]
mod tests {
    use super::{BountyKills, points_per_kill, skill, title_of};
    use crate::title_track::title;

    /// **The counting rule**: a bounty starts at 0 from its title's points when
    /// it appears; a rise adds `delta / points_per_kill` (a rank-3 Norn party:
    /// 9 points are 3 kills, 2 more points none); a fall moves only the
    /// baseline; another title's rise counts nothing; a non-bounty effect is
    /// ignored; a bounty gone is forgotten, and back it starts again at 0; with
    /// no title reading it waits for one. Catches counting points as kills, the
    /// wrong title, or a kept count after the effect ends.
    #[test]
    fn a_bounty_counts_its_title_s_rise_in_kills() {
        assert_eq!(title_of(skill::NORN_HUNTING_PARTY_RANK3), Some(title::NORN));
        assert_eq!(points_per_kill(skill::NORN_HUNTING_PARTY_RANK3), 3);
        assert_eq!(title_of(skill::LUXON), Some(title::LUXON));
        assert_eq!(title_of(1853), Some(title::SUNSPEAR), "Giant Hunt");
        assert_eq!(title_of(1), None);
        let norn = skill::NORN_HUNTING_PARTY_RANK3;
        let effects = [norn, 1];
        let mut points = std::collections::BTreeMap::from([(title::NORN, 100), (title::ASURAN, 5)]);
        let mut k = BountyKills::default();
        let step = |k: &mut BountyKills, p: &std::collections::BTreeMap<u32, u32>, e: &[u32]| {
            k.update(e, |t| p.get(&t).copied());
            k.kills().collect::<Vec<_>>()
        };
        assert_eq!(step(&mut k, &points, &effects), [(norn, 0)]);
        points.insert(title::NORN, 109);
        assert_eq!(step(&mut k, &points, &effects), [(norn, 3)]);
        points.insert(title::NORN, 111);
        assert_eq!(step(&mut k, &points, &effects), [(norn, 3)]);
        points.insert(title::NORN, 50);
        points.insert(title::ASURAN, 500);
        assert_eq!(step(&mut k, &points, &effects), [(norn, 3)]);
        points.insert(title::NORN, 53);
        assert_eq!(step(&mut k, &points, &effects), [(norn, 4)]);
        assert_eq!(step(&mut k, &points, &[1]), Vec::<(u32, u32)>::new());
        assert_eq!(step(&mut k, &points, &effects), [(norn, 0)]);
        k.clear();
        assert!(k.is_empty());
        // No title reading yet, no bounty; the first
        // reading is its baseline, not kills.
        points.remove(&title::NORN);
        assert_eq!(step(&mut k, &points, &effects), Vec::<(u32, u32)>::new());
        points.insert(title::NORN, 500);
        assert_eq!(step(&mut k, &points, &effects), [(norn, 0)]);
    }
}
