//! The enemy skill indicator's tests.

use super::*;
use crate::skillbar::SkillRow;

/// Every skill activates in 1.0 s.
struct Rows;

impl SkillRows for Rows {
    fn row(&self, _: SkillId) -> Option<SkillRow> {
        Some(SkillRow {
            activation: 1.0,
            ..SkillRow::default()
        })
    }

    fn icon_file(&self, _: SkillId, _: bool, _: bool) -> Option<u32> {
        None
    }
}

const A: u32 = 7;
const S: u32 = 42;

fn float(f: f32) -> u32 {
    f.to_bits()
}

#[test]
fn the_override_reaches_the_next_spell_warmup_only() {
    let mut feed = CastFeed::default();
    feed.notify(notify::SPELL_OVERRIDE_TIME, A, float(2.0), true);
    feed.notify(notify::SPELL_WARMUP, A, S, false);
    let out = feed.advance(0.0, &Rows);
    assert_eq!(
        out,
        [SkillUsage::Warmup {
            agent: A,
            skill: SkillId(S),
            duration: 2.0
        }]
    );
    feed.notify(notify::SPELL_FIZZLE, A, 0, false);
    feed.notify(notify::SPELL_WARMUP, A, S, false);
    let out = feed.advance(0.1, &Rows);
    assert!(
        matches!(out[1], SkillUsage::Warmup { duration, .. } if (duration - 1.0).abs() < f32::EPSILON)
    );
}

#[test]
fn a_fizzle_resets_the_slot() {
    let mut feed = CastFeed::default();
    feed.notify(notify::SPELL_OVERRIDE_TIME, A, float(2.0), true);
    feed.notify(notify::SPELL_FIZZLE, A, 0, false);
    feed.notify(notify::SPELL_WARMUP, A, S, false);
    let out = feed.advance(0.0, &Rows);
    assert!(
        matches!(out.last(), Some(SkillUsage::Warmup { duration, .. }) if (*duration - 1.0).abs() < f32::EPSILON)
    );
}

#[test]
fn a_cancel_raises_nothing_and_the_fizzle_interrupts() {
    let mut feed = CastFeed::default();
    feed.notify(notify::SPELL_WARMUP, A, S, false);
    let _ = feed.advance(0.0, &Rows);
    feed.notify(notify::SPELL_CANCEL, A, 0, false);
    assert_eq!(feed.advance(0.2, &Rows), []);
    assert_eq!(feed.current(A), Some(SkillId(S)));
    feed.notify(notify::SPELL_FIZZLE, A, 0, false);
    assert_eq!(
        feed.advance(0.3, &Rows),
        [SkillUsage::Interrupted {
            agent: A,
            skill: SkillId(S)
        }]
    );
}

#[test]
fn executed_shows_at_the_later_of_the_cast_end_and_the_execute() {
    let mut feed = CastFeed::default();
    feed.notify(notify::SPELL_OVERRIDE_TIME, A, float(2.0), true);
    feed.notify(notify::SPELL_WARMUP, A, S, false);
    let _ = feed.advance(0.0, &Rows);
    feed.notify(notify::SPELL_EXECUTE, A, 0, false);
    assert!(feed.advance(0.5, &Rows).is_empty(), "parked on the trigger");
    let out = feed.advance(2.0, &Rows);
    assert_eq!(
        out,
        [SkillUsage::Executed {
            agent: A,
            skill: SkillId(S)
        }]
    );
    // A late execute fires at once.
    feed.notify(notify::SPELL_WARMUP, A, S, false);
    let _ = feed.advance(2.0, &Rows);
    assert_eq!(feed.advance(3.5, &Rows), []);
    feed.notify(notify::SPELL_EXECUTE, A, 0, false);
    assert_eq!(feed.advance(4.0, &Rows).len(), 1);
}

/// A cast-time override that is no time a cast can take (infinite, or far
/// past any cast) arms no execute trigger: the execute fires when it comes
/// instead of parking the agent's queue.
#[test]
fn an_unreachable_override_does_not_park_the_execute() {
    for bad in [f32::INFINITY, 1.0e30] {
        let mut feed = CastFeed::default();
        feed.notify(notify::SPELL_OVERRIDE_TIME, A, float(bad), true);
        feed.notify(notify::SPELL_WARMUP, A, S, false);
        let _ = feed.advance(0.0, &Rows);
        feed.notify(notify::SPELL_EXECUTE, A, 0, false);
        assert_eq!(
            feed.advance(0.5, &Rows),
            [SkillUsage::Executed {
                agent: A,
                skill: SkillId(S)
            }],
            "{bad}"
        );
    }
}

