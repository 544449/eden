use super::*;

#[test]
fn the_env_request_parses() {
    assert_eq!(
        PlayRequest::parse_env("effect:0x26c"),
        Ok((
            PlayRequest {
                effect: ViewerEffect::Effect(0x26c),
                looping: false,
                attach: None,
            },
            ENV_FRAME
        ))
    );
    assert_eq!(
        PlayRequest::parse_env(" aura:25,12,loop "),
        Ok((
            PlayRequest {
                effect: ViewerEffect::Aura(25),
                looping: true,
                attach: None,
            },
            12
        ))
    );
    assert_eq!(
        PlayRequest::parse_env("model:84214,5,loop").map(|(r, f)| (r.effect, f)),
        Ok((ViewerEffect::Model(84_214), 5))
    );
    assert!(ViewerEffect::Model(1).stays() && ViewerEffect::Aura(1).stays());
    assert!(!ViewerEffect::Effect(1).stays() && !ViewerEffect::Ground(1).stays());
    assert_eq!(
        PlayRequest::parse_env("ground:620,"),
        Ok((
            PlayRequest {
                effect: ViewerEffect::Ground(620),
                looping: false,
                attach: None,
            },
            ENV_FRAME
        ))
    );
    for bad in [
        "",
        "effect",
        "spark:1",
        "effect:x",
        "aura:1,2,again",
        "effect:1,f",
    ] {
        assert!(PlayRequest::parse_env(bad).is_err(), "{bad:?}");
    }
}

#[test]
fn a_play_is_loading_until_placed_or_refused() {
    // (file, live, placed, refused)
    assert_eq!(status_of(true, false, false, false), PlayStatus::Loading);
    assert_eq!(status_of(true, true, true, false), PlayStatus::Playing);
    assert_eq!(status_of(true, false, true, false), PlayStatus::Ended);
    assert_eq!(status_of(true, false, false, true), PlayStatus::Ended);
    assert_eq!(status_of(false, false, false, false), PlayStatus::Ended);
}

#[test]
fn the_attach_points_stand_on_the_cylinder() {
    let foot = [100.0, 200.0, -30.0];
    assert_eq!(AttachPoint::Ground.at(foot, DUMMY_FACING), foot);
    assert_eq!(
        AttachPoint::Body.at(foot, DUMMY_FACING),
        [100.0, 200.0, -66.0]
    );
    assert_eq!(
        AttachPoint::Overhead.at(foot, DUMMY_FACING),
        [100.0, 200.0, -102.0]
    );
    assert_eq!(
        AttachPoint::Launch.at(foot, [0.0, 1.0]),
        [100.0, 212.0, -84.0]
    );
}

#[test]
fn an_effect_model_picks_its_point_as_the_client_links_it() {
    // Upright at the parent's position wins over a link point.
    assert_eq!(
        AttachPoint::for_model(SKELETON_UPRIGHT, 0, true, false),
        AttachPoint::Ground
    );
    // A link point: the body; a ghost on the agent (`0x200`): the foot.
    assert_eq!(AttachPoint::for_model(0, 0, true, false), AttachPoint::Body);
    assert_eq!(
        AttachPoint::for_model(0, GEOMETRY_GHOST_ON_AGENT, true, false),
        AttachPoint::Ground
    );
    assert_eq!(
        AttachPoint::for_model(0, 0, false, false),
        AttachPoint::Ground
    );
    // An aura always links (its fallback point).
    assert_eq!(AttachPoint::for_model(0, 0, false, true), AttachPoint::Body);
}

