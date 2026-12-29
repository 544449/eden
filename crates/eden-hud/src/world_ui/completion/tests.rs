/// **The Completion rows reach the window's hide
/// switches**: GWToolbox's per-section boxes each hide their own
/// sections, Eden's "hide done" hides every section. Fails on a pref wired to
/// the wrong section.
#[test]
fn the_completion_rows_reach_the_hide_switches() {
    use eden_client::completion::{Hide, Section};
    use eden_client::options::EdenPref as P;
    assert_eq!(super::completion_hide(|_| 0), Hide::default());
    assert_eq!(
        super::completion_hide(|p| u32::from(p == P::CompletionHideDone)),
        Hide::all(true)
    );
    for (pref, sections) in [
        (
            P::CompletionHideMissions,
            &[Section::Outposts, Section::Missions][..],
        ),
        (P::CompletionHideVanquishes, &[Section::Vanquishes][..]),
        (
            P::CompletionHideSkills,
            &[Section::PveSkills, Section::EliteSkills][..],
        ),
    ] {
        let h = super::completion_hide(|p| u32::from(p == pref));
        for s in [
            Section::Outposts,
            Section::Missions,
            Section::Vanquishes,
            Section::PveSkills,
            Section::EliteSkills,
            Section::Heroes,
        ] {
            assert_eq!(h.section(s), sections.contains(&s), "{pref:?} {s:?}");
        }
    }
}

/// A festival heading reads GWToolbox's
/// label; a collected hat carries the done mark, its name as its coded
/// text (a hat without one shows its index).
#[test]
fn hat_rows_take_gwtoolboxs_headings_and_the_done_mark() {
    use eden_client::completion::hats::{Festival, HatLine};
    use eden_client::eden_text::resolve_words;
    use eden_client::ui_strings::{Language, StringKey};
    let header = super::hat_row(
        HatLine::Header {
            festival: Festival::Wintersday,
            done: 9,
            total: 18,
        },
        &[],
    );
    let Some(StringKey::EdenIds { text, nums, ids }) = header.day else {
        panic!("not an Eden-ids key: {:?}", header.day);
    };
    assert_eq!(ids, [Some(Festival::Wintersday.name_id()), None]);
    let read = |language| resolve_words(text, nums, ["Wintersday", ""], Language(language));
    assert_eq!(read(0), "Wintersday Hats (9 of 18 collected) - 50%");
    assert_eq!(read(3), "Hüte: Wintersday (9 von 18 gesammelt) - 50 %");
    assert!(header.cells.iter().all(Option::is_none));
    let hat = super::hat_row(
        HatLine::Hat {
            index: 2,
            done: true,
        },
        &[],
    );
    assert_eq!(hat.date, "  #2");
    assert!(hat.cells[0].is_some(), "done");
}

use eden_client::agent_text::filter::MissionMap;
use eden_client::maps::world_map::icons::MissionBits;
use eden_client::options::{EdenPref, PrefId};
use eden_client::session::flow::AccountId;
use eden_client::ui_strings::StringService;
use eden_ui::game::{FaceHeights, Notify, ScaleInputs, Tree, UiScale, UiScaleLevel};

use super::super::{NameContext, WorldUi};
use super::{CAPTURE_FRAMES, FRAME_NAME};
use crate::world_ui::test_support::plain_1280x800 as tree;