#[test]
fn rows_take_the_clients_skins_and_ranges() {
    let mut m = SkillMonitors {
        shown: Some(A),
        ..SkillMonitors::default()
    };
    let w = |duration| SkillUsage::Warmup {
        agent: A,
        skill: SkillId(S),
        duration,
    };
    m.apply(w(1.234), 0.0);
    let row = m.shown_rows(0.0)[0];
    assert_eq!(
        (row.skin, row.range_ms, row.rate),
        (EntrySkin::Casting, 1234, FILL_RATE)
    );
    m.apply(
        SkillUsage::Executed {
            agent: A,
            skill: SkillId(S),
        },
        0.5,
    );
    // The key advanced: a later fizzle leaves the orange row.
    m.apply(
        SkillUsage::Interrupted {
            agent: A,
            skill: SkillId(S),
        },
        0.6,
    );
    assert_eq!(m.shown_rows(0.6)[0].skin, EntrySkin::Executed);
    m.apply(
        SkillUsage::Used {
            agent: A,
            skill: SkillId(S),
        },
        0.7,
    );
    let used = m.shown_rows(0.7)[1];
    assert_eq!((used.range_ms, used.fraction(0.7)), (1, 1.0));
}

#[test]
fn completion_ends_the_current_key_not_a_skill_match() {
    let mut m = SkillMonitors {
        shown: Some(A),
        ..SkillMonitors::default()
    };
    for _ in 0..2 {
        m.apply(
            SkillUsage::Warmup {
                agent: A,
                skill: SkillId(S),
                duration: 1.0,
            },
            0.0,
        );
    }
    m.apply(
        SkillUsage::Executed {
            agent: A,
            skill: SkillId::NONE,
        },
        0.1,
    );
    assert!(
        m.shown_rows(0.1)
            .iter()
            .all(|r| r.skin == EntrySkin::Casting)
    );
    m.apply(
        SkillUsage::Interrupted {
            agent: A,
            skill: SkillId(S),
        },
        0.5,
    );
    let rows = m.shown_rows(0.5);
    assert_eq!(
        rows[0].skin,
        EntrySkin::Casting,
        "the first row stays green"
    );
    assert_eq!(rows[1].skin, EntrySkin::Interrupted);
    assert!((rows[1].fraction(9.0) - 0.5).abs() < 1e-3, "frozen");
}

#[test]
fn an_unshown_agents_history_appears_on_selection() {
    let mut m = SkillMonitors::default();
    m.apply(
        SkillUsage::Warmup {
            agent: A,
            skill: SkillId(S),
            duration: 1.0,
        },
        0.0,
    );
    assert_eq!(m.shown_rows(0.1), []);
    m.shown = Some(A);
    assert_eq!(m.shown_rows(0.2).len(), 1);
    assert!(m.shown_rows(7.5).is_empty(), "1 + 5 s, then a 1 s fade");
}

/// **A ROW PRESS IS THE PARTY ALERT, NOT A TARGET**: with the alert-allowed
/// test it names the shown agent and the row's skill for `CtoS 36`; without,
/// nothing. Catches the press selecting the caster, or sending with no alert
/// hold.
#[test]
fn a_row_press_alerts_the_shown_agents_skill_only_with_the_alert_hold() {
    let mut m = SkillMonitors::default();
    assert_eq!(m.row_pressed(SkillId(S), true), None, "no monitor shown");
    m.shown = Some(A);
    assert_eq!(m.row_pressed(SkillId(S), false), None, "no alert hold");
    assert_eq!(m.row_pressed(SkillId(S), true), Some((A, SkillId(S))));
}

/// **AN AUTO-ATTACK SWINGS ONCE `53` GAVE ITS INTERVAL**: no view before
/// it (the client refuses it); `0x13` latches the next warmup's dual strike
/// (`d ×1.25`) and clears; the execute (`0x01`) waits for the hit at 40 % /
/// 50 % of `d`; `0x03` raises the fizzle view. Catches the latch kept for the
/// following warmup, the execute not parked, the interval and modifier swapped.
#[test]
fn an_attack_warmup_raises_its_view_and_parks_the_execute_until_the_hit() {
    let mut feed = CastFeed::default();
    feed.notify(notify::ATTACK_WARMUP, A, 0, false);
    let _ = feed.advance(0.0, &Rows);
    assert!(feed.take_views().is_empty(), "no interval yet");
    feed.set_attack_interval(A, 2.0, 0.5);
    feed.notify(notify::DUAL_STRIKE, A, 0, false);
    feed.notify(notify::ATTACK_WARMUP, A, 0, false);
    feed.notify(notify::ATTACK_EXECUTE, A, 0, false);
    feed.notify(notify::ATTACK_WARMUP, A, 0, false);
    let _ = feed.advance(1.0, &Rows);
    let attack = |duration, dual| CastView::Attack {
        agent: A,
        duration,
        dual,
        skill: None,
    };
    // d = 0.5 · 2.0 · 1.25 = 1.25; the hit at 0.4 · 1.25 = 0.5 s.
    assert_eq!(feed.take_views(), [attack(1.25, true)]);
    let _ = feed.advance(1.49, &Rows);
    assert!(
        feed.take_views().is_empty(),
        "the execute waits for the hit"
    );
    let _ = feed.advance(1.51, &Rows);
    assert_eq!(
        feed.take_views(),
        [attack(1.0, false)],
        "the latch is spent"
    );
    feed.notify(notify::ATTACK_FIZZLE, A, 0, false);
    let _ = feed.advance(1.61, &Rows);
    assert_eq!(feed.take_views(), [CastView::AttackFizzle { agent: A }]);
}

