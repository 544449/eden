//! Tests for the name tags: the visibility predicate, the events, the masks, the type test, the
//! colours, the placement routines and the names. Synthetic agents only.

#![allow(clippy::float_cmp, reason = "the anchor's +2 is exact in f32")]

use super::filter::{
    CharType, LIVING_TYPE_WORD, MISSION_TEAM_FLAG, MissionMap, NameFilter, NamePrefs, Relation,
    action, char_test_type, class_flag, consider, consider_colour, game_flag, mask, nearby_mask,
    show_mask, show_names_mask, status,
};
use super::names::{NameBook, player_name, synthetic_name, wire_name};
use super::place::{anchor, fade_opacity, in_range, project};
use super::{
    CharText, HOVER_EFFECTS, NAME_EFFECTS, NameEvent, NameTags, TagState, name_flag as f,
    name_update, visibility,
};
use crate::agent_model::AgentKind;
use crate::pick::PickCamera;

/// An agent id.
const AGENT: u32 = 7;
/// A consider colour.
const GREEN: u32 = 0xFF00_FF00;

fn text() -> Option<CharText> {
    Some(CharText::character(
        synthetic_name(&AgentKind::Npc { model_file_id: 9 })?,
        GREEN,
    ))
}

fn message(event: Option<NameEvent>) -> super::NameMessage {
    match event {
        Some(NameEvent::Show(m) | NameEvent::Update(m)) => m,
        other => panic!("no message: {other:?}"),
    }
}

#[test]
fn suppressed_beats_every_arm_and_the_item_bit_blocks_only_the_transient_arm() {
    for bit in [
        f::PICKED,
        f::HIGHLIGHTED,
        f::EVALUATED_TARGET,
        f::MANUAL_TARGET,
        f::PASSES_FILTER,
    ] {
        assert!(visibility(bit).shown, "{bit:#x} shows");
        assert!(!visibility(bit).transient_only);
        assert!(
            !visibility(bit | f::SUPPRESSED).shown,
            "{bit:#x} under 0x200"
        );
        assert!(
            visibility(bit | f::NOT_OWNED_BY_PLAYER).shown,
            "0x800 leaves {bit:#x}"
        );
    }
    let arm = f::IN_RANGE | f::PASSES_TRANSIENT_FILTER;
    assert!(visibility(arm).shown && visibility(arm).transient_only);
    assert!(!visibility(f::IN_RANGE).shown, "range alone");
    assert!(
        !visibility(f::PASSES_TRANSIENT_FILTER).shown,
        "filter alone"
    );
    assert!(!visibility(arm | f::NOT_OWNED_BY_PLAYER).shown);
    assert!(!visibility(arm | f::SUPPRESSED).shown);
    assert!(!visibility(0).shown);
}

#[test]
fn hovered_beats_evaluated_beats_plain_in_state_and_layer() {
    assert_eq!(
        TagState::of(f::HIGHLIGHTED | f::EVALUATED_TARGET),
        TagState::Hovered
    );
    assert_eq!(TagState::of(f::EVALUATED_TARGET), TagState::Evaluated);
    assert_eq!(TagState::of(f::MANUAL_TARGET), TagState::Plain);
    assert_eq!(
        [TagState::Plain, TagState::Evaluated, TagState::Hovered].map(TagState::layer),
        [-8, -7, -6]
    );
}

