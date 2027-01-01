#![allow(clippy::unwrap_used, clippy::expect_used, clippy::indexing_slicing)]
#![allow(
    clippy::arithmetic_side_effects,
    clippy::integer_division,
    reason = "test arithmetic on small fixtures"
)]

use super::super::measure::{Measure, label_size};
use super::super::widgets::check_box::{CHECK_GAP, CHECK_SIZE};
use super::super::widgets::label::Label;
use super::element_rows::with_breakout_rows;
use super::layout::{feature_width, layout_page};
use super::pages::Text;
use eden_client::keybinds::{KeyBinds, KeySlot};
use eden_client::options::{EdenPref, OptionsPrefs, PrefId, enum_pref, flag};
use eden_client::ui_strings::StringKey;

use super::*;

fn tree() -> Tree {
    crate::game::test_support::stepped_tree([1280, 720])
}

fn control(w: &OptionsWindow, name: &str) -> FrameId {
    w.rows
        .iter()
        .find(|b| match b.row {
            Row::Check { name: n, .. }
            | Row::Drop { name: n, .. }
            | Row::Slider { name: n, .. }
            | Row::Button { name: n, .. } => n == name,
            Row::Quality => name == "SliderQuality",
            _ => false,
        })
        .and_then(|b| b.control)
        .expect(name)
}

/// A level the drop list does not offer shows the nearest row: terrain 0 is
/// Low, 4 is High.
#[test]
fn a_client_level_past_the_drop_list_shows_its_nearest_row() {
    let rows = [((), 1), ((), 2), ((), 3)];
    assert_eq!(drop_row(&rows, 2), 1);
    assert_eq!(drop_row(&rows, 0), 0);
    assert_eq!(drop_row(&rows, 4), 2);
    assert_eq!(drop_row::<()>(&[], 4), 0);
}

#[test]
fn the_client_tabs_come_first_and_pregame_disables_control_and_interface() {
    assert_eq!(PAGES.len(), 7);
    assert_eq!(PAGES[0].tab, Text::Client(0x9729));
    assert_eq!(PAGES[pages::INTERFACE_TAB].tab, Text::Client(0x972a));
    let mut t = tree();
    let prefs = OptionsPrefs::new();
    let context = OptionsContext {
        pregame: true,
        tab: pages::INTERFACE_TAB,
        category: 0,
    };
    let mut w = OptionsWindow::open(&mut t, None, &prefs, context, Vec::new(), None);
    // A disabled tab is never shown: the dialog opens on General.
    assert_eq!(w.active(), 0);
    assert!(!t.is_enabled(w.tabs[3]));
    assert!(!t.is_enabled(w.tabs[4]));
    w.select(&mut t, 4);
    assert_eq!(w.active(), 0);
    w.select(&mut t, 6);
    assert_eq!(w.active(), 6);
    assert!(t.visible(w.views[6]) && !t.visible(w.views[0]));
    w.close(&mut t);
}

#[test]
fn the_rarity_box_writes_flag_0x58_and_an_inverted_box_writes_the_negation() {
    let mut t = tree();
    let mut prefs = OptionsPrefs::new();
    let mut w = open_tab(&mut t, &prefs, 0);
    let rarity = control(&w, "CheckInventoryShowRarity");
    let event = w.notify(&mut t, &mut prefs, Notify::CheckedOn(rarity));
    let id = PrefId::Flag(flag::ITEM_RARITY_BORDER);
    assert_eq!(event, OptionsEvent::Changed(vec![id]));
    assert!(prefs.flag(flag::ITEM_RARITY_BORDER));
    // "Disable mouse walking" stores mouse walking ON as 1.
    let walk = control(&w, "CheckMouseDisableWalk");
    assert!(!t.control_mut::<CheckBox>(walk).unwrap().checked());
    w.notify(&mut t, &mut prefs, Notify::CheckedOn(walk));
    assert!(!prefs.flag(flag::MOUSE_WALKING));
    // Someone else's notify passes.
    let other = t.root();
    assert_eq!(
        w.notify(&mut t, &mut prefs, Notify::Activated(other)),
        OptionsEvent::Pass(Notify::Activated(other))
    );
    assert_eq!(
        w.notify(&mut t, &mut prefs, Notify::CloseClicked(w.window)),
        OptionsEvent::Closed
    );
    w.close(&mut t);
}

#[test]
fn the_quality_preset_moves_the_advanced_rows_and_post_process_gates_its_three() {
    let mut t = tree();
    let mut prefs = OptionsPrefs::new();
    let mut w = open_tab(&mut t, &prefs, 1);
    let quality = control(&w, "SliderQuality");
    t.control_mut::<Slider>(quality).unwrap().set_value(0.0);
    let event = w.notify(&mut t, &mut prefs, Notify::Activated(quality));
    assert!(matches!(event, OptionsEvent::Changed(_)));
    assert_eq!(prefs.get(PrefId::Enum(enum_pref::SHADOW_QUALITY)), 1);
    let shadow = control(&w, "CboShadowQlty");
    assert_eq!(t.control_mut::<DropList>(shadow).unwrap().selected(), 1);
    assert!(!t.is_enabled(control(&w, "ChkSsao")));
    w.close(&mut t);
}

#[test]
fn a_locked_eden_switch_is_disabled() {
    let mut t = tree();
    let prefs = OptionsPrefs::new();
    let context = OptionsContext {
        pregame: false,
        tab: pages::EDEN_TAB,
        category: 0,
    };
    let locked = vec![PrefId::Eden(EdenPref::Oit)];
    let w = OptionsWindow::open(&mut t, None, &prefs, context, locked, None);
    let oit = w
        .rows
        .iter()
        .find(|b| {
            matches!(
                b.row,
                Row::Check {
                    pref: PrefId::Eden(EdenPref::Oit),
                    ..
                }
            )
        })
        .and_then(|b| b.control)
        .unwrap();
    assert!(!t.is_enabled(oit));
    w.close(&mut t);
}

/// A GWToolbox row Eden has not built (`registry::NOT_BUILT`) is built,
/// disabled, and hinted "Not implemented yet.", even switched on.
/// Fails when `NOT_BUILT` is emptied.
#[test]
fn a_not_built_row_is_shown_disabled() {
    let mut t = tree();
    let mut prefs = OptionsPrefs::new();
    prefs.set(PrefId::Eden(EdenPref::DiscordEnabled), 1);
    let w = open_tab(&mut t, &prefs, pages::EDEN_TAB);
    for &p in super::registry::NOT_BUILT {
        let id = w
            .rows
            .iter()
            .find(|b| matches!(b.row, Row::Check { pref, .. } if pref == PrefId::Eden(p)))
            .and_then(|b| b.control)
            .unwrap_or_else(|| panic!("{p:?} has a row"));
        assert!(!t.is_enabled(id), "{p:?}");
        let hint = super::hints::hint(p);
        assert_eq!(
            hint,
            Some(eden_client::eden_text::EdenText::HintNotImplemented)
        );
    }
    w.close(&mut t);
}

/// A pane over synthetic tables: action `0x80 + i` named `0x1000 + i`.
#[allow(
    clippy::arithmetic_side_effects,
    reason = "test fixture ids from small literals"
)]
fn keys_data() -> keys::KeysData {
    use eden_client::keybinds::names::KeyNames;
    let actions: Vec<u8> = (0..0xaau32)
        .flat_map(|i| [0x1000 + i, 0x2000 + i])
        .flat_map(u32::to_le_bytes)
        .collect();
    let key_ids: Vec<u8> = (0..0x75u32)
        .flat_map(|i| (0x3000 + i).to_le_bytes())
        .collect();
    let mut defaults = KeyBinds::unbound();
    defaults.set(KeySlot::new(0x57).unwrap(), 0x80);
    keys::KeysData {
        names: KeyNames::from_tables(&actions, &key_ids),
        binds: defaults.clone(),
        defaults,
    }
}

#[test]
fn the_control_page_assigns_a_captured_key_removes_and_restores() {
    let mut t = tree();
    let mut prefs = OptionsPrefs::new();
    let context = OptionsContext {
        pregame: false,
        tab: 3,
        category: 0,
    };
    let mut w = OptionsWindow::open(&mut t, None, &prefs, context, Vec::new(), Some(keys_data()));
    let (_, pane) = w.keys.as_ref().expect("the pane");
    let (key_box, assign, remove, restore) = (
        pane.key_box(),
        pane.assign_button(),
        pane.remove_button(),
        pane.restore_button(),
    );
    // Action 0x80 is selected first; nothing captures until the box is armed.
    let a = KeySlot::new(0x41).unwrap();
    assert!(!w.capture_key(&mut t, a));
    w.notify(&mut t, &mut prefs, Notify::Activated(key_box));
    assert!(w.capture_key(&mut t, a));
    w.notify(&mut t, &mut prefs, Notify::Activated(assign));
    let binds = w.take_binds().expect("changed");
    assert_eq!(binds.value(a), 0x80);
    assert!(w.take_binds().is_none(), "taken once");
    // The keys list lowest slot first (the key enumeration): row 0 is A. Remove it,
    // then restore the defaults.
    let first = w.keys.as_ref().unwrap().1.key_row(0).expect("a key row");
    w.notify(&mut t, &mut prefs, Notify::Activated(first));
    w.notify(&mut t, &mut prefs, Notify::Activated(remove));
    let binds = w.take_binds().expect("changed");
    assert_eq!(binds.value(a), 0x41, "unbound: back to itself");
    assert_eq!(binds.value(KeySlot::new(0x57).unwrap()), 0x80);
    // A W rebound elsewhere comes back on Restore Defaults.
    w.notify(&mut t, &mut prefs, Notify::Activated(key_box));
    assert!(w.capture_key(&mut t, KeySlot::new(0x57).unwrap()));
    w.notify(&mut t, &mut prefs, Notify::Activated(restore));
    let binds = w.take_binds().expect("changed");
    assert_eq!(binds.value(KeySlot::new(0x57).unwrap()), 0x80);
    assert_eq!(binds.value(a), 0x41);
    w.close(&mut t);
}

#[test]
fn the_interface_page_lists_only_the_hud_windows_eden_has() {
    let mut t = tree();
    let root = t.root();
    let chat = t.add(
        root,
        FrameSpec::new(Rect::new(0.0, 0.0, 10.0, 10.0), Box::new(PageArea)),
    );
    t.set_identity(chat, None, Some("Chat"));
    let mut prefs = OptionsPrefs::new();
    let mut w = open_tab(&mut t, &prefs, pages::INTERFACE_TAB);
    let boxes: Vec<&Built> = w
        .rows
        .iter()
        .filter(|b| {
            matches!(
                b.row,
                Row::Check {
                    pref: PrefId::WindowVisible(_),
                    ..
                }
            )
        })
        .collect();
    assert_eq!(boxes.len(), 1);
    let id = boxes[0].control.unwrap();
    let event = w.notify(&mut t, &mut prefs, Notify::CheckedOff(id));
    assert_eq!(
        event,
        OptionsEvent::Changed(vec![PrefId::WindowVisible(0x04)])
    );
    assert!(!prefs.on(PrefId::WindowVisible(0x04)));
    w.close(&mut t);
}

#[test]
fn sliders_map_their_ranges_both_ways() {
    for (min, max) in [(0, 100), (50, 100), (25, 175), (0, 4)] {
        for v in min..=max {
            assert_eq!(slider_value(slider_at(v, min, max), min, max), v);
        }
    }
    assert_eq!(gamma_value(0.0), 32768);
    assert!((gamma_at(gamma_value(0.5)) - 0.5).abs() < 1e-3);
}

/// The overflow census: at the
/// window's minimum the Control page's content must reach its last button,
/// so the page's view scrolls to it. Fails when the pane returns its given
/// rect's bottom.
#[test]
fn the_control_page_content_reaches_its_last_button_when_short() {
    let mut t = tree();
    let prefs = OptionsPrefs::new();
    let context = OptionsContext {
        pregame: false,
        tab: 3,
        category: 0,
    };
    let w = OptionsWindow::open(&mut t, None, &prefs, context, Vec::new(), Some(keys_data()));
    let (_, pane) = w.keys.as_ref().expect("the pane");
    let bottom = pane.layout(&mut t, Rect::new(0.0, 40.0, 600.0, 60.0));
    let restore = t.rect(pane.restore_button()).expect("restore");
    assert!(
        bottom >= restore.bottom(),
        "{bottom} < {}",
        restore.bottom()
    );
    assert!(bottom > 100.0, "past the short rect");
    // The pad rows follow the key editor, past even a tall rect.
    let tall = pane.layout(&mut t, Rect::new(0.0, 0.0, 600.0, 2000.0));
    let pad = t.rect(pane.pad().restore_button()).expect("pad restore");
    assert!(pad.y > 2000.0, "under the key editor");
    assert!(
        (tall - pad.bottom()).abs() < f32::EPSILON,
        "the pad's last button is the bottom"
    );
    w.close(&mut t);
}