/// **A MISSILE WAITS FOR THE HIT** (`164` → action `0xb`): queued behind an
/// auto-attack, its view comes when the attack's hit trigger fires, not before,
/// with no `Executed` message; with no trigger pending it flies at once.
/// Catches the missile raised on arrival, dropped, or counted as a skill
/// execute.
#[test]
fn a_missile_flies_at_the_attacks_hit() {
    let missile = Missile {
        at: [100.0, 200.0],
        plane: 0,
        flight: 0.75,
        effect: 0x8f,
        word: 3,
    };
    let mut feed = CastFeed::default();
    feed.set_attack_interval(A, 2.0, 0.5);
    feed.notify(notify::ATTACK_WARMUP, A, 0, false);
    feed.missile_execute(A, missile);
    let _ = feed.advance(0.0, &Rows);
    let _ = feed.take_views();
    // d = 1.0; the hit at 0.5 s.
    let early = feed.advance(0.49, &Rows);
    assert!(feed.take_views().is_empty(), "not before the hit");
    assert_eq!(early.len(), 0);
    let late = feed.advance(0.51, &Rows);
    assert_eq!(feed.take_views(), [CastView::Missile { agent: A, missile }]);
    assert!(late.is_empty(), "no Executed for a missile");
    feed.missile_execute(A, missile);
    let _ = feed.advance(0.6, &Rows);
    assert_eq!(
        feed.take_views(),
        [CastView::Missile { agent: A, missile }],
        "no trigger pending: at once"
    );
}

/// **A HIT AFTER `167` LINKS TO THE LANDING, WITH ITS DAMAGE TYPE** (the
/// landing sets the action context `0xc`): a damage notify after a launch and
/// its landing links the landing; after the queue ran, nothing; a spell execute
/// replaces the context. Catches the hit linked to the launch (the bow's source
/// instead of the damage type's), or to a landing already run.
#[test]
fn a_hit_after_a_landing_links_the_landing() {
    use crate::footstep_sound::{ContactLink, action};
    const V: u32 = 9;
    // A linked hit plays when its action is processed.
    let hit = |feed: &mut CastFeed| {
        assert!(feed.notify_src(0x10, V, A, (-0.1_f32).to_bits(), true));
        let _ = feed.advance(0.0, &Rows);
        let damage: Vec<_> = feed
            .take_views()
            .into_iter()
            .filter_map(|v| match v {
                CastView::Damage { contact, .. } => Some(contact),
                _ => None,
            })
            .collect();
        match damage.as_slice() {
            [contact] => *contact,
            other => panic!("one damage view, got {other:?}"),
        }
    };
    let mut feed = CastFeed::default();
    feed.missile_execute(
        A,
        Missile {
            at: [0.0, 0.0],
            plane: 0,
            flight: 0.5,
            effect: 1,
            word: 2,
        },
    );
    feed.missile_land(A, 1);
    assert_eq!(
        hit(&mut feed),
        Some(ContactLink {
            attacker: A,
            action: action::MISSILE_LAND,
            damage: 1
        })
    );
    let _ = feed.advance(1.0, &Rows);
    let _ = feed.take_views();
    assert_eq!(hit(&mut feed), None, "the landing ran");
    feed.missile_land(A, 5);
    assert!(feed.notify(notify::SPELL_EXECUTE, A, 0, false));
    assert_eq!(
        hit(&mut feed).map(|l| l.action),
        Some(action::SPELL_EXECUTE)
    );
}

/// **AN EFFECT POINT THE ACTION CONTEXT LINKS WAITS FOR ITS ACTION**: with no
/// context `161` plays at once; after a launch and its landing, the impact
/// waits for the landing and plays after the launch's missile. Catches the
/// linked effect at once, or linked to the launch.
#[test]
fn an_effect_point_after_a_landing_waits_for_the_landing() {
    let point = CastView::EffectPoint {
        agent: A,
        at: [1.0, 2.0],
        plane: 0,
        effect: 151,
        duration: 10,
    };
    let mut feed = CastFeed::default();
    feed.effect_point(A, [1.0, 2.0], 0, 151, 10);
    assert_eq!(feed.take_views(), [point], "no context: at once");
    feed.missile_execute(
        A,
        Missile {
            at: [0.0, 0.0],
            plane: 0,
            flight: 0.5,
            effect: 1,
            word: 2,
        },
    );
    feed.missile_land(A, 1);
    feed.effect_point(A, [1.0, 2.0], 0, 151, 10);
    assert!(feed.take_views().is_empty(), "waits for the landing");
    let _ = feed.advance(1.0, &Rows);
    let views = feed.take_views();
    assert!(
        matches!(views.as_slice(), [CastView::Missile { .. }, last] if *last == point),
        "the launch's missile, then the impact: {views:?}"
    );
}

/// **TAME CONTENT IS HOME TERRITORY 5 OR 6** (`t − 5 < 2`, unsigned). Catches
/// the range shifted, or a negative territory wrapping in.
#[test]
fn tame_content_is_home_territory_5_or_6() {
    use crate::agent_model::cast::is_content_tame;
    assert!(!is_content_tame(4));
    assert!(is_content_tame(5));
    assert!(is_content_tame(6));
    assert!(!is_content_tame(7));
    assert!(!is_content_tame(-3));
}

