//! An Eden widget placed by the user, as GWToolbox's are
//! (`eden_client::qol::widget_layout` has the rules and the saved file).
//!
//! | Here | GWToolbox (`origin/dev`) |
//! |---|---|
//! | [`set_unlocked`] `true`: the body moves it, the bottom-right grip sizes it | an `ImGui` window without `NoMove` / `NoResize` (`ToolboxUIElement::GetWinFlags` 248–251, "Unlock move all") |
//! | [`set_unlocked`] `false`: no handles, and no mouse at all (clicks reach the game) | `ToolboxWidget::GetWinFlags` 16–17: `NoInputs` while `lock_move` and `lock_size` (both `true` for widgets, `ToolboxWidget.h` 7) |
//! | [`place_of`], [`rect_of`]: device px | the layout file's `pos` / `size` |
//!
//! Eden's divergence, recorded: one switch for every widget (GWToolbox's
//! `move_all`); the per-widget locks are not offered (they stay locked).
//!
//! Source: behaviour transcribed from GWToolbox++
//! `ToolboxUIElement.cpp` / `ToolboxWidget.{h,cpp}`.

use eden_client::qol::widget_layout::WidgetPlace;

use super::{FrameId, Nonclient, Rect, Tree, Unit};

/// GWToolbox's `available_frame_labels` (`ToolboxUIElement.cpp` 22-25,
/// `e5189c58c`): the "Snap to Frame" choices, each its shown label and the
/// client frame's name (`GetFrameByLabel`, a case-insensitive hash: Eden's
/// skill bar is `SkillBar`).
pub const SNAP_FRAMES: [(&str, &str); 9] = [
    ("Compass", "Compass"),
    ("Effects Monitor", "Effects"),
    ("Inventory", "Inventory"),
    ("Mission Map", "MapWindow"),
    ("Quest Log", "Quest"),
    ("Skillbar", "Skillbar"),
    ("Target", "Target"),
    ("Upkeep Monitor", "SkillUpkeep"),
    ("Weapon Bar", "WeaponBar"),
];

/// `UpdateCachedFrameStates`: [`SNAP_FRAMES`]`[index]`'s frame's top-left on
/// the screen, rounded, frame units; `None` when it is not open and shown.
#[must_use]
pub fn snap_origin(tree: &Tree, index: usize) -> Option<[Unit; 2]> {
    let (_, name) = SNAP_FRAMES.get(index)?;
    let frame = tree.find_by_hash(super::tree::frame_name_hash(name))?;
    if !tree.visible(frame) {
        return None;
    }
    let r = tree.abs_rect(frame)?;
    Some([r.x.round(), r.y.round()])
}

/// The [`SNAP_FRAMES`] entry whose open frame holds `p` (frame units), the
/// first in the list.
#[must_use]
pub fn snap_frame_at(tree: &Tree, p: [Unit; 2]) -> Option<usize> {
    (0..SNAP_FRAMES.len()).find(|&i| {
        let Some((_, name)) = SNAP_FRAMES.get(i) else {
            return false;
        };
        tree.find_by_hash(super::tree::frame_name_hash(name))
            .filter(|&f| tree.visible(f))
            .and_then(|f| tree.abs_rect(f))
            .is_some_and(|r| r.hit(p))
    })
}

/// `UpdateLocationAgainstSnappedFrame`: `frame` moved to its snapped
/// frame's top-left plus `offset` (frame units), while that frame is open;
/// `true` when it moved.
pub fn follow_snap(tree: &mut Tree, frame: FrameId, index: usize, offset: [Unit; 2]) -> bool {
    let (Some(origin), Some(r)) = (snap_origin(tree, index), tree.rect(frame)) else {
        return false;
    };
    let at = [origin[0] + offset[0], origin[1] + offset[1]];
    if (r.x - at[0]).abs() < 0.5 && (r.y - at[1]).abs() < 0.5 {
        return false;
    }
    tree.set_rect(frame, Rect::new(at[0], at[1], r.w, r.h));
    true
}