/// The overflow census: a row's wrapped label grows the row to its
/// measured height (a German Eden label at the narrow size wraps to two
/// lines); a row whose text fits keeps its height. Fails when rows keep their
/// fixed heights.
#[test]
fn a_wrapped_row_label_grows_its_row() {
    let mut t = tree();
    let root = t.root();
    let mut built = |row: Row| {
        let (Row::Check { text, .. } | Row::Note(text)) = row else {
            unreachable!("check and note rows only")
        };
        let cb = CheckBox::new(text.label(), text.source(), false);
        let id = t.add(root, FrameSpec::new(Rect::default(), Box::new(cb)));
        Built {
            row,
            page: 0,
            label: matches!(row, Row::Note(_)).then_some(id),
            control: matches!(row, Row::Check { .. }).then_some(id),
            value: None,
            ends: None,
        }
    };
    let check = Row::Check {
        name: "EdenCheck",
        text: Text::Client(1),
        pref: PrefId::Eden(EdenPref::QuestPath),
        inverted: false,
        enabled_by: None,
    };
    let rows = [
        built(check),
        built(Row::Note(Text::Client(2))),
        built(check),
    ];
    let height = layout_page(&mut t, rows.iter().zip([40.0, 41.0, 0.0]), 600.0, 0.0, &[]);
    let h = |b: &Built| {
        t.rect(b.control.or(b.label).expect("a frame"))
            .expect("rect")
            .h
    };
    assert!((h(&rows[0]) - 40.0).abs() < f32::EPSILON, "two lines");
    assert!((h(&rows[1]) - 41.0).abs() < f32::EPSILON, "a wrapped note");
    assert!(
        (h(&rows[2]) - CHECK_ROW).abs() < f32::EPSILON,
        "one line keeps the row"
    );
    let expect = 40.0 + 41.0 + CHECK_ROW + 3.0 * ROW_GAP;
    assert!((height - expect).abs() < 1e-3, "{height} vs {expect}");
}

/// The one Eden tab, nested: its second row (the
/// sections) and the shown section's feature list show only under it; a
/// section tab shows that section's picked list entry's page, right of the
/// list and under the second row; a click in the list shows another entry's
/// page; the section and each section's entry are kept across tabs, and the
/// section comes back from the context. Catches the second row or the list
/// shown on a client tab, a tab or list row that shows the wrong page, a page
/// not moved below the second row or beside the list, or the place lost.
#[test]
fn the_eden_tab_shows_its_sections_and_features_and_keeps_the_ones_shown() {
    use super::nest::{Feature, Section};
    let mut t = tree();
    let mut prefs = OptionsPrefs::new();
    let context = OptionsContext {
        pregame: true,
        tab: 0,
        category: 3,
    };
    let mut w = OptionsWindow::open(&mut t, None, &prefs, context, Vec::new(), None);
    assert_eq!(w.tabs.len(), 7, "six client tabs and Eden");
    assert_eq!(w.categories(), Section::ALL);
    assert!(w.category_tabs.iter().all(|&c| !t.visible(c)), "General");
    assert!(w.feature_lists.iter().all(|&l| !t.visible(l)), "General");
    assert_eq!(w.category(), 3);
    // The Eden tab: the second row, Combat's list and its first page.
    w.select(&mut t, pages::EDEN_TAB);
    assert!(w.category_tabs.iter().all(|&c| t.visible(c)));
    let lists: Vec<bool> = w.feature_lists.iter().map(|&l| t.visible(l)).collect();
    assert_eq!(lists.iter().position(|&shown| shown), Some(3), "{lists:?}");
    assert_eq!(lists.iter().filter(|&&shown| shown).count(), 1);
    assert_eq!(w.entries()[0].features, [Feature::Skillbar]);
    let skillbar = w.nest_view(3, 0);
    assert!(t.visible(w.views[skillbar]));
    assert!((0..w.views.len()).all(|v| v == skillbar || !t.visible(w.views[v])));
    let page = t.rect(w.views[skillbar]).expect("laid");
    assert!(
        page.y >= SEARCH_H + 2.0 * TAB_HEIGHT,
        "{}: under the field and both rows",
        page.y
    );
    let list = t.rect(w.feature_lists[3]).expect("laid");
    assert!(page.x >= list.x + list.w, "the page is right of the list");
    let recharge = w
        .rows
        .iter()
        .find(|b| {
            matches!(
                b.row,
                Row::Check {
                    pref: PrefId::Eden(EdenPref::SkillRecharge),
                    ..
                }
            )
        })
        .expect("the skill bar's switch");
    assert_eq!(recharge.page, skillbar);
    // A click in the list shows that entry's page.
    w.select_feature(&mut t, 1);
    assert_eq!(w.feature(), 1);
    assert!(t.visible(w.views[w.nest_view(3, 1)]) && !t.visible(w.views[skillbar]));
    // A section tab press shows Chat; the first row stays on Eden.
    let chat = w.category_tabs[4];
    assert_eq!(
        w.notify(&mut t, &mut prefs, Notify::CheckedOn(chat)),
        OptionsEvent::Handled
    );
    assert_eq!(
        (w.active(), w.category(), w.feature()),
        (pages::EDEN_TAB, 4, 0)
    );
    assert!(t.visible(w.views[w.nest_view(4, 0)]));
    assert!(t.visible(w.feature_lists[4]) && !t.visible(w.feature_lists[3]));
    // Back on Combat its entry is the one picked there.
    w.select_category(&mut t, 3);
    assert_eq!(w.feature(), 1);
    // Another tab hides the second row and the list, and keeps the place.
    w.select(&mut t, 1);
    assert!(w.category_tabs.iter().all(|&c| !t.visible(c)));
    assert!(w.feature_lists.iter().all(|&l| !t.visible(l)));
    let client = t.rect(w.views[1]).expect("laid");
    assert!(
        (page.y - client.y - TAB_HEIGHT).abs() < 1e-3,
        "one row less"
    );
    assert!(client.x < page.x, "a client page has no list beside it");
    assert_eq!((w.category(), w.feature()), (3, 1));
    w.close(&mut t);
}

fn res() -> Resources {
    crate::game::test_support::resources()
}

/// The window open on client tab `tab`, in a world, nothing locked.
fn open_tab(t: &mut Tree, prefs: &OptionsPrefs, tab: usize) -> OptionsWindow {
    let context = OptionsContext {
        pregame: false,
        tab,
        category: 0,
    };
    OptionsWindow::open(t, None, prefs, context, Vec::new(), None)
}

/// The window open on General over a synthetic resource set.
fn open_general(t: &mut Tree) -> OptionsWindow {
    open_tab(t, &OptionsPrefs::new(), 0)
}

/// The search over Eden's rows: "ssao" (an English keyword) finds Ambient
/// occlusion with German as the language; Enter shows its tab and Graphics
/// category, clears the field, puts the results away and starts the flash.
/// (not "ao", which "AoE effects on the compass" now starts.)
/// Catches keywords not searched outside English, activation that leaves the
/// field or the wrong page, or no flash.
#[test]
fn ao_finds_ambient_occlusion_in_german_and_enter_locates_it() {
    let (mut t, mut r) = (tree(), res());
    r.strings()
        .set_language(eden_client::ui_strings::Language(3));
    let mut w = open_general(&mut t);
    w.find.query = "ssao".to_owned();
    w.search_frame(&mut t, &mut r);
    let ao = w
        .rows
        .iter()
        .position(|b| {
            matches!(
                b.row,
                Row::Check {
                    pref: PrefId::Eden(EdenPref::AmbientOcclusion),
                    ..
                }
            )
        })
        .expect("the row");
    let results = w.find.results();
    assert_eq!(results.first(), Some(&(Some(ao), true)), "{results:?}");
    let field = w.find.field;
    let mut prefs = OptionsPrefs::new();
    assert_eq!(
        w.notify(&mut t, &mut prefs, Notify::Activated(field)),
        OptionsEvent::Handled
    );
    // Its section (Graphics) and its feature (Renderer).
    assert_eq!((w.active(), w.category()), (pages::EDEN_TAB, 8));
    assert_eq!(
        w.entries()[w.feature()].features,
        [super::nest::Feature::Renderer]
    );
    assert_eq!(w.find.query, "");
    assert!(!t.visible(w.find.results));
    assert!(t.visible(w.views[w.nest_view(8, w.feature())]));
    assert_eq!(w.find.flash_age(&mut t), Some(0.0));
    w.close(&mut t);
}

///A press on a search result (and Enter on
/// the field) hands the keyboard to the row's control: typed text no longer
/// lands in the field and a key is the control's (consumed, not the game's).
/// Fails when `locate` does not call `set_key_focus_frame`.
#[test]
fn a_search_result_press_moves_the_focus_to_its_control() {
    use crate::game::{KeyEvent, Modifiers, UiKey};
    let (mut t, mut r) = (tree(), res());
    let mut w = open_general(&mut t);
    let mut prefs = OptionsPrefs::new();
    let control = w
        .rows
        .iter()
        .find(|b| {
            matches!(
                b.row,
                Row::Check {
                    pref: PrefId::Eden(EdenPref::AmbientOcclusion),
                    ..
                }
            )
        })
        .and_then(|b| b.control)
        .expect("the box");
    for enter in [false, true] {
        w.type_search(&mut t, "ssao");
        w.search_frame(&mut t, &mut r);
        assert_eq!(t.key_focus(), Some(w.find.field));
        let pressed = if enter { w.find.field } else { w.find.rows[0] };
        w.notify(&mut t, &mut prefs, Notify::Activated(pressed));
        assert_eq!(t.key_focus(), Some(control), "enter {enter}");
        let _ = t.text('x');
        let typed = t
            .control_mut::<crate::game::widgets::edit_box::EditBox>(w.find.field)
            .unwrap()
            .typed_units()
            .len();
        assert_eq!(typed, 0, "the field took a key");
        let space = KeyEvent {
            key: UiKey::Space,
            pressed: true,
            repeat: false,
            mods: Modifiers::default(),
        };
        assert!(t.key(space).consumed, "the control's, not the game's");
    }
    w.close(&mut t);
}

/// A client label is found only once its string has landed (the search
/// reads the text the row shows, in the current language), and Escape on
/// the focused field clears it. Catches a client row matched by its id or
/// before its text, or Escape ignored.
#[test]
fn a_client_label_matches_once_landed_and_escape_clears() {
    use crate::game::UiKey;
    use eden_client::ui_strings::{Landed, UiText};
    let (mut t, mut r) = (tree(), res());
    let mut w = open_general(&mut t);
    let header = w
        .rows
        .iter()
        .position(|b| b.row == Row::Header(Text::Client(0x972e)))
        .expect("General's header");
    w.find.query = "general opt".to_owned();
    w.search_frame(&mut t, &mut r);
    assert!(!w.find.results().contains(&(Some(header), true)));
    let key = StringKey::Id(0x972e);
    let epoch = r.strings().epoch();
    r.strings().land(Landed {
        key,
        epoch,
        result: Ok(std::sync::Arc::new(UiText::from_rich(
            crate::game::ui_art::RichText::plain("General Options"),
        ))),
    });
    w.search_frame(&mut t, &mut r);
    assert_eq!(w.find.results().first(), Some(&(Some(header), true)));
    t.set_key_focus(Some(w.find.field));
    assert!(w.search_key(&mut t, UiKey::Escape));
    assert_eq!(w.find.query, "");
    assert!(
        !w.search_key(&mut t, UiKey::Escape),
        "nothing left to clear"
    );
    w.close(&mut t);
}

/// A client label whose string failed for good is unsearchable but
/// settled: once every label has landed or failed, the search is not
/// ranked again each frame. Fails if a failed label counts as not landed.
#[test]
fn a_failed_label_settles_the_search() {
    use eden_client::ui_strings::{Landed, StringError};
    let (mut t, mut r) = (tree(), res());
    let mut w = open_general(&mut t);
    w.find.query = "general opt".to_owned();
    for _ in 0..4 {
        w.search_frame(&mut t, &mut r);
        let epoch = r.strings().epoch();
        for key in r.strings().drain_requests() {
            r.strings().land(Landed {
                key,
                epoch,
                result: Err(StringError::Absent),
            });
        }
    }
    w.search_frame(&mut t, &mut r);
    assert!(w.find.settled());
    w.close(&mut t);
}

/// Windows from the host's list: an enabled one is handed back to open, a
/// greyed one (the pregame's) does nothing. Catches a greyed window opened, or
/// no window in the results.
#[test]
fn a_window_result_is_handed_to_the_host_unless_greyed() {
    let (mut t, mut r) = (tree(), res());
    let mut w = open_general(&mut t);
    // A name no Options row shows ("Scythes"; the Armory
    // window now has rows of its own).
    let armory = StringKey::Eden {
        text: eden_client::eden_text::EdenText::ArmoryScythes,
        num: None,
    };
    w.set_windows(vec![SearchWindow {
        name: armory,
        id: 7,
        enabled: true,
    }]);
    w.find.query = "scythes".to_owned();
    w.search_frame(&mut t, &mut r);
    assert_eq!(w.find.results(), [(None, true)]);
    let mut prefs = OptionsPrefs::new();
    let field = w.find.field;
    assert_eq!(
        w.notify(&mut t, &mut prefs, Notify::Activated(field)),
        OptionsEvent::OpenWindow(7)
    );
    w.set_windows(vec![SearchWindow {
        name: armory,
        id: 7,
        enabled: false,
    }]);
    w.find.query = "scythes".to_owned();
    w.search_frame(&mut t, &mut r);
    assert_eq!(w.find.results(), [(None, false)]);
    assert_eq!(
        w.notify(&mut t, &mut prefs, Notify::Activated(field)),
        OptionsEvent::Handled
    );
    w.close(&mut t);
}

