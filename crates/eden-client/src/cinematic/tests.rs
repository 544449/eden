use std::cell::Cell;
use std::f32::consts::{PI, TAU};

use super::*;

fn at(statement: u8, time: f32, args: &[i64]) -> Command {
    Command {
        statement,
        thread: 0,
        chain: 1,
        time,
        args: args.iter().map(|&v| Arg::Int(v)).collect(),
    }
}

fn cmd(statement: u8, args: &[i64]) -> Command {
    at(statement, 0.0, args)
}

/// The gameplay camera the script takes over from.
fn gameplay() -> Pose {
    Pose::from_camera([100.0, 0.0, -50.0], [0.0; 3], START_FOV)
}

/// `commands` as chain 1, started and activated, with position token 3.
fn play(commands: Vec<Command>, gameplay: Pose) -> Cinematic {
    let n = commands.len();
    let script = Script {
        commands,
        positions: vec![PositionToken {
            key: 3,
            xy: [100, 200],
            z: Some(-50),
        }],
        chains: vec![(0, 0), (0, n)],
        ..Script::default()
    };
    let mut c = Cinematic::new(script, gameplay);
    c.start(gameplay);
    c.activate_chain(1, gameplay);
    c
}

/// Statement 13 ducks sound type `{0,1,3,4}[category]` to `pct / 100`; 15 and
/// 19 carry a character token before the file, 17 a position token, the `u8`
/// after the file is the volume; 19 is dialogue (type 4). Fails when 19's file
/// is read from field 0.
#[test]
fn the_sound_statements_decode_as_sound_play() {
    let mut c = play(
        vec![
            cmd(13, &[2, 40, 500]),
            cmd(14, &[143_135, 100]),
            cmd(17, &[3, 143_136, 50]),
            cmd(19, &[7, 144_912, 80]),
        ],
        gameplay(),
    );
    let effects = c.advance(0.01, &|_| None);
    assert!(effects.contains(&Effect::Duck {
        ty: 3,
        scale: 0.4,
        ms: 500
    }));
    assert!(effects.contains(&Effect::Sound {
        statement: 14,
        file: 143_135,
        ty: 1,
        volume: 100,
        character: None,
        position: None,
        speaker: None
    }));
    assert!(effects.contains(&Effect::Sound {
        statement: 17,
        file: 143_136,
        ty: 1,
        volume: 50,
        character: None,
        position: Some(3),
        speaker: None
    }));
    assert!(effects.contains(&Effect::Sound {
        statement: 19,
        file: 144_912,
        ty: 4,
        volume: 80,
        character: Some(7),
        position: None,
        speaker: None
    }));
    assert_eq!(sound_flags(4, true), 4 | SOUND_FLAG | SOUND_FLAG_CHARACTER);
    assert_eq!(sound_flags(1, true), 1 | SOUND_FLAG);
}

/// The literal wrapper around `s` (`0x108 0x107 <text> 0x1`).
fn literal(s: &str) -> Vec<u16> {
    [0x108, 0x107]
        .into_iter()
        .chain(s.encode_utf16())
        .chain([0x1])
        .collect()
}

/// 40 and 41 of an unlabelled token do nothing; labelled, the subtitle is the
/// encoding `(0x2f2, 10, name, 11, text)` and 41's caption the same over its
/// third field; the caption trigger is `caption`'s token hash. Fails when an
/// unlabelled token gets a subtitle or 41's caption is composed from field 1.
#[test]
fn the_speaker_lines_compose_the_name_and_need_a_label() {
    let speak = |statement: u8, token: i64| Command {
        args: vec![
            Arg::Int(token),
            Arg::Str(literal("a line")),
            Arg::Str(literal("a caption")),
        ],
        ..cmd(statement, &[])
    };
    let mut c = play(vec![speak(40, 9), speak(40, 2), speak(41, 2)], gameplay());
    c.label(2, 0x17, literal("Speaker"));
    let lines: Vec<_> = c
        .advance(0.01, &|_| None)
        .into_iter()
        .filter_map(|e| match e {
            Effect::SpeakerSubtitle {
                token,
                text,
                caption,
            } => Some((token, text, caption)),
            _ => None,
        })
        .collect();
    let name = literal("Speaker");
    let line = speaker_line(&name, &literal("a line"));
    let caption = speaker_line(&name, &literal("a caption"));
    assert!(!line.is_empty() && !caption.is_empty() && line != caption);
    assert_eq!(
        lines,
        vec![(2, line.clone(), None), (2, line, Some(caption))],
        "token 9 is unlabelled: nothing"
    );
    assert_eq!(
        CAPTION_TRIGGER,
        eden_assets::sound::category::token_hash("caption")
    );
}

