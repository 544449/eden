#![allow(clippy::expect_used, clippy::indexing_slicing)]

use eden_client::eden_text::EdenText;
use eden_client::options::{Category, EdenPref, OptionsPrefs, PrefId};
use eden_client::ui_strings::Language;

use super::super::nest::{self, Feature, Section};
use super::build::{CHECK, LINE_WIDTH_UNIT, LINE_WIDTH_VALUE, slider, sub};
use super::*;

/// The page `feature` is on (its own, or its section's
/// "General").
fn page_of(feature: Feature) -> Vec<Row> {
    let entry = nest::entries(feature.section())
        .into_iter()
        .find(|e| e.features.contains(&feature))
        .unwrap_or_else(|| panic!("{feature:?} is not listed"));
    nest::rows(&entry)
}

/// The page setting `s` is on.
fn page_for(s: &Setting) -> Vec<Row> {
    nest::feature_of(s).map_or_else(Vec::new, page_of)
}

/// Every `EdenPref` is registered exactly once, a row or `NoRow`. Catches a
/// pref added to `EdenPref::ALL` with no entry, or one entered twice.
#[test]
fn every_pref_is_registered_exactly_once() {
    let wrong: Vec<(EdenPref, usize)> = EdenPref::ALL
        .iter()
        .copied()
        .map(|pref| {
            let n = SETTINGS.iter().filter(|s| s.pref() == Some(pref)).count();
            (pref, n)
        })
        .filter(|&(_, n)| n != 1)
        .collect();
    assert_eq!(wrong, [], "(pref, times registered)");
    let prefs = SETTINGS.iter().filter(|s| s.pref().is_some()).count();
    assert_eq!(prefs, EdenPref::ALL.len());
}

/// Every label and Eden group text has English, and every sub-switch's
/// parent is registered earlier in the same category. Catches an empty label or
/// a parent that comes after (or outside) its child.
#[test]
fn texts_are_english_and_parents_come_first() {
    let english = |text: EdenText| eden_client::eden_text::template(text, Language::ENGLISH);
    for (i, s) in SETTINGS.iter().enumerate() {
        assert!(!english(s.label).is_empty(), "{:?}", s.pref());
        for t in [Some(s.group.header), s.group.note].into_iter().flatten() {
            if let Text::Eden(t) = t {
                assert!(!english(t).is_empty(), "{t:?}");
            }
        }
        if let Control::Check {
            enabled_by: Some(PrefId::Eden(parent)),
        } = s.control
        {
            let at = SETTINGS
                .iter()
                .position(|p| p.pref() == Some(parent))
                .expect("the parent is registered");
            assert!(at < i, "{parent:?} after {:?}", s.pref());
            assert_eq!(SETTINGS[at].category, s.category, "{parent:?}");
        }
    }
}

/// A feature's page opens with its group's note and has no
/// heading of its own; a feature whose rows sit in several named groups
/// keeps their headings; the environment note ends a page with an
/// environment-bound pref and no other; a "General" page names each small
/// feature; every section is shown. Catches a missing note or heading, the
/// "quality of life" heading come back, or a section lost.
#[test]
fn a_page_is_its_feature_and_every_section_is_shown() {
    let env = Row::Note(Text::Eden(EdenText::OptionsEnvNote));
    let renderer = page_of(Feature::Renderer);
    assert_eq!(
        renderer.first(),
        Some(&Row::Note(Text::Eden(EdenText::OptionsRestartNote)))
    );
    assert_eq!(renderer.last(), Some(&env));
    assert!(!renderer.iter().any(|r| matches!(r, Row::Header(_))));
    let skillbar = page_of(Feature::Skillbar);
    assert!(!skillbar.iter().any(|r| matches!(r, Row::Header(_))));
    assert!(!skillbar.contains(&env));
    let toasts = page_of(Feature::Notifications);
    let headers = toasts
        .iter()
        .filter(|r| matches!(r, Row::Header(_)))
        .count();
    assert_eq!(headers, 3, "notify on, flash on, allow");
    // The search key's button is with the search's other rows.
    assert!(page_of(Feature::Search).contains(&Row::Button {
        name: "EdenAction",
        text: Text::Eden(EdenText::OptionsSearchKey),
        action: super::super::pages::Action::BindSearchKey,
    }));
    // A small feature sits on "General" under its own name.
    let general = page_of(Feature::Fps);
    assert!(general.contains(&Row::Header(Feature::Fps.label())));
    assert_eq!(nest::sections(), Section::ALL);
    let qol = Row::Header(Text::Eden(EdenText::OptionsQolHeader));
    for section in Section::ALL {
        for entry in nest::entries(section) {
            assert!(!nest::rows(&entry).contains(&qol), "{section:?}");
        }
    }
}

