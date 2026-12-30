//! Map props drawn by their material's translated `DX9S` technique:
//! per prop part, every picked pass
//! through [`super::material`] and onto the scene part
//! (`eden_render::Scene::set_dx9s`). A part any pass refuses stays on the
//! stage path, and the reason is tallied. A texture-animated part's
//! `grTexTrans` is fed every frame by `crate::uv_scroll::UvScroll`.

use std::collections::BTreeMap;

use eden_client::cull_mode::Cull;
use eden_client::dx9s_material::Dx9sTechnique;
use eden_client::map_content::geometry::MapProps;
use eden_render::dx9s::Dialect;
use eden_render::dx9s::cube::CubeId;
use eden_render::dx9s::draw::{DrawError, Dx9sMaterial};
use eden_render::dx9s::vertex::VertexInputs;
use eden_render::light::LightRig;
use eden_render::{AtlasId, DepthRule, PartId, Scene};

use super::{DrawFacts, EngineConstants, MaterialRefusal, VertexMapRefusal};

/// `grTexTrans<k>`'s first two rows at rest: `u' = u`, `v' = v`.
const TEX_TRANS_IDENTITY: [[f32; 4]; 2] = [[1.0, 0.0, 0.0, 0.0], [0.0, 1.0, 0.0, 0.0]];
/// `grModelColor` for an untinted model (opaque white).
const MODEL_COLOUR_WHITE: [f32; 4] = [1.0; 4];

/// A character's directional lights: the zone-0 fill and the sun
/// (`dx9s.vert` directional 1 is the fill on a character-light part).
const CHARACTER_DIRECTIONALS: u32 = 2;

/// `grModelColor` on a character: the tint (0.4, 0.4, 0.5) x 255 and opacity
/// `0xFF` — `0xFF66667F`.
const CHARACTER_MODEL_COLOUR: [f32; 4] = [
    0x66_u8 as f32 / 255.0,
    0x66_u8 as f32 / 255.0,
    0x7F_u8 as f32 / 255.0,
    1.0,
];

/// Whether `technique` takes half the light on a map that is `halved`: only one
/// read from a shader file, whose program doubles it back. The gloss programs
/// (`eden_client::layered_ps`: capes, hair) have a variant of their own for
/// each kind of map and take the light whole.
const fn takes_half_light(technique: &Dx9sTechnique, halved: bool) -> bool {
    halved && technique.amat_file.is_some()
}

/// The flags added to a `DX9S` material's own:
/// [`super::MF_WRAP_LIGHTING`] on a character's, and
/// [`super::MF_HALVED_LIGHTING`] where [`takes_half_light`] says so.
///
/// In the game a figure can keep the light of the map before. Eden makes the
/// materials anew for each map.
const fn load_flags(wrap: bool, halved: bool) -> u32 {
    let wrap = if wrap { super::MF_WRAP_LIGHTING } else { 0 };
    let halved = if halved { super::MF_HALVED_LIGHTING } else { 0 };
    wrap | halved
}

/// A character's light: its two directionals, its `grModelColor`, and the
/// wrap its composite model's materials carry ([`super::MF_WRAP_LIGHTING`]).
/// Assumed: an NPC's too, as Eden's stage path lights every agent wrapped
/// (`mesh.frag`'s character light).
const CHARACTER_LIGHT: PartLight = PartLight {
    directional: CHARACTER_DIRECTIONALS,
    model_colour: CHARACTER_MODEL_COLOUR,
    no_diffuse: false,
    wrap: true,
};

/// What an agent part's translated passes sample: the uploaded textures by
/// file, the uploaded cubes by file, and the agent's composite atlas by blit
/// slot (`None` for an unfilled slot, and for every slot of an NPC).
pub type AgentTextures<'a> = (
    &'a BTreeMap<u32, AtlasId>,
    &'a BTreeMap<u32, CubeId>,
    &'a dyn Fn(u8) -> Option<AtlasId>,
);

/// [`AgentTextures`] with the composite atlas optional: `None` for a prop's
/// cloth piece, which has no composite.
type ModelTextures<'a> = (
    &'a BTreeMap<u32, AtlasId>,
    &'a BTreeMap<u32, CubeId>,
    Option<&'a dyn Fn(u8) -> Option<AtlasId>>,
);

/// The lights and model colour a part's translated passes take.
#[derive(Debug, Clone, Copy)]
struct PartLight {
    /// Directional lights (`VertexInputs::directional`).
    directional: u32,
    /// `grModelColor`.
    model_colour: [f32; 4],
    /// The passes' own `grLightDirDiffuse0` is zero.
    no_diffuse: bool,
    /// A character's material wraps its directionals
    /// ([`super::MF_WRAP_LIGHTING`]).
    wrap: bool,
}

impl PartLight {
    /// A map prop's lights: the rig's `directional` lights, or none when
    /// its instance takes no directional light
    /// (`eden_client::map_content::geometry::PROP_NO_DIRECTIONAL_FLAG`).
    ///
    /// A BINARY material honours the flag as a layered one does.
    const fn prop(directional: u32, no_directional: bool) -> Self {
        Self {
            directional: if no_directional { 0 } else { directional },
            model_colour: MODEL_COLOUR_WHITE,
            no_diffuse: no_directional,
            wrap: false,
        }
    }

