//! The toolbox windows' place over a synthetic tree.

#![allow(clippy::unwrap_used)]

use super::{key, place};
use crate::game::tree::spec::Nonclient;
use crate::game::widgets::window_frame::{Window, style};
use crate::game::window_styles::WindowKind;
use crate::game::{FrameId, FrameSpec, Rect, ScaleInputs, TextSource, Tree, UiScale};
use crate::game::{UiScaleLevel, ui_art::RichText};

fn tree(screen: [u32; 2]) -> Tree {
    crate::game::test_support::tree(screen)
}

/// A resizable captioned window at `rect`, placed as a toolbox window.
fn open(t: &mut Tree, rect: Rect) -> FrameId {
    open_captioned(t, rect, 20.0)
}

/// [`open`] with a caption `caption` high.
fn open_captioned(t: &mut Tree, rect: Rect, caption: f32) -> FrameId {
    let style = style::CAPTION | style::BUTTON_AREA | style::resizable([true, true]);
    let mut spec = FrameSpec::new(
        rect,
        Box::new(Window::new(
            RichText::from_text("T"),
            TextSource::Runtime,
            style,
            [0; 4],
        )),
    );
    spec.nonclient = Some(Nonclient::new(
        Rect::new(0.0, 0.0, 0.0, caption),
        WindowKind::Toolbox,
        [50.0, 50.0],
    ));
    let root = t.root();
    let id = t.add(root, spec);
    place(t, id, key::TRADE);
    id
}

/// A moved and resized window reopens where it was left, at its size.
/// Fails when `place` skips the key (the default rect). The GWToolbox windows'
/// one rule (`ImGui`'s auto-fit): a rect that fits stays; one past the edge
/// moves back inside the safe padding; one larger than the room is cut to it
/// less the padding each side, at both sizes (the padding grows with the
/// interface). Fails without the padding or without the cut.
#[test]
fn fit_in_cuts_and_moves_a_window_inside_the_safe_padding() {
    use super::{SAFE_AREA_PX, fit_in};
    let area = Rect::new(0.0, 0.0, 600.0, 400.0);
    let t = tree([1280, 800]);
    let s = *t.scale();
    let pad = SAFE_AREA_PX / crate::game::text_size::gwtb_unit(&s);
    let fits = Rect::new(9.0, 40.0, 200.0, 100.0);
    assert_eq!(fit_in(fits, area, &s), fits);
    let past = fit_in(Rect::new(500.0, 350.0, 200.0, 100.0), area, &s);
    assert_eq!(
        past,
        Rect::new(600.0 - pad - 200.0, 400.0 - pad - 100.0, 200.0, 100.0)
    );
    let wide = fit_in(Rect::new(9.0, 40.0, 900.0, 100.0), area, &s);
    assert_eq!(wide, Rect::new(pad, 40.0, 600.0 - 2.0 * pad, 100.0));
    let big = Tree::new(UiScale::new(
        ScaleInputs::desktop(UiScaleLevel::Level4),
        &crate::game::test_support::heights(),
        [1280, 800],
    ));
    let s4 = *big.scale();
    let pad4 = SAFE_AREA_PX / crate::game::text_size::gwtb_unit(&s4);
    let wide4 = fit_in(Rect::new(9.0, 40.0, 900.0, 100.0), area, &s4);
    assert!((wide4.w - (600.0 - 2.0 * pad4)).abs() < 1e-3, "{wide4:?}");
    assert!(pad > 0.0 && pad4 > 0.0);
}

/// Every top-level GWToolbox window keeps the safe padding: a drag past the
/// screen's corner and a saved row past the screen stop `pad` inside each
/// edge; a client window still reaches the edge (`tree` tests). Fails when
/// `Tree::keep_area` is the plain screen for a toolbox window.
#[test]
fn a_toolbox_window_keeps_the_safe_padding() {
    let mut t = tree([1280, 800]);
    let w = open(&mut t, Rect::new(200.0, 100.0, 400.0, 300.0));
    let area = t.keep_area(w);
    let [sw, sh] = t.scale().screen;
    assert!(area.x > 0.0 && (area.right() - (sw - area.x)).abs() < 1e-3);
    t.set_window_rect(w, Rect::new(1100.0, 700.0, 400.0, 300.0));
    let r = t.rect(w).unwrap();
    assert!((r.right() - area.right()).abs() < 1e-3, "{r:?}");
    assert!((r.bottom() - area.bottom()).abs() < 1e-3, "{r:?}");
    // A caption drag towards the top-left corner.
    let at = [r.x + 100.0, r.y + 5.0];
    crate::game::test_support::drag(&mut t, at, [0.0, 0.0]);
    let r = t.rect(w).unwrap();
    assert!(
        (r.x - area.x).abs() < 1e-3 && (r.y - area.y).abs() < 1e-3,
        "{r:?} in {area:?} of {sw}x{sh}"
    );
}

