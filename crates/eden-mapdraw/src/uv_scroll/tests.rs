#![allow(
    clippy::expect_used,
    clippy::indexing_slicing,
    clippy::float_cmp,
    clippy::integer_division,
    reason = "test fixtures; the compared matrices are built from exact integers"
)]

use eden_client::props::animation::Bounds;
use eden_client::uv_clock::{Placed, UvClocks};
use eden_render::{DepthFunc, LaterPass, MAX_TSS_STAGES, StageMaterial, StageProgram, UvAffine};

use super::{UvProgram, UvScroll, UvSink};

/// A program whose one stage's matrix translates `u` by the global clock in
/// milliseconds (`ticks / 100`, mod [`WRAP_MS`]) and `v` by the sequence time
/// (`-1` for none), when it animates at all.
#[derive(Debug, Clone)]
struct Fake {
    animated: bool,
}

impl UvProgram for Fake {
    fn has_uv_animation(&self) -> bool {
        self.animated
    }

    fn uv_transforms(&self, global: u64, tick: i32) -> Vec<Option<UvAffine>> {
        let u = u16::try_from(global / TICKS_PER_MS % WRAP_MS).map_or(0.0, f32::from);
        let v = i16::try_from(tick).map_or(-1.0, f32::from);
        vec![self.animated.then_some([1.0, 0.0, u, 0.0, 1.0, v])]
    }

    fn uv_clock_census(&self) -> (usize, usize) {
        (usize::from(self.animated), 0)
    }

    fn clock(&self, clocks: &mut UvClocks, prop: Placed, bounds: Bounds) -> usize {
        clocks.clock_for(prop, None, bounds)
    }
}

/// Every `restage` in call order.
#[derive(Debug, Default)]
struct Record(Vec<(u32, StageMaterial, Vec<LaterPass>)>);

impl UvSink<u32> for Record {
    fn restage(&mut self, id: u32, material: &StageMaterial, later: Vec<LaterPass>) {
        self.0.push((id, *material, later));
    }
}

fn material() -> StageMaterial {
    StageMaterial {
        program: StageProgram::LEGACY,
        textures: [None; MAX_TSS_STAGES],
        tfactor: StageMaterial::WHITE,
        uv_transforms: StageMaterial::NO_UV_TRANSFORMS,
    }
}

fn later_pass() -> LaterPass {
    LaterPass {
        stages: material(),
        blend: None,
        alpha_test: None,
        depth_func: DepthFunc::Equal,
        biased: false,
    }
}

/// Model-clock ticks (10 us) per millisecond.
const TICKS_PER_MS: u64 = 100;
/// The fixture's loop, in milliseconds: longer than any test runs.
const WRAP_MS: u64 = 10_000;
const STILL: Fake = Fake { animated: false };
const MOVING: Fake = Fake { animated: true };
const ONE_FRAME: f32 = 0.5;

/// **A later pass scrolls with its part**: a part whose pass 0 is still but
/// whose later pass animates is kept, and each frame re-stages the later pass
/// with its own program's matrix while pass 0 keeps none. Fails on: Tracking on
/// pass 0 alone (the part dropped), or the later pass re-staged with its
/// load-time matrices (frozen).
#[test]
fn a_later_pass_scrolls_with_its_part() {
    let mut uv: UvScroll<u32, Fake> = UvScroll::default();
    uv.track_program(1, &material(), &STILL, vec![(later_pass(), MOVING)]);
    assert_eq!(uv.len(), 1, "an animated later pass keeps the part");
    let mut sink = Record::default();
    uv.advance(&mut sink, (ONE_FRAME, None), |_, _| true, |_| None);
    let [(id, pass0, later)] = sink.0.as_slice() else {
        panic!("one re-stage: {sink:?}");
    };
    assert_eq!(*id, 1);
    assert!(pass0.uv_transforms.iter().all(Option::is_none));
    let [later] = later.as_slice() else {
        panic!("one later pass: {later:?}");
    };
    let matrix = later.stages.uv_transforms[0].expect("the later pass's matrix");
    assert!(matrix[2] > 0.0, "the global clock moved it: {matrix:?}");
}

/// The `u` translation each re-staged pass-0 material carries, by part id.
fn us(sink: &Record) -> Vec<(u32, f32)> {
    sink.0
        .iter()
        .map(|(id, material, _)| (*id, material.uv_transforms[0].map_or(f32::NAN, |m| m[2])))
        .collect()
}