/// 50 / 51 play the animation once / looped with offset 0, 52 / 53 with their
/// offset, 54 stops; each on the token's `258` agent, nothing for an unlabelled
/// token. Fails when 51 does not loop.
#[test]
fn the_character_statements_animate_the_labelled_agent() {
    let mut c = play(
        vec![
            cmd(50, &[2, 0x387d_5a55]),
            cmd(51, &[2, 0x11]),
            cmd(53, &[2, 0x22, 3]),
            cmd(54, &[2]),
            cmd(50, &[9, 0x33]),
        ],
        gameplay(),
    );
    c.label(2, 0x17, Vec::new());
    let effects: Vec<Effect> = c
        .advance(0.01, &|_| None)
        .into_iter()
        .filter(|e| {
            matches!(
                e,
                Effect::CharacterSequence { .. } | Effect::CharacterSequenceStop { .. }
            )
        })
        .collect();
    let seq = |anim, looped, offset| Effect::CharacterSequence {
        agent: 0x17,
        anim,
        looped,
        offset,
    };
    assert_eq!(
        effects,
        vec![
            seq(0x387d_5a55, false, 0),
            seq(0x11, true, 0),
            seq(0x22, true, 3),
            Effect::CharacterSequenceStop { agent: 0x17 },
        ],
        "token 9 is unlabelled: nothing"
    );
}

/// 55 adds the token's deformer frozen (`0xc`), 58 running
/// (`4`), 56 removes it, 57 places it at `pct / 100`; an unlabelled token
/// does nothing; 19 names its labelled speaker. Fails when 57's percent is read
/// from field 1.
#[test]
fn the_deformer_statements_reach_the_labelled_agent() {
    use crate::agent_model::deformer::{CHAR_DEFORMER_FROZEN, CHAR_DEFORMER_RUNS};
    use crate::casting::DeformerOp;
    let mut c = play(
        vec![
            cmd(55, &[2, 0x339e_c012]),
            cmd(57, &[2, 0x339e_c012, 40]),
            cmd(56, &[2, 0x339e_c012]),
            cmd(58, &[2, 0x44]),
            cmd(55, &[9, 0x55]),
            cmd(19, &[2, 144_912, 100]),
        ],
        gameplay(),
    );
    c.label(2, 0x17, Vec::new());
    let effects = c.advance(0.01, &|_| None);
    let deformers: Vec<&Effect> = effects
        .iter()
        .filter(|e| matches!(e, Effect::Deformer { .. }))
        .collect();
    let d = |id, op| Effect::Deformer {
        agent: 0x17,
        id,
        op,
    };
    assert_eq!(
        deformers,
        vec![
            &d(
                0x339e_c012,
                DeformerOp::Add {
                    weight: 1.0,
                    flags: CHAR_DEFORMER_FROZEN
                }
            ),
            &d(0x339e_c012, DeformerOp::Offset(0.4)),
            &d(0x339e_c012, DeformerOp::Remove),
            &d(
                0x44,
                DeformerOp::Add {
                    weight: 1.0,
                    flags: CHAR_DEFORMER_RUNS
                }
            ),
        ],
        "token 9 is unlabelled: nothing"
    );
    assert!(effects.iter().any(|e| matches!(
        e,
        Effect::Sound {
            statement: 19,
            speaker: Some(0x17),
            ..
        }
    )));
}

fn pose(yaw_degrees: f32) -> Pose {
    Pose {
        angle: Angle {
            distance: 100.0,
            yaw: yaw_degrees.to_radians(),
            pitch: 0.0,
            flags: 0,
        },
        fov: 1.0,
        look_at: [0.0; 3],
    }
}

fn close(a: f32, b: f32) -> bool {
    (a - b).abs() < 1e-4
}

/// A thread loop at time 0 with 255 passes runs every pass in one
/// advance; with 200 loopable commands it queued 51,200 events in that
/// frame. The queue now stops at its bound.
#[test]
fn a_loop_with_no_time_ahead_stops_at_the_queue_bound() {
    let mut commands = vec![at(90, 0.0, &[255])];
    commands.extend((0..200).map(|_| at(1, 1000.0, &[])));
    let mut c = play(commands, pose(0.0));
    let _ = c.advance(0.0, &|_| None);
    assert!(c.generic.len() <= MAX_GENERIC_EVENTS, "{}", c.generic.len());
}

/// Two yaws name the same direction.
fn same_heading(a: f32, b: f32) -> bool {
    let d = (a - b).rem_euclid(TAU);
    d < 1e-4 || TAU - d < 1e-4
}

