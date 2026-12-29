//! The per-part state: reserving geometry, the part setters and queries,
//! the instances and the per-part draw state.

use crate::{
    error::RenderError,
    mesh::{DepthRule, DrawBand, PaletteMatrix, Transform},
};

use super::{
    NEXT_PART_SERIAL, PartInstance, Scene, SubjectPart,
    casters::posed_now,
    framing::merge,
    types::{
        LaterPass, PartGeometry, PartId, ReflectClass, Reflected, SiblingBound, SoftAlpha, Subject,
    },
    vis::{self, VisCells, VisPlanes},
};

impl Scene {
    /// Asks for `parts` -- the geometry the caller is about to [`Scene::load`]
    /// -- to share ONE geometry page, so the bindless record does not switch
    /// buffers between their draws
    /// ([`MeshPass::reserve_geometry`](crate::MeshPass::reserve_geometry) has the
    /// measurement). A map's props and foliage are the case.
    ///
    /// # Errors
    ///
    /// As [`MeshPass::reserve_geometry`](crate::MeshPass::reserve_geometry).
    pub fn reserve_geometry<'a>(
        &self,
        parts: impl IntoIterator<Item = PartGeometry<'a>>,
    ) -> Result<(), RenderError> {
        self.pass.reserve_geometry(parts.into_iter().map(|part| {
            // Two bytes per index: `upload_mesh` takes only `u16`.
            let indices = u64::try_from(part.indices.len()).unwrap_or(u64::MAX) >> 1;
            (part.desc, indices)
        }))
    }

    /// Poses one part, or returns it to its model transform.
    ///
    /// `palette` is **one matrix per vertex group, in group order, densely** —
    /// `eden_client::CharacterGeometry::palette` produces exactly this, and it
    /// crosses as a slice of `core` arrays so no asset type is named on either
    /// side. `None` restores the `pc.model` path, which is what an unskinned
    /// part has always taken.
    ///
    /// **Copied, not borrowed.** A [`Scene`] draws for as long as the window
    /// lives and the caller's `Vec` does not, so the palette is owned from
    /// here on, and every part's goes to the device together, once per pose
    /// ([`PaletteRows`](crate::mesh::PaletteRows)). That is one allocation per
    /// posed part per call, against a vertex re-upload if the palette rode in
    /// [`PartGeometry`] instead.
    ///
    /// # Returns whether the handle named a live part, and ignoring that is a
    /// real mistake
    ///
    /// `false` means the part is **gone** — [`Scene::clear_subject`] dropped it,
    /// which is what a chapter switch does — so the palette was discarded.
    /// A caller that holds handles across a clear and ignores this will see a
    /// character draw in its **rest pose** while its animation clock advances,
    /// and nothing else will look wrong. Serials are never reused, so `false`
    /// can never mean *"applied to the wrong part"*; that is the failure this
    /// return value exists to make visible rather than to prevent.
    pub fn set_palette(&mut self, part: PartId, palette: Option<&[PaletteMatrix]>) -> bool {
        let Some(held) = self.part_mut(part) else {
            return false;
        };
        let was_posed = posed_now(held);
        held.palette = palette.map(<[PaletteMatrix]>::to_vec);
        held.posed_bounds = false;
        let toggled = was_posed != posed_now(held);
        self.poses.changed();
        if toggled {
            self.placements_changed();
        }
        true
    }

    /// Runs the client's mip-0 cluster sway on one part (`mesh.vert`): its
    /// vertices relative to its transform's translation (the seed), weighted
    /// by texcoord set 1's `v`. Refused on a part without a normal. Returns
    /// whether the handle named a live part.
    pub fn set_sway(&mut self, part: PartId, on: bool) -> bool {
        let Some(held) = self.part_mut(part) else {
            return false;
        };
        held.mesh.set_sways(on);
        true
    }

    /// Marks `part` as a living agent's (player, NPC, pet, or
    /// an item linked to one), whose sun shadow is cut past
    /// [`crate::shadow::settings::agent_cut`] from the camera, or past the
    /// caller's own reach ([`crate::shadow::ShadowMap::set_reach`]). `false` for
    /// an unknown part.
    pub fn set_agent_caster(&mut self, part: PartId, agent: bool) -> bool {
        let Some(held) = self.part_mut(part) else {
            return false;
        };
        held.agent_caster = agent;
        true
    }

    /// Names `part`'s model `.dat` file (the shadow's
    /// refusal warning prints it; debug builds only, a release build keeps
    /// nothing). Returns whether the handle named a live part.
    #[cfg_attr(not(debug_assertions), allow(unused_variables))]
    pub fn set_model_file(&mut self, part: PartId, file: Option<u32>) -> bool {
        let Some(held) = self.part_mut(part) else {
            return false;
        };
        #[cfg(debug_assertions)]
        {
            held.model_file = file;
        }
        true
    }

    /// Puts one part in `class` of the water reflection
    /// (`Scene::record_reflection`). An instance copies its template's.
    /// Returns whether the handle named a live part.
    pub fn set_reflect_class(&mut self, part: PartId, class: ReflectClass) -> bool {
        let Some(held) = self.part_mut(part) else {
            return false;
        };
        held.reflect = class;
        true
    }

    /// Says what `part`'s half alpha is ([`SoftAlpha`]). Before
    /// [`Scene::set_dx9s`], whose pipelines follow it; an instance copies its
    /// template's. Returns whether the handle named a live part.
    pub fn set_soft_alpha(&mut self, part: PartId, soft: SoftAlpha) -> bool {
        let Some(held) = self.part_mut(part) else {
            return false;
        };
        held.soft = soft;
        // Only its own over row is a leaf's: a cut-out plant keeps the
        // pipelines of any other.
        let over = held
            .appearance
            .blend
            .is_some_and(crate::mesh::Blend::is_over);
        held.mesh.set_leaf(over && soft == SoftAlpha::Leaf);
        held.mesh.set_scattered(soft == SoftAlpha::Leaf);
        true
    }

    /// The classes `Scene::record_reflection` draws from now on
    /// ([`Reflected::ALL`] until set).
    pub const fn set_reflected(&mut self, reflected: Reflected) {
        self.reflected = reflected;
    }

    /// Whether the water reflection draws every subject (`true`)
    /// or the props and agents alone (the default; the world's).
    pub(crate) const fn set_reflect_every_subject(&mut self, every: bool) {
        self.reflect_every_subject = every;
    }

    /// Bins one part for the horizon cull (`scene::vis`): from now on it draws
    /// in [`Scene::record`] only while one of `cells` is set in the normal
    /// plane, and in the water reflection only in the reflected one. `None`
    /// (the default) is never culled. Returns whether the handle named a live
    /// part.
    pub fn set_vis_cells(&mut self, part: PartId, cells: Option<VisCells>) -> bool {
        let Some(held) = self.part_mut(part) else {
            return false;
        };
        held.vis_cells = cells;
        true
    }

    /// Whether this frame draws the water reflection: the horizon cull's
    /// `anyReflected` under the view (`MapVis::any_reflected_in`). `false`
    /// records no reflection pass; the water samples the last one
    /// (the client's water render). `true` until set.
    pub const fn set_any_reflected(&mut self, any: bool) {
        self.reflection = if any {
            vis::ReflectionPass::Record
        } else {
            vis::ReflectionPass::KeepLast
        };
    }

    /// [`Scene::set_any_reflected`]'s flag; `true` until set.
    #[must_use]
    pub const fn any_reflected(&self) -> bool {
        matches!(self.reflection, vis::ReflectionPass::Record)
    }

    /// The horizon cull's planes for the records from now on; `None` draws
    /// every part (before the first sweep, or the cull off).
    pub fn set_vis_planes(&mut self, planes: Option<VisPlanes>) {
        self.vis = planes;
    }

    /// Draws `part` with no haze, its fog factor held at 1, on both the
    /// classic and the translated path: the client's haze mode 2 for a
    /// material carrying flag `0x100`, which a model created with flag `0x80`
    /// gets. Returns whether the handle named a live part.
    pub fn set_unhazed(&mut self, part: PartId, on: bool) -> bool {
        let Some(held) = self.part_mut(part) else {
            return false;
        };
        held.mesh.set_unhazed(on);
        true
    }

    /// Lights one part as the client lights a character (`mesh.frag`): both
    /// directionals wrapped and squared, plus the zone-0 fill
    /// ([`crate::map_light::MapLighting::character_fill`]), under the map
    /// light only; `doubled` also doubles that light (the skinned mod2x:
    /// every submodel on a mod2x map). Refused on a part
    /// without a normal. An instance copies its template's. Returns whether
    /// the handle named a live part.
    pub fn set_character_light(&mut self, part: PartId, on: bool, doubled: bool) -> bool {
        let Some(held) = self.part_mut(part) else {
            return false;
        };
        held.mesh.set_character_light(on, doubled);
        true
    }

    /// Lights one part by the rig's **character zone** alone
    /// ([`crate::light::LightRig::set_character_zone`], `mesh.frag` flag bit
    /// 256): the zone's two directionals and its ambient, saturated, and none
    /// of the scene's key, ambient or omni lights — the pregame character's
    /// own light zone, which the client creates exclusive of the default
    /// zone. `doubled` doubles that light (a mod2x scene). Refused on a part
    /// without a normal. Returns whether the handle named a live part.
    pub fn set_character_zone(&mut self, part: PartId, on: bool, doubled: bool) -> bool {
        let Some(held) = self.part_mut(part) else {
            return false;
        };
        held.mesh.set_character_zone(on, doubled);
        true
    }

    /// `(parts, zone-lit parts)` of `subject` -- how many of its
    /// parts [`Scene::set_character_zone`] marked.
    #[must_use]
    pub fn character_zone_parts(&self, subject: Subject) -> (usize, usize) {
        self.parts
            .iter()
            .filter(|part| part.subject == subject)
            .fold((0, 0), |(all, zoned), part| {
                (
                    all.saturating_add(1),
                    zoned.saturating_add(usize::from(part.mesh.character_zone())),
                )
            })
    }

    /// How many of `subject`'s parts draw a texture-stage program
    /// ([`Scene::set_stages`]) rather than the legacy layer-0 draw.
    #[must_use]
    pub fn staged_parts(&self, subject: Subject) -> usize {
        self.parts
            .iter()
            .filter(|part| part.subject == subject && part.stages.is_some())
            .count()
    }

    /// Lights one part two-sided (`|N.L|` on the sun,
    /// `Lambert(abs(dot(n, -sun)))`): the mip-0 grass, whose cards
    /// are seen from both sides. Returns whether the handle named a live part.
    pub fn set_two_sided_light(&mut self, part: PartId, on: bool) -> bool {
        let Some(held) = self.part_mut(part) else {
            return false;
        };
        held.mesh.set_two_sided(on);
        true
    }

    /// Lights `part` with no directional light (the sun, the fill), ambient
    /// and omnis only: the client's material flag `0x1000`, which makes the
    /// client skip every directional slot while still summing its ambient.
    /// Returns whether the handle named a live part.
    pub fn set_no_directional_light(&mut self, part: PartId, on: bool) -> bool {
        let Some(held) = self.part_mut(part) else {
            return false;
        };
        held.mesh.set_no_directional(on);
        true
    }

    /// Lights `part` with no directional light while the shadow mode is
    /// BAKED: a scattered plant in the terrain bake's full shadow. In the
    /// other modes the ground drops the bake and the plant is lit as it is.
    /// Returns whether the handle named a live part.
    pub fn set_baked_shade(&mut self, part: PartId, on: bool) -> bool {
        let Some(held) = self.part_mut(part) else {
            return false;
        };
        held.mesh.set_baked_shade(on);
        true
    }

    /// Lights `part`'s directional light through the wrap-and-square:
    /// the client's per-draw verdict (material flag
    /// `0x800`, or shader flag bit 6 unless bits 5/23/24 preempt it), which
    /// selects its wrapping prop VS. Returns whether the handle named a live
    /// part.
    pub fn set_wrap_light(&mut self, part: PartId, on: bool) -> bool {
        let Some(held) = self.part_mut(part) else {
            return false;
        };
        held.mesh.set_wrap(on);
        true
    }

    /// OURS: marks `part`'s daylight as painted into its textures: no light
    /// reaches its stages, so its colour is scaled by the rig's
    /// [`crate::light::LightRig::painted_light`], as a translated pass's is
    /// (`dx9s::Options::painted`). Returns whether the handle named a live
    /// part.
    pub fn set_painted_light(&mut self, part: PartId, on: bool) -> bool {
        let Some(held) = self.part_mut(part) else {
            return false;
        };
        held.mesh.set_painted(on);
        true
    }

    /// Marks `part` as lit through the grass's cluster light texture: in
    /// BAKED mode its sun is times the terrain bake at the pixel (`mesh.frag`
    /// bit 128, [`Scene::set_cluster_light`]). Returns whether the part exists.
    pub fn set_cluster_lit(&mut self, part: PartId, on: bool) -> bool {
        let Some(held) = self.part_mut(part) else {
            return false;
        };
        held.mesh.set_cluster_lit(on);
        true
    }

    /// Binds the map's terrain bake as the grass's cluster light texture
    /// (`crate::MeshPass::set_cluster_light`).
    ///
    /// # Errors
    ///
    /// As `MeshPass::set_cluster_light`.
    pub fn set_cluster_light(
        &mut self,
        plate: (
            std::sync::Arc<vulkano::image::view::ImageView>,
            std::sync::Arc<vulkano::image::sampler::Sampler>,
        ),
        texgen: ([f32; 4], [f32; 4]),
    ) -> Result<(), RenderError> {
        self.pass.set_cluster_light(plate, texgen)
    }

    /// Lights `part` AFTER its layer chain (`m2x * base * GameLightSum`), the light `doubled` on a
    /// mod2x map: for a
    /// chain that never reads DIFFUSE. Returns whether the part exists.
    pub fn set_light_after_chain(&mut self, part: PartId, on: bool, doubled: bool) -> bool {
        let Some(held) = self.part_mut(part) else {
            return false;
        };
        held.mesh.set_light_after(on, doubled);
        true
    }

    /// One part's blend and alpha test, as loaded or last set; `None` for a
    /// handle that names no live part.
    #[must_use]
    pub fn part_blend_and_test(
        &self,
        part: PartId,
    ) -> Option<(Option<crate::Blend>, Option<crate::AlphaTest>)> {
        self.part(part)
            .map(|held| (held.appearance.blend, held.appearance.alpha_test))
    }

    /// One part's textured draw state as the last [`Scene::restage`] left
    /// it: its pass-0 stage program and its later passes; `None` for a dead
    /// handle. What a caller swapping one texture of a live part (a prop's
    /// `271` colour) restores.
    #[must_use]
    pub fn textured_state(
        &self,
        part: PartId,
    ) -> Option<(Option<crate::StageMaterial>, Vec<LaterPass>)> {
        self.part(part)
            .map(|held| (held.stages, held.later.clone()))
    }

    /// Gives one part a keep radius: [`Scene::record`] draws it only while
    /// the eye's horizontal (`x`, `y`; the game's up is `-z`) distance to its box
    /// centre is under `radius` — the client's scattered-prop keep test. Returns
    /// whether the handle named a live part.
    pub fn set_keep_radius(&mut self, part: PartId, radius: Option<f32>) -> bool {
        let Some(held) = self.part_mut(part) else {
            return false;
        };
        held.keep_radius = radius;
        self.placements_changed();
        true
    }

    /// Fades one part's alpha out over the last `band` units inside its keep
    /// radius ([`Scene::set_keep_radius`]): the client's cluster fade
    /// (a 768-unit band). Returns whether the handle named a live part.
    pub fn set_keep_fade(&mut self, part: PartId, band: Option<f32>) -> bool {
        let Some(held) = self.part_mut(part) else {
            return false;
        };
        held.keep_fade = band;
        self.placements_changed();
        true
    }

    /// Fades one part out over the last `band` units inside its keep radius,
    /// by the 2-D distance from the eye to its ORIGIN (the transform's
    /// translation): the client's scattered-prop far fade, whose opacity
    /// reaches the draw as `round(255 · o) / 255` through
    /// [`Scene::set_opacity`]'s route (the transparent material set below 1).
    /// Its keep test is then the ramp's end, by the same origin. Returns
    /// whether the handle named a live part.
    pub fn set_prop_fade(&mut self, part: PartId, band: Option<f32>) -> bool {
        let Some(held) = self.part_mut(part) else {
            return false;
        };
        // An unchanged band keeps the placement caches (the
        // agents' props are faded every frame; see `set_hidden`).
        #[allow(clippy::float_cmp, reason = "the value last set, compared exactly")]
        if held.prop_fade == band {
            return true;
        }
        held.prop_fade = band;
        self.placements_changed();
        true
    }

    /// OURS (the explorer): whether the map's lamps light
    /// part `part` on the stage and translated paths (`on`, the default) or
    /// not (its per-draw lamp word empty). The prop program lights a
    /// pixel from the frame's lamp block, not this word: the caller sets such
    /// a part's batch aside while its lamps are off. Returns whether the
    /// handle named a live part.
    pub fn set_part_lamps(&mut self, part: PartId, on: bool) -> bool {
        let Some(held) = self.part_mut(part) else {
            return false;
        };
        held.lamps_off = !on;
        true
    }

    /// Whether the map's lamps light part `part`
    /// ([`Scene::set_part_lamps`]); `None` for a dead handle.
    #[must_use]
    pub fn part_lamps(&self, part: PartId) -> Option<bool> {
        self.part(part).map(|held| !held.lamps_off)
    }

    /// Keeps one part loaded but neither drawn nor cast (a draw whose input
    /// the renderer does not have, e.g. a refraction prop's scene copy). An
    /// instance copy ([`Scene::load_instance`]) inherits it. Returns whether
    /// the handle named a live part.
    pub fn set_hidden(&mut self, part: PartId, hidden: bool) -> bool {
        let Some(held) = self.part_mut(part) else {
            return false;
        };
        // An unchanged flag keeps the placement caches (an
        // agent's parts are re-hidden every frame: the instanced groups and
        // the casters were rebuilt per frame, ~0.7 ms at Gadd's with agents).
        if held.hidden == hidden {
            return true;
        }
        held.hidden = hidden;
        let _ = self.casters.take();
        self.placements_changed();
        true
    }

    /// Gives `part`, uploaded with its geoset's whole index block, its three
    /// LOD ranges in that block (`(first index, count)`, LOD 0..2; a reduced
    /// LOD's count 0 hides the part at it) and draws LOD 0 from now on.
    /// `false` when the handle names no live part, LOD 0 is empty or a range
    /// leaves the block (the part then draws as before).
    pub fn set_lod_windows(&mut self, part: PartId, windows: [(u32, u32); 3]) -> bool {
        let Some(held) = self.part_mut(part) else {
            return false;
        };
        let block = held.mesh.index_block();
        let fits = windows.iter().all(|&(start, count)| {
            start
                .checked_add(count)
                .is_some_and(|end| u64::from(end) <= block.0.len())
        });
        let [lod0, _, _] = windows;
        if !fits || lod0.1 == 0 || !held.mesh.set_index_window(&block, lod0) {
            return false;
        }
        for prepared in &mut held.dx9s {
            prepared.follow_index_window(&held.mesh);
        }
        held.lod = Some(Box::new(super::PartLod {
            block,
            windows,
            current: 0,
            anchor: None,
        }));
        let _ = self.casters.take();
        self.placements_changed();
        true
    }

    /// Where [`Scene::select_lods`] measures `part`'s distance from (its
    /// model's origin) and its model's size `(radius, height)`; `None`: not
    /// selected there (its owner sets its LOD). `false` when the handle names
    /// no live part or the part has no LODs.
    pub fn set_lod_anchor(&mut self, part: PartId, anchor: Option<([f32; 3], (f32, f32))>) -> bool {
        let Some(state) = self.part_mut(part).and_then(|held| held.lod.as_deref_mut()) else {
            return false;
        };
        state.anchor = anchor;
        true
    }

    /// Every anchored part ([`Scene::set_lod_anchor`]) at the LOD `rule`
    /// picks from its squared distance to `eye` and its size; with `rule`
    /// `None` (LOD selection off), at LOD 0, a walk only when one was
    /// reduced. How many changed.
    pub fn select_lods(
        &mut self,
        eye: [f32; 3],
        rule: Option<&dyn Fn(f32, (f32, f32)) -> u8>,
    ) -> usize {
        if rule.is_none() && !self.anchored_reduced {
            return 0;
        }
        self.anchored_reduced = rule.is_some();
        let rule = rule.unwrap_or(&|_, _| 0);
        let [ex, ey, ez] = eye;
        let picks: Vec<(PartId, u8)> = self
            .parts
            .iter()
            .filter_map(|held| {
                let state = held.lod.as_deref()?;
                let ([x, y, z], size) = state.anchor?;
                let [dx, dy, dz] = [x - ex, y - ey, z - ez];
                let lod = rule(dx * dx + dy * dy + dz * dz, size).min(2);
                (lod != state.current).then_some((held.id, lod))
            })
            .collect();
        for &(part, lod) in &picks {
            let _known = self.set_part_lod(part, lod);
        }
        picks.len()
    }

    /// Draws `part`'s geoset LOD `lod` (`0..=2`, clamped) when it has them
    /// ([`Scene::set_lod_windows`]); a part without is unchanged. `false`
    /// when the handle names no live part.
    pub fn set_part_lod(&mut self, part: PartId, lod: u8) -> bool {
        let Some(held) = self.part_mut(part) else {
            return false;
        };
        let Some(state) = held.lod.as_deref_mut() else {
            return true;
        };
        let lod = lod.min(2);
        if state.current == lod {
            return true;
        }
        let Some(&window) = state.windows.get(usize::from(lod)) else {
            return true;
        };
        if !held.mesh.set_index_window(&state.block, window) {
            return true;
        }
        state.current = lod;
        for prepared in &mut held.dx9s {
            prepared.follow_index_window(&held.mesh);
        }
        let _ = self.casters.take();
        self.placements_changed();
        true
    }

    /// Whether one part is [`Scene::set_hidden`]; `None` when the handle
    /// names no live part.
    #[must_use]
    pub fn is_hidden(&self, part: PartId) -> Option<bool> {
        self.part(part).map(|held| held.hidden)
    }

    /// One part's stage program and its later and translated-later pass
    /// counts, for a caller's test of what it restaged; `None` when the
    /// handle names no live part. Test support only.
    #[cfg(feature = "test-support")]
    #[must_use]
    pub fn part_program(
        &self,
        part: PartId,
    ) -> Option<(Option<crate::StageProgram>, usize, usize)> {
        self.part(part).map(|held| {
            (
                held.stages.map(|s| s.program),
                held.later.len(),
                held.translated_later.len(),
            )
        })
    }

    /// Poses one part **and moves its box with the pose**, so it is culled
    /// where the palette puts it (map props);
    /// [`Scene::set_palette`] leaves a posed part uncullable instead.
    ///
    /// Reuses the part's palette allocation and finds it by binary search:
    /// serials are pushed in order and [`Scene::clear_subject`] keeps it. The
    /// return is [`Scene::set_palette`]'s.
    pub fn set_posed(
        &mut self,
        part: PartId,
        palette: &[PaletteMatrix],
        min: [f32; 3],
        max: [f32; 3],
    ) -> bool {
        let Some(held) = self.part_mut(part) else {
            return false;
        };
        let was_posed = posed_now(held);
        let slot = held.palette.get_or_insert_with(Vec::new);
        slot.clear();
        slot.extend_from_slice(palette);
        held.bounds = (min, max);
        held.posed_bounds = true;
        // An instanced part's own box is its first placement.
        let instanced = !held.instances.is_empty();
        if instanced {
            let _ = held.cells.take();
        }
        let moved = instanced || was_posed != posed_now(held);
        self.poses.changed();
        if moved {
            self.placements_changed();
        }
        true
    }

    /// Moves one loaded part to `transform` with its new world
    /// box `(min, max)` (e.g. a pregame shadow decal scaled to the character).
    /// Its culling cells and the shadow casters are rebuilt. Returns whether
    /// the handle named a live part.
    pub fn set_transform(
        &mut self,
        part: PartId,
        transform: Transform,
        min: [f32; 3],
        max: [f32; 3],
    ) -> bool {
        let Some(held) = self.part_mut(part) else {
            return false;
        };
        held.transform = transform;
        held.bounds = (min, max);
        held.cells = std::sync::OnceLock::new();
        let subject = held.subject;
        let _ = self.casters.take();
        self.placements_changed();
        if let Some((_, box_)) = self.bounds.iter_mut().find(|(held, _)| *held == subject) {
            merge(box_, min, max);
        }
        true
    }

    /// Another draw of `of`'s geometry -- the same device buffers, no second
    /// upload -- with its own handle, transform and box, and `of`'s
    /// appearance, draw state and stages. One upload per model, one draw per
    /// placed instance. `None` when `of` is gone.
    pub fn load_instance(
        &mut self,
        of: PartId,
        transform: Transform,
        min: [f32; 3],
        max: [f32; 3],
    ) -> Option<PartId> {
        let mut copy = self.part_mut(of)?.clone();
        copy.id = PartId(NEXT_PART_SERIAL.fetch_add(1, std::sync::atomic::Ordering::Relaxed));
        copy.instances = Vec::new();
        copy.cells = std::sync::OnceLock::new();
        // Its own placement: binned again by its caller, else never culled.
        copy.vis_cells = None;
        copy.palette = None;
        copy.posed_bounds = false;
        copy.sort_bound = None;
        copy.transform = transform;
        copy.bounds = (min, max);
        let (id, subject) = (copy.id, copy.subject);
        self.parts.push(copy);
        self.live_atlases = None;
        let _ = self.casters.take();
        self.placements_changed();
        if let Some((_, held)) = self.bounds.iter_mut().find(|(held, _)| *held == subject) {
            merge(held, min, max);
        }
        Some(id)
    }

    /// Another placement of `of`, drawn as an INSTANCE of it: one record
    /// draws the part's visible placements with one command (with the OIT
    /// pair on; one draw each without it). Its own transform and box; `of`'s
    /// everything else. **Never cast** into the sun shadow (the grass: a
    /// blended part casts nothing). Returns whether `of` named a live part.
    pub fn add_instance(
        &mut self,
        of: PartId,
        transform: Transform,
        min: [f32; 3],
        max: [f32; 3],
    ) -> bool {
        let Some(held) = self.part_mut(of) else {
            return false;
        };
        held.instances.push(PartInstance {
            transform,
            bounds: (min, max),
        });
        let _ = held.cells.take();
        let subject = held.subject;
        self.placements_changed();
        if let Some((_, held)) = self.bounds.iter_mut().find(|(held, _)| *held == subject) {
            merge(held, min, max);
        }
        true
    }

    /// The live part `part` names, by binary search on the serial: every
    /// push takes the next serial and [`Scene::clear_subject`]'s `retain`
    /// keeps the order. A linear search here made a map load's setters
    /// quadratic (up to ~5 s on one measured map).
    pub(super) fn part_mut(&mut self, part: PartId) -> Option<&mut SubjectPart> {
        let at = self
            .parts
            .binary_search_by_key(&part.0, |held| held.id.0)
            .ok()?;
        self.parts.get_mut(at)
    }

    /// [`Scene::part_mut`], shared.
    pub(super) fn part(&self, part: PartId) -> Option<&SubjectPart> {
        let at = self
            .parts
            .binary_search_by_key(&part.0, |held| held.id.0)
            .ok()?;
        self.parts.get(at)
    }

    /// Sets one part's depth rule and render-queue band, the two halves of a
    /// material's draw state that are not in [`PartAppearance`](super::types::PartAppearance).
    ///
    /// **A setter rather than `PartAppearance` fields**, so every existing
    /// `Scene::load` caller keeps compiling and draws exactly as before
    /// ([`DepthRule::OPAQUE`], [`DrawBand::OPAQUE`]) until it resolves a
    /// material's rule. Both are the caller's, resolved from the material;
    /// nothing here can derive them.
    ///
    /// Returns whether `part` named a live part, as [`Scene::set_palette`]
    /// does, for the same reason.
    pub fn set_draw_state(&mut self, part: PartId, depth: DepthRule, band: DrawBand) -> bool {
        let Some(held) = self.part_mut(part) else {
            return false;
        };
        let rewritten = held.depth.write != depth.write;
        held.depth = depth;
        held.band = band;
        if rewritten {
            // A character's see-through part casts by it.
            let _ = self.casters.take();
            self.placements_changed();
        }
        true
    }

    /// Sets one part's texture-stage program, or `None` for the legacy layer-0
    /// draw. The caller's, resolved from the material. Returns whether `part`
    /// named a live part, as [`Scene::set_draw_state`] does.
    pub fn set_stages(&mut self, part: PartId, stages: Option<crate::StageMaterial>) -> bool {
        let Some(held) = self.part_mut(part) else {
            return false;
        };
        // A per-frame UV re-stage (`Scene::restage`) keeps the textures.
        let textures = |stages: Option<&crate::StageMaterial>| stages.map(|s| s.textures);
        let retextured = textures(held.stages.as_ref()) != textures(stages.as_ref());
        held.stages = stages;
        if retextured {
            self.live_atlases = None;
        }
        true
    }

    /// Sets one part's later passes: each draws the part's geometry again right
    /// after pass 0, in order. Empty for a single-pass material. Only pass 0
    /// casts a shadow. Returns whether `part` named a live part.
    pub fn set_later_passes(&mut self, part: PartId, passes: Vec<LaterPass>) -> bool {
        let Some(held) = self.part_mut(part) else {
            return false;
        };
        let retextured = !held
            .later
            .iter()
            .map(|pass| pass.stages.textures)
            .eq(passes.iter().map(|pass| pass.stages.textures));
        let multiplies = |pass: &LaterPass| pass.blend.is_some_and(crate::dx9s::vertex::multiplies);
        held.mesh.set_layered(passes.iter().any(multiplies));
        held.later = passes;
        if retextured {
            self.live_atlases = None;
        }
        true
    }

    /// Passes drawn on the stage path right behind `part`'s
    /// translated `DX9S` passes (a blob part's hover glow, the client's
    /// effect-material pass 1), only while those are drawn; empty
    /// for none. Apart from [`Scene::set_later_passes`], which belong to the
    /// part's own stage program. Returns whether `part` named a live part.
    pub fn set_translated_later_passes(&mut self, part: PartId, passes: Vec<LaterPass>) -> bool {
        let Some(held) = self.part_mut(part) else {
            return false;
        };
        let retextured = !held
            .translated_later
            .iter()
            .map(|pass| pass.stages.textures)
            .eq(passes.iter().map(|pass| pass.stages.textures));
        held.translated_later = passes;
        if retextured {
            self.live_atlases = None;
        }
        true
    }

    /// [`Scene::set_stages`] and, when `later` is not empty,
    /// [`Scene::set_later_passes`] in one call: what a load maps and what a
    /// per-frame UV re-stage rewrites, so neither can drop the later passes.
    /// Returns whether `part` named a live part.
    pub fn restage(
        &mut self,
        part: PartId,
        stages: Option<crate::StageMaterial>,
        later: Vec<LaterPass>,
    ) -> bool {
        let live = self.set_stages(part, stages);
        if !later.is_empty() {
            let _ = self.set_later_passes(part, later);
        }
        live
    }

    /// Sets one part's own bound for the order among its siblings
    /// ([`SiblingBound`]); `None` puts it before the keyed ones on a distance
    /// tie, in the caller's order.
    /// Returns whether `part` named a live part.
    pub fn set_sibling_bound(&mut self, part: PartId, bound: Option<SiblingBound>) -> bool {
        self.part_mut(part)
            .map(|held| held.sibling = bound)
            .is_some()
    }

    /// Sets the bound (world space) one part is ordered by among all of a band
    /// drawn back to front, for a part drawn on its own (a map prop's):
    /// the nearer its nearest point, the later it draws. `None` takes the
    /// sphere round its box. Returns whether `part` named a live part.
    pub fn set_sort_bound(&mut self, part: PartId, bound: Option<SiblingBound>) -> bool {
        self.part_mut(part)
            .map(|held| held.sort_bound = bound)
            .is_some()
    }

    /// Sets one part's face-cull mode, resolved by the caller from the
    /// material. Returns whether `part` named a
    /// live part.
    pub fn set_cull(&mut self, part: PartId, cull: crate::FaceCull) -> bool {
        let live = self.part_mut(part).map(|held| held.cull = cull).is_some();
        // The camera prepass keeps its draws by it.
        self.placements_changed();
        live
    }

    /// Whether one part casts into the sun shadow map (default `true`; map
    /// foliage keeps it). The caller knows which parts must
    /// not cast. Returns whether `part` named a live part.
    pub fn set_casts_shadow(&mut self, part: PartId, casts: bool) -> bool {
        let live = self
            .part_mut(part)
            .map(|held| held.casts_shadow = casts)
            .is_some();
        let _ = self.casters.take();
        self.placements_changed();
        live
    }

    /// Whether Day and Night's finish leaves one part the colour it is drawn
    /// in (default `false`): a sign for the player, not a thing of the world.
    /// Returns whether `part` named a live part.
    pub fn set_keeps_colour(&mut self, part: PartId, keeps: bool) -> bool {
        self.part_mut(part)
            .map(|held| held.keeps_colour = keeps)
            .is_some()
    }

    /// Sets the per-stage clamp the next record packs
    /// ([`MeshPass::set_stage_clamp`](crate::MeshPass::set_stage_clamp)): the Options window's
    /// row, live.
    pub const fn set_stage_clamp(&mut self, clamp: crate::StageClamp) {
        self.pass.set_stage_clamp(clamp);
    }
}
