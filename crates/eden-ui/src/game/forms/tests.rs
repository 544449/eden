use super::*;

fn forms(text: &str) -> UiForms {
    UiForms::parse(text.as_bytes()).unwrap()
}

fn space(parent: [u32; 2]) -> FormSpace {
    FormSpace {
        parent,
        root: [1600.0, 1200.0],
        origin: [0, 0],
        safe: SafeZone::NONE,
    }
}

/// Every lock combination at design size with the spec's own size lands
/// on the spec position, except `h`/`v`, which are offsets from centre.
#[test]
fn at_design_size_every_edge_lock_is_the_identity() {
    let f = forms(
        "[F]\nDefSize=1024,768\n\
         A=10,20,100,30,lt\nB=10,20,100,30,rb\nC=10,20,100,30,lrtb\n\
         D=10,20,100,30\nE=10,20,100,30,tr\nH=10,20,100,30,hv\n",
    );
    let form = f.form("F").unwrap();
    let sp = space([1024, 768]);
    for name in ["A", "B", "C", "D", "E"] {
        let c = form.control(name).unwrap();
        let size = form_size(form, c, &sp);
        assert_eq!(size, [100, 30], "{name}");
        assert_eq!(form_position(form, c, &sp, size), [10, 20], "{name}");
    }
    let h = form.control("H").unwrap();
    assert_eq!(
        form_position(form, h, &sp, [100, 30]),
        [512 - 50 + 10, 384 - 15 + 20]
    );
}

/// The client's anchor table on a 1600 × 1200 parent.
#[test]
fn a_larger_parent_keeps_each_locked_distance() {
    let f = forms(
        "[F]\nDefSize=1024,768\n\
         R=900,700,100,40,rb\nL=10,20,100,40,lt\nN=462,364,100,40\n\
         S=0,700,1024,68,lrb\nT=10,0,50,768,tb\n",
    );
    let form = f.form("F").unwrap();
    let sp = space([1600, 1200]);
    let at = |n: &'static str| {
        let c = form.control(n).unwrap();
        let size = form_size(form, c, &sp);
        (form_position(form, c, &sp, size), size)
    };
    // r: the distance to the right edge (24) is kept.
    assert_eq!(at("R"), ([1600 - 24 - 100, 1200 - 28 - 40], [100, 40]));
    assert_eq!(at("L"), ([10, 20], [100, 40]));
    // none: the centre's offset from the screen centre is kept.
    assert_eq!(at("N"), ([800 - 512 + 462, 600 - 384 + 364], [100, 40]));
    // lr: stretched by W - D.w.
    assert_eq!(at("S"), ([0, 1200 - 68], [1024 + 576, 68]));
    // tb: stretched by H - D.h; x unlocked, so centred.
    assert_eq!(at("T"), ([800 - 512 + 10, 0], [50, 768 + 432]));
}

#[test]
fn a_stretch_is_floored_at_one_and_a_zero_size_stays_zero() {
    let f = forms("[F]\nDefSize=1024,768\nA=0,0,100,0,lr\nZ=5,5,0,0,lrtb\n");
    let form = f.form("F").unwrap();
    // 100 + 200 - 1024 < 2.
    let a = form.control("A").unwrap();
    assert_eq!(form_size(form, a, &space([200, 100])), [1, 0]);
    let z = form.control("Z").unwrap();
    assert_eq!(form_size(form, z, &space([2000, 2000])), [0, 0]);
    // The frame's own size fills a zero axis; the form minimum raises it.
    let f = forms("[F]\nDefSize=1024,768\nA=0,0,0,30,lt,120,50\n");
    let form = f.form("F").unwrap();
    let r = default_rect(
        form,
        form.control("A").unwrap(),
        &space([1024, 768]),
        [80.0, 10.0],
        [0.0; 2],
    );
    assert_eq!(r, Rect::new(0.0, 0.0, 120.0, 50.0));
}

#[test]
fn lock_s_measures_against_the_root_and_subtracts_the_origin() {
    let f = forms("[F]\nDefSize=1024,768\nA=900,700,100,40,rbs\n");
    let form = f.form("F").unwrap();
    let sp = FormSpace {
        origin: [30, 40],
        ..space([500, 500])
    };
    let a = form.control("A").unwrap();
    assert_eq!(
        form_position(form, a, &sp, [100, 40]),
        [1600 - 24 - 100 - 30, 1200 - 28 - 40 - 40]
    );
}

