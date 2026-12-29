use eden_assets::material::amat::GRMT_SORT_TABLE;
use eden_assets::material::flags::MaterialFlags;
use eden_assets::material::layered::LayeredMaterial;
use eden_assets::material::types::{PixelShaderId, SortBand};

use super::{Layered, select, technique_for};
use crate::dx9s_material::ps::{Instruction, Op, PixelProgram, RegFile, Src, SrcMod};

type Vec4 = [f32; 4];

fn material(band: Option<u8>, layers: u8) -> LayeredMaterial {
    with_id(band, layers, 1)
}

fn with_id(band: Option<u8>, layers: u8, id: u8) -> LayeredMaterial {
    LayeredMaterial {
        flags: MaterialFlags::decode(0),
        sort_band: band.and_then(SortBand::new),
        sort_raw: 0,
        unknown_word: 0,
        pixel_shader: PixelShaderId::new(id).expect("not reserved"),
        layer_start: 0,
        layer_count: layers,
    }
}

#[test]
fn layered_ps_selection_picks_a_b_c_as_listed() {
    for latch in [false, true] {
        assert_eq!(
            select(&material(Some(2), 2), &[0, 0], latch),
            Some(Layered::A)
        );
        assert_eq!(select(&material(None, 2), &[0, 0], latch), Some(Layered::B));
        assert_eq!(
            select(&material(Some(5), 2), &[3, 7], latch),
            Some(Layered::B)
        );
        assert_eq!(select(&material(Some(2), 1), &[0], latch), None);
        assert_eq!(select(&material(Some(2), 4), &[0, 0, 14, 0], latch), None);
        assert_eq!(select(&material(None, 3), &[0, 0, 13], latch), None);
    }
    // Only pixel-shader ids 1 and 2 take a technique.
    assert_eq!(
        select(&with_id(Some(2), 2, 2), &[0, 0], false),
        Some(Layered::A)
    );
    assert_eq!(
        select(&with_id(None, 3, 2), &[0, 0, 14], true),
        Some(Layered::C)
    );
    for id in [0, 3, 7, 9] {
        assert_eq!(select(&with_id(Some(2), 2, id), &[0, 0], true), None);
        assert_eq!(select(&with_id(None, 2, id), &[0, 0], false), None);
        assert_eq!(select(&with_id(None, 3, id), &[0, 0, 14], true), None);
    }
    let three = material(None, 3);
    assert_eq!(select(&three, &[0, 0, 14], true), Some(Layered::C));
    assert_eq!(select(&three, &[0, 0, 14], false), None);
    assert!(technique_for(&three, &[0, 0, 14], false).is_none());
}

#[test]
fn layered_ps_techniques_carry_band_cull_and_states() {
    let a = technique_for(&material(Some(2), 2), &[0, 0], false).expect("A");
    let b = technique_for(&material(None, 2), &[0, 0], true).expect("B doubled");
    let c = technique_for(&material(None, 3), &[0, 0, 14], true).expect("C");
    let band = |t: &super::LayeredTechnique| t.grmt.expect("grmt").sort_band();
    assert_eq!(band(a), GRMT_SORT_TABLE[1]);
    assert_eq!(band(b), GRMT_SORT_TABLE[8]);
    assert_eq!(band(c), GRMT_SORT_TABLE[8]);
    for t in [a, b, c] {
        assert_eq!(t.cull, Some(1));
        assert_eq!(t.grmt.expect("grmt").flags, 2);
        let [pass] = &t.passes[..] else {
            panic!("one pass")
        };
        assert_eq!((pass.pass.flags, pass.pass.quality), (1, 1));
        assert!(pass.vertex.is_none());
        assert_eq!(&pass.pass.stage_keys[..2], &[0x0, 0x2428]);
        for s in &pass.state.samplers {
            assert_eq!(s.filter, [2, 2, 1]);
            assert_eq!(s.address, [1, 1]);
        }
    }
    let slots = |t: &super::LayeredTechnique| -> Vec<u32> {
        t.passes[0].state.samplers.iter().map(|s| s.slot).collect()
    };
    assert_eq!(slots(a), [1, 0]);
    assert_eq!(slots(c), [1, 0, 2]);
    assert_eq!(c.passes[0].pass.stage_keys, [0x0, 0x2428, 0x0]);
    assert_eq!(a.passes[0].state.blend, None);
    assert_eq!(a.passes[0].state.alpha_test, None);
    for t in [b, c] {
        assert_eq!(t.passes[0].state.blend, Some((5, 6)));
        assert_eq!(t.passes[0].state.alpha_test, Some((7, 1)));
        let model = [("grModelColor".to_owned(), 0x1_0000)];
        assert_eq!(t.passes[0].constants, model);
    }
}