/// The smallest a widget is sized to, px (`ImGui`'s window minimum, 32).
pub const MIN_PX: f32 = 32.0;

/// `tree`'s device px per frame unit.
fn unit(tree: &Tree) -> f32 {
    tree.scale().px_per_unit.max(f32::EPSILON)
}

/// `place` (device px) in `tree`'s frame units.
#[must_use]
#[allow(clippy::many_single_char_names, reason = "the client's rect terms")]
pub fn rect_of(tree: &Tree, place: WidgetPlace) -> Rect {
    let u = unit(tree);
    #[allow(clippy::cast_precision_loss, reason = "a screen coordinate")]
    let [x, y, w, h] = place.map(|v| v as f32 / u);
    Rect::new(x, y, w, h)
}

/// Where `frame` is now, device px; `None` while a press holds the capture
/// (a drag or a size not finished yet).
#[must_use]
pub fn place_of(tree: &Tree, frame: FrameId) -> Option<WidgetPlace> {
    if tree.has_capture() {
        return None;
    }
    let u = unit(tree);
    let r = tree.rect(frame)?;
    #[allow(
        clippy::cast_possible_truncation,
        clippy::cast_sign_loss,
        reason = "a rounded, clamped screen coordinate"
    )]
    let px = |v: Unit| (v * u).round().max(0.0) as u32;
    Some([px(r.x), px(r.y), px(r.w), px(r.h)])
}

/// One widget frame's placement state: the saved place
/// applied once per frame opened, the lock switch, and a finished user move
/// or size handed back once.
#[derive(Clone, Copy, Debug, Default)]
pub struct Placement {
    /// The frame this state belongs to (a reopened widget starts over).
    frame: Option<FrameId>,
    /// The place last applied or handed back.
    known: Option<WidgetPlace>,
    /// The lock state applied.
    unlocked: Option<Unlock>,
    /// The device px per frame unit [`Self::known`]
    /// was taken at (a scale change moves the frame on the screen, which is
    /// not the user's move).
    unit: f32,
    /// The default place's left-top while
    /// the widget is at it (no saved place, not moved by the user), and
    /// where [`keep_clear`] last put it.
    home: Option<[Unit; 2]>,
    cleared: Option<[Unit; 2]>,
    /// Where the widget was opened, before its saved place.
    first: Option<Rect>,
}

impl Placement {
    /// A placement not applied yet.
    #[must_use]
    pub const fn new() -> Self {
        Self {
            frame: None,
            known: None,
            unlocked: None,
            unit: 0.0,
            home: None,
            cleared: None,
            first: None,
        }
    }

    /// `frame` back at its default place, as if it had never been moved; its
    /// saved place is the host's to drop.
    pub fn reset(&mut self, tree: &mut Tree, frame: FrameId) {
        let Some(first) = self.first.filter(|_| self.frame == Some(frame)) else {
            return;
        };
        tree.set_rect(frame, first);
        self.home = Some([first.x, first.y]);
        self.cleared = None;
        self.absorb(tree, frame);
    }

    /// `frame` at `saved` the first time (a place with no size is skipped),
    /// under `unlocked` ([`set_unlocked`]); a place the user finished moving
    /// or sizing it to is handed back once for the host to save.
    pub fn apply(
        &mut self,
        tree: &mut Tree,
        frame: FrameId,
        saved: Option<WidgetPlace>,
        unlocked: impl Into<Unlock>,
    ) -> Option<WidgetPlace> {
        if self.frame != Some(frame) {
            *self = Self {
                frame: Some(frame),
                ..Self::default()
            };
        }
        if self.known.is_none() {
            self.first = tree.rect(frame);
            if let Some(at) = saved.filter(|p| p[2] > 0 && p[3] > 0) {
                let r = rect_of(tree, at);
                tree.set_rect(frame, r);
                // A saved place the screen no longer holds is
                // brought back onto it (the file keeps it until a move).
                super::toolbox::keep_on_screen(tree, frame);
            } else {
                self.home = tree.rect(frame).map(|r| [r.x, r.y]);
            }
            self.known = place_of(tree, frame);
            self.unit = unit(tree);
        }
        if self.unit.to_bits() != unit(tree).to_bits() {
            self.absorb(tree, frame);
        }
        self.clear_home(tree, frame);
        let unlocked = unlocked.into();
        if self.unlocked != Some(unlocked) {
            set_unlocked(tree, frame, unlocked);
            self.unlocked = Some(unlocked);
        }
        let now = place_of(tree, frame)?;
        if self.known == Some(now) {
            return None;
        }
        self.known = Some(now);
        // The user's move: the default place is left.
        self.home = None;
        Some(now)
    }

