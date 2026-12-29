//! A map's drawn parts besides the terrain: the foliage, the authored props
//! and the water, and the draw state a part's blend and cull come from.

use eden_mapdraw::map_frame::cut_out;
pub use eden_mapdraw::part_draw::apply_draw_state;

use eden_base::run_env::FOLIAGE_COLOUR;
pub use eden_mapdraw::part_draw::part_blend;

use eden_base::report;

/// Loads the map's foliage and says what came back.
pub fn load_map_foliage(
    file_id: u32,
    loader: &eden_client::map_content::foliage::draw::FoliageLoader,
    progress: &eden_client::load_progress::LoadProgress,
) -> eden_client::map_content::foliage::draw::MapFoliage {
    let foliage = loader.foliage_with(file_id, progress);
    let Some(outcome) = foliage.outcome() else {
        report(&format_args!("map {file_id}: foliage reported nothing"));
        return foliage;
    };
    report(&format_args!(
        "map {file_id} foliage: {} of {} generated placements drawn as {} parts, from {} \
         models ({} refused, costing {} placements), {} unresolved names of {} table \
         entries, {} of {} textures decoded, {} of them cut out and {} with no \
         material op read, {} bytes baked{}{}",
        outcome.placements_drawn,
        outcome.placements,
        foliage.len(),
        outcome.models,
        outcome.models_refused,
        outcome.placements_refused_model,
        outcome.unresolved_names,
        outcome.name_entries,
        outcome.textures_decoded,
        outcome.textures_named,
        // The cut-out count belongs in the line a reader actually reads: "the
        // foliage drew" and "the foliage drew as leaves" are different claims
        // and only the second one is what this map is for.
        outcome.parts_cut_out,
        outcome.parts_op_unread,
        outcome.baked_bytes,
        if outcome.budget_spent {
            " -- THE BUDGET RAN OUT, so this map is drawing a prefix of its foliage"
        } else {
            ""
        },
        match outcome.skipped {
            Some(reason) => format!(" -- skipped: {reason}"),
            None => String::new(),
        },
    ));
    foliage
}

/// Loads the map's props and says what came back.
pub fn load_map_props(
    file_id: u32,
    loader: &eden_client::map_content::geometry::MapLoader,
    progress: &eden_client::load_progress::LoadProgress,
) -> eden_client::map_content::geometry::MapProps {
    let props = loader.props_with(file_id, progress);
    let Some(outcome) = props.outcome() else {
        report(&format_args!("map {file_id}: props reported nothing"));
        return props;
    };
    report(&format_args!(
        "map {file_id} props: {} of {} instances drawn as {} parts, from {} models \
         ({} refused, costing {} instances), {} unresolved indices, {} skew bases, \
         {} bytes baked; {} of {} parts textured ({} fall back to the flat colour) \
         from {} of {} named textures ({} refused); {} parts cut out, {} with no \
         material op read{}{}",
        outcome.instances_drawn,
        outcome.instances,
        props.len(),
        outcome.models,
        outcome.models_refused,
        outcome.instances_refused_model,
        outcome.unresolved_indices,
        outcome.skew_bases,
        outcome.baked_bytes,
        outcome.parts_textured,
        props.len(),
        props.len().saturating_sub(outcome.parts_textured),
        outcome.textures_decoded,
        outcome.textures_named,
        outcome.textures_refused,
        // "the props drew" and "the fences and grates drew with their holes in
        // them" are different claims; only this pair says the second.
        outcome.parts_cut_out,
        outcome.parts_op_unread,
        if outcome.budget_spent {
            " -- THE BUDGET RAN OUT, so this map is drawing a prefix of its props"
        } else {
            ""
        },
        match outcome.skipped {
            Some(reason) => format!(" -- skipped: {reason}"),
            None => String::new(),
        },
    ));
    props
}