#[test]
fn safe_zone_insets_follow_the_locks() {
    let f = forms(
        "[F]\nDefSize=1024,768\n\
         L=10,0,100,40,lzt\nR=900,0,100,40,rzt\nB=0,700,100,40,lbz\n\
         T=0,20,100,40,ltz\nTB=0,20,100,700,ltbz\nW=0,0,1024,40,lzrzt\n",
    );
    let form = f.form("F").unwrap();
    let sp = FormSpace {
        safe: SafeZone {
            left: 0.05,
            bottom: 0.1,
            right: 0.9,
            // 0.75, not 0.8: 1200 * (1 - 0.8) is 239.99998 in f32 and
            // truncates to 239, in the client as here.
            top: 0.75,
        },
        ..space([1600, 1200])
    };
    let pos = |n: &'static str| {
        let c = form.control(n).unwrap();
        form_position(form, c, &sp, form_size(form, c, &sp))
    };
    // Insets: left 80, right 160, bottom 120, top 300.
    assert_eq!(pos("L")[0], 10 + 80);
    assert_eq!(pos("R")[0], 1600 - 24 - 100 - 160);
    assert_eq!(pos("B")[1], 1200 - 28 - 40 - 120);
    assert_eq!(pos("T")[1], 20 + 300);
    // `tb` with `bz` adds the TOP inset: as written.
    assert_eq!(pos("TB")[1], 20 + 300);
    let w = form.control("W").unwrap();
    assert_eq!(form_size(form, w, &sp)[0], 1024 + 576 - 80 - 160);
}

#[test]
fn contain_letterboxes_and_skips_centring_at_unit_scale() {
    let f = forms(
        "[F]\nDefSize=400,300\nScaleMode=contain\n\
         A=100,50,40,20\nH=10,50,40,20,h\n",
    );
    let form = f.form("F").unwrap();
    // k = min(800/400, 900/300) = 2; letterbox x 0, y (900 - 600)/2.
    let sp = space([800, 900]);
    let a = form.control("A").unwrap();
    assert_eq!(form_size(form, a, &sp), [80, 40]);
    assert_eq!(form_position(form, a, &sp, [80, 40]), [200, 150 + 100]);
    let h = form.control("H").unwrap();
    // h: (200 - 20 + 10) * 2.
    assert_eq!(form_position(form, h, &sp, [80, 40])[0], 380);
    // k == 1: the h term is skipped, the given x kept.
    let sp = space([400, 500]);
    assert_eq!(form_position(form, h, &sp, [40, 20]), [10, 100 + 50]);
    assert_eq!(anchor_flags(form, h), 0);
}

#[test]
fn a_zero_def_size_under_contain_keeps_the_controls_position() {
    let f = forms("[F]\nScaleMode=contain\nA=7,9,40,20\n");
    let form = f.form("F").unwrap();
    let a = form.control("A").unwrap();
    let sp = space([800, 600]);
    assert_eq!(form_size(form, a, &sp), [0, 0]);
    assert_eq!(form_position(form, a, &sp, [0, 0]), [7, 9]);
}

#[test]
fn lock_letters_map_to_frame_edges() {
    use frame_flags as ff;
    let f = forms("[F]\nDefSize=1,1\nA=0,0,1,1,lrtb\nB=0,0,1,1,rbz\nC=0,0,1,1,hvs\n");
    let form = f.form("F").unwrap();
    let fl = |n: &'static str| anchor_flags(form, form.control(n).unwrap());
    assert_eq!(fl("A"), ff::LEFT | ff::RIGHT | ff::TOP | ff::BOTTOM);
    assert_eq!(fl("B"), ff::RIGHT | ff::BOTTOM);
    assert_eq!(fl("C"), 0);
}

// ---- on the tree ------------------------------------------------------

use crate::game::tree::{control::Control, control::FrameView, spec::Nonclient};
use crate::game::{DrawList, Resources, ScaleInputs, UiScale, UiScaleLevel};

#[derive(Debug)]
struct Blank;

