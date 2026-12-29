use super::{ChatCommand, ToggleAction, WINDOWS, matching_windows, mode_order, parse, toggled};
use crate::options::{EdenPref, value};

fn u(s: &str) -> Vec<u16> {
    s.encode_utf16().collect()
}

/// The table's names parse to their commands; any other line (a chat line,
/// another command, a near miss) is not one of them. Catches a prefix match on
/// the command name or a lost alias.
#[test]
fn the_commands_parse_and_other_lines_do_not() {
    assert_eq!(parse(&u("/tick")), Some(ChatCommand::Tick));
    assert_eq!(parse(&u("/hm")), Some(ChatCommand::Mode(true)));
    assert_eq!(parse(&u("/hardmode")), Some(ChatCommand::Mode(true)));
    assert_eq!(parse(&u("/nm")), Some(ChatCommand::Mode(false)));
    assert_eq!(parse(&u("/normalmode")), Some(ChatCommand::Mode(false)));
    assert_eq!(parse(&u("/leave")), Some(ChatCommand::Leave));
    assert_eq!(parse(&u("/morale")), Some(ChatCommand::Morale));
    assert_eq!(parse(&u("/call")), Some(ChatCommand::Call));
    assert_eq!(parse(&u("/afk back soon")), Some(ChatCommand::Afk));
    for other in ["hello", "/ticks", "/age", "/tic", "#tick", "/"] {
        assert_eq!(parse(&u(other)), None, "{other}");
    }
}

/// `/quest` is `CmdPingQuest`'s (`{L"quest", CmdPingQuest}`); `/bug` (OURS)
/// arms the triage capture. Any case, arguments ignored; a near miss is a chat
/// line that goes on. Catches an arm lost (the line would go to the server) or
/// a prefix match.
#[test]
fn slash_quest_and_slash_bug_parse_and_their_near_misses_do_not() {
    for (command, lines, near) in [
        (
            ChatCommand::Quest,
            ["/quest", "/Quest", "/quest now please"],
            ["/quests", "/ques", "#quest", "quest"],
        ),
        (
            ChatCommand::Bug,
            ["/bug", "/BUG", "/bug the tree is black"],
            ["/bugs", "/bu", "#bug", "bug"],
        ),
    ] {
        for line in lines {
            assert_eq!(parse(&u(line)), Some(command.clone()), "{line}");
        }
        for other in near {
            assert_eq!(parse(&u(other)), None, "{other}");
        }
    }
}

/// `CmdDropBuff` / `CmdVolume`: a number parses; a missing or bad one is
/// the syntax line; the volume's pref names and ceiling. Catches a volume past
/// 100 taken or a pref name swapped.
#[test]
fn dropbuff_and_volume_take_their_arguments() {
    assert_eq!(
        parse(&u("/dropbuff 268")),
        Some(ChatCommand::DropBuff(Some(268)))
    );
    assert_eq!(parse(&u("/dropbuff")), Some(ChatCommand::DropBuff(None)));
    assert_eq!(parse(&u("/dropbuff x")), Some(ChatCommand::DropBuff(None)));
    assert_eq!(
        parse(&u("/volume 40")),
        Some(ChatCommand::Volume(Some((value::VOL_MASTER, 40))))
    );
    for (name, pref) in [
        ("music", value::VOL_MUSIC),
        ("background", value::VOL_BACKGROUND),
        ("effects", value::VOL_EFFECT),
        ("dialog", value::VOL_DIALOG),
        ("ui", value::VOL_UI),
    ] {
        assert_eq!(
            parse(&u(&format!("/volume {name} 100"))),
            Some(ChatCommand::Volume(Some((pref, 100))))
        );
    }
    assert_eq!(parse(&u("/volume 101")), Some(ChatCommand::Volume(None)));
    assert_eq!(parse(&u("/volume sfx 5")), Some(ChatCommand::Volume(None)));
    assert_eq!(parse(&u("/volume")), Some(ChatCommand::Volume(None)));
}