/// GWToolbox's `GetOutpostIcons` base icons by
/// continent and region type; none for a type it gives none.
#[test]
fn map_rows_take_gwtoolbox_s_world_map_icons() {
    use super::map_icon as i;
    use super::{continent as c, map_icon, region_extra as x};
    use eden_client::completion::data::region_type as rt;
    assert_eq!(
        map_icon(c::KRYTA, rt::MISSION_OUTPOST),
        Some(i::KRYTA_MISSION)
    );
    assert_eq!(
        map_icon(c::CANTHA, rt::COOPERATIVE_MISSION),
        Some(i::CANTHA_MISSION)
    );
    assert_eq!(map_icon(c::ELONA, rt::CITY), Some(i::ELONA_CITY));
    assert_eq!(
        map_icon(c::REALM_OF_TORMENT, rt::CHALLENGE),
        Some(i::TORMENT_OUTPOST)
    );
    assert_eq!(map_icon(c::KRYTA, x::DUNGEON), Some(i::EOTN_DUNGEON));
    assert_eq!(map_icon(c::CANTHA, rt::EXPLORABLE_ZONE), Some(i::HARD_MODE));
    assert_eq!(map_icon(c::CANTHA, x::DUNGEON), None);
    assert_eq!(map_icon(1, rt::OUTPOST), None, "DevContinent");
    // The stacks. Prophecies' marks under the
    // mission icon; Factions' over it, a bonus alone still the primary;
    // an Eye of the North mission's second sprite; the gold helm.
    let all = |n, b| [Some(n), Some(b), Some(false), Some(false)];
    assert_eq!(
        super::map_icons(
            c::KRYTA,
            eden_client::completion::data::campaign::PROPHECIES,
            rt::COOPERATIVE_MISSION,
            all(true, false),
            false
        ),
        (vec![i::KRYTA_PRIMARY, i::KRYTA_MISSION], 0)
    );
    assert_eq!(
        super::map_icons(
            c::CANTHA,
            eden_client::completion::data::campaign::FACTIONS,
            rt::COOPERATIVE_MISSION,
            all(false, true),
            false
        ),
        (
            vec![i::CANTHA_MISSION, i::CANTHA_PRIMARY, i::CANTHA_MASTER],
            0
        )
    );
    assert_eq!(
        super::map_icons(
            c::KRYTA,
            eden_client::completion::data::campaign::EYE_OF_THE_NORTH,
            x::EOTN_MISSION,
            all(true, true),
            false
        ),
        (vec![i::EOTN_MISSION], 1)
    );
    assert_eq!(
        super::map_icons(
            c::ELONA,
            eden_client::completion::data::campaign::NIGHTFALL,
            rt::EXPLORABLE_ZONE,
            [None, None, Some(true), None],
            false
        ),
        (vec![i::HARD_MODE_ALL], 0)
    );
    assert_eq!(
        super::map_icons(
            c::ELONA,
            eden_client::completion::data::campaign::NIGHTFALL,
            rt::CITY,
            [Some(true), None, None, None],
            false
        ),
        (vec![i::ELONA_CITY], 0)
    );
}

fn at(ui: &mut WorldUi, map: MissionMap) {
    ui.name_context = NameContext {
        map: Some(map),
        ..NameContext::default()
    };
}

/// `n` frames.
fn frames(ui: &mut WorldUi, tree: &mut Tree, s: &mut StringService, bits: &MissionBits, n: u32) {
    for _ in 0..n {
        ui.completion_frame(tree, s, bits);
    }
}

/// The window is hidden by default; on, it opens with the character
/// row first; its close box turns the option off. Catches the window ignoring
/// its option or its close box.
#[test]
fn the_window_follows_its_option_and_close_box() {
    let mut tree = tree();
    let mut s = StringService::unavailable();
    let mut ui = WorldUi::default();
    let bits = MissionBits::default();
    ui.completion_frame(&mut tree, &mut s, &bits);
    let root = tree.root();
    assert_eq!(tree.find_child_by_name(root, FRAME_NAME), None);
    ui.options
        .set_pref(PrefId::Eden(EdenPref::CompletionWindow), 1);
    ui.completion_frame(&mut tree, &mut s, &bits);
    let w = ui.completion.window.as_ref().expect("open");
    let view = w.view(&mut tree);
    assert!(view.rows.len() > 1, "the character row and the lists");
    let close = Notify::CloseClicked(w.window);
    assert!(ui.completion_notify(close));
    ui.completion_frame(&mut tree, &mut s, &bits);
    assert_eq!(tree.find_child_by_name(root, FRAME_NAME), None);
    assert_eq!(
        ui.options
            .prefs()
            .get(PrefId::Eden(EdenPref::CompletionWindow)),
        0
    );
}

