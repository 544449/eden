use super::{DropConfirm, PartyHost, mock_party};
use eden_client::session::flow::PartyCommand;
use eden_link::game::{InvitationEvent, PartyEvent, PartyMessage};
use eden_network::game::typed::HeroData;
use eden_ui::game::{FaceHeights, Notify, ScaleInputs, Tree, UiScale, UiScaleLevel};

use super::PartyFeedItem;

/// The `485` dialog's text id (any: the box only shows it).
const TEXT: u32 = 0x457;
/// An invented controlled agent.
const AGENT: u32 = 11;

fn tree() -> Tree {
    let heights = FaceHeights {
        per_step: vec![12, 14, 16, 22, 26],
        base: 12,
    };
    Tree::new(UiScale::new(
        ScaleInputs::desktop(UiScaleLevel::Normal),
        &heights,
        [1280, 720],
    ))
}

/// The mock party, which the player leads, with the warning box open.
fn leading_with_warning(
    tree: &mut Tree,
) -> (PartyHost, (eden_ui::game::FrameId, eden_ui::game::FrameId)) {
    let mut host = PartyHost::default();
    host.pump(tree, mock_party(AGENT));
    assert!(host.view().is_some_and(|v| v.is_leader()));
    let warning = DropConfirm::open(tree, 0, TEXT);
    let buttons = warning.buttons();
    host.warning = Some(warning);
    (host, buttons)
}

/// A hero with no skills, models or mercenary.
fn hero_data(hero: u16, level: u8, primary: u8, secondary: u8) -> HeroData {
    HeroData {
        hero,
        level,
        primary,
        secondary,
        word_14: 0,
        word_18: 0,
        skills: Vec::new(),
        byte_1c: 0,
        flag: 0,
        mercenary: None,
    }
}

/// Yes is exactly one `CtoS 165 {0}` (`CommitMission`) and closes the box.
#[test]
fn the_warnings_yes_commits_the_mission_once() {
    let mut tree = tree();
    let (mut host, (yes, _)) = leading_with_warning(&mut tree);
    assert_eq!(host.on_notify(&mut tree, Notify::Activated(yes)), None);
    assert!(matches!(
        host.take_commands().as_slice(),
        [PartyCommand::CommitMission]
    ));
    assert!(host.warning.is_none());
    assert_eq!(
        host.on_notify(&mut tree, Notify::Activated(yes)),
        Some(Notify::Activated(yes))
    );
    assert!(
        host.take_commands().is_empty(),
        "closed: a second press is not the box's"
    );
}

/// No sends nothing and closes the box.
#[test]
fn the_warnings_no_sends_nothing() {
    let mut tree = tree();
    let (mut host, (_, no)) = leading_with_warning(&mut tree);
    assert_eq!(host.on_notify(&mut tree, Notify::Activated(no)), None);
    assert_eq!(host.take_commands(), []);
    assert!(host.warning.is_none());
}

/// The observed parties' bars and the party window's
/// rows come from one builder, so a hero with no name of its own reads
/// the text of its `nameId` in both (`bar_name`). With `EDEN_GAME_DAT` the hero
/// names resolve; without it both read string 0 and the rows still match.
///
/// Fails (with `EDEN_GAME_DAT`) if `party_bars` names from the agents' names
/// only: the heroes read string 0 there.
#[test]
fn the_observed_bars_are_the_party_windows_rows() {
    use eden_client::session::flow::mock::MOCK_PARTY;
    let mut tree = tree();
    let mut host = PartyHost::default();
    host.pump(&mut tree, mock_party(AGENT));
    let view = host.view().expect("the party");
    let rows: Vec<_> = view
        .players
        .iter()
        .flat_map(|p| std::iter::once(p.bar).chain(p.heroes.iter().copied()))
        .chain(view.henchmen.iter().copied())
        .collect();
    assert!(rows.len() > 1, "the mock party has heroes");
    assert_eq!(host.party_bars(u32::from(MOCK_PARTY)), Some(rows));
}

/// An observed party's `170` team
/// agent (a Guild Lord) is not one of its player rows but list 4's, the
/// "Allies" section; `party_bars` leaves it out. **Fails if** the ally rides
/// among the players.
#[test]
fn an_observed_partys_ally_is_in_its_allies_section() {
    let mut tree = tree();
    let mut host = PartyHost::default();
    let event = |m| PartyFeedItem::Event(PartyEvent::Message(m));
    host.pump(
        &mut tree,
        vec![
            event(PartyMessage::MembershipBegin { party: 1 }),
            event(PartyMessage::MemberAdd {
                party: 1,
                player: 3,
                flags: 0,
            }),
            event(PartyMessage::MembershipEnd { party: 1 }),
            PartyFeedItem::PlayerAgent {
                player: 3,
                agent: 23,
            },
        ],
    );
    host.team_display(&mut tree, 0x16, 0x6174_7431, &[1]);
    let (bars, [pets, allies]) = host.party_roster(1).expect("party 1");
    assert_eq!(bars.iter().map(|b| b.agent).collect::<Vec<_>>(), [Some(23)]);
    assert!(pets.is_empty(), "no pets");
    assert_eq!(
        allies.iter().map(|b| b.agent).collect::<Vec<_>>(),
        [Some(0x16)]
    );
    assert_eq!(host.party_bars(1), Some(bars), "the members alone");
}

/// Back in the outpost after observing, only my own party shows. The order:
/// observe `405`, two `466`/8 × `459`/`467` streams with an `89` per player,
/// `170`s; leave (`AtoC 9`, no `421`), outpost `409`, `405`, one
/// `466`/`459`/`467` for my party, my `89`. The server change clears party
/// table and the player records. **Fails if** `405` keeps them: my agent is a
/// stale observed player's, `me()` finds that player first and the window shows
/// its party.
#[test]
fn a_map_load_forgets_the_observed_parties() {
    let mut tree = tree();
    let mut host = PartyHost::default();
    let event = |m| PartyFeedItem::Event(PartyEvent::Message(m));
    let stream = |party: u16, players: std::ops::Range<u16>| {
        let mut items = vec![event(PartyMessage::MembershipBegin { party })];
        for player in players.clone() {
            items.push(event(PartyMessage::MemberAdd {
                party,
                player,
                flags: 0,
            }));
        }
        items.push(event(PartyMessage::MembershipEnd { party }));
        for player in players {
            items.push(PartyFeedItem::PlayerAgent {
                player: u32::from(player),
                agent: 20 + u32::from(player),
            });
        }
        items
    };
    // The observed game: parties 1 and 2, players 3..=18 on agents 23..=38.
    host.pump(&mut tree, vec![PartyFeedItem::ServerTime { filetime: 0 }]);
    host.pump(&mut tree, stream(1, 3..11));
    host.pump(&mut tree, stream(2, 11..19));
    host.team_display(&mut tree, 0x16, 0x6174_7431, &[1]);
    assert_eq!(host.party_ids(), [1, 2]);
    // The outpost: I am player 12 on agent 23 (observed player 3's).
    let mut outpost = vec![
        PartyFeedItem::Event(PartyEvent::Controlled(23)),
        PartyFeedItem::ServerTime { filetime: 0 },
        event(PartyMessage::MembershipBegin { party: 4 }),
        event(PartyMessage::MemberAdd {
            party: 4,
            player: 12,
            flags: 0,
        }),
        event(PartyMessage::MembershipEnd { party: 4 }),
    ];
    outpost.push(PartyFeedItem::PlayerAgent {
        player: 12,
        agent: 23,
    });
    host.pump(&mut tree, outpost);
    assert_eq!(host.party_ids(), [4], "the observed parties are gone");
    let view = host.view().expect("my party");
    assert_eq!(view.players.len(), 1);
    assert!(view.players[0].me);
    assert!(view.sections.iter().all(Vec::is_empty), "no allies");
    assert_eq!(host.client_party_size(), 1);
    assert_eq!(host.agent_of(3), None, "the observed player records");
}

