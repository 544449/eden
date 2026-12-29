//! Scrolling textures: the map parts whose stage program reads an animated
//! texture matrix (waterfalls, lava, portals),
//! re-staged every frame with this frame's matrices
//! (`eden_client::part_stages::PartStages::uv_transforms`). A multi-pass
//! part's later passes are re-staged with it, each with
//! its own program's matrices on the part's clock. A part whose material
//! names a colour ramp (`eden_client::part_stages::TfactorTrack`: portals,
//! glows) is re-staged the same way with this frame's TEXTUREFACTOR.
//!
//! The clocks are the client's (`eden_client::uv_clock`): the global model
//! clock for a bit-27 channel, and the placed instance's own sequence time
//! for the rest -- one clock per map prop or scattered prop, advanced in
//! jittered, truncated ticks (each its own table) and paused when culled, or
//! the posed instance's own `SequencePlayback` when the map viewer poses that
//! prop per frame. `EDEN_ANIM_T` holds them for a headless shot.
//! A part with no placed instance (an agent's) reads no sequence time: its
//! sequence channels hold their first key.
//!
//! A part whose translated `DX9S` passes read a channel its stage program
//! does not (the flame family's scrolled du/dv stage) is kept for those
//! passes alone ([`UvScroll::track_dx9s`]), as is one with no stage program
//! at all (a heat-haze plate, [`UvScroll::track_dx9s_alone`]).

use std::collections::BTreeMap;
use std::sync::Arc;

use eden_client::dx9s_material::{Dx9sTechnique, TexTransRows};
use eden_client::part_stages::{NO_SEQUENCE_TICK, PartStages};
use eden_client::props::animation::Bounds;
use eden_client::uv_clock::{Placed, UvClocks};
use eden_render::{LaterPass, MAX_TSS_STAGES, PartId, Scene, StageMaterial, UvAffine};

use crate::stage_map::MappedLater;

/// One program's texture matrices, one per stage slot.
type UvTransforms = [Option<UvAffine>; MAX_TSS_STAGES];

/// What [`UvScroll`] reads of a part's stage program: [`PartStages`] in the
/// viewer, a fixture in the tests.
pub trait UvProgram: Clone {
    /// Whether some stage's UVs move.
    fn has_uv_animation(&self) -> bool;
    /// Each stage's matrix at the global clock `global` and the instance's
    /// sequence time `tick`.
    fn uv_transforms(&self, global: u64, tick: i32) -> Vec<Option<UvAffine>>;
    /// Channels on the global clock, and on the sequence time.
    fn uv_clock_census(&self) -> (usize, usize);
    /// Placed instance `prop`'s clock in `clocks` (box `bounds`), seeded
    /// from the program's model.
    fn clock(&self, clocks: &mut UvClocks, prop: Placed, bounds: Bounds) -> usize;
    /// This frame's TEXTUREFACTOR from the material's colour ramp, `None`
    /// for none (the load-time colour stays).
    fn tfactor(&self, _global: u64, _tick: i32) -> Option<[u8; 4]> {
        None
    }
    /// Texture-animation channel `channel`'s matrix this frame, `None` for
    /// none (a translated `DX9S` pass's `grTexTrans`).
    fn channel_affine(&self, _channel: u8, _global: u64, _tick: i32) -> Option<UvAffine> {
        None
    }
    /// This frame's `grModelColor` from the
    /// material's colour ramp, unhalved (the submodel's `color`), `None` for
    /// none.
    fn model_colour(&self, _global: u64, _tick: i32) -> Option<[u8; 4]> {
        None
    }
}

impl UvProgram for PartStages {
    fn has_uv_animation(&self) -> bool {
        Self::has_uv_animation(self)
    }

    fn uv_transforms(&self, global: u64, tick: i32) -> Vec<Option<UvAffine>> {
        Self::uv_transforms(self, global, tick)
    }

    fn uv_clock_census(&self) -> (usize, usize) {
        Self::uv_clock_census(self)
    }

    fn clock(&self, clocks: &mut UvClocks, prop: Placed, bounds: Bounds) -> usize {
        clocks.clock_for(prop, self.sequence_seed(), bounds)
    }

    fn tfactor(&self, global: u64, tick: i32) -> Option<[u8; 4]> {
        self.tfactor_track
            .as_ref()
            .and_then(|track| track.tfactor(global, tick, self.tfactor_halved))
    }

    fn channel_affine(&self, channel: u8, global: u64, tick: i32) -> Option<UvAffine> {
        let anim = self.uv_anims.as_ref()?.anims.get(usize::from(channel))?;
        Some(anim.affine(anim.time(global, tick)))
    }