/// The open window's skill rows take the HD icons while `HdUi` is on and the
/// plain ones while it is off.
///
/// Fails when the pref is left out of the rows, or of what rebuilds them.
#[test]
fn the_skill_rows_icons_follow_the_hd_pref() {
    use eden_client::skill::{SkillData, SkillId, SkillRecord};
    let records = (0..3500)
        .map(|id| SkillRecord {
            id: SkillId(id),
            icon_file_id: 10_000 + id,
            icon_file_id_hd: 20_000 + id,
            ..SkillRecord::default()
        })
        .collect();
    let data = SkillData::from_parts(records, Vec::new(), Vec::new(), Vec::new());
    let mut tree = tree();
    let mut s = StringService::unavailable();
    let mut ui = WorldUi::default();
    ui.skill_host.set_data(data);
    ui.options
        .set_pref(PrefId::Eden(EdenPref::CompletionWindow), 1);
    for on in [true, false, true] {
        let flag = PrefId::Flag(eden_client::options::flag::HD_UI);
        ui.options.set_pref(flag, u32::from(on));
        ui.completion_frame(&mut tree, &mut s, &MissionBits::default());
        let view = ui.completion.window.as_ref().unwrap().view(&mut tree);
        let skills = view.rows.iter().filter(|r| r.skill_border.is_some());
        let icons: Vec<u32> = skills.filter_map(|r| r.icon).collect();
        assert_ne!(icons, []);
        assert!(icons.iter().all(|&i| (i >= 20_000) == on), "HD {on}");
    }
}

/// A click on an entry's name opens its wiki page: a skill's and a hero's
/// `Game_link`, a Hall of Monuments entry's by its name; a mission opens
/// none, its row links its own map, and a heading links nothing. Catches links
/// off by a row, a name column that takes no click, and an address the opener
/// refuses.
#[test]
fn a_click_on_an_entry_opens_its_wiki_page() {
    use super::EntryLink;
    use eden_ui::game::GameInput;
    use eden_ui::game::widgets::scroll_view::ScrollView;
    let mut tree = tree();
    let mut s = StringService::unavailable();
    let mut ui = WorldUi::default();
    let bits = MissionBits::default();
    ui.options
        .set_pref(PrefId::Eden(EdenPref::CompletionWindow), 1);
    ui.completion_frame(&mut tree, &mut s, &bits);
    let view = ui.completion.window.as_ref().unwrap().view(&mut tree);
    let links = ui.completion.links.clone();
    assert_eq!(links.len(), view.rows.len(), "one per row");
    for (row, link) in view.rows.iter().zip(&links) {
        match link {
            Some(EntryLink::Named(name)) => {
                assert!(row.day.is_some() || row.date.trim() == *name, "{row:?}");
            }
            Some(EntryLink::Skill(id) | EntryLink::Hero(id)) => {
                assert!(row.day.is_some() || row.date == id.to_string(), "{row:?}");
            }
            Some(EntryLink::Travel(map)) => assert_ne!(*map, 0),
            _ => {}
        }
    }
    assert!(links.iter().any(|l| matches!(l, Some(EntryLink::Hero(_)))));
    for (link, page) in [
        (EntryLink::Skill(7), "Game_link:Skill_7"),
        (EntryLink::Hero(3), "Game_link:Hero_3"),
        (EntryLink::Named("Margrid The Sly"), "Margrid_The_Sly"),
    ] {
        ui.completion_click(&mut s, link);
        let url = format!("https://wiki.guildwars.com/wiki/{page}");
        assert!(eden_client::quest_path::qol::is_wiki_url(&url));
        assert_eq!(ui.web.take_wiki_urls(), [url]);
    }
    // A press on the first linked row's name, scrolled to the view's top.
    let wiki = |l: &Option<EntryLink>| l.is_some_and(|l| !matches!(l, EntryLink::Travel(_)));
    let first = links.iter().position(wiki).unwrap();
    let w = ui.completion.window.as_ref().unwrap();
    let cell = w.cell_rect(&mut tree, first, 0).unwrap();
    let grid = w.grid();
    let view = tree.parent(grid).unwrap();
    #[expect(clippy::cast_possible_truncation, reason = "a row's top, units")]
    tree.control_mut::<ScrollView>(view)
        .unwrap()
        .set_pos(cell.y as i32);
    tree.advance(0.1);
    let g = tree.abs_rect(grid).unwrap();
    let k = tree.scale().px_per_unit;
    let pos = [(g.x + 40.0) * k, (g.y + cell.y + cell.h * 0.5) * k];
    let mut clicks = 0;
    for pressed in [true, false] {
        for n in tree.input(GameInput::PointerButton {
            pos,
            primary: true,
            pressed,
        }) {
            clicks += u32::from(ui.completion_notify(n));
        }
    }
    assert_eq!(clicks, 1, "the name takes the click");
    ui.completion_frame(&mut tree, &mut s, &bits);
    assert_eq!(ui.web.take_wiki_urls().len(), 1);
}

