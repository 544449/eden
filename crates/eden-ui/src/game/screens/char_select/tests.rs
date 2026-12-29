use super::info_block::{InfoLine, info_lines, mode_icon_tip};
use super::lines::{measure_rich, slot_line};
use super::*;
use crate::game::measure::Measure;
use crate::game::screens::{PregameEvent, char_delete};
use crate::game::strings::Strings;
use crate::game::text::{self, LayoutFlags, SlotValue, TextRequest, effect};
use crate::game::ui_art::RichText;
use crate::game::widgets::button::{self, ButtonSkin};
use crate::game::widgets::edit_box::EditBox;
use crate::game::widgets::{caption_buttons, drop_list};
use crate::game::{Notify, Rect, TextSource};
use eden_client::pregame::CharacterCard;
use eden_client::skills_window::grouping::text::CAMPAIGN as CAMPAIGN_NAMES;
use eden_client::ui_forms::UiForms;
use eden_client::ui_missions::MissionNames;
use eden_client::ui_strings::StringKey;
use eden_client::{CharacterName, profession_string_id};

use crate::game::{FaceHeights, KeyEvent, Modifiers, ScaleInputs, UiKey, UiScale, UiScaleLevel};
use eden_client::qol::beta_modes::BetaModes;

fn heights() -> FaceHeights {
    crate::game::test_support::stepped_heights()
}

/// The children carry their codes: `CharCreate` 10, `Info` 14,
/// the store button 9; every code is distinct.
#[test]
fn the_children_carry_the_clients_codes() {
    let code_of = |name: &str| CHILDREN.iter().find(|c| c.name == name).map(|c| c.code);
    assert_eq!(code_of("CharCreate"), Some(10));
    assert_eq!(code_of("Info"), Some(14));
    assert_eq!(code_of("Purchase"), Some(9));
    assert_eq!(code_of("Sort"), Some(23));
    let mut codes: Vec<u32> = CHILDREN.iter().map(|c| c.code).collect();
    codes.sort_unstable();
    codes.dedup();
    assert_eq!(codes.len(), CHILDREN.len());
}

fn tree(level: UiScaleLevel, device: [u32; 2]) -> Tree {
    Tree::new(UiScale::new(
        ScaleInputs::desktop(level),
        &heights(),
        device,
    ))
}

/// The fixture's second card, as a player would type it. A literal, so
/// no test reads a name.
const BRAVO: &str = "Synthetic Bravo";

fn build_with(
    model: &PregameModel,
    level: UiScaleLevel,
    device: [u32; 2],
) -> (Tree, CharSelectScreen) {
    let mut t = tree(level, device);
    let mut res = Resources::synthetic(heights());
    let root = t.root();
    let s = build_char_select(&mut t, &mut res, root, None, model);
    // These tests click at build time, before the
    // create fade-in has run (`the_screen_fades_in_on_create` covers it).
    s.finish_fade(&mut t);
    (t, s)
}

fn build(model: &PregameModel) -> (Tree, CharSelectScreen) {
    build_with(model, UiScaleLevel::Normal, [1024, 768])
}

/// OURS (when controls overflow, the buttons shrink to still fit the
/// text and not overflow): at
/// every interface scale on 1280×800 the bottom row's shown buttons do
/// not overlap, and each is at least its label plus the frame's padding
/// wide. The client places each by its own form row, so at Level4 the
/// left- and right-locked groups overlapped.
///
/// Fails with the fit off: at Level4, `Play` covers the end of `EditAcct`.
#[test]
#[allow(
    clippy::many_single_char_names,
    reason = "fixture tree, scale and rects"
)]
fn the_bottom_row_fits_at_every_scale() {
    let labels = [
        ("Logout", "Log Out"),
        ("EditAcct", "Edit Account"),
        ("CharRename", "Rename"),
        ("Play", "Play"),
        ("PlayNoChar", "Play"),
        ("CharCreate", "Create"),
        ("CharCreateNoChar", "Create"),
        ("CharDelete", "Delete"),
    ];
    for level in UiScaleLevel::ALL {
        let (mut t, s) = build_with(&PregameModel::demo(), level, [1280, 800]);
        let mut res = Resources::synthetic(heights());
        with_faces_every_step(&mut res);
        for (name, text) in labels {
            let id = CHILDREN
                .iter()
                .find(|d| d.name == name)
                .and_then(|d| d.text);
            land(&mut res, StringKey::Id(id.expect("a label")), text);
        }
        s.place_measured(&mut t, &mut res, None);
        let scale = *t.scale();
        let m = Measure::line(u32::MAX).effects(effect::SOFT_SHADOW | effect::MNEMONIC);
        let mut row: Vec<(&str, Rect, Unit)> = labels
            .iter()
            .filter_map(|&(name, text)| {
                let id = s.ids().child(name)?;
                t.visible(id).then_some(())?;
                let w = measure_rich(&mut res, &scale, &RichText::plain(text), &[], m)?[0];
                Some((name, t.rect(id)?, w + button::BORDER_SUM[0]))
            })
            .collect();
        row.sort_by(|a, b| a.1.x.total_cmp(&b.1.x));
        assert!(row.len() >= 4, "{level:?}: {row:?}");
        for pair in row.windows(2) {
            let ((a, ra, _), (b, rb, _)) = (pair[0], pair[1]);
            assert!(
                ra.right() <= rb.x + 1e-3,
                "{level:?}: {a} {ra:?} over {b} {rb:?}"
            );
        }
        for (name, r, min) in &row {
            assert!(r.w + 1e-3 >= *min, "{level:?}: {name} {r:?} under {min}");
        }
    }
}

fn route(t: &mut Tree, s: &mut CharSelectScreen, n: Notify) -> Option<PregameEvent> {
    let mut res = Resources::synthetic(heights());
    s.event(t, &mut res, &n)
}

#[test]
fn the_plain_form_has_every_child() {
    eden_client::text_styles::use_test_text_styles();
    let form = PLAIN.forms().form(FORM).expect("the form");
    for d in CHILDREN {
        assert!(form.control(d.name).is_some(), "{}", d.name);
    }
}

/// The plain form at Normal on a 1024×768 screen: the buttons in one row at
/// the bottom, the ring's band over them to the full width, the sort list,
/// the info block and the store panel at the top.
#[test]
#[allow(clippy::float_cmp, reason = "whole-unit places, compared exactly")]
fn the_plain_form_places_the_screen() {
    eden_client::text_styles::use_test_text_styles();
    let (t, s) = build(&PregameModel::demo());
    let rect = |name: &str| t.rect(s.ids().child(name).unwrap()).unwrap();
    let row = [
        "Logout",
        "EditAcct",
        "CharRename",
        "Play",
        "CharCreate",
        "CharDelete",
    ]
    .map(rect);
    for pair in row.windows(2) {
        assert!(pair[0].right() <= pair[1].x, "{pair:?}");
    }
    assert!(row.iter().all(|r| r.bottom() == 768.0), "{row:?}");
    assert_eq!((row[0].x, row[5].right()), (0.0, 1024.0));
    assert_eq!(rect("PlayNoChar"), row[3]);
    assert_eq!(rect("CharCreateNoChar"), row[4]);
    let band = rect("Selector");
    assert_eq!((band.x, band.w, band.bottom()), (0.0, 1024.0, 768.0));
    // The sort drop list splits its form rect: the label (36 wide), half a Body
    // line (6), then the list.
    let (label, list) = (t.rect(s.ids().sort_label).unwrap(), rect("Sort"));
    assert_eq!((label.w, label.h), (36.0, 16.0));
    assert_eq!((list.x, list.w), (label.right() + 6.0, 175.0));
    // The client centres the style 8 label (16 high) on the list. OURS: its
    // cap band moves onto the list text's, the middle of the bar's text rect
    // (11 down, 9 up): one lower.
    assert_eq!(label.y, list.y + (list.h - label.h) * 0.5 + 1.0);
    // The store panel at its native 244 × 256, right.
    let store = rect("Purchase");
    assert_eq!((store.right(), store.w, store.h), (1024.0, 244.0, 256.0));
    // Zero form widths take the native size, kept by the right lock.
    let (terr, status) = (rect("CurrTerritory"), rect("StatusOverride"));
    assert!(terr.w > 0.0 && terr.right() < status.x);
    assert_eq!((terr.y, terr.h), (status.y, status.h));
    // Zero form height: the native line, kept by the bottom lock.
    let slots = rect("SlotCount");
    assert_eq!((slots.x, slots.w), (0.0, 1024.0));
    assert!(slots.h > 0.0 && slots.bottom() <= row[0].y);
    // The backdrop is the first child and covers the screen.
    assert_eq!(t.children(s.frame).first(), Some(&s.ids().backdrop));
    assert_eq!(
        t.rect(s.ids().backdrop).unwrap(),
        Rect::new(0.0, 0.0, 1024.0, 768.0)
    );
}

/// The children of `s` whose rects meet a caption button's.
fn under_caption_buttons(t: &Tree, s: &CharSelectScreen) -> Vec<&'static str> {
    use super::super::super::widgets::caption_buttons::CaptionButton;
    let root = t.rect(t.root()).unwrap();
    let meets = |a: Rect, b: Rect| {
        a.w > 0.0
            && a.h > 0.0
            && a.x < b.right()
            && b.x < a.right()
            && a.y < b.bottom()
            && b.y < a.bottom()
    };
    CHILDREN
        .iter()
        .filter(|d| {
            let Some(r) = s.ids().child(d.name).and_then(|id| t.rect(id)) else {
                return false;
            };
            CaptionButton::ALL
                .iter()
                .any(|b| meets(r, b.rect([root.w, root.h])))
        })
        .map(|d| d.name)
        .collect()
}

/// With the caption buttons shown no
/// child meets one, at two screen sizes and after a re-place; the group
/// keeps its form spacing and moves by the buttons' width and that spacing;
/// hidden, the form rects again (`StatusOverride` under them, as the client draws it).
/// Fails when the shift leaves out `caption_buttons::span`.
#[test]
fn the_top_right_group_clears_the_caption_buttons() {
    eden_client::text_styles::use_test_text_styles();
    for device in [[1024, 768], [1280, 800]] {
        let (mut t, mut s) = build_with(&PregameModel::demo(), UiScaleLevel::Normal, device);
        let ids = [
            s.ids().child("StatusOverride").unwrap(),
            s.ids().child("CurrTerritory").unwrap(),
        ];
        let rect = |t: &Tree, name: &str| {
            let id = if name == "StatusOverride" {
                ids[0]
            } else {
                ids[1]
            };
            t.rect(id).unwrap()
        };
        let status = rect(&t, "StatusOverride");
        let terr = rect(&t, "CurrTerritory");
        assert_eq!(
            under_caption_buttons(&t, &s),
            ["StatusOverride"],
            "the client's"
        );
        s.set_caption_buttons(&mut t, true);
        assert_eq!(under_caption_buttons(&t, &s), Vec::<&str>::new());
        let moved = rect(&t, "StatusOverride");
        let by = caption_buttons::span() + status.x - terr.right();
        assert_eq!(moved.x, status.x - by);
        assert_eq!(rect(&t, "CurrTerritory").right(), terr.right() - by);
        let mut res = Resources::synthetic(heights());
        s.place_measured(&mut t, &mut res, None);
        assert_eq!(rect(&t, "StatusOverride"), moved, "after a re-place");
        s.set_caption_buttons(&mut t, false);
        assert_eq!(rect(&t, "StatusOverride"), status);
        assert_eq!(rect(&t, "CurrTerritory"), terr);
    }
}

/// The archive path: a forms file's `[UiCharSelect]` places the children
/// (here a made-up `Play`, so the plain form cannot be what placed it).
#[test]
fn a_forms_file_places_the_children() {
    eden_client::text_styles::use_test_text_styles();
    let text = b"[UiCharSelect]\nDefSize=1024,768\nPlay=600,700,130,30,rb\n";
    let forms = UiForms::parse(text).unwrap();
    let mut t = tree(UiScaleLevel::Normal, [1024, 768]);
    let mut res = Resources::synthetic(heights());
    let root = t.root();
    let s = build_char_select(&mut t, &mut res, root, Some(&forms), &PregameModel::demo());
    assert_eq!(
        t.rect(s.play).unwrap(),
        Rect::new(600.0, 700.0, 130.0, 30.0)
    );
}

#[test]
fn the_tree_builds_at_all_six_sizes() {
    eden_client::text_styles::use_test_text_styles();
    for level in UiScaleLevel::ALL {
        for device in [[1024, 768], [1280, 800], [1920, 1080], [800, 600]] {
            let (mut t, s) = build_with(&PregameModel::demo(), level, device);
            let screen = t.rect(t.root()).unwrap();
            for (d, &id) in CHILDREN.iter().zip(&s.ids().children) {
                assert_eq!(t.name(id), Some(d.name));
                let r = t.rect(id).unwrap();
                assert!(
                    r.x >= -0.5 && r.right() <= screen.w + 0.5 && r.bottom() <= screen.h + 0.5,
                    "{level:?} {device:?} {} {r:?}",
                    d.name
                );
            }
            let mut res = Resources::synthetic(heights());
            let _ = t.frame(&mut res);
        }
    }
}

fn state(t: &Tree, s: &CharSelectScreen, name: &str) -> (bool, bool) {
    let id = s.ids().child(name).unwrap();
    (t.visible(id), t.is_enabled(id))
}