/// **`0x27` IS THE PICK-UP** (action `0xd`): it raises its view for the agent
/// and the item, in the queue's order. Catches the notify ignored.
#[test]
fn the_pickup_notify_raises_its_view() {
    let mut feed = CastFeed::default();
    assert!(feed.notify(notify::PICKUP, A, 0x55, false));
    let _ = feed.advance(0.0, &Rows);
    assert_eq!(
        feed.take_views(),
        [CastView::Pickup {
            agent: A,
            item: 0x55
        }]
    );
}

/// **A PARKED EXECUTE STAYS LINKABLE** (its action stays listed until dequeued):
/// a melee hit after the execute parked links it, and a `161` linked to it
/// waits for the trigger. Fails when `link` searches only the queue.
#[test]
fn a_hit_after_a_parked_execute_links_the_execute() {
    use crate::footstep_sound::{ContactLink, action};
    const V: u32 = 9;
    let mut feed = swinging();
    assert!(feed.notify_src(0x10, V, A, (-0.1_f32).to_bits(), true));
    assert!(
        feed.take_views().is_empty(),
        "the hit waits for the trigger"
    );
    feed.effect_point(A, [1.0, 2.0], 0, 151, 0);
    assert!(feed.take_views().is_empty(), "waits for the trigger");
    let _ = feed.advance(10.0, &Rows);
    let views = feed.take_views();
    assert!(
        views.iter().any(|v| matches!(
            v,
            CastView::Contact {
                contact: ContactLink {
                    attacker: A,
                    action: action::ATTACK_EXECUTE,
                    damage: 0
                },
                ..
            }
        )),
        "{views:?}"
    );
    assert!(
        views
            .iter()
            .any(|v| matches!(v, CastView::EffectPoint { effect: 151, .. }))
    );
}

/// **A NORMAL HIT'S CONTACT PLAYS 0.1 S BEFORE THE SWING'S HIT, ITS DAMAGE AT
/// THE HIT, ONCE EACH**: a damage linked to the parked attack execute waits
/// for the attack's triggers; at `d · 0.5 − 0.1` its contact hit (the blow)
/// plays, at `d · 0.5` the rest of the damage with no contact left; a hit
/// after the trigger plays at once with its contact unlinked. Fails when the
/// damage plays at once (its blow before the swing) or there is no execute-pre
/// (no contact view).
#[test]
fn a_hits_contact_plays_just_before_the_swings_hit() {
    use crate::footstep_sound::{ContactLink, action};
    const V: u32 = 9;
    let link = ContactLink {
        attacker: A,
        action: action::ATTACK_EXECUTE,
        damage: 0,
    };
    let mut feed = swinging();
    assert!(feed.notify_src(0x10, V, A, (-0.1_f32).to_bits(), true));
    let _ = feed.advance(0.39, &Rows);
    assert!(
        feed.take_views().is_empty(),
        "nothing before the execute-pre"
    );
    let _ = feed.advance(0.41, &Rows);
    assert_eq!(
        feed.take_views(),
        [CastView::Contact {
            agent: V,
            kind: 0,
            contact: link
        }]
    );
    let _ = feed.advance(0.51, &Rows);
    let views = feed.take_views();
    assert!(
        matches!(
            views.as_slice(),
            [CastView::Damage {
                agent: V,
                contact: None,
                ..
            }]
        ),
        "the damage once, its contact already played: {views:?}"
    );
    assert!(feed.notify_src(0x10, V, A, (-0.1_f32).to_bits(), true));
    assert!(
        matches!(
            feed.take_views().as_slice(),
            [CastView::Damage { contact: None, .. }]
        ),
        "after the trigger: at once"
    );
}

/// Rows by skill — a signet with its cast effect, an attack
/// skill whose effect is the `0x81d` "none".
struct OverheadRows;

const SIGNET: u32 = 10;
const ATTACK_SKILL: u32 = 12;
const SIGNET_EFFECT: u32 = 0x123;

impl SkillRows for OverheadRows {
    fn row(&self, skill: SkillId) -> Option<SkillRow> {
        let (kind, activation, cast_effect) = match skill.0 {
            SIGNET => (7, 1.0, SIGNET_EFFECT),
            ATTACK_SKILL => (crate::agent_model::cast::SKILL_TYPE_ATTACK, 0.5, 0x81d),
            _ => return None,
        };
        Some(SkillRow {
            kind,
            activation,
            cast_effect,
            ..SkillRow::default()
        })
    }

    fn icon_file(&self, _: SkillId, _: bool, _: bool) -> Option<u32> {
        None
    }
}