/// `CmdShow` / `CmdHide` / `CmdToggle`: the last word sets the action and
/// is dropped; `MatchingWindows` matches the first word as a lowercase
/// prefix, `all` everything, no name nothing. Catches a whole-name match, a
/// kept action word, or a case-sensitive match.
#[test]
fn show_hide_and_toggle_match_windows_by_prefix() {
    let t = |s: &str| parse(&u(s));
    assert_eq!(
        t("/show Daily"),
        Some(ChatCommand::Toggle {
            name: Some("daily".to_owned()),
            action: ToggleAction::On
        })
    );
    assert_eq!(
        t("/toggle pcons off"),
        Some(ChatCommand::Toggle {
            name: Some("pcons".to_owned()),
            action: ToggleAction::Off
        })
    );
    assert_eq!(
        t("/toggle title tracker"),
        Some(ChatCommand::Toggle {
            name: Some("title".to_owned()),
            action: ToggleAction::Toggle
        })
    );
    assert_eq!(
        matching_windows(Some("d")),
        [
            EdenPref::DailyQuestsWindow,
            EdenPref::DamageWindow,
            EdenPref::DayNightWindow,
            EdenPref::DistanceWidget,
            EdenPref::DoorMonitorWindow,
            EdenPref::DropTrackerWindow,
        ]
    );
    assert_eq!(
        matching_windows(Some("party s")),
        [EdenPref::PartySearchWindow, EdenPref::SkillStatsWindow]
    );
    assert_eq!(
        matching_windows(Some("party se")),
        [EdenPref::PartySearchWindow]
    );
    // The main window's windows match too (`/show armory`),
    // each switch once; no name is the main window (no agent explorer).
    assert_eq!(matching_windows(Some("armory")), [EdenPref::ArmoryWindow]);
    assert_eq!(matching_windows(Some("agent")), []);
    assert_eq!(matching_windows(Some("pcons")), [EdenPref::PconsWindow]);
    let all = matching_windows(Some("all"));
    assert!(all.len() > WINDOWS.len() && all.contains(&EdenPref::ArmoryWindow));
    assert_eq!(matching_windows(None), [EdenPref::MainWindow]);
    assert!(matching_windows(Some("")).is_empty(), "`/toggle` alone");
    assert!(
        matching_windows(Some("quests")).is_empty(),
        "a prefix, not a part"
    );
    assert!(toggled(ToggleAction::Toggle, false));
    assert!(!toggled(ToggleAction::Toggle, true));
    assert!(toggled(ToggleAction::On, true));
    assert!(!toggled(ToggleAction::Off, true));
}

/// `/hm` only when unlocked, either only on a change (GWCA `SetHardMode`).
/// Catches `/hm` locked sent, or a resend of the mode in force.
#[test]
fn the_mode_goes_only_when_it_changes_and_hard_mode_is_unlocked() {
    assert_eq!(mode_order(true, false, true), Some(true));
    assert_eq!(mode_order(true, false, false), None, "locked");
    assert_eq!(mode_order(true, true, true), None, "already");
    assert_eq!(mode_order(false, true, false), Some(false));
    assert_eq!(mode_order(false, false, true), None, "already");
}

/// `/useskill` is a command (`L"useskill"` in the table): its argument, or
/// the syntax line without one. Catches the line sent as chat.
#[test]
fn useskill_is_a_command() {
    use crate::qol::use_skill::UseSkillArg;
    assert_eq!(
        parse(&u("/useskill 3")),
        Some(ChatCommand::UseSkill(Some(UseSkillArg::Slot(3))))
    );
    assert_eq!(
        parse(&u("/UseSkill Stop")),
        Some(ChatCommand::UseSkill(Some(UseSkillArg::Stop)))
    );
    assert_eq!(parse(&u("/useskill")), Some(ChatCommand::UseSkill(None)));
    assert_eq!(parse(&u("/useskills 3")), None);
}

/// `/tp`, `/to` and `/travel` are `CmdTP` with their words.
/// Catches the line sent as chat.
#[test]
fn tp_is_a_command() {
    let words = |w: &[&str]| w.iter().map(|&s| s.to_owned()).collect::<Vec<_>>();
    assert_eq!(
        parse(&u("/tp doa ae1")),
        Some(ChatCommand::Travel(words(&["doa", "ae1"])))
    );
    assert_eq!(
        parse(&u("/TO la")),
        Some(ChatCommand::Travel(words(&["la"])))
    );
    assert_eq!(parse(&u("/travel")), Some(ChatCommand::Travel(Vec::new())));
}

