#![allow(clippy::expect_used, reason = "test fixtures")]

use eden_client::agent_text::filter::MissionMap;
use eden_client::options::{EdenPref, PrefId};
use eden_client::qol::observer_stats::{ObserverStats, id};
use eden_client::ui_strings::Language;
use eden_link::game::{PartyEvent, PartyMessage};
use eden_ui::game::Tree;
use eden_ui::game::list_window::{ListRow, Piece};

use super::super::{members, team_base};
use super::{Lookup, player_ids, rows, target_ids};
use crate::world_ui::WorldUi;
use eden_feeds::party_feed::PartyFeedItem;

use crate::world_ui::test_support::stepped_1280x800 as tree;
use eden_base::world_types::NameContext;

/// A row's text, a name or skill as `<a N>` / `<s N>`.
fn text(row: &ListRow) -> String {
    row.text
        .iter()
        .map(|p| match p {
            Piece::Plain(s) => s.clone(),
            Piece::Key(k) => format!("{k:?}"),
        })
        .collect()
}

fn lookup_rows(
    stats: &ObserverStats,
    tracking: Option<u32>,
    compared: Option<u32>,
    language: Language,
) -> Vec<ListRow> {
    let agent = |a: u32| Piece::Plain(format!("<a {a}>"));
    let skill = |s: u32| Piece::Plain(format!("<s {s}>"));
    let health = |a: u32| (a == 10).then_some((0.5, 600));
    let look = Lookup {
        agent: &agent,
        skill: &skill,
        health: &health,
        language,
    };
    rows(
        stats,
        tracking,
        compared,
        &look,
        super::PlayerSettings::default(),
    )
}

/// `ObserverPlayerWindow::GetTracking` / `GetComparison` and
/// `ObserverTargetWindow::Prepare`: the Player window tracks the observed
/// agent and compares the target, keeping the last of each; the Target
/// window swaps them and shows nothing when they are the same agent;
/// inactive, both keep what they had. Fails when the Target window's same-agent
/// clear is dropped or the last agent is not kept.
#[test]
fn the_windows_follow_the_observed_agent_and_the_target() {
    assert_eq!(
        player_ids(true, Some(1), Some(2), [None; 2]),
        [Some(1), Some(2)]
    );
    assert_eq!(
        player_ids(true, None, None, [Some(1), Some(2)]),
        [Some(1), Some(2)],
        "the last ones kept"
    );
    assert_eq!(
        target_ids(true, Some(1), Some(2), [None; 2]),
        [Some(2), Some(1)]
    );
    assert_eq!(
        target_ids(true, Some(1), Some(1), [Some(2), Some(1)]),
        [None, None],
        "the same agent: the Player window's case"
    );
    assert_eq!(
        target_ids(false, Some(3), Some(4), [Some(2), Some(1)]),
        [Some(2), Some(1)],
        "inactive"
    );
}

/// `ObserverPlayerWindow::Draw` with its defaults: the tracked agent's
/// name and HP, the summary, an ally (same party) in the healing table and
/// an opponent in the damage table, the skills used with C / I / F and the
/// damage on the right, then the skills used on the compared agent and the
/// "Stats with" lines; an agent the module does not observe shows nothing.
/// Fails when allies and opponents are swapped, the compared part is dropped,
/// or the skill's damage column is empty.
#[test]
fn the_player_rows_follow_gwtoolboxs_draw() {
    let mut s = ObserverStats::default();
    s.set_party(10, 1);
    s.set_party(11, 1);
    s.set_party(20, 2);
    s.notify(id::SKILL_STARTED, 10, 20, 7, false, 0);
    s.notify(id::DAMAGE, 20, 10, (-0.1_f32).to_bits(), true, 500);
    s.notify(id::SKILL_FINISHED, 10, 0, 0, false, 0);
    s.notify(id::ARMOR_IGNORING, 11, 10, 0.1_f32.to_bits(), true, 400);
    let en = Language::ENGLISH;
    assert!(
        lookup_rows(&s, Some(99), None, en).is_empty(),
        "not observed"
    );
    let rows = lookup_rows(&s, Some(10), Some(20), en);
    let texts: Vec<String> = rows.iter().map(text).collect();
    let at = |t: &str| {
        texts
            .iter()
            .position(|x| x == t)
            .unwrap_or_else(|| panic!("{t:?} in {texts:?}"))
    };
    assert_eq!(texts[0], "<a 10>");
    assert_eq!(texts[1], "HP: 300 / 600");
    assert_eq!(
        texts[at("Total Damage Dealt: 50")],
        "Total Damage Dealt: 50"
    );
    let allies = at("Allies:");
    assert_eq!(rows[allies + 1].columns, ["Heal+", "Heal-"]);
    assert_eq!(texts[allies + 2], "<a 11>");
    assert_eq!(rows[allies + 2].columns, ["40", "0"]);
    let opponents = at("Opponents:");
    assert_eq!(texts[opponents + 2], "<a 20>");
    assert_eq!(rows[opponents + 2].columns, ["50", "0"]);
    let skills = at("Skills:");
    assert_eq!(texts[skills + 2], "# 1. <s 7>  0  0  1");
    assert_eq!(rows[skills + 2].columns[0], "50");
    let on = at("Skills used on: <a 20>");
    assert_eq!(texts[on + 2], "# 1. <s 7>  0  0  1");
    assert_eq!(texts[at("Stats with <a 20>") + 1], "  Damage dealt: 50");

    // German (`de.tsv`): the same rows in the UI's language.
    let de: Vec<String> = lookup_rows(&s, Some(10), Some(20), Language(3))
        .iter()
        .map(text)
        .collect();
    assert_eq!(de.len(), texts.len());
    assert_eq!(de[1], "LP: 300 / 600");
    assert!(de.contains(&"Verbündete:".to_owned()), "{de:?}");
    assert!(de.contains(&"Statistik mit <a 20>".to_owned()), "{de:?}");
}

