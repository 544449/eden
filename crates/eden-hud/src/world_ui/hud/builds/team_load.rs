//! A Hero Builds team row's Load
//! (`Utils/TeamBuild.cpp` `TeamBuild::Load` 668-686, `Build::Load` 479-483,
//! `Build::Update` 485-529, `PendingBuildLoad::Process` 147-215, `origin/dev`
//! `e5189c58c`), in an outpost only:
//!
//! - With hero slots, every hero of mine is kicked first (`KickAllHeroes`:
//!   `CtoS 31 {0x28}`), and the queue waits until none is left or 500 ms
//!   passed (`kickall_timer`). A team mode of 1 / 2 sends normal / hard mode
//!   (`SetHardMode`, `CtoS 155`).
//! - Each build with a code or a hero is queued, and the queue runs one at a
//!   time. A player build loads its code at once. A hero build adds its hero
//!   when it is unlocked (`IsHeroUnlocked`, `AddHero`: `CtoS 30`), then waits
//!   up to 1000 ms for the hero to join the party and loads the code onto
//!   it.
//! - Leaving the outpost drops the hero builds still queued.
//!
//! **Not built**: the hero's panel (`show_panel`), its behaviour
//! (`SetHeroBehavior`), the disabled skills (`ApplySkillStates`).
//!
//! Source: GWToolbox++ `TeamBuild.cpp`.

use std::collections::VecDeque;
use std::time::{Duration, Instant};

use eden_client::agent_text::filter::MissionMap;
use eden_client::qol::builds::{Build, NO_HERO, TeamBuild};
use eden_client::session::flow::PartyCommand;
use eden_client::session::flow::transport::ALL_HEROES;

use super::super::super::WorldRequest;

/// `kickall_timer`'s wait.
const KICK_WAIT: Duration = Duration::from_millis(500);
/// `WaitForHero`'s wait.
const HERO_WAIT: Duration = Duration::from_millis(1000);

/// One queued build (`PendingBuildLoad`).
#[derive(Debug)]
struct Pending {
    build: Build,
    /// Its decoded primary (`Build::Decode`).
    decoded: Option<u32>,
    /// When its hero was added (`WaitForHero`).
    added: Option<Instant>,
}

/// The queue (`pending_build_loads`) and the kick wait.
#[derive(Debug, Default)]
pub(in crate::world_ui) struct TeamLoad {
    kicked: Option<Instant>,
    pending: VecDeque<Pending>,
}

impl super::super::super::WorldUi {
    fn in_outpost(&self) -> bool {
        self.name_context.map == Some(MissionMap::Outpost)
    }

    /// `TeamBuild::Load` for `team` (its builds' decoded primaries
    /// `decoded`).
    pub(super) fn hero_team_load(&mut self, team: &TeamBuild, decoded: &[Option<u32>]) {
        if !self.in_outpost() {
            return;
        }
        if team.hero_slots {
            tracing::info!("hero builds: KickAllHeroes (CtoS 31) sent");
            self.requests
                .push(WorldRequest::Party(PartyCommand::HeroDeactivate(
                    ALL_HEROES,
                )));
            self.hud.builds.team_load.kicked = Some(Instant::now());
        }
        if team.mode > 0 {
            self.requests
                .push(WorldRequest::Party(PartyCommand::HardMode(team.mode == 2)));
        }
        let queue = &mut self.hud.builds.team_load.pending;
        for (i, build) in team.builds.iter().enumerate() {
            if build.code.is_empty() && build.hero == NO_HERO {
                continue;
            }
            queue.push_back(Pending {
                build: build.clone(),
                decoded: decoded.get(i).copied().flatten(),
                added: None,
            });
        }
    }

    /// Each frame: `Build::Update`'s queue, one build at a time.
    pub(super) fn hero_team_load_frame(&mut self) {
        let outpost = self.in_outpost();
        let load = &mut self.hud.builds.team_load;
        if !outpost {
            load.pending.retain(|p| p.build.is_player());
        }
        if let Some(at) = load.kicked {
            if at.elapsed() <= KICK_WAIT && outpost && !self.party_host.my_heroes().is_empty() {
                return;
            }
            self.hud.builds.team_load.kicked = None;
        }
        let Some(mut p) = self.hud.builds.team_load.pending.pop_front() else {
            return;
        };
        if p.build.is_player() {
            self.qol_load_one(&p.build, p.decoded);
            return;
        }
        match p.added {
            None => {
                let unlocked = self.party_host.hero_ids().any(|h| h == p.build.hero);
                if !unlocked {
                    return;
                }
                self.add_hero(p.build.hero);
                p.added = Some(Instant::now());
            }
            Some(at) => {
                if self.qol_build_target(&p.build, p.decoded).is_some() {
                    self.qol_load_one(&p.build, p.decoded);
                    return;
                }
                if at.elapsed() > HERO_WAIT {
                    return;
                }
            }
        }
        self.hud.builds.team_load.pending.push_front(p);
    }
}

/// The queued builds' heroes (tests).
#[cfg(test)]
pub(super) fn queued(load: &TeamLoad) -> Vec<u32> {
    load.pending.iter().map(|p| p.build.hero).collect()
}