    /// A scattered plant's: `sunless` ones lose their directional lights on
    /// the card, in BAKED mode only (`Scene::set_baked_shade`). The passes'
    /// constant does not follow the mode, so theirs stays zero in every one.
    const fn plant(directional: u32, sunless: bool) -> Self {
        Self {
            no_diffuse: sunless,
            ..Self::prop(directional, false)
        }
    }

    /// The engine constants this part's passes read: `grLightDirDiffuse0`
    /// is `key` (the rig's sun, colour x intensity), or **zero for a part
    /// with no directional light**. With no directional slot, directional 0's
    /// direction and diffuse registers are zero. A bump program's `mad r0, r0,
    /// c0, v1` (model 390899) is then the ambient alone.
    const fn engine(self, key: [f32; 4]) -> EngineConstants {
        EngineConstants {
            model_colour: self.model_colour,
            light_dir_diffuse0: if self.no_diffuse || self.directional == 0 {
                [0.0; 4]
            } else {
                key
            },
        }
    }
}

/// What a part's vertex layout gives the translated vertex stage.
#[derive(Debug, Clone, Copy)]
struct VertexShape {
    /// Leading mesh UV sets present (0..=6).
    uv_sets: u32,
    has_normal: bool,
    /// A tangent and a bitangent.
    has_frame: bool,
}

/// [`VertexShape`] of a part's `MeshDesc` (a macro: `eden-cli` names no
/// `eden-assets` type).
macro_rules! vertex_shape {
    ($desc:expr) => {{
        let desc = &$desc;
        let uv_sets = [
            desc.texcoord0_offset.is_some(),
            desc.texcoord1_offset.is_some(),
            desc.texcoord2_offset.is_some(),
            desc.texcoord3_offset.is_some(),
            desc.texcoord4_offset.is_some(),
            desc.texcoord5_offset.is_some(),
        ]
        .iter()
        .take_while(|&&set| set)
        .count();
        VertexShape {
            uv_sets: u32::try_from(uv_sets).unwrap_or(0),
            has_normal: desc.normal_offset.is_some(),
            has_frame: desc.tangent_offset.is_some() && desc.bitangent_offset.is_some(),
        }
    }};
}

/// The map's translated props: the rig facts every pass takes, and why parts
/// stayed on the stage path.
pub struct Dx9sMapper {
    directional: u32,
    /// [`Dx9sMapper::halving`].
    halved: bool,
    light_dir_diffuse0: [f32; 4],
    drawn: usize,
    refused: BTreeMap<&'static str, usize>,
    /// Prop parts translated and not yet set: (scene part, map part index,
    /// materials), set by [`Dx9sMapper::finish_props`].
    pending: Vec<(PartId, usize, Vec<Dx9sMaterial>)>,
    /// The scene copy (`Scene::scene_copy_atlas`) a blit-slot-5 sampler binds;
    /// `None` refuses those passes (no texture).
    scene_copy: Option<AtlasId>,
    /// The props' uploaded `DDS ` cubes ([`Dx9sMapper::set_prop_cubes`]).
    prop_cubes: BTreeMap<u32, CubeId>,
    /// The device's `BloomAmount` ([`Dx9sMapper::set_device_bloom`]);
    /// `None` refuses a material that reads it unrecorded.
    bloom_amount: Option<[f32; 4]>,
    /// The drawn prop parts with a pass whose authored
    /// vertex program writes none of the weather's surface inputs, by
    /// model file ([`Dx9sMapper::authored_line`]), with each authored pass's
    /// kind ([`authored_kind`]).
    authored: BTreeMap<u32, (usize, Vec<&'static str>)>,
}

impl Dx9sMapper {
    /// A mapper under the props' `rig`.
    pub fn new(rig: &LightRig) -> Self {
        Self {
            directional: u32::from(rig.key_dir_intensity[3] > 0.0)
                .saturating_add(u32::from(rig.fill_dir_intensity[3] > 0.0)),
            halved: false,
            light_dir_diffuse0: rig.sun_constant(),
            drawn: 0,
            refused: BTreeMap::new(),
            pending: Vec::new(),
            scene_copy: None,
            prop_cubes: BTreeMap::new(),
            bloom_amount: None,
            authored: BTreeMap::new(),
        }
    }

    /// This mapper on a map that halves its shader materials' light
    /// (`MapTerrain::halves_shader_light`), or not.
    pub const fn halving(mut self, halved: bool) -> Self {
        self.halved = halved;
        self
    }

    /// Whether it halves them.
    #[cfg(any(test, feature = "test-support"))]
    pub const fn halves(&self) -> bool {
        self.halved
    }

