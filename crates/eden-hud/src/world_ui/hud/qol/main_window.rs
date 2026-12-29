//! GWToolbox's main window on the world HUD: shown by `EdenPref::MainWindow`
//! (off; `MainWindow()` makes it on), its buttons from `eden_client::qol::
//! main_window::buttons`, a button press turning its window's switch
//! (`press`), its close box turning its own off, and its place kept in the
//! widgets' layout file (`super::super::qol_layout`; GWToolbox's layout
//! file keeps a window's place as a widget's).
//!
//! Eden-original glue; the rules are `eden_client::qol::main_window`'s.

use eden_client::eden_text::EdenText;
use eden_client::options::{EdenPref, PrefId, breakout};
use eden_client::qol::main_window::{self as rules, MainPrefs, Target};
use eden_ui::game::main_window::{
    DEFAULT_PLACE, FRAME_NAME, MainButtonView, MainIcon, MainNotify, MainView, MainWindow,
    place_icon, snap_rect,
};
use eden_ui::game::start_menu::{PLACED_HALF, PLACED_SIZE};
use eden_ui::game::widget_place::Placement;
use eden_ui::game::{FrameId, Notify, Rect, Tree};

use crate::world_ui::WorldUi;

/// The open window and the presses waiting for the next frame.
#[derive(Debug, Default)]
pub(in crate::world_ui::hud) struct MainHost {
    window: Option<MainWindow>,
    /// The buttons' windows when the presses were taken, by index.
    shown: Vec<Target>,
    presses: Vec<Target>,
    /// The close box was clicked (applied at the next frame).
    closed: bool,
    /// The expander was clicked (applied at the next frame).
    collapse: bool,
    placement: Placement,
    /// The buttons on the screen.
    placed: Vec<Placed>,
    /// The breakout switch of the row whose icon is being dragged out, and
    /// the pointer.
    carried: Option<(EdenPref, [f32; 2])>,
}

/// One window's button on the screen (GWToolbox's breakout button).
#[derive(Debug)]
struct Placed {
    window: rules::Window,
    frame: FrameId,
    /// The place last written to its
    /// "Breakout position" prefs, device px (`None`: not yet).
    synced: Option<[u32; 2]>,
}

/// A button's line in the widgets' layout file.
fn place_key(window: &rules::Window) -> String {
    let name: String = window
        .name
        .chars()
        .filter(char::is_ascii_alphanumeric)
        .collect();
    format!("EdenBreakout{name}")
}

/// A button's rect with its centre on `p` (the client's drop).
fn centred(p: [f32; 2]) -> Rect {
    Rect::new(
        p[0] - PLACED_HALF,
        p[1] - PLACED_HALF,
        PLACED_SIZE[0],
        PLACED_SIZE[1],
    )
}

/// The button `me` dragged to centre `p`, snapped to the screen's edges and the
/// other placed buttons; with `grid` (Shift held) to the grid; `step` the snap
/// distance and grid (`eden_ui::game::main_window::snap_rect`).
fn snapped(
    tree: &Tree,
    placed: &[Placed],
    me: Option<FrameId>,
    p: [f32; 2],
    (grid, step): (bool, f32),
) -> Rect {
    let screen = tree.rect(tree.root()).unwrap_or_default();
    let others: Vec<Rect> = placed
        .iter()
        .filter(|b| Some(b.frame) != me)
        .filter_map(|b| tree.rect(b.frame))
        .collect();
    snap_rect(centred(p), screen, &others, grid, step)
}

/// `rect` as a layout place, device px.
fn place_px(tree: &Tree, rect: Rect) -> eden_client::qol::widget_layout::WidgetPlace {
    let unit = tree.scale().px_per_unit.max(f32::EPSILON);
    #[allow(
        clippy::cast_possible_truncation,
        clippy::cast_sign_loss,
        reason = "a rounded, clamped screen coordinate"
    )]
    let px = |v: f32| (v * unit).round().max(0.0) as u32;
    [px(rect.x), px(rect.y), px(rect.w), px(rect.h)]
}

/// The main window's collapse line in the widgets' layout
/// file: `[collapsed, open height (device px), 0, 0]` (GWToolbox's
/// `imgui.ini` keeps `Collapsed=` beside the place and size).
pub(super) const COLLAPSED_KEY: &str = "EdenMainWindowCollapsed";

