//! The reward screen against the retail archive: the blurbs decode to
//! their final strings with the values in, and the two models hold the
//! sequences the screen plays. `#[ignore]`: needs the game executable beside
//! `EDEN_GAME_DAT`.

use super::{Animation, Completion, RewardRecord, ScreenKind};
use crate::agent_model::sequences::DEFAULT_WIELD;
use crate::agent_model::{AgentFrame, AgentKind, AgentModel, AgentScene, Placement};
use crate::retail_dat::{game_dat, one, slotted as plain};
use crate::ui_strings::{Language, ParamText, StringKey, StringService, WireText};

/// Each blurb (the vanquish's and the dungeon chests') decodes to its final
/// string: the template with the numbers in its slots (the slots' texts are
/// the wire params, digit groups split at the separator).
#[test]
#[ignore = "requires a real Gw.exe + Gw.dat (EDEN_GAME_DAT); set EDEN_REQUIRE_GAME_DAT=1 to make a skip a failure"]
fn the_reward_blurbs_decode_with_their_values() {
    let Some(dat) = game_dat() else {
        return;
    };
    let exe = dat.with_file_name("Gw.exe");
    let mut s = StringService::open(&dat, &exe, Language::ENGLISH).expect("string service");
    let mut wrong = Vec::new();
    for (c, want, params) in [
        (
            Completion::vanquish(1234, 567),
            "You have earned {0},{1} experience and {2} gold!",
            &["1", "234", "567"][..],
        ),
        (
            Completion::dungeon([1234, 567, 89]),
            "You have earned {0},{1} experience, {2} gold, and {3} skill points!",
            &["1", "234", "567", "89"][..],
        ),
        (
            Completion::dungeon([1234, 0, 567]),
            "You have earned {0},{1} experience and {2} skill points!",
            &["1", "234", "567"][..],
        ),
        (
            Completion::dungeon([1234, 567, 0]),
            "You have earned {0},{1} experience and {2} gold!",
            &["1", "234", "567"][..],
        ),
        (
            Completion::dungeon([1234, 0, 0]),
            "You have earned {0},{1} experience!",
            &["1", "234"][..],
        ),
        (Completion::dungeon([0, 5, 0]), "...", &[][..]),
    ] {
        let mut wire = c.blurb().expect("a blurb");
        wire.push(0);
        let handle = s.submit_wire(WireText::from_wire(wire));
        let t = one(&mut s, StringKey::Wire(handle));
        let shown = t.as_ref().map_or_else(|e| format!("<{e}>"), |t| plain(t));
        println!("{:?}: {shown:?}", c.rewards[0].values);
        let expected: Vec<_> = params.iter().map(|p| ParamText::expected(p)).collect();
        if shown != want || t.as_ref().map(|t| t.params().to_vec()).ok() != Some(expected) {
            wrong.push(shown);
        }
    }
    assert!(wrong.is_empty(), "differs: {wrong:?}");
}

/// The end of a mission's texts decode, each with every value in it: a medal
/// list on the screen, its chat line, and the parts' lines.
#[test]
#[ignore = "requires a real Gw.exe + Gw.dat (EDEN_GAME_DAT); set EDEN_REQUIRE_GAME_DAT=1 to make a skip a failure"]
fn the_mission_end_s_texts_decode() {
    let Some(dat) = game_dat() else {
        return;
    };
    let exe = dat.with_file_name("Gw.exe");
    let mut s = StringService::open(&dat, &exe, Language::ENGLISH).expect("string service");
    let rows = (1..=3)
        .map(|medal| RewardRecord {
            medal,
            values: [11, 22, 33],
        })
        .collect();
    let medal = Completion::medal(3, (2, false), vec![0x102], rows, Some(0x8361));
    let parts = Completion::mission_parts([3, 0, 11, 33, 22], false);
    let screen = [medal.blurb(), parts.blurb()].into_iter().flatten();
    for units in screen.chain(medal.chat_lines()).chain(parts.chat_lines()) {
        let mut wire = units;
        wire.push(0);
        let handle = s.submit_wire(WireText::from_wire(wire));
        let t = one(&mut s, StringKey::Wire(handle)).expect("decodes");
        println!("{:?} {:?}", plain(&t), t.params());
    }
}

