use super::*;

/// The two callers' records: `108`'s three values land as `{4, a, c,
/// b}` (none when all are 0), `251`'s as `{4, a, 0, b}`; the screens'
/// models and sequences. Fails when `108`'s `b` and `c` are not swapped.
#[test]
fn the_callers_build_the_clients_records() {
    let d = Completion::dungeon([1, 2, 3]);
    assert_eq!(d.kind, ScreenKind::Mission);
    assert_eq!(d.notes, None);
    assert_eq!(
        d.rewards,
        [RewardRecord {
            medal: SIMPLE_REWARD,
            values: [1, 3, 2]
        }]
    );
    assert!(
        Completion::dungeon([0; 3]).rewards.is_empty(),
        "expected none"
    );
    let c = Completion::challenge([1, 2, 3]);
    assert_eq!(c.kind, ScreenKind::Quest);
    assert_eq!((&c.notes, &c.rewards), (&None, &d.rewards));
    assert!(c.chat_lines().is_empty(), "its rewards are not logged");
    let v = Completion::vanquish(5, 7);
    assert_eq!(v.kind, ScreenKind::Vanquish);
    assert_eq!(v.rewards[0].values, [5, 0, 7]);
    assert_eq!(
        (ScreenKind::Mission.model(), ScreenKind::Mission.sequence()),
        (301_107, 0x35e6_ae29)
    );
    assert_eq!(
        (
            ScreenKind::Vanquish.model(),
            ScreenKind::Vanquish.sequence()
        ),
        (293_044, 0xd089_81e2)
    );
    assert!(!ScreenKind::Quest.rewards_to_chat());
}

/// The rewards display's string per filled value: three, the first two, the
/// first and the third (as `%num2%`), the first, none. Fails when the `(_, 0,
/// _)` arm is dropped (the vanquish's `{a, 0, b}` falls to `0xf16a`).
#[test]
fn the_blurb_picks_the_clients_string() {
    let blurb = |values| {
        Completion {
            kind: ScreenKind::Mission,
            notes: None,
            rewards: vec![RewardRecord {
                medal: SIMPLE_REWARD,
                values,
            }],
            gained: 0,
            mission_name: text::NONE,
        }
        .blurb()
        .expect("simple")
    };
    let n = |v: u32| encode_u32(v);
    let cat = |parts: &[Vec<u16>]| parts.concat();
    assert_eq!(
        blurb([1, 2, 3]),
        cat(&[
            n(text::THREE),
            vec![0x101],
            n(1),
            vec![0x102],
            n(2),
            vec![0x103],
            n(3)
        ])
    );
    assert_eq!(
        blurb([1, 2, 0]),
        cat(&[n(text::FIRST_TWO), vec![0x101], n(1), vec![0x102], n(2)])
    );
    assert_eq!(
        Completion::vanquish(4, 9).blurb(),
        Some(cat(&[
            n(text::FIRST_AND_THIRD),
            vec![0x101],
            n(4),
            vec![0x102],
            n(9)
        ]))
    );
    assert_eq!(blurb([1, 0, 0]), cat(&[n(text::FIRST), vec![0x101], n(1)]));
    assert_eq!(blurb([0, 2, 3]), n(text::NONE));
    assert_eq!(Completion::dungeon([0; 3]).blurb(), None);
}

/// The chat: the notes always, the blurb only for a kind that logs its
/// rewards. Fails when `rewards_to_chat` is not read.
#[test]
fn the_screen_queues_its_lines() {
    let v = Completion::vanquish(4, 9);
    assert_eq!(v.chat_lines(), [v.blurb().expect("blurb")]);
    let q = Completion {
        kind: ScreenKind::Quest,
        notes: Some(vec![0x108, 0x107, 0x41, 0x1]),
        rewards: v.rewards.clone(),
        gained: 0,
        mission_name: text::NONE,
    };
    assert_eq!(q.chat_lines(), [vec![0x108, 0x107, 0x41, 0x1]]);
    assert!(
        Completion::dungeon([0; 3]).chat_lines().is_empty(),
        "expected none"
    );
}

/// The timers: each text block out seven seconds after it appears, the model at
/// its sequence's end, each once; the layout's offsets from the border. Fails
/// when a fired step is not taken off.
#[test]
fn the_timers_fire_once_and_the_children_sit_by_the_border() {
    let v = Completion::vanquish(4, 9);
    let mut t = Timers::open(&v, 10.0, Some(2.5));
    assert_eq!(t.notes, None, "no notes, no timer 1");
    assert_eq!(t.due(12.0), []);
    assert_eq!(t.due(12.5), [Step::ModelDone]);
    assert_eq!(t.due(16.9), []);
    assert_eq!(t.due(17.0), [Step::RewardsOut]);
    assert_eq!(t.due(30.0), []);
    assert_eq!(Timers::open(&v, 0.0, None).model, None);
    assert_eq!(notes_y(800.0, 50.0, 20.0), 660.0);
    assert_eq!(rewards_y(50.0), 110.0);
}