#[test]
fn a_toolbox_window_reopens_at_its_saved_place_and_size() {
    let mut t = tree([1280, 800]);
    let first = Rect::new(320.0, 160.0, 400.0, 300.0);
    let w = open(&mut t, first);
    assert_eq!(t.rect(w), Some(first));
    let moved = Rect::new(100.0, 50.0, 520.0, 420.0);
    t.set_window_rect(w, moved);
    t.remove(w);
    let again = open(&mut t, first);
    assert_eq!(t.rect(again), Some(moved), "position and size");
}

/// A window opened (or restored) past the screen's edge is pulled fully on
/// screen. Fails without `keep_window_in_view`.
#[test]
fn a_toolbox_window_opens_fully_on_screen() {
    let mut t = tree([640, 400]);
    let w = open(&mut t, Rect::new(320.0, 160.0, 400.0, 300.0));
    let r = t.rect(w).unwrap();
    let screen = t.scale().screen;
    assert!(r.x >= 0.0 && r.x + r.w <= screen[0] + 1e-3, "{r:?}");
    assert!(r.y >= 0.0 && r.y + r.h <= screen[1] + 1e-3, "{r:?}");
}

/// A saved size larger than a smaller screen (a lower resolution or a
/// larger interface scale) is shrunk to it and kept on screen, not dropped.
#[test]
fn a_saved_size_larger_than_the_screen_is_shrunk_to_it() {
    let mut t = tree([1280, 800]);
    let w = open(&mut t, Rect::new(320.0, 160.0, 400.0, 300.0));
    t.set_window_rect(w, Rect::new(10.0, 10.0, 1200.0, 760.0));
    t.remove(w);
    t.set_scale(*tree([640, 400]).scale());
    let again = open(&mut t, Rect::new(320.0, 160.0, 400.0, 300.0));
    let r = t.rect(again).unwrap();
    let screen = t.scale().screen;
    assert!(r.w <= screen[0] + 1e-3 && r.h <= screen[1] + 1e-3, "{r:?}");
    assert!(r.x >= 0.0 && r.y >= 0.0, "{r:?}");
    assert!(r.w > 400.0, "the saved size, shrunk, not the default");
}

/// A least size past the screen holds no window off it: as the client cuts
/// a dialog's rect at the screen, the window is cut to the screen, at its
/// left-top. Fails when the least size is not cut at the screen.
#[test]
fn a_least_size_past_the_screen_is_cut_to_it() {
    let mut t = tree([1280, 800]);
    let w = open(&mut t, Rect::new(100.0, 50.0, 1000.0, 700.0));
    t.set_min_size(w, [950.0, 650.0]);
    t.set_scale(*tree([640, 400]).scale());
    let screen = t.scale().screen;
    assert!(screen[0] < 950.0 && screen[1] < 650.0, "{screen:?}");
    super::keep_on_screen(&mut t, w);
    let r = t.rect(w).unwrap();
    // The screen less the safe padding (`Tree::keep_area`).
    let area = t.keep_area(w);
    assert!(area.x > 0.0 && area.w < screen[0], "{area:?}");
    assert!(
        (r.w - area.w).abs() < 1e-3 && (r.h - area.h).abs() < 1e-3,
        "{r:?}"
    );
    assert!(
        (r.x - area.x).abs() < 1e-3 && (r.y - area.y).abs() < 1e-3,
        "{r:?}"
    );
}

/// "Global Alpha" reaches every toolbox window, clamped
/// to GWToolbox's 0.20..=1.00, and no other window. Fails when the key range is
/// dropped (every window).
#[test]
fn global_alpha_sets_the_toolbox_windows_opacity_only() {
    let mut t = tree([1280, 800]);
    let tb = open(&mut t, Rect::new(10.0, 10.0, 200.0, 150.0));
    let root = t.root();
    let other = t.add(
        root,
        FrameSpec::new(
            Rect::new(300.0, 10.0, 100.0, 100.0),
            Box::new(Window::new(
                RichText::from_text("C"),
                TextSource::Runtime,
                0,
                [0; 4],
            )),
        ),
    );
    super::set_alpha(&mut t, 50);
    assert!((t.opacity(tb) - 0.5).abs() < 1e-6);
    assert!(
        (t.opacity(other) - 1.0).abs() < 1e-6,
        "not a toolbox window"
    );
    super::set_alpha(&mut t, 5);
    assert!((t.opacity(tb) - 0.2).abs() < 1e-6, "clamped");
    super::set_alpha(&mut t, 100);
    assert!((t.opacity(tb) - 1.0).abs() < 1e-6);
}

/// Records whether it was drawn with the toolbox look.
#[derive(Debug)]
struct LookProbe(std::rc::Rc<std::cell::Cell<Option<bool>>>);

