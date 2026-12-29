//! Chat commands part 1 (`/enter`, `/button`, `/chat`, `/duncan`,
//! `/tb`), the rules.

use super::{
    ChatCommand, EnterInputs, EnterPlan, TB_SYNTAX, TbCommand, ToggleAction, duncan, duncan_body,
    duncan_done, enter, enter_plan, parse, tb,
};
use crate::chat::ChatTab;

fn u(s: &str) -> Vec<u16> {
    s.encode_utf16().collect()
}

fn words(s: &str) -> Vec<String> {
    s.split(' ')
        .filter(|w| !w.is_empty())
        .map(str::to_owned)
        .collect()
}

/// The five commands parse with their words; `/chat`'s word is matched
/// exactly (`wcscmp`), `team` is the party tab; `/button` drops a label's
/// quotes. Catches a lost table entry or a case-folded channel.
#[test]
fn the_part_one_commands_parse() {
    assert_eq!(parse(&u("/enter")), Some(ChatCommand::Enter(None)));
    assert_eq!(
        parse(&u("/enter FoW")),
        Some(ChatCommand::Enter(Some("fow".to_owned())))
    );
    assert_eq!(
        parse(&u("/button \"BtnBuy\" BtnOk")),
        Some(ChatCommand::Button(vec![
            "BtnBuy".to_owned(),
            "BtnOk".to_owned()
        ]))
    );
    assert_eq!(parse(&u("/button")), Some(ChatCommand::Button(Vec::new())));
    assert_eq!(
        parse(&u("/chat team")),
        Some(ChatCommand::ChatTab(Some(ChatTab::Party)))
    );
    assert_eq!(
        parse(&u("/chat whisper")),
        Some(ChatCommand::ChatTab(Some(ChatTab::Whisper)))
    );
    assert_eq!(
        parse(&u("/chat Guild")),
        Some(ChatCommand::ChatTab(None)),
        "wcscmp"
    );
    assert_eq!(parse(&u("/chat")), Some(ChatCommand::ChatTab(None)));
    assert_eq!(parse(&u("/duncan please")), Some(ChatCommand::Duncan));
    assert_eq!(
        parse(&u("/tb")),
        Some(ChatCommand::Tb(TbCommand::Main(ToggleAction::Toggle)))
    );
    assert_eq!(parse(&u("/tbx")), None);
}

/// `/enter`: outside an outpost the outpost line; the four scroll outposts
/// take `fow` / `uw` (else the syntax line) whatever the flags and lead;
/// elsewhere the enter-button flags, then the lead, then the press.
/// Catches a lost guard or the guards out of GWToolbox's order.
#[test]
fn enter_follows_gwtoolboxs_guards_in_order() {
    let at = |map: u32, flags: u32, leader: bool| EnterInputs {
        outpost: true,
        map: Some(map),
        flags: Some(flags),
        leader,
    };
    let explorable = EnterInputs {
        outpost: false,
        ..at(1, 0x100, true)
    };
    assert_eq!(
        enter_plan(explorable, None),
        EnterPlan::Line(enter::FROM_OUTPOST)
    );
    for map in enter::SCROLL_MAPS {
        assert_eq!(
            enter_plan(at(map, 0, false), Some("fow")),
            EnterPlan::Scroll(enter::FOW_SCROLL)
        );
        assert_eq!(
            enter_plan(at(map, 0, false), Some("uw")),
            EnterPlan::Scroll(enter::UW_SCROLL)
        );
        assert_eq!(
            enter_plan(at(map, 0x100, true), None),
            EnterPlan::Line(enter::SCROLL_SYNTAX)
        );
    }
    assert_eq!(
        enter_plan(at(55, 0, true), None),
        EnterPlan::Line(enter::FROM_OUTPOST)
    );
    let no_info = EnterInputs {
        flags: None,
        ..at(55, 0, true)
    };
    assert_eq!(
        enter_plan(no_info, None),
        EnterPlan::Line(enter::FROM_OUTPOST)
    );
    assert_eq!(
        enter_plan(at(55, 0x100, false), None),
        EnterPlan::Line(enter::NOT_LEADING)
    );
    assert_eq!(
        enter_plan(at(55, 0x4_0000, true), Some("fow")),
        EnterPlan::Enter
    );
    assert_eq!(enter::STORAGE_SLOTS, 7..=15, "GWCA bags 8-16");
}