/// Before `458 Leadership`, the leader is assumed to be the table's first
/// player. The sort reorders the view only, so a sorted monk first neither
/// takes the lead from me (first in the table) nor gives it to a monk.
///
/// Fails without the fallback in `view` (`PartyView::is_leader` then reads the
/// sorted first row).
#[test]
fn the_party_sort_keeps_the_tables_first_player_as_the_leader() {
    use eden_client::party::sort::{ANY, PartySorting};
    use eden_client::session::flow::mock::MOCK_PARTY;
    const WARRIOR: u8 = 1;
    const MONK: u8 = 3;
    const MAP: u32 = 7;
    /// Me (a warrior, first in the table) and a monk; their agents.
    const ME: u16 = 1;
    const MONK_PLAYER: u16 = 2;
    const MONK_AGENT: u32 = 12;
    let party = |me: bool| {
        let event = |m| PartyFeedItem::Event(PartyEvent::Message(m));
        let (first, second) = if me {
            (ME, MONK_PLAYER)
        } else {
            (MONK_PLAYER, ME)
        };
        let mut items = vec![PartyFeedItem::Event(PartyEvent::Controlled(AGENT))];
        for (player, agent, primary) in [(ME, AGENT, WARRIOR), (MONK_PLAYER, MONK_AGENT, MONK)] {
            items.push(PartyFeedItem::PlayerAgent {
                player: u32::from(player),
                agent,
            });
            items.push(PartyFeedItem::Professions {
                agent,
                primary,
                secondary: ANY,
            });
        }
        items.push(event(PartyMessage::MembershipBegin { party: MOCK_PARTY }));
        for player in [first, second] {
            items.push(event(PartyMessage::MemberAdd {
                party: MOCK_PARTY,
                player,
                flags: 0,
            }));
        }
        items.push(event(PartyMessage::MembershipEnd { party: MOCK_PARTY }));
        items
    };
    let monks_first = || {
        super::sort::PartySort::with_rules(
            vec![PartySorting {
                map_id: MAP,
                party_size: 0,
                order: vec![(MONK, ANY), (WARRIOR, ANY)],
            }],
            MAP,
        )
    };
    for me_first in [true, false] {
        let mut tree = tree();
        let mut host = PartyHost {
            sort: monks_first(),
            ..PartyHost::default()
        };
        host.pump(&mut tree, party(me_first));
        let view = host.view().expect("the party");
        assert_eq!(
            view.players.first().map(|p| p.me),
            Some(false),
            "the monk is shown first"
        );
        assert_eq!(view.is_leader(), me_first, "me first: {me_first}");
    }
}

/// The start is the leader's (the box shows only to the leader): leadership
/// lost while the box is open (`458 {0}`) makes its Yes send nothing.
#[test]
fn the_warnings_yes_after_losing_the_lead_sends_nothing() {
    let mut tree = tree();
    let (mut host, (yes, _)) = leading_with_warning(&mut tree);
    host.pump(
        &mut tree,
        vec![PartyFeedItem::Event(PartyEvent::Message(
            PartyMessage::Leadership { leader: 0 },
        ))],
    );
    assert_eq!(host.on_notify(&mut tree, Notify::Activated(yes)), None);
    assert_eq!(host.take_commands(), []);
    assert!(host.warning.is_none());
}
/// **A PARTY ROW CARRIES THE PLAYER'S DAGGER COMBO ON ITS AGENT**
/// (any character has a combo state): a hero with a status record shows combo
/// 0, then the state set on it, then 0 again when it clears.
///
/// Fails at the second check if `fill` leaves out the combo (always 0).
#[test]
fn a_party_row_carries_the_dagger_combo_on_its_agent() {
    use eden_client::session::flow::mock::MOCK_HEROES;
    use eden_link::game::ItemMessage;
    use eden_ui::game::party::BarFill;

    let mut tree = tree();
    let mut host = PartyHost::default();
    host.pump(&mut tree, mock_party(AGENT));
    let hero = MOCK_HEROES[0].0;
    host.pump_stats(
        &mut tree,
        &[ItemMessage::AgentStatus {
            agent: hero,
            status: 0x80,
            init: true,
        }],
    );
    let combo = |host: &PartyHost| {
        host.view().and_then(|v| {
            v.players
                .first()
                .and_then(|p| p.heroes.first())
                .and_then(|h| match h.fill {
                    BarFill::Stat { combo, .. } => Some(combo),
                    _ => None,
                })
        })
    };
    assert_eq!(combo(&host), Some(0));
    host.set_combo(&mut tree, hero, 2);
    assert_eq!(combo(&host), Some(2));
    host.set_combo(&mut tree, hero, 0);
    assert_eq!(combo(&host), Some(0));
}

/// A hero `166` has not named takes its tag from `115 HeroDataAdd`
/// (the hero manager's hero data: primary, secondary, level).
#[test]
fn a_heros_tag_comes_from_its_hero_data_without_166() {
    use eden_client::session::flow::mock::MOCK_HEROES;
    use eden_link::game::ItemMessage;
    use eden_ui::game::party::profession_tag;

    let mut tree = tree();
    let mut host = PartyHost::default();
    let heroes: Vec<u32> = MOCK_HEROES.iter().map(|h| h.0).collect();
    let party: Vec<PartyFeedItem> = mock_party(AGENT)
        .into_iter()
        .filter(
            |i| !matches!(i, PartyFeedItem::Professions { agent, .. } if heroes.contains(agent)),
        )
        .collect();
    host.pump(&mut tree, party);
    let (_, hero, ..) = MOCK_HEROES[0];
    let first_tag = |host: &PartyHost| {
        host.view().and_then(|v| {
            v.players
                .first()
                .and_then(|p| p.heroes.first().map(|h| h.tag))
        })
    };
    assert_eq!(first_tag(&host), Some(None), "no 166, no 115: no tag");
    host.pump_stats(
        &mut tree,
        &[ItemMessage::HeroData(hero_data(u16::from(hero), 17, 6, 3))],
    );
    assert_eq!(first_tag(&host), Some(profession_tag(6, 3, 17)));
}

