//! The list against the parsers it describes, and the lookup.

#![allow(
    clippy::expect_used,
    clippy::indexing_slicing,
    clippy::panic,
    reason = "test fixtures"
)]

use std::collections::BTreeSet;

use super::{
    About, Arg, COMMANDS, Context, Kind, Need, Part, Side, Source, Suggestions, Value, rank,
    source_at, suggest,
};
use crate::chat::ChatTab;
use crate::eden_text::EdenText as T;
use crate::qol::chat_commands::{self, ChatCommand, FpsArg, TbCommand};
use crate::qol::{
    cam_cmd, cmds_part2, config_cmd, dialog, hide_names, lite_census, target_cmd, transmo,
};
use crate::{armory, chat::compose, timers};

fn units(s: &str) -> Vec<u16> {
    s.encode_utf16().collect()
}

/// Whether one of Eden's parsers, asked in the order the world asks them,
/// takes the line.
fn taken(line: &str) -> bool {
    let typed = units(line);
    timers::local_command(&typed).is_some()
        || dialog::parse_command(&typed).is_some()
        || hide_names::is_command(&typed)
        || transmo::parse(&typed).is_some()
        || chat_commands::parse(&typed).is_some()
        || compose::local_command(&typed, ChatTab::Whisper).is_some()
}

/// The string literals of `source` from `from` to the function's end,
/// comments left out: the words its match arms name.
fn words_in(source: &str, from: &str) -> Vec<String> {
    let body = source.split_once(from).expect("the parser").1;
    let body = body.split_once("\n}\n").expect("its end").0;
    body.lines()
        .filter(|l| !l.trim_start().starts_with("//"))
        .flat_map(|l| l.split('"').skip(1).step_by(2))
        .filter(|word| !word.trim().is_empty())
        .map(str::to_owned)
        .collect()
}

/// Every name of the list is taken by its parser, none marked as the
/// server's is, and `module` is the parser's. **Fails if** a command is listed
/// that Eden does not know, a parser starts to take a name the list gives to
/// the server, or a command of a module that is off would still be suggested.
#[test]
fn every_name_is_answered_by_the_side_it_is_listed_for() {
    let mut seen = BTreeSet::new();
    for c in COMMANDS {
        assert_ne!(c.names.len(), 0);
        let typed = units(&format!("/{}", c.names[0]));
        let module = chat_commands::parse(&typed).and_then(|p| p.module());
        assert_eq!(c.module, module, "/{}", c.names[0]);
        for name in c.names {
            assert!(seen.insert(*name), "/{name} is listed twice");
            let ours = matches!(c.side, Side::Eden | Side::Client);
            assert_eq!(taken(&format!("/{name}")), ours, "/{name}");
        }
    }
}

/// Every command word the parsers' own code names is in the list. The words
/// are read from the match arms, not from a copy. **Fails if** a command is
/// added to a parser and not to the list.
#[test]
fn every_word_of_the_parsers_is_listed() {
    let mut words = words_in(include_str!("../chat_commands.rs"), "pub fn parse(typed");
    assert!(words.len() > 60, "the arms are read");
    words.extend(words_in(
        include_str!("../hide_names.rs"),
        "pub fn is_command(",
    ));
    words.extend(words_in(
        include_str!("../../timers.rs"),
        "pub fn local_command(",
    ));
    words.push(dialog::COMMAND.to_owned());
    words.push(armory::ARMORY_COMMAND.to_owned());
    words.push(compose::WIKI_TOKEN.to_owned());
    words.push(compose::REPORT_TOKEN.to_owned());
    words.extend(compose::HELP_TOKENS.map(str::to_owned));
    words.extend(transmo::COMMANDS.map(|(name, _)| name.to_owned()));
    for word in words {
        assert!(super::find(&word).is_some(), "/{word} is not listed");
    }
}