#[test]
fn enable_states_follow_the_roster() {
    eden_client::text_styles::use_test_text_styles();
    let (t, s) = build(&PregameModel::demo());
    assert_eq!(s.selected(), Some(0));
    assert_eq!(state(&t, &s, "Play"), (true, true));
    assert_eq!(state(&t, &s, "CharCreate"), (true, true));
    assert!(!state(&t, &s, "PlayNoChar").0);
    assert!(!state(&t, &s, "CharCreateNoChar").0);
    assert_eq!(state(&t, &s, "CharDelete"), (true, true));
    assert_eq!(state(&t, &s, "CharRename"), (false, false));
    assert_eq!(state(&t, &s, "StatusOverride"), (true, true));
    assert!(!state(&t, &s, "TxtAcctRestrict").0);
    assert!(!state(&t, &s, "Purchase").0);

    // The pair keys on the selection, not the roster size.
    let (mut t, mut s) = build(&PregameModel::demo());
    s.select(&mut t, None);
    assert!(!state(&t, &s, "Play").0);
    assert_eq!(state(&t, &s, "PlayNoChar"), (true, false));
    assert_eq!(state(&t, &s, "CharDelete"), (true, false));

    let (t, s) = build(&PregameModel::empty());
    assert_eq!(s.selected(), None);
    assert!(!state(&t, &s, "Play").0);
    assert!(!state(&t, &s, "CharCreate").0);
    assert_eq!(state(&t, &s, "PlayNoChar"), (true, false));
    assert_eq!(state(&t, &s, "CharCreateNoChar"), (true, true));
    assert_eq!(state(&t, &s, "CharDelete"), (true, false));
    assert_eq!(state(&t, &s, "StatusOverride"), (true, false));
}

/// `n < cap` gates Create; the restrictions show their children.
#[test]
fn capacity_and_restrictions_gate_their_children() {
    eden_client::text_styles::use_test_text_styles();
    let mut model = PregameModel::demo();
    let n = u32::try_from(model.roster.characters().len()).unwrap();
    model.capacity = Some(n);
    model.restrictions = Restrictions {
        account_restricted: true,
        rename_available: true,
        store_promotion: true,
    };
    let (mut t, mut s) = build(&model);
    assert_eq!(state(&t, &s, "CharCreate"), (true, false));
    assert_eq!(state(&t, &s, "CharRename"), (true, true));
    assert!(state(&t, &s, "TxtAcctRestrict").0);
    assert_eq!(state(&t, &s, "Purchase"), (true, true));
    // GWToolbox's switch hides the store message, and back.
    s.set_store_hidden(&mut t, true);
    assert_eq!(state(&t, &s, "Purchase"), (false, false));
    s.set_store_hidden(&mut t, false);
    assert_eq!(state(&t, &s, "Purchase"), (true, true));
    let count = s.ids().child("SlotCount").unwrap();
    let source = |t: &mut Tree| t.control_mut::<SlotCount>(count).unwrap().text_source();
    assert_eq!(source(&mut t), TextSource::Authored(SLOT_COUNT_TEXT));
    // No capacity: the count's digits, no client string.
    let mut uncapped = PregameModel::demo();
    uncapped.capacity = None;
    s.set_model(&mut t, &uncapped);
    assert_eq!(source(&mut t), TextSource::Authored(0));
    // set_model re-feeds everything: room again, rename gone.
    s.set_model(&mut t, &PregameModel::demo());
    assert_eq!(state(&t, &s, "CharCreate"), (true, true));
    assert_eq!(state(&t, &s, "CharRename"), (false, false));
    s.set_model(&mut t, &PregameModel::empty());
    assert_eq!(s.selected(), None);
    assert_eq!(state(&t, &s, "CharCreateNoChar"), (true, true));
}

fn click(t: &mut Tree, s: &mut CharSelectScreen, id: FrameId) -> Vec<PregameEvent> {
    let r = t.abs_rect(id).unwrap();
    let p = t.scale().to_device(r);
    let at = [p.x + p.w * 0.5, p.y + p.h * 0.5];
    let mut out = Vec::new();
    for ev in [
        crate::game::GameInput::PointerMoved(at),
        crate::game::GameInput::PointerButton {
            pos: at,
            primary: true,
            pressed: true,
        },
        crate::game::GameInput::PointerButton {
            pos: at,
            primary: true,
            pressed: false,
        },
    ] {
        for n in t.input(ev) {
            out.extend(route(t, s, n));
        }
    }
    out.extend(s.poll(t));
    out
}

fn type_text(t: &mut Tree, s: &mut CharSelectScreen, text: &str) {
    for ch in text.chars() {
        for n in t.text(ch).notifies {
            assert!(route(t, s, n).is_none());
        }
    }
}

fn key(key: UiKey) -> KeyEvent {
    KeyEvent {
        key,
        pressed: true,
        repeat: false,
        mods: Modifiers::default(),
    }
}

fn backspace(t: &mut Tree, s: &mut CharSelectScreen) {
    for n in t.key(key(UiKey::Backspace)).notifies {
        assert!(route(t, s, n).is_none());
    }
}

#[test]
fn buttons_emit_events_and_never_names() {
    eden_client::text_styles::use_test_text_styles();
    let (mut t, mut s) = build(&PregameModel::demo());
    let ids = *s.ids();
    let id = |n: &str| ids.child(n).unwrap();
    assert_eq!(
        click(&mut t, &mut s, id("Play")),
        vec![PregameEvent::PlayClicked { slot: 0 }]
    );
    assert_eq!(
        click(&mut t, &mut s, id("Logout")),
        vec![PregameEvent::LogoutClicked]
    );
    assert_eq!(
        click(&mut t, &mut s, id("EditAcct")),
        vec![PregameEvent::EditAccountClicked]
    );
    assert_eq!(
        click(&mut t, &mut s, id("CharCreate")),
        vec![PregameEvent::CreateClicked]
    );
    s.select(&mut t, Some(2));
    assert_eq!(
        click(&mut t, &mut s, id("Play")),
        vec![PregameEvent::PlayClicked { slot: 2 }]
    );
    // Escape reaches Logout when nothing else takes it.
    let r = t.key(key(UiKey::Escape));
    let events: Vec<_> = r
        .notifies
        .into_iter()
        .filter_map(|n| route(&mut t, &mut s, n))
        .collect();
    assert_eq!(events, vec![PregameEvent::LogoutClicked]);
}

/// Delete opens a dialog; its Delete stays disabled until the typed
/// text matches, and disables again when it stops matching.
#[test]
fn the_delete_guard_holds_until_the_name_is_typed() {
    eden_client::text_styles::use_test_text_styles();
    let (mut t, mut s) = build(&PregameModel::demo());
    s.set_guard(CharacterName::matches_typed);
    s.select(&mut t, Some(1));
    let del = s.ids().child("CharDelete").unwrap();
    assert!(
        click(&mut t, &mut s, del).is_empty(),
        "opens, emits nothing"
    );
    let d = *s.delete_dialog().expect("dialog open");
    assert_eq!(d.slot, 1);
    assert_eq!(t.key_focus(), Some(d.edit));
    assert!(!t.is_enabled(d.delete), "created disabled");
    assert!(
        click(&mut t, &mut s, d.delete).is_empty(),
        "disabled: no event"
    );
    assert!(s.delete_dialog().is_some());

    let (head, last) = BRAVO.split_at(BRAVO.len() - 1);
    type_text(&mut t, &mut s, head);
    assert!(!t.is_enabled(d.delete), "a prefix is not the name");
    type_text(&mut t, &mut s, last);
    assert!(t.is_enabled(d.delete), "the whole name enables Delete");
    type_text(&mut t, &mut s, "x");
    assert!(!t.is_enabled(d.delete), "one more character disables it");
    backspace(&mut t, &mut s);
    assert!(t.is_enabled(d.delete));
    // The other card's name does not delete this one.
    s.open_delete(&mut t, 0);
    let d0 = *s.delete_dialog().unwrap();
    type_text(&mut t, &mut s, BRAVO);
    assert!(!t.is_enabled(d0.delete), "slot 0 is not Bravo");
    s.open_delete(&mut t, 1);
    let d = *s.delete_dialog().unwrap();
    // The typed name is fixed up before the compare (in eden-client): case and
    // spacing as a player might type them.
    type_text(&mut t, &mut s, " synthetic   BRAVO");
    assert!(t.is_enabled(d.delete), "fixed-up name matches");

    assert_eq!(
        click(&mut t, &mut s, d.delete),
        vec![PregameEvent::DeleteConfirmed { slot: 1 }]
    );
    assert!(s.delete_dialog().is_none(), "closed after Delete");
    assert_eq!(t.key_focus(), Some(s.ring), "focus back on the ring");
}

/// The dialog's hand-placed children stay inside its client border (the
/// skin's content area, `window_frame::client_border(0)`, top-down
/// `[left, top, right, bottom]`), at every UI size.
#[test]
fn the_delete_dialog_children_sit_inside_its_client_border() {
    eden_client::text_styles::use_test_text_styles();
    for level in UiScaleLevel::ALL {
        let (mut t, mut s) = build_with(&PregameModel::demo(), level, [1280, 800]);
        s.open_delete(&mut t, 0);
        let dialog = *s.delete_dialog().unwrap();
        let frame = t.rect(dialog.window).unwrap();
        let [left, top, right, bottom] =
            super::super::super::widgets::window_frame::client_border(0);
        // Content-relative: the tree adds the border.
        let prompt = char_delete::delete_layout(t.scale(), None).prompt;
        let got = t.rect(dialog.prompt).unwrap();
        let want = [prompt.x + left, prompt.y + top, prompt.w, prompt.h];
        // Within the anchors' float round trip.
        for (g, w) in [got.x, got.y, got.w, got.h].into_iter().zip(want) {
            assert!((g - w).abs() < 1e-3, "{level:?} {got:?} vs {want:?}");
        }
        // The buttons sit flush on the bottom border, so the same float
        // round trip applies (the scaled edit height moved
        // `Small` one ulp over).
        let eps = 1e-3;
        for child in [dialog.prompt, dialog.edit, dialog.delete, dialog.cancel] {
            let rect = t.rect(child).unwrap();
            assert!(
                rect.x >= left - eps
                    && rect.y >= top - eps
                    && rect.right() <= frame.w - right + eps
                    && rect.bottom() <= frame.h - bottom + eps,
                "{level:?} {rect:?} in {frame:?}"
            );
        }
    }
}

/// The delete dialog's layout at `Normal` (style 8 = 16 high, Body = 12): the
/// stand-in prompt 300 × 26, a 16 gap, the edit, a 16 gap, then Cancel and
/// Delete right to left on the bottom.
#[test]
#[allow(clippy::float_cmp, reason = "whole-unit sums, compared exactly")]
fn the_delete_dialog_follows_the_client_size_handlers() {
    eden_client::text_styles::use_test_text_styles();
    let (mut t, mut s) = build(&PregameModel::demo());
    // The edit is `edit_box::native_height` (18 here), was 20.
    let layout = char_delete::delete_layout(t.scale(), None);
    assert_eq!(
        layout,
        char_delete::DeleteLayout {
            size: [328.0, 134.0],
            prompt: Rect::new(0.0, 0.0, 300.0, 26.0),
            edit: Rect::new(0.0, 42.0, 300.0, 18.0),
            delete: Rect::new(60.0, 76.0, 120.0, 32.0),
            cancel: Rect::new(180.0, 76.0, 120.0, 32.0),
        }
    );
    // A measured prompt sets the width, never under 240.
    let narrow = char_delete::delete_layout(t.scale(), Some([200.0, 40.0]));
    assert_eq!(narrow.edit, Rect::new(0.0, 56.0, 240.0, 18.0));
    assert_eq!(narrow.cancel.right(), 240.0);
    assert_eq!(narrow.size, [268.0, 148.0]);
    // The dialog opens at that size, centred on the screen.
    s.open_delete(&mut t, 0);
    let dialog = *s.delete_dialog().unwrap();
    assert_eq!(
        t.rect(dialog.window).unwrap(),
        Rect::new(348.0, 317.0, 328.0, 134.0)
    );
    // With the strings not loaded, the click path takes the stand-in.
    let mut res = Resources::synthetic(heights());
    s.open_delete_measured(&mut t, &mut res, 1);
    let dialog = *s.delete_dialog().unwrap();
    assert_eq!(t.rect(dialog.window).unwrap().w, 328.0);
    assert_eq!(dialog.slot, 1);
}