/// `/duncan`'s line: the name, " Status: ", then each step marked, or the
/// no-quest line; a done flag past the steps is ignored, a missing one is
/// open. Catches a wrong separator, mark or order.
#[test]
fn duncan_marks_each_step_in_order() {
    let line =
        |name: &str, done: Option<&[bool]>| String::from_utf16_lossy(&duncan_body(name, done));
    assert_eq!(
        line("The Quest", None),
        "The Quest Status: I don't have the quest!"
    );
    assert_eq!(
        line("Q", Some(&[true, false, true])),
        "Q Status: Thommis [\u{2705}], Rand [ ], Selvetarm [\u{2705}], Forgewight [ ], Duncan [ ]"
    );
    let long = "x".repeat(200);
    assert_eq!(duncan_body(&long, None).len(), duncan::SEND_CHAT_UNITS);
    assert_eq!(duncan_done("{sc}One{s}Two"), vec![true, false]);
    assert_eq!(duncan_done(""), Vec::<bool>::new());
}

/// Every command the `/tb` syntax line names does something in Eden, in the
/// line's order. Catches a line about an arm Eden does not have, or a profile
/// command told without its name.
#[test]
fn the_tb_syntax_line_names_only_what_eden_does() {
    let named: Vec<TbCommand> = TB_SYNTAX
        .lines()
        .map(|line| {
            let command = line.split('\'').nth(1).expect("a quoted command");
            tb(&words(command.strip_prefix("/tb ").expect("a /tb command")))
        })
        .collect();
    let profile = || Some("<profile>".to_owned());
    assert_eq!(
        named,
        [
            TbCommand::Windows {
                name: "<name>".to_owned(),
                action: ToggleAction::Toggle
            },
            TbCommand::Save(profile()),
            TbCommand::Load(profile()),
            TbCommand::Reset,
            TbCommand::ResetAll,
        ]
    );
}

/// `/tb`: one word is the main window's action, a GWToolbox-only arm, or
/// a window to flip; two words a window and its action; `save` / `load`
/// take a profile name as typed; the collapse arms are Eden's "not here"; `reset` has
/// its `all`; anything else is the syntax line. Catches `/tb hide` read as a window name, or a
/// profile save read as the syntax line.
#[test]
fn tb_reads_its_words_as_gwtoolbox() {
    assert_eq!(tb(&words("hide")), TbCommand::Main(ToggleAction::Off));
    assert_eq!(tb(&words("SHOW")), TbCommand::Main(ToggleAction::On));
    assert_eq!(tb(&words("reset")), TbCommand::Reset);
    assert_eq!(tb(&words("Reset ALL")), TbCommand::ResetAll);
    assert_eq!(tb(&words("reset pcons")), TbCommand::Syntax);
    for w in ["quit", "exit", "close", "mini", "maximize"] {
        assert_eq!(tb(&words(w)), TbCommand::NotPorted, "{w}");
    }
    assert_eq!(tb(&words("save")), TbCommand::Save(None));
    assert_eq!(tb(&words("LOAD")), TbCommand::Load(None));
    assert_eq!(
        tb(&words("load Raid")),
        TbCommand::Load(Some("Raid".to_owned()))
    );
    // A name with spaces reads back whole (a suggested one too).
    assert_eq!(
        tb(&words("save Raid  Night")),
        TbCommand::Save(Some("Raid Night".to_owned()))
    );
    assert_eq!(
        tb(&words("load hide")),
        TbCommand::Load(Some("hide".to_owned()))
    );
    assert_eq!(
        tb(&words("Pcons")),
        TbCommand::Windows {
            name: "pcons".to_owned(),
            action: ToggleAction::Toggle
        }
    );
    assert_eq!(
        tb(&words("all hide")),
        TbCommand::Windows {
            name: "all".to_owned(),
            action: ToggleAction::Off
        }
    );
    assert_eq!(tb(&words("pcons mini")), TbCommand::NotPorted);
    assert_eq!(
        tb(&words("save pure")),
        TbCommand::Save(Some("pure".to_owned()))
    );
    assert_eq!(tb(&words("pcons pure")), TbCommand::Syntax);
}