/// Every qol switch has one box, on its category's page under the qol heading;
/// each hide-in-outpost box is enabled only by its widget, and the chat
/// timestamp formats only by the client's timestamps box. Catches a qol switch
/// without a box, outside its heading, or a sub-box with the wrong parent.
#[test]
fn every_qol_switch_has_a_box() {
    use eden_client::options::flag;
    // The Reroll window's own boxes (no Options row, as GWToolbox's settings
    // panel).
    let in_window = [EdenPref::RerollTravelBack, EdenPref::RerollRejoinParty];
    for pref in EdenPref::QOL
        .into_iter()
        .chain(EdenPref::VIEW_QOL)
        .filter(|p| !in_window.contains(p))
    {
        let s = SETTINGS
            .iter()
            .find(|s| s.pref() == Some(pref))
            .expect("registered");
        let page = page_for(s);
        let at = page
            .iter()
            .position(|r| matches!(r, Row::Check { pref: p, .. } if *p == PrefId::Eden(pref)))
            .unwrap_or_else(|| panic!("{pref:?} has no box"));
        // On its feature's page; the qol heading is gone.
        assert!(at < page.len(), "{pref:?}");
    }
    let parent = |pref: EdenPref| {
        SETTINGS
            .iter()
            .find(|s| s.pref() == Some(pref))
            .map(|s| s.control)
    };
    let under = |by| {
        Some(Control::Check {
            enabled_by: Some(by),
        })
    };
    assert_eq!(
        parent(EdenPref::HealthHideOutpost),
        under(PrefId::Eden(EdenPref::HealthWidget))
    );
    assert_eq!(
        parent(EdenPref::DistanceHideOutpost),
        under(PrefId::Eden(EdenPref::DistanceWidget))
    );
    for pref in [EdenPref::ChatTimestamp24h, EdenPref::ChatTimestampSeconds] {
        assert_eq!(parent(pref), under(PrefId::Flag(flag::CHAT_TIMESTAMPS)));
    }
}

/// Every toast switch has one box on System, in GWToolbox's
/// three groups (8 toasts, 8 flashes, 6 window rules), each trigger's toast
/// and flash box carrying the same label. Catches a switch on another page, in
/// the wrong group, or two triggers' labels crossed.
#[test]
fn every_toast_switch_has_a_box_in_its_system_group() {
    use eden_client::qol::toast::Trigger;
    let group_of = |pref: EdenPref| {
        let s = SETTINGS
            .iter()
            .find(|s| s.pref() == Some(pref))
            .expect("registered");
        assert_eq!(s.category, Category::System, "{pref:?}");
        (s.group.header, s.label)
    };
    let toasts = Text::Eden(EdenText::OptionsToastHeader);
    let flashes = Text::Eden(EdenText::OptionsToastFlashHeader);
    for t in Trigger::ALL {
        let (toast, flash) = t.prefs();
        let (tg, tl) = group_of(toast);
        let (fg, fl) = group_of(flash);
        assert_eq!((tg, fg), (toasts, flashes), "{t:?}");
        assert_eq!(tl, fl, "{t:?}: one label for both boxes");
    }
    let allow = Text::Eden(EdenText::OptionsToastAllowHeader);
    for pref in [
        EdenPref::ToastWhenMinimised,
        EdenPref::ToastWhenBackground,
        EdenPref::ToastWhenFocused,
        EdenPref::ToastInOutpost,
        EdenPref::ToastInExplorable,
        EdenPref::ToastChangeTitle,
    ] {
        assert_eq!(group_of(pref).0, allow, "{pref:?}");
    }
}