impl Control for Blank {
    fn draw(&self, _: &FrameView<'_>, _: &mut DrawList, _: &mut Resources) {}
}

fn tree() -> Tree {
    crate::game::test_support::stepped_tree([1600, 900])
}

const DIALOGS: &str = "[Dlg]\nDefSize=1024,768\nBox=600,60,300,500,tr,240,150\n\
    [Box]\nDefSize=300,500\nOk=190,460,100,24,rb\nList=10,40,280,410,lrtb,200,300\nNobody=0,0,1,1\n";

#[test]
fn a_form_window_takes_its_default_rect_anchor_and_minimum() {
    let f = forms(DIALOGS);
    let mut t = tree();
    let root = t.root();
    let screen = t.rect(root).unwrap();
    let mut spec = FrameSpec::new(Rect::new(0.0, 0.0, 10.0, 10.0), Box::new(Blank));
    spec.nonclient = Some(Nonclient::new(
        Rect::new(0.0, 0.0, 0.0, 20.0),
        crate::game::window_styles::WindowKind::Toolbox,
        [0.0, 0.0],
    ));
    let w = add_form_window(
        &mut t,
        root,
        spec,
        f.form("Dlg").unwrap(),
        "BOX",
        SafeZone::NONE,
    )
    .unwrap();
    let r = t.rect(w).unwrap();
    // tr: 124 from the right and 60 from the top, at the spec's size.
    assert_eq!(r, Rect::new(screen.w - 124.0 - 300.0, 60.0, 300.0, 500.0));

    let missing = FrameSpec::new(Rect::default(), Box::new(Blank));
    assert!(
        add_form_window(
            &mut t,
            root,
            missing,
            f.form("Dlg").unwrap(),
            "Nope",
            SafeZone::NONE
        )
        .is_err()
    );
}

/// The demo's NPC dialog: retail `[GmView-Dialog] NPCInteract` (no locks,
/// no size, min height 100): the native size, centred, at least 100 tall.
/// Children are placed in the parent's CONTENT area: a 300 × 500 window
/// with a `[5, 32, 5, 5]` inset has 290 × 463 of content.
#[test]
fn children_are_placed_in_the_parent_content_area() {
    let f = forms(DIALOGS);
    let mut t = tree();
    let root = t.root();
    let w = t.add(
        root,
        FrameSpec::new(Rect::new(0.0, 0.0, 300.0, 500.0), Box::new(Blank)),
    );
    t.set_content_inset(w, [5.0, 32.0, 5.0, 5.0]);
    let ok = t.add(w, FrameSpec::new(Rect::default(), Box::new(Blank)));
    t.set_identity(ok, None, Some("Ok"));
    bind_children(&mut t, w, f.form("Box").unwrap(), SafeZone::NONE);
    // rb: 290 + 100 + 190 - 300 - 100 = 180, 463 + 24 + 460 - 500 - 24 =
    // 423, content-relative; the tree adds the inset's left and top.
    assert_eq!(
        t.rect(ok).unwrap(),
        Rect::new(180.0 + 5.0, 423.0 + 32.0, 100.0, 24.0)
    );
    // Edge anchors re-resolve against the content either way; `contain`
    // does not (k depends on the size), so it shows which size was used:
    // k = min(290/300, 463/500) = 0.926 -> 92 × 92 at ((290 - 277.8)/2, 0).
    let f = forms("[Cnt]\nDefSize=300,500\nScaleMode=contain\nA=0,0,100,100\n");
    let a = t.add(w, FrameSpec::new(Rect::default(), Box::new(Blank)));
    t.set_identity(a, None, Some("A"));
    bind_children(&mut t, w, f.form("Cnt").unwrap(), SafeZone::NONE);
    assert_eq!(t.rect(a).unwrap(), Rect::new(6.0 + 5.0, 32.0, 92.0, 92.0));
}

#[test]
fn the_npc_interact_line_centres_the_native_size() {
    let f = forms(
        "[GmView-Dialog]\nDefSize=                    1024,  768\n\
         NPCInteract=     512,  384,    0,    0,   ,   0, 100\n",
    );
    let form = f.form("GmView-Dialog").unwrap();
    let mut t = tree();
    let root = t.root();
    let screen = t.rect(root).unwrap();
    let spec = FrameSpec::new(Rect::new(0.0, 0.0, 320.0, 60.0), Box::new(Blank));
    let w = add_form_window(&mut t, root, spec, form, "NPCInteract", SafeZone::NONE).unwrap();
    let r = t.rect(w).unwrap();
    let half = |v: Unit| (v * 0.5).trunc();
    assert_eq!(
        r,
        Rect::new(half(screen.w) - 160.0, half(screen.h) - 50.0, 320.0, 100.0)
    );
    assert_eq!(bind_children(&mut t, w, form, SafeZone::NONE), []);
}

/// The rect build keeps a native size's fraction (the client: the size
/// stays `f32`); only the position math sees it truncated. A truncated
/// width is narrower than the text that measured it, and the text wraps
/// (the loading screen's `ServerIp`).
#[test]
fn a_native_size_keeps_its_fraction() {
    /// A text's measured size: not whole units.
    const NATIVE: [Unit; 2] = [47.6, 13.4];
    let f = forms("[Loading]\nDefSize=1024,768\nServerIp=5,5,0,0,lt\nRight=1019,5,0,0,rt\n");
    let form = f.form("Loading").unwrap();
    let space = FormSpace {
        parent: [1024, 768],
        root: [1024.0, 768.0],
        origin: [0, 0],
        safe: SafeZone::NONE,
    };
    let ctl = |name: &'static str| form.control(name).unwrap();
    let r = default_rect(form, ctl("ServerIp"), &space, NATIVE, [0.0; 2]);
    assert_eq!(r, Rect::new(5.0, 5.0, NATIVE[0], NATIVE[1]));
    // Lock `r`: `W + s.w + s.x − D.w − fs.w` with `fs.w` truncated to 47.
    let r = default_rect(form, ctl("Right"), &space, NATIVE, [0.0; 2]);
    assert_eq!((r.x, r.w), (1019.0 - 47.0, NATIVE[0]));
}

// ---- whole screens -------------------------------------------------------

/// A made-up screen with the parts, the locks and the native sizes of
/// `[UiCharSelect]` (the retail test below reads the real one).
const SCREEN: &str = "[Screen]\nDefSize=1000,750\n\
    CharCreate=752,700,110,30,rzb\nCharDelete=870,700,110,30,rzb\n\
    CharRename=248,700,110,30,lzb\nEditAcct=130,700,110,30,lzb\n\
    Logout=12,700,110,30,lzb\nPlay=634,700,110,30,rzb\n\
    Selector=0,500,1000,250,lrb\nSlotCount=0,690,1000,0,lbr\n\
    Sort=14,6,210,0,lzt\nStatusOverride=790,0,210,34,rzt\n\
    TxtAcctRestrict=350,375,280,0,\n";

/// The screen's children and their native sizes (a zero form axis takes it).
const CHILDREN: [(&str, [Unit; 2]); 11] = [
    ("CharCreate", [0.0; 2]),
    ("CharDelete", [0.0; 2]),
    ("CharRename", [0.0; 2]),
    ("EditAcct", [0.0; 2]),
    ("Logout", [0.0; 2]),
    ("Play", [0.0; 2]),
    ("Selector", [0.0; 2]),
    ("SlotCount", [0.0, 16.0]),
    ("Sort", [0.0, 20.0]),
    ("StatusOverride", [0.0; 2]),
    ("TxtAcctRestrict", [0.0, 30.0]),
];

/// Retail-shaped device sizes: wide, 720p, 4:3, the 0.9 small-screen
/// branch, and the fit branch (forced `Small`).
const DEVICES: [[u32; 2]; 5] = [
    [1920, 1080],
    [1280, 720],
    [1024, 768],
    [800, 600],
    [640, 480],
];

fn scale_at(level: UiScaleLevel, device: [u32; 2]) -> UiScale {
    UiScale::new(
        ScaleInputs::desktop(level),
        &crate::game::test_support::stepped_heights(),
        device,
    )
}

/// A root-filling screen frame with the named children, before placement.
fn screen(scale: UiScale) -> (Tree, FrameId, Vec<FrameId>) {
    use crate::game::layout::frame_flags as ff;
    let mut t = Tree::new(scale);
    let root = t.root();
    let r = t.rect(root).unwrap();
    let s = t.add_anchored(
        root,
        FrameSpec::new(Rect::new(0.0, 0.0, r.w, r.h), Box::new(Blank)),
        ff::LEFT | ff::RIGHT | ff::TOP | ff::BOTTOM,
    );
    let kids = CHILDREN
        .iter()
        .map(|&(name, [w, h])| {
            let c = t.add(
                s,
                FrameSpec::new(Rect::new(0.0, 0.0, w, h), Box::new(Blank)),
            );
            t.set_identity(c, None, Some(name));
            c
        })
        .collect();
    (t, s, kids)
}

/// Each child's rect as [`SCREEN`]'s rows put it on a
/// `W × H` screen (`W`, `H` the truncated root; `u32` halvings).
fn expected(w: Unit, h: Unit) -> [Rect; 11] {
    let (wi, hi) = (w.trunc(), h.trunc());
    let half = |v: Unit| (v * 0.5).trunc();
    // An `r` button keeps 1000 - x - 110 to the right edge; `b` keeps
    // 750 - 700 - 30 = 20 to the bottom.
    let right = |x: Unit| Rect::new(wi - (1000.0 - x - 110.0) - 110.0, hi - 50.0, 110.0, 30.0);
    let left = |x: Unit| Rect::new(x, hi - 50.0, 110.0, 30.0);
    [
        right(752.0),
        right(870.0),
        left(248.0),
        left(130.0),
        left(12.0),
        right(634.0),
        Rect::new(0.0, hi - 250.0, wi, 250.0),
        Rect::new(0.0, hi - 60.0 - 16.0, wi, 16.0),
        Rect::new(14.0, 6.0, 210.0, 20.0),
        Rect::new(wi - 210.0, 0.0, 210.0, 34.0),
        // Unlocked: the centre's offset from the screen centre is kept.
        Rect::new(
            half(wi) - 500.0 + 350.0 + 140.0 - 140.0,
            half(hi) - 15.0,
            280.0,
            30.0,
        ),
    ]
}

fn assert_near(got: Rect, want: Rect, tol: Unit, what: &str) {
    let d = [
        got.x - want.x,
        got.y - want.y,
        got.w - want.w,
        got.h - want.h,
    ];
    assert!(
        d.iter().all(|v| v.abs() <= tol),
        "{what}: {got:?} vs {want:?}"
    );
}

#[test]
fn the_char_select_form_places_every_child_at_every_ui_size() {
    let f = forms(SCREEN);
    for level in UiScaleLevel::ALL {
        for device in DEVICES {
            let scale = scale_at(level, device);
            let (mut t, scr, kids) = screen(scale);
            let bound = place_form(&mut t, scr, &f, "Screen", SafeZone::NONE).unwrap();
            assert_eq!(bound.len(), kids.len(), "{level:?} {device:?}");
            let [w, h] = scale.screen;
            for ((kid, want), (name, _)) in kids.iter().zip(expected(w, h)).zip(CHILDREN) {
                let what = format!("{name} {level:?} {device:?}");
                assert_near(t.rect(*kid).unwrap(), want, 1e-3, &what);
            }
        }
    }
}

/// A UI-scale change: the anchors keep each child within one frame unit
/// of the client's rect; placing again lands on it exactly.
#[test]
fn a_scale_change_follows_within_a_unit_and_a_second_place_is_exact() {
    let f = forms(SCREEN);
    let (mut t, scr, kids) = screen(scale_at(UiScaleLevel::Normal, [1920, 1080]));
    place_form(&mut t, scr, &f, "Screen", SafeZone::NONE).unwrap();
    for level in UiScaleLevel::ALL {
        let scale = scale_at(level, [1920, 1080]);
        t.set_scale(scale);
        let [w, h] = scale.screen;
        for (kid, want) in kids.iter().zip(expected(w, h)) {
            assert_near(
                t.rect(*kid).unwrap(),
                want,
                1.0,
                &format!("{level:?} anchored"),
            );
        }
        place_form(&mut t, scr, &f, "Screen", SafeZone::NONE).unwrap();
        for (kid, want) in kids.iter().zip(expected(w, h)) {
            assert_near(
                t.rect(*kid).unwrap(),
                want,
                1e-3,
                &format!("{level:?} placed"),
            );
        }
    }
}

/// The `z` letters on the screen's edges. `z` insets only the edge letter
/// before it, so `lzb` / `lzt` move right by the left
/// inset and `rzb` / `rzt` left by the right inset, and none of them moves
/// in y. `lrb` (the ring band) has no `z`.
#[test]
fn the_safe_zone_insets_only_the_z_edges() {
    let f = forms(SCREEN);
    let scale = scale_at(UiScaleLevel::Normal, [1600, 1200]);
    let (mut t, scr, kids) = screen(scale);
    let safe = SafeZone {
        left: 0.05,
        bottom: 0.1,
        right: 0.9,
        top: 0.75,
    };
    place_form(&mut t, scr, &f, "Screen", safe).unwrap();
    // Insets on 1600 × 1200: left 80, right 160, bottom 120, top 300.
    let at = |name: &str| {
        let i = CHILDREN.iter().position(|(n, _)| *n == name).unwrap();
        t.rect(kids[i]).unwrap()
    };
    let want = expected(1600.0, 1200.0);
    let moved = |r: Rect, dx: Unit, dy: Unit| Rect::new(r.x + dx, r.y + dy, r.w, r.h);
    assert_near(at("Play"), moved(want[5], -160.0, 0.0), 1e-3, "Play");
    assert_near(at("Logout"), moved(want[4], 80.0, 0.0), 1e-3, "Logout");
    assert_near(at("Sort"), moved(want[8], 80.0, 0.0), 1e-3, "Sort");
    assert_near(
        at("StatusOverride"),
        moved(want[9], -160.0, 0.0),
        1e-3,
        "Status",
    );
    assert_near(at("Selector"), want[6], 1e-3, "Selector");
}

#[test]
fn an_unknown_form_places_nothing() {
    let f = forms(SCREEN);
    let (mut t, scr, kids) = screen(scale_at(UiScaleLevel::Normal, [1920, 1080]));
    let before: Vec<_> = kids.iter().map(|&k| t.rect(k)).collect();
    assert_eq!(
        place_form(&mut t, scr, &f, "ScreenX", SafeZone::NONE),
        Err(NoSuchForm)
    );
    let after: Vec<_> = kids.iter().map(|&k| t.rect(k)).collect();
    assert_eq!(before, after);
    assert_eq!(NoSuchForm.to_string(), "the forms file has no such form");
}

/// The real forms file: `[UiCharSelect]`'s Play and Selector rows, and the
/// screen places at every UI size, Play at its distance from the corner; the login forms are there with the `DefSize`s their children
/// are laid out in.
#[test]
#[ignore = "requires the real Gw.dat; set EDEN_REQUIRE_GAME_DAT=1 to make a skip a failure"]
fn the_retail_screens_place_at_every_ui_size() {
    let required = std::env::var("EDEN_REQUIRE_GAME_DAT").is_ok_and(|v| v == "1");
    let Some(dat) = eden_core::retail::game_dat_path() else {
        assert!(
            !required,
            "EDEN_REQUIRE_GAME_DAT=1 but EDEN_GAME_DAT is not set"
        );
        println!("SKIPPED -- NOT A PASS: EDEN_GAME_DAT not set");
        return;
    };
    let f = match UiForms::open(&dat) {
        Ok(f) => f,
        Err(error) => {
            assert!(
                !required,
                "EDEN_REQUIRE_GAME_DAT=1 and UiForms::open failed: {error}"
            );
            println!("SKIPPED -- NOT A PASS: UiForms::open failed ({error}).");
            return;
        }
    };
    let cs = f.form("UiCharSelect").unwrap();
    assert_eq!(cs.def_size, [1024, 768]);
    let row = |n: &'static str| {
        let c = cs.control(n).unwrap();
        (c.pos, c.size, c.locks)
    };
    assert_eq!(
        row("Play"),
        (
            [652, 734],
            [120, 32],
            locks::RIGHT | locks::RIGHT_SAFE | locks::BOTTOM
        )
    );
    assert_eq!(
        row("Selector"),
        (
            [0, 480],
            [1024, 288],
            locks::LEFT | locks::RIGHT | locks::BOTTOM
        )
    );
    for level in UiScaleLevel::ALL {
        let scale = scale_at(level, [1920, 1080]);
        let (mut t, scr, kids) = screen(scale);
        let bound = place_form(&mut t, scr, &f, "UiCharSelect", SafeZone::NONE).unwrap();
        assert_eq!(bound.len(), kids.len());
        let [w, h] = scale.screen;
        let play = CHILDREN.iter().position(|(n, _)| *n == "Play").unwrap();
        let want = Rect::new(w.trunc() - 372.0, h.trunc() - 34.0, 120.0, 32.0);
        let got = t.rect(kids[play]).unwrap();
        assert_near(got, want, 1e-3, &format!("{level:?}"));
    }
    for (name, size) in [
        ("ActFrLogin", [1024, 768]),
        ("ActDlgLogin", [410, 338]),
        ("ActDlgLoginMobile", [410, 238]),
        ("ActCtlLogin", [300, 100]),
        ("ActDlgAuth", [390, 249]),
    ] {
        assert_eq!(f.form(name).map(|x| x.def_size), Some(size), "{name}");
    }
}