/// The clock: pause holds, a step runs one frame, speed scales, a seek
/// waits for its ghost then runs forward in chunks, and with no play the
/// wall clock passes untouched.
#[test]
fn the_transport_holds_steps_scales_and_seeks() {
    use transport::{SEEK_CHUNK, STEP};
    let mut clock = Transport::default();
    assert!((clock.frame_dt(0.016, true) - 0.016).abs() < 1e-6);
    clock.apply(TransportCommand::Speed(0.5));
    assert!((clock.frame_dt(0.02, true) - 0.01).abs() < 1e-6);
    clock.apply(TransportCommand::Speed(-1.0));
    assert!((clock.speed - 0.5).abs() < 1e-6, "a bad speed is ignored");
    clock.apply(TransportCommand::Pause(true));
    assert_eq!(clock.frame_dt(0.016, true), 0.0);
    clock.apply(TransportCommand::Step);
    clock.apply(TransportCommand::Step);
    assert_eq!(clock.frame_dt(0.016, true), STEP);
    assert_eq!(clock.frame_dt(0.016, true), STEP);
    assert_eq!(clock.frame_dt(0.016, true), 0.0);
    clock.apply(TransportCommand::Seek(2.5 * SEEK_CHUNK));
    assert!(clock.seeking());
    assert_eq!(
        clock.frame_dt(0.016, false),
        0.0,
        "the ghost is not placed yet"
    );
    assert_eq!(clock.frame_dt(0.016, true), SEEK_CHUNK);
    assert_eq!(clock.frame_dt(0.016, true), SEEK_CHUNK);
    assert!((clock.frame_dt(0.016, true) - 0.5 * SEEK_CHUNK).abs() < 1e-6);
    assert!(!clock.seeking());
    assert_eq!(clock.frame_dt(0.016, true), 0.0, "held after the seek");
    clock.apply(TransportCommand::Seek(0.0));
    assert!(!clock.seeking(), "a restart runs nothing forward");

    // On the state: no play, the wall clock; a seek plays the effect again;
    // a new play from the window runs.
    let mut state = ViewerState::default();
    state.push(ViewerCommand::Transport(TransportCommand::Pause(true)));
    assert!((state.frame_dt(0.016) - 0.016).abs() < 1e-6);
    assert_eq!(state.clock(), None);
    state.current = Some(Current {
        request: PlayRequest {
            effect: ViewerEffect::Effect(9),
            looping: false,
            attach: None,
        },
        file: Some(1),
        ghosts: Vec::new(),
        b_ghosts: Vec::new(),
        placed: true,
        refused: false,
        since_end: 0.0,
        elapsed: 1.0,
        length: 2.0,
    });
    assert_eq!(state.frame_dt(0.016), 0.0);
    state.push(ViewerCommand::Transport(TransportCommand::Seek(1.0)));
    assert!(matches!(
        state.commands.as_slice(),
        [ViewerCommand::Play(_)]
    ));
    let clock = state.clock().unwrap_or_default();
    assert!(clock.paused && clock.seeking);
    assert_eq!(clock.readout(), "1.00 / 2.00 s, frame 30, seeking");
    state.push(ViewerCommand::Play(PlayRequest {
        effect: ViewerEffect::Aura(1),
        looping: false,
        attach: None,
    }));
    assert!(!state.transport.paused);
}

/// A skill play's events come due on its clock, once each; a rewind starts
/// it over; the roles stand at their dummy points; the target stands along
/// the facing.
#[test]
#[allow(clippy::assert_is_empty, reason = "test")]
fn a_skill_play_fires_its_events_on_time() {
    use eden_client::effect_index::SkillRole;
    use eden_client::effect_index::compose::{SkillShape, compose};
    let shape = SkillShape {
        activation: 1.0,
        effects: [1, 2, 3, 0, 4, 0],
        target: 5,
        flags: 0,
        aoe_range: 0.0,
    };
    let mut play = skill::SkillPlay::new(compose(&shape, 500.0, &[]));
    assert_eq!(play.due(0.0), [0]);
    assert_eq!(play.due(1.0), [0, 1, 2]);
    assert_eq!(play.due(1.5), [0, 1, 2, 3]);
    assert!(!play.all_fired());
    play.rewind();
    assert_eq!(
        skill::role_point(SkillRole::CasterOverhead),
        AttachPoint::Overhead
    );
    assert_eq!(skill::role_point(SkillRole::TargetBody), AttachPoint::Body);
    assert_eq!(
        skill::target_xy([10.0, 20.0, -5.0], DUMMY_FACING, 400.0),
        [410.0, 20.0]
    );
    assert_eq!(
        skill::target_xy([0.0; 3], [0.0, -1.0], 100.0),
        [0.0, -100.0]
    );
    // A hill along +x (up is -z): the line turns to the first flat heading.
    let hill = |x: f32, _y: f32| if x > 50.0 { -300.0 } else { 0.0 };
    let dir = skill::flattest_heading([0.0; 3], 400.0, hill);
    assert!(dir[0] < 0.2, "away from the hill: {dir:?}");
    assert_eq!(
        skill::flattest_heading([0.0; 3], 400.0, |_, _| 0.0),
        DUMMY_FACING
    );
    // The ring: a band of quads, draped and lifted; none for no radius.
    let ring = skill::ring_triangles([0.0; 3], 240.0, |_, _| -10.0);
    assert_eq!(ring.len(), 64 * 6);
    assert!(ring.iter().all(|v| v.position[2] < -10.0));
    let r = ring[1].position[0].hypot(ring[1].position[1]);
    assert!((r - 245.0).abs() < 1e-3, "outer edge: {r}");
    assert!(skill::ring_triangles([0.0; 3], 0.0, |_, _| 0.0).is_empty());
    let mut state = ViewerState::default();
    state.set_skill(compose(&shape, 500.0, &[]));
    assert!(state.skill.is_some());
}