#[test]
fn name_update_shows_updates_hides_and_stays_quiet_when_nothing_changed() {
    let show = name_update(AGENT, 0, f::HIGHLIGHTED, false, text);
    assert!(matches!(show, Some(NameEvent::Show(_))), "{show:?}");
    let hovered = message(show);
    assert_eq!(hovered.state, TagState::Hovered);
    assert_eq!(hovered.effects, NAME_EFFECTS | HOVER_EFFECTS);
    assert!(hovered.backing && hovered.clickable);
    assert_eq!(hovered.colour, GREEN);
    // Hovered → evaluated: still shown, the state changed.
    let update = name_update(AGENT, f::HIGHLIGHTED, f::EVALUATED_TARGET, false, text);
    assert!(matches!(update, Some(NameEvent::Update(_))), "{update:?}");
    assert_eq!(message(update).effects, NAME_EFFECTS);
    // Nothing that counts changed: no message, and the text is not asked.
    let quiet = name_update(
        AGENT,
        f::EVALUATED_TARGET,
        f::EVALUATED_TARGET | f::MANUAL_TARGET,
        false,
        || panic!("asked for the text"),
    );
    assert_eq!(quiet, None);
    assert!(
        matches!(
            name_update(AGENT, f::EVALUATED_TARGET, f::EVALUATED_TARGET, true, text),
            Some(NameEvent::Update(_))
        ),
        "forced"
    );
    assert_eq!(
        name_update(AGENT, f::EVALUATED_TARGET, 0, false, text),
        Some(NameEvent::Hide(AGENT))
    );
    assert_eq!(
        name_update(AGENT, 0, f::HIGHLIGHTED, false, || None),
        None,
        "no name"
    );
}

#[test]
fn a_transient_only_tag_takes_no_click_and_is_translucent_unless_it_is_the_target() {
    let arm = f::IN_RANGE | f::PASSES_TRANSIENT_FILTER;
    let nearby = message(name_update(AGENT, 0, arm, false, text));
    assert!(!nearby.backing && !nearby.clickable);
    assert_eq!(nearby.colour, 0xC000_FF00);
    assert_eq!(nearby.state, TagState::Plain);
    // Becoming the target leaves the transient arm (0x80 is an always bit).
    let target = message(name_update(
        AGENT,
        arm,
        arm | f::EVALUATED_TARGET,
        false,
        text,
    ));
    assert!(target.clickable && target.backing);
    assert_eq!(target.colour, GREEN);
}

#[test]
fn a_state_change_under_the_ui_hide_still_sends_an_update() {
    // Only "nothing changed" is quiet: hidden to hidden with a new state still sends an update
    // (the UI has no tag for it).
    let event = name_update(
        AGENT,
        f::SUPPRESSED,
        f::SUPPRESSED | f::HIGHLIGHTED,
        false,
        text,
    );
    assert!(matches!(event, Some(NameEvent::Update(_))), "{event:?}");
}

#[test]
fn the_tracker_diffs_each_word_and_hides_tags_of_agents_that_left() {
    let mut tags = NameTags::default();
    assert!(matches!(
        tags.set(1, f::HIGHLIGHTED, text),
        Some(NameEvent::Show(_))
    ));
    assert_eq!(tags.set(1, f::HIGHLIGHTED, text), None);
    assert_eq!(tags.set(2, f::IN_RANGE, text), None, "not visible");
    assert_eq!(tags.word(2), f::IN_RANGE);
    assert_eq!(
        tags.retain(|_| false),
        vec![NameEvent::Hide(1)],
        "only the shown one"
    );
    assert_eq!(tags.word(1), 0);
}

/// A tag that turns visible before its agent has a name sends nothing, and
/// shows on the first frame the name is known under the same word.
#[test]
fn a_tag_shown_before_its_name_arrives_shows_once_named() {
    let mut tags = NameTags::default();
    assert_eq!(tags.set(1, f::HIGHLIGHTED, || None), None, "no name yet");
    assert!(matches!(
        tags.set(1, f::HIGHLIGHTED, text),
        Some(NameEvent::Show(_))
    ));
}

