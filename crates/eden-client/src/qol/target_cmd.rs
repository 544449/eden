//! GWToolbox's `/target` and `/tgt` (`Modules/ChatCommands.cpp`
//! `CmdTarget` 981–1052, `TargetNearest` 795–844, `TargetVipers` 166–198,
//! `TargetEE` 200–237, `IsNearestStr` 239–242, `GetAgentModelId` 111–125,
//! `SearchAgent::Add` / `Update` 2150–2225, `target_filters` 973–977;
//! GWCA `AgentMgr.h` `AgentTargetFlags` / `TargetFilter`). The query is
//! also the hotkeys' `Target` kind's.
//!
//! GWCA's `GetAgentMatchesFlags(agent, flags)` is the agent's own
//! type test, which Eden has as [`crate::target_cycle::char_weight`] /
//! [`crate::target_cycle::object_test`] over the same bits: the composition
//! root tests each pooled agent and hands the results here as
//! [`Agent::matches`].
//!
//! Nothing here sends: a target change is the client's local selection.
//!
//! `/target priority [n]` over the party members' called targets
//! (`calledTargetId`, kept from `StoC 52 AssistRequest` as
//! the party table's player assist keeps it; [`priority_member`]).
//! **OURS**: the agents are the drawn
//! ones (the composition root's targeting pool), not the whole agent array.
//!
//! Source: behaviour transcribed from GWToolbox++ (MIT). The flag bits are the client's
//! agent type test's mask (`crate::target_cycle`); GWCA names are labels only.

use crate::qol::dialog::parse_uint;

/// GWCA `AgentTargetFlags` (= the client's agent type test mask bits).
pub mod flag {
    /// `Include_Ally`.
    pub const INCLUDE_ALLY: u32 = 0x1;
    /// `Include_Neutral`.
    pub const INCLUDE_NEUTRAL: u32 = 0x2;
    /// `Include_Enemy`.
    pub const INCLUDE_ENEMY: u32 = 0x8;
    /// `Include_SpiritPet`.
    pub const INCLUDE_SPIRIT_PET: u32 = 0x10;
    /// `Include_Minion`.
    pub const INCLUDE_MINION: u32 = 0x40;
    /// `Include_NPCMinipet`.
    pub const INCLUDE_NPC_MINIPET: u32 = 0x80;
    /// `Accept_Player`.
    pub const ACCEPT_PLAYER: u32 = 0x100;
    /// `Type_Gadget`.
    pub const TYPE_GADGET: u32 = 0x200;
    /// `Type_Item`.
    pub const TYPE_ITEM: u32 = 0x400;
    /// `Exclude_DeadAlly` … `Exclude_DeadNPCMinipet`.
    pub const EXCLUDE_DEAD_LIVING: u32 = 0x800 | 0x1000 | 0x2000 | 0x4000 | 0x8000 | 0x1_0000;
    /// `Exclude_DeadAlly`.
    pub const EXCLUDE_DEAD_ALLY: u32 = 0x800;
    /// `Exclude_DeadEnemy`.
    pub const EXCLUDE_DEAD_ENEMY: u32 = 0x2000;
}

/// `TargetFilter::Enemies`.
pub const ENEMIES: u32 = flag::INCLUDE_ENEMY | flag::EXCLUDE_DEAD_ENEMY;
/// `TargetFilter::Allies`.
pub const ALLIES: u32 = flag::INCLUDE_ALLY | flag::ACCEPT_PLAYER | flag::EXCLUDE_DEAD_ALLY;
/// `TargetFilter::Items`.
pub const ITEMS: u32 = flag::TYPE_ITEM;
/// `TargetFilter::Gadgets`.
pub const GADGETS: u32 = flag::TYPE_GADGET;
/// `TargetFilter::AnyLiving`.
pub const ANY_LIVING: u32 = flag::INCLUDE_ALLY
    | flag::INCLUDE_NEUTRAL
    | flag::INCLUDE_ENEMY
    | flag::INCLUDE_SPIRIT_PET
    | flag::INCLUDE_MINION
    | flag::INCLUDE_NPC_MINIPET
    | flag::ACCEPT_PLAYER
    | flag::EXCLUDE_DEAD_LIVING;