impl crate::game::Control for LookProbe {
    fn kind(&self) -> &'static str {
        "look_probe"
    }

    fn draw(
        &self,
        _: &crate::game::FrameView<'_>,
        out: &mut crate::game::DrawList,
        _: &mut crate::game::Resources,
    ) {
        self.0.set(Some(out.toolbox_look()));
    }

    fn event(
        &mut self,
        _: &crate::game::FrameView<'_>,
        _: crate::game::FrameEvent,
    ) -> Option<crate::game::Notify> {
        None
    }
}

/// A control inside a toolbox window draws
/// with the toolbox look (ink-centred labels and edit text); one beside it
/// on the root, as the client's screens, does not, and the look ends with
/// the window's subtree. Fails when the paint walk does not set it.
#[test]
fn only_toolbox_windows_draw_with_the_toolbox_look() {
    let mut t = tree([1280, 800]);
    let w = open(&mut t, Rect::new(100.0, 100.0, 300.0, 200.0));
    let inside = std::rc::Rc::new(std::cell::Cell::new(None));
    let outside = std::rc::Rc::new(std::cell::Cell::new(None));
    t.add(
        w,
        FrameSpec::new(
            Rect::new(10.0, 30.0, 50.0, 20.0),
            Box::new(LookProbe(inside.clone())),
        ),
    );
    let root = t.root();
    t.add(
        root,
        FrameSpec::new(
            Rect::new(600.0, 100.0, 50.0, 20.0),
            Box::new(LookProbe(outside.clone())),
        ),
    );
    let mut res = crate::game::test_support::resources();
    let _ = t.frame(&mut res);
    assert_eq!(inside.get(), Some(true));
    assert_eq!(outside.get(), Some(false));
}

/// `get` for slot 0 (Trade) with `fields` set,
/// every other setting at its default.
fn layout_prefs(fields: &[(u8, u32)]) -> impl Fn(eden_client::options::PrefId) -> u32 + '_ {
    use eden_client::options::{PrefId, toolbox_window};
    move |p| match p {
        PrefId::ToolboxWindow(slot, field) => fields
            .iter()
            .find(|&&(f, _)| slot == 0 && f == field)
            .map_or_else(|| toolbox_window::default(field).unwrap_or(0), |&(_, v)| v),
        _ => 0,
    }
}

/// Catches "Show titlebar" off still drawing or taking presses in the title
/// strip, keeping the close box, or still collapsing; or the close box alone
/// not going.
#[test]
fn toolbox_layout_hides_the_titlebar_and_the_close_box() {
    use crate::game::tree::control::Control as _;
    use eden_client::options::toolbox_window as f;
    let mut t = tree([1280, 800]);
    let w = open(&mut t, Rect::new(200.0, 100.0, 400.0, 300.0));
    let size = [400.0, 300.0];
    super::apply_layout(&mut t, layout_prefs(&[]));
    assert!(!t.is_titleless(w));
    assert!(
        t.window_chrome_mut(w).unwrap().escape_point(size).is_some(),
        "close box"
    );
    // The close box alone.
    super::apply_layout(&mut t, layout_prefs(&[(f::CLOSE, 0)]));
    assert!(!t.is_titleless(w));
    assert!(
        t.window_chrome_mut(w).unwrap().escape_point(size).is_none(),
        "no close box"
    );
    super::apply_layout(&mut t, layout_prefs(&[]));
    assert!(
        t.window_chrome_mut(w).unwrap().escape_point(size).is_some(),
        "back"
    );
    // No title bar: no strip, no close box, no collapse.
    assert!(t.set_collapsed(w, true));
    super::apply_layout(&mut t, layout_prefs(&[(f::TITLEBAR, 0)]));
    assert!(t.is_titleless(w));
    assert!(!t.is_collapsed(w), "restored");
    assert!(
        !t.set_collapsed(w, true),
        "no collapse without the title bar"
    );
    assert!(t.window_chrome_mut(w).unwrap().escape_point(size).is_none());
    let strip = [
        300.0,
        100.0 + crate::game::widgets::window_frame::CAPTION_STRIP - 5.0,
    ];
    assert!(
        !t.hit_path(strip).contains(&w),
        "the strip is not the window's"
    );
    assert!(t.hit_path([300.0, 250.0]).contains(&w), "the body is");
    super::apply_layout(&mut t, layout_prefs(&[]));
    assert!(!t.is_titleless(w));
    assert!(t.hit_path(strip).contains(&w));
    assert!(t.set_collapsed(w, true), "collapses again");
}

