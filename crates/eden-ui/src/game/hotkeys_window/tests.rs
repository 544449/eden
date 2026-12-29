//! The Hotkeys window: its rows, its editor and what its presses ask.

#![allow(
    clippy::expect_used,
    clippy::indexing_slicing,
    reason = "test fixtures"
)]

use super::super::widgets::scroll_view::ScrollView;
use super::super::widgets::window_frame::client_border;
use super::fit::EDIT_SIDES;
use super::kind_row::{PROMPTED_KINDS, field_text_w};
use super::rows::FOLD_W;
use super::*;
use crate::game::{ScaleInputs, UiScale, UiScaleLevel};

fn tree() -> Tree {
    crate::game::test_support::stepped_tree([1280, 800])
}

fn view(selected: Option<usize>) -> HotkeysView {
    let editor = EditorView {
        kind: EditorKind::Chat { channel: 3 },
        keys: vec![Piece::Plain("F".to_owned())],
        capturing: false,
        flags: [
            true, false, false, false, false, false, false, false, false, false, true, true, true,
            true,
        ],
        instance: 0,
        professions: [false; 10],
        texts: [
            "hello".to_owned(),
            "55, 248".to_owned(),
            String::new(),
            String::new(),
            String::new(),
            String::new(),
            String::new(),
            String::new(),
        ],
        parts: Default::default(),
        equip_name: Vec::new(),
        groups: vec![Some("Farm".to_owned())],
        group: 0,
    };
    HotkeysView {
        rows: vec![
            vec![Piece::Plain("Send Chat: #hello".to_owned())],
            vec![Piece::Plain("Toggle Tick".to_owned())],
        ],
        selected: selected.map(|i| (i, editor)),
        channels: ["/", "!", "@", "#", "$", "%", "\""]
            .map(str::to_owned)
            .to_vec(),
        professions: [0x76, 0x77, 0x78, 0x79, 0x7a, 0x7b, 0x7c, 0x7d, 0x7e, 0x7f],
        header: [false; 2],
        active: vec![true, false],
        ongoing: Vec::new(),
        nest: Vec::new(),
        equip_items: Vec::new(),
        maps: Vec::new().into(),
    }
}

/// The editor is hidden with nothing selected; selecting fills the value
/// and maps fields once; the Add buttons, a row, the capture, the boxes and
/// the close box ask their actions. Catches the editor shown without a
/// selection, a field not refilled, or a press mapped to the wrong action.
#[test]
fn the_window_asks_what_its_controls_say() {
    let mut tree = tree();
    let mut w = HotkeysWindow::open(&mut tree, &view(None));
    assert!(!tree.visible(w.editor.capture), "no selection: no editor");
    w.update(&mut tree, &view(Some(0)));
    assert!(tree.visible(w.editor.capture));
    let value = tree
        .control_mut::<EditBox>(w.editor.value)
        .map(|e| String::from_utf16_lossy(e.typed_units()))
        .expect("the value box");
    assert_eq!(value, "hello");
    let checked = tree
        .control_mut::<CheckBox>(w.editor.flags[0])
        .is_some_and(|c| c.checked());
    assert!(checked, "Active");
    assert_eq!(
        pick(&mut tree, &mut w, 8),
        Some(HotkeysAction::Add(AddKind::Dialog))
    );
    let capture = w.editor.capture;
    assert_eq!(
        w.notify(&mut tree, Notify::Activated(capture)),
        Some(HotkeysAction::Capture)
    );
    let block = w.editor.flags[1];
    assert_eq!(
        w.notify(&mut tree, Notify::CheckedOn(block)),
        Some(HotkeysAction::Flag(Flag::BlockKey, true))
    );
    let warrior = w.editor.professions[0];
    assert_eq!(
        w.notify(&mut tree, Notify::CheckedOff(warrior)),
        Some(HotkeysAction::Profession(1, false))
    );
    if let Some(l) = tree.control_mut::<PieceLines>(w.list) {
        l.pressed = Some((1, super::RowPart::Title));
    }
    let list = w.list;
    assert_eq!(
        w.notify(&mut tree, Notify::Activated(list)),
        Some(HotkeysAction::Select(1))
    );
    // The header parts (row 1 is inactive in the view).
    for (part, want) in [
        (super::RowPart::Run, HotkeysAction::RunRow(1)),
        (super::RowPart::Active, HotkeysAction::ActiveRow(1, true)),
    ] {
        if let Some(l) = tree.control_mut::<PieceLines>(list) {
            l.pressed = Some((1, part));
        }
        assert_eq!(w.notify(&mut tree, Notify::Activated(list)), Some(want));
    }
    let run = w.editor.run;
    assert_eq!(
        w.notify(&mut tree, Notify::Activated(run)),
        Some(HotkeysAction::Run)
    );
    let window = w.window;
    assert_eq!(
        w.notify(&mut tree, Notify::CloseClicked(window)),
        Some(HotkeysAction::Closed)
    );
    assert_eq!(w.notify(&mut tree, Notify::Activated(FrameId(9999))), None);
}

