use super::{
    BubbleSpeaker, GOODBYES, Gates, Instance, MAX_TEXT_LENGTH, NpcSpeech, SpeechOrder, Switches,
    first_sentence, prepare,
};

fn on() -> Switches {
    Switches {
        on: true,
        ..Switches::default()
    }
}

const HERE: Gates = Gates {
    focused: true,
    instance: Instance::Outpost,
    volume: 80,
    speaker: (
        crate::web_feeds::tts::Race::Human,
        crate::web_feeds::tts::Gender::Male,
    ),
    voiced: true,
};

/// The extract first sentence: the earliest ending, an abbreviation's or an
/// initial's or a number's dot not an end, no ending → the whole text.
/// Catches the abbreviation, initial or decimal rule lost.
#[test]
fn the_first_sentence_follows_gwtoolbox_s_endings() {
    assert_eq!(
        first_sentence("  Hello there. How are you?"),
        "Hello there."
    );
    assert_eq!(first_sentence("Wait! Go."), "Wait!");
    assert_eq!(first_sentence("See Mr. Smith now"), "See Mr. Smith now");
    assert_eq!(first_sentence("Ask J. Doe; then go"), "Ask J. Doe;");
    assert_eq!(first_sentence("It costs 2.5 gold"), "It costs 2.5 gold");
    assert_eq!(first_sentence("No ending at all"), "No ending at all");
    assert_eq!(first_sentence(""), "");
}

/// The preprocess text for TTS: tags dropped, breaks as ". ", brackets and
/// parentheses dropped, punctuation and spaces folded, cut at 512 with
/// "...", nothing when only punctuation is left. Catches a tag spoken, an
/// unbounded text, or punctuation spoken alone.
#[test]
fn a_text_is_prepared_as_gwtoolbox_does() {
    assert_eq!(
        prepare("<c=@warning>Beware</c> (the dead) [loud]!!", false).as_deref(),
        Some("Beware !")
    );
    assert_eq!(
        prepare("Line one\nLine two", false).as_deref(),
        Some("Line one. Line two")
    );
    assert_eq!(
        prepare("First part. Second part.", true).as_deref(),
        Some("First part.")
    );
    assert_eq!(prepare("...", false), None);
    let long = "word ".repeat(200);
    let got = prepare(&long, false).expect("text");
    assert!(got.ends_with("..."), "{got}");
    assert!(got.chars().count() <= MAX_TEXT_LENGTH + 3);
}

/// Nothing is said while the master switch is off (the default), out of
/// focus, at volume 0, or in an outpost with that switch off.
/// Catches a line said while off or past a gate.
#[test]
fn nothing_is_said_while_off_or_gated() {
    let mut s = NpcSpeech::default();
    let mut out = Vec::new();
    assert!(
        !s.dialog(7, Switches::default(), &mut out),
        "off by default"
    );
    s.say(7, "Hello.", Switches::default(), HERE, &mut out);
    assert!(out.is_empty(), "expected none");
    for gates in [
        Gates {
            focused: false,
            ..HERE
        },
        Gates { volume: 0, ..HERE },
        Gates {
            instance: Instance::Loading,
            ..HERE
        },
    ] {
        assert!(s.dialog(8, on(), &mut out));
        s.say(8, "Hello.", on(), gates, &mut out);
    }
    let no_outposts = Switches {
        outposts: false,
        ..on()
    };
    assert!(s.dialog(9, no_outposts, &mut out));
    s.say(9, "Hello.", no_outposts, HERE, &mut out);
    assert!(
        !out.iter().any(|o| matches!(o, SpeechOrder::Say { .. })),
        "{out:?}"
    );
}