/// Catches "Auto Size" leaving the window's size or grips alone, sizing below
/// its least size, or not giving its own axes back.
#[test]
fn toolbox_layout_auto_size_fits_the_least_size_without_grips() {
    use eden_client::options::toolbox_window as f;
    let mut t = tree([1280, 800]);
    let w = open(&mut t, Rect::new(200.0, 100.0, 400.0, 300.0));
    // Dragged larger, then auto-sized: back to the built size.
    t.set_rect(w, Rect::new(200.0, 100.0, 700.0, 500.0));
    super::apply_layout(&mut t, layout_prefs(&[(f::AUTO_SIZE, 1)]));
    let r = t.rect(w).unwrap();
    assert_eq!([r.x, r.y, r.w, r.h], [200.0, 100.0, 400.0, 300.0]);
    // A least size past it (a host's content) wins.
    t.set_min_size(w, [450.0, 320.0]);
    super::apply_layout(&mut t, layout_prefs(&[(f::AUTO_SIZE, 1)]));
    let r = t.rect(w).unwrap();
    assert_eq!([r.w, r.h], [450.0, 320.0]);
    assert_eq!(t.nonclient(w).unwrap().resizable(), [false, false]);
    super::apply_layout(&mut t, layout_prefs(&[]));
    assert_eq!(t.nonclient(w).unwrap().resizable(), [true, true]);
}

/// A probe frame (no content of its own).
fn probe() -> LookProbe {
    LookProbe(std::rc::Rc::new(std::cell::Cell::new(None)))
}

/// "Auto Size" over each kind of toolbox content, through the one content
/// measure (`content_extent`):
/// - rows kept at the near edge: the window ends at the last row plus its
///   padding, grows by a row added and shrinks by one taken away;
/// - a stretched scrolling body: it shows its whole content, grows and
///   shrinks with it;
/// - a scrolling view its owner sizes in code (kept at the near edge): it
///   counts as following the window;
/// - a stretched pane with nothing to measure: it keeps its room;
/// - a nested frame: its own rows.
///
/// Fails when the near rows are not counted (rows), a scrolling view at the
/// near edge does not follow (code), or a stretched pane without a want is
/// dropped (it shrinks to nothing).
#[test]
#[allow(clippy::float_cmp, reason = "sums of whole units")]
fn auto_size_fits_each_kind_of_content() {
    use crate::game::layout::frame_flags as ff;
    use crate::game::widgets::scroll_view::ScrollView;
    use eden_client::options::toolbox_window as f;
    let fields = [(f::AUTO_SIZE, 1)];
    let auto = layout_prefs(&fields);
    let near = ff::LEFT | ff::TOP;
    let all = ff::LEFT | ff::RIGHT | ff::TOP | ff::BOTTOM;
    // Rows at the near edge.
    let mut t = tree([1280, 800]);
    let w = open(&mut t, Rect::new(100.0, 100.0, 400.0, 300.0));
    let [_, _, pad_x, pad_y] = t.content_inset(w);
    let rows: Vec<FrameId> = [0.0, 30.0, 60.0]
        .into_iter()
        .map(|y| {
            t.add_anchored(
                w,
                FrameSpec::new(Rect::new(10.0, y, 200.0, 20.0), Box::new(probe())),
                near,
            )
        })
        .collect();
    super::apply_layout(&mut t, &auto);
    let last = t.rect(rows[2]).unwrap();
    let r = t.rect(w).unwrap();
    assert_eq!([r.w, r.h], [last.right() + pad_x, last.bottom() + pad_y]);
    let extra = t.add_anchored(
        w,
        FrameSpec::new(Rect::new(10.0, 90.0, 200.0, 20.0), Box::new(probe())),
        near,
    );
    super::apply_layout(&mut t, &auto);
    assert_eq!(t.rect(w).unwrap().h, r.h + 30.0, "a row added grows it");
    t.remove(extra);
    super::apply_layout(&mut t, &auto);
    assert_eq!(t.rect(w).unwrap().h, r.h, "and taken away shrinks it");
    // A stretched scrolling body.
    let mut t = tree([1280, 800]);
    let w = open(&mut t, Rect::new(100.0, 100.0, 400.0, 300.0));
    let view = t.add_anchored(
        w,
        FrameSpec::new(
            Rect::new(0.0, 0.0, 380.0, 200.0),
            Box::new(ScrollView::new(500.0)),
        ),
        all,
    );
    super::apply_layout(&mut t, &auto);
    assert_eq!(t.rect(view).unwrap().h, 500.0, "its whole content");
    t.control_mut::<ScrollView>(view)
        .unwrap()
        .set_content_height(320.0);
    super::apply_layout(&mut t, &auto);
    assert_eq!(t.rect(view).unwrap().h, 320.0, "shrinks with it");
    // A scrolling view its owner sizes in code.
    let mut t = tree([1280, 800]);
    let w = open(&mut t, Rect::new(100.0, 100.0, 400.0, 300.0));
    t.add_anchored(
        w,
        FrameSpec::new(
            Rect::new(10.0, 30.0, 300.0, 200.0),
            Box::new(ScrollView::new(450.0)),
        ),
        near,
    );
    let frame = t.rect(w).unwrap();
    assert_eq!(
        super::content_extent(&mut t, w, 0)[1],
        Some(frame.h - 200.0 + 450.0)
    );
    // A stretched pane with nothing to measure keeps its room.
    let mut t = tree([1280, 800]);
    let w = open(&mut t, Rect::new(100.0, 100.0, 400.0, 300.0));
    t.add_anchored(
        w,
        FrameSpec::new(Rect::new(0.0, 0.0, 120.0, 20.0), Box::new(probe())),
        near,
    );
    t.add_anchored(
        w,
        FrameSpec::new(Rect::new(0.0, 30.0, 380.0, 220.0), Box::new(probe())),
        all,
    );
    super::apply_layout(&mut t, &auto);
    let r = t.rect(w).unwrap();
    assert_eq!([r.w, r.h], [400.0, 300.0], "not the row's size");
    // A nested frame: its rows.
    let mut t = tree([1280, 800]);
    let w = open(&mut t, Rect::new(100.0, 100.0, 400.0, 300.0));
    let pane = t.add_anchored(
        w,
        FrameSpec::new(Rect::new(0.0, 0.0, 380.0, 250.0), Box::new(probe())),
        all,
    );
    let row = t.add_anchored(
        pane,
        FrameSpec::new(Rect::new(0.0, 100.0, 200.0, 20.0), Box::new(probe())),
        near,
    );
    super::apply_layout(&mut t, &auto);
    assert_eq!(
        t.rect(pane).unwrap().h,
        t.rect(row).unwrap().bottom(),
        "the pane fits its row"
    );
}

