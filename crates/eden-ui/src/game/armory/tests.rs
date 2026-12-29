//! The game-UI Armory: GWToolbox's order in three columns, what each
//! press reports (nothing here sends; the host previews).

use super::swatch::ResultFrame;
use super::tiles::TileGrid;
use super::tip::{DYE_NAMES, HoverTip, TipLine};
use super::*;
use crate::game::screens::char_create::body::{SWATCH_ART, SWATCH_SHEET};
use crate::game::test_support::unit_scale as scale;
use crate::game::widgets::scroll_view::ScrollView;
use crate::game::{Control, DrawList, FrameView, Resources};
use crate::game::{GameInput, ScaleInputs, UiScale, UiScaleLevel};
use eden_client::ui_art::ItemDye;

fn res() -> Resources {
    crate::game::test_support::resources()
}

fn tile(name: &str) -> ArmoryTile {
    ArmoryTile {
        name: name.to_owned(),
        command: format!("/armory \"{name}\" 0 0 0 0"),
        icon: (0x20d, ItemDye::default()),
        worn: false,
    }
}

/// A section of kind `caption` (the client's "Head" and "Chest", Eden's
/// "Axes"); its tiles are named after the kind.
fn section(caption: &str, open: bool, tiles: usize, guessed: usize) -> ArmorySection {
    let key = match caption {
        "Head" => Caption::Client(0x181),
        "Chest" => Caption::Client(0x182),
        _ => Caption::Eden {
            caption: EdenText::ArmoryAxes,
            counted: EdenText::ArmoryAxesCount,
        },
    };
    ArmorySection {
        caption: key,
        none_command: String::new(),
        open,
        guessed_open: true,
        tiles: (0..tiles)
            .map(|i| tile(&format!("{caption} {i}")))
            .collect(),
        guessed: (0..guessed).map(|i| tile(&format!("guess {i}"))).collect(),
        ..ArmorySection::default()
    }
}

fn view() -> ArmoryView {
    ArmoryView {
        profession: StringKey::nested(0x98a, &[0x15d, 0x7f9]),
        campaigns: vec![
            StringKey::Eden {
                text: EdenText::ArmoryCampaignAll,
                num: None,
            },
            StringKey::Id(0xa374),
        ],
        sections: vec![
            section("Head", true, 3, 0),
            section("Chest", true, 0, 0),
            section("Axes", false, 2, 2),
        ],
        style: Some(style::StyleRows {
            picks: [(9, Some(0)), (8, Some(1)), (6, None), (5, Some(4))],
            expanded: 0,
            height: 0,
            sex: 0,
            profession: 1,
        }),
        ..ArmoryView::default()
    }
}

/// A primary click at `p`.
fn click_at(tree: &mut Tree, window: &ArmoryWindow, p: [Unit; 2]) -> Vec<ArmoryNotify> {
    tree.input(GameInput::PointerMoved(p));
    let mut raw = Vec::new();
    for pressed in [true, false] {
        raw.extend(tree.input(GameInput::PointerButton {
            pos: p,
            primary: true,
            pressed,
        }));
    }
    raw.into_iter()
        .map(|n| window.notify(tree, n))
        .filter(|n| !matches!(n, ArmoryNotify::Pass(_)))
        .collect()
}

/// A click at the centre of `id`.
fn click(tree: &mut Tree, window: &ArmoryWindow, id: FrameId) -> Vec<ArmoryNotify> {
    let r = tree.abs_rect(id).expect("a placed frame");
    click_at(tree, window, [r.x + r.w * 0.5, r.y + r.h * 0.5])
}

/// The columns: the sections left in GWToolbox's order (an
/// empty section hidden, a closed tree without its tiles), the character in
/// the centre, the appearance column right. Catches an empty section drawn, a
/// closed tree's tiles placed, the doll off the centre.
#[test]
fn the_sections_go_left_the_character_centre() {
    let mut tree = Tree::new(scale());
    let w = ArmoryWindow::open(&mut tree, &view());
    let [head, chest, axes] = [&w.sections[0], &w.sections[1], &w.sections[2]];
    assert!(tree.visible(head.grid));
    assert!(!tree.visible(chest.caption), "an empty section is hidden");
    assert!(!tree.visible(axes.grid), "a closed tree");
    let list = tree.abs_rect(w.list).expect("the list");
    let doll = tree.abs_rect(w.preview).expect("the doll");
    let right = tree.abs_rect(w.style.picks[0]).expect("the right column");
    assert!(list.x + list.w <= doll.x && doll.x + doll.w <= right.x);
    let y = |id| tree.abs_rect(id).map_or(0.0, |r| r.y);
    assert!(y(head.caption) < y(head.header) && y(head.header) < y(head.grid));
    assert!(y(head.grid) < y(axes.caption), "GWToolbox's order");
    assert_eq!(w.preview(&tree).map(|(id, _)| id), Some(ARMORY_DOLL));
}