/// **The rows follow the interface size**: 24 px at Normal, 28 at Large (×
/// 14/12); and the "Hard mode" stack: a Factions mission done in hard mode
/// shows the primary and expert helm marks and the plain helm, a Prophecies one
/// done with its bonus the gold helm (no master in Kryta). Catches a fixed row
/// height, or a hard-mode stack read from the normal columns.
#[test]
fn rows_follow_the_interface_size_and_hard_mode_swaps_the_marks() {
    use super::map_icon as i;
    use super::{continent as c, map_icons};
    use eden_client::completion::data::{campaign, region_type as rt};
    let heights = FaceHeights {
        per_step: vec![12, 14, 16, 22, 26],
        base: 12,
    };
    let scaled = |level| {
        Tree::new(UiScale::new(
            ScaleInputs::desktop(level),
            &heights,
            [1280, 800],
        ))
    };
    let mut s = StringService::unavailable();
    let bits = MissionBits::default();
    let mut ui = WorldUi::default();
    ui.options
        .set_pref(PrefId::Eden(EdenPref::CompletionWindow), 1);
    let mut normal = scaled(UiScaleLevel::Normal);
    ui.completion_frame(&mut normal, &mut s, &bits);
    let w = ui.completion.window.as_ref().expect("open");
    assert_eq!(w.view(&mut normal).line_px, 24);
    let mut large = scaled(UiScaleLevel::Large);
    ui.completion.close(&mut normal);
    ui.completion_frame(&mut large, &mut s, &bits);
    let w = ui.completion.window.as_ref().expect("open");
    assert_eq!(w.view(&mut large).line_px, 28);
    let hm = |n, b| [Some(false), Some(false), Some(n), Some(b)];
    assert_eq!(
        map_icons(
            c::CANTHA,
            campaign::FACTIONS,
            rt::COOPERATIVE_MISSION,
            hm(true, false),
            true
        ),
        (
            vec![i::HARD_MODE_PRIMARY, i::HARD_MODE_EXPERT, i::HARD_MODE],
            0
        )
    );
    assert_eq!(
        map_icons(
            c::KRYTA,
            campaign::PROPHECIES,
            rt::MISSION_OUTPOST,
            hm(true, true),
            true
        ),
        (
            vec![i::HARD_MODE_PRIMARY, i::HARD_MODE_EXPERT, i::HARD_MODE_ALL],
            0
        )
    );
    // The normal stack ignores the hard columns.
    assert_eq!(
        map_icons(
            c::CANTHA,
            campaign::FACTIONS,
            rt::COOPERATIVE_MISSION,
            hm(true, true),
            false
        ),
        (vec![i::CANTHA_MISSION], 0)
    );
}