/// The map's water and the disc it is drawn on, or `None`.
///
/// The disc is `eden-render`'s, built at the map's own **still** sea level:
/// The client moves the whole surface with a `Translate(0, 0, seaLevel)` and
/// the shader takes the live height from its push block, so the built vertices'
/// `z` is a reference the draw discards. It is here only so the disc's bounding
/// box lands on the right plane.
pub fn load_map_water(
    file_id: u32,
    loader: &eden_client::map_content::geometry::MapLoader,
) -> Option<(
    eden_client::map_content::water::MapWater,
    eden_render::water::disc::WaterDisc,
)> {
    let water = loader.water(file_id)?;
    // Phase zero: the height the client's own surface starts at.
    let still =
        eden_render::water::disc::WaterBob::new().sea_level(water.base_height, water.bob_amplitude);
    let placement = eden_render::water::disc::PlanePlacement::game_water(still)
        .inspect_err(|error| {
            report(&format_args!(
                "map {file_id}: the water plane will not place ({error}); no water is drawn"
            ));
        })
        .ok()?;
    let disc = eden_mapdraw::map_frame::water_disc(&placement)
        .inspect_err(|error| {
            report(&format_args!(
                "map {file_id}: the water disc will not build ({error}); no water is drawn"
            ));
        })
        .ok()?;
    report(&format_args!(
        "map {file_id}: water technique {:?}, still sea level {still}, flow {:?}, \
         pattern {:?}, absorption {:?}, pattern texture {}",
        water.technique,
        water.flow,
        water.pattern,
        water.absorption,
        water
            .pattern_texture
            .as_ref()
            .map_or("none".to_owned(), |t| format!("{}x{}", t.width, t.height)),
    ));
    Some((water, disc))
}

/// A foliage part drawn as a COLOUR-equation decal: a blended row that is not
/// the identity, reads no source or destination alpha, and carries no alpha
/// test (rows 3, 6, 9, 10, 13, 14). Its
/// stage 0 is `SELECTARG1(TEXTURE)`, so the client blends the unlit texel,
/// fogged toward the row's identity (`mesh::fog_target`).
fn colour_equation_decal(
    state: eden_client::map_content::geometry::PartDrawState,
    alpha_tested: bool,
) -> bool {
    use eden_render::BlendFactor::{InvSrcAlpha, SrcAlpha};
    !alpha_tested
        && part_blend(state).is_some_and(|blend| {
            !blend.is_identity()
                && !matches!(blend.src, SrcAlpha | InvSrcAlpha)
                && !matches!(blend.dst, SrcAlpha | InvSrcAlpha)
        })
}

