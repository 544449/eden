use eden_ui::game::{Notify, Tree};

use eden_client::cinematic::{Arg, Cinematic, Command, PositionToken, Script};

use super::{CinematicHost, CinematicMessage, NO_POSE, shot_invented};
use crate::world_ui::test_support::stepped_1280x720 as tree;

/// A command of chain 1's first thread, at its start.
fn cmd(statement: u8, args: Vec<Arg>) -> Command {
    Command {
        statement,
        thread: 0,
        chain: 1,
        time: 0.0,
        args,
    }
}

fn ints(args: &[i64]) -> Vec<Arg> {
    args.iter().map(|&v| Arg::Int(v)).collect()
}

/// A host playing `script` with chain 1 active; `labelled` is the agent that
/// carries label 2.
fn live_host(script: Script, labelled: Option<u16>) -> CinematicHost {
    let mut live = Cinematic::new(script, NO_POSE);
    if let Some(agent) = labelled {
        live.label(2, agent, Vec::new());
    }
    live.start(NO_POSE);
    live.activate_chain(1, NO_POSE);
    CinematicHost {
        live: Some(live),
        ..CinematicHost::default()
    }
}

/// [`CinematicHost::world_frame`] advances the look-at with
/// the probes, and a statement-9 token takes the terrain's `z`; the
/// camera reads the result. Fails when `camera` runs before `world_frame`.
#[test]
#[allow(clippy::float_cmp, reason = "the fixture's exact point")]
fn the_world_frame_resolves_a_terrain_token_for_the_camera() {
    let script = Script {
        commands: vec![Command {
            time: 1.0,
            ..cmd(30, vec![Arg::Int(4), Arg::Int(0)])
        }],
        positions: vec![PositionToken {
            key: 4,
            xy: [300, -100],
            z: None,
        }],
        chains: vec![(0, 0), (0, 1)],
        ..Script::default()
    };
    let mut host = live_host(script, None);
    let live = host.live.as_mut().expect("built");
    let _ = live.advance(1.5, &|_| None);
    host.world_frame(&|_| None, &|_| None, &|xy| {
        (xy == [300.0, -100.0]).then_some(-42.0)
    });
    let (_, look, _) = host.camera().expect("chain 1 ran");
    assert_eq!(look, [300.0, -100.0, -42.0]);
}

/// Statement 27 takes the labelled agent's
/// height from the last [`CinematicHost::world_frame`] (the UI frame passes
/// none): `heightOffset = 180 − 80`, so the drawn eye sits 100 lower. With no
/// look-at lerp the view is set outright. Fails without the `seen.height`
/// fallback.
#[test]
fn statement_27_takes_the_height_the_world_frame_saw() {
    let mut tree = tree();
    let script = Script {
        commands: vec![cmd(27, vec![Arg::Int(2)])],
        chains: vec![(0, 0), (0, 1)],
        ..Script::default()
    };
    let mut host = live_host(script, Some(0x17));
    let height = |id: u16| (id == 0x17).then_some(180.0);
    host.world_frame(&|_| None, &height, &|_| None);
    host.frame(&mut tree, &|_| None);
    host.world_frame(&|_| None, &height, &|_| None);
    let (eye, _, _) = host.camera().expect("chain 1 ran");
    assert!((eye[2] - -100.0).abs() < 1e-4, "{eye:?}");
}

