#![allow(clippy::unwrap_used, clippy::indexing_slicing, reason = "tests")]

use super::{Grid, Notify, PickIcon, PickItem, ProfessionPicker, SkillPicker};
use crate::game::{Control, DrawList, FrameView, Rect, Tree};

fn tree() -> Tree {
    crate::game::test_support::tree([1280, 1024])
}

/// Draws `id`'s grid once (its cells are laid out by the draw).
fn draw(t: &mut Tree, id: crate::game::FrameId) {
    let mut res = crate::game::test_support::resources();
    let rect = t.abs_rect(id).unwrap();
    let scale = *t.scale();
    let mut out = DrawList::new(scale.to_device(rect));
    let view = FrameView {
        clip: rect,
        ..FrameView::new(id, rect, &scale)
    };
    t.control_mut::<Grid>(id)
        .unwrap()
        .draw(&view, &mut out, &mut res);
}

/// **A click on a profession picks it and a second drops it; Clear drops
/// all**: the picks come back in click order, the count follows. Fails if a
/// click does not toggle, the ten are not five to a row, or Clear keeps one.
#[test]
fn the_profession_picker_toggles_and_clears() {
    let mut t = tree();
    let p = ProfessionPicker::open(&mut t, &[6]);
    draw(&mut t, p.parts.grid);
    let cells = t
        .control_mut::<Grid>(p.parts.grid)
        .unwrap()
        .cells
        .borrow()
        .clone();
    assert_eq!(cells.len(), 10);
    assert_eq!(
        cells[5].0.y,
        cells[0].0.y + super::PROFESSION_SIDE + super::GAP,
        "five to a row"
    );
    let scale = *t.scale();
    let press = |t: &mut Tree, i: usize| {
        let c = cells[i].0;
        let view = FrameView::new(p.parts.grid, Rect::new(0.0, 0.0, 400.0, 400.0), &scale);
        let g = t.control_mut::<Grid>(p.parts.grid).unwrap();
        g.event(
            &view,
            crate::game::FrameEvent::Press([c.x + 1.0, c.y + 1.0]),
        )
    };
    let n = press(&mut t, 0).unwrap();
    assert_eq!(p.on_notify(&mut t, n), Some(vec![6, 1]));
    let n = press(&mut t, 5).unwrap();
    assert_eq!(
        p.on_notify(&mut t, n),
        Some(vec![1]),
        "Elementalist (6) dropped"
    );
    assert_eq!(
        p.on_notify(&mut t, Notify::Activated(p.parts.clear)),
        Some(vec![])
    );
}

/// **The skill picker's filters and grouping reach its grid**: a profession
/// filter keeps that profession's skills, the campaign grouping puts a head
/// row first. Fails if `sync` drops a filter.
#[test]
fn the_skill_picker_syncs_its_filters() {
    let mut t = tree();
    let item = |id, profession, campaign| PickItem {
        id,
        icon: PickIcon::Skill {
            file: None,
            elite: false,
        },
        name: None,
        profession,
        campaign,
        attribute: 0,
        title: 0,
    };
    let p = SkillPicker::open(
        &mut t,
        vec![item(10, 1, 0), item(11, 3, 1), item(12, 1, 1)],
        &[],
    );
    p.sync(&mut t);
    draw(&mut t, p.parts.grid);
    assert_eq!(
        t.control_mut::<Grid>(p.parts.grid)
            .unwrap()
            .cells
            .borrow()
            .len(),
        3
    );
    t.control_mut::<crate::game::widgets::drop_list::DropList>(p.organise)
        .unwrap()
        .set_selected(1);
    p.sync(&mut t);
    draw(&mut t, p.parts.grid);
    let first = t.control_mut::<Grid>(p.parts.grid).unwrap().cells.borrow()[0].0;
    assert!(first.y >= super::LINE_H, "a campaign head row first");
    t.control_mut::<Grid>(p.parts.grid)
        .unwrap()
        .filters
        .professions = vec![1];
    draw(&mut t, p.parts.grid);
    let ids: Vec<u32> = t
        .control_mut::<Grid>(p.parts.grid)
        .unwrap()
        .cells
        .borrow()
        .iter()
        .map(|c| c.1)
        .collect();
    assert_eq!(ids, vec![10, 12]);
}

/// A finger's swipe that begins on a cell scrolls the grid and picks nothing;
/// a tap picks. Fails with `swipes` answering `No`.
#[test]
fn a_swipe_scrolls_the_grid_and_a_tap_picks() {
    use crate::game::test_support::swipe;
    let mut t = tree();
    let p = ProfessionPicker::open(&mut t, &[]);
    let id = p.parts.grid;
    draw(&mut t, id);
    let rect = t.abs_rect(id).unwrap();
    let g = t.control_mut::<Grid>(id).unwrap();
    *g.content_h.borrow_mut() = 5000.0;
    let cell = g.cells.borrow()[0].0;
    let at = [rect.x + cell.x + 4.0, rect.y + cell.y + 4.0];
    assert_eq!(swipe(&mut t, at, [0.0, -60.0]), []);
    let g = t.control_mut::<Grid>(id).unwrap();
    assert!((g.scroll - 54.0).abs() < 1.0, "{}", g.scroll);
    assert_eq!(g.selected, []);
    // A touch stops the glide; the next is a tap.
    swipe(&mut t, at, [0.0, 0.0]);
    assert_eq!(swipe(&mut t, at, [0.0, 0.0]), [Notify::Activated(id)]);
    assert_eq!(t.control_mut::<Grid>(id).unwrap().selected.len(), 1);
}