/// **Each frame moves the matrix**: two frames of half a second re-stage the
/// part with a larger global-clock translation each time. Fails on the clocks
/// not advanced, or the material re-staged with its load-time matrices.
#[test]
fn each_frame_moves_the_matrix() {
    let mut uv: UvScroll<u32, Fake> = UvScroll::default();
    uv.track_program(1, &material(), &MOVING, Vec::new());
    let mut sink = Record::default();
    uv.advance(&mut sink, (ONE_FRAME, None), |_, _| true, |_| None);
    uv.advance(&mut sink, (ONE_FRAME, None), |_, _| true, |_| None);
    let seen = us(&sink);
    let [(1, first), (1, second)] = seen.as_slice() else {
        panic!("two re-stages of part 1: {seen:?}");
    };
    assert!(*first > 0.0 && second > first, "{seen:?}");
}

/// **A prop instance's copy scrolls too**: `copied` registers the copy, and
/// each frame re-stages it beside its template. Fails on: `copied` dropping the
/// copy.
#[test]
fn a_copy_scrolls_beside_its_template() {
    const COPY: u32 = 2;
    let mut uv: UvScroll<u32, Fake> = UvScroll::default();
    uv.track_program(1, &material(), &MOVING, Vec::new());
    uv.copied(1, COPY, (0, 7), ([0.0; 3], [1.0; 3]));
    uv.copied(COPY + 1, COPY + 2, (1, 8), ([0.0; 3], [1.0; 3]));
    assert_eq!(uv.len(), 2, "a copy of an untracked part is not kept");
    let mut sink = Record::default();
    uv.advance(&mut sink, (ONE_FRAME, None), |_, _| true, |_| None);
    let seen = us(&sink);
    assert_eq!(seen.len(), 2, "{seen:?}");
    assert_eq!(seen[1].0, COPY);
    assert!(seen[1].1 > 0.0, "the copy scrolls: {seen:?}");
}

/// A part none of whose passes animate is not kept. Fails on every staged part
/// re-staged each frame.
#[test]
fn a_still_part_is_not_tracked() {
    let mut uv: UvScroll<u32, Fake> = UvScroll::default();
    uv.track_program(1, &material(), &STILL, vec![(later_pass(), STILL)]);
    assert!(uv.is_empty());
}

/// A still program whose material carries a colour ramp: TFACTOR halved
/// (the mod2x rewrite), `grModelColor` not.
#[derive(Debug, Clone)]
struct Ramped;

/// The ramp's colour this frame (the shrine glow's alpha 152).
const RAMP: [u8; 4] = [0, 0, 0, 152];

impl UvProgram for Ramped {
    fn has_uv_animation(&self) -> bool {
        false
    }

    fn uv_transforms(&self, _global: u64, _tick: i32) -> Vec<Option<UvAffine>> {
        Vec::new()
    }

    fn uv_clock_census(&self) -> (usize, usize) {
        (0, 0)
    }

    fn clock(&self, clocks: &mut UvClocks, prop: Placed, bounds: Bounds) -> usize {
        clocks.clock_for(prop, None, bounds)
    }

    fn tfactor(&self, _global: u64, _tick: i32) -> Option<[u8; 4]> {
        Some(RAMP.map(|c| c >> 1))
    }

    fn model_colour(&self, _global: u64, _tick: i32) -> Option<[u8; 4]> {
        Some(RAMP)
    }
}

/// Every `dx9s_model_colour` in call order.
#[derive(Debug, Default)]
struct Colours(Vec<(u32, [u8; 4])>);

impl UvSink<u32> for Colours {
    fn restage(&mut self, _id: u32, _material: &StageMaterial, _later: Vec<LaterPass>) {}

    fn dx9s_model_colour(&mut self, id: u32, rgba: [u8; 4]) {
        self.0.push((id, rgba));
    }
}

/// **A prop's colour ramp reaches its translated passes as `grModelColor`**
/// (the shrine glow's `t0 * c0.a` drew at x1.0, fed opaque white): a placed
/// prop's ramped part sends the unhalved ramp each frame; an agent's copy sends
/// none (`agent_view` feeds it). Fails on the call dropped, the halved TFACTOR
/// sent, or agents fed.
#[test]
fn a_prop_ramp_reaches_its_translated_passes() {
    const AGENT_COPY: u32 = 9;
    let mut uv: UvScroll<u32, Ramped> = UvScroll::default();
    uv.track_program(1, &material(), &Ramped, Vec::new());
    uv.after_part(Some(Placed::Prop(3)), 0, ([0.0; 3], [1.0; 3]));
    uv.agent_copied(1, AGENT_COPY, 0);
    let mut sink = Colours::default();
    uv.advance(&mut sink, (ONE_FRAME, None), |_, _| true, |_| Some(0));
    assert_eq!(sink.0, vec![(1, RAMP)]);
}

/// A part with no stage program whose model carries texture channels:
/// channel `n` translates `u` by `n + 1` times the global clock in
/// milliseconds.
#[derive(Debug, Clone)]
struct Channels;

impl UvProgram for Channels {
    fn has_uv_animation(&self) -> bool {
        false
    }

    fn uv_transforms(&self, _global: u64, _tick: i32) -> Vec<Option<UvAffine>> {
        Vec::new()
    }

