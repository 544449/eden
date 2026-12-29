//! Maps a map part's stage programs (`eden_client::part_stages`) onto
//! `eden_render::StageMaterial` and its
//! later passes onto `eden_render::LaterPass`.
//!
//! A part whose program either side refuses keeps the layer-0 draw, and the
//! refusal is counted by reason ([`StageTally`]); nothing partial is drawn.
//!
//! A slot whose layer names no texture samples a 1x1 white atlas: the
//! client's white texture.

use std::collections::BTreeMap;

use eden_client::part_stages::{
    PartArg, PartArgRef, PartChannel, PartStages, PartStagesRefusal, PartTexCoord,
};
use eden_render::{
    AtlasId, Blend, BlendFactor, DepthFunc, LaterPass, MAX_TSS_STAGES, StageAxes, StageDesc,
    StageMaterial, StageProgram, StageRefusal, StageTexCoord, TssArg, TssArgRef, TssChannel, TssOp,
};

mod painted;

pub use painted::PropLights;

/// A composite blit slot's texture, when the model has a composite.
type CompositeSlot<'f> = &'f dyn Fn(u8) -> Option<AtlasId>;

/// One mapped later pass and the program it came from (its UV channels,
/// for [`crate::uv_scroll::UvScroll`]).
pub type MappedLater<'a> = (LaterPass, &'a PartStages);

/// What the stage mapping did to one map's parts.
#[derive(Debug, Default)]
pub struct StageTally {
    /// Parts drawn with their stage program.
    pub staged: usize,
    /// Parts kept on the legacy draw, by reason.
    pub refused: BTreeMap<&'static str, usize>,
    /// Staged parts whose material has more passes than pass 0.
    pub multi_pass: usize,
    /// Later passes drawn.
    pub later_drawn: usize,
    /// Later passes not drawn, by reason (`DX9S program` = the client
    /// draws the material's program instead).
    pub later_refused: BTreeMap<&'static str, usize>,
    /// Drawn later passes compared `EQUAL` (the rest `LESSEQUAL`, material
    /// flag `0x40`).
    pub later_equal: usize,
    /// Drawn later passes the client depth-biases (`-p / 65535`) and Eden
    /// does not.
    pub later_unbiased: usize,
    /// Slots that sample the white texel (no texture named).
    pub white_slots: usize,
    /// Staged parts the mod2x rewrite halves TFACTOR on.
    pub tfactor_halved: usize,
    /// Staged parts with a generated texcoord.
    pub generated: usize,
    /// Staged parts reading a UV set above 0.
    pub uv_above_0: usize,
    /// Staged parts whose plate stages take their instance's own lightmap.
    pub lightmapped: usize,
    /// Map prop parts the client lights with no directional light (instance
    /// flag bit 3).
    pub no_directional: usize,
    /// Map prop parts whose directional light the client wraps.
    pub wrapped: usize,
    /// Map prop parts whose daylight is painted ([`paints_light`]).
    pub painted: usize,
    /// Parts of the sun's beams ([`PropLights`]).
    pub sunbeams: usize,
}

impl StageTally {
    fn refuse(&mut self, reason: &'static str) {
        let slot = self.refused.entry(reason).or_default();
        *slot = slot.saturating_add(1);
    }

    fn later_refuse(&mut self, reason: &'static str) {
        let slot = self.later_refused.entry(reason).or_default();
        *slot = slot.saturating_add(1);
    }

    /// One report line.
    pub fn line(&self, map: u32) -> String {
        let refused: usize = self.refused.values().sum();
        let histogram = |map: &BTreeMap<&'static str, usize>| {
            map.iter()
                .map(|(reason, n)| format!("{reason} {n}"))
                .collect::<Vec<_>>()
                .join(", ")
        };
        let later_refused: usize = self.later_refused.values().sum();
        format!(
            "map {map} stage programs: {} parts staged ({} multi-pass, {} \
             generated texcoord, {} UV set > 0, {} TFACTOR halved (mod2x), {} white slots, {} \
             instance lightmaps, {} with no directional light, {} wrapped, {} painted, \
             {} of sunbeams), \
             {refused} on the layer-0 \
             draw [{}]; later passes: {} drawn ({} EQUAL, {} the client depth-biases), \
             {later_refused} not drawn [{}]",
            self.staged,
            self.multi_pass,
            self.generated,
            self.uv_above_0,
            self.tfactor_halved,
            self.white_slots,
            self.lightmapped,
            self.no_directional,
            self.wrapped,
            self.painted,
            self.sunbeams,
            histogram(&self.refused),
            self.later_drawn,
            self.later_equal,
            self.later_unbiased,
            histogram(&self.later_refused),
        )
    }
}

/// The per-map mapper: the white atlas, the latch, and the tally.
pub struct StageMapper {
    mod2x: bool,
    white: Option<AtlasId>,
    pub tally: StageTally,
    /// The staged parts whose UVs scroll, for the per-frame clock.
    pub uv: crate::uv_scroll::UvScroll,
}

impl StageMapper {
    /// A mapper for one map; `mod2x` is the map's latch.
    pub fn new(scene: &mut eden_render::Scene, mod2x: bool) -> Self {
        let white = scene.upload_atlas(1, 1, &[255, 255, 255, 255]).ok();
        Self {
            mod2x,
            white,
            tally: StageTally::default(),
            uv: crate::uv_scroll::UvScroll::default(),
        }
    }

