//! The record form's device half ([`super::super::record`]):
//! one pipeline layout for every record-form pipeline, set 0 (rig, camera)
//! once, the pass table and the `sampler[]` / `textureCube[]` /
//! `texture2D[]` registries (set 2, rebuilt at the next record after a
//! prepare adds to them), and each splice's draw records (set 1).
//!
//! What stays classic: a pass with an authored vertex program (its stage
//! reads the classic set 2), a scene-copy reader ([`super::Dx9sMaterial::post`]:
//! the copy is written mid-frame, so it stays out of the set every record
//! draw binds), and every pass on a device without the bindless features.
//!
//! Eden-original plumbing.

use std::sync::{Arc, Mutex, MutexGuard};

use vulkano::{
    buffer::{BufferUsage, Subbuffer},
    descriptor_set::{
        DescriptorSet, InvalidateDescriptorSet, WriteDescriptorSet, layout::DescriptorBindingFlags,
    },
    image::{sampler::Sampler, view::ImageView},
    pipeline::{
        PipelineLayout, PipelineShaderStageCreateInfo,
        layout::PipelineDescriptorSetLayoutCreateInfo,
    },
    shader::EntryPoint,
};

use crate::texture_registry::{TextureArray, TextureRegistry};

use super::super::record::{
    CUBES_BINDING, DrawRecord, Interner, PASSES_BINDING, PassRecord, PassTable, RECORD_SET,
    RENDER_STATE_BINDING, RecordVertex, RowLease, SAMPLERS_BINDING, TEXTURES_BINDING, put,
};
use super::super::{
    Dialect, Epilogue, File, MAX_SAMPLERS, Op, Options, Program, SamplerKind, TranslateError,
    Version, vertex,
};
use super::{DrawError, Dx9sMaterial, RenderStateBlock, sampler};
use crate::{
    device::RenderDevice,
    error::RenderError,
    light::LightRig,
    mesh::{FogTarget, MeshPass},
};

/// `sampler[]`'s ceiling (a map names a few dozen states); less on a device whose
/// descriptor limits are lower ([`capacity_within`]).
const SAMPLER_CAPACITY: u32 = 256;
/// `textureCube[]`'s ceiling (the placeholder and a map's cubes); less on a device whose
/// descriptor limits are lower ([`capacity_within`]).
const CUBE_CAPACITY: u32 = 256;
/// `texture2D[]`'s ceiling; the variable count allocated is each array's.
/// A registry past it splits over several set 2s.
const TEXTURE_CAPACITY: u32 = 16_384;

/// How many descriptors the array at `binding` declares when the device has room for
/// `budget` more of its kind: its ceiling, or what fits. The cubes leave three quarters of
/// the images to `texture2D[]`, which is sized after them.
fn capacity_within(binding: u32, ceiling: u32, budget: u32) -> u32 {
    let share = if binding == CUBES_BINDING {
        budget.div_euclid(4)
    } else {
        budget
    };
    ceiling.min(share)
}

/// The record form's program, layout and registries.
#[derive(Debug)]
pub(super) struct Records {
    /// `dx9s_record.vert`.
    pub(super) vertex: EntryPoint,
    /// Every record-form pipeline's layout.
    pub(super) layout: Arc<PipelineLayout>,
    /// Set 0: the rig and the camera.
    pub(super) set0: Arc<DescriptorSet>,
    registry: Mutex<Registry>,
}

/// The pass table and the arrays set 2 holds.
#[derive(Debug, Default)]
struct Registry {
    passes: PassTable,
    /// The `texture2D[]` arrays, one set 2 each; a pass
    /// row's textures all sit in one. The shared
    /// [`TextureRegistry`] (its room is [`Records::set_texture_capacity`]'s).
    textures: TextureRegistry,
    cubes: Interner<usize>,
    cube_views: Vec<Arc<ImageView>>,
    samplers: Interner<super::SamplerState>,
    sampler_objects: Vec<Arc<Sampler>>,
    /// One set 2 per array (at least one) over the above; `None` after a
    /// prepare added to them.
    set: Option<Vec<Arc<DescriptorSet>>>,
}

