//! The Props window's search, grouping and model-row cycling.

use eden_client::props::index::MapPlacement;

use super::{MapList, PropsWindow, Query, Shown, group, next_instance};
use crate::map_view::physics::PhysicsHost;

fn placed(model: u32, instance: usize, tag: Option<u16>) -> MapPlacement {
    MapPlacement {
        model,
        instance,
        position: [0.0; 3],
        tag,
    }
}

/// Fails on hex read as decimal (`0x10` as 10), a prefix query demanding the
/// whole id, an instance or tag prefix read as a model id, junk matching
/// everything. `0x5E5D` is 24157.
#[test]
fn the_search_box_reads_decimal_hex_instance_and_tag() {
    assert_eq!(Query::parse("  "), Query::All);
    assert_eq!(Query::parse("2415"), Query::Decimal("2415".to_owned()));
    assert_eq!(Query::parse("0x5E5D"), Query::Hex("5e5d".to_owned()));
    assert_eq!(Query::parse("#12"), Query::Instance(12));
    assert_eq!(Query::parse("t0x10"), Query::Tag(16));
    assert_eq!(Query::parse("t7"), Query::Tag(7));
    assert_eq!(Query::parse("tree"), Query::Invalid);
    assert_eq!(Query::parse("0xZZ"), Query::Invalid);

    let p = placed(24_157, 3, Some(16));
    assert!(Query::parse("2415").keeps(24_157, &p));
    assert!(
        !Query::parse("4157").keeps(24_157, &p),
        "a prefix, not a substring"
    );
    assert!(Query::parse("0x5e").keeps(24_157, &p));
    assert!(Query::parse("#3").keeps(24_157, &p));
    assert!(!Query::parse("#4").keeps(24_157, &p));
    assert!(Query::parse("t16").keeps(24_157, &p));
    assert!(!Query::parse("tree").keeps(24_157, &p));

    assert_eq!(Query::parse("0x5E5D").model_id(), Some(24_157));
    assert_eq!(Query::parse("24157").model_id(), Some(24_157));
    assert_eq!(Query::parse("99999999999").model_id(), None);
    assert_eq!(Query::parse("#3").model_id(), None);
}

/// Fails on rows split per placement rather than per model, the posed / no-sun
/// answers taken from the wrong prop index, instances out of order.
#[test]
fn placements_group_by_model_with_their_flags() {
    let placements = [
        placed(5, 4, None),
        placed(5, 9, None),
        placed(8, 2, Some(1)),
    ];
    let rows = group(&placements, |at| at == 9, |at| at == 2);
    assert_eq!(rows.len(), 2);
    assert_eq!(rows[0].model, 5);
    assert_eq!(
        rows[0]
            .instances
            .iter()
            .map(|p| p.instance)
            .collect::<Vec<_>>(),
        [4, 9]
    );
    assert!(rows[0].posed);
    assert!(rows[0].no_sun.is_empty());
    assert_eq!(rows[1].model, 8);
    assert!(!rows[1].posed);
    assert!(rows[1].no_sun.contains(&2));
}

/// Fails on a model row's click stuck on one instance, or not wrapping past the
/// last, or panicking with no selection.
#[test]
fn a_model_row_cycles_its_instances() {
    let instances = [placed(5, 4, None), placed(5, 9, None), placed(5, 11, None)];
    assert_eq!(next_instance(&instances, None), Some(4));
    assert_eq!(next_instance(&instances, Some(4)), Some(9));
    assert_eq!(next_instance(&instances, Some(11)), Some(4));
    assert_eq!(next_instance(&instances, Some(77)), Some(4));
    assert_eq!(next_instance(&[], Some(4)), None);
}

