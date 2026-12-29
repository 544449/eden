//! `/transmo` against GWToolbox's parse (`TransmoModule.cpp`).

#![allow(clippy::expect_used, clippy::unwrap_used, reason = "test fixtures")]

use super::*;

fn u(s: &str) -> Vec<u16> {
    s.encode_utf16().collect()
}

fn ok(line: &str) -> Command {
    parse(&u(line)).expect("a transmo line").expect("accepted")
}

fn refused(line: &str) -> Refusal {
    parse(&u(line))
        .expect("a transmo line")
        .expect_err("refused")
}

/// The four words are commands; anything else is not.
#[test]
fn only_the_four_words_are_transmo_commands() {
    for line in ["/transmos", "transmo", "/trans", "/hideme", "hello"] {
        assert!(parse(&u(line)).is_none(), "{line}");
    }
    assert_eq!(ok("/transmo").who, Who::Me);
    assert_eq!(ok("/TransmoTarget charr").who, Who::Target);
    assert_eq!(ok("/transmoparty").who, Who::Party);
    assert_eq!(ok("/transmoagent 42 charr").who, Who::Agent(42));
}

/// `ParseTransmoArgs`: `reset` by prefix, a list name by substring (the
/// first match: `destroyer` before `destroyer2`), a trailing scale in
/// 6..=255; an unknown name or a bad scale refused.
#[test]
fn the_arguments_parse_as_gwtoolboxs() {
    assert_eq!(ok("/transmo").what, What::TargetClass);
    assert_eq!(ok("/transmo resetall").what, What::Reset);
    let charr = ok("/transmo charr");
    assert_eq!(charr.what, What::Model(DEFAULT_LIST[0]));
    assert_eq!(charr.scale, None);
    match ok("/transmo destroy 80").what {
        What::Model(e) => assert_eq!((e.name, e.npc_id), ("destroyer", 312)),
        other => panic!("{other:?}"),
    }
    assert_eq!(ok("/transmo destroyer 80").scale, Some(80));
    assert_eq!(ok("/transmo moa 0xff").scale, Some(255));
    assert_eq!(refused("/transmo nosuchnpc"), Refusal::Unknown);
    assert_eq!(refused("/transmo charr 5"), Refusal::Unknown);
    assert_eq!(refused("/transmo charr 256"), Refusal::Unknown);
    // A scale alone: not built; `add`: the target in.
    assert_eq!(refused("/transmo 100"), Refusal::Unsupported);
    assert_eq!(refused("/transmo 300"), Refusal::Unknown);
    assert_eq!(ok("/transmo add").what, What::AddTarget);
    assert_eq!(orders(&ok("/transmo add"), &[7], Some(5)), []);
    // `/transmotarget` needs an argument; `/transmoagent` an id and one.
    assert_eq!(refused("/transmotarget"), Refusal::Unknown);
    assert_eq!(refused("/transmoagent 42"), Refusal::Unknown);
    assert_eq!(refused("/transmoagent x charr"), Refusal::Unknown);
    assert_eq!(ok("/transmoparty polar").what, What::Model(DEFAULT_LIST[8]));
}

/// `/transmo model NPC_ID MODEL_FILE_ID MODEL_FILE FLAGS [SCALE]`.
#[test]
fn model_takes_four_numbers() {
    let c = ok("/transmo model 4581 204020 245127 540 15");
    assert_eq!(
        c.what,
        What::Model(ListEntry {
            name: "",
            npc_id: 4581,
            model_file_id: 204_020,
            model_file_data: 245_127,
            flags: 540,
        })
    );
    assert_eq!(c.scale, Some(15));
    assert_eq!(refused("/transmo model 4581 204020"), Refusal::Unknown);
    assert_eq!(refused("/transmo model a b c d"), Refusal::Unknown);
}

/// `TransmoAgent`'s orders: a list class carries its files for the
/// session to create the record with; a reset is class 0; the target's
/// class needs an NPC target (a player is refused: no orders).
#[test]
fn the_orders_carry_the_class_and_its_files() {
    let me = [7];
    let charr = orders(&ok("/transmo charr"), &me, None);
    assert_eq!(
        charr,
        [TransmoOrder {
            agent: 7,
            class: 163,
            create: Some((0x0004_c409, 0)),
        }]
    );
    let reset = orders(&ok("/transmo reset"), &[7, 0, 9], None);
    assert_eq!(reset.len(), 2, "agent 0 skipped");
    assert!(reset.iter().all(|o| o.class == 0 && o.create.is_none()));
    let target = ok("/transmo");
    assert!(orders(&target, &me, None).is_empty(), "no NPC target");
    assert_eq!(orders(&target, &me, Some(55))[0].class, 55);
    assert_eq!(class_of(0x2000_0037), Some(0x37));
    assert_eq!(class_of(0x3000_0001), None, "a player");
    assert_eq!(class_of(5), None);
    assert_eq!(class_tag(163), 0x2000_00a3);
}