/// The layout's reference fragment stage: a record-form module declaring
/// every set-2 binding (a constant, a 2D and a cube sampler, a haze fog).
fn reference_fragment(device: &RenderDevice) -> Result<EntryPoint, RenderError> {
    use super::super::{Dest, Instruction, Modifier, Reg, Source, TexForm};
    let reg = |file: File, index: u16| Reg { file, index };
    let src = |file: File, index: u16| Source {
        reg: reg(file, index),
        swizzle: [0, 1, 2, 3],
        modifier: Modifier::None,
    };
    let dst = |file: File, index: u16| Dest {
        reg: reg(file, index),
        mask: 0b1111,
        saturate: false,
        shift: 0,
    };
    let ins = |op: Op, dst: Dest, src: Vec<Source>| Instruction {
        op,
        dst,
        src,
        co_issue: false,
        tex: TexForm::Plain,
    };
    let program = Program {
        version: Version { major: 2, minor: 0 },
        instructions: vec![
            ins(
                Op::TexLd,
                dst(File::Temp, 0),
                vec![src(File::Texture, 0), src(File::Sampler, 0)],
            ),
            ins(
                Op::TexLd,
                dst(File::Temp, 1),
                vec![src(File::Texture, 0), src(File::Sampler, 1)],
            ),
            ins(
                Op::Mad,
                dst(File::ColorOut, 0),
                vec![src(File::Temp, 0), src(File::Temp, 1), src(File::Const, 0)],
            ),
        ],
        defs: Vec::new(),
        samplers: vec![(0, SamplerKind::Dim2), (1, SamplerKind::Cube)],
    };
    let options = Options {
        dialect: Dialect::D3d9,
        projected: 0,
        epilogue: Epilogue {
            alpha_test: None,
            fog: Some(FogTarget::Haze),
        },
        plates: 0,
        sun: 0,
        ao: false,
        surface: false,
        air: false,
        painted: false,
        glow: false,
    };
    let refused = |e: TranslateError| RenderError::Vulkan {
        context: "translate the dx9s record reference",
        source: e.to_string().into(),
    };
    super::super::translate(&program, &options)
        .map_err(refused)?
        .entry_point(device)
}

/// A host-written storage buffer of `items`.
fn storage<T: vulkano::buffer::BufferContents + Copy>(
    device: &RenderDevice,
    items: &[T],
    what: &'static str,
) -> Result<Subbuffer<[T]>, RenderError> {
    crate::host_buffer::written(
        device.memory_allocator(),
        BufferUsage::STORAGE_BUFFER,
        items.iter().copied(),
        what,
    )
}

/// One past the last position of the run opened at `at`: the
/// positions after it holding the key at `at`. `at` itself when that position
/// is in no run (`None`, a classic draw). Only neighbours merge, so a key
/// that comes back later opens a run of its own and draw order is kept.
pub(super) fn run_end<K: PartialEq>(keys: &[Option<K>], at: usize) -> usize {
    let Some(Some(first)) = keys.get(at) else {
        return at;
    };
    let same = keys
        .get(at.saturating_add(1)..)
        .unwrap_or_default()
        .iter()
        .take_while(|key| key.as_ref() == Some(first))
        .count();
    at.saturating_add(1).saturating_add(same)
}