    /// The map's bloom, as the device's named constant
    /// `BloomAmount` a material with no record of that name reads
    /// (the post combine writes `bloom · 0.98 + 0.008`, every frame with post
    /// effects on). Assumed: with post effects off nothing writes it and it
    /// reads 0. The waterfall body 288805 (map 287262) reads it.
    pub fn set_device_bloom(&mut self, bloom: f32, post_effects: bool) {
        let amount = if post_effects {
            bloom * 0.98 + 0.008
        } else {
            0.0
        };
        self.bloom_amount = Some([amount; 4]);
    }

    /// The map props' uploaded cubes, by file: a prop pass sampling one
    /// binds it; with none, a cube sampler refuses the pass.
    pub fn set_prop_cubes(&mut self, cubes: BTreeMap<u32, CubeId>) {
        self.prop_cubes = cubes;
    }

    /// The scene copy the refraction passes sample from now on.
    pub const fn set_scene_copy(&mut self, atlas: Option<AtlasId>) {
        self.scene_copy = atlas;
    }

    /// Translates map prop part `index`'s passes (scene part `id`) when its
    /// material has a `DX9S` technique; [`Dx9sMapper::finish_props`] hands
    /// them to the part.
    pub fn apply_prop(
        &mut self,
        id: PartId,
        props: &MapProps,
        index: usize,
        uploaded: &BTreeMap<u32, AtlasId>,
    ) {
        let Some(technique) = props.part_dx9s(index) else {
            return;
        };
        // A texture-animated part is translated too: `UvScroll` feeds its
        // grTexTrans every frame.
        let Some((desc, ..)) = props.part(index) else {
            return;
        };
        // Its instance's record bit 3: no directional light, on this path as
        // on the stage path (`stage_map`, `Scene::set_no_directional_light`).
        let light = PartLight::prop(self.directional, props.part_no_directional(index));
        // The material's named constants as the prop's model writes them
        // (the instance model's shader-constant animation): its track at the
        // instance's first frame, zero for a record with no track. A name
        // the material has no record for stays refused.
        // Else the device's value (`BloomAmount`).
        let bloom_amount = self.bloom_amount;
        let constant = |name: &str| {
            prop_constant(technique, technique.anims.as_ref(), name)
                .or_else(|| bloom_amount.filter(|_| name == DEVICE_BLOOM_AMOUNT))
        };
        let cubes = self.prop_cubes.clone();
        if let Some(materials) = self.translate(
            (technique, vertex_shape!(desc), light),
            props.part_lightmap(index),
            (uploaded, (!cubes.is_empty()).then_some(&cubes)),
            &constant,
            None,
        ) {
            self.pending.push((id, index, materials));
        }
    }

    /// Hands every [`Dx9sMapper::apply_prop`] part its passes. A window's
    /// load waits for no pipeline: a part whose own are not built stays
    /// hidden until workers have built them (`Scene::set_dx9s`). A one-frame
    /// shot has them built side by side first (`Scene::warm_dx9s`). Before
    /// anything copies a template part's draw state.
    pub fn finish_props(
        &mut self,
        scene: &mut Scene,
        props: &MapProps,
        uploaded: &BTreeMap<u32, AtlasId>,
    ) {
        let pending = std::mem::take(&mut self.pending);
        let asks: Vec<(PartId, &[Dx9sMaterial])> = pending
            .iter()
            .map(|(id, _, materials)| (*id, materials.as_slice()))
            .collect();
        // A failed build is left unbuilt: `set_dx9s` below builds it again
        // and the refusal is tallied there.
        let began = std::time::Instant::now();
        let warmed = if scene.builds_dx9s_aside() {
            None
        } else {
            Some(scene.warm_dx9s(&asks))
        };
        let (warm, parts) = (began.elapsed(), asks.len());
        for (id, index, materials) in pending {
            let Some(technique) = props.part_dx9s(index) else {
                continue;
            };
            let lightmap = props.part_lightmap(index);
            let drawn = self.set(scene, (id, materials), (technique, lightmap), uploaded);
            if drawn
                && technique.passes.iter().any(|pass| pass.vertex.is_some())
                && let Some(origin) = props.part_origin(index)
            {
                let (count, kinds) = self.authored.entry(origin.model_id).or_default();
                *count = count.saturating_add(1);
                if kinds.is_empty() {
                    kinds.extend(
                        technique
                            .passes
                            .iter()
                            .filter(|pass| pass.vertex.is_some())
                            .map(|pass| authored_kind(technique.post_surface, pass.state.blend)),
                    );
                }
            }
            // A refraction part loads hidden (`map_view::upload`); drawn by
            // its translated passes over the scene copy, it shows.
            if drawn && technique.post_surface && self.scene_copy.is_some() {
                let _live = scene.set_hidden(id, false);
            }
        }
        match warmed {
            _ if parts == 0 => {}
            None => eden_base::report(&format_args!(
                "dx9s props: {parts} parts, {} of them wait for pipelines built beside the \
                 frames; sets {} ms",
                scene.dx9s_waiting(),
                began.elapsed().as_millis(),
            )),
            Some(Ok(done)) => eden_base::report(&format_args!(
                "dx9s props: {parts} parts, {} programs: {} pipelines asked, {} built in {} ms; \
                 translation {} ms, sets {} ms",
                if done.lit { "lit" } else { "plain" },
                done.asked,
                done.built,
                done.building.as_millis(),
                warm.saturating_sub(done.building).as_millis(),
                began.elapsed().saturating_sub(warm).as_millis(),
            )),
            Some(Err(error)) => {
                eden_base::report(&format_args!("dx9s: pipeline warm-up failed: {error}"));
            }
        }
    }

