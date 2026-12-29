//! The overflow census over every shot page. A window does not clip, as the
//! client's does not (its content is laid out to fit), so an overflow is one
//! window's layout defect. This walks every page the headless shot builds
//! (`crate::ui_shot`: the demo dialog, the world's HUD windows and dialogs, the
//! pregame screens) in English, German (long words) and Japanese (wide glyphs),
//! at each resizable window's default, narrow (minimum width) and minimum size,
//! and runs `eden_ui::game::overflow::census` on the tree. A finding not on
//! [`KNOWN`] fails; so does a [`KNOWN`] entry nothing matches any more (a fixed
//! window leaves the list).
//!
//! The table goes to `%TEMP%/eden-overflow-census.md`; the `#[ignore]`d
//! [`overflow_shots`] renders the worst cases (GPU) to
//! `%TEMP%/eden-overflow-shots/`. Over the real archive and the game executable
//! (`super::real_data`): the fonts, the strings and the text styles are the
//! client's.
//!
//! Not covered: the map windows' own shot contents (`whole_tests::maps_hud_shot`), UI
//! scale levels other than Normal.

use std::collections::{BTreeMap, BTreeSet};
use std::fmt::Write as _;
use std::path::Path;

use eden_client::ui_strings::Language;
use eden_ui::game::inspect::grip_rects;
use eden_ui::game::overflow::{self, Overflow, TextInk};
use eden_ui::game::text::{LAYOUTS, LinePlacement};
use eden_ui::game::{DeviceRect, FrameId, GameInput, LayoutFile, Tree, UiScaleLevel};

use super::{Build, DEMO_SIZE, DemoContent, GameScene};
use crate::epaint_adapter::UiFrame;
use crate::ui_shot::{script, settle};

/// English, German (the longest words) and Japanese (wide glyphs).
const LANGUAGES: [Language; 3] = [Language(0), Language(3), Language(8)];
/// English and German: the other levels' languages (the shortest and the
/// longest words; Japanese is Normal's).
const LEVEL_LANGUAGES: [Language; 2] = [Language(0), Language(3)];

/// The UI scale levels and the languages each runs in: Normal in all three,
/// the smallest and the largest level in English and German.
const PASSES: [(UiScaleLevel, &[Language]); 3] = [
    (UiScaleLevel::Normal, &LANGUAGES),
    (UiScaleLevel::Small, &LEVEL_LANGUAGES),
    (UiScaleLevel::Level4, &LEVEL_LANGUAGES),
];

/// The census's contents, by the name the table shows.
pub(super) const CONTENTS: [(&str, Build); 7] = [
    ("demo", DemoContent::build),
    ("world", crate::world_ui::WorldUi::build),
    ("pregame", crate::ui_pregame::PregameContent::build),
    // The map windows (`crate::whole_tests::maps_hud_shot`).
    crate::whole_tests::maps_hud_shot::CENSUS_CONTENTS[0],
    crate::whole_tests::maps_hud_shot::CENSUS_CONTENTS[1],
    crate::whole_tests::maps_hud_shot::CENSUS_CONTENTS[2],
    crate::whole_tests::maps_hud_shot::CENSUS_CONTENTS[3],
];

/// A drag far enough to reach any window's minimum (device px; the tree
/// clamps the pointer to the screen and the rect to the minimum).
const FAR: f32 = 4000.0;

/// How many of the worst cases [`overflow_shots`] renders.
const SHOTS: usize = 10;

/// A known overflow: every finding in window `window` whose frame path
/// starts with `frame` (`""`: any), on the pages `page` names. It shrinks as
/// windows are fixed.
pub(crate) struct Known {
    /// The window's label (`overflow::frame_label`).
    pub(crate) window: &'static str,
    /// The frame path's start below the window (`overflow::frame_path`).
    pub(crate) frame: &'static str,
    /// The start of the only pages' stems it may show on (`""`: any).
    pub(crate) page: &'static str,
    /// What overflows and why it stays.
    pub(crate) reason: &'static str,
    /// Whose layout it is: `"client"` or `"eden"`.
    pub(crate) layout_from: &'static str,
}

impl Known {
    /// Whether the row of `window` and `frame`, seen on the pages `stems`, is
    /// this one: on any other page it is a new overflow.
    fn matches(&self, window: &str, frame: &str, stems: &BTreeSet<&'static str>) -> bool {
        self.window == window
            && frame.starts_with(self.frame)
            && stems.iter().all(|stem| stem.starts_with(self.page))
    }
}

/// The known overflows. See [`Known`].
pub(crate) const KNOWN: &[Known] = &[
    Known {
        window: "Quest",
        frame: "window#1",
        page: "",
        reason: "The abandon confirm keeps the message dialog's size and may pass the edge of \
                 the smaller quest log. It is a popup, and its buttons stay usable.",
        layout_from: "client",
    },
    Known {
        window: "Quest",
        frame: "label#5",
        page: "",
        reason: "A German label at the minimum width is one unwrapped line wider than the \
                 window. The client's layout does the same, and nothing is cut off.",
        layout_from: "client",
    },
    Known {
        window: "Armory",
        // The appearance column sits in its scroll view.
        frame: "scroll_view/height_slider",
        page: "",
        reason: "The Body Scale label is drawn over the slider's area, outside the slider's own \
                 hit strip. It is only a label, and it stays readable.",
        layout_from: "eden",
    },
    Known {
        window: "screen",
        frame: "CharCreateScreen/",
        page: "",
        reason: "The item colour groups and the body scale keep their form sizes, the colour \
                 headers sit above their slots, and a collapsed pick can end past the screen. \
                 This is the client's layout.",
        layout_from: "client",
    },
    Known {
        window: "DeckBuilder",
        frame: "",
        page: "skills_",
        reason: "German group headers and labels pass the client area at the minimum width. \
                 They are centred, wrapped and never ellipsised, as in the client.",
        layout_from: "client",
    },
    Known {
        window: "InvAuxiliary",
        frame: "AcceptAll",
        page: "hud_unclaimed",
        reason: "Accept All is placed 2 units past the right edge at every size. The client's \
                 form puts it there, and the whole button stays clickable.",
        layout_from: "client",
    },
    Known {
        window: "SkillMonitor",
        frame: "skill_monitor",
        page: "",
        reason: "An instant skill's row stands half a row right of and below the monitor's \
                 rect, each row being as large as that rect. The monitor does not clip, so the \
                 row shows in full.",
        layout_from: "client",
    },
    Known {
        window: "TaskTracker",
        frame: "",
        page: "",
        reason: "The tracker has a fixed size, and a text of more lines grows up out of it. \
                 Nothing clips it, so the whole text stays readable.",
        layout_from: "client",
    },
    Known {
        window: "ObserveSelect",
        frame: "",
        page: "",
        reason: "A German game card text passes the narrowed window. It is drawn whole, with no \
                 ellipsis, as in the client.",
        layout_from: "client",
    },
    Known {
        window: "WorldMap",
        frame: "GmMapInfo",
        page: "",
        reason: "At the largest interface size on a small screen the port list panel is wider \
                 than the screen. The client's layout neither clamps nor shrinks the info \
                 panel.",
        layout_from: "client",
    },
    Known {
        window: "GmMapInfo-UsingPortList",
        frame: "GapPorts",
        page: "",
        reason: "A gap inside the same oversized panel reaches past it at the largest interface \
                 size. A gap draws only spacing, so nothing visible is lost.",
        layout_from: "eden",
    },
    Known {
        window: "Options",
        frame: "ResizeFromEdges",
        page: "",
        reason: "In the demo scene the last check box passes the window at its minimum. The \
                 demo scene is a test page, not a game window.",
        layout_from: "eden",
    },
    Known {
        window: "GameUiDemo",
        frame: "Tab0",
        page: "",
        reason: "In the demo scene the German tab label is wider than its tab. The demo scene \
                 is a test page, not a game window.",
        layout_from: "eden",
    },
    Known {
        window: "Chat",
        frame: "",
        page: "",
        reason: "Dragging the HUD place handle can make the chat taller than the screen, since \
                 the chat has no maximum size, and a German filter label wraps. The user can \
                 drag it back.",
        layout_from: "eden",
    },
    Known {
        window: "Party",
        frame: "label",
        page: "hud_mobile",
        reason: "On mobile at the largest interface size the party list is narrower than on the \
                 desktop, and the hard mode label is one unwrapped line. It stays readable.",
        layout_from: "client",
    },
    Known {
        window: "Party",
        frame: "gap",
        page: "",
        reason: "The rule over the received invitations reaches past its frame to the window's \
                 edges. It is a decorative line.",
        layout_from: "client",
    },
    Known {
        window: "InvAccount",
        frame: "",
        page: "",
        reason: "The page control is centred without a clamp and passes each side by 8 units. \
                 It stays visible and usable.",
        layout_from: "client",
    },
    Known {
        window: "PetCommanderPlayer",
        frame: "effect_list",
        page: "",
        reason: "The pet commander's effects row sits outside the window, above it. It is \
                 placed there on purpose.",
        layout_from: "client",
    },
    Known {
        window: "PetCommanderPlayer",
        frame: "SkillUpkeep",
        page: "",
        reason: "The pet commander's upkeep row sits outside the window, above it. It is placed \
                 there on purpose.",
        layout_from: "client",
    },
    Known {
        window: "AgentCommander0",
        frame: "effect_list",
        page: "",
        reason: "The hero commander's effects row sits outside the window, above it. It is \
                 placed there on purpose.",
        layout_from: "client",
    },
    Known {
        window: "AgentCommander0",
        frame: "SkillUpkeep",
        page: "",
        reason: "The hero commander's upkeep row sits outside the window, above it. It is \
                 placed there on purpose.",
        layout_from: "client",
    },
    Known {
        window: "Inventory",
        frame: "Bags/Trash",
        page: "",
        reason: "The trash sits 4 units past the width of the bags form, and the window does \
                 not widen for it. It stays visible and clickable.",
        layout_from: "client",
    },
    Known {
        window: "screen",
        frame: "login-frame/account_create",
        page: "",
        reason: "At the largest interface size on a small screen the account creation page is \
                 wider than the screen. The page keeps its design size, as in the client.",
        layout_from: "client",
    },
    Known {
        window: "screen",
        frame: "CharSelectScreen/edit_account",
        page: "pregame_edit_account",
        reason: "At the largest interface size on a small screen the Edit Account pages are \
                 larger than the screen. They keep their design size, as in the client.",
        layout_from: "client",
    },
    Known {
        window: "Login",
        frame: "UrlSupport",
        page: "pregame_login_mobile",
        reason: "The Support link ends 4 units below the login dialog at every size. It stays \
                 visible and clickable.",
        layout_from: "client",
    },
    Known {
        window: "Inventory",
        frame: "Equipment/IdentifyAll",
        // Seen on the mobile inventory and bags pages.
        page: "mobile_menu_",
        reason: "On mobile at the largest interface size German \"Alle identifizieren\" wraps \
                 to two lines, taller than its button. Nothing clips the label.",
        layout_from: "client",
    },
    Known {
        window: "Vendor",
        frame: "button",
        page: "mobile_",
        reason: "The mobile vendor forms put their bottom buttons 10 to 15 units below the page \
                 at every size, as in the client. The buttons stay clickable.",
        layout_from: "client",
    },
    Known {
        window: "EdenMainWindow",
        frame: "main_menu_collapse",
        page: "",
        reason: "The collapse button sits in the title bar beside the close button, above the \
                 client area that this check measures.",
        layout_from: "eden",
    },
];