/// Where a button with no saved place first stands: the screen's middle,
/// the `nth` one that far along;
/// moved to the nearest free spot when that
/// covers another button (`buttons`) or an open toolbox window
/// ([`eden_ui::game::main_window::free_spot`]).
fn default_at(tree: &Tree, nth: usize, buttons: &[eden_ui::game::Rect]) -> [f32; 2] {
    let screen = tree.rect(tree.root()).unwrap_or_default();
    let step = PLACED_SIZE[0] + 6.0;
    let along = f32::from(u8::try_from(nth).unwrap_or(u8::MAX)) * step;
    let desired = [
        (screen.w - PLACED_SIZE[0]) * 0.5 + along,
        (screen.h - PLACED_SIZE[1]) * 0.5,
    ];
    let mut taken = eden_ui::game::main_window::window_rects(tree);
    taken.extend_from_slice(buttons);
    eden_ui::game::main_window::free_spot(desired, screen, &taken)
}

impl MainHost {
    /// The menu closes; the next frame opens it again at its saved place.
    pub(super) fn close_menu(&mut self, tree: &mut Tree) {
        if let Some(w) = self.window.take() {
            w.close(tree);
        }
    }

    /// The buttons on the screen go; the next frame places them again.
    pub(super) fn close_buttons(&mut self, tree: &mut Tree) {
        for b in self.placed.drain(..) {
            tree.remove(b.frame);
        }
    }

    /// The frame of the button whose "Show
    /// breakout button" switch is `shown` (a probe for tests).
    #[cfg(test)]
    pub(in crate::world_ui::hud) fn placed_frame(&self, shown: EdenPref) -> Option<FrameId> {
        self.placed
            .iter()
            .find(|p| p.window.breakout == shown)
            .map(|p| p.frame)
    }

    /// A button press is taken (applied at the next frame, where the
    /// switches are).
    pub(in crate::world_ui::hud) fn on_notify(&mut self, n: Notify) -> bool {
        let Some(w) = self.window.as_ref() else {
            return self.placed.iter().any(|p| n == Notify::Activated(p.frame));
        };
        // A placed button's click or drop is read from it at the frame.
        if self.placed.iter().any(|p| n == Notify::Activated(p.frame)) {
            return true;
        }
        match w.notify(n) {
            MainNotify::Press(i) => {
                self.presses.extend(self.shown.get(i).copied());
                true
            }
            MainNotify::Close => {
                self.closed = true;
                true
            }
            MainNotify::Collapse => {
                self.collapse = true;
                true
            }
            MainNotify::Pass(_) => false,
        }
    }

    /// The open window (tests).
    #[cfg(test)]
    pub(in crate::world_ui::hud) const fn window(&self) -> Option<&MainWindow> {
        self.window.as_ref()
    }
}

/// `buttons`' view with the main window's two drawing settings.
fn view_of(buttons: &[rules::Button], main: MainPrefs, dragging: bool) -> MainView {
    MainView {
        buttons: buttons
            .iter()
            .map(|b| MainButtonView {
                label: b.window.label,
                lit: b.lit,
            })
            .collect(),
        icons: main.icons,
        centre: main.centre,
        dragging,
    }
}

/// Where the shot page puts the window, device px: clear of the Start menu.
const SHOT_PLACE: eden_client::qol::widget_layout::WidgetPlace = [260, 60, 240, 300];

/// …and its two placed buttons' corners, frame units.
const SHOT_BUTTONS: [[f32; 2]; 2] = [[500.0, 80.0], [540.0, 80.0]];

/// The `hud_qol_main_window` page: every window's row at the default
/// settings, the Travel window shown (its row lit), in English.
/// The same page: three widgets' buttons on the screen
/// right of the window (**invented** places) — the Clock's lit, the Health
/// widget's, and the Server Info widget's two letters.
pub(in crate::world_ui::hud) fn shot_buttons(tree: &mut Tree, beside: &[FrameId]) -> Vec<FrameId> {
    let shown = [
        (EdenPref::BreakoutClock, true),
        (EdenPref::BreakoutHealth, false),
        (EdenPref::BreakoutServerInfo, false),
    ];
    let mut y = 80.0;
    let mut out = Vec::new();
    // Clear of the open windows, the window's
    // buttons (`beside`) and each other.
    let screen = tree.rect(tree.root()).unwrap_or_default();
    let mut taken = eden_ui::game::main_window::window_rects(tree);
    taken.extend(beside.iter().filter_map(|&f| tree.rect(f)));
    for (breakout, lit) in shown {
        if let Some(w) = rules::WIDGETS.iter().find(|w| w.breakout == breakout) {
            let at = eden_ui::game::main_window::free_spot([600.0, y], screen, &taken);
            let icon = place_icon(tree, w.label, lit, at);
            taken.extend(tree.rect(icon));
            out.push(icon);
            y += 30.0;
        }
    }
    out
}

