//! The post-process override,
//! driven per frame.
//!
//! The local player's death and resurrection set it, unless observing.
//! Cinematic statements 82–86 make the same override calls ([`DeathTint::call`], routed by
//! the cinematic host). Every frame the override takes the environment's bloom and
//! steps. It then draws:
//! - The live bloom (the grey), with or without post effects.
//! - With the *Post-processing* option on, the motion blur and the tint.
//!
//! The state is `eden_client::post_override`; this holds it beside the map's
//! clock and hands the renderer its frame ([`draw`]).

pub use eden_base::world_types::POST_PROCESS_SWITCH;
use eden_client::map_content::sky::{MapPost, post_grey};
use eden_client::post_override::{Combine, EnvTint, PostOverride, PostOverrideCall};
use eden_render::post::{PostDistort, PostMotionBlur, PostTint};

/// What is drawn this frame from the override.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct PostFrame {
    /// The tint combine, `None` for none.
    pub tint: Option<PostTint>,
    /// The grey from the live bloom, `None` for no quad.
    pub grey: Option<u8>,
    /// The motion blur, `None` for none.
    pub motion_blur: Option<PostMotionBlur>,
    /// The distortion (a drink's), `None` for none.
    pub distort: Option<PostDistort>,
}

/// The override, the dead bit it last saw and the map it belongs to.
#[derive(Debug, Default)]
pub struct DeathTint {
    over: PostOverride,
    dead: bool,
    map: Option<u32>,
    last: Option<std::time::Instant>,
}

impl DeathTint {
    /// One frame on map `map`: the player's `dead` bit and `observing` (no
    /// tint while observing), the map's post block `post`. Returns what to
    /// draw.
    pub fn frame(
        &mut self,
        map: u32,
        (dead, observing): (bool, bool),
        post: Option<MapPost>,
    ) -> PostFrame {
        let now = std::time::Instant::now();
        let dt = self
            .last
            .map_or(0.0, |last| now.duration_since(last).as_secs_f32());
        self.last = Some(now);
        self.step(map, (dead, observing), post, dt)
    }

    /// A cinematic's override call (statements 82–86).
    pub fn call(&mut self, call: PostOverrideCall) {
        self.over.call(call);
    }

    /// [`DeathTint::frame`] over `dt` seconds.
    fn step(
        &mut self,
        map: u32,
        (dead, observing): (bool, bool),
        post: Option<MapPost>,
        dt: f32,
    ) -> PostFrame {
        // A map change resets the override.
        if self.map != Some(map) {
            self.over.reset();
            self.map = Some(map);
        }
        if dead != self.dead {
            if dead {
                self.over.player_died(observing);
            } else {
                self.over.player_resurrected(observing);
            }
            self.dead = dead;
        }
        self.advance(post, dt)
    }

    /// Hands the override `post`'s bloom, steps it by `dt`, and returns what to
    /// draw.
    fn advance(&mut self, post: Option<MapPost>, dt: f32) -> PostFrame {
        let env = post.map_or(EnvTint::NEUTRAL, |post| post.tint);
        self.over.set_env_bloom(post.map_or(0.0, |post| post.bloom));
        let live = self.over.advance(dt, env);
        let on = eden_render::switches::on(POST_PROCESS_SWITCH);
        // The grey follows the live bloom; with no post block the map draws
        // none (`MapPost` absent: no quad, as at load).
        let grey = post.and_then(|_| post_grey(self.over.live_bloom(), false));
        if !self.over.live() {
            // A map's own tint (alive) is not drawn (it changes every `A > 0`
            // map's look); no override, no blur.
            return PostFrame {
                tint: None,
                grey,
                motion_blur: None,
                distort: None,
            };
        }
        let motion_blur = self
            .over
            .live_motion_blur()
            .drawn()
            .filter(|_| on)
            .map(|blur| PostMotionBlur {
                amount: blur.amount,
                zoom: blur.zoom,
            });
        let combine = live.combine();
        // Drawn inside the bloom / tint combine, so only beside one of them.
        let distort = self
            .over
            .live_distort()
            .and_then(|d| d.drawn(self.over.live_bloom(), combine != Combine::Plain))
            .filter(|_| on)
            .map(|d| PostDistort {
                amount: d.amount,
                frequency: d.frequency,
                phase: d.phase,
            });
        PostFrame {
            tint: tint(combine, on),
            grey,
            motion_blur,
            distort,
        }
    }
}

/// What `combine` draws, only with post effects `on`.
fn tint(combine: Combine, on: bool) -> Option<PostTint> {
    match combine {
        _ if !on => None,
        Combine::Plain => None,
        Combine::Desat { saturation } => Some(PostTint {
            saturation,
            colour: [0.0; 4],
        }),
        Combine::ColourTint {
            amount,
            saturation,
            colour: [r, g, b],
        } => Some(PostTint {
            saturation,
            colour: [r, g, b, amount],
        }),
    }
}