/// A grip drag of the bottom-right corner.
fn drag_corner(tree: &mut Tree, window: &ArmoryWindow, by: [Unit; 2]) {
    let r = tree.rect(window.window).expect("the window");
    let from = [r.right() - 2.0, r.bottom() - 2.0];
    let to = [from[0] + by[0], from[1] + by[1]];
    tree.input(GameInput::PointerMoved(from));
    for (p, pressed) in [(from, true), (to, false)] {
        tree.input(GameInput::PointerMoved(p));
        tree.input(GameInput::PointerButton {
            pos: p,
            primary: true,
            pressed,
        });
    }
    window.frame(tree);
}

/// The window resizes both ways, not below [`MIN_SIZE`] (the `PvP` item window's 600 × 500 widened
/// to the columns), and the columns follow: wider sections and doll, the appearance column on the
/// right edge, the doll's viewport on its frame. Catches a fixed window, a resize that leaves the
/// columns where they were, a doll squeezed to nothing.
#[test]
fn a_resize_re_lays_the_columns_out() {
    let mut tree = Tree::new(scale());
    let w = ArmoryWindow::open(&mut tree, &view());
    let before = tree.rect(w.window).expect("the window");
    let list = tree.abs_rect(w.list).expect("the list");
    let doll = tree.abs_rect(w.preview).expect("the doll");
    drag_corner(&mut tree, &w, [150.0, 50.0]);
    let after = tree.rect(w.window).expect("the window");
    assert_eq!([after.w, after.h], [before.w + 150.0, before.h + 50.0]);
    let wide_list = tree.abs_rect(w.list).expect("the list");
    let wide_doll = tree.abs_rect(w.preview).expect("the doll");
    assert_eq!(wide_list.w + wide_doll.w, list.w + doll.w + 150.0);
    assert!(wide_list.w > list.w && wide_doll.w > doll.w);
    assert_eq!(wide_doll.h, doll.h + 50.0);
    assert_eq!(w.preview(&tree).map(|(_, r)| r), Some(wide_doll));
    let right = tree.abs_rect(w.style.picks[0]).expect("the right column");
    let [_, _, border, _] = client_border(WINDOW_STYLE);
    assert_eq!(right.x + right.w, after.right() - border);
    // Down past the floor: held at the minimum, the doll still drawn.
    drag_corner(&mut tree, &w, [-2000.0, -2000.0]);
    let small = tree.rect(w.window).expect("the window");
    assert_eq!([small.w, small.h], MIN_SIZE);
    let doll = tree.abs_rect(w.preview).expect("the doll");
    assert_eq!(doll.w, DOLL_MIN_W);
    let list = tree.abs_rect(w.list).expect("the list");
    assert!(list.x + list.w <= doll.x);
}