#[test]
fn the_show_names_masks_follow_the_flags_the_map_and_observing() {
    use MissionMap::{Explorable, Loading, Outpost};
    let both = game_flag::ALLY_NAMES | game_flag::FOE_NAMES;
    let rows = [
        (0, Explorable, false, 0),
        (game_flag::FOE_NAMES, Explorable, false, 0x0000_2008),
        (game_flag::FOE_NAMES, Outpost, false, 0x0200_0001),
        (game_flag::FOE_NAMES, Loading, true, 0x0200_0001),
        (game_flag::ALLY_NAMES, Explorable, false, 0x0A00_0693),
        (game_flag::ALLY_NAMES, Explorable, true, 0x0800_0693),
        (game_flag::ALLY_NAMES, Outpost, true, 0x0000_06A0),
        (both, Explorable, false, 0x0A00_269B),
        (both, Outpost, false, 0x0200_06A1),
    ];
    for (flags, map, observer, want) in rows {
        assert_eq!(
            show_names_mask(flags, map, observer),
            want,
            "{flags:#x} {map:?} {observer}"
        );
    }
}

#[test]
fn the_nearby_mask_widens_only_on_a_team_coloured_explorable_map_with_the_pref() {
    let on = NamePrefs::default();
    let off = NamePrefs {
        nearby_pvp: false,
        ..on
    };
    assert!(on.nearby_pvp, "the account defaults set 0x3b");
    assert_eq!(
        nearby_mask(&on, MissionMap::Explorable, MISSION_TEAM_FLAG, false),
        0x0A00_249F
    );
    assert_eq!(
        nearby_mask(&on, MissionMap::Explorable, MISSION_TEAM_FLAG, true),
        0x0800_249F
    );
    assert_eq!(
        nearby_mask(&on, MissionMap::Explorable, 0, false),
        show_mask::NEARBY
    );
    assert_eq!(
        nearby_mask(&on, MissionMap::Outpost, MISSION_TEAM_FLAG, false),
        0x404
    );
    assert_eq!(
        nearby_mask(&off, MissionMap::Explorable, MISSION_TEAM_FLAG, false),
        0x404
    );
}

#[test]
fn holding_alt_or_control_flips_its_pref_and_releasing_restores_it() {
    let mut filter = NameFilter::new(NamePrefs::default());
    assert_eq!(filter.game_flags(), 0, "both prefs off by default");
    assert!(filter.key(action::SHOW_OTHERS, true));
    assert_eq!(filter.game_flags(), game_flag::ALLY_NAMES);
    assert!(filter.key(action::SHOW_TARGETS, true));
    assert_eq!(
        filter.game_flags(),
        game_flag::ALLY_NAMES | game_flag::FOE_NAMES
    );
    assert!(filter.key(action::SHOW_OTHERS, false));
    assert_eq!(filter.game_flags(), game_flag::FOE_NAMES);
    assert!(!filter.key(0x87, true), "another action");
    filter.release_all();
    assert_eq!(filter.game_flags(), 0);
    // With "always show ally names" on, Alt hides them while held.
    let mut always = NameFilter::new(NamePrefs {
        ally_names: true,
        ..NamePrefs::default()
    });
    assert_eq!(always.game_flags(), game_flag::ALLY_NAMES);
    always.key(action::SHOW_OTHERS, true);
    assert_eq!(always.game_flags(), 0);
    always.key(action::SHOW_OTHERS, false);
    assert_eq!(always.game_flags(), game_flag::ALLY_NAMES);
}

fn living(relation: Option<Relation>) -> CharType {
    CharType {
        type_word: LIVING_TYPE_WORD,
        relation,
        ..CharType::default()
    }
}