/// The System page's search-key button: unbound by default (the
/// action is past the client's ids, so no default table holds it); a press
/// arms it, the next key binds that key to [`ACTION_SEARCH`] and the binds
/// are handed over to be saved; without the Control page's binds (the
/// pregame) the button is disabled and no key is taken. Catches the action
/// bound by default, a key not bound, or a pregame capture.
#[test]
fn the_search_key_button_binds_the_next_key() {
    let button = |w: &OptionsWindow| {
        w.rows
            .iter()
            .find(|b| {
                matches!(
                    b.row,
                    Row::Button {
                        action: Action::BindSearchKey,
                        ..
                    }
                )
            })
            .and_then(|b| b.control)
            .expect("System's button")
    };
    let slot = KeySlot::new(0x20).expect("a slot");
    let mut prefs = OptionsPrefs::new();
    let mut t = tree();
    let context = OptionsContext {
        pregame: false,
        tab: pages::EDEN_TAB,
        category: 6,
    };
    let data = keys_data();
    let search = eden_client::keybinds::KeyAction(ACTION_SEARCH);
    assert_eq!(data.defaults.keys_for(search).count(), 0);
    let mut w = OptionsWindow::open(&mut t, None, &prefs, context, Vec::new(), Some(data));
    let b = button(&w);
    assert!(t.is_enabled(b));
    assert!(
        !w.capture_key(&mut t, slot),
        "not armed: the key is not taken"
    );
    w.notify(&mut t, &mut prefs, Notify::Activated(b));
    assert!(w.capture_key(&mut t, slot));
    let binds = w.take_binds().expect("handed over");
    assert_eq!(binds.value(slot), ACTION_SEARCH);
    assert!(!w.capture_key(&mut t, slot), "one key per press");
    w.close(&mut t);
    let pregame = OptionsContext {
        pregame: true,
        ..context
    };
    let mut w = OptionsWindow::open(&mut t, None, &prefs, pregame, Vec::new(), None);
    let b = button(&w);
    assert!(!t.is_enabled(b));
    w.notify(&mut t, &mut prefs, Notify::Activated(b));
    assert!(!w.capture_key(&mut t, slot));
    w.close(&mut t);
}

/// GWToolbox's "Show/Hide Titles" list
/// (`TitleTrackerWidget.cpp:492`–`:501`). Catches the list missing, a box
/// labelled with another title's name, not under the tracker's switch, or
/// writing the wrong mask bit. One box per tracked title, the title's client
/// name, enabled by the tracker, each its own bit of the two show masks.
#[test]
fn the_title_tracker_lists_every_title_with_its_own_bit() {
    use eden_client::title_track::{COUNT, NAME_IDS};
    let mut t = tree();
    let mut prefs = OptionsPrefs::new();
    let mut w = open_tab(&mut t, &prefs, pages::EDEN_TAB);
    let boxes: Vec<(u8, Text, Option<PrefId>, FrameId)> = w
        .rows
        .iter()
        .filter_map(|b| match b.row {
            Row::Check {
                pref: PrefId::TitleShown(n),
                text,
                enabled_by,
                ..
            } => Some((n, text, enabled_by, b.control?)),
            _ => None,
        })
        .collect();
    assert_eq!(boxes.len(), usize::try_from(COUNT).unwrap());
    for (i, &(n, text, enabled_by, _)) in boxes.iter().enumerate() {
        assert_eq!(usize::from(n), i);
        assert_eq!(text, Text::Client(NAME_IDS[i]));
        assert_eq!(
            enabled_by,
            Some(PrefId::Eden(EdenPref::TitleTracker)),
            "under the tracker"
        );
    }
    let (_, _, _, sunspear) = boxes[17];
    let (_, _, _, norn) = boxes[41];
    assert_eq!(
        w.notify(&mut t, &mut prefs, Notify::CheckedOn(sunspear)),
        OptionsEvent::Changed(vec![PrefId::TitleShown(17)])
    );
    w.notify(&mut t, &mut prefs, Notify::CheckedOn(norn));
    assert_eq!(prefs.get(PrefId::Eden(EdenPref::TitleShowLow)), 1 << 17);
    assert_eq!(prefs.get(PrefId::Eden(EdenPref::TitleShowHigh)), 1 << 9);
    w.notify(&mut t, &mut prefs, Notify::CheckedOff(sunspear));
    assert_eq!(prefs.get(PrefId::Eden(EdenPref::TitleShowLow)), 0);
    assert!(prefs.on(PrefId::TitleShown(41)));
    w.close(&mut t);
}

/// GWToolbox's per-bond boxes (`BondsWidget.cpp`
/// 481-491): one per bond, the skill's client name, under the widget's
/// switch, each its own bit of `BondsEnabled` (GWToolbox's defaults: all
/// but Watchful Intervention and Aggressive Refrain); a refrain's hint is
/// GWToolbox's refrain help. **Fails if** a box is lost, labelled with
/// another skill, writes the wrong bit or the refrain help goes.
#[test]
fn the_bonds_widget_lists_every_bond_with_its_own_bit() {
    use eden_client::eden_text::EdenText;
    use eden_client::qol::bonds::{BONDS, ENABLED_DEFAULT, NAME_IDS};
    let mut t = tree();
    let mut prefs = OptionsPrefs::new();
    let mut w = open_tab(&mut t, &prefs, pages::EDEN_TAB);
    let boxes: Vec<(u8, Row, FrameId)> = w
        .rows
        .iter()
        .filter_map(|b| match b.row {
            Row::Check {
                pref: PrefId::BondEnabled(n),
                ..
            } => Some((n, b.row, b.control?)),
            _ => None,
        })
        .collect();
    assert_eq!(boxes.len(), BONDS.len());
    for (i, &(n, row, _)) in boxes.iter().enumerate() {
        assert_eq!(usize::from(n), i);
        let Row::Check {
            text, enabled_by, ..
        } = row
        else {
            panic!("a box");
        };
        assert_eq!(text, Text::Client(NAME_IDS[i]));
        assert_eq!(enabled_by, Some(PrefId::Eden(EdenPref::Bonds)));
        let refrain = hints::row_keys(&row, &prefs).expect("a hint");
        let want = if i >= 16 {
            EdenText::HintBondRefrain
        } else {
            EdenText::HintBondsEnabled
        };
        assert_eq!(
            refrain,
            vec![StringKey::Eden {
                text: want,
                num: None
            }],
            "{i}"
        );
    }
    assert_eq!(
        prefs.get(PrefId::Eden(EdenPref::BondsEnabled)),
        ENABLED_DEFAULT
    );
    assert!(
        !prefs.on(PrefId::BondEnabled(15)),
        "Watchful Intervention off"
    );
    let (_, _, watchful) = boxes[15];
    let (_, _, life_bond) = boxes[5];
    assert_eq!(
        w.notify(&mut t, &mut prefs, Notify::CheckedOn(watchful)),
        OptionsEvent::Changed(vec![PrefId::BondEnabled(15)])
    );
    w.notify(&mut t, &mut prefs, Notify::CheckedOff(life_bond));
    assert_eq!(
        prefs.get(PrefId::Eden(EdenPref::BondsEnabled)),
        (ENABLED_DEFAULT | 1 << 15) & !(1 << 5)
    );
    w.close(&mut t);
}

/// The wheel turned over a check box row scrolls its page (the client drops
/// it). Catches a page that does not catch the wheel.
#[test]
fn the_wheel_over_a_check_box_scrolls_the_page() {
    use crate::game::GameInput;
    let mut t = tree();
    let w = open_general(&mut t);
    let view = w.views[0];
    let shown = t.abs_rect(view).expect("laid out");
    let (rarity, r) = w
        .rows
        .iter()
        .filter(|b| b.page == 0 && matches!(b.row, Row::Check { .. }))
        .filter_map(|b| Some((b.control?, t.abs_rect(b.control?)?)))
        .find(|(_, r)| r.y >= shown.y && r.bottom() <= shown.bottom())
        .expect("a check box in view");
    let d = t
        .scale()
        .to_device(Rect::new(r.x + 4.0, r.y + r.h / 2.0, 0.0, 0.0));
    t.input(GameInput::PointerMoved([d.x, d.y]));
    assert_eq!(
        t.hovered(),
        Some(rarity),
        "the box is on top: {r:?} {:?} {:?}",
        t.abs_rect(view),
        t.abs_rect(w.window)
    );
    let pos = |t: &mut Tree| t.control_mut::<ScrollView>(view).expect("page").pos();
    t.control_mut::<ScrollView>(view)
        .expect("page")
        .set_content_height(10_000.0);
    assert_eq!(pos(&mut t), 0);
    t.input(GameInput::Wheel {
        pos: [d.x, d.y],
        delta: -120.0,
    });
    for _ in 0..60 {
        t.advance(0.016);
    }
    assert!(pos(&mut t) > 0, "{}", pos(&mut t));
    w.close(&mut t);
}

/// The same by a finger: a swipe that begins on a check box scrolls the page
/// and leaves the box. Fails when the press is sent at once.
#[test]
fn a_swipe_over_a_check_box_scrolls_the_page() {
    use crate::game::GameInput;
    let mut t = tree();
    t.set_touch_slop(Some(12.0));
    let w = open_general(&mut t);
    let view = w.views[0];
    t.control_mut::<ScrollView>(view)
        .expect("page")
        .set_content_height(10_000.0);
    let shown = t.abs_rect(view).expect("laid out");
    let r = w
        .rows
        .iter()
        .filter(|b| b.page == 0 && matches!(b.row, Row::Check { .. }))
        .filter_map(|b| t.abs_rect(b.control?))
        .find(|r| r.y >= shown.y && r.bottom() <= shown.bottom())
        .expect("a check box in view");
    let d = t
        .scale()
        .to_device(Rect::new(r.x + 4.0, r.y + r.h / 2.0, 0.0, 0.0));
    let mut at = [d.x, d.y];
    let button = |pos, pressed| GameInput::PointerButton {
        pos,
        primary: true,
        pressed,
    };
    t.input(button(at, true));
    for _ in 0..5 {
        at[1] -= 20.0;
        assert_eq!(t.input(GameInput::PointerMoved(at)), []);
    }
    assert_eq!(t.input(button(at, false)), [], "no box changed");
    let pos = t.control_mut::<ScrollView>(view).expect("page").pos();
    assert!(pos > 0, "{pos}");
    w.close(&mut t);
}

/// The pointer over an Eden row's control shows that row's
/// hint in the overlay, raised over the dialog; off every row, none; a
/// client row has none; closing the dialog removes the overlay.
/// Fails when `hint_frame` never matches a row (`hint_for` returning `None`).
#[test]
fn hovering_an_eden_row_shows_its_hint() {
    use crate::game::GameInput;
    let mut t = tree();
    let prefs = OptionsPrefs::new();
    let mut w = open_tab(&mut t, &prefs, pages::EDEN_TAB);
    w.relayout(&mut t);
    let eden = w
        .rows
        .iter()
        .find(|b| {
            matches!(
                b.row,
                Row::Check {
                    pref: PrefId::Eden(_),
                    ..
                }
            ) && b.page == w.active
                && b.control.is_some_and(|c| t.visible(c))
        })
        .expect("an Eden box on the first category");
    let want = hints::row_keys(&eden.row, &prefs).expect("a hint");
    let r = t.abs_rect(eden.control.unwrap()).unwrap();
    let mut res = res();
    t.input(GameInput::PointerMoved([r.x + r.w / 2.0, r.y + r.h / 2.0]));
    w.hint_frame(&mut t, &mut res, &prefs);
    let overlay = w.hint_overlay().expect("opened");
    assert_eq!(
        t.control_mut::<hints::HintTip>(overlay).unwrap().keys(),
        want
    );
    let root = t.root();
    assert_eq!(t.children(root).last(), Some(&overlay), "over the dialog");
    t.input(GameInput::PointerMoved([1.0, 1.0]));
    w.hint_frame(&mut t, &mut res, &prefs);
    assert!(
        t.control_mut::<hints::HintTip>(overlay)
            .unwrap()
            .keys()
            .is_empty(),
        "no keys shown"
    );
    w.close(&mut t);
    assert!(t.rect(overlay).is_none());
}