pub(in crate::world_ui::hud) fn shot_window(tree: &mut Tree) -> MainWindow {
    let mut prefs = eden_client::options::OptionsPrefs::new();
    prefs.set(PrefId::Eden(EdenPref::TravelWindow), 1);
    // Every window's row, so every symbol shows.
    for window in rules::WINDOWS {
        prefs.set(PrefId::Eden(window.in_main), 1);
    }
    // Two widgets' rows, the Clock's widget shown.
    prefs.set(PrefId::Eden(EdenPref::MainShowClock), 1);
    prefs.set(PrefId::Eden(EdenPref::MainShowGold), 1);
    prefs.set(PrefId::Eden(EdenPref::ClockWidget), 1);
    let view = view_of(
        &rules::buttons(&prefs, false),
        MainPrefs::from_prefs(&prefs),
        false,
    );
    // Right of the Start menu the page opens beside it (`world_ui::shot_page`).
    let mut window = MainWindow::open(tree, SHOT_PLACE, &view);
    // Two buttons on the screen, one's window shown;
    // clear of the window, as a new button stands.
    let screen = tree.rect(tree.root()).unwrap_or_default();
    let mut taken = eden_ui::game::main_window::window_rects(tree);
    for (label, lit, at) in [
        (EdenText::BuildsTitle, false, SHOT_BUTTONS[0]),
        (EdenText::TravelTitle, true, SHOT_BUTTONS[1]),
    ] {
        let at = eden_ui::game::main_window::free_spot(at, screen, &taken);
        let icon = place_icon(tree, label, lit, at);
        taken.extend(tree.rect(icon));
        window.adopt(icon);
    }
    window
}

impl WorldUi {
    /// The main window each frame: presses applied, then opened, updated or
    /// closed by its switch, at its saved place.
    pub(in crate::world_ui::hud) fn qol_main_window(&mut self, tree: &mut Tree) {
        let presses = std::mem::take(&mut self.hud.qol.main_window.presses);
        for pressed in presses {
            let one_panel = MainPrefs::from_prefs(self.options.prefs()).one_panel;
            let open = self.options.is_open();
            let press = rules::press(self.options.prefs(), pressed, one_panel, open);
            for (pref, value) in press.prefs {
                self.options.set_pref(PrefId::Eden(pref), value);
            }
            // GWToolbox's Settings window is Eden's Options dialog
            // (its Eden tab).
            match press.settings {
                Some(true) => self.options.open(
                    tree,
                    self.forms.as_ref(),
                    false,
                    eden_ui::game::options::pages::EDEN_TAB,
                ),
                Some(false) => self.options.close(tree),
                None => {}
            }
        }
        // Its close box is its switch.
        if std::mem::take(&mut self.hud.qol.main_window.closed) {
            self.options.set_pref(PrefId::Eden(EdenPref::MainWindow), 0);
        }
        self.qol_main_menu(tree);
        self.qol_main_buttons(tree);
    }

    /// Each frame with the resources: the menu's columns as wide as its widest
    /// label (`MainWindow::measure`).
    pub fn qol_main_measure(&mut self, tree: &mut Tree, res: &mut eden_ui::game::Resources) {
        if let Some(w) = self.hud.qol.main_window.window.as_mut() {
            w.measure(tree, res);
        }
    }