    /// A widget at its default place kept
    /// clear of the chat window's button and the screen's bottom
    /// ([`keep_clear`], from the default each frame, so a smaller interface
    /// size brings it back); one found elsewhere (a snap, a drag in
    /// progress) is left.
    fn clear_home(&mut self, tree: &mut Tree, frame: FrameId) {
        let (Some(home), Some(r)) = (self.home, tree.rect(frame)) else {
            return;
        };
        let at = |p: [Unit; 2]| (r.x - p[0]).abs() < 0.01 && (r.y - p[1]).abs() < 0.01;
        if !at(self.cleared.unwrap_or(home)) && !at(home) {
            self.home = None;
            return;
        }
        let target = keep_clear(tree, Rect::new(home[0], home[1], r.w, r.h));
        if !at([target.x, target.y]) {
            tree.set_rect(frame, Rect::new(target.x, target.y, r.w, r.h));
            self.absorb(tree, frame);
        }
        self.cleared = Some([target.x, target.y]);
    }

    /// `frame` was moved by its host (kept on the
    /// screen) or by a scale change, not by the user: the place is taken as
    /// known, so [`Self::apply`] does not hand it back to be saved.
    pub fn host_moved(&mut self, tree: &Tree, frame: FrameId) {
        if self.frame != Some(frame) {
            return;
        }
        self.absorb(tree, frame);
    }

    /// `frame`'s host places it (the
    /// timers' column keeps itself clear): its default place is not
    /// [`keep_clear`]ed here.
    pub fn claim(&mut self, frame: FrameId) {
        if self.frame == Some(frame) {
            self.home = None;
            self.cleared = None;
        }
    }

    /// The place taken as known (not the user's).
    fn absorb(&mut self, tree: &Tree, frame: FrameId) {
        if let Some(now) = place_of(tree, frame) {
            self.known = Some(now);
            self.unit = unit(tree);
        }
    }

    /// [`Self::apply`] for a captioned window (GWToolbox's
    /// windows move by their title bar, `lock_move` off by default,
    /// `ToolboxUIElement.h` 47): no lock, its own handles kept.
    pub fn apply_window(
        &mut self,
        tree: &mut Tree,
        frame: FrameId,
        saved: Option<WidgetPlace>,
    ) -> Option<WidgetPlace> {
        if self.frame != Some(frame) {
            *self = Self {
                frame: Some(frame),
                ..Self::default()
            };
        }
        if self.known.is_none() {
            if let Some(at) = saved.filter(|p| p[2] > 0 && p[3] > 0) {
                let r = rect_of(tree, at);
                tree.set_rect(frame, r);
                // A saved place the screen no longer holds is
                // brought back onto it (the file keeps it until a move).
                super::toolbox::keep_on_screen(tree, frame);
            }
            self.known = place_of(tree, frame);
        }
        let now = place_of(tree, frame)?;
        if self.known == Some(now) {
            return None;
        }
        self.known = Some(now);
        Some(now)
    }
}

/// The room a widget's default place
/// keeps from the screen's edges and the client's frames, frame units
/// (**OURS**).
pub const CLEAR_GAP: Unit = 8.0;
/// The chat window's state button's frame name.
const CHAT_TOGGLE: &str = "BtnStateSwitch";
/// The client's Menu bar's frame name (the bottom-left Menu button).
const MENU_BAR: &str = "StartMenuBar";

