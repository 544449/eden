//! Pass 2: the module's inputs, outputs, blocks and image arrays.

use super::{
    AIR_COLOUR_MEMBER, AIR_SUN_MEMBER, AIR_VOLUME_MEMBER, DEEP_LOCATION, Emitter,
    FOG_COLOUR_MEMBER, FOG_COLOUR_OFFSET, FOG_DEPTH_MEMBER, FOG_FAR_MEMBER, NOT_ARRAYED, NOT_DEPTH,
    OUTPUT_LOCATION, RECORD_CONSTANTS, RECORD_IMAGES, RECORD_SAMPLERS, SINGLE_SAMPLE, SamplerVar,
    TABLE_MEMBER, Usage, VEC4_STRIDE, WITH_SAMPLER,
};
use crate::dx9s::record::{
    CUBES_BINDING, INDEX_STRIDE, PASS_CONSTANTS_OFFSET, PASS_IMAGES_OFFSET, PASS_RECORD_SIZE,
    PASS_SAMPLERS_OFFSET, PASSES_BINDING, RECORD_SET, RENDER_STATE_BINDING, SAMPLERS_BINDING,
    TEXTURES_BINDING,
};
use crate::dx9s::{
    COLOUR_LOCATION, FOG_LOCATION, LIGHT_LOCATION, MAX_CONSTANTS, MAX_SAMPLERS, PASS_LOCATION,
    PLATE_LOCATION, SUN_LOCATION, SURFACE_LOCATION, SamplerKind, TEXCOORD_LOCATION, TranslateError,
};
use crate::mesh::FogTarget;
use rspirv::dr::Operand;
use rspirv::spirv::{BuiltIn, Decoration, Dim, ImageFormat, StorageClass, Word};
use std::collections::HashMap;