    /// The latch this mapper picks programs by.
    pub const fn mod2x(&self) -> bool {
        self.mod2x
    }

    /// `stages` as a particle batch's material (`scene::particles`); `None`
    /// when the program is refused.
    pub fn sprite_material(
        &self,
        stages: Result<&PartStages, PartStagesRefusal>,
        uploaded: &BTreeMap<u32, AtlasId>,
    ) -> Option<StageMaterial> {
        material(stages.ok()?, uploaded, self.white, None)
            .ok()
            .map(|(material, _)| material)
    }

    /// One later pass (a blob part's hover glow,
    /// `eden_client::part_stages::MaterialStages::layered_ps_glow`) as the
    /// renderer's, its slots from `uploaded` and, on a composited part,
    /// `composite`'s atlases; `None` when it will not map. On a part that is
    /// `see_through` it lights only what the part covers ([`within_cover`]).
    pub fn glow_pass(
        &self,
        (pass, see_through): (&eden_client::part_stages::LaterPass, bool),
        uploaded: &BTreeMap<u32, AtlasId>,
        composite: Option<&dyn Fn(u8) -> Option<AtlasId>>,
    ) -> Option<LaterPass> {
        let (mut material, _) = material(&pass.program, uploaded, self.white, None).ok()?;
        if let Some(composite) = composite {
            composite_slots(&pass.program, &mut material, composite);
        }
        let mut later = later_pass(pass, &material);
        if see_through {
            within_cover(&mut later);
        }
        Some(later)
    }

    /// Sets `id`'s program from `stages`, or leaves the legacy draw and
    /// counts why.
    pub fn apply(
        &mut self,
        scene: &mut eden_render::Scene,
        id: eden_render::PartId,
        stages: Option<Result<&PartStages, PartStagesRefusal>>,
        uploaded: &BTreeMap<u32, AtlasId>,
    ) {
        let _staged = self.apply_lit(scene, id, stages, uploaded, None, None);
    }

    /// [`StageMapper::apply`] for a composited part (a player's): a stage
    /// whose layer names composite blit slot `b` samples `composite(b)`, the
    /// slot's atlas, instead of the table's texture — the client binds the
    /// blit array's texture there (the composite draws through the material's
    /// layers).
    pub fn apply_composited(
        &mut self,
        scene: &mut eden_render::Scene,
        id: eden_render::PartId,
        stages: Option<Result<&PartStages, PartStagesRefusal>>,
        uploaded: &BTreeMap<u32, AtlasId>,
        composite: &dyn Fn(u8) -> Option<AtlasId>,
    ) {
        let _staged = self.apply_lit(scene, id, stages, uploaded, None, Some(composite));
    }

    /// [`StageMapper::apply_lit`] for map prop part `index`, with its
    /// instance's baked lightmap (`MapProps::part_lightmap`). `lights`: those
    /// of `props`.
    pub fn apply_prop(
        &mut self,
        scene: &mut eden_render::Scene,
        id: eden_render::PartId,
        (props, lights): (&eden_client::map_content::geometry::MapProps, &PropLights),
        index: usize,
        uploaded: &BTreeMap<u32, AtlasId>,
    ) {
        let stages = props.part_stages(index, self.mod2x);
        // Its instance's flag bit 3: the client lights it with no directional
        // light (`PROP_NO_DIRECTIONAL_FLAG`).
        let no_directional = props.part_no_directional(index);
        let program = self.apply_lit(
            scene,
            id,
            stages,
            uploaded,
            props.part_lightmap(index),
            None,
        );
        // A scrolling translated part's passes read the channels too.
        if let Some(technique) = props.part_dx9s(index) {
            self.follow_dx9s(id, program.as_ref(), technique);
        }
        if no_directional && scene.set_no_directional_light(id, true) {
            self.tally.no_directional = self.tally.no_directional.saturating_add(1);
        }
        // OURS: no light reaches it, so Day and Night scales its colour; a
        // sunbeam's is the daylight itself.
        if let (Some((blend, test)), Some((stages, material)), Some(origin)) = (
            scene.part_blend_and_test(id),
            &program,
            props.part_origin(index),
        ) && !material.program.reads_light()
        {
            let beam = lights.is_sunbeam(origin.instance);
            let painted = paints_light(blend, stages, &material.program)
                && !lights.shines(origin.instance, test.is_some());
            if (beam || painted) && scene.set_painted_light(id, true) {
                let tally = if beam {
                    &mut self.tally.sunbeams
                } else {
                    &mut self.tally.painted
                };
                *tally = tally.saturating_add(1);
            }
        }
        // The client's per-draw wrapped-Lambert verdict selects its
        // wrapping prop VS.
        if !no_directional && props.part_wrap_lambert(index) && scene.set_wrap_light(id, true) {
            self.tally.wrapped = self.tally.wrapped.saturating_add(1);
        }
    }

