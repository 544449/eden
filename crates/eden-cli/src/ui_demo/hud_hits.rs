//! The HUD hit sweep: on every world page (desktop, and the mobile pages
//! also at a phone's size) and every map page (compass, mission map,
//! party), every shown top-level frame (the HUD's frames, the toolbox
//! widgets, the windows) is pressed on a 6 px grid where it paints nothing
//! (no triangle with any opacity: a picture's clear texels count as
//! painted); the tree's hit search there must pass it, to the frame under
//! it or the world. A frame the client or GWToolbox also blocks there is
//! listed ([`KNOWN`]).

use std::collections::BTreeMap;

use eden_ui::game::overflow;
use eden_ui::game::{FrameId, GameDraw, UiScaleLevel};

use super::GameScene;
use super::overflow::next_scene;
use crate::ui_shot::{script, settle};

/// The grid's step, device px.
const STEP: usize = 6;

/// A phone held sideways, device px: the mobile pages run at it too.
const PHONE: [u32; 2] = [2340, 1080];

/// The strip along a frame's right and lower edge that may stay unpainted,
/// device px: a box in the tip's skin lies on whole pixels
/// (`tooltip::draw_box`), so it may end up to half a pixel inside its frame.
const EDGE: f32 = 0.5;

/// The frames whose empty area the client (or GWToolbox) also takes
/// (`frame label / the taking frame's kind`, and why).
const KNOWN: [(&str, &str); 10] = [
    // GWToolbox: an unlocked widget's `ImGui` window takes the pointer over
    // its whole rect (it is the move handle, `ToolboxWidget::GetWinFlags`);
    // locked both ways Eden's takes none (`widget_place::set_unlocked`).
    // Party Damage's column takes the mouse only with Ctrl+click printing on.
    ("EdenActiveQuest / eden_active_quest", "an unlocked widget"),
    ("EdenAlcohol / eden_alcohol", "an unlocked widget"),
    ("EdenClock / eden_clock", "an unlocked widget"),
    (
        "EdenTitleTracker / eden_title_tracker",
        "an unlocked widget",
    ),
    ("QolBonds / qol_bonds", "an unlocked widget"),
    // The client's mobile action cluster: the tap gutter takes a near miss of a
    // button, so it goes nowhere.
    ("SkillBar / tap_gutter", "the client's tap gutters"),
    // A monitor row is the client's skill progress control entry, a child
    // frame over the row's whole rect (its tip and its press).
    ("SkillMonitor / skill_monitor", "a row's whole rect"),
    // The colour pick page's bare button: a button takes its rect.
    ("colour_button / colour_button", "a button's rect"),
    // The customize mode's place handles take presses by design.
    ("place_handle / place_handle", "customize mode"),
    // The client's cipher frame answers no hit test of its own, so it
    // takes its whole native rect (around the case and above the strip).
    ("Book / book_cipher", "the cipher frame's rect"),
];