/// [`mock_party`] with its first hero alone.
fn one_hero_party() -> Vec<PartyFeedItem> {
    let mut seen = false;
    let mut items = mock_party(AGENT);
    items.retain(|item| {
        let hero = matches!(
            item,
            PartyFeedItem::Event(PartyEvent::Message(PartyMessage::HeroAdd { .. }))
        );
        !(hero && std::mem::replace(&mut seen, true))
    });
    items
}

/// The hero picker shows in an outpost once the account has a
/// hero (`115`, also a mid-session unlock), and lists the heroes not in
/// the party, primary profession first, labelled tag and name; never in
/// an explorable. **Fails if** the picker's gate is hard-wired off, a party
/// hero is listed, or the order is not by profession.
#[test]
fn the_hero_picker_lists_the_heroes_not_in_the_party() {
    use eden_client::agent_text::filter::MissionMap;
    use eden_client::session::flow::mock::MOCK_HEROES;
    use eden_link::game::ItemMessage;
    use eden_ui::game::party::hero_pick_label;

    let data = |hero: u16, primary: u8| ItemMessage::HeroData(hero_data(hero, 20, primary, 0));
    let mut tree = tree();
    let mut host = PartyHost::default();
    host.pump(&mut tree, one_hero_party());
    host.set_instance_map(&mut tree, Some(MissionMap::Outpost));
    assert!(!host.view().expect("view").can_add_heroes, "no hero yet");
    let in_party = u16::from(MOCK_HEROES[0].1);
    // Two unlocked heroes outside the party (a Monk 30 and a Warrior 31)
    // and one already in it.
    host.pump_stats(&mut tree, &[data(30, 3), data(31, 1), data(in_party, 4)]);
    let view = host.view().expect("view");
    assert!(view.can_add_heroes);
    let heroes: Vec<u32> = view.hero_picks.iter().map(|&(h, _)| h).collect();
    assert_eq!(
        heroes,
        [31, 30],
        "Warrior (1) before Monk (3); the party's hero left out"
    );
    assert_eq!(
        view.hero_picks[1].1,
        hero_pick_label(3, 0, 20, view_name(30)).expect("label")
    );
    host.set_instance_map(&mut tree, Some(MissionMap::Explorable));
    assert!(!host.view().expect("view").can_add_heroes, "outposts only");
}

/// A party with no room, by the map's size or its most players, offers no
/// invite row; with none by the size, or every hero in it, no hero picker. A
/// guild hall always lets its leader invite, a member never. Unknown sizes
/// limit nothing.
///
/// Fails if the size, the player limit, the hero count or the guild hall is
/// ignored.
#[test]
fn a_full_party_offers_no_hero_and_no_invitation() {
    use eden_client::agent_text::filter::MissionMap;
    use eden_link::game::ItemMessage;
    let hero = |hero: u16| ItemMessage::HeroData(hero_data(hero, 20, 1, 0));
    let mut tree = tree();
    let mut host = PartyHost::default();
    host.pump(&mut tree, one_hero_party());
    host.set_instance_map(&mut tree, Some(MissionMap::Outpost));
    let offers = |host: &PartyHost| {
        let v = host.view().expect("view");
        [v.can_add_heroes, v.can_invite]
    };
    assert_eq!(host.view().expect("view").players[0].heroes.len(), 1);
    host.pump_stats(&mut tree, &[hero(30)]);
    assert_eq!(offers(&host), [false, true], "every hero is in the party");
    host.pump_stats(&mut tree, &[hero(31)]);
    assert_eq!(offers(&host), [true, true], "sizes not known");
    for (kind, party, players, expected) in [
        (1, 3, 2, [true, true]),
        (1, 2, 8, [false, false]),
        (1, 3, 1, [true, false]),
        (super::GUILD_HALL, 2, 1, [false, true]),
    ] {
        host.pump(&mut tree, vec![PartyFeedItem::Mission { kind, flags: 0 }]);
        host.set_party_size(Some(party));
        host.set_player_limit(Some(players));
        assert_eq!(offers(&host), expected, "{kind} {party} {players}");
    }
    let member = PartyEvent::Message(PartyMessage::Leadership { leader: 0 });
    host.pump(&mut tree, vec![PartyFeedItem::Event(member)]);
    assert_eq!(offers(&host), [false, false], "a member");
}

/// The hero name id the picker labels `hero` with (0 without the table).
fn view_name(hero: u32) -> u32 {
    super::roster::hero_names()
        .and_then(|n| n.get(usize::try_from(hero).ok()?).copied())
        .unwrap_or(0)
}

/// A hero's doll is its `115` row's model words (the
/// Skills window's and the Inventory's hero dolls), none before the row.
#[test]
fn a_heros_doll_comes_from_its_hero_data() {
    use eden_client::agent_model::AgentKind;
    use eden_link::game::ItemMessage;

    let mut tree = tree();
    let mut host = PartyHost::default();
    assert_eq!(host.hero_doll_kind(4), None);
    host.pump_stats(
        &mut tree,
        &[ItemMessage::HeroData(HeroData {
            word_14: 0x3f4b,
            word_18: 0x3_bd21,
            ..hero_data(4, 20, 4, 5)
        })],
    );
    assert_eq!(
        host.hero_doll_kind(4),
        Some(AgentKind::CompositeNpc {
            skeleton_file_id: 0x3f4b,
            parts: vec![0x3_bd21],
        })
    );
}

/// A mercenary's hero data row (`116`) keeps its own name for the hero
/// list; an empty name or a zero id keeps none. Fails if the name is not kept.
#[test]
fn a_mercenarys_hero_data_keeps_its_name() {
    use eden_link::game::ItemMessage;
    use eden_network::game::typed::{HeroMercenary, PlayerName};

    let row = |hero: u16, id: u32, name: &str| {
        ItemMessage::HeroData(HeroData {
            mercenary: Some(HeroMercenary {
                id,
                a: [0; 5],
                b: [0; 5],
                name: PlayerName(name.encode_utf16().chain([0, 0]).collect()),
            }),
            ..hero_data(hero, 20, 3, 0)
        })
    };
    let mut tree = tree();
    let mut host = PartyHost::default();
    host.pump_stats(
        &mut tree,
        &[row(28, 7, "Merc One"), row(29, 0, "Hidden"), row(30, 9, "")],
    );
    assert_eq!(host.merc_name(28), Some("Merc One"));
    assert_eq!(host.merc_name(29), None, "a zero id copies no name");
    assert_eq!(host.merc_name(30), None, "an empty name");
    assert_eq!(host.hero_primary(28), Some(3));
}