    /// [`StageMapper::apply`] for a scattered foliage part whose material
    /// has the translated technique `dx9s`: its passes read their texture channels every frame as a map prop's do
    /// ([`StageMapper::follow_dx9s`]). The client animates a mip 1..4 plant
    /// as it does a placed prop, so its geometry animation writes the channels
    /// the program's stages read (map 331704's flame sheet, model 291117 geoset
    /// 2).
    pub fn apply_foliage(
        &mut self,
        scene: &mut eden_render::Scene,
        id: eden_render::PartId,
        stages: Option<Result<&PartStages, PartStagesRefusal>>,
        dx9s: Option<&eden_client::dx9s_material::Dx9sTechnique>,
        uploaded: &BTreeMap<u32, AtlasId>,
    ) {
        let program = self.apply_lit(scene, id, stages, uploaded, None, None);
        if let Some(technique) = dx9s {
            self.follow_dx9s(id, program.as_ref(), technique);
        }
    }

    /// Part `id`'s translated passes follow `technique`'s texture channels
    /// (`UvScroll::track_dx9s`): also when its stage program `program`
    /// reads none, which is the flame family's case (the scrolled du/dv
    /// stage exists only in the program), and when it has no stage program
    /// at all (a refraction plate: its passes are its only draw).
    fn follow_dx9s(
        &mut self,
        id: eden_render::PartId,
        program: Option<&(&PartStages, StageMaterial)>,
        technique: &eden_client::dx9s_material::Dx9sTechnique,
    ) {
        match program {
            Some((stages, material)) => self.uv.track_dx9s(id, material, stages, technique),
            None => self.uv.track_dx9s_alone(id, technique),
        }
    }

    /// [`StageMapper::apply`] for a map prop instance whose baked lightmap
    /// (`MapProps::part_lightmap`) is `lightmap`: its plate stages sample that
    /// file instead of the model's own. Returns the program and the material it
    /// staged, if it staged one.
    pub fn apply_lit<'a>(
        &mut self,
        scene: &mut eden_render::Scene,
        id: eden_render::PartId,
        stages: Option<Result<&'a PartStages, PartStagesRefusal>>,
        uploaded: &BTreeMap<u32, AtlasId>,
        lightmap: Option<u32>,
        composite: Option<CompositeSlot<'_>>,
    ) -> Option<(&'a PartStages, StageMaterial)> {
        let Some(stages) = stages else {
            self.tally.refuse("no part");
            return None;
        };
        let stages = match stages {
            Ok(stages) => stages,
            Err(refusal) => {
                self.tally.refuse(refusal.name());
                return None;
            }
        };
        match material(stages, uploaded, self.white, lightmap) {
            Ok((mut material, white)) => {
                if let Some(composite) = composite {
                    composite_slots(stages, &mut material, composite);
                }
                if lightmap.is_some() && stages.plate_mask() != 0 {
                    self.tally.lightmapped = self.tally.lightmapped.saturating_add(1);
                }
                let later = self.later_passes(stages, uploaded, lightmap);
                // Bound, so dropping the hand-over below leaves it unused and
                // `-D warnings` fails the build: no eden-cli test can load a
                // `Scene` part (no `MeshDesc` edge), so the compiler pins it.
                let passes: Vec<LaterPass> = later.iter().map(|(pass, _)| pass.clone()).collect();
                // Not `Scene::restage`: with no passes it keeps those of the
                // program before, a hit's flash on a blended part.
                let _live = scene.set_stages(id, Some(material));
                let _live = scene.set_later_passes(id, passes);
                self.uv.track(id, &material, stages, &later);
                self.tally.staged = self.tally.staged.saturating_add(1);
                self.tally.white_slots = self.tally.white_slots.saturating_add(white);
                self.tally.multi_pass = self
                    .tally
                    .multi_pass
                    .saturating_add(usize::from(stages.multi_pass));
                self.tally.tfactor_halved = self
                    .tally
                    .tfactor_halved
                    .saturating_add(usize::from(stages.tfactor_halved));
                let generated = stages
                    .stages
                    .iter()
                    .any(|s| s.slot.is_some() && matches!(s.tex_coord, PartTexCoord::Generated(_)));
                let uv = stages.stages.iter().any(|s| {
                    s.slot.is_some() && matches!(s.tex_coord, PartTexCoord::Uv(n) if n > 0)
                });
                self.tally.generated = self.tally.generated.saturating_add(usize::from(generated));
                self.tally.uv_above_0 = self.tally.uv_above_0.saturating_add(usize::from(uv));
                Some((stages, material))
            }
            Err(reason) => {
                self.tally.refuse(reason);
                None
            }
        }
    }

    /// `stages`' later passes as the renderer's ([`later_passes`]), under
    /// this map's switch, white texel and tally.
    fn later_passes<'a>(
        &mut self,
        stages: &'a PartStages,
        uploaded: &BTreeMap<u32, AtlasId>,
        lightmap: Option<u32>,
    ) -> Vec<MappedLater<'a>> {
        let slots = Slots {
            uploaded,
            white: self.white,
            lightmap,
        };
        later_passes(stages, &slots, &mut self.tally)
    }
}

