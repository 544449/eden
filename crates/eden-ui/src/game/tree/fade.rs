//! Opacity and fades: a frame's effective opacity, setting it, fading it, and the fades' advance.

use super::{FADE_DESTROY, FADE_FOCUS, FADE_FROM_SOURCE, Fade, FrameId, Tree};

#[cfg(test)]
thread_local! {
    /// How many frame slots this thread's fade passes visited (a test of
    /// the pass's cost).
    pub(crate) static FADE_VISITS: std::cell::Cell<usize> = const { std::cell::Cell::new(0) };
}

impl Tree {
    /// The opacity frame `id` draws at: its own times every ancestor's,
    /// clamped to 0..=1 (Eden's popups hang off the root). 0 for an unknown
    /// frame.
    pub fn effective_opacity(&self, id: FrameId) -> f32 {
        let mut cur = Some(id);
        let mut k = 1.0_f32;
        while let Some(c) = cur {
            let Some(n) = self.node(c) else { return 0.0 };
            k *= n.opacity;
            cur = n.parent;
        }
        k.clamp(0.0, 1.0)
    }

    /// Sets the frame's own opacity, clamped to 0..=1. A running fade continues
    /// from it: its clock is moved to where its line passes `opacity`.
    #[allow(clippy::float_cmp, reason = "the client's exact test")]
    pub fn set_opacity(&mut self, id: FrameId, opacity: f32) {
        let opacity = if opacity.is_nan() {
            0.0
        } else {
            opacity.clamp(0.0, 1.0)
        };
        let Some(n) = self.node_mut(id) else { return };
        if n.opacity == opacity {
            return;
        }
        n.opacity = opacity;
        if let Some(f) = &mut n.fade {
            f.elapsed = f.elapsed_at(opacity);
        }
        self.drop_hidden_state();
    }

    /// The frame's own opacity ([`Self::set_opacity`], [`Self::fade`]); 1
    /// for an unknown frame.
    pub fn opacity(&self, id: FrameId) -> f32 {
        self.node(id).map_or(1.0, |n| n.opacity)
    }

    /// Whether a [`Self::fade`] is running on the frame.
    pub fn is_fading(&self, id: FrameId) -> bool {
        self.node(id).is_some_and(|n| n.fade.is_some())
    }

    /// A linear fade of the frame's own opacity toward `target`, ticked by
    /// [`Self::advance`]. With [`FADE_FROM_SOURCE`] the opacity jumps to
    /// `source` first; without it the fade continues from the current opacity,
    /// its clock started at `seconds · (current − source) / (target − source)`
    /// (so a fade reversed half way takes half the time). Each tick: `elapsed
    /// += dt`, opacity = `source + (target − source) · min(elapsed / seconds,
    /// 1)` (`target` when `seconds` is 0); once `elapsed ≥ seconds` the fade
    /// ends, giving the frame the key focus ([`FADE_FOCUS`]) and removing it
    /// ([`FADE_DESTROY`]). A new fade replaces a running one, flags included.
    /// Opacities are clamped to 0..=1 and `seconds` to ≥ 0.
    pub fn fade(&mut self, id: FrameId, source: f32, target: f32, seconds: f32, flags: u32) {
        let unit = |v: f32| if v.is_nan() { 0.0 } else { v.clamp(0.0, 1.0) };
        let seconds = if seconds.is_nan() {
            0.0
        } else {
            seconds.max(0.0)
        };
        let Some(n) = self.node_mut(id) else { return };
        if flags & FADE_FROM_SOURCE != 0 {
            n.opacity = unit(source);
        }
        let mut f = Fade {
            seconds,
            elapsed: 0.0,
            flags,
            source: unit(source),
            target: unit(target),
        };
        f.elapsed = f.elapsed_at(n.opacity);
        n.fade = Some(f);
        self.fading.insert(id);
        self.drop_hidden_state();
    }

    /// The fade pass over every running fade (the [`Tree`]'s index of them, in
    /// id order); then the [`FADE_FOCUS`] and [`FADE_DESTROY`] ends.
    pub(super) fn advance_fades(&mut self, dt: f32) {
        if self.fading.is_empty() {
            return;
        }
        let mut ended = Vec::new();
        for id in std::mem::take(&mut self.fading) {
            #[cfg(test)]
            FADE_VISITS.set(FADE_VISITS.get().saturating_add(1));
            let Some(n) = self.node_mut(id) else { continue };
            let Some(f) = &mut n.fade else { continue };
            f.elapsed += dt;
            n.opacity = if f.seconds > 0.0 {
                (f.target - f.source) * (f.elapsed / f.seconds).min(1.0) + f.source
            } else {
                f.target
            };
            if f.seconds <= f.elapsed {
                ended.push((id, f.flags));
                n.fade = None;
            } else {
                self.fading.insert(id);
            }
        }
        for (id, flags) in ended {
            if flags & FADE_FOCUS != 0 && self.node(id).is_some() {
                self.set_key_focus(Some(id));
            }
            if flags & FADE_DESTROY != 0 {
                self.remove(id);
            }
        }
        self.drop_hidden_state();
    }
}