/// Loads a map's generated foliage into `scene`, returning `(parts, textured)`.
///
/// **`Subject::Props` deliberately, not a new subject.** Foliage is per-prop
/// geometry at mip >= 1 -- one model per plant in the client too -- so it wants
/// the same pass, the same depth mapping and the same clear as the authored
/// props. `clear_subject(Subject::Props)` on a map change therefore already
/// takes it.
///
/// A free function rather than the loop inline, because `load_content` reached
/// `too_many_lines` when foliage joined the props there.
///
/// `bin` gets every part loaded or placed with its foliage index, for the
/// horizon cull (`map_view::vis::bin_foliage`); the grass instances are not
/// parts and do not reach it.
#[allow(
    clippy::too_many_lines,
    reason = "one loop over the parts in order; the horizon cull's `bin` added two calls"
)]
pub fn load_foliage_parts(
    scene: &mut eden_render::Scene,
    foliage: &eden_client::map_content::foliage::draw::MapFoliage,
    uploaded: &std::collections::BTreeMap<u32, eden_render::AtlasId>,
    stages: &mut eden_mapdraw::stage_map::StageMapper,
    (fade_in, mut dx9s, shadowed): (
        bool,
        Option<&mut eden_mapdraw::dx9s_map::scene::Dx9sMapper>,
        &[bool],
    ),
    bin: &mut dyn FnMut(&mut eden_render::Scene, eden_render::PartId, usize),
) -> Result<(usize, usize), eden_render::RenderError> {
    let mut parts = 0_usize;
    let mut textured = 0_usize;
    let mut index = 0_usize;
    let mut sunless = 0_usize;
    // `EDEN_SKIP=foliage` (the comparison tool's class masks) loads none.
    let skip = eden_mapdraw::map_surface::skip().foliage();
    // Each template's first part, lit and in terrain shadow: the upload its
    // other placements of the same verdict draw (a copy keeps the draw state
    // and the translated passes it was made from, `Scene::load_instance`).
    let mut uploaded_as: Vec<[Option<eden_render::PartId>; 2]> =
        vec![[None; 2]; foliage.template_count()];
    while let Some((desc, vertices, indices, min, max, texture, alpha_test)) =
        foliage.part(index).filter(|_| !skip)
    {
        // The same lookup-never-test rule the prop loop is about: an id whose
        // ATEX would not decode carries no entry, and binding an empty atlas
        // for it draws the part opaque black.
        let atlas = eden_mapdraw::map_frame::part_atlas(texture, uploaded);
        if atlas.is_some() {
            textured = textured.saturating_add(1);
        }
        // The plant's placement (model space -> world, `MapFoliage::part_transform`).
        let transform = foliage.part_transform(index).map_or(
            eden_render::Transform::IDENTITY,
            eden_render::Transform::from_rows,
        );
        let template = foliage.part_template(index);
        // A plant in full terrain shadow is created with model flag
        // 0x40 and lit with no directional light (`foliage_terrain_shadow`).
        let sunless_here = shadowed.get(index).copied().unwrap_or(false);
        let verdict = usize::from(sunless_here);
        if sunless_here {
            sunless = sunless.saturating_add(1);
        }
        // A mip 1..4 prop fades out before its keep radius; per placement, as
        // its layer picks the band.
        let prop_fade = foliage
            .part_prop_fade(index)
            .map(|band| f32::from(u16::try_from(band).unwrap_or(u16::MAX)));
        // Another placement of an uploaded template: the same buffers,
        // appearance, draw state and stages, its own transform and box.
        // The grass (blended, casting nothing) as INSTANCES of its template's
        // part: one draw of a template's visible placements
        // (`Scene::add_instance`).
        // A mip 1..4 geoset's LODs: its whole block, its own anchor.
        let lods = foliage.part_lods(index);
        let anchor = lods.map(|(_, _, at, size)| at.map(|at| (at, size)));
        let mut placed = |scene: &mut eden_render::Scene, of| {
            if foliage.part_is_grass(index) {
                scene.add_instance(of, transform, min, max)
            } else {
                scene
                    .load_instance(of, transform, min, max)
                    .is_some_and(|id| {
                        bin(scene, id, index);
                        if let Some(anchor) = anchor {
                            let _known = scene.set_lod_anchor(id, anchor);
                        }
                        scene.set_prop_fade(id, prop_fade)
                    })
            }
        };
        if let Some(of) = template
            .and_then(|t| uploaded_as.get(t))
            .and_then(|slots| slots.get(verdict).copied().flatten())
            && placed(scene, of)
        {
            parts = parts.saturating_add(1);
            index = index.saturating_add(1);
            continue;
        }
        let state = foliage
            .part_state(index)
            .unwrap_or(eden_client::map_content::geometry::PartDrawState::OPAQUE);
        let (desc, indices) = lods.map_or((desc, indices), |(whole, ..)| whole);
        let id = scene.load(
            eden_render::Subject::Props,
            eden_render::PartGeometry {
                desc,
                vertices,
                indices,
                min,
                max,
            },
            // The sway's seed is this transform's translation (`mesh.vert`).
            transform,
            eden_render::PartAppearance {
                base_colour: FOLIAGE_COLOUR,
                atlas,
                // A leaf card is CUTOUT geometry: `MapFoliage::part` hands
                // over the material's own alpha test as its seventh value,
                // and `cut_out` below is the whole of the lowering: a `bool`
                // and an `f32`, with no asset type on either side of the seam.
                //
                // **The blend is the material's own.** A blended card that
                // writes depth occludes every card behind it;
                // `apply_draw_state` below makes it
                // safe: the game's depth rule turns depth writes off for a
                // blended part and its band draws far-to-near.
                blend: part_blend(state),
                alpha_test: cut_out(alpha_test),
            },
        )?;
        apply_draw_state(scene, id, state);
        // One leaf among many that overlap: under MSAA its alpha is coverage.
        scene.set_soft_alpha(id, eden_render::SoftAlpha::Leaf);
        if let Some((_, windows, ..)) = lods
            && scene.set_lod_windows(id, windows)
        {
            let _known = scene.set_lod_anchor(id, anchor.flatten());
        }
        bin(scene, id, index);
        scene.set_model_file(id, foliage.part_origin(index).map(|o| o.model_id));
        // The mip-0 cluster sway.
        scene.set_sway(id, foliage.part_sway_origin(index).is_some());
        // The water reflection's foliage.
        scene.set_reflect_class(id, eden_render::ReflectClass::Foliage);
        // The client's per-mip keep radius.
        let keep = foliage
            .part_keep_radius(index)
            .map(|r| f32::from(u16::try_from(r).unwrap_or(u16::MAX)));
        scene.set_keep_radius(id, keep);
        // The mip-0 grass fades over the last 768 units.
        let fade = foliage
            .part_keep_fade(index)
            .map(|band| f32::from(u16::try_from(band).unwrap_or(u16::MAX)));
        scene.set_keep_fade(id, fade);
        scene.set_prop_fade(id, prop_fade);
        // The grass is lit two-sided (tier 0).
        scene.set_two_sided_light(id, foliage.part_is_grass(index));
        // Loaded after the map showed: it fades in (`map_view::load`).
        scene.set_fade_in(id, fade_in);
        // Casts like a prop (the scene's default): a mip >= 1 part is
        // created as a model prop in the client, and those cast;
        // the mip-0 grass is blended and casts nothing.
        // `Scene::shadow_casters` refuses the blended ones and cuts the
        // alpha-tested ones with their colour-pass test, the rule.
        // `map_shot::tests::trees_cast_sun_shadows_like_props` pins it.
        let part_stages = foliage.part_stages(index, stages.mod2x());
        // Every foliage card is lit after its layer
        // chain; a chain that never reads DIFFUSE (the tier-0 grass' LOAD)
        // takes the light there, or it draws unlit and unshadowed.
        // A colour-equation decal (row 14 `DESTCOLOR/SRCCOLOR` ground
        // patches) is not: its source is the unlit texel, or the lit plate
        // darkens its whole quad below the row's identity.
        let unlit_chain = !colour_equation_decal(state, cut_out(alpha_test).is_some())
            && part_stages.and_then(Result::ok).is_some_and(|program| {
                !program.stages.iter().any(|stage| {
                    [stage.colour.arg1, stage.colour.arg2]
                        .iter()
                        .any(|arg| arg.source == eden_client::part_stages::PartArg::Diffuse)
                })
            });
        scene.set_light_after_chain(id, unlit_chain, stages.mod2x());
        if sunless_here {
            let _live = scene.set_baked_shade(id, true);
        }
        // The grass: its sun through the cluster light texture, the terrain
        // bake per pixel (`mesh.frag` `game_cluster_light`; BAKED mode only).
        if foliage.part_is_grass(index) {
            let _live = scene.set_cluster_lit(id, true);
        }
        let scrolling = stages.uv.len();
        // A scattered plant is animated like a placed prop: its translated
        // passes scroll too.
        stages.apply_foliage(scene, id, part_stages, foliage.part_dx9s(index), uploaded);
        // Its material's translated `DX9S` passes, before any placement
        // copies this template (`dx9s_map::scene`).
        if let Some(dx9s) = dx9s.as_deref_mut() {
            dx9s.apply_foliage(scene, id, (foliage, index, sunless_here), uploaded);
        }
        // A part whose stages scroll keeps its own clock channels, so its
        // template's other placements upload their own (rare: no grass scrolls).
        if stages.uv.len() == scrolling
            && let Some(slot) = template
                .and_then(|t| uploaded_as.get_mut(t))
                .and_then(|slots| slots.get_mut(verdict))
        {
            *slot = Some(id);
        }
        let placed = foliage
            .part_origin(index)
            .map(|o| eden_client::uv_clock::Placed::Foliage(o.instance));
        stages.uv.after_part(placed, scrolling, (min, max));
        parts = parts.saturating_add(1);
        index = index.saturating_add(1);
    }
    if sunless > 0 {
        report(&format_args!(
            "map foliage: {sunless} of {parts} parts stand in full terrain shadow (the terrain shadow map query) and draw with no directional light"
        ));
    }
    Ok((parts, textured))
}