/// `183` fills the Skills window's professions and leaves the bar tag
/// to `166` (two records).
#[test]
fn professions_183_feed_the_skills_side_not_the_tag() {
    let mut tree = tree();
    let mut host = PartyHost::default();
    host.pump(&mut tree, mock_party(AGENT));
    let mock = host.professions_of(AGENT);
    let tag = host.tag_of(AGENT);
    assert!(mock.is_some());
    host.pump(
        &mut tree,
        vec![PartyFeedItem::CharProfessions {
            agent: AGENT,
            primary: 4,
            secondary: 9,
        }],
    );
    assert_eq!(host.professions_of(AGENT), Some((4, 9)));
    assert_eq!(host.tag_of(AGENT), tag, "the tag stays 166's");
    assert_eq!(host.professions_of(u32::MAX), None);
}

/// The team agents sort into the roster's sections:
/// a pet to list 3, a minion to no row, the rest to list 4, then GWToolbox's
/// special NPCs after the server's, the local party's only; none is in the
/// title's count.
///
/// Fails if every team agent goes to Allies (no `section`), the special NPCs
/// are dropped from the view, or they show in another party's bars.
#[test]
fn team_agents_sort_into_pets_and_allies_with_the_special_npcs_last() {
    use eden_client::session::flow::mock::MOCK_PARTY;
    use eden_ui::game::party::allies;
    const PET: u32 = 100;
    const MINION: u32 = 101;
    const ALLY: u32 = 102;
    const SPECIAL: u32 = 103;
    let mut tree = tree();
    let mut host = PartyHost::default();
    host.pump(&mut tree, mock_party(AGENT));
    let count = host.view().expect("the party").count();
    for a in [PET, MINION, ALLY] {
        host.team_display(&mut tree, a, 0, &[u32::from(MOCK_PARTY)]);
    }
    host.set_roster(
        &mut tree,
        super::RosterExtras {
            pets: [PET].into(),
            classes: [(MINION, allies::MINION), (ALLY, 0x30)].into(),
            special: vec![SPECIAL, ALLY],
            absent: std::collections::BTreeSet::default(),
        },
    );
    let view = host.view().expect("the party");
    let agents = |s: allies::Section| -> Vec<Option<u32>> {
        view.sections[s.index()].iter().map(|b| b.agent).collect()
    };
    assert_eq!(agents(allies::Section::Pets), [Some(PET)]);
    assert_eq!(
        agents(allies::Section::Allies),
        [Some(ALLY), Some(SPECIAL)],
        "the special NPC once, after the server's ally"
    );
    assert_eq!(view.count(), count, "team agents are not counted");
    let (_, observed) = host
        .party_roster(u32::from(MOCK_PARTY))
        .expect("the party's roster");
    let observed: Vec<_> = observed.iter().flatten().map(|b| b.agent).collect();
    assert_eq!(observed, [Some(PET), Some(ALLY)], "no special NPC");
}

/// The minion list's rows: the local party's minions to list 1, its spirits to
/// list 2, in the party's order; a pet and an ally get none. Fails if
/// `minion_bars` reads the party roster's sections (the ally lands in a list).
#[test]
fn minions_and_spirits_fill_the_minion_list() {
    use eden_client::session::flow::mock::MOCK_PARTY;
    use eden_ui::game::party_minions::{MINION, SPIRIT};
    const PET: u32 = 100;
    const BONE: u32 = 101;
    const ALLY: u32 = 102;
    const SPIRIT_AGENT: u32 = 103;
    const BONE_2: u32 = 104;
    let mut tree = tree();
    let mut host = PartyHost::default();
    host.pump(&mut tree, mock_party(AGENT));
    for a in [PET, BONE, ALLY, SPIRIT_AGENT, BONE_2] {
        host.team_display(&mut tree, a, 0, &[u32::from(MOCK_PARTY)]);
    }
    host.set_roster(
        &mut tree,
        super::RosterExtras {
            pets: [PET].into(),
            classes: [
                (BONE, MINION),
                (ALLY, 0x30),
                (SPIRIT_AGENT, SPIRIT),
                (BONE_2, MINION),
            ]
            .into(),
            special: Vec::new(),
            absent: std::collections::BTreeSet::default(),
        },
    );
    let [minions, spirits] = host.minion_bars();
    let agents =
        |v: &[eden_ui::game::party::BarView]| v.iter().map(|b| b.agent).collect::<Vec<_>>();
    assert_eq!(agents(&minions), [Some(BONE), Some(BONE_2)]);
    assert_eq!(agents(&spirits), [Some(SPIRIT_AGENT)]);
}

/// A team-display record for the controlled player gives it no Allies row; an
/// NPC ally beside it keeps its row. Fails without the player guard in
/// `team_agent_bars`.
#[test]
fn the_player_is_never_an_ally_row() {
    use eden_client::session::flow::mock::MOCK_PARTY;
    use eden_ui::game::party::allies;
    const ALLY: u32 = 102;
    let mut tree = tree();
    let mut host = PartyHost::default();
    host.pump(&mut tree, mock_party(AGENT));
    let me = host.controlled().expect("the controlled agent");
    for a in [me, ALLY] {
        host.team_display(&mut tree, a, 0, &[u32::from(MOCK_PARTY)]);
    }
    host.set_roster(
        &mut tree,
        super::RosterExtras {
            pets: std::collections::BTreeSet::default(),
            classes: [(ALLY, 0x30)].into(),
            special: Vec::new(),
            absent: std::collections::BTreeSet::default(),
        },
    );
    let view = host.view().expect("the party");
    let allies: Vec<Option<u32>> = view.sections[allies::Section::Allies.index()]
        .iter()
        .map(|b| b.agent)
        .collect();
    assert_eq!(allies, [Some(ALLY)]);
}

/// A player's consider-colour party size is the
/// character client's `176` value for its `177` party, not the party
/// table's count — another party's player with heroes (no table party
/// here) reads 3, so `consider_colour` gives the party colour.
/// Fails if `party_size_of` reads the table only.
#[test]
fn the_consider_party_size_is_the_character_clients() {
    use eden_client::agent_text::filter::{CharType, MissionMap, consider, consider_colour};
    use eden_link::game::{CharacterMisc, ItemMessage};
    const PLAYER: u16 = 7;
    const PLAYER_AGENT: u32 = 60;
    const PARTY: u16 = 7;
    let mut tree = tree();
    let mut host = PartyHost::default();
    host.pump(
        &mut tree,
        vec![PartyFeedItem::PlayerAgent {
            player: u32::from(PLAYER),
            agent: PLAYER_AGENT,
        }],
    );
    assert_eq!(host.party_size_of(PLAYER_AGENT), 1, "nothing known");
    host.pump_stats(
        &mut tree,
        &[
            ItemMessage::Service(CharacterMisc::PlayerParty {
                values: [PLAYER, PARTY],
            }),
            ItemMessage::Service(CharacterMisc::PartyInfo {
                party: PARTY,
                value: 3,
            }),
        ],
    );
    assert_eq!(host.party_size_of(PLAYER_AGENT), 3);
    // Party 7 is player 7's: its leader. In another's party: no mark.
    assert_eq!(host.led_party_size(PLAYER_AGENT), Some(3));
    for (party, led) in [(9, None), (PARTY, Some(3))] {
        host.pump_stats(
            &mut tree,
            &[ItemMessage::Service(CharacterMisc::PlayerParty {
                values: [PLAYER, party],
            })],
        );
        assert_eq!(host.led_party_size(PLAYER_AGENT), led);
    }
    let player = CharType {
        player: true,
        ..CharType::default()
    };
    assert_eq!(
        consider_colour(
            &player,
            MissionMap::Outpost,
            host.party_size_of(PLAYER_AGENT)
        ),
        consider::PARTY
    );
}

