#![allow(
    clippy::expect_used,
    clippy::float_cmp,
    clippy::indexing_slicing,
    reason = "test assertions"
)]

use eden_client::skillbar::MapKind;
use eden_client::ui_strings::StringKey;
use eden_client::world::AgentId;

use super::*;

fn tree() -> Tree {
    let heights = crate::game::test_support::stepped_heights();
    Tree::new(crate::game::UiScale::new(
        crate::game::ScaleInputs::desktop(crate::game::UiScaleLevel::Normal),
        &heights,
        [1280, 720],
    ))
}

fn view(skills_open: bool) -> SkillsWindowView {
    SkillsWindowView {
        title: StringKey::Id(1),
        posse: PosseView::default(),
        professions: vec![StringKey::Id(2)],
        profession: 0,
        profession_enabled: false,
        points: StringKey::Id(3),
        attributes_open: true,
        attributes: Vec::new(),
        skills_title: StringKey::Id(4),
        view_mode: ViewMode::List,
        sort_method: menu::SORT_BY_ATTRIBUTE,
        sealed: None,
        mission_map: None,
        groups: Vec::new(),
        skills_open,
        described: Vec::new(),
        costume_mission: false,
        bar_help: None,
        list_help: None,
    }
}

/// The skills group frame's create: the grip is
/// checked (▼) only while the list is hidden, so the open list shows ▲.
#[test]
fn grip_is_unchecked_while_the_list_shows() {
    let mut tree = tree();
    let mut w = SkillsWindow::open(&mut tree, AgentId(1), MapKind::Outpost, true);
    for open in [true, false] {
        w.update(&mut tree, &view(open));
        let grip = tree.control_mut::<Grip>(w.grip).expect("grip");
        assert_eq!(grip.checked, !open);
    }
}

/// The skill list frame's size: 23² menu buttons
/// the top right, the bordered view 2 under them (the title does not count);
/// the templates button is 23² too.
#[test]
fn list_head_is_the_buttons_plus_two() {
    let mut tree = tree();
    let mut w = SkillsWindow::open(&mut tree, AgentId(1), MapKind::Outpost, true);
    w.update(&mut tree, &view(true));
    let sort = tree.rect(w.sort).expect("sort");
    let view_button = tree.rect(w.view_button).expect("view");
    let boxed = tree.rect(w.list_box).expect("list box");
    let templates = tree.rect(w.templates).expect("templates");
    assert_eq!((sort.w, sort.h), (23.0, 23.0));
    assert_eq!((templates.w, templates.h), (23.0, 23.0));
    assert_eq!(view_button.x, sort.right());
    assert_eq!(boxed.y, sort.y + 23.0 + HEADER_GAP);
}

/// A sealed mission has a third menu button, left of the sort button, its icon
/// that of the entry shown now; its menu picks what the list shows. Elsewhere
/// the button is hidden and takes no room.
#[test]
fn a_sealed_mission_has_the_pool_button() {
    let mut tree = tree();
    let mut w = SkillsWindow::open(&mut tree, AgentId(1), MapKind::Outpost, true);
    let mut shown = view(true);
    w.update(&mut tree, &shown);
    assert!(!tree.visible(w.sealed));
    let sort = tree.rect(w.sort).expect("sort");
    let title = tree.rect(w.skills_title).expect("title");
    for all in [false, true] {
        shown.sealed = Some(all);
        w.update(&mut tree, &shown);
        assert!(tree.visible(w.sealed));
        let button = tree.control_mut::<MenuButton>(w.sealed).expect("button");
        assert_eq!(button.icon, menu::sealed_icon(all));
    }
    assert_ne!(menu::sealed_icon(false), menu::sealed_icon(true));
    let button = tree.rect(w.sealed).expect("button");
    assert_eq!((button.right(), button.w, button.h), (sort.x, 23.0, 23.0));
    let narrowed = tree.rect(w.skills_title).expect("title");
    assert_eq!(narrowed.w, title.w - 23.0);

    for (row, all) in [(0.25, true), (0.75, false)] {
        let opened = w.notify(&mut tree, Notify::Activated(w.sealed));
        assert!(matches!(opened, SkillsWindowNotify::Consumed));
        let popup = tree.popup_of(w.sealed).expect("the menu");
        let menu_rect = tree.abs_rect(popup).expect("placed");
        let unit = tree.scale().px_per_unit;
        let pos = [
            (menu_rect.x + menu_rect.w * 0.5) * unit,
            (menu_rect.y + menu_rect.h * row) * unit,
        ];
        let picked: Vec<SkillsWindowNotify> = [true, false]
            .into_iter()
            .flat_map(|pressed| {
                tree.input(crate::game::GameInput::PointerButton {
                    pos,
                    primary: true,
                    pressed,
                })
            })
            .collect::<Vec<_>>()
            .into_iter()
            .map(|note| w.notify(&mut tree, note))
            .collect();
        assert!(
            (picked.iter())
                .any(|note| matches!(note, SkillsWindowNotify::SealedPicked(p) if *p == all)),
            "{picked:?}"
        );
        assert_eq!(tree.popup_of(w.sealed), None, "a pick closes the menu");
    }
}