    fn model_colour(&self, global: u64, tick: i32) -> Option<[u8; 4]> {
        self.tfactor_track
            .as_ref()
            .and_then(|track| track.tfactor(global, tick, false))
    }
}

/// Where a frame's re-staged materials go: the [`Scene`] in the viewer.
pub trait UvSink<Id> {
    /// Part `id` draws pass 0 with `material` and then `later` (empty = no
    /// later passes to rewrite).
    fn restage(&mut self, id: Id, material: &StageMaterial, later: Vec<LaterPass>);
    /// Part `id`'s translated `DX9S` passes read `rows` as `grTexTrans`
    /// this frame, one per pass.
    fn dx9s_tex_trans(&mut self, _id: Id, _rows: &[Option<TexTransRows>]) {}
    /// Part `id`'s translated passes read `rgba` as
    /// `grModelColor` this frame.
    fn dx9s_model_colour(&mut self, _id: Id, _rgba: [u8; 4]) {}
}

impl UvSink<PartId> for Scene {
    fn restage(&mut self, id: PartId, material: &StageMaterial, later: Vec<LaterPass>) {
        // `Scene::restage`, GPU-tested in eden-render
        // (`mesh_later_pass_picture` (d)): the later passes cannot be dropped
        // here without dropping pass 0's program with them.
        let _live = Scene::restage(self, id, Some(*material), later);
    }

    fn dx9s_tex_trans(&mut self, id: PartId, rows: &[Option<TexTransRows>]) {
        let _live = self.set_dx9s_tex_trans(id, rows);
    }

    fn dx9s_model_colour(&mut self, id: PartId, rgba: [u8; 4]) {
        let _changed = self.set_dx9s_model_colour(id, rgba.map(|c| f32::from(c) / 255.0));
    }
}

/// One scene part whose UVs move.
#[derive(Debug, Clone)]
struct UvPart<Id, P> {
    id: Id,
    /// What pass 0 draws; `None` for a part with no stage program, whose
    /// translated passes are its only draw (nothing is re-staged).
    material: Option<StageMaterial>,
    stages: P,
    /// Its later passes and their programs: re-staged
    /// with pass 0 so every pass scrolls on the part's clock.
    later: Vec<(LaterPass, P)>,
    /// The placed instance it was drawn for.
    prop: Option<Placed>,
    /// Its clock in [`UvScroll::clocks`], once [`UvScroll::finish`] ran.
    clock: Option<usize>,
    /// The `PropAnimation` instance that poses it, when the map viewer does.
    posed: Option<usize>,
    /// Its material's `DX9S` technique, whose translated passes read the
    /// channels as `grTexTrans`.
    dx9s: Option<Arc<Dx9sTechnique>>,
    /// What it was last re-staged with; an unchanged
    /// frame (a held or paused clock, a slow channel) is not re-staged.
    last: Option<(StageMaterial, Vec<LaterPass>)>,
}

impl<Id, P: UvProgram> UvPart<Id, P> {
    /// Whether any of its passes animates.
    fn animated(&self) -> bool {
        self.stages.has_uv_animation()
            || self.stages.tfactor(0, NO_SEQUENCE_TICK).is_some()
            || self
                .later
                .iter()
                .any(|(_, program)| program.has_uv_animation())
    }
}

/// The map's scrolling parts and the clocks they read.
#[derive(Debug)]
pub struct UvScroll<Id = PartId, P = PartStages> {
    parts: Vec<UvPart<Id, P>>,
    clocks: UvClocks,
    /// Each placed instance's world box over all its parts: its culling box.
    boxes: BTreeMap<Placed, Bounds>,
    /// The first few scrolling parts' box centres, for the census line (a
    /// camera to look at them with).
    centres: Vec<[f32; 3]>,
}

impl<Id, P> Default for UvScroll<Id, P> {
    fn default() -> Self {
        Self {
            parts: Vec::new(),
            clocks: UvClocks::default(),
            boxes: BTreeMap::new(),
            centres: Vec::new(),
        }
    }
}

/// Centres the census line names.
const CENTRES_SHOWN: usize = 4;

