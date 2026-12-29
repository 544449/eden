use super::super::program::{Pass, SamplerRecord};
use super::{PassFog, PassState, SamplerState, UnreadState, fog, forced_anisotropy, pass_state};

/// `D3DBLEND_SRCALPHA` / `INVSRCALPHA`.
const SRC_ALPHA: u32 = 5;
const INV_SRC_ALPHA: u32 = 6;
/// `D3DCMP_GREATEREQUAL`.
const GREATER_EQUAL: u32 = 7;
/// `D3DTADDRESS_WRAP` / `CLAMP`.
const WRAP: u32 = 1;
const CLAMP: u32 = 3;
/// `D3DTEXF_NONE` / `POINT` / `LINEAR`.
const NONE: u32 = 0;
const POINT: u32 = 1;
const LINEAR: u32 = 2;
/// `D3DRS_FILLMODE`: a state the draw does not read.
const RS_FILL_MODE: u8 = 8;
/// `D3DSAMP_MAXANISOTROPY`: a sampler state the draw does not read.
const SS_MAX_ANISOTROPY: u8 = 10;

fn pass(render_states: Vec<(u8, u32)>, stage_keys: Vec<u32>, quality: u32) -> Pass {
    Pass {
        render_states,
        samplers: Vec::new(),
        pixel_shader: 0,
        vertex_shader: None,
        stage_transforms: vec![u32::MAX; stage_keys.len()],
        stage_keys,
        flags: 0,
        quality,
    }
}

fn record(slot: u32, states: Vec<(u8, u32)>) -> SamplerRecord {
    SamplerRecord { slot, states }
}

/// **Unset states are the device defaults**: no blend, no alpha test, the
/// haze, `WRAP` / `POINT` / no mip, nothing projected. Fails on an unset state
/// read as 0 (not a D3D9 address mode or filter), or blending on by default.
#[test]
fn unset_states_are_the_device_defaults() {
    let state = pass_state(&pass(Vec::new(), vec![0], 0), &[record(4, Vec::new())]).expect("reads");
    assert_eq!(
        state,
        PassState {
            blend: None,
            alpha_test: None,
            fog: PassFog::Haze,
            samplers: vec![SamplerState {
                slot: 4,
                address: [WRAP, WRAP],
                filter: [POINT, POINT, NONE],
                anisotropic: true,
            }],
            projected: 0,
        }
    );
}

/// **A retail pass's blocks resolve** (the six render
/// states and five sampler states retail sets); factors without
/// `ALPHABLENDENABLE` blend nothing, and the cull state is left to the
/// pass's cull. Fails on blend read without its enable, `ALPHAREF` and
/// `ALPHAFUNC` swapped, `MAG`/`MIN` swapped, or the cull state refused.
#[test]
fn a_retail_pass_resolves() {
    let blocks = vec![
        (15, 1),
        (19, SRC_ALPHA),
        (20, INV_SRC_ALPHA),
        (22, 1),
        (24, 128),
        (25, GREATER_EQUAL),
        (27, 1),
    ];
    let sampler = record(
        1,
        vec![(1, CLAMP), (2, WRAP), (5, LINEAR), (6, POINT), (7, LINEAR)],
    );
    let state = pass_state(&pass(blocks, vec![1], 0), &[sampler]).expect("reads");
    assert_eq!(state.blend, Some((SRC_ALPHA, INV_SRC_ALPHA)));
    assert_eq!(state.alpha_test, Some((GREATER_EQUAL, 128)));
    assert_eq!(state.samplers[0].address, [CLAMP, WRAP]);
    assert_eq!(state.samplers[0].filter, [LINEAR, POINT, LINEAR]);
    let factors_only = vec![(19, SRC_ALPHA), (20, INV_SRC_ALPHA)];
    let state = pass_state(&pass(factors_only, Vec::new(), 0), &[]).expect("reads");
    assert_eq!((state.blend, state.alpha_test), (None, None));
}