/// A `ps_1_1` reference evaluation of `program`: Direct3D 9's semantics for
/// the instructions, modifiers and register range the techniques use.
fn evaluate(program: &PixelProgram, t: &[Vec4], v0: Vec4, c0: Vec4) -> Vec4 {
    let mut temps = [[0.0_f32; 4]; 2];
    let mut tex = [[0.0_f32; 4]; 3];
    let consts = program
        .defs
        .iter()
        .find(|(n, _)| *n == 0)
        .map_or(c0, |(_, bits)| bits.map(f32::from_bits));
    let read = |temps: &[Vec4; 2], tex: &[Vec4; 3], s: &Src| -> Vec4 {
        let r = match s.reg.file {
            RegFile::Temp => temps[usize::from(s.reg.index)],
            RegFile::Texture => tex[usize::from(s.reg.index)],
            RegFile::Input => v0,
            RegFile::Const => consts,
            other => panic!("not read here: {other:?}"),
        };
        let v = s.swizzle.map(|i| r[usize::from(i)]);
        match s.modifier {
            SrcMod::None => v,
            SrcMod::Sign => v.map(|x| 2.0 * x - 1.0),
            other => panic!("not used here: {other:?}"),
        }
    };
    for Instruction { op, dst, src, .. } in &program.instructions {
        if *op == Op::TexLd {
            let i = usize::from(dst.reg.index);
            tex[i] = t[i];
            continue;
        }
        let s: Vec<Vec4> = src.iter().map(|s| read(&temps, &tex, s)).collect();
        let mut v: Vec4 = std::array::from_fn(|k| match op {
            Op::Mov => s[0][k],
            Op::Add => s[0][k] + s[1][k],
            Op::Mul => s[0][k] * s[1][k],
            Op::Mad => s[0][k] * s[1][k] + s[2][k],
            other => panic!("not used here: {other:?}"),
        });
        v = v.map(|x| x * 2.0_f32.powi(i32::from(dst.shift)));
        if dst.saturate {
            v = v.map(|x| x.clamp(0.0, 1.0));
        }
        // `ps_1_1` registers hold [-1, 1].
        v = v.map(|x| x.clamp(-1.0, 1.0));
        assert_eq!(dst.reg.file, RegFile::Temp);
        let out = &mut temps[usize::from(dst.reg.index)];
        for k in 0..4 {
            if dst.mask >> k & 1 != 0 {
                out[k] = v[k];
            }
        }
    }
    temps[0]
}

const T0_RGB: [f32; 3] = [0.75, 0.5, 0.25];
const V0: Vec4 = [1.0, 0.8, 0.6, 1.0];
const T1: Vec4 = [0.5, 0.25, 1.0, 0.3];
const T2: Vec4 = [0.6, 0.3, 0.9, 0.7];
const MODEL: Vec4 = [0.2, 0.4, 0.6, 0.5];

/// The arithmetic, each step clamped to [0, 1].
fn expected(kind: Layered, m: f32, a: f32) -> Vec4 {
    let sat = |x: f32| x.clamp(0.0, 1.0);
    let mask = sat(2.0 * a - 1.0);
    let rgb: [f32; 3] = std::array::from_fn(|k| {
        let lit = sat(m * (T0_RGB[k] * V0[k]));
        let sum = sat(lit + T1[k] * mask);
        if kind == Layered::C {
            sat(2.0 * T2[k] * sum)
        } else {
            sum
        }
    });
    let alpha = match kind {
        Layered::A => 1.0,
        Layered::B | Layered::C => sat(sat(2.0 * a) * MODEL[3]),
    };
    [rgb[0], rgb[1], rgb[2], alpha]
}

fn close(got: Vec4, want: Vec4) {
    for k in 0..4 {
        assert!((got[k] - want[k]).abs() < 1e-6, "{got:?} vs {want:?}");
    }
}

#[test]
fn layered_ps_arithmetic_matches_ps_1_1_reference_on_edge_texels() {
    let cases = [
        (material(Some(2), 2), vec![0, 0], Layered::A),
        (material(None, 2), vec![0, 0], Layered::B),
        (material(None, 3), vec![0, 0, 14], Layered::C),
    ];
    for (mat, ops, kind) in &cases {
        for latch in [false, true] {
            let Some(t) = technique_for(mat, ops, latch) else {
                assert!(*kind == Layered::C && !latch);
                continue;
            };
            let m = if latch { 2.0 } else { 1.0 };
            for a in [0.0, 0.5, 1.0] {
                let t0 = [T0_RGB[0], T0_RGB[1], T0_RGB[2], a];
                let got = evaluate(&t.passes[0].pixel, &[t0, T1, T2], V0, MODEL);
                close(got, expected(*kind, m, a));
            }
        }
    }
    // Pinned by hand: B plain, t0.a = 1: lit (0.75, 0.4, 0.15) + t1, clamped.
    let b = technique_for(&material(None, 2), &[0, 0], false).expect("B");
    let t0 = [0.75, 0.5, 0.25, 1.0];
    close(
        evaluate(&b.passes[0].pixel, &[t0, T1, T2], V0, MODEL),
        [1.0, 0.65, 1.0, 0.5],
    );
    // A doubled, t0.a = 0.5: no environment, the product alone doubled.
    let a = technique_for(&material(Some(2), 2), &[0, 0], true).expect("A doubled");
    let t0 = [0.75, 0.5, 0.25, 0.5];
    close(
        evaluate(&a.passes[0].pixel, &[t0, T1, T2], V0, MODEL),
        [1.0, 0.8, 0.3, 1.0],
    );
}

#[test]
fn layered_ps_programs_declare_their_reads() {
    for (mat, ops) in [
        (material(None, 2), vec![0, 0]),
        (material(None, 3), vec![0, 0, 14]),
    ] {
        let t = technique_for(&mat, &ops, true).expect("technique");
        let p = &t.passes[0].pixel;
        let stages = u16::try_from(ops.len()).expect("small");
        assert_eq!(p.version, (1, 1));
        assert_eq!(p.texcoord_mask, (1 << stages) - 1);
        assert_eq!(p.sampler_mask, (1 << stages) - 1);
        assert_eq!(p.input_mask, 1);
    }
}