/// OURS: whether the daylight of a part with this pass-0 `blend` is painted
/// into its textures (a tree's crown), as `dx9s_map::paints_light` says of a
/// translated pass: it covers what is behind it and no stage reads the light.
/// A blended part (a glow) or one whose textures or colour move (lava) is a
/// light itself and keeps its colour at night; a part with later passes may
/// take the light in one of them.
fn paints_light(blend: Option<Blend>, stages: &PartStages, program: &StageProgram) -> bool {
    let covers = blend.is_none_or(|b| b.src == BlendFactor::One && b.dst == BlendFactor::Zero);
    covers
        && stages.later.is_empty()
        && !stages.has_uv_animation()
        && stages.tfactor_track.is_none()
        && !program.reads_light()
}

/// The composite blit slots a player part's atlas fills (skin, armour,
/// emblem: `eden_assets::composite::is_composited`); 3 is the plate, 4 the
/// environment cube, 5 never written.
const COMPOSITED_BLITS: std::ops::RangeInclusive<u8> = 0..=2;

/// Puts `composite(b)`'s atlas in every slot a stage samples for its layer's
/// composite blit slot `b` ([`StageMapper::apply_composited`]).
fn composite_slots(
    stages: &PartStages,
    material: &mut StageMaterial,
    composite: &dyn Fn(u8) -> Option<AtlasId>,
) {
    for stage in &stages.stages {
        let (Some(slot), Some(blit)) = (stage.slot, stage.blit) else {
            continue;
        };
        if !COMPOSITED_BLITS.contains(&blit) {
            continue;
        }
        if let (Some(atlas), Some(target)) = (
            composite(blit),
            material.textures.get_mut(usize::from(slot)),
        ) {
            *target = Some(atlas);
        }
    }
}

/// Where a program's slot textures come from: the map's decoded atlases, the
/// white texel, and the instance's baked lightmap.
pub struct Slots<'a> {
    pub uploaded: &'a BTreeMap<u32, AtlasId>,
    pub white: Option<AtlasId>,
    pub lightmap: Option<u32>,
}

/// `stages`' later passes as the renderer's, each mapped as pass 0 is (its
/// own slots, the instance lightmap on its plate slots); a pass either side
/// refuses is not drawn and is counted by reason in `tally`.
fn later_passes<'a>(
    stages: &'a PartStages,
    slots: &Slots<'_>,
    tally: &mut StageTally,
) -> Vec<MappedLater<'a>> {
    let mut out = Vec::new();
    for pass in &stages.later {
        let pass = match pass {
            Ok(pass) => pass,
            Err(refusal) => {
                tally.later_refuse(refusal.name());
                continue;
            }
        };
        let (material, white) =
            match material(&pass.program, slots.uploaded, slots.white, slots.lightmap) {
                Ok(mapped) => mapped,
                Err(reason) => {
                    tally.later_refuse(reason);
                    continue;
                }
            };
        tally.later_drawn = tally.later_drawn.saturating_add(1);
        tally.white_slots = tally.white_slots.saturating_add(white);
        tally.later_equal = tally
            .later_equal
            .saturating_add(usize::from(pass.depth_equal));
        tally.later_unbiased = tally
            .later_unbiased
            .saturating_add(usize::from(pass.depth_bias));
        out.push((later_pass(pass, &material), &pass.program));
    }
    out
}

/// One later pass as the renderer draws it: `material` (its mapped
/// program), its final op's blend row and alpha test, and `EQUAL` or
/// `LESSEQUAL` (material flag `0x40`).
fn later_pass(pass: &eden_client::part_stages::LaterPass, material: &StageMaterial) -> LaterPass {
    let (blend, alpha_test) = pass.draw_state();
    LaterPass {
        stages: *material,
        blend: blend.and_then(|(src, dst)| eden_render::Blend::from_d3d(src, dst)),
        alpha_test: alpha_test.map(|(greater_equal, reference)| eden_render::AlphaTest {
            greater_equal,
            reference,
        }),
        depth_func: if pass.depth_equal {
            DepthFunc::Equal
        } else {
            DepthFunc::LessOrEqual
        },
        biased: pass.depth_bias,
    }
}

/// OURS: a doubling glow (`DESTCOLOR` / `SRCCOLOR`) weighted by the pass's own
/// alpha, how much of what is behind the part it covers. The client doubles
/// every texel the part drew, so what shows through a cape's torn edge lights
/// up as a bright rim. One more stage blends the colour, by that alpha, from
/// the grey that doubles to no change. `TFACTOR` holds that grey: a stage that
/// scales by it scales by white, so it is dropped there first.
fn within_cover(pass: &mut LaterPass) {
    /// Half of white: `2 * dst * HALF = dst`.
    const HALF: u8 = 128;
    let doubles = pass
        .blend
        .is_some_and(|b| b.src == BlendFactor::DestColour && b.dst == BlendFactor::SrcColour);
    if !doubles || pass.stages.tfactor != StageMaterial::WHITE {
        return;
    }
    let mut stages = pass.stages.program.stages().to_vec();
    for channel in stages
        .iter_mut()
        .flat_map(|s| [&mut s.colour, &mut s.alpha])
    {
        if channel.op == TssOp::Modulate && channel.arg2 == TssArgRef::plain(TssArg::TFactor) {
            channel.op = TssOp::SelectArg1;
        }
        if channel.reads(TssArg::TFactor) {
            return;
        }
    }
    stages.push(StageDesc {
        colour: TssChannel::new(TssOp::BlendCurrentAlpha, TssArg::Current, TssArg::TFactor),
        alpha: TssChannel::new(TssOp::SelectArg1, TssArg::Current, TssArg::Current),
        texture: None,
        tex_coord: StageTexCoord::Uv(0),
    });
    if let Ok(program) = pass.stages.program.with_stages(&stages) {
        pass.stages.program = program;
        pass.stages.tfactor = [HALF, HALF, HALF, u8::MAX];
    }
}