/// Every timers pref has its row under the qol heading — a box, or
/// the slider for the decimals and the red threshold — from GWToolbox's file,
/// and each widget's settings sit under its own box. Catches a timers pref
/// without a row, outside the heading, or under the wrong parent.
#[test]
fn every_timers_pref_has_its_row() {
    for pref in EdenPref::TIMERS {
        let s = SETTINGS
            .iter()
            .find(|s| s.pref() == Some(pref))
            .expect("registered");
        assert!(
            matches!(s.origin, Origin::Gwtb { .. }),
            "{pref:?} names its file"
        );
        let page = page_for(s);
        let at = page
            .iter()
            .position(|r| {
                matches!(r,
                    Row::Check { pref: p, .. } | Row::Slider { pref: p, .. }
                        if *p == PrefId::Eden(pref))
            })
            .unwrap_or_else(|| panic!("{pref:?} has no row"));
        // On its feature's page; the qol heading is gone.
        assert!(at < page.len(), "{pref:?}");
    }
    let parent = |pref: EdenPref| {
        SETTINGS
            .iter()
            .find(|s| s.pref() == Some(pref))
            .map(|s| s.control)
    };
    let under = |by| {
        Some(Control::Check {
            enabled_by: Some(PrefId::Eden(by)),
        })
    };
    for pref in [
        EdenPref::TimerHideOutpost,
        EdenPref::TimerInstance,
        EdenPref::TimerNeverReset,
        EdenPref::TimerAlsoInstance,
        EdenPref::TimerDeep,
        EdenPref::TimerUrgoz,
        EdenPref::TimerTraps,
        EdenPref::TimerSpirits,
    ] {
        assert_eq!(parent(pref), under(EdenPref::TimerWidget), "{pref:?}");
    }
    assert_eq!(
        parent(EdenPref::LatencyAverage),
        under(EdenPref::LatencyWidget)
    );
    // The detail switch under the Objective Timer's box.
    assert_eq!(
        parent(EdenPref::ObjectiveDetailed),
        under(EdenPref::ObjectiveTimer)
    );
}

/// Every colour row has its colour control under
/// the qol heading (the Pcons one under the Pcons header), its default
/// GWToolbox's, any colour taken. Catches a colour without a control, a default
/// not GWToolbox's, or a domain that refuses a colour.
#[test]
fn every_colour_row_has_its_control() {
    use eden_client::qol::chat_colours;
    use eden_client::qol::colour::{DOMAIN, PREFS};
    for (pref, default) in PREFS {
        let s = SETTINGS.iter().find(|s| s.pref() == Some(pref)).unwrap();
        assert_eq!(s.control, Control::Colour, "{pref:?}");
        let page = page_for(s);
        let at = page
            .iter()
            .position(|r| matches!(r, Row::Colour { pref: p, .. } if *p == PrefId::Eden(pref)))
            .unwrap_or_else(|| panic!("{pref:?} has no control"));
        assert!(at < page.len(), "{pref:?}");
        // GWToolbox's "Chat Colors" (the timestamp and each
        // channel's sender / message) and "Chat Token Colors" trees;
        // each a feature of its own.
        let chat = pref == EdenPref::ChatTimestampColour
            || chat_colours::CHANNELS
                .iter()
                .any(|&(_, sender, message)| pref == sender || pref == message);
        let want = match pref {
            _ if chat => Some(Feature::Colours),
            _ if chat_colours::TOKENS.contains(&pref) => Some(Feature::TokenColours),
            EdenPref::PconsEnabledColour => Some(Feature::Pcons),
            _ => None,
        };
        if let Some(want) = want {
            assert_eq!(nest::feature_of(s), Some(want), "{pref:?}");
        }
        let spec = eden_client::options::spec(PrefId::Eden(pref)).unwrap();
        assert_eq!((spec.default, spec.domain), (default, DOMAIN), "{pref:?}");
    }
}