/// GWToolbox's "Include maps" / "Exclude maps" `MapPicker`s
/// (`TBHotkey.cpp` 626, 631) under their captions: selecting a hotkey shows
/// the captions and fills the pickers from its map
/// ids; a pick in either list is that field's ids, comma separated; its
/// bar opening the list asks nothing.
/// Fails on a picker not refilled or a pick not reaching the hotkey.
#[test]
#[allow(clippy::assert_is_empty, reason = "test fixtures")]
fn the_map_pickers_are_the_hotkeys_map_ids() {
    use crate::game::widgets::map_picker::{MapPickerRows, RowValue};
    let mut tree = tree();
    let mut w = HotkeysWindow::open(&mut tree, &view(None));
    assert!(
        !tree.visible(w.editor.maps_captions[0]),
        "no selection: no captions"
    );
    w.update(&mut tree, &view(Some(0)));
    // The `TextDisabled` captions (625 / 630) sit right above their pickers.
    for (caption, bar) in [
        (w.editor.maps_captions[0], w.editor.maps.bar),
        (w.editor.maps_captions[1], w.editor.maps_exclude.bar),
    ] {
        assert!(tree.visible(caption));
        let c = tree.abs_rect(caption).expect("caption");
        let b = tree.abs_rect(bar).expect("bar");
        assert_eq!((c.x, c.bottom()), (b.x, b.y));
    }
    assert_eq!(w.editor.maps.selected(&mut tree), [55, 248]);
    assert!(w.editor.maps_exclude.selected(&mut tree).is_empty());
    let bar = w.editor.maps_exclude.bar;
    assert_eq!(w.notify(&mut tree, Notify::Activated(bar)), None);
    assert!(w.editor.maps_exclude.is_open(&mut tree));
    let rows = tree
        .popup_of(bar)
        .and_then(|p| tree.children(p).last().copied())
        .expect("the rows");
    tree.control_mut::<MapPickerRows>(rows)
        .expect("rows")
        .set_picked(RowValue::Map(77));
    assert_eq!(
        w.notify(&mut tree, Notify::Activated(rows)),
        Some(HotkeysAction::Text(Field::MapsExclude, "77".to_owned()))
    );
}