/// The info block's size: every line half a Body line below the
/// last, at all six sizes; the name is style 8.
#[test]
#[allow(clippy::float_cmp, reason = "the same arithmetic, compared exactly")]
fn the_info_lines_stack_half_a_line_apart() {
    eden_client::text_styles::use_test_text_styles();
    for level in UiScaleLevel::ALL {
        let t = tree(level, [1024, 768]);
        let scale = t.scale();
        let body = text_height(u32::MAX, scale);
        let rows = info_rows(Rect::new(0.0, 36.0, 300.0, 108.0), scale, 5);
        assert_eq!(rows.len(), 6);
        let name = rows[0];
        assert_eq!(name.x, INFO_LEFT, "{level:?}");
        assert_eq!(name.y, 36.0 + body * 0.5, "{level:?}");
        assert_eq!(name.h, text_height(info::NAME_STYLE, scale), "{level:?}");
        for pair in rows.windows(2) {
            assert_eq!(pair[1].y, pair[0].bottom() + body * 0.5, "{level:?}");
            assert_eq!(pair[1].h, body, "{level:?}");
        }
    }
    // The six lines plus a closing half gap fit the
    // 140 floor at every size, so the panel's bottom edge (its
    // separator) never crosses a line.
    for level in UiScaleLevel::ALL {
        for device in [[1024, 768], [1280, 800], [800, 600]] {
            let (t, s) = build_with(&PregameModel::demo(), level, device);
            let scale = t.scale();
            let block = t.rect(s.ids().child("Info").unwrap()).unwrap();
            assert!(block.h >= INFO_NATIVE[1] && block.w == INFO_NATIVE[0]);
            let rows = info_rows(block, scale, 5);
            let last = rows.last().unwrap().bottom() + text_height(u32::MAX, scale) * 0.5;
            assert!(
                (last - block.bottom()).abs() < 1e-3 || block.h == INFO_NATIVE[1],
                "{level:?} {device:?} {last} vs {block:?}"
            );
            assert!(last <= block.bottom() + 1e-3, "{level:?} {device:?} {last}");
            // The panel art (296984, 128 rows) carries its separator in
            // rows 125..=126, stretched over the block grown 36 up: it
            // must stay under the last line.
            let panel = skin::info_panel_rect(block);
            let separator = panel.y + panel.h * 125.0 / 128.0;
            let last_line = rows.last().unwrap().bottom();
            assert!(
                separator > last_line,
                "{level:?} {device:?} separator {separator} vs {last_line}"
            );
        }
    }
    let (t, s) = build(&PregameModel::demo());
    let block = t.rect(s.ids().child("Info").unwrap()).unwrap();
    assert_eq!((block.x, block.w, block.h), (0.0, 256.0, 140.0));
    // `Normal`: the name 16 high at 42, then Body lines every 18.
    let t = tree(UiScaleLevel::Normal, [1024, 768]);
    let ys: Vec<Unit> = info_rows(Rect::new(0.0, 36.0, 300.0, 108.0), t.scale(), 2)
        .iter()
        .map(|r| r.y)
        .collect();
    assert_eq!(ys, [42.0, 64.0, 82.0]);
}

/// The default text height over the font table's cells: Body is 12 at
/// every step the table has (the chrome scales with face 0), Header2 is
/// not.
#[test]
#[allow(clippy::float_cmp, reason = "whole-unit heights at font_unit 1")]
fn text_heights_follow_the_face_cells() {
    eden_client::text_styles::use_test_text_styles();
    let h = |level| {
        let t = tree(level, [1024, 768]);
        (text_height(0, t.scale()), text_height(8, t.scale()))
    };
    assert_eq!(h(UiScaleLevel::Normal), (12.0, 16.0));
    let (body, header) = h(UiScaleLevel::Large);
    assert!((body - 12.0).abs() < 1e-4 && (header - 18.0 * 12.0 / 14.0).abs() < 1e-4);
    let (body, header) = h(UiScaleLevel::Level4);
    assert!((body - 12.0).abs() < 1e-4 && (header - 34.0 * 12.0 / 26.0).abs() < 1e-4);
}

#[test]
fn without_matches_typed_delete_never_enables() {
    eden_client::text_styles::use_test_text_styles();
    let (mut t, mut s) = build(&PregameModel::demo());
    s.open_delete(&mut t, 1);
    let d = *s.delete_dialog().unwrap();
    // The prompt asks for 0x1d5 itself (its %str1% is the name's slot).
    let mut res = Resources::synthetic(heights());
    let frame = t.frame(&mut res);
    assert!(
        frame
            .string_requests
            .contains(&StringKey::Id(char_delete::PROMPT))
    );
    type_text(&mut t, &mut s, BRAVO);
    assert!(!t.is_enabled(d.delete));
    // An activation that reaches the screen anyway is re-checked.
    assert_eq!(route(&mut t, &mut s, Notify::Activated(d.delete)), None);
    s.open_delete(&mut t, 1);
    assert!(s.delete_dialog().is_some());
    // Enter does not reach a disabled default button either.
    let r = t.key(key(UiKey::Enter));
    assert!(
        r.notifies
            .into_iter()
            .all(|n| route(&mut t, &mut s, n).is_none())
    );
    // Escape cancels without an event (the dialog's cancel button wins
    // over the screen's Logout).
    let r = t.key(key(UiKey::Escape));
    let events: Vec<_> = r
        .notifies
        .into_iter()
        .filter_map(|n| route(&mut t, &mut s, n))
        .collect();
    assert_eq!(events, []);
    assert!(s.delete_dialog().is_none());
}

#[test]
fn the_info_block_follows_the_selection() {
    eden_client::text_styles::use_test_text_styles();
    let (mut t, mut s) = build(&PregameModel::demo());
    let info = s.ids().child("Info").unwrap();
    assert_eq!(t.control_mut::<InfoBlock>(info).unwrap().slot(), Some(0));
    s.select(&mut t, Some(3));
    assert_eq!(t.control_mut::<InfoBlock>(info).unwrap().slot(), Some(3));
    // No character: the block fades out as it is.
    s.select(&mut t, Some(99));
    assert_eq!(s.selected(), None);
    let _ = t.advance(INFO_FADE);
    let block = t.control_mut::<InfoBlock>(info).unwrap();
    assert_eq!((block.slot(), block.opacity()), (Some(3), 0.0));
}

/// A synthetic card for the info-line rules. The name is never read.
fn card(primary: u8, secondary: u8, is_pvp: bool, has_guild: bool) -> CharacterCard {
    CharacterCard {
        name: CharacterName::new("Synthetic Info".to_owned()),
        error: 0,
        last_outpost: 449,
        campaign: u8::from(!is_pvp),
        level: 20,
        is_pvp,
        helm_shown: true,
        has_guild,
        primary_profession: primary,
        secondary_profession: secondary,
        appearance_word: 0,
        worn: Vec::new(),
        dye: Vec::new(),
        beta_modes: BetaModes::NONE,
    }
}

/// The keys of the lines under the name; `None` for an authored line.
fn keys(card: &CharacterCard) -> Vec<Option<StringKey>> {
    info_lines(card, &MissionNames::empty())
        .iter()
        .map(|l| match l {
            InfoLine::Client(s) => Some(s.key()),
            InfoLine::Authored(_) => None,
        })
        .collect()
}

/// The info lines, in order: professions, label,
/// campaign (roleplay only), level, location.
#[test]
fn the_info_lines_follow_on_set_name() {
    eden_client::text_styles::use_test_text_styles();
    let prof = |p: u8| profession_string_id(p).unwrap();
    let level = StringKey::numbered(info::LEVEL, &[20]);
    let guild = StringKey::nested(info::LOCATION, &[info::GUILD_PLACE]);
    // Roleplay, two professions, a guild.
    assert_eq!(
        keys(&card(1, 3, false, true)),
        vec![
            StringKey::nested(info::PROFESSIONS, &[prof(1), prof(3)]),
            Some(StringKey::Id(info::ROLEPLAY)),
            Some(StringKey::Id(CAMPAIGN_NAMES[1])),
            level,
            guild,
        ]
    );
    // PvP: no campaign line; no guild: 0x1c7's digits (authored).
    assert_eq!(
        keys(&card(1, 3, true, false)),
        vec![
            StringKey::nested(info::PROFESSIONS, &[prof(1), prof(3)]),
            Some(StringKey::Id(info::PVP)),
            level,
            None,
        ]
    );
    // Outpost 0 and no guild: no location line at all.
    let mut nowhere = card(1, 3, true, false);
    nowhere.last_outpost = 0;
    assert_eq!(keys(&nowhere).len(), 3);
    // A guild wins over outpost 0 (the guild test comes first).
    nowhere.has_guild = true;
    assert_eq!(keys(&nowhere).last(), Some(&guild));
    // A secondary outside 1..=10: the primary alone; no primary: id 3.
    assert_eq!(
        keys(&card(4, 0, true, false))[0],
        Some(StringKey::Id(prof(4)))
    );
    assert_eq!(
        keys(&card(4, 11, true, false))[0],
        Some(StringKey::Id(prof(4)))
    );
    assert_eq!(
        keys(&card(0, 0, true, false))[0],
        Some(StringKey::Id(info::NO_PROFESSION))
    );
    // A primary past the table clamps to 0, and 0 with a secondary pairs.
    assert_eq!(
        keys(&card(12, 2, true, false))[0],
        StringKey::nested(info::PROFESSIONS, &[prof(0), prof(2)])
    );
}

/// A `Notify::Selected` from the ring moves the selection; one from any
/// other frame does nothing.
#[test]
fn a_selected_notify_from_the_ring_moves_the_selection() {
    eden_client::text_styles::use_test_text_styles();
    let (mut t, mut s) = build(&PregameModel::demo());
    let ring = s.ring;
    assert_eq!(
        route(&mut t, &mut s, Notify::Selected { id: ring, index: 2 }),
        Some(PregameEvent::SelectionChanged { slot: 2 })
    );
    assert_eq!(s.selected(), Some(2));
    assert_eq!(state(&t, &s, "Play"), (true, true));
    let play = s.play;
    assert_eq!(
        route(&mut t, &mut s, Notify::Selected { id: play, index: 1 }),
        None
    );
    assert_eq!(s.selected(), Some(2));
}

/// Lets the ring's glide settle, then finds the first unselected card whose
/// centre hits it: its slot and the device point there.
fn settle_on_another_card(t: &mut Tree, s: &CharSelectScreen) -> (usize, [f32; 2]) {
    for _ in 0..120 {
        let _ = t.advance(1.0 / 60.0);
    }
    let band = t.abs_rect(s.ring).unwrap();
    let ring = t.control_mut::<CardRing>(s.ring).unwrap();
    let places = ring.places(band);
    let centre = |r: Rect| [r.x + r.w * 0.5, r.y + r.h * 0.5];
    let mut others: Vec<_> = places.iter().filter(|p| !p.selected).collect();
    others.sort_by_key(|p| p.index);
    let card = others
        .into_iter()
        .find(|p| {
            let at = centre(p.rect);
            band.hit(at) && ring.hit(band, at) == Some(p.index)
        })
        .expect("another card on screen and hit at its centre");
    let pick = card.index;
    let c = t.scale().to_device(card.rect);
    (pick, [c.x + c.w * 0.5, c.y + c.h * 0.5])
}

/// The pointer comes to `at`, presses and lets go: what the screen asked for.
fn press_at(t: &mut Tree, s: &mut CharSelectScreen, at: [f32; 2]) -> Vec<PregameEvent> {
    let press = |pressed| crate::game::GameInput::PointerButton {
        pos: at,
        primary: true,
        pressed,
    };
    let mut events = Vec::new();
    for ev in [
        crate::game::GameInput::PointerMoved(at),
        press(true),
        press(false),
    ] {
        for n in t.input(ev) {
            events.extend(route(t, s, n));
        }
    }
    events
}

/// The ring hosts the roster: the arrow keys and a card press move the
/// selection, and the info block follows.
#[test]
fn the_ring_drives_the_selection() {
    eden_client::text_styles::use_test_text_styles();
    let (mut t, mut s) = build(&PregameModel::demo());
    assert_eq!(t.key_focus(), Some(s.ring), "the ring has the arrow keys");
    let r = t.key(key(UiKey::Right));
    let events: Vec<_> = r
        .notifies
        .into_iter()
        .filter_map(|n| route(&mut t, &mut s, n))
        .collect();
    // The next card in the `Sort` order: Alpha (slot 0) is 4th, November
    // (slot 13) 5th.
    let next = 13;
    assert_eq!(FIXTURE_NONE[3..5], [0, next]);
    assert_eq!(events, vec![PregameEvent::SelectionChanged { slot: next }]);
    assert!(s.poll(&mut t).is_empty(), "the queue only duplicates");
    assert_eq!(s.selected(), Some(next));
    let info = s.ids().child("Info").unwrap();
    assert_eq!(t.control_mut::<InfoBlock>(info).unwrap().slot(), Some(next));

    // Then press card 0 (or, on a roster that scrolled it away, the first
    // other card whose centre hits it).
    let (pick, at) = settle_on_another_card(&mut t, &s);
    let events = press_at(&mut t, &mut s, at);
    assert_eq!(events, vec![PregameEvent::SelectionChanged { slot: pick }]);
    assert_eq!(s.selected(), Some(pick));
    assert_eq!(t.control_mut::<InfoBlock>(info).unwrap().slot(), Some(pick));
    // A second press at the same place is a double click: Play.
    let events = press_at(&mut t, &mut s, at);
    assert_eq!(events, vec![PregameEvent::PlayClicked { slot: pick }]);
    assert_eq!(s.poll(&mut t), []);
}