/// Per foliage part, whether its plant stands in FULL terrain shadow,
/// in which case the client treats it as a placed prop whose record has bit 3
/// set: the plant takes no directional light. Empty (every part lit) without a
/// plate: `plate` is the map's baked terrain plate and its
/// [`eden_render::light::TerrainEnv::lightmap_placement`].
pub fn foliage_terrain_shadow(
    foliage: &eden_client::map_content::foliage::draw::MapFoliage,
    plate: Option<(&eden_render::terrain::lightmap::LightmapArray, [f32; 4])>,
) -> Vec<bool> {
    let Some((plate, placement)) = plate else {
        return Vec::new();
    };
    (0..foliage.len())
        .map(|index| {
            let radius = foliage.part_occluder(index).map(|o| o.radius);
            terrain_shadow_queried(
                foliage.part_is_grass(index),
                foliage.part_mip(index),
                radius,
            ) && foliage
                .part_transform(index)
                .is_some_and(|rows| plate.shadow_query(placement, [rows[0][3], rows[1][3]]))
        })
        .collect()
}

/// Whether the terrain shadow is asked for a placement: not when its layer
/// radius is over 76.8 (`SHADOW_QUERY_MAX_RADIUS`). The layer's mip is that
/// radius's ladder (`ZoneLayer::mip`: `< 76.8` is mip 3 or less), so a mip 0..3
/// plant is always asked and a mip-4 plant only at exactly 76.8, which needs
/// its radius (`None`: not asked). The mip-0 grass takes no flag: it is drawn
/// by cluster models (`dx9s_map::scene::Dx9sMapper::apply_foliage`).
fn terrain_shadow_queried(grass: bool, mip: Option<u32>, radius: Option<f32>) -> bool {
    !grass
        && match mip {
            Some(mip) if mip < 4 => true,
            Some(_) => radius
                .is_some_and(|r| r <= eden_client::map_content::foliage::SHADOW_QUERY_MAX_RADIUS),
            None => false,
        }
}

