//! The world map as a value: the view state machine, its create tail and its
//! input arms.

// Client arithmetic operation for operation, and the client's own exact float
// compares (`maps/transform.rs` "Precision").
#![allow(clippy::float_cmp)]

use crate::maps::transform::{
    Rect4f, Rect4u, WorldMapPos, clamp_focus, frame_to_world_map, world_map_view_rect,
};
use thiserror::Error;

use super::icon::{IconPlacement, PlayerSample, rect_is_valid};
use super::tags::{
    LocationTag, TagContext, TagEnvironment, TagStyle, overview_style, tags_enabled,
};
use super::zone::{ZoneMapData, rect_centre, zone_placement};

/// Timer 1, click-to-zoom-out, `0.2 s` (`0x3e4ccccd`).
pub(super) const CLICK_ZOOM_OUT_SECONDS: f32 = 0.2;
/// A button-0 move of `dx² + dy² >= 9.0` from the press starts a drag.
pub(super) const DRAG_START_SQ: f32 = 9.0;
/// Timer 0, the close after a travel request, `0.5 s`
/// (`0x3f000000`).
pub(super) const CLOSE_AFTER_TRAVEL_SECONDS: f32 = 0.5;
/// A continent larger than `0x800` world-map units on either axis zooms
/// (`< 0x801` on both = fixed).
const ZOOMABLE_ABOVE: u32 = 0x801;
/// A position is "known" when both coordinates are `|v| >= 0.0001`.
const KNOWN_EPSILON: f32 = 0.0001;
/// The client's "no position" sentinel, `(+Inf, +Inf)`.
const NO_POSITION: [f32; 2] = [f32::INFINITY, f32::INFINITY];
/// Mouse buttons by bit: `1 << n` is button `n`.
const BUTTON_0: u32 = 1;
/// A release returns to [`ViewState::ZoomedIn`] only when no button in `0b101` is still held.
const BUTTONS_0_AND_2: u32 = 5;
/// The view state. Value 1 is never stored and is not modelled.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum ViewState {
    /// `0`: drag-scrolling.
    DragScrolling,
    /// `2`: zoomed in, idle.
    ZoomedIn,
    /// `3`: zoomed out, idle.
    ZoomedOut,
    /// `4`: zooming in.
    ZoomingIn,
    /// `5`: zooming out.
    ZoomingOut,
    /// `6`: the create value. [`WorldMapView::open`] replaces it, as the
    /// create tail does before the first frame.
    Created,
}

/// A fade of a frame or a group of frames: from `from` to `to` over `seconds`. The curve is the
/// drawing's.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Fade {
    /// Start opacity.
    pub from: f32,
    /// End opacity.
    pub to: f32,
    /// Duration.
    pub seconds: f32,
}

/// What the world map reads from the session and its tables on one
/// message.
#[derive(Clone, Copy, Debug)]
pub struct WorldInputs<'a> {
    /// The mission data table, indexed by `EMission`.
    pub zones: &'a [ZoneMapData],
    /// The missions of the continent shown, in order.
    pub world_missions: &'a [u32],
    /// The current mission.
    pub mission: u32,
    /// The current map.
    pub mission_map: u32,
    /// Whether the player observes.
    pub observer: bool,
    /// The player.
    pub player: PlayerSample,
    /// The tag flags' character inputs.
    pub tag_context: TagContext<'a>,
    /// The tag pass's session inputs.
    pub tag_environment: TagEnvironment,
}

/// What one [`WorldMapView::advance`] produced besides its state.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct AdvanceEvents {
    /// Timer 0 fired: close the map (assumed; armed by travel).
    pub close_map: bool,
}

/// Why [`WorldMapView::open`] refused.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Error)]
pub enum WorldMapError {
    /// The current mission has no row in the zone table (the client
    /// would read past its table).
    #[error("mission {0} has no zone data")]
    UnknownMission(u32),
}

/// A one-shot frame timer: `elapsed += dt`, fired and freed once `elapsed >=
/// interval`; setting an id twice gives two timers; a kill frees every node
/// with that id.
#[derive(Clone, Copy, Debug, PartialEq)]
pub(super) struct FrameTimer {
    pub(super) id: u32,
    pub(super) interval: f32,
    pub(super) elapsed: f32,
}