/// A line its parser answers with its syntax, an error or nothing.
fn refused(line: &str) -> bool {
    let typed = units(line);
    if let Some(command) = dialog::parse_command(&typed) {
        return command == dialog::DialogCommand::Syntax;
    }
    if let Some(look) = transmo::parse(&typed) {
        return look.is_err();
    }
    if let Some(piece) = armory::parse_command(line) {
        return piece.is_err();
    }
    let Some(command) = chat_commands::parse(&typed) else {
        return !taken(line);
    };
    match command {
        ChatCommand::DropBuff(None)
        | ChatCommand::Volume(None)
        | ChatCommand::UseSkill(None)
        | ChatCommand::PingItem(Err(_))
        | ChatCommand::Hero(None)
        | ChatCommand::DropItem(None)
        | ChatCommand::Withdraw(None)
        | ChatCommand::Deposit(None)
        | ChatCommand::Title(Some(None))
        | ChatCommand::Fps(FpsArg::Bad)
        | ChatCommand::Resize(None)
        | ChatCommand::DisableHeroSkill(None)
        | ChatCommand::ChatTab(None)
        | ChatCommand::Tb(TbCommand::Syntax | TbCommand::NotPorted)
        | ChatCommand::Target(target_cmd::TargetCommand::Syntax)
        | ChatCommand::Cam(cam_cmd::CamCommand::Syntax) => true,
        ChatCommand::CustomMarker(args) => cmds_part2::custom_marker(&args).is_none(),
        ChatCommand::LiteCensus(args) => {
            !args.is_empty() && lite_census::parse(&args) == lite_census::CensusArg::One(None)
        }
        ChatCommand::Config(args) => config_cmd::run(&args, &|_| 0, &|_| 0)
            .lines
            .iter()
            .any(|l| l == config_cmd::SYNTAX),
        _ => false,
    }
}

/// A value that `kind` takes, for the arguments before and after the one
/// looked at.
fn example(kind: Kind) -> String {
    match kind {
        Kind::Words(words) => words[0].to_owned(),
        Kind::WordsOr(_, other) => example(*other),
        Kind::Number(low, _) => low.max(1).to_string(),
        Kind::Text => "on".to_owned(),
        Kind::Source(super::Source::Setting) => "keepchat".to_owned(),
        Kind::Source(super::Source::Transmo) => transmo::default_named()[0].name.clone(),
        Kind::Source(_) => "1".to_owned(),
        Kind::Sub(_, other) => other.first().map_or(String::new(), |a| example(a.kind)),
    }
}

/// `line` with an example for every argument of `args` that must be typed.
fn completed(line: &str, args: &[Arg]) -> String {
    let mut line = line.to_owned();
    for arg in args.iter().filter(|a| a.need != Need::Optional) {
        line.push(' ');
        line.push_str(&example(arg.kind));
    }
    line
}

/// Every fixed word at its place, and the ends of every range, through the
/// parser; `numbers` collects each one past the end.
fn check(line: &str, args: &'static [Arg], past: &mut Vec<String>) {
    let Some((arg, after)) = args.split_first() else {
        return;
    };
    let words = |words: &[&str]| {
        for word in words {
            let line = completed(&format!("{line} {word}"), after);
            assert!(!refused(&line), "{line}");
        }
    };
    let mut numbers = |low: u32, high: u32| {
        // No upper bound to show: each parser has its own.
        let last = if high == u32::MAX {
            low.saturating_add(1)
        } else {
            high
        };
        for n in [low, last] {
            let line = completed(&format!("{line} {n}"), after);
            assert!(!refused(&line), "{line}");
        }
        if let Some(over) = high.checked_add(1) {
            past.push(completed(&format!("{line} {over}"), after));
        }
    };
    match arg.kind {
        Kind::Words(w) => words(w),
        Kind::WordsOr(w, other) => {
            words(w);
            if let Kind::Number(low, high) = *other {
                numbers(low, high);
            }
        }
        Kind::Number(low, high) => numbers(low, high),
        Kind::Text | Kind::Source(_) => {}
        Kind::Sub(arms, other) => {
            for (word, next) in arms {
                let line = format!("{line} {word}");
                assert!(!refused(&completed(&line, next)), "{line}");
                check(&line, next, past);
            }
            check(line, other, past);
            return;
        }
    }
    check(&format!("{line} {}", example(arg.kind)), after, past);
}

/// Every fixed word and both ends of every range are taken, one past the end
/// is not, but for `/fps`, which keeps a larger number at its limit.
/// **Fails if** the list offers a word its parser refuses.
#[test]
fn every_listed_value_is_taken_by_its_parser() {
    for c in COMMANDS.iter().filter(|c| c.side == Side::Eden) {
        let name = c.names[0];
        let mut past = Vec::new();
        check(&format!("/{name}"), c.args, &mut past);
        for line in past {
            // `/load` counts its heroes in the world (`cmd_load`).
            if !matches!(name, "fps" | "load") {
                assert!(refused(&line), "{line}");
            }
        }
    }
}