///The list sits in the client's
/// rounded list box, inside its client border, at the opening size and after a
/// resize. **Fails if** the box goes or the list leaves it.
#[test]
fn the_list_sits_in_its_rounded_box() {
    use crate::game::skills_window::parts::{BOX_BORDER, BorderBox};
    let mut tree = tree();
    let mut w = HotkeysWindow::open(&mut tree, &view(Some(0)));
    assert!(tree.control_mut::<BorderBox>(w.frame).is_some());
    let inside = |tree: &Tree, w: &HotkeysWindow| {
        let (b, l) = (
            tree.rect(w.frame).expect("box"),
            tree.rect(w.list).expect("list"),
        );
        let [bl, bt, br, bb] = BOX_BORDER;
        let near = |a: Unit, b: Unit| (a - b).abs() < 1e-3;
        assert!(near(l.x, b.x + bl) && near(l.y, b.y + bt), "{b:?} {l:?}");
        assert!(
            near(l.right(), b.right() - br) && near(l.bottom(), b.bottom() - bb),
            "{b:?} {l:?}"
        );
    };
    inside(&tree, &w);
    let _ = crate::game::toolbox::drag_grip(&mut tree, w.window, [147.0, -40.0]);
    w.update(&mut tree, &view(Some(0)));
    inside(&tree, &w);
}

/// The grip sizes it; the list takes the height lost, the
/// editor under it moves up by as much, and the controls keep their
/// shares of the width. Fails with `resizable: [false, false]`, or without the
/// `relayout` in `update`.
#[test]
fn its_grip_sizes_it_and_the_form_follows() {
    let mut tree = tree();
    let mut w = HotkeysWindow::open(&mut tree, &view(Some(0)));
    let list = tree.rect(w.list).expect("the list");
    let delete = tree.rect(w.editor.delete).expect("delete");
    let clear = tree.rect(w.editor.clear).expect("clear");
    let [before, after] = crate::game::toolbox::drag_grip(&mut tree, w.window, [147.0, -40.0]);
    assert!((after.w - before.w - 147.0).abs() < 1e-3, "{after:?}");
    assert!((after.h - before.h + 40.0).abs() < 1e-3, "{after:?}");
    w.update(&mut tree, &view(Some(0)));
    let list2 = tree.rect(w.list).expect("the list");
    assert!((list2.h - list.h + 40.0).abs() < 1e-3, "{list2:?}");
    assert!((list2.w - list.w - 147.0).abs() < 1e-3, "{list2:?}");
    let delete2 = tree.rect(w.editor.delete).expect("delete");
    assert!((delete2.y - delete.y + 40.0).abs() < 1e-3, "{delete2:?}");
    let clear2 = tree.rect(w.editor.clear).expect("clear");
    let [_, _, right, _] = client_border(WINDOW_STYLE);
    let edge = |r: Rect, win: Rect| win.w - right - PAD - r.right();
    assert!(
        (edge(clear2, after) - edge(clear, before)).abs() < 1e-3,
        "the right column keeps to the right edge"
    );
}

/// Presses "Create Hotkey..." and the popup's entry
/// `index` (a click on its row); the action the pick makes.
fn pick(tree: &mut Tree, w: &mut HotkeysWindow, index: usize) -> Option<HotkeysAction> {
    let create = w.create;
    pick_from(tree, w, create, index)
}

/// Presses `button` and its popup's entry `index`; the action the pick
/// makes (the Create menu's and the Equip Item picker's).
fn pick_from(
    tree: &mut Tree,
    w: &mut HotkeysWindow,
    button: FrameId,
    index: usize,
) -> Option<HotkeysAction> {
    use super::super::GameInput;
    use super::super::skills_window::menu::INSET;
    assert_eq!(w.notify(tree, Notify::Activated(button)), None);
    let popup = tree.popup_of(button).expect("the popup opened");
    let r = tree.abs_rect(popup).expect("its rect");
    let row_h = tree
        .control_mut::<MenuPopup>(popup)
        .map(|p| p.row_h())
        .expect("a menu");
    let gap = if button == w.create && index >= CREATE_SEPARATOR {
        super::super::skills_window::menu::SEPARATOR_H
    } else {
        0.0
    };
    #[allow(clippy::cast_precision_loss, reason = "a few rows")]
    let y = r.y + INSET[1] + row_h * index as Unit + gap + row_h * 0.5;
    let k = tree.scale().px_per_unit;
    let at = [(r.x + r.w * 0.5) * k, y * k];
    let mut out = None;
    for ev in [
        GameInput::PointerMoved(at),
        GameInput::PointerButton {
            pos: at,
            primary: true,
            pressed: true,
        },
        GameInput::PointerButton {
            pos: at,
            primary: true,
            pressed: false,
        },
    ] {
        for n in tree.input(ev) {
            if let Some(a) = w.notify(tree, n) {
                out = Some(a);
            }
        }
    }
    assert!(tree.popup_of(button).is_none(), "a pick closes the popup");
    out
}