/// Hands `frame` to the renderer: the grey, the tint, the motion blur.
pub fn draw(frame: PostFrame, renderer: &mut impl eden_mapdraw::map_surface::MapSurface) {
    renderer.set_post_grey(frame.grey);
    renderer.set_post_tint(frame.tint);
    renderer.set_post_motion_blur(frame.motion_blur);
    renderer.set_post_distort(frame.distort);
}

#[cfg(test)]
mod tests {
    use super::{DeathTint, MapPost, PostOverrideCall};
    use eden_client::post_override::{EnvTint, drinking_calls};

    /// A map with bloom 0.5 and a neutral tint.
    const POST: MapPost = MapPost {
        bloom: 0.5,
        grey: Some(159),
        tint: EnvTint::NEUTRAL,
    };

    /// `frames` 60 Hz frames.
    fn run(tint: &mut DeathTint, dead: bool, frames: u32) -> Option<f32> {
        let mut last = None;
        for _ in 0..frames {
            last = tint
                .step(1, (dead, false), Some(POST), 1.0 / 60.0)
                .tint
                .map(|t| t.saturation);
        }
        last
    }

    /// The dead player's frame desaturates toward 0.4 · 0.98 + 0.008 over
    /// the 4 s apply, back to none after the 1 s revert; an observer's never
    /// does; a map change drops it. **Fails if** the edges are not taken
    /// (no tint), or the reset is missing (the tint survives the map).
    #[test]
    fn the_player_s_death_desaturates_the_frame_and_resurrection_restores_it() {
        let mut tint = DeathTint::default();
        assert_eq!(run(&mut tint, false, 60), None, "alive");
        let early = run(&mut tint, true, 60).expect("tinted after 1 s");
        let late = run(&mut tint, true, 420).expect("tinted after 8 s");
        assert!(early > late, "fading in: {early} then {late}");
        assert!(
            (late - (0.4 * 0.98 + 0.008)).abs() < 0.01,
            "full weight: {late}"
        );
        assert_eq!(run(&mut tint, false, 180), None, "resurrected");

        let mut observer = DeathTint::default();
        for _ in 0..240 {
            assert_eq!(
                observer.step(1, (true, true), Some(POST), 1.0 / 60.0).tint,
                None
            );
        }

        let mut moved = DeathTint::default();
        run(&mut moved, true, 480);
        assert_eq!(
            moved.step(2, (true, false), Some(POST), 1.0 / 60.0).tint,
            None,
            "a new map resets the override"
        );
    }

    /// **with no override the grey is the map's own** (the
    /// load-time grey, 159 for bloom 0.5), and **a bloom override moves it**.
    /// A blur override draws only while the override is live. **Fails if**
    /// the per-frame grey differs from the load's with nothing live (a
    /// picture change on every map), or the bloom override is not drawn.
    #[test]
    fn the_override_s_bloom_and_blur_reach_the_frame() {
        let mut tint = DeathTint::default();
        let idle = tint.step(1, (false, false), Some(POST), 1.0 / 60.0);
        assert_eq!(idle.grey, POST.grey);
        assert_eq!(idle.motion_blur, None);
        tint.call(PostOverrideCall::Bloom { amount: 2.0 });
        tint.call(PostOverrideCall::MotionBlur {
            amount: 0.6,
            zoom: 1.0,
        });
        tint.call(PostOverrideCall::Apply { seconds: 1.0 });
        let mut frame = idle;
        for _ in 0..600 {
            frame = tint.step(1, (false, false), Some(POST), 1.0 / 60.0);
        }
        assert_eq!(frame.grey, Some(255), "bloom 2 saturates the grey");
        assert!(
            frame
                .motion_blur
                .is_some_and(|b| (b.amount - 0.6).abs() < 1e-3)
        );
        tint.call(PostOverrideCall::Revert { seconds: 0.0 });
        let back = tint.step(1, (false, false), Some(POST), 1.0 / 60.0);
        assert_eq!(back.grey, POST.grey);
        assert_eq!(back.motion_blur, None);
    }

    /// A drink at full level draws the blur, the tint and the distortion
    /// 3 s after its calls.
    #[test]
    fn a_full_drink_draws_its_blur_tint_and_distortion() {
        let mut tint = DeathTint::default();
        for call in drinking_calls(4, 1.0).expect("drink kind 4") {
            tint.call(call);
        }
        let mut frame = tint.advance(None, 0.0);
        for _ in 0..180 {
            frame = tint.advance(None, 1.0 / 60.0);
        }
        assert!(frame.motion_blur.is_some(), "{frame:?}");
        assert!(frame.tint.is_some(), "{frame:?}");
        let distort = frame.distort.expect("the tint carries the distortion");
        assert!(distort.amount > 0.03, "{distort:?}");
    }
}
