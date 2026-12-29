//! Registers read and written, with their swizzles and modifiers, and the small values everything is built from.

use super::SECOND_AFTER_VEC3_W;
use super::{
    Emitter, FULL_MASK, HALF, Pending, RECORD_CONSTANTS, SECOND, SIGNED_SCALE, TABLE_MEMBER, W, X,
    Y, Z, built,
};
use crate::dx9s::{Dialect, File, Modifier, Reg, Source, TranslateError};
use rspirv::dr::Operand;
use rspirv::spirv::Decoration;
use rspirv::spirv::{GlslStd450Op, Word};
use std::collections::BTreeMap;

/// The destination shift's factor: `2^shift`.
pub(super) fn shift_scale(shift: i8) -> f32 {
    /// `_x2`, the base every shift raises.
    const BASE: f32 = 2.0;
    BASE.powi(i32::from(shift))
}

impl Emitter<'_> {
    /// A source: the register, swizzled, then modified.
    pub(super) fn source(&mut self, s: &Source) -> Result<Word, TranslateError> {
        let value = self.read(s.reg)?;
        let value = self.swizzle(value, s.swizzle)?;
        self.modify(value, s.modifier)
    }

    pub(super) fn read(&mut self, reg: Reg) -> Result<Word, TranslateError> {
        let vec4 = self.ty.vec4;
        match reg.file {
            File::Temp => {
                let var = self.var_of(&self.vars.temps, reg.index)?;
                self.load(vec4, var)
            }
            File::Texture if !self.program.version.ps_1_4_or_later() => {
                let var = self.var_of(&self.vars.texture_regs, reg.index)?;
                self.load(vec4, var)
            }
            File::Texture => self.load_texcoord(reg.index),
            File::Input => {
                if let Some(&value) = self.vars.colour_values.get(&reg.index) {
                    return Ok(value);
                }
                let var = self.var_of(&self.vars.colours, reg.index)?;
                self.load(vec4, var)
            }
            // A `def` is baked in; any other constant is the block's element.
            File::Const => {
                if let Some(&bits) = self.defs.get(&reg.index) {
                    return Ok(self.vec4_bits(bits));
                }
                let element = self.b.constant_bit32(self.ty.u32, u32::from(reg.index));
                let (table, pass) = self.record_row()?;
                let records = self.b.constant_bit32(self.ty.u32, TABLE_MEMBER);
                let member = self.b.constant_bit32(self.ty.u32, RECORD_CONSTANTS);
                let pointer = built(self.b.access_chain(
                    self.ty.uniform_vec4,
                    None,
                    table,
                    [records, pass, member, element],
                ))?;
                let value = self.load(vec4, pointer)?;
                self.sun_shadowed(reg.index, value)
            }
            File::ColorOut | File::Sampler => Err(TranslateError::UnreadableSource {
                at: self.at,
                file: reg.file,
            }),
        }
    }

    pub(super) fn load_texcoord(&mut self, t: u16) -> Result<Word, TranslateError> {
        let var = self.var_of(&self.vars.texcoords, t)?;
        self.load(self.ty.vec4, var)
    }

    pub(super) fn swizzle(
        &mut self,
        value: Word,
        swizzle: [u8; 4],
    ) -> Result<Word, TranslateError> {
        /// `.xyzw`.
        const IDENTITY: [u8; 4] = [0, 1, 2, 3];
        if swizzle == IDENTITY {
            return Ok(value);
        }
        built(
            self.b
                .vector_shuffle(self.ty.vec4, None, value, value, swizzle.map(u32::from)),
        )
    }

    /// The source modifiers, in the forms the client writes and D3D9 defines
    /// alike: bias `x - 0.5`, `_bx2` `(x - 0.5) * 2`, complement `1 - x`, `_x2`
    /// `2 * x`.
    pub(super) fn modify(&mut self, x: Word, modifier: Modifier) -> Result<Word, TranslateError> {
        let vec4 = self.ty.vec4;
        let negate = |e: &mut Self, v: Word| built(e.b.f_negate(vec4, None, v));
        Ok(match modifier {
            Modifier::None => x,
            Modifier::Negate => negate(self, x)?,
            Modifier::Bias | Modifier::BiasNegate | Modifier::Sign | Modifier::SignNegate => {
                let half = self.splat(HALF);
                let mut v = built(self.b.f_sub(vec4, None, x, half))?;
                if matches!(modifier, Modifier::Sign | Modifier::SignNegate) {
                    let two = self.splat(SIGNED_SCALE);
                    v = built(self.b.f_mul(vec4, None, v, two))?;
                }
                if matches!(modifier, Modifier::BiasNegate | Modifier::SignNegate) {
                    v = negate(self, v)?;
                }
                v
            }
            Modifier::Complement => {
                let one = self.splat(1.0);
                built(self.b.f_sub(vec4, None, one, x))?
            }
            Modifier::X2 | Modifier::X2Negate => {
                let k = self.splat(if modifier == Modifier::X2 {
                    SIGNED_SCALE
                } else {
                    -SIGNED_SCALE
                });
                built(self.b.f_mul(vec4, None, k, x))?
            }
            Modifier::Abs => self.gl(GlslStd450Op::FAbs, &[x])?,
            Modifier::AbsNegate => {
                let a = self.gl(GlslStd450Op::FAbs, &[x])?;
                negate(self, a)?
            }
            // Only a `ps_1_4` `texld` source takes these, and `texld` reads the
            // divisor itself; anywhere else neither dialect defines them.
            Modifier::DivideZ | Modifier::DivideW => {
                return Err(self.unsupported("a projective divide outside texld"));
            }
        })
    }

    /// The destination: shift and saturate by dialect, then the masked write.
    ///
    /// Direct3D 9 scales, then saturates. The client keeps `_sat` only
    /// without a shift and scales afterwards — so `_x2_sat` is `2x` unclamped.
    pub(super) fn write(&mut self, w: &Pending) -> Result<(), TranslateError> {
        let vec4 = self.ty.vec4;
        let mut v = w.value;
        if w.dst.shift != 0 {
            let k = self.splat(shift_scale(w.dst.shift));
            v = built(self.b.f_mul(vec4, None, v, k))?;
        }
        if w.dst.saturate {
            let (zero, one) = (self.splat(0.0), self.splat(1.0));
            match self.options.dialect {
                // D3D9 saturate takes NaN to 0: `NClamp`.
                Dialect::D3d9 => v = self.gl(GlslStd450Op::NClamp, &[v, zero, one])?,
                Dialect::ClientGlsl if w.dst.shift == 0 => {
                    v = self.gl(GlslStd450Op::FClamp, &[v, zero, one])?;
                }
                Dialect::ClientGlsl => {}
            }
        }
        let var = self.dest_var(w.dst.reg)?;
        if w.dst.mask != FULL_MASK {
            let old = self.load(vec4, var)?;
            // Component `i` of the new value is shuffle index `SECOND | i`
            // (`i < SECOND`).
            let pick = [X, Y, Z, W].map(|i| {
                if w.dst.mask >> i & 1 != 0 {
                    SECOND | i
                } else {
                    i
                }
            });
            v = built(self.b.vector_shuffle(vec4, None, old, v, pick))?;
        }
        self.store(var, v)
    }

    pub(super) fn dest_var(&self, reg: Reg) -> Result<Word, TranslateError> {
        match reg.file {
            File::Temp => self.var_of(&self.vars.temps, reg.index),
            File::Texture => self.var_of(&self.vars.texture_regs, reg.index),
            File::ColorOut => self
                .vars
                .colour_out
                .ok_or(TranslateError::ReadOnlyDestination {
                    at: self.at,
                    file: reg.file,
                }),
            File::Input | File::Const | File::Sampler => Err(TranslateError::ReadOnlyDestination {
                at: self.at,
                file: reg.file,
            }),
        }
    }

    pub(super) fn var_of(&self, map: &BTreeMap<u16, Word>, n: u16) -> Result<Word, TranslateError> {
        map.get(&n).copied().ok_or(TranslateError::Build(format!(
            "instruction {}: register {n} was not declared",
            self.at
        )))
    }

    pub(super) fn unsupported(&self, what: &'static str) -> TranslateError {
        TranslateError::Unsupported { at: self.at, what }
    }

    pub(super) fn gl(&mut self, op: GlslStd450Op, args: &[Word]) -> Result<Word, TranslateError> {
        self.gl_typed(self.ty.vec4, op, args)
    }

    pub(super) fn gl_typed(
        &mut self,
        ty: Word,
        op: GlslStd450Op,
        args: &[Word],
    ) -> Result<Word, TranslateError> {
        built(self.b.ext_inst(
            ty,
            None,
            self.glsl,
            op as u32,
            args.iter().map(|&a| Operand::IdRef(a)),
        ))
    }

    pub(super) fn xyz(&mut self, v: Word) -> Result<Word, TranslateError> {
        built(self.b.vector_shuffle(self.ty.vec3, None, v, v, [X, Y, Z]))
    }

    /// The `vec3` of one scalar.
    pub(super) fn splat3(&mut self, scalar: Word) -> Result<Word, TranslateError> {
        built(self.b.composite_construct(self.ty.vec3, None, [scalar; 3]))
    }

    pub(super) fn replicate(&mut self, scalar: Word) -> Result<Word, TranslateError> {
        built(self.b.composite_construct(self.ty.vec4, None, [scalar; 4]))
    }

    pub(super) fn float(&mut self, value: f32) -> Word {
        let bits = value.to_bits();
        if let Some(&id) = self.floats.get(&bits) {
            return id;
        }
        let id = self.b.constant_bit32(self.ty.f32, bits);
        self.floats.insert(bits, id);
        id
    }

    pub(super) fn splat(&mut self, value: f32) -> Word {
        self.vec4_bits([value.to_bits(); 4])
    }

    pub(super) fn vec4_bits(&mut self, bits: [u32; 4]) -> Word {
        if let Some(&id) = self.vec4s.get(&bits) {
            return id;
        }
        let parts = bits.map(|b| self.float(f32::from_bits(b)));
        let id = self.b.constant_composite(self.ty.vec4, parts);
        self.vec4s.insert(bits, id);
        id
    }

    /// Decorates `id` with a decoration that takes one number.
    pub(super) fn decorate(&mut self, id: Word, kind: Decoration, value: u32) {
        self.b.decorate(id, kind, [Operand::LiteralBit32(value)]);
    }

    /// The byte offset of each listed member of the block `block`.
    pub(super) fn offsets(&mut self, block: Word, members: &[(u32, u32)]) {
        for &(member, offset) in members {
            let offset = [Operand::LiteralBit32(offset)];
            self.b
                .member_decorate(block, member, Decoration::Offset, offset);
        }
    }

    pub(super) fn load(&mut self, ty: Word, pointer: Word) -> Result<Word, TranslateError> {
        built(self.b.load(ty, None, pointer, None, []))
    }

    pub(super) fn store(&mut self, pointer: Word, value: Word) -> Result<(), TranslateError> {
        built(self.b.store(pointer, value, None, []))
    }

    /// The `vec4`'s component `at`.
    pub(super) fn component(&mut self, vector: Word, at: u32) -> Result<Word, TranslateError> {
        built(self.b.composite_extract(self.ty.f32, None, vector, [at]))
    }

    /// The `vec3` `rgb` with the `.w` of the `vec4` `colour`.
    pub(super) fn with_alpha(&mut self, rgb: Word, colour: Word) -> Result<Word, TranslateError> {
        let pick = [X, Y, Z, SECOND_AFTER_VEC3_W];
        built(self.b.vector_shuffle(self.ty.vec4, None, rgb, colour, pick))
    }
}