/// The texts one frame of `window` paints inside their clip, `selected` in
/// the view.
fn frame(ctx: &egui::Context, window: &mut PropsWindow, selected: Option<usize>) -> Vec<String> {
    let mut list = MapList::new();
    list.props_window = true;
    let mut physics = PhysicsHost::default();
    let mut output = ctx.run_ui(egui::RawInput::default(), |ui| {
        window.show(ui, &list, selected, &mut physics);
    });
    output.textures_delta.clear();
    let text = |shape: &egui::epaint::ClippedShape| match &shape.shape {
        egui::Shape::Text(text) if shape.clip_rect.intersects(text.visual_bounding_rect()) => {
            Some(text.galley.text().to_owned())
        }
        _ => None,
    };
    output.shapes.iter().filter_map(text).collect()
}

/// A window on 300 models of two props each, all open.
fn window() -> PropsWindow {
    let placements: Vec<_> = (0..600_u32)
        .map(|n| placed(n.div_euclid(2), n as usize, None))
        .collect();
    PropsWindow {
        shown: Some(Shown {
            map: 1,
            read: None,
            rows: group(&placements, |_| false, |_| false),
            failed: None,
            listed: None,
        }),
        expanded: (0..300).collect(),
        ..PropsWindow::default()
    }
}

/// Fails on every row laid out in every frame; the area narrower once its
/// widest row is out of view; rows of two heights placed as if of one.
#[test]
fn only_the_rows_in_view_are_laid_out_again() {
    let ctx = egui::Context::default();
    let mut width = None;
    let mut widths = Vec::new();
    // In the last two frames the widest row wraps.
    for (all, room) in [
        (true, 300.0),
        (false, 300.0),
        (false, 300.0),
        (true, 60.0),
        (true, 60.0),
    ] {
        let mut drawn = 0;
        let mut output = ctx.run_ui(egui::RawInput::default(), |ui| {
            let area = egui::ScrollArea::vertical().max_height(100.0);
            let place = ui.scope(|ui| {
                ui.set_max_width(room);
                super::rows_in_view(ui, area, 1000, &mut width, |ui, at| {
                    drawn += 1;
                    let text = if at == 999 { "the widest row" } else { "row" };
                    _ = ui.selectable_label(false, text);
                });
            });
            widths.push(place.response.rect.width());
        });
        output.textures_delta.clear();
        assert_eq!(drawn == 1000, all, "{drawn} rows");
        assert!(drawn > 3, "{drawn} rows");
    }
    assert_eq!(widths[0], widths[2]);
}

/// Fails on the props filtered again in every frame; a list that stays when the
/// search or the open models change. The kept rows are cut short by hand, which
/// only a list made anew mends.
#[test]
fn the_rows_are_kept_until_the_search_or_the_open_models_change() {
    let ctx = egui::Context::default();
    let mut window = window();
    let count = |window: &mut PropsWindow, cut: Option<usize>| {
        frame(&ctx, window, None);
        let rows = &mut window.shown.as_mut().unwrap().listed.as_mut().unwrap().rows;
        let count = rows.len();
        rows.truncate(cut.unwrap_or(count));
        count
    };
    assert_eq!(count(&mut window, Some(5)), 900);
    assert_eq!(count(&mut window, None), 5);
    window.expanded.remove(&7);
    assert_eq!(count(&mut window, None), 898);
    window.search = "#9".to_owned();
    assert_eq!(count(&mut window, None), 2);
}

/// Fails on a selection whose row is out of view, and so not laid out, never
/// scrolled to; one not listed forgotten.
#[test]
fn a_selection_out_of_view_is_scrolled_to() {
    let ctx = egui::Context::default();
    ctx.all_styles_mut(|style| style.animation_time = 0.0);
    let mut window = window();
    let mut last = |search: &str, selected, frames: usize| {
        search.clone_into(&mut window.search);
        let texts = (0..frames).map(|_| frame(&ctx, &mut window, selected));
        texts.last().unwrap().join("\n")
    };
    assert!(!last("", None, 2).contains("#500 "));
    last("1", Some(500), 3);
    assert!(last("", Some(500), 90).contains("#500 "));
    // The same rows again, the other end of them.
    assert!(last("", Some(20), 90).contains("#20 "));
    assert_eq!(window.scroll_to, None);
}