/// The content rect is the frame rect less the client border, and children
/// resolve in it. The login dialog: border `{l 14, b 16, r 14, t 10}` y-up, so
/// a 428 × 356 frame around a made-up form of 400 × 330. Its `lt` children sit
/// inside the border.
#[test]
fn a_skinned_dialog_places_its_children_inside_its_client_border() {
    let f = forms(
        "[Login]\nDefSize=400,330\nLogin=0,0,0,0,lt\nBtnLogin=0,140,90,0,lt\n\
         DrpTerritory=270,12,0,0,lt\n",
    );
    let mut t = tree();
    let root = t.root();
    let dlg = t.add(
        root,
        FrameSpec::new(Rect::new(91.0, 200.0, 428.0, 356.0), Box::new(Blank)),
    );
    // Top-down `[left, top, right, bottom]` of the y-up `{14, 16, 14, 10}`.
    t.set_content_inset(dlg, [14.0, 10.0, 14.0, 16.0]);
    assert_eq!(t.content_size(dlg).map(trunc_u), [400, 330]);
    let kid = |t: &mut Tree, name: &'static str, w: Unit, h: Unit| {
        let c = t.add(
            dlg,
            FrameSpec::new(Rect::new(0.0, 0.0, w, h), Box::new(Blank)),
        );
        t.set_identity(c, None, Some(name));
        c
    };
    let panel = kid(&mut t, "Login", 300.0, 100.0);
    let btn = kid(&mut t, "BtnLogin", 0.0, 32.0);
    let drop = kid(&mut t, "DrpTerritory", 110.0, 20.0);
    place_form(&mut t, dlg, &f, "Login", SafeZone::NONE).unwrap();
    assert_eq!(t.rect(panel).unwrap(), Rect::new(14.0, 10.0, 300.0, 100.0));
    assert_eq!(t.rect(btn).unwrap(), Rect::new(14.0, 150.0, 90.0, 32.0));
    assert_eq!(t.rect(drop).unwrap(), Rect::new(284.0, 22.0, 110.0, 20.0));
    let abs = t.abs_rect(btn).unwrap();
    assert_eq!((abs.x, abs.y), (91.0 + 14.0, 200.0 + 150.0));
}

