//! The UI tests' shared fixture: the 12-unit face, a desktop tree at the normal scale and
//! synthetic resources. This crate's tests get it through `cfg(test)`, other
//! crates' (eden-cli) through the feature `test-support` (dev-dependencies only).

use std::collections::BTreeMap;
use std::path::{Path, PathBuf};
use std::sync::Arc;

use eden_client::ui_strings::{Landed, StringKey, UiText};

use super::screens::{PregameModel, PregameUi, Screen, char_select};
use super::strings::Strings;
use super::ui_art::RichText;
use super::{
    FaceHeights, GameInput, Notify, Resources, ScaleInputs, Tree, UiGlyph, UiGlyphFace, UiScale,
    UiScaleLevel,
};

/// Made-up forms for the chat window: enough to open it.
pub const CHAT_FORMS: &str = "[GmView]\nDefSize=1000,700\nChat=10,480,540,210,lb,500,90\n\
    [GmChat]\nDefSize=400,300\nBtnStateSwitch=2,260,36,30,lb\nFilters=4,2,392,20,lt\n\
    History=30,4,360,240,lrtb\nLog=4,26,392,220,lrtb\nTabs=40,250,356,46,lrb\n\
    [GmChat-MessageOnly]\nDefSize=400,300\nEditMessage=44,300,350,0,lrb\n";

/// One size step, 12 units high.
#[must_use]
pub fn heights() -> FaceHeights {
    FaceHeights {
        per_step: vec![12],
        base: 12,
    }
}

/// A tree on a `screen`-sized desktop at [`UiScaleLevel::Normal`] with
/// [`heights`].
#[must_use]
pub fn tree(screen: [u32; 2]) -> Tree {
    Tree::new(UiScale::new(
        ScaleInputs::desktop(UiScaleLevel::Normal),
        &heights(),
        screen,
    ))
}

/// The scale at which a frame unit is a device pixel, on a 1280x800 screen.
#[must_use]
pub fn unit_scale() -> UiScale {
    UiScale::new(
        ScaleInputs::desktop(UiScaleLevel::Normal),
        &heights(),
        [1280, 800],
    )
}

/// A tree at [`unit_scale`].
#[must_use]
pub fn unit_tree() -> Tree {
    Tree::new(unit_scale())
}

/// `Resources::synthetic` with [`heights`].
#[must_use]
pub fn resources() -> Resources {
    Resources::synthetic(heights())
}

/// Five size steps, 12 to 26 units high: for what picks another text size.
#[must_use]
pub fn stepped_heights() -> FaceHeights {
    FaceHeights {
        per_step: vec![12, 14, 16, 22, 26],
        base: 12,
    }
}

/// [`resources`] with [`stepped_heights`].
#[must_use]
pub fn stepped_resources() -> Resources {
    Resources::synthetic(stepped_heights())
}

/// [`tree`] with [`stepped_heights`].
#[must_use]
pub fn stepped_tree(screen: [u32; 2]) -> Tree {
    Tree::new(UiScale::new(
        ScaleInputs::desktop(UiScaleLevel::Normal),
        &stepped_heights(),
        screen,
    ))
}

/// The pre-game screens on `start` over a `size`-sized stepped tree and its
/// resources.
#[must_use]
pub fn pregame_ui(
    size: [u32; 2],
    start: Screen,
    model: &PregameModel,
) -> (Tree, Resources, PregameUi) {
    let mut tree = stepped_tree(size);
    let mut res = stepped_resources();
    let ui = PregameUi::new(
        &mut tree,
        &mut res,
        None,
        start,
        model,
        char_select::guard_unavailable,
    );
    (tree, res, ui)
}

/// Every printable ASCII glyph advances 5 (plus spacing 1) in a 12-high
/// cell, for faces `0..8` of language 0, size step 0.
pub fn insert_ascii_faces(res: &mut Resources) {
    insert_ascii_faces_at(res, 0, 12);
}

/// [`insert_ascii_faces`] for size step `step`, in a cell `cell` high (the
/// glyphs 4 less). A tree at Small asks for step -1.
pub fn insert_ascii_faces_at(res: &mut Resources, step: i32, cell: u16) {
    insert_ascii_faces_and(res, step, cell, &[]);
}