/// `stages` as the renderer's material, with how many slots sample white.
/// The plate stages are marked on the program (they follow the
/// shadow mode), and `lightmap`, the instance's baked lightmap when the map
/// names one and it decoded, replaces the model's texture in their slots.
///
/// # Errors
///
/// The refusal's name.
pub fn material(
    stages: &PartStages,
    uploaded: &BTreeMap<u32, AtlasId>,
    white: Option<AtlasId>,
    lightmap: Option<u32>,
) -> Result<(StageMaterial, usize), &'static str> {
    let mut descs = Vec::with_capacity(stages.stages.len());
    for stage in &stages.stages {
        descs.push(StageDesc {
            colour: channel(stage.colour)?,
            alpha: channel(stage.alpha)?,
            texture: stage.slot,
            tex_coord: match stage.tex_coord {
                PartTexCoord::Uv(n) => StageTexCoord::Uv(n),
                // A generated layer the client gives the
                // remap slot (past the model's channels) samples through it.
                PartTexCoord::Generated(-1) if remap_slot(stage, stages) => {
                    StageTexCoord::CameraPositionRemapped
                }
                PartTexCoord::Generated(-1) => StageTexCoord::CameraPosition,
                PartTexCoord::Generated(-2) if remap_slot(stage, stages) => {
                    StageTexCoord::CameraNormalRemapped
                }
                PartTexCoord::Generated(-2) => StageTexCoord::CameraNormal,
                PartTexCoord::Generated(-3) if !stage.matrix => StageTexCoord::CameraReflectionRaw,
                PartTexCoord::Generated(-3) => StageTexCoord::CameraReflection,
                PartTexCoord::Generated(_) => return Err("generated texcoord below -3"),
            },
        });
    }
    let program = StageProgram::new(&descs)
        .map_err(refusal_name)?
        .with_plate_stages(stages.plate_mask())
        .with_clamped_axes(clamped_axes(stages))
        .with_stage_tex_flags(&stage_sampler_flags(stages));
    let own = lightmap.filter(|id| uploaded.contains_key(id));
    let mut textures = [None; MAX_TSS_STAGES];
    let mut whites = 0_usize;
    for (slot, id) in textures.iter_mut().zip(slot_files(stages, own)) {
        *slot = Some(if let Some(id) = id {
            *uploaded.get(&id).ok_or("texture not decoded")?
        } else {
            whites = whites.saturating_add(1);
            white.ok_or("no white texel")?
        });
    }
    Ok((
        StageMaterial {
            program,
            textures,
            tfactor: tfactor(stages.tfactor_halved),
            uv_transforms: StageMaterial::NO_UV_TRANSFORMS,
        },
        whites,
    ))
}

/// `stage`'s texture matrix is the sphere-map remap slot
/// the client appends past the model's texture-animation channels for a layered
/// generated layer without TRANSFORM, not a channel's matrix.
fn remap_slot(stage: &eden_client::part_stages::PartStage, stages: &PartStages) -> bool {
    let channels = stages.uv_anims.as_ref().map_or(0, |uv| uv.anims.len());
    stage.matrix
        && stage
            .transform
            .is_none_or(|slot| usize::from(slot) >= channels)
}

/// `stages`' per-stage clamped axes (`PartStage::address`, texFlags `0x80` /
/// `0x100`) as the renderer's masks: bit `i` = stage `i`.
fn clamped_axes(stages: &PartStages) -> StageAxes {
    let mut axes = StageAxes::WRAP;
    for (stage, i) in stages.stages.iter().zip(0_u32..) {
        let bit = 1_u8.checked_shl(i).unwrap_or(0);
        if stage.address.clamp_u {
            axes.u |= bit;
        }
        if stage.address.clamp_v {
            axes.v |= bit;
        }
    }
    axes
}

/// `stages`' per-stage sampler texFlags
/// (`StageAddress::sampler_flags`), for the renderer's LOD bias.
fn stage_sampler_flags(stages: &PartStages) -> Vec<u32> {
    stages
        .stages
        .iter()
        .map(|stage| stage.address.sampler_flags)
        .collect()
}

/// `stages`' slots' clamped axes and one-level textures as a particle batch's
/// (`PartStages::slot_addresses`); a refused program wraps.
pub fn slot_clamp(
    stages: Result<&PartStages, PartStagesRefusal>,
) -> eden_render::scene::particles::SlotClamp {
    let mut clamp = eden_render::scene::particles::SlotClamp::WRAP;
    if let Ok(stages) = stages {
        for (k, address) in stages.slot_addresses().iter().enumerate() {
            let bit = u32::try_from(k)
                .ok()
                .and_then(|k| 1_u8.checked_shl(k))
                .unwrap_or(0);
            if address.clamp_u {
                clamp.u |= bit;
            }
            if address.clamp_v {
                clamp.v |= bit;
            }
            if address.one_level {
                clamp.one_level |= bit;
            }
        }
    }
    clamp
}