/// The live-window bug: after a selection change the block drew the
/// new card's name over the OLD card's level, since each fresh line
/// slot restarted its generation, which glyph bands were kept by then. Every
/// line must follow the card selected by key or by click, and the text
/// generation must move with each change and hold without one.
#[test]
fn the_info_block_redraws_every_line_on_a_selection_change() {
    eden_client::text_styles::use_test_text_styles();
    let (mut t, mut s) = build(&PregameModel::demo());
    let info = s.ids().child("Info").unwrap();
    let mut strings = Strings::default();
    let check = |t: &mut Tree, s: &CharSelectScreen, strings: &mut Strings| {
        let slot = s.selected().expect("a selection");
        let card = &s.roster.characters()[slot];
        let block = t.control_mut::<InfoBlock>(info).unwrap();
        assert_eq!(block.slot(), Some(slot));
        let got: Vec<_> = block
            .lines
            .iter()
            .map(|l| match l {
                InfoLine::Client(c) => Some(c.key()),
                InfoLine::Authored(_) => None,
            })
            .collect();
        assert_eq!(got, keys(card), "slot {slot}");
        let level = StringKey::numbered(info::LEVEL, &[u32::from(card.level)]);
        assert!(got.contains(&level), "slot {slot}: the level line");
        let (_, band) = block.resolve(strings);
        assert_eq!(block.resolve(strings).1, band, "no change, same band");
        band
    };
    let mut bands = vec![check(&mut t, &s, &mut strings)];
    // By key: Right, then Left.
    for k in [UiKey::Right, UiKey::Left] {
        let r = t.key(key(k));
        for n in r.notifies {
            let _ = route(&mut t, &mut s, n);
        }
        let _ = s.poll(&mut t);
        bands.push(check(&mut t, &s, &mut strings));
    }
    assert_eq!(s.selected(), Some(0));
    // By click: the first other card whose centre hits it.
    let (pick, at) = settle_on_another_card(&mut t, &s);
    let _ = press_at(&mut t, &mut s, at);
    assert_eq!(s.selected(), Some(pick));
    bands.push(check(&mut t, &s, &mut strings));
    let mut distinct = bands.clone();
    distinct.dedup();
    assert_eq!(distinct, bands, "every change moved the band: {bands:?}");
}

/// [`with_faces`]' face at every size step (the scales
/// other than Normal measure in their own step).
fn with_faces_every_step(res: &mut Resources) {
    crate::game::test_support::insert_ascii_faces(res);
    let Some(face) = res.face(0, 0, 0) else {
        return;
    };
    for step in -2..8 {
        for f in 0..8 {
            res.insert_face(0, step, f, Arc::clone(&face));
        }
    }
}

/// The Sort label and list shown, as the live frame's `place_measured` shows
/// them once their strings landed (hidden until then).
fn land_sort(t: &mut Tree, s: &CharSelectScreen) {
    let mut res = Resources::synthetic(heights());
    with_faces_every_step(&mut res);
    land(&mut res, StringKey::Id(SORT_LABEL), "Sort:");
    for &id in &SORT_ITEMS {
        land(&mut res, StringKey::Id(id), "Item");
    }
    s.place_measured(t, &mut res, None);
}

fn land(res: &mut Resources, key: StringKey, text: &'static str) {
    let strings = res.strings();
    let _ = strings.get(key);
    crate::game::test_support::land(strings, key, RichText::plain(text));
}

/// The info block and an open delete dialog take their measured sizes
/// too: a long location widens the block past 256, and a prompt that
/// lands while the dialog is open re-lays it.
#[test]
#[allow(clippy::float_cmp, reason = "the same arithmetic, compared exactly")]
fn the_info_block_and_the_delete_dialog_are_measured() {
    eden_client::text_styles::use_test_text_styles();
    let (mut t, mut s) = build(&PregameModel::demo());
    let mut res = Resources::synthetic(heights());
    crate::game::test_support::insert_ascii_faces(&mut res);
    let info = s.ids().child("Info").unwrap();
    s.place_measured(&mut t, &mut res, None);
    // Only the name has landed-free text (runtime glyphs): the floor.
    assert_eq!(t.rect(info).unwrap().w, INFO_NATIVE[0]);
    let keys: Vec<StringKey> = t
        .control_mut::<InfoBlock>(info)
        .unwrap()
        .lines
        .iter()
        .filter_map(|l| match l {
            InfoLine::Client(c) => Some(c.key()),
            InfoLine::Authored(_) => None,
        })
        .collect();
    let long = "A location name long enough to pass the floor by far, really";
    for key in keys {
        land(&mut res, key, long);
    }
    s.place_measured(&mut t, &mut res, None);
    let scale = *t.scale();
    let shadowed = Measure::line(0).effects(effect::SHADOW);
    let width = measure_rich(&mut res, &scale, &RichText::plain(long), &[], shadowed);
    assert_eq!(
        t.rect(info).unwrap().w,
        INFO_LEFT + width.unwrap()[0] + 15.0
    );

    s.open_delete(&mut t, 0);
    let window = s.delete_dialog().unwrap().window;
    assert_eq!(t.rect(window).unwrap().w, 328.0, "the stand-in");
    land(
        &mut res,
        StringKey::Id(char_delete::PROMPT),
        "Delete %str1%?",
    );
    s.place_measured(&mut t, &mut res, None);
    let d = *s.delete_dialog().unwrap();
    let frame = t.rect(d.window).unwrap();
    assert!(frame.w < 328.0, "re-laid at the measured prompt: {frame:?}");
    assert_eq!(
        frame.w,
        char_delete::native::MIN_W + 28.0,
        "a short prompt: the 240 floor"
    );
    let cancel = t.rect(d.cancel).unwrap();
    assert_eq!(cancel.right(), 14.0 + char_delete::native::MIN_W);
}

/// The info panel (layer 1, its art risen 36 over the
/// `Sort` row) painted over the `Sort` bar. `Sort` is on
/// layer 2, so at every size the bar and its label paint after the
/// panel, the ring (layer −1) before everything, and a pointer on the bar
/// where the panel's art lies under it hits the bar.
#[test]
fn the_sort_bar_paints_and_hits_over_the_info_panel() {
    eden_client::text_styles::use_test_text_styles();
    for level in UiScaleLevel::ALL {
        for device in [[1024, 768], [1280, 800], [800, 600]] {
            let (mut t, s) = build_with(&PregameModel::demo(), level, device);
            land_sort(&mut t, &s);
            let order = t.children(s.frame).to_vec();
            let at = |id: FrameId| order.iter().position(|&c| c == id).unwrap();
            let child = |name| s.ids().child(name).unwrap();
            let (sort, info) = (child("Sort"), child("Info"));
            // The layers, on the frames.
            let layers = [
                ("Selector", -1),
                ("Play", 0),
                ("Purchase", 0),
                ("Info", 1),
                ("Sort", 2),
                ("TxtAcctRestrict", 3),
            ];
            for (name, layer) in layers {
                assert_eq!(t.layer(child(name)), layer, "{level:?} {name}");
            }
            assert_eq!(t.layer(s.ids().sort_label), 2, "the label with its list");
            // `TxtAcctRestrict` is created first yet paints last.
            assert_eq!(CHILDREN[0].name, "TxtAcctRestrict");
            assert!(at(info) < at(sort), "{level:?} {device:?}: Sort over Info");
            assert!(
                at(info) < at(s.ids().sort_label),
                "{level:?}: the label too"
            );
            assert!(
                at(sort) < at(child("TxtAcctRestrict")),
                "{level:?}: layer 3 last"
            );
            for name in ["Play", "Logout", "StatusOverride", "SlotCount", "Purchase"] {
                assert!(at(child("Selector")) < at(child(name)), "{level:?} {name}");
                assert!(at(child(name)) < at(info), "{level:?} {name}: layer 0");
            }
            // The bar lies inside the panel's art.
            let bar = t.abs_rect(sort).unwrap();
            let panel = skin::info_panel_rect(t.abs_rect(info).unwrap());
            let mid = [bar.x + bar.w * 0.5, bar.y + bar.h * 0.5];
            assert!(panel.hit(mid), "{level:?} {device:?}: {bar:?} in {panel:?}");
            let d = t.scale().to_device(Rect::new(mid[0], mid[1], 0.0, 0.0));
            let _ = t.input(crate::game::GameInput::PointerMoved([d.x, d.y]));
            assert_eq!(t.hovered(), Some(sort), "{level:?} {device:?}");
        }
    }
}

/// A selection change re-measures the block for the card it now shows.
#[test]
#[allow(clippy::float_cmp, reason = "the same arithmetic, compared exactly")]
fn a_selection_change_re_measures_the_info_block() {
    eden_client::text_styles::use_test_text_styles();
    let (mut t, mut s) = build(&PregameModel::demo());
    let mut res = Resources::synthetic(heights());
    crate::game::test_support::insert_ascii_faces(&mut res);
    let info = s.ids().child("Info").unwrap();
    let bravo = s.roster.characters()[1].level;
    let level = StringKey::numbered(info::LEVEL, &[u32::from(bravo)]).unwrap();
    let long = "A level line long enough to pass the floor by far, really";
    land(&mut res, level, long);
    s.place_measured(&mut t, &mut res, None);
    assert_eq!(t.rect(info).unwrap().w, INFO_NATIVE[0], "card 0: the floor");
    let ring = s.ring;
    let mut select = |t: &mut Tree, s: &mut CharSelectScreen, index| {
        s.event(t, &mut res, &Notify::Selected { id: ring, index })
    };
    assert!(select(&mut t, &mut s, 1).is_some());
    assert!(
        t.rect(info).unwrap().w > INFO_NATIVE[0],
        "card 1's long level"
    );
    assert!(select(&mut t, &mut s, 0).is_some());
    assert_eq!(t.rect(info).unwrap().w, INFO_NATIVE[0]);
}

/// `SlotCount`'s text band moves with a new roster, even when the text
/// keeps its length.
#[test]
fn the_slot_count_band_moves_with_the_roster() {
    eden_client::text_styles::use_test_text_styles();
    let model = PregameModel::demo();
    let mut count = SlotCount::new(&model.roster, None);
    let band = count.band.get(&[count.epoch, 0]);
    count.set(&model.roster, None);
    assert_ne!(count.band.get(&[count.epoch, 0]), band);
}

/// A child's click queues 175328 once; a ring selection and a
/// disabled button queue nothing.
#[test]
fn a_child_click_plays_the_select_sound() {
    eden_client::text_styles::use_test_text_styles();
    let (mut t, mut s) = build(&PregameModel::demo());
    land_sort(&mut t, &s);
    let mut res = Resources::synthetic(heights());
    let _ = t.frame(&mut res);
    let play = s.play;
    let ring = s.ring;
    assert_eq!(
        route(&mut t, &mut s, Notify::Activated(play)),
        Some(PregameEvent::PlayClicked { slot: 0 })
    );
    assert_eq!(t.frame(&mut res).sounds, vec![CLICK_SOUND]);
    assert_eq!(CLICK_SOUND.file_id, 175_328);
    let _ = route(&mut t, &mut s, Notify::Selected { id: ring, index: 2 });
    assert!(t.frame(&mut res).sounds.is_empty(), "the ring's own sound");
    // Opening the Sort list is a child's click; the popup's row pick is
    // not a child's.
    let sort = s.ids().child("Sort").unwrap();
    assert_eq!(route(&mut t, &mut s, Notify::Activated(sort)), None);
    assert_eq!(t.frame(&mut res).sounds, vec![CLICK_SOUND]);
    let popup = t.popup_of(sort).expect("the list opened");
    let _ = route(&mut t, &mut s, Notify::Activated(popup));
    assert!(t.frame(&mut res).sounds.is_empty(), "not a child");
    // A disabled button raises no notify through real input: silent.
    s.select(&mut t, None);
    let delete = s.ids().child("CharDelete").unwrap();
    let events = click(&mut t, &mut s, delete);
    assert_eq!(events, []);
    assert_eq!(t.frame(&mut res).sounds, []);
}

#[test]
fn button_skins_follow_the_style_word() {
    eden_client::text_styles::use_test_text_styles();
    let skin = |name: &str| button_skin(CHILDREN.iter().find(|c| c.name == name).unwrap().style);
    assert_eq!(skin("Play"), ButtonSkin::Primary);
    assert_eq!(skin("CharCreateNoChar"), ButtonSkin::Primary);
    assert_eq!(skin("PlayNoChar"), ButtonSkin::Standard);
    assert_eq!(skin("CharCreate"), ButtonSkin::Standard);
    assert_eq!(skin("Logout"), ButtonSkin::Standard);
    assert_eq!(button_skin(char_delete::DELETE_STYLE), ButtonSkin::Primary);
}

/// The fixture's `PvP` cards: Charlie, India and Juliett.
const FIXTURE_PVP: [usize; 3] = [2, 8, 9];

/// "None" on the demo: its fixture `SlotOrder`'s shuffle (Mike, Delta,
/// Kilo, Alpha, November, Hotel, Bravo, Juliett, Echo, Lima, Charlie,
/// Golf, India, Foxtrot).
const FIXTURE_NONE: [usize; 14] = [12, 3, 10, 0, 13, 7, 1, 9, 4, 11, 2, 6, 8, 5];

/// `cards`, then the demo's two empty slots, cards 14 and 15.
fn with_empties(cards: &[usize]) -> Vec<usize> {
    cards.iter().copied().chain(14..16).collect()
}

/// "PvP/RP" on the demo: the three `PvP` cards, the rest by name, then
/// the empty slots.
fn fixture_pvp() -> Vec<usize> {
    let rest = (0..14).filter(|i| !FIXTURE_PVP.contains(i));
    with_empties(&FIXTURE_PVP.iter().copied().chain(rest).collect::<Vec<_>>())
}