    /// Hands foliage part `index` (scene part `id`, the template its other
    /// placements copy: call it before they load) its translated passes when
    /// its material has a `DX9S` technique. A scattered plant is drawn by the
    /// same material as a placed prop, so it is lit and constant-fed as
    /// [`Dx9sMapper::apply_prop`] does, with no instance lightmap. Set at once
    /// rather than pending: the placements copy it.
    ///
    /// **The mip-0 grass is never routed**: the game sways it with its own
    /// shader, not the model file's material, so a grass model's `DX9S`
    /// technique draws nothing. The stage path's sway (`mesh.vert`) and keep
    /// fade draw it.
    pub fn apply_foliage(
        &mut self,
        scene: &mut Scene,
        id: PartId,
        (foliage, index, sunless): (
            &eden_client::map_content::foliage::draw::MapFoliage,
            usize,
            bool,
        ),
        uploaded: &BTreeMap<u32, AtlasId>,
    ) {
        if foliage.part_is_grass(index) {
            return;
        }
        let (Some(technique), Some((desc, ..))) = (foliage.part_dx9s(index), foliage.part(index))
        else {
            return;
        };
        // A plant in full terrain shadow (`sunless`).
        self.apply_unplaced(
            scene,
            id,
            (technique, vertex_shape!(desc), sunless),
            uploaded,
        );
    }

    /// Hands pregame scene part `index` (scene part `id`) its translated
    /// passes when its material has a `DX9S` technique. A pregame model is
    /// drawn by its own material, animated every frame, so it is
    /// lit and constant-fed as a scattered plant is
    /// ([`Dx9sMapper::apply_foliage`]): the rig's lights, no instance lightmap.
    pub fn apply_scene_part(
        &mut self,
        scene: &mut Scene,
        id: PartId,
        (geometry, index): (&eden_client::SceneGeometry, usize),
        uploaded: &BTreeMap<u32, AtlasId>,
    ) {
        let (Some(technique), Some((desc, ..))) = (geometry.part_dx9s(index), geometry.part(index))
        else {
            return;
        };
        self.apply_unplaced(scene, id, (technique, vertex_shape!(desc), false), uploaded);
    }

    /// A model part with no instance record (a scattered plant, a pregame
    /// scene part): `technique` translated under the rig's lights
    /// ([`PartLight::plant`]) and set at once. Its constants are its model's at the first
    /// frame, else the device's (`BloomAmount`).
    fn apply_unplaced(
        &mut self,
        scene: &mut Scene,
        id: PartId,
        (technique, shape, sunless): (&Dx9sTechnique, VertexShape, bool),
        uploaded: &BTreeMap<u32, AtlasId>,
    ) {
        // Else the device's value (`BloomAmount`).
        let bloom_amount = self.bloom_amount;
        let constant = |name: &str| {
            prop_constant(technique, technique.anims.as_ref(), name)
                .or_else(|| bloom_amount.filter(|_| name == DEVICE_BLOOM_AMOUNT))
        };
        if let Some(materials) = self.translate(
            (
                technique,
                shape,
                PartLight::plant(self.directional, sunless),
            ),
            None,
            (uploaded, None),
            &constant,
            None,
        ) {
            let _drawn = self.set(scene, (id, materials), (technique, None), uploaded);
        }
    }

    /// Hands agent model part `index` (scene part `id`, the template its
    /// instances copy) its translated passes when its material has a `DX9S`
    /// technique: every pass runs on skinned agents. The palette that
    /// poses it rides the scene part (`Scene::set_posed`). Its material
    /// constants are the model's at the global model clock `global_ticks`
    /// and the agent's sequence time `tick` (`AgentModel::part_constant`).
    ///
    /// `textures.2` is the agent's composite atlas by blit slot: a layer
    /// naming a filled slot samples it in place of its file
    /// ([`Dx9sTechnique::blits`]), so a composited player part runs its
    /// program on the dyed atlas.
    ///
    /// Whether the part draws them now.
    pub fn apply_agent(
        &mut self,
        scene: &mut Scene,
        id: PartId,
        (model, index): (&eden_client::agent_model::AgentModel, usize),
        textures: AgentTextures<'_>,
        (global_ticks, tick): (u64, i32),
    ) -> bool {
        let Some(technique) = model.part_dx9s(index) else {
            return false;
        };
        self.apply_agent_technique(scene, id, (model, index, technique), textures, &|name| {
            model.part_constant(index, name, global_ticks, tick)
        })
    }