/// [`res`] with the 5-wide ASCII faces at `t`'s text step.
fn glyph_res(t: &Tree) -> Resources {
    let mut res = res();
    crate::game::test_support::insert_ascii_faces_at(&mut res, t.scale().text_step(), 12);
    res
}

/// The hover hint sits just right of its row's text, not at the row
/// frame's right edge: an Eden check box's frame spans the page, its text
/// does not (it showed far from the cursor, on the right edge).
/// The pinned shot hint (`pin_hint`) is placed the same way.
/// Fixture: glyphs 5 wide ([`glyph_res`]), the Eden tab's first box.
/// Fails when `hint_for` owns the union of the row's label and control frames.
#[test]
fn an_eden_rows_hint_sits_at_its_text_not_its_frame_edge() {
    use crate::game::GameInput;
    let mut t = tree();
    let mut res = glyph_res(&t);
    let prefs = OptionsPrefs::new();
    let mut w = open_tab(&mut t, &prefs, pages::EDEN_TAB);
    w.relayout(&mut t);
    let eden = w
        .rows
        .iter()
        .find(|b| {
            matches!(
                b.row,
                Row::Check {
                    pref: PrefId::Eden(_),
                    ..
                }
            ) && b.page == w.active
                && b.control.is_some_and(|c| t.visible(c))
        })
        .expect("an Eden box on the first category");
    let Row::Check { text, .. } = eden.row else {
        unreachable!("found as a check row")
    };
    let control = eden.control.unwrap();
    let frame = t.abs_rect(control).unwrap();
    let inset = CHECK_SIZE + CHECK_GAP;
    let [text_w, _] = label_size(
        &mut res,
        t.scale(),
        &text.label(),
        &[],
        Measure::wrapped(u32::MAX, frame.w - inset),
    )
    .expect("Eden's text is authored");
    let text_end = frame.x + inset + text_w;
    assert!(
        text_w > 0.0 && text_end < frame.right() - 100.0,
        "a short text in a wide frame: {text_w} of {}",
        frame.w
    );
    let owner = |t: &mut Tree, w: &OptionsWindow| {
        t.control_mut::<hints::HintTip>(w.hint_overlay().expect("opened"))
            .unwrap()
            .owner()
            .expect("shown")
    };
    // The pointer on the box: the tip's bottom-left goes on the owner's
    // top-right, at the text's end.
    t.input(GameInput::PointerMoved([
        frame.x + CHECK_SIZE / 2.0,
        frame.y + frame.h / 2.0,
    ]));
    w.hint_frame(&mut t, &mut res, &prefs);
    let hovered = owner(&mut t, &w);
    assert!(
        (hovered.right() - text_end).abs() < 1.0,
        "{hovered:?}, text ends at {text_end}"
    );
    assert!(
        (hovered.y - frame.y).abs() < 1e-3,
        "{hovered:?} vs {frame:?}"
    );
    // Pinned, nothing hovered: the same rule on the pinned box.
    t.input(GameInput::PointerMoved([1.0, 1.0]));
    w.pin_hint(true);
    w.hint_frame(&mut t, &mut res, &prefs);
    let pinned_frame = t.abs_rect(w.hint_pin_frame(&t).expect("pinned")).unwrap();
    let pinned = owner(&mut t, &w);
    assert!(
        pinned.right() < pinned_frame.right() - 100.0,
        "{pinned:?} in {pinned_frame:?}"
    );
    w.close(&mut t);
}

/// The focus a search hands a control does something, as
/// the client's key down does: a focused check box flips on Space; a slider
/// moves one step (`1 / (max − min)`) on Right and back on Left; a closed drop
/// list opens on Down and, open, Down moves its value to the next item. Each
/// change reaches the pref. Fails without the `key` hook on the three controls.
#[test]
#[allow(
    clippy::similar_names,
    reason = "tree, window and prefs of one fixture"
)]
fn space_and_arrows_work_the_focused_options_control() {
    use crate::game::{KeyEvent, Modifiers, UiKey};
    let (mut t, _r) = (tree(), res());
    let mut w = open_general(&mut t);
    let mut prefs = OptionsPrefs::new();
    let press = |t: &mut Tree, w: &mut OptionsWindow, prefs: &mut OptionsPrefs, key| {
        let ev = KeyEvent {
            key,
            pressed: true,
            repeat: false,
            mods: Modifiers::default(),
        };
        let out = t.key(ev);
        assert!(out.consumed, "{key:?}");
        for n in out.notifies {
            let _ = w.notify(t, prefs, n);
        }
    };
    let find = |w: &OptionsWindow, f: &dyn Fn(&Row) -> bool| {
        w.rows
            .iter()
            .position(|b| f(&b.row) && b.control.is_some())
            .expect("a row")
    };
    // A check box.
    let k = find(&w, &|r| {
        matches!(
            r,
            Row::Check {
                pref: PrefId::Eden(EdenPref::AmbientOcclusion),
                ..
            }
        )
    });
    let pref = PrefId::Eden(EdenPref::AmbientOcclusion);
    w.locate(&mut t, k);
    let before = prefs.on(pref);
    press(&mut t, &mut w, &mut prefs, UiKey::Space);
    assert_eq!(prefs.on(pref), !before, "Space flips the box");
    // A slider.
    let k = find(
        &w,
        &|r| matches!(r, Row::Slider { pref: PrefId::Eden(_), min, max, .. } if max > min),
    );
    let Row::Slider { pref, min, max, .. } = w.rows[k].row else {
        unreachable!()
    };
    prefs.set(pref, min);
    w.locate(&mut t, k);
    w.sync(&mut t, &prefs);
    press(&mut t, &mut w, &mut prefs, UiKey::Right);
    assert_eq!(prefs.get(pref), min + 1, "one step up ({min}..={max})");
    press(&mut t, &mut w, &mut prefs, UiKey::Left);
    assert_eq!(prefs.get(pref), min, "and back");
    // A drop list.
    let k = find(
        &w,
        &|r| matches!(r, Row::Drop { items, .. } if items.len() > 1),
    );
    let (Row::Drop { pref, items, .. }, Some(drop)) = (w.rows[k].row, w.rows[k].control) else {
        unreachable!()
    };
    prefs.set(pref, items[0].1);
    w.locate(&mut t, k);
    w.sync(&mut t, &prefs);
    press(&mut t, &mut w, &mut prefs, UiKey::Down);
    assert!(t.popup_of(drop).is_some(), "Down opens the closed list");
    assert_eq!(prefs.get(pref), items[0].1, "opening keeps the value");
    press(&mut t, &mut w, &mut prefs, UiKey::Down);
    assert_eq!(prefs.get(pref), items[1].1, "Down moves the value");
    w.close(&mut t);
}

/// A slider row's value label shows the pref in its unit at open and follows a
/// drag (`notify` → `sync`), as do the gamma and quality sliders.
#[test]
fn a_slider_value_label_follows_the_value_in_its_unit() {
    use eden_client::ui_strings::Language;
    let mut t = tree();
    let mut prefs = OptionsPrefs::new();
    prefs.set(PrefId::Value(value::VOL_MASTER), 100);
    let mut w = open_tab(&mut t, &prefs, 2);
    let shown = |w: &OptionsWindow, t: &mut Tree, id: FrameId| {
        let b = w.rows.iter().find(|b| b.control == Some(id)).unwrap();
        let v = b.value.expect("a value label");
        t.control_mut::<values::ValueText>(v)
            .unwrap()
            .shown(Language::ENGLISH)
    };
    let master = control(&w, "SliderMaster");
    assert_eq!(shown(&w, &mut t, master).as_deref(), Some("100%"));
    t.control_mut::<Slider>(master).unwrap().set_value(0.4);
    w.notify(&mut t, &mut prefs, Notify::Activated(master));
    assert_eq!(prefs.get(PrefId::Value(value::VOL_MASTER)), 40);
    assert_eq!(shown(&w, &mut t, master).as_deref(), Some("40%"));
    let quality = control(&w, "SliderQuality");
    t.control_mut::<Slider>(quality).unwrap().set_value(1.0);
    w.notify(&mut t, &mut prefs, Notify::Activated(quality));
    assert_eq!(shown(&w, &mut t, quality).as_deref(), Some("3"));
    let gamma = w
        .rows
        .iter()
        .find(|b| b.row == Row::Gamma)
        .and_then(|b| b.control)
        .unwrap();
    assert_eq!(shown(&w, &mut t, gamma).as_deref(), Some("1.00"));
    t.control_mut::<Slider>(gamma).unwrap().set_value(1.0);
    w.notify(&mut t, &mut prefs, Notify::Activated(gamma));
    assert_eq!(shown(&w, &mut t, gamma).as_deref(), Some("3.50"));
    // No label on a row without a slider.
    let rarity = control(&w, "CheckInventoryShowRarity");
    let b = w.rows.iter().find(|b| b.control == Some(rarity)).unwrap();
    assert_eq!(b.value, None);
    w.close(&mut t);
}

/// Every slider row, the client's and the registry's, names its
/// unit (an unlisted pref would show a bare number).
#[test]
fn every_slider_names_its_unit() {
    let eden = registry::SETTINGS.iter().filter_map(registry::Setting::row);
    let client = PAGES.iter().flat_map(|p| p.rows.iter().copied());
    for row in client.chain(eden) {
        if let Row::Slider { pref, .. } = row {
            assert!(values::pref_unit(pref).is_some(), "{pref:?} has no unit");
        }
    }
}

/// The value sits right of its slider in the column the page
/// gives it, inside the row's width; on a wide page the slider keeps its
/// full width, on a narrow one it gives way. Fails when the slider is at
/// `control_w`: it overlaps the value at 400.
#[test]
fn a_slider_leaves_its_value_column_free() {
    let mut t = tree();
    let root = t.root();
    let slider = t.add(
        root,
        FrameSpec::new(Rect::default(), Box::new(Slider::new(0.0))),
    );
    let label = values::add(&mut t, root, values::ValueUnit::Percent);
    let row = Row::Slider {
        name: "SliderMaster",
        text: Text::Client(0x13416),
        pref: PrefId::Value(value::VOL_MASTER),
        min: 0,
        max: 100,
    };
    let built = [Built {
        row,
        page: 0,
        label: None,
        control: Some(slider),
        value: Some(label),
        ends: None,
    }];
    for (width, value_w) in [(400.0, 60.0), (400.0, 120.0), (900.0, 60.0)] {
        layout_page(&mut t, built.iter().zip([0.0]), width, value_w, &[]);
        let s = t.rect(slider).unwrap();
        let v = t.rect(label).unwrap();
        assert!(
            s.x + s.w + values::VALUE_GAP <= v.x + 1e-3,
            "{width}: overlap"
        );
        assert!(v.x + v.w <= width + 1e-3, "{width}: past the row");
        assert!((v.w - value_w).abs() < 1e-3);
        if width > 800.0 {
            assert!((s.w - CONTROL_MAX_WIDTH).abs() < 1e-3, "full width");
        }
    }
}

/// **At Level4 on a 1280 ×
/// 800 screen (590.8 × 369.2 units) the dialog fits the screen with its
/// content inside**, on every tab. The dialog's 530 × 400 minimum is taller
/// than that screen; the tree cuts every window's least size and rect at the
/// screen, as the client cuts its dialogs. Fails on a dialog past the screen or
/// a frame past its client rect.
#[test]
fn at_level4_the_dialog_fits_a_1280_by_800_screen() {
    let heights = crate::game::test_support::stepped_heights();
    let scale = crate::game::UiScale::new(
        crate::game::ScaleInputs::desktop(crate::game::UiScaleLevel::Level4),
        &heights,
        [1280, 800],
    );
    let mut t = Tree::new(scale);
    let screen = t.scale().screen;
    assert!(
        screen[1] < MIN_SIZE[1],
        "the client's minimum is past this screen"
    );
    let mut r = res();
    let mut w = open_general(&mut t);
    w.set_version_line(&mut t, "a", &["b".into(), "c".into()]);
    for tab in 0..PAGES.len() {
        w.select(&mut t, tab);
        w.layout_tabs(&mut t, &mut r);
        let rect = t.rect(w.window).expect("the dialog");
        assert!(
            rect.x >= 0.0
                && rect.y >= 0.0
                && rect.x + rect.w <= screen[0] + 0.01
                && rect.y + rect.h <= screen[1] + 0.01,
            "tab {tab}: {rect:?} past {screen:?}"
        );
        assert_eq!(
            t.resize_min(w.window),
            [MIN_SIZE[0].min(screen[0]), MIN_SIZE[1].min(screen[1])]
        );
        let spills: Vec<_> = crate::game::overflow::census(&mut t, &[])
            .into_iter()
            .filter(|o| o.window == w.window)
            .map(|o| {
                (
                    crate::game::overflow::frame_label(&t, o.frame),
                    o.kind,
                    o.px,
                )
            })
            .collect();
        assert!(spills.is_empty(), "tab {tab}: {spills:?}");
    }
    w.close(&mut t);
}