/// The windows on the world UI: hidden by default; with the module on and
/// each switch on, the Player window tracks the controlled agent (not
/// observing) and the Target window the target, each from the module's
/// data. Fails when `qol_observer_windows` is not called from `qol_observer`.
#[test]
fn the_observer_windows_open_by_their_switches() {
    // The controlled agent and the target are players of the party, so the
    // party sync tracks them.
    const TOKEN: u32 = 0x6174_7431;
    const PARTY: u16 = 4;
    const A: u32 = 77;
    const B: u32 = 78;
    let mut tree = tree();
    let mut ui = WorldUi::default();
    ui.set_name_context(NameContext {
        map: Some(MissionMap::Explorable),
        ..NameContext::default()
    });
    ui.pump_items(vec![team_base(PARTY, TOKEN, "Team")], &mut tree);
    let mut feed = members(PARTY, &[A, B]);
    feed.push(PartyFeedItem::Event(PartyEvent::Controlled(A)));
    ui.pump_party(feed, None, &mut tree);
    ui.party_host.set_selected(&mut tree, Some(B), 0);
    for p in [EdenPref::ObserverModule, EdenPref::ObserverExplorable] {
        ui.set_option_pref(PrefId::Eden(p), 1);
    }
    ui.qol_observer(&mut tree);
    let w = |ui: &WorldUi| {
        (
            ui.hud.qol_observer.windows.player.window.is_some(),
            ui.hud.qol_observer.windows.target.window.is_some(),
        )
    };
    assert_eq!(w(&ui), (false, false), "hidden by default");
    for p in [
        EdenPref::ObserverPlayerWindow,
        EdenPref::ObserverTargetWindow,
    ] {
        ui.set_option_pref(PrefId::Eden(p), 1);
    }
    ui.qol_observer(&mut tree);
    assert_eq!(w(&ui), (true, true));
    let first = |ui: &WorldUi, tree: &mut Tree, player: bool| {
        let o = &ui.hud.qol_observer.windows;
        let win = if player { &o.player } else { &o.target };
        win.window.as_ref().expect("open").rows(tree)[0].agent
    };
    assert_eq!(first(&ui, &mut tree, true), Some(A), "the controlled agent");
    assert_eq!(first(&ui, &mut tree, false), Some(B), "the target");
    ui.set_option_pref(PrefId::Eden(EdenPref::ObserverPlayerWindow), 0);
    ui.qol_observer(&mut tree);
    assert_eq!(w(&ui), (false, true), "its switch closes it");
}