/// Where `draws` paint, on a `STEP` grid over `area` (device px): a cell is
/// painted when its centre is inside a triangle with any opacity, inside
/// the triangle's clip.
fn painted(draws: &[GameDraw], area: [f32; 4]) -> (usize, usize, Vec<bool>) {
    #[allow(
        clippy::cast_possible_truncation,
        clippy::cast_sign_loss,
        reason = "a frame on the screen, device px"
    )]
    let (cols, rows) = (
        (area[2].max(0.0) as usize).div_ceil(STEP),
        (area[3].max(0.0) as usize).div_ceil(STEP),
    );
    let mut on = vec![false; cols.saturating_mul(rows)];
    #[allow(clippy::cast_precision_loss, reason = "a grid on the screen")]
    let centre = |c: usize, r: usize| {
        [
            area[0] + c.saturating_mul(STEP) as f32 + 0.5 * STEP as f32,
            area[1] + r.saturating_mul(STEP) as f32 + 0.5 * STEP as f32,
        ]
    };
    for d in draws {
        let m = &d.mesh;
        for t in m.indices.as_chunks::<3>().0 {
            let v = t.map(|i| m.vertices[i as usize]);
            if v.iter().all(|v| v.color.a() == 0) {
                continue;
            }
            let p = v.map(|v| [v.pos.x, v.pos.y]);
            let lo = [
                p[0][0].min(p[1][0]).min(p[2][0]).max(d.clip.x),
                p[0][1].min(p[1][1]).min(p[2][1]).max(d.clip.y),
            ];
            let hi = [
                p[0][0].max(p[1][0]).max(p[2][0]).min(d.clip.x + d.clip.w),
                p[0][1].max(p[1][1]).max(p[2][1]).min(d.clip.y + d.clip.h),
            ];
            if lo[0] >= hi[0] || lo[1] >= hi[1] {
                continue;
            }
            #[allow(
                clippy::cast_possible_truncation,
                clippy::cast_sign_loss,
                clippy::cast_precision_loss,
                reason = "a grid on the screen"
            )]
            let cell = |x: f32, a: f32| ((x - a) / STEP as f32).max(0.0) as usize;
            let (c0, c1) = (cell(lo[0], area[0]), cell(hi[0], area[0]).saturating_add(1));
            let (r0, r1) = (cell(lo[1], area[1]), cell(hi[1], area[1]).saturating_add(1));
            for r in r0..r1.min(rows) {
                for c in c0..c1.min(cols) {
                    let q = centre(c, r);
                    let in_box = (0..2).all(|a| q[a] >= lo[a] && q[a] <= hi[a]);
                    if in_box
                        && inside(p, q)
                        && let Some(hit) = on.get_mut(grid_index(cols, c, r))
                    {
                        *hit = true;
                    }
                }
            }
        }
    }
    (cols, rows, on)
}

/// Cell `c`, `r`'s index in a grid `cols` wide, row by row.
const fn grid_index(cols: usize, c: usize, r: usize) -> usize {
    r.saturating_mul(cols).saturating_add(c)
}

/// Whether `q` is inside triangle `p` (either winding).
fn inside(p: [[f32; 2]; 3], q: [f32; 2]) -> bool {
    let side =
        |a: [f32; 2], b: [f32; 2]| (b[0] - a[0]) * (q[1] - a[1]) - (b[1] - a[1]) * (q[0] - a[0]);
    let s = [side(p[0], p[1]), side(p[1], p[2]), side(p[2], p[0])];
    s.iter().all(|&x| x >= 0.0) || s.iter().all(|&x| x <= 0.0)
}

/// Per `frame label / taking frame's kind`: the page first seen on, the
/// taking frame's path and rect, a point, and how many points.
type Found = BTreeMap<String, (String, String, [i32; 2], usize)>;