/// The angle advance and resolve: from the hold key (yaw 170°) to a 23 key (yaw
/// −170°, flags 1: a lerp, the shortest turn) the yaw crosses ±π, not 0;
/// distance and pitch lerp linearly; past the last key the angle is that key's.
/// Flags 2 forces the turn down (through 0); flags 8 eases in (`t³`). Fails
/// when `resolve_angles` drops the 2π shift or the ease is read from the
/// cursor's flags.
#[test]
fn the_angle_track_lerps_across_the_wrap_the_short_way() {
    let mut c = play(vec![at(23, 1.0, &[200, -170, 20, 1])], pose(170.0));
    let _ = c.advance(0.5, &|_| None);
    let a = c.current.angle;
    assert!(same_heading(a.yaw, PI), "the half-way yaw is ±π: {}", a.yaw);
    assert!(close(a.distance, 150.0));
    assert!(close(a.pitch, 20f32.to_radians() * 0.5));
    assert_eq!(a.flags, 1, "the flags byte is the next key's");
    let _ = c.advance(0.6, &|_| None);
    let a = c.current.angle;
    assert!(same_heading(a.yaw, (-170f32).to_radians()));
    assert!(close(a.distance, 200.0));

    let mut down = play(vec![at(23, 1.0, &[200, -170, 0, 2])], pose(170.0));
    let _ = down.advance(0.5, &|_| None);
    assert!(close(down.current.angle.yaw, 0.0), "turned down through 0");

    let mut eased = play(vec![at(23, 1.0, &[200, 10, 0, 8])], pose(0.0));
    let _ = eased.advance(0.5, &|_| None);
    assert!(close(eased.current.angle.distance, 100.0 + 100.0 * 0.125));
    assert!(close(eased.current.angle.yaw, 10f32.to_radians() * 0.125));

    // A zero flags byte is a cut: the hold key's angle until 1.0.
    let mut cut = play(vec![at(23, 1.0, &[200, 10, 0, 0])], pose(0.0));
    let _ = cut.advance(0.5, &|_| None);
    assert!(close(cut.current.angle.distance, 100.0));
    let _ = cut.advance(0.5, &|_| None);
    assert!(close(cut.current.angle.distance, 200.0));
}

/// The FOV advance: the hold key is 75° (the start); a 25 key (45°, flags
/// `0x10`: ease-out `t^0.333`); a 26 key (flags 8: ease-in, the captured FOV =
/// 75°); a cut (flags 0) holds the cursor's FOV until reached; a result outside
/// `[30°, 180°]` is 75°. Fails when 26 binds to the gameplay FOV (1.0 rad).
#[test]
fn the_fov_track_eases_and_binds_26_to_the_captured_fov() {
    let mut c = play(
        vec![
            at(25, 1.0, &[45, 0x10]),
            at(26, 2.0, &[8]),
            at(25, 3.0, &[60, 0]),
            at(25, 4.0, &[20, 0]),
        ],
        pose(0.0),
    );
    let (f75, f45) = (START_FOV, 45f32.to_radians());
    let _ = c.advance(0.5, &|_| None);
    assert!(close(
        c.current.fov,
        lerp(f75, f45, 0.5f32.powf(EASE_OUT_POWER))
    ));
    let _ = c.advance(1.0, &|_| None);
    assert!(close(c.current.fov, lerp(f45, f75, 0.125)));
    let _ = c.advance(1.0, &|_| None);
    assert!(close(c.current.fov, f75), "a cut ahead: the cursor's 75°");
    let _ = c.advance(1.0, &|_| None);
    assert!(close(c.current.fov, 60f32.to_radians()));
    let _ = c.advance(1.0, &|_| None);
    assert!(close(c.current.fov, START_FOV), "20° is out of range: 75°");
}