/// The world map's view. Session-owned; it survives hide and show.
#[derive(Clone, Debug)]
#[allow(clippy::struct_excessive_bools, reason = "the client's own view flags")]
pub struct WorldMapView {
    /// The world.
    pub(super) world: u32,
    /// The continent bounds.
    pub(super) bounds: Rect4u,
    pub(super) zoomable: bool,
    /// The press position, frame units.
    pub(super) press: [f32; 2],
    pub(super) focus: WorldMapPos,
    /// The scroll target the focus clamp reads.
    pub(super) target: WorldMapPos,
    /// The frame size `[W, H]`.
    pub(super) frame_size: [f32; 2],
    /// The zoom blend `t`.
    pub(super) blend: f32,
    /// The view rect is current.
    pub(super) view_valid: bool,
    /// The last mouse position, frame units.
    pub(super) last_mouse: [f32; 2],
    pub(super) instance_mode: bool,
    /// Instance mode with an icon: the inset is offered.
    pub(super) offer_inset: bool,
    pub(super) state: ViewState,
    /// The transition progress `p`.
    pub(super) progress: f32,
    pub(super) zone_rect: Rect4u,
    pub(super) tag_style: TagStyle,
    /// The client's static: the last good player position.
    pub(super) last_good: WorldMapPos,
    /// The player location last given to the map view.
    pub(super) player_location: WorldMapPos,
    /// The player icon's last placement.
    pub(super) icon: Option<IconPlacement>,
    /// The last fade started on the location tags.
    pub(super) tag_fade: Option<Fade>,
    /// The last fade started on the player icon.
    pub(super) icon_fade: Option<Fade>,
    /// The frame's timer nodes.
    pub(super) timers: Vec<FrameTimer>,
    /// The tags that exist, by mission, in creation order.
    pub(super) tags: Vec<u32>,
}

/// `|v| >= 0.0001` written as the client's two compares (NaN is unknown).
fn is_known(v: f32) -> bool {
    v <= -KNOWN_EPSILON || KNOWN_EPSILON <= v
}

impl WorldMapView {
    /// Create the view and run the create tail for continent `world` with
    /// `bounds`. `last_good` is the client's static last player position (zero
    /// at start); the caller keeps it across views
    /// ([`Self::last_good_position`]).
    ///
    /// The frame size is the create value `(1, 1)` until
    /// [`Self::set_frame_size`], as in the client.
    ///
    /// # Errors
    ///
    /// [`WorldMapError::UnknownMission`] when not observing and
    /// `inputs.mission` has no zone row.
    pub fn open(
        world: u32,
        bounds: Rect4u,
        last_good: WorldMapPos,
        inputs: &WorldInputs<'_>,
    ) -> Result<Self, WorldMapError> {
        let mut view = Self {
            world,
            bounds,
            zoomable: true,
            press: NO_POSITION,
            focus: WorldMapPos::default(),
            target: WorldMapPos::default(),
            frame_size: [1.0, 1.0],
            blend: 0.0,
            view_valid: false,
            last_mouse: NO_POSITION,
            instance_mode: false,
            offer_inset: false,
            state: ViewState::Created,
            progress: 1.0,
            zone_rect: Rect4u::default(),
            tag_style: TagStyle::Initial,
            last_good,
            player_location: WorldMapPos::default(),
            icon: None,
            tag_fade: None,
            icon_fade: None,
            timers: Vec::new(),
            tags: Vec::new(),
        };
        if !inputs.observer {
            let md = usize::try_from(inputs.mission)
                .ok()
                .and_then(|i| inputs.zones.get(i))
                .ok_or(WorldMapError::UnknownMission(inputs.mission))?;
            let placement = zone_placement(md, inputs.mission_map, bounds);
            view.zone_rect = placement.rect;
            view.instance_mode = placement.instance_mode;
            view.offer_inset = placement.offer_inset;
        }
        view.zoomable = !(bounds.x1.wrapping_sub(bounds.x0) < ZOOMABLE_ABOVE
            && bounds.y1.wrapping_sub(bounds.y0) < ZOOMABLE_ABOVE);
        let pos = view.player_position(inputs);
        let known = is_known(pos.x) && is_known(pos.y);
        if !view.zoomable || known {
            view.state = ViewState::ZoomedIn;
            view.set_blend(1.0);
            view.view_rect_now();
            let wanted = if known { pos } else { rect_centre(bounds) };
            view.move_focus(wanted);
        } else {
            view.state = ViewState::ZoomedOut;
            view.set_blend(0.0);
            view.view_rect_now();
        }
        view.update_player_icon(inputs);
        Ok(view)
    }