/// Each part reports its own notify: a tile (with the tile sound), a
/// guessed tile, an unnamed tile (its sub-tree after the named ones), "None",
/// a tree header, a swatch, Reset only while previewing, the checks. Catches a
/// guessed or unnamed tile reported as known and Reset with nothing to reset.
#[test]
fn each_press_reports_its_part() {
    let mut tree = Tree::new(scale());
    let mut res = res();
    let mut v = view();
    v.sections[2].open = true;
    v.sections[2].unnamed = vec![tile("Unnamed (0x1)"), tile("Unnamed (0x2)")];
    v.sections[2].unnamed_open = true;
    let mut w = ArmoryWindow::open(&mut tree, &v);
    let first_tile = |tree: &Tree, grid: FrameId, i: usize| {
        let r = tree.abs_rect(grid).expect("a grid");
        let t = TileGrid::default().tile(i, r.w);
        [r.x + t.x + 5.0, r.y + t.y + 5.0]
    };
    let p = first_tile(&tree, w.sections[0].grid, 1);
    assert_eq!(
        click_at(&mut tree, &w, p),
        [ArmoryNotify::Piece {
            section: 0,
            list: PieceList::Known,
            index: 1
        }]
    );
    assert_eq!(tree.frame(&mut res).sounds, [SOUND_PRESS]);
    for (grid, list) in [
        (w.sections[2].guessed_grid, PieceList::Guessed),
        (w.sections[2].unnamed_grid, PieceList::Unnamed),
    ] {
        let p = first_tile(&tree, grid, 0);
        assert_eq!(
            click_at(&mut tree, &w, p),
            [ArmoryNotify::Piece {
                section: 2,
                list,
                index: 0
            }]
        );
    }
    let y = |id| tree.abs_rect(id).map_or(0.0, |r| r.y);
    assert!(
        y(w.sections[2].guessed_grid) < y(w.sections[2].unnamed_header),
        "after the named"
    );
    let unnamed = w.sections[2].unnamed_header;
    assert_eq!(click(&mut tree, &w, unnamed), [ArmoryNotify::Unnamed(2)]);
    let none = w.sections[0].none;
    assert_eq!(click(&mut tree, &w, none), [ArmoryNotify::Clear(0)]);
    let header = w.sections[2].header;
    assert_eq!(click(&mut tree, &w, header), [ArmoryNotify::Section(2)]);
    let sw = w.sections[0].dyes[3];
    assert_eq!(
        click(&mut tree, &w, sw),
        [ArmoryNotify::Swatch(DyeTarget::Section(0, 3))]
    );
    let reset = w.reset;
    assert_eq!(click(&mut tree, &w, reset), [], "disabled: nothing");
    v.previewing = true;
    w.update(&mut tree, &v);
    assert_eq!(click(&mut tree, &w, reset), [ArmoryNotify::Reset]);
    let labels = w.labels;
    assert_eq!(click(&mut tree, &w, labels), [ArmoryNotify::Labels(true)]);
}

/// The picker opens beside its swatch and reports the colour for that
/// swatch; closed, it is hidden. Catches the colour reported for the wrong
/// swatch, a picker that stays up.
#[test]
fn the_picker_dyes_its_swatch() {
    let mut tree = Tree::new(scale());
    let mut shown = view();
    let mut window = ArmoryWindow::open(&mut tree, &shown);
    assert!(window.picker_frame(&tree).is_none());
    shown.picker = Some(DyeTarget::Section(0, 2));
    window.update(&mut tree, &shown);
    let picker = window.picker_frame(&tree).expect("the picker");
    let panel = tree.abs_rect(picker).expect("the picker");
    let anchor = tree
        .abs_rect(window.sections[0].dyes[2])
        .expect("the swatch");
    assert!(
        panel.y > anchor.y && (panel.x - anchor.x).abs() < 0.5,
        "under its swatch"
    );
    // Cell 4 is `PICKER_DYES[4]`, Red (5).
    let cell = PickerFrame::cell(4);
    let p = [
        panel.x + cell.x + cell.w * 0.5,
        panel.y + cell.y + cell.h * 0.5,
    ];
    assert_eq!(
        click_at(&mut tree, &window, p),
        [ArmoryNotify::Dye {
            target: DyeTarget::Section(0, 2),
            dye: 5
        }]
    );
    shown.picker = None;
    window.update(&mut tree, &shown);
    assert!(window.picker_frame(&tree).is_none());
}

/// The tip follows the hovered tile: its caption and command, beside it;
/// none without a hover. Catches a tip for the wrong tile and a tip left up.
#[test]
fn the_tip_names_the_hovered_tile() {
    let mut tree = Tree::new(scale());
    let mut res = res();
    let w = ArmoryWindow::open(&mut tree, &view());
    let grid = tree.abs_rect(w.sections[0].grid).expect("a grid");
    let third = TileGrid::default().tile(2, grid.w);
    tree.input(GameInput::PointerMoved([
        grid.x + third.x + 5.0,
        grid.y + third.y + 5.0,
    ]));
    let _ = tree.frame(&mut res);
    w.frame(&mut tree);
    assert!(tree.visible(w.tip));
    let lines = tree
        .control_mut::<HoverTip>(w.tip)
        .map_or_else(Vec::new, |t| t.lines.clone());
    assert_eq!(
        lines,
        [
            TipLine::Text("Head 2".to_owned()),
            TipLine::Text("/armory \"Head 2\" 0 0 0 0".to_owned())
        ]
    );
    tree.input(GameInput::PointerMoved([1.0, 1.0]));
    let _ = tree.frame(&mut res);
    w.frame(&mut tree);
    assert!(!tree.visible(w.tip));
}