impl Records {
    /// The record form on `device` (with the bindless features), set 0 over
    /// `rig` and `camera`, the cube registry opened by `placeholder_cube`.
    pub(super) fn new(
        device: &RenderDevice,
        (rig, camera): (&Subbuffer<LightRig>, &Subbuffer<super::CameraBlock>),
        placeholder_cube: &Arc<ImageView>,
    ) -> Result<Self, RenderError> {
        let vertex = vertex::entry_point(device)?;
        let fragment = reference_fragment(device)?;
        let stages = [
            PipelineShaderStageCreateInfo::new(vertex.clone()),
            PipelineShaderStageCreateInfo::new(fragment),
        ];
        let vk = device.device();
        let mut info = PipelineDescriptorSetLayoutCreateInfo::from_stages(&stages);
        super::mask_to_fragment(&mut info);
        let set = usize::try_from(RECORD_SET).unwrap_or(usize::MAX);
        for (binding, count, variable) in [
            (SAMPLERS_BINDING, SAMPLER_CAPACITY, false),
            (CUBES_BINDING, CUBE_CAPACITY, false),
            (TEXTURES_BINDING, TEXTURE_CAPACITY, true),
        ] {
            let budget = crate::descriptor_budget::array_budget(vk, &info, (set, binding));
            let capacity = capacity_within(binding, count, budget);
            let array = info
                .set_layouts
                .get_mut(set)
                .and_then(|layout| layout.bindings.get_mut(&binding))
                .ok_or(RenderError::Vulkan {
                    context: "derive the dx9s record layout",
                    source: format!("the reference declares no set 2 binding {binding}").into(),
                })?;
            array.binding_flags |= DescriptorBindingFlags::PARTIALLY_BOUND;
            if variable {
                array.binding_flags |= DescriptorBindingFlags::VARIABLE_DESCRIPTOR_COUNT;
            }
            array.descriptor_count = capacity;
        }
        let layout = PipelineLayout::new(
            Arc::clone(vk),
            info.into_pipeline_layout_create_info(Arc::clone(vk))
                .map_err(RenderError::vulkan("derive the dx9s record layout"))?,
        )
        .map_err(RenderError::vulkan("create the dx9s record layout"))?;
        let set0_layout = layout.set_layouts().first().ok_or(RenderError::Vulkan {
            context: "take the dx9s record set 0 layout",
            source: "the record layout has no set 0".into(),
        })?;
        let set0 = DescriptorSet::new(
            device.descriptor_set_allocator(),
            Arc::clone(set0_layout),
            [
                WriteDescriptorSet::buffer(super::RIG_BINDING, rig.clone()),
                WriteDescriptorSet::buffer(super::CAMERA_BINDING, camera.clone()),
            ],
            [],
        )
        .map_err(RenderError::vulkan("create the dx9s record set 0"))?;
        let mut registry = Registry::default();
        registry.cube(placeholder_cube);
        Ok(Self {
            vertex,
            layout,
            set0,
            registry: Mutex::new(registry),
        })
    }