/// Catches "Auto-resize on collapse/expand" not taking the expanded size (px, a
/// 0 keeping the axis) or the collapsed width on each change, or re-applying it
/// every frame.
#[test]
fn toolbox_layout_resizes_on_collapse_and_expand() {
    use eden_client::options::toolbox_window as f;
    let mut t = tree([1280, 800]);
    let w = open(&mut t, Rect::new(200.0, 100.0, 400.0, 300.0));
    let unit = t.scale().px_per_unit;
    let fields = [
        (f::COLLAPSE_RESIZE, 1),
        (f::EXPANDED_W, 600),
        (f::COLLAPSED_W, 300),
    ];
    super::apply_layout(&mut t, layout_prefs(&fields));
    let r = t.rect(w).unwrap();
    assert!((r.w - 600.0 / unit).abs() < 0.01, "{r:?}");
    assert_eq!(r.h, 300.0, "0 keeps the height");
    // A drag afterwards is kept: sized only on a change.
    t.set_rect(w, Rect::new(200.0, 100.0, 450.0, 300.0));
    super::apply_layout(&mut t, layout_prefs(&fields));
    assert_eq!(t.rect(w).unwrap().w, 450.0);
    assert!(t.set_collapsed(w, true));
    super::apply_layout(&mut t, layout_prefs(&fields));
    assert!((t.rect(w).unwrap().w - 300.0 / unit).abs() < 0.01);
}

/// Catches a toolbox window with no layout slot, a key or a frame name shared,
/// a slot past the prefs' bound, or a laid-out slot with no Options row (or
/// two), or one without the layout rows that has one.
#[test]
fn toolbox_layout_every_window_has_one_slot_and_one_options_row() {
    use crate::game::options::registry::{SETTINGS, Target};
    let keys: Vec<u16> = super::WINDOWS.iter().map(|s| s.key.0).collect();
    for (i, (k, w)) in keys.iter().zip(super::WINDOWS).enumerate() {
        assert!(super::KEYS.contains(k), "{k:#x}");
        assert_eq!(keys.iter().filter(|q| *q == k).count(), 1, "{k:#x}");
        let slot = u8::try_from(i).unwrap();
        assert!(slot < eden_client::options::toolbox_window::SLOTS);
        let laid = w.layout.then_some(slot);
        assert_eq!(super::slot_of(super::WindowKey(*k)), laid, "{k:#x}");
        if let Some(name) = w.name {
            assert_eq!(super::key_named(name), Some(w.key), "{name}");
        }
        let rows = SETTINGS
            .iter()
            .filter(|s| s.target == Target::Window(slot))
            .count();
        assert_eq!(rows, usize::from(w.layout), "slot {slot}");
    }
    // Every keyed toolbox window takes a slot.
    for k in [
        key::TRADE,
        key::DAILY_QUESTS,
        key::BUILDS,
        key::HERO_BUILDS,
        key::TRAVEL,
        key::ACCOUNT_INVENTORY,
        key::PARTY_STATISTICS,
        key::COMPLETION,
        key::AUDIO,
        key::MATERIAL_PRICES,
        key::PCONS,
        key::DROP_TRACKER,
        key::HOTKEYS,
        key::MARKET,
        key::OBSERVER_EXPORT,
        key::PARTY_SEARCH,
        key::REROLL,
        key::MATERIALS,
        key::INFO,
        key::PACKET_LOGGER,
        key::STRING_DECODER,
        key::PERFORMANCE,
        key::SKILL_LIST,
        key::DOOR_MONITOR,
        key::GAME_PREFERENCES,
        key::OBSERVER_PARTIES,
        key::ENEMIES,
        key::DUPING,
        key::TARGET_INFO,
        key::OBSERVER_PLAYER,
        key::OBSERVER_TARGET,
        key::AGENT_APPEARANCE,
        key::FACTION_LEADERBOARD,
        key::PLAYSTYLE,
        key::NOTEPAD,
        key::ARMORY,
    ] {
        assert!(super::slot_of(k).is_some(), "{:#x}", k.0);
    }
}