/// `name`'s shown frame's rect on the screen.
fn shown_rect(tree: &Tree, name: &str) -> Option<Rect> {
    tree.find_by_hash(super::tree::frame_name_hash(name))
        .filter(|&f| tree.visible(f))
        .and_then(|f| tree.abs_rect(f))
}

/// The chat window's state button
/// (`BtnStateSwitch`, on the screen's left edge) while shown.
#[must_use]
pub fn chat_toggle(tree: &Tree) -> Option<Rect> {
    shown_rect(tree, CHAT_TOGGLE)
}

/// The lowest a widget spanning `left ..
/// right` may reach: the screen's bottom, or above the client's Menu bar
/// where the bar is under it.
#[must_use]
pub fn bottom_limit(tree: &Tree, left: Unit, right: Unit) -> Unit {
    let floor = tree.scale().screen[1] - CLEAR_GAP;
    shown_rect(tree, MENU_BAR)
        .filter(|r| r.x < right && left < r.right())
        .map_or(floor, |r| floor.min(r.y - CLEAR_GAP))
}

/// The one rule for a widget's default
/// place (**OURS**: GWToolbox's widgets stand in device px, Eden's follow
/// the interface size): `rect` moved up to end above [`bottom_limit`] (not
/// above the screen's top), then right of the [`chat_toggle`] where it
/// lies over it.
#[must_use]
pub fn keep_clear(tree: &Tree, rect: Rect) -> Rect {
    let bottom = bottom_limit(tree, rect.x, rect.right());
    let y = if rect.bottom() > bottom {
        (bottom - rect.h).max(CLEAR_GAP)
    } else {
        rect.y
    };
    let x = match chat_toggle(tree) {
        Some(t)
            if rect.x < t.right() && t.x < rect.right() && y < t.bottom() && t.y < y + rect.h =>
        {
            t.right() + CLEAR_GAP
        }
        _ => rect.x,
    };
    Rect::new(x, y, rect.w, rect.h)
}

/// A shot page's widget `frame` at its
/// default place under [`keep_clear`], as the HUD's placement puts it each
/// frame (a shot page opens widgets outside that pass).
pub fn place_default(tree: &mut Tree, frame: FrameId) {
    let _ = Placement::new().apply(tree, frame, None, false);
}

/// A widget's body when it is made of line frames: draws nothing, its lines
/// are its children.
#[derive(Debug, Default)]
pub struct WidgetBox;

impl super::Control for WidgetBox {
    fn kind(&self) -> &'static str {
        "widget_box"
    }

    fn draw(&self, _: &super::FrameView<'_>, _: &mut super::DrawList, _: &mut super::Resources) {}
}

/// A widget's two locks undone: GWToolbox's `lock_move` / `lock_size` off,
/// or "Unlock move all" (`ToolboxWidget::GetWinFlags`: `NoMove` /
/// `NoResize` each, `NoInputs` while both hold). A `bool` is both.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct Unlock {
    /// The body is the move handle.
    pub moves: bool,
    /// The bottom-right grip sizes it.
    pub sizes: bool,
}

impl From<bool> for Unlock {
    fn from(both: bool) -> Self {
        Self {
            moves: both,
            sizes: both,
        }
    }
}

/// Unlocked to move: the body is the move handle; to size: the bottom-right
/// grip sizes it (at least [`MIN_PX`]); both locked: no handles and no mouse.
pub fn set_unlocked(tree: &mut Tree, frame: FrameId, unlocked: impl Into<Unlock>) {
    let Unlock { moves, sizes } = unlocked.into();
    let min = MIN_PX / unit(tree);
    let nonclient = (moves || sizes).then(|| {
        use super::window_styles::WindowKind;
        let caption = if moves {
            Rect::new(0.0, 0.0, 0.0, f32::MAX)
        } else {
            Rect::default()
        };
        // A GWToolbox widget; `NoResize` while its size is locked.
        let kind = if sizes {
            WindowKind::Toolbox
        } else {
            WindowKind::ToolboxFixed
        };
        Nonclient::new(caption, kind, [min; 2])
    });
    tree.set_nonclient(frame, nonclient);
    tree.set_mouse_enabled(frame, moves || sizes);
}