/// Selecting a player not in my party
/// makes the invite row's target that player and the edit's prompt their
/// name; my own agent, a non-player and no selection clear it; typed text is
/// left alone. Fails if `set_selected` lacks `follow_invite_target`.
#[test]
fn selecting_a_stranger_fills_the_invite_prompt() {
    use eden_client::ui_strings::StringService;
    use eden_ui::game::party::InviteTarget;
    const STRANGER: u32 = 99;
    const STRANGER_AGENT: u32 = 50;
    const NPC_AGENT: u32 = 51;
    let mut tree = tree();
    let mut host = PartyHost::default();
    host.pump(&mut tree, mock_party(AGENT));
    host.pump(
        &mut tree,
        vec![PartyFeedItem::PlayerAgent {
            player: STRANGER,
            agent: STRANGER_AGENT,
        }],
    );
    let mut service = StringService::unavailable();
    let name = eden_client::agent_text::names::player_name(
        &"Ann Example".encode_utf16().collect::<Vec<_>>(),
    )
    .expect("a name");
    host.name_agent(STRANGER_AGENT, &name, &mut service);
    let key = host.names.get(&STRANGER_AGENT).map(|&(_, k)| k);
    #[allow(
        clippy::items_after_statements,
        reason = "the test's window helper beside its use"
    )]
    fn window(host: &PartyHost) -> &eden_ui::game::party::PartyWindow {
        host.window.as_ref().expect("open")
    }
    host.set_selected(&mut tree, Some(STRANGER_AGENT), 0);
    assert_eq!(
        window(&host).invite_target(),
        Some(InviteTarget::Player(STRANGER))
    );
    assert_eq!(window(&host).invite_prompt(&mut tree), key);
    for none in [Some(AGENT), Some(NPC_AGENT), None] {
        host.set_selected(&mut tree, none, 0);
        assert_eq!(window(&host).invite_target(), None, "{none:?}");
        assert_eq!(window(&host).invite_prompt(&mut tree), None);
    }
}

/// A player left and another got their agent id: `+` invites the newcomer.
/// **Fails if** the agent still names the player who had it first.
#[test]
fn plus_invites_the_player_who_has_the_agent_now() {
    const NEWCOMER: u16 = 99;
    const SHARED_AGENT: u32 = 50;
    // The one who left has the lower number, then the higher one.
    for left in [98, 100] {
        let mut tree = tree();
        let mut host = PartyHost::default();
        host.pump(&mut tree, mock_party(AGENT));
        for player in [left, u32::from(NEWCOMER)] {
            host.pump(
                &mut tree,
                vec![PartyFeedItem::PlayerAgent {
                    player,
                    agent: SHARED_AGENT,
                }],
            );
        }
        let button = host.window.as_ref().expect("open").invite_button();
        host.set_selected(&mut tree, Some(SHARED_AGENT), 0);
        let _ = host.take_commands();
        assert_eq!(host.on_notify(&mut tree, Notify::Activated(button)), None);
        assert_eq!(
            host.take_commands(),
            vec![PartyCommand::InviteMember(NEWCOMER)],
            "player {left} left"
        );
        assert_eq!(host.agent_of(left), None);
    }
}

/// `+` with nothing typed invites the manual target
/// (`CtoS 160 {player}`), `+` is enabled by the target alone, and a second
/// press within 1 s sends nothing. Fails if the press takes the typed name
/// only.
#[test]
fn plus_with_nothing_typed_invites_the_selected_player_once_a_second() {
    use super::{INVITE_DEBOUNCE, InviteDebounce};
    const STRANGER: u16 = 99;
    const STRANGER_AGENT: u32 = 50;
    let mut tree = tree();
    let mut host = PartyHost::default();
    host.pump(&mut tree, mock_party(AGENT));
    host.pump(
        &mut tree,
        vec![PartyFeedItem::PlayerAgent {
            player: u32::from(STRANGER),
            agent: STRANGER_AGENT,
        }],
    );
    let button = host.window.as_ref().expect("open").invite_button();
    host.set_selected(&mut tree, None, 0);
    assert!(tree.is_enabled(button), "lit until the first selection");
    host.set_selected(&mut tree, Some(STRANGER_AGENT), 0);
    assert!(tree.is_enabled(button), "the target enables `+`");
    host.set_selected(&mut tree, None, 0);
    assert!(!tree.is_enabled(button), "no name, no target");
    host.set_selected(&mut tree, Some(STRANGER_AGENT), 0);
    let _ = host.take_commands();
    for _ in 0..2 {
        assert_eq!(host.on_notify(&mut tree, Notify::Activated(button)), None);
    }
    assert_eq!(
        host.take_commands(),
        vec![PartyCommand::InviteMember(STRANGER)],
        "one invite of the target; the second press is inside the debounce"
    );
    let mut d = InviteDebounce::default();
    let t0 = std::time::Instant::now();
    assert!(d.admit(t0));
    assert!(!d.admit(t0 + INVITE_DEBOUNCE / 2));
    assert!(d.admit(t0 + INVITE_DEBOUNCE));
}