///Catches a collapsed toolbox window taller than its title strip, or growing
///back to full height (children hidden) after a UI scale change.
#[test]
fn collapsed_toolbox_window_is_its_title_strip_across_a_rescale() {
    let mut t = tree([1280, 800]);
    let w = open_captioned(&mut t, Rect::new(200.0, 100.0, 400.0, 300.0), 30.0);
    assert!(t.set_collapsed(w, true));
    let strip = crate::game::widgets::window_frame::CAPTION_STRIP;
    assert_eq!(
        t.rect(w).unwrap().h,
        strip,
        "the strip only, not the caption's 30"
    );
    t.set_scale(UiScale::new(
        ScaleInputs::desktop(UiScaleLevel::Level4),
        &crate::game::test_support::heights(),
        [1280, 800],
    ));
    assert!(t.is_collapsed(w));
    let after = t.rect(w).unwrap();
    assert_eq!(
        after.h, strip,
        "still collapsed after the re-scale: {after:?}"
    );
    assert!(t.set_collapsed(w, false));
    assert!(t.rect(w).unwrap().h > strip, "restores to a full height");
}

/// Catches "Lock Position" not locking the move, "Lock Size" leaving the grips,
/// or either not undoing.
#[test]
fn toolbox_locks_stop_the_move_and_the_resize() {
    use eden_client::options::toolbox_window as f;
    let mut t = tree([1280, 800]);
    let w = open(&mut t, Rect::new(200.0, 100.0, 400.0, 300.0));
    super::apply_layout(&mut t, layout_prefs(&[]));
    assert!(!t.is_move_locked(w));
    let axes = t.nonclient(w).expect("chrome").resizable();
    super::apply_layout(
        &mut t,
        layout_prefs(&[(f::LOCK_MOVE, 1), (f::LOCK_SIZE, 1)]),
    );
    assert!(t.is_move_locked(w), "no move");
    assert_eq!(t.nonclient(w).expect("chrome").resizable(), [false, false]);
    super::apply_layout(&mut t, layout_prefs(&[]));
    assert!(!t.is_move_locked(w));
    assert_eq!(t.nonclient(w).expect("chrome").resizable(), axes);
}

/// Catches the Position / Size rows not taking the window's own place on its
/// first frame, an edited row not moving / sizing the window, or a drag not
/// showing in the rows.
#[test]
fn toolbox_position_and_size_rows_follow_and_move_the_window() {
    use eden_client::options::{PrefId, toolbox_window as f};
    use std::cell::RefCell;
    let mut t = tree([1280, 800]);
    let w = open(&mut t, Rect::new(200.0, 100.0, 400.0, 300.0));
    let unit = t.scale().px_per_unit;
    let prefs = RefCell::new(std::collections::BTreeMap::<PrefId, u32>::new());
    let mut synced = std::collections::BTreeMap::new();
    let mut sync = |t: &mut Tree| {
        let snapshot = prefs.borrow().clone();
        super::sync_geometry(
            t,
            &mut synced,
            |p| snapshot.get(&p).copied().unwrap_or(0),
            |p, v| {
                prefs.borrow_mut().insert(p, v);
            },
        );
    };
    let row = |field| {
        prefs
            .borrow()
            .get(&PrefId::ToolboxWindow(0, field))
            .copied()
    };
    sync(&mut t);
    #[allow(
        clippy::cast_possible_truncation,
        clippy::cast_sign_loss,
        reason = "a place on the screen, px, as `sync_geometry` rounds it"
    )]
    let px = |v: f32| (v * unit).round().max(0.0) as u32;
    assert_eq!(row(f::POS_X), Some(px(200.0)));
    assert_eq!(row(f::SIZE_H), Some(px(300.0)));
    // An edited row moves the window.
    prefs
        .borrow_mut()
        .insert(PrefId::ToolboxWindow(0, f::POS_X), px(260.0));
    prefs
        .borrow_mut()
        .insert(PrefId::ToolboxWindow(0, f::SIZE_W), px(450.0));
    sync(&mut t);
    let r = t.rect(w).expect("window");
    assert!(
        (r.x - 260.0).abs() < 1.0 && (r.w - 450.0).abs() < 1.0,
        "{r:?}"
    );
    // A drag shows in the rows.
    t.set_window_rect(w, Rect { y: 150.0, ..r });
    sync(&mut t);
    assert_eq!(row(f::POS_Y), Some(px(150.0)));
    assert!(
        (t.rect(w).expect("window").y - 150.0).abs() < 0.01,
        "not moved back"
    );
}