/// An Options colour row is [swatch][hex edit]; a colour
/// typed in the edit writes the pref, and a pick in the swatch's picker
/// writes it and rewrites the edit. Catches the row's edit not routed to the
/// pref, or the picker writing the swatch only.
#[test]
fn a_colour_row_field_writes_the_pref() {
    use crate::game::widgets::colour_pick::{ColourButton, HexFormat};
    use crate::game::widgets::edit_box::EditBox;
    let mut t = tree();
    let mut prefs = OptionsPrefs::new();
    let mut w = open_tab(&mut t, &prefs, pages::EDEN_TAB);
    let (pref, field) = w
        .rows
        .iter()
        .find_map(|b| match b.row {
            Row::Colour { pref, .. } => b.control.map(|c| (pref, c)),
            _ => None,
        })
        .expect("a colour row");
    let (edit, format) = t
        .control_mut::<ColourButton>(field)
        .and_then(|b| b.hex())
        .expect("a field");
    assert_eq!(format, HexFormat::Css);
    let units: Vec<u16> = "#12345678".encode_utf16().collect();
    let _ = t.control_mut::<EditBox>(edit).unwrap().set_text(&units);
    let _ = w.notify(&mut t, &mut prefs, Notify::EditChanged(edit));
    assert_eq!(prefs.get(pref), 0x7812_3456);
    // The swatch's picker: its hex line set and Enter.
    let _ = w.notify(&mut t, &mut prefs, Notify::Activated(field));
    let open = t.popup_of(field).expect("the picker");
    let line = t.children(open).first().copied().expect("the hex line");
    let units: Vec<u16> = "#00FF00FF".encode_utf16().collect();
    let _ = t.control_mut::<EditBox>(line).unwrap().set_text(&units);
    let _ = w.notify(&mut t, &mut prefs, Notify::Activated(line));
    assert_eq!(prefs.get(pref), 0xff00_ff00);
    let typed = String::from_utf16_lossy(t.control_mut::<EditBox>(edit).unwrap().typed_units());
    assert_eq!(typed, "#00FF00FF");
    w.close(&mut t);
}

/// Colour rows stand [`COLOUR_ROW`] apart, and each hex field is a text line
/// high inside its row. **Fails if** the rows take a button's height again, or
/// a field in a low row shrinks under its text.
#[test]
fn colour_rows_are_a_text_line_apart() {
    use crate::game::widgets::colour_pick::ColourButton;
    use eden_client::options::EdenPref;
    let mut t = tree();
    let mut w = open_tab(&mut t, &OptionsPrefs::new(), pages::EDEN_TAB);
    // Only the page shown is laid out.
    let token = PrefId::Eden(EdenPref::ChatTokenCinName);
    let page = w
        .rows
        .iter()
        .find(|b| matches!(b.row, Row::Colour { pref, .. } if pref == token))
        .map(|b| b.page)
        .expect("a colour row");
    w.goto_page(page);
    w.show(&mut t);
    let field = |pref| {
        w.rows
            .iter()
            .find(|b| matches!(b.row, Row::Colour { pref: p, .. } if p == PrefId::Eden(pref)))
            .and_then(|b| b.control)
            .expect("a colour row")
    };
    let first = field(EdenPref::ChatTokenCinName);
    let second = field(EdenPref::ChatTokenItemCommon);
    let y = |id| t.rect(id).expect("laid").y;
    assert!((y(second) - y(first) - COLOUR_ROW).abs() < 1e-3);
    let (edit, _) = t
        .control_mut::<ColourButton>(second)
        .and_then(|b| b.hex())
        .expect("its edit");
    let (row, edit) = (
        t.abs_rect(second).expect("laid"),
        t.abs_rect(edit).expect("laid"),
    );
    assert!(edit.h >= 18.0, "{edit:?}");
    assert!(
        edit.y >= row.y && edit.bottom() <= row.bottom() + 1e-3,
        "{edit:?} in {row:?}"
    );
    w.close(&mut t);
}

/// A decimal row (GWToolbox's `InputFloat`, the NPC speech bubble range)
/// shows its float with three decimals and a typed decimal writes the
/// float's bits, clamped to `0..=max`; text that is no number writes
/// nothing. Catches the range read or written as a whole number.
#[test]
fn a_decimal_row_writes_the_float() {
    use crate::game::widgets::edit_box::EditBox;
    let mut t = tree();
    let mut prefs = OptionsPrefs::new();
    let mut w = open_tab(&mut t, &prefs, pages::EDEN_TAB);
    let (pref, edit) = w
        .rows
        .iter()
        .find_map(|b| match b.row {
            Row::Number {
                pref: pref @ PrefId::Eden(eden_client::options::EdenPref::TtsBubbleRange),
                decimal: true,
                ..
            } => b.control.map(|c| (pref, c)),
            _ => None,
        })
        .expect("the bubble range row");
    w.sync(&mut t, &prefs);
    let shown = |t: &mut Tree| {
        String::from_utf16_lossy(t.control_mut::<EditBox>(edit).unwrap().typed_units())
    };
    assert_eq!(shown(&mut t), "1012.000");
    let mut type_in = |t: &mut Tree, prefs: &mut OptionsPrefs, s: &str| {
        let units: Vec<u16> = s.encode_utf16().collect();
        let _ = t.control_mut::<EditBox>(edit).unwrap().set_text(&units);
        let _ = w.notify(t, prefs, Notify::EditChanged(edit));
        f32::from_bits(prefs.get(pref))
    };
    assert_eq!(
        type_in(&mut t, &mut prefs, "166.5").to_bits(),
        166.5_f32.to_bits()
    );
    assert_eq!(
        type_in(&mut t, &mut prefs, "9000").to_bits(),
        2500.0_f32.to_bits()
    );
    assert_eq!(type_in(&mut t, &mut prefs, "-3").to_bits(), 0);
    assert_eq!(type_in(&mut t, &mut prefs, "abc").to_bits(), 0, "unchanged");
    w.close(&mut t);
}

/// A "Show breakout button" box is followed
/// by its element's lock box (enabled by the box) and its x / y position
/// sliders (`ToolboxUIElement.cpp` 514-531); another box gets none.
/// Fails when `with_breakout_rows` passes rows through.
#[test]
fn a_breakout_box_brings_its_lock_and_position_rows() {
    use eden_client::options::{EdenPref, breakout};
    let check = |pref| Row::Check {
        name: "EdenCheck",
        text: Text::Eden(eden_client::eden_text::EdenText::OptionsBreakoutButton),
        pref: PrefId::Eden(pref),
        inverted: false,
        enabled_by: None,
    };
    let rows = with_breakout_rows(&[check(EdenPref::BreakoutTravel), check(EdenPref::MainWindow)]);
    let slot = breakout::slot_of(EdenPref::BreakoutTravel).expect("a slot");
    assert_eq!(rows.len(), 5, "{rows:?}");
    assert!(matches!(
        rows.get(1),
        Some(Row::Check { pref, enabled_by, .. })
            if *pref == PrefId::Breakout(slot, breakout::LOCK)
                && *enabled_by == Some(PrefId::Eden(EdenPref::BreakoutTravel))
    ));
    assert!(
        matches!(rows.get(2), Some(Row::Slider { pref, .. }) if *pref == PrefId::Breakout(slot, breakout::X))
    );
    assert!(
        matches!(rows.get(3), Some(Row::Slider { pref, .. }) if *pref == PrefId::Breakout(slot, breakout::Y))
    );
    assert_eq!(rows.get(4), Some(&check(EdenPref::MainWindow)));
}

/// A breakout position slider is disabled while its element's lock is on, as
/// GWToolbox hides its drag then; other sliders stay enabled. Fails when
/// `slider_enabled` is always true.
#[test]
fn a_locked_breakout_disables_its_position_sliders() {
    use eden_client::options::breakout;
    let mut prefs = OptionsPrefs::new();
    let x = PrefId::Breakout(4, breakout::X);
    assert!(super::slider_enabled(x, &prefs));
    assert!(prefs.set(PrefId::Breakout(4, breakout::LOCK), 1));
    assert!(!super::slider_enabled(x, &prefs));
    assert!(!super::slider_enabled(
        PrefId::Breakout(4, breakout::Y),
        &prefs
    ));
    assert!(
        super::slider_enabled(PrefId::Breakout(5, breakout::X), &prefs),
        "another element"
    );
    assert!(super::slider_enabled(
        PrefId::Eden(EdenPref::BreakoutSnap),
        &prefs
    ));
}

/// A toolbox window's Position rows grey
/// while "Lock Position" is on, its Size rows while "Lock Size" or "Auto
/// Size" is (GWToolbox's `BeginDisabled(lm)` / `(ls || as_)`); the rows come
/// first, as GWToolbox's. Fails without the `ToolboxWindow` arms in
/// `slider_enabled`.
#[test]
fn toolbox_window_geometry_rows_grey_under_their_locks() {
    use eden_client::options::toolbox_window as f;
    let rows = super::toolbox_window_rows(3);
    assert!(matches!(
        rows.get(3),
        Some(super::Row::Slider {
            pref: PrefId::ToolboxWindow(3, f::POS_X),
            ..
        })
    ));
    let at = |field| PrefId::ToolboxWindow(3, field);
    let mut prefs = OptionsPrefs::new();
    assert!(super::slider_enabled(at(f::POS_X), &prefs));
    assert!(super::slider_enabled(at(f::SIZE_W), &prefs));
    prefs.set(at(f::LOCK_MOVE), 1);
    assert!(!super::slider_enabled(at(f::POS_Y), &prefs));
    assert!(super::slider_enabled(at(f::SIZE_H), &prefs));
    prefs.set(at(f::AUTO_SIZE), 1);
    assert!(!super::slider_enabled(at(f::SIZE_H), &prefs));
    prefs.set(at(f::AUTO_SIZE), 0);
    prefs.set(at(f::LOCK_SIZE), 1);
    assert!(!super::slider_enabled(at(f::SIZE_W), &prefs));
    assert!(super::slider_enabled(at(f::EXPANDED_W), &prefs));
}

/// A toolbox window's rows start with "Snap to
/// Frame" and "Snap Offset" (`ToolboxUIElement.cpp` 378-410); the list and
/// the offset grey under "Lock Position", the offset while nothing is
/// chosen, Position while something is; a widget's breakout box brings the
/// same three rows, greyed while the widgets are locked. Fails without the snap
/// arms in `slider_enabled`.
#[test]
fn snap_rows_follow_the_lock_and_the_choice() {
    use eden_client::options::{EdenPref, toolbox_window as f, widget_snap as ws};
    let rows = super::toolbox_window_rows(3);
    assert!(matches!(
        rows.first(),
        Some(Row::Drop {
            pref: PrefId::ToolboxWindow(3, f::SNAP_FRAME),
            ..
        })
    ));
    let at = |field| PrefId::ToolboxWindow(3, field);
    let mut prefs = OptionsPrefs::new();
    assert!(super::slider_enabled(at(f::SNAP_FRAME), &prefs));
    assert!(!super::slider_enabled(at(f::SNAP_X), &prefs), "none chosen");
    assert!(super::slider_enabled(at(f::POS_X), &prefs));
    prefs.set(at(f::SNAP_FRAME), 1);
    assert!(super::slider_enabled(at(f::SNAP_Y), &prefs));
    assert!(!super::slider_enabled(at(f::POS_Y), &prefs), "snapped");
    prefs.set(at(f::LOCK_MOVE), 1);
    assert!(!super::slider_enabled(at(f::SNAP_FRAME), &prefs));
    assert!(!super::slider_enabled(at(f::SNAP_X), &prefs));
    let check = Row::Check {
        name: "EdenCheck",
        text: Text::Eden(eden_client::eden_text::EdenText::OptionsBreakoutButton),
        pref: PrefId::Eden(EdenPref::BreakoutTimer),
        inverted: false,
        enabled_by: None,
    };
    let rows = with_breakout_rows(&[check]);
    let w = ws::widget_of(EdenPref::BreakoutTimer).expect("a widget");
    assert!(matches!(
        rows.get(4),
        Some(Row::Drop { pref, .. }) if *pref == ws::pref(w, ws::FRAME)
    ));
    // Then its Position / Size sliders and Lock Position / Lock Size.
    assert_eq!(rows.len(), 13, "{rows:?}");
    assert!(
        !super::slider_enabled(ws::pref(w, ws::FRAME), &prefs),
        "locked"
    );
    assert!(!super::slider_enabled(ws::pref(w, ws::POS_X), &prefs));
    // As GWToolbox's `BeginDisabled(lm)`: the widget's own lock, not
    // "Unlock Move All".
    prefs.set(PrefId::Eden(EdenPref::WidgetsUnlocked), 1);
    assert!(!super::slider_enabled(ws::pref(w, ws::FRAME), &prefs));
    prefs.set(ws::pref(w, ws::LOCK_MOVE), 0);
    assert!(super::slider_enabled(ws::pref(w, ws::FRAME), &prefs));
    assert!(super::slider_enabled(ws::pref(w, ws::POS_X), &prefs));
    assert!(
        !super::slider_enabled(ws::pref(w, ws::SIZE_W), &prefs),
        "size locked"
    );
    assert!(
        !super::slider_enabled(ws::pref(w, ws::X), &prefs),
        "none chosen"
    );
    prefs.set(ws::pref(w, ws::FRAME), 2);
    assert!(
        !super::slider_enabled(ws::pref(w, ws::POS_X), &prefs),
        "snapped"
    );
}