    /// A new frame size: ignored unless both sides are non-zero; a changed size is stored, the view
    /// rect invalidated and the focus clamped; then a tag pass, culled in states 0 and 2 (and 1),
    /// unculled otherwise.
    pub fn set_frame_size(&mut self, size: [f32; 2], inputs: &WorldInputs<'_>) {
        if size[0] == 0.0 || size[1] == 0.0 {
            return;
        }
        if size != self.frame_size {
            self.frame_size = size;
            self.view_valid = false;
            self.clamp_focus_now();
        }
        self.view_rect_now();
        let cull = matches!(self.state, ViewState::DragScrolling | ViewState::ZoomedIn);
        self.tag_pass(cull, inputs);
    }

    /// Mouse button `button` down at frame position `pos`; `click_gate_open`: a click may zoom.
    ///
    /// - [`ViewState::ZoomedIn`], button 0, zoomable, gate open: arm timer 1
    ///   for 0.2 s and record the press.
    /// - [`ViewState::ZoomedIn`], button 2: start drag-scrolling.
    /// - [`ViewState::ZoomedOut`], button 0: zoom in on `pos`.
    pub fn mouse_down(&mut self, button: u32, pos: [f32; 2], click_gate_open: bool) {
        match (self.state, button) {
            (ViewState::ZoomedIn, 0) => {
                if self.zoomable && click_gate_open {
                    self.set_timer(1, CLICK_ZOOM_OUT_SECONDS);
                    self.press = pos;
                }
            }
            (ViewState::ZoomedIn, 2) => self.begin_drag(),
            (ViewState::ZoomedOut, 0) => self.zoom_in(pos),
            _ => {}
        }
    }

    /// The mouse moved to `pos` with `buttons` held, in this order: the first
    /// move seeds the press and last positions; in [`ViewState::ZoomedIn`] with
    /// button 0 held, `dy² + dx² >= 9` from the press kills timer 1 and starts
    /// a drag; in [`ViewState::DragScrolling`] (including a drag started by
    /// this move) a scroll by `frame_to_world(pos) − frame_to_world(last)` —
    /// the map follows the cursor; then `last = pos`.
    pub fn mouse_move(&mut self, pos: [f32; 2], buttons: u32, inputs: &WorldInputs<'_>) {
        if self.last_mouse == NO_POSITION {
            self.press = pos;
            self.last_mouse = pos;
        }
        if self.state == ViewState::ZoomedIn && buttons & BUTTON_0 != 0 {
            let dx = pos[0] - self.press[0];
            let dy = pos[1] - self.press[1];
            if DRAG_START_SQ <= dy * dy + dx * dx {
                self.kill_timer(1);
                self.begin_drag();
            }
        }
        if self.state == ViewState::DragScrolling {
            let view = self.view_rect_now();
            let from = frame_to_world_map(view, self.frame_size, self.last_mouse);
            let to = frame_to_world_map(view, self.frame_size, pos);
            if let (Some(from), Some(to)) = (from, to) {
                let delta = WorldMapPos {
                    x: to.x - from.x,
                    y: to.y - from.y,
                };
                self.scroll(delta, inputs);
            }
        }
        self.last_mouse = pos;
    }

    /// A button went up and `buttons` are still held: a drag ends in
    /// [`ViewState::ZoomedIn`] once neither button 0 nor 2 is held. It does
    /// **not** touch timer 1.
    pub fn mouse_up(&mut self, buttons: u32) {
        if self.state == ViewState::DragScrolling && buttons & BUTTONS_0_AND_2 == 0 {
            self.state = ViewState::ZoomedIn;
        }
    }

    /// The vertical wheel: with `flags & 2` and in [`ViewState::ZoomedIn`], a
    /// scroll by `(0, v)`. `v` is passed through.
    pub fn wheel(&mut self, v: f32, flags: u32, inputs: &WorldInputs<'_>) {
        if flags & 2 != 0 && self.state == ViewState::ZoomedIn {
            self.scroll(WorldMapPos { x: 0.0, y: v }, inputs);
        }
    }