/// `/climate` takes every climate, `auto` and `off`.
#[test]
fn every_climate_is_listed() {
    let climate = super::find("climate").expect("listed");
    let Kind::Words(words) = climate.args[0].kind else {
        panic!("fixed words");
    };
    for c in crate::weather::climate::CLIMATES {
        assert!(words.contains(&c.name().to_lowercase().as_str()));
    }
    assert_eq!(words.len(), crate::weather::climate::CLIMATES.len() + 2);
}

fn labels(found: &Suggestions) -> Vec<&str> {
    found.rows.iter().map(|r| r.label.as_str()).collect()
}

fn look(line: &str) -> Suggestions {
    suggest(line, &Context::default()).expect("something found")
}

#[test]
fn letters_in_order_find_a_command_and_the_best_match_comes_first() {
    assert_eq!(rank("hero", "hero"), Some(0));
    assert_eq!(rank("her", "hero"), Some(1));
    assert_eq!(rank("hero", "addhero"), Some(2));
    assert_eq!(rank("dhs", "disableheroskill"), Some(3));
    assert_eq!(rank("shd", "disableheroskill"), None);
    assert_eq!(labels(&look("/dhk")), ["/disableheroskill"]);
    assert_eq!(labels(&look("/HERO"))[..2], ["/hero", "/addhero"]);
    assert_eq!(suggest("/qqqq", &Context::default()), None);
}

/// The letters shown as found are the ones that find it.
///
/// Fails when the first letters that fit are taken instead of the closest.
#[test]
fn the_found_letters_are_the_closest_together() {
    let shown = |typed: &str, text: &str| -> String {
        let found = super::matched(typed, text);
        let mark = |(i, c)| if found.contains(&i) { c } else { '.' };
        text.chars().enumerate().map(mark).collect()
    };
    assert_eq!(shown("hero", "/addhero"), "....hero");
    assert_eq!(shown("heavy", "Heavy Rain"), "Heavy.....");
    assert_eq!(shown("dhs", "disableheroskill"), "d......h...s....");
    assert_eq!(shown("ab", "a-a-ab-b"), "....ab..");
    assert_eq!(shown("ac", "a-abc"), "..a.c");
    assert_eq!(shown("shd", "/hero"), ".....");
    assert_eq!(shown("", "/hero"), ".....");
    assert_eq!(look("/HERO").typed, "hero");
    assert_eq!(look("/weather hea").typed, "hea");
}

#[test]
fn another_name_shows_its_command() {
    let found = look("/travel");
    assert_eq!(found.rows[0].label, "/tp");
    assert_eq!(found.rows[0].by, Some("travel"));
    assert_eq!(found.rows[0].fill, "/tp ");
}

#[test]
fn a_slash_alone_lists_everything_with_the_emotes_last() {
    let found = look("/");
    assert_eq!(found.rows.len(), COMMANDS.len());
    let side = |label: &str| {
        super::find(label.trim_start_matches('/'))
            .expect("listed")
            .side
    };
    let first = found
        .rows
        .iter()
        .position(|r| side(&r.label) == Side::Emote)
        .expect("an emote");
    assert!(
        found.rows[first..]
            .iter()
            .all(|r| side(&r.label) == Side::Emote)
    );
}

#[test]
fn only_a_command_line_is_looked_up() {
    for line in ["", "hello", " /tp", "#/tp", "/nosuch ", "/tick "] {
        assert_eq!(suggest(line, &Context::default()), None, "{line}");
    }
}

#[test]
fn the_hint_follows_the_typed_arguments() {
    let at = |line: &str| look(line).hint.expect("a hint").current;
    assert_eq!(at("/hero "), Some(0));
    assert_eq!(at("/hero avoid "), Some(1));
    // The sound is left out: the number is the percent.
    assert_eq!(at("/volume 5"), Some(0));
    assert_eq!(at("/volume 50 "), None);
    assert_eq!(at("/volume music "), Some(1));
    // A long name stays in its argument.
    assert_eq!(at("/addhero master of "), Some(0));
    assert_eq!(at("/armory \"Elite Sunspear Raiment\" "), Some(1));
    let cam = look("/cam fog ").hint.expect("a hint");
    assert_eq!(cam.parts[0], Part::Word("fog"));
    assert_eq!(
        cam.parts[1],
        Part::Arg(T::CommandArgState, Need::Required, None)
    );
}