#[test]
fn test_type_needs_the_relation_bit_unless_a_shortcut_admits_the_character() {
    let allies = show_mask::ALLIES_EXPLORABLE;
    let foes = show_mask::FOES_EXPLORABLE;
    assert!(char_test_type(allies, &living(Some(Relation::Npc))));
    assert!(char_test_type(allies, &living(Some(Relation::Ally))));
    assert!(!char_test_type(allies, &living(Some(Relation::Enemy))));
    assert!(char_test_type(foes, &living(Some(Relation::Enemy))));
    assert!(!char_test_type(foes, &living(Some(Relation::Npc))));
    assert!(
        !char_test_type(allies, &living(None)),
        "Eden today: no relation"
    );
    // `mask & 4` with a quest NPC: the default nearby mask.
    let quest = CharType {
        status: status::QUEST,
        ..living(None)
    };
    assert!(char_test_type(show_mask::NEARBY, &quest));
    assert!(!char_test_type(
        show_mask::NEARBY,
        &living(Some(Relation::Npc))
    ));
    let player = CharType {
        player: true,
        ..living(None)
    };
    assert!(char_test_type(mask::PLAYER, &player));
    let classed = CharType {
        class_flags: class_flag::MASK_20,
        ..living(None)
    };
    assert!(char_test_type(mask::CLASS, &classed));
    let never = CharType {
        class_flags: class_flag::NEVER,
        ..living(Some(Relation::Npc))
    };
    assert!(!char_test_type(allies, &never));
}

#[test]
fn test_type_skips_by_relation_alive_or_dead_and_the_observed_bit() {
    let npc = living(Some(Relation::Npc));
    // `0x40000 << 5` skips a living relation-6 character.
    assert!(!char_test_type(0x80 | (mask::SKIP_LIVING_BASE << 5), &npc));
    assert!(char_test_type(0x80 | (mask::SKIP_LIVING_BASE << 4), &npc));
    let dead = CharType {
        status: status::DEAD,
        ..npc
    };
    assert!(
        !char_test_type(0x80, &dead),
        "the class does not stay selectable dead"
    );
    let corpse = CharType {
        class_flags: class_flag::DEAD_SELECTABLE,
        ..dead
    };
    assert!(char_test_type(0x80, &corpse));
    assert!(!char_test_type(0x80 | (mask::SKIP_DEAD_BASE << 5), &corpse));
    let marked = CharType {
        state_word: 0x4,
        ..corpse
    };
    assert!(!char_test_type(0x80 | mask::SKIP_DEAD_STATE, &marked));
    let observed = CharType {
        status: status::OBSERVED,
        ..npc
    };
    assert!(
        !char_test_type(show_mask::ALLIES_EXPLORABLE, &observed),
        "0x2000000"
    );
    assert!(char_test_type(
        show_mask::ALLIES_EXPLORABLE_OBSERVER,
        &observed
    ));
}

/// On a team map (explorable, mission flag
/// `0x40000`) a tag is in its team's text colour, dimmed when dead; a non-team
/// enemy is grey with two teams; a non-team NPC keeps its colour; off a team
/// map nothing changes. **Fails if** the team arm is missing (every case keeps
/// `base`).
#[test]
fn a_team_maps_tags_take_the_team_colour() {
    use super::filter::team_consider;
    use crate::observer::team_text_colour;
    use MissionMap::Explorable;
    const RED_TEAM: u8 = 2;
    let enemy = living(Some(Relation::Enemy));
    let base = consider_colour(&enemy, Explorable, 1);
    let team = |c: &CharType, t, flags| team_consider(base, c, t, Explorable, flags, 2);
    let colour = team_text_colour(u32::from(RED_TEAM)).expect("team 2");
    assert_eq!(team(&enemy, RED_TEAM, MISSION_TEAM_FLAG), colour);
    let dead = CharType {
        status: status::DEAD,
        ..enemy
    };
    let [b, g, r, a] = colour.to_le_bytes();
    let dim = |v: u8| {
        u8::try_from(
            u32::from(v)
                .saturating_mul(0xC0)
                .checked_shr(8)
                .unwrap_or(0),
        )
        .expect("a byte")
    };
    assert_eq!(
        team(&dead, RED_TEAM, MISSION_TEAM_FLAG),
        u32::from_le_bytes([dim(b), dim(g), dim(r), a])
    );
    assert_eq!(
        team(&enemy, 0, MISSION_TEAM_FLAG),
        consider::GREY,
        "no team"
    );
    let npc = living(Some(Relation::Npc));
    let npc_base = consider_colour(&npc, Explorable, 1);
    assert_eq!(
        team_consider(npc_base, &npc, 0, Explorable, MISSION_TEAM_FLAG, 2),
        npc_base
    );
    assert_eq!(team(&enemy, RED_TEAM, 0), base, "not a team map");
}