/// A right click on a tile opens its menu and reports nothing: "Copy chat
/// command" copies the tile's `/armory` command, "Guild Wars Wiki" gives its
/// name; a right click off the tiles opens none. Catches the wrong tile's
/// command or name, and a pick lost to the drop lists' plumbing.
#[test]
fn a_right_click_opens_the_tile_s_menu() {
    use crate::game::widgets::drop_list::row_rect;
    let mut tree = Tree::new(scale());
    let w = ArmoryWindow::open(&mut tree, &view());
    let grid_id = w.sections[0].grid;
    let grid = tree.abs_rect(grid_id).expect("a grid");
    let second = TileGrid::default().tile(1, grid.w);
    let p = [grid.x + second.x + 5.0, grid.y + second.y + 5.0];
    let pick = |tree: &mut Tree, row: usize| {
        let mut raw = Vec::new();
        for pressed in [true, false] {
            raw.extend(tree.input(GameInput::PointerButton {
                pos: p,
                primary: false,
                pressed,
            }));
        }
        assert!(raw.is_empty(), "{raw:?}");
        w.frame(tree);
        let menu = tree.popup_of(grid_id).expect("the menu");
        let at = row_rect(tree.rect(menu).expect("placed"), row);
        let pos = [at.x + at.w * 0.5, at.y + at.h * 0.5];
        tree.input(GameInput::PointerMoved(pos));
        let mut picked = Vec::new();
        for pressed in [true, false] {
            for n in tree.input(GameInput::PointerButton {
                pos,
                primary: true,
                pressed,
            }) {
                picked.push(w.notify(tree, n));
            }
        }
        assert_eq!(tree.popup_of(grid_id), None, "closed");
        picked
    };
    assert_eq!(pick(&mut tree, 0), [ArmoryNotify::Copy]);
    assert_eq!(w.take_pick().as_deref(), Some("/armory \"Head 1\" 0 0 0 0"));
    assert_eq!(w.take_pick(), None, "once");
    assert_eq!(pick(&mut tree, 1), [ArmoryNotify::Wiki]);
    assert_eq!(w.take_pick().as_deref(), Some("Head 1"));
    let reset = tree.abs_rect(w.reset).expect("Reset");
    for pressed in [true, false] {
        tree.input(GameInput::PointerButton {
            pos: [reset.x + 2.0, reset.y + 2.0],
            primary: false,
            pressed,
        });
    }
    w.frame(&mut tree);
    assert_eq!(tree.popup_of(grid_id), None);
}

/// "None", Reset and "Use same colour" carry GWToolbox's tips; the search
/// hint shows over the empty box until it takes the focus. Catches a tip naming
/// another section's slot, a hint over the focused box.
#[test]
fn the_controls_carry_gwtoolboxs_tips() {
    let mut tree = Tree::new(scale());
    let mut res = res();
    let mut v = view();
    v.sections[0].none_command = "/armory NoHead".to_owned();
    let w = ArmoryWindow::open(&mut tree, &v);
    let tip_lines = |tree: &mut Tree| {
        tree.control_mut::<HoverTip>(w.tip)
            .map_or_else(Vec::new, |t| t.lines.clone())
    };
    for (id, want) in [
        (
            w.sections[0].none,
            vec![
                TipLine::eden(EdenText::ArmoryEmptySlotTip),
                TipLine::Text("/armory NoHead".to_owned()),
            ],
        ),
        (w.reset, vec![TipLine::eden(EdenText::ArmoryResetTip)]),
        (
            w.same_colour,
            vec![
                TipLine::eden(EdenText::ArmorySameColourTip1),
                TipLine::eden(EdenText::ArmorySameColourTip2),
            ],
        ),
    ] {
        let r = tree.abs_rect(id).expect("placed");
        tree.input(GameInput::PointerMoved([r.x + 2.0, r.y + 2.0]));
        let _ = tree.frame(&mut res);
        w.frame(&mut tree);
        assert!(tree.visible(w.tip));
        assert_eq!(tip_lines(&mut tree), want);
    }
    assert!(tree.visible(w.search_hint));
    tree.set_key_focus(Some(w.search));
    w.frame(&mut tree);
    assert!(!tree.visible(w.search_hint), "focused");
}