    /// `material`'s row in the pass table (an equal record's when there is
    /// one): its constants, each sampler's image (its atlas in `atlases`, a
    /// cube of `cubes` or the placeholder) and state, its vertex block.
    ///
    /// # Errors
    ///
    /// [`DrawError::Sampler`] for a sampler without a texture or state, as
    /// the classic set's writes.
    pub(super) fn pass_row(
        &self,
        device: &RenderDevice,
        (atlases, cubes): (&MeshPass, &[Option<Arc<ImageView>>]),
        material: &Dx9sMaterial,
    ) -> Result<(Arc<RowLease>, u32), DrawError> {
        let translated = &material.translated;
        let mut registry = lock(&self.registry, "the dx9s record registry")?;
        // The row's 2D textures, all into one array.
        let mut views: Vec<(usize, usize)> = Vec::new();
        for &(s, kind) in &translated.samplers {
            if kind == SamplerKind::Dim2
                && let Some((view, _)) = material
                    .textures
                    .get(usize::from(s))
                    .copied()
                    .flatten()
                    .and_then(|id| atlases.atlas_view(id))
            {
                views.push(crate::texture_registry::key(view, None));
            }
        }
        let room = registry
            .textures
            .room()
            .unwrap_or_else(|| self.texture_capacity())
            .max(1);
        // A post pass's row (it samples the scene
        // copy, written mid-frame) in arrays of its own: their sets 2 are
        // bound only by the post splice's tracked draws.
        let group = u8::from(material.post);
        let (array, grown) = registry.textures.array_for_group(&views, room, group);
        if grown {
            registry.set = None;
        }
        let mut images = [0_u32; MAX_SAMPLERS as usize];
        let mut states = [0_u32; MAX_SAMPLERS as usize];
        for &(s, kind) in &translated.samplers {
            let at = usize::from(s);
            let state = *material
                .state
                .samplers
                .get(at)
                .ok_or(DrawError::Sampler(s))?;
            let image = match kind {
                SamplerKind::Dim2 => {
                    let id = material
                        .textures
                        .get(at)
                        .copied()
                        .flatten()
                        .ok_or(DrawError::Sampler(s))?;
                    let (view, _) = atlases.atlas_view(id).ok_or(DrawError::Sampler(s))?;
                    let added = registry.textures.texture(
                        array,
                        (view, None),
                        Some(id),
                        atlases.atlas_settled(id),
                    );
                    if added.is_some_and(|(_, new)| new) {
                        registry.set = None;
                    }
                    added.map(|(at, _)| at)
                }
                SamplerKind::Cube => match material
                    .cubes
                    .get(at)
                    .copied()
                    .flatten()
                    .and_then(|id| cubes.get(id.0)?.as_ref())
                {
                    Some(view) => registry.cube(view),
                    // The client's failed-load placeholder: the registry's 0.
                    None => Some(0),
                },
                SamplerKind::Volume => return Err(DrawError::SamplerKind(s)),
            };
            let state_index = registry.sampler(device, state)?;
            let (Some(image), Some(slot_image), Some(slot_state)) =
                (image, images.get_mut(at), states.get_mut(at))
            else {
                return Err(DrawError::Sampler(s));
            };
            *slot_image = image;
            *slot_state = state_index;
        }
        let row = pass_record(material, images, states);
        let array = u32::try_from(array).unwrap_or(u32::MAX);
        let (lease, changed) =
            registry
                .passes
                .lease(row, array)
                .ok_or(DrawError::Render(RenderError::Vulkan {
                    context: "add a dx9s pass record",
                    source: "the pass table is full".into(),
                }))?;
        if changed {
            registry.set = None;
        }
        Ok((lease, array))
    }

    /// `texture2D[]`'s declared count in the record layout.
    fn texture_capacity(&self) -> u32 {
        self.layout
            .set_layouts()
            .get(usize::try_from(RECORD_SET).unwrap_or(usize::MAX))
            .and_then(|layout| layout.bindings().get(&TEXTURES_BINDING))
            .map_or(0, |array| array.descriptor_count)
    }

    /// Test-only: at most `capacity` (at least 1, at
    /// most the declared count) textures an array, so a small registry
    /// splits as one past [`TEXTURE_CAPACITY`] does. Before any prepare.
    #[cfg(test)]
    pub(super) fn set_texture_capacity(&self, capacity: u32) -> Result<(), RenderError> {
        let declared = self.texture_capacity();
        let mut registry = lock(&self.registry, "the dx9s record registry")?;
        registry
            .textures
            .set_room(Some(capacity.clamp(1, declared.max(1))));
        registry.set = None;
        Ok(())
    }