/// Statement 21 `{pct, ms}` asks
/// the camera manager for a shake (`pct · 0.32`, `ms / 1000` s), and 22 `{a,
/// pct, ms}` the shaky camera `(a, pct / 100, ms / 1000)`. The host keeps no
/// shake of its own: its drawn view is unshaken until the composition root adds
/// the manager's offset. Applied to a follow camera, the same orders shake it;
/// its offset is what the cinematic view adds. Fails when the host shakes its
/// view itself.
#[test]
fn statements_21_and_22_write_the_one_camera_manager() {
    use super::ShakeOrder;
    let mut tree = tree();
    let script = Script {
        commands: vec![
            cmd(21, ints(&[50, 60_000])),
            cmd(22, ints(&[40, 50, 30_000])),
        ],
        chains: vec![(0, 0), (0, 2)],
        ..Script::default()
    };
    let mut host = live_host(script, None);
    let (eye0, _, _) = host.live.as_ref().expect("built").camera();
    host.frame(&mut tree, &|_| None);
    host.world_frame(&|_| None, &|_| None, &|_| None);
    let (eye, _, _) = host.camera().expect("chain 1 ran");
    assert_eq!(eye, eye0, "the host does not shake its own view");
    let orders = host.take_shakes();
    assert_eq!(
        orders,
        vec![
            ShakeOrder::Shake {
                magnitude: 50.0 * 0.32,
                seconds: 60.0
            },
            ShakeOrder::Shaky {
                a: 40.0,
                b: 0.5,
                seconds: 30.0
            },
        ]
    );
    let mut camera = eden_client::walk::camera::FollowCamera::new(1.0);
    assert_eq!(camera.shake_offset(), None);
    for o in orders {
        o.apply(&mut camera);
    }
    let _ = camera.get();
    let o = camera.shake_offset().expect("shaking");
    assert!(
        o.iter().all(|d| d.abs() <= 20.0),
        "the shaky arm, a = 40: {o:?}"
    );
}

/// Statement 76 queues one white banner held
/// `c / 1000` s for the Game view's label.
#[test]
fn statements_22_and_76_reach_the_shaky_cam_and_the_label() {
    let mut tree = tree();
    let script = Script {
        commands: vec![
            cmd(22, ints(&[40, 50, 60_000])),
            cmd(
                76,
                vec![
                    Arg::Str(super::shot_literal("a title")),
                    Arg::Str(super::shot_literal("a line")),
                    Arg::Int(3000),
                ],
            ),
        ],
        chains: vec![(0, 0), (0, 2)],
        ..Script::default()
    };
    let mut host = live_host(script, None);
    host.frame(&mut tree, &|_| None);
    assert_eq!(host.take_shakes().len(), 1, "22's shaky cam order");
    let banners = host.take_banners();
    assert_eq!(banners.len(), 1);
    assert!((banners[0].hold - 3.0).abs() < 1e-6);
    assert_eq!(
        banners[0].colour,
        eden_client::qol::game_label::CINEMATIC_BANNER_COLOUR
    );
}

/// After a [`CinematicHost::world_frame`], 15 plays at its
/// labelled agent, 17 at its terrain token, 14 unpositioned; the orders
/// keep their flags. Fails when the order drops `at`.
#[test]
#[allow(clippy::float_cmp, reason = "the fixture's exact point")]
fn the_sound_orders_carry_the_world_position() {
    use super::CineAudio;
    let script = Script {
        commands: vec![
            cmd(15, ints(&[2, 143_135, 100])),
            cmd(17, ints(&[4, 143_136, 100])),
            cmd(14, ints(&[143_137, 100])),
        ],
        positions: vec![PositionToken {
            key: 4,
            xy: [300, -100],
            z: None,
        }],
        chains: vec![(0, 0), (0, 3)],
        ..Script::default()
    };
    let mut host = live_host(script, Some(0x17));
    host.world_frame(
        &|id| (id == 0x17).then_some([1.0, 2.0, -3.0]),
        &|_| None,
        &|xy| (xy == [300.0, -100.0]).then_some(-42.0),
    );
    let live = host.live.as_mut().expect("built");
    let effects = live.advance(0.01, &|_| None);
    let clock = live.clock();
    for e in effects {
        host.effect(e, clock);
    }
    let at: Vec<_> = host
        .take_audio()
        .into_iter()
        .filter_map(|o| match o {
            CineAudio::Play { file, at, .. } => Some((file, at)),
            _ => None,
        })
        .collect();
    assert_eq!(
        at,
        vec![
            (143_135, Some([1.0, 2.0, -3.0])),
            (143_136, Some([300.0, -100.0, -42.0])),
            (143_137, None),
        ]
    );
}