/// `[D1][D2][D3][D4] => [R]`: each dye swatch's tip is
/// "Dye Slot N" and its dye's name; the Result after the four (before
/// "None") holds the row's colour word (dye `i` in nibble `i`), its tip
/// "Result" and the mix's dyes; a press on it reports nothing; an empty row
/// mixes nothing. Catches the slots numbered from 0, the word packed in the
/// wrong nibble order, a clickable Result.
#[test]
fn a_row_shows_its_dye_mix() {
    /// The dyes Blue and Red.
    const BLUE: u8 = 2;
    const RED: u8 = 5;
    let mut tree = Tree::new(scale());
    let mut res = res();
    let mut shown = view();
    shown.sections[0].dyes = [BLUE, RED, DYE_NONE, DYE_NONE];
    let window = ArmoryWindow::open(&mut tree, &shown);
    let head = &window.sections[0];
    let word = |tree: &mut Tree, id| tree.control_mut::<ResultFrame>(id).map(|r| r.word);
    assert_eq!(word(&mut tree, head.result), Some(0x52));
    assert_eq!(word(&mut tree, window.sections[2].result), Some(0), "empty");
    let left = |id| tree.abs_rect(id).map_or(0.0, |r| r.x);
    assert!(
        left(head.dyes[3]) < left(head.arrow)
            && left(head.arrow) < left(head.result)
            && left(head.result) < left(head.none)
    );
    let mut tip = |tree: &mut Tree, id: FrameId| {
        let at = tree.abs_rect(id).expect("placed");
        tree.input(GameInput::PointerMoved([at.x + 2.0, at.y + 2.0]));
        let _ = tree.frame(&mut res);
        window.frame(tree);
        tree.control_mut::<HoverTip>(window.tip)
            .map_or_else(Vec::new, |t| t.lines.clone())
    };
    assert_eq!(
        tip(&mut tree, head.dyes[1]),
        [
            TipLine::Eden(EdenText::ArmoryDyeSlotTip, Some(2)),
            TipLine::Client(DYE_NAMES[5])
        ]
    );
    assert_eq!(
        tip(&mut tree, head.dyes[2]),
        [TipLine::Eden(EdenText::ArmoryDyeSlotTip, Some(3))]
    );
    assert_eq!(
        tip(&mut tree, head.result),
        [
            TipLine::eden(EdenText::ArmoryResultTip),
            TipLine::Client(DYE_NAMES[2]),
            TipLine::Client(DYE_NAMES[5])
        ]
    );
    let result = head.result;
    // The result swatch opens reverse dye, so a press is consumed.
    assert_eq!(
        click(&mut tree, &window, result),
        [ArmoryNotify::Consumed],
        "the result swatch opens reverse dye"
    );
}