/// `TransmoAgent`: a known class is only overridden; an unknown one is
/// created from its files first (`86`, then `87` when it has a piece);
/// without files nothing happens; a reset never creates. Catches a known record
/// overwritten, the piece dropped, or an override to a class with no record.
#[test]
fn an_unknown_class_is_created_from_its_files_first() {
    let order = |class, create| TransmoOrder {
        agent: 7,
        class,
        create,
    };
    let over = |class| Step::Override { agent: 7, class };
    assert_eq!(steps(&order(163, Some((5, 0))), true), [over(163)]);
    assert_eq!(
        steps(&order(5, Some((277_573, 277_576))), false),
        [
            Step::CreateClass {
                tag: 0x2000_0005,
                model_file_id: 277_573
            },
            Step::Piece {
                tag: 0x2000_0005,
                file: 277_576
            },
            over(5),
        ]
    );
    assert_eq!(
        steps(&order(163, Some((9, 0))), false),
        [
            Step::CreateClass {
                tag: 0x2000_00a3,
                model_file_id: 9
            },
            over(163)
        ]
    );
    assert!(steps(&order(55, None), false).is_empty(), "no files");
    assert_eq!(steps(&order(0, None), false), [over(0)], "reset");
}

/// The built-in list is GWToolbox's twenty, in its order.
#[test]
fn the_list_is_gwtoolboxs() {
    let names: Vec<&str> = DEFAULT_LIST.iter().map(|e| e.name).collect();
    assert_eq!(
        names,
        [
            "charr",
            "reindeer",
            "gwenpre",
            "gwenchan",
            "eye",
            "zhu",
            "kuunavang",
            "beetle",
            "polar",
            "celepig",
            "mallyx",
            "bonedragon",
            "destroyer",
            "destroyer2",
            "koss",
            "smite",
            "dorian",
            "kanaxai",
            "skeletonic",
            "moa"
        ]
    );
    assert_eq!(find("dorian").map(|e| e.npc_id), Some(8299));
    assert_eq!(find("eye").map(|e| e.model_file_id), Some(0x9d07));
}

/// `/transmo <name>` reads the user's list (the Options
/// list editor's): a new row is found by a part of its name, a removed
/// built-in no more; an `int` cell goes as its word.
#[test]
fn the_user_list_names_the_models() {
    let rows: Vec<crate::qol::lists::Row> = [
        ["mymoa", "504", "100", "16689", "0", "-1"],
        ["polar", "313", "100", "277551", "277556", "98820"],
    ]
    .iter()
    .map(|r| r.iter().map(|&c| c.to_owned()).collect())
    .collect();
    let list = named(&rows);
    let got = parse_with(&u("/transmo ymo"), &list)
        .expect("a transmo line")
        .expect("accepted");
    let What::Model(e) = got.what else {
        panic!("a model: {got:?}");
    };
    assert_eq!((e.npc_id, e.model_file_id, e.flags), (504, 16689, u32::MAX));
    assert_eq!(
        parse_with(&u("/transmo charr"), &list),
        Some(Err(Refusal::Unknown)),
        "not in the user's list"
    );
}

/// `AddCurrentTargetToTransmoList`'s row — the
/// class id, its record (zeros without one), scale 100, the name
/// lowercased with `_` for spaces or `npc_<id>`; no target and a player
/// refused. The row reads back as the entry (`named`).
#[test]
fn add_target_makes_the_lists_row() {
    let npc = crate::agent_model::class_override::NPC_CLASS_TAG | 0x1f8; // model 504
    let record = ClassRecord {
        model_file_id: 16689,
        model_file_data: 7,
        flags: 98820,
    };
    let row = target_entry(Some(npc), Some(record), Some("Moa Bird")).expect("an NPC");
    assert_eq!(row, ["moa_bird", "504", "100", "16689", "7", "98820"]);
    let read = named(std::slice::from_ref(&row));
    assert_eq!(read[0].name, "moa_bird");
    assert_eq!(read[0].entry.npc_id, 504);
    assert_eq!(
        target_entry(Some(npc), None, None).expect("an NPC"),
        ["npc_504", "504", "100", "0", "0", "0"]
    );
    assert_eq!(target_entry(None, None, None), Err(AddRefusal::NoTarget));
    assert_eq!(
        target_entry(Some(0x3000_0005), None, Some("x")),
        Err(AddRefusal::NotNpc)
    );
}
