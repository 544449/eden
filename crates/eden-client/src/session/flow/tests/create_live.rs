//! The live create over a scripted
//! creator link and the mock account server, which here does **not** create
//! offline: `CtoA 41 {11}` → `AtoC 9` → the creator link's header inputs →
//! `394` → previews → `CtoS 139` → `395` and `392` → `CtoA 10` → `{14, 41}`
//! → the map. No socket: the creator link is in-process. The
//! `CtoS` bytes themselves are `eden-link`'s test
//! (`the_creation_instance_acks_previews_creates_and_reads_both_answers`).
//! Names, words and codes are invented.

use std::collections::VecDeque;
use std::time::Duration;

use eden_account::msg::Guid;
use eden_core::Password;

use super::super::mock::{MOCK_ACCOUNT_GUID, MockAuthServer, MockGame, MockPortal};
use super::super::{
    CREATE_NOT_BUILT, CREATION_ENTRY_CHAPTER, CreateRequest, CreatedOnServer, CreationPreview,
    GameTransport, GameUpdate, PlayRefusal,
};
use super::pump_until;
use super::{
    Agent, FakeClock, FlowError, FlowStage, FlowUpdate, GameIoError, MAP, PASSWORD, RealAuth, Rig,
    login,
};
use crate::session::flow::{AuthTransport, Flow};
use crate::session::play::{GameHandoff, InstanceAsk};
use crate::{CharacterCard, CharacterName};

type LiveFlow = Flow<MockPortal, RealAuth, Creator, FakeClock>;

/// An invented appearance word: a male Warrior (profession 1), Prophecies.
const WARRIOR: u32 = 0x0010_0000;
/// The same with profession 2 (Ranger).
const RANGER: u32 = 0x0020_0000;
/// Race 3: the client refuses it.
const BAD_RACE: u32 = 0xC020_0000;
/// The starter dye the screen announces (invented, a starter colour).
const DYE: u8 = 9;
/// `392`'s map.
const CREATED_MAP: u16 = 248;

/// One creator connect: the handoff's map, its two `Guid`s and the header's
/// `PvP` word.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
struct CreatorJoin {
    map_id: u32,
    account: Guid,
    character: Guid,
    pvp: bool,
}

/// The game link: a scripted creation instance, then [`MockGame`] for the
/// Play that follows.
#[derive(Debug)]
struct Creator {
    mock: MockGame<Agent>,
    queued: VecDeque<GameUpdate<Agent>>,
    joins: Vec<CreatorJoin>,
    previews: Vec<CreationPreview>,
    creates: Vec<CreateRequest>,
    /// `395` codes for the first creates; past them, `392`.
    rejections: VecDeque<u32>,
    created: CreatedOnServer,
    /// `CtoS 8`s on the creator link.
    leaves: u32,
}

impl GameTransport for Creator {
    type World = Agent;

    fn connect(&mut self, handoff: &GameHandoff) -> Result<(), GameIoError> {
        self.queued.clear();
        self.mock.connect(handoff)
    }

    fn poll(&mut self, wait: Duration) -> Result<Option<GameUpdate<Agent>>, GameIoError> {
        match self.queued.pop_front() {
            Some(update) => Ok(Some(update)),
            None => self.mock.poll(wait),
        }
    }

    forward_sends!();

    fn leave(&mut self) -> Result<(), GameIoError> {
        self.leaves = self.leaves.saturating_add(1);
        self.queued.clear();
        Ok(())
    }

    fn disconnect(&mut self) {
        self.mock.disconnect();
        self.queued.clear();
    }

    /// The server streams the creation data and `394`.
    fn connect_creation(&mut self, handoff: &GameHandoff, pvp: bool) -> Result<(), GameIoError> {
        self.joins.push(CreatorJoin {
            map_id: handoff.redirect.map_id,
            account: handoff.account_guid,
            character: handoff.character_guid,
            pvp,
        });
        self.queued.push_back(GameUpdate::CreationReady);
        Ok(())
    }

    fn send_creation_preview(&mut self, preview: CreationPreview) -> Result<(), GameIoError> {
        self.previews.push(preview);
        Ok(())
    }

    fn send_create(&mut self, request: &CreateRequest) -> Result<(), GameIoError> {
        self.creates.push(request.clone());
        let answer = match self.rejections.pop_front() {
            Some(code) => GameUpdate::CreationRejected { code },
            None => GameUpdate::Created(self.created.clone()),
        };
        self.queued.push_back(answer);
        Ok(())
    }
}

/// An invented level-1 card wearing `appearance`.
fn card(appearance: u32) -> CharacterCard {
    CharacterCard {
        name: CharacterName::new("Test Gamma".to_owned()),
        error: 0,
        last_outpost: 148,
        campaign: 1,
        level: 1,
        is_pvp: false,
        helm_shown: true,
        has_guild: false,
        primary_profession: 2,
        secondary_profession: 0,
        appearance_word: appearance,
        worn: Vec::new(),
        dye: Vec::new(),
        beta_modes: crate::qol::beta_modes::BetaModes::NONE,
    }
}