/// The appearance column: the picks stacked (the expanded one whole, the
/// others their label), then the height, the sex, the profession; a press on
/// a collapsed pick expands it, a face picks its option (with the creation
/// screen's pick sound), the drop lists report the sex and the
/// profession id. Catches a collapsed pick laid out whole, a face reported for
/// the wrong pick, the profession off by one.
#[test]
fn the_appearance_rows_report_the_creation_choices() {
    use crate::game::screens::char_create::appearance::{LABEL_H, PICK_SOUND, face_rect};
    let mut tree = Tree::new(scale());
    let mut res = res();
    let w = ArmoryWindow::open(&mut tree, &view());
    let s = &w.style;
    let r = |tree: &Tree, id| tree.abs_rect(id).expect("placed");
    let [hs, hc, face, skin] = s.picks.map(|id| r(&tree, id));
    assert!(hs.h > LABEL_H && (hc.h - LABEL_H).abs() < 0.5);
    assert!(hs.y < hc.y && hc.y < face.y && face.y < skin.y);
    let (height, sex, profession) = (r(&tree, s.height), r(&tree, s.sex), r(&tree, s.profession));
    assert!(skin.y < height.y && height.y < sex.y && sex.y < profession.y);
    assert_eq!(
        click(&mut tree, &w, s.picks[2]),
        [ArmoryNotify::Style(style::StyleNotify::Expand(2))]
    );
    // Hair style's sixth face.
    let at = face_rect(Rect::new(0.0, 0.0, hs.w, hs.h), 9, 5);
    let p = [hs.x + at.x + at.w * 0.5, hs.y + at.y + at.h * 0.5];
    assert_eq!(
        click_at(&mut tree, &w, p),
        [ArmoryNotify::Style(style::StyleNotify::Pick {
            pick: 0,
            index: 5
        })]
    );
    assert_eq!(tree.frame(&mut res).sounds, [PICK_SOUND]);
    for (id, at, want) in [
        (s.sex, 1, style::StyleNotify::Sex(1)),
        (s.profession, 2, style::StyleNotify::Profession(3)),
    ] {
        if let Some(d) = tree.control_mut::<DropList>(id) {
            d.set_selected(at);
        }
        assert_eq!(s.notify(&mut tree, Notify::Activated(id)), Some(want));
    }
}

/// The swatches are staged at `SWATCH_IMAGE_BASE` + the dye colour index. Catches a
/// swatch keyed by position.
#[test]
fn the_swatches_are_keyed_by_colour() {
    let mut res = res();
    res.insert_image(crate::game::ui_art::UiImage {
        file_id: SWATCH_ART,
        width: SWATCH_SHEET[0],
        height: SWATCH_SHEET[1],
        rgba: vec![0x80; 128 * 32 * 4].into(),
    });
    stage_swatches(&mut res);
    for dye in PICKER_DYES {
        assert!(
            res.image(SWATCH_IMAGE_BASE + u32::from(dye)).is_some(),
            "dye {dye}"
        );
    }
}

/// The hover tip is its lines' size from its first draw, the same on the next,
/// right of the hovered rect, and left of it when the right runs out of the
/// area. Catches a stand-in first size and a tip over the window's edge.
#[test]
fn the_tip_is_its_lines_size_from_its_first_draw() {
    let mut res = crate::game::test_support::resources();
    crate::game::test_support::insert_ascii_faces(&mut res);
    res.insert_image(crate::game::ui_art::UiImage {
        file_id: crate::game::widgets::tooltip::SKIN,
        width: 32,
        height: 32,
        rgba: vec![0xff; 32 * 32 * 4].into(),
    });
    let scale = *crate::game::test_support::tree([1280, 800]).scale();
    let area = Rect::new(0.0, 0.0, 1280.0, 800.0);
    let view = FrameView::new(FrameId(1), area, &scale);
    let skin_box = |res: &mut Resources, owner: Rect| {
        let tip = HoverTip {
            lines: vec![
                TipLine::Text("Result".to_owned()),
                TipLine::Text("Blue".to_owned()),
            ],
            owner: Some(owner),
        };
        let mut out = DrawList::new(scale.to_device(area));
        tip.draw(&view, &mut out, res);
        let draws = out.into_draws();
        let skin = draws.first().expect("the skin is drawn first");
        let xs = skin.mesh.vertices.iter().map(|v| v.pos.x);
        [
            xs.clone().fold(f32::MAX, f32::min),
            xs.fold(f32::MIN, f32::max),
        ]
    };
    let owner = Rect::new(100.0, 100.0, 20.0, 20.0);
    let first = skin_box(&mut res, owner);
    assert_eq!(
        first,
        skin_box(&mut res, owner),
        "no resize after the first draw"
    );
    let device = |x: Unit| scale.to_device(Rect::new(x, 0.0, 0.0, 0.0)).x;
    assert_eq!(first[0], device(owner.right() + GAP), "right of the owner");
    assert!(
        first[1] - first[0] < device(150.0) - device(0.0),
        "{first:?}"
    );
    let edge = Rect::new(1270.0, 100.0, 10.0, 20.0);
    let flipped = skin_box(&mut res, edge);
    assert_eq!(
        flipped[1],
        device(edge.x - GAP),
        "left of an owner at the edge"
    );
}