/// The size a finding was seen at.
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord)]
enum Size {
    Default,
    /// Half again each resizable way, by the grip (it stops at
    /// the screen's edge, `KEEP_WINDOWS_IN_VIEW`).
    Grown,
    Narrow,
    Min,
}

impl Size {
    const fn label(self) -> &'static str {
        match self {
            Self::Default => "default",
            Self::Grown => "grown",
            Self::Narrow => "narrow",
            Self::Min => "min",
        }
    }
}

/// Where the census stood: enough to reach the same tree again.
#[derive(Clone, Debug, PartialEq, Eq)]
struct State {
    /// Index into [`CONTENTS`].
    content: usize,
    level: UiScaleLevel,
    page: usize,
    language: Language,
    size: Size,
    /// The window resized (its label), for a size other than the default.
    resized: Option<String>,
}

impl State {
    /// The content's name.
    fn content_name(&self) -> &'static str {
        CONTENTS[self.content].0
    }
}

/// One table row: the worst case of a (window, frame, kind) over every page,
/// size and language, and how often it was seen.
#[derive(Debug)]
struct Row {
    px: f32,
    /// The worst case's overflowing rect and what it should fit.
    inner: DeviceRect,
    outer: DeviceRect,
    /// The worst case's page stem.
    stem: &'static str,
    /// Every page it was seen on.
    stems: BTreeSet<&'static str>,
    state: State,
    seen: usize,
}

/// (window, frame path, kind) → the worst row.
type Table = BTreeMap<(String, String, &'static str), Row>;

/// Every top-level frame that is shown and resizes.
fn resizable_windows(scene: &GameScene) -> Vec<FrameId> {
    let tree = scene.tree();
    let root = tree.root();
    tree.children(root)
        .iter()
        .copied()
        .filter(|&id| tree.visible(id) && tree.resizable(id).iter().any(|&r| r))
        .collect()
}

/// Drags window `id`'s corner grip by `d` device px, as the pointer would.
/// `false` when the grip is not there or the drag did not move it.
fn drag_grip(scene: &mut GameScene, id: FrameId, d: [f32; 2]) -> bool {
    // On top, as a click on it would put it: no other window covers the grip.
    scene.tree.raise_top_level(id);
    let tree = scene.tree();
    let Some(grip) = grip_rects(tree, id).first().copied() else {
        return false;
    };
    let before = tree.rect(id);
    let at = [grip.x + grip.w / 2.0, grip.y + grip.h / 2.0];
    let to = [at[0] + d[0], at[1] + d[1]];
    scene.input(GameInput::PointerMoved(at));
    scene.input(GameInput::PointerButton {
        pos: at,
        primary: true,
        pressed: true,
    });
    scene.input(GameInput::PointerMoved(to));
    scene.input(GameInput::PointerButton {
        pos: to,
        primary: true,
        pressed: false,
    });
    scene.input(GameInput::PointerLeft);
    hosts_frame(scene);
    scene.tree().rect(id) != before
}

/// The frames after a resize as the game runs them: the world's per-frame
/// hosts first (`map_view` → `WorldUi::hud_frame`, which a shot page has no
/// frame for; its shot half, `WorldUi::shot_names`, re-syncs the Hero
/// window's Titles page as `titles.frame` does) between UI frames: both run
/// every frame in the game, so the second pass sees the first's sizes.
fn hosts_frame(scene: &mut GameScene) {
    settle(scene);
    scene.with_content_strings(
        |content: &mut crate::world_ui::WorldUi, tree, res, service| {
            content.shot_names(tree, res, service);
        },
    );
    settle(scene);
}

/// The innermost frame under window `id`'s corner grip, and whether the
/// press there is the window's grip: why a drag did or did not resize it.
fn grip_owner(scene: &GameScene, id: FrameId) -> String {
    let tree = scene.tree();
    let Some(grip) = grip_rects(tree, id).first().copied() else {
        return "no grip".to_owned();
    };
    #[allow(clippy::cast_possible_truncation, reason = "a pixel inside the screen")]
    let at = [
        (grip.x + grip.w / 2.0) as i32,
        (grip.y + grip.h / 2.0) as i32,
    ];
    let rows = eden_ui::game::inspect::probe(tree, at).0;
    rows.last().map_or_else(
        || "nothing".to_owned(),
        |r| overflow::frame_label(tree, r.id),
    )
}

/// How window `id` reached a size.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Reached {
    /// By its grip.
    Grip,
    /// Its grip did not move it, but its rect set to the size held (a drop
    /// at that size, `Tree::set_window_rect`).
    Set,
    /// Neither: the window sizes itself (its layout puts the rect back), or
    /// it is at that size already.
    No,
}

/// Window `id` to `size` (narrow: the minimum width; min: the minimum):
/// by its grip, else by setting its rect to the size its grip stops at.
fn resize(scene: &mut GameScene, id: FrameId, size: Size) -> Reached {
    let [x, y] = scene.tree().resizable(id);
    let d = match size {
        Size::Default => return Reached::Grip,
        Size::Grown => {
            let r = scene.tree().rect(id).unwrap_or_default();
            [
                if x { r.w * 0.5 } else { 0.0 },
                if y { r.h * 0.5 } else { 0.0 },
            ]
        }
        Size::Narrow if !x => return Reached::No,
        Size::Narrow => [-FAR, 0.0],
        Size::Min => [if x { -FAR } else { 0.0 }, if y { -FAR } else { 0.0 }],
    };
    if drag_grip(scene, id, d) {
        return Reached::Grip;
    }
    let Some(r) = scene.tree().rect(id) else {
        return Reached::No;
    };
    let [mw, mh] = scene.tree().resize_min(id);
    let target = eden_ui::game::Rect {
        w: if d[0] < 0.0 { mw } else { r.w },
        h: if d[1] < 0.0 { mh } else { r.h },
        ..r
    };
    if target == r || target.w <= 0.0 || target.h <= 0.0 {
        return Reached::No;
    }
    scene.tree.set_window_rect(id, target);
    hosts_frame(scene);
    if scene.tree().rect(id) == Some(target) {
        Reached::Set
    } else {
        Reached::No
    }
}

/// The scene after `last`, on the data `last` opened (the art, forms, strings
/// and skill tables; `None`: opened here): a new tree and content, in the
/// language [`GameScene::open`] starts in, every client string still to be
/// asked for.
pub(super) fn next_scene(last: Option<GameScene>, level: UiScaleLevel, build: Build) -> GameScene {
    let Some(mut scene) = last else {
        return GameScene::open(DEMO_SIZE, level, build).expect("the scene opens");
    };
    scene.set_language(crate::options::start_language());
    GameScene::open_with(scene.into_cache(), DEMO_SIZE, level, build)
}

/// Page `page` built and settled, as the shot builds it.
fn open_page(scene: &mut GameScene, page: usize) {
    script(scene, page);
    settle(scene);
    if scene.shot_strings_landed() {
        settle(scene);
    }
}

/// One census of the scene as it stands, into `table`.
fn census_into(table: &mut Table, scene: &mut GameScene, stem: &'static str, state: &State) {
    let inks = scene.tree.paint_text_inks(&mut scene.res);
    let found: Vec<Overflow> = overflow::census(&mut scene.tree, &inks);
    keep_rows(table, scene.tree(), found, stem, state);
}

/// `found`, seen on page `stem` in `state`, into `table`.
fn keep_rows(
    table: &mut Table,
    tree: &Tree,
    found: Vec<Overflow>,
    stem: &'static str,
    state: &State,
) {
    for o in found {
        let key = (
            overflow::frame_label(tree, o.window),
            overflow::frame_path(tree, o.window, o.frame),
            o.kind.label(),
        );
        let row = table.entry(key).or_insert(Row {
            px: 0.0,
            inner: o.inner,
            outer: o.outer,
            stem,
            stems: BTreeSet::new(),
            state: state.clone(),
            seen: 0,
        });
        row.seen = row.seen.saturating_add(1);
        row.stems.insert(stem);
        if o.px > row.px {
            row.px = o.px;
            row.inner = o.inner;
            row.outer = o.outer;
            row.stem = stem;
            row.state = state.clone();
        }
    }
}

