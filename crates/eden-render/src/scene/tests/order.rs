//! The sorted lists and what makes them anew.

use super::super::Scene;
use super::super::types::{ScenePose, Subject};
use super::{frame_pixels, load_quad, quad_at, quad_scene};

/// Pixels with red over blue by more than 40 levels, and the reverse.
fn red_blue(pixels: &[u8]) -> (usize, usize) {
    let red = pixels
        .as_chunks::<4>()
        .0
        .iter()
        .filter(|p| i32::from(p[0]) > i32::from(p[2]) + 40)
        .count();
    let blue = pixels
        .as_chunks::<4>()
        .0
        .iter()
        .filter(|p| i32::from(p[2]) > i32::from(p[0]) + 40)
        .count();
    (red, blue)
}

pub(super) const RED: [f32; 3] = [0.9, 0.5, 0.1];

pub(super) const BLUE: [f32; 3] = [0.1, 0.5, 0.9];

/// South of the quads, level with their middle.
pub(super) const QUAD_EYE: [f32; 3] = [0.0, -1_500.0, -40.0];

/// **`SortedGroups` is kept for a still camera and rebuilt when the camera
/// or the fade-in opacity changes, while the draw re-reads the part each
/// record** (`record.rs` `SortedGroups` doc). Reuse is seen by editing an instance's box behind the
/// mutators' back: the same camera keeps the old list; a moved eye builds a
/// new one. A colour changed with the list kept draws in the new colour.
#[test]
fn sorted_groups_are_kept_for_a_still_camera_and_the_draw_reads_the_part_live() {
    let Some((target, mut scene)) = quad_scene("sorted groups reuse") else {
        return;
    };
    let extent = [320, 240];
    let part = load_quad(&mut scene, Subject::Props, (-200.0, 0.0), RED);
    for x in [0.0, 200.0] {
        let (transform, (min, max)) = quad_at(x, 0.0);
        assert!(scene.add_instance(part, transform, min, max));
    }
    assert!(scene.set_fade_in(part, true));
    scene.set_pose(Some(ScenePose {
        eye: QUAD_EYE,
        target: [0.0, 0.0, -40.0],
    }));
    let first = frame_pixels(&target, &mut scene, extent);
    let (red, blue) = red_blue(&first);
    assert!(
        red > 1000 && blue == 0,
        "three red quads: {red} red, {blue} blue"
    );
    let kept = format!("{:?}", scene.sorted);
    assert!(scene.sorted.is_some(), "the record keeps its lists");

    // Behind the mutators' back: the still camera reuses the kept list.
    let away = quad_at(1.0e5, 0.0);
    scene.parts[0].instances[0].bounds = away.1;
    scene.parts[0].instances[0].transform = away.0;
    // The ground cells are the placements' too: every mutator drops them
    // (a kept cell passes its members whole, `scene::cells`).
    let _ = scene.parts[0].cells.take();
    let _ = frame_pixels(&target, &mut scene, extent);
    assert_eq!(
        format!("{:?}", scene.sorted),
        kept,
        "same camera: not rebuilt"
    );

    // The part is read live: a new colour draws with the list kept.
    scene.parts[0].appearance.base_colour = BLUE;
    let recoloured = frame_pixels(&target, &mut scene, extent);
    assert_eq!(format!("{:?}", scene.sorted), kept, "still not rebuilt");
    let (red, blue) = red_blue(&recoloured);
    assert!(
        red == 0 && blue > 1000,
        "the kept group draws the part's current colour: {red} red, {blue} blue"
    );

    // The fade-in opacity is in the key.
    scene.set_fade_in_opacity(0.5);
    let _ = frame_pixels(&target, &mut scene, extent);
    let faded = format!("{:?}", scene.sorted);
    assert_ne!(faded, kept, "a new fade-in opacity rebuilds");
    assert!(faded.contains("opacity: 0.5"), "{faded}");

    // A moved eye rebuilds, and the instance moved away is gone from it.
    scene.set_fade_in_opacity(1.0);
    scene.set_pose(Some(ScenePose {
        eye: [10.0, -1_500.0, -40.0],
        target: [10.0, 0.0, -40.0],
    }));
    let _ = frame_pixels(&target, &mut scene, extent);
    let moved = format!("{:?}", scene.sorted);
    assert_ne!(moved, kept, "a moved eye rebuilds");
    assert!(
        !moved.contains("100000"),
        "the far instance is culled: {moved}"
    );
}