/// Every text size has a drop list on its widget's
/// page whose values are exactly its domain ("Not drawn" first where
/// offered); the main window's four boxes sit under its header and every
/// window's "Show in main window" box on its window's page, saying what it
/// does. Catches a size without a list, a list the pref would refuse, or a
/// window without its box.
#[test]
fn every_text_size_row_has_its_control_under_its_header() {
    use eden_client::options::{Domain, spec};
    use eden_client::qol::{main_window, text_size};
    for (pref, _, _) in text_size::PREFS {
        let s = SETTINGS.iter().find(|s| s.pref() == Some(pref)).unwrap();
        let page = page_for(s);
        let at = page
            .iter()
            .position(|r| matches!(r, Row::Drop { pref: p, .. } if *p == PrefId::Eden(pref)))
            .unwrap_or_else(|| panic!("{pref:?} has no list"));
        let Row::Drop { items, .. } = page[at] else {
            unreachable!()
        };
        let Domain::Set(set) = spec(PrefId::Eden(pref)).unwrap().domain else {
            panic!("{pref:?} is a set")
        };
        let values: Vec<u32> = items.iter().map(|&(_, v)| v).collect();
        assert_eq!(values, set, "{pref:?}");
    }
    // The main window's own rows are its feature's page;
    // each window's "Show in main window" box is on its window's page,
    // after the window's own switch.
    let boxed = |page: &[Row], pref: EdenPref| {
        page.iter()
            .position(|r| matches!(r, Row::Check { pref: p, .. } if *p == PrefId::Eden(pref)))
    };
    let main = page_of(Feature::MainWindow);
    for pref in [
        EdenPref::MainWindow,
        EdenPref::MainWindowOnePanel,
        EdenPref::MainWindowIcons,
        EdenPref::MainWindowCentre,
    ] {
        assert!(boxed(&main, pref).is_some(), "{pref:?}");
    }
    for w in main_window::WINDOWS {
        let s = SETTINGS
            .iter()
            .find(|s| s.pref() == Some(w.in_main))
            .unwrap_or_else(|| panic!("{:?} is not registered", w.in_main));
        let page = nest::feature_of(s).map_or_else(Vec::new, page_of);
        let at = boxed(&page, w.in_main).unwrap_or_else(|| panic!("{:?} has no box", w.in_main));
        let Row::Check { text, .. } = page[at] else {
            unreachable!()
        };
        // The registry keeps the
        // button's name; the page says what the box does.
        assert_eq!(s.label, w.label, "{:?}", w.in_main);
        assert_ne!(text, Text::Eden(w.label), "{:?}", w.in_main);
        if let main_window::Target::Window(switch) = w.target
            && let Some(own) = boxed(&page, switch)
        {
            assert!(at > own, "{:?} follows its window's switch", w.in_main);
        }
    }
}