/// As GWToolbox does it: one full-width "Create Hotkey..." button; its popup
/// lists GWToolbox's entries in its order (Hotkey Group last; Execute... in)
/// and each entry creates its kind; a second press closes the popup. Fails when
/// an entry points at the wrong kind.
#[test]
fn each_create_entry_makes_its_hotkey_kind() {
    let mut tree = tree();
    let mut w = HotkeysWindow::open(&mut tree, &view(None));
    let want = [
        AddKind::Chat,
        AddKind::Item,
        AddKind::DropUseBuff,
        AddKind::Toggle,
        AddKind::Action,
        AddKind::UiKey,
        AddKind::Target,
        AddKind::Move,
        AddKind::Dialog,
        AddKind::EquipItem,
        AddKind::FlagHero,
        AddKind::CommandPet,
        AddKind::Group,
    ];
    assert_eq!(CREATE.map(|(k, _)| k), want);
    for (i, kind) in want.into_iter().enumerate() {
        assert_eq!(
            pick(&mut tree, &mut w, i),
            Some(HotkeysAction::Add(kind)),
            "entry {i}"
        );
    }
    let create = w.create;
    let r = tree.rect(create).expect("the button");
    let client = tree.rect(w.window).expect("the window");
    assert!(r.w > client.w * 0.8, "full width: {r:?} in {client:?}");
    assert_eq!(w.notify(&mut tree, Notify::Activated(create)), None);
    assert!(tree.popup_of(create).is_some());
    assert_eq!(w.notify(&mut tree, Notify::Activated(create)), None);
    assert!(tree.popup_of(create).is_none(), "a second press closes it");
}

/// The shared form metrics: every edit draws on its
/// row's buttons' rows and a row's buttons are one height
/// (`form::row_mismatches`); the check box rows take the shared check pitch.
/// Fails when an edit is at the row's full height.
#[test]
fn hotkeys_form_rows_use_the_shared_metrics() {
    let mut tree = tree();
    let w = HotkeysWindow::open(&mut tree, &view(Some(0)));
    assert_eq!(
        crate::game::form::row_mismatches(&tree, w.window),
        Vec::<String>::new()
    );
    let f = crate::game::form::Form::at(tree.scale());
    let a = tree.rect(w.editor.flags[0]).expect("a flag");
    let b = tree.rect(w.editor.flags[2]).expect("the next row's");
    assert!((b.y - a.y - f.check_pitch(1)).abs() < 1e-3, "{a:?} {b:?}");
    assert!((a.h - f.check_h(1)).abs() < 1e-3);
}

