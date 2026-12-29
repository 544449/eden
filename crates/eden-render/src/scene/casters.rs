//! The scene's shadow casters: the cached caster lists and the casters,
//! translucent groups and occluders the shadow map draws.

use crate::{
    error::RenderError,
    mesh::Transform,
    shadow::{
        caster::{Gathered, IN_VIEW, SunWalk, Takers, ViewWalk, box_bit},
        cull::AgentCut,
    },
};

use super::{
    Bounds, Scene, SubjectPart, cells, dx9s, record,
    types::{PartId, ReflectClass, Subject},
};

/// Whether a casting part may be culled against the light box: a rigid part,
/// or a posed one whose box follows its pose (`Scene::set_posed`); a part
/// posed through `set_palette` is never culled, as the colour pass never
/// culls it.
const fn caster_cullable(part: &SubjectPart) -> bool {
    part.palette.is_none() || part.posed_bounds
}

/// Whether a part casts through a palette this frame: an empty palette draws
/// rigid (`PaletteRows::window`).
pub(super) fn posed_now(part: &SubjectPart) -> bool {
    part.palette
        .as_ref()
        .is_some_and(|palette| !palette.is_empty())
}

/// A blend casts through the transmittance map: "over", straight or
/// premultiplied. Additive rows never darken (`transparent_additive`).
pub(super) const fn translucent_blend(blend: crate::Blend) -> bool {
    use crate::BlendFactor::{InvSrcAlpha, One, SrcAlpha};
    matches!((blend.src, blend.dst), (SrcAlpha | One, InvSrcAlpha))
}

/// Whether `part` is a character's, an agent's in a map included.
const fn is_character(part: &SubjectPart) -> bool {
    matches!(part.subject, Subject::Character | Subject::Agents)
}

/// The offset of the mesh UV set that `part`'s base texture is read at, the
/// first stage's; the first set where it names none.
fn base_uv(part: &SubjectPart) -> Option<u32> {
    let stage = part
        .stages
        .as_ref()
        .and_then(|s| s.program.stages().first());
    let set = match stage.map(|stage| stage.tex_coord) {
        Some(crate::StageTexCoord::Uv(set)) => set,
        _ => 0,
    };
    part.mesh.texcoord_offset(u32::from(set))
}

/// **OURS**: the alpha a translucent caster's texel needs to cast
/// into the depth map when tinted shadows are off and it has no alpha test of
/// its own: any texel the colour pass draws at all (the client's transparent
/// draws test the same `1/255`). A leaf card's clear texels stay holes; glass,
/// faint as it is, casts solid.
pub(crate) const SOLID_REFERENCE: f32 = 1.0 / 255.0;

/// The cast-eligible parts' indices in [`Scene::parts`](Scene), in part
/// order: those that cast into the depth map ([`Scene::shadow_casters`]'
/// rule) and the translucent ones ([`translucent_blend`]). Disjoint: an
/// identity blend writes `ZERO` to the destination, a translucent one
/// `INV_SRC_ALPHA`.
///
/// **OURS**: a character's translucent part that writes no depth (smoke, a
/// see-through card) casts nothing.
/// Source: GWToolbox++ `Windows/GwForever/MapModels.cpp` (MIT).
#[derive(Debug, Default)]
pub(super) struct CasterLists {
    opaque: Vec<usize>,
    translucent: Vec<usize>,
    /// The parts' outside-prepass marks follow these lists
    /// ([`Scene::mark_prepass`]).
    marked: std::sync::atomic::AtomicBool,
}

/// The fewest translucent caster parts worth waking the render
/// workers for in [`Scene::translucent_groups_where`].
const WORKERS_MIN_TRANSLUCENT: usize = 16;

/// The caster parts per render-worker job in [`Scene::gather`].
pub(super) const GATHER_CHUNK: usize = 256;

/// The fewest caster parts worth waking the workers for; of the posed ones
/// where a walk takes those alone and only filters the rest.
const WORKERS_MIN_OPAQUE: usize = 2 * GATHER_CHUNK;

/// One placement a part casts from: its model and world box.
pub(super) type CasterPlace = (Transform, Bounds);