/// **EVERY SKILL WARMUP (`0x32`) RAISES ITS CASTER'S EFFECTS, FOR ANY
/// CASTER** (the same cast / chant / attack effects as a spell warmup, with no
/// relation test): your own, a party member's and a foe's signet each raise a
/// `SkillWarmup` view with the skill's cast effect, `d` its activation; an
/// attack skill's comes before its swing. Catches the view raised only for
/// spells, only for the controlled agent, or after the swing.
#[test]
fn a_skill_warmup_raises_its_casters_effects_for_self_party_and_foe() {
    const SELF: u32 = 2;
    const PARTY: u32 = 3;
    const FOE: u32 = 40;
    let mut feed = CastFeed::default();
    for agent in [SELF, PARTY, FOE] {
        feed.notify(notify::SKILL_WARMUP, agent, SIGNET, false);
    }
    let _ = feed.advance(0.0, &OverheadRows);
    let views = feed.take_views();
    let warmed: Vec<(u32, u32, f32)> = views
        .iter()
        .filter_map(|v| match *v {
            CastView::SkillWarmup {
                agent,
                skill,
                duration,
                kind: 7,
                cast_effect,
            } if skill == SkillId(SIGNET) => Some((agent, cast_effect, duration)),
            _ => None,
        })
        .collect();
    assert_eq!(
        warmed,
        [
            (SELF, SIGNET_EFFECT, 1.0),
            (PARTY, SIGNET_EFFECT, 1.0),
            (FOE, SIGNET_EFFECT, 1.0)
        ]
    );
    feed.set_attack_interval(FOE, 1.33, 1.0);
    feed.notify(notify::SKILL_WARMUP, FOE, ATTACK_SKILL, false);
    let _ = feed.advance(2.0, &OverheadRows);
    match feed.take_views().as_slice() {
        [
            CastView::SkillWarmup {
                kind: 0x0e,
                cast_effect: 0x81d,
                ..
            },
            CastView::Attack { .. },
        ] => {}
        other => panic!("the warmup's effects, then the swing; got {other:?}"),
    }
}

/// **THE CASTER'S EFFECTS: CHANT FIRST, THEN THE SKILL'S OWN, THEN THE ATTACK
/// EFFECT** — the chant pair only for a player, hero or henchman, short below
/// 1.5 s (a NaN short), long from it on; the skill's own only in `1..0x81d`.
/// Catches the chant for a monster, the band `>`, the 2077 "none" played, the
/// order swapped.
#[test]
fn a_warmups_caster_effects_are_the_chant_then_its_own_then_the_attacks() {
    use crate::agent_model::cast::{
        ATTACK_EFFECT, CHANT_EFFECT_LONG, CHANT_EFFECT_SHORT, SKILL_TYPE_ATTACK, SKILL_TYPE_CHANT,
        caster_effects, chant_effect,
    };
    assert_eq!(
        chant_effect(SKILL_TYPE_CHANT, 0.0, true),
        Some(CHANT_EFFECT_SHORT)
    );
    assert_eq!(
        chant_effect(SKILL_TYPE_CHANT, 1.5, true),
        Some(CHANT_EFFECT_LONG)
    );
    assert_eq!(
        chant_effect(SKILL_TYPE_CHANT, f32::NAN, true),
        Some(CHANT_EFFECT_SHORT)
    );
    assert_eq!(
        chant_effect(SKILL_TYPE_CHANT, 0.0, false),
        None,
        "a monster's chant"
    );
    assert_eq!(chant_effect(7, 0.0, true), None);
    assert_eq!(
        caster_effects(0x55, SKILL_TYPE_CHANT, 2.0, true),
        [CHANT_EFFECT_LONG, 0x55]
    );
    assert_eq!(
        caster_effects(0x81d, SKILL_TYPE_ATTACK, 0.5, true),
        [ATTACK_EFFECT]
    );
    assert_eq!(caster_effects(0, 7, 1.0, false), Vec::<u32>::new());
}

/// **`0x0B` / `0x0C` RAISE THE BANG AT ONCE** (direct, no action queue): `0x0B
/// {3}` → `Bang {Some(3)}`, `0x0C` → `Bang {None}`, before any advance; a float
/// `0x0B` is not one. Catches queuing behind the agent's actions, the value
/// dropped, `0x0C` ignored.
#[test]
fn the_bang_notifies_raise_their_view_at_once() {
    const NPC: u32 = 30;
    let mut feed = CastFeed::default();
    feed.notify(notify::SKILL_WARMUP, NPC, SIGNET, false);
    assert!(feed.notify(crate::npc_bang::notify::AVAILABLE, NPC, 3, false));
    assert!(feed.notify(crate::npc_bang::notify::UNAVAILABLE, NPC, 0, false));
    assert_eq!(
        feed.take_views(),
        [
            CastView::Bang {
                agent: NPC,
                bang: Some(3)
            },
            CastView::Bang {
                agent: NPC,
                bang: None
            }
        ]
    );
    assert!(!feed.notify(crate::npc_bang::notify::AVAILABLE, NPC, 3, true));
}

/// **A PLAYER, HERO OR HENCHMAN CHANTS VISIBLY; A MONSTER DOES NOT**
/// (class flags `0x20` / `0x10`). Catches the NPC tag taken for a player,
/// another class bit admitted.
#[test]
fn only_players_heroes_and_henchmen_chant_visibly() {
    use crate::agent_model::cast::chants_visibly;
    assert!(chants_visibly(0x3000_0001, 0));
    assert!(chants_visibly(0x2000_0005, 0x20), "hero");
    assert!(chants_visibly(0x2000_0005, 0x10), "henchman");
    assert!(!chants_visibly(0x2000_0005, 0x40 | 0x8));
    assert!(!chants_visibly(0x2000_0005, 0));
}

