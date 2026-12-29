//! The tip and label sweep: on every census page (every content, the
//! Normal interface size, English and German), every shown frame of every
//! top-level frame is hovered at its centre; a tip it draws with no inked
//! string (an empty tip box) is listed. Every shown push button and check
//! box that draws no inked label and has no shown child (an icon) is listed
//! too. A row the client or GWToolbox also draws that way is [`KNOWN`].
//!
//! Eden-original; no reference-project provenance.

use std::collections::{BTreeMap, BTreeSet};

use eden_client::ui_strings::Language;
use eden_ui::game::widgets::button::Button;
use eden_ui::game::widgets::check_box::CheckBox;
use eden_ui::game::{FrameId, GameInput, Tree, UiScaleLevel, overflow};

use super::GameScene;
use super::overflow::next_scene;
use crate::ui_shot::{script, settle};

/// The languages swept: the shortest and the longest words.
const LANGUAGES: [Language; 2] = [Language(0), Language(3)];

/// [`LANGUAGES`], or the language ids in `EDEN_TIP_LABEL_LANGUAGES`
/// (comma-separated).
fn languages() -> Vec<Language> {
    std::env::var("EDEN_TIP_LABEL_LANGUAGES").map_or_else(
        |_| LANGUAGES.to_vec(),
        |v| {
            v.split(',')
                .filter_map(|s| s.trim().parse().ok())
                .map(Language)
                .collect()
        },
    )
}

/// `kind: window / frame path` rows the client or GWToolbox draws so too.
const KNOWN: [(&str, &str); 0] = [];

/// Per row: the pages it was seen on.
type Found = BTreeMap<String, BTreeSet<String>>;

/// Every shown frame under `top`, `top` included, in tree order.
fn shown_under(tree: &Tree, top: FrameId) -> Vec<FrameId> {
    let mut out = Vec::new();
    let mut stack = vec![top];
    while let Some(id) = stack.pop() {
        if !tree.visible(id) {
            continue;
        }
        out.push(id);
        stack.extend(tree.children(id).iter().rev().copied());
    }
    out
}

/// Whether `id` is not faded out and its whole rect is on the screen and
/// inside every ancestor's (a scroll view's row scrolled away paints
/// nothing).
fn in_view(tree: &Tree, id: FrameId) -> bool {
    let Some(r) = tree
        .abs_rect(id)
        .filter(|_| tree.effective_opacity(id) > 0.0)
    else {
        return false;
    };
    let s = tree.scale().screen;
    let inside = |o: eden_ui::game::Rect| {
        r.x >= o.x - 0.5
            && r.y >= o.y - 0.5
            && r.x + r.w <= o.x + o.w + 0.5
            && r.y + r.h <= o.y + o.h + 0.5
    };
    if !inside(eden_ui::game::Rect::new(0.0, 0.0, s[0], s[1])) {
        return false;
    }
    let mut at = tree.parent(id);
    while let Some(p) = at.filter(|&p| p != tree.root()) {
        if tree.abs_rect(p).is_some_and(|o| !inside(o)) {
            return false;
        }
        at = tree.parent(p);
    }
    true
}

fn note(found: &mut Found, row: String, page: &str) {
    found.entry(row).or_default().insert(page.to_owned());
}

/// One page: the labels, then the tips.
fn sweep(scene: &mut GameScene, found: &mut Found, page: &str) -> Seen {
    let mut seen = Seen::default();
    // A page that hides the UI (a cinematic) draws no frame's text.
    if !scene.tree.ui_shown() || scene.tree.interface_hidden() {
        return seen;
    }
    let tops: Vec<FrameId> = {
        let tree = &scene.tree;
        tree.children(tree.root())
            .iter()
            .copied()
            .filter(|&id| tree.visible(id))
            .collect()
    };
    for top in tops {
        let window = overflow::frame_label(&scene.tree, top);
        let frames = shown_under(&scene.tree, top);
        // Labels: a button or check box with no inked string and no shown
        // child.
        // Each inked string: its frame and its vertical span, device px.
        let inked: Vec<(FrameId, f32, f32)> = scene
            .tree
            .paint_ink_alone(&mut scene.res, top)
            .inks
            .iter()
            .filter(|i| i.visible.w > 0.0 && i.visible.h > 0.0)
            .map(|i| (i.frame, i.visible.y, i.visible.y + i.visible.h))
            .collect();
        // A frame that draws no string at all (its strings not landed, or
        // held back while a cinematic plays) is not judged.
        let judged = if inked.is_empty() {
            &[][..]
        } else {
            &frames[..]
        };
        for &f in judged {
            let kind = if scene.tree.control_mut::<Button>(f).is_some() {
                "button"
            } else if scene.tree.control_mut::<CheckBox>(f).is_some() {
                "check box"
            } else {
                continue;
            };
            let tree = &scene.tree;
            let iconed = tree.children(f).iter().any(|&c| tree.visible(c));
            let Some(r) = tree.abs_rect(f).filter(|r| r.w > 0.0 && r.h > 0.0) else {
                continue;
            };
            // Its own string, or a sibling's on its row (the client's
            // option rows: a bare box and its label beside it).
            let d = tree.scale().to_device(r);
            let parent = tree.parent(f);
            let labelled = inked.iter().any(|&(frame, y0, y1)| {
                frame == f || (tree.parent(frame) == parent && y0 < d.y + d.h && y1 > d.y)
            });
            if !iconed && !labelled && in_view(tree, f) {
                let path = overflow::frame_path(&scene.tree, top, f);
                note(found, format!("no label ({kind}): {window} / {path}"), page);
            }
        }
        // Tips: hover each frame's centre once per hovered frame; the first
        // pass asks for the tips' strings, the second (once they landed)
        // judges.
        for pass in 0..2 {
            if pass == 1 {
                let _ = settle(scene);
            }
            hover_all(
                scene,
                top,
                &frames,
                pass == 1,
                &mut seen,
                found,
                page,
                &window,
            );
        }
        let _ = scene.input(GameInput::PointerMoved([-100.0, -100.0]));
    }
    seen
}