/// The look-at advance and resolve: the hold key (the gameplay look-at) lerps
/// toward a 30 key on position token 3
/// (flags 1) and the look-at lerps flag is set; a 33 key (fixed `0x50`, no
///    lerp) holds the 30 point until reached, then follows its labelled
///    character at `z − 0.75 · height` as it moves; a 32 key is the
///    captured look-at. Fails when a following cursor is resolved only once or
///    the height share is `+0.75`.
#[test]
fn the_look_at_track_lerps_follows_and_returns_to_the_captured_point() {
    let mut c = play(
        vec![at(30, 1.0, &[3, 1]), at(33, 2.0, &[2]), at(32, 3.0, &[0])],
        pose(0.0),
    );
    c.label(2, 0x17, Vec::new());
    let agent = Cell::new([10.0, 20.0, -5.0]);
    let probe = |id: u16| (id == 0x17).then(|| agent.get());
    let world = LookWorld {
        agent: &probe,
        height: &|_| Some(100.0),
        terrain: &|_| None,
    };
    let step = |c: &mut Cinematic, dt: f32| {
        let _ = c.advance(dt, &|_| None);
        c.advance_look_at(&world);
        c.camera().1
    };
    assert_eq!(step(&mut c, 0.5), [50.0, 100.0, -25.0]);
    assert!(c.look_lerps());
    assert_eq!(step(&mut c, 1.0), [100.0, 200.0, -50.0], "33 does not lerp");
    assert!(!c.look_lerps());
    assert_eq!(step(&mut c, 1.0), [10.0, 20.0, -80.0]);
    agent.set([30.0, 40.0, -5.0]);
    assert_eq!(step(&mut c, 0.1), [30.0, 40.0, -80.0], "33 follows");
    assert_eq!(step(&mut c, 0.5), [0.0; 3], "32: the captured look-at");
}

/// 37 `{token, pct, ms}` fades the
/// labelled agent to `pct / 100` over `ms`; 44 `{token, b}` hides (`b ≠
/// 0`) or shows its weapons; an unlabelled token does nothing. Fails when 37's
/// ms is read from field 1.
#[test]
fn statements_37_and_44_reach_the_labelled_agent() {
    let mut c = play(
        vec![
            cmd(37, &[2, 25, 1500]),
            cmd(44, &[2, 1]),
            cmd(44, &[2, 0]),
            cmd(44, &[9, 1]),
        ],
        gameplay(),
    );
    c.label(2, 0x17, Vec::new());
    let effects: Vec<Effect> = c
        .advance(0.01, &|_| None)
        .into_iter()
        .filter(|e| matches!(e, Effect::CharacterFade { .. } | Effect::WeaponsHide { .. }))
        .collect();
    assert_eq!(
        effects,
        vec![
            Effect::CharacterFade {
                agent: 0x17,
                target: 0.25,
                ms: 1500
            },
            Effect::WeaponsHide {
                agent: 0x17,
                hide: true
            },
            Effect::WeaponsHide {
                agent: 0x17,
                hide: false
            },
        ],
        "token 9 is unlabelled: nothing"
    );
}

/// The script's sound play: 15 / 19 sound at the character token's labelled,
/// present agent; an unlabelled token or a missing agent plays unpositioned
/// (and never falls back to a position); 17 sounds at the position token
/// (statement 8's `z`, statement 9's terrain); an undeclared token or one past
/// `u8` plays unpositioned. Fails when a missing character falls back to the
/// position token.
#[test]
fn the_sounds_take_the_character_or_the_position_token() {
    let script = Script {
        positions: vec![
            PositionToken {
                key: 3,
                xy: [100, 200],
                z: Some(-50),
            },
            PositionToken {
                key: 4,
                xy: [7, 8],
                z: None,
            },
        ],
        ..Script::default()
    };
    let mut c = Cinematic::new(script, gameplay());
    c.label(2, 0x17, Vec::new());
    c.label(5, 0x18, Vec::new());
    let agent = |id: u16| (id == 0x17).then_some([10.0, 20.0, -5.0]);
    #[allow(clippy::float_cmp, reason = "the fixture's exact point")]
    let terrain = |xy: [f32; 2]| (xy == [7.0, 8.0]).then_some(-9.0);
    let world = LookWorld {
        agent: &agent,
        height: &|_| None,
        terrain: &terrain,
    };
    assert_eq!(
        c.sound_position(Some(2), None, &world),
        Some([10.0, 20.0, -5.0])
    );
    assert_eq!(c.sound_position(Some(9), None, &world), None, "unlabelled");
    assert_eq!(
        c.sound_position(Some(5), None, &world),
        None,
        "the agent is not there"
    );
    assert_eq!(
        c.sound_position(Some(9), Some(3), &world),
        None,
        "no fallback"
    );
    assert_eq!(
        c.sound_position(None, Some(3), &world),
        Some([100.0, 200.0, -50.0])
    );
    assert_eq!(
        c.sound_position(None, Some(4), &world),
        Some([7.0, 8.0, -9.0])
    );
    assert_eq!(c.sound_position(None, Some(6), &world), None, "undeclared");
    assert_eq!(c.sound_position(None, Some(0x103), &world), None, "past u8");
    assert_eq!(c.sound_position(None, None, &world), None, "14 / 16 / 18");
    assert_eq!(c.labelled_agents().collect::<Vec<_>>(), vec![0x17, 0x18]);
}