/// How [`Scene::gather`] cuts a part's texels.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Cut {
    /// By its own alpha test.
    Own,
    /// As [`Scene::cloth_caster`]; a part that writes no depth is left out.
    Cloth,
    /// As [`Scene::solid_caster`].
    Solid,
}

/// Every placement of a casting part: itself, then each of its instances
/// ([`Scene::add_instance`], the grass), as the colour pass draws them.
fn caster_places(part: &SubjectPart) -> impl Iterator<Item = CasterPlace> + '_ {
    std::iter::once((part.transform, part.bounds))
        .chain(part.instances.iter().map(|i| (i.transform, i.bounds)))
}

impl SubjectPart {
    /// Whether [`Scene::set_opacity`] has it under 1: seen through.
    pub(super) fn faded(&self) -> bool {
        self.opacity < 1.0
    }
}

impl CasterLists {
    /// The marks are redone at the next [`Scene::mark_prepass`].
    pub(super) fn unmark(&mut self) {
        *self.marked.get_mut() = false;
    }
}

impl Scene {
    /// Binds a sun shadow map to every prop receiver.
    ///
    /// # Errors
    ///
    /// As [`MeshPass::set_shadow`](crate::MeshPass::set_shadow).
    pub fn set_shadow(&mut self, shadow: &crate::shadow::ShadowMap) -> Result<(), RenderError> {
        if let Some(dx9s) = self.dx9s.as_mut() {
            dx9s.set_shadow(&shadow.receiver())?;
        }
        self.pass.set_shadow(shadow.receiver())
    }