/// Catches a chosen frame not keeping the window where it was (the offset taken
/// from its place), the window not following the frame, an edited offset not
/// moving it, or a drag not going back (`UpdateLocationAgainstSnappedFrame`
/// sets the place each frame).
#[test]
fn a_snapped_toolbox_window_follows_its_frame() {
    use crate::game::widget_place::WidgetBox;
    use eden_client::options::widget_snap::{BIAS, offset_of, stored_of};
    use eden_client::options::{PrefId, toolbox_window as f};
    use std::cell::RefCell;
    let mut t = tree([1280, 800]);
    let w = open(&mut t, Rect::new(200.0, 100.0, 400.0, 300.0));
    let root = t.root();
    let compass = t.add(
        root,
        FrameSpec::new(Rect::new(900.0, 20.0, 200.0, 200.0), Box::new(WidgetBox)),
    );
    t.set_identity(compass, None, Some("Compass"));
    let slot = t.window_key(w).and_then(super::slot_of).expect("a slot");
    let pref = |field| PrefId::ToolboxWindow(slot, field);
    let prefs = RefCell::new(std::collections::BTreeMap::<PrefId, u32>::new());
    prefs.borrow_mut().insert(pref(f::SNAP_X), BIAS);
    prefs.borrow_mut().insert(pref(f::SNAP_Y), BIAS);
    let mut synced = std::collections::BTreeMap::new();
    let mut sync = |t: &mut Tree| {
        let snapshot = prefs.borrow().clone();
        super::sync_snap(
            t,
            &mut synced,
            |p| snapshot.get(&p).copied().unwrap_or(0),
            |p, v| {
                prefs.borrow_mut().insert(p, v);
            },
        );
    };
    sync(&mut t);
    let at = |t: &Tree| t.rect(w).map(|r| [r.x, r.y]).expect("open");
    assert_eq!(at(&t), [200.0, 100.0], "not snapped: left alone");
    prefs.borrow_mut().insert(pref(f::SNAP_FRAME), 1);
    sync(&mut t);
    assert_eq!(at(&t), [200.0, 100.0], "chosen: stays where it was");
    let off = |p| offset_of(prefs.borrow()[&pref(p)]);
    assert_eq!([off(f::SNAP_X), off(f::SNAP_Y)], [-700, 80]);
    t.set_rect(compass, Rect::new(850.0, 40.0, 200.0, 200.0));
    sync(&mut t);
    assert_eq!(at(&t), [150.0, 120.0], "follows the frame");
    prefs.borrow_mut().insert(pref(f::SNAP_X), stored_of(-600));
    sync(&mut t);
    assert_eq!(at(&t), [250.0, 120.0], "an edited offset moves it");
    t.set_window_rect(w, Rect::new(10.0, 10.0, 400.0, 300.0));
    sync(&mut t);
    assert_eq!(at(&t), [250.0, 120.0], "a drag goes back");
}