/// The playing character's bits are recorded (and written) once per
/// [`CAPTURE_FRAMES`]; after a character change the bits the last
/// character left are not credited until they change. Catches no capture, a
/// write with nothing new, or a stale world credited to the next character.
#[test]
fn bits_are_recorded_per_character_not_carried_over() {
    let mut tree = tree();
    let mut s = StringService::unavailable();
    let mut ui = WorldUi::default();
    at(&mut ui, MissionMap::Outpost);
    ui.account_inv.set_character("Alpha");
    let alpha = MissionBits {
        primary: vec![0b10],
        ..MissionBits::default()
    };
    frames(&mut ui, &mut tree, &mut s, &alpha, CAPTURE_FRAMES);
    assert_eq!(
        ui.completion.record("Alpha").expect("kept").missions[0],
        [0b10]
    );
    assert!(
        ui.completion.written.take().is_some(),
        "written on a new bit"
    );
    frames(&mut ui, &mut tree, &mut s, &alpha, CAPTURE_FRAMES);
    assert_eq!(ui.completion.written, None, "nothing new");
    ui.account_inv.set_character("Beta");
    frames(&mut ui, &mut tree, &mut s, &alpha, CAPTURE_FRAMES);
    let beta = ui.completion.record("Beta").expect("kept");
    assert!(beta.missions[0].is_empty(), "Alpha's world");
    let fresh = MissionBits {
        primary: vec![0b100],
        ..MissionBits::default()
    };
    frames(&mut ui, &mut tree, &mut s, &fresh, CAPTURE_FRAMES);
    assert_eq!(
        ui.completion.record("Beta").expect("kept").missions[0],
        [0b100]
    );
    assert_eq!(
        ui.completion.record("Alpha").expect("kept").missions[0],
        [0b10]
    );
}

/// Nothing is recorded during a load. Catches a capture of the loading screen's
/// state.
#[test]
fn nothing_is_recorded_while_loading() {
    let mut tree = tree();
    let mut s = StringService::unavailable();
    let mut ui = WorldUi::default();
    at(&mut ui, MissionMap::Loading);
    ui.account_inv.set_character("Alpha");
    let bits = MissionBits {
        primary: vec![1],
        ..MissionBits::default()
    };
    frames(&mut ui, &mut tree, &mut s, &bits, CAPTURE_FRAMES);
    assert!(ui.completion.record("Alpha").is_none());
}

/// `only_show_account_chars` on, the character
/// row steps through this account's characters only; off, the other
/// accounts' follow and their records show. **Fails if** another
/// account's character is reachable with the box on.
#[test]
fn other_accounts_characters_only_with_this_account_off() {
    let units = |s: &str| -> Vec<u16> { s.encode_utf16().collect() };
    let mut host = super::CompletionHost::default();
    for (all, name) in [(&mut host.all, "Alpha"), (&mut host.others, "Beta")] {
        let _ = all.character_mut(&units(name));
    }
    host.playing = Some(units("Alpha"));
    host.this_account = true;
    host.next_character();
    assert_eq!(host.chosen, Some(units("Alpha")), "wraps to Alpha");
    assert!(host.record_of(&units("Beta")).is_none());
    host.this_account = false;
    host.next_character();
    assert_eq!(host.chosen, Some(units("Beta")));
    assert!(host.record_of(&units("Beta")).is_some());
}