/// **A state the draw does not read is refused by name**, render or
/// sampler. Fails when it is ignored, drawing a plausible wrong picture.
#[test]
fn an_unread_state_is_refused() {
    assert_eq!(
        pass_state(&pass(vec![(RS_FILL_MODE, 2)], Vec::new(), 0), &[]),
        Err(UnreadState::Render(RS_FILL_MODE))
    );
    let records = [
        record(0, Vec::new()),
        record(1, vec![(SS_MAX_ANISOTROPY, 4)]),
    ];
    assert_eq!(
        pass_state(&pass(Vec::new(), Vec::new(), 0), &records),
        Err(UnreadState::Sampler {
            sampler: 1,
            state: SS_MAX_ANISOTROPY
        })
    );
}

/// **The fog colour follows the quality word**: `0x80`
/// before `0x100`, before white; the cull and other bits do not count.
/// Fails on the order swapped, white for any bit, or a cull bit read as fog.
#[test]
fn the_fog_colour_follows_the_quality_word() {
    for (word, expected) in [
        (0x000, PassFog::Haze),
        (0x841, PassFog::Haze),
        (0x080, PassFog::Black),
        (0x180, PassFog::Black),
        (0x8c1, PassFog::Black),
        (0x100, PassFog::Grey),
        (0x300, PassFog::Grey),
        (0x200, PassFog::White),
    ] {
        assert_eq!(fog(word), expected, "{word:#x}");
    }
}

/// **The device forces anisotropy in sampler order until a block SETS a
/// `POINT` minification or a `NONE` / `POINT` mip filter**
/// (by presence bits): that sampler and every later one keep
/// their own filters; an UNSET mip filter (default `NONE`) does not stop it.
/// Fails on the resolved defaults read as set (nothing forced past an unset
/// mip), the force re-armed after an exempt sampler, or a `LINEAR` block
/// treated as exempt.
#[test]
fn anisotropy_is_forced_until_a_block_sets_a_point_or_no_mip() {
    let linear = vec![(5, LINEAR), (6, LINEAR), (7, LINEAR)];
    let records = [
        record(0, Vec::new()),
        record(1, linear.clone()),
        record(2, vec![(7, POINT)]),
        record(3, linear.clone()),
    ];
    assert_eq!(forced_anisotropy(&records), [true, true, false, false]);
    let min_point = [record(0, vec![(6, POINT)]), record(1, linear.clone())];
    assert_eq!(forced_anisotropy(&min_point), [false, false]);
    let mip_none = [record(0, linear), record(1, vec![(7, NONE)])];
    assert_eq!(forced_anisotropy(&mip_none), [true, false]);
    let state = pass_state(&pass(Vec::new(), Vec::new(), 0), &records).expect("reads");
    let flags: Vec<bool> = state.samplers.iter().map(|s| s.anisotropic).collect();
    assert_eq!(flags, [true, true, false, false]);
}

/// **A stage divides its coordinate when its key has `0x100`, it is not
/// `-1`, and the pass binds a sampler there.** Fails on `-1` read as projected,
/// or a stage past the samplers flagged.
#[test]
fn projected_stages_need_the_key_bit_and_a_sampler() {
    let records = [
        record(0, Vec::new()),
        record(1, Vec::new()),
        record(2, Vec::new()),
    ];
    let keys = vec![0x100, 0x101, u32::MAX, 0x100];
    let state = pass_state(&pass(Vec::new(), keys, 0), &records).expect("reads");
    assert_eq!(state.projected, 0b011);
}

/// **The D3D9 defaults behind a lone enable**: blending switched on with no
/// factors set is `ONE` / `ZERO`; alpha test switched on with no function or
/// reference is `ALWAYS` against 0; neither enable alone switches on the
/// other. Fails on a default factor or compare that is not D3D9's.
#[test]
fn a_lone_enable_takes_the_d3d9_defaults() {
    use super::{RS_ALPHA_BLEND_ENABLE, RS_ALPHA_TEST_ENABLE};
    let blend =
        pass_state(&pass(vec![(RS_ALPHA_BLEND_ENABLE, 1)], Vec::new(), 0), &[]).expect("reads");
    assert_eq!((blend.blend, blend.alpha_test), (Some((2, 1)), None));
    let test =
        pass_state(&pass(vec![(RS_ALPHA_TEST_ENABLE, 1)], Vec::new(), 0), &[]).expect("reads");
    assert_eq!((test.blend, test.alpha_test), (None, Some((8, 0))));
}