/// [`insert_ascii_faces_at`] with a glyph of the same shape for each of
/// `more` too.
pub fn insert_ascii_faces_and(res: &mut Resources, step: i32, cell: u16, more: &[char]) {
    let h = cell.saturating_sub(4);
    let mut glyphs = BTreeMap::new();
    for ch in ('!'..='~').chain(more.iter().copied()) {
        let g = UiGlyph {
            atlas: [0, 0, 5, h],
            bearing_y: 2,
            advance: 5,
            kern_left: [0; 4],
            kern_width: [5; 4],
            kerned: false,
        };
        glyphs.insert(ch, g);
    }
    let face = Arc::new(UiGlyphFace {
        language: 0,
        size_step: step.max(0).unsigned_abs(),
        face: 0,
        extra_scale: 1.0,
        cell_height: cell,
        letter_spacing: 1,
        space_gap: 3,
        atlas_size: [8, u32::from(h)],
        coverage: Arc::from(vec![255_u8; usize::from(h).saturating_mul(8)]),
        glyphs,
    });
    for f in 0..8 {
        res.insert_face(0, step, f, Arc::clone(&face));
    }
}

/// Lands `text` for `key` under the store's epoch.
pub fn land(strings: &mut Strings, key: StringKey, text: RichText) {
    let epoch = strings.epoch();
    strings.land(Landed {
        key,
        epoch,
        result: Ok(Arc::new(UiText::from_rich(text))),
    });
}

/// Every `.rs` file under `dir` with its text, `target` and `fuzz` apart, for
/// the tests that read the sources.
///
/// # Panics
///
/// When a directory cannot be read.
#[allow(clippy::expect_used, reason = "test support")]
pub fn walk_sources(dir: &Path, out: &mut Vec<(PathBuf, String)>) {
    for entry in std::fs::read_dir(dir).expect("readable").flatten() {
        let path = entry.path();
        if path.is_dir() {
            if !path.ends_with("target") && !path.ends_with("fuzz") {
                walk_sources(&path, out);
            }
        } else if path.extension().is_some_and(|e| e == "rs") {
            let text = std::fs::read_to_string(&path).unwrap_or_default();
            out.push((path, text));
        }
    }
}

/// Makes a retail test's skip a failure when set to `1`.
const REQUIRE_ENV: &str = "EDEN_REQUIRE_GAME_DAT";

/// Announces a retail test's skip, or turns it into a failure under
/// `EDEN_REQUIRE_GAME_DAT=1`.
///
/// # Panics
///
/// When `EDEN_REQUIRE_GAME_DAT=1`.
#[allow(clippy::print_stdout, reason = "test support")]
pub fn announce_skip(reason: &str) {
    let required = std::env::var_os(REQUIRE_ENV).is_some_and(|value| value == "1");
    assert!(
        !required,
        "{REQUIRE_ENV}=1 but the archive is unusable: {reason}"
    );
    println!("SKIPPED -- NOT A PASS: {reason}");
}

/// The primary button goes down and up at `at` (device pixels): what the
/// controls notified.
pub fn click(t: &mut Tree, at: [f32; 2]) -> Vec<Notify> {
    let button = |pressed| GameInput::PointerButton {
        pos: at,
        primary: true,
        pressed,
    };
    let mut out = t.input(button(true));
    out.extend(t.input(button(false)));
    out
}

/// The pointer presses at `from` (device pixels), moves to `to` and lets go.
pub fn drag(t: &mut Tree, from: [f32; 2], to: [f32; 2]) {
    let button = |pos, pressed| GameInput::PointerButton {
        pos,
        primary: true,
        pressed,
    };
    t.input(GameInput::PointerMoved(from));
    t.input(button(from, true));
    t.input(GameInput::PointerMoved(to));
    t.input(button(to, false));
}

/// A finger comes down at `from` (device pixels), goes by `[dx, dy]` in ten
/// moves of a 60th of a second and lifts, on a tree that takes presses as a
/// finger's: what the controls notified. A view follows from the move that
/// reaches 10 pixels on.
pub fn swipe(t: &mut Tree, from: [f32; 2], by: [f32; 2]) -> Vec<Notify> {
    const FRAME: f32 = 1.0 / 60.0;
    t.set_touch_slop(Some(10.0));
    let button = |pos, pressed| GameInput::PointerButton {
        pos,
        primary: true,
        pressed,
    };
    let mut out = t.input(button(from, true));
    out.extend(t.advance(FRAME));
    let mut at = from;
    for _ in 0..10 {
        at = [at[0] + by[0] / 10.0, at[1] + by[1] / 10.0];
        out.extend(t.input(GameInput::PointerMoved(at)));
        out.extend(t.advance(FRAME));
    }
    out.extend(t.input(button(at, false)));
    out
}