/// The invite test's henchman arm: an
/// agent with no player whose class has the henchman flag `0x10`
/// and is not a henchman of my party is a type 1 target,
/// and `+` with nothing typed sends `CtoS 159 {agent}`. The same agent
/// without the bit (other class bits set), or once `447` put it in my party, is
/// no target and enables nothing. Fails if the henchman arm returns `None`.
#[test]
fn plus_invites_a_selected_henchman_not_in_my_party() {
    use eden_client::party::PartyUpdate;
    use eden_client::session::flow::mock::MOCK_PARTY;
    use eden_ui::game::party::InviteTarget;
    const HENCHMAN: u16 = 0x0123;
    const HENCHMAN_CLASS: u32 = 0x0000_0014;
    const NPC_CLASS: u32 = 0x0000_002c;
    let agent = u32::from(HENCHMAN);
    let mut tree = tree();
    let mut host = PartyHost::default();
    host.pump(&mut tree, mock_party(AGENT));
    let button = host.window.as_ref().expect("open").invite_button();
    host.set_selected(&mut tree, Some(agent), NPC_CLASS);
    let target = |host: &PartyHost| host.window.as_ref().expect("open").invite_target();
    assert_eq!(target(&host), None, "an NPC class without 0x10");
    assert!(!tree.is_enabled(button));
    host.set_selected(&mut tree, Some(agent), HENCHMAN_CLASS);
    assert_eq!(target(&host), Some(InviteTarget::Agent(agent)));
    assert!(tree.is_enabled(button), "the henchman enables `+`");
    let _ = host.take_commands();
    assert_eq!(host.on_notify(&mut tree, Notify::Activated(button)), None);
    assert_eq!(
        host.take_commands(),
        vec![PartyCommand::InviteHenchman(HENCHMAN)]
    );
    assert!(host.table.apply(PartyUpdate::HenchmanAdd {
        party: u32::from(MOCK_PARTY),
        agent,
        profession: 1,
        level: 20,
    }));
    host.set_selected(&mut tree, Some(agent), HENCHMAN_CLASS);
    assert_eq!(target(&host), None, "already my party's henchman");
}

/// Pref flag `0x6d` clear puts the mission
/// button in its own `PartyMission` frame (none in the window), its
/// press `CtoS 165 {1}`; set, the window carries it and there is no
/// frame. Fails if the frame never opens.
#[test]
fn the_mission_button_has_its_own_frame_unless_legacy() {
    use super::PartyFeedItem;
    use eden_ui::game::party::mission;
    let mut tree = tree();
    let mut host = PartyHost::default();
    let mut items = mock_party(AGENT);
    // A battle outpost (type 0, `READY_TYPES` bit 0): "Enter Battle".
    items.push(PartyFeedItem::Mission {
        kind: 0,
        flags: mission::FLAG_BATTLE,
    });
    host.pump(&mut tree, items);
    let frame = host
        .mission_frame
        .as_ref()
        .map(|f| f.button)
        .expect("its own frame");
    assert!(
        host.view().is_some_and(|v| v.mission.is_none()),
        "none in the window"
    );
    let _ = host.take_commands();
    assert_eq!(host.on_notify(&mut tree, Notify::Activated(frame)), None);
    assert_eq!(host.take_commands(), vec![PartyCommand::EnterMission]);
    host.set_legacy_mission(true);
    host.relayout(&mut tree);
    assert!(host.mission_frame.is_none(), "legacy: no frame");
    assert!(
        host.view().is_some_and(|v| v.mission.is_some()),
        "in the window"
    );
}

/// The mission start button by map kind, in both of its homes (its own
/// frame and the window's legacy slot): shown only to the leader in an
/// outpost instance of a map whose type can ready. A city (13) and a plain
/// outpost (10) have none; a mission outpost (6) has it for the leader and
/// not for a member; the same mission map played (an explorable instance)
/// and an explorable area (2) have none.
///
/// Fails at the played-mission row if `project_mission_frame` lacks the outpost
/// test.
#[test]
fn the_enter_mission_button_follows_the_map_kind_and_the_lead() {
    use eden_client::agent_text::filter::MissionMap;
    use eden_ui::game::party::text;
    const CITY: u32 = 13;
    const OUTPOST: u32 = 10;
    const MISSION: u32 = 6;
    const EXPLORABLE: u32 = 2;
    let rows = [
        ("city", CITY, MissionMap::Outpost, true, None),
        ("plain outpost", OUTPOST, MissionMap::Outpost, true, None),
        (
            "mission outpost, leader",
            MISSION,
            MissionMap::Outpost,
            true,
            Some(text::ENTER_MISSION),
        ),
        (
            "mission outpost, member",
            MISSION,
            MissionMap::Outpost,
            false,
            None,
        ),
        (
            "mission played",
            MISSION,
            MissionMap::Explorable,
            true,
            None,
        ),
        (
            "explorable area",
            EXPLORABLE,
            MissionMap::Explorable,
            true,
            None,
        ),
    ];
    for (name, kind, map, leader, want) in rows {
        for legacy in [false, true] {
            let mut tree = tree();
            let mut host = PartyHost::default();
            host.set_legacy_mission(legacy);
            host.set_instance_map(&mut tree, Some(map));
            let mut items = mock_party(AGENT);
            items.push(PartyFeedItem::Mission { kind, flags: 0 });
            if !leader {
                items.push(PartyFeedItem::Event(PartyEvent::Message(
                    PartyMessage::Leadership { leader: 0 },
                )));
            }
            host.pump(&mut tree, items);
            // Every map here labels the button "Enter Mission".
            let shown = if legacy {
                host.view()
                    .filter(eden_ui::game::party::PartyView::shows_mission)
                    .and_then(|v| v.mission)
            } else {
                host.mission_frame.as_ref().map(|_| text::ENTER_MISSION)
            };
            assert_eq!(shown, want, "{name}, legacy {legacy}");
        }
    }
}

/// A hero's agent without a name of its own is
/// named by its hero's name id. Fails if the hero arm is dropped.
#[test]
fn a_hero_without_its_own_name_is_named_by_its_hero() {
    use eden_client::session::flow::mock::MOCK_HEROES;
    use eden_client::ui_strings::StringKey;
    let mut tree = tree();
    let mut host = PartyHost::default();
    host.pump(&mut tree, mock_party(AGENT));
    let (agent, hero, ..) = MOCK_HEROES[0];
    host.names.remove(&agent);
    let ids: Vec<u32> = (0..64).map(|h| 0x1000 + h).collect();
    assert_eq!(
        host.name_with(agent, Some(&ids)),
        Some(StringKey::Id(0x1000 + u32::from(hero)))
    );
    assert_eq!(host.name_with(0xdead, Some(&ids)), None, "not a hero");
}

/// Leave with two heroes in the party sends the
/// client's sequence — the party leave, then one hero deactivate for
/// every hero (`0x28`), not one per hero — and on an explorable map the
/// leave alone (the hero deactivate sends only in an outpost).
/// Catches a Leave that keeps the heroes, kicks them one by one, or kicks them
/// first.
#[test]
fn leave_sends_the_party_leave_then_one_deactivate_for_every_hero() {
    use eden_client::agent_text::filter::MissionMap;
    use eden_client::session::flow::transport::ALL_HEROES;
    let mut tree = tree();
    let mut host = PartyHost::default();
    host.pump(&mut tree, mock_party(AGENT));
    assert!(host.table.heroes().count() >= 2, "the mock party's heroes");
    let leave = host.window.as_ref().expect("open").leave_button();
    let _ = host.take_commands();
    assert_eq!(host.on_notify(&mut tree, Notify::Activated(leave)), None);
    assert_eq!(
        host.take_commands(),
        vec![
            PartyCommand::Leave,
            PartyCommand::HeroDeactivate(ALL_HEROES)
        ]
    );
    assert_eq!(ALL_HEROES, 0x28);
    host.set_instance_map(&mut tree, Some(MissionMap::Explorable));
    let leave = host.window.as_ref().expect("open").leave_button();
    assert_eq!(host.on_notify(&mut tree, Notify::Activated(leave)), None);
    assert_eq!(host.take_commands(), vec![PartyCommand::Leave]);
}