impl UvScroll {
    /// Keeps `id` if any of its passes animates a UV (`material` is what
    /// pass 0 draws, `later` the later passes drawn after it).
    pub fn track(
        &mut self,
        id: PartId,
        material: &StageMaterial,
        stages: &PartStages,
        later: &[MappedLater<'_>],
    ) {
        let later = later
            .iter()
            .map(|(pass, program)| (pass.clone(), (*program).clone()))
            .collect();
        self.track_program(id, material, stages, later);
    }

    /// Part `id`'s kept pass-0 and later-pass textures become `material`'s
    /// and `later`'s (a prop's `271` colour, `prop_clock`), so its next
    /// re-stage draws them. Nothing for a part that does not scroll.
    pub fn retexture(&mut self, id: PartId, material: &StageMaterial, later: &[LaterPass]) {
        for part in self.parts.iter_mut().filter(|part| part.id == id) {
            if let Some(own) = part.material.as_mut() {
                own.textures = material.textures;
            }
            for ((pass, _), new) in part.later.iter_mut().zip(later) {
                pass.stages.textures = new.stages.textures;
            }
        }
    }

    /// Part `id`'s translated passes follow `technique`'s channels: as
    /// [`UvScroll::set_dx9s`] when its stage program already scrolls, else it
    /// is kept for them alone (`material` re-staged unchanged), when the
    /// technique reads a channel the model carries (`stages.uv_anims`).
    pub fn track_dx9s(
        &mut self,
        id: PartId,
        material: &StageMaterial,
        stages: &PartStages,
        technique: &Dx9sTechnique,
    ) {
        if self.parts.iter().any(|part| part.id == id) {
            self.set_dx9s(id, technique);
        } else if stages.uv_anims.is_some() {
            self.track_translated(id, Some(*material), stages.clone(), technique);
        }
    }

    /// Part `id` has no stage program (a refraction plate): its translated
    /// passes still read `technique`'s channels, from the model's own
    /// channels (`technique.anims`), on its instance's clock.
    pub fn track_dx9s_alone(&mut self, id: PartId, technique: &Dx9sTechnique) {
        if self.parts.iter().any(|part| part.id == id) {
            self.set_dx9s(id, technique);
            return;
        }
        let Some(anims) = technique.anims.as_ref() else {
            return;
        };
        let stages = PartStages {
            stages: Vec::new(),
            textures: Vec::new(),
            multi_pass: false,
            tfactor_halved: false,
            uv_anims: Some(anims.clone()),
            tfactor_track: None,
            later: Vec::new(),
        };
        self.track_translated(id, None, stages, technique);
    }
}

/// Whether some stage of `technique`'s passes reads a texture channel.
fn dx9s_animated(technique: &Dx9sTechnique) -> bool {
    technique
        .stage_channels
        .iter()
        .flatten()
        .any(Option::is_some)
}

impl<Id: Copy + PartialEq, P: UvProgram> UvScroll<Id, P> {
    /// How many parts scroll.
    pub fn len(&self) -> usize {
        self.parts.len()
    }

    /// [`UvScroll::track`] over any program type.
    fn track_program(
        &mut self,
        id: Id,
        material: &StageMaterial,
        stages: &P,
        later: Vec<(LaterPass, P)>,
    ) {
        let part = UvPart {
            id,
            material: Some(*material),
            stages: stages.clone(),
            later,
            prop: None,
            clock: None,
            posed: None,
            dx9s: None,
            last: None,
        };
        if part.animated() {
            self.parts.push(part);
        }
    }