    /// (**OURS**; the client pans, above): the
    /// wheel between the client's two states — up (`v > 0`) in
    /// [`ViewState::ZoomedOut`] zooms in at the last mouse position (key
    /// `0x13a`'s zoom-in), down in [`ViewState::ZoomedIn`] on a zoomable
    /// world zooms out. Anything else does nothing.
    pub fn wheel_zoom(&mut self, v: f32, inputs: &WorldInputs<'_>) {
        match self.state {
            ViewState::ZoomedOut if v > 0.0 => self.zoom_in(self.last_mouse),
            ViewState::ZoomedIn if v < 0.0 && self.zoomable => self.zoom_out(inputs),
            _ => {}
        }
    }

    /// The horizontal wheel: a scroll by `(−v, 0)`, gated as [`Self::wheel`].
    pub fn wheel_horizontal(&mut self, v: f32, flags: u32, inputs: &WorldInputs<'_>) {
        if flags & 2 != 0 && self.state == ViewState::ZoomedIn {
            self.scroll(WorldMapPos { x: -v, y: 0.0 }, inputs);
        }
    }

    /// Key `0x13a`: zoom out from [`ViewState::ZoomedIn`] on a zoomable world;
    /// zoom in on the last mouse position from [`ViewState::ZoomedOut`].
    pub fn key_toggle_zoom(&mut self, inputs: &WorldInputs<'_>) {
        match self.state {
            ViewState::ZoomedIn if self.zoomable => self.zoom_out(inputs),
            ViewState::ZoomedOut => self.zoom_in(self.last_mouse),
            _ => {}
        }
    }

    /// One frame of `dt` seconds: the frame timers; a tag pass if the view rect went stale; then by
    /// state — [`ViewState::ZoomedIn`] updates the player icon, [`ViewState::ZoomingIn`] and
    /// [`ViewState::ZoomingOut`] advance the zoom (which updates it too).
    pub fn advance(&mut self, dt: f32, inputs: &WorldInputs<'_>) -> AdvanceEvents {
        let mut events = AdvanceEvents::default();
        for id in self.advance_timers(dt) {
            match id {
                0 => events.close_map = true,
                1 if self.state == ViewState::ZoomedIn && self.zoomable => self.zoom_out(inputs),
                _ => {}
            }
        }
        if self.target != self.focus {
            self.view_valid = false;
        }
        if !self.view_valid {
            self.view_rect_now();
            self.tag_pass(true, inputs);
        }
        match self.state {
            ViewState::ZoomedIn => self.update_player_icon(inputs),
            ViewState::ZoomingIn => self.advance_zoom_in(dt, inputs),
            ViewState::ZoomingOut => self.advance_zoom_out(dt, inputs),
            ViewState::DragScrolling | ViewState::ZoomedOut | ViewState::Created => {}
        }
        events
    }

    /// The view state.
    #[must_use]
    pub fn state(&self) -> ViewState {
        self.state
    }

    /// The world shown (the tile prefetch's chunk table).
    #[must_use]
    pub const fn world(&self) -> u32 {
        self.world
    }

    /// The transition progress `p`.
    #[must_use]
    pub fn progress(&self) -> f32 {
        self.progress
    }

    /// The zoom blend `t`: `0` zoomed out, `1` zoomed in.
    #[must_use]
    pub fn blend(&self) -> f32 {
        self.blend
    }

    /// The tag style state.
    #[must_use]
    pub fn tag_style(&self) -> TagStyle {
        self.tag_style
    }

    /// The focus, world-map units.
    #[must_use]
    pub fn focus(&self) -> WorldMapPos {
        self.focus
    }

    /// The frame size `[W, H]`.
    #[must_use]
    pub fn frame_size(&self) -> [f32; 2] {
        self.frame_size
    }

    /// The current view rect ([`world_map_view_rect`]).
    #[must_use]
    pub fn view_rect(&self) -> Rect4f {
        world_map_view_rect(self.blend, self.focus, self.bounds, self.frame_size)
    }

    /// Whether this continent zooms.
    #[must_use]
    pub fn zoomable(&self) -> bool {
        self.zoomable
    }

    /// Instance mode.
    #[must_use]
    pub fn instance_mode(&self) -> bool {
        self.instance_mode
    }

