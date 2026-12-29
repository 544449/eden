//! Pass 3: the program's instructions.

use super::{Emitter, HALF, Pending, SECOND, W, W_BIT, X, Y, Z, built};
use crate::dx9s::{Dialect, Instruction, Modifier, Op, TranslateError};
use rspirv::spirv::{GlslStd450Op, Word};

impl Emitter<'_> {
    /// One instruction and the ones co-issued with it. Direct3D 9 reads every
    /// source of the group before any of them writes; the client's transpiler
    /// emits them one after the other — the two differ only when the second
    /// reads what the first writes, which no retail program does.
    pub(super) fn group(
        &mut self,
        first: usize,
        group: &[Instruction],
    ) -> Result<(), TranslateError> {
        let together = self.options.dialect == Dialect::D3d9;
        let mut pending = Vec::with_capacity(group.len());
        for (at, ins) in (first..).zip(group) {
            self.at = at;
            if let Some(write) = self.instruction(ins)? {
                if together {
                    pending.push(write);
                } else {
                    self.write(&write)?;
                }
            }
        }
        for write in &pending {
            self.write(write)?;
        }
        Ok(())
    }

    pub(super) fn instruction(
        &mut self,
        ins: &Instruction,
    ) -> Result<Option<Pending>, TranslateError> {
        let value = match ins.op {
            Op::Nrm => {
                let [a] = self.operands(ins)?;
                self.nrm(ins, a)?
            }
            Op::Min | Op::Max | Op::Slt | Op::Sge | Op::Lrp | Op::Cmp | Op::Cnd => {
                self.choice(ins)?
            }
            Op::TexCoord => self.texcoord(ins)?,
            // The first run has discarded what the program discards.
            Op::TexKill if self.again => return Ok(None),
            Op::TexKill => {
                self.texkill(ins)?;
                return Ok(None);
            }
            Op::TexLd => match self.texels.get(&self.at) {
                Some(&texel) if self.again => texel,
                _ => {
                    let texel = self.texld(ins)?;
                    self.texels.insert(self.at, texel);
                    texel
                }
            },
            _ => self.arithmetic(ins)?,
        };
        Ok(Some(Pending {
            dst: ins.dst,
            value,
        }))
    }

    /// The instruction's `N` sources, loaded, swizzled and modified (pass 1
    /// checked the count).
    pub(super) fn operands<const N: usize>(
        &mut self,
        ins: &Instruction,
    ) -> Result<[Word; N], TranslateError> {
        let mut out = [0; N];
        for (slot, source) in out.iter_mut().zip(&ins.src) {
            *slot = self.source(source)?;
        }
        if ins.src.len() == N {
            Ok(out)
        } else {
            Err(TranslateError::Operands {
                at: self.at,
                op: ins.op,
            })
        }
    }

    /// The component-wise arithmetic.
    pub(super) fn arithmetic(&mut self, ins: &Instruction) -> Result<Word, TranslateError> {
        let vec4 = self.ty.vec4;
        Ok(match ins.op {
            Op::Mov => {
                let [a] = self.operands(ins)?;
                a
            }
            Op::Add => {
                let [a, b] = self.operands(ins)?;
                built(self.b.f_add(vec4, None, a, b))?
            }
            Op::Sub => {
                let [a, b] = self.operands(ins)?;
                built(self.b.f_sub(vec4, None, a, b))?
            }
            Op::Mul => {
                let [a, b] = self.operands(ins)?;
                built(self.b.f_mul(vec4, None, a, b))?
            }
            Op::Mad => {
                let [a, b, c] = self.operands(ins)?;
                let ab = built(self.b.f_mul(vec4, None, a, b))?;
                built(self.b.f_add(vec4, None, ab, c))?
            }
            Op::Rcp => {
                let [a] = self.operands(ins)?;
                let one = self.splat(1.0);
                built(self.b.f_div(vec4, None, one, a))?
            }
            // D3D9 `1/sqrt(|x|)`; the client `inversesqrt(x)`.
            Op::Rsq => {
                let [a] = self.operands(ins)?;
                let a = if self.options.dialect == Dialect::D3d9 {
                    self.gl(GlslStd450Op::FAbs, &[a])?
                } else {
                    a
                };
                self.gl(GlslStd450Op::InverseSqrt, &[a])?
            }
            Op::Dp3 => {
                let [a, b] = self.operands(ins)?;
                let (a, b) = (self.xyz(a)?, self.xyz(b)?);
                let dot = built(self.b.dot(self.ty.f32, None, a, b))?;
                self.replicate(dot)?
            }
            Op::Dp4 => {
                let [a, b] = self.operands(ins)?;
                let dot = built(self.b.dot(self.ty.f32, None, a, b))?;
                self.replicate(dot)?
            }
            Op::Exp => {
                let [a] = self.operands(ins)?;
                self.gl(GlslStd450Op::Exp2, &[a])?
            }
            Op::Log => {
                let [a] = self.operands(ins)?;
                let a = self.gl(GlslStd450Op::FAbs, &[a])?;
                self.gl(GlslStd450Op::Log2, &[a])?
            }
            Op::Frc => {
                let [a] = self.operands(ins)?;
                self.gl(GlslStd450Op::Fract, &[a])?
            }
            Op::Pow => {
                let [a, b] = self.operands(ins)?;
                let a = self.gl(GlslStd450Op::FAbs, &[a])?;
                self.gl(GlslStd450Op::Pow, &[a, b])?
            }
            _ => {
                return Err(TranslateError::Operands {
                    at: self.at,
                    op: ins.op,
                });
            }
        })
    }

    /// The comparisons and selections, where the dialects differ most.
    pub(super) fn choice(&mut self, ins: &Instruction) -> Result<Word, TranslateError> {
        let (vec4, bvec4) = (self.ty.vec4, self.ty.bvec4);
        let d3d9 = self.options.dialect == Dialect::D3d9;
        Ok(match ins.op {
            // D3D9 `(a < b) ? a : b` / `(a >= b) ? a : b`; the client `min`/`max`.
            Op::Min | Op::Max => {
                let [a, b] = self.operands(ins)?;
                if d3d9 {
                    let take_a = if ins.op == Op::Min {
                        built(self.b.f_ord_less_than(bvec4, None, a, b))?
                    } else {
                        built(self.b.f_ord_greater_than_equal(bvec4, None, a, b))?
                    };
                    built(self.b.select(vec4, None, take_a, a, b))?
                } else if ins.op == Op::Min {
                    self.gl(GlslStd450Op::FMin, &[a, b])?
                } else {
                    self.gl(GlslStd450Op::FMax, &[a, b])?
                }
            }
            Op::Slt | Op::Sge => {
                let [a, b] = self.operands(ins)?;
                let test = if ins.op == Op::Slt {
                    built(self.b.f_ord_less_than(bvec4, None, a, b))?
                } else {
                    built(self.b.f_ord_greater_than_equal(bvec4, None, a, b))?
                };
                let (one, zero) = (self.splat(1.0), self.splat(0.0));
                built(self.b.select(vec4, None, test, one, zero))?
            }
            // D3D9 `a * (b - c) + c`; the client `mix(c, b, a)`.
            Op::Lrp => {
                let [a, b, c] = self.operands(ins)?;
                if d3d9 {
                    let span = built(self.b.f_sub(vec4, None, b, c))?;
                    let scaled = built(self.b.f_mul(vec4, None, a, span))?;
                    built(self.b.f_add(vec4, None, scaled, c))?
                } else {
                    self.gl(GlslStd450Op::FMix, &[c, b, a])?
                }
            }
            // D3D9 `a >= 0 ? b : c`; the client `mix(b, c, a < 0)` (a NaN `a`
            // takes `b`).
            Op::Cmp => {
                let [a, b, c] = self.operands(ins)?;
                let zero = self.splat(0.0);
                if d3d9 {
                    let take_b = built(self.b.f_ord_greater_than_equal(bvec4, None, a, zero))?;
                    built(self.b.select(vec4, None, take_b, b, c))?
                } else {
                    let take_c = built(self.b.f_ord_less_than(bvec4, None, a, zero))?;
                    built(self.b.select(vec4, None, take_c, c, b))?
                }
            }
            Op::Cnd => {
                let [a, b, c] = self.operands(ins)?;
                self.cnd(a, b, c)?
            }
            _ => {
                return Err(TranslateError::Operands {
                    at: self.at,
                    op: ins.op,
                });
            }
        })
    }

    /// D3D9 `nrm`: `src * rsq(dp3(src, src))`; the client `normalize(src.xyz)`.
    /// A `.w` in the mask is refused: neither form defines it (the client's
    /// `vec3` cannot be swizzled `.w`), and no retail program writes it.
    pub(super) fn nrm(&mut self, ins: &Instruction, a: Word) -> Result<Word, TranslateError> {
        if ins.dst.mask & W_BIT != 0 {
            return Err(self.unsupported("nrm writing .w"));
        }
        let a3 = self.xyz(a)?;
        if self.options.dialect == Dialect::D3d9 {
            let dot = built(self.b.dot(self.ty.f32, None, a3, a3))?;
            let factor = self.gl_typed(self.ty.f32, GlslStd450Op::InverseSqrt, &[dot])?;
            let factor = self.replicate(factor)?;
            built(self.b.f_mul(self.ty.vec4, None, a, factor))
        } else {
            /// The second vector's first index after a `vec3`.
            const AFTER_VEC3: u32 = 3;
            let n = self.gl_typed(self.ty.vec3, GlslStd450Op::Normalize, &[a3])?;
            let zero = self.splat(0.0);
            built(
                self.b
                    .vector_shuffle(self.ty.vec4, None, n, zero, [X, Y, Z, AFTER_VEC3]),
            )
        }
    }

    /// `cnd a, b, c`: `a > 0.5 ? b : c`, per component from `ps_1_4`, on `a.w`
    /// replicated below it (D3D9 requires `a = r0.a`; the client reads `.w`).
    pub(super) fn cnd(&mut self, a: Word, b: Word, c: Word) -> Result<Word, TranslateError> {
        let half = self.splat(HALF);
        let take_b = if self.program.version.ps_1_4_or_later() {
            built(self.b.f_ord_greater_than(self.ty.bvec4, None, a, half))?
        } else {
            let aw = self.component(a, W)?;
            let h = self.float(HALF);
            let test = built(self.b.f_ord_greater_than(self.ty.bool, None, aw, h))?;
            built(self.b.composite_construct(self.ty.bvec4, None, [test; 4]))?
        };
        built(self.b.select(self.ty.vec4, None, take_b, b, c))
    }

    /// `ps_1_1`..`1_3` `texcoord t#`: the coordinate set as a colour,
    /// `saturate(.xyz)` and `w = 1` (Direct3D 9; both dialects take this one).
    /// `ps_1_4` `texcrd r#, src`: `src`.
    pub(super) fn texcoord(&mut self, ins: &Instruction) -> Result<Word, TranslateError> {
        if !self.program.version.ps_1_4_or_later() {
            let coord = self.load_texcoord(ins.dst.reg.index)?;
            let (zero, one) = (self.splat(0.0), self.splat(1.0));
            let clamped = self.gl(GlslStd450Op::NClamp, &[coord, zero, one])?;
            return built(self.b.vector_shuffle(
                self.ty.vec4,
                None,
                clamped,
                one,
                [X, Y, Z, SECOND + W],
            ));
        }
        let source = ins.src.first().ok_or(TranslateError::Operands {
            at: self.at,
            op: ins.op,
        })?;
        if matches!(source.modifier, Modifier::DivideZ | Modifier::DivideW) {
            return Err(self.unsupported("texcrd with a projective divide"));
        }
        if ins.dst.mask & W_BIT != 0 {
            return Err(self.unsupported("texcrd writing .w"));
        }
        self.source(source)
    }

    /// `texkill`: discard when any of the register's `.xyz` is negative —
    /// `ps_1_x` in both dialects. `ps_2_0`'s component set is not settled for
    /// D3D9, so it is refused there (no retail program has one).
    pub(super) fn texkill(&mut self, ins: &Instruction) -> Result<(), TranslateError> {
        if self.program.version.sm2() && self.options.dialect == Dialect::D3d9 {
            return Err(self.unsupported("ps_2_0 texkill"));
        }
        let value = self.read(ins.dst.reg)?;
        let xyz = self.xyz(value)?;
        let zero = self.b.constant_null(self.ty.vec3);
        let negative = built(self.b.f_ord_less_than(self.ty.bvec3, None, xyz, zero))?;
        let any = built(self.b.any(self.ty.bool, None, negative))?;
        self.kill_if(any)
    }
}