/// Every `Sort` item orders the fixture. Its NATO names are already in
/// name order, so `Alphabetize` keeps the roster, and so does "None"
/// without a `SlotOrder`; with the demo's, "None" is its shuffle.
/// `PvP/RP` brings the three `PvP` cards to the front.
#[test]
fn each_sort_order_orders_the_fixture_roster() {
    eden_client::text_styles::use_test_text_styles();
    let roster = crate::demo::demo_characters();
    let slot_order = crate::demo::demo_slot_order();
    // Cards 14 and 15 are the demo's two empty slots (14 of 16).
    let names: Vec<usize> = (0..16).collect();
    assert_eq!(
        SortOrder::None.order(&roster, &slot_order, 16),
        with_empties(&FIXTURE_NONE)
    );
    assert_eq!(SortOrder::None.order(&roster, &[], 16), names);
    assert_eq!(
        SortOrder::Alphabetize.order(&roster, &slot_order, 16),
        names
    );
    assert_eq!(
        SortOrder::PvpFirst.order(&roster, &slot_order, 16),
        fixture_pvp()
    );
    // No capacity beyond the roster: no empty slots.
    assert_eq!(SortOrder::Alphabetize.order(&roster, &[], 0), names[..14]);
    for i in 0..SORT_ITEMS.len() {
        assert_eq!(SortOrder::from_index(i).index(), i);
    }
    assert_eq!(SortOrder::from_index(3), SortOrder::None, "any other value");
}

fn named(name: &str, is_pvp: bool) -> CharacterCard {
    CharacterCard {
        name: CharacterName::new(name.to_owned()),
        ..card(1, 2, is_pvp, false)
    }
}

/// Names compare as UTF-16 code units, ordinal,
/// case-sensitive, a prefix first. `Ａ` (U+FF21) after `𝒜` (U+1D49C, a
/// surrogate pair from `0xD835`) is where UTF-16 and UTF-8 disagree.
#[test]
fn names_sort_by_utf16_units_case_sensitive() {
    eden_client::text_styles::use_test_text_styles();
    let mut roster = PregameCharacters::from_login(2, 8, Vec::new());
    for (name, pvp) in [
        ("Synthetic b", false),
        ("Synthetic \u{ff21}", true),
        ("Synthetic \u{c9}", false),
        ("Synthetic Z", true),
        ("Synthetic", false),
        ("Synthetic \u{1d49c}", false),
        ("Synthetic B", true),
    ] {
        roster.push(named(name, pvp));
    }
    // Synthetic, B, Z, b, É, 𝒜, Ａ.
    let by_name = vec![4, 6, 3, 0, 2, 5, 1];
    assert_eq!(SortOrder::None.order(&roster, &[], 7), by_name);
    assert_eq!(SortOrder::Alphabetize.order(&roster, &[], 7), by_name);
    // PvP first (B, Z, Ａ), each group in name order.
    let pvp = vec![6, 3, 1, 4, 0, 2, 5];
    assert_eq!(SortOrder::PvpFirst.order(&roster, &[], 7), pvp);
    // `SlotOrder` is keyed by NAME order, not by roster slot: byte 0 is
    // "Synthetic" (slot 4), byte 1 "Synthetic B" (slot 6).
    assert_eq!(
        SortOrder::None.order(&roster, &[2, 1], 7),
        vec![6, 4, 3, 0, 2, 5, 1]
    );
}

/// The slot index by preference: a good byte places its character; a zero ends the
/// string; a byte out of range or on a taken position places nothing;
/// the rest take the lowest free positions in name order.
#[test]
fn slot_positions_follow_index_slots_by_pref() {
    eden_client::text_styles::use_test_text_styles();
    let p = |bytes: &[u8], named, slots| slot_positions(bytes, named, slots);
    // Characters first, then the padding (entries 3 and 4).
    assert_eq!(p(&[], 3, 5), [0, 1, 2, 3, 4], "no pref: name order");
    assert_eq!(p(&[3, 1, 2], 3, 5), [2, 0, 1, 3, 4]);
    assert_eq!(p(&[5, 4], 3, 5), [4, 3, 0, 1, 2], "past the named");
    assert_eq!(p(&[2, 2, 1], 3, 5), [1, 2, 0, 3, 4], "a duplicate");
    assert_eq!(p(&[6, 1], 3, 5), [1, 0, 2, 3, 4], "out of range");
    assert_eq!(p(&[2, 0, 1], 3, 5), [1, 0, 2, 3, 4], "strlen");
    assert_eq!(p(&[1, 2, 3, 4], 2, 2), [0, 1], "longer");
    // A hole (as after a delete): the empty slot sits between the two.
    assert_eq!(p(&[1, 3], 2, 4), [0, 2, 1, 3], "a hole");
    // A padding entry's byte takes position 0 first.
    assert_eq!(p(&[9, 3, 1], 2, 4), [1, 2, 0, 3], "padding claims");
    assert_eq!(p(&[0x81], 1, 20), (0..20).collect::<Vec<_>>(), "signed");
    // A garbage slot total stops at `named + 128` entries.
    for huge in [usize::MAX, usize::try_from(u32::MAX).unwrap()] {
        assert_eq!(slot_total(3, huge), 131);
        let got = p(&[0x7f, 0x7f, 9], 3, huge);
        assert_eq!(got.len(), 131);
        assert_eq!(got[..4], [126, 0, 8, 1], "a byte still reaches 126");
    }
}

/// The territory pick. A usable preference 4 is selected and
/// nothing is written; an unusable one falls to the closest territory,
/// which is written and marked; with neither the list hides (`None`).
/// Home 0 lists its group and International in the client's order; home
/// 5 only its own. Fails when an unusable preference is chosen anyway (no
/// closest fallback).
#[test]
fn curr_territory_selects_preference_4_else_the_closest() {
    eden_client::text_styles::use_test_text_styles();
    let usable = territory_choice(0, 2, None).expect("shown");
    assert_eq!(
        usable.items,
        [
            (0, false),
            (2, false),
            (1, false),
            (4, false),
            (3, false),
            (TERRITORY_INTL, false)
        ]
    );
    assert_eq!(
        (usable.selected, usable.chosen, usable.write),
        (Some(1), 2, false)
    );
    assert_eq!(territory_choice(0, 99, None), None, "neither: hidden");
    assert_eq!(territory_choice(0, 5, None), None, "not in the group");
    let closest = territory_choice(0, 99, Some(2)).expect("shown");
    assert_eq!(
        (closest.selected, closest.chosen, closest.write),
        (Some(1), 2, true)
    );
    assert_eq!(closest.items[1], (2, true), "marked (Closest)");
    assert_eq!(
        territory_choice(5, 5, None).expect("shown").items,
        [(5, false)]
    );
    assert_eq!(territory_language(2, 3), 3, "Europe keeps German");
    assert_eq!(territory_language(0, 3), 0);
}

/// The screen hides `CurrTerritory` when the choice is
/// `None`, and a pick raises preferences 4/3.
/// Fails when the hide is removed or the pick sends nothing.
#[test]
fn curr_territory_hides_with_no_choice_and_a_pick_raises_the_prefs() {
    eden_client::text_styles::use_test_text_styles();
    let mut model = PregameModel::demo();
    model.district_territory = 99;
    let (t, s) = build(&model);
    let terr = s.ids().child("CurrTerritory").unwrap();
    assert!(!t.visible(terr), "neither a usable pref nor a closest");
    let (mut t, mut s) = build(&PregameModel::demo());
    let terr = s.ids().child("CurrTerritory").unwrap();
    assert!(t.visible(terr));
    // Home 2 (the demo roster's): items 0, 2, 1, 4, 3, International.
    let out = pick_list(&mut t, &mut s, "CurrTerritory", 1);
    assert!(
        out.contains(&PregameEvent::TerritoryPicked {
            territory: 2,
            language: 0
        }),
        "{out:?}"
    );
}

/// Opens drop list `name` and clicks item `item`.
fn pick_list(t: &mut Tree, s: &mut CharSelectScreen, name: &str, item: usize) -> Vec<PregameEvent> {
    let list = s.ids().child(name).unwrap();
    let mut out = click(t, s, list);
    let open = t
        .abs_rect(t.popup_of(list).expect("the list opened"))
        .unwrap();
    let row = t.scale().to_device(drop_list::row_rect(open, item));
    let at = [row.x + row.w * 0.5, row.y + row.h * 0.5];
    for pressed in [true, false] {
        let ev = crate::game::GameInput::PointerButton {
            pos: at,
            primary: true,
            pressed,
        };
        for n in t.input(ev) {
            out.extend(route(t, s, n));
        }
    }
    out.extend(s.poll(t));
    out
}

fn ring_order(t: &mut Tree, s: &CharSelectScreen) -> Vec<usize> {
    t.control_mut::<CardRing>(s.ring).unwrap().order().to_vec()
}

/// A pick re-orders the ring at once, sends nothing, and
/// the selected character (a roster slot) stays selected; the info
/// block keeps showing it. A re-pick of the same item changes nothing.
#[test]
fn a_sort_pick_reorders_the_ring_and_keeps_the_selection() {
    eden_client::text_styles::use_test_text_styles();
    let (mut t, mut s) = build(&PregameModel::demo());
    land_sort(&mut t, &s);
    // 14 characters and the demo's two empty slots, last under every mode.
    let identity: Vec<usize> = (0..16).collect();
    assert_eq!(s.sort(), SortOrder::None);
    assert_eq!(
        ring_order(&mut t, &s),
        with_empties(&FIXTURE_NONE),
        "built by SlotOrder"
    );
    s.select(&mut t, Some(5));

    assert!(
        pick_list(&mut t, &mut s, "Sort", 2).is_empty(),
        "nothing is sent"
    );
    assert_eq!(s.sort(), SortOrder::PvpFirst);
    let pvp = fixture_pvp();
    assert_eq!(ring_order(&mut t, &s), pvp);
    let sort = s.ids().child("Sort").unwrap();
    assert_eq!(t.control_mut::<DropList>(sort).unwrap().selected(), 2);
    assert_eq!(s.selected(), Some(5));
    assert_eq!(
        t.control_mut::<CardRing>(s.ring).unwrap().selected(),
        Some(5)
    );
    let info = s.ids().child("Info").unwrap();
    assert_eq!(t.control_mut::<InfoBlock>(info).unwrap().slot(), Some(5));

    assert_eq!(pick_list(&mut t, &mut s, "Sort", 2), []);
    assert_eq!(ring_order(&mut t, &s), pvp, "a re-pick is no change");
    assert_eq!(pick_list(&mut t, &mut s, "Sort", 1), []);
    assert_eq!(s.sort(), SortOrder::Alphabetize);
    assert_eq!(ring_order(&mut t, &s), identity);
    assert_eq!(s.selected(), Some(5));
    assert_eq!(pick_list(&mut t, &mut s, "Sort", 0), []);
    assert_eq!(ring_order(&mut t, &s), with_empties(&FIXTURE_NONE));
    assert_eq!(s.selected(), Some(5));
}

/// A build GLIDES its selection into view from the ring's start
/// (it does not snap), and once the
/// spring settles the selected card is whole in the band, in either
/// order and at every size.
#[test]
fn a_build_glides_the_selected_card_into_view() {
    eden_client::text_styles::use_test_text_styles();
    for slot_order in [crate::demo::demo_slot_order(), Vec::new()] {
        let mut model = PregameModel::demo();
        model.slot_order = slot_order;
        for level in UiScaleLevel::ALL {
            let (mut t, s) = build_with(&model, level, [1280, 800]);
            let start = t.control_mut::<CardRing>(s.ring).unwrap().view_pos();
            for _ in 0..180 {
                let _ = t.advance(1.0 / 60.0);
            }
            let band = t.abs_rect(s.ring).unwrap();
            let ring = t.control_mut::<CardRing>(s.ring).unwrap();
            assert!(
                (ring.view_pos() - start).abs() > 0.01,
                "{level:?}: the view glided"
            );
            let places = ring.places(band);
            let sel = places.iter().find(|p| p.selected).expect("drawn");
            assert_eq!(sel.index, 0);
            assert!(
                sel.rect.x >= band.x && sel.rect.x + sel.rect.w <= band.x + band.w,
                "{level:?}: {:?} in {band:?}",
                sel.rect
            );
        }
    }
}

/// A new roster keeps the `Sort` choice and takes the model's
/// `SlotOrder`: the ring is re-ordered by both.
#[test]
fn a_new_roster_keeps_the_sort() {
    eden_client::text_styles::use_test_text_styles();
    let (mut t, mut s) = build(&PregameModel::demo());
    s.set_sort(&mut t, SortOrder::PvpFirst);
    s.set_model(&mut t, &PregameModel::demo());
    assert_eq!(ring_order(&mut t, &s)[..3], FIXTURE_PVP);
    s.set_sort(&mut t, SortOrder::None);
    let mut without = PregameModel::demo();
    without.slot_order.clear();
    s.set_model(&mut t, &without);
    assert_eq!(ring_order(&mut t, &s), (0..16).collect::<Vec<_>>());
}

fn ring_mut<'t>(t: &'t mut Tree, s: &CharSelectScreen) -> &'t mut CardRing {
    t.control_mut::<CardRing>(s.ring).unwrap()
}