/// A cancelled or interrupted cast reaches the agent view as a fizzle of its
/// family (`0x3B` spell, `0x31` skill), which plays the fizzle ghost and, for a
/// spell, its sound (`agent_model::cast::FIZZLE_GHOST` / `FIZZLE_SOUND`); the
/// cancel notify itself raises no view. Fails when there is no
/// `CastView::Fizzle`.
#[test]
fn a_fizzle_reaches_the_agent_view_with_its_family() {
    let mut feed = CastFeed::default();
    feed.notify(notify::SPELL_WARMUP, A, S, false);
    let _ = feed.advance(0.0, &Rows);
    let _ = feed.take_views();
    feed.notify(notify::SPELL_CANCEL, A, 0, false);
    let _ = feed.advance(0.1, &Rows);
    assert!(
        !feed
            .take_views()
            .iter()
            .any(|v| matches!(v, CastView::Fizzle { .. }))
    );
    feed.notify(notify::SPELL_FIZZLE, A, 0, false);
    let _ = feed.advance(0.2, &Rows);
    assert!(feed.take_views().contains(&CastView::Fizzle {
        agent: A,
        spell: true
    }));
    feed.notify(notify::SKILL_FIZZLE, A, 0, false);
    let _ = feed.advance(0.3, &Rows);
    assert!(feed.take_views().contains(&CastView::Fizzle {
        agent: A,
        spell: false
    }));
}

/// `0x26` after a parked execute raises a miss view linked to it, with the miss
/// kind, at the execute's trigger. Fails when the arm is removed.
#[test]
fn a_miss_after_a_parked_execute_links_the_execute() {
    use crate::footstep_sound::{ContactLink, action};
    const V: u32 = 9;
    let mut feed = swinging();
    assert!(feed.notify_src(crate::floaters::notify::MISS, V, A, 2, false));
    assert!(feed.take_views().is_empty(), "waits for the trigger");
    let _ = feed.advance(1.0, &Rows);
    assert_eq!(
        feed.take_views(),
        [CastView::Miss {
            agent: V,
            kind: 2,
            contact: Some(ContactLink {
                attacker: A,
                action: action::ATTACK_EXECUTE,
                damage: 0
            }),
        }]
    );
}

/// The combat alert's callers no view carries reach
/// `take_alerts`: the execute when processed, its trigger (`fire`), the
/// execute-post, and a `SpellAdjust` notify (energy or health). Fails when the
/// execute arm does not alert.
#[test]
fn combat_alert_execute_post_trigger_and_spell_adjust() {
    let mut feed = CastFeed::default();
    feed.notify(notify::ATTACK_EXECUTE, A, 0, false);
    let _ = feed.advance(0.0, &Rows);
    assert_eq!(feed.take_alerts(), [A, A], "processed, then fired at once");
    feed.notify(notify::ATTACK_EXECUTE_POST, A, 0, false);
    let _ = feed.advance(0.1, &Rows);
    assert_eq!(feed.take_alerts(), [A], "the execute-post");
    feed.notify(0x37, S, float(0.5), true);
    feed.notify(0x34, A, float(1.0), true);
    assert_eq!(feed.take_alerts(), [S, A], "health and energy adjusts");
    feed.notify(0x37, S, 5, false);
    assert!(
        feed.take_alerts().is_empty(),
        "an int notify of that id: none"
    );
}

/// **A KNOCKDOWN REACHES THE MODEL**: the float notify `0x3F` (the seconds
/// down) becomes a stun view for its agent; the same id as a dword is not
/// one. Catches the knockdown dropped, so the target never falls.
#[test]
fn a_knockdown_notify_raises_a_stun_view() {
    let mut feed = CastFeed::default();
    assert!(feed.notify(0x3F, A, float(3.0), true));
    assert_eq!(
        feed.take_views(),
        [CastView::Stun {
            agent: A,
            duration: 3.0
        }]
    );
    feed.notify(0x3F, A, 3, false);
    assert!(feed.take_views().is_empty(), "a dword 0x3F is no knockdown");
}

/// **AN INTERRUPT IS A SHORT KNOCKDOWN, A CANCEL IS NONE**: notify `0x23` brings the agent
/// down for 0.4 s; the fizzle that ends a cast does not. Fails when an interrupt looks like a
/// cancel.
#[test]
fn an_interrupt_brings_its_agent_down_and_a_cancel_does_not() {
    for interrupted in [true, false] {
        let mut feed = CastFeed::default();
        feed.notify(notify::SPELL_WARMUP, A, S, false);
        let _ = feed.advance(0.0, &Rows);
        let _ = feed.take_views();
        feed.notify(notify::SPELL_FIZZLE, A, 0, false);
        if interrupted {
            assert!(feed.notify(0x23, A, 0, false));
        }
        let _ = feed.advance(0.1, &Rows);
        let _ = feed.advance(0.6, &Rows);
        let views = feed.take_views();
        let down = views.iter().find_map(|v| match v {
            CastView::Stun { agent: A, duration } => Some(*duration),
            _ => None,
        });
        assert_eq!(down, interrupted.then_some(0.4), "{views:?}");
        assert!(
            views
                .iter()
                .any(|v| matches!(v, CastView::Fizzle { agent: A, .. })),
            "the fizzle comes either way: {views:?}"
        );
    }
}

