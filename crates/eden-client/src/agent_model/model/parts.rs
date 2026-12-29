//! One part as it draws: state, stage programs, colour and constants.

use super::{AgentModel, AgentPartRef};
use crate::map_content::geometry::{PartDrawState, alpha_test_of, draw_state_of};

impl AgentModel {
    /// Part `index`. See [`AgentPartRef`].
    #[must_use]
    pub fn part(&self, index: usize) -> Option<AgentPartRef<'_>> {
        let part = self.parts.get(index)?;
        Some((
            part.desc,
            &part.vertices,
            &part.indices,
            part.min,
            part.max,
            part.atlas_slot,
            part.base_texture,
            alpha_test_of(part.blend),
        ))
    }

    /// Part `index`'s LOD ranges in its uploaded index block
    /// (`(first index, count)`, LOD 0..2), when its geoset stores reduced ones.
    #[must_use]
    pub fn part_lods(&self, index: usize) -> Option<[(u32, u32); 3]> {
        self.parts.get(index).and_then(|part| part.lods)
    }

    /// Part `index`'s blend, depth rule, band and cull, as a map prop's.
    #[must_use]
    pub fn part_state(&self, index: usize) -> Option<PartDrawState> {
        self.parts.get(index).map(|part| PartDrawState {
            see_through: self.see_through,
            ..draw_state_of(part.blend)
        })
    }

    /// Part `index`'s pass-0 stage program under the mod2x latch.
    #[must_use]
    pub fn part_stages(
        &self,
        index: usize,
        mod2x: bool,
    ) -> Option<Result<&crate::part_stages::PartStages, crate::part_stages::PartStagesRefusal>>
    {
        self.parts.get(index).map(|part| part.stages.get(mod2x))
    }

    /// Part `index`'s effect pass when its material is a
    /// layered pixel-shader (blob) one
    /// (`crate::part_stages::MaterialStages::layered_ps_glow`): drawn after
    /// the blob's own DX9S pass 0. `None` where the client builds none.
    #[must_use]
    pub fn part_ps_glow(
        &self,
        index: usize,
        appended: &[crate::part_stages::AppendedLayer],
        effect_flags: u32,
    ) -> Option<Result<crate::part_stages::LaterPass, crate::part_stages::LaterRefusal>> {
        self.parts
            .get(index)?
            .stages
            .layered_ps_glow(appended, effect_flags)
    }

    /// Part `index`'s program with a model effect's layers appended
    /// (`crate::part_stages::MaterialStages::with_appended`), less the hover
    /// pass skipped on a band-`0xB` part
    /// (`crate::part_stages::drop_skipped_hover_pass`); `None` where the
    /// client keeps the base material.
    #[must_use]
    pub fn part_stages_with(
        &self,
        index: usize,
        appended: &[crate::part_stages::AppendedLayer],
        mod2x: bool,
    ) -> Option<Result<crate::part_stages::PartStages, crate::part_stages::PartStagesRefusal>> {
        let part = self.parts.get(index)?;
        let band = draw_state_of(part.blend).band;
        // A layered pixel-shader material (the blob's technique,
        // no `.amat`) takes its resolved band from the blob's `GRMT`, not
        // from its record; the layered material build's skip reads the record's
        // raw sort (0 on one player armour, model 244944), so the hover pass is not
        // dropped there.
        let blob = part
            .stages
            .dx9s()
            .is_some_and(|technique| technique.amat_file.is_none());
        part.stages.with_appended(appended, mod2x).map(|program| {
            program.map(|mut stages| {
                if !blob {
                    crate::part_stages::drop_skipped_hover_pass(&mut stages, band, appended);
                }
                stages
            })
        })
    }

    /// Part `index`'s picked `DX9S` technique (`crate::dx9s_material`), when
    /// its material has one: as `MapProps::part_dx9s`.
    #[must_use]
    pub fn part_dx9s(&self, index: usize) -> Option<&crate::dx9s_material::Dx9sTechnique> {
        self.parts
            .get(index)
            .and_then(|part| part.stages.dx9s())
            .map(AsRef::as_ref)
    }

    /// Part `index`'s `DX9S` passes' `grTexTrans` rows this frame (one per
    /// pass, `None` = no animated stage): each stage's channel from the
    /// model's texture animations at the global model clock `global_ticks`
    /// and the agent's sequence time `tick`.
    #[must_use]
    pub fn part_dx9s_tex_trans(
        &self,
        index: usize,
        global_ticks: u64,
        tick: i32,
    ) -> Vec<Option<crate::dx9s_material::TexTransRows>> {
        let Some(technique) = self.part_dx9s(index) else {
            return Vec::new();
        };
        let anims = self
            .parts
            .get(index)
            .and_then(|part| part.stages.get(false).ok())
            .and_then(|stages| stages.uv_anims.as_ref());
        let affine = |slot: u8| {
            let anim = anims?.anims.get(usize::from(slot))?;
            Some(anim.affine(anim.time(global_ticks, tick)))
        };
        (0..technique.passes.len())
            .map(|pass| technique.tex_trans(pass, affine))
            .collect()
    }

    /// Part `index`'s colour this frame (red, green, blue, alpha) when its
    /// material names one of the model's colour ramps, at the global model
    /// clock `global_ticks` or the agent's sequence time `tick`: what its
    /// `DX9S` passes read as `grModelColor`. `None` without a ramp: the
    /// colour the model was made with stays.
    ///
    /// The client writes the ramp's colour as it is, over the model's own
    /// tint, whatever the model is: a character, an effect or a prop.
    #[must_use]
    pub fn part_colour(&self, index: usize, global_ticks: u64, tick: i32) -> Option<[u8; 4]> {
        let stages = self.part_stages(index, false)?.ok()?;
        let ramp = stages.tfactor_track.as_ref()?;
        ramp.tfactor(global_ticks, tick, false)
    }

    /// Part `index`'s material constant `name` as
    /// the model's shader constants animate
    /// fills the model's constant array: its record's linked track at the
    /// global model clock `global_ticks` (or the agent's sequence time
    /// `tick`), zero when no track links. `None` when the material has no
    /// such record (the device array's or zero; Eden reads neither).
    #[must_use]
    pub fn part_constant(
        &self,
        index: usize,
        name: &str,
        global_ticks: u64,
        tick: i32,
    ) -> Option<[f32; 4]> {
        let record = self
            .part_dx9s(index)?
            .constants
            .iter()
            .find(|c| c.name == name)?;
        let tracks = &self.constant_tracks;
        Some(
            tracks
                .link(record.flags, record.track_id)
                .and_then(|at| tracks.value(record.flags, at, global_ticks, tick))
                .unwrap_or([0.0; 4]),
        )
    }

    /// Whether part `index`'s material constants read a track (they change
    /// with the clock, [`AgentModel::part_constant`]).
    #[must_use]
    pub fn part_constants_animate(&self, index: usize) -> bool {
        self.part_dx9s(index).is_some_and(|technique| {
            technique
                .constants
                .iter()
                .any(|c| self.constant_tracks.link(c.flags, c.track_id).is_some())
        })
    }
}