    /// The menu itself: opened, updated or closed by its switch, at its
    /// saved place.
    fn qol_main_menu(&mut self, tree: &mut Tree) {
        let main = MainPrefs::from_prefs(self.options.prefs());
        if !main.shown {
            if let Some(w) = self.hud.qol.main_window.window.take() {
                w.close(tree);
            }
            return;
        }
        let buttons = rules::buttons(self.options.prefs(), self.options.is_open());
        // The client's pref `0x69` gates the drag out, as for its own menu.
        let dragging = self
            .options
            .prefs()
            .flag(eden_client::options::flag::START_MENU_DRAGGING);
        let view = view_of(&buttons, main, dragging);
        let saved = self.hud.qol.layout.get(FRAME_NAME);
        let folded = self.hud.qol.layout.get(COLLAPSED_KEY);
        let host = &mut self.hud.qol.main_window;
        host.shown = buttons.iter().map(|b| b.window.target).collect();
        if let Some(w) = host.window.as_mut() {
            w.update(tree, &view);
        } else {
            let place = saved.unwrap_or(DEFAULT_PLACE);
            let mut w = MainWindow::open(tree, place, &view);
            // A saved place the screen no longer holds comes
            // back onto it; a saved collapse is restored.
            eden_ui::game::toolbox::keep_on_screen(tree, w.window);
            if let Some([1, open_px, _, _]) = folded {
                let open_h = eden_ui::game::widget_place::rect_of(tree, [0, 0, 0, open_px]).h;
                w.set_collapsed(tree, true, Some(open_h));
            }
            host.window = Some(w);
        }
        // The expander folds or opens it; the state is kept.
        if std::mem::take(&mut host.collapse)
            && let Some(w) = host.window.as_mut()
        {
            let fold = w.collapsed().is_none();
            w.set_collapsed(tree, fold, None);
            let open_h = w
                .collapsed()
                .or_else(|| tree.rect(w.window).map(|r| r.h))
                .unwrap_or_default();
            let open_px = place_px(tree, Rect::new(0.0, 0.0, 0.0, open_h))[3];
            self.hud
                .qol
                .layout
                .put(COLLAPSED_KEY, [u32::from(fold), open_px, 0, 0]);
        }
        let host = &mut self.hud.qol.main_window;
        let Some(frame) = host.window.as_ref().map(|w| w.window) else {
            return;
        };
        if let Some(now) = host.placement.apply_window(tree, frame, None) {
            self.hud.qol.layout.put(FRAME_NAME, now);
        }
    }

    /// The buttons on the screen. A row's icon dragged
    /// out of the menu turns its window's "Show breakout button" on and is
    /// placed where it is dropped; a placed button toggles its window on a
    /// click, moves on a drag, and is switched off when dropped on the menu
    /// (the Start menu's rules); each one's place is kept in the widgets'
    /// layout file.
    #[allow(clippy::too_many_lines, reason = "one frame's buttons, step by step")]
    fn qol_main_buttons(&mut self, tree: &mut Tree) {
        // Shift held snaps a dragged button to the grid.
        // Its step a fraction of the button (`BreakoutSnap`).
        let grid = (
            self.held_mods.shift_held(),
            eden_ui::game::main_window::snap_step(
                self.options
                    .prefs()
                    .get(PrefId::Eden(EdenPref::BreakoutSnap)),
            ),
        );
        let menu = self
            .hud
            .qol
            .main_window
            .window
            .as_ref()
            .and_then(|w| tree.abs_rect(w.window));
        let on_menu = |p: [f32; 2]| menu.is_some_and(|r| r.hit(p));
        // A row's icon on its way out, and its drop.
        let (carry, drop) = match self.hud.qol.main_window.window.as_ref() {
            Some(w) => (w.dragging(tree), w.take_dropped(tree)),
            None => (None, None),
        };
        let row = |host: &MainHost, i: usize| {
            let target = host.shown.get(i)?;
            rules::elements().find(|w| w.target == *target).copied()
        };
        self.hud.qol.main_window.carried = None;
        if let Some((window, p)) =
            carry.and_then(|(i, p)| Some((row(&self.hud.qol.main_window, i)?, p)))
        {
            self.options.set_pref(PrefId::Eden(window.breakout), 1);
            self.hud.qol.main_window.carried = Some((window.breakout, p));
        }
        if let Some((window, p)) =
            drop.and_then(|(i, p)| Some((row(&self.hud.qol.main_window, i)?, p)))
        {
            let on = u32::from(!on_menu(p));
            self.options.set_pref(PrefId::Eden(window.breakout), on);
            if on != 0 {
                let placed = &self.hud.qol.main_window.placed;
                let me = placed.iter().find(|b| b.window.breakout == window.breakout);
                let rect = snapped(tree, placed, me.map(|b| b.frame), p, grid);
                if let Some(at) = me {
                    tree.set_rect(at.frame, rect);
                }
                let place = place_px(tree, rect);
                self.hud.qol.layout.put(&place_key(&window), place);
            }
        }
        // The buttons follow the switches.
        let want = rules::breakouts(self.options.prefs(), self.options.is_open());
        let host = &mut self.hud.qol.main_window;
        host.placed.retain(|b| {
            let keep = want.iter().any(|w| w.window.breakout == b.window.breakout);
            if !keep {
                tree.remove(b.frame);
            }
            keep
        });
        let mut fresh = 0_usize;
        for b in &want {
            let breakout = b.window.breakout;
            let placed = host.placed.iter().find(|p| p.window.breakout == breakout);
            let frame = if let Some(p) = placed {
                p.frame
            } else {
                let saved = self.hud.qol.layout.get(&place_key(&b.window));
                let at = saved.map_or_else(
                    || {
                        fresh = fresh.saturating_add(1);
                        let buttons: Vec<_> = host
                            .placed
                            .iter()
                            .filter_map(|p| tree.rect(p.frame))
                            .collect();
                        default_at(tree, fresh.saturating_sub(1), &buttons)
                    },
                    |place| {
                        let r = eden_ui::game::widget_place::rect_of(tree, place);
                        [r.x, r.y]
                    },
                );
                let frame = place_icon(tree, b.window.label, b.lit, at);
                host.placed.push(Placed {
                    window: b.window,
                    frame,
                    synced: None,
                });
                frame
            };
            if let Some(icon) = tree.control_mut::<MainIcon>(frame) {
                icon.set_lit(b.lit);
            }
            // The icon being dragged out rides the pointer (snapped).
            if let Some((_, p)) = host.carried.filter(|&(pref, _)| pref == breakout) {
                let rect = snapped(tree, &host.placed, Some(frame), p, grid);
                tree.set_rect(frame, rect);
            }
        }
        // Each button's click, move and drop (snapped).
        // Locked (`lock_breakout_button`, per
        // element), a button neither moves nor leaves on a drop.
        let prefs = self.options.prefs();
        let lock_of = |b: &Placed| {
            breakout::slot_of(b.window.breakout)
                .is_some_and(|slot| prefs.get(PrefId::Breakout(slot, breakout::LOCK)) != 0)
        };
        let locks: Vec<bool> = host.placed.iter().map(lock_of).collect();
        let mut off = Vec::new();
        for (b, &locked) in host.placed.iter().zip(&locks) {
            let Some(icon) = tree.control_mut::<MainIcon>(b.frame) else {
                continue;
            };
            let (clicked, moving, dropped) =
                (icon.take_clicked(), icon.dragging(), icon.take_dropped());
            // GWToolbox's right-click "Remove breakout button".
            if icon.take_removed() {
                off.push(b.window.breakout);
            }
            if clicked {
                host.presses.push(b.window.target);
            }
            let rect = moving
                .or(dropped)
                .filter(|_| !locked)
                .map(|p| snapped(tree, &host.placed, Some(b.frame), p, grid));
            if let Some(r) = rect {
                tree.set_rect(b.frame, r);
            }
            if let (Some(p), Some(r)) = (dropped, rect) {
                if on_menu(p) {
                    off.push(b.window.breakout);
                } else {
                    let place = place_px(tree, r);
                    self.hud.qol.layout.put(&place_key(&b.window), place);
                }
            }
        }
        for pref in off {
            self.options.set_pref(PrefId::Eden(pref), 0);
        }
        self.sync_breakout_places(tree, &locks);
    }

