//! What is done to the program's colour on its way out: the alpha test, the painted light, the weather, the haze and air fog, and how deep a glow is.

use super::{
    AIR_COLOUR_MEMBER, AIR_SUN_MEMBER, AIR_VOLUME_MEMBER, Emitter, FOG_COLOUR_MEMBER,
    FOG_DEPTH_MEMBER, FOG_FAR_MEMBER, W, X, Y, Z, built,
};
use crate::dx9s::{AIR_VOLUME_SET, Epilogue, TranslateError};
use crate::mesh::FogTarget;
use rspirv::dr::Operand;
use rspirv::spirv::{Decoration, Dim, GlslStd450Op, SelectionControl, StorageClass, Word};

impl Emitter<'_> {
    /// `glow_deep.glsl`'s `glow_deep` of `colour`, with [`Options::glow`].
    pub(super) fn store_deep(&mut self, colour: Word) -> Result<(), TranslateError> {
        let Some([deep, at]) = self.vars.glow else {
            return Ok(());
        };
        let (zero, one) = (self.float(0.0), self.float(1.0));
        let mut bright = zero;
        for channel in [X, Y, Z] {
            let light = self.component(colour, channel)?;
            let light = self.gl_typed(self.ty.f32, GlslStd450Op::FClamp, &[light, zero, one])?;
            bright = built(self.b.f_add(self.ty.f32, None, bright, light))?;
        }
        let at = self.load(self.ty.vec4, at)?;
        let near = self.component(at, W)?;
        let scale = self.float(crate::glow::DEEP);
        let near = built(self.b.f_mul(self.ty.f32, None, near, scale))?;
        let sum = built(self.b.f_div(self.ty.f32, None, bright, near))?;
        let alpha = self.component(colour, W)?;
        let value = built(self.b.composite_construct(
            self.ty.vec4,
            None,
            [sum, bright, zero, alpha],
        ))?;
        self.store(deep, value)
    }

    /// What the D3D9 device does to the program's colour,
    /// in the client's order: the alpha test on its alpha, then the fog on its
    /// `rgb`. Both are `mesh.frag`'s arithmetic, op for op, so a classic and a
    /// translated pass of one material cut and fog alike.
    pub(super) fn epilogue(&mut self, colour: Word) -> Result<Word, TranslateError> {
        let Epilogue { alpha_test, fog } = self.options.epilogue;
        let mut colour = colour;
        if let Some(test) = alpha_test.filter(|test| test.greater_equal) {
            colour = self.coverage_test(colour, test.reference)?;
        } else if let Some(test) = alpha_test {
            // `LESSEQUAL`: no coverage, as `mesh.frag` (its ramp is the
            // `GREATEREQUAL` row's).
            let alpha = self.component(colour, W)?;
            let reference = self.float(test.reference);
            // Ordered compares, as GLSL's `>`: a NaN alpha is kept.
            let fails = built(
                self.b
                    .f_ord_greater_than(self.ty.bool, None, alpha, reference),
            )?;
            self.kill_if(fails)?;
        }
        // The painted light, before the weather lays its own lit colours on it.
        if let Some(light) = self.vars.painted {
            let mut light = self.load(self.ty.vec4, light)?;
            let rgb = self.xyz(colour)?;
            if let Some(surface) = self.vars.surface {
                let own = light;
                let [[fires, _], twins @ ..] = surface.fires;
                for ([fires, _], twin) in twins.into_iter().zip(surface.twins) {
                    let light = self.plus(own, fires)?;
                    let light = self.xyz(light)?;
                    let lit = built(self.b.f_mul(self.ty.vec3, None, rgb, light))?;
                    self.store(twin, lit)?;
                }
                light = self.plus(own, fires)?;
            }
            let light = self.xyz(light)?;
            let lit = built(self.b.f_mul(self.ty.vec3, None, rgb, light))?;
            colour = self.with_alpha(lit, colour)?;
        }
        // The weather's surfaces, before the fog: the
        // linked `game_dx9s_surface` over the colour and the vertex stage's
        // inputs ([`Self::surface_inputs`]; with no weather it returns the
        // colour as it is). An alpha-tested pass stays matte, as `mesh.frag`'s
        // cards.
        if let Some(surface) = self.vars.surface {
            let rgb = self.xyz(colour)?;
            self.store(surface.colour, rgb)?;
            let gloss = self.float(if alpha_test.is_some() { 0.0 } else { 1.0 });
            self.store(surface.gloss, gloss)?;
            let weathered = built(
                self.b
                    .function_call(self.ty.vec3, None, surface.function, []),
            )?;
            colour = self.with_alpha(weathered, colour)?;
        }
        let Some(target) = fog else {
            return Ok(colour);
        };
        let input = self
            .vars
            .fog
            .ok_or_else(|| TranslateError::Build("the fog input is not declared".into()))?;
        let factor = self.load(self.ty.f32, input)?;
        let (zero, one) = (self.float(0.0), self.float(1.0));
        let f = self.gl_typed(self.ty.f32, GlslStd450Op::FClamp, &[factor, zero, one])?;
        let toward = if target == FogTarget::Haze {
            self.haze_here()?
        } else {
            // `mesh.frag`'s `vec3(fog_word - 1.0)`, the same f32 subtraction.
            let grey = self.float(target.shader_word() - 1.0);
            self.b.constant_composite(self.ty.vec3, [grey; 3])
        };
        let rgb = self.xyz(colour)?;
        let f3 = self.splat3(f)?;
        let fogged = self.gl_typed(self.ty.vec3, GlslStd450Op::FMix, &[toward, rgb, f3])?;
        let fogged = if self.options.air {
            self.air_fog(target, fogged, toward)?
        } else {
            fogged
        };
        // The alpha is not fogged.
        self.with_alpha(fogged, colour)
    }

    /// The render-state block's `member`.
    pub(super) fn render_state(&mut self, member: u32) -> Result<Word, TranslateError> {
        let block = self.vars.render_state.ok_or_else(|| {
            TranslateError::Build("the render-state block is not declared".into())
        })?;
        let index = self.b.constant_bit32(self.ty.u32, member);
        let ty = self.ty.uniform_vec4;
        let pointer = built(self.b.access_chain(ty, None, block, [index]))?;
        self.load(self.ty.vec4, pointer)
    }

    /// `haze_colour.glsl`'s `haze_here`: the haze's colour near, over to the
    /// far one as the distance fog thickens.
    pub(super) fn haze_here(&mut self) -> Result<Word, TranslateError> {
        let place = self.vars.place.or(self.vars.glow.map(|[_, at]| at));
        let place = place
            .ok_or_else(|| TranslateError::Build("the pixel's place is not declared".into()))?;
        let place = self.load(self.ty.vec4, place)?;
        let inverse = self.component(place, W)?;
        let terms = self.render_state(FOG_DEPTH_MEMBER)?;
        let x = self.component(terms, X)?;
        let y = self.component(terms, Y)?;
        let clear = built(self.b.f_div(self.ty.f32, None, x, inverse))?;
        let clear = built(self.b.f_add(self.ty.f32, None, clear, y))?;
        let (zero, one) = (self.float(0.0), self.float(1.0));
        let clear = self.gl_typed(self.ty.f32, GlslStd450Op::FClamp, &[clear, zero, one])?;
        let clear = self.splat3(clear)?;
        let (far, near) = (
            self.render_state(FOG_FAR_MEMBER)?,
            self.render_state(FOG_COLOUR_MEMBER)?,
        );
        let (far, near) = (self.xyz(far)?, self.xyz(near)?);
        self.gl_typed(self.ty.vec3, GlslStd450Op::FMix, &[far, near, clear])
    }

    /// OURS: `mesh.frag`'s air fog after the haze, op for
    /// op: `rgb * T + in * (1 - T)`, `T` the vertex stage's transmittance
    /// (`v_sun.w`), `in` the fog's light (`air_fog.glsl` `air_light`, the glow
    /// in `v_surface_normal.w`) on a hazed row, else the row's identity
    /// colour `identity`. `T` 1 (a draw before the apply, no fog) leaves
    /// `rgb` exactly.
    #[allow(clippy::many_single_char_names, reason = "the fog formula's terms")]
    pub(super) fn air_fog(
        &mut self,
        target: FogTarget,
        rgb: Word,
        identity: Word,
    ) -> Result<Word, TranslateError> {
        let sun = self.sun_input();
        let sun = self.load(self.ty.vec4, sun)?;
        let word = self.component(sun, W)?;
        // `-1 - T` on a draw that reads the froxel volume.
        let half = self.float(-0.5);
        let reads = built(self.b.f_ord_less_than(self.ty.bool, None, word, half))?;
        let minus = self.float(-1.0);
        let held = built(self.b.f_sub(self.ty.f32, None, minus, word))?;
        let t = built(self.b.select(self.ty.f32, None, reads, held, word))?;
        let toward = if target == FogTarget::Haze {
            let glow = self.glow_input();
            let glow = self.load(self.ty.vec4, glow)?;
            let glow = self.component(glow, W)?;
            let colour = self.render_state(AIR_COLOUR_MEMBER)?;
            let light = self.render_state(AIR_SUN_MEMBER)?;
            // `colour.rgb (0.7 + 0.3 colour.w) + sun.rgb glow`.
            let w = self.component(colour, W)?;
            let (scale, base) = (self.float(0.3), self.float(0.7));
            let k = built(self.b.f_mul(self.ty.f32, None, w, scale))?;
            let k = built(self.b.f_add(self.ty.f32, None, base, k))?;
            let k3 = self.splat3(k)?;
            let c = self.xyz(colour)?;
            let c = built(self.b.f_mul(self.ty.vec3, None, c, k3))?;
            let g3 = self.splat3(glow)?;
            let s = self.xyz(light)?;
            let s = built(self.b.f_mul(self.ty.vec3, None, s, g3))?;
            built(self.b.f_add(self.ty.vec3, None, c, s))?
        } else {
            identity
        };
        let one = self.float(1.0);
        let rest = built(self.b.f_sub(self.ty.f32, None, one, t))?;
        let t3 = self.splat3(t)?;
        let r3 = self.splat3(rest)?;
        let kept = built(self.b.f_mul(self.ty.vec3, None, rgb, t3))?;
        let added = built(self.b.f_mul(self.ty.vec3, None, toward, r3))?;
        let vertex = built(self.b.f_add(self.ty.vec3, None, kept, added))?;
        // The glow's target has another size than the volume's picture.
        if self.options.glow {
            return Ok(vertex);
        }
        let before = self.b.selected_block();
        let (read, merge) = (self.b.id(), self.b.id());
        let draws = self.air_draws()?;
        let reads = built(self.b.logical_and(self.ty.bool, None, draws, reads))?;
        built(self.b.selection_merge(merge, SelectionControl::NONE))?;
        built(self.b.branch_conditional(reads, read, merge, []))?;
        built(self.b.begin_block(Some(read)))?;
        let air = self.air_volume()?;
        let t = self.component(air, W)?;
        let kept = built(self.b.vector_times_scalar(self.ty.vec3, None, rgb, t))?;
        let added = if target == FogTarget::Haze {
            self.xyz(air)?
        } else {
            let rest = built(self.b.f_sub(self.ty.f32, None, one, t))?;
            built(
                self.b
                    .vector_times_scalar(self.ty.vec3, None, identity, rest),
            )?
        };
        let volume = built(self.b.f_add(self.ty.vec3, None, kept, added))?;
        built(self.b.branch(merge))?;
        built(self.b.begin_block(Some(merge)))?;
        let from = before
            .and_then(|at| self.block_label(at))
            .ok_or_else(|| TranslateError::Build("the air fog's block has no label".into()))?;
        built(
            self.b
                .phi(self.ty.vec3, None, [(vertex, from), (volume, read)]),
        )
    }

    /// `mesh_bindless.frag`'s `AIR_DRAW != 0`
    /// ([`crate::mesh::AIR_DRAW_ID`], 1 by default).
    pub(super) fn air_draws(&mut self) -> Result<Word, TranslateError> {
        let int = self.b.type_int(32, 1);
        let on = self.b.spec_constant_bit32(int, 1);
        let id = Operand::LiteralBit32(crate::mesh::AIR_DRAW_ID);
        self.b.decorate(on, Decoration::SpecId, [id]);
        let none = self.b.constant_bit32(int, 0);
        built(self.b.i_not_equal(self.ty.bool, None, on, none))
    }

    /// The label of the function's block at `at` (rspirv counts them).
    pub(super) fn block_label(&self, at: usize) -> Option<Word> {
        let function = self.b.selected_function()?;
        let block = self
            .b
            .module_ref()
            .functions
            .get(function)?
            .blocks
            .get(at)?;
        block.label.as_ref()?.result_id
    }

    /// `air_fog.glsl`'s `air_volume_at` at this pixel: the froxel volume
    /// ([`crate::dx9s::AIR_VOLUME_BINDING`]), light and transmittance.
    pub(super) fn air_volume(&mut self) -> Result<Word, TranslateError> {
        let (f32, vec2, vec3, vec4) = (self.ty.f32, self.ty.vec2, self.ty.vec3, self.ty.vec4);
        let [_, sampled] = self.texture_type(Dim::Dim3D);
        let pointer = self
            .b
            .type_pointer(None, StorageClass::UniformConstant, sampled);
        let volume = self.module_variable(pointer, StorageClass::UniformConstant);
        for (kind, value) in [
            (Decoration::DescriptorSet, AIR_VOLUME_SET),
            (Decoration::Binding, crate::dx9s::AIR_VOLUME_BINDING),
        ] {
            self.b
                .decorate(volume, kind, [Operand::LiteralBit32(value)]);
        }
        let place = self
            .vars
            .place
            .ok_or_else(|| TranslateError::Build("the pixel's place is not declared".into()))?;
        let place = self.load(vec4, place)?;
        let at = self.render_state(AIR_VOLUME_MEMBER)?;
        let frag = built(self.b.vector_shuffle(vec2, None, place, place, [X, Y]))?;
        let size = built(self.b.vector_shuffle(vec2, None, at, at, [X, Y]))?;
        let uv = built(self.b.f_mul(vec2, None, frag, size))?;
        let inverse = built(self.b.composite_extract(f32, None, place, [W]))?;
        let one = self.float(1.0);
        let depth = built(self.b.f_div(f32, None, one, inverse))?;
        let log = self.gl_typed(f32, GlslStd450Op::Log, &[depth])?;
        let scale = built(self.b.composite_extract(f32, None, at, [Z]))?;
        let from = built(self.b.composite_extract(f32, None, at, [W]))?;
        let slice = built(self.b.f_mul(f32, None, log, scale))?;
        let slice = built(self.b.f_add(f32, None, slice, from))?;
        let uvw = built(self.b.composite_construct(vec3, None, [uv, slice]))?;
        let picture = self.load(sampled, volume)?;
        let level = self.float(0.0);
        built(self.b.image_sample_explicit_lod(
            vec4,
            None,
            picture,
            uvw,
            rspirv::spirv::ImageOperands::LOD,
            [Operand::IdRef(level)],
        ))
    }

    /// A `GREATEREQUAL` alpha test as `mesh.frag` runs it, with
    /// its `ALPHA_COVERAGE` specialisation constant
    /// ([`crate::mesh::ALPHA_COVERAGE_ID`], 0 by default): at 0 the test
    /// discards below `reference`; under MSAA the pipeline sets it and the
    /// edge becomes a one-texel coverage ramp the emitted alpha carries
    /// (1: the coverage, an opaque pipeline; 2: `coverage x alpha`, a blended
    /// one, whose pipeline then blends nothing). Returns the colour with that
    /// alpha.
    pub(super) fn coverage_test(
        &mut self,
        colour: Word,
        reference: f32,
    ) -> Result<Word, TranslateError> {
        let alpha = self.component(colour, W)?;
        let reference = self.float(reference);
        let int = self.b.type_int(32, 1);
        let kind = self.b.spec_constant_bit32(int, 0);
        self.decorate(kind, Decoration::SpecId, crate::mesh::ALPHA_COVERAGE_ID);
        let constant =
            |b: &mut rspirv::dr::Builder, value: i32| b.constant_bit32(int, value.cast_unsigned());
        let (none, opaque, blended) = (
            constant(&mut self.b, 0),
            constant(&mut self.b, crate::mesh::COVERAGE_OPAQUE),
            constant(&mut self.b, crate::mesh::COVERAGE_BLENDED),
        );
        // `clamp((alpha - reference) / max(fwidth(alpha), 1/255) + 0.5, 0, 1)`.
        let width = built(self.b.fwidth(self.ty.f32, None, alpha))?;
        let least = self.float(1.0 / 255.0);
        let width = self.gl_typed(self.ty.f32, GlslStd450Op::FMax, &[width, least])?;
        let over = built(self.b.f_sub(self.ty.f32, None, alpha, reference))?;
        let ramp = built(self.b.f_div(self.ty.f32, None, over, width))?;
        let half = self.float(0.5);
        let ramp = built(self.b.f_add(self.ty.f32, None, ramp, half))?;
        let (zero, one) = (self.float(0.0), self.float(1.0));
        let coverage = self.gl_typed(self.ty.f32, GlslStd450Op::FClamp, &[ramp, zero, one])?;
        let on = built(self.b.i_not_equal(self.ty.bool, None, kind, none))?;
        // Ordered compares, as GLSL's: a NaN alpha is kept.
        let below = built(self.b.f_ord_less_than(self.ty.bool, None, alpha, reference))?;
        let uncovered = built(
            self.b
                .f_ord_less_than_equal(self.ty.bool, None, coverage, zero),
        )?;
        let fails = built(self.b.select(self.ty.bool, None, on, uncovered, below))?;
        self.kill_if(fails)?;
        let product = built(self.b.f_mul(self.ty.f32, None, coverage, alpha))?;
        let product = self.gl_typed(self.ty.f32, GlslStd450Op::FClamp, &[product, zero, one])?;
        let is_opaque = built(self.b.i_equal(self.ty.bool, None, kind, opaque))?;
        let is_blended = built(self.b.i_equal(self.ty.bool, None, kind, blended))?;
        let out = built(self.b.select(self.ty.f32, None, is_blended, product, alpha))?;
        let out = built(self.b.select(self.ty.f32, None, is_opaque, coverage, out))?;
        built(
            self.b
                .composite_insert(self.ty.vec4, None, out, colour, [W]),
        )
    }

    /// A one-level selection that discards the fragment when `condition`.
    pub(super) fn kill_if(&mut self, condition: Word) -> Result<(), TranslateError> {
        let (kill, merge) = (self.b.id(), self.b.id());
        built(self.b.selection_merge(merge, SelectionControl::NONE))?;
        built(self.b.branch_conditional(condition, kill, merge, []))?;
        built(self.b.begin_block(Some(kill)))?;
        built(self.b.kill())?;
        built(self.b.begin_block(Some(merge)))?;
        Ok(())
    }
}