/// `OnSendChat` — a `/` line whose rest, lowercased,
/// equals an alias fires it (every match, in order; an alias with
/// capitals never; a one-unit command never); its lines split at newlines,
/// each of two units or more. Fails without the lowercasing, or when it stops
/// at the first match.
#[test]
fn an_alias_matches_its_whole_lowercased_line() {
    use super::{CommandAlias, alias_lines, command_aliases, matching_aliases};
    let rows: Vec<crate::qol::lists::Row> = [
        ("ff", "/resign"),
        ("Gh", "/tp gh"),
        ("ff", "#gg\n\n!\n#bye"),
        ("x", "/"),
    ]
    .iter()
    .map(|&(a, c)| vec![a.to_owned(), c.to_owned()])
    .collect();
    let aliases: Vec<CommandAlias> = command_aliases(&rows);
    assert_eq!(matching_aliases(&u("/FF"), &aliases), [0, 2]);
    assert_eq!(matching_aliases(&u("/gh"), &aliases), [0_usize; 0]);
    assert_eq!(matching_aliases(&u("/ff now"), &aliases), [0_usize; 0]);
    assert_eq!(matching_aliases(&u("/x"), &aliases), [0_usize; 0]);
    assert_eq!(matching_aliases(&u("ff"), &aliases), [0_usize; 0]);
    let lines = alias_lines(&aliases[2]);
    assert_eq!(lines, [u("#gg"), u("#bye")]);
}

/// `/pingitem`, `/hero` and `/dropitem` parse as GWToolbox's
/// commands read their words. Fails when `armor`'s slot order changes.
#[test]
fn pingitem_hero_and_dropitem_parse_as_gwtoolbox() {
    use super::HeroOrder;
    use crate::qol::item_ping::{PART_BOTH, PART_DESC, PART_NAME};
    assert_eq!(
        parse(&u("/pingitem")),
        Some(ChatCommand::PingItem(Err(None)))
    );
    assert_eq!(
        parse(&u("/pingitem Weapons")),
        Some(ChatCommand::PingItem(Ok(vec![
            (1, PART_BOTH),
            (2, PART_BOTH)
        ])))
    );
    assert_eq!(
        parse(&u("/pingitem armor")),
        Some(ChatCommand::PingItem(Ok(vec![
            (5, PART_DESC),
            (3, PART_DESC),
            (7, PART_DESC),
            (4, PART_DESC),
            (6, PART_DESC)
        ])))
    );
    assert_eq!(
        parse(&u("/pingitem costume")),
        Some(ChatCommand::PingItem(Ok(vec![
            (8, PART_NAME),
            (9, PART_NAME)
        ])))
    );
    assert_eq!(
        parse(&u("/pingitem hat")),
        Some(ChatCommand::PingItem(Err(Some("hat".to_owned()))))
    );
    assert_eq!(parse(&u("/hero")), Some(ChatCommand::Hero(None)));
    assert_eq!(
        parse(&u("/hero guard 2 silent")),
        Some(ChatCommand::Hero(Some(HeroOrder::Behaviour {
            mode: 1,
            index: Some(2)
        })))
    );
    assert_eq!(
        parse(&u("/hero target")),
        Some(ChatCommand::Hero(Some(HeroOrder::Target { index: None })))
    );
    assert_eq!(parse(&u("/hero dance")), Some(ChatCommand::Hero(None)));
    assert_eq!(
        parse(&u("/dropitem 921 10")),
        Some(ChatCommand::DropItem(Some((921, 10))))
    );
    assert_eq!(
        parse(&u("/dropitem 921")),
        Some(ChatCommand::DropItem(Some((921, 0))))
    );
    assert_eq!(parse(&u("/dropitem 0")), Some(ChatCommand::DropItem(None)));
    assert_eq!(
        parse(&u("/dropitem 921 70000")),
        Some(ChatCommand::DropItem(None))
    );
}

/// `/fps` and `/resize` as `CmdFps` / `CmdResize` read them. `/fps`
/// alone shows; a number is clamped to 15-400 with 0 kept; anything else is
/// the syntax line. `/resize` takes exactly two integers (negatives parse, as
/// `ParseInt`); one, three or a word is the syntax line.
#[test]
fn fps_and_resize_parse_as_gwtoolbox_reads_them() {
    use super::{FpsArg, fps_limit};
    assert_eq!(parse(&u("/fps")), Some(ChatCommand::Fps(FpsArg::Show)));
    assert_eq!(
        parse(&u("/fps 30")),
        Some(ChatCommand::Fps(FpsArg::Set(30)))
    );
    assert_eq!(parse(&u("/FPS 0")), Some(ChatCommand::Fps(FpsArg::Set(0))));
    assert_eq!(parse(&u("/fps 5")), Some(ChatCommand::Fps(FpsArg::Set(15))));
    assert_eq!(
        parse(&u("/fps 1000")),
        Some(ChatCommand::Fps(FpsArg::Set(400)))
    );
    assert_eq!(parse(&u("/fps sixty")), Some(ChatCommand::Fps(FpsArg::Bad)));
    assert_eq!(
        (fps_limit(1), fps_limit(15), fps_limit(400), fps_limit(401)),
        (15, 15, 400, 400)
    );
    assert_eq!(
        parse(&u("/resize 800 600")),
        Some(ChatCommand::Resize(Some((800, 600))))
    );
    assert_eq!(
        parse(&u("/resize -5 10")),
        Some(ChatCommand::Resize(Some((-5, 10))))
    );
    assert_eq!(parse(&u("/resize 800")), Some(ChatCommand::Resize(None)));
    assert_eq!(
        parse(&u("/resize 800 600 1")),
        Some(ChatCommand::Resize(None))
    );
    assert_eq!(
        parse(&u("/resize wide 600")),
        Some(ChatCommand::Resize(None))
    );
}