/// At Level4 on a 1280 x 800 screen the window is cut
/// to the screen and its body scrolls: the window lies inside the screen,
/// the view's content is taller than the view, and every control lies inside
/// the scrolled form (none cut off for good). At Normal it does not scroll.
/// Fails when the form sits under the window with no views.
#[test]
fn at_level4_the_window_fits_and_its_body_scrolls() {
    let res = crate::game::test_support::stepped_resources();
    for (level, scrolls) in [(UiScaleLevel::Level4, true), (UiScaleLevel::Normal, false)] {
        let mut tree = Tree::new(UiScale::new(
            ScaleInputs::desktop(level),
            &res.heights(0),
            [1280, 800],
        ));
        let w = HotkeysWindow::open(&mut tree, &view(Some(0)));
        let screen = tree.rect(tree.root()).expect("the screen");
        let r = tree.rect(w.window).expect("the window");
        assert!(
            r.x >= 0.0
                && r.y >= 0.0
                && r.right() <= screen.w + 1e-3
                && r.bottom() <= screen.h + 1e-3,
            "{level:?}: {r:?} in {screen:?}"
        );
        let view_r = tree.rect(w.scroll).expect("the view");
        let content = tree
            .control_mut::<ScrollView>(w.scroll)
            .map(|v| v.content_height())
            .expect("a scroll view");
        assert_eq!(
            content > view_r.h + 1e-3,
            scrolls,
            "{level:?}: {content} in {view_r:?}"
        );
        let body = tree.rect(w.body).expect("the body");
        let form_w = tree
            .control_mut::<ScrollView>(w.body)
            .map(|v| v.content_height())
            .expect("a sideways view");
        let mut ids = w.editor.all();
        ids.extend([w.create, w.list]);
        for id in ids {
            let c = tree.rect(id).expect("a control");
            assert!(
                c.x >= 0.0
                    && c.y >= 0.0
                    && c.right() <= form_w + 1e-3
                    && c.bottom() <= body.h + 1e-3,
                "{level:?}: {c:?} past the form {form_w} x {}",
                body.h
            );
        }
    }
}

/// GWToolbox's Create menu has a separator above "Hotkey Group": the popup
/// is one separator taller than its rows; Run reads "Stop" while the
/// selected hotkey is ongoing; a group's Active box tip adds the
/// Shift+Click line. Catches the separator, Stop or the tip line lost.
#[test]
fn create_separator_stop_and_the_active_tip() {
    use super::super::skills_window::menu::{SEPARATOR_H, popup_size_rows};
    let mut tree = tree();
    let mut w = HotkeysWindow::open(&mut tree, &view(None));
    w.toggle_create_menu(&mut tree);
    let popup = tree.popup_of(w.create).expect("open");
    let p = tree.control_mut::<MenuPopup>(popup).expect("a menu");
    let rows = popup_size_rows(CREATE.len(), p.row_h())[1];
    assert!((p.size()[1] - rows - SEPARATOR_H).abs() < 1e-3);
    w.toggle_create_menu(&mut tree);
    let run_label = |tree: &mut Tree, w: &HotkeysWindow| {
        tree.control_mut::<Button>(w.editor.run)
            .and_then(|b| match b.label() {
                LabelText::Client(slot) => Some(slot.key()),
                LabelText::Authored(_) | LabelText::Piece(_) => None,
            })
            .expect("a keyed label")
    };
    let mut v = view(Some(0));
    v.ongoing = vec![true, false];
    w.update(&mut tree, &v);
    let stop = StringKey::Eden {
        text: EdenText::HotkeysStop,
        num: None,
    };
    assert_eq!(run_label(&mut tree, &w), stop);
    v.ongoing = vec![false, false];
    w.update(&mut tree, &v);
    assert_ne!(run_label(&mut tree, &w), stop);
    assert_eq!(active_tip(false).len(), 1);
    let tip = active_tip(true);
    assert_eq!(
        tip.last(),
        Some(&StringKey::Eden {
            text: EdenText::HotkeysActiveGroupTip,
            num: None
        })
    );
}