/// **THE NEXT CAST WAITS UNTIL ITS CASTER IS UP**: a warmup that comes while the agent is down
/// starts when the knockdown is over, other agents do not wait, a knockdown of an agent
/// without a cast is over in time, and none holds an action longer than 6 s. Fails when the
/// next cast cuts the fall, or a knockdown counts from the next cast.
#[test]
fn a_cast_waits_until_its_agent_is_up() {
    const OTHER: u32 = 9;
    let casts = |feed: &mut CastFeed, now: f64| -> Vec<u32> {
        let out = feed.advance(now, &Rows);
        out.iter()
            .filter_map(|u| match u {
                SkillUsage::Warmup { agent, .. } => Some(*agent),
                _ => None,
            })
            .collect()
    };
    let mut feed = CastFeed::default();
    feed.notify(0x23, A, 0, false);
    feed.notify(notify::SPELL_WARMUP, A, S, false);
    feed.notify(notify::SPELL_WARMUP, OTHER, S, false);
    assert_eq!(casts(&mut feed, 1.0), [OTHER]);
    assert_eq!(casts(&mut feed, 1.35), [0; 0], "still down");
    assert_eq!(casts(&mut feed, 1.45), [A], "up again");

    let mut feed = CastFeed::default();
    feed.notify(0x3F, A, float(2.0), true);
    let _ = feed.advance(0.0, &Rows);
    let _ = feed.advance(3.0, &Rows);
    feed.notify(notify::SPELL_WARMUP, A, S, false);
    assert_eq!(casts(&mut feed, 4.0), [A], "the knockdown was long over");

    let mut feed = CastFeed::default();
    feed.notify(0x3F, A, float(f32::INFINITY), true);
    feed.notify(notify::SPELL_WARMUP, A, S, false);
    assert_eq!(casts(&mut feed, 0.0), [0; 0]);
    assert_eq!(casts(&mut feed, 5.9), [0; 0]);
    assert_eq!(casts(&mut feed, 6.1), [A], "no longer than 6 s");
}

/// **AN ATTACK SKILL THAT IS STOPPED PLAYS NO HIT**: its early contact hit goes with the
/// swing. Fails when the contact still plays after the fizzle.
#[test]
fn a_stopped_attack_skill_plays_no_contact_hit() {
    for stopped in [false, true] {
        let mut feed = CastFeed::default();
        feed.set_attack_interval(A, 2.0, 0.5);
        feed.notify(notify::SKILL_WARMUP, A, ATTACK_SKILL, false);
        if stopped {
            feed.notify(notify::SKILL_FIZZLE, A, 0, false);
        }
        feed.notify(notify::SKILL_EXECUTE, A, 0, false);
        let _ = feed.advance(0.0, &OverheadRows);
        let early = feed.agents.get(&A).and_then(|a| a.pre_at);
        assert_eq!(early.is_some(), !stopped);
    }
}

/// An auto-attack of `d = 1.0` parked on its execute: the execute-pre at
/// 0.4 s, the hit at 0.5 s.
fn swinging() -> CastFeed {
    let mut feed = CastFeed::default();
    feed.set_attack_interval(A, 2.0, 0.5);
    feed.notify(notify::ATTACK_WARMUP, A, 0, false);
    feed.notify(notify::ATTACK_EXECUTE, A, 0, false);
    let _ = feed.advance(0.0, &Rows);
    let _ = feed.take_views();
    feed
}

/// **A HIT THAT KNOCKS DOWN DOES NOT FLINCH**: a knockdown linked to the same
/// attack as the damage marks the damage, and its early contact hit, as not
/// flinching; a plain hit still flinches. Fails when the knockdown is not on
/// the effect queue or the flag is not set.
#[test]
fn a_hit_that_knocks_down_does_not_flinch() {
    use crate::footstep_sound::DAMAGE_FLAG_NO_FLINCH;
    const V: u32 = 9;
    let contact_kind = |feed: &mut CastFeed| {
        let _ = feed.advance(0.41, &Rows);
        match feed.take_views().as_slice() {
            [CastView::Contact { kind, .. }] => *kind,
            other => panic!("one contact at the execute-pre, got {other:?}"),
        }
    };
    let mut feed = swinging();
    assert!(feed.notify_src(0x10, V, A, float(-0.1), true));
    assert_eq!(
        contact_kind(&mut feed) & DAMAGE_FLAG_NO_FLINCH,
        0,
        "a plain hit"
    );
    let mut feed = swinging();
    assert!(feed.notify_src(0x11, V, A, float(-0.1), true));
    assert!(feed.notify(crate::agent_model::stun::NOTIFY_STUN, V, float(2.0), true));
    assert!(feed.take_views().is_empty(), "both wait for the swing");
    assert_eq!(contact_kind(&mut feed), 1 | DAMAGE_FLAG_NO_FLINCH);
    let _ = feed.advance(0.51, &Rows);
    let views = feed.take_views();
    assert!(
        matches!(
            views.as_slice(),
            [
                CastView::Damage { kind, contact: None, .. },
                CastView::Stun { agent: V, .. }
            ] if *kind == 1 | DAMAGE_FLAG_NO_FLINCH
        ),
        "the damage, then the knockdown: {views:?}"
    );
}

