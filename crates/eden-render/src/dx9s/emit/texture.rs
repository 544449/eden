//! The texture instructions: the sampler named by the pass record, and the read.

use super::{Emitter, RECORD_IMAGES, RECORD_SAMPLERS, SamplerVar, TABLE_MEMBER, W, X, Y, Z, built};
use crate::dx9s::{
    Dialect, File, Instruction, Modifier, SamplerKind, Source, TexForm, TranslateError,
};
use rspirv::dr::Operand;
use rspirv::spirv::{Decoration, GlslStd450Op, ImageOperands, StorageClass, Word};

impl Emitter<'_> {
    /// `tex t#` / `texld r#, src` / `texld d, c, s#`.
    pub(super) fn texld(&mut self, ins: &Instruction) -> Result<Word, TranslateError> {
        let version = self.program.version;
        let (sampler, coord, divide, bias) = if version.sm2() {
            let (coord, sampler) = match ins.src.as_slice() {
                [coord, sampler] if sampler.reg.file == File::Sampler => (coord, sampler),
                _ => {
                    return Err(TranslateError::Operands {
                        at: self.at,
                        op: ins.op,
                    });
                }
            };
            let value = self.source(coord)?;
            let (divide, bias) = match ins.tex {
                TexForm::Plain => (false, None),
                TexForm::Project => (true, None),
                // D3D9 `texldb`: the bias is `c.w`. The client's is the sampler's
                // render-state bias, which a program cannot carry: refused in
                // that dialect.
                TexForm::Bias if self.options.dialect == Dialect::D3d9 => {
                    let w = self.component(value, W)?;
                    (false, Some(w))
                }
                TexForm::Bias => return Err(self.unsupported("texldb (the client's sampler bias)")),
            };
            (sampler.reg.index, value, divide.then_some(W), bias)
        } else if version.ps_1_4_or_later() {
            let source = ins.src.first().ok_or(TranslateError::Operands {
                at: self.at,
                op: ins.op,
            })?;
            // `_dz`/`_dw`: D3D9 divides `.xy`; the client never applies them.
            // Either way the register is read without them.
            let projective = matches!(source.modifier, Modifier::DivideZ | Modifier::DivideW);
            let plain = Source {
                modifier: if projective {
                    Modifier::None
                } else {
                    source.modifier
                },
                ..*source
            };
            let value = self.source(&plain)?;
            let divide = match (source.modifier, self.options.dialect) {
                (Modifier::DivideZ, Dialect::D3d9) => Some(Z),
                (Modifier::DivideW, Dialect::D3d9) => Some(W),
                _ => None,
            };
            (ins.dst.reg.index, value, divide, None)
        } else {
            let t = ins.dst.reg.index;
            let value = self.load_texcoord(t)?;
            let projected = self.options.projected >> t & 1 != 0;
            (t, value, projected.then_some(W), None)
        };
        let var = *self
            .vars
            .samplers
            .get(&sampler)
            .ok_or(TranslateError::UndeclaredSampler {
                at: self.at,
                index: sampler,
            })?;
        let (coord_ty, components): (Word, &[u32]) = match var.kind {
            SamplerKind::Dim2 => (self.ty.vec2, &[X, Y]),
            SamplerKind::Cube | SamplerKind::Volume => (self.ty.vec3, &[X, Y, Z]),
        };
        let mut c =
            built(
                self.b
                    .vector_shuffle(coord_ty, None, coord, coord, components.iter().copied()),
            )?;
        if let Some(by) = divide {
            let d = self.component(coord, by)?;
            let ds = built(self.b.composite_construct(
                coord_ty,
                None,
                std::iter::repeat_n(d, components.len()),
            ))?;
            c = built(self.b.f_div(coord_ty, None, c, ds))?;
        }
        let image = self.record_sampled(sampler, var)?;
        let texel = match bias {
            Some(bias) => built(self.b.image_sample_implicit_lod(
                self.ty.vec4,
                None,
                image,
                c,
                Some(ImageOperands::BIAS),
                [Operand::IdRef(bias)],
            )),
            None => built(
                self.b
                    .image_sample_implicit_lod(self.ty.vec4, None, image, c, None, []),
            ),
        }?;
        self.plate_weighted(sampler, texel)
    }

    /// The pass table and this draw's row in it.
    pub(super) fn record_row(&self) -> Result<(Word, Word), TranslateError> {
        match (self.vars.table, self.vars.pass) {
            (Some(table), Some(pass)) => Ok((table, pass)),
            _ => Err(TranslateError::Build(
                "the record form's pass table is not declared".into(),
            )),
        }
    }

    /// Sampler `s`'s image and sampler from the arrays, at
    /// the elements its pass record names, combined. Every value on the way
    /// is `NonUniform` (a run's draws name different passes), as glslang
    /// decorates `nonuniformEXT` (and the combined image too).
    pub(super) fn record_sampled(
        &mut self,
        s: u16,
        var: SamplerVar,
    ) -> Result<Word, TranslateError> {
        let (table, pass) = self.record_row()?;
        let samplers = self.vars.sampler_array.ok_or_else(|| {
            TranslateError::Build("the record form's sampler array is not declared".into())
        })?;
        let records = self.b.constant_bit32(self.ty.u32, TABLE_MEMBER);
        let slot = self.b.constant_bit32(self.ty.u32, u32::from(s));
        let element = |e: &mut Self, member: u32| -> Result<Word, TranslateError> {
            let member = e.b.constant_bit32(e.ty.u32, member);
            let pointer = built(e.b.access_chain(
                e.ty.uniform_u32,
                None,
                table,
                [records, pass, member, slot],
            ))?;
            let index = e.load(e.ty.u32, pointer)?;
            let index = built(e.b.copy_object(e.ty.u32, None, index))?;
            e.non_uniform(index);
            Ok(index)
        };
        let image_index = element(self, RECORD_IMAGES)?;
        let sampler_index = element(self, RECORD_SAMPLERS)?;
        let image_pointer = self
            .b
            .type_pointer(None, StorageClass::UniformConstant, var.image);
        let at = built(
            self.b
                .access_chain(image_pointer, None, var.var, [image_index]),
        )?;
        self.non_uniform(at);
        let image = self.load(var.image, at)?;
        self.non_uniform(image);
        let sampler_ty = self.b.type_sampler();
        let sampler_pointer = self
            .b
            .type_pointer(None, StorageClass::UniformConstant, sampler_ty);
        let at = built(
            self.b
                .access_chain(sampler_pointer, None, samplers, [sampler_index]),
        )?;
        self.non_uniform(at);
        let sampler = self.load(sampler_ty, at)?;
        self.non_uniform(sampler);
        let combined = built(self.b.sampled_image(var.sampled, None, image, sampler))?;
        self.non_uniform(combined);
        Ok(combined)
    }

    /// Decorates `id` `NonUniform` (record form).
    pub(super) fn non_uniform(&mut self, id: Word) {
        self.b.decorate(id, Decoration::NonUniform, []);
    }

    /// A plate sampler's texel ([`Options::plates`]) as `mesh.frag`'s plate
    /// stage takes it: `mix(1, texel, w)`, `w` the vertex stage's
    /// `game_stage_plate_weight` at [`PLATE_LOCATION`]; any other texel unchanged.
    pub(super) fn plate_weighted(
        &mut self,
        sampler: u16,
        texel: Word,
    ) -> Result<Word, TranslateError> {
        let plate = self
            .options
            .plates
            .checked_shr(u32::from(sampler))
            .is_some_and(|bits| bits & 1 != 0);
        let (true, Some(input)) = (plate, self.vars.plate) else {
            return Ok(texel);
        };
        let w = self.load(self.ty.f32, input)?;
        let ws = built(self.b.composite_construct(self.ty.vec4, None, [w, w, w, w]))?;
        let one = self.splat(1.0);
        self.gl_typed(self.ty.vec4, GlslStd450Op::FMix, &[one, texel, ws])
    }
}
