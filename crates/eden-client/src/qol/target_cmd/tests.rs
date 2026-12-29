//! `/target`'s parse and searches.

use super::*;

fn words(line: &str) -> Vec<String> {
    line.split_whitespace().map(str::to_owned).collect()
}

/// `CmdTarget`'s branches, in its order. Fails when the `nearest` word does not
/// move the filter to the second argument.
#[test]
fn the_target_words_parse_as_cmd_target() {
    assert_eq!(parse(&[]), TargetCommand::Syntax);
    assert_eq!(parse(&words("EE")), TargetCommand::Ee);
    assert_eq!(parse(&words("hos")), TargetCommand::Vipers);
    assert_eq!(
        parse(&words("nearest enemy")),
        TargetCommand::Nearest {
            flags: ENEMIES,
            query: Query::Nearest
        }
    );
    assert_eq!(
        parse(&words("closest")),
        TargetCommand::Nearest {
            flags: ANY_LIVING_NPC,
            query: Query::Nearest
        },
        "no second word: npc"
    );
    assert_eq!(
        parse(&words("gadget 6062")),
        TargetCommand::Nearest {
            flags: GADGETS,
            query: Query::Model {
                model: 6062,
                index: 0
            }
        }
    );
    assert_eq!(
        parse(&words("1234 2")),
        TargetCommand::Nearest {
            flags: ANY_LIVING_NPC,
            query: Query::Model {
                model: 1234,
                index: 2
            }
        }
    );
    assert_eq!(
        parse(&words("Merchant|Xunlai")),
        TargetCommand::Nearest {
            flags: ANY_LIVING_NPC,
            query: Query::Name(vec!["merchant".to_owned(), "xunlai".to_owned()])
        }
    );
    assert_eq!(parse(&words("getid")), TargetCommand::GetId);
    assert_eq!(
        parse(&words("priority 2")),
        TargetCommand::Priority(Some("2".to_owned()))
    );
    assert_eq!(parse(&words("priority")), TargetCommand::Priority(None));
}

/// `TargetNearest`: the nearest matching within the compass, or the n-th
/// by agent order; a model id filters.
#[test]
fn nearest_and_indexed_follow_target_nearest() {
    let a = |id, x: f32, model, matches| Agent {
        id,
        position: [x, 0.0],
        model,
        matches,
    };
    let agents = [
        a(1, 300.0, 7, true),
        a(2, 100.0, 8, true),
        a(3, 50.0, 7, false),
        a(4, 6000.0, 7, true),
    ];
    assert_eq!(nearest([0.0, 0.0], &agents, 0, 0), Some(2));
    assert_eq!(
        nearest([0.0, 0.0], &agents, 7, 0),
        Some(1),
        "model 7, matching"
    );
    assert_eq!(
        nearest([0.0, 0.0], &agents, 7, 2),
        Some(4),
        "second model-7 match by order"
    );
    assert_eq!(nearest([0.0, 0.0], &agents, 9, 0), None);
}

/// `SearchAgent::Update`: any term, case-folded, the nearest; vipers and EE
/// pick by angle within the spellcast range.
#[test]
fn names_and_angles_pick_as_gwtoolbox() {
    let ag = |id, pos| Agent {
        id,
        position: pos,
        model: 0,
        matches: true,
    };
    let named = vec![
        (ag(1, [500.0, 0.0]), "Xunlai Agent".to_owned()),
        (ag(2, [200.0, 0.0]), "Merchant".to_owned()),
    ];
    let terms = vec!["xunlai".to_owned()];
    assert_eq!(nearest_named([0.0, 0.0], &named, &terms), Some(1));
    // Facing +x (0 rad): `GetAngle(me - agent)` is 180° for an agent ahead,
    // 0° for one behind.
    let behind = [ag(5, [-300.0, 0.0])];
    assert_eq!(vipers([0.0, 0.0], 0.0, &behind), Some(5));
    let ahead = [ag(6, [300.0, 0.0])];
    assert_eq!(
        ee([0.0, 0.0], 0.0, &ahead),
        Some(6),
        "EE wants 180° from the facing"
    );
    assert_eq!(vipers([0.0, 0.0], 0.0, &ahead), None);
}

/// `priority N` counts players and their heroes in GWToolbox's
/// order; a hero's number gives nothing. Fails when heroes are counted before
/// their player.
#[test]
fn priority_member_counts_players_then_their_heroes() {
    let players = [(10, 500), (11, 600)];
    let owners = [10, 11, 10];
    assert_eq!(priority_member(&players, &owners, 1), Some(500));
    assert_eq!(priority_member(&players, &owners, 2), None);
    assert_eq!(priority_member(&players, &owners, 4), Some(600));
    assert_eq!(priority_member(&players, &[], 2), Some(600));
    assert_eq!(priority_member(&players, &[], 3), None);
}