#[cfg(test)]
mod tests {
    use super::{Placement, SNAP_FRAMES, WidgetBox, follow_snap, snap_frame_at, snap_origin};
    use crate::game::{FrameSpec, Rect, ScaleInputs, Tree, UiScale, UiScaleLevel};

    /// A widget's two locks apart (`ToolboxWidget::GetWinFlags`):
    /// move only: a move handle, no size grip; size only: a grip, no
    /// handle; both locked: no mouse at all. **Fails if** one lock drives
    /// both (the former single switch).
    #[test]
    fn each_lock_takes_its_own_handle() {
        use super::{Unlock, set_unlocked};
        let mut t = crate::game::test_support::stepped_tree([1024, 768]);
        let root = t.root();
        let w = t.add(
            root,
            FrameSpec::new(Rect::new(10.0, 10.0, 40.0, 20.0), Box::new(WidgetBox)),
        );
        let lock = |moves, sizes| Unlock { moves, sizes };
        set_unlocked(&mut t, w, lock(true, false));
        let nc = t.nonclient(w).expect("a move handle");
        assert!(nc.caption.h > 0.0 && nc.resizable() == [false; 2]);
        set_unlocked(&mut t, w, lock(false, true));
        let nc = t.nonclient(w).expect("a size grip");
        assert!(nc.caption.h <= 0.0 && nc.resizable() != [false; 2]);
        set_unlocked(&mut t, w, false);
        assert!(t.nonclient(w).is_none() && !t.mouse_enabled(w));
        set_unlocked(&mut t, w, true);
        assert!(t.mouse_enabled(w));
    }

    /// The skill bar (named `SkillBar`, matched case-insensitively as
    /// GWToolbox's "Skillbar") is a snap frame; a point on it picks it; a
    /// snapped widget follows its top-left at the offset; a hidden frame is
    /// none.
    #[test]
    fn a_widget_follows_its_snapped_frame() {
        let mut t = crate::game::test_support::stepped_tree([1024, 768]);
        let root = t.root();
        let bar = t.add(
            root,
            FrameSpec::new(Rect::new(100.0, 600.0, 300.0, 50.0), Box::new(WidgetBox)),
        );
        t.set_identity(bar, None, Some("SkillBar"));
        let widget = t.add(
            root,
            FrameSpec::new(Rect::new(0.0, 0.0, 40.0, 20.0), Box::new(WidgetBox)),
        );
        let skillbar = SNAP_FRAMES
            .iter()
            .position(|(l, _)| *l == "Skillbar")
            .expect("listed");
        assert_eq!(snap_frame_at(&t, [150.0, 620.0]), Some(skillbar));
        assert_eq!(snap_frame_at(&t, [10.0, 10.0]), None);
        assert_eq!(snap_origin(&t, skillbar), Some([100.0, 600.0]));
        assert!(follow_snap(&mut t, widget, skillbar, [5.0, -30.0]));
        let r = t.rect(widget).expect("placed");
        assert_eq!([r.x, r.y], [105.0, 570.0]);
        assert!(
            !follow_snap(&mut t, widget, skillbar, [5.0, -30.0]),
            "already there"
        );
        t.set_visible(bar, false);
        assert_eq!(snap_origin(&t, skillbar), None);
    }