impl Emitter<'_> {
    pub(super) fn declare(&mut self, usage: &Usage) -> Result<(), TranslateError> {
        for &t in &usage.texcoords {
            let var = self.located(self.ty.in_vec4, TEXCOORD_LOCATION + u32::from(t));
            self.vars.texcoords.insert(t, var);
        }
        for &v in &usage.colours {
            let var = self.located(self.ty.in_vec4, COLOUR_LOCATION + u32::from(v));
            self.vars.colours.insert(v, var);
        }
        self.declare_records(usage)?;
        let output = self.output_at(OUTPUT_LOCATION);
        self.vars.output = output;
        if self.options.glow {
            let deep = self.output_at(DEEP_LOCATION);
            let at = self.place_input();
            self.vars.glow = Some([deep, at]);
        }
        if let Some(target) = self.options.epilogue.fog {
            let fog = self.located(self.ty.in_f32, FOG_LOCATION);
            self.vars.fog = Some(fog);
            if target == FogTarget::Haze || self.options.air {
                let block = self.b.type_struct([self.ty.vec4; 6]);
                self.b.decorate(block, Decoration::Block, []);
                self.offsets(
                    block,
                    &[
                        (FOG_COLOUR_MEMBER, FOG_COLOUR_OFFSET),
                        (AIR_COLOUR_MEMBER, VEC4_STRIDE),
                        (AIR_SUN_MEMBER, 2 * VEC4_STRIDE),
                        (FOG_FAR_MEMBER, 3 * VEC4_STRIDE),
                        (FOG_DEPTH_MEMBER, 4 * VEC4_STRIDE),
                        (AIR_VOLUME_MEMBER, 5 * VEC4_STRIDE),
                    ],
                );
                let var = self.variable_of(StorageClass::Uniform, block);
                self.binding(var, RENDER_STATE_BINDING);
                self.vars.render_state = Some(var);
                if self.vars.glow.is_none() {
                    self.vars.place = Some(self.place_input());
                }
            }
        }
        Ok(())
    }

    /// The record form's declarations. The pass index input
    /// (flat) and the pass table when the program reads a constant or a
    /// sampler; one runtime image array per sampler kind it uses and the
    /// `sampler[]` registry (a volume sampler is refused: no `texture3D[]`).
    #[allow(
        clippy::too_many_lines,
        reason = "`declare_records`'s steps in order, each named"
    )]
    pub(super) fn declare_records(&mut self, usage: &Usage) -> Result<(), TranslateError> {
        if usage.constants.is_empty() && usage.samplers.is_empty() {
            return Ok(());
        }
        let input = self.located(self.ty.in_u32, PASS_LOCATION);
        self.b.decorate(input, Decoration::Flat, []);
        self.vars.pass_input = Some(input);
        // `PassRecord`: `vec4 constants[32]; uint images[16]; uint
        // samplers[16];` (the vertex block after them is not this stage's).
        let constants_length = self.b.constant_bit32(self.ty.u32, u32::from(MAX_CONSTANTS));
        let constants = self.b.type_array(self.ty.vec4, constants_length);
        self.decorate(constants, Decoration::ArrayStride, VEC4_STRIDE);
        let samplers_length = self.b.constant_bit32(self.ty.u32, u32::from(MAX_SAMPLERS));
        let indices = self.b.type_array(self.ty.u32, samplers_length);
        self.decorate(indices, Decoration::ArrayStride, INDEX_STRIDE);
        let record = self.b.type_struct([constants, indices, indices]);
        self.offsets(
            record,
            &[
                (RECORD_CONSTANTS, PASS_CONSTANTS_OFFSET),
                (RECORD_IMAGES, PASS_IMAGES_OFFSET),
                (RECORD_SAMPLERS, PASS_SAMPLERS_OFFSET),
            ],
        );
        let records = self.b.type_runtime_array(record);
        self.decorate(records, Decoration::ArrayStride, PASS_RECORD_SIZE);
        let table = self.b.type_struct([records]);
        // SPIR-V 1.0's storage buffer: `Uniform` + `BufferBlock`.
        self.b.decorate(table, Decoration::BufferBlock, []);
        self.offsets(table, &[(TABLE_MEMBER, 0)]);
        self.b
            .member_decorate(table, TABLE_MEMBER, Decoration::NonWritable, []);
        let var = self.variable_of(StorageClass::Uniform, table);
        self.b.decorate(var, Decoration::NonWritable, []);
        self.binding(var, PASSES_BINDING);
        self.vars.table = Some(var);
        if usage.samplers.is_empty() {
            return Ok(());
        }
        let sampler = self.b.type_sampler();
        let array = self.b.type_runtime_array(sampler);
        let var = self.variable_of(StorageClass::UniformConstant, array);
        self.binding(var, SAMPLERS_BINDING);
        self.vars.sampler_array = Some(var);
        let mut arrays: HashMap<u32, Word> = HashMap::new();
        for (&s, &kind) in &usage.samplers {
            let (dim, binding) = match kind {
                SamplerKind::Dim2 => (Dim::Dim2D, TEXTURES_BINDING),
                SamplerKind::Cube => (Dim::DimCube, CUBES_BINDING),
                SamplerKind::Volume => {
                    return Err(self.unsupported("a volume sampler in the record form"));
                }
            };
            let [image, sampled_type] = self.texture_type(dim);
            let var = if let Some(&var) = arrays.get(&binding) {
                var
            } else {
                let array = self.b.type_runtime_array(image);
                let var = self.variable_of(StorageClass::UniformConstant, array);
                self.binding(var, binding);
                arrays.insert(binding, var);
                var
            };
            self.vars.samplers.insert(
                s,
                SamplerVar {
                    var,
                    sampled: sampled_type,
                    kind,
                    image,
                },
            );
        }
        Ok(())
    }

    /// A `class` variable of `pointee` at module scope.
    pub(super) fn variable_of(&mut self, class: StorageClass, pointee: Word) -> Word {
        let ty = self.b.type_pointer(None, class, pointee);
        self.b.variable(ty, None, class, None)
    }

    pub(super) fn binding(&mut self, var: Word, binding: u32) {
        self.decorate(var, Decoration::DescriptorSet, RECORD_SET);
        self.decorate(var, Decoration::Binding, binding);
    }

    /// The plate weight input at [`PLATE_LOCATION`], when a sampler is a
    /// plate ([`Options::plates`]).
    pub(super) fn declare_plate(&mut self) {
        if self.options.plates == 0 {
            return;
        }
        let plate = self.located(self.ty.in_f32, PLATE_LOCATION);
        self.vars.plate = Some(plate);
    }

    /// The painted light's input ([`Options::painted`]), flat: one value for
    /// the whole draw, and an interpolated 1 need not stay exactly 1.
    pub(super) fn declare_painted(&mut self, usage: &Usage) {
        if !self.options.painted || !usage.colours.is_empty() {
            return;
        }
        let light = self.located(self.ty.in_vec4, LIGHT_LOCATION);
        self.b.decorate(light, Decoration::Flat, []);
        self.vars.painted = Some(light);
    }

    /// An `Input` variable of pointer type `ty` at MODULE
    /// scope. rspirv's `variable` appends to the selected block when one is
    /// selected, and these are declared on first use, mid-body: an `Input`
    /// `OpVariable` inside a function is invalid SPIR-V
    /// (`VUID-VkShaderModuleCreateInfo-pCode-08737`, "Variables must have a
    /// function storage class inside of a function").
    pub(super) fn input_variable(&mut self, ty: Word) -> Word {
        self.module_variable(ty, StorageClass::Input)
    }

    /// A `class` variable of pointer type `ty` at MODULE scope, wherever the
    /// body stands.
    pub(super) fn module_variable(&mut self, ty: Word, class: StorageClass) -> Word {
        let block = self.b.selected_block();
        // Deselecting a block cannot fail; reselecting the one that was
        // selected cannot either (it exists in the selected function).
        let _ = self.b.select_block(None);
        let var = self.b.variable(ty, None, class, None);
        if block.is_some() {
            let _ = self.b.select_block(block);
        }
        var
    }

    /// A `vec4` output at `location`.
    fn output_at(&mut self, location: u32) -> Word {
        let var = self
            .b
            .variable(self.ty.out_vec4, None, StorageClass::Output, None);
        self.decorate(var, Decoration::Location, location);
        var
    }

    /// A float image of `dim` and its combined image-sampler type.
    pub(super) fn texture_type(&mut self, dim: Dim) -> [Word; 2] {
        let image = self.b.type_image(
            self.ty.f32,
            dim,
            NOT_DEPTH,
            NOT_ARRAYED,
            SINGLE_SAMPLE,
            WITH_SAMPLER,
            ImageFormat::Unknown,
            None,
        );
        [image, self.b.type_sampled_image(image)]
    }

    /// An `Input` variable of pointer type `ty` at `location`.
    pub(super) fn located(&mut self, ty: Word, location: u32) -> Word {
        let var = self.input_variable(ty);
        self.decorate(var, Decoration::Location, location);
        var
    }

    /// The input at [`SUN_LOCATION`], declared on first use.
    pub(super) fn sun_input(&mut self) -> Word {
        if let Some(sun) = self.vars.sun {
            return sun;
        }
        let sun = self.located(self.ty.in_vec4, SUN_LOCATION);
        self.vars.sun = Some(sun);
        sun
    }

    /// The input holding the air fog's glow
    /// (`v_surface_normal`, [`SURFACE_LOCATION`] + 1): the light library's
    /// where it is linked, else declared on first use.
    pub(super) fn glow_input(&mut self) -> Word {
        if let Some(light) = self.vars.light {
            let [_, normal] = light.inputs;
            return normal;
        }
        if let Some(glow) = self.vars.air_glow {
            return glow;
        }
        let glow = self.located(self.ty.in_vec4, SURFACE_LOCATION.saturating_add(1));
        self.vars.air_glow = Some(glow);
        glow
    }

    /// A `gl_FragCoord` input.
    pub(super) fn place_input(&mut self) -> Word {
        let at = self.input_variable(self.ty.in_vec4);
        let coordinate = Operand::BuiltIn(BuiltIn::FragCoord);
        self.b.decorate(at, Decoration::BuiltIn, [coordinate]);
        at
    }
}