#[test]
fn the_consider_colour_follows_death_relation_and_an_outposts_players() {
    use MissionMap::{Explorable, Outpost};
    assert_eq!(
        consider_colour(&living(Some(Relation::Enemy)), Explorable, 1),
        consider::ENEMY
    );
    assert_eq!(
        consider_colour(&living(Some(Relation::Npc)), Explorable, 1),
        consider::NPC
    );
    assert_eq!(
        consider_colour(&living(None), Explorable, 1),
        consider::FRIENDLY
    );
    let dead = CharType {
        status: status::DEAD,
        ..living(Some(Relation::Enemy))
    };
    assert_eq!(consider_colour(&dead, Explorable, 1), consider::GREY);
    let player = CharType {
        player: true,
        ..living(None)
    };
    assert_eq!(consider_colour(&player, Outpost, 1), consider::ALONE);
    assert_eq!(consider_colour(&player, Outpost, 2), consider::PARTY);
    assert_eq!(consider_colour(&player, Explorable, 2), consider::FRIENDLY);
    let own = CharType {
        status: status::OWN,
        ..player
    };
    assert_eq!(consider_colour(&own, Outpost, 4), consider::OWN);
}

/// A gadget's tag is yellow whatever its consider colour; a character keeps its consider
/// colour.
#[test]
fn a_gadget_tag_is_yellow() {
    use super::filter::{GADGET_TAG_COLOUR, tag_colour};
    assert_eq!(GADGET_TAG_COLOUR, 0xFFFF_FF00);
    assert_eq!(tag_colour(true, consider::NPC), GADGET_TAG_COLOUR);
    assert_eq!(tag_colour(false, consider::NPC), consider::NPC);
}

/// An item free to the viewer (no owner, an invalid owner, or the viewpoint agent) is named
/// with its colour template (`0xff`) and an unapplied colour `0`;
/// one reserved for another agent `0xfe` in grey. Flag 1: a transient-only
/// item tag keeps its backing and clicks, and its colour has no `0xC0` form.
#[test]
fn an_item_tag_is_coloured_by_its_name_or_grey_when_reserved_for_another() {
    use super::filter::{item_reserved_for_other, item_tag};
    assert!(!item_reserved_for_other(0, true, Some(3)), "no owner");
    assert!(
        !item_reserved_for_other(3, true, Some(3)),
        "the viewpoint's"
    );
    assert!(!item_reserved_for_other(4, false, Some(3)), "invalid owner");
    assert!(item_reserved_for_other(4, true, Some(3)));
    assert!(item_reserved_for_other(4, true, None), "no viewpoint");
    assert_eq!(item_tag::of(false), (0xff, 0));
    assert_eq!(item_tag::of(true), (0xfe, 0xFF80_8080));
    let name = || synthetic_name(&AgentKind::Npc { model_file_id: 9 });
    let arm = f::IN_RANGE | f::PASSES_TRANSIENT_FILTER;
    for reserved in [false, true] {
        let item = || Some(CharText::item(name()?, reserved));
        let m = message(name_update(AGENT, 0, arm, false, item));
        assert!(m.backing && m.clickable, "flag 1 on the transient arm");
        assert_eq!(m.colour, item_tag::of(reserved).1, "no 0xC0 form");
    }
    // A character's flag is 0: the transient arm drops the backing.
    let m = message(name_update(AGENT, 0, arm, false, text));
    assert!(!m.backing && !m.clickable);
    assert_eq!(m.colour, 0xC000_FF00);
}