/// Each slot's `.dat` file: the part's own, except that the plate slots take
/// `lightmap` (the instance's baked lightmap, already known to be decoded)
/// when there is one.
fn slot_files(stages: &PartStages, lightmap: Option<u32>) -> Vec<Option<u32>> {
    stages
        .textures
        .iter()
        .enumerate()
        .map(|(index, id)| {
            let plate = stages.plate_slots().any(|p| usize::from(p) == index);
            if plate { lightmap.or(*id) } else { *id }
        })
        .collect()
}

/// `D3DRS_TEXTUREFACTOR` for a map prop: the sub-model colour, which the client
/// fills from the instance's tint and opacity, halved on material flag
/// `0x2000`. Eden has no instance tint: opaque white, assumed for a placed
/// prop.
pub const fn tfactor(halved: bool) -> [u8; 4] {
    if halved {
        [0x7F; 4]
    } else {
        StageMaterial::WHITE
    }
}

fn channel(c: PartChannel) -> Result<TssChannel, &'static str> {
    Ok(TssChannel {
        op: TssOp::from_d3d(c.d3d_op).map_err(refusal_name)?,
        arg1: arg(c.arg1),
        arg2: arg(c.arg2),
    })
}

const fn arg(a: PartArgRef) -> TssArgRef {
    TssArgRef {
        source: match a.source {
            PartArg::Texture => TssArg::Texture,
            PartArg::Current => TssArg::Current,
            PartArg::Diffuse => TssArg::Diffuse,
            PartArg::TFactor => TssArg::TFactor,
        },
        complement: a.complement,
    }
}

const fn refusal_name(refusal: StageRefusal) -> &'static str {
    match refusal {
        StageRefusal::Op { d3d: 1 } => "trapped (DISABLE)",
        StageRefusal::Op { .. } => "op not implemented",
        StageRefusal::TexCoord { .. } => "texcoord not emitted",
        StageRefusal::Empty => "empty program",
        StageRefusal::TooManyStages { .. } => "too many stages",
        StageRefusal::Slot { .. } => "slot past the table",
        StageRefusal::TextureArgWithoutTexture { .. } => "TEXTURE read without a texture",
        _ => "refused by the renderer",
    }
}

#[cfg(test)]
mod tests {
    #![allow(clippy::expect_used, clippy::indexing_slicing)]

    use std::collections::BTreeMap;
    use std::sync::Arc;

    use eden_assets::animation::{color_anim::ColorAnim, tex_anim::TexAnim};
    use eden_client::part_stages::{
        LaterPass, LaterRefusal, PartArg, PartArgRef, PartChannel, PartStage, PartStages,
        PartTexCoord, StageAddress, TfactorTrack, UvAnims,
    };
    use eden_render::{
        Blend, BlendFactor, DepthFunc, StageDesc, StageProgram, StageTexCoord, TssArg, TssChannel,
        TssOp,
    };

    use super::{
        Slots, StageTally, later_pass, later_passes, material, paints_light, slot_clamp,
        slot_files, within_cover,
    };

    const fn a(source: PartArg) -> PartArgRef {
        PartArgRef {
            source,
            complement: false,
        }
    }

    fn one(d3d_op: u32, tex_coord: PartTexCoord) -> PartStages {
        let c = PartChannel {
            d3d_op,
            arg1: a(PartArg::Texture),
            arg2: a(PartArg::Current),
        };
        PartStages {
            stages: vec![PartStage {
                colour: c,
                alpha: c,
                slot: Some(0),
                tex_coord,
                plate: false,
                blit: None,
                transform: None,
                matrix: false,
                address: StageAddress::WRAP,
            }],
            textures: vec![Some(5)],
            uv_anims: None,
            tfactor_track: None,
            multi_pass: false,
            tfactor_halved: false,
            later: Vec::new(),
        }
    }

    /// **A particle batch's slot bits are its stages' clamped axes**: slot 0
    /// clamping U and V sets bit 0 of both masks, a wrapping slot 1 none; a
    /// refused program wraps. Fails on the masks left empty, or U and V
    /// crossed.
    #[test]
    fn a_clamped_slot_sets_its_bit_in_the_batch() {
        let mut stages = one(4, PartTexCoord::Uv(0));
        stages.stages[0].address = StageAddress {
            clamp_u: true,
            clamp_v: false,
            sampler_flags: 0,
            one_level: false,
        };
        let mut second = stages.stages[0];
        second.slot = Some(1);
        second.address = StageAddress {
            clamp_u: false,
            clamp_v: true,
            sampler_flags: 0,
            one_level: true,
        };
        stages.stages.push(second);
        stages.textures.push(Some(6));
        let clamp = slot_clamp(Ok(&stages));
        assert_eq!((clamp.u, clamp.v, clamp.one_level), (0b01, 0b10, 0b10));
        // The mesh program's per-stage masks.
        assert_eq!(
            super::clamped_axes(&stages),
            eden_render::StageAxes { u: 0b01, v: 0b10 }
        );
        let refused = slot_clamp(Err(eden_client::part_stages::PartStagesRefusal::UvSet));
        assert_eq!(refused, eden_render::scene::particles::SlotClamp::WRAP);
    }