/// While the list scrolls, no icon cell reaches the bar or its
/// 4-unit gap (the view's size: the content excludes them), at
/// the default width and at [`MIN_SIZE`]; a list that fits shows no bar and
/// keeps its full width. Catches a grid laid out at the list's full width under
/// a shown bar.
#[test]
fn no_icon_cell_runs_under_the_lists_scroll_bar() {
    /// Enough tiles to scroll the list at any width.
    const TILES: usize = 200;
    let check = |tree: &mut Tree, w: &ArmoryWindow, what: &str| {
        let list = tree.abs_rect(w.list).expect("the list");
        let shows = tree
            .control_mut::<ScrollView>(w.list)
            .is_some_and(|v| v.shows_bar(list.h));
        assert!(shows, "{what}: the list scrolls");
        let bar = ScrollView::bar_rect(list);
        let edge = bar.x - crate::game::widgets::scroll_bar::CONTENT_GAP;
        let grid = w.sections[0].grid;
        let at = tree.abs_rect(grid).expect("the grid");
        for i in 0..TILES {
            let cell = TileGrid::default().tile(i, at.w).translate([at.x, at.y]);
            assert!(
                cell.x + cell.w <= edge + 0.01,
                "{what}: tile {i} {cell:?} under {bar:?}"
            );
        }
    };
    let mut v = view();
    v.sections[0] = section("Head", true, TILES, 0);
    let mut tree = Tree::new(scale());
    let w = ArmoryWindow::open(&mut tree, &v);
    check(&mut tree, &w, "default");
    drag_corner(&mut tree, &w, [-2000.0, -2000.0]);
    check(&mut tree, &w, "min");
    // A list that fits: no bar, the grid as wide as the list.
    let mut tree = Tree::new(scale());
    let w = ArmoryWindow::open(&mut tree, &view());
    let list = tree.abs_rect(w.list).expect("the list");
    let shows = tree
        .control_mut::<ScrollView>(w.list)
        .is_some_and(|s| s.shows_bar(list.h));
    let grid = tree.abs_rect(w.sections[0].grid).expect("the grid");
    assert!(
        !shows && (grid.w - list.w).abs() < 0.01,
        "{list:?} {grid:?}"
    );
}

/// A press outside the dye picker or the reverse-dye picker closes it, on the tree's one popup rule
/// (`Tree::popup_press`); the press itself goes on to what it hit. Catches a picker left up by a
/// click elsewhere.
#[test]
fn a_press_outside_closes_the_armory_pickers() {
    let mut tree = Tree::new(scale());
    let mut shown = view();
    let mut window = ArmoryWindow::open(&mut tree, &shown);
    shown.picker = Some(DyeTarget::Section(0, 1));
    window.update(&mut tree, &shown);
    assert!(window.picker_frame(&tree).is_some(), "open");
    let doll = tree.abs_rect(window.preview).expect("the doll");
    let outside = [doll.x + doll.w * 0.5, doll.y + doll.h * 0.5];
    let _ = click_at(&mut tree, &window, outside);
    assert!(window.picker_frame(&tree).is_none() && window.picker_closed(&tree));
    shown.picker = None;
    window.update(&mut tree, &shown);
    let result = window.sections[0].result;
    let _ = click(&mut tree, &window, result);
    assert!(window.match_open(&tree), "the result swatch opens it");
    let _ = click_at(&mut tree, &window, [5.0, 5.0]);
    assert!(!window.match_open(&tree), "a press outside closes it");
}