/// `window`'s shown scroll views (its lists and panes), each
/// with its rect.
fn scroll_views(scene: &GameScene, window: FrameId) -> Vec<(FrameId, eden_ui::game::Rect)> {
    let tree = scene.tree();
    let mut out = Vec::new();
    let mut stack = vec![window];
    while let Some(id) = stack.pop() {
        for &c in tree.children(id) {
            if !tree.visible(c) {
                continue;
            }
            if overflow::frame_label(tree, c).starts_with("scroll_view")
                && let Some(r) = tree.rect(c)
            {
                out.push((c, r));
            }
            stack.push(c);
        }
    }
    out
}

/// After the Grown drag, a window whose scroll views (its
/// lists and panes) all kept their size on every axis it grew on (by a unit
/// or more): its content does not follow its frame. A window with one list
/// that grows passes (the client keeps some inner lists, e.g. the capture
/// dialog's boss list, at a fixed size).
fn ungrown(
    scene: &GameScene,
    window: (FrameId, [eden_ui::game::Rect; 2]),
    before: &[(FrameId, eden_ui::game::Rect)],
) -> Option<String> {
    let (id, [r0, r1]) = window;
    let grew = [r1.w - r0.w >= 1.0, r1.h - r0.h >= 1.0];
    if before.is_empty() || !(grew[0] || grew[1]) {
        return None;
    }
    let tree = scene.tree();
    let followed = before.iter().any(|&(c, b)| {
        tree.rect(c)
            .is_some_and(|a| (grew[0] && a.w - b.w >= 1.0) || (grew[1] && a.h - b.h >= 1.0))
    });
    (!followed).then(|| {
        let paths: Vec<String> = before
            .iter()
            .map(|&(c, b)| {
                format!(
                    "{} {:.0}x{:.0}",
                    overflow::frame_path(tree, id, c),
                    b.w,
                    b.h
                )
            })
            .collect();
        format!(
            "{} (window {:.0}x{:.0} -> {:.0}x{:.0}; kept: {})",
            overflow::frame_label(tree, id),
            r0.w,
            r0.h,
            r1.w,
            r1.h,
            paths.join(", ")
        )
    })
}

/// A census's passes (each level with its languages) and the page filter.
type Passes<'a> = (
    &'a [(UiScaleLevel, &'a [Language])],
    &'a dyn Fn(&str) -> bool,
);

/// Every page of content `content` whose stem `pages` keeps, in each of
/// `passes`' levels and languages and every size, into `table`; the windows
/// whose grip would not resize them go to `stuck`, the grown ones whose
/// lists kept their size to `still`.
fn census_content(
    table: &mut Table,
    (stuck, still): (&mut Vec<String>, &mut Vec<String>),
    content: usize,
    (passes, pages): Passes<'_>,
    last: &mut Option<GameScene>,
) {
    let (name, build) = CONTENTS[content];
    let passes = passes
        .iter()
        .flat_map(|&(level, languages)| languages.iter().map(move |&l| (level, l)));
    for (level, language) in passes {
        // A fresh scene per pass, as [`shoot`] replays one: no window a page
        // opened is still open in another pass's first page.
        let mut scene = next_scene(last.take(), level, build);
        if !scene.languages().contains(&language) {
            stuck.push(format!("{name}: language {} not populated", language.0));
            *last = Some(scene);
            continue;
        }
        let placements: LayoutFile = scene.placements().clone();
        scene.set_language(language);
        for (page, stem) in scene.shot_pages().iter().enumerate() {
            if !pages(stem) {
                continue;
            }
            open_page(&mut scene, page);
            let mut state = State {
                content,
                level,
                page,
                language,
                size: Size::Default,
                resized: None,
            };
            census_into(table, &mut scene, stem, &state);
            for id in resizable_windows(&scene) {
                let label = overflow::frame_label(scene.tree(), id);
                state.resized = Some(label.clone());
                for size in [Size::Grown, Size::Narrow, Size::Min] {
                    state.size = size;
                    let under = grip_owner(&scene, id);
                    let lists = scroll_views(&scene, id);
                    let r0 = scene.tree().rect(id).unwrap_or_default();
                    let how = resize(&mut scene, id, size);
                    if size == Size::Grown {
                        if how != Reached::Grip {
                            // A window already at the screen's size: nothing
                            // to grow.
                            continue;
                        }
                        settle(&mut scene);
                        let r1 = scene.tree().rect(id).unwrap_or_default();
                        if let Some(s) = ungrown(&scene, (id, [r0, r1]), &lists) {
                            still.push(format!("{name}/{stem} {s}"));
                        }
                    }
                    if how != Reached::No {
                        census_into(table, &mut scene, stem, &state);
                    }
                    if how != Reached::Grip {
                        stuck.push(format!(
                            "{name}/{stem} {label} {} ({how:?}; under the grip: {under})",
                            size.label()
                        ));
                    }
                }
                // The next window starts from the default placements.
                scene.apply(&placements);
                settle(&mut scene);
            }
        }
        *last = Some(scene);
    }
}

/// Adds a later pass's `more` to `table`, as one census over both.
fn merge(table: &mut Table, more: Table) {
    use std::collections::btree_map::Entry;
    for (key, mut row) in more {
        match table.entry(key) {
            Entry::Vacant(at) => {
                at.insert(row);
            }
            Entry::Occupied(mut at) => {
                let worst = at.get_mut();
                row.stems.append(&mut worst.stems);
                row.seen = row.seen.saturating_add(worst.seen);
                if row.px > worst.px {
                    *worst = row;
                } else {
                    worst.stems = row.stems;
                    worst.seen = row.seen;
                }
            }
        }
    }
}

/// The whole census: every content. Each pass has its own scene, so a few
/// run side by side; their findings are put together in the passes' order.
fn run_census() -> (Table, Vec<String>, Vec<String>) {
    const WORKERS: usize = 4;
    let jobs: Vec<(usize, UiScaleLevel, Language)> = (0..CONTENTS.len())
        .flat_map(|content| {
            PASSES.iter().flat_map(move |&(level, languages)| {
                languages.iter().map(move |&l| (content, level, l))
            })
        })
        .collect();
    let next = std::sync::atomic::AtomicUsize::new(0);
    let work = || {
        let mut done = Vec::new();
        let mut last = None;
        loop {
            let at = next.fetch_add(1, std::sync::atomic::Ordering::Relaxed);
            let Some(&(content, level, language)) = jobs.get(at) else {
                return done;
            };
            let (mut table, mut stuck, mut still) = (Table::new(), Vec::new(), Vec::new());
            census_content(
                &mut table,
                (&mut stuck, &mut still),
                content,
                (&[(level, &[language])], &|_| true),
                &mut last,
            );
            done.push((at, table, stuck, still));
        }
    };
    let mut done: Vec<_> = std::thread::scope(|s| {
        let workers: Vec<_> = (0..WORKERS).map(|_| s.spawn(work)).collect();
        workers
            .into_iter()
            .flat_map(|w| w.join().expect("a census pass"))
            .collect()
    });
    done.sort_by_key(|&(at, ..)| at);
    let (mut table, mut stuck, mut still) = (Table::new(), Vec::new(), Vec::new());
    for (_, t, a, b) in done {
        merge(&mut table, t);
        stuck.extend(a);
        still.extend(b);
    }
    (table, stuck, still)
}

/// The table as Markdown, worst first.
fn markdown(table: &Table, stuck: &[String]) -> String {
    let mut out = String::from(
        "| window | frame | kind | px | rect / ink | fits in | page | size | language | seen |\n\
         |---|---|---|---|---|---|---|---|---|---|\n",
    );
    let mut rows: Vec<_> = table.iter().collect();
    rows.sort_by(|a, b| b.1.px.total_cmp(&a.1.px));
    let at = |r: DeviceRect| format!("{:.0},{:.0} {:.0}x{:.0}", r.x, r.y, r.w, r.h);
    for ((window, frame, kind), row) in rows {
        let size = match &row.state.resized {
            Some(w) => format!("{:?} {} ({w})", row.state.level, row.state.size.label()),
            None => format!("{:?} {}", row.state.level, row.state.size.label()),
        };
        let _ = writeln!(
            out,
            "| {window} | {frame} | {kind} | {:.0} | {} | {} | {}/{} | {size} | {} | {} |",
            row.px,
            at(row.inner),
            at(row.outer),
            row.state.content_name(),
            row.stem,
            row.state.language.0,
            row.seen
        );
    }
    out.push_str("\nKNOWN (window, frame: layout, reason):\n");
    for k in KNOWN {
        let _ = writeln!(
            out,
            "- {} {}: {}, {}",
            k.window, k.frame, k.layout_from, k.reason
        );
    }
    if !stuck.is_empty() {
        out.push_str(
            "\nNot by its grip (Set: the grip drag left the rect, the size was set as a drop \
             and checked; No: the window put its rect back or is at that size already; a \
             language not populated):\n",
        );
        for line in stuck {
            let _ = writeln!(out, "- {line}");
        }
    }
    out
}