    fn uv_clock_census(&self) -> (usize, usize) {
        (0, 0)
    }

    fn clock(&self, clocks: &mut UvClocks, prop: Placed, bounds: Bounds) -> usize {
        clocks.clock_for(prop, None, bounds)
    }

    #[allow(
        clippy::arithmetic_side_effects,
        clippy::integer_division,
        reason = "test fixtures"
    )]
    fn channel_affine(&self, channel: u8, global: u64, _tick: i32) -> Option<UvAffine> {
        let ms = u16::try_from(global / TICKS_PER_MS % WRAP_MS).map_or(0.0, f32::from);
        Some([1.0, 0.0, ms * f32::from(channel + 1), 0.0, 1.0, 0.0])
    }
}

/// Every restage and `dx9s_tex_trans` in call order.
#[derive(Debug, Default)]
struct Rows {
    restaged: usize,
    rows: Vec<(u32, Vec<Option<super::TexTransRows>>)>,
}

#[allow(clippy::arithmetic_side_effects, reason = "test fixtures")]
impl UvSink<u32> for Rows {
    fn restage(&mut self, _id: u32, _material: &StageMaterial, _later: Vec<LaterPass>) {
        self.restaged += 1;
    }

    fn dx9s_tex_trans(&mut self, id: u32, rows: &[Option<super::TexTransRows>]) {
        self.rows.push((id, rows.to_vec()));
    }
}

/// A one-pass technique whose stages read `stage_channels` (the heat-haze
/// plate's shape: stage 1 reads channel 2, stage 0 none).
fn technique(stage_channels: Vec<Option<u8>>) -> eden_client::dx9s_material::Dx9sTechnique {
    use eden_client::dx9s_material::{Dx9sPass, Dx9sTechnique, program, ps, state};
    let pass = program::Pass {
        render_states: Vec::new(),
        samplers: Vec::new(),
        pixel_shader: 0,
        vertex_shader: Some(0),
        stage_keys: vec![0; stage_channels.len()],
        stage_transforms: vec![u32::MAX; stage_channels.len()],
        flags: 0,
        quality: 0,
    };
    let state = state::pass_state(&pass, &[]).expect("a default state");
    let pass = Dx9sPass {
        pixel: ps::decode(&[0xFFFF_0200, 0x0000_FFFF]).expect("an empty ps_2_0"),
        pass,
        constants: Vec::new(),
        vertex: None,
        samplers: Vec::new(),
        state,
    };
    Dx9sTechnique {
        passes: std::sync::Arc::from([pass]),
        textures: Vec::new(),
        plates: Vec::new(),
        post_surface: true,
        posts: Vec::new(),
        blits: Vec::new(),
        env_cubes: Vec::new(),
        material_flags: 0,
        stage_channels: vec![stage_channels],
        constants: Vec::new(),
        amat_file: None,
        anims: None,
        uv_table: Vec::new(),
    }
}

/// **A part with no stage program still feeds its translated passes'
/// `grTexTrans` every frame** (a fire's heat-haze plate stood still: it was
/// kept only when its stage program already scrolled): kept on its placed
/// instance's clock, never re-staged, and each frame its pass's stage-1 rows
/// carry the channel's matrix at this frame's time, stage 0 the identity. A
/// technique reading no channel is not kept. Fails on the part dropped, a
/// re-stage sent for it, or the rows frozen at their first frame.
#[test]
fn a_part_with_no_stage_program_scrolls_its_translated_passes() {
    let mut uv: UvScroll<u32, Channels> = UvScroll::default();
    uv.track_translated(1, None, Channels, &technique(vec![None, Some(2)]));
    uv.after_part(Some(Placed::Prop(3)), 0, ([0.0; 3], [1.0; 3]));
    uv.track_translated(2, None, Channels, &technique(vec![None, None]));
    assert_eq!(uv.len(), 1, "a technique reading no channel is not kept");
    let mut uv = uv.finish();
    let mut sink = Rows::default();
    uv.advance(&mut sink, (ONE_FRAME, None), |_, _| true, |_| None);
    uv.advance(&mut sink, (ONE_FRAME, None), |_, _| true, |_| None);
    assert_eq!(sink.restaged, 0, "no stage material to re-stage");
    let shifts: Vec<f32> = sink
        .rows
        .iter()
        .map(|(id, rows)| {
            assert_eq!(*id, 1);
            let rows = rows[0].expect("the pass reads an animated channel");
            assert_eq!(rows[0], [1.0, 0.0, 0.0, 0.0], "stage 0: identity");
            rows[2][2]
        })
        .collect();
    let [first, second] = shifts.as_slice() else {
        panic!("one row set per frame: {shifts:?}");
    };
    assert!(*first > 0.0 && second > first, "{shifts:?}");
}