/// One page's offenders: every top-level frame pressed on the grid where
/// it paints nothing; a press its subtree takes there is recorded.
fn sweep(scene: &mut GameScene, found: &mut Found, stem: &str) {
    let tops: Vec<FrameId> = {
        let tree = &scene.tree;
        tree.children(tree.root())
            .iter()
            .copied()
            .filter(|&id| tree.visible(id))
            .collect()
    };
    let screen = {
        let s = scene.tree.scale();
        let d = s.to_device(eden_ui::game::Rect::new(0.0, 0.0, s.screen[0], s.screen[1]));
        [d.w, d.h]
    };
    for id in tops {
        let Some(abs) = scene.tree.abs_rect(id) else {
            continue;
        };
        let d = scene.tree.scale().to_device(abs);
        let area = [d.x, d.y, d.w, d.h];
        let draws = scene.tree.paint_alone(&mut scene.res, id);
        let (cols, rows, on) = painted(&draws, area);
        let label = overflow::frame_label(&scene.tree, id);
        for r in 0..rows {
            for c in 0..cols {
                if on.get(grid_index(cols, c, r)).copied().unwrap_or(true) {
                    continue;
                }
                #[allow(clippy::cast_precision_loss, reason = "a point on the screen")]
                let q = [
                    area[0] + c.saturating_mul(STEP).saturating_add(STEP.div_euclid(2)) as f32,
                    area[1] + r.saturating_mul(STEP).saturating_add(STEP.div_euclid(2)) as f32,
                ];
                // Inside the frame and on the screen (a frame may reach
                // past its edge).
                let on_screen = (0..2).all(|a| q[a] >= 0.0 && q[a] < screen[a]);
                if !on_screen || q[0] >= area[0] + area[2] || q[1] >= area[1] + area[3] {
                    continue;
                }
                #[allow(clippy::cast_possible_truncation, reason = "a point on the screen")]
                let at = q.map(|v| v as i32);
                let path = eden_ui::game::inspect::probe(&scene.tree, at).0;
                if !path.iter().any(|row| row.id == id) {
                    continue;
                }
                if path.last().is_some_and(|row| {
                    let r = row.rect;
                    q[0] >= r.x + r.w - EDGE || q[1] >= r.y + r.h - EDGE
                }) {
                    continue;
                }
                let deep = path.last().map_or(id, |row| row.id);
                let kind = path.last().map_or("", |row| row.kind);
                let e = found.entry(format!("{label} / {kind}")).or_insert_with(|| {
                    let r = path.last().map_or_default(|row| row.rect);
                    (
                        stem.to_owned(),
                        format!(
                            "{} {:.0},{:.0} {:.0}x{:.0}",
                            overflow::frame_path(&scene.tree, id, deep),
                            r.x,
                            r.y,
                            r.w,
                            r.h
                        ),
                        at,
                        0,
                    )
                });
                e.3 = e.3.saturating_add(1);
            }
        }
    }
}

/// A press where a HUD frame paints nothing passes it, on every world page,
/// but where the client blocks it too ([`KNOWN`]).
#[test]
fn a_press_on_a_hud_frames_empty_area_passes_it() {
    if !super::real_data::present() {
        return;
    }
    let mut found = BTreeMap::new();
    let only = std::env::var("EDEN_HUD_HITS_PAGES").ok();
    let world: super::Build = crate::world_ui::WorldUi::build;
    let contents =
        std::iter::once(("world", world)).chain(crate::whole_tests::maps_hud_shot::CENSUS_CONTENTS);
    let mut last = None;
    for (name, build) in contents {
        let mut scene = next_scene(last.take(), UiScaleLevel::Normal, build);
        // The screen, then a phone's (the mobile pages only).
        for device in [None, Some(PHONE)] {
            if let Some(d) = device {
                scene.set_device(d);
            }
            for (page, stem) in scene.shot_pages().iter().enumerate() {
                if only
                    .as_deref()
                    .is_some_and(|f| !f.split(',').any(|p| stem.contains(p)))
                    || (device.is_some() && !stem.starts_with("hud_mobile"))
                {
                    continue;
                }
                script(&mut scene, page);
                settle(&mut scene);
                let at = device.map_or_else(String::new, |d| format!(" {}x{}", d[0], d[1]));
                sweep(&mut scene, &mut found, &format!("{name}/{stem}{at}"));
            }
        }
        last = Some(scene);
    }
    let mut wrong = Vec::new();
    for (label, (stem, deep, at, n)) in &found {
        let line = format!("{label} ({deep}) at {at:?}, {n} points, first on {stem}");
        println!("{line}");
        if !KNOWN.iter().any(|(k, _)| k == label) {
            wrong.push(line);
        }
    }
    assert!(
        wrong.is_empty(),
        "empty HUD areas that take a press:\n{}",
        wrong.join("\n")
    );
    if only.is_none() {
        let stale: Vec<_> = KNOWN
            .iter()
            .filter(|(k, _)| !found.contains_key(*k))
            .collect();
        assert!(
            stale.is_empty(),
            "KNOWN rows nothing takes any more: {stale:?}"
        );
    }
}