/// The Options window's two tab rows: on the
/// Eden tab at the window's minimum (530 wide), in every populated language
/// (all twelve, not the census's three), no tab label passes its tab — the
/// first row's client tabs and Eden, and the second row's categories. A
/// failing category gets a shorter `EdenText`, never a layout change.
/// Fails when a category label is too long, naming the language.
#[test]
fn the_options_tab_rows_fit_in_every_language() {
    /// The world content's page on the Eden tab.
    const EDEN_PAGE: &str = "options_eden";
    if !super::real_data::present() {
        return;
    }
    let (_, build) = CONTENTS[WORLD];
    let mut table = Table::new();
    let mut languages = 0;
    let mut last = None;
    for slot in (0..=10).chain([17]) {
        let language = Language(slot);
        let mut scene = next_scene(last.take(), UiScaleLevel::Normal, build);
        if !scene.languages().contains(&language) {
            last = Some(scene);
            continue;
        }
        languages += 1;
        scene.set_language(language);
        let page = scene
            .shot_pages()
            .iter()
            .position(|&p| p == EDEN_PAGE)
            .expect("the Eden tab's page");
        open_page(&mut scene, page);
        let options = resizable_windows(&scene)
            .into_iter()
            .find(|&id| overflow::frame_label(scene.tree(), id) == "Options")
            .expect("the Options window");
        let reached = resize(&mut scene, options, Size::Min);
        assert_ne!(reached, Reached::No, "language {slot}: not at its minimum");
        let state = State {
            content: WORLD,
            level: UiScaleLevel::Normal,
            page,
            language,
            size: Size::Min,
            resized: Some("Options".to_owned()),
        };
        census_into(&mut table, &mut scene, EDEN_PAGE, &state);
        last = Some(scene);
    }
    assert_eq!(languages, 12, "every populated language ran");
    let tab = eden_ui::game::options::CATEGORY_TAB;
    let clipped: Vec<String> = table
        .iter()
        .filter(|((window, frame, _), _)| {
            window == "Options" && (frame == "Pages/tab" || frame.contains(tab))
        })
        .map(|((_, frame, kind), row)| {
            format!(
                "{frame} {kind} {} px, language {}",
                row.px, row.state.language.0
            )
        })
        .collect();
    assert_eq!(clipped, Vec::<String>::new(), "tab labels past their tabs");
}

/// Every shot page, in three languages and at three sizes: no window shows
/// content past its client rect but those [`KNOWN`] lists, and every
/// [`KNOWN`] entry still matches something. Fails when an entry is removed,
/// naming its window.
#[test]
fn no_window_overflows_but_the_known_ones() {
    if !super::real_data::present() {
        return;
    }
    let (table, stuck, still) = run_census();
    let path = std::env::temp_dir().join("eden-overflow-census.md");
    std::fs::write(&path, markdown(&table, &stuck)).expect("write the census");
    println!("census: {} rows in {}", table.len(), path.display());
    // The Grown check's findings, beside the table.
    let mut still = still;
    still.sort();
    still.dedup();
    let grown_path = std::env::temp_dir().join("eden-overflow-ungrown.txt");
    std::fs::write(&grown_path, still.join("\n")).expect("write the grown list");
    let new: Vec<String> = table
        .iter()
        // The control-text kinds are report-only here
        // (`toolbox_controls_fit_their_text`).
        .filter(|((_, _, kind), _)| !CONTROL_KINDS.contains(kind))
        .filter(|((window, frame, _), row)| {
            !KNOWN.iter().any(|k| k.matches(window, frame, &row.stems))
        })
        .map(|((window, frame, kind), _)| format!("{window} {frame} {kind}"))
        .collect();
    let stale: Vec<String> = KNOWN
        .iter()
        .filter(|k| {
            !table
                .iter()
                .any(|((window, frame, _), row)| k.matches(window, frame, &row.stems))
        })
        .map(|k| format!("{} {}", k.window, k.frame))
        .collect();
    // Grown by half each resizable way, every list and pane
    // grows with its window (the list: `eden-overflow-ungrown.txt`). One
    // assert, so a known overflow does not hide the Grown findings.
    assert!(
        new.is_empty() && stale.is_empty() && still.is_empty(),
        "{} overflows in windows not on KNOWN (table: {}):\n{}\n\
         KNOWN entries nothing overflows any more (remove them): {stale:?}\n\
         {} scroll lists / panes that do not grow with their window:\n{}",
        new.len(),
        path.display(),
        new.join("\n"),
        still.len(),
        still.join("\n")
    );
}

/// Every populated language (language slots 0-10 and Borkish's 17).
const ALL_LANGUAGES: [Language; 12] = [
    Language(0),
    Language(1),
    Language(2),
    Language(3),
    Language(4),
    Language(5),
    Language(6),
    Language(7),
    Language(8),
    Language(9),
    Language(10),
    Language(17),
];

/// The census on the pages `EDEN_OVERFLOW_PAGES` names (comma-separated
/// stem parts, `stem$` a whole stem; unset: none), in all twelve languages
/// at Normal and Level3:
/// the pages that show the longest translations. `EDEN_OVERFLOW_LANGS`
/// (comma-separated language slots) and `EDEN_OVERFLOW_LEVELS` (`0` Normal,
/// `3` Level3) narrow the passes. Nothing past
/// [`KNOWN`]; the table goes to `%TEMP%/eden-overflow-pages.md`.
#[test]
#[ignore = "EDEN_GAME_DAT and EDEN_OVERFLOW_PAGES; a translation check, by hand"]
fn the_named_pages_fit_in_every_language() {
    if !super::real_data::present() {
        return;
    }
    let only = std::env::var("EDEN_OVERFLOW_PAGES").unwrap_or_default();
    let parts: Vec<&str> = only.split(',').filter(|p| !p.is_empty()).collect();
    let runs = std::cell::Cell::new(0_usize);
    let keep = |stem: &str| {
        let kept = parts.iter().any(|p| match p.strip_suffix('$') {
            Some(whole) => stem == whole,
            None => stem.contains(p),
        });
        runs.set(runs.get() + usize::from(kept));
        kept
    };
    let listed = |name: &str| -> Vec<u8> {
        std::env::var(name)
            .unwrap_or_default()
            .split(',')
            .filter_map(|v| v.trim().parse().ok())
            .collect()
    };
    let (langs, levels) = (
        listed("EDEN_OVERFLOW_LANGS"),
        listed("EDEN_OVERFLOW_LEVELS"),
    );
    let languages: Vec<Language> = ALL_LANGUAGES
        .into_iter()
        .filter(|l| langs.is_empty() || langs.contains(&l.0))
        .collect();
    let passes: Vec<(UiScaleLevel, &[Language])> =
        [(UiScaleLevel::Normal, 0), (UiScaleLevel::Level3, 3)]
            .into_iter()
            .filter(|(_, n)| levels.is_empty() || levels.contains(n))
            .map(|(level, _)| (level, languages.as_slice()))
            .collect();
    let mut table = Table::new();
    let (mut stuck, mut still) = (Vec::new(), Vec::new());
    let mut last = None;
    for content in 0..CONTENTS.len() {
        census_content(
            &mut table,
            (&mut stuck, &mut still),
            content,
            (&passes, &keep),
            &mut last,
        );
    }
    let path = std::env::temp_dir().join("eden-overflow-pages.md");
    std::fs::write(&path, markdown(&table, &stuck)).expect("write the census");
    println!(
        "census: {} page runs, {} rows in {}",
        runs.get(),
        table.len(),
        path.display()
    );
    assert!(runs.get() > 0, "EDEN_OVERFLOW_PAGES named no page");
    let new: Vec<String> = table
        .iter()
        .filter(|((_, _, kind), _)| !CONTROL_KINDS.contains(kind))
        .filter(|((window, frame, _), row)| {
            !KNOWN.iter().any(|k| k.matches(window, frame, &row.stems))
        })
        .map(|((window, frame, kind), row)| {
            format!(
                "{window} {frame} {kind} {:.0} px, {}/{} {:?} language {}",
                row.px,
                row.state.content_name(),
                row.stem,
                row.state.level,
                row.state.language.0
            )
        })
        .collect();
    assert!(
        new.is_empty(),
        "overflows not on KNOWN:\n{}",
        new.join("\n")
    );
}

/// The census kinds for a control's own text
/// (`eden_ui::game::overflow::OverflowKind::Control` / `Wrapped`).
const CONTROL_KINDS: [&str; 2] = ["control", "wrapped"];

/// The toolbox windows converted to the shared form
/// metrics (`eden_ui::game::form`), by their frame names (the census's window
/// label).
const CONVERTED: [&str; 17] = [
    eden_ui::game::agent_appearance_window::FRAME_NAME,
    eden_ui::game::hotkeys_window::FRAME_NAME,
    eden_ui::game::faction_leaderboard_window::FRAME_NAME,
    eden_ui::game::hero_team_editor::FRAME_NAME,
    eden_ui::game::playstyle_window::FRAME_NAME,
    eden_ui::game::toolbox::MATERIALS_NAME,
    eden_ui::game::builds::FRAME_NAME,
    eden_ui::game::builds::HERO_FRAME_NAME,
    eden_ui::game::travel_window::IDENTITY,
    eden_ui::game::reroll_window::IDENTITY,
    eden_ui::game::drop_tracker::FRAME_NAME,
    eden_ui::game::party_search_window::IDENTITY,
    eden_ui::game::observer_export_window::IDENTITY,
    eden_ui::game::daily_quests::FRAME_NAME,
    eden_ui::game::weather_window::FRAME_NAME,
    eden_ui::game::audio_window::FRAME_NAME,
    eden_ui::game::day_night_window::FRAME_NAME,
];