/// The character list pads to the capacity:
/// one card per slot, the empty ones after the characters' indices. The
/// capacity reaches the ring on a build and on a roster change.
#[test]
fn the_ring_holds_a_card_for_every_slot() {
    eden_client::text_styles::use_test_text_styles();
    let (mut t, mut s) = build(&PregameModel::demo());
    let ring = ring_mut(&mut t, &s);
    assert_eq!(ring.card_count(), 16, "14 characters in 16 slots");
    assert!((0..14).all(|i| !ring.is_empty_slot(i)));
    assert!(ring.is_empty_slot(14) && ring.is_empty_slot(15));
    let mut uncapped = PregameModel::demo();
    uncapped.capacity = None;
    s.set_model(&mut t, &uncapped);
    assert_eq!(ring_mut(&mut t, &s).card_count(), 14, "no capacity: none");
    s.set_model(&mut t, &PregameModel::demo());
    assert_eq!(ring_mut(&mut t, &s).card_count(), 16);
    assert_eq!(ring_order(&mut t, &s), with_empties(&FIXTURE_NONE));
    // Full: no empty card.
    let mut full = PregameModel::demo();
    full.capacity = Some(14);
    s.set_model(&mut t, &full);
    assert_eq!(ring_mut(&mut t, &s).card_count(), 14);
    // No characters: every card is empty and none is selected.
    let (mut t, s) = build(&PregameModel::empty());
    let ring = ring_mut(&mut t, &s);
    assert_eq!(ring.card_count(), 2);
    assert!(ring.is_empty_slot(0) && ring.is_empty_slot(1));
    assert_eq!(ring.selected(), None);
    assert_eq!(ring.order(), [0, 1]);
}

/// Under "None" the empty slots take the lowest free `SlotOrder`
/// positions, so after a hole one sits between characters; under the
/// other two they come last.
#[test]
fn an_empty_slot_fills_a_slot_order_hole() {
    eden_client::text_styles::use_test_text_styles();
    let mut model = PregameModel::demo();
    // Name-order entries 0..13 at positions 0..12, entry 13 at 14:
    // position 13 is a hole.
    model.slot_order = (1..=13).chain([15]).collect();
    let (mut t, mut s) = build(&model);
    let order = ring_order(&mut t, &s);
    assert_eq!(order.len(), 16);
    assert!(order[..13].iter().all(|&c| c < 14), "{order:?}");
    assert!(order[13] >= 14, "the hole: {order:?}");
    assert!(order[14] < 14, "a character after it: {order:?}");
    assert!(order[15] >= 14, "{order:?}");
    for sort in [SortOrder::Alphabetize, SortOrder::PvpFirst] {
        s.set_sort(&mut t, sort);
        assert_eq!(ring_order(&mut t, &s)[14..], [14, 15], "{sort:?}");
    }
}

/// A single select of an empty slot: no character, the `NoChar` pair (Play
/// disabled, Create enabled), Delete and Rename disabled, the info block fades
/// out over 0.25 s, `SelectionCleared` once, "N of M" unchanged. A character,
/// or a re-sort, selects a character again.
#[test]
#[allow(clippy::float_cmp, reason = "exact end points of the fade")]
fn an_empty_slot_pick_clears_the_selection() {
    eden_client::text_styles::use_test_text_styles();
    let mut model = PregameModel::demo();
    model.restrictions.rename_available = true;
    let (mut t, mut s) = build(&model);
    land_sort(&mut t, &s);
    s.select(&mut t, Some(5));
    let info = s.ids().child("Info").unwrap();
    let opacity = |t: &mut Tree| t.control_mut::<InfoBlock>(info).unwrap().opacity();
    let _ = t.advance(INFO_FADE);
    assert_eq!(opacity(&mut t), 1.0);
    let count = s.ids().child("SlotCount").unwrap();
    let before = t.control_mut::<SlotCount>(count).unwrap().text_source();
    let pick = |t: &mut Tree, s: &mut CharSelectScreen, index| {
        let ring = s.ring;
        route(t, s, Notify::Selected { id: ring, index })
    };

    assert_eq!(
        pick(&mut t, &mut s, 14),
        Some(PregameEvent::SelectionCleared)
    );
    assert_eq!(s.selected(), None);
    assert!(!state(&t, &s, "Play").0 && !state(&t, &s, "CharCreate").0);
    assert_eq!(state(&t, &s, "PlayNoChar"), (true, false));
    assert_eq!(state(&t, &s, "CharCreateNoChar"), (true, true));
    assert_eq!(state(&t, &s, "CharDelete"), (true, false));
    assert_eq!(state(&t, &s, "CharRename"), (true, false));
    assert_eq!(state(&t, &s, "StatusOverride"), (true, false));
    assert_eq!(
        t.control_mut::<SlotCount>(count).unwrap().text_source(),
        before,
        "N of M unchanged"
    );
    // The block fades out still showing the character.
    assert_eq!(t.control_mut::<InfoBlock>(info).unwrap().slot(), Some(5));
    let _ = t.advance(INFO_FADE * 0.5);
    assert!((opacity(&mut t) - 0.5).abs() < 1e-4, "{}", opacity(&mut t));
    let _ = t.advance(INFO_FADE);
    assert_eq!(opacity(&mut t), 0.0);
    assert_eq!(t.control_mut::<InfoBlock>(info).unwrap().next_tick(), None);

    // The other empty slot, or the same one again: no second event.
    assert_eq!(pick(&mut t, &mut s, 15), None);
    assert_eq!(pick(&mut t, &mut s, 14), None);
    assert!(
        s.poll(&mut t)
            .iter()
            .all(|e| *e != PregameEvent::SelectionCleared)
    );
    // A character: selected at once, the block fading in from 0.
    assert_eq!(
        pick(&mut t, &mut s, 3),
        Some(PregameEvent::SelectionChanged { slot: 3 })
    );
    assert_eq!(state(&t, &s, "Play"), (true, true));
    assert_eq!(t.control_mut::<InfoBlock>(info).unwrap().slot(), Some(3));
    assert_eq!(opacity(&mut t), 0.0);
    let _ = t.advance(INFO_FADE * 0.5);
    assert!((opacity(&mut t) - 0.5).abs() < 1e-4, "{}", opacity(&mut t));
    let _ = t.advance(INFO_FADE);
    assert_eq!(opacity(&mut t), 1.0);
    // A re-sort re-selects the current character (Eden: slot 0).
    assert_eq!(
        pick(&mut t, &mut s, 15),
        Some(PregameEvent::SelectionCleared)
    );
    assert_eq!(
        pick_list(&mut t, &mut s, "Sort", 1),
        vec![PregameEvent::SelectionChanged { slot: 0 }]
    );
    assert_eq!(s.selected(), Some(0));
    assert_eq!(ring_mut(&mut t, &s).selected(), Some(0));
    let _ = t.advance(INFO_FADE);
    assert_eq!(opacity(&mut t), 1.0);
}

/// A build fades the block in from
/// 0, a character picked during a fade-out reverses it from where it is,
/// and a switch between characters leaves
/// it shown.
#[test]
#[allow(clippy::float_cmp, reason = "exact end points of the fade")]
fn the_info_block_fades_in_from_where_it_is() {
    eden_client::text_styles::use_test_text_styles();
    let (mut t, mut s) = build(&PregameModel::demo());
    let info = s.ids().child("Info").unwrap();
    let opacity = |t: &mut Tree| t.control_mut::<InfoBlock>(info).unwrap().opacity();
    assert_eq!(opacity(&mut t), 0.0, "a new Info starts at 0");
    let _ = t.advance(INFO_FADE * 0.5);
    assert!((opacity(&mut t) - 0.5).abs() < 1e-4, "{}", opacity(&mut t));
    let _ = t.advance(INFO_FADE);
    assert_eq!(opacity(&mut t), 1.0);
    s.select(&mut t, Some(2));
    assert_eq!(opacity(&mut t), 1.0, "shown: no fade");
    assert_eq!(t.control_mut::<InfoBlock>(info).unwrap().next_tick(), None);

    let ring = s.ring;
    let _ = route(
        &mut t,
        &mut s,
        Notify::Selected {
            id: ring,
            index: 14,
        },
    );
    let _ = t.advance(INFO_FADE * 0.25);
    assert!((opacity(&mut t) - 0.75).abs() < 1e-4, "{}", opacity(&mut t));
    let _ = route(&mut t, &mut s, Notify::Selected { id: ring, index: 4 });
    assert!((opacity(&mut t) - 0.75).abs() < 1e-4, "resumes, no jump");
    let _ = t.advance(INFO_FADE * 0.25);
    assert_eq!(opacity(&mut t), 1.0, "a quarter fade back");
    assert_eq!(t.control_mut::<InfoBlock>(info).unwrap().slot(), Some(4));
}

/// The fade scales the whole block, panel and text, by its opacity.
#[test]
fn the_info_block_draws_at_its_fade() {
    eden_client::text_styles::use_test_text_styles();
    let (mut t, mut s) = build(&PregameModel::demo());
    let mut res = Resources::synthetic(heights());
    res.insert_image(crate::game::UiImage {
        file_id: skin::INFO_PANEL,
        width: 4,
        height: 4,
        rgba: Arc::from(vec![255_u8; 4 * 4 * 4]),
    });
    let panel_alpha = |t: &mut Tree, res: &mut Resources| {
        let frame = t.frame(res);
        let (tex, _) = res.image(skin::INFO_PANEL).expect("inserted");
        let alphas: Vec<u8> = frame
            .draws
            .iter()
            .filter(|d| d.mesh.texture_id == tex.texture_id())
            .flat_map(|d| d.mesh.vertices.iter().map(|v| v.color.a()))
            .collect();
        alphas
    };
    assert!(panel_alpha(&mut t, &mut res).is_empty(), "a new Info at 0");
    let _ = t.advance(INFO_FADE);
    let full = panel_alpha(&mut t, &mut res);
    assert!(
        !full.is_empty() && full.iter().all(|&a| a == 255),
        "{full:?}"
    );
    let ring = s.ring;
    let _ = route(
        &mut t,
        &mut s,
        Notify::Selected {
            id: ring,
            index: 14,
        },
    );
    let _ = t.advance(INFO_FADE * 0.5);
    let half = panel_alpha(&mut t, &mut res);
    assert!(
        !half.is_empty() && half.iter().all(|&a| a == 128),
        "{half:?}"
    );
    let _ = t.advance(INFO_FADE);
    assert!(panel_alpha(&mut t, &mut res).is_empty(), "faded out");
}

/// As the player does it: the view on the last character, a press on the empty
/// card beside it through the tree's input, every notify routed, THEN 0.6 s of
/// ticks. The info block is gone from the frame (panel and text), and it is the
/// fade, not a cleared block: its lines are still the character's.
#[test]
#[allow(clippy::float_cmp, reason = "the fade ends exactly at 0")]
fn an_empty_card_press_leaves_no_info_in_the_frame() {
    eden_client::text_styles::use_test_text_styles();
    let (mut t, mut s) = build(&PregameModel::demo());
    let mut res = Resources::synthetic(heights());
    crate::game::test_support::insert_ascii_faces(&mut res);
    res.insert_image(crate::game::UiImage {
        file_id: skin::INFO_PANEL,
        width: 4,
        height: 4,
        rgba: Arc::from(vec![255_u8; 4 * 4 * 4]),
    });
    let _ = t.advance(INFO_FADE);
    let info = s.ids().child("Info").unwrap();
    let clip = t.scale().to_device(t.abs_rect(info).unwrap());
    // Draws inside the block's own rect (the panel rises above it, the
    // text sits in it): nothing else on the screen is there.
    let in_info = |t: &mut Tree, res: &mut Resources| {
        t.frame(res)
            .draws
            .iter()
            .filter(|d| {
                d.mesh.vertices.iter().any(|v| {
                    let inside = (clip.x..=clip.x + clip.w).contains(&v.pos.x)
                        && (clip.y..=clip.y + clip.h).contains(&v.pos.y);
                    inside && v.color.a() > 0
                })
            })
            .count()
    };
    assert!(in_info(&mut t, &mut res) > 0, "the block draws before");

    let band = t.abs_rect(s.ring).unwrap();
    let ring = ring_mut(&mut t, &s);
    let last = ring.order()[13];
    ring.select(last, false);
    ring.finish_intro();
    let place = ring
        .places(band)
        .into_iter()
        .find(|c| c.index == 14 && c.face.w > 1.0)
        .expect("the empty card beside the last character");
    // A press takes the first hit in card order, so the
    // point must be off the last character's overlapping card.
    let face = place.face;
    let p = (1u8..20)
        .map(|k| [face.x + face.w * f32::from(k) / 20.0, face.y + face.h * 0.5])
        .find(|&p| ring.hit(band, p) == Some(14))
        .expect("a point only the empty card covers");
    let c = t.scale().to_device(Rect::new(p[0], p[1], 0.0, 0.0));
    let at = [c.x, c.y];
    let mut events = Vec::new();
    let mut notifies = t.input(crate::game::GameInput::PointerMoved(at));
    for pressed in [true, false] {
        notifies.extend(t.input(crate::game::GameInput::PointerButton {
            pos: at,
            primary: true,
            pressed,
        }));
    }
    notifies.extend(t.input(crate::game::GameInput::PointerLeft));
    for n in notifies {
        events.extend(route(&mut t, &mut s, n));
    }
    events.extend(s.poll(&mut t));
    assert_eq!(events, vec![PregameEvent::SelectionCleared]);
    let _ = t.advance(0.6);
    let block = t.control_mut::<InfoBlock>(info).unwrap();
    assert_eq!((block.opacity(), block.slot()), (0.0, Some(0)));
    assert_eq!(in_info(&mut t, &mut res), 0, "no info block in the frame");
}