/// The medal screen: hard mode's one model, else Cantha's or Elona's, and a
/// sequence a medal, of which hard mode's first is its own.
/// Fails when the continent is not read, or hard mode's sequences serve normal
/// mode.
#[test]
fn the_medal_picks_its_model_and_sequence() {
    let of = |medal, continent, hard| {
        let a = Animation::medal(medal, continent, hard);
        (a.model, a.sequence)
    };
    assert_eq!(of(1, 2, false), (175_190, 0x31e4_da33));
    assert_eq!(of(2, 2, false), (175_190, 0x3637_5250));
    assert_eq!(of(3, 4, false), (229_493, 0x3000_a470));
    assert_eq!(of(1, 5, false), (229_493, 0x31e4_da33));
    assert_eq!(of(1, 2, true), (293_044, 0xeed5_9343));
    assert_eq!(of(3, 4, true), (293_044, 0x3000_a470));
}

/// A mission without medals: which part was gained, beside which held.
/// Fails when the parts held are not read.
#[test]
fn the_parts_pick_their_sequence() {
    let of = |gained, held, hard| {
        let a = Animation::parts(gained, held, hard);
        (a.model, a.sequence)
    };
    assert_eq!(of(1, 0, false), (9_179, 0xeed5_9343));
    assert_eq!(of(1, 3, false), (9_179, 0xcb8a_2e7f));
    assert_eq!(of(2, 0, false), (9_179, 0xeffc_3528));
    assert_eq!(of(2, 3, false), (9_179, 0xb238_44d1));
    assert_eq!(of(1, 0, true), (293_044, 0xeed5_9343));
    assert_eq!(of(2, 0, true), (293_044, 0xeffc_3528));
    assert_eq!(of(2, 1, true), (293_044, 0x3637_5250));
}

/// `150`: the record `{4, c, e, d}`, none without experience and skill
/// points, and a chat line for each part gained before the rewards'.
/// Fails when the parts' lines are left out, or `d` and `e` are not swapped.
#[test]
fn a_mission_without_medals_says_its_parts_and_rewards() {
    let bare = Completion::mission_parts([2, 3, 0, 0, 0], false);
    assert_eq!((bare.blurb(), bare.rewards.len()), (None, 0));
    assert_eq!(bare.chat_lines(), [encode_u32(0x4d4)]);
    let both = Completion::mission_parts([3, 0, 10, 20, 30], false);
    assert_eq!(both.rewards[0].values, [10, 30, 20]);
    let blurb = both.blurb().expect("rewards");
    assert_eq!(
        both.chat_lines(),
        [encode_u32(0x4d3), encode_u32(0x4d4), blurb]
    );
}

/// `151`: the screen's one text holds a row for each medal under a head;
/// the chat has the notes and a line a row, without the head, with the
/// mission's name. A medal there is not has no row.
/// Fails when the chat is given the screen's text, or the unknown medal is
/// kept.
#[test]
fn a_medal_list_has_a_row_each() {
    let row = |medal, values| RewardRecord { medal, values };
    let rows = vec![row(1, [5, 6, 7]), row(9, [1, 1, 1]), row(3, [8, 9, 10])];
    let c = Completion::medal(3, (2, false), vec![0x108], rows, Some(0x20));
    let n = |v: u32| encode_u32(v);
    let line = |id, [a, b, c]: [u32; 3], name| {
        [
            n(id),
            vec![0x101],
            n(a),
            vec![0x102],
            n(b),
            vec![0x103],
            n(c),
            vec![0x10a],
            n(name),
            vec![1],
        ]
        .concat()
    };
    let gap = [vec![2], n(2), vec![2]].concat();
    assert_eq!(
        c.blurb(),
        Some(
            [
                n(0x835f),
                gap.clone(),
                line(0x835e, [5, 6, 7], 0x8361),
                gap,
                line(0x835e, [8, 9, 10], 0x8362),
            ]
            .concat()
        )
    );
    let said = |values, name| [line(0x8360, values, name), vec![0x10b], n(0x20), vec![1]].concat();
    assert_eq!(
        c.chat_lines(),
        [
            vec![0x108],
            said([5, 6, 7], 0x8361),
            said([8, 9, 10], 0x8362)
        ]
    );
    let none = Completion::medal(1, (4, true), vec![0x108], Vec::new(), None);
    assert_eq!((none.blurb(), none.chat_lines()), (None, vec![vec![0x108]]));
}