fn units(name: &str) -> Vec<u16> {
    name.encode_utf16().collect()
}

/// A flow at character select over the live-shaped seams; the server
/// refuses the first creates with `rejections`.
fn live(rejections: &[u32]) -> LiveFlow {
    live_on(Rig::new(), rejections)
}

/// [`live`] over `rig`'s scripts.
fn live_on(rig: Rig, rejections: &[u32]) -> LiveFlow {
    // `392`'s summary: the mock server's record of the same card.
    let summary = MockAuthServer::new(rig.auth.clone())
        .create_offline("Test Gamma", &card(RANGER))
        .expect("the mock server builds a record");
    let mut flow = Flow::new(
        MockPortal::new(rig.portal),
        RealAuth(MockAuthServer::new(rig.auth)),
        Creator {
            mock: MockGame::new(rig.game),
            queued: VecDeque::new(),
            joins: Vec::new(),
            previews: Vec::new(),
            creates: Vec::new(),
            rejections: rejections.iter().copied().collect(),
            created: CreatedOnServer {
                name: units("Test Gamma"),
                map_id: CREATED_MAP,
                summary,
            },
            leaves: 0,
        },
        FakeClock::new(),
        rig.config,
    );
    flow.sign_in(login(), Password::new(PASSWORD.to_owned()))
        .expect("the login screen admits a sign-in");
    assert_eq!(
        pump_until(&mut flow, |s| s == FlowStage::CharSelect),
        FlowStage::CharSelect
    );
    let _ = flow.take_updates();
    flow
}

fn stages(updates: &[FlowUpdate<Agent>]) -> Vec<FlowStage> {
    updates
        .iter()
        .filter_map(|u| match u {
            FlowUpdate::Stage(stage) => Some(*stage),
            _ => None,
        })
        .collect()
}

fn refusals(updates: &[FlowUpdate<Agent>]) -> Vec<u32> {
    updates
        .iter()
        .filter_map(|u| match u {
            FlowUpdate::CreateRefused { code } => Some(*code),
            _ => None,
        })
        .collect()
}

/// The headline: the creation instance's request and join, the previews,
/// one create refused by `395` (and one refused locally while outstanding),
/// then `392`, the new character's select and Play, and the map — the
/// screens' transitions in order.
#[test]
fn a_live_create_joins_previews_survives_a_rejection_and_plays_the_new_character() {
    let mut flow = live(&[29]);
    let roster_before = flow.roster().map_or(0, |r| r.characters().len());

    flow.begin_create(false)
        .expect("character select admits a create");
    assert_eq!(flow.stage(), FlowStage::CreateJoining);
    assert_eq!(
        flow.auth.0.flushes.last().map(Vec::as_slice),
        Some(&[41][..]),
        "CtoA 41 alone (the creator request has no 14 before it)"
    );
    assert_eq!(
        pump_until(&mut flow, |s| s == FlowStage::Creating),
        FlowStage::Creating
    );
    assert_eq!(
        flow.game.joins,
        [CreatorJoin {
            map_id: 0,
            account: MOCK_ACCOUNT_GUID,
            character: MockAuthServer::character_guid(0),
            pvp: false,
        }],
        "AtoC 9's server, the login AtoC 17's two Guids, the picker's choice"
    );
    assert_eq!(
        stages(&flow.take_updates()),
        [FlowStage::CreateJoining, FlowStage::Creating]
    );

    // Entry (the default chapter), a repeat (nothing), Factions, then the
    // Ranger.
    for (word, chapter) in [(WARRIOR, 1), (WARRIOR, 1), (WARRIOR, 2), (RANGER, 2)] {
        flow.send_creation_preview(word, chapter, DYE)
            .expect("the screen is open");
    }
    let sent: Vec<(u8, u8)> = flow
        .game
        .previews
        .iter()
        .map(|p| (p.chapter, p.profession))
        .collect();
    assert_eq!(sent, [(CREATION_ENTRY_CHAPTER, 1), (2, 1), (2, 2)]);
    assert!(flow.game.previews.iter().all(|p| p.colors == [DYE; 7]));

    flow.create(&units("Test Gamma"), &card(RANGER), 7)
        .expect("the screen is open");
    assert_eq!(
        flow.game.creates,
        [CreateRequest {
            name: units("Test Gamma"),
            appearance: RANGER,
            flags: 7,
        }]
    );
    assert_eq!(
        flow.create(&units("Test Gamma"), &card(RANGER), 7),
        Err(FlowError::OutOfOrder { what: "a create" }),
        "one create at a time"
    );
    assert_eq!(flow.game.creates.len(), 1, "the second sent nothing");
    flow.pump(Duration::ZERO);
    assert_eq!(flow.stage(), FlowStage::Creating, "395 keeps the screen");
    let updates = flow.take_updates();
    assert_eq!(refusals(&updates), [CREATE_NOT_BUILT, 29]);
    assert_eq!(stages(&updates), []);

    flow.create(&units("Test Gamma"), &card(RANGER), 7)
        .expect("395 re-enabled the screen");
    let stage = pump_until(&mut flow, |s| matches!(s, FlowStage::InWorld(_)));
    assert_eq!(stage, FlowStage::InWorld(MAP));
    let updates = flow.take_updates();
    assert_eq!(
        stages(&updates),
        [FlowStage::Joining, FlowStage::InWorld(MAP)],
        "392 goes into the world, as the client does"
    );
    assert!(updates.iter().any(|u| matches!(u, FlowUpdate::Roster(_))));
    assert!(updates.iter().any(|u| matches!(u, FlowUpdate::GameJoin(_))));
    let tail: Vec<Vec<u16>> = flow
        .auth
        .0
        .flushes
        .iter()
        .rev()
        .take(2)
        .rev()
        .cloned()
        .collect();
    assert_eq!(
        tail,
        [vec![10], vec![14, 41]],
        "CtoA 10 with 392's name, then the Play's {{14, 41}} and no second select"
    );
    assert_eq!(
        flow.game.leaves, 1,
        "CtoS 8 on the creator link before the join"
    );
    assert_eq!(
        flow.roster().map_or(0, |r| r.characters().len()),
        roster_before + 1
    );
}