#[test]
fn in_range_is_strictly_inside_1500_and_nan_is_out() {
    let origin = [0.0, 0.0, 0.0];
    assert!(in_range([1499.99, 0.0, 0.0], origin));
    assert!(!in_range([1500.0, 0.0, 0.0], origin), "strict <");
    assert!(in_range([0.0, 0.0, -1499.0], origin), "3-D");
    assert!(!in_range([f32::NAN, 0.0, 0.0], origin));
}

/// The distance sums `(dx² + dy²) + dz²`, each step rounded to `f32`; the other grouping moves
/// the last bit. The witness sums to exactly `1500²` (out of range;
/// `(dx² + dz²) + dy²` gives `2249999.75`, in), and a fade case whose opacity
/// differs by one ulp between the groupings.
#[test]
fn the_distance_groups_the_squares_as_the_client_does() {
    let origin = [0.0, 0.0, 0.0];
    let witness = [-186.337_22, -12.563_276, 1_488.328_1];
    assert_eq!(super::place::dist_sq(witness, origin), 2_250_000.0);
    assert!(!in_range(witness, origin), "rounding witness");
    let far = [1_687.889_9, 282.271_6, 711.471_8];
    assert_eq!(super::place::dist_sq(origin, far), 3_434_841.5);
    assert_eq!(
        fade_opacity(origin, far, false).to_bits(),
        0.863_040_2_f32.to_bits(),
        "(dx² + dz²) + dy² = 3434841.75 gives 0.86304015"
    );
}

#[test]
fn the_fade_runs_from_1000_to_3000_and_a_nan_distance_is_fully_faded() {
    let eye = [0.0, 0.0, 0.0];
    assert!((fade_opacity(eye, [999.0, 0.0, 0.0], false) - 1.0).abs() < 1e-6);
    assert!((fade_opacity(eye, [3000.0, 0.0, 0.0], false) - 0.55).abs() < 1e-6);
    assert!((fade_opacity(eye, [9000.0, 0.0, 0.0], false) - 0.55).abs() < 1e-6);
    // d² = 5e6: v = 0.5, 0.775.
    let mid = fade_opacity(eye, [5e6_f32.sqrt(), 0.0, 0.0], false);
    assert!((mid - 0.775).abs() < 1e-4, "{mid}");
    // A NaN is taken as 1.
    assert!((fade_opacity(eye, [f32::NAN, 0.0, 0.0], false) - 0.55).abs() < 1e-6);
    assert!(
        (fade_opacity(eye, [9000.0, 0.0, 0.0], true) - 1.0).abs() < 1e-6,
        "pref 0x3c"
    );
}

/// Eye 100 units up at the origin, looking along `+y`.
fn camera() -> PickCamera {
    PickCamera {
        eye: [0.0, 0.0, -100.0],
        target: [0.0, 100.0, -100.0],
        up: [0.0, 0.0, -1.0],
        fov_y_radians: 1.0,
        aspect: 1.0,
        far: 48_000.0,
    }
}

#[test]
fn the_anchor_is_two_units_below_the_feet_and_projects_through_the_pick_camera() {
    assert_eq!(anchor([1.0, 2.0, -50.0]), [1.0, 2.0, -48.0]);
    // Feet 2 above the eye's height: the anchor is level with the eye.
    let ahead = project(&camera(), [0.0, 500.0, -102.0]).expect("ahead");
    assert!(ahead[0].abs() < 1e-6 && ahead[1].abs() < 1e-6, "{ahead:?}");
    // At the eye's height the anchor drops below the centre (−y).
    let feet = project(&camera(), [0.0, 500.0, -100.0]).expect("ahead");
    assert!(feet[1] < 0.0, "{feet:?}");
    // To the right in the picture is +x.
    let right = project(&camera(), [100.0, 500.0, -102.0]).expect("ahead");
    assert!(right[0] > 0.0, "{right:?}");
    assert_eq!(project(&camera(), [0.0, -500.0, -102.0]), None, "behind");
    assert_eq!(
        project(&camera(), [10_000.0, 100.0, -102.0]),
        None,
        "off screen"
    );
    assert_eq!(
        project(&camera(), [f32::NAN, 500.0, -102.0]),
        None,
        "NaN: w is NaN"
    );
}