#[test]
fn an_arguments_words_are_found_and_filled_in() {
    let found = look("/hero gu");
    assert_eq!(labels(&found), ["guard"]);
    assert_eq!(found.rows[0].fill, "/hero guard ");
    assert_eq!(look("/cam fog o").rows[0].fill, "/cam fog on");
    // Past an argument that may be left out, the next one's words too.
    assert_eq!(labels(&look("/hero avoid ")), ["silent"]);
}

/// A row is sent as it is unless an argument that must be typed follows it;
/// a command that takes arguments never is, one without always.
///
/// Fails when a line is sent whatever follows it.
#[test]
fn a_row_with_an_argument_to_come_is_not_sent() {
    let context = Context {
        values: Some((Source::Condition, vec![Value::new("Heavy Rain")])),
        ..Context::default()
    };
    let first = |line: &str| {
        let found = suggest(line, &context).expect("something found");
        super::sendable(&found, &found.rows[0], &context)
    };
    assert!(first("/weather heavy"), "its state may be left out");
    assert!(first("/hero gu"));
    assert!(first("/cam fog o"), "the last argument");
    assert!(!first("/cam fo"), "its state must follow");
    assert!(!first("/weather"), "its arguments first");
    assert!(first("/tick"), "takes none");
}

/// What the player set: aliases are suggested as they are, hide the command
/// of their name, and a module that is off has none.
#[test]
fn the_players_aliases_and_switches_count() {
    let context = Context {
        aliases: vec![
            ("ff".to_owned(), "/resign".to_owned()),
            ("tp".to_owned(), "/tp gh".to_owned()),
            ("Never".to_owned(), "/age".to_owned()),
        ],
        off: vec![crate::options::EdenPref::CameraUnlockModule],
        ..Context::default()
    };
    let all = suggest("/", &context).expect("found");
    let all = labels(&all);
    assert!(all.contains(&"/ff") && !all.contains(&"/Never"));
    assert_eq!(all.iter().filter(|l| **l == "/tp").count(), 1);
    assert!(!all.contains(&"/cam"));
    let shown = format!("{:?}", suggest("/ff", &context));
    assert!(!shown.contains("resign") && !shown.contains("ff"));
}

/// `line` looked up with `values` of the list it is at.
fn with(line: &str, values: Vec<Value>) -> Suggestions {
    let source = source_at(line).expect("at a list");
    let context = Context {
        values: Some((source, values)),
        ..Context::default()
    };
    suggest(line, &context).expect("something found")
}

#[test]
fn the_list_a_line_is_at_is_named() {
    for (line, source) in [
        ("/tp ", Some(Source::Outpost)),
        ("/tp great temple", Some(Source::Outpost)),
        ("/hero guard ", Some(Source::PartyHero)),
        ("/hero ", None),
        ("/weather light r", Some(Source::Condition)),
        ("/addhero master of", Some(Source::Hero)),
        ("/pingbuild one two ", Some(Source::Build)),
        ("/target priority ", Some(Source::PartyMember)),
        ("/tb ", Some(Source::Window)),
        ("/config set eden k", Some(Source::Setting)),
        ("/transmo k", Some(Source::Transmo)),
        ("/load one ", None),
        ("/tp", None),
        ("hello ", None),
    ] {
        assert_eq!(source_at(line), source, "{line}");
    }
}

/// A name of several words is one argument: found by any part of it, filled
/// in whole, and once it is typed the next argument's turn.
#[test]
fn a_name_of_several_words_is_one_value() {
    let names = || {
        vec![
            Value::noted("gt", "Great Temple of Balthazar"),
            Value::new("Great Temple of Balthazar"),
            Value::new("Ascalon City"),
        ]
    };
    let found = with("/tp great TEM", names());
    assert_eq!(labels(&found), ["Great Temple of Balthazar", "gt"]);
    assert_eq!(found.rows[0].fill, "/tp Great Temple of Balthazar ");
    assert_eq!(found.rows[1].fill, "/tp gt ");
    let current = |line: &str| with(line, names()).hint.expect("a hint").current;
    assert_eq!(current("/tp great temple "), Some(0));
    assert_eq!(current("/tp great temple of balthazar "), Some(1));
    assert_eq!(current("/tp gt "), Some(1));
    // An Armory piece goes in quotes.
    let piece = with("/armory elite", vec![Value::new("Elite Mask")]);
    assert_eq!(piece.rows[0].fill, "/armory \"Elite Mask\" ");
    let piece = with("/armory \"elite m", vec![Value::new("Elite Mask")]);
    assert_eq!(piece.rows[0].fill, "/armory \"Elite Mask\" ");
}