/// A double click: on an empty
/// slot it clicks `CharCreate`, on a character `Play`.
#[test]
fn a_double_click_on_an_empty_slot_creates() {
    eden_client::text_styles::use_test_text_styles();
    let (mut t, mut s) = build(&PregameModel::demo());
    let ring = s.ring;
    let _ = route(
        &mut t,
        &mut s,
        Notify::Selected {
            id: ring,
            index: 15,
        },
    );
    assert_eq!(
        route(&mut t, &mut s, Notify::Activated(ring)),
        Some(PregameEvent::CreateClicked)
    );
    let _ = route(&mut t, &mut s, Notify::Selected { id: ring, index: 2 });
    assert_eq!(
        route(&mut t, &mut s, Notify::Activated(ring)),
        Some(PregameEvent::PlayClicked { slot: 2 })
    );

    // Neither on a restricted account, whose two buttons are disabled.
    let mut restricted = PregameModel::demo();
    restricted.restrictions.account_restricted = true;
    s.set_model(&mut t, &restricted);
    for index in [2, 15] {
        let _ = route(&mut t, &mut s, Notify::Selected { id: ring, index });
        assert_eq!(route(&mut t, &mut s, Notify::Activated(ring)), None);
    }

    // Through the pointer, on an account with no characters: both cards
    // are empty slots and on screen.
    let (mut t, mut s) = build(&PregameModel::empty());
    for _ in 0..240 {
        let _ = t.advance(1.0 / 60.0);
    }
    let band = t.abs_rect(s.ring).unwrap();
    let place = ring_mut(&mut t, &s).places(band)[0];
    let c = t.scale().to_device(place.rect);
    let at = [c.x + c.w * 0.5, c.y + c.h * 0.5];
    let mut events = Vec::new();
    let _ = t.input(crate::game::GameInput::PointerMoved(at));
    for pressed in [true, false, true, false] {
        let ev = crate::game::GameInput::PointerButton {
            pos: at,
            primary: true,
            pressed,
        };
        for n in t.input(ev) {
            events.extend(route(&mut t, &mut s, n));
        }
    }
    events.extend(s.poll(&mut t));
    assert_eq!(events, vec![PregameEvent::CreateClicked]);
    assert_eq!(s.selected(), None);
    // The ring shows the pick grown, with no selection (no gold band).
    let ring = ring_mut(&mut t, &s);
    assert_eq!((ring.selected(), ring.grown()), (None, Some(place.index)));
}

/// The demo's model after the fake account deleted roster slot `slot`:
/// the shell's two steps, `SlotOrder` from the old list, then the list.
fn after_delete(model: &mut PregameModel, account: &mut crate::demo::DemoAccount, slot: usize) {
    assert_eq!(
        account.delete(slot),
        Some(eden_client::DeleteOutcome::Deleted { index: slot })
    );
    model.slot_order = slot_order_after_delete(&model.roster, &model.slot_order, 16, slot);
    model.roster = Arc::new(account.roster());
}

/// The slot-order save after a delete: the other characters keep their
/// positions, byte by byte in name order, and the freed position is a
/// hole. With no `SlotOrder` the hole is where the character stood in name
/// order.
#[test]
fn a_delete_saves_the_slot_order_of_the_rest() {
    eden_client::text_styles::use_test_text_styles();
    let roster = crate::demo::demo_characters();
    let order = crate::demo::demo_slot_order();
    // Bravo (slot 1, byte 7) goes; the other thirteen bytes stay.
    assert_eq!(
        slot_order_after_delete(&roster, &order, 16, 1),
        [4, 11, 2, 9, 14, 12, 6, 13, 8, 3, 10, 1, 5]
    );
    let fresh = slot_order_after_delete(&roster, &[], 16, 1);
    assert_eq!(fresh, [1, 3, 4, 5, 6, 7, 8, 9, 10, 11, 12, 13, 14]);
    assert_eq!(
        slot_order_after_delete(&roster, &[], 16, 99).len(),
        14,
        "no such slot: every character is written"
    );
}

/// A delete of a character that is not the current one:
/// the rest keep their ring places, an empty card fills the freed one,
/// and the current character is re-selected.
#[test]
fn a_deleted_character_leaves_an_empty_card_in_its_place() {
    eden_client::text_styles::use_test_text_styles();
    let mut model = PregameModel::demo();
    let (mut t, mut s) = build(&model);
    s.select(&mut t, Some(1));
    let mut account = crate::demo::DemoAccount::default();
    after_delete(&mut model, &mut account, 1);
    s.character_deleted(&mut t, &model, 1);

    // FIXTURE_NONE without Bravo, every slot past it one lower, and
    // the first empty card (13) where Bravo stood.
    assert_eq!(
        ring_order(&mut t, &s),
        [11, 2, 9, 0, 12, 6, 13, 8, 3, 10, 1, 5, 7, 4, 14, 15]
    );
    let ring = ring_mut(&mut t, &s);
    assert_eq!(ring.card_count(), 16, "the capacity is unchanged");
    assert!(ring.is_empty_slot(13) && !ring.is_empty_slot(12));
    assert_eq!(ring.selected(), Some(0), "Alpha, the current character");
    assert_eq!(s.selected(), Some(0));
    assert_eq!(state(&t, &s, "CharDelete"), (true, true));
    assert!(s.delete_dialog().is_none());
}

/// Deleting the current character leaves nothing selected, and a re-sort does
/// not bring a character back.
#[test]
#[allow(clippy::float_cmp, reason = "exact end point of the fade")]
fn deleting_the_current_character_selects_nothing() {
    eden_client::text_styles::use_test_text_styles();
    let mut model = PregameModel::demo();
    let (mut t, mut s) = build(&model);
    let info = s.ids().child("Info").unwrap();
    let _ = t.advance(INFO_FADE);
    let mut account = crate::demo::DemoAccount::default();
    after_delete(&mut model, &mut account, 0);
    s.character_deleted(&mut t, &model, 0);

    assert_eq!(s.selected(), None);
    assert_eq!(ring_mut(&mut t, &s).selected(), None);
    assert_eq!(state(&t, &s, "PlayNoChar"), (true, false));
    assert_eq!(state(&t, &s, "CharDelete"), (true, false));
    let _ = t.advance(INFO_FADE);
    assert_eq!(t.control_mut::<InfoBlock>(info).unwrap().opacity(), 0.0);
    s.set_sort(&mut t, SortOrder::Alphabetize);
    assert_eq!(s.selected(), None, "no current character to re-select");

    // Another delete moves nothing back: still none.
    s.select(&mut t, Some(4));
    after_delete(&mut model, &mut account, 2);
    s.character_deleted(&mut t, &model, 2);
    assert_eq!(s.selected(), None);
    assert_eq!(model.roster.characters().len(), 12);
}

/// A delete ahead of the current character moves it down one, and the
/// last character's delete leaves an all-empty ring.
#[test]
fn the_current_character_follows_a_delete_ahead_of_it() {
    eden_client::text_styles::use_test_text_styles();
    let mut model = PregameModel::demo();
    let (mut t, mut s) = build(&model);
    s.current = Some(5);
    let mut account = crate::demo::DemoAccount::default();
    after_delete(&mut model, &mut account, 2);
    s.character_deleted(&mut t, &model, 2);
    assert_eq!(s.selected(), Some(4), "the same character, one slot lower");

    let mut one = PregameModel::demo();
    one.capacity = Some(2);
    let mut single = PregameCharacters::from_login(2, 8, Vec::new());
    single.push(crate::demo::demo_characters().remove(0).unwrap());
    one.roster = Arc::new(single);
    one.slot_order.clear();
    let (mut t, mut s) = build(&one);
    assert_eq!(s.selected(), Some(0));
    one.roster = Arc::new(PregameCharacters::from_login(2, 8, Vec::new()));
    s.character_deleted(&mut t, &one, 0);
    assert_eq!(s.selected(), None);
    let ring = ring_mut(&mut t, &s);
    assert_eq!(ring.card_count(), 2);
    assert!(ring.is_empty_slot(0) && ring.is_empty_slot(1));
}

/// With the Obfuscator on, the
/// Info block names every card by its pool swap (each a different
/// name, none the card's own); off again, the cards' own names.
/// Fails when `set_hidden_names` passes `map_loaded: true` (the own-name
/// refusal).
#[test]
fn hidden_names_swap_every_card_in_the_info_block() {
    use eden_client::qol::hide_names::{HideNames, HidePrefs};
    eden_client::text_styles::use_test_text_styles();
    let model = PregameModel::demo();
    let (mut t, mut s) = build(&model);
    let info = s.ids.child("Info").unwrap();
    let mut hide = HideNames::new(
        HidePrefs {
            enabled: true,
            ..HidePrefs::default()
        },
        7,
    );
    s.set_hidden_names(&mut t, Some(&mut hide));
    let cards = model.roster.characters();
    let block = t.control_mut::<InfoBlock>(info).unwrap();
    let shown: Vec<String> = cards
        .iter()
        .enumerate()
        .map(|(i, c)| block.shown_name(i, c).to_owned())
        .collect();
    assert!(!cards.is_empty());
    for (i, (c, n)) in cards.iter().zip(&shown).enumerate() {
        assert_ne!(n.as_str(), c.name.as_str_for_glyph(), "card {i} swapped");
        assert!(!shown[..i].contains(n), "card {i} has its own swap");
    }
    s.set_hidden_names(&mut t, None);
    let block = t.control_mut::<InfoBlock>(info).unwrap();
    assert_eq!(
        block.shown_name(0, &cards[0]),
        cards[0].name.as_str_for_glyph()
    );
}

/// GWToolbox swaps the name only in the info block; the delete dialog takes
/// the selected character's own name, so with the
/// Obfuscator on its prompt and its typed-name check stay on the real
/// name: the swap does not enable Delete, the real name does.
/// Fails when `guard_passes` compares with the Info block's swap.
#[test]
fn hidden_names_leave_the_delete_dialog_on_the_real_name() {
    use eden_client::qol::hide_names::{HideNames, HidePrefs};
    eden_client::text_styles::use_test_text_styles();
    let model = PregameModel::demo();
    let (mut t, mut s) = build(&model);
    s.set_guard(CharacterName::matches_typed);
    let cards = model.roster.characters();
    let info = s.ids.child("Info").unwrap();
    // A seed whose swap for slot 1 the edit keeps as typed (the edit
    // capitalizes each word as it is typed).
    let swap = (0..64)
        .find_map(|seed| {
            let prefs = HidePrefs {
                enabled: true,
                ..HidePrefs::default()
            };
            let mut hide = HideNames::new(prefs, seed);
            s.set_hidden_names(&mut t, Some(&mut hide));
            let block = t.control_mut::<InfoBlock>(info).unwrap();
            let swap = block.shown_name(1, &cards[1]).to_owned();
            let capitalized = swap
                .split(' ')
                .all(|w| w.chars().next().is_some_and(char::is_uppercase));
            capitalized.then_some(swap)
        })
        .expect("a capitalized swap");
    assert_ne!(swap, BRAVO, "slot 1 is swapped in the Info block");
    s.select(&mut t, Some(1));
    s.open_delete(&mut t, 1);
    let d = *s.delete_dialog().unwrap();
    type_text(&mut t, &mut s, &swap);
    let typed = t.control_mut::<EditBox>(d.edit).unwrap().typed_units();
    assert_eq!(
        typed,
        swap.encode_utf16().collect::<Vec<u16>>(),
        "typed whole"
    );
    assert!(!t.is_enabled(d.delete), "the swap is not the name");
    s.open_delete(&mut t, 1);
    let d = *s.delete_dialog().unwrap();
    type_text(&mut t, &mut s, BRAVO);
    assert!(t.is_enabled(d.delete), "the real name enables Delete");
}

/// The mode
/// icons are squares of `h / 2 + name height`, from `h / 2` right of the
/// name, top at the block's top, adjacent. At Normal, Body 12 and the
/// name's style-8 line 16: side 22. Fails when the side lacks the half line
/// (the name's height alone).
#[test]
fn mode_icons_sit_right_of_the_name_a_name_line_and_a_half_square() {
    eden_client::text_styles::use_test_text_styles();
    let t = tree(UiScaleLevel::Normal, [1024, 768]);
    let scale = t.scale();
    let half = text_height(u32::MAX, scale) * 0.5;
    let side = half + text_height(info::NAME_STYLE, scale);
    assert_eq!((half, side), (6.0, 22.0));
    let r = Rect::new(0.0, 36.0, 256.0, 140.0);
    let icons = mode_icon_rects(r, scale, 100.0, 3);
    assert_eq!(
        icons,
        [
            Rect::new(121.0, 36.0, 22.0, 22.0),
            Rect::new(143.0, 36.0, 22.0, 22.0),
            Rect::new(165.0, 36.0, 22.0, 22.0),
        ]
    );
    let rows = info_rows(r, scale, 0);
    assert_eq!(icons[0].bottom(), rows[0].bottom(), "level with the name");
    assert!(
        mode_icon_rects(r, scale, 100.0, 0).is_empty(),
        "no modes, no icons"
    );
}