/// The frame's follow lays the window out only after its rect changed:
/// each rect set re-lays the whole tree and the list sets one per row, which
/// every frame took the game from 50 to 20 fps. Fails if a frame with
/// nothing changed places the frames again, or a resize does not.
#[test]
fn the_window_is_laid_out_again_only_after_a_change() {
    let mut tree = tree();
    let mut w = SkillsWindow::open(&mut tree, AgentId(1), MapKind::Outpost, true);
    w.update(&mut tree, &view(true));
    let placed = tree.rect(w.list_box).expect("list box");
    let marker = Rect::new(1.0, 2.0, 3.0, 4.0);
    tree.set_rect(w.list_box, marker);
    w.follow(&mut tree);
    assert_eq!(tree.rect(w.list_box), Some(marker));
    let r = tree.rect(w.window).expect("window");
    tree.set_rect(w.window, Rect::new(r.x, r.y, r.w + 40.0, r.h));
    w.follow(&mut tree);
    let grown = tree.rect(w.list_box).expect("list box");
    assert_eq!(grown.w, placed.w + 40.0);
}

/// A group's name and its expander: in Eden's own windows, which put a
/// text's capitals on the middle of its rect, the name sits on the box as
/// drawn (rows 2 to 15 of its 16); a client window keeps the form's rect.
/// Every interface size, the desktop's form and the mobile one. **Fails if**
/// Eden's windows take the form's rect: the name is 2 units low.
#[test]
fn an_eden_windows_group_name_sits_on_its_expander() {
    use crate::game::overflow::OFF_CENTRE_PX;
    use crate::game::ui_art::RichText;
    use crate::game::{FaceHeights, FrameSpec, ScaleInputs, UiScale, UiScaleLevel};
    use parts::{HEADER_H, HEADER_H_MOBILE};
    const CELLS: [u16; 5] = [12, 14, 16, 22, 26];
    // The header's height, the box's middle (9 of its 16 rows down) and the
    // form's text rect.
    let forms = [
        (HEADER_H, 4.0 + 9.0, [6.0, 18.0]),
        (HEADER_H_MOBILE, 4.0 + 13.5, [10.0, 18.0]),
    ];
    for level in UiScaleLevel::ALL {
        let heights = FaceHeights {
            per_step: CELLS.to_vec(),
            base: 12,
        };
        let scale = UiScale::new(ScaleInputs::desktop(level), &heights, [1280, 720]);
        let mut res = crate::game::test_support::resources();
        // Small (step -1) keeps Normal's face, as the archive's faces do.
        for (step, cell) in (-1..).zip([CELLS[0]].into_iter().chain(CELLS)) {
            crate::game::test_support::insert_ascii_faces_at(&mut res, step, cell);
        }
        for (h, middle, [top, height]) in forms {
            for eden in [false, true] {
                let mut tree = Tree::new(scale);
                let header = GroupHeader {
                    name: LabelText::Authored(RichText::plain("Camera")),
                    open: true,
                    fixed: false,
                };
                let at = Rect::new(20.0, 40.0, 200.0, h);
                let id = tree.add(tree.root(), FrameSpec::new(at, Box::new(header)));
                if eden {
                    tree.set_toolbox_look(id);
                }
                let inks = tree.paint_text_inks(&mut res);
                let ink = inks.iter().find(|i| i.frame == id).expect("the name");
                let c = ink.centring.expect("one line");
                let to_device = |y: f32| scale.to_device(Rect::new(0.0, at.y + y, 0.0, 0.0)).y;
                let what = format!("{level:?}, {h} high, Eden's {eden}: {c:?}");
                if eden {
                    let middle = to_device(middle);
                    assert!((c.ideal - middle).abs() < 0.01, "{middle} {what}");
                    let drawn = c.cap.y + c.cap.h * 0.5;
                    assert!((drawn - middle).abs() <= OFF_CENTRE_PX, "{middle} {what}");
                } else {
                    let bottom = c.own.y + c.own.h;
                    assert!((c.own.y - to_device(top)).abs() < 0.01, "{what}");
                    assert!((bottom - to_device(top + height)).abs() < 0.01, "{what}");
                }
            }
        }
    }
}