    /// The set 2s over the registry, one per texture array (at least one),
    /// built again after a prepare added to it.
    ///
    /// # Errors
    ///
    /// [`RenderError::Vulkan`] for an allocation or a set the device refuses.
    #[allow(
        clippy::too_many_lines,
        reason = "the set's bindings in order, each named"
    )]
    pub(super) fn registry_set(
        &self,
        device: &RenderDevice,
        render_state: &Subbuffer<RenderStateBlock>,
    ) -> Result<Vec<Arc<DescriptorSet>>, RenderError> {
        let mut registry = lock(&self.registry, "the dx9s record registry")?;
        if let Some(sets) = registry.set.as_ref() {
            return Ok(sets.clone());
        }
        let set_layout = self
            .layout
            .set_layouts()
            .get(usize::try_from(RECORD_SET).unwrap_or(usize::MAX))
            .ok_or(RenderError::Vulkan {
                context: "take the dx9s record set 2 layout",
                source: "the record layout has no set 2".into(),
            })?;
        let capacity = |binding: u32| {
            set_layout
                .bindings()
                .get(&binding)
                .map_or(0, |array| array.descriptor_count)
        };
        let fits = |what: &str, count: usize, binding: u32| {
            if u32::try_from(count).is_ok_and(|n| n <= capacity(binding)) {
                Ok(())
            } else {
                Err(RenderError::Vulkan {
                    context: "fill the dx9s record registry",
                    source: format!("{count} {what} exceed the array's {}", capacity(binding))
                        .into(),
                })
            }
        };
        for array in registry.textures.arrays() {
            fits("textures", array.views().len(), TEXTURES_BINDING)?;
        }
        fits("cubes", registry.cube_views.len(), CUBES_BINDING)?;
        fits("samplers", registry.sampler_objects.len(), SAMPLERS_BINDING)?;
        let table = if registry.passes.rows().is_empty() {
            storage(device, &[zero_row()], "allocate the dx9s pass table")?
        } else {
            storage(
                device,
                registry.passes.rows(),
                "allocate the dx9s pass table",
            )?
        };
        let empty = TextureArray::default();
        let arrays: Vec<&TextureArray> = if registry.textures.arrays().is_empty() {
            vec![&empty]
        } else {
            registry.textures.arrays().iter().collect()
        };
        let mut sets = Vec::with_capacity(arrays.len());
        for array in arrays {
            let count = u32::try_from(array.views().len().max(1)).unwrap_or(u32::MAX);
            let mut writes = vec![
                WriteDescriptorSet::buffer(PASSES_BINDING, table.clone()),
                WriteDescriptorSet::buffer(RENDER_STATE_BINDING, render_state.clone()),
                WriteDescriptorSet::image_view_array(
                    CUBES_BINDING,
                    0,
                    registry.cube_views.iter().cloned(),
                ),
            ];
            if !registry.sampler_objects.is_empty() {
                writes.push(WriteDescriptorSet::sampler_array(
                    SAMPLERS_BINDING,
                    0,
                    registry.sampler_objects.iter().cloned(),
                ));
            }
            if !array.views().is_empty() {
                writes.push(WriteDescriptorSet::image_view_array(
                    TEXTURES_BINDING,
                    0,
                    array.views().iter().cloned(),
                ));
            }
            let set = DescriptorSet::new_variable(
                device.descriptor_set_allocator(),
                Arc::clone(set_layout),
                count,
                writes,
                [],
            )
            .map_err(RenderError::vulkan("create the dx9s record set 2"))?;
            // What no frame writes leaves the tracking (the
            // bindless array's rule, `crate::untracked` I1-I4): settled
            // atlases and the cubes (each upload waited, `cube::upload`). The
            // registry keeps every view alive (I1).
            let mut untrack: Vec<_> = crate::texture_registry::true_ranges(array.settled())
                .into_iter()
                .map(|(first, count)| {
                    InvalidateDescriptorSet::invalidate_array(TEXTURES_BINDING, first, count)
                })
                .collect();
            let cubes = u32::try_from(registry.cube_views.len()).unwrap_or(u32::MAX);
            if cubes > 0 {
                untrack.push(InvalidateDescriptorSet::invalidate_array(
                    CUBES_BINDING,
                    0,
                    cubes,
                ));
            }
            if !untrack.is_empty() {
                set.invalidate(&untrack).map_err(RenderError::vulkan(
                    "untrack the settled dx9s record images",
                ))?;
            }
            sets.push(set);
        }
        registry.set = Some(sets.clone());
        Ok(sets)
    }

    /// Whether every element of every array is settled (set 2
    /// then names nothing a frame may have copied into).
    pub(super) fn all_settled(&self) -> bool {
        lock(&self.registry, "the dx9s record registry")
            .is_ok_and(|registry| registry.textures.all_settled())
    }

    /// Elements whose atlas settled since the last call leave
    /// the tracking (set 2 is rebuilt at the next record). Once per record.
    pub(super) fn refresh_settled(&self, atlases: &MeshPass) {
        let Ok(mut held) = lock(&self.registry, "the dx9s record registry") else {
            return;
        };
        let registry = &mut *held;
        let replaced = registry.textures.follow_replaced(atlases);
        let settled = registry.textures.refresh_settled(atlases);
        if replaced || settled {
            registry.set = None;
        }
    }

    /// Frees the elements of `views`, released cubes: the placeholder takes
    /// their place.
    pub(super) fn forget_cubes(&self, views: &[Arc<ImageView>]) {
        let Ok(mut held) = lock(&self.registry, "the dx9s record registry") else {
            return;
        };
        let registry = &mut *held;
        let Some(placeholder) = registry.cube_views.first().cloned() else {
            return;
        };
        for view in views {
            if let Some(at) = registry.cubes.forget(&(Arc::as_ptr(view) as usize)) {
                put(&mut registry.cube_views, at, Arc::clone(&placeholder));
                registry.set = None;
            }
        }
    }

    /// Set 1 for one splice: `dx9s.vert`'s palette set (`super::palette_set`)
    /// and its draw records.
    ///
    /// # Errors
    ///
    /// [`RenderError::Vulkan`] for an allocation or a refused set.
    #[allow(
        clippy::type_complexity,
        reason = "the frame's buffers, grouped as one argument"
    )]
    pub(super) fn frame_set(
        &self,
        device: &RenderDevice,
        rows: (&super::Rows, &super::Rows),
        (map_lights, shadow, air): (
            &Subbuffer<[crate::map_light::MapLightGpu]>,
            &crate::shadow::receiver::ShadowReceiver,
            &crate::fog::volume::AirVolume,
        ),
        records: &[DrawRecord],
    ) -> Result<Arc<DescriptorSet>, RenderError> {
        let layout = self
            .layout
            .set_layouts()
            .get(1)
            .ok_or(RenderError::Vulkan {
                context: "take the dx9s record set 1 layout",
                source: "the record layout has no set 1".into(),
            })?;
        let records = storage(device, records, "allocate the dx9s draw records")?;
        super::palette_set_with(
            device,
            layout,
            (rows.0, rows.1, map_lights),
            (shadow, air),
            records,
        )
    }

    /// [`Records::frame_set`] over a kept `records` buffer
    /// (a splice slot's, host-written each frame), so the set stays the same
    /// object while its buffers do.
    ///
    /// # Errors
    ///
    /// [`RenderError::Vulkan`] for a refused set.
    pub(super) fn frame_set_over(
        &self,
        device: &RenderDevice,
        rows: (&super::Rows, &super::Rows),
        (map_lights, shadow, air): (
            &Subbuffer<[crate::map_light::MapLightGpu]>,
            &crate::shadow::receiver::ShadowReceiver,
            &crate::fog::volume::AirVolume,
        ),
        records: &Subbuffer<[DrawRecord]>,
    ) -> Result<Arc<DescriptorSet>, RenderError> {
        let layout = self
            .layout
            .set_layouts()
            .get(1)
            .ok_or(RenderError::Vulkan {
                context: "take the dx9s record set 1 layout",
                source: "the record layout has no set 1".into(),
            })?;
        super::palette_set_with(
            device,
            layout,
            (rows.0, rows.1, map_lights),
            (shadow, air),
            records.clone(),
        )
    }
}