/// `AnyLivingNpc`: [`ANY_LIVING`] without `Accept_Player`.
pub const ANY_LIVING_NPC: u32 = ANY_LIVING & !flag::ACCEPT_PLAYER;
/// `AgentEETargetType`.
pub const EE_TARGETS: u32 =
    ALLIES | flag::INCLUDE_NPC_MINIPET | flag::INCLUDE_SPIRIT_PET | flag::INCLUDE_MINION;

/// `Range::Compass`, squared: the nearest search's bound.
pub const COMPASS_SQ: f32 = 5000.0 * 5000.0;
/// `Range::Spellcast`, squared: EE's and vipers' bound.
pub const SPELLCAST_SQ: f32 = 1248.0 * 1248.0;
/// EE's and vipers' angle window, degrees.
pub const MAX_ANGLE_DIFF: f32 = 22.5;
/// `SearchAgent::Update`'s timeout, ms.
pub const NAME_TIMEOUT_MS: u64 = 3000;

/// What `TargetNearest` looks for.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Query {
    /// The nearest of the type (`nearest` / `closest`, or `0`).
    Nearest,
    /// A model id; `index` 0 the nearest, n the n-th match in agent order.
    Model {
        /// `GetAgentModelId`'s value.
        model: u32,
        /// 0 = nearest.
        index: u32,
    },
    /// Name terms (lowercased, split on `|`): any one, in the decoded name.
    Name(Vec<String>),
}

/// `/target`'s parse.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum TargetCommand {
    /// No argument: `target_syntax`.
    Syntax,
    /// `ee`.
    Ee,
    /// `vipers` / `hos`.
    Vipers,
    /// `getid`.
    GetId,
    /// `getpos`.
    GetPos,
    /// `priority [partymember]`: the word after it, as typed.
    Priority(Option<String>),
    /// `TargetNearest(query, flags)`.
    Nearest {
        /// The agents' type test mask.
        flags: u32,
        /// What to find.
        query: Query,
    },
}

/// `IsNearestStr` (exact, after `CmdTarget`'s lowercase).
fn is_nearest(s: &str) -> bool {
    s == "nearest" || s == "closest"
}

/// `target_filters`.
fn filter(word: &str) -> Option<u32> {
    Some(match word {
        "item" => ITEMS,
        "npc" => ANY_LIVING_NPC,
        "gadget" => GADGETS,
        "player" => flag::ACCEPT_PLAYER,
        "ally" => ALLIES,
        "enemy" => ENEMIES,
        _ => return None,
    })
}

/// `TargetNearest(model_id_or_name, type)`'s reading of its string: a
/// leading number is a model id (then an index after it); `nearest` /
/// `closest` the nearest; anything else a name search (no terms: it finds
/// nothing, as `SearchAgent::Add` returns).
#[must_use]
pub fn query(text: &str) -> Query {
    if let Some(model) = parse_uint(text, 10) {
        let rest = text
            .trim_start()
            .split_once(char::is_whitespace)
            .map(|(_, r)| r);
        let index = rest.and_then(|r| parse_uint(r, 10)).unwrap_or(0);
        if model == 0 && index == 0 {
            return Query::Nearest;
        }
        return Query::Model { model, index };
    }
    if is_nearest(text) {
        return Query::Nearest;
    }
    Query::Name(
        text.to_lowercase()
            .split('|')
            .filter(|t| !t.is_empty())
            .map(str::to_owned)
            .collect(),
    )
}