/// A monument's heading and entries in the player's language: a name the
/// client has as its string, one it lacks in English inside the translated
/// sentence. **Fails if** the counts change places, or a heading without a
/// client string stays English.
#[test]
fn a_monument_s_rows_read_in_the_language() {
    use eden_client::completion::{HomLine, HomName};
    use eden_client::eden_text::resolve_words;
    use eden_client::ui_strings::{Language, StringKey};
    use eden_client::web_feeds::hom::Monument;
    let row = |monument, language| {
        let line = HomLine::Header {
            monument,
            points: 2,
            done: 1,
            total: 33,
        };
        super::hom_row(&line, &[], Language(language))
    };
    let Some(StringKey::EdenIds { text, nums, ids }) = row(Monument::Valor, 0).day else {
        panic!("not an Eden-ids key");
    };
    assert_eq!(ids, [Monument::Valor.name_id(), None]);
    assert_eq!(
        resolve_words(text, nums, ["Valor", ""], Language(0)),
        "Valor (2 of 8 points gained, 1 of 33 dedicated) - 3%"
    );
    let honor = row(Monument::Honor, 3);
    assert_eq!(honor.day, None);
    assert_eq!(
        honor.date,
        "Honor (2 von 18 Punkten erhalten, 1 von 33 gewidmet) - 3 %"
    );
    let entry = |shown| {
        let line = HomLine::Entry {
            name: "Gwen",
            shown,
            done: true,
        };
        super::hom_row(&line, &[], Language(3))
    };
    assert_eq!(entry(HomName::Client(7)).day, Some(StringKey::Id(7)));
    assert_eq!(entry(HomName::English).date, "  Gwen");
    assert_eq!(entry(HomName::Minipet(0)).date, "  Gwen", "not submitted");
}

/// **A campaign heading reads as GWToolbox's**: "Name (x of y completed) -
/// n%", the outposts "unlocked", the share printed as `%.0f` (ties to
/// even). Fails on "Name (y)" or a rounding that differs.
#[test]
fn a_campaign_heading_reads_x_of_y_and_the_share() {
    use eden_client::completion::Section;
    use eden_client::completion::data::campaign;
    use eden_client::eden_text::resolve_words;
    use eden_client::ui_strings::{Language, StringKey};
    assert_eq!(
        [(0, 3), (1, 3), (2, 3), (1, 8), (3, 8), (7, 7)].map(|(p, w)| super::percent(p, w)),
        [0, 33, 67, 12, 38, 100]
    );
    let words = |key| match key {
        Some(StringKey::EdenIds { text, nums, ids }) => {
            assert_eq!(ids, [campaign::name_id(campaign::FACTIONS), None]);
            resolve_words(text, nums, ["Factions", ""], Language(0))
        }
        other => panic!("not an Eden-ids key: {other:?}"),
    };
    let missions = super::campaign_heading(Section::Missions, campaign::FACTIONS, 1, 3);
    assert_eq!(words(missions), "Factions (1 of 3 completed) - 33%");
    let outposts = super::campaign_heading(Section::Outposts, campaign::FACTIONS, 3, 8);
    assert_eq!(words(outposts), "Factions (3 of 8 unlocked) - 38%");
}

/// One capture of Alpha's bits after the account's file is read.
fn capture_once(account: AccountId) -> WorldUi {
    let mut tree = tree();
    let mut s = StringService::unavailable();
    let mut ui = WorldUi::default();
    at(&mut ui, MissionMap::Outpost);
    ui.account_inv.set_character("Alpha");
    ui.completion.set_account(account);
    let alpha = MissionBits {
        primary: vec![0b10],
        ..MissionBits::default()
    };
    frames(&mut ui, &mut tree, &mut s, &alpha, CAPTURE_FRAMES);
    assert!(ui.completion.record("Alpha").is_some(), "captured");
    ui
}

/// A file this build cannot decode is not saved over by a capture; with
/// no file, the capture creates one. Catches an unreadable file replaced by the
/// new record alone.
#[test]
fn an_undecodable_file_is_kept_and_an_absent_one_is_created() {
    let account = AccountId([7; 16]);
    let dir = super::super::account_inv::set_test_root("completion-held");
    let path = super::super::account_inv::account_file(&dir, account);
    let bytes = b"eden-completion 2\nfrom a later build\n";
    std::fs::write(&path, bytes).expect("write");
    drop(capture_once(account));
    assert_eq!(std::fs::read(&path).expect("read"), bytes);

    std::fs::remove_file(&path).expect("remove");
    drop(capture_once(account));
    let text = std::fs::read_to_string(&path).expect("created");
    let saved = eden_client::completion::Completion::decode(&text).expect("decodes");
    assert_eq!(saved.characters.len(), 1);
    super::super::account_inv::TEST_ROOT.set(None);
    let _ = std::fs::remove_dir_all(&dir);
}