/// Every world shot page at every interface size (s-1..s4), English: a
/// control's text wider than the control, or a one-line control's text wrapped.
/// The full list goes to `%TEMP%/eden-control-text.md` (report-only); the
/// [`CONVERTED`] windows must have none. Fails when the Agent Appearance label
/// column is back at 130 units.
fn toolbox_controls_fit_their_text(table: &mut Table) {
    table.retain(|(_, _, kind), _| CONTROL_KINDS.contains(kind));
    let path = std::env::temp_dir().join("eden-control-text.md");
    std::fs::write(&path, markdown(table, &[])).expect("write the list");
    println!("control text: {} rows in {}", table.len(), path.display());
    let ours: Vec<String> = table
        .iter()
        .filter(|((window, _, _), _)| CONVERTED.contains(&window.as_str()))
        .map(|((window, frame, kind), row)| {
            format!(
                "{window} {frame} {kind} {:.0} px {:?}",
                row.px, row.state.level
            )
        })
        .collect();
    assert_eq!(
        ours,
        Vec::<String>::new(),
        "converted windows (list: {})",
        path.display()
    );
}

/// The world content (`CONTENTS[1]`).
const WORLD: usize = 1;

/// Every world shot page at every interface size (s-1..s4), English, open
/// in turn: `f(scene, stem, state)`.
fn every_world_page(mut f: impl FnMut(&mut GameScene, &'static str, &State)) {
    let (_, build) = CONTENTS[WORLD];
    let mut last = None;
    for level in UiScaleLevel::ALL {
        let mut scene = next_scene(last.take(), level, build);
        scene.set_language(Language(0));
        for (page, stem) in scene.shot_pages().iter().enumerate() {
            open_page(&mut scene, page);
            let state = State {
                content: WORLD,
                level,
                page,
                language: Language(0),
                size: Size::Default,
                resized: None,
            };
            f(&mut scene, stem, &state);
        }
        last = Some(scene);
    }
}

/// How far [`a_moved_window_lays_out_and_bakes_nothing`] moves a window, frame
/// units (back where it cannot go on).
const MOVE: [f32; 2] = [7.0, 5.0];
/// The frames a page's window has to come to rest before it is moved: the
/// texts and pictures its opening asked for.
const REST_FRAMES: usize = 8;

/// The texts one frame of `scene` lays out and the pictures it uploads: the
/// hosts' frame, then the paint, as the game runs them.
fn frame_cost(scene: &mut GameScene) -> [usize; 2] {
    let before = LAYOUTS.get();
    scene.after_input();
    let uploads = scene.frame().uploads.len();
    [LAYOUTS.get().saturating_sub(before), uploads]
}

/// The popups open from `window` and the frames below it.
fn open_lists(tree: &Tree, window: FrameId) -> Vec<FrameId> {
    let mut open = Vec::new();
    let mut stack = vec![window];
    while let Some(id) = stack.pop() {
        open.extend(tree.popup_of(id));
        stack.extend(tree.children(id));
    }
    open
}

/// Windows by content and name: the most a moved frame of each cost
/// ([`frame_cost`]) over a still one, and the page it did on.
type Moving = BTreeMap<String, ([usize; 2], &'static str)>;

/// Adds a moved frame's `cost` to `list` if it is more than a `still` one's.
fn note(list: &mut Moving, window: &str, cost: [usize; 2], still: [usize; 2], stem: &'static str) {
    let more = [0, 1].map(|i| cost[i].saturating_sub(still[i]));
    if more != [0, 0] {
        let row = list.entry(window.to_owned()).or_insert((more, stem));
        *row = (*row).max((more, stem));
    }
}

/// `list` as lines.
fn moving_lines(list: &Moving) -> Vec<String> {
    list.iter()
        .map(|(window, ([laid, up], stem))| {
            format!("{window}: {laid} layouts, {up} uploads (page {stem})")
        })
        .collect()
}

/// Every top-level window of every shot page, dragged by a few pixels a step,
/// lays out no text and uploads no picture beyond what the page's still
/// frame does (a clock's own change). Normal, English. Printed, not judged:
/// a drag's first step (a HUD piece off its place switches "Undo Changes"
/// on), and a step on which one of the window's lists opened or closed (a
/// list closes when its bar moves; the hero editor's page opens its own
/// again). **Fails if** a window's place is part of what is kept for its texts or
/// pictures.
#[test]
fn a_moved_window_lays_out_and_bakes_nothing() {
    if !super::real_data::present() {
        return;
    }
    let mut moved = 0_usize;
    let (mut once, mut moving) = (Moving::new(), Moving::new());
    let mut previous = None;
    for (name, build) in CONTENTS {
        let mut scene = next_scene(previous.take(), UiScaleLevel::Normal, build);
        scene.set_language(Language(0));
        for (page, stem) in scene.shot_pages().iter().enumerate() {
            open_page(&mut scene, page);
            // No window slides under a pointer the page left on it.
            scene.input(GameInput::PointerLeft);
            let tree = scene.tree();
            let shown = tree.children(tree.root()).iter().copied();
            let windows: Vec<FrameId> = shown.filter(|&id| tree.visible(id)).collect();
            for id in windows {
                let mut still = frame_cost(&mut scene);
                for _ in 0..REST_FRAMES {
                    if still == [0, 0] {
                        break;
                    }
                    still = frame_cost(&mut scene);
                }
                let Some(from) = scene.tree().rect(id) else {
                    continue;
                };
                let shift = |scene: &mut GameScene, by: f32| {
                    let to = from.translate(MOVE.map(|d| d * by));
                    scene.tree.set_window_rect(id, to);
                    scene.tree().rect(id) != Some(from)
                };
                let Some(way) = [1.0, -1.0].into_iter().find(|&way| shift(&mut scene, way)) else {
                    continue;
                };
                let window = format!("{name} {}", overflow::frame_label(scene.tree(), id));
                let cost = frame_cost(&mut scene);
                note(&mut once, &window, cost, still, stem);
                for n in [2.0, 3.0, 4.0] {
                    let before = open_lists(scene.tree(), id);
                    shift(&mut scene, n * way);
                    let cost = frame_cost(&mut scene);
                    let list = if open_lists(scene.tree(), id) == before {
                        &mut moving
                    } else {
                        &mut once
                    };
                    note(list, &window, cost, still, stem);
                }
                moved = moved.saturating_add(1);
                scene.tree.set_window_rect(id, from);
            }
        }
        previous = Some(scene);
    }
    println!("{moved} windows moved; work on a first step or as a list opened or closed:");
    for line in moving_lines(&once) {
        println!("  {line}");
    }
    assert!(moved > 0, "no window moved");
    assert_eq!(
        moving_lines(&moving),
        Vec::<String>::new(),
        "windows that work while they are dragged"
    );
}

/// One one-line text at one interface size, device px: where the rule puts
/// its cap band's middle off the point of its box it hangs from (the
/// middle, bottom or top, by its flags), how far the drawn middle
/// sits from that (the pixel snap), its cap height, its box height, its
/// face and the size's chrome factor.
#[derive(Clone, Copy, Debug)]
struct Placed {
    off: f32,
    snap: f32,
    cap: f32,
    boxed: f32,
    face: u32,
    chrome: f32,
}

/// Where `frame` stands: which of the windows of its name `window` is, then
/// each step's place among its parent's children from `window` down.
fn place_in(tree: &Tree, window: FrameId, frame: FrameId) -> Vec<usize> {
    let mut steps = Vec::new();
    let mut at = frame;
    while at != window
        && let Some(parent) = tree.parent(at)
    {
        steps.extend(tree.children(parent).iter().position(|&c| c == at));
        at = parent;
    }
    let name = overflow::frame_label(tree, window);
    let above = tree.parent(window).unwrap_or(window);
    let same = tree.children(above).iter();
    let same = same.filter(|&&w| overflow::frame_label(tree, w) == name);
    steps.push(same.take_while(|&&w| w != window).count());
    steps.reverse();
    steps
}

/// The guard's tolerance, device px.
const SCALED_PX: f32 = 0.5;

/// Float noise on a half-pixel snap.
const NOISE_PX: f32 = 1.0e-3;

/// Where the archive has no sharp bitmap of a design within [`SCALED_PX`] of a
/// face's step 0 cap times the size factor: `(level, face, cap px it may miss
/// by)`. Large's nearest is 10 for 9.3; the bold title faces stop at cap 15
/// (Larger wants 17.3), the large face 4 at 20 (Larger wants 23.8), and face 3
/// (face 0 a step up) has 17 for 18.3 and tops at 20 for 21.7; face 6's nearest
/// at Larger is 0.7 over.
const CAP_GAPS: &[(UiScaleLevel, Option<u32>, f32)] = &[
    (UiScaleLevel::Large, None, 0.9),
    (UiScaleLevel::Larger, Some(6), 0.8),
    (UiScaleLevel::Level3, Some(3), 1.4),
    (UiScaleLevel::Level4, Some(1), 2.6),
    (UiScaleLevel::Level4, Some(2), 2.6),
    (UiScaleLevel::Level4, Some(3), 1.8),
    (UiScaleLevel::Level4, Some(4), 4.0),
];

/// Fewer texts paired across sizes than this means the pairing broke, not
/// that the text scales.
const MIN_JUDGED: usize = 1000;

/// How far `face`'s cap may miss at `level`, `s0` its cap at s0. Small
/// draws step 0's faces, as the client does, so its cap is s0's, not s0's
/// times 0.9.
fn cap_slack(level: UiScaleLevel, face: u32, s0: f32) -> f32 {
    let small = if level == UiScaleLevel::Small {
        s0 * 0.1 + NOISE_PX
    } else {
        0.0
    };
    CAP_GAPS
        .iter()
        .filter(|(l, f, _)| *l == level && f.is_none_or(|f| f == face))
        .map(|&(_, _, px)| px)
        .fold(SCALED_PX.max(small), f32::max)
}

/// Every world shot page at s-1..s4, English: no one-line toolbox text (a
/// button, check row, list row, title, edit, bar label in a box at most two
/// lines high) has its drawn cap band's middle more than `OFF_CENTRE_PX` off
/// its box's middle. The list goes to `%TEMP%/eden-text-centring.md`. Fails
/// when the toolbox centring in `text::text_runs` is taken out.
fn toolbox_text_centres_on_its_box(table: &Table) {
    let path = std::env::temp_dir().join("eden-text-centring.md");
    std::fs::write(&path, markdown(table, &[])).expect("write the list");
    let off: Vec<String> = table
        .iter()
        .map(|((window, frame, _), row)| {
            format!("{window} {frame} {:.1} px {:?}", row.px, row.state.level)
        })
        .collect();
    assert_eq!(
        off,
        Vec::<String>::new(),
        "off-centre text (list: {})",
        path.display()
    );
}

/// Where a one-line text stands across sizes: page, window, frame path, its
/// place among the window's frames, and which of the frame's texts.
type TextKey = (&'static str, String, String, Vec<usize>, usize);

/// Per text, what [`Placed`] records at each interface size.
type AcrossSizes = BTreeMap<TextKey, BTreeMap<i32, Placed>>;

/// The one-line texts of a page at `level`, `inks` its last paint's, into
/// `seen`. A page builds the same frames in the same order at every size, so
/// a frame's place names it across sizes; its id does not (a page before it
/// may have left another number of free ones). `n` counts its texts.
fn place_texts(
    seen: &mut AcrossSizes,
    tree: &Tree,
    inks: &[TextInk],
    stem: &'static str,
    level: UiScaleLevel,
) {
    let chrome = tree.scale().chrome;
    let mut nth: BTreeMap<FrameId, usize> = BTreeMap::new();
    for ink in inks {
        let Some(c) = ink.centring else { continue };
        if c.placement != LinePlacement::LineBox || c.own_size || !tree.shown(ink.frame) {
            continue;
        }
        let window = overflow::window_of(tree, ink.frame).unwrap_or(ink.frame);
        let n = nth.entry(ink.frame).or_insert(0);
        let key = (
            stem,
            overflow::frame_label(tree, window),
            overflow::frame_path(tree, window, ink.frame),
            place_in(tree, window, ink.frame),
            *n,
        );
        *n = n.saturating_add(1);
        let placed = Placed {
            off: c.ideal - c.anchor,
            snap: (c.cap.y + c.cap.h * 0.5) - c.ideal,
            cap: c.cap.h,
            boxed: c.own.h,
            face: c.face,
            chrome,
        };
        seen.entry(key).or_default().insert(level as i32, placed);
    }
}

/// Text scales with the interface size: every one-line line box text (a
/// button, drop-down, tab, check box, list row, title bar) on every world
/// shot page, English, at s-1..s4
/// is the s0 text scaled by the size factor: the rule puts its cap band's
/// middle off its box's middle (bottom, top: the point it hangs from) by
/// s0's offset times the factor (within [`SCALED_PX`]), it is drawn within
/// [`SCALED_PX`] of that (the pixel snap, every size including s0), and its
/// cap height is within [`SCALED_PX`] of s0's times the factor, short only
/// by [`CAP_GAPS`]. Each size snaps on its own window position, so the
/// drawn offsets of two sizes may differ by both snaps, never by a
/// placement difference. Cap band texts (bar readouts, the toolbox look)
/// are centred at every size instead: [`toolbox_text_centres_on_its_box`];
/// a text sized to a pixel size of its own (the effect timers) is not the
/// interface size's. Texts whose box does not grow by the factor (to a
/// pixel) are not judged: that is the box's layout, not the text's. The
/// list goes to `%TEMP%/eden-text-scaling.md`. Fails when the Normal cap middle
/// is not applied in `text::line_start`.
fn one_line_text_scales_with_the_interface_size(seen: &AcrossSizes) {
    let normal = UiScaleLevel::Normal as i32;
    let mut off = Vec::new();
    let mut report = String::from("| page | window | frame | size | offset | snap | cap |\n");
    report.push_str("|---|---|---|---|---|---|---|\n");
    let mut judged = 0usize;
    for ((stem, window, frame, _, n), by_level) in seen {
        let Some(s0) = by_level.get(&normal) else {
            continue;
        };
        for level in UiScaleLevel::ALL {
            let Some(at) = by_level.get(&(level as i32)) else {
                continue;
            };
            let k = at.chrome / s0.chrome;
            if (at.boxed - s0.boxed * k).abs() > 1.0 {
                continue;
            }
            judged = judged.saturating_add(1);
            let d_off = at.off - s0.off * k;
            let d_cap = at.cap - s0.cap * k;
            let snap = at.snap;
            let bad_off = d_off.abs() > SCALED_PX;
            let bad_snap = snap.abs() > SCALED_PX + NOISE_PX;
            let bad_cap = d_cap.abs() > cap_slack(level, at.face, s0.cap);
            let _ = writeln!(
                report,
                "| {stem} | {window} | {frame}#{n} | {level:?} | {d_off:+.1} | {snap:+.2} | \
                 {d_cap:+.1} |"
            );
            if bad_off || bad_snap || bad_cap {
                off.push(format!(
                    "{stem} {window} {frame}#{n} {level:?} face {}: offset {d_off:+.1} \
                     snap {snap:+.2} cap {d_cap:+.1}",
                    at.face
                ));
            }
        }
    }
    let path = std::env::temp_dir().join("eden-text-scaling.md");
    std::fs::write(&path, report).expect("write the list");
    println!("text scaling: {judged} judged, list in {}", path.display());
    assert!(
        judged >= MIN_JUDGED,
        "only {judged} texts paired across sizes"
    );
    assert_eq!(
        off,
        Vec::<String>::new(),
        "unscaled text (list: {})",
        path.display()
    );
}

/// One walk over every world shot page at every interface size, three checks
/// of its texts: [`toolbox_controls_fit_their_text`],
/// [`toolbox_text_centres_on_its_box`] and
/// [`one_line_text_scales_with_the_interface_size`].
#[test]
fn world_text_fits_centres_and_scales_at_every_interface_size() {
    if !super::real_data::present() {
        return;
    }
    let (mut controls, mut centring) = (Table::new(), Table::new());
    let mut seen = AcrossSizes::new();
    every_world_page(|scene, stem, state| {
        let inks = scene.tree.paint_text_inks(&mut scene.res);
        let tree = scene.tree();
        let off = overflow::off_centre(tree, &inks);
        keep_rows(&mut centring, tree, off, stem, state);
        place_texts(&mut seen, tree, &inks, stem, state.level);
        let found = overflow::census(&mut scene.tree, &inks);
        keep_rows(&mut controls, scene.tree(), found, stem, state);
    });
    toolbox_controls_fit_their_text(&mut controls);
    toolbox_text_centres_on_its_box(&centring);
    one_line_text_scales_with_the_interface_size(&seen);
}

/// The GWToolbox windows whose place is kept in the widgets' prefs
/// (`game::widget_place`), not a layout-file row.
const WIDGET_PLACED: [&str; 5] = [
    eden_ui::game::active_quest::FRAME_NAME,
    "EdenMainWindow",
    "EdenAlcohol",
    "EdenClock",
    "EdenTitleTracker",
];

/// The windows that open at their first place each time (centred, or
/// GWToolbox's popups made windows: the profession and skill pickers): no
/// place is kept.
const CENTRED: [&str; 3] = [
    eden_ui::game::bug_report::FRAME_NAME,
    "QolProfessionPicker",
    "QolSkillPicker",
];

/// Each window's kind, axes and layout key, by its name.
type Kinds = BTreeMap<
    String,
    (
        eden_ui::game::window_styles::WindowKind,
        [bool; 2],
        Option<u16>,
    ),
>;

/// One source for resizing: on every page of every content (Normal), every
/// shown top-level window's grips are its kind's axes (or none while the
/// tree turned them off), and a GWToolbox window is a GWToolbox kind, never
/// a client prompt's. Fails when the Audio window is back to `Prompt`. One table of
/// keys: every GWToolbox window but the widget-placed and the centred ones is keyed
/// by its frame name's row of `toolbox::WINDOWS`. Fails when the Notepad's `place` is
/// taken out.
fn resizing_follows_the_kind(
    tree: &Tree,
    name: &str,
    stem: &str,
    wrong: &mut Vec<String>,
    seen: &mut Kinds,
) {
    use eden_ui::game::window_styles::WindowKind;
    for &id in tree.children(tree.root()) {
        let Some(nc) = tree.nonclient(id).filter(|_| tree.visible(id)) else {
            continue;
        };
        let label = format!("{name}/{stem} {:?}", tree.name(id));
        let axes = tree.resizable(id);
        if axes != nc.kind.axes() && axes != [false; 2] {
            wrong.push(format!(
                "{label}: {axes:?}, its {:?} says otherwise",
                nc.kind
            ));
        }
        let toolbox = matches!(nc.kind, WindowKind::Toolbox | WindowKind::ToolboxFixed);
        // A toolbox layout key is Eden's range (`toolbox::key`).
        let keyed = tree
            .window_key(id)
            .is_some_and(|k| (0xE100..0xE200).contains(&k.0));
        if (tree.has_toolbox_look(id) || keyed) && !toolbox {
            wrong.push(format!("{label}: a GWToolbox window of kind {:?}", nc.kind));
        }
        // Its saved row's key is its name's in the one table.
        let own = tree.name(id).and_then(eden_ui::game::toolbox::key_named);
        let unkeyed = tree
            .name(id)
            .is_some_and(|n| WIDGET_PLACED.contains(&n) || CENTRED.contains(&n));
        if toolbox && !unkeyed && (own.is_none() || tree.window_key(id) != own) {
            let key = tree.window_key(id);
            wrong.push(format!("{label}: key {key:?}, the table's {own:?}"));
        }
        let key = tree.window_key(id).map(|k| k.0);
        seen.entry(format!("{:?}", tree.name(id)))
            .or_insert((nc.kind, axes, key));
    }
}

/// On every page of every content (Normal, English), every shown window
/// resizes as its kind says ([`resizing_follows_the_kind`]), and every shown scroll view
/// that can scroll scrolls under a wheel over its deepest child (a check box, a
/// row, a label), not only over its own bare area. Fails when the tree's walk
/// to the ancestors is taken out.
#[test]
#[allow(
    clippy::too_many_lines,
    reason = "one census pass over every page's scroll views"
)]
fn every_window_resizes_as_its_kind_and_scrolls_under_its_children() {
    use eden_ui::game::inspect;
    use eden_ui::game::widgets::scroll_view::ScrollView;
    if !super::real_data::present() {
        return;
    }
    let mut dead = Vec::new();
    let mut checked = 0_usize;
    let mut wrong = Vec::new();
    let mut seen = Kinds::new();
    let mut last = None;
    for (name, build) in CONTENTS {
        let mut scene = next_scene(last.take(), UiScaleLevel::Normal, build);
        for (page, stem) in scene.shot_pages().iter().enumerate() {
            open_page(&mut scene, page);
            resizing_follows_the_kind(scene.tree(), name, stem, &mut wrong, &mut seen);
            let shot = inspect::snapshot(scene.tree());
            let parent: std::collections::BTreeMap<FrameId, Option<FrameId>> =
                shot.rows.iter().map(|r| (r.id, r.parent)).collect();
            let under = |id: FrameId, top: FrameId| {
                let mut at = parent.get(&id).copied().flatten();
                while let Some(p) = at {
                    if p == top {
                        return true;
                    }
                    at = parent.get(&p).copied().flatten();
                }
                false
            };
            let views: Vec<_> = shot
                .rows
                .iter()
                .filter(|r| r.kind == "scroll_view")
                .copied()
                .collect();
            for view in views {
                let Some(abs) = scene.tree().abs_rect(view.id) else {
                    continue;
                };
                let scrolls = scene
                    .tree
                    .control_mut::<ScrollView>(view.id)
                    .is_some_and(|s| !s.is_horizontal() && s.content_height() > abs.h + 1.0);
                if !scrolls {
                    continue;
                }
                let v = view.rect;
                // The deepest shown descendant inside the view: its middle.
                let Some(child) = shot
                    .rows
                    .iter()
                    .filter(|r| under(r.id, view.id))
                    .filter(|r| {
                        let c = r.rect;
                        c.w > 0.0
                            && c.h > 0.0
                            && c.x < v.x + v.w
                            && c.x + c.w > v.x
                            && c.y < v.y + v.h
                            && c.y + c.h > v.y
                    })
                    .max_by_key(|r| r.depth)
                else {
                    continue;
                };
                let c = child.rect;
                let x0 = c.x.max(v.x);
                let y0 = c.y.max(v.y);
                let x1 = (c.x + c.w).min(v.x + v.w);
                let y1 = (c.y + c.h).min(v.y + v.h);
                #[allow(clippy::cast_possible_truncation, reason = "a pixel on the screen")]
                let at = [f32::midpoint(x0, x1) as i32, f32::midpoint(y0, y1) as i32];
                let hit = inspect::probe(scene.tree(), at).0;
                // Only a point a child of the view takes (not another
                // window, not the view itself, not a camera).
                if !hit
                    .last()
                    .is_some_and(|r| r.id != view.id && under(r.id, view.id))
                {
                    continue;
                }
                checked += 1;
                let pos = |scene: &mut GameScene| {
                    scene
                        .tree
                        .control_mut::<ScrollView>(view.id)
                        .map(|s| s.pos())
                };
                let before = pos(&mut scene);
                #[allow(clippy::cast_precision_loss, reason = "a pixel on the screen")]
                let p = [at[0] as f32, at[1] as f32];
                // One notch each way, then the glide.
                for delta in [-1.0, 1.0] {
                    scene.input(GameInput::Wheel { pos: p, delta });
                    scene.tick(1.0);
                    if pos(&mut scene) != before {
                        break;
                    }
                }
                if pos(&mut scene) == before {
                    dead.push(format!(
                        "{name}/{stem}: {} (over {})",
                        overflow::frame_label(scene.tree(), view.id),
                        child.kind
                    ));
                }
            }
        }
        last = Some(scene);
    }
    for (window, (kind, axes, key)) in &seen {
        println!("{window}: {kind:?} {axes:?} key {key:x?}");
    }
    assert!(!seen.is_empty(), "no window seen");
    assert_eq!(wrong, Vec::<String>::new());
    println!("{checked} scroll views checked");
    assert!(
        dead.is_empty(),
        "the wheel is dead over:\n{}",
        dead.join("\n")
    );
}

/// On every page of every content, at Normal, Small and Level4 (English), each
/// control that answers a press with a notify inside the borderless window's
/// top strip (`eden_platform::DRAG_STRIP`, away from the resize edges and the
/// caption buttons) still takes that press: `window_chrome::game_takes` is
/// `true` there, so the strip rule never turns a button's click into a window
/// drag. A control that yields it on purpose says so
/// (`Control::yields_drag_strip`: the login logo's click rect) and is skipped.
/// Fails when a screen's pieces yield: character select's status and territory
/// lists, the world map's Cartographer menu.
#[test]
#[allow(
    clippy::too_many_lines,
    reason = "one pass over every page's strip controls"
)]
fn no_strip_press_on_a_control_drags_the_window() {
    use eden_platform::{DRAG_STRIP, RESIZE_BORDER};
    use eden_ui::game::inspect::{self, Enabled};
    use eden_ui::game::widgets::caption_buttons::CaptionButton;
    if !super::real_data::present() {
        return;
    }
    let mut dragged = Vec::new();
    let mut checked = 0_usize;
    let mut last = None;
    for (name, build) in CONTENTS {
        for (level, _) in PASSES {
            let mut scene = next_scene(last.take(), level, build);
            let pages = scene.shot_pages().to_vec();
            for (page, stem) in pages.iter().enumerate() {
                open_page(&mut scene, page);
                #[allow(clippy::cast_precision_loss, reason = "a window width")]
                let width = DEMO_SIZE[0] as f32;
                let shot = inspect::snapshot(scene.tree());
                let candidates: Vec<_> = shot
                    .rows
                    .iter()
                    .filter(|r| r.parent.is_some() && r.enabled == Enabled::On)
                    .filter(|r| r.rect.w > 0.0 && r.rect.h > 0.0)
                    .filter(|r| r.rect.y < DRAG_STRIP && r.rect.y + r.rect.h > RESIZE_BORDER)
                    .map(|r| r.id)
                    .collect();
                for id in candidates {
                    let Some(r) = inspect::snapshot(scene.tree())
                        .rows
                        .into_iter()
                        .find(|row| row.id == id)
                        .map(|row| row.rect)
                    else {
                        continue;
                    };
                    // The middle of its part of the strip, off the edges.
                    let x0 = r.x.max(RESIZE_BORDER);
                    let x1 = (r.x + r.w).min(width - RESIZE_BORDER);
                    let y0 = r.y.max(RESIZE_BORDER);
                    let y1 = (r.y + r.h).min(DRAG_STRIP);
                    if x0 >= x1 || y0 >= y1 {
                        continue;
                    }
                    let p = [f32::midpoint(x0, x1), f32::midpoint(y0, y1)];
                    let scale = *scene.tree().scale();
                    let units = [p[0] / scale.px_per_unit, p[1] / scale.px_per_unit];
                    if CaptionButton::at(units, scale.screen).is_some() {
                        continue;
                    }
                    #[allow(clippy::cast_possible_truncation, reason = "a pixel on the screen")]
                    let at = [p[0] as i32, p[1] as i32];
                    if inspect::probe(scene.tree(), at).0.last().map(|row| row.id) != Some(id) {
                        continue;
                    }
                    let label = overflow::frame_label(scene.tree(), id);
                    let takes = crate::window_chrome::game_takes(scene.tree(), p);
                    // A press and its release on the tree alone (the content
                    // acts on nothing): a control answers with a notify.
                    let mut notifies = scene.tree.input(GameInput::PointerMoved(p));
                    for pressed in [true, false] {
                        notifies.extend(scene.tree.input(GameInput::PointerButton {
                            pos: p,
                            primary: true,
                            pressed,
                        }));
                    }
                    if notifies.is_empty() {
                        continue;
                    }
                    checked += 1;
                    if !takes && !scene.tree().yields_drag_strip(id) {
                        dragged.push(format!("{name}/{stem} {level:?}: {label} at {p:?}"));
                    }
                    // The click may have changed the page: start it again.
                    open_page(&mut scene, page);
                }
            }
            last = Some(scene);
        }
    }
    println!("{checked} strip controls checked");
    dragged.sort();
    dragged.dedup();
    assert!(
        dragged.is_empty(),
        "a press on these controls drags the window instead:
{}",
        dragged.join(
            "
"
        )
    );
}