    /// [`Dx9sMapper::apply_agent`] with `technique` in place of the part's
    /// own (a model effect's replacement) and its constants from
    /// `constant`.
    pub fn apply_agent_technique(
        &mut self,
        scene: &mut Scene,
        id: PartId,
        (model, index, technique): (&eden_client::agent_model::AgentModel, usize, &Dx9sTechnique),
        (uploaded, cubes, blit): AgentTextures<'_>,
        constant: &dyn Fn(&str) -> Option<[f32; 4]>,
    ) -> bool {
        self.apply_model_part(
            scene,
            id,
            (model, index, technique),
            CHARACTER_LIGHT,
            (uploaded, cubes, Some(blit)),
            constant,
        )
    }

    /// The pipelines [`Dx9sMapper::apply_agent_technique`]
    /// would need for `technique` on part `id`, started on workers
    /// (`Scene::build_dx9s_later`); the part keeps what it draws. A
    /// technique that does not translate starts none.
    pub fn warm_agent_technique(
        &mut self,
        scene: &Scene,
        id: PartId,
        (model, index, technique): (&eden_client::agent_model::AgentModel, usize, &Dx9sTechnique),
        (uploaded, cubes, blit): AgentTextures<'_>,
        constant: &dyn Fn(&str) -> Option<[f32; 4]>,
    ) {
        let Some((desc, ..)) = model.part(index) else {
            return;
        };
        let Some(materials) = self.translate(
            (technique, vertex_shape!(desc), CHARACTER_LIGHT),
            None,
            (uploaded, Some(cubes)),
            constant,
            Some(blit),
        ) else {
            return;
        };
        if let Err(error) = scene.build_dx9s_later(id, &materials) {
            tracing::warn!(%error, "dx9s: an effect's pipeline was not started");
        }
    }

    /// Hands a map prop's cloth piece (part `index` of its effect model,
    /// scene part `id`, the template its instances copy) its translated
    /// passes when its material has a `DX9S` technique. The client draws a
    /// cloth piece with its material like any other part, so it is lit and
    /// coloured as [`Dx9sMapper::apply_prop`] lights the prop that carries it:
    /// the prop rig, `grModelColor` opaque white. Its constants are the model's
    /// at load (`AgentModel::part_constant`).
    pub fn apply_prop_cloth(
        &mut self,
        scene: &mut Scene,
        id: PartId,
        (model, index): (&eden_client::agent_model::AgentModel, usize),
        (uploaded, cubes): (&BTreeMap<u32, AtlasId>, &BTreeMap<u32, CubeId>),
    ) {
        let Some(technique) = model.part_dx9s(index) else {
            return;
        };
        let constant = |name: &str| {
            model.part_constant(index, name, 0, eden_client::part_stages::NO_SEQUENCE_TICK)
        };
        self.apply_model_part(
            scene,
            id,
            (model, index, technique),
            PartLight {
                directional: self.directional,
                model_colour: MODEL_COLOUR_WHITE,
                no_diffuse: false,
                wrap: false,
            },
            (uploaded, cubes, None),
            &constant,
        );
    }

    /// An effect or agent model part's `technique` translated under `light`
    /// and set on scene part `id`. `blit`: the agent's composite atlas by
    /// blit slot ([`AgentTextures`]); `None` for a prop's cloth.
    fn apply_model_part(
        &mut self,
        scene: &mut Scene,
        id: PartId,
        (model, index, technique): (&eden_client::agent_model::AgentModel, usize, &Dx9sTechnique),
        light: PartLight,
        (uploaded, cubes, blit): ModelTextures<'_>,
        constant: &dyn Fn(&str) -> Option<[f32; 4]>,
    ) -> bool {
        // A texture-animated agent part is translated too: the agent view
        // feeds its grTexTrans every frame (`Scene::set_dx9s_tex_trans`).
        let Some((desc, ..)) = model.part(index) else {
            return false;
        };
        self.apply_shaped_part(
            scene,
            id,
            (technique, vertex_shape!(desc), light),
            (uploaded, cubes, blit),
            constant,
        )
    }

    /// [`Dx9sMapper::apply_model_part`] for a part whose vertex shape is
    /// known: `technique` translated under `light` and set on `id`.
    fn apply_shaped_part(
        &mut self,
        scene: &mut Scene,
        id: PartId,
        (technique, shape, light): (&Dx9sTechnique, VertexShape, PartLight),
        (uploaded, cubes, blit): ModelTextures<'_>,
        constant: &dyn Fn(&str) -> Option<[f32; 4]>,
    ) -> bool {
        self.translate(
            (technique, shape, light),
            None,
            (uploaded, Some(cubes)),
            constant,
            blit,
        )
        .is_some_and(|materials| self.set(scene, (id, materials), (technique, None), uploaded))
    }