/// The words from `start` on, as `GetRemainingArgsWstr(message, start)`
/// gives them (the original spacing is collapsed to one space: **OURS**).
fn rest(words: &[String], start: usize) -> String {
    words.get(start..).map_or_default(|w| w.join(" "))
}

/// `CmdTarget`: `words` are the arguments after `/target`.
#[must_use]
pub fn parse(words: &[String]) -> TargetCommand {
    let Some(first) = words.first() else {
        return TargetCommand::Syntax;
    };
    let arg1 = first.to_lowercase();
    match arg1.as_str() {
        "ee" => return TargetCommand::Ee,
        "vipers" | "hos" => return TargetCommand::Vipers,
        _ => {}
    }
    let nearest = is_nearest(&arg1);
    // `argv` counts the command: `name_arg` 3 / 2 is index 2 / 1 here.
    let name_at = if nearest { 2 } else { 1 };
    let name = || {
        if words.len() > name_at {
            rest(words, name_at)
        } else {
            "0".to_owned()
        }
    };
    let arg2 = if nearest {
        words
            .get(1)
            .map_or_else(|| "npc".to_owned(), |w| w.to_lowercase())
    } else {
        "npc".to_owned()
    };
    let cmd = if nearest { &arg2 } else { &arg1 };
    let nearest_by = |flags: u32, text: &str| TargetCommand::Nearest {
        flags,
        query: query(text),
    };
    if let Some(flags) = filter(cmd) {
        return nearest_by(flags, &name());
    }
    match arg1.as_str() {
        "getid" => return TargetCommand::GetId,
        "getpos" => return TargetCommand::GetPos,
        "priority" => return TargetCommand::Priority(words.get(1).cloned()),
        _ => {}
    }
    if nearest {
        return nearest_by(ANY_LIVING_NPC, &arg2);
    }
    nearest_by(ANY_LIVING_NPC, &rest(words, 0))
}

/// One agent the composition root offers.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Agent {
    /// The agent id.
    pub id: u32,
    /// Its `x, y`.
    pub position: [f32; 2],
    /// `GetAgentModelId`: a character's player number, an item's model id, a
    /// gadget's id (0 unknown).
    pub model: u32,
    /// `GetAgentMatchesFlags(agent, flags)` for the query's flags.
    pub matches: bool,
}

/// The squared distance.
fn dist_sq(a: [f32; 2], b: [f32; 2]) -> f32 {
    let (dx, dy) = (a[0] - b[0], a[1] - b[1]);
    dx * dx + dy * dy
}

/// `TargetNearest`'s number half over `agents` (agent order, the controlled
/// one excluded): the nearest matching (`<`, within the compass) or the
/// `index`-th matching, by `model` when non-zero.
#[must_use]
pub fn nearest(me: [f32; 2], agents: &[Agent], model: u32, index: u32) -> Option<u32> {
    let mut best: Option<(u32, f32)> = None;
    let mut count = 0u32;
    for a in agents {
        if !a.matches || (model != 0 && a.model != model) {
            continue;
        }
        if index == 0 {
            let d = dist_sq(me, a.position);
            if d < best.map_or(COMPASS_SQ, |(_, b)| b) {
                best = Some((a.id, d));
            }
        } else {
            count = count.saturating_add(1);
            if count == index {
                return Some(a.id);
            }
        }
    }
    best.map(|(id, _)| id)
}

/// `SearchAgent::Update` once every name decoded: the nearest (within the
/// compass) whose lowercased name contains any term. `named` pairs each
/// agent with its decoded name.
#[must_use]
pub fn nearest_named(me: [f32; 2], named: &[(Agent, String)], terms: &[String]) -> Option<u32> {
    let mut best: Option<(u32, f32)> = None;
    for (a, name) in named {
        let name = name.to_lowercase();
        if !a.matches || !terms.iter().any(|t| name.contains(t.as_str())) {
            continue;
        }
        let d = dist_sq(me, a.position);
        if d < best.map_or(COMPASS_SQ, |(_, b)| b) {
            best = Some((a.id, d));
        }
    }
    best.map(|(id, _)| id)
}

