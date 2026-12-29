//! The zoom animation: zoom-in and zoom-out.

use crate::maps::transform::frame_to_world_map;

use super::tags::TagStyle;
use super::view::{Fade, ViewState, WorldInputs, WorldMapView};

/// The zoom's length: `p += dt / 0.4` (`f32` `0x3ecccccd`). Also the zoom-in's
/// switch to [`TagStyle::Switching`] at `p >= 0.4`.
pub(super) const ZOOM_SECONDS: f32 = 0.4;
/// Zoom-in: tags and the player icon fade in at `p >= 0.8` (`f32` `0x3f4ccccd`).
pub(super) const ZOOM_IN_FADE_AT: f32 = 0.8;
/// Zoom-out: switch to [`TagStyle::Switching`] at `p >= 0.19999999` (`f32`
/// `0x3e4ccccc`; **not** `0.2f`).
pub(super) const ZOOM_OUT_SWITCH_AT: f32 = 0.199_999_99;
/// Zoom-out: overview style and the tag fade-in at `p >= 0.6` (`f32`
/// `0x3f19999a`; inclusive, not strict).
pub(super) const ZOOM_OUT_FADE_AT: f32 = 0.6;
/// The short fade, `0.08 s` (`f32`
/// `0x3da3d70a`).
pub(super) const FADE_SHORT: f32 = 0.08;
/// The long fade, `0.16 s` (`f32` `0x3e23d70b`
/// — one ulp above the nearest `f32` to `0.16`, so it is
/// written by its bits).
pub(super) const FADE_LONG: f32 = f32::from_bits(0x3e23_d70b);
/// The zoom's smoothstep in the client's operand order: `s·s·3 − (s·s·s + s·s·s)`, the square and
/// the cube each rounded.
pub(super) fn smoothstep(s: f32) -> f32 {
    let sq = s * s;
    let cube = sq * s;
    sq * 3.0 - (cube + cube)
}

impl WorldMapView {
    /// Zoom in on `clickPos`. When
    /// the transforms report the view rect invalid, the focus is left alone.
    pub(super) fn zoom_in(&mut self, click: [f32; 2]) {
        self.progress = 0.0;
        self.state = ViewState::ZoomingIn;
        self.tag_style = TagStyle::Overview;
        let view = self.view_rect_now();
        if let Some(w) = frame_to_world_map(view, self.frame_size, click) {
            self.move_focus(w);
        }
        self.tag_fade = Some(Fade {
            from: 1.0,
            to: 0.0,
            seconds: FADE_LONG,
        });
    }

    /// Zoom out: the uncull
    /// tag pass, then tags and icon fade out over 0.08 s.
    pub(super) fn zoom_out(&mut self, inputs: &WorldInputs<'_>) {
        self.state = ViewState::ZoomingOut;
        self.progress = 0.0;
        self.tag_style = TagStyle::Detail;
        self.tag_pass(false, inputs);
        let out = Fade {
            from: 1.0,
            to: 0.0,
            seconds: FADE_SHORT,
        };
        self.tag_fade = Some(out);
        self.icon_fade = Some(out);
    }

    /// The zoom-in's advance by `dt`.
    pub(super) fn advance_zoom_in(&mut self, dt: f32, inputs: &WorldInputs<'_>) {
        self.progress += dt / ZOOM_SECONDS;
        if self.tag_style == TagStyle::Overview && self.progress >= ZOOM_SECONDS {
            self.tag_style = TagStyle::Switching;
        }
        if self.tag_style == TagStyle::Switching && self.progress >= ZOOM_IN_FADE_AT {
            let fade_in = Fade {
                from: 0.0,
                to: 1.0,
                seconds: FADE_SHORT,
            };
            self.tag_fade = Some(fade_in);
            self.icon_fade = Some(fade_in);
            self.tag_style = TagStyle::Detail;
        }
        let t = if self.progress >= 1.0 {
            self.state = ViewState::ZoomedIn;
            self.tag_pass(true, inputs);
            1.0
        } else {
            smoothstep(self.progress)
        };
        self.set_blend(t);
        if !self.view_valid {
            self.view_rect_now();
        }
        self.update_player_icon(inputs);
    }

    /// The zoom-out's advance by `dt`.
    pub(super) fn advance_zoom_out(&mut self, dt: f32, inputs: &WorldInputs<'_>) {
        // The client adds `dt / 0.4 + p`; one rounded `f32` add either way.
        self.progress += dt / ZOOM_SECONDS;
        if self.tag_style == TagStyle::Detail && self.progress >= ZOOM_OUT_SWITCH_AT {
            self.tag_style = TagStyle::Switching;
        }
        if self.tag_style == TagStyle::Switching && self.progress >= ZOOM_OUT_FADE_AT {
            self.tag_fade = Some(Fade {
                from: 0.0,
                to: 1.0,
                seconds: FADE_LONG,
            });
            self.tag_style = TagStyle::Overview;
        }
        let t = if self.progress >= 1.0 {
            self.state = ViewState::ZoomedOut;
            0.0
        } else {
            smoothstep(1.0 - self.progress)
        };
        self.set_blend(t);
        if !self.view_valid {
            self.view_rect_now();
        }
        self.update_player_icon(inputs);
    }
}