/// What the client could not have built is refused before the wire with
/// Eden's code, and so is a create off the create screen.
#[test]
fn a_create_the_client_could_not_build_is_refused_and_sends_nothing() {
    let mut flow = live(&[]);
    let refused = Err(FlowError::OutOfOrder { what: "a create" });
    assert_eq!(flow.create(&units("Test Gamma"), &card(RANGER), 0), refused);

    flow.begin_create(true)
        .expect("character select admits a create");
    pump_until(&mut flow, |s| s == FlowStage::Creating);
    assert!(flow.game.joins.iter().all(|j| j.pvp), "the PvP card");
    assert_eq!(
        flow.create(&units("Test Gamma"), &card(BAD_RACE), 0),
        refused
    );
    assert_eq!(
        flow.create(&units("Test Gamma"), &card(RANGER), 1),
        refused,
        "entering PvP creation clears the boxes"
    );
    assert_eq!(
        flow.send_creation_preview(BAD_RACE, 1, DYE),
        Err(FlowError::OutOfOrder {
            what: "a creation preview"
        })
    );
    flow.send_creation_preview(WARRIOR, 1, DYE).expect("open");
    assert_eq!(flow.game.previews[0].chapter, 0, "PvP sends chapter 0");
    assert_eq!(flow.game.creates, []);
    assert_eq!(
        refusals(&flow.take_updates()),
        [CREATE_NOT_BUILT, CREATE_NOT_BUILT, CREATE_NOT_BUILT]
    );
}

/// Cancel leaves the creator link (`CtoS 8`) for character select on the
/// same account link, and a closed creator link does the same without the
/// leave; neither is a session failure, and a new create asks again.
#[test]
fn a_cancel_or_a_closed_creator_link_returns_to_character_select() {
    let mut flow = live(&[]);
    flow.begin_create(false).expect("a create");
    pump_until(&mut flow, |s| s == FlowStage::Creating);
    flow.cancel_create();
    assert_eq!(flow.stage(), FlowStage::CharSelect);
    assert_eq!(flow.game.leaves, 1);

    flow.begin_create(false)
        .expect("character select admits a create again");
    assert_eq!(
        flow.auth.0.flushes.last().map(Vec::as_slice),
        Some(&[41][..])
    );
    pump_until(&mut flow, |s| s == FlowStage::Creating);
    flow.game.queued.push_back(GameUpdate::Closed);
    flow.pump(Duration::ZERO);
    assert_eq!(flow.stage(), FlowStage::CharSelect, "not the login screen");
    assert_eq!(flow.game.leaves, 1, "a closed link is not left");
    flow.play(0).expect("the account link is still up");
}

/// The server refuses the creation's `CtoA 41` (`AtoC 3`, no `AtoC 9`): the
/// flow is back at character select with the error told after the stage, no
/// creator link was opened, and the account link still takes a new create.
#[test]
fn a_refused_creation_request_returns_to_character_select_with_the_error() {
    let mut rig = Rig::new();
    rig.auth.instance_error = Some(5);
    let mut flow = live_on(rig, &[]);
    for _ in 0..2 {
        flow.begin_create(false)
            .expect("character select admits a create");
        assert_eq!(
            pump_until(&mut flow, |s| s != FlowStage::CreateJoining),
            FlowStage::CharSelect,
            "not left waiting, nor the login screen"
        );
        assert!(matches!(
            flow.take_updates().as_slice(),
            [
                FlowUpdate::Stage(FlowStage::CreateJoining),
                FlowUpdate::Stage(FlowStage::CharSelect),
                FlowUpdate::PlayRefused {
                    error: 5,
                    refused: PlayRefusal::Instance(InstanceAsk { district: 0, .. }),
                },
            ]
        ));
    }
    assert_eq!((flow.game.joins.len(), flow.game.leaves), (0, 0));
}