    /// The parts that cast into the sun shadow map: unblended parts; cut-outs through the
    /// alpha-tested caster; posed parts through their palette.
    ///
    /// Blended rows do not cast: a blended row would cast only when it is
    /// non-additive over an OPAQUE texture, which a part does not carry --
    /// a missing shadow, never a wrong one. Billboards are not told apart yet.
    ///
    /// **`ONE / ZERO` is not blending** ([`crate::Blend::is_identity`]): the
    /// client's alpha-test cut-outs carry it (leaves, fences, grates) and cast
    /// through their test like an unblended part.
    #[must_use]
    pub fn shadow_casters(&self) -> Vec<crate::shadow::caster::ShadowCaster<'_>> {
        self.caster_parts()
            .flat_map(|part| caster_places(part).map(move |place| (part, place)))
            .map(|(part, place)| self.shadow_caster(part, place))
            .collect()
    }

    /// The parts `ids` name, one placement each: an agent's
    /// accurate shadow silhouette ([`crate::agent_shadow`]).
    ///
    /// **A blended part casts too.** In the client's accurate shadow every pass
    /// lands white by its own blend and test, so an `SRCALPHA / INVSRCALPHA`
    /// armour pass covers as an opaque one. The silhouette here has no texture
    /// (`agent_shadow`), so such a part casts whole. Only a translated part with
    /// no colour pass, or a test nothing passes, casts nothing.
    #[must_use]
    pub fn shadow_casters_of(
        &self,
        ids: &[PartId],
    ) -> Vec<crate::shadow::caster::ShadowCaster<'_>> {
        ids.iter()
            .filter_map(|&id| self.part(id))
            .filter(|part| {
                part.casts_shadow
                    && !part.hidden
                    && self
                        .dx9s_caster(part)
                        .is_none_or(|rule| !matches!(rule.cut, dx9s::CasterCut::Nothing))
            })
            .map(|part| self.shadow_caster(part, (part.transform, part.bounds)))
            .collect()
    }

    /// [`Scene::shadow_casters`], built only for the casters `frame`'s box
    /// can see (an uncullable posed part always): the per-frame list, so a
    /// map's thousands of off-box casters cost a box test each and no
    /// caster. Returns them and how many it left out, the count
    /// [`ShadowStats::culled`](crate::shadow::caster::ShadowStats::culled) reports.
    /// The list of casting parts is kept across frames and rebuilt only when
    /// a part is loaded, dropped or its cast flag changes.
    #[must_use]
    pub fn shadow_casters_in(
        &self,
        frame: &crate::shadow::uniform::ShadowFrame,
    ) -> (Vec<crate::shadow::caster::ShadowCaster<'_>>, u32) {
        self.shadow_casters_in_any(std::slice::from_ref(frame))
    }

    /// [`Scene::shadow_casters`] built only for the placements whose world
    /// box `seen` keeps (an uncullable posed part always): the contact
    /// prepass's list, culled to the camera BEFORE a caster is built rather
    /// than building every placement of every part each frame (95k on a grass
    /// map) and culling them in the record. A part under opacity 1
    /// ([`Scene::set_opacity`]) is left out: what is seen through it is not
    /// hidden.
    #[must_use]
    pub fn shadow_casters_where(
        &self,
        seen: impl Fn(([f32; 3], [f32; 3])) -> bool + Sync,
    ) -> Vec<crate::shadow::caster::ShadowCaster<'_>> {
        let view = ViewWalk {
            posed_only: false,
            seen: &seen,
        };
        self.gather_casters(None, Some(view), None).casters
    }

    /// The casters of the camera's prepass (`view`,
    /// [`Scene::shadow_casters_where`]) and of the sun's boxes (`sun`,
    /// [`Scene::shadow_casters_split`]) in one walk, each with who takes it.
    /// With an `eye`, only the placements the record draws, inside the part's
    /// keep radius ([`record::within_keep`]).
    pub(crate) fn gather_casters(
        &self,
        eye: Option<[f32; 3]>,
        view: Option<ViewWalk<'_>>,
        sun: Option<SunWalk<'_>>,
    ) -> Gathered<'_> {
        self.gather(&self.caster_lists().opaque, eye, (view, sun), Cut::Own)
    }

    /// OURS: the see-through casters ([`translucent_blend`]) that write depth,
    /// gathered for `view` from `eye` (`None`: however far): what Day and
    /// Night's finish and glow take for a surface of its own. Each is cut as
    /// [`Scene::cloth_caster`] says.
    pub(crate) fn cloth_casters(&self, eye: Option<[f32; 3]>, view: ViewWalk<'_>) -> Gathered<'_> {
        let list = &self.caster_lists().translucent;
        self.gather(list, eye, (Some(view), None), Cut::Cloth)
    }

    /// [`Scene::shadow_casters_in`] for several boxes (the cascades): a
    /// part any of them sees.
    #[must_use]
    pub fn shadow_casters_in_any(
        &self,
        frames: &[crate::shadow::uniform::ShadowFrame],
    ) -> (Vec<crate::shadow::caster::ShadowCaster<'_>>, u32) {
        let (casters, [rigid, posed]) = self.shadow_casters_split(frames, (None, None), false);
        (casters, rigid.saturating_add(posed))
    }

    /// [`Scene::shadow_casters_in_any`], counting the rigid and the posed
    /// parts' left-out placements apart; `posed_only` leaves the rigid parts
    /// out (the shadow pass kept their lists).
    ///
    /// With an `eye`, only the placements the record draws, inside the
    /// part's keep radius (only what the frame draws); the rest count as left
    /// out, as do the living agents `agents` drops.
    pub(crate) fn shadow_casters_split(
        &self,
        frames: &[crate::shadow::uniform::ShadowFrame],
        (eye, agents): (Option<[f32; 3]>, Option<AgentCut>),
        posed_only: bool,
    ) -> (Vec<crate::shadow::caster::ShadowCaster<'_>>, [u32; 2]) {
        let sun = SunWalk {
            posed_only,
            frames,
            agents,
        };
        let gathered = self.gather_casters(eye, None, Some(sun));
        (gathered.casters, gathered.culled)
    }

    /// **OURS** (tinted shadows off): the translucent casters
    /// ([`translucent_blend`]) as depth casters, culled as
    /// [`Scene::shadow_casters_split`]'s, each cut at its own alpha test, or
    /// where it has none at [`SOLID_REFERENCE`]: a leaf card keeps its holes,
    /// glass casts solid, nothing is tinted. The client gives them no shadow.
    pub(crate) fn translucent_depth_casters(
        &self,
        eye: Option<[f32; 3]>,
        sun: SunWalk<'_>,
    ) -> Gathered<'_> {
        let list = &self.caster_lists().translucent;
        self.gather(list, eye, (None, Some(sun)), Cut::Solid)
    }

    /// The walk of [`Scene::gather_casters`] over the caster parts `list`,
    /// each cut by `cut`.
    fn gather(
        &self,
        list: &[usize],
        eye: Option<[f32; 3]>,
        (view, sun): (Option<ViewWalk<'_>>, Option<SunWalk<'_>>),
        cut: Cut,
    ) -> Gathered<'_> {
        // Each frame's test widened once, each box once; a loop
        // rather than one `flat_map` chain, whose per-part iterator state was
        // moved (memcpy) for every part.
        let tests: Vec<(Takers, crate::shadow::cull::FrameTest)> = sun
            .iter()
            .flat_map(|sun| sun.frames)
            .enumerate()
            .map(|(c, frame)| (box_bit(c), crate::shadow::cull::FrameTest::of(frame)))
            .collect();
        let every_box = tests.iter().fold(0, |bits, (bit, _)| bits | bit);
        let rigid = view.is_some_and(|v| !v.posed_only) || sun.is_some_and(|s| !s.posed_only);
        // A walk of the posed parts alone is worth it by their number.
        let many = || {
            let posed = self.poses.frame(self.pass.device(), &self.parts);
            rigid || posed.is_ok_and(|posed| posed.parts() >= WORKERS_MIN_OPAQUE)
        };
        // Over chunks of the list on the render workers,
        // concatenated in part order with the counts summed: the same list
        // and counts on any number of threads.
        let chunks: Vec<&[usize]> = list.chunks(GATHER_CHUNK).collect();
        let workers = self
            .pass
            .device()
            .workers()
            .filter(|_| list.len() >= WORKERS_MIN_OPAQUE && many());
        let gathered = crate::render_workers::map_on(workers, &chunks, |chunk| {
            let mut out = Gathered::default();
            for part in chunk.iter().filter_map(|&at| self.parts.get(at)) {
                let posed = posed_now(part);
                let view = view.filter(|view| {
                    (posed || !view.posed_only)
                        && !part.faded()
                        && (cut != Cut::Cloth || self.writes_depth(part))
                });
                let sun = sun.filter(|sun| posed || !sun.posed_only);
                if view.is_none() && sun.is_none() {
                    continue;
                }
                let slot = std::cell::Cell::new(0_u32);
                let count = |n: usize| {
                    slot.set(
                        slot.get()
                            .saturating_add(u32::try_from(n).unwrap_or(u32::MAX)),
                    );
                };
                let cullable = caster_cullable(part);
                let takers = |(min, max): Bounds| -> Takers {
                    let in_view = view.is_some_and(|v| !cullable || (v.seen)((min, max)));
                    let in_boxes = if sun.is_none() {
                        0
                    } else if cullable {
                        let boxed = crate::shadow::cull::WideBox::of(min, max);
                        let kept = tests.iter().filter(|(_, test)| test.keeps(&boxed));
                        kept.fold(0, |bits, (bit, _)| bits | bit)
                    } else {
                        every_box
                    };
                    in_boxes | if in_view { IN_VIEW } else { 0 }
                };
                let cell = |bounds: Bounds| {
                    eye.is_none_or(|eye| cells::keep_reaches(eye, part.keep_radius, bounds))
                        && takers(bounds) != 0
                };
                // A living agent past the distance.
                let far = sun.and_then(|sun| sun.agents).filter(|_| part.agent_caster);
                let mut base = None;
                for place in part.places_in_near(eye, cell, count) {
                    let mut taken = 0;
                    if eye.is_none_or(|eye| record::within_keep(eye, part.keep_radius, place.1)) {
                        taken = takers(place.1);
                    }
                    if far.is_some_and(|far| far.drops(place.1)) {
                        taken &= IN_VIEW;
                    }
                    if taken & !IN_VIEW == 0 {
                        count(1);
                    }
                    if taken == 0 {
                        continue;
                    }
                    if base.is_none() {
                        base = match cut {
                            Cut::Own => None,
                            Cut::Cloth => Some(self.cloth_caster(part, place)),
                            Cut::Solid => Some(self.solid_caster(part, place)),
                        };
                    }
                    out.casters
                        .push(self.shadow_caster_again(&mut base, part, place));
                    out.takers.push(taken);
                }
                if sun.is_some()
                    && let Some(total) = out.culled.get_mut(usize::from(posed))
                {
                    *total = total.saturating_add(slot.get());
                }
            }
            out
        });
        let mut all = Gathered::default();
        let total = gathered.iter().map(|chunk| chunk.casters.len()).sum();
        all.casters.reserve_exact(total);
        all.takers.reserve_exact(total);
        for chunk in gathered {
            all.extend(chunk);
        }
        all
    }

    /// The translucent casters: the blended "over" parts that
    /// cast (blended, not additive, a base texture and a mesh UV), every placement, the texture as
    /// the cut-out (`mode` 0
    /// without an alpha test). They write the transmittance map, not depth.
    /// One group per part: its caster once, its placements as instances.
    #[must_use]
    pub(crate) fn translucent_groups(&self) -> Vec<crate::shadow::caster::TranslucentGroup<'_>> {
        self.translucent_groups_where((None, None), |_| true, false)
    }

    /// [`Scene::translucent_groups`] holding only the placements whose world
    /// box `seen` keeps (an uncullable posed part always) and, with an `eye`,
    /// that the record would draw (inside the part's keep radius, the grass'
    /// draw distance): the per-frame list, culled BEFORE it is built. A grass
    /// map's blended cards are ~93,500 placements. `Eden
    /// choice:` a card the frame does not draw casts nothing, nor a living
    /// agent `agents` drops. `posed_only`
    /// leaves the rigid parts out (the shadow pass kept their lists).
    #[must_use]
    pub(crate) fn translucent_groups_where(
        &self,
        (eye, agents): (Option<[f32; 3]>, Option<AgentCut>),
        seen: impl Fn(([f32; 3], [f32; 3])) -> bool + Sync,
        posed_only: bool,
    ) -> Vec<crate::shadow::caster::TranslucentGroup<'_>> {
        let seen = &seen;
        // The candidates from the cross-frame list (it walked all
        // ~362k parts every frame at map 289960), each part's placements on
        // the render workers; collected in part order, so the groups are the
        // same on any number of threads.
        let candidates: Vec<(usize, &SubjectPart)> = self
            .caster_lists()
            .translucent
            .iter()
            .filter_map(|&at| self.parts.get(at).map(|part| (at, part)))
            .filter(|(_, part)| !posed_only || posed_now(part))
            .collect();
        let workers = self
            .pass
            .device()
            .workers()
            .filter(|_| candidates.len() >= WORKERS_MIN_TRANSLUCENT);
        crate::render_workers::map_on(workers, &candidates, |&(order, part)| {
            let cut = agents.filter(|_| part.agent_caster);
            let cell = move |bounds: Bounds| {
                eye.is_none_or(|eye| cells::keep_reaches(eye, part.keep_radius, bounds))
                    && (!caster_cullable(part) || seen(bounds))
            };
            let places: Vec<_> = part
                .places_in_near(eye, cell, |_| {})
                .filter(|&(_, bounds)| {
                    eye.is_none_or(|eye| record::within_keep(eye, part.keep_radius, bounds))
                        && (!caster_cullable(part) || seen(bounds))
                        && cut.is_none_or(|cut| !cut.drops(bounds))
                })
                .map(|(transform, bounds)| (transform.to_col_major_4x4(), bounds))
                .collect();
            let &(model, bounds) = places.first()?;
            let mut caster = self.shadow_caster(part, (part.transform, bounds));
            caster.model = model;
            if caster.cutout.is_none() {
                let uv_offset = base_uv(part)?;
                let atlas = part.appearance.atlas?;
                let (texture, sampler) = self.pass.atlas_view(atlas)?;
                caster.cutout = Some(crate::shadow::caster::ShadowCutout {
                    texture,
                    sampler,
                    uv_offset,
                    mode: 0.0,
                    reference: 0.0,
                    alpha_scale: 1.0,
                    settled: self.pass.atlas_settled(atlas),
                });
            }
            Some(crate::shadow::caster::TranslucentGroup {
                order,
                caster,
                places,
                // A character's layer absorbs (`agent_shadow`'s
                // white-fogged coverage); the colour is the props'.
                coloured: !is_character(part),
            })
        })
        .into_iter()
        .flatten()
        .collect()
    }

    /// What keeps the sky off the ground, inside
    /// `frame`: the casting parts ([`Scene::shadow_casters_split`]'s rules,
    /// every placement in the box) **less the generated foliage**
    /// ([`ReflectClass::Foliage`]: grass and plants do not keep the ground
    /// dry; the near ground under its tufts read as sheltered) **and the
    /// posed and character parts** (a character does not either).
    #[must_use]
    pub(crate) fn occlusion_casters(
        &self,
        frame: &crate::shadow::uniform::ShadowFrame,
    ) -> Vec<crate::shadow::caster::ShadowCaster<'_>> {
        self.caster_parts()
            .filter(|part| {
                !posed_now(part)
                    && part.reflect != ReflectClass::Foliage
                    && part.subject != Subject::Character
                    && !part.agent_caster
            })
            .flat_map(|part| {
                let seen =
                    move |(min, max): Bounds| !caster_cullable(part) || frame.overlaps(min, max);
                part.places_in(seen, |_| {})
                    .filter(move |&(_, bounds)| seen(bounds))
                    .map(move |place| (part, place))
            })
            .map(|(part, place)| self.shadow_caster(part, place))
            .collect()
    }

    /// OURS (`CUTOUT_SHELTER`): the occlusion
    /// maps' canopy inside `frame`: the casting parts that are cut out (an
    /// alpha test) or blended (the translucent list), tree crowns' leaf
    /// cards, posed or not (a swaying crown is posed while it animates), less
    /// the characters and the living agents; of the generated foliage ([`ReflectClass::Foliage`]:
    /// a forest map's trees are foliage too) only the placements at least
    /// `foliage_height` world units tall (a tree, not a grass tuft). Each cut
    /// at its own alpha test, or at half its texel's alpha when it has none
    /// (`Eden choice`).
    #[must_use]
    pub(crate) fn canopy_casters(
        &self,
        frame: &crate::shadow::uniform::ShadowFrame,
        foliage_height: f32,
    ) -> Vec<crate::shadow::caster::ShadowCaster<'_>> {
        let lists = self.caster_lists();
        lists
            .opaque
            .iter()
            .chain(&lists.translucent)
            .filter_map(|&at| self.parts.get(at))
            // Nor the living agents (Subject::Agents, posed): their cut-out and
            // blended parts (hair, fringes) kept a dry spot under them, left
            // behind as they moved until the map's next draw.
            .filter(|part| part.subject != Subject::Character && !part.agent_caster)
            .flat_map(|part| {
                let seen =
                    move |(min, max): Bounds| !caster_cullable(part) || frame.overlaps(min, max);
                let tall = move |(min, max): Bounds| {
                    part.reflect != ReflectClass::Foliage || max[2] - min[2] >= foliage_height
                };
                part.places_in(seen, |_| {})
                    .filter(move |&(_, bounds)| seen(bounds) && tall(bounds))
                    .map(move |place| (part, place))
            })
            .filter_map(|(part, place)| {
                let mut caster = self.shadow_caster(part, place);
                if caster.cutout.is_none() {
                    // An opaque-list part with no alpha test is a roof.
                    if !self.caster_blend(part).is_some_and(translucent_blend) {
                        return None;
                    }
                    let atlas = part.appearance.atlas?;
                    let (texture, sampler) = self.pass.atlas_view(atlas)?;
                    caster.cutout = Some(crate::shadow::caster::ShadowCutout {
                        texture,
                        sampler,
                        uv_offset: base_uv(part)?,
                        mode: 1.0,
                        reference: 0.5,
                        alpha_scale: 1.0,
                        settled: self.pass.atlas_settled(atlas),
                    });
                }
                Some(caster)
            })
            .collect()
    }

    /// Marks each part the camera prepass does not
    /// draw ([`crate::mesh::GpuMesh::set_outside_prepass`]), once per build
    /// of the caster lists and after a part's opacity crossed 1: the prepass
    /// draws the opaque casters at full opacity (`shadow::record`'s
    /// `shadow_casters_where_posed`), so every other part (a blended cape or
    /// hair, a faded part, a part that casts nothing) is outside it.
    pub(crate) fn mark_prepass(&mut self) {
        let inside = {
            let lists = self.caster_lists();
            if lists
                .marked
                .swap(true, std::sync::atomic::Ordering::Relaxed)
            {
                return;
            }
            let mut inside = vec![false; self.parts.len()];
            for &at in &lists.opaque {
                if let Some(slot) = inside.get_mut(at) {
                    *slot = true;
                }
            }
            inside
        };
        for (part, inside) in self.parts.iter_mut().zip(inside) {
            let inside = inside && !part.faded();
            part.mesh.set_outside_prepass(!inside);
        }
    }

    /// The parts that cast, from the cross-frame index list.
    pub(super) fn caster_parts(&self) -> impl Iterator<Item = &SubjectPart> + '_ {
        self.caster_lists()
            .opaque
            .iter()
            .filter_map(|&at| self.parts.get(at))
    }

    /// The cross-frame caster index lists ([`CasterLists`]), built on first
    /// use after a change.
    fn caster_lists(&self) -> &CasterLists {
        self.casters.get_or_init(|| {
            let mut lists = CasterLists::default();
            for (at, part) in self.parts.iter().enumerate() {
                // Nor does a part that waits for its passes: no shadow
                // without what throws it.
                if !part.casts_shadow || part.hidden || part.waits() || !self.rule_casts(part) {
                    continue;
                }
                let blend = self.caster_blend(part);
                if blend.is_none_or(crate::mesh::Blend::is_identity) {
                    lists.opaque.push(at);
                } else if blend.is_some_and(translucent_blend)
                    && (!is_character(part) || self.writes_depth(part))
                {
                    lists.translucent.push(at);
                }
            }
            lists
        })
    }

    /// The blend that puts `part` in a caster list: its translated pass's
    /// while those draw it ([`dx9s::Dx9sCaster`]), else its material's.
    fn caster_blend(&self, part: &SubjectPart) -> Option<crate::mesh::Blend> {
        self.dx9s_caster(part)
            .map_or(part.appearance.blend, |rule| rule.blend)
    }

    /// Whether `part`'s translated pass leaves it a silhouette at all (a part
    /// on the stage rule always does).
    fn rule_casts(&self, part: &SubjectPart) -> bool {
        self.dx9s_caster(part).is_none_or(dx9s::Dx9sCaster::casts)
    }

    /// A translated part's cut-out ([`dx9s::CasterCut`]): `None` for a
    /// whole silhouette.
    fn dx9s_cutout(
        &self,
        rule: &dx9s::Dx9sCaster,
    ) -> Option<crate::shadow::caster::ShadowCutout<'_>> {
        let dx9s::CasterCut::Texel {
            atlas,
            uv_offset,
            mode,
            reference,
            scale,
        } = rule.cut
        else {
            return None;
        };
        self.pass
            .atlas_view(atlas)
            .map(|(texture, sampler)| crate::shadow::caster::ShadowCutout {
                texture,
                sampler,
                uv_offset,
                mode,
                reference,
                alpha_scale: scale,
                settled: self.pass.atlas_settled(atlas),
            })
    }

    /// One placement of a part as a caster: its geometry, model, box, cut-out
    /// and palette.
    fn shadow_caster<'a>(
        &'a self,
        part: &'a SubjectPart,
        (transform, bounds): CasterPlace,
    ) -> crate::shadow::caster::ShadowCaster<'a> {
        let layout = part.mesh.caster_layout();
        let stage_cutout = || match (
            part.appearance.alpha_test,
            part.appearance.atlas,
            base_uv(part),
        ) {
            (Some(test), Some(atlas), Some(uv_offset)) => {
                self.pass.atlas_view(atlas).map(|(texture, sampler)| {
                    crate::shadow::caster::ShadowCutout {
                        texture,
                        sampler,
                        uv_offset,
                        mode: if test.greater_equal { 1.0 } else { -1.0 },
                        reference: test.reference,
                        alpha_scale: 1.0,
                        settled: self.pass.atlas_settled(atlas),
                    }
                })
            }
            _ => None,
        };
        let cutout = match self.dx9s_caster(part) {
            Some(rule) => self.dx9s_cutout(rule),
            None => stage_cutout(),
        };
        // An upload that failed casts this part rigid: the scene's own record
        // asks again and returns the error.
        let posed = posed_now(part)
            .then(|| self.poses.frame(self.pass.device(), &self.parts).ok())
            .flatten()
            .and_then(|poses| poses.window(part))
            .map(|window| crate::shadow::caster::ShadowPalette {
                window,
                group_offset: layout.group,
            });
        crate::shadow::caster::ShadowCaster {
            vertices: layout.vertices,
            indices: layout.indices,
            index_count: layout.index_count,
            stride: layout.stride,
            position_offset: layout.position_offset,
            model: transform.to_col_major_4x4(),
            bounds,
            cullable: caster_cullable(part),
            cutout,
            posed,
            normal_offset: layout.normal,
            agent: part.agent_caster,
            cull: part.cull,
            #[cfg(debug_assertions)]
            model_file: part.model_file,
        }
    }

    /// A translucent part as a depth caster
    /// ([`Scene::translucent_depth_casters`]): its own alpha test, else its
    /// base texture cut at [`SOLID_REFERENCE`]; with no texture or UV, the
    /// whole part.
    fn solid_caster<'a>(
        &'a self,
        part: &'a SubjectPart,
        place: CasterPlace,
    ) -> crate::shadow::caster::ShadowCaster<'a> {
        let mut caster = self.shadow_caster(part, place);
        match caster.cutout.as_mut() {
            // A translated pass's texel with no test (`mode` 0).
            Some(cut) if cut.mode.abs() <= 0.5 => {
                cut.mode = 1.0;
                cut.reference = SOLID_REFERENCE;
            }
            Some(_) => {}
            None => {
                let texel =
                    part.appearance
                        .atlas
                        .zip(base_uv(part))
                        .and_then(|(atlas, uv_offset)| {
                            let (texture, sampler) = self.pass.atlas_view(atlas)?;
                            Some(crate::shadow::caster::ShadowCutout {
                                texture,
                                sampler,
                                uv_offset,
                                mode: 1.0,
                                reference: SOLID_REFERENCE,
                                alpha_scale: 1.0,
                                settled: self.pass.atlas_settled(atlas),
                            })
                        });
                caster.cutout = texel;
            }
        }
        caster
    }

    /// Whether the pass that draws `part`'s colour writes depth.
    fn writes_depth(&self, part: &SubjectPart) -> bool {
        self.dx9s_caster(part)
            .map_or(part.depth.write, |rule| rule.writes_depth)
    }

    /// A see-through part as a surface: a character's as
    /// [`Scene::solid_caster`], any other only where it is drawn at least half
    /// opaque, or its faint edges would count as cloth.
    ///
    /// Source: GWToolbox++ `Windows/GwForever/SceneRenderer.cpp` (MIT), which
    /// writes the depth of such draws at an alpha of 128.
    fn cloth_caster<'a>(
        &'a self,
        part: &'a SubjectPart,
        place: CasterPlace,
    ) -> crate::shadow::caster::ShadowCaster<'a> {
        const HALF: f32 = 128.0 / 255.0;
        let mut caster = self.solid_caster(part, place);
        if !is_character(part)
            && let Some(cut) = caster.cutout.as_mut().filter(|cut| cut.mode > 0.5)
        {
            // The test is on the texel, before the pass scales it.
            cut.reference = cut.reference.max(HALF / cut.alpha_scale);
        }
        caster
    }

    /// [`Scene::shadow_caster`] for another placement of `part`:
    /// the part's caster is built once into `base` (its cut-out, palette and
    /// layout do not change between placements), then each placement sets
    /// its own model and box.
    fn shadow_caster_again<'a>(
        &'a self,
        base: &mut Option<crate::shadow::caster::ShadowCaster<'a>>,
        part: &'a SubjectPart,
        (transform, bounds): CasterPlace,
    ) -> crate::shadow::caster::ShadowCaster<'a> {
        match base {
            Some(base) => crate::shadow::caster::ShadowCaster {
                model: transform.to_col_major_4x4(),
                bounds,
                ..base.clone()
            },
            None => base
                .insert(self.shadow_caster(part, (transform, bounds)))
                .clone(),
        }
    }
}