/// A dialog's line is said; the same speaker's next dialog stops it and is
/// said again unless `only_use_first_dialog`; a stale text is not said;
/// closing stops only with its switch; a map change stops. Catches each rule
/// dropped.
#[test]
fn dialogs_speak_and_stop_as_gwtoolbox_does() {
    let mut s = NpcSpeech::default();
    let mut out = Vec::new();
    assert!(s.dialog(5, on(), &mut out));
    s.say(5, "Hello there. More.", on(), HERE, &mut out);
    assert_eq!(
        out,
        [SpeechOrder::Say {
            agent: 5,
            text: "Hello there.".to_owned(),
            volume: 80,
            positional: false,
        }]
    );
    out.clear();
    let first_only = Switches {
        first_dialog: true,
        ..on()
    };
    assert!(!s.dialog(5, first_only, &mut out), "already open");
    assert_eq!(out, [SpeechOrder::Stop { agent: Some(5) }]);
    out.clear();
    s.say(5, "Again.", first_only, HERE, &mut out);
    assert!(out.is_empty(), "not the current line");
    assert!(s.dialog(5, on(), &mut out));
    s.closed(on(), &mut out);
    assert!(out.is_empty(), "stop_on_close off");
    assert!(s.dialog(6, on(), &mut out));
    let stop = Switches {
        stop_on_close: true,
        ..on()
    };
    s.closed(stop, &mut out);
    assert_eq!(out, [SpeechOrder::Stop { agent: Some(6) }]);
    out.clear();
    assert!(s.dialog(6, on(), &mut out));
    s.map_changed(&mut out);
    assert_eq!(out, [SpeechOrder::Stop { agent: None }]);
}

fn bubble_at(distance: f32) -> BubbleSpeaker {
    BubbleSpeaker {
        enemy: false,
        party: false,
        distance,
        instance: Instance::Outpost,
    }
}

/// GWToolbox's bubble rules: outposts on and explorables off by default,
/// party members off, within `Earshot`, an enemy with its switch; a decoded
/// bubble is said unless a dialog is open. Catches a switch or the range
/// ignored.
#[test]
fn a_bubble_is_spoken_by_the_bubble_switches() {
    let mut s = NpcSpeech::default();
    let sw = on();
    assert!(s.bubble(bubble_at(1000.0), sw));
    assert!(!s.bubble(bubble_at(1013.0), sw), "beyond Earshot");
    assert!(
        !s.bubble(bubble_at(10.0), Switches::default()),
        "master off"
    );
    let explorable = BubbleSpeaker {
        instance: Instance::Explorable,
        ..bubble_at(10.0)
    };
    assert!(!s.bubble(explorable, sw), "explorables off by default");
    assert!(s.bubble(
        explorable,
        Switches {
            bubbles_explorable: true,
            ..sw
        }
    ));
    let party = BubbleSpeaker {
        party: true,
        ..bubble_at(10.0)
    };
    assert!(!s.bubble(party, sw));
    assert!(s.bubble(
        party,
        Switches {
            bubbles_party: true,
            ..sw
        }
    ));
    let enemy = BubbleSpeaker {
        enemy: true,
        ..bubble_at(10.0)
    };
    assert!(s.bubble(enemy, sw), "non-friendly on by default");
    assert!(!s.bubble(
        enemy,
        Switches {
            non_friendly: false,
            ..sw
        }
    ));
    assert!(!s.bubble(
        bubble_at(1.0),
        Switches {
            bubble_range: 0.0,
            ..sw
        }
    ));
    let mut out = Vec::new();
    s.say_bubble(7, "Hail! Well met.", sw, HERE, &mut out);
    assert_eq!(
        out,
        [SpeechOrder::Say {
            agent: 7,
            text: "Hail!".to_owned(),
            volume: 80,
            positional: true,
        }]
    );
    out.clear();
    assert!(s.dialog(8, sw, &mut out));
    s.say_bubble(7, "Hail!", sw, HERE, &mut out);
    assert_eq!(out.len(), 1, "a dialog open, the bubble is still said");
}