#[cfg(test)]
mod tests {
    /// Which scattered plants ask the terrain shadow
    /// (a layer radius over 76.8 is not asked). Mip 1..3 always (their layer
    /// radius is under 76.8 by the mip ladder), mip 4 only at exactly 76.8, the
    /// grass never, an unknown mip never. **Fails with:** (1) the grass asked
    /// (the cluster models take no creation flag); (2) every mip-4 plant asked,
    /// or none (the boundary is `<=`, inclusive); (3) mip 0..3 gated on a
    /// radius they do not carry (mip 1 has no occluder record).
    #[test]
    fn the_terrain_shadow_is_asked_for_layers_up_to_radius_76_8() {
        use super::terrain_shadow_queried as asked;
        assert!(!asked(true, Some(0), None), "the grass");
        assert!(asked(false, Some(1), None), "mip 1, no radius carried");
        assert!(asked(false, Some(3), Some(70.0)), "mip 3");
        assert!(asked(false, Some(4), Some(76.8)), "mip 4 at exactly 76.8");
        assert!(!asked(false, Some(4), Some(76.9)), "mip 4 past 76.8");
        assert!(!asked(false, Some(4), None), "mip 4 with no radius");
        assert!(
            !asked(false, None, Some(10.0)),
            "no mip: not a placed plant"
        );
    }
}