#[test]
fn children_bind_by_name_and_follow_a_resize() {
    let f = forms(DIALOGS);
    let mut t = tree();
    let root = t.root();
    let w = t.add(
        root,
        FrameSpec::new(Rect::new(0.0, 0.0, 300.0, 500.0), Box::new(Blank)),
    );
    let ok = t.add(w, FrameSpec::new(Rect::default(), Box::new(Blank)));
    t.set_identity(ok, None, Some("ok"));
    let list = t.add(w, FrameSpec::new(Rect::default(), Box::new(Blank)));
    t.set_identity(list, None, Some("List"));
    let bound = bind_children(&mut t, w, f.form("Box").unwrap(), SafeZone::NONE);
    assert_eq!(bound, vec![ok, list]);
    assert_eq!(t.rect(ok).unwrap(), Rect::new(190.0, 460.0, 100.0, 24.0));
    assert_eq!(t.rect(list).unwrap(), Rect::new(10.0, 40.0, 280.0, 410.0));

    // Grow the window: `rb` keeps its corner distance, `lrtb` stretches.
    t.set_rect(w, Rect::new(0.0, 0.0, 400.0, 600.0));
    assert_eq!(t.rect(ok).unwrap(), Rect::new(290.0, 560.0, 100.0, 24.0));
    assert_eq!(t.rect(list).unwrap(), Rect::new(10.0, 40.0, 380.0, 510.0));

    // Shrink below List's SizeMin 200 × 300: the form minimum holds on
    // every relayout, not only at the first placement (the rect build step 3).
    // The tree keeps the left and bottom edges as it raises (y-up origin).
    t.set_rect(w, Rect::new(0.0, 0.0, 200.0, 300.0));
    assert_eq!(t.rect(list).unwrap(), Rect::new(10.0, -50.0, 200.0, 300.0));
}