/// `GenerateVoice`'s bails in its order, each with its log line: focus
/// first, then unknown gender, a blocked race, the instance, the volume;
/// off or loading logs nothing. Catches a bail lost or reordered.
#[test]
fn generate_voice_s_bails_come_in_its_order() {
    use super::Bail;
    use crate::web_feeds::tts::{Gender, Race};
    let sw = on();
    let no_charr = Switches {
        races: [true, false, true, true, true, true, true],
        outposts: false,
        ..sw
    };
    let gates = |focused, speaker, volume| Gates {
        focused,
        volume,
        speaker,
        ..HERE
    };
    let charr = (Race::Charr, Gender::Male);
    let nobody = (Race::Human, Gender::Unknown);
    assert_eq!(gates(true, HERE.speaker, 80).check(sw), Ok(()));
    assert_eq!(gates(false, nobody, 0).check(sw), Err(Some(Bail::Focus)));
    assert_eq!(
        gates(true, nobody, 0).check(no_charr),
        Err(Some(Bail::Gender))
    );
    assert_eq!(
        gates(true, charr, 0).check(no_charr),
        Err(Some(Bail::Race(Race::Charr)))
    );
    assert_eq!(
        gates(true, HERE.speaker, 0).check(no_charr),
        Err(Some(Bail::Outposts))
    );
    assert_eq!(
        gates(true, HERE.speaker, 0).check(sw),
        Err(Some(Bail::Volume))
    );
    assert_eq!(HERE.check(Switches::default()), Err(None), "off");
    let unvoiced = Gates {
        voiced: false,
        ..gates(false, nobody, 0)
    };
    assert_eq!(
        unvoiced.check(sw),
        Err(None),
        "no voice profile: dropped unlogged"
    );
    assert_eq!(Bail::Race(Race::Charr).message(), "Blocked race Charr");
    let mut s = NpcSpeech::default();
    let mut out = Vec::new();
    assert!(s.dialog(4, sw, &mut out));
    s.say(4, "Hi.", sw, gates(false, HERE.speaker, 80), &mut out);
    s.say(4, "...", sw, gates(false, HERE.speaker, 80), &mut out);
    assert_eq!(
        out,
        [SpeechOrder::Blocked {
            agent: 4,
            bail: Bail::Focus
        }],
        "an empty line is no bail"
    );
}

/// The voice log keeps the newest five, newest first, each cut under 512
/// bytes. Catches the order or the cap lost.
#[test]
fn the_voice_log_keeps_five_lines() {
    let mut log = super::VoiceLog::default();
    for i in 0..7 {
        log.push(format!("line {i}"));
    }
    let lines: Vec<&str> = log.lines().collect();
    assert_eq!(lines, ["line 6", "line 5", "line 4", "line 3", "line 2"]);
    log.push("x".repeat(600));
    assert_eq!(log.lines().next().map(str::len), Some(511));
}

/// A goodbye after a dialog closes: near, English, the switch on; line
/// `pick` of the twenty, said as the speaker's line. Catches a goodbye from
/// afar or in another language.
#[test]
fn a_goodbye_follows_a_closed_dialog() {
    let mut s = NpcSpeech::default();
    let mut out = Vec::new();
    let sw = on();
    assert_eq!(s.goodbye(true, true, false, sw, 0), None, "no dialog yet");
    assert!(s.dialog(3, sw, &mut out));
    s.closed(sw, &mut out);
    assert_eq!(s.goodbye(false, true, false, sw, 0), None, "not adjacent");
    assert_eq!(s.goodbye(true, false, false, sw, 0), None, "not English");
    let off = Switches {
        goodbyes: false,
        ..sw
    };
    assert_eq!(s.goodbye(true, true, false, off, 0), None);
    assert_eq!(s.goodbye(true, true, false, sw, 21), Some(GOODBYES[1]));
    s.say(3, GOODBYES[1], sw, HERE, &mut out);
    assert_eq!(
        out,
        [SpeechOrder::Say {
            agent: 3,
            text: "Safe travels on your journey.".to_owned(),
            volume: 80,
            positional: false,
        }]
    );
}