    /// **a stage's sampler texFlags reach the program**
    /// (`with_stage_tex_flags`, the renderer's per-stage LOD bias): stage
    /// order, the clamp bits not among them. Fails on a mapping that dropped
    /// them (the client's -0.5 on `0x8000` layers never drawn).
    #[test]
    fn a_stages_sampler_flags_reach_the_program() {
        let mut stages = one(4, PartTexCoord::Uv(0));
        stages.stages[0].address = StageAddress::of_tex_flags(0x8180);
        let mut second = stages.stages[0];
        second.address = StageAddress::of_tex_flags(0x4000);
        stages.stages.push(second);
        assert_eq!(super::stage_sampler_flags(&stages), vec![0x8000, 0x4000]);
    }

    /// The trap and an undecoded texture keep the legacy draw, by name. Fails
    /// on: `DISABLE` mapped to some op; a missing atlas drawn as white.
    #[test]
    fn refusals_are_named_and_nothing_partial_maps() {
        let empty = BTreeMap::new();
        assert_eq!(
            material(&one(1, PartTexCoord::Uv(0)), &empty, None, None).err(),
            Some("trapped (DISABLE)")
        );
        assert_eq!(
            material(&one(4, PartTexCoord::Uv(0)), &empty, None, None).err(),
            Some("texture not decoded")
        );
    }

    /// **An instance lightmap retextures the plate slot alone**: a two-stage
    /// part whose stage 1 is a plate takes the lightmap in slot 1 and keeps its
    /// albedo in slot 0; with none it keeps the model's own. Fails on the swap
    /// landing on every slot, or on none.
    #[test]
    fn an_instance_lightmap_retextures_the_plate_slot_alone() {
        let c = PartChannel {
            d3d_op: 4,
            arg1: a(PartArg::Texture),
            arg2: a(PartArg::Current),
        };
        let stage = |slot: u8, plate: bool| PartStage {
            colour: c,
            alpha: c,
            slot: Some(slot),
            tex_coord: PartTexCoord::Uv(0),
            plate,
            blit: None,
            transform: None,
            matrix: false,
            address: StageAddress::WRAP,
        };
        let stages = PartStages {
            stages: vec![stage(0, false), stage(1, true)],
            textures: vec![Some(5), Some(6)],
            multi_pass: false,
            tfactor_halved: false,
            uv_anims: None,
            tfactor_track: None,
            later: Vec::new(),
        };
        assert_eq!(slot_files(&stages, Some(9)), [Some(5), Some(9)]);
        assert_eq!(slot_files(&stages, None), [Some(5), Some(6)]);
        assert_eq!(stages.plate_mask(), 0b10, "the program's mask");
    }

    /// `SELECTARG1(DIFFUSE)`, no texture: maps without an atlas.
    fn diffuse_only() -> PartStages {
        let c = PartChannel {
            d3d_op: 2,
            arg1: a(PartArg::Diffuse),
            arg2: a(PartArg::Current),
        };
        PartStages {
            stages: vec![PartStage {
                colour: c,
                alpha: c,
                slot: None,
                tex_coord: PartTexCoord::Uv(0),
                plate: false,
                blit: None,
                transform: None,
                matrix: false,
                address: StageAddress::WRAP,
            }],
            textures: Vec::new(),
            uv_anims: None,
            tfactor_track: None,
            multi_pass: false,
            tfactor_halved: false,
            later: Vec::new(),
        }
    }

    /// A later pass over `program`, blend row 7, compared `EQUAL` or not.
    fn later(program: PartStages, depth_equal: bool) -> LaterPass {
        LaterPass {
            index: 1,
            program,
            op: 7,
            sharp_cutout: false,
            depth_equal,
            depth_bias: !depth_equal,
        }
    }

    /// **The hover light of a see-through part follows what the part covers**:
    /// a doubling pass gains one last stage, its colour blended by its alpha
    /// from half grey (no change), and no longer scales by `TFACTOR`, which
    /// holds that grey; a pass that does not double stays the client's.
    ///
    /// Fails with the pass left as the client's, or with the scale by `TFACTOR`
    /// kept.
    #[test]
    fn a_doubling_glow_is_weighted_by_the_passs_alpha() {
        let mut scaled = diffuse_only();
        scaled.stages[0].colour = PartChannel {
            d3d_op: 4,
            arg1: a(PartArg::Diffuse),
            arg2: a(PartArg::TFactor),
        };
        let pass = |program: &PartStages, op: u32| {
            let (material, _) = material(program, &BTreeMap::new(), None, None).expect("maps");
            let pass = LaterPass {
                op,
                ..later(program.clone(), true)
            };
            later_pass(&pass, &material)
        };
        for program in [diffuse_only(), scaled] {
            let mut glow = pass(&program, 14);
            within_cover(&mut glow);
            let stages = glow.stages.program.stages();
            assert_eq!(stages.len(), 2);
            assert!(!stages[0].colour.reads(TssArg::TFactor));
            assert_eq!(
                stages[1].colour,
                TssChannel::new(TssOp::BlendCurrentAlpha, TssArg::Current, TssArg::TFactor)
            );
            assert_eq!(glow.stages.tfactor, [128, 128, 128, 255]);

            let own = pass(&program, 7);
            let mut left = own.clone();
            within_cover(&mut left);
            assert_eq!(left, own);
        }
    }