/// A widget's place rows: the Health widget (not resizable in GWToolbox,
/// `HealthWidget.h`) has Position and Lock Position only; the Timer all
/// six. **Fails if** a widget gets no place rows or a fixed-size one a Size.
#[test]
fn widget_layout_rows_follow_is_resizable() {
    use eden_client::options::widget_snap as ws;
    let fields = |w| -> Vec<u8> {
        super::widget_layout_rows(w)
            .iter()
            .filter_map(|r| match r {
                Row::Slider {
                    pref: PrefId::WidgetSnap(_, f),
                    ..
                }
                | Row::Check {
                    pref: PrefId::WidgetSnap(_, f),
                    ..
                } => Some(*f),
                _ => None,
            })
            .collect()
    };
    let health = ws::widget_of(eden_client::options::EdenPref::BreakoutHealth).expect("health");
    let timer = ws::widget_of(eden_client::options::EdenPref::BreakoutTimer).expect("timer");
    assert_eq!(fields(health), [ws::POS_X, ws::POS_Y, ws::LOCK_MOVE]);
    assert_eq!(
        fields(timer),
        [
            ws::POS_X,
            ws::POS_Y,
            ws::SIZE_W,
            ws::SIZE_H,
            ws::LOCK_MOVE,
            ws::LOCK_SIZE
        ]
    );
}

/// GWToolbox's "Chat Commands for Toolbox
/// Settings": no lines until the filter is typed; then each matching
/// switch's `/tb_setting` line; a filter matching none, GWToolbox's line.
/// Fails without the `EditChanged` branch for the field.
#[test]
fn the_tb_setting_help_lists_the_filtered_commands() {
    use crate::game::widgets::edit_box::EditBox;
    let mut t = tree();
    let mut prefs = OptionsPrefs::new();
    let mut w = open_tab(&mut t, &prefs, pages::EDEN_TAB);
    let area = w
        .rows
        .iter()
        .find_map(|b| match b.row {
            Row::SettingCommands { .. } => b.control,
            _ => None,
        })
        .expect("the help row");
    let field = t.children(area).first().copied().expect("the field");
    assert_eq!(t.children(area).len(), 1, "no lines before a filter");
    let units: Vec<u16> = "retrymaptravel".encode_utf16().collect();
    let _ = t.control_mut::<EditBox>(field).unwrap().set_text(&units);
    let _ = w.notify(&mut t, &mut prefs, Notify::EditChanged(field));
    assert_eq!(t.children(area).len(), 2, "one matching line");
    let units: Vec<u16> = "zzznosuch".encode_utf16().collect();
    let _ = t.control_mut::<EditBox>(field).unwrap().set_text(&units);
    let _ = w.notify(&mut t, &mut prefs, Notify::EditChanged(field));
    assert_eq!(t.children(area).len(), 2, "the no-match line");
}

/// The Eden tab's pages draw with the toolbox look
/// (their check box labels centred on the box by their ink); the client's
/// own tabs do not (the client's placement). Fails without `set_toolbox_look`
/// on the Eden pages.
#[test]
fn only_the_eden_pages_have_the_toolbox_look() {
    let mut t = tree();
    let prefs = OptionsPrefs::new();
    let w = open_tab(&mut t, &prefs, pages::EDEN_TAB);
    let client = w.views[0];
    assert!(!t.has_toolbox_look(client), "a client tab");
    let eden = *w.views.last().expect("an Eden page");
    assert!(t.has_toolbox_look(eden), "an Eden page");
}

/// At s3 / s4 a picked
/// lower entry of a section's list (General's last, "Toolbox windows") is
/// scrolled into view on the pick itself (no advance between, as a shot),
/// and again when the list is laid at a new size (the window shortened).
/// Fails when `relayout` does not fit the lists, or when `ListBox::fit` reveals
/// only a new pick (the rescale).
#[test]
fn a_picked_list_entry_is_scrolled_into_view_at_large_sizes() {
    use crate::game::widgets::list_box::ListBox;
    let heights = crate::game::test_support::stepped_heights();
    for level in [
        crate::game::UiScaleLevel::Level3,
        crate::game::UiScaleLevel::Level4,
    ] {
        let scale = crate::game::UiScale::new(
            crate::game::ScaleInputs::desktop(level),
            &heights,
            [1280, 720],
        );
        let mut t = Tree::new(scale);
        let mut w = open_tab(&mut t, &OptionsPrefs::new(), pages::EDEN_TAB);
        w.select(&mut t, pages::EDEN_TAB);
        w.select_category(&mut t, 0);
        let last = w.entries().len() - 1;
        assert!(last >= 10, "General's long list: {last}");
        // No advance between (a shot has none): the pick itself reveals it.
        w.select_feature(&mut t, last);
        let feature_list = w.feature_lists[0];
        let rect = t.abs_rect(feature_list).expect("laid");
        let shown = t
            .control_mut::<ListBox>(feature_list)
            .map(|l| (l.row_shown(rect, last), l.scroll().pos()));
        assert_eq!(
            shown.map(|s| s.0),
            Some(true),
            "{level:?}: {shown:?} in {rect:?}"
        );
        w.close(&mut t);
    }
    // Picked in a tall window, then the window shortened (kept on a
    // smaller screen, a resize): the entry is brought into view again.
    let mut t = Tree::new(crate::game::UiScale::new(
        crate::game::ScaleInputs::desktop(crate::game::UiScaleLevel::Normal),
        &heights,
        [1280, 720],
    ));
    let mut w = open_tab(&mut t, &OptionsPrefs::new(), pages::EDEN_TAB);
    w.select(&mut t, pages::EDEN_TAB);
    w.select_category(&mut t, 0);
    let last = w.entries().len() - 1;
    w.select_feature(&mut t, last);
    let feature_list = w.feature_lists[0];
    let tall = t.rect(feature_list).expect("laid");
    let r = t.rect(w.window).expect("a window");
    // The feature_list left about seven rows tall.
    t.set_window_rect(
        w.window,
        Rect {
            h: r.h - (tall.h - 110.0),
            ..r
        },
    );
    w.relayout(&mut t);
    let rect = t.abs_rect(feature_list).expect("laid");
    let shown = t
        .control_mut::<ListBox>(feature_list)
        .map(|l| l.row_shown(rect, last));
    assert!(rect.h < tall.h - 50.0, "shortened: {rect:?}");
    assert_eq!(shown, Some(true), "after the shortening, in {rect:?}");
    w.close(&mut t);
}

/// The favor sound's "Reset" asks first (`ConfirmButton`): Cancel keeps
/// the file, OK resets it. Catches a reset with no question, or a Cancel that
/// resets.
#[test]
fn the_favor_sound_reset_asks_first() {
    let mut t = tree();
    let mut prefs = OptionsPrefs::new();
    let file = PrefId::Eden(EdenPref::FavorSoundFile);
    let _ = prefs.set(file, 5);
    let mut w = open_tab(&mut t, &prefs, pages::EDEN_TAB);
    let reset = w
        .rows
        .iter()
        .find(|b| {
            matches!(
                b.row,
                Row::Button {
                    action: Action::FavorSoundReset,
                    ..
                }
            )
        })
        .and_then(|b| b.control)
        .expect("Reset");
    let _ = w.notify(&mut t, &mut prefs, Notify::Activated(reset));
    assert_eq!(prefs.get(file), 5, "only asked");
    let (_, cancel) = w.confirm_buttons().expect("the confirm");
    let _ = w.notify(&mut t, &mut prefs, Notify::Activated(cancel));
    assert_eq!(prefs.get(file), 5);
    assert_eq!(w.confirm_buttons(), None);
    let _ = w.notify(&mut t, &mut prefs, Notify::Activated(reset));
    let (ok, _) = w.confirm_buttons().expect("the confirm again");
    let event = w.notify(&mut t, &mut prefs, Notify::Activated(ok));
    assert!(matches!(event, OptionsEvent::Changed(ref ids) if *ids == [file]));
    assert_eq!(prefs.get(file), eden_client::favor::DEFAULT_SOUND_FILE);
    assert_eq!(w.confirm_buttons(), None);
    w.close(&mut t);
}

/// A host line is hidden and takes no height until set; set, it shows its
/// text and colour and moves the rows under it down; `None` hides it again.
/// Catches a line that never shows, keeps its old text, or leaves its gap.
#[test]
fn a_status_line_shows_only_when_set() {
    let mut t = tree();
    let prefs = OptionsPrefs::new();
    let mut w = open_tab(&mut t, &prefs, pages::EDEN_TAB);
    let line = |w: &OptionsWindow| {
        w.rows
            .iter()
            .find(|b| b.row == Row::Status(pages::Status::FavorMessage))
            .and_then(|b| b.label)
            .expect("the line")
    };
    let check_now = w
        .rows
        .iter()
        .find(|b| {
            matches!(
                b.row,
                Row::Button {
                    action: Action::FavorCheckNow,
                    ..
                }
            )
        })
        .and_then(|b| b.control)
        .expect("Check Now");
    // Only the page shown is laid: show the line's.
    let page = w
        .rows
        .iter()
        .find(|b| b.label == Some(line(&w)))
        .unwrap()
        .page;
    w.goto_page(page);
    w.show(&mut t);
    let id = line(&w);
    assert!(!t.visible(id));
    let before = t.rect(check_now).unwrap().y;
    let key = StringKey::Eden {
        text: eden_client::eden_text::EdenText::OptionsFavorMessage,
        num: None,
    };
    w.set_status(
        &mut t,
        pages::Status::FavorMessage,
        Some((key, Some([0, 255, 0, 255]))),
    );
    assert!(t.visible(id));
    assert!(
        t.rect(check_now).unwrap().y > before,
        "the button moved down"
    );
    let label = t.control_mut::<Label>(id).unwrap();
    assert_eq!(label.text_key(), Some(key));
    w.set_status(&mut t, pages::Status::FavorMessage, None);
    assert!(!t.visible(id));
    assert!((t.rect(check_now).unwrap().y - before).abs() < 0.01);
    w.close(&mut t);
}

/// A host line whose text wraps (a client line in a long translation)
/// takes the wrapped height, and the rows under it move down by it; a
/// one-line text gives the row back its one-line height. Catches a fixed
/// one-line row the text spills out of, or a height not measured again when the
/// text changes.
#[test]
fn a_wrapped_status_line_takes_its_height() {
    let (mut t, mut r) = (tree(), res());
    crate::game::test_support::insert_ascii_faces(&mut r);
    let mut w = open_tab(&mut t, &OptionsPrefs::new(), pages::EDEN_TAB);
    let status = Row::Status(pages::Status::FavorMessage);
    let built = w.rows.iter().find(|b| b.row == status).expect("the line");
    let (id, page) = (built.label.expect("its label"), built.page);
    w.goto_page(page);
    w.show(&mut t);
    let mut laid = |w: &mut OptionsWindow, t: &mut Tree, text: &str| {
        w.set_status_text(t, pages::Status::FavorMessage, Some((text, None)));
        assert_eq!(w.measured[page], None, "a new text is measured again");
        w.layout_tabs(t, &mut r);
        assert!(w.measured[page].is_some(), "once");
        t.rect(id).expect("laid").h
    };
    let one = laid(&mut w, &mut t, "45");
    assert!((one - TEXT_ROW).abs() < 0.01, "{one}");
    let long = "the favor of the gods ".repeat(40);
    let wrapped = laid(&mut w, &mut t, &long);
    assert!(wrapped > one + 1.0, "{wrapped} vs {one}");
    assert!((laid(&mut w, &mut t, "45") - one).abs() < 0.01);
    w.close(&mut t);
}

/// Shows `page` and runs one frame's layout; the text layouts it made.
fn layouts_of(w: &mut OptionsWindow, t: &mut Tree, r: &mut Resources, page: usize) -> usize {
    use crate::game::text::LAYOUTS;
    w.goto_page(page);
    w.show(t);
    let before = LAYOUTS.get();
    w.layout_tabs(t, r);
    let made = LAYOUTS.get() - before;
    let _ = r.drain();
    made
}