/// The skip is the player's press only, once per cinematic (`CtoS 99`
/// once): a second press is not a request, no overlay means no request, and the
/// next cinematic's overlay takes a press again.
#[test]
fn the_skip_is_one_press_per_cinematic() {
    let mut tree = tree();
    let mut host = CinematicHost::default();
    assert!(!host.on_notify(&mut tree, Notify::Activated(eden_ui::game::FrameId(1))));
    host.open(&mut tree, false);
    let skip = host.overlay.as_ref().expect("open").skip_button();
    assert!(host.on_notify(&mut tree, Notify::Activated(skip)));
    assert!(
        !host.on_notify(&mut tree, Notify::Activated(skip)),
        "pressed once"
    );
    host.tear_down(&mut tree);
    assert!(
        !host.on_notify(&mut tree, Notify::Activated(skip)),
        "no overlay"
    );
    host.open(&mut tree, false);
    let skip = host.overlay.as_ref().expect("open").skip_button();
    assert!(
        host.on_notify(&mut tree, Notify::Activated(skip)),
        "the next cinematic"
    );
}

/// The invented script's 41 (token labelled) shows the
/// composed line; the `caption` trigger then shows the composed
/// caption; after the teardown the trigger shows nothing. Fails when the
/// caption is kept across `tear_down`.
#[test]
#[allow(clippy::similar_names, reason = "the line and its speaker")]
fn the_caption_trigger_shows_41s_caption_until_the_script_ends() {
    use eden_client::cinematic::speaker_line;
    let mut tree = tree();
    let mut host = CinematicHost::default();
    for m in [
        CinematicMessage::Script {
            bytes: shot_invented(),
        },
        CinematicMessage::Script { bytes: Vec::new() },
        CinematicMessage::LabelCharacter {
            token: super::SHOT_TOKEN,
            agent: 0,
            name: eden_link::kinds::EncodedText(super::shot_literal(super::SHOT_SPEAKER)),
        },
        CinematicMessage::Play,
        CinematicMessage::ActivateChain { chain: 1 },
    ] {
        host.message(&mut tree, m);
    }
    let live = host.live.as_mut().expect("built");
    let effects = live.advance(0.6, &|_| None);
    let clock = live.clock();
    for e in effects {
        host.effect(e, clock);
    }
    let name = super::shot_literal(super::SHOT_SPEAKER);
    let line = speaker_line(
        &name,
        &super::shot_literal("Eden: an invented speaker line"),
    );
    let caption = speaker_line(&name, &super::shot_literal("Eden: an invented caption"));
    assert_eq!(host.subtitle.as_ref().map(|s| s.units.clone()), Some(line));
    host.caption_trigger();
    assert_eq!(
        host.subtitle.as_ref().map(|s| s.units.clone()),
        Some(caption)
    );
    host.tear_down(&mut tree);
    host.caption_trigger();
    assert!(host.subtitle.is_none() && host.caption.is_none());
}

/// GWToolbox's `OnCinematic`: with
/// `auto_skip_cinematic` off a playing script's chains ask for nothing;
/// on, its non-zero `256` asks for one `99`, chain 0 and a `256` with no
/// script never. Catches a skip while off, at chain 0, or without a script.
#[test]
fn the_auto_skip_asks_once_at_the_non_zero_chain_only_when_on() {
    use eden_client::qol::auto_sends::AutoSendPrefs;
    let mut tree = tree();
    let play = |host: &mut CinematicHost, tree: &mut Tree| {
        for m in [
            CinematicMessage::Script {
                bytes: shot_invented(),
            },
            CinematicMessage::Script { bytes: Vec::new() },
            CinematicMessage::Play,
            CinematicMessage::ActivateChain { chain: 0 },
        ] {
            host.message(tree, m);
        }
    };
    let mut off = CinematicHost::default();
    play(&mut off, &mut tree);
    off.message(&mut tree, CinematicMessage::ActivateChain { chain: 1 });
    assert!(!off.take_auto_skip(), "off: nothing sent");

    let mut on = CinematicHost::default();
    on.set_auto_sends(AutoSendPrefs {
        skip_cinematic: true,
        ..AutoSendPrefs::default()
    });
    on.message(&mut tree, CinematicMessage::ActivateChain { chain: 1 });
    assert!(!on.take_auto_skip(), "no script");
    play(&mut on, &mut tree);
    assert!(!on.take_auto_skip(), "chain 0");
    on.message(&mut tree, CinematicMessage::ActivateChain { chain: 1 });
    assert!(on.take_auto_skip());
    assert!(!on.take_auto_skip(), "taken once");
}