/// The models load and hold their screen's sequence (its length is
/// timer 0), and playing it once plays each of its placed sounds once; none
/// has a looping one of its own.
#[test]
#[ignore = "requires a real Gw.dat (EDEN_GAME_DAT); set EDEN_REQUIRE_GAME_DAT=1 to make a skip a failure"]
fn the_reward_models_hold_their_sequences() {
    let Some(dat) = game_dat() else {
        return;
    };
    let source = eden_store::LegacyArchiveSource::open(&dat).expect("archive");
    let mut kinds = vec![ScreenKind::Mission, ScreenKind::Vanquish, ScreenKind::Quest];
    for hard in [false, true] {
        for medal in 1..=3 {
            for continent in [2, 4] {
                kinds.push(ScreenKind::MissionEnd(Animation::medal(
                    medal, continent, hard,
                )));
            }
        }
        for (gained, held) in [(1, 0), (1, 2), (2, 0), (2, 1)] {
            kinds.push(ScreenKind::MissionEnd(Animation::parts(gained, held, hard)));
        }
    }
    for kind in kinds {
        let model = AgentModel::load(
            &source,
            &AgentKind::Npc {
                model_file_id: kind.model(),
            },
        )
        .unwrap_or_else(|e| panic!("{kind:?}: {e}"));
        let skeleton = model.skeleton().expect("rigged");
        let seqs: Vec<(u32, i32)> = (0..skeleton.sequence_count())
            .filter_map(|i| skeleton.sequence(i))
            .map(|q| (q.id(), q.duration_ticks()))
            .collect();
        println!(
            "{kind:?} {}: {} parts, sequences {:08x?}",
            kind.model(),
            model.len(),
            seqs
        );
        for i in 0..skeleton.sequence_count() {
            let sounds = model.placed_sounds(i, i32::MIN, i32::MAX);
            println!("  sequence {i}: sounds {sounds:?}");
        }
        let found = seqs.iter().find(|(id, _)| *id == kind.sequence());
        assert!(
            found.is_some_and(|&(_, d)| d > 0),
            "{kind:?}: no {:08x}",
            kind.sequence()
        );
        assert_eq!(model.ambient_sounds(), [], "{kind:?}: a loop");
        let index = seqs.iter().position(|(id, _)| *id == kind.sequence());
        let index = index.and_then(|i| u32::try_from(i).ok()).expect("held");
        let seconds = model.sequence_seconds(index).expect("a length");
        let records = model.placed_sounds(index, 0, i32::MAX);
        let mut want: Vec<u32> = records.into_iter().map(|s| s.0).collect();
        let mut got = played_sounds(model, index, seconds);
        println!("  plays {got:?}");
        want.sort_unstable();
        got.sort_unstable();
        assert!(!want.is_empty(), "{kind:?}: silent");
        assert_eq!(got, want, "{kind:?}");
    }
}

/// The files `model` plays in `seconds` of sequence `index` at the origin,
/// in frames of a sixtieth, as the screen runs it.
fn played_sounds(model: AgentModel, index: u32, seconds: f32) -> Vec<u32> {
    let frame = AgentFrame {
        agent_id: 1,
        kind: AgentKind::Npc { model_file_id: 1 },
        placement: Placement {
            position: [0.0; 3],
            facing: [0.0, 1.0],
            scale: 1.0,
        },
        state: None,
        wield: DEFAULT_WIELD,
        cape: None,
    };
    let mut scene = AgentScene::default();
    let mut model = Some(model);
    scene.sync_ready(|_| model.take().map(Ok), &[frame]);
    let _ = scene.set_sequence_index(1, index, super::SEQUENCE_FLAGS);
    scene.advance(0.0);
    let (mut at, mut out) = (0.0, Vec::new());
    while at < seconds + 1.0 {
        scene.advance(1.0 / 60.0);
        out.extend(scene.model_sounds().iter().map(|s| s.file));
        at += 1.0 / 60.0;
    }
    out
}