/// At every UI scale, once measured, every kind's prompted fields (value,
/// number fields, name) hold their prompt on one line, the Dialog Name box
/// included, and the label column's lists their widest row. Catches a field
/// left out of `texted_fields`, the name box pinned to a fixed width, or a
/// kind's fields split again on the last kind's places (Target after Target).
#[test]
fn every_kinds_prompts_fit_at_every_scale() {
    let mut res = crate::game::test_support::stepped_resources();
    let levels = [
        UiScaleLevel::Small,
        UiScaleLevel::Normal,
        UiScaleLevel::Large,
        UiScaleLevel::Larger,
        UiScaleLevel::Level3,
        UiScaleLevel::Level4,
    ];
    for level in levels {
        let mut tree = Tree::new(UiScale::new(
            ScaleInputs::desktop(level),
            &res.heights(0),
            [4000, 3000],
        ));
        // Glyphs as wide as the client's at that step: three quarters of
        // the cell.
        let step = tree.scale().text_step();
        let cell = tree.scale().px_per_unit * 12.0;
        #[allow(
            clippy::cast_possible_truncation,
            clippy::cast_sign_loss,
            reason = "a few pixels"
        )]
        let advance = (cell * 0.75).round() as u16;
        let glyph = crate::game::ui_art::UiGlyph {
            atlas: [0, 0, advance, 8],
            bearing_y: 2,
            advance,
            kern_left: [0; 4],
            kern_width: [u32::from(advance); 4],
            kerned: false,
        };
        let face = std::sync::Arc::new(crate::game::ui_art::UiGlyphFace {
            language: 0,
            size_step: 0,
            face: 0,
            extra_scale: 1.0,
            #[allow(
                clippy::cast_possible_truncation,
                clippy::cast_sign_loss,
                reason = "px"
            )]
            cell_height: cell.round() as u16,
            letter_spacing: 1,
            space_gap: 3,
            atlas_size: [8, 8],
            coverage: std::sync::Arc::from(vec![255_u8; 64]),
            glyphs: ('!'..='~').map(|c| (c, glyph)).collect(),
        });
        for f in 0..8 {
            res.insert_face(0, step, f, std::sync::Arc::clone(&face));
        }
        let mut w = HotkeysWindow::open(&mut tree, &view(None));
        w.measure(&mut tree, &mut res);
        let scale = *tree.scale();
        for kind in PROMPTED_KINDS {
            let mut v = view(Some(0));
            if let Some((_, e)) = v.selected.as_mut() {
                e.kind = kind;
            }
            w.update(&mut tree, &v);
            let ed = &w.editor;
            let boxes = ed.parts.iter().chain([&ed.value, &ed.name]);
            for &frame in boxes {
                let prompt = tree
                    .control_mut::<EditBox>(frame)
                    .and_then(|b| b.prompt_key());
                let (true, Some(StringKey::Eden { text, .. })) = (tree.visible(frame), prompt)
                else {
                    continue;
                };
                let need = field_text_w(&mut res, &scale, text, frame).expect("landed");
                let r = tree.rect(frame).expect("placed");
                assert!(
                    r.w + 1e-3 >= need + EDIT_SIDES,
                    "{level:?} {kind:?}: {text:?} needs {need} in {r:?}"
                );
            }
        }
        // The label column's lists: their widest row whole.
        let [l, _, r, _] = drop_list::DROP_BAR_BORDER;
        let ed = &w.editor;
        let lists: [(FrameId, &[EdenText]); 3] = [
            (ed.target, &TARGET_TYPES.map(|(t, _)| t)),
            (ed.move_type, &MOVE_TYPES),
            (ed.pet, &PET_BEHAVIORS),
        ];
        for (frame, texts) in lists {
            let at = tree.rect(frame).expect("placed");
            for &t in texts {
                let need = field_text_w(&mut res, &scale, t, frame).expect("landed");
                assert!(at.w + 1e-3 >= need + l + r, "{level:?}: {t:?} in {at:?}");
            }
        }
    }
}