/// A frame measures the rows of the page shown, once, and of no other; a
/// page shown later is measured then, and only a text of its own that
/// changes measures it again. Catches every page measured at the open
/// (thousands of layouts, made again while a string was pending or a host line
/// changed), or a page left unmeasured.
#[test]
fn only_the_page_shown_is_measured_and_once() {
    let mut t = tree();
    let mut r = glyph_res(&t);
    let mut w = open_general(&mut t);
    let measured = |w: &OptionsWindow| -> Vec<usize> {
        (0..w.views.len())
            .filter(|&p| w.measured[p].is_some())
            .collect()
    };
    // The most layouts a page's rows take: a label and three values each.
    let most = |w: &OptionsWindow, p: usize| 4 * w.rows.iter().filter(|b| b.page == p).count();
    let status = Row::Status(pages::Status::FavorMessage);
    let line = w.rows.iter().find(|b| b.row == status).expect("the line");
    let (first, second) = (EDEN_TAB, line.page);
    assert_ne!(first, second);
    layouts_of(&mut w, &mut t, &mut r, first);
    assert_eq!(measured(&w), [first]);
    assert_eq!(layouts_of(&mut w, &mut t, &mut r, first), 0, "still");
    let made = layouts_of(&mut w, &mut t, &mut r, second);
    assert!((1..=most(&w, second)).contains(&made), "{made}");
    assert_eq!(measured(&w), [first, second]);
    assert_eq!(layouts_of(&mut w, &mut t, &mut r, first), 0, "kept");
    // Another page's host line changes: nothing on this one is measured.
    w.set_status_text(&mut t, pages::Status::FavorMessage, Some(("45", None)));
    assert_eq!(measured(&w), [first]);
    assert_eq!(layouts_of(&mut w, &mut t, &mut r, first), 0, "not its text");
    w.close(&mut t);
}

/// A search pick on a page never shown before stands in the middle of it
/// once the page's rows have their wrapped heights. Catches a pick scrolled by
/// the unmeasured rows' heights, or not at all (the view's range still that of
/// an empty page).
#[test]
fn a_search_pick_is_centred_on_a_page_shown_for_the_first_time() {
    let mut t = tree();
    let mut r = glyph_res(&t);
    let mut w = open_general(&mut t);
    let (mut scrolled, mut moved) = (0, 0);
    for page in EDEN_TAB..w.views.len() {
        let rows: Vec<usize> = (0..w.rows.len())
            .filter(|&k| w.rows[k].page == page)
            .collect();
        let k = rows[rows.len() / 2];
        let Some(frame) = w.rows[k].control.or(w.rows[k].label) else {
            continue;
        };
        w.locate(&mut t, k);
        let early = t.rect(frame).expect("the row").y;
        w.layout_tabs(&mut t, &mut r);
        let (row, view) = (t.rect(frame).unwrap(), w.views[page]);
        let view_h = t.rect(view).unwrap().h;
        let scroll = t.control_mut::<ScrollView>(view).unwrap();
        let middle = search::centre_pos(row.y, view_h, scroll.content_height());
        assert_eq!(scroll.pos(), middle, "page {page}, row {k}");
        scrolled += usize::from(middle > 0);
        moved += usize::from(middle > 0 && (row.y - early).abs() > 1.0);
    }
    assert!(scrolled > 0 && moved > 0, "{scrolled} {moved}");
    w.close(&mut t);
}

/// While a picked row's page waits for a client's text, the row is kept in
/// the middle until the player scrolls: a wheel turn then goes its way.
/// Catches the row put back in the middle each frame until the text lands.
#[test]
fn a_scroll_after_a_search_pick_holds() {
    use crate::game::GameInput;
    let mut t = tree();
    let mut r = glyph_res(&t);
    let mut w = open_general(&mut t);
    let pos = |t: &mut Tree, view| t.control_mut::<ScrollView>(view).unwrap().pos();
    // A row in the middle of a page that scrolls and waits for a text.
    let mut picks = 0..w.rows.len();
    let view = picks.find_map(|k| {
        w.locate(&mut t, k);
        w.layout_tabs(&mut t, &mut r);
        let view = w.views[w.rows[k].page];
        (w.centre.is_some() && pos(&mut t, view) > 100).then_some(view)
    });
    let view = view.expect("such a row");
    let picked = pos(&mut t, view);
    let mut frames = |w: &mut OptionsWindow, t: &mut Tree| {
        for _ in 0..30 {
            w.layout_tabs(t, &mut r);
            let _ = r.drain();
            t.advance(0.016);
        }
        pos(t, view)
    };
    assert_eq!(frames(&mut w, &mut t), picked, "in the middle");
    assert!(w.centre.is_some(), "and still waiting");
    let at = t.abs_rect(view).unwrap();
    let at = Rect::new(at.x + at.w / 2.0, at.y + at.h / 2.0, 0.0, 0.0);
    let at = t.scale().to_device(at);
    t.input(GameInput::PointerMoved([at.x, at.y]));
    t.input(GameInput::Wheel {
        pos: [at.x, at.y],
        delta: 120.0,
    });
    let scrolled = frames(&mut w, &mut t);
    assert!(scrolled < picked - 10, "{picked} -> {scrolled}");
    w.close(&mut t);
}

/// The feature list is as wide as its widest entry needs, at least its
/// 150 and at most half the page, and the Eden page starts right of it.
/// A long entry ("Farben der Chat-Markierungen" in de) no longer runs out
/// of the list. Fails with `relayout` at the fixed 150.
#[test]
#[allow(clippy::float_cmp, reason = "exact clamps of exact inputs")]
fn the_feature_list_fits_its_widest_entry() {
    use crate::game::widgets::list_box::ListBox;
    assert_eq!(feature_width(None, 700.0), FEATURE_LIST_W);
    assert_eq!(feature_width(Some(90.0), 700.0), FEATURE_LIST_W);
    assert_eq!(feature_width(Some(210.0), 700.0), 210.0);
    assert_eq!(feature_width(Some(500.0), 700.0), 350.0);

    let (mut t, mut r) = (tree(), res());
    crate::game::test_support::insert_ascii_faces(&mut r);
    let scale = *t.scale();
    let item = |s| LabelText::Authored(crate::game::ui_art::RichText::plain(s));
    let short = ListBox::new(vec![item("Chat")]);
    let long = ListBox::new(vec![item("Chat"), item("Farben der Chat-Markierungen")]);
    let (short_w, long_w) = (
        short.label_width(&mut r, &scale).expect("measured"),
        long.label_width(&mut r, &scale).expect("measured"),
    );
    assert!(long_w > short_w + 50.0, "{long_w} vs {short_w}");

    let prefs = OptionsPrefs::new();
    let mut w = open_tab(&mut t, &prefs, pages::EDEN_TAB);
    w.show(&mut t);
    w.feature_need = Some(210.0);
    w.relayout(&mut t);
    let list = w.feature_lists[0];
    let rect = t.rect(list).expect("laid");
    assert!((rect.w - 210.0).abs() < 0.01, "{rect:?}");
    let view = w.views[pages::EDEN_TAB];
    let page = t.rect(view).expect("laid");
    assert!(
        (page.x - (rect.x + 210.0 + FEATURE_GAP)).abs() < 0.01,
        "{page:?} {rect:?}"
    );
    w.close(&mut t);
}

/// A voice-log line takes runtime text, unparsed, and a table key after
/// it again; `None` hides it. Catches the text not shown or markup read in it.
#[test]
fn a_voice_log_line_shows_runtime_text() {
    let mut t = tree();
    let prefs = OptionsPrefs::new();
    let mut w = open_tab(&mut t, &prefs, pages::EDEN_TAB);
    let status = pages::Status::VoiceLog(1);
    let id = w
        .rows
        .iter()
        .find(|b| b.row == Row::Status(status))
        .and_then(|b| b.label)
        .expect("the line");
    assert!(!t.visible(id));
    w.set_status_text(&mut t, status, Some(("Blocked race <Charr>", None)));
    assert!(t.visible(id));
    let label = t.control_mut::<Label>(id).unwrap();
    assert_eq!(label.text_key(), None, "runtime text");
    let shown = crate::game::ui_art::RichText::from_text("Blocked race <Charr>");
    assert!(matches!(Label::text(label), LabelText::Authored(r) if r == &shown));
    let key = StringKey::Eden {
        text: eden_client::eden_text::EdenText::OptionsTtsVoiceLogEmpty,
        num: None,
    };
    w.set_status(&mut t, status, Some((key, None)));
    assert_eq!(t.control_mut::<Label>(id).unwrap().text_key(), Some(key));
    w.set_status(&mut t, status, None);
    assert!(!t.visible(id));
    w.close(&mut t);
}

/// The open builds every page (each client tab but the Eden one, and one
/// per Eden section entry), but lays out only the page shown; any other is
/// laid when it is shown. Catches a page left unbuilt, or a page shown without
/// being laid (its rows stay stacked at the top).
#[test]
fn the_open_builds_every_page_and_lays_each_when_shown() {
    let mut t = tree();
    let w = open_general(&mut t);
    let entries: usize = w.entries.iter().map(Vec::len).sum();
    assert_eq!(w.views.len(), PAGES.len() - 1 + entries);
    for page in 0..w.views.len() {
        assert!(
            w.rows.iter().any(|b| b.page == page),
            "page {page} has rows"
        );
    }
    let mut w = w;
    // The control rows of a page, by their tops.
    let tops = |t: &Tree, w: &OptionsWindow, page: usize| -> Vec<Unit> {
        w.rows
            .iter()
            .filter(|b| b.page == page && matches!(b.row, Row::Check { .. }))
            .filter_map(|b| b.control.and_then(|c| t.rect(c)).map(|r| r.y))
            .collect()
    };
    // A later page with several check rows: unlaid while hidden.
    let page = (1..w.views.len())
        .find(|&p| tops(&t, &w, p).len() > 2)
        .expect("a page of check rows");
    assert!(
        tops(&t, &w, page).iter().all(|&y| y == 0.0),
        "hidden: not laid"
    );
    w.goto_page(page);
    w.show(&mut t);
    let laid = tops(&t, &w, page);
    assert!(laid.windows(2).all(|p| p[1] > p[0]), "shown: laid {laid:?}");
    w.close(&mut t);
}

/// Every frame's rect, root first.
fn all_rects(t: &Tree) -> Vec<(FrameId, Option<Rect>)> {
    let mut out = Vec::new();
    let mut stack = vec![t.root()];
    while let Some(id) = stack.pop() {
        out.push((id, t.abs_rect(id)));
        stack.extend(t.children(id).iter().copied());
    }
    out
}

/// The relayout in one batch ([`Tree::batch_layout`]) lays every frame
/// where the rect-by-rect relayout (the whole tree re-laid per rect) does:
/// every page visible, the window narrowed so every row moves.
/// Catches a batch that leaves an anchored frame at its old rect, or a row
/// placed from a rect read before the tree was re-laid.
#[test]
fn the_batched_relayout_lays_every_frame_as_the_unbatched_one() {
    let laid = |batched: bool| {
        let mut t = tree();
        let w = open_general(&mut t);
        for &view in &w.views {
            t.set_visible(view, true);
        }
        let r = t.rect(w.window).expect("the window");
        t.set_rect(w.window, Rect::new(r.x, r.y, r.w - 40.0, r.h));
        if batched {
            w.relayout(&mut t);
        } else {
            w.place_rows(&mut t);
        }
        all_rects(&t)
    };
    let (batched, unbatched) = (laid(true), laid(false));
    assert!(batched.len() > 1000, "{} frames", batched.len());
    let differ: Vec<_> = batched
        .iter()
        .zip(&unbatched)
        .filter(|(a, b)| a != b)
        .take(5)
        .collect();
    assert!(differ.is_empty(), "{differ:?}");
    assert_eq!(batched.len(), unbatched.len());
}

/// The Options window open on the Eden tab's page that holds GWToolbox's
/// "Enable the following features:" (General > Widgets).
fn open_modules(t: &mut Tree, prefs: &OptionsPrefs) -> (OptionsWindow, usize) {
    use super::nest::{Feature, Section};
    let mut w = open_tab(t, prefs, pages::EDEN_TAB);
    let section = w
        .categories()
        .iter()
        .position(|&s| s == Section::General)
        .expect("General");
    w.select_category(t, section);
    let entry = w
        .entries()
        .iter()
        .position(|e| e.features.contains(&Feature::Widgets))
        .expect("the Widgets entry");
    w.select_feature(t, entry);
    let view = w.nest_view(section, entry);
    (w, view)
}

/// The optional features' boxes.
fn module_boxes(w: &OptionsWindow) -> Vec<&Built> {
    w.rows
        .iter()
        .filter(|b| matches!(b.row, Row::Check { name, .. } if name == MODULE_BOX))
        .collect()
}