#[test]
fn a_player_name_is_the_class_template_with_a_literal_and_a_wire_name_is_validated() {
    let name: Vec<u16> = "Ab".encode_utf16().collect();
    let coded = player_name(&name).expect("valid");
    let mut want = eden_text::encode_u32(0xaa9);
    want.extend([0x107, 0x41, 0x62, 0x1, 0x0]);
    assert_eq!(coded.units(), want.as_slice());
    assert_eq!(wire_name(&[]), None, "empty");
    let npc = wire_name(&[0x8101, 0x0100]).expect("valid");
    assert_eq!(npc.units().last(), Some(&0), "terminated");
    let synthetic = synthetic_name(&AgentKind::Npc {
        model_file_id: 270_415,
    })
    .expect("valid");
    assert_eq!(synthetic.units()[0], 0x108, "the literal wrapper");
}

/// The agent's coded name: own name, then a hero's encoded name id,
/// then the class's.
#[test]
fn a_hero_is_named_after_its_own_name_and_before_its_class() {
    use super::names::hero_name;
    let mut book = NameBook::default();
    let class = wire_name(&[0x8101, 0x0100]);
    book.set_class(0x2000_0001, class.clone());
    let hero = hero_name(0x1234).expect("valid");
    assert_eq!(hero.units().last(), Some(&0), "terminated");
    book.set_heroes([(AGENT, hero.clone())]);
    assert_eq!(book.coded_name(AGENT, 0x2000_0001), Some(hero));
    assert_eq!(book.coded_name(8, 0x2000_0001), class, "not a hero");
    let own = wire_name(&[0x8102, 0x0200]);
    book.set_unique(AGENT, own.clone());
    assert_eq!(book.coded_name(AGENT, 0x2000_0001), own);
    book.clear_unique();
    book.set_heroes([]);
    assert_eq!(book.coded_name(AGENT, 0x2000_0001), class, "the hero left");
}

#[test]
fn the_book_prefers_the_agents_own_name_and_never_prints_one() {
    let mut book = NameBook::default();
    let own = wire_name(&[0x8102, 0x0200]);
    let class = wire_name(&[0x8101, 0x0100]);
    book.set_class(0x2000_0001, class.clone());
    assert_eq!(book.coded_name(AGENT, 0x2000_0001), class);
    book.set_unique(AGENT, own.clone());
    assert_eq!(book.coded_name(AGENT, 0x2000_0001), own);
    assert_eq!(
        book.coded_name(8, 0x2000_0001),
        class,
        "another agent of the class"
    );
    book.clear_unique();
    assert_eq!(book.coded_name(AGENT, 0x2000_0001), class);
    book.set_class(0x2000_0001, None);
    assert_eq!(book.coded_name(AGENT, 0x2000_0001), None);
    assert_eq!(
        format!("{book:?}"),
        "NameBook { class: 0, unique: 0, heroes: 0, gadget_class: 0 }"
    );
}

/// Guild tags: plain in an explorable; in an outpost the own guild's template, a rank-2 ally's,
/// else plain; the tag a literal `%str2%` after the name's segment.
#[test]
fn a_players_guild_tag_picks_its_template_by_relation() {
    use super::names::{guild_tag as g, guild_tagged, guild_template};
    assert_eq!(guild_template(false, true, Some(2)), g::PLAIN);
    assert_eq!(guild_template(true, true, None), g::OWN);
    assert_eq!(guild_template(true, false, Some(2)), g::ALLY);
    assert_eq!(guild_template(true, false, Some(1)), g::PLAIN);
    assert_eq!(guild_template(true, false, None), g::PLAIN);
    let name = player_name(&[0x41]).expect("a name");
    let tagged = guild_tagged(g::ALLY, &name, &[0x54, 0x47]).expect("valid");
    let units = tagged.units();
    let tag_at = units.iter().position(|&u| u == 0x108).expect("the literal");
    assert_eq!(&units[tag_at + 1..tag_at + 3], &[0x54, 0x47]);
}