/// The mobile page: the attributes' column left of the skills, which end
/// above the description once it shows; the rows' places come from the forms
/// file. Fails if the column runs into the skills or the rows keep the
/// desktop's height.
#[test]
fn the_mobile_page_has_the_attributes_beside_the_skills() {
    const FORMS: &str = "[Attributes-ListItem-Mobile]
DefSize=210,32
BtnDec=0,0,32,32,lt
BtnInc=36,0,32,32,lt
Level=74,2,26,22,lv
Name=104,2,106,22,lvr
";
    let forms = UiForms::parse(FORMS.as_bytes()).expect("forms");
    let mut tree = tree();
    tree.set_mobile_places(&[]);
    let mut w = SkillsWindow::open(&mut tree, AgentId(1), MapKind::Outpost, true);
    tree.set_rect(w.window, Rect::new(0.0, 0.0, 760.0, 420.0));
    let mut shown = view(true);
    shown.attributes = (0..9)
        .map(|attribute| AttributeView {
            attribute,
            name: 5,
            level: 1,
            effective: 1,
            dec: None,
            inc: None,
        })
        .collect();
    w.update(&mut tree, &shown);
    w.set_row_form(&mut tree, &forms);
    let column = tree.rect(w.attributes_box).expect("attributes");
    let list = tree.abs_rect(w.list_box).expect("list box");
    assert!(column.right() < list.x, "{column:?} {list:?}");
    let y = |i: usize| tree.rect(w.attributes[i].dec).expect("row").y;
    assert_eq!(y(1) - y(0), 32.0);
    assert!(!tree.visible(w.templates));
    let body = w.hero().and_then(|h| h.skills_body()).expect("skills page");
    let about = w.about_rect(&tree).expect("about");
    assert!(about.bottom() <= tree.rect(body).expect("rect").h);
    // Another tab takes the skills' place: a drop there reaches no slot.
    let slot = tree.abs_rect(w.bar.slots[0]).expect("slot");
    let middle = [slot.x + slot.w * 0.5, slot.y + slot.h * 0.5];
    assert_eq!(w.slot_at(&tree, middle), Some(0));
    if let Some(hero) = w.hero() {
        hero.select(&mut tree, 1);
    }
    assert_eq!(w.slot_at(&tree, middle), None);
}

/// A costume mission shows the skills group alone, over the whole window,
/// and says so of its empty slots. Fails if a part above it stays or the
/// group keeps its place.
#[test]
fn a_costume_mission_shows_the_skills_alone() {
    let mut tree = tree();
    let mut w = SkillsWindow::open(&mut tree, AgentId(1), MapKind::Outpost, true);
    let mut v = view(true);
    v.attributes = vec![AttributeView {
        attribute: 1,
        name: 5,
        level: 2,
        effective: 2,
        inc: None,
        dec: None,
    }];
    w.update(&mut tree, &v);
    let above = |w: &SkillsWindow| {
        [
            w.posse.frame,
            w.gap,
            w.templates,
            w.label,
            w.profession,
            w.attributes_box,
            w.header,
            w.attributes[0].name,
        ]
    };
    let shown = |tree: &Tree, w: &SkillsWindow| above(w).map(|id| tree.visible(id));
    assert_eq!(shown(&tree, &w), [true; 8]);
    let top = tree.rect(w.posse.frame).expect("the posse").y;
    v.costume_mission = true;
    w.update(&mut tree, &v);
    assert_eq!(shown(&tree, &w), [false; 8]);
    assert_eq!(tree.rect(w.sort).expect("sort").y, top);
    v.costume_mission = false;
    w.update(&mut tree, &v);
    assert_eq!(shown(&tree, &w), [true; 8]);
}

/// The two helps: one lies over the bar, one stands in the list's place;
/// neither shows with the described bar.
#[test]
fn the_helps_cover_the_bar_and_the_list() {
    let mut tree = tree();
    let mut w = SkillsWindow::open(&mut tree, AgentId(1), MapKind::Explorable, true);
    let mut v = view(true);
    let shown = |tree: &Tree, w: &SkillsWindow| {
        let [bar, list] = w.helps;
        [bar, list, w.list, w.sort, w.bar.bar].map(|id| tree.visible(id))
    };
    w.update(&mut tree, &v);
    assert_eq!(shown(&tree, &w), [false, false, true, true, true]);
    v.bar_help = Some(text::NOT_IN_OUTPOST);
    w.update(&mut tree, &v);
    assert_eq!(shown(&tree, &w), [true, false, true, true, true]);
    assert_eq!(tree.rect(w.helps[0]), tree.rect(w.bar.bar));
    v.list_help = Some(text::EMPTY_LIST);
    w.update(&mut tree, &v);
    assert_eq!(shown(&tree, &w), [true, true, false, false, true]);
    v.skills_open = false;
    w.update(&mut tree, &v);
    assert_eq!(shown(&tree, &w), [false; 5]);
}