/// One hover pass over `frames` (of `top`); `judge`: record what it finds.
#[allow(clippy::too_many_arguments, reason = "one pass's inputs")]
fn hover_all(
    scene: &mut GameScene,
    top: FrameId,
    frames: &[FrameId],
    judge: bool,
    seen: &mut Seen,
    found: &mut Found,
    page: &str,
    window: &str,
) {
    let k = scene.tree.scale().px_per_unit;
    let mut tried = BTreeSet::new();
    {
        for &f in frames {
            let Some(r) = scene.tree.abs_rect(f).filter(|r| r.w > 0.0 && r.h > 0.0) else {
                continue;
            };
            if !in_view(&scene.tree, f) {
                continue;
            }
            let _ = scene.input(GameInput::PointerMoved([
                (r.x + r.w * 0.5) * k,
                (r.y + r.h * 0.5) * k,
            ]));
            // A frame of another top-level frame over it is swept with that
            // one.
            let Some(hovered) = scene.tree.hovered().filter(|h| frames.contains(h)) else {
                continue;
            };
            if !tried.insert(hovered) {
                continue;
            }
            let ink = scene.tree.paint_ink_alone(&mut scene.res, top);
            if !judge {
                continue;
            }
            seen.hovers = seen.hovers.saturating_add(1);
            seen.tips = seen.tips.saturating_add(ink.tips.len());
            if ink.tips.contains(&0) {
                let path = overflow::frame_path(&scene.tree, top, hovered);
                note(found, format!("empty tip: {window} / {path}"), page);
            }
        }
    }
}

/// How much a sweep looked at (a sweep that hovers nothing proves nothing).
#[derive(Default)]
struct Seen {
    hovers: usize,
    tips: usize,
}

/// No hovered frame draws a tip with no text and no push button or check
/// box draws neither a label nor an icon, on any census page in English or
/// German, but where the client does too ([`KNOWN`]). The list also goes to
/// `%TEMP%/eden-tip-labels.md`. `EDEN_TIP_LABEL_PAGES` (page stems,
/// comma-separated) narrows it; `EDEN_TIP_LABEL_LANGUAGES` picks the
/// languages ([`languages`]).
#[test]
fn no_tip_is_empty_and_every_button_is_labelled() {
    if !super::real_data::present() {
        return;
    }
    let only = std::env::var("EDEN_TIP_LABEL_PAGES").ok();
    let mut found = Found::new();
    let mut seen = Seen::default();
    let mut last = None;
    for (name, build) in super::overflow::CONTENTS {
        let mut scene = next_scene(last.take(), UiScaleLevel::Normal, build);
        for language in languages() {
            scene.set_language(language);
            for (page, stem) in scene.shot_pages().iter().enumerate() {
                if only
                    .as_deref()
                    .is_some_and(|f| !f.split(',').any(|p| stem.contains(p)))
                {
                    continue;
                }
                script(&mut scene, page);
                settle(&mut scene);
                if scene.shot_strings_landed() {
                    settle(&mut scene);
                }
                let s = sweep(
                    &mut scene,
                    &mut found,
                    &format!("{name}/{stem} L{}", language.0),
                );
                seen.hovers += s.hovers;
                seen.tips += s.tips;
            }
        }
        last = Some(scene);
    }
    println!(
        "tip/label sweep: {} hovers, {} tips drawn",
        seen.hovers, seen.tips
    );
    assert!(
        seen.tips > 0,
        "no hover drew a tip: the sweep measured nothing"
    );
    let mut lines = Vec::new();
    let mut wrong = Vec::new();
    for (row, pages) in &found {
        let some: Vec<&str> = pages.iter().take(6).map(String::as_str).collect();
        let line = format!("{row} -- {} pages: {}", pages.len(), some.join(", "));
        if !KNOWN.iter().any(|(k, _)| k == row) {
            wrong.push(line.clone());
        }
        lines.push(line);
    }
    let path = std::env::temp_dir().join("eden-tip-labels.md");
    std::fs::write(&path, lines.join("\n")).expect("write the list");
    println!(
        "tip/label sweep: {} rows in {}",
        lines.len(),
        path.display()
    );
    assert!(
        wrong.is_empty(),
        "empty tips / unlabelled buttons:\n{}",
        wrong.join("\n")
    );
    if only.is_none() {
        let stale: Vec<_> = KNOWN
            .iter()
            .filter(|(k, _)| !found.contains_key(*k))
            .collect();
        assert!(
            stale.is_empty(),
            "KNOWN rows nothing shows any more: {stale:?}"
        );
    }
}