/// Template `0xcca7`: the first name in `%str1%`, the second in `%str2%`, each closed, then the
/// end.
#[test]
fn two_names_fill_str1_and_str2() {
    use super::names::naming_two;
    let a = player_name(&[0x41]).expect("a name");
    let b = player_name(&[0x42]).expect("a name");
    let units = naming_two(0xcca7, &a, &b).expect("valid").units().to_vec();
    let str1 = units.iter().position(|&u| u == 0x10A).expect("%str1%");
    let str2 = units.iter().position(|&u| u == 0x10B).expect("%str2%");
    assert!(str1 < str2);
    assert!(units[str1..str2].contains(&0x41));
    assert!(units[str2..].contains(&0x42));
    assert_eq!(units.last(), Some(&0));
}

/// A forced set re-sends a shown tag whose word did
/// not change (a colour pick changed), and nothing for a hidden one or
/// unforced. Catches a pick change that never reaches the shown tags, or a
/// re-send every frame.
#[test]
fn a_forced_set_resends_only_a_shown_tag() {
    let mut tags = NameTags::default();
    let shown = f::PASSES_FILTER;
    assert!(matches!(
        tags.set(AGENT, shown, text),
        Some(NameEvent::Show(_))
    ));
    assert_eq!(tags.set_forced(AGENT, shown, false, text), None);
    assert!(matches!(
        tags.set_forced(AGENT, shown, true, text),
        Some(NameEvent::Update(_))
    ));
    assert!(tags.set(8, 0, text).is_none());
    assert_eq!(tags.set_forced(8, 0, true, text), None, "hidden");
}

/// A tag gaining the focus is the hover once, held while it keeps it; a move to another tag
/// hovers that one; leaving releases the pick and hovers nothing new. Catches the hover
/// repeated every frame (it would undo a pin), lost on a tag-to-tag move, or the pick left
/// blocked.
#[test]
fn a_tag_focus_hovers_its_agent_once_and_holds_the_pick() {
    let mut tag = super::TagHover::default();
    assert_eq!(tag.frame(None), None);
    assert!(!tag.held());
    assert_eq!(tag.frame(Some(7)), Some(7));
    assert!(tag.held());
    assert_eq!(tag.frame(Some(7)), None, "once");
    assert!(tag.held());
    assert_eq!(tag.frame(Some(9)), Some(9), "another tag");
    assert_eq!(tag.frame(None), None, "leaving sets no hover");
    assert!(!tag.held(), "the pick runs again");
}

/// The gamepad's `0x130`: the first press (bit was clear) leaves the names to the prefs; the
/// second (bit was set) turns both on; a focus loss keeps the bit. Fails when the two are
/// swapped: the first press shows every name.
#[test]
fn the_pad_names_toggle_alternates_prefs_and_all() {
    let mut filter = NameFilter::new(NamePrefs::default());
    filter.toggle_all();
    assert_eq!(
        filter.game_flags() & (game_flag::ALLY_NAMES | game_flag::FOE_NAMES),
        0
    );
    filter.toggle_all();
    assert_eq!(
        filter.game_flags() & (game_flag::ALLY_NAMES | game_flag::FOE_NAMES),
        game_flag::ALLY_NAMES | game_flag::FOE_NAMES
    );
    filter.toggle_all();
    filter.release_all();
    assert_ne!(filter.game_flags() & game_flag::ALL_NAMES_TOGGLE, 0);
}