/// Catches the zone's "Show close button in" box not taking the close box, a
/// title tool's click not reaching the host (or reaching it without a title
/// bar), or the layer not following.
#[test]
#[allow(clippy::assert_is_empty, reason = "test fixtures")]
fn toolbox_shared_rows_take_the_close_box_and_report_title_tools() {
    use super::{Shared, TitleTool, TitleTools, apply_shared};
    use crate::game::GameInput;
    use crate::game::tree::control::Control as _;
    use eden_client::options::toolbox_window as f;
    let mut t = tree([1280, 800]);
    let w = open(&mut t, Rect::new(200.0, 100.0, 400.0, 300.0));
    let size = [400.0, 300.0];
    let shared = Shared {
        close: false,
        ..Shared::DEFAULT
    };
    assert!(apply_shared(&mut t, layout_prefs(&[]), shared).is_empty());
    assert!(
        t.window_chrome_mut(w).unwrap().escape_point(size).is_none(),
        "zone: no close box"
    );
    let tools = TitleTools {
        cog: true,
        camera: true,
    };
    let shared = Shared {
        tools,
        layer: 2,
        ..Shared::DEFAULT
    };
    apply_shared(&mut t, layout_prefs(&[]), shared);
    assert_eq!(t.layer(w), 2);
    // The tips name the window (GWToolbox's `SetTooltip` texts).
    let tips = t.window_chrome_mut(w).unwrap().tool_tips();
    assert_eq!(tips, super::tool_tips(super::WINDOWS[0].title));
    let resolve = |k| match k {
        Some(eden_client::ui_strings::StringKey::EdenArgs { text, nums, strs }) => {
            let en = eden_client::ui_strings::Language::ENGLISH;
            Some(eden_client::eden_text::resolve_args(text, nums, strs, en))
        }
        _ => None,
    };
    assert_eq!(
        tips.map(resolve),
        [
            Some("Open Trade settings".to_owned()),
            Some("Save a PNG screenshot of 'Trade'".to_owned())
        ]
    );
    let style = t.window_chrome_mut(w).unwrap().style();
    let boxes = crate::game::widgets::window_frame::tool_boxes(style, 400.0, tools);
    assert_eq!(boxes.len(), 2);
    let close = crate::game::widgets::window_frame::close_box(style, 400.0).unwrap();
    assert!(
        boxes[0].1.x + boxes[0].1.w <= close.x,
        "left of the close box"
    );
    let (tool, r) = boxes[1];
    assert_eq!(tool, TitleTool::Camera);
    let at = [200.0 + r.x + r.w / 2.0, 100.0 + r.y + r.h / 2.0];
    t.input(GameInput::PointerMoved(at));
    for pressed in [true, false] {
        t.input(GameInput::PointerButton {
            pos: at,
            primary: true,
            pressed,
        });
    }
    assert_eq!(
        t.rect(w).map(|r| [r.x, r.y]),
        Some([200.0, 100.0]),
        "not a drag"
    );
    let clicks = apply_shared(&mut t, layout_prefs(&[]), shared);
    assert_eq!(clicks.len(), 1);
    assert_eq!((clicks[0].window, clicks[0].tool), (w, TitleTool::Camera));
    // Without the title bar: no tools.
    apply_shared(&mut t, layout_prefs(&[(f::TITLEBAR, 0)]), shared);
    assert_eq!(
        t.window_chrome_mut(w).unwrap().tools(),
        TitleTools::default()
    );
}

/// Catches "Clamp growing windows to screen bounds" not keeping a window on the
/// screen, not putting it back once it fits (a window the player moved while
/// clamped too, as GWToolbox does), or the switch off not restoring it.
#[test]
fn toolbox_clamp_keeps_a_window_on_screen_and_puts_it_back() {
    use super::{Clamped, clamp_to_screen};
    let mut t = tree([1280, 800]);
    let w = open(&mut t, Rect::new(200.0, 100.0, 400.0, 300.0));
    let mut clamped = Clamped::default();
    clamp_to_screen(&mut t, &mut clamped, true);
    assert_eq!(
        t.rect(w),
        Some(Rect::new(200.0, 100.0, 400.0, 300.0)),
        "fits: left alone"
    );
    // It grows past the bottom edge (kept above the safe padding,
    // `Tree::keep_area`).
    let low = t.keep_area(w).bottom() - 760.0;
    t.set_rect(w, Rect::new(200.0, 100.0, 400.0, 760.0));
    clamp_to_screen(&mut t, &mut clamped, true);
    assert_eq!(t.rect(w), Some(Rect::new(200.0, low, 400.0, 760.0)));
    // It shrinks again: back at its own place.
    t.set_rect(w, Rect::new(200.0, low, 400.0, 300.0));
    clamp_to_screen(&mut t, &mut clamped, true);
    assert_eq!(t.rect(w), Some(Rect::new(200.0, 100.0, 400.0, 300.0)));
    // Moved by the player while clamped: still put back once it fits.
    t.set_rect(w, Rect::new(200.0, 100.0, 400.0, 760.0));
    clamp_to_screen(&mut t, &mut clamped, true);
    t.set_rect(w, Rect::new(500.0, 20.0, 400.0, 760.0));
    clamp_to_screen(&mut t, &mut clamped, true);
    t.set_rect(w, Rect::new(500.0, 20.0, 400.0, 300.0));
    clamp_to_screen(&mut t, &mut clamped, true);
    assert_eq!(
        t.rect(w),
        Some(Rect::new(200.0, 100.0, 400.0, 300.0)),
        "GWToolbox puts it back"
    );
    // Off: the kept place is given back (the tree still fits the window)
    // and forgotten.
    t.set_rect(w, Rect::new(200.0, 100.0, 400.0, 760.0));
    clamp_to_screen(&mut t, &mut clamped, true);
    clamp_to_screen(&mut t, &mut clamped, false);
    assert_eq!(t.rect(w).map(|r| r.y), Some(low));
    t.set_rect(w, Rect::new(200.0, 40.0, 400.0, 300.0));
    clamp_to_screen(&mut t, &mut clamped, false);
    assert_eq!(t.rect(w).map(|r| r.y), Some(40.0), "nothing kept");
}