    /// Keeps `id` for its translated passes alone when `technique` reads
    /// a channel: `stages` supplies the channels and the clock seed,
    /// `material` (if any) is re-staged unchanged.
    #[allow(
        clippy::large_types_passed_by_value,
        reason = "the material moves into the tracker"
    )]
    fn track_translated(
        &mut self,
        id: Id,
        material: Option<StageMaterial>,
        stages: P,
        technique: &Dx9sTechnique,
    ) {
        if dx9s_animated(technique) {
            self.parts.push(UvPart {
                id,
                material,
                stages,
                later: Vec::new(),
                prop: None,
                clock: None,
                posed: None,
                dx9s: Some(Arc::new(technique.clone())),
                last: None,
            });
        }
    }

    /// After one map part, drawn for placed instance `prop`, was staged:
    /// grows the instance's box, and places the part if [`UvScroll::track`]
    /// kept it (the part count was `before`).
    pub fn after_part(
        &mut self,
        prop: Option<Placed>,
        before: usize,
        (min, max): ([f32; 3], [f32; 3]),
    ) {
        let Some(prop) = prop else { return };
        self.note_box(prop, min, max);
        if self.parts.len() > before {
            self.place(prop, min, max);
        }
    }

    /// Grows placed instance `prop`'s box by one of its parts.
    fn note_box(&mut self, prop: Placed, min: [f32; 3], max: [f32; 3]) {
        let (lo, hi) = self.boxes.entry(prop).or_insert((min, max));
        for (l, m) in lo.iter_mut().zip(min) {
            *l = l.min(m);
        }
        for (h, m) in hi.iter_mut().zip(max) {
            *h = h.max(m);
        }
    }

    /// The part [`UvScroll::track`] just kept was placed as prop instance
    /// `prop`, in the box `min..max`.
    fn place(&mut self, prop: Placed, min: [f32; 3], max: [f32; 3]) {
        if let Some(part) = self.parts.last_mut() {
            part.prop = Some(prop);
        }
        if self.centres.len() < CENTRES_SHOWN {
            self.centres.push([
                f32::midpoint(min[0], max[0]),
                f32::midpoint(min[1], max[1]),
                f32::midpoint(min[2], max[2]),
            ]);
        }
    }

    /// `placed`'s sequence clock runs at `rate × dt`
    /// (`eden_client::uv_clock::UvClocks::set_rate`); call after
    /// [`UvScroll::finish`] made the clocks. `false` when it has none.
    pub fn set_rate(&mut self, placed: Placed, rate: f32) -> bool {
        self.clocks.set_rate(placed, rate)
    }

    /// Once the map's prop and scatter parts are loaded (before
    /// [`UvScroll::copied`]): reports the census line, gives every placed
    /// part without one its instance's clock, and hands the whole over
    /// (leaving this one empty). Again after the late foliage joins
    /// (`map_view::upload::upload_foliage`): the clocks given stay.
    pub fn finish(&mut self) -> Self {
        if !self.parts.is_empty() {
            eden_base::report(&format_args!("{}", self.line()));
        }
        for part in &mut self.parts {
            if let (Some(prop), None) = (part.prop, part.clock) {
                let bounds = self
                    .boxes
                    .get(&prop)
                    .copied()
                    .unwrap_or(([0.0; 3], [0.0; 3]));
                part.clock = Some(part.stages.clock(&mut self.clocks, prop, bounds));
            }
        }
        std::mem::take(self)
    }

    /// Part `id`'s translated passes follow `technique`'s channels
    /// ([`UvSink::dx9s_tex_trans`]) while it scrolls.
    pub fn set_dx9s(&mut self, id: Id, technique: &Dx9sTechnique) {
        let animated = dx9s_animated(technique);
        for part in self.parts.iter_mut().filter(|p| p.id == id && animated) {
            part.dx9s = Some(Arc::new(technique.clone()));
        }
    }

    /// Part `source` is drawn by `PropAnimation` instance `instance`.
    pub fn posed(&mut self, source: Id, instance: usize) {
        for part in self.parts.iter_mut().filter(|p| p.id == source) {
            part.posed = Some(instance);
        }
    }

    /// `copy` is `PropAnimation` instance `instance` (prop instance `prop`,
    /// box `bounds`) drawing `source`'s upload (`Scene::load_instance`): it
    /// scrolls as its template does, on its own clock.
    pub fn copied(
        &mut self,
        source: Id,
        copy: Id,
        (instance, prop): (usize, usize),
        bounds: Bounds,
    ) {
        if let Some(part) = self.parts.iter().find(|p| p.id == source).cloned() {
            let prop = Placed::Prop(prop);
            let clock = part.stages.clock(&mut self.clocks, prop, bounds);
            self.parts.push(UvPart {
                id: copy,
                prop: Some(prop),
                clock: Some(clock),
                posed: Some(instance),
                last: None,
                ..part
            });
        }
    }

    /// `copy` is agent `agent`'s instance of template part `source`: it
    /// scrolls (and follows its colour ramp) as the template's program says,
    /// on the agent's own sequence time (`advance`'s `posed_tick`;
    /// the skinned path's per-layer texture transform). A pooled part
    /// handed to another agent replaces its entry.
    pub fn agent_copied(&mut self, source: Id, copy: Id, agent: usize) {
        self.parts.retain(|part| part.id != copy);
        if let Some(part) = self.parts.iter().find(|p| p.id == source).cloned() {
            self.parts.push(UvPart {
                id: copy,
                prop: None,
                clock: None,
                posed: Some(agent),
                last: None,
                ..part
            });
        }
    }

    /// Drops `id`'s entries: its program is about to be replaced.
    pub fn forget(&mut self, id: Id) {
        self.parts.retain(|part| part.id != id);
    }

    /// Poses `id`'s entries at agent `agent`'s sequence time (a restaged
    /// instance, as [`UvScroll::agent_copied`] poses a spawned one).
    pub fn pose_with(&mut self, id: Id, agent: usize) {
        for part in self.parts.iter_mut().filter(|part| part.id == id) {
            part.posed = Some(agent);
        }
    }

    /// Whether any part scrolls (the window keeps repainting).
    pub fn is_empty(&self) -> bool {
        self.parts.is_empty()
    }

    /// The census line: parts, and their channels by clock.
    pub fn line(&self) -> String {
        let (global, sequence) = self.parts.iter().fold((0_usize, 0_usize), |(g, s), part| {
            let (pg, ps) = part.stages.uv_clock_census();
            (g.saturating_add(pg), s.saturating_add(ps))
        });
        let centres: Vec<String> = self
            .centres
            .iter()
            .map(|c| format!("({:.0}, {:.0}, {:.0})", c[0], c[1], c[2]))
            .collect();
        let translated_only = self
            .parts
            .iter()
            .filter(|part| part.dx9s.is_some() && !part.animated())
            .count();
        format!(
            "scrolling textures: {} parts ({translated_only} for their translated DX9S passes \
             alone), {global} stage channels on the global clock, {sequence} on their instance's \
             sequence time; first at {}",
            self.parts.len(),
            centres.join(" ")
        )
    }

    /// One frame: advances the clocks by `dt` seconds (each instance clock
    /// only while `kept(its instance, its box)`), or holds them at `hold` seconds,
    /// and re-stages every scrolling part (and its later passes) into
    /// `sink`. `posed_tick` is a posed instance's own sequence time, when its
    /// clock runs.
    pub fn advance(
        &mut self,
        sink: &mut impl UvSink<Id>,
        (dt, hold): (f32, Option<f32>),
        visible: impl FnMut(eden_client::uv_clock::Placed, Bounds) -> bool,
        posed_tick: impl Fn(usize) -> Option<i32>,
    ) {
        if self.parts.is_empty() {
            return;
        }
        match hold {
            Some(seconds) => self.clocks.hold(seconds),
            None => self.clocks.advance(dt, visible),
        }
        let global = self.clocks.global_ticks();
        let clocks = &self.clocks;
        for part in &mut self.parts {
            let tick = part
                .posed
                .and_then(&posed_tick)
                .or_else(|| part.clock.map(|c| clocks.sequence_tick(c)))
                .unwrap_or(NO_SEQUENCE_TICK);
            // the submodel's `color` is the submodel's: every pass reads it.
            let colour = part.stages.tfactor(global, tick);
            if let Some(mut material) = part.material {
                material.uv_transforms = transforms(&part.stages, global, tick);
                if let Some(colour) = colour {
                    material.tfactor = colour;
                }
                let later = part
                    .later
                    .iter()
                    .map(|(pass, program)| {
                        let mut pass = pass.clone();
                        pass.stages.uv_transforms = transforms(program, global, tick);
                        if let Some(colour) = colour {
                            pass.stages.tfactor = colour;
                        }
                        pass
                    })
                    .collect::<Vec<_>>();
                let fresh = (material, later);
                if part.last.as_ref() != Some(&fresh) {
                    sink.restage(part.id, &fresh.0, fresh.1.clone());
                    part.last = Some(fresh);
                }
            }
            // A prop's translated passes read the ramp
            // as `grModelColor` (a glow's `t0 * c0.a`). An agent's are
            // fed with its other constants (`agent_view::live_upload`).
            if let Some(rgba) = part
                .prop
                .and_then(|_| part.stages.model_colour(global, tick))
            {
                sink.dx9s_model_colour(part.id, rgba);
            }
            if let Some(technique) = part.dx9s.as_ref() {
                let rows: Vec<Option<TexTransRows>> = (0..technique.passes.len())
                    .map(|pass| {
                        technique.tex_trans(pass, |channel| {
                            part.stages.channel_affine(channel, global, tick)
                        })
                    })
                    .collect();
                sink.dx9s_tex_trans(part.id, &rows);
            }
        }
    }
}

/// `stages`' texture matrices this frame, one per stage slot.
fn transforms(stages: &impl UvProgram, global: u64, tick: i32) -> UvTransforms {
    let mut out = StageMaterial::NO_UV_TRANSFORMS;
    for (slot, m) in out.iter_mut().zip(stages.uv_transforms(global, tick)) {
        *slot = m;
    }
    out
}

#[cfg(test)]
mod tests;