/// A Dialog, Use Item, Target or Move hotkey
/// shows its name field (GWToolbox's Dialog Name, Item Name, Hotkey label,
/// Name) with its text, on the value's row and clear of its other fields;
/// other kinds hide it; an edit asks `Field::Name`. Fails when the name field
/// is never shown.
#[test]
fn the_kinds_with_a_name_show_its_field() {
    let mut tree = tree();
    let mut w = HotkeysWindow::open(&mut tree, &view(None));
    let with = |kind: EditorKind| {
        let mut v = view(Some(0));
        if let Some((_, e)) = v.selected.as_mut() {
            e.kind = kind;
            e.texts[7] = "Take quest".to_owned();
        }
        v
    };
    w.update(&mut tree, &with(EditorKind::Dialog));
    let name = w.editor.name;
    assert!(tree.visible(name));
    let typed = tree
        .control_mut::<EditBox>(name)
        .map(|e| String::from_utf16_lossy(e.typed_units()))
        .expect("the name box");
    assert_eq!(typed, "Take quest");
    let (n, v) = (tree.rect(name).unwrap(), tree.rect(w.editor.value).unwrap());
    assert!(n.right() <= v.x, "left of the value: {n:?} {v:?}");
    assert_eq!(
        w.notify(&mut tree, Notify::EditChanged(name)),
        Some(HotkeysAction::Text(Field::Name, "Take quest".to_owned()))
    );
    w.update(&mut tree, &with(EditorKind::Target { target: 0 }));
    let (n, v) = (tree.rect(name).unwrap(), tree.rect(w.editor.value).unwrap());
    assert!(v.right() <= n.x, "the id, then the label: {v:?} {n:?}");
    w.update(&mut tree, &with(EditorKind::Move { to_target: false }));
    let last = tree.rect(w.editor.parts[PARTS - 1]).unwrap();
    assert!(
        last.right() <= tree.rect(name).unwrap().x,
        "after the numbers"
    );
    w.update(&mut tree, &with(EditorKind::Tick));
    assert!(!tree.visible(name), "a Tick toggle has none");
}

/// A Drop/Use Buff shows the "Skill" list;
/// a preset hides the Skill ID field, Other shows it, right of the list.
/// Fails when the list is never shown.
#[test]
fn drop_use_buff_shows_the_skill_list() {
    let mut tree = tree();
    let mut w = HotkeysWindow::open(&mut tree, &view(None));
    let with = |preset: usize| {
        let mut v = view(Some(0));
        if let Some((_, e)) = v.selected.as_mut() {
            e.kind = EditorKind::DropUseBuff { preset };
        }
        v
    };
    w.update(&mut tree, &with(0));
    assert!(tree.visible(w.editor.buff), "the list");
    assert!(!tree.visible(w.editor.value), "a preset: no Skill ID");
    w.update(&mut tree, &with(BUFF_OTHER));
    assert!(tree.visible(w.editor.value), "Other: the Skill ID");
    let (b, v) = (
        tree.rect(w.editor.buff).unwrap(),
        tree.rect(w.editor.value).unwrap(),
    );
    assert!(b.right() <= v.x, "{b:?} {v:?}");
    assert_eq!(super::buff_preset(268), 1);
    assert_eq!(super::buff_preset(12345), BUFF_OTHER);
}

/// An Equip Item by item shows its "Equip By"
/// list, the chosen item's name and "Edit"; Edit opens the picker: each
/// bag's name (not pickable), its items, then Cancel; an item asks
/// `EquipPick` with its id, Cancel asks nothing. Fails when the picker entries'
/// values are not the item ids.
#[test]
fn the_equip_picker_lists_bags_and_picks_an_item() {
    let mut tree = tree();
    let eden = |text| StringKey::Eden { text, num: None };
    let mut v = view(Some(0));
    if let Some((_, e)) = v.selected.as_mut() {
        e.kind = EditorKind::EquipItem { by_item: true };
    }
    v.equip_items = vec![
        (
            EdenText::AccountInvBagBackpack,
            vec![
                (41, eden(EdenText::HotkeysAddEquipItem)),
                (42, eden(EdenText::HotkeysAddItem)),
            ],
        ),
        (
            EdenText::AccountInvBagBag1,
            vec![(77, eden(EdenText::HotkeysAddDialog))],
        ),
    ];
    let mut w = HotkeysWindow::open(&mut tree, &v);
    w.update(&mut tree, &v);
    assert!(tree.visible(w.editor.use_by), "Equip By");
    assert!(tree.visible(w.editor.equip_name));
    assert!(tree.visible(w.editor.equip_edit));
    assert!(!tree.visible(w.editor.parts[0]), "no bag field by item");
    let edit = w.editor.equip_edit;
    // Rows: Backpack, 41, 42, Bag 1, 77, Cancel.
    assert_eq!(
        pick_from(&mut tree, &mut w, edit, 2),
        Some(HotkeysAction::EquipPick(42))
    );
    assert_eq!(
        pick_from(&mut tree, &mut w, edit, 4),
        Some(HotkeysAction::EquipPick(77))
    );
    assert_eq!(pick_from(&mut tree, &mut w, edit, 5), None, "Cancel");
    // By slot: the bag and slot fields, no picker.
    if let Some((_, e)) = v.selected.as_mut() {
        e.kind = EditorKind::EquipItem { by_item: false };
    }
    w.update(&mut tree, &v);
    assert!(tree.visible(w.editor.parts[0]) && tree.visible(w.editor.parts[1]));
    assert!(!tree.visible(w.editor.equip_edit));
}