    /// A pregame character's part `index` (scene part
    /// `id`: the select-ring character, the creation doll, a card
    /// thumbnail) gets its material's translated `DX9S` technique as
    /// [`Dx9sMapper::apply_agent`] gives a world agent's part: the same
    /// character lights and `grModelColor`, its layers' composite blit slots
    /// sampling the character's atlas, so the pass's blend and alpha test are
    /// the game's (a cut-out keeps its holes; a fur trim or a cape is not
    /// drawn as a glossy sheet). Its constants are its material's own tracks
    /// at load (a `CharacterGeometry` carries no skeleton constant tracks,
    /// which `AgentModel::part_constant` reads).
    pub fn apply_character(
        &mut self,
        scene: &mut Scene,
        id: PartId,
        (geometry, index): (&eden_client::CharacterGeometry, usize),
        (uploaded, cubes, blit): AgentTextures<'_>,
    ) {
        let (Some(technique), Some((desc, ..))) = (geometry.part_dx9s(index), geometry.part(index))
        else {
            return;
        };
        let constant = |name: &str| prop_constant(technique, technique.anims.as_ref(), name);
        self.apply_shaped_part(
            scene,
            id,
            (technique, vertex_shape!(desc), CHARACTER_LIGHT),
            (uploaded, cubes, Some(blit)),
            &constant,
        );
    }

    /// One part's technique translated, lit by `directional` directionals.
    /// `None` (tallied) when a pass refuses. `blit`: an agent's composite
    /// atlas by blit slot ([`AgentTextures`]); `None` for a prop.
    fn translate(
        &mut self,
        (technique, shape, light): (&Dx9sTechnique, VertexShape, PartLight),
        lightmap: Option<u32>,
        (uploaded, cubes): (&BTreeMap<u32, AtlasId>, Option<&BTreeMap<u32, CubeId>>),
        constant: &dyn Fn(&str) -> Option<[f32; 4]>,
        blit: Option<&dyn Fn(u8) -> Option<AtlasId>>,
    ) -> Option<Vec<Dx9sMaterial>> {
        // A layer naming a filled composite slot samples the atlas.
        let atlas_of = |slot: u32| {
            let blit_slot = technique
                .blits
                .get(usize::try_from(slot).ok()?)
                .copied()
                .flatten()?;
            blit?(blit_slot)
        };
        // A cube slot's uploaded cube by the layer's file (none: the
        // failed-load placeholder).
        let cube_of = |slot: u32| {
            let at = usize::try_from(slot).ok()?;
            // A layer naming blit slot 4 reads the
            // player's environment cube, which is always filled: the
            // map's cube 1 where the scene holds one, else 296939.
            if technique.env_cubes.get(at).copied().unwrap_or(false) {
                use eden_client::dx9s_material::{
                    ENVIRONMENT_CUBE_FALLBACK, ENVIRONMENT_CUBE_SLOT,
                };
                let cubes = cubes?;
                return cubes
                    .get(&ENVIRONMENT_CUBE_SLOT)
                    .or_else(|| cubes.get(&ENVIRONMENT_CUBE_FALLBACK))
                    .copied();
            }
            let file = technique.textures.get(at).copied().flatten()?;
            cubes?.get(&file).copied()
        };
        let is_post = |slot: u32| {
            usize::try_from(slot)
                .ok()
                .and_then(|at| technique.posts.get(at).copied())
                .unwrap_or(false)
        };
        let scene_copy = self.scene_copy;
        let texture = |slot: u32| {
            let plate = usize::try_from(slot)
                .ok()
                .and_then(|at| technique.plates.get(at).copied())
                .unwrap_or(false);
            // Blit slot 5: the scene copy (the post surface).
            let atlas = if is_post(slot) {
                scene_copy
            } else if let Some(atlas) = atlas_of(slot) {
                return (Some(atlas), false);
            } else {
                texture_of(technique, lightmap, uploaded, slot)
            };
            (atlas, plate)
        };
        let facts = DrawFacts {
            vertex: VertexInputs {
                uv_sets: shape.uv_sets,
                has_normal: shape.has_normal,
                has_frame: shape.has_frame,
                directional: light.directional,
                tex_trans: [TEX_TRANS_IDENTITY; 8],
            },
            engine: light.engine(self.light_dir_diffuse0),
            // The scene part's own cull and depth rule replace these
            // (`Scene::set_dx9s`): one source for both paths.
            cull: Cull::None,
            depth: DepthRule::OPAQUE,
            material_flags: technique.material_flags
                | load_flags(light.wrap, takes_half_light(technique, self.halved)),
            // Not a character's: what an unlit part of one stands for is not
            // known.
            still: !light.wrap
                && technique
                    .stage_channels
                    .iter()
                    .flatten()
                    .all(Option::is_none),
            texture: &texture,
            cube: cubes.map(|_| -> &dyn Fn(u32) -> Option<CubeId> { &cube_of }),
            constant,
        };
        let materials = technique
            .passes
            .iter()
            .map(|pass| super::material(pass, Dialect::D3d9, &facts))
            .collect::<Result<Vec<_>, _>>();
        match materials {
            Ok(mut materials) => {
                // A pass sampling the scene copy draws after the composite.
                for (material, pass) in materials.iter_mut().zip(technique.passes.iter()) {
                    material.post = pass.state.samplers.iter().any(|s| is_post(s.slot));
                }
                Some(materials)
            }
            Err(refusal) => {
                self.refuse(refusal_name(&refusal));
                None
            }
        }
    }