/// A mix's result swatch opens the reverse-dye picker for THAT row, and a drag
/// across its colour field re-dyes that row at every step (the Chest row here,
/// not the first shown or the global row); the release keeps the last colour.
/// Catches a picker opened for another row, a re-dye only on release.
#[test]
fn a_drag_across_the_colour_field_re_dyes_the_row_at_each_step() {
    eden_client::use_test_item_colours();
    let mut tree = Tree::new(scale());
    let mut res = res();
    res.insert_image(crate::game::ui_art::UiImage {
        file_id: SWATCH_ART,
        width: SWATCH_SHEET[0],
        height: SWATCH_SHEET[1],
        rgba: [0xc0u8, 0x50, 0x40, 0xff].repeat(128 * 32).into(),
    });
    let mut v = view();
    v.sections[1] = section("Chest", true, 2, 0);
    let window = ArmoryWindow::open(&mut tree, &v);
    let chest = window.sections[1].result;
    let _ = click(&mut tree, &window, chest);
    let m = window.match_popup.get().expect("open");
    assert_eq!((m.owner, m.section), (chest, Some(1)));
    // The first draw builds the field from the swatch art.
    let _ = tree.frame(&mut res);
    let f = tree.abs_rect(m.field).expect("the field");
    let at = |x: Unit| [f.x + f.w * x, f.y + f.h * 0.5];
    let notify = |tree: &mut Tree, raw: Vec<Notify>| -> Vec<ArmoryNotify> {
        raw.into_iter()
            .map(|n| window.notify(tree, n))
            .filter(|n| matches!(n, ArmoryNotify::Mix { .. }))
            .collect()
    };
    tree.input(GameInput::PointerMoved(at(0.15)));
    let raw = tree.input(GameInput::PointerButton {
        pos: at(0.15),
        primary: true,
        pressed: true,
    });
    let mut steps = vec![notify(&mut tree, raw)];
    for x in [0.35, 0.55, 0.75, 0.95] {
        let raw = tree.input(GameInput::PointerMoved(at(x)));
        steps.push(notify(&mut tree, raw));
    }
    let raw = tree.input(GameInput::PointerButton {
        pos: at(0.95),
        primary: true,
        pressed: false,
    });
    assert!(
        notify(&mut tree, raw).is_empty(),
        "the release keeps the colour"
    );
    let mut seen = Vec::new();
    for (i, step) in steps.iter().enumerate() {
        let [ArmoryNotify::Mix { targets, dyes }] = step.as_slice() else {
            panic!("step {i}: one re-dye, got {step:?}");
        };
        assert_eq!(*targets, std::array::from_fn(|i| DyeTarget::Section(1, i)));
        seen.push(*dyes);
    }
    seen.dedup();
    assert_eq!(seen.len(), steps.len(), "every step a new colour: {seen:?}");
}

/// A reverse-dye pick re-dyes the doll at
/// once, so the doll stays in sight: at the default width the popup lies
/// over the appearance column, clear of the doll's viewport; and the search
/// hint shows in the empty, unfocused box (clipped to it, never hidden for
/// its width). Catches a popup over the doll, a hint hidden.
#[test]
fn the_reverse_dye_popup_leaves_the_doll_in_sight() {
    let mut tree = Tree::new(scale());
    let window = ArmoryWindow::open(&mut tree, &view());
    window.frame(&mut tree);
    assert!(tree.visible(window.search_hint), "the hint shows");
    let head = window.sections[0].result;
    let _ = click(&mut tree, &window, head);
    let m = window.match_popup.get().expect("open");
    let popup = tree.abs_rect(m.popup).expect("the popup");
    let doll = tree.abs_rect(window.preview).expect("the doll");
    assert!(popup.x >= doll.x + doll.w, "{popup:?} clear of {doll:?}");
}

/// Opened at Normal, then at every larger
/// interface size: the next frame cuts the window to the screen (and its
/// least size with it) and keeps it on screen; the columns re-flow inside.
/// Fails without `fit_unplaced` in the tree's `set_scale` (past the edges at
/// Large+).
#[test]
fn the_window_is_cut_to_the_screen_at_every_size() {
    for level in UiScaleLevel::ALL {
        let mut tree = crate::game::test_support::tree([1280, 800]);
        let w = ArmoryWindow::open(&mut tree, &view());
        tree.set_scale(UiScale::new(
            ScaleInputs::desktop(level),
            &crate::game::test_support::heights(),
            [1280, 800],
        ));
        w.frame(&mut tree);
        let r = tree.rect(w.window).expect("the window");
        let [sw, sh] = tree.scale().screen;
        assert!(
            r.x >= -1e-3 && r.y >= -1e-3 && r.right() <= sw + 1e-3 && r.bottom() <= sh + 1e-3,
            "{level:?}: {r:?} on {sw} x {sh}"
        );
        let min = tree.resize_min(w.window);
        assert!(
            min[0] <= sw + 1e-3 && min[1] <= sh + 1e-3,
            "{level:?}: {min:?}"
        );
    }
}