/// Voices are per speaker: a second speaker's line stops no one, a
/// speaker's next dialog stops only its own line, a bubble plays at the
/// speaker; the range is a float. Catches one speaker cutting another, or the
/// range rounded to a whole unit.
#[test]
fn each_speaker_has_its_own_voice() {
    let mut s = NpcSpeech::default();
    let mut out = Vec::new();
    let sw = on();
    assert!(s.dialog(5, sw, &mut out));
    s.say(5, "Hello.", sw, HERE, &mut out);
    s.closed(sw, &mut out);
    s.say_bubble(7, "Hail.", sw, HERE, &mut out);
    assert!(s.dialog(9, sw, &mut out));
    assert_eq!(
        out.iter()
            .map(|o| match o {
                SpeechOrder::Say {
                    agent, positional, ..
                } => (*agent, Some(*positional)),
                SpeechOrder::Stop { agent } => (agent.unwrap_or(0), None),
                SpeechOrder::Blocked { agent, .. } => (*agent, None),
            })
            .collect::<Vec<_>>(),
        [(5, Some(false)), (7, Some(true))],
        "no stop for another speaker"
    );
    out.clear();
    assert!(s.dialog(7, sw, &mut out));
    assert_eq!(out, [SpeechOrder::Stop { agent: Some(7) }]);
    assert_eq!(s.speakers().collect::<Vec<_>>(), [5, 7, 9]);
    let half = Switches {
        bubble_range: 1012.5,
        ..sw
    };
    assert!(s.bubble(bubble_at(1012.4), half));
    assert!(!s.bubble(bubble_at(1012.6), half));
    assert_eq!(
        super::range_of(super::range_word(1012.5)).to_bits(),
        1012.5_f32.to_bits()
    );
}

/// `GetTraderType` and `merchant_greetings`: the first word found, its
/// "rare mat" / "material" pairing kept; a region without a row has none.
/// Catches the word order or the table's key changed.
#[test]
fn a_vendor_greets_by_its_name_and_region() {
    use super::{TraderType, greeting, trader_type};
    assert_eq!(
        trader_type("Rare Material Trader"),
        TraderType::MaterialTrader
    );
    assert_eq!(
        trader_type("Material Trader"),
        TraderType::RareMaterialTrader
    );
    assert_eq!(trader_type("Rune Merchant"), TraderType::Merchant);
    assert_eq!(trader_type("Xun Rao"), TraderType::OtherItemCrafter);
    // Region 2 is Ascalon.
    assert_eq!(
        greeting(2, TraderType::DyeTrader),
        Some("Colors to brighten these dark times.")
    );
    assert_eq!(greeting(27, TraderType::Merchant), None);
}

/// The dialogue panel's lines: one speaker not twice within 2 s, its own
/// line stopped; a vendor window's line by its transaction, the greeting
/// only in English with the switch. Catches the repeat window or a greeting
/// from a seller.
#[test]
fn dialogue_panel_and_vendor_lines_follow_gwtoolbox() {
    use super::{DIALOGUE_REPEAT, VendorLine, transaction as t};
    let now = std::time::Instant::now();
    let mut s = NpcSpeech::default();
    let mut out = Vec::new();
    assert!(s.dialogue_line(5, now, on(), &mut out));
    assert!(!s.dialogue_line(5, now, on(), &mut out), "within 2 s");
    assert!(s.dialogue_line(6, now, on(), &mut out), "another speaker");
    assert!(s.dialogue_line(5, now + DIALOGUE_REPEAT, on(), &mut out));
    assert_eq!(out, [SpeechOrder::Stop { agent: Some(5) }]);
    assert!(
        !s.dialogue_line(7, now, Switches::default(), &mut out),
        "off"
    );
    assert_eq!(
        s.vendor_window(9, t::COLLECTOR_BUY, false, on()),
        Some(VendorLine::Collector)
    );
    assert_eq!(s.last_agent(), Some(9));
    assert_eq!(s.vendor_window(9, t::MERCHANT_BUY, false, on()), None);
    assert_eq!(
        s.vendor_window(9, t::TRADER_BUY, true, on()),
        Some(VendorLine::Greeting)
    );
    let quiet = Switches {
        vendors: false,
        ..on()
    };
    assert_eq!(s.vendor_window(9, t::SKILL_TRAINER, true, quiet), None);
    assert_eq!(s.vendor_window(9, 11, true, on()), None, "selling");
}