/// Every list has exactly one editor row, under the
/// qol heading, labelled by its title, with its hint; the chat filter's
/// channel boxes sit under the content switch. Catches a list without an
/// editor, one registered twice, or a channel box without its parent.
#[test]
fn every_list_has_its_editor_once() {
    use eden_client::qol::lists::ListId;
    for id in ListId::ALL {
        let entries: Vec<&Setting> = SETTINGS
            .iter()
            .filter(|s| s.target == Target::List(id))
            .collect();
        assert_eq!(entries.len(), 1, "{id:?}");
        let s = entries[0];
        assert_eq!(s.control, Control::List, "{id:?}");
        assert_eq!(s.label, id.spec().title, "{id:?}");
        let page = page_for(s);
        let at = page
            .iter()
            .position(|r| {
                *r == Row::List {
                    text: Text::Eden(s.label),
                    list: id,
                }
            })
            .unwrap_or_else(|| panic!("{id:?} has no row"));
        // The trade alerts are with the Trade window's rows.
        if id == ListId::TradeAlerts {
            assert_eq!(nest::feature_of(s), Some(Feature::Trade), "{id:?}");
        }
        assert_eq!(
            super::super::hints::row_keys(&page[at], &OptionsPrefs::new()),
            Some(vec![eden_client::ui_strings::StringKey::Eden {
                text: id.spec().hint,
                num: None
            }])
        );
    }
    for pref in LIST_PREFS {
        let s = SETTINGS.iter().find(|s| s.pref() == Some(pref)).unwrap();
        let switch = matches!(
            pref,
            EdenPref::ChatFilterByContent | EdenPref::ChatFilterByAuthor
        );
        let want = if switch {
            None
        } else {
            Some(PrefId::Eden(EdenPref::ChatFilterByContent))
        };
        assert_eq!(s.control, Control::Check { enabled_by: want }, "{pref:?}");
        assert_eq!(s.category, Category::Chat, "{pref:?}");
    }
}

/// The chat filter's content and author switches.
const LIST_PREFS: [EdenPref; 8] = [
    EdenPref::ChatFilterByContent,
    EdenPref::ChatContentLocal,
    EdenPref::ChatContentGuild,
    EdenPref::ChatContentTeam,
    EdenPref::ChatContentTrade,
    EdenPref::ChatContentAlliance,
    EdenPref::ChatContentEmotes,
    EdenPref::ChatFilterByAuthor,
];

/// GWToolbox's per-window settings and their window's header.
const TBSETTINGS: [(EdenPref, EdenText); 15] = [
    (EdenPref::TravelCloseOnTravel, EdenText::TravelTitle),
    (EdenPref::TravelCollapseOnTravel, EdenText::TravelTitle),
    (EdenPref::TravelSearchEnglish, EdenText::TravelTitle),
    (EdenPref::TravelZaishenButtons, EdenText::TravelTitle),
    (EdenPref::BuildsHideExplorable, EdenText::BuildsTitle),
    (EdenPref::BuildsOneTeam, EdenText::BuildsTitle),
    (EdenPref::BuildsOrderByName, EdenText::BuildsTitle),
    (EdenPref::BuildsAutoLoadPcons, EdenText::BuildsTitle),
    (EdenPref::BuildsSendPcons, EdenText::BuildsTitle),
    (
        EdenPref::HeroBuildsHideExplorable,
        EdenText::HeroBuildsTitle,
    ),
    (EdenPref::HeroBuildsOneTeam, EdenText::HeroBuildsTitle),
    (
        EdenPref::HeroBuildsFilterProfession,
        EdenText::HeroBuildsTitle,
    ),
    (
        EdenPref::HeroBuildsSortProfession,
        EdenText::HeroBuildsTitle,
    ),
    (EdenPref::TradeFilterAlerts, EdenText::TradeWindowTitle),
    (EdenPref::TradeFilterLocal, EdenText::TradeWindowTitle),
];