/// `material`'s pass record over its sampler slots' `images` and
/// `samplers`.
fn pass_record(
    material: &Dx9sMaterial,
    images: [u32; MAX_SAMPLERS as usize],
    samplers: [u32; MAX_SAMPLERS as usize],
) -> PassRecord {
    let vertex = material.vertex;
    PassRecord {
        constants: material.constants,
        images,
        samplers,
        vertex: RecordVertex {
            keys: vertex.keys,
            // A modulate re-draw takes no AO.
            config: super::vertex::painted_config(
                super::vertex::sun_config(
                    super::vertex::surface_config(
                        super::vertex::ao_config(vertex.config, material.state.blend),
                        material.state.blend,
                    ),
                    material.translated.reads_sun(),
                ),
                material.translated.paints_light(),
            ),
            tex_trans: vertex.tex_trans,
            vs_constants: vertex.vs_constants,
        },
    }
}

/// An unread pass record (the table is never empty).
fn zero_row() -> PassRecord {
    PassRecord {
        constants: [[0.0; 4]; 32],
        images: [0; 16],
        samplers: [0; 16],
        vertex: RecordVertex {
            keys: [[0; 4]; 2],
            config: [0; 4],
            tex_trans: [[0.0; 4]; 16],
            vs_constants: [[0.0; 4]; 32],
        },
    }
}