/// The tree in `state`, rendered offscreen to `path` as a PNG.
fn shoot(state: &State, path: &Path) {
    let (_, build) = CONTENTS[state.content];
    let mut ui = eden_render::OffscreenUi::headless_with_viewports(DEMO_SIZE).expect("a device");
    let mut scene = GameScene::open(DEMO_SIZE, state.level, build).expect("the scene opens");
    // Every upload from the scene's first frame on: the content keeps the
    // ids it got (the world map's tiles, the card selection's specular), so
    // the renderer gets them all rather than a new renderer's fresh ids
    // (`UnknownUiTexture(User 1)` on the world map page).
    scene.record_uploads();
    scene.load_viewports(ui.viewports());
    scene.set_language(state.language);
    open_page(&mut scene, state.page);
    if let Some(label) = &state.resized {
        let window = resizable_windows(&scene)
            .into_iter()
            .find(|&id| overflow::frame_label(scene.tree(), id) == *label);
        if let Some(window) = window {
            for size in [Size::Grown, Size::Narrow, Size::Min] {
                resize(&mut scene, window, size);
                if size == state.size {
                    break;
                }
            }
        }
    }
    let gw = scene.frame();
    // The render targets the draw list samples (the dolls).
    scene
        .feed_viewports(ui.viewports(), &gw)
        .expect("the viewports");
    let textures = scene.take_upload_log();
    let frame = UiFrame::game_then_egui(&gw, &[], 1.0);
    let meshes = frame.meshes();
    let mut pixels = ui
        .render_segments(scene.clear(), &textures.uploads(), &frame.segments(&meshes))
        .expect("the render");
    for texel in pixels.as_chunks_mut::<4>().0 {
        texel[3] = u8::MAX;
    }
    let png = eden_render::png::rgba8_to_png(&pixels, DEMO_SIZE).expect("png");
    std::fs::write(path, png).expect("write the shot");
}

