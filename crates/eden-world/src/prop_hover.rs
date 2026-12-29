//! Eden's own, for the explorer: a hovered map prop drawn with the agents'
//! hover effect (model effect 5; `agent_view`'s `restage_effect`). In a session
//! the client hovers agents only: a map prop takes no hover there, so this is
//! the map viewer's alone.
//!
//! Each of the prop's stage-path parts is restaged with the effect's layers
//! appended (`MapProps::part_stages_with`, `MaterialStages::with_appended`),
//! drawn by Eden's stage program while hovered (its prop program batch is
//! set aside: that program has no appended layers), and put back as it was on
//! leave. Not highlighted: a part drawn by its translated `DX9S` passes (the
//! agents' binary half, `restage_binary_effect`, is not ported here) and a
//! material the effect exempts.
//!
//! The effect table is `0x325AF`, read through
//! `eden_client::agent_model::effects`.

use std::collections::BTreeMap;

use eden_client::agent_model::effects::{
    EFFECT_HOVER, ModelEffects, SOLID_TEXTURE_SIDE, effect_key,
};
use eden_render::{AtlasId, LaterPass, PartId, StageMaterial};

/// One restaged part's draw state before the hover.
type Saved = (PartId, (Option<StageMaterial>, Vec<LaterPass>));

/// The explorer's hovered prop.
#[derive(Default)]
pub struct PropHover {
    /// The map prop index hovered.
    hovered: Option<usize>,
    /// What [`PropHover::set`] restaged, to put back.
    saved: Vec<Saved>,
    /// The effect's solid textures, by draw key.
    solid: BTreeMap<u32, AtlasId>,
    /// The stage mapper the hover stages with (made once, its white texel).
    stages: Option<eden_mapdraw::stage_map::StageMapper>,
}

impl std::fmt::Debug for PropHover {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("PropHover")
            .field("hovered", &self.hovered)
            .field("parts", &self.saved.len())
            .finish_non_exhaustive()
    }
}

impl PropHover {
    /// The map prop index hovered, if any.
    pub const fn hovered(&self) -> Option<usize> {
        self.hovered
    }

    /// Hovers map prop `prop_index` (`None`: none) on `content`'s props,
    /// whose scene parts `clock` names, with `effects` (the agents' table,
    /// `agent_view::effects::model_effect_table`). The previous prop goes back to its
    /// own materials. Returns how many parts took the effect.
    ///
    /// # Errors
    ///
    /// [`eden_render::RenderError`] when an effect texture will not upload.
    pub fn set(
        &mut self,
        scene: &mut eden_render::Scene,
        (content, clock): (
            &crate::map_load::content::MapContent,
            &crate::prop_clock::PropClock,
        ),
        effects: Option<&ModelEffects>,
        prop_index: Option<usize>,
    ) -> Result<usize, eden_render::RenderError> {
        if prop_index == self.hovered {
            return Ok(0);
        }
        self.clear(scene);
        self.hovered = prop_index;
        let (Some(prop_index), Some(effects)) = (prop_index, effects) else {
            return Ok(0);
        };
        let key = effect_key(&[EFFECT_HOVER]);
        for (texture, texels) in effects.solid_textures(key) {
            if let std::collections::btree_map::Entry::Vacant(slot) = self.solid.entry(texture) {
                slot.insert(scene.queue_atlas(SOLID_TEXTURE_SIDE, SOLID_TEXTURE_SIDE, &texels)?);
            }
        }
        let appended = effects.appended(key);
        let mod2x = content.lighting.mod2x;
        let props = &content.props;
        let mapper = self
            .stages
            .get_or_insert_with(|| eden_mapdraw::stage_map::StageMapper::new(scene, mod2x));
        let mut lit = 0_usize;
        for (template, id) in prop_parts(props, clock, prop_index) {
            // A translated part draws its `DX9S` passes, not its stages.
            if props.part_dx9s(template).is_some() {
                continue;
            }
            let (Some(Ok(own)), Some(Ok(program))) = (
                props.part_stages(template, mod2x),
                props.part_stages_with(template, &appended, mod2x),
            ) else {
                continue;
            };
            let Some(before) = scene.textured_state(id) else {
                continue;
            };
            let Some(material) = before.0.as_ref() else {
                continue;
            };
            // The part's own atlases by file (its lightmap where a plate
            // reads it), and the effect's solid textures.
            let mut uploaded: BTreeMap<u32, AtlasId> = own
                .textures
                .iter()
                .zip(&material.textures)
                .filter_map(|(file, atlas)| Some(((*file)?, (*atlas)?)))
                .collect();
            uploaded.extend(self.solid.iter().map(|(&k, &a)| (k, a)));
            let staged = mapper.apply_lit(scene, id, Some(Ok(&program)), &uploaded, None, None);
            if staged.is_none() {
                let _live = scene.restage(id, before.0, before.1.clone());
                continue;
            }
            self.saved.push((id, before));
            lit = lit.saturating_add(1);
        }
        Ok(lit)
    }

    /// Puts every restaged part back on its own materials.
    pub fn clear(&mut self, scene: &mut eden_render::Scene) {
        for (id, (stages, later)) in self.saved.drain(..) {
            let _live = scene.set_stages(id, stages);
            let _live = scene.set_later_passes(id, later);
        }
        self.hovered = None;
    }

    /// [`PropHover::clear`], and the textures it uploaded forgotten: the map's
    /// clear (`Scene::clear_map`) releases them.
    pub fn forget(&mut self, scene: &mut eden_render::Scene) {
        self.clear(scene);
        *self = Self::default();
    }
}

/// Map prop `prop_index`'s parts as `(MapProps::part template, scene part)`:
/// a posed instance's parts, else its baked parts.
pub fn prop_parts(
    props: &eden_client::map_content::geometry::MapProps,
    clock: &crate::prop_clock::PropClock,
    prop_index: usize,
) -> Vec<(usize, PartId)> {
    let animation = clock.animation();
    if let Some(at) = animation.instance_of_prop(prop_index)
        && let Some((range, _)) = animation.instance_parts(at)
    {
        return range
            .enumerate()
            .filter_map(|(k, template)| Some((template, clock.part_id(template, Some((at, k)))?)))
            .collect();
    }
    (0..props.len())
        .filter(|&index| {
            props
                .part_origin(index)
                .is_some_and(|o| o.instance == prop_index)
        })
        .filter_map(|index| Some((index, clock.part_id(index, None)?)))
        .collect()
}