    /// `materials` onto scene part `id`, tallied (`technique`, `lightmap` and
    /// `uploaded`: [`Dx9sMapper::translate`]'s, to name a sampler refusal).
    fn set(
        &mut self,
        scene: &mut Scene,
        (id, materials): (PartId, Vec<Dx9sMaterial>),
        (technique, lightmap): (&Dx9sTechnique, Option<u32>),
        uploaded: &BTreeMap<u32, AtlasId>,
    ) -> bool {
        match scene.set_dx9s(id, materials) {
            Ok(true) => {
                self.drawn = self.drawn.saturating_add(1);
                return true;
            }
            Ok(false) => self.refuse("no part"),
            Err(DrawError::Sampler(_)) => {
                self.refuse(sampler_gap(technique, lightmap, uploaded));
            }
            Err(DrawError::SamplerKind(_)) => self.refuse("cube / volume sampler"),
            Err(_) => self.refuse("prepare"),
        }
        false
    }

    fn refuse(&mut self, why: &'static str) {
        let count = self.refused.entry(why).or_insert(0);
        *count = count.saturating_add(1);
    }

    /// The load's one report line.
    pub fn line(&self, on: bool) -> String {
        self.line_of("prop parts", on)
    }

    /// The prop parts an authored vertex program keeps
    /// dry in weather (`Scene::weathered` leaves such a pass plain), by model.
    pub fn authored_line(&self) -> String {
        let parts: usize = self.authored.values().map(|(n, _)| n).sum();
        let models: Vec<String> = self
            .authored
            .iter()
            .map(|(model, (n, kinds))| format!("{model} x{n} ({})", kinds.join(" ")))
            .collect();
        format!(
            "dx9s: {parts} prop parts of {} models draw an authored vertex program (no weather \
             surface): [{}]",
            self.authored.len(),
            models.join(", ")
        )
    }

    /// The report line, naming what the parts are.
    pub fn line_of(&self, what: &str, on: bool) -> String {
        let refused: Vec<String> = self
            .refused
            .iter()
            .map(|(why, n)| format!("{why} {n}"))
            .collect();
        format!(
            "dx9s: {} {what} draw their translated DX9S technique ({}); stage path kept: {}",
            self.drawn,
            if on { "on" } else { "off" },
            if refused.is_empty() {
                "none".to_owned()
            } else {
                refused.join(", ")
            }
        )
    }
}

/// What an authored vertex program's pass draws, for the
/// census line: `post` a refraction over the scene copy, `opaque` no blend,
/// `over` `SRCALPHA` x `INVSRCALPHA` (D3D9 blend 5, 6), else `blend`.
fn authored_kind(post_surface: bool, blend: Option<(u32, u32)>) -> &'static str {
    match (post_surface, blend) {
        (true, _) => "post",
        (false, None) => "opaque",
        (false, Some((5, 6))) => "over",
        (false, Some(_)) => "blend",
    }
}

/// Sampler record `slot`'s atlas: the material's layer texture, or the
/// instance's lightmap for the plate layer.
fn texture_of(
    technique: &Dx9sTechnique,
    lightmap: Option<u32>,
    uploaded: &BTreeMap<u32, AtlasId>,
    slot: u32,
) -> Option<AtlasId> {
    uploaded.get(&file_of(technique, lightmap, slot)?).copied()
}

/// The archive file a material texture slot samples: the instance's
/// lightmap on a plate slot, else the material's layer.
fn file_of(technique: &Dx9sTechnique, lightmap: Option<u32>, slot: u32) -> Option<u32> {
    let at = usize::try_from(slot).ok()?;
    let plate = technique.plates.get(at).copied().unwrap_or(false);
    match lightmap {
        Some(file) if plate => Some(file),
        _ => technique.textures.get(at).copied().flatten(),
    }
}

/// Why some sampler of `technique` found no atlas: its slot past the
/// material's layers, a layer without a texture, or a file not uploaded.
fn sampler_gap(
    technique: &Dx9sTechnique,
    lightmap: Option<u32>,
    uploaded: &BTreeMap<u32, AtlasId>,
) -> &'static str {
    let slots = technique
        .passes
        .iter()
        .flat_map(|pass| pass.state.samplers.iter().map(|sampler| sampler.slot));
    for slot in slots {
        let Ok(at) = usize::try_from(slot) else {
            continue;
        };
        if at >= technique.textures.len() {
            return "sampler slot past the material's layers";
        }
        if texture_of(technique, lightmap, uploaded, slot).is_none() {
            return if technique.textures.get(at).copied().flatten().is_none() {
                "sampler layer without a texture"
            } else {
                "sampler texture not uploaded"
            };
        }
    }
    "sampler without state"
}

/// The device constant the post-process combine writes.
const DEVICE_BLOOM_AMOUNT: &str = "BloomAmount";

/// A prop material's named constant `name`: its record's track at the
/// instance's first frame (global clock 0, the seed sequence's start), zero
/// for a record whose track does not link; `None` with no record.
fn prop_constant(
    technique: &Dx9sTechnique,
    anims: Option<&eden_client::part_stages::UvAnims>,
    name: &str,
) -> Option<[f32; 4]> {
    let record = technique.constants.iter().find(|c| c.name == name)?;
    let value = anims.and_then(|anims| {
        let at = anims.constants.link(record.flags, record.track_id)?;
        let tick = anims.seed.map_or(0, |seed| seed.tick());
        anims.constants.value(record.flags, at, 0, tick)
    });
    Some(value.unwrap_or([0.0; 4]))
}