/// **A KILLING HIT DOES NOT FLINCH**: a status update to dead linked to the
/// attack marks its damage; a status init does not. Fails when the status goes
/// straight to the model.
#[test]
fn a_killing_hit_does_not_flinch() {
    use crate::footstep_sound::DAMAGE_FLAG_NO_FLINCH;
    const V: u32 = 9;
    let dead = crate::agent_model::death::STATUS_DEAD;
    for (init, flinches) in [(false, false), (true, true)] {
        let mut feed = swinging();
        assert!(feed.notify_src(0x10, V, A, float(-0.5), true));
        feed.status(V, dead, init);
        assert!(
            feed.take_views().is_empty(),
            "the status waits behind the hit"
        );
        let _ = feed.advance(0.41, &Rows);
        let views = feed.take_views();
        let [CastView::Contact { kind, .. }] = views.as_slice() else {
            panic!("one contact, got {views:?}");
        };
        assert_eq!(kind & DAMAGE_FLAG_NO_FLINCH == 0, flinches, "init {init}");
        let _ = feed.advance(0.51, &Rows);
        assert!(matches!(
            feed.take_views().as_slice(),
            [CastView::Damage { .. }, CastView::Status { agent: V, .. }]
        ));
    }
}

/// **THE VICTIM'S LATER EFFECTS WAIT BEHIND A LINKED HIT**: after a damage
/// linked to a parked attack, the victim's unlinked effect (a special effect
/// from someone else, with no action context) waits and plays right after
/// the damage; another agent's effect plays at once. Fails when an unlinked
/// effect goes straight to the model.
#[test]
fn a_victims_later_effects_wait_behind_a_linked_hit() {
    const V: u32 = 9;
    const OTHER: u32 = 11;
    let mut feed = swinging();
    assert!(feed.notify_src(0x10, V, A, float(-0.1), true));
    // A new warmup clears the action context: what follows is not linked.
    feed.notify(notify::SPELL_WARMUP, 30, S, false);
    assert!(feed.notify_src(notify::EFFECT, V, 30, 77, false));
    assert!(feed.notify_src(notify::EFFECT, OTHER, 30, 78, false));
    assert_eq!(
        feed.take_views(),
        [CastView::Effect {
            agent: OTHER,
            source: 30,
            effect: 78
        }],
        "only the other agent's effect plays"
    );
    let _ = feed.advance(0.51, &Rows);
    let views: Vec<_> = feed
        .take_views()
        .into_iter()
        .filter(|v| matches!(v, CastView::Damage { .. } | CastView::Effect { .. }))
        .collect();
    assert!(
        matches!(
            views.as_slice(),
            [
                CastView::Damage { agent: V, .. },
                CastView::Effect {
                    agent: V,
                    effect: 77,
                    ..
                }
            ]
        ),
        "the hit, then the effect behind it: {views:?}"
    );
    assert!(feed.notify_src(notify::EFFECT, V, 30, 79, false));
    assert_eq!(feed.take_views().len(), 1, "nothing waits: at once");
}

/// **AN ATTACK SKILL'S CONTACT PLAYS 0.1 S BEFORE ITS SWING'S HIT** (the
/// skill warmup of an attack skill plays the attack warmup, with its
/// triggers): activation 0.5 s at modifier 1.0 swings in `d = 0.5`, so the
/// contact at 0.15 s and the damage at 0.25 s. Fails when the execute is at the
/// activation (0.5 s) with no execute-pre.
#[test]
fn an_attack_skills_contact_plays_just_before_its_hit() {
    const V: u32 = 9;
    let mut feed = CastFeed::default();
    feed.set_attack_interval(A, 2.0, 1.0);
    feed.notify(notify::SKILL_WARMUP, A, ATTACK_SKILL, false);
    feed.notify(notify::SKILL_EXECUTE, A, ATTACK_SKILL, false);
    let _ = feed.advance(0.0, &OverheadRows);
    let _ = feed.take_views();
    assert!(feed.notify_src(0x10, V, A, float(-0.1), true));
    let _ = feed.advance(0.14, &OverheadRows);
    assert!(
        feed.take_views().is_empty(),
        "nothing before the execute-pre"
    );
    let _ = feed.advance(0.16, &OverheadRows);
    let views = feed.take_views();
    assert!(
        matches!(views.as_slice(), [CastView::Contact { agent: V, .. }]),
        "{views:?}"
    );
    let _ = feed.advance(0.26, &OverheadRows);
    let views = feed.take_views();
    assert!(
        matches!(
            views.as_slice(),
            [CastView::Damage {
                agent: V,
                contact: None,
                ..
            }]
        ),
        "{views:?}"
    );
}