    /// Each button's "Breakout position"
    /// prefs follow where it stands; an Options edit of them (they differ
    /// from what was last written) moves an unlocked button there and saves
    /// its place (GWToolbox's `DragFloat2` → `SetWindowPos`).
    fn sync_breakout_places(&mut self, tree: &mut Tree, locks: &[bool]) {
        let unit = tree.scale().px_per_unit.max(f32::EPSILON);
        let mut writes = Vec::new();
        let host = &mut self.hud.qol.main_window;
        for (b, &locked) in host.placed.iter_mut().zip(locks) {
            let Some(slot) = breakout::slot_of(b.window.breakout) else {
                continue;
            };
            let Some(rect) = tree.rect(b.frame) else {
                continue;
            };
            let [x, y, w, h] = place_px(tree, rect);
            let mut now = [x, y];
            let set = [breakout::X, breakout::Y]
                .map(|f| self.options.prefs().get(PrefId::Breakout(slot, f)));
            if !locked && b.synced.is_some_and(|last| last != set) {
                #[allow(clippy::cast_precision_loss, reason = "screen px")]
                let at = Rect::new(set[0] as f32 / unit, set[1] as f32 / unit, rect.w, rect.h);
                tree.set_rect(b.frame, at);
                self.hud
                    .qol
                    .layout
                    .put(&place_key(&b.window), [set[0], set[1], w, h]);
                now = set;
            }
            if set != now {
                writes.push((slot, now));
            }
            b.synced = Some(now);
        }
        for (slot, [x, y]) in writes {
            self.options
                .set_pref(PrefId::Breakout(slot, breakout::X), x);
            self.options
                .set_pref(PrefId::Breakout(slot, breakout::Y), y);
        }
    }
}