/// "Trim henchman names" (`ObserverModule.cpp` 1445, off by default) reaches
/// the observer windows as `DisplayName` does: off, the Player window and the
/// Observer Parties table show the name as coded; on, once it landed,
/// "Alesia [Henchman]" shows as "Alesia" in both. Catches the switch reaching
/// only the export, or the table and the window apart.
#[test]
fn trim_henchman_names_trims_the_observer_windows_names() {
    use eden_client::ui_art::RichText;
    use eden_client::ui_strings::{Landed, StringService, UiText};
    use eden_ui::game::daily_quests::CellText;
    use eden_ui::game::strings::Strings;
    use std::sync::Arc;
    const PLAYER: u16 = 1;
    const TOKEN: u32 = 0x6174_7431;
    const PARTY: u16 = 4;
    const A: u32 = 77;
    let mut tree = tree();
    let mut ui = WorldUi::default();
    ui.set_name_context(NameContext {
        map: Some(MissionMap::Explorable),
        ..NameContext::default()
    });
    ui.pump_items(vec![team_base(PARTY, TOKEN, "Team")], &mut tree);
    let message = |m| PartyFeedItem::Event(PartyEvent::Message(m));
    ui.pump_party(
        vec![
            PartyFeedItem::PlayerAgent {
                player: u32::from(PLAYER),
                agent: A,
            },
            PartyFeedItem::Event(PartyEvent::Controlled(A)),
            message(PartyMessage::MembershipBegin { party: PARTY }),
            message(PartyMessage::MemberAdd {
                party: PARTY,
                player: PLAYER,
                flags: 0,
            }),
            message(PartyMessage::MembershipEnd { party: PARTY }),
        ],
        None,
        &mut tree,
    );
    let mut service = StringService::unavailable();
    let name = eden_client::agent_text::names::literal_name("Alesia [Henchman]").expect("a name");
    ui.party_host.name_agent(A, &name, &mut service);
    let key = ui.party_host.name_of(A).expect("named");
    let mut strings = Strings::default();
    let _ = strings.get(key);
    strings.land(Landed {
        key,
        epoch: 0,
        result: Ok(Arc::new(UiText::from_rich(RichText::plain(
            "Alesia [Henchman]",
        )))),
    });
    for p in [
        EdenPref::ObserverModule,
        EdenPref::ObserverExplorable,
        EdenPref::ObserverPlayerWindow,
    ] {
        ui.set_option_pref(PrefId::Eden(p), 1);
    }
    let shown = |ui: &mut WorldUi, tree: &mut Tree, strings: &mut Strings| {
        ui.qol_observer_names(strings);
        ui.qol_observer(tree);
        let window = ui.hud.qol_observer.windows.player.window.as_ref();
        let first = window.expect("open").rows(tree)[0].text[0].clone();
        let parties = ui.qol_observer_rows(&[u32::from(PARTY)]);
        let member = parties[0].members.first().map(|m| m.name.clone());
        (first, member)
    };
    assert_eq!(
        shown(&mut ui, &mut tree, &mut strings),
        (Piece::Key(key), Some(CellText::Key(key))),
        "off: as coded"
    );
    ui.set_option_pref(PrefId::Eden(EdenPref::ObserverTrimHench), 1);
    let trimmed = "Alesia".to_owned();
    assert_eq!(
        shown(&mut ui, &mut tree, &mut strings),
        (Piece::Plain(trimmed.clone()), Some(CellText::Text(trimmed))),
        "on: trimmed"
    );
}

/// **The Observer Player rows reach the window**: at
/// their defaults the prefs give GWToolbox's (`Settings`, attempts and
/// integrity off); the counts follow their switches ("Atm", "Dbg" added,
/// the damage column dropped), damage details drop the summary and "Stats
/// with", tracking drops the skills, and the comparison of the tracked agent
/// with itself needs "skills used on self". Fails on a switch wired to the
/// wrong part.
#[test]
fn the_observer_player_rows_reach_the_window() {
    let prefs = eden_client::options::OptionsPrefs::new();
    let base = super::PlayerSettings::from_prefs(|p| prefs.get(PrefId::Eden(p)));
    assert_eq!(base, super::PlayerSettings::default());
    let mut s = ObserverStats::default();
    s.set_party(10, 1);
    s.set_party(20, 2);
    s.notify(id::SKILL_STARTED, 10, 20, 7, false, 0);
    s.notify(id::DAMAGE, 20, 10, (-0.1_f32).to_bits(), true, 500);
    s.notify(id::SKILL_FINISHED, 10, 0, 0, false, 0);
    let text = |set: super::PlayerSettings, compared| -> Vec<String> {
        let agent = |a: u32| Piece::Plain(format!("<a {a}>"));
        let skill = |s: u32| Piece::Plain(format!("<s {s}>"));
        let health = |_: u32| None;
        let look = Lookup {
            agent: &agent,
            skill: &skill,
            health: &health,
            language: Language::ENGLISH,
        };
        rows(&s, Some(10), compared, &look, set)
            .iter()
            .map(|r| format!("{}|{}", text(r), r.columns[0]))
            .collect()
    };
    let all = text(base, Some(20));
    assert!(all.contains(&"Name  C  I  F|Damage".to_owned()), "{all:?}");
    assert!(
        all.iter()
            .any(|l| l.starts_with("Damage & Healing Summary:"))
    );
    assert!(all.iter().any(|l| l.starts_with("Stats with ")));
    let counts = super::PlayerSettings {
        attempts: true,
        integrity: true,
        damage: false,
        ..base
    };
    assert!(text(counts, Some(20)).contains(&"Name  Atm  C  I  F  Dbg|".to_owned()));
    let quiet = super::PlayerSettings {
        damage_details: false,
        tracking: false,
        ..base
    };
    let q = text(quiet, Some(20));
    assert!(
        !q.iter()
            .any(|l| l.starts_with("Damage & Healing Summary:") || l.starts_with("Stats with "))
    );
    assert!(!q.iter().any(|l| l.starts_with("Skills:")));
    assert!(q.iter().any(|l| l.starts_with("Skills used on: ")));
    let no_self = super::PlayerSettings {
        on_self: false,
        ..base
    };
    assert!(
        !text(no_self, Some(10))
            .iter()
            .any(|l| l.starts_with("Skills used on: "))
    );
    assert!(
        text(base, Some(10))
            .iter()
            .any(|l| l.starts_with("Skills used on: "))
    );
    let no_cmp = super::PlayerSettings {
        comparison: false,
        ..base
    };
    assert!(
        !text(no_cmp, Some(20))
            .iter()
            .any(|l| l.starts_with("Skills used on: "))
    );
}