    /// Whether the inset is offered.
    #[must_use]
    pub fn offer_inset(&self) -> bool {
        self.offer_inset
    }

    /// The zone rect.
    #[must_use]
    pub fn zone_rect(&self) -> Rect4u {
        self.zone_rect
    }

    /// Whether the player icon is drawn: the zone rect is non-degenerate.
    #[must_use]
    pub fn player_icon_drawn(&self) -> bool {
        rect_is_valid(self.zone_rect)
    }

    /// The player's world-map position as last given to the map view.
    #[must_use]
    pub fn player_location(&self) -> WorldMapPos {
        self.player_location
    }

    /// The client's static last good position, for the next view.
    #[must_use]
    pub fn last_good_position(&self) -> WorldMapPos {
        self.last_good
    }

    /// The player icon's placement, `None` while it has never been placed
    /// (always, for a degenerate zone rect).
    #[must_use]
    pub fn player_icon(&self) -> Option<IconPlacement> {
        self.icon
    }

    /// The last fade started on the location tags.
    #[must_use]
    pub fn tag_fade(&self) -> Option<Fade> {
        self.tag_fade
    }

    /// The last fade started on the player icon.
    #[must_use]
    pub fn icon_fade(&self) -> Option<Fade> {
        self.icon_fade
    }

    /// The tags that exist, with the style and enable for the current
    /// state.
    #[must_use]
    pub fn tags(&self) -> Vec<LocationTag> {
        let overview = overview_style(self.state, self.tag_style);
        let enabled = tags_enabled(self.state);
        self.tags
            .iter()
            .map(|&mission| LocationTag {
                mission,
                overview_style: overview,
                enabled,
            })
            .collect()
    }

    /// The view rect, marking the cache current.
    pub(super) fn view_rect_now(&mut self) -> Rect4f {
        self.view_valid = true;
        self.view_rect()
    }

    /// The zoom blend, with the client's store-if-different.
    pub(super) fn set_blend(&mut self, t: f32) {
        if t != self.blend {
            self.blend = t;
            self.view_valid = false;
        }
    }

    /// The focus clamp: the target clamped by the transforms'
    /// [`clamp_focus`], stored to target and focus.
    fn clamp_focus_now(&mut self) {
        let c = clamp_focus(self.bounds, self.frame_size, self.target);
        self.target = c;
        self.focus = c;
    }

    /// `focus = target = wanted; invalidate;` clamp the focus, when `wanted`
    /// differs from the focus (create tail, zoom-in, scroll).
    pub(super) fn move_focus(&mut self, wanted: WorldMapPos) {
        if wanted.x != self.focus.x || wanted.y != self.focus.y {
            self.focus = wanted;
            self.target = wanted;
            self.view_valid = false;
            self.clamp_focus_now();
        }
    }

    /// Sets a frame timer: a new node, never a lookup.
    pub(super) fn set_timer(&mut self, id: u32, interval: f32) {
        self.timers.push(FrameTimer {
            id,
            interval,
            elapsed: 0.0,
        });
    }

    /// Kills a frame timer: every node with `id`.
    fn kill_timer(&mut self, id: u32) {
        self.timers.retain(|t| t.id != id);
    }

    /// The frame timers' advance by `dt`: the ids that fired, in node order. At most
    /// two ids are in use, so the result never allocates past two.
    fn advance_timers(&mut self, dt: f32) -> Vec<u32> {
        let mut fired = Vec::new();
        self.timers.retain_mut(|t| {
            t.elapsed += dt;
            if t.elapsed >= t.interval {
                fired.push(t.id);
                false
            } else {
                true
            }
        });
        fired
    }

    /// The move to drag-scrolling.
    fn begin_drag(&mut self) {
        self.state = ViewState::DragScrolling;
    }

    /// A scroll by `delta`: `focus −= delta`, a culled
    /// tag pass and the player icon, every time.
    fn scroll(&mut self, delta: WorldMapPos, inputs: &WorldInputs<'_>) {
        let wanted = WorldMapPos {
            x: self.focus.x - delta.x,
            y: self.focus.y - delta.y,
        };
        self.move_focus(wanted);
        self.view_rect_now();
        self.tag_pass(true, inputs);
        self.update_player_icon(inputs);
    }
}