/// A number is found by the name beside it.
#[test]
fn a_number_is_found_by_its_name() {
    let found = with("/hero guard ol", vec![Value::noted("2", "Olias")]);
    assert_eq!(labels(&found), ["2"]);
    assert_eq!(found.rows[0].fill, "/hero guard 2 ");
    assert_eq!(found.rows[0].about, About::Literal("Olias".to_owned()));
}

/// Every window and setting offered is one its commands take.
#[test]
fn edens_own_values_are_taken() {
    let windows = super::values::own(Source::Window).expect("Eden's own");
    assert!(windows.len() > 20);
    for w in &windows {
        assert_ne!(chat_commands::matching_windows(Some(w.word())), []);
    }
    let settings = super::values::own(Source::Setting).expect("Eden's own");
    for s in &settings {
        assert!(config_cmd::find(config_cmd::SECTION, s.word()).is_some());
        assert!(config_cmd::resolve(s.word()).is_ok(), "{}", s.word());
    }
    assert_ne!(look("/show ").rows, []);
    assert_ne!(look("/config set eden ").rows, []);
}

/// Names never reach a log through `Debug`. **Fails if** a derived `Debug`
/// takes the place of one that hides them.
#[test]
fn debug_holds_no_name() {
    let values = vec![Value::noted("Invented Name", "Other Invented")];
    let context = Context {
        values: Some((Source::Character, values.clone())),
        ..Context::default()
    };
    let found = suggest("/reroll inv", &context);
    assert_eq!(found.as_ref().map(|f| f.rows.len()), Some(1));
    let row = &found.as_ref().expect("found").rows;
    for shown in [
        format!("{values:?}"),
        format!("{context:?}"),
        format!("{found:?}"),
        format!("{row:?}"),
    ] {
        assert!(!shown.contains("nvented"), "{shown}");
    }
}

/// `/tb save` and `/tb load` list the saved profiles; a name with a space
/// is found from its start and filled in once. **Fails if** "raid ni" is
/// completed to "raid Raid Night".
#[test]
fn a_profiles_name_may_hold_a_space() {
    for command in ["save", "load"] {
        let saved = || vec![Value::new("Raid Night"), Value::new("Solo")];
        let all = with(&format!("/tb {command} "), saved());
        assert_eq!(labels(&all), ["Raid Night", "Solo"]);
        let line = format!("/tb {command} raid ni");
        let found = with(&line, saved());
        assert_eq!(labels(&found), ["Raid Night"]);
        assert_eq!(found.rows[0].fill, format!("/tb {command} Raid Night"));
    }
}

/// Each list offers only what its command takes for that very entry.
#[test]
fn the_lists_offer_only_what_their_commands_take() {
    use crate::qol::party_add;
    let words = |v: &[Value]| v.iter().map(|v| v.word().to_owned()).collect::<Vec<_>>();
    // "Ann" is inside "Joanna" later, so it finds its own; a profession's
    // name would add them all.
    let names = [(1, "Joanna"), (2, "Ann"), (3, "Warrior"), (4, "Ann")];
    let names = names.map(|(i, n)| (i, n.to_owned()));
    let offered = party_add::values(&names, |id| id != 1);
    assert_eq!(words(&offered), ["Ann"]);

    let list = transmo::default_named();
    let looks = transmo::values(&list);
    assert_ne!(looks, []);
    for look in &looks {
        let line = units(&format!("/transmo {}", look.word()));
        let parsed = transmo::parse(&line).expect("a command").expect("taken");
        assert!(
            matches!(parsed.what, transmo::What::Model(_)),
            "{}",
            look.word()
        );
    }

    let catalog = armory::Catalog::labelled().expect("the table");
    let pieces = catalog.values(1);
    assert_ne!(pieces, []);
    for piece in &pieces {
        assert!(catalog.find(1, piece.word()).is_some(), "{}", piece.word());
    }

    let mut weather = crate::weather::WeatherPrefs::default();
    weather.conditions[0].enabled = false;
    let off = weather.conditions[0].name.clone();
    let offered = words(&weather.values());
    assert!(!offered.is_empty() && !offered.contains(&off));

    let players = [(7, 70), (8, 80), (9, 90)];
    let owners = [7, 7, 9];
    let numbers = target_cmd::priority_numbers(&players, &owners);
    assert_eq!(numbers, [(1, 7), (4, 8), (5, 9)]);
    for (n, player) in numbers {
        let called = target_cmd::priority_member(&players, &owners, n);
        assert_eq!(called, Some(player * 10));
    }
}