/// Each GWToolbox window setting is a check box under its
/// window's header. Catches a setting without a row or under another group.
#[test]
fn every_window_setting_is_under_its_window() {
    for (pref, title) in TBSETTINGS {
        let s = SETTINGS
            .iter()
            .find(|s| s.target == Target::Pref(pref))
            .unwrap_or_else(|| panic!("{pref:?} has no row"));
        assert_eq!(s.group.header, Text::Eden(title), "{pref:?}");
        assert_eq!(s.control, CHECK, "{pref:?}");
        let page = page_for(s);
        let at = page
            .iter()
            .position(|r| matches!(r, Row::Check { pref: p, .. } if *p == PrefId::Eden(pref)))
            .unwrap_or_else(|| panic!("{pref:?} not on its page"));
        // A window with a page of its own is named by its list
        // entry; only on "General" does a heading name it.
        let Some(feature) = nest::feature_of(s) else {
            panic!("{:?} is not placed", s.pref());
        };
        if nest::entries(feature.section())
            .iter()
            .any(|e| e.label == Text::Eden(title) && e.features == [feature])
        {
            continue;
        }
        let header = page[..at]
            .iter()
            .rev()
            .find(|r| matches!(r, Row::Header(_)))
            .copied();
        assert_eq!(header, Some(Row::Header(Text::Eden(title))), "{pref:?}");
    }
}

/// Each widget's "Show in main window" box and "Show breakout button" box are
/// on its widget's page, after the widget's switch and in that order
/// (`ToolboxUIElement.cpp` 502–513 then 555), labelled as the windows'. Catches
/// a widget box without a row, on another page, out of order or renamed.
#[test]
fn every_widget_has_its_main_window_and_breakout_boxes_on_its_page() {
    use eden_client::qol::main_window::{Target as MainTarget, WIDGETS};
    for w in WIDGETS {
        let MainTarget::Window(shown) = w.target else {
            panic!("{} has no switch", w.name);
        };
        let switch = SETTINGS
            .iter()
            .find(|s| s.pref() == Some(shown))
            .unwrap_or_else(|| panic!("{shown:?} has no row"));
        let page = page_for(switch);
        let at = |pref: EdenPref| {
            page.iter()
                .position(|r| matches!(r, Row::Check { pref: p, .. } if *p == PrefId::Eden(pref)))
                .unwrap_or_else(|| panic!("{pref:?} not on {}'s page", w.name))
        };
        let (switch_at, main_at, box_at) = (at(shown), at(w.in_main), at(w.breakout));
        assert!(switch_at < main_at && main_at < box_at, "{}: order", w.name);
        for (row, label) in [
            (main_at, EdenText::OptionsShowInMainWindow),
            (box_at, EdenText::OptionsBreakoutButton),
        ] {
            let Row::Check { text, .. } = page[row] else {
                unreachable!()
            };
            assert_eq!(text, Text::Eden(label), "{}", w.name);
        }
    }
}

/// The Cartographer's rows, `DrawSettingsInternal`'s
/// "Enabled" then `kOptions`' order.
const CARTO_ROWS: [EdenPref; 10] = [
    EdenPref::CartoEnabled,
    EdenPref::CartoShowFog,
    EdenPref::CartoShowStandCells,
    EdenPref::CartoWholeContinent,
    EdenPref::CartoShowGrid,
    EdenPref::CartoShowUncoverable,
    EdenPref::CartoGateGlitch,
    EdenPref::CartoShowUnexpected,
    EdenPref::CartoBirdsEye,
    EdenPref::CartoSetQuestMarker,
];

/// **The Maps page carries the Cartographer group in GWToolbox's order**,
/// "Enabled" a plain check and the rest under it, each with its hint. Fails on
/// a missing, reordered or ungated row.
#[test]
fn the_cartographer_rows_follow_gwtbs_order() {
    let page = page_of(Feature::Cartographer);
    let mut last = None;
    for (i, pref) in CARTO_ROWS.into_iter().enumerate() {
        let s = SETTINGS
            .iter()
            .find(|s| s.target == Target::Pref(pref))
            .unwrap_or_else(|| panic!("{pref:?} has no row"));
        assert_eq!(
            s.group.header,
            Text::Eden(EdenText::OptionsCartoHeader),
            "{pref:?}"
        );
        let want = if i == 0 {
            CHECK
        } else {
            sub(EdenPref::CartoEnabled)
        };
        assert_eq!(s.control, want, "{pref:?}");
        assert!(super::super::hints::hint(pref).is_some(), "{pref:?} hint");
        let at = page
            .iter()
            .position(|r| matches!(r, Row::Check { pref: p, .. } if *p == PrefId::Eden(pref)))
            .unwrap_or_else(|| panic!("{pref:?} not on the Maps page"));
        assert!(last.is_none_or(|l| at > l), "{pref:?} out of order");
        last = Some(at);
    }
}