const fn refusal_name(refusal: &MaterialRefusal) -> &'static str {
    match refusal {
        MaterialRefusal::Translate(_) => "translate",
        MaterialRefusal::State(_) => "pass state",
        MaterialRefusal::Vertex(VertexMapRefusal::AuthoredProgram) => "authored vertex program",
        MaterialRefusal::Vertex(VertexMapRefusal::Authored(_)) => "authored vertex program refused",
        MaterialRefusal::Vertex(VertexMapRefusal::Generated(_)) => "vertex keys",
        MaterialRefusal::Constant(_) => "named constant",
        MaterialRefusal::MaterialFlags(_) => "material flags",
        MaterialRefusal::Cube => "cube / volume sampler",
    }
}

#[cfg(test)]
mod tests {
    use super::{CHARACTER_LIGHT, MODEL_COLOUR_WHITE, PartLight, load_flags, takes_half_light};

    /// **A character's `DX9S` material takes the wrap flag and a prop's does
    /// not; a map that halves its shader light halves both**, and the flags
    /// reach the pass's lighting request as its draw builds it
    /// (`draw_request`: wrap bit 8, halve bit `0x10`). Fails if either flag is
    /// lost, given to the wrong one, or added on a map that does not halve.
    #[test]
    fn a_character_wraps_and_a_map_halves_every_shader_material() {
        use eden_render::dx9s::vertex::{LIGHT_HALVE, LIGHT_OD0, LIGHT_WRAP};
        let prop = PartLight::prop(2, false);
        assert!(CHARACTER_LIGHT.wrap && !prop.wrap);
        let request = |light: PartLight, halved: bool| {
            super::super::draw_request(LIGHT_OD0, load_flags(light.wrap, halved)).expect("valid")
        };
        assert_eq!(request(prop, false), LIGHT_OD0);
        assert_eq!(request(CHARACTER_LIGHT, false), LIGHT_OD0 | LIGHT_WRAP);
        assert_eq!(request(prop, true), LIGHT_OD0 | LIGHT_HALVE);
        assert_eq!(
            request(CHARACTER_LIGHT, true),
            LIGHT_OD0 | LIGHT_WRAP | LIGHT_HALVE
        );
    }

    /// **A map that halves the light halves it for a shader file's program
    /// only.** A gloss program takes it whole: a cape there was half as bright
    /// as the armour beside it.
    #[test]
    fn a_gloss_program_takes_the_light_whole() {
        let technique = |amat_file| eden_client::dx9s_material::Dx9sTechnique {
            passes: std::sync::Arc::new([]),
            textures: Vec::new(),
            plates: Vec::new(),
            post_surface: false,
            posts: Vec::new(),
            blits: Vec::new(),
            env_cubes: Vec::new(),
            material_flags: 0,
            stage_channels: Vec::new(),
            constants: Vec::new(),
            amat_file,
            anims: None,
            uv_table: Vec::new(),
        };
        assert!(takes_half_light(&technique(Some(7)), true));
        assert!(!takes_half_light(&technique(None), true));
        assert!(!takes_half_light(&technique(Some(7)), false));
    }

    /// The sun the map rig hands every lit prop: non-zero in every lane so a
    /// copy that leaks through is visible.
    const SUN: [f32; 4] = [0.8, 0.7, 0.6, 0.0];

    /// **A prop whose instance takes no directional light draws its
    /// translated passes with no directional light and a zero
    /// `grLightDirDiffuse0`**; every
    /// other prop keeps the rig's lights and sun. Fixture: model 390899's own
    /// constant table (`grLightDirDiffuse0` at `c0`, word `0x1_0000`; map
    /// 389553 instance 446) under a two-directional rig. Fails on
    /// `PartLight::prop` ignoring its flag (the disc lit by the full sun: an
    /// unlit golden disc), or `PartLight::engine` passing the sun through to a
    /// part with no directional.
    #[test]
    fn a_prop_with_no_directional_light_gets_no_sun_in_its_translated_passes() {
        let table = [("grLightDirDiffuse0".to_owned(), 0x0001_0000)];
        let fill = |light: PartLight| {
            super::super::constants(&table, &light.engine(SUN), &|_| None).expect("fills")[0]
        };

        let shaded = PartLight::prop(2, true);
        assert_eq!(shaded.directional, 0, "no directional slot is taken");
        assert_eq!(fill(shaded), [0.0; 4], "c0 is a zero vector");
        assert_eq!(shaded.engine(SUN).model_colour, MODEL_COLOUR_WHITE);

        let lit = PartLight::prop(2, false);
        assert_eq!(
            lit.directional, 2,
            "an ordinary prop keeps the rig's lights"
        );
        assert_eq!(fill(lit), SUN, "and the sun in c0");
    }
}