/// The census's worst cases as pictures (a real GPU and `EDEN_GAME_DAT`):
/// one PNG per distinct state, worst first, into `%TEMP%/eden-overflow-shots/`.
#[test]
#[ignore = "GPU and EDEN_GAME_DAT; writes PNGs for the census report"]
fn overflow_shots() {
    if !super::real_data::present() {
        return;
    }
    let (table, _, _) = run_census();
    let mut rows: Vec<_> = table.iter().collect();
    rows.sort_by(|a, b| b.1.px.total_cmp(&a.1.px));
    let dir = std::env::temp_dir().join("eden-overflow-shots");
    std::fs::create_dir_all(&dir).expect("the shot dir");
    let mut done: Vec<&State> = Vec::new();
    for ((window, frame, kind), row) in rows {
        if done.len() >= SHOTS {
            break;
        }
        if done.contains(&&row.state) {
            continue;
        }
        let name = format!(
            "{:02}_{}_{}_{}_l{}.png",
            done.len(),
            row.state.content_name(),
            row.stem,
            row.state.size.label(),
            row.state.language.0
        );
        shoot(&row.state, &dir.join(&name));
        println!("{name}: {window} {frame} {kind} {:.0} px", row.px);
        done.push(&row.state);
    }
}

/// "Auto Size" on for every toolbox window, on every page of every content
/// (Normal and Level3, English): every shown toolbox window takes a size on
/// both axes from the content measure, settles there (two frames in a row
/// agree, so the measure does not feed on the window's own size) and shows
/// its content with nothing past the window but [`KNOWN`]. The list (each
/// window's built and fitted size, and the measure) goes to
/// `%TEMP%/eden-auto-size.md`. Fails when a scrolling view at the near edge is
/// not counted as following (the market and packet logger walk).
#[test]
#[allow(clippy::too_many_lines, reason = "one census pass over every page")]
fn auto_size_settles_on_every_toolbox_window() {
    use eden_client::options::{PrefId, toolbox_window as f};
    use eden_ui::game::toolbox;
    if !super::real_data::present() {
        return;
    }
    let on = |p: PrefId| match p {
        PrefId::ToolboxWindow(_, f::AUTO_SIZE) => 1,
        PrefId::ToolboxWindow(_, at) => f::default(at).unwrap_or(0),
        _ => 0,
    };
    let mut rows = BTreeMap::<String, String>::new();
    let mut walking = Vec::new();
    let mut past = Vec::new();
    let mut unmeasured = Vec::new();
    let levels = [UiScaleLevel::Normal, UiScaleLevel::Level3];
    let mut last = None;
    for (level, (content, build)) in levels
        .into_iter()
        .flat_map(|l| CONTENTS.into_iter().map(move |c| (l, c)))
    {
        let name = format!("{content} {level:?}");
        let mut scene = next_scene(last.take(), level, build);
        for (page, stem) in scene.shot_pages().iter().enumerate() {
            open_page(&mut scene, page);
            let windows = toolbox::open_windows(scene.tree());
            if windows.iter().all(|&w| !scene.tree().visible(w)) {
                continue;
            }
            let before: Vec<_> = windows.iter().map(|&w| scene.tree().rect(w)).collect();
            let mut seen = Vec::new();
            for _ in 0..4 {
                toolbox::apply_layout(&mut scene.tree, on);
                hosts_frame(&mut scene);
                seen.push(
                    windows
                        .iter()
                        .map(|&w| scene.tree().rect(w))
                        .collect::<Vec<_>>(),
                );
            }
            let measured: Vec<_> = windows
                .iter()
                .map(|&w| toolbox::content_extent(&mut scene.tree, w, 0))
                .collect();
            let inks = scene.tree.paint_text_inks(&mut scene.res);
            let found = overflow::census(&mut scene.tree, &inks);
            let tree = scene.tree();
            for (i, &w) in windows.iter().enumerate() {
                if !tree.visible(w) {
                    continue;
                }
                let label = format!("{name}/{stem} {}", overflow::frame_label(tree, w));
                let at = |k: usize| seen.get(k).and_then(|s| s.get(i)).copied().flatten();
                let (r0, r2, r3) = (before.get(i).copied().flatten(), at(2), at(3));
                if r2 != r3 {
                    walking.push(format!("{label}: {r2:?} -> {r3:?}"));
                }
                let window = overflow::frame_label(tree, w);
                let stems = BTreeSet::from([*stem]);
                let over: Vec<String> = found
                    .iter()
                    .filter(|o| o.window == w)
                    .map(|o| overflow::frame_path(tree, w, o.frame))
                    .filter(|path| !KNOWN.iter().any(|k| k.matches(&window, path, &stems)))
                    .collect();
                if !over.is_empty() {
                    past.push(format!("{label}: {}", over.join(", ")));
                }
                let size = |r: Option<eden_ui::game::Rect>| {
                    r.map_or_else(|| "-".to_owned(), |r| format!("{:.0}x{:.0}", r.w, r.h))
                };
                let axis = |a: Option<f32>| a.map_or_else(|| "-".to_owned(), |v| format!("{v:.0}"));
                let [mw, mh] = measured.get(i).copied().unwrap_or([None; 2]);
                // A collapsed window shows no content (and keeps its size).
                if (mw.is_none() || mh.is_none()) && !tree.is_collapsed(w) {
                    unmeasured.push(label.clone());
                }
                rows.insert(
                    label,
                    format!("{} -> {} | {} x {}", size(r0), size(r3), axis(mw), axis(mh)),
                );
            }
        }
        last = Some(scene);
    }
    let mut text = String::from("| window | built -> auto | measured |\n|---|---|---|\n");
    for (label, sizes) in &rows {
        let _ = writeln!(text, "| {label} | {sizes} |");
    }
    let _ = writeln!(
        text,
        "\nwalking:\n{}\n\npast the window:\n{}",
        walking.join("\n"),
        past.join("\n")
    );
    let path = std::env::temp_dir().join("eden-auto-size.md");
    std::fs::write(&path, &text).expect("the table");
    println!("{} windows; table: {}", rows.len(), path.display());
    assert!(!rows.is_empty(), "no toolbox window seen");
    assert_eq!(unmeasured, Vec::<String>::new(), "no content measure");
    assert_eq!(walking, Vec::<String>::new(), "sizes still moving");
    assert_eq!(past, Vec::<String>::new(), "content past the window");
}