/// The appended commands parse as GWToolbox's
/// table names them: both `/chest` words, `/addhero`'s whole lowercased rest, `/load`'s and
/// `/pingbuild`'s words. **Fails if** a word is lost or the rest is not joined.
#[test]
fn the_chest_addhero_load_and_pingbuild_commands_parse() {
    assert_eq!(parse(&u("/chest")), Some(ChatCommand::Chest));
    assert_eq!(parse(&u("/Xunlai")), Some(ChatCommand::Chest));
    assert_eq!(
        parse(&u("/addhero Master of Whispers")),
        Some(ChatCommand::AddHero(Some("master of whispers".to_owned())))
    );
    assert_eq!(
        parse(&u("/addhenchman")),
        Some(ChatCommand::AddHenchman(None))
    );
    assert_eq!(
        parse(&u("/load mybuild 2")),
        Some(ChatCommand::Load(vec![
            "mybuild".to_owned(),
            "2".to_owned()
        ]))
    );
    assert_eq!(
        parse(&u("/pingbuild a b")),
        Some(ChatCommand::PingBuild(vec!["a".to_owned(), "b".to_owned()]))
    );
}

/// `/scwiki` keeps its words; `/hom` keeps the rest of the
/// line as typed (`GetRemainingArgsWstr`), case and inner spacing too.
#[test]
fn scwiki_and_hom_parse_their_arguments() {
    assert_eq!(parse(&u("/scwiki")), Some(ChatCommand::ScWiki(Vec::new())));
    assert_eq!(
        parse(&u("/SCWiki ursan  blessing")),
        Some(ChatCommand::ScWiki(vec![
            "ursan".to_owned(),
            "blessing".to_owned()
        ]))
    );
    assert_eq!(parse(&u("/hom")), Some(ChatCommand::Hom(String::new())));
    assert_eq!(
        parse(&u("/hom me")),
        Some(ChatCommand::Hom("me".to_owned()))
    );
    assert_eq!(
        parse(&u("/hom Ann  Example")),
        Some(ChatCommand::Hom("Ann  Example".to_owned()))
    );
}

/// **`/hero <behaviour> <name>` names a hero** (`CmdHeroBehaviour`
/// 935: the second word not a number), the search lowercased, `silent`
/// dropped; a number stays the index arm; a bad behaviour with a name is
/// still the syntax line. Catches a name read as the syntax line, or a number
/// taken for a name.
#[test]
fn hero_takes_a_name() {
    use super::HeroOrder;
    assert_eq!(
        parse(&u("/hero guard Koss silent")),
        Some(ChatCommand::HeroNamed {
            order: HeroOrder::Behaviour {
                mode: 1,
                index: None
            },
            search: "koss".to_owned(),
        })
    );
    assert_eq!(
        parse(&u("/hero target Dun")),
        Some(ChatCommand::HeroNamed {
            order: HeroOrder::Target { index: None },
            search: "dun".to_owned(),
        })
    );
    assert_eq!(
        parse(&u("/hero attack 3")),
        Some(ChatCommand::Hero(Some(HeroOrder::Behaviour {
            mode: 0,
            index: Some(3)
        })))
    );
    assert_eq!(parse(&u("/hero dance Koss")), Some(ChatCommand::Hero(None)));
}

/// `/pc` joins its words with one space (`CmdPricecheck` 165–171); without any,
/// the syntax line.
///
/// Fails when only the first word is kept.
#[test]
fn pc_joins_its_words() {
    assert_eq!(parse(&u("/pc")), Some(ChatCommand::PriceCheck(None)));
    assert_eq!(
        parse(&u("/pc  glob of   ectoplasm")),
        Some(ChatCommand::PriceCheck(Some(
            "glob of ectoplasm".to_owned()
        )))
    );
}