/// "Enable the following features:" is the table: one box per
/// `registry::MODULES` row, in its order (GWToolbox's, sorted by name), each
/// labelled with the module's name and bound to the feature's own switch —
/// the switch its own page shows, no second one — after the heading and
/// GWToolbox's line, on the Toolbox Settings rows' page; the not-built
/// Discord box is disabled. Catches a box missing, out of order, bound to a
/// pref with no page of its own, or placed elsewhere.
#[test]
fn the_feature_list_is_the_module_table() {
    use eden_client::eden_text::{EdenText, template};
    use eden_client::ui_strings::Language;
    let names: Vec<&str> = registry::MODULES
        .iter()
        .map(|m| template(m.label, Language::ENGLISH))
        .collect();
    let mut sorted = names.clone();
    sorted.sort_unstable();
    assert_eq!(names, sorted, "GWToolbox's order: by name");
    assert_eq!(names.first(), Some(&"Backup"));
    let mut t = tree();
    let (w, view) = open_modules(&mut t, &OptionsPrefs::new());
    let boxes = module_boxes(&w);
    assert_eq!(boxes.len(), registry::MODULES.len());
    for (b, m) in boxes.iter().zip(&registry::MODULES) {
        let Row::Check { text, pref, .. } = b.row else {
            unreachable!("a box")
        };
        assert_eq!(text, Text::Eden(m.label));
        assert_eq!(pref, PrefId::Eden(m.pref));
        assert_eq!(b.page, view, "{:?}", m.pref);
        // The feature's own switch has its own row elsewhere, unless the
        // box is its only control (registered with no row).
        let own = w.rows.iter().find(|o| {
            matches!(o.row, Row::Check { name, pref: p, .. } if name != MODULE_BOX && p == pref)
        });
        let boxed_only = registry::SETTINGS
            .iter()
            .any(|s| s.pref() == Some(m.pref) && s.control == registry::Control::NoRow);
        match own {
            Some(own) => assert_ne!(own.page, view, "{:?}", m.pref),
            None => assert!(boxed_only, "{:?}: its own switch's row", m.pref),
        }
    }
    let first = w
        .rows
        .iter()
        .position(|b| matches!(b.row, Row::Check { name, .. } if name == MODULE_BOX))
        .expect("a box");
    assert_eq!(
        w.rows[first - 2].row,
        Row::Header(Text::Eden(EdenText::OptionsModulesHeader))
    );
    assert_eq!(
        w.rows[first - 1].row,
        Row::Note(Text::Eden(EdenText::OptionsModulesNote))
    );
    let save = w
        .rows
        .iter()
        .position(|b| {
            matches!(
                b.row,
                Row::Check {
                    pref: PrefId::Eden(EdenPref::SaveLocationData),
                    ..
                }
            )
        })
        .expect("Save Location Data");
    assert_eq!(w.rows[save].page, view, "with the Toolbox Settings rows");
    let discord_pref = PrefId::Eden(EdenPref::DiscordEnabled);
    let discord = boxes
        .iter()
        .find(|b| matches!(b.row, Row::Check { pref, .. } if pref == discord_pref))
        .and_then(|b| b.control)
        .expect("Discord");
    assert!(!t.is_enabled(discord), "not built");
    w.close(&mut t);
}

/// The module table covers every switch registered as a module's only
/// control: each of those is in `registry::MODULES` once, and each is on by
/// default, as GWToolbox enables those modules. Catches a module switch added
/// with no box, listed twice, or defaulted off.
#[test]
fn every_module_only_switch_has_its_box() {
    use eden_client::options::spec;
    let module_texts: Vec<_> = registry::MODULES.iter().map(|m| m.label).collect();
    let only_boxed: Vec<EdenPref> = registry::SETTINGS
        .iter()
        .filter(|s| s.control == registry::Control::NoRow && module_texts.contains(&s.label))
        .filter_map(registry::Setting::pref)
        .collect();
    assert_eq!(only_boxed.len(), 15, "{only_boxed:?}");
    for pref in only_boxed {
        let boxes = registry::MODULES.iter().filter(|m| m.pref == pref).count();
        assert_eq!(boxes, 1, "{pref:?}");
        let default = spec(PrefId::Eden(pref)).map(|s| s.default);
        assert_eq!(default, Some(1), "{pref:?}");
    }
}

/// Ticking a feature's box writes that feature's switch (one change, the
/// pref's id) and the switch's own box on its page follows; unticking
/// writes it back. Fails when the box is built over another pref.
#[test]
fn ticking_a_feature_box_writes_its_switch() {
    let mut t = tree();
    let mut prefs = OptionsPrefs::new();
    let (mut w, _) = open_modules(&mut t, &prefs);
    let pref = PrefId::Eden(EdenPref::DangerRingsEnabled);
    let find = |w: &OptionsWindow, module: bool| {
        w.rows
            .iter()
            .find(|b| {
                matches!(b.row, Row::Check { name, pref: p, .. }
                    if p == pref && (name == MODULE_BOX) == module)
            })
            .and_then(|b| b.control)
            .expect("a box")
    };
    let (module, own) = (find(&w, true), find(&w, false));
    assert_eq!(prefs.get(pref), 0, "off by default");
    assert!(!t.control_mut::<CheckBox>(module).unwrap().checked());
    assert_eq!(
        w.notify(&mut t, &mut prefs, Notify::CheckedOn(module)),
        OptionsEvent::Changed(vec![pref])
    );
    assert_eq!(prefs.get(pref), 1);
    assert!(t.control_mut::<CheckBox>(own).unwrap().checked());
    w.notify(&mut t, &mut prefs, Notify::CheckedOff(module));
    assert_eq!(prefs.get(pref), 0);
    assert!(!t.control_mut::<CheckBox>(own).unwrap().checked());
    w.close(&mut t);
}

/// At s0 the boxes stand in GWToolbox's columns: `floor(page width / 170)`
/// of them, `ceil(17 / columns)` boxes each, filled top to bottom, each 170
/// wide, under the line, inside the page. Fails with one box per row (the plain
/// check layout).
#[test]
fn the_feature_boxes_stand_in_columns_at_s0() {
    let mut t = tree();
    let (w, view) = open_modules(&mut t, &OptionsPrefs::new());
    // The rows' width: the page less its scroll bar.
    let width = page_width(t.rect(w.views[view]).expect("laid").w);
    let boxes = module_boxes(&w);
    let (columns, per_column) = module_columns(boxes.len(), width);
    assert!(columns >= 2, "{width} wide: {columns}");
    assert_eq!(per_column, boxes.len().div_ceil(columns));
    let rect = |b: &Built| t.rect(b.control.expect("a box")).expect("laid");
    let top = rect(boxes[0]);
    let note = w
        .rows
        .iter()
        .find(|b| {
            b.row
                == Row::Note(Text::Eden(
                    eden_client::eden_text::EdenText::OptionsModulesNote,
                ))
        })
        .and_then(|b| b.label)
        .and_then(|id| t.rect(id))
        .expect("the line");
    assert!(top.y >= note.y + note.h, "under the line");
    for (i, b) in boxes.iter().enumerate() {
        let r = rect(b);
        #[allow(clippy::cast_precision_loss, reason = "a few columns")]
        let x = i.checked_div(per_column).unwrap_or(0) as Unit * MODULE_COLUMN;
        assert!((r.x - x).abs() < 1e-3, "{i}: x {} vs {x}", r.x);
        assert!((r.w - MODULE_COLUMN).abs() < 1e-3);
        assert!(r.x + r.w <= width + 1e-3, "{i}: inside the page");
        let line = rect(boxes[i % per_column]);
        assert!((r.y - line.y).abs() < 1e-3, "{i}: its line's y");
    }
    assert!(rect(boxes[1]).y > top.y, "top to bottom");
    w.close(&mut t);
}

/// The interface size's drop list: the desktop's six sizes in its own
/// preference; on the mobile interface four in the other one, and a pick
/// changes that one alone.
///
/// Fails when the mobile interface has the desktop's row.
#[test]
fn the_mobile_interface_has_its_own_size_row() {
    let desktop = PrefId::Enum(enum_pref::INTERFACE_SIZE);
    let mobile = PrefId::Value(value::MOBILE_UI_SCALE);
    for (on, pref, sizes, at) in [(false, desktop, 6, 1), (true, mobile, 4, 3)] {
        let mut t = tree();
        if on {
            t.set_mobile_places(&[]);
        }
        let mut prefs = OptionsPrefs::new();
        let mut w = open_tab(&mut t, &prefs, 1);
        let rows: Vec<_> = w
            .rows
            .iter()
            .filter_map(|b| match b.row {
                Row::Drop { pref, items, .. } if pref == desktop || pref == mobile => {
                    Some((pref, items.len()))
                }
                _ => None,
            })
            .collect();
        assert_eq!(rows, [(pref, sizes)]);
        let drop = control(&w, "DropScale");
        let list = t.control_mut::<DropList>(drop).unwrap();
        assert_eq!(list.selected(), at, "the default");
        list.set_selected(2);
        let event = w.notify(&mut t, &mut prefs, Notify::Selected { id: drop, index: 2 });
        assert_eq!(event, OptionsEvent::Changed(vec![pref]));
        assert_eq!([desktop, mobile].map(|p| prefs.is_set(p)), [!on, on]);
        assert_eq!(prefs.get(pref), 1, "Large");
        w.close(&mut t);
    }
}

/// General starts with the text language: the 12 languages with text, each
/// named in itself; the search finds the row by such a name in any language,
/// and a pick is the preference's change.
///
/// Fails with the client's names (`Text::Client`) as items.
#[test]
fn the_text_language_list_names_each_language_in_itself() {
    use eden_client::eden_text::template;
    use eden_client::ui_strings::{Landed, Language, UiText};
    let pref = PrefId::Value(value::LANGUAGE);
    let (mut t, mut r) = (tree(), res());
    r.strings().set_language(Language(8));
    let mut w = open_general(&mut t);
    let list = control(&w, "LanguagesDropList");
    let at = w
        .rows
        .iter()
        .position(|b| b.control == Some(list))
        .expect("the row");
    let Row::Drop { text, items, .. } = w.rows[at].row else {
        panic!("a drop list");
    };
    assert_eq!(text, Text::Client(0x561));
    let shown: Vec<(&str, u32)> = items
        .iter()
        .map(|&(name, v)| match name {
            Text::Eden(name) => (template(name, Language(8)), v),
            Text::Client(id) | Text::ClientWith(id, _) => panic!("the client's string {id:#x}"),
        })
        .collect();
    assert_eq!(shown.len(), 12);
    assert_eq!(shown[..2], [("English", 0), ("한국어", 1)]);
    assert_eq!(shown[10..], [("Русский", 10), ("Bork! Bork! Bork!", 17)]);
    let mut prefs = OptionsPrefs::new();
    for &(_, v) in items {
        prefs.set(pref, v);
        assert_eq!(prefs.get(pref), v, "a value the preference holds");
    }

    // The first search asks for the label.
    w.find.query = "text lang".to_owned();
    w.search_frame(&mut t, &mut r);
    let epoch = r.strings().epoch();
    r.strings().land(Landed {
        key: StringKey::Id(0x561),
        epoch,
        result: Ok(std::sync::Arc::new(UiText::from_rich(
            crate::game::ui_art::RichText::plain("Text Language:"),
        ))),
    });
    for query in ["language", "deutsch"] {
        w.find.query = query.to_owned();
        w.search_frame(&mut t, &mut r);
        let found = w.find.results();
        assert!(found.contains(&(Some(at), true)), "{query}: {found:?}");
    }

    let mut prefs = OptionsPrefs::new();
    t.control_mut::<DropList>(list).unwrap().set_selected(3);
    let pick = Notify::Selected { id: list, index: 3 };
    let event = w.notify(&mut t, &mut prefs, pick);
    assert_eq!(event, OptionsEvent::Changed(vec![pref]));
    assert_eq!(prefs.get(pref), 3);
    w.close(&mut t);
}

/// The Sound page stands as the client's: each slider the page's width under
/// its label, the quality's words over its ends and no number, then the mute
/// box, the speakers' line and a centred "Reset All". **Fails if** a slider
/// goes beside its label again or the rows change order.
#[test]
fn the_sound_page_stands_as_the_clients() {
    let mut t = tree();
    let w = open_tab(&mut t, &OptionsPrefs::new(), pages::SOUND_TAB);
    let rows: Vec<&Built> = w
        .rows
        .iter()
        .filter(|b| b.page == pages::SOUND_TAB)
        .collect();
    let rect = |id: Option<FrameId>| t.rect(id.expect("a frame")).expect("rect");
    let mut below = 0.0;
    for b in &rows {
        let first = rect(b.label.or(b.control));
        assert!(first.y + 1e-3 >= below, "{:?} overlaps", b.row);
        let last = rect(b.control.or(b.label));
        below = last.y + last.h;
        if matches!(b.row, Row::Slider { .. }) {
            assert!(last.y + 1e-3 >= first.y + first.h, "{:?} beside", b.row);
            assert!(last.x.abs() < 1e-3);
        }
    }
    let at = |name: &str| {
        rows.iter()
            .position(|b| b.control == Some(control(&w, name)))
    };
    let quality = at("SliderSoundQuality").unwrap();
    assert!(Some(quality) < at("CheckMuteInBackground"));
    assert_eq!(rows[quality].value, None);
    let slider = rect(rows[quality].control);
    let [left, right] = rows[quality].ends.expect("its words");
    let (left, right) = (rect(Some(left)), rect(Some(right)));
    assert!(left.x.abs() < 1e-3 && left.y + left.h <= slider.y + 1e-3);
    assert!((right.x + right.w - slider.w).abs() < 1e-3);
    let reset = rect(rows.last().unwrap().control);
    assert!((reset.x * 2.0 + reset.w - slider.w).abs() < 1e-3, "centred");
}