/// A Hotkey Group: its row has a fold mark whose press folds it (any other
/// press selects); a member's title is indented a level; the editor's group
/// combo lists "(No Group)" and the groups and asks for its row; "New Group"
/// asks for a group. Catches the mark press selecting, a member not indented,
/// or the combo's rows stale.
#[test]
#[allow(clippy::many_single_char_names, reason = "test fixtures")]
fn a_group_row_folds_and_the_group_combo_picks() {
    let mut tree = tree();
    let mut v = view(Some(1));
    v.nest = vec![(0, Some(true)), (1, None)];
    let mut w = HotkeysWindow::open(&mut tree, &v);
    let list = w.list;
    let lines = tree.control_mut::<PieceLines>(list).expect("the rows");
    let (mark, group_x, _) = lines.spans(0, 400.0);
    let (none, member_x, _) = lines.spans(1, 400.0);
    assert_eq!(mark, Some(0.0));
    assert_eq!(none, None);
    assert!((group_x - FOLD_W).abs() < 1e-3 && (member_x - FOLD_W).abs() < 1e-3);
    assert_eq!(
        lines.line(0, super::RowPart::Fold),
        vec![Piece::Plain("[-]".to_owned())]
    );
    let r = tree.abs_rect(list).expect("the list");
    let k = tree.scale().px_per_unit;
    for (x, want) in [
        (FOLD_W * 0.5, HotkeysAction::Fold(0)),
        (FOLD_W * 2.0, HotkeysAction::Select(0)),
    ] {
        use super::super::GameInput;
        let at = [(r.x + x) * k, (r.y + ROW_H * 0.5) * k];
        let mut got = None;
        for ev in [
            GameInput::PointerMoved(at),
            GameInput::PointerButton {
                pos: at,
                primary: true,
                pressed: true,
            },
            GameInput::PointerButton {
                pos: at,
                primary: true,
                pressed: false,
            },
        ] {
            for n in tree.input(ev) {
                if let Some(a) = w.notify(&mut tree, n) {
                    got = Some(a);
                }
            }
        }
        assert_eq!(got, Some(want), "at {x}");
    }
    let group = w.editor.group;
    assert_eq!(
        tree.control_mut::<DropList>(group).map(|d| d.len()),
        Some(2)
    );
    if let Some((_, e)) = v.selected.as_mut() {
        e.groups.push(None);
        e.group = 2;
    }
    w.update(&mut tree, &v);
    let d = tree.control_mut::<DropList>(group).expect("the combo");
    assert_eq!((d.len(), d.selected()), (3, 2));
    let new_group = w.editor.new_group;
    assert!(tree.visible(new_group) && tree.visible(group));
    assert_eq!(
        w.notify(&mut tree, Notify::Activated(new_group)),
        Some(HotkeysAction::NewGroup)
    );
}