/// The Search button asks once for the Party Search window and sends
/// nothing. **Fails if** the press is dropped.
#[test]
fn the_search_button_asks_for_the_party_search() {
    let mut tree = tree();
    let mut host = PartyHost::default();
    host.pump(&mut tree, mock_party(AGENT));
    let _ = host.take_commands();
    let search = host.window.as_ref().expect("open").search_button();
    assert!(!host.take_search());
    assert_eq!(host.on_notify(&mut tree, Notify::Activated(search)), None);
    assert!(host.take_search() && !host.take_search());
    assert_eq!(host.take_commands().len(), 0);
}

/// In an outpost a pressed roster bar is the member
/// selection and Kick sends the member kick per kind: one's own hero
/// `CtoS 31 {hero id}`, a henchman `168 {agent}`. Fails if the Kick action is
/// dropped.
#[test]
fn kick_sends_the_selected_member_s_removal() {
    use eden_client::party::PartyUpdate;
    use eden_client::session::flow::mock::{MOCK_HEROES, MOCK_PARTY};
    const HENCHMAN: u16 = 0x0123;
    let mut tree = tree();
    let mut host = PartyHost::default();
    host.pump(&mut tree, mock_party(AGENT));
    let kick = host.window.as_ref().expect("open").kick_button();
    let (hero_agent, hero, ..) = MOCK_HEROES[0];
    host.select_member(&mut tree, hero_agent);
    let _ = host.take_commands();
    assert_eq!(host.on_notify(&mut tree, Notify::Activated(kick)), None);
    assert_eq!(
        host.take_commands(),
        vec![PartyCommand::HeroDeactivate(u16::from(hero))]
    );
    assert!(host.table.apply(PartyUpdate::HenchmanAdd {
        party: u32::from(MOCK_PARTY),
        agent: u32::from(HENCHMAN),
        profession: 1,
        level: 20,
    }));
    host.project(&mut tree);
    host.select_member(&mut tree, u32::from(HENCHMAN));
    assert_eq!(host.on_notify(&mut tree, Notify::Activated(kick)), None);
    assert_eq!(
        host.take_commands(),
        vec![PartyCommand::RemoveHenchman(HENCHMAN)]
    );
}

/// Catches a party row saved closed (the account blob's visible bit off)
/// opening the outpost's party window hidden, or P in an outpost leaving it
/// hidden: the row gives the position only, and P there activates the open
/// window.
#[test]
fn a_party_row_saved_closed_still_shows_the_outposts_party_window() {
    use eden_client::agent_text::filter::MissionMap;
    use eden_ui::game::layout::{HAnchor, LayoutFile, VAnchor, WindowPlacement};
    let mut tree = tree();
    let mut file = LayoutFile::default();
    file.rows.insert(
        eden_ui::game::party::WINDOW_KEY,
        WindowPlacement {
            h: HAnchor::Left,
            v: VAnchor::Top,
            visible: false,
            pinned: false,
            at_default: false,
            edges: [40, 60, 300, 400],
        },
    );
    tree.apply_placements(&file);
    let mut host = PartyHost::default();
    host.set_instance_map(&mut tree, Some(MissionMap::Outpost));
    host.pump(&mut tree, mock_party(AGENT));
    let window = host
        .window
        .as_ref()
        .expect("the outpost's party window")
        .window;
    assert!(tree.visible(window), "placed from the row, shown");
    assert_eq!(tree.rect(window).map(|r| [r.x, r.y]), Some([40.0, 60.0]));
    host.toggle(&mut tree);
    assert!(
        host.window.is_some() && tree.visible(window),
        "P activates it"
    );
}

/// A map load forgets the old instance's agent records and what it said of
/// its ids (professions, party sizes, combo states), as it forgets the party
/// table: its ids are used again, and a reused agent id is not shown the old
/// agent's tags. **Fails if** `405` leaves them.
#[test]
fn a_map_load_forgets_the_old_instances_per_id_state() {
    let mut tree = tree();
    let mut host = PartyHost::default();
    host.pump(
        &mut tree,
        vec![PartyFeedItem::Professions {
            agent: 40,
            primary: 1,
            secondary: 2,
        }],
    );
    host.pump_stats(
        &mut tree,
        &[eden_link::game::ItemMessage::AgentStatus {
            agent: AGENT,
            status: 0x80,
            init: true,
        }],
    );
    assert!(host.stats.get(AGENT).is_some());
    host.combo.insert(40, 1);
    host.char_parties.party_of.insert(7, 3);
    host.char_professions.insert(40, (3, 4));
    host.pump(&mut tree, vec![PartyFeedItem::ServerTime { filetime: 0 }]);
    assert!(host.professions.is_empty());
    assert!(host.char_professions.is_empty());
    assert!(host.combo.is_empty());
    assert!(host.stats.get(AGENT).is_none());
    assert!(host.char_parties.party_of.is_empty());
}