/// One census page, rendered offscreen as the census shots are:
/// `EDEN_SHOT_PAGE` = `content:page` (a [`CONTENTS`] name and a page stem),
/// at `EDEN_SHOT_LEVEL` (`1` Large, `2` Larger, `3` Level3, `4` Level4, else
/// Normal) in `EDEN_SHOT_LANG` (a language slot, else English), written to
/// `%TEMP%/eden-page-shot/<page>.png`.
#[test]
#[ignore = "EDEN_GAME_DAT and a device; writes a PNG for a visual check"]
fn named_page_shot() {
    let spec = std::env::var("EDEN_SHOT_PAGE").expect("EDEN_SHOT_PAGE=content:page");
    let (content, stem) = spec.split_once(':').expect("content:page");
    let level = match std::env::var("EDEN_SHOT_LEVEL").ok().as_deref() {
        Some("1") => UiScaleLevel::Large,
        Some("2") => UiScaleLevel::Larger,
        Some("3") => UiScaleLevel::Level3,
        Some("4") => UiScaleLevel::Level4,
        _ => UiScaleLevel::Normal,
    };
    let language = std::env::var("EDEN_SHOT_LANG")
        .ok()
        .and_then(|v| v.trim().parse().ok())
        .map_or(Language(0), Language);
    let content = CONTENTS
        .iter()
        .position(|(name, _)| *name == content)
        .expect("a census content");
    let scene = GameScene::open(DEMO_SIZE, level, CONTENTS[content].1).expect("EDEN_GAME_DAT");
    let page = scene
        .shot_pages()
        .iter()
        .position(|p| *p == stem)
        .expect("the page");
    drop(scene);
    let dir = std::env::temp_dir().join("eden-page-shot");
    std::fs::create_dir_all(&dir).expect("shot dir");
    let state = State {
        content,
        level,
        language,
        page,
        resized: None,
        size: Size::Min,
    };
    shoot(&state, &dir.join(format!("{stem}.png")));
}