impl Registry {
    /// `view`'s element of `textureCube[]`.
    fn cube(&mut self, view: &Arc<ImageView>) -> Option<u32> {
        let (at, new) = self.cubes.intern(Arc::as_ptr(view) as usize)?;
        if new {
            put(&mut self.cube_views, at, Arc::clone(view));
            self.set = None;
        }
        Some(at)
    }

    /// `state`'s element of `sampler[]`, its sampler made on first use.
    fn sampler(
        &mut self,
        device: &RenderDevice,
        state: super::SamplerState,
    ) -> Result<u32, DrawError> {
        if let Some(at) = self.samplers.get(&state) {
            return Ok(at);
        }
        // Made before it is named, so a failure leaves the registry whole.
        let made = sampler(device, state)?;
        let (at, _) =
            self.samplers
                .intern(state)
                .ok_or(DrawError::Render(RenderError::Vulkan {
                    context: "add a dx9s sampler state",
                    source: "the sampler registry is full".into(),
                }))?;
        self.sampler_objects.push(made);
        self.set = None;
        Ok(at)
    }
}

/// `mutex` locked, a poisoned lock reported as a device-free failure.
fn lock<'m, T>(mutex: &'m Mutex<T>, what: &'static str) -> Result<MutexGuard<'m, T>, RenderError> {
    mutex.lock().map_err(|_| RenderError::Vulkan {
        context: what,
        source: "the lock is poisoned".into(),
    })
}

#[cfg(test)]
mod tests {
    use super::{
        CUBE_CAPACITY, CUBES_BINDING, SAMPLER_CAPACITY, SAMPLERS_BINDING, TEXTURE_CAPACITY,
        TEXTURES_BINDING, capacity_within, run_end,
    };

    /// Every array fits a device with low descriptor limits, and a device with high ones
    /// keeps the ceilings. Catches a fixed 256 samplers or cubes, which a Mac refuses, and
    /// cubes that leave the textures no room.
    #[test]
    fn the_arrays_fit_the_devices_limits() {
        assert_eq!(capacity_within(SAMPLERS_BINDING, SAMPLER_CAPACITY, 16), 16);
        let cubes = capacity_within(CUBES_BINDING, CUBE_CAPACITY, 128);
        assert_eq!(cubes, 32);
        let textures = capacity_within(TEXTURES_BINDING, TEXTURE_CAPACITY, 128 - cubes);
        assert_eq!(textures, 96);
        for (binding, ceiling) in [
            (SAMPLERS_BINDING, SAMPLER_CAPACITY),
            (CUBES_BINDING, CUBE_CAPACITY),
            (TEXTURES_BINDING, TEXTURE_CAPACITY),
        ] {
            assert_eq!(capacity_within(binding, ceiling, 1 << 20), ceiling);
        }
    }

    /// A run merges only adjacent equal keys: a key seen again after another
    /// opens a new run, and a classic draw (`None`) is in no run.
    #[test]
    fn a_run_merges_only_adjacent_draws_of_one_key() {
        let keys = [Some(7), Some(7), Some(8), Some(7), None, Some(7), Some(7)];
        assert_eq!(run_end(&keys, 0), 2);
        assert_eq!(run_end(&keys, 1), 2);
        assert_eq!(run_end(&keys, 2), 3);
        assert_eq!(run_end(&keys, 3), 4);
        assert_eq!(run_end(&keys, 4), 4);
        assert_eq!(run_end(&keys, 5), 7);
        assert_eq!(run_end(&keys, 7), 7);
    }
}