/// The authoring data: bands grow while on, split on a gap and start over
/// on a rewind; the mute bits land on their emitters; a swatch keeps its
/// texels and shrinks to the cap.
#[test]
#[allow(clippy::integer_division, reason = "test")]
fn the_authoring_bands_mute_and_swatch() {
    use authoring::{Bands, MAX_EMITTERS, SWATCH, mask, shrink};
    let mut bands = Bands::default();
    for (at, on) in [
        (0.0, [true, false]),
        (0.05, [true, true]),
        (0.5, [true, true]),
    ] {
        bands.record(at, &on);
    }
    assert_eq!(
        bands.spans,
        [
            vec![(0.0, 0.05), (0.5, 0.5)],
            vec![(0.05, 0.05), (0.5, 0.5)]
        ]
    );
    bands.record(0.0, &[false]);
    assert!(
        bands.spans.iter().all(Vec::is_empty),
        "a rewind starts over"
    );
    assert_eq!(mask(0b1010, 1, 3), [true, false, true]);
    assert_eq!(
        mask(u64::MAX, MAX_EMITTERS - 1, 2),
        [true, false],
        "past the bits: on"
    );
    let pixels: Vec<u8> = (0..4 * 4 * 4)
        .map(|v| u8::try_from(v).unwrap_or(0))
        .collect();
    let small = shrink(4, 4, &pixels).expect("a swatch");
    assert_eq!((small.size, &small.rgba[..4]), ([4, 4], &pixels[..4]));
    let big = vec![9_u8; 256 * 128 * 4];
    assert_eq!(
        shrink(256, 128, &big).map(|s| s.size),
        Some([SWATCH, SWATCH / 2])
    );
    assert!(shrink(4, 4, &pixels[..8]).is_none());
}

/// The live edit's env parses (names, a cloud, bad input refused) and a
/// set grows the list only for a real change; "no change" clears.
#[test]
fn a_live_edit_parses_and_sets() {
    use authoring::{parse_edit, set_edit};
    use eden_client::agent_model::clouds::CloudEdit;
    let (cloud, edit) = parse_edit("1:size=2,rate=3, drag=0.5").expect("an edit");
    assert_eq!(cloud, 1);
    assert_eq!(
        edit,
        CloudEdit {
            size: 2.0,
            rate: 3.0,
            drag: Some(0.5),
            ..CloudEdit::NONE
        }
    );
    for bad in [
        "",
        "size=2",
        "x:size=2",
        "0:size",
        "0:glow=2",
        "0:size=-1",
        "0:life=x",
    ] {
        assert!(parse_edit(bad).is_err(), "{bad:?}");
    }
    let mut edits = Vec::new();
    set_edit(&mut edits, 3, Some(CloudEdit::NONE));
    assert!(edits.is_empty(), "no change grows nothing");
    set_edit(&mut edits, 2, Some(edit));
    assert_eq!(edits, [None, None, Some(edit)]);
    set_edit(&mut edits, 2, None);
    assert_eq!(edits, [None, None, None]);
    let mut state = ViewerState::default();
    state.push(ViewerCommand::Edit(0, Some(edit)));
    assert_eq!(state.edits, [Some(edit)]);
}

/// The stage's look: nothing off; a floor disc and four markers per dummy;
/// boxes grow by union.
#[test]
#[allow(clippy::assert_is_empty, reason = "test")]
fn the_stage_look_draws_floors_and_markers() {
    use stage::{StageLook, look_triangles, union};
    let foot = [0.0, 0.0, -10.0];
    assert!(look_triangles(StageLook::default(), foot, DUMMY_FACING, None).is_empty());
    let floor = StageLook {
        floor: true,
        markers: false,
        ab: false,
    };
    let one = look_triangles(floor, foot, DUMMY_FACING, None).len();
    assert_eq!(one % 3, 0);
    let two = look_triangles(floor, foot, DUMMY_FACING, Some([400.0, 0.0, -10.0])).len();
    assert_eq!(two, one * 2, "a disc under the target too");
    let markers = StageLook {
        floor: false,
        markers: true,
        ab: false,
    };
    let m = look_triangles(markers, foot, DUMMY_FACING, None);
    assert_eq!(m.len(), 4 * 16 * 6, "four bands of 16 quads");
    // The overhead marker sits at the dummy's top (up is -z).
    assert!(
        m.iter()
            .any(|v| v.position[2] < foot[2] - DUMMY_HEIGHT + 0.5)
    );
    // The B dummy stands to the left of the facing.
    assert_eq!(
        stage::ab_xy([10.0, 20.0, -5.0], [1.0, 0.0]),
        [10.0, 20.0 + stage::AB_GAP]
    );
    let b = union(
        Some(([0.0; 3], [1.0; 3])),
        ([-1.0, 0.5, 0.5], [0.5, 2.0, 0.5]),
    );
    assert_eq!(b, ([-1.0, 0.0, 0.0], [1.0, 2.0, 1.0]));
}