/// **Every placement change drops the kept lists and moves
/// `placement_serial`** — `load`, `load_instance`, `add_instance`,
/// `set_hidden`, `set_keep_radius`, `set_keep_fade`, `set_fade_in`,
/// `set_posed` (instanced), `set_palette` (rigid -> posed), `set_casts_shadow`,
/// `clear_subject` (`SortedGroups` doc, `Scene::placement_serial` doc: "a part
/// turning posed or rigid") — and a posed -> posed `set_posed` of a part
/// WITHOUT instances moves neither. After `clear_subject` of the subject
/// loaded FIRST, the remaining instanced part (its index moved down) draws.
#[test]
fn every_placement_change_drops_the_sorted_groups_and_clear_subject_keeps_at_right() {
    let Some((target, mut scene)) = quad_scene("sorted groups invalidation") else {
        return;
    };
    let extent = [320, 240];
    let gone = load_quad(&mut scene, Subject::Character, (-200.0, 0.0), RED);
    let (transform, (min, max)) = quad_at(-300.0, 0.0);
    assert!(scene.add_instance(gone, transform, min, max));
    let part = load_quad(&mut scene, Subject::Props, (100.0, 0.0), BLUE);
    let (transform, (min, max)) = quad_at(250.0, 0.0);
    assert!(scene.add_instance(part, transform, min, max));
    let rigid = load_quad(&mut scene, Subject::Props, (0.0, 400.0), BLUE);
    scene.set_pose(Some(ScenePose {
        eye: QUAD_EYE,
        target: [0.0, 0.0, -40.0],
    }));
    let lift: super::super::PaletteMatrix = [
        [1.0, 0.0, 0.0, 0.0],
        [0.0, 1.0, 0.0, 0.0],
        [0.0, 0.0, 1.0, -5.0],
    ];
    let (t, (lo, hi)) = quad_at(400.0, 0.0);
    #[allow(clippy::type_complexity, reason = "a table of named mutators")]
    let changes: [(&str, Box<dyn Fn(&mut Scene)>); 10] = [
        (
            "add_instance",
            Box::new(move |s| assert!(s.add_instance(part, t, lo, hi))),
        ),
        (
            "set_hidden",
            // A change, and back (an unchanged flag moves
            // nothing, `an_unchanged_flag_keeps_the_kept_lists`).
            Box::new(move |s| assert!(s.set_hidden(part, true) && s.set_hidden(part, false))),
        ),
        (
            "set_keep_radius",
            Box::new(move |s| assert!(s.set_keep_radius(part, Some(1.0e6)))),
        ),
        (
            "set_keep_fade",
            Box::new(move |s| assert!(s.set_keep_fade(part, Some(10.0)))),
        ),
        (
            "set_fade_in",
            Box::new(move |s| assert!(s.set_fade_in(part, false))),
        ),
        (
            "set_posed",
            Box::new(move |s| {
                let (_, (min, max)) = quad_at(100.0, 0.0);
                assert!(s.set_posed(part, &[lift], min, max));
            }),
        ),
        (
            "set_palette",
            Box::new(move |s| assert!(s.set_palette(rigid, Some(&[lift])))),
        ),
        (
            "set_casts_shadow",
            Box::new(move |s| assert!(s.set_casts_shadow(part, false))),
        ),
        (
            "load_instance",
            Box::new(move |s| assert!(s.load_instance(rigid, t, lo, hi).is_some())),
        ),
        (
            "load",
            Box::new(|s| {
                let _ = load_quad(s, Subject::Props, (0.0, 800.0), BLUE);
            }),
        ),
    ];
    for (name, change) in &changes {
        let _ = frame_pixels(&target, &mut scene, extent);
        assert!(scene.sorted.is_some(), "{name}: the record keeps its lists");
        let serial = scene.placement_serial();
        change(&mut scene);
        assert!(scene.sorted.is_none(), "{name} drops the kept lists");
        assert_ne!(scene.placement_serial(), serial, "{name} moves the serial");
    }

    // Posed -> posed, no instances: neither.
    let _ = frame_pixels(&target, &mut scene, extent);
    let serial = scene.placement_serial();
    let (_, (min, max)) = quad_at(0.0, 400.0);
    assert!(scene.set_posed(rigid, &[lift], min, max));
    assert!(
        scene.sorted.is_some(),
        "a posed part without instances moved: the lists are kept"
    );
    assert_eq!(scene.placement_serial(), serial);

    // `clear_subject` of the first-loaded subject: dropped, and the shifted
    // instanced part still draws (blue), the cleared one does not (red).
    let before = frame_pixels(&target, &mut scene, extent);
    assert!(red_blue(&before).0 > 1000, "the red part draws before");
    let serial = scene.placement_serial();
    scene.clear_subject(Subject::Character);
    assert!(scene.sorted.is_none(), "clear_subject drops the kept lists");
    assert_ne!(scene.placement_serial(), serial);
    let after = frame_pixels(&target, &mut scene, extent);
    let (red, blue) = red_blue(&after);
    assert_eq!(red, 0, "the cleared part is gone");
    assert!(blue > 1000, "the remaining instanced part draws: {blue}");
}

