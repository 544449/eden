//! The invented parties of shots and the demo.

use super::tags::profession_tag;
use super::view::{BarView, PartyView, PlayerRow};
use super::{BarFill, InviteView, Invites, text};
use eden_client::ui_strings::StringKey;

/// A synthetic outpost party of two for shots and the demo: the local
/// Warrior/Assassin with one hero and the Mesmer/Warrior, both ready, with an
/// invitation each way (a Necromancer's party of three received, a Ranger
/// sent). Names are the professions' names, nothing from a player.
pub fn demo_view() -> PartyView {
    let name = |p: u8| StringKey::Id(eden_client::profession_string_id(p).unwrap_or(0));
    let named = |p: u8, s: u8, fraction: f32| demo_bar(p, s, DEMO_LEVEL, fraction);
    let invite = |party: u32, p: u8, count: u32| InviteView {
        party,
        name: Some(name(p)),
        tag: profession_tag(p, 0, DEMO_LEVEL),
        count,
    };
    PartyView {
        max: DEMO_PARTY_SIZE,
        players: vec![
            PlayerRow {
                player: 9,
                me: true,
                ready: true,
                bar: named(1, 7, 1.0),
                heroes: vec![named(3, 0, 0.6)],
            },
            PlayerRow {
                player: 4,
                me: false,
                ready: true,
                bar: named(5, 1, 0.8),
                heroes: Vec::new(),
            },
        ],
        henchmen: Vec::new(),
        sections: [Vec::new(), Vec::new()],
        pet_numbers: Vec::new(),
        minions: [Vec::new(), Vec::new()],
        leader: None,
        locked: false,
        registered: false,
        signals: true,
        ready_status: true,
        can_ready: true,
        can_add_heroes: true,
        hero_picks: Vec::new(),
        mission: Some(text::ENTER_MISSION),
        hard_mode: Some(false),
        can_invite: true,
        invites: Invites {
            sent: vec![invite(DEMO_SENT_PARTY, 2, 1)],
            received: vec![invite(DEMO_RECEIVED_PARTY, 4, 3)],
        },
        can_form: true,
        explorable: false,
    }
}

/// [`demo_view`] in an explorable area with the roster's lists 3 and 4
/// (**invented** rows, named by professions as the demo's): a pet, then two
/// allies.
pub fn demo_allies_view() -> PartyView {
    let bar = |p: u8, level: u32, fraction: f32| demo_bar(p, 0, level, fraction);
    PartyView {
        signals: false,
        // An explorable's window has no formation.
        explorable: true,
        mission: None,
        can_add_heroes: false,
        hero_picks: Vec::new(),
        invites: Invites::default(),
        sections: [
            // A pet's tag is its level alone (no profession).
            vec![BarView {
                tag: profession_tag(0, 0, DEMO_PET_LEVEL),
                ..bar(2, DEMO_PET_LEVEL, 0.9)
            }],
            vec![bar(3, DEMO_LEVEL, 1.0), bar(1, DEMO_LEVEL, 0.4)],
        ],
        // The pet's button: the player's one hero, then the first pet.
        pet_numbers: vec![Some(2)],
        ..demo_view()
    }
}

/// A bar named after its profession, `fraction` of its health left.
fn demo_bar(primary: u8, secondary: u8, level: u32, fraction: f32) -> BarView {
    BarView {
        fill: BarFill::Stat {
            fraction,
            status: 0,
            combo: 0,
        },
        tag: profession_tag(primary, secondary, level),
        name: StringKey::Id(eden_client::profession_string_id(primary).unwrap_or(0)),
        agent: None,
        absent: false,
    }
}

/// The demo pet's level (invented).
const DEMO_PET_LEVEL: u32 = 15;

/// The demo's received invitation's party id (invented).
const DEMO_RECEIVED_PARTY: u32 = 13;
/// The demo's sent invitation's party id (invented).
const DEMO_SENT_PARTY: u32 = 16;

/// The demo's level.
const DEMO_LEVEL: u32 = 20;
/// The demo's party size.
const DEMO_PARTY_SIZE: u32 = 8;