/// GWToolbox's party damage meter and Pcons settings, each with its window's
/// switch.
const DAMAGE_AND_PCON_SETTINGS: [(EdenPref, EdenPref); 7] = [
    (EdenPref::DamageBarsLeft, EdenPref::DamageWindow),
    (EdenPref::DamageShowDamage, EdenPref::DamageWindow),
    (EdenPref::DamageShowHealing, EdenPref::DamageWindow),
    (EdenPref::DamageShowDps, EdenPref::DamageWindow),
    (EdenPref::PconsShowEnableButton, EdenPref::PconsWindow),
    (EdenPref::PconsOffMapChange, EdenPref::PconsWindow),
    (EdenPref::PconsHideCityExplorable, EdenPref::PconsWindow),
];

/// GWToolbox's Market Browser and Account Inventory settings
/// Eden carries, each with its window's switch.
const OBSERVER_MARKET_INVENTORY_SETTINGS: [(EdenPref, EdenPref); 37] = [
    (EdenPref::ObsPartyKills, EdenPref::ObserverPartyWindow),
    (EdenPref::ObsPartyDeaths, EdenPref::ObserverPartyWindow),
    (EdenPref::ObsPartyKdr, EdenPref::ObserverPartyWindow),
    (EdenPref::ObsPartyCancels, EdenPref::ObserverPartyWindow),
    (EdenPref::ObsPartyInterrupts, EdenPref::ObserverPartyWindow),
    (EdenPref::ObsPartyKnockdowns, EdenPref::ObserverPartyWindow),
    (
        EdenPref::ObsPartyAttacksReceived,
        EdenPref::ObserverPartyWindow,
    ),
    (
        EdenPref::ObsPartyAttacksDealt,
        EdenPref::ObserverPartyWindow,
    ),
    (
        EdenPref::ObsPartyCritsReceived,
        EdenPref::ObserverPartyWindow,
    ),
    (EdenPref::ObsPartyCritsDealt, EdenPref::ObserverPartyWindow),
    (
        EdenPref::ObsPartySkillsReceived,
        EdenPref::ObserverPartyWindow,
    ),
    (EdenPref::ObsPartySkillsDealt, EdenPref::ObserverPartyWindow),
    (EdenPref::ObsPartySkillsUsed, EdenPref::ObserverPartyWindow),
    (EdenPref::ObsPartyDamageDealt, EdenPref::ObserverPartyWindow),
    (
        EdenPref::ObsPartyDamageReceived,
        EdenPref::ObserverPartyWindow,
    ),
    (
        EdenPref::ObsPartyHealingDealt,
        EdenPref::ObserverPartyWindow,
    ),
    (
        EdenPref::ObsPartyHealingReceived,
        EdenPref::ObserverPartyWindow,
    ),
    (EdenPref::ObsPlayerTracking, EdenPref::ObserverPlayerWindow),
    (
        EdenPref::ObsPlayerComparison,
        EdenPref::ObserverPlayerWindow,
    ),
    (EdenPref::ObsPlayerOnSelf, EdenPref::ObserverPlayerWindow),
    (EdenPref::ObsPlayerAttempts, EdenPref::ObserverPlayerWindow),
    (EdenPref::ObsPlayerCancels, EdenPref::ObserverPlayerWindow),
    (
        EdenPref::ObsPlayerInterrupts,
        EdenPref::ObserverPlayerWindow,
    ),
    (EdenPref::ObsPlayerFinishes, EdenPref::ObserverPlayerWindow),
    (EdenPref::ObsPlayerIntegrity, EdenPref::ObserverPlayerWindow),
    (EdenPref::ObsPlayerDamage, EdenPref::ObserverPlayerWindow),
    (
        EdenPref::ObsPlayerDamageDetails,
        EdenPref::ObserverPlayerWindow,
    ),
    (EdenPref::CompletionHideMissions, EdenPref::CompletionWindow),
    (
        EdenPref::CompletionHideVanquishes,
        EdenPref::CompletionWindow,
    ),
    (EdenPref::CompletionHideSkills, EdenPref::CompletionWindow),
    (EdenPref::SkillStatsAbsValues, EdenPref::SkillStatsWindow),
    (EdenPref::SkillStatsPercValues, EdenPref::SkillStatsWindow),
    (EdenPref::MarketAutoRefresh, EdenPref::MarketWindow),
    (EdenPref::MarketRefreshInterval, EdenPref::MarketWindow),
    (
        EdenPref::AccountInvHideEquipment,
        EdenPref::AccountInvWindow,
    ),
    (
        EdenPref::AccountInvHideEquipmentPack,
        EdenPref::AccountInvWindow,
    ),
    (
        EdenPref::AccountInvHideUnclaimed,
        EdenPref::AccountInvWindow,
    ),
];