    /// A move by the widget's host or by a change
    /// of interface size is not handed back to be saved; the user's is.
    /// Fails if `apply` skips the scale check.
    #[test]
    fn only_the_users_move_is_saved() {
        let res = crate::game::test_support::stepped_resources();
        let scale = |level| UiScale::new(ScaleInputs::desktop(level), &res.heights(0), [1280, 800]);
        let mut t = Tree::new(scale(UiScaleLevel::Normal));
        let root = t.root();
        let w = t.add(
            root,
            FrameSpec::new(Rect::new(10.0, 20.0, 40.0, 20.0), Box::new(WidgetBox)),
        );
        let mut p = Placement::default();
        assert_eq!(p.apply(&mut t, w, None, false), None, "opened");
        t.set_scale(scale(UiScaleLevel::Larger));
        assert_eq!(p.apply(&mut t, w, None, false), None, "a scale change");
        t.set_rect(w, Rect::new(10.0, 5.0, 40.0, 20.0));
        p.host_moved(&t, w);
        assert_eq!(p.apply(&mut t, w, None, false), None, "the host's move");
        t.set_rect(w, Rect::new(30.0, 5.0, 40.0, 20.0));
        assert!(p.apply(&mut t, w, None, false).is_some(), "the user's move");
    }

    /// A widget at its default place over
    /// the chat window's button moves right of it, one past the screen's
    /// bottom moves up, above the Menu bar; a smaller size brings it back;
    /// one the user moved, or the host claimed, is left. Fails if `clear_home`
    /// returns at once.
    #[test]
    fn a_default_placed_widget_keeps_clear_of_the_chat_button() {
        let res = crate::game::test_support::stepped_resources();
        let scale = |level| UiScale::new(ScaleInputs::desktop(level), &res.heights(0), [1280, 800]);
        let mut t = Tree::new(scale(UiScaleLevel::Normal));
        let root = t.root();
        let toggle = t.add(
            root,
            FrameSpec::new(Rect::new(6.0, 500.0, 40.0, 32.0), Box::new(WidgetBox)),
        );
        t.set_identity(toggle, None, Some("BtnStateSwitch"));
        let menu = t.add(
            root,
            FrameSpec::new(Rect::new(0.0, 770.0, 80.0, 30.0), Box::new(WidgetBox)),
        );
        t.set_identity(menu, None, Some("StartMenuBar"));
        let widget = t.add(
            root,
            FrameSpec::new(Rect::new(16.0, 490.0, 100.0, 40.0), Box::new(WidgetBox)),
        );
        let mut first = Placement::new();
        assert_eq!(
            first.apply(&mut t, widget, None, true),
            None,
            "not the user's"
        );
        let at = |t: &Tree| t.rect(widget).map(|r| [r.x, r.y]).expect("open");
        assert_eq!(at(&t), [54.0, 490.0], "right of the button");
        t.set_rect(toggle, Rect::new(6.0, 100.0, 40.0, 32.0));
        assert_eq!(first.apply(&mut t, widget, None, true), None);
        assert_eq!(at(&t), [16.0, 490.0], "clear again: back home");
        t.set_rect(widget, Rect::new(16.0, 750.0, 100.0, 40.0));
        assert!(
            first.apply(&mut t, widget, None, true).is_some(),
            "the user's move"
        );
        assert_eq!(at(&t), [16.0, 750.0], "left where the user put it");
        let mut low = Placement::new();
        let below = t.add(
            root,
            FrameSpec::new(Rect::new(200.0, 790.0, 100.0, 40.0), Box::new(WidgetBox)),
        );
        let _ = low.apply(&mut t, below, None, true);
        assert_eq!(
            t.rect(below).map(|r| r.y),
            Some(800.0 - 8.0 - 40.0),
            "above the bottom"
        );
        let mut claimed = Placement::new();
        let over = t.add(
            root,
            FrameSpec::new(Rect::new(10.0, 760.0, 100.0, 20.0), Box::new(WidgetBox)),
        );
        let _ = claimed.apply(&mut t, over, None, true);
        assert_eq!(
            t.rect(over).map(|r| r.y),
            Some(770.0 - 8.0 - 20.0),
            "above the Menu bar"
        );
        t.set_rect(over, Rect::new(10.0, 760.0, 100.0, 20.0));
        claimed.host_moved(&t, over);
        claimed.claim(over);
        let _ = claimed.apply(&mut t, over, None, true);
        assert_eq!(
            t.rect(over).map(|r| r.y),
            Some(760.0),
            "the host's to place"
        );
    }
}