    /// **A later pass maps to the renderer's with its own comparison, blend row
    /// and alpha test**: `EQUAL` / `LESSEQUAL` from `depth_equal`, row 7 =
    /// `SRCALPHA / INVSRCALPHA` tested `GEQUAL 0x01`. Fails on the comparison
    /// inverted, the blend or the test dropped.
    #[test]
    fn a_later_pass_maps_its_comparison_blend_and_test() {
        let (material, _) = material(&diffuse_only(), &BTreeMap::new(), None, None).expect("maps");
        let equal = later_pass(&later(diffuse_only(), true), &material);
        assert_eq!(equal.depth_func, DepthFunc::Equal);
        let less_equal = later_pass(&later(diffuse_only(), false), &material);
        assert_eq!(less_equal.depth_func, DepthFunc::LessOrEqual);
        assert_eq!([equal.biased, less_equal.biased], [false, true]);
        assert_eq!(
            equal.blend,
            Some(Blend {
                src: BlendFactor::SrcAlpha,
                dst: BlendFactor::InvSrcAlpha,
            })
        );
        let test = equal.alpha_test.expect("row 7 tests");
        assert!(test.greater_equal);
        assert!((test.reference - 1.0 / 255.0).abs() < f32::EPSILON);
    }

    /// **Only a still part that covers and that nothing lights has its daylight
    /// painted in**: a tree's crown. One a stage lights, a blend (a glow), a
    /// later pass, and textures or a colour that move (lava) are not.
    ///
    /// Fails when any one of the conditions is dropped.
    #[test]
    fn only_a_still_opaque_part_without_a_light_is_painted() {
        let program = |op, arg2| {
            let colour = TssChannel::new(op, TssArg::Texture, arg2);
            StageProgram::new(&[StageDesc {
                colour,
                alpha: colour,
                texture: Some(0),
                tex_coord: StageTexCoord::Uv(0),
            }])
            .expect("a program")
        };
        let unlit = program(TssOp::SelectArg1, TssArg::Diffuse);
        let still = one(2, PartTexCoord::Uv(0));
        let blend = Blend::from_d3d;
        let (zero, one_, src, inv_src) = (1, 2, 5, 6);
        assert!(paints_light(None, &still, &unlit), "a crown");
        assert!(paints_light(blend(one_, zero), &still, &unlit));
        assert!(!paints_light(blend(src, inv_src), &still, &unlit), "sparks");
        assert!(!paints_light(blend(one_, one_), &still, &unlit), "a glow");
        for light in [TssArg::Diffuse, TssArg::Current] {
            let lit = program(TssOp::Modulate, light);
            assert!(!paints_light(None, &still, &lit), "{light:?}");
        }
        let mut layered = still.clone();
        layered.later = vec![Ok(later(diffuse_only(), true))];
        assert!(!paints_light(None, &layered, &unlit), "a later pass");
        let mut moving = still.clone();
        moving.stages[0].transform = Some(0);
        moving.uv_anims = Some(UvAnims {
            anims: Arc::from(vec![TexAnim {
                base: [0.0; 3],
                flags: 0,
                id: 1,
                translate: Vec::new(),
                scale: Vec::new(),
            }]),
            ramps: Arc::from(Vec::new()),
            constants: Arc::default(),
            seed: None,
        });
        assert!(!paints_light(None, &moving, &unlit), "lava");
        let mut pulsing = still;
        pulsing.tfactor_track = Some(TfactorTrack {
            ramp: Arc::new(ColorAnim {
                id: 1,
                ticks: Vec::new(),
                colours: Vec::new(),
            }),
            sequence_clock: false,
        });
        assert!(!paints_light(None, &pulsing, &unlit), "a pulsing colour");
    }

    /// **Every later pass is drawn or counted by reason**: ON, a mappable
    /// `EQUAL` pass and a `LESSEQUAL` one are drawn (one each in the tally), a
    /// `DX9S` refusal and an undecoded texture are counted. Fails on the passes
    /// dropped, a refusal not counted.
    #[test]
    fn later_passes_are_drawn_or_counted() {
        let mut stages = diffuse_only();
        stages.later = vec![
            Ok(later(diffuse_only(), true)),
            Ok(later(diffuse_only(), false)),
            Err(LaterRefusal::Dx9s),
            Ok(later(one(4, PartTexCoord::Uv(0)), true)),
        ];
        let uploaded = BTreeMap::new();
        let slots = Slots {
            uploaded: &uploaded,
            white: None,
            lightmap: None,
        };
        let mut tally = StageTally::default();
        let drawn = later_passes(&stages, &slots, &mut tally);
        assert_eq!(drawn.len(), 2);
        assert_eq!(
            (tally.later_drawn, tally.later_equal, tally.later_unbiased),
            (2, 1, 1)
        );
        assert_eq!(tally.later_refused.get("DX9S program"), Some(&1));
        assert_eq!(tally.later_refused.get("texture not decoded"), Some(&1));
    }
}