/// **an unchanged `set_hidden` / `set_prop_fade` keeps the kept lists and the
/// serial** (the agents re-set both every frame); a real change still drops
/// them. Fails on: Either setter moving the serial on an unchanged value.
#[test]
fn an_unchanged_flag_keeps_the_kept_lists() {
    let Some((target, mut scene)) = quad_scene("unchanged flags") else {
        return;
    };
    let extent = [320, 240];
    let part = load_quad(&mut scene, Subject::Props, (100.0, 0.0), BLUE);
    let (transform, (min, max)) = quad_at(250.0, 0.0);
    assert!(scene.add_instance(part, transform, min, max));
    scene.set_pose(Some(ScenePose {
        eye: QUAD_EYE,
        target: [0.0, 0.0, -40.0],
    }));
    assert!(scene.set_prop_fade(part, Some(10.0)));
    let _ = frame_pixels(&target, &mut scene, extent);
    let serial = scene.placement_serial();
    assert!(scene.set_hidden(part, false));
    assert!(scene.set_prop_fade(part, Some(10.0)));
    assert!(scene.sorted.is_some(), "unchanged: the lists are kept");
    assert_eq!(scene.placement_serial(), serial);
    assert!(scene.set_prop_fade(part, Some(20.0)));
    assert!(scene.sorted.is_none(), "a new band drops them");
    assert_ne!(scene.placement_serial(), serial);
}

/// **A caller's splice merged among the translated ones keeps its untracked
/// recording**, so a frame with a phase records the shore's ribbons untracked.
/// Fails on: `merge` wrapping the tracked recording alone.
#[test]
fn a_merged_splice_keeps_its_untracked_recording() {
    use crate::world_order::Splice;
    let band = |n| crate::mesh::DrawBand::new(n).expect("a band");
    let mut splices = vec![
        Splice::new(band(6), |_| Ok(())).with_untracked(|_, _| Ok(())),
        Splice::new(band(5), |_| Ok(())),
    ];
    let merged = super::super::dx9s::merge(Vec::new(), &mut splices);
    let kept: Vec<bool> = merged.iter().map(Splice::has_untracked).collect();
    assert_eq!(kept, [false, true]);
}

/// Translated parts share a place inside a band only where nothing they
/// overlap is drawn between; one with no draw opens no place, one after the
/// band stays there.
#[test]
fn translated_parts_share_a_place_only_past_what_they_do_not_overlap() {
    let at = |x: f32| [x, 0.0, x + 1.0, 1.0];
    // The band's draws by rank; the one of rank 6 lies over `at(4.0)`.
    let drawn_at = |rank: u32| at(if rank == 6 { 4.0 } else { 9.0 });
    let clear = |mut between: std::ops::Range<u32>, print: [f32; 4]| {
        between.all(|rank| !super::super::record::overlaps(print, drawn_at(rank)))
    };
    let prints = [0.0, 1.0, 4.0, 2.0, 3.0, 5.0].map(at);
    let mut places = [Some(5), Some(6), Some(7), Some(8), None, Some(3)];
    super::super::dx9s::share(&mut places, (&prints, &|i| i != 5), &clear);
    assert_eq!(
        places,
        [Some(5), Some(5), Some(7), Some(7), None, Some(3)],
        "the third part stays after the draw it overlaps"
    );
}