/// `GetAngle(pos)`, degrees.
fn angle(v: [f32; 2]) -> f32 {
    use std::f32::consts::PI;
    let [x, y] = v;
    let a = if x == 0.0 {
        if y >= 0.0 { PI / 2.0 } else { -PI / 2.0 }
    } else if x < 0.0 {
        if y >= 0.0 {
            (y / x).atan() + PI
        } else {
            (y / x).atan() - PI
        }
    } else {
        (y / x).atan()
    };
    a * 180.0 / PI
}

/// `TargetVipers` (`agents` tested against [`ANY_LIVING`]): within the
/// spellcast range, `|facing − GetAngle(me − agent)| ≤ 22.5°`, each pass
/// shrinking the range to the last kept (so the nearest so far).
#[must_use]
pub fn vipers(me: [f32; 2], facing_rad: f32, agents: &[Agent]) -> Option<u32> {
    let wanted = facing_rad.to_degrees();
    let mut max = SPELLCAST_SQ;
    let mut out = None;
    for a in agents.iter().filter(|a| a.matches) {
        let d = dist_sq(me, a.position);
        if d > max {
            continue;
        }
        let at = angle([me[0] - a.position[0], me[1] - a.position[1]]);
        if (wanted - at).abs() > MAX_ANGLE_DIFF {
            continue;
        }
        out = Some(a.id);
        max = d;
    }
    out
}

/// `TargetEE` (`agents` tested against [`EE_TARGETS`]): the wanted angle is
/// the facing turned by 180°; within the spellcast range, the farthest so
/// far kept.
#[must_use]
pub fn ee(me: [f32; 2], facing_rad: f32, agents: &[Agent]) -> Option<u32> {
    let facing = facing_rad.to_degrees();
    let wanted = if facing > 0.0 {
        facing - 180.0
    } else {
        facing + 180.0
    };
    let mut distance = 0.0f32;
    let mut out = None;
    for a in agents.iter().filter(|a| a.matches) {
        let d = dist_sq(me, a.position);
        if d > SPELLCAST_SQ || distance > d {
            continue;
        }
        let at = angle([me[0] - a.position[0], me[1] - a.position[1]]);
        if (wanted - at).abs() > MAX_ANGLE_DIFF {
            continue;
        }
        out = Some(a.id);
        distance = d;
    }
    out
}

/// `CmdTarget`'s `priority N` walk (`ChatCommands.cpp` 1027–1040)
/// over the party's `players` (`(player, calledTargetId)`, server order) and
/// its heroes' owners (server order): member `n` (1-based) counts each player,
/// then each hero whose owner is that player; a player at `n` gives its
/// called target (0 none), a hero at or past `n` gives nothing (GWToolbox's
/// `return`).
#[must_use]
pub fn priority_member(players: &[(u32, u32)], hero_owners: &[u32], n: u32) -> Option<u32> {
    let mut count = 0u32;
    for &(player, called) in players {
        count = count.saturating_add(1);
        if count == n {
            return Some(called);
        }
        for &owner in hero_owners {
            if owner == player {
                count = count.saturating_add(1);
                if count >= n {
                    return None;
                }
            }
        }
    }
    None
}

/// The players [`priority_member`] gives a target for, each with its number
/// `n`, for the chat's suggestions.
#[must_use]
pub fn priority_numbers(players: &[(u32, u32)], hero_owners: &[u32]) -> Vec<(u32, u32)> {
    let mut count = 0u32;
    let mut out = Vec::new();
    for &(player, _) in players {
        count = count.saturating_add(1);
        out.push((count, player));
        let heroes = hero_owners.iter().filter(|&&o| o == player).count();
        count = count.saturating_add(u32::try_from(heroes).unwrap_or(u32::MAX));
    }
    out
}

#[cfg(test)]
mod tests;