/// A player who leaves the world (`463`), or is added out of it, has the
/// grey bar whatever their status record says, their heroes and the others
/// keep theirs, and `462` brings the bar back; party 0 is the local party.
/// `461` alone changes no bar.
///
/// Fails if `player_bar` lacks the grey, party 0 is looked up as it comes, or
/// `roster_bar`'s callers grey the heroes too.
#[test]
fn a_player_out_of_the_world_has_the_grey_bar() {
    use eden_client::session::flow::mock::MOCK_PARTY;
    use eden_link::game::{ItemMessage, MemberEvent};
    use eden_ui::game::party::BarFill;
    const OTHER: u16 = 5;
    const OTHER_AGENT: u32 = 50;
    const HERO: u16 = 51;
    let event = |m| PartyFeedItem::Event(PartyEvent::Message(m));
    let add = |flags| {
        event(PartyMessage::MemberAdd {
            party: MOCK_PARTY,
            player: OTHER,
            flags,
        })
    };
    let state = |party, event| {
        PartyFeedItem::Event(PartyEvent::Message(PartyMessage::MemberState {
            party,
            player: OTHER,
            event,
        }))
    };
    let mut tree = tree();
    let mut host = PartyHost::default();
    host.pump(&mut tree, mock_party(AGENT));
    host.pump(
        &mut tree,
        vec![
            add(1),
            PartyFeedItem::PlayerAgent {
                player: u32::from(OTHER),
                agent: OTHER_AGENT,
            },
            event(PartyMessage::HeroAdd {
                party: MOCK_PARTY,
                owner: OTHER,
                agent: HERO,
                hero: 1,
                level: 20,
            }),
        ],
    );
    // Dead: the grey bar goes before it.
    let dead = [OTHER_AGENT, u32::from(HERO), AGENT].map(|agent| ItemMessage::AgentStatus {
        agent,
        status: 0x10,
        init: true,
    });
    host.pump_stats(&mut tree, &dead);
    // Which bars are grey: mine, the other player's, their hero's.
    let grey = |host: &PartyHost| {
        let view = host.view().expect("the party");
        let row = |id: u32| {
            let row = view.players.iter().find(|p| p.player == id);
            row.expect("the row").clone()
        };
        let other = row(u32::from(OTHER));
        let me = view.players.iter().find(|p| p.me).expect("my row");
        [me.bar, other.bar, other.heroes[0]].map(|b| b.fill == BarFill::NotConnected)
    };
    assert_eq!(grey(&host), [false; 3]);
    host.pump(
        &mut tree,
        vec![state(MOCK_PARTY, MemberEvent::DisconnectSoft)],
    );
    assert_eq!(grey(&host), [false; 3], "461");
    for party in [MOCK_PARTY, 0] {
        host.pump(&mut tree, vec![state(party, MemberEvent::LeaveWorld)]);
        assert_eq!(grey(&host), [false, true, false], "463, party {party}");
        host.pump(&mut tree, vec![state(party, MemberEvent::EnterWorld)]);
        assert_eq!(grey(&host), [false; 3], "462, party {party}");
    }
    host.pump(&mut tree, vec![add(0)]);
    assert_eq!(grey(&host), [false, true, false], "added out of the world");
    // Back on another agent: the bar shows and selects the new one.
    host.pump(
        &mut tree,
        vec![
            PartyFeedItem::PlayerAgent {
                player: u32::from(OTHER),
                agent: 60,
            },
            state(MOCK_PARTY, MemberEvent::EnterWorld),
        ],
    );
    assert_eq!(grey(&host), [false; 3], "back");
    let view = host.view().expect("the party");
    let row = view.players.iter().find(|p| p.player == u32::from(OTHER));
    let bar = row.expect("the row").bar;
    assert_eq!((bar.agent, bar.fill), (Some(60), BarFill::Placeholder));
    // A map load while the player is grey: the new map's list says it anew.
    host.pump(&mut tree, vec![state(MOCK_PARTY, MemberEvent::LeaveWorld)]);
    assert_eq!(grey(&host), [false, true, false]);
    host.pump(&mut tree, vec![PartyFeedItem::ServerTime { filetime: 0 }]);
    assert!(host.view().is_none(), "the old map's party is gone");
    host.pump(&mut tree, mock_party(AGENT));
    host.pump(&mut tree, vec![add(1)]);
    let view = host.view().expect("the party");
    assert!(
        view.players
            .iter()
            .all(|p| p.bar.fill != BarFill::NotConnected)
    );
}

/// A player of another team dies, leaves and comes back resurrected: the
/// server says nothing of a full bar, so what was kept must go. One of my
/// own team keeps it (its party bar still shows it). Fails if the destroy is
/// not read (the enemy's bar stays empty).
#[test]
fn an_enemy_that_left_dead_comes_back_with_a_full_bar() {
    use eden_client::agent_stats::{AgentHealth, STATUS_DEAD};
    use eden_link::game::ItemMessage;
    const ENEMY: u32 = 60;
    const MATE: u32 = 61;
    let mut tree = tree();
    let mut host = PartyHost::default();
    host.set_other_teams([ENEMY].into());
    for agent in [ENEMY, MATE] {
        let status = |status| ItemMessage::AgentStatus {
            agent,
            status,
            init: false,
        };
        host.pump_stats(
            &mut tree,
            &[
                status(STATUS_DEAD),
                ItemMessage::AgentDestroyed { agent },
                status(0),
            ],
        );
    }
    let bar = |host: &PartyHost, agent| host.stats().get(agent).map(AgentHealth::fraction);
    assert_eq!(
        (bar(&host, ENEMY), bar(&host, MATE)),
        (Some(1.0), Some(0.0))
    );
    // `62` drops anyone's.
    host.pump_stats(&mut tree, &[ItemMessage::BlankAgent { agent: MATE }]);
    assert_eq!(bar(&host, MATE), Some(1.0));
}

/// An invitation sent to the selected player: their name and a live `+` stay in
/// the invite row, their party's row becomes the selection and Kick takes it
/// back. A new selection of them finds them invited: no target.
/// Fails if the row's target is taken anew on every party change (the target
/// goes) or the new row is not selected (Kick stays grey).
#[test]
fn an_invited_player_stays_in_the_invite_row_and_kick_takes_it_back() {
    use eden_client::session::flow::mock::MOCK_PARTY;
    use eden_ui::game::party::InviteTarget;
    const STRANGER: u16 = 99;
    const STRANGER_AGENT: u32 = 50;
    const THEIRS: u16 = MOCK_PARTY + 1;
    let event = |m| PartyFeedItem::Event(PartyEvent::Message(m));
    let mut tree = tree();
    let mut host = PartyHost::default();
    host.pump(&mut tree, mock_party(AGENT));
    host.pump(
        &mut tree,
        vec![
            PartyFeedItem::PlayerAgent {
                player: u32::from(STRANGER),
                agent: STRANGER_AGENT,
            },
            event(PartyMessage::MembershipBegin { party: THEIRS }),
            event(PartyMessage::MemberAdd {
                party: THEIRS,
                player: STRANGER,
                flags: 1,
            }),
            event(PartyMessage::MembershipEnd { party: THEIRS }),
        ],
    );
    host.set_selected(&mut tree, Some(STRANGER_AGENT), 0);
    let window = |host: &PartyHost| {
        let w = host.window.as_ref().expect("open");
        (w.invite_target(), w.invite_button(), w.kick_button())
    };
    let stranger = Some(InviteTarget::Player(u32::from(STRANGER)));
    let (target, plus, kick) = window(&host);
    assert_eq!(target, stranger);
    assert!(!tree.is_enabled(kick), "nobody to kick yet");
    host.pump(
        &mut tree,
        vec![event(PartyMessage::Invitation {
            party: THEIRS,
            event: InvitationEvent::Sent,
        })],
    );
    host.set_selected(&mut tree, Some(STRANGER_AGENT), 0);
    assert_eq!(window(&host).0, stranger, "the name stays");
    assert!(tree.is_enabled(plus));
    assert!(tree.is_enabled(kick), "their row is the selection");
    let _ = host.take_commands();
    let _ = host.on_notify(&mut tree, Notify::Activated(kick));
    assert_eq!(
        host.take_commands(),
        vec![PartyCommand::InviteCancel(THEIRS)]
    );
    host.set_selected(&mut tree, None, 0);
    host.set_selected(&mut tree, Some(STRANGER_AGENT), 0);
    assert_eq!(window(&host).0, None, "invited already");
}