/// The
/// selected card's set modes draw as the mode icons right of its name,
/// Dhuum's Covenant, Melandru's Accord, Reforged (mode-icon id 0, 1, 3:
/// cells 2, 3, 1); a card with none draws none. Fails on Bravo when the icons
/// are drawn for every card (all three modes).
#[test]
fn the_info_block_draws_the_selected_cards_mode_icons() {
    use super::super::char_create::name::MODE_ICONS;
    eden_client::text_styles::use_test_text_styles();
    let model = PregameModel::demo();
    let cards = model.roster.characters();
    assert_eq!(
        cards[0].beta_modes,
        BetaModes::from_summary(true, true, true)
    );
    assert_eq!(cards[1].beta_modes, BetaModes::NONE);
    let (mut t, mut s) = build(&model);
    let mut res = Resources::synthetic(heights());
    crate::game::test_support::insert_ascii_faces(&mut res);
    res.insert_image(crate::game::UiImage {
        file_id: MODE_ICONS,
        width: 256,
        height: 64,
        rgba: Arc::from(vec![255_u8; 256 * 64 * 4]),
    });
    let info = s.ids.child("Info").unwrap();
    let icons = |t: &mut Tree, res: &mut Resources| -> Vec<(Rect, f32)> {
        let frame = t.frame(res);
        let (tex, _) = res.image(MODE_ICONS).expect("inserted");
        frame
            .draws
            .iter()
            .filter(|d| d.mesh.texture_id == tex.texture_id())
            .flat_map(|d| d.mesh.vertices.chunks(4))
            .map(|v| {
                let min = |f: fn(&egui::epaint::Vertex) -> f32| {
                    v.iter().map(f).fold(f32::INFINITY, f32::min)
                };
                let max = |f: fn(&egui::epaint::Vertex) -> f32| {
                    v.iter().map(f).fold(f32::NEG_INFINITY, f32::max)
                };
                let (x, y) = (min(|v| v.pos.x), min(|v| v.pos.y));
                let rect = Rect::new(x, y, max(|v| v.pos.x) - x, max(|v| v.pos.y) - y);
                (rect, min(|v| v.uv.x))
            })
            .collect()
    };
    s.select(&mut t, Some(0));
    let _ = t.advance(INFO_FADE);
    let drawn = icons(&mut t, &mut res);
    let m = Measure::line(info::NAME_STYLE).effects(effect::SHADOW);
    let glyphs = [SlotValue::Glyphs("Synthetic Alpha")];
    let scale = *t.scale();
    let [name_w, _] = measure_rich(&mut res, &scale, &slot_line(), &glyphs, m).unwrap();
    let want = mode_icon_rects(t.rect(info).unwrap(), &scale, name_w, 3);
    assert_eq!(drawn.len(), 3, "{drawn:?}");
    for ((rect, u), (want, cell)) in drawn.iter().zip(want.iter().zip([2.0, 3.0, 1.0])) {
        for (a, b) in [
            (rect.x, want.x),
            (rect.y, want.y),
            (rect.w, want.w),
            (rect.h, want.h),
        ] {
            assert!((a - b).abs() <= 0.5, "{rect:?} vs {want:?}");
        }
        // The sample rect is inset half a texel.
        assert!((u - cell * 0.25).abs() < 1.0 / 256.0, "cell {cell}: u {u}");
    }
    s.select(&mut t, Some(1));
    let _ = t.advance(INFO_FADE);
    assert!(icons(&mut t, &mut res).is_empty(), "Bravo has no mode");
}

/// The mode icon tip: the hovered mode icon shows its mode's name as the plain
/// text tip at the default place (its bottom-left on the icon's top-right, kept
/// on screen). Hovering Melandru's Accord (the middle icon) asks for `0x13806`
/// only: with Dhuum's `0x137ae` landed nothing shows; with `0x13806` landed the
/// tip skin draws right of the icon; off the icons (the name) there is none,
/// and the block lets the pointer through there. Icon 2 has no tip. Fails when
/// the tip draw is dropped.
#[test]
fn a_hovered_mode_icon_shows_its_modes_name() {
    use super::super::char_create::name::MODE_ICONS;
    use crate::game::widgets::tooltip;
    eden_client::text_styles::use_test_text_styles();
    let model = PregameModel::demo();
    let (mut t, mut s) = build(&model);
    let mut res = Resources::synthetic(heights());
    crate::game::test_support::insert_ascii_faces(&mut res);
    for (file_id, w, h) in [(MODE_ICONS, 256, 64), (tooltip::SKIN, 32, 32)] {
        res.insert_image(crate::game::UiImage {
            file_id,
            width: w,
            height: h,
            rgba: Arc::from(vec![255_u8; (w * h * 4) as usize]),
        });
    }
    let skin = res.image(tooltip::SKIN).expect("inserted").0.texture_id();
    let info = s.ids.child("Info").unwrap();
    s.select(&mut t, Some(0));
    let _ = t.advance(INFO_FADE);
    let m = Measure::line(info::NAME_STYLE).effects(effect::SHADOW);
    let glyphs = [SlotValue::Glyphs("Synthetic Alpha")];
    let scale = *t.scale();
    let [name_w, _] = measure_rich(&mut res, &scale, &slot_line(), &glyphs, m).unwrap();
    let icons = mode_icon_rects(t.rect(info).unwrap(), &scale, name_w, 3);
    let tip_left = |t: &mut Tree, res: &mut Resources| {
        t.frame(res)
            .draws
            .iter()
            .filter(|d| d.mesh.texture_id == skin)
            .flat_map(|d| d.mesh.vertices.iter().map(|v| v.pos.x))
            .reduce(f32::min)
    };
    let at = |t: &mut Tree, p: [f32; 2]| {
        let k = t.scale().px_per_unit;
        let _ = t.input(crate::game::GameInput::PointerMoved([p[0] * k, p[1] * k]));
    };
    let middle = icons[1];
    let _ = t.frame(&mut res); // the icons are painted, so they hit
    at(
        &mut t,
        [middle.x + middle.w / 2.0, middle.y + middle.h / 2.0],
    );
    assert_eq!(t.hovered(), Some(info), "the icons are the Info block's");
    land(&mut res, StringKey::Id(0x137ae), "Dhuum's Covenant (Beta)");
    assert_eq!(tip_left(&mut t, &mut res), None, "not this icon's text");
    land(&mut res, StringKey::Id(0x13806), "Melandru's Accord (Beta)");
    let left = tip_left(&mut t, &mut res).expect("the tip skin");
    let want = scale.to_device(Rect::new(middle.right(), 0.0, 0.0, 0.0)).x;
    assert!((left - want).abs() < 1.0, "tip left {left} vs {want}");
    let name = t.rect(info).unwrap();
    at(
        &mut t,
        [name.x + INFO_LEFT + 2.0, middle.y + middle.h / 2.0],
    );
    assert_ne!(t.hovered(), Some(info), "the name lets the pointer through");
    assert_eq!(tip_left(&mut t, &mut res), None, "the name has no tip");
    assert_eq!(mode_icon_tip(2), None, "icon 2 registers none");
}

/// A fresh character select fades in from 0 over 0.25 s, the whole screen.
///
/// Fails with no fade at create (opacity 1 at once).
#[test]
fn the_screen_fades_in_on_create() {
    eden_client::text_styles::use_test_text_styles();
    let mut t = tree(UiScaleLevel::Normal, [1024, 768]);
    let mut res = Resources::synthetic(heights());
    let root = t.root();
    let s = build_char_select(&mut t, &mut res, root, None, &PregameModel::demo());
    assert!(t.opacity(s.play) < 0.01, "from 0");
    assert!(t.is_fading(s.play));
    assert!(
        (t.opacity(s.frame) - 1.0).abs() < f32::EPSILON,
        "the frame (and the scene) stays"
    );
    let _ = t.advance(SCREEN_FADE / 2.0);
    assert!((t.opacity(s.play) - 0.5).abs() < 0.05, "half way");
    let _ = t.advance(SCREEN_FADE);
    assert!((t.opacity(s.play) - 1.0).abs() < f32::EPSILON);
}

/// A `Purchase` click without the in-game shop launches the store page.
///
/// Fails when the click falls into `_ => None`.
#[test]
fn the_store_button_launches_the_store_page() {
    eden_client::text_styles::use_test_text_styles();
    let mut model = PregameModel::demo();
    model.restrictions.store_promotion = true;
    let (mut t, mut s) = build(&model);
    let purchase = s.ids.child("Purchase").expect("Purchase");
    assert_eq!(
        route(&mut t, &mut s, Notify::Activated(purchase)),
        Some(PregameEvent::UrlLaunch(
            crate::game::screens::login::link_urls::STORE
        ))
    );
}

/// The info block's restriction text: no masks or an owned chapter show
/// nothing; a Factions campaign card on a Prophecies-only account names
/// Factions (`0x1cb` over `0x9fdd`); a PvP Assassin is tested against the PvP
/// mask; primary `0xb` never shows.
#[test]
fn the_char_restriction_line_follows_the_client() {
    use eden_client::ChapterMasks;
    eden_client::text_styles::use_test_text_styles();
    // Made-up chapters: profession 7 is chapter 3.
    eden_client::ui_creation::use_test_profession_chapters();
    let proph = Some(ChapterMasks {
        pvm: 0b11,
        pvp: 0b11,
    });
    let mut factions = card(1, 2, false, false);
    factions.campaign = 2;
    assert_eq!(char_restriction(&factions, None), None, "offline");
    assert_eq!(
        char_restriction(&factions, proph),
        StringKey::nested(0x1cb, &[0x9fdd])
    );
    let owned = Some(ChapterMasks {
        pvm: 0b111,
        pvp: 0b11,
    });
    assert_eq!(char_restriction(&factions, owned), None);
    // PvP profession 7: its (made-up) chapter 3 against the PvP mask.
    let pvp_sin = card(7, 1, true, false);
    assert_eq!(
        char_restriction(&pvp_sin, owned),
        StringKey::nested(0x1cb, &[0x9fdf])
    );
    let mut zero = card(1, 2, false, false);
    zero.campaign = 0;
    let none = Some(ChapterMasks { pvm: 0b10, pvp: 0 });
    assert_eq!(char_restriction(&zero, none), Some(StringKey::Id(0x14fe0)));
    zero.campaign = 7;
    assert_eq!(char_restriction(&zero, none), Some(StringKey::Id(0x4ec)));
    zero.primary_profession = 0xb;
    assert_eq!(char_restriction(&zero, none), None, "primary 0xb");
}

/// The `Sort:` label's cap band centres on the drop
/// list's shown text's (the bar's text rect, `DROP_BAR_BORDER`), at every
/// size. Fails without `align_sort_label` (the label stays centred on the whole
/// bar, a unit low of the text rect's middle).
#[test]
fn the_sort_label_lines_up_with_the_list_text() {
    use crate::game::widgets::drop_list::DROP_BAR_BORDER;
    use crate::game::widgets::inset;
    eden_client::text_styles::use_test_text_styles();
    for level in [UiScaleLevel::Normal, UiScaleLevel::Larger] {
        let mut t = tree(level, [1280, 800]);
        let mut res = Resources::synthetic(heights());
        with_faces_every_step(&mut res);
        land(&mut res, StringKey::Id(SORT_LABEL), "Sort:");
        for &id in &SORT_ITEMS {
            land(&mut res, StringKey::Id(id), "Item");
        }
        let root = t.root();
        let s = build_char_select(&mut t, &mut res, root, None, &PregameModel::demo());
        s.place_measured(&mut t, &mut res, None);
        let scale = *t.scale();
        let label = t.rect(s.ids().sort_label).unwrap();
        let bar = t.rect(s.ids().child("Sort").unwrap()).unwrap();
        let probe = RichText::plain("H");
        let mut cap = |style: u32, rect: Rect| {
            let req = TextRequest {
                text: &probe,
                rect,
                style,
                extra_effects: 0,
                colour: None,
                flags: LayoutFlags(LayoutFlags::V_CENTRE | LayoutFlags::NO_WRAP),
                hovered_anchor: None,
                slots: &[],
                frame: root,
                generation: 0,
            };
            rect.y + rect.h * 0.5 - text::ink_centring(&mut res, &req, &scale)[1]
        };
        let client = inset(bar, DROP_BAR_BORDER);
        let (a, b) = (cap(SORT_LABEL_STYLE, label), cap(u32::MAX, client));
        assert!((a - b).abs() < 0.01, "{level:?}: {a} vs {b}");
    }
}

/// Catches Enter or Space (the card ring holding the focus) not pressing Play,
/// or P (the `"_Play"` mnemonic) not pressing it.
#[test]
fn enter_space_and_p_press_play() {
    eden_client::text_styles::use_test_text_styles();
    let mut t = tree(UiScaleLevel::Normal, [1024, 768]);
    let mut res = Resources::synthetic(heights());
    let root = t.root();
    let s = build_char_select(&mut t, &mut res, root, None, &PregameModel::demo());
    let _ = t.advance(SCREEN_FADE * 2.0);
    // Play's label (`0x1c3`), asked by a draw, then landed.
    t.frame(&mut res);
    let epoch = res.strings().epoch();
    res.strings().land(eden_client::ui_strings::Landed {
        key: eden_client::ui_strings::StringKey::Id(0x1c3),
        epoch,
        result: Ok(std::sync::Arc::new(
            eden_client::ui_strings::UiText::from_rich(crate::game::ui_art::RichText::plain(
                "_Play",
            )),
        )),
    });
    t.frame(&mut res);
    let ev = |key, pressed| KeyEvent {
        key,
        pressed,
        mods: Modifiers::default(),
        repeat: false,
    };
    for key in [UiKey::Enter, UiKey::Space, UiKey::Char('p')] {
        let out = t.key(ev(key, true));
        assert!(out.notifies.contains(&Notify::Activated(s.play)), "{key:?}");
        t.key(ev(key, false));
    }
}