/// **Each such row sits after its window's switch on the switch's page**, a
/// check under it, the interval a 30–300 s slider (GWToolbox's `SliderInt(…,
/// 30, 300)`). Fails on a setting without a row, ungated, on another page or
/// with GWToolbox's range changed.
#[test]
fn every_window_setting_row_is_under_its_window_switch() {
    let settings = DAMAGE_AND_PCON_SETTINGS
        .into_iter()
        .chain(OBSERVER_MARKET_INVENTORY_SETTINGS);
    for (pref, window) in settings {
        let s = SETTINGS
            .iter()
            .find(|s| s.target == Target::Pref(pref))
            .unwrap_or_else(|| panic!("{pref:?} has no row"));
        if pref == EdenPref::MarketRefreshInterval {
            assert_eq!(s.control, slider(30, 300), "{pref:?}");
        } else {
            assert_eq!(s.control, sub(window), "{pref:?}");
        }
        let page = page_for(s);
        let find = |q: EdenPref| {
            page.iter().position(|r| {
                matches!(r,
                    Row::Check { pref: p, .. } | Row::Slider { pref: p, .. }
                        if *p == PrefId::Eden(q))
            })
        };
        let at = find(pref).unwrap_or_else(|| panic!("{pref:?} not on its page"));
        let switch = find(window).unwrap_or_else(|| panic!("{window:?} not on {pref:?}'s page"));
        assert!(switch < at, "{pref:?} before its switch");
    }
}

/// Every line width is GWToolbox's one `LineWidthInput`: the value box, then
/// the unit's "gwinches" / "pixels" list, side by side in the registry.
/// **Fails if** a width row drifts to another control or loses its unit row.
#[test]
fn every_line_width_is_the_shared_control() {
    for (value, unit) in [
        (EdenPref::QuestPathWidth, EdenPref::QuestPathWidthPixels),
        (
            EdenPref::NavmeshWorldWidth,
            EdenPref::NavmeshWorldWidthPixels,
        ),
    ] {
        let at = |p| SETTINGS.iter().position(|s| s.pref() == Some(p));
        let (Some(v), Some(u)) = (at(value), at(unit)) else {
            panic!("{value:?} or {unit:?} not registered");
        };
        assert_eq!(Some(u), v.checked_add(1), "{unit:?} right after {value:?}");
        assert_eq!(SETTINGS[v].control, LINE_WIDTH_VALUE);
        assert_eq!(SETTINGS[u].control, LINE_WIDTH_UNIT);
    }
}
