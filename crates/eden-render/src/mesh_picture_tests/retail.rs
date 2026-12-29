use std::fs::File;

use std::collections::BTreeMap;

use eden_assets::composite::{
    Atlas, BASE_COMPOSITE_TYPES, CompositeData, CompositeRes, ResolvedModel, Sex, TexBlitId,
    TextureBlit, blit_slot_for, component_for_type, execute, is_composited, plan_item, resolve,
    slot_desc,
};
use eden_assets::map::MapChunks;
use eden_assets::material::MaterialSection;
use eden_assets::model::{Lod, MaterialIndex, locate_geoset_array};
use eden_assets::texture::{AtexImage, DEFAULT_DIMENSION_CAP, expand_into, rgba8_len};
use eden_container::legacy::{Compression, LegacyArchive, RawStream};
use eden_core::SourceKey;

use super::{
    EXTENT, FOV, GAME_UP, MeshDraw, PART_COLOURS, VIEW_AXIS, depth_target_and_pass, device_or_skip,
    frame_bounding_box, identical_fraction, measure, render, render_direct, write_bmp,
};
use crate::light::{
    CLEAR_COLOUR, DIAGNOSTIC_AMBIENT, DirSense, RIG_DIR_SENSE, rig_uniform_under,
    rig_uniform_with_ambient,
};
use crate::mesh::{AtlasId, MeshPass, Transform};

/// Set to `1` to turn a skipped retail run into a failure.
///
/// Without it, a machine without the archive takes the skip
/// branch, prints, and returns `Ok` -- so **the run reads as a pass having
/// examined nothing**. Same variable, same wording and same shape as
/// `eden-assets/tests/real_environment_chunk.rs`.
const REQUIRE_ENV: &str = "EDEN_REQUIRE_GAME_DAT";
/// `.dat` file id of the composite data file, `0x33EA`.
const COMPOSITE_DATA_FILE_ID: u32 = 13290;
const GEOMETRY_CHUNK_ID: u32 = 0x0000_0FA0;
const STRING_TABLE_CHUNK_ID: u32 = 0x0000_0FA5;
const MAX_PLAIN: u64 = 0x3f0_0000;
/// Profession 1, race 0, sex 0, every style index 0. Profession 0 does not
/// resolve, which is why this is `1 << 20` and not `0`.
const APPEARANCE_WORD: u32 = 1 << 20;
const CTOR_FLAGS: u32 = 0;

/// **The picture.** One `#[ignore]`d test that draws the decoded character,
/// writes the BMP **before any assertion**, and prints the numbers that name
/// which state the frame is in.
///
/// Expect a **faced, haired, unclothed body**: `resolve` chooses face and
/// hair, and a synthetic appearance word carries no worn items. Saying
/// what to expect is a requirement rather than a caveat — a human looking
/// at the picture must be able to tell a known gap from a decode failure.
#[test]
#[ignore = "requires the retail archive (4.2 GB) and a Vulkan device; not present in CI"]
#[allow(
    clippy::too_many_lines,
    reason = "one linear harness: resolve, upload, frame, render, report, assert"
)]
fn draws_the_retail_character() {
    // The composite-type -> component table is installed from the game executable at
    // run time; this test has made-up rows.
    eden_assets::composite::use_test_components();
    let Some(device) = device_or_skip("the mesh retail picture") else {
        return;
    };
    let Some(mut archive) = open_archive() else {
        return;
    };
    let model = resolve_character(&mut archive);
    let (target, mut pass) = depth_target_and_pass(&device);

    let mut meshes = Vec::new();
    let mut min = [f32::INFINITY; 3];
    let mut max = [f32::NEG_INFINITY; 3];
    let mut parts_drawn = 0usize;
    let mut geosets = 0usize;
    let mut normal_gaps: Vec<String> = Vec::new();

    println!("--- the mesh picture ---");
    for (index, part) in std::iter::once(&model.skeleton)
        .chain(&model.parts)
        .enumerate()
    {
        let chunk = match geometry_chunk(&mut archive, part.geometry) {
            Ok(chunk) => chunk,
            Err(why) => {
                // Not a failure: the skeleton's file id is the model the
                // parts are pushed into and need not carry geometry.
                println!("part {:7}: skipped -- {why}", part.geometry);
                continue;
            }
        };
        let found = locate_geoset_array(&chunk.geometry, chunk.texture_names)
            .unwrap_or_else(|e| panic!("part {}: {e}", part.geometry));
        let walker = found.geosets().expect("count already checked by locate");

        let mut in_part = 0usize;
        for next in walker {
            let geoset = next.unwrap_or_else(|e| panic!("part {}: {e}", part.geometry));
            let desc = geoset.mesh_desc(Lod::L0);

            // Every geoset of a character has POSITION | GROUP | NORMAL set
            // and DIFFUSE clear. Collected rather than asserted inline so the
            // message can name every offender at once.
            let diffuse =
                geoset.layout().raw_gr_fvf() & eden_assets::model::fvf::GR_FVF_DIFFUSE != 0;
            if desc.normal_offset.is_none() || diffuse {
                normal_gaps.push(format!(
                    "composite type {:?}, file id {}, geoset {}, gr_fvf {:#06x}: \
                     normal_offset {:?}, DIFFUSE {}",
                    part.composite_type,
                    part.geometry,
                    geoset.index(),
                    geoset.layout().raw_gr_fvf(),
                    desc.normal_offset,
                    diffuse
                ));
            }

            let stride = usize::from(desc.stride.get());
            let offset = usize::from(desc.position_offset);
            let bytes = geoset.vertex_bytes();
            for vertex in 0..(desc.vertex_count as usize) {
                let at = vertex * stride + offset;
                let Some(slice) = bytes.get(at..at + 12) else {
                    break;
                };
                for axis in 0..3 {
                    let mut buf = [0u8; 4];
                    buf.copy_from_slice(&slice[axis * 4..axis * 4 + 4]);
                    let value = f32::from_le_bytes(buf);
                    if value.is_finite() {
                        min[axis] = min[axis].min(value);
                        max[axis] = max[axis].max(value);
                    }
                }
            }

            let range = geoset.lod_range(Lod::L0);
            let start = 2 * range.start as usize;
            let end = 2 * range.end as usize;
            let indices = geoset
                .index_bytes()
                .get(start..end)
                .expect("the LOD range is inside the index block");
            meshes.push((
                pass.upload_mesh(desc, geoset.vertex_bytes(), indices)
                    .unwrap_or_else(|e| panic!("part {}: {e}", part.geometry)),
                index,
            ));
            in_part += 1;
            geosets += 1;
        }
        println!("part {:7}: {in_part:3} geosets", part.geometry);
        parts_drawn += 1;
    }

    assert!(geosets > 0, "no geoset was uploaded, so nothing could draw");
    println!("bounding box: {min:?} .. {max:?}");

    let camera =
        frame_bounding_box(min, max, GAME_UP, VIEW_AXIS, FOV, 1.0).expect("the box frames");
    let [near, far] = camera.near_far();
    println!(
        "camera: eye {:?} target {:?} near {near:.1} far {far:.1}",
        camera.eye(),
        camera.target()
    );

    let draws: Vec<MeshDraw<'_>> = meshes
        .iter()
        .map(|(mesh, index)| MeshDraw {
            cull: crate::FaceCull::None,
            mesh,
            transform: Transform::IDENTITY,
            base_colour: PART_COLOURS[index % PART_COLOURS.len()],
            atlas: None,
            // A synthetic fixture, or the retail picture: opaque, and no
            // alpha test. These exercise geometry and lighting, not the
            // material's blend state.
            blend: None,
            alpha_test: None,
            palette: None,
            stages: None,
            depth: crate::DepthRule::OPAQUE,
            band: crate::DrawBand::OPAQUE,
            pass: 0,
            alpha: crate::DrawAlpha::FULL,
            lights: crate::NO_LIGHTS,
        })
        .collect();

    let pixels = render_direct(&target, &mut pass, &camera, &draws);
    // Written BEFORE any assertion, so a failing run leaves the image
    // that explains it.
    let path = write_bmp(&pixels, EXTENT, "mesh-character");

    let reversed: Vec<MeshDraw<'_>> = draws.iter().copied().rev().collect();
    let reverse_pixels = render_direct(&target, &mut pass, &camera, &reversed);
    write_bmp(&reverse_pixels, EXTENT, "mesh-character-reversed");

    // The to-light/from-light sense is not known and lives only in the shader,
    // so render the same frame with the direction negated and look at the pair.
    // Both BMPs are written.
    let opposite = match RIG_DIR_SENSE {
        DirSense::FromLight => DirSense::TowardLight,
        DirSense::TowardLight => DirSense::FromLight,
    };
    let mut negated_pass =
        MeshPass::with_rig(&device, target.subpass(), rig_uniform_under(opposite))
            .expect("the mesh pass builds with the opposite sense");
    let negated_pixels = render_direct(&target, &mut negated_pass, &camera, &draws);
    let negated_path = write_bmp(&negated_pixels, EXTENT, "mesh-character-negated-light");

    let ink = measure(&pixels, EXTENT);
    let identical = identical_fraction(&pixels, &reverse_pixels);
    let sense_identical = identical_fraction(&pixels, &negated_pixels);
    let no_normals = meshes.iter().filter(|(mesh, _)| !mesh.has_normal()).count();

    println!("BMP:            {}", path.display());
    println!("parts drawn:    {parts_drawn}");
    println!("geosets:        {geosets} ({no_normals} with no normal attribute)");
    println!("ink fraction:   {:.4}", ink.fraction());
    println!(
        "silhouette:     {} x {} px at ({}, {})",
        ink.width(),
        ink.height(),
        ink.min_x,
        ink.min_y
    );
    // PRINTED, NOT ASSERTED. The game's bind pose is not known: a T-pose makes
    // arm span ~ height, so a correct decode can be as wide as it is tall. The
    // assertion is written later, with this number beside it.
    println!(
        "height / width: {:.3}   <- PRINTED, NOT ASSERTED (the bind pose is not known)",
        f64::from(ink.height()) / f64::from(ink.width().max(1))
    );
    // The line that names the STATE without opening the image:
    // `ink 0` is nothing drew; `luminance values 1` is drew-but-unshaded;
    // more than 1 is shaded. The floor is printed beside them because it
    // is what makes the first two distinguishable at all.
    println!(
        "ink {} px / luminance values {} / range {}..{} / floor {:.2}",
        ink.inked,
        ink.distinct_luminance,
        ink.min_luminance,
        ink.max_luminance,
        DIAGNOSTIC_AMBIENT[0]
    );
    println!("reverse order:  {identical:.5} of texels identical");
    println!(
        "light sense:    {sense_identical:.5} identical against the opposite \
         sense -> {}",
        negated_path.display()
    );

    assert_eq!(
        model.parts.len(),
        BASE_COMPOSITE_TYPES.len() + 2,
        "a synthetic appearance word carries no worn items, so the parts \
         are the base body plus the face and the hair; a different count \
         means a PARTIAL draw rather than a picture defect"
    );
    assert!(
        model.unresolved.is_empty(),
        "a retail character resolves fully now that the two character \
         tables are read. A non-empty set means a face or hair id list is \
         absent at the race the style split to -- the client's \
         substitution trigger, and a finding rather than a known gap: \
         {:?}",
        model.unresolved
    );

    assert!(
        normal_gaps.is_empty(),
        "every character geoset's fvf must have POSITION|GROUP|NORMAL set and DIFFUSE clear. \
            These do not:\n  {}\n\nEither the fvf is decoded wrong, or `resolve` returned a part \
            that is not a character's",
        normal_gaps.join("\n  ")
    );

    assert!(
        ink.fraction() > 0.005 && ink.fraction() < 0.90,
        "ink fraction {:.4} is outside (0.005, 0.90). The framing is \
         DERIVED from the measured box, so coverage is bounded by \
         construction; these bounds are two orders of magnitude apart and \
         are NOT an anatomy claim",
        ink.fraction()
    );
    assert!(
        ink.min_x > 0 && ink.min_y > 0 && ink.max_x < EXTENT[0] - 1 && ink.max_y < EXTENT[1] - 1,
        "the silhouette touches the frame edge, so the subject is not \
         framed: {ink:?}"
    );
    assert!(
        ink.height() * 4 >= EXTENT[1],
        "the silhouette is {} px tall in a {} px frame. The derivation \
         predicts ~78%, and 25% is a 3x floor: this is a camera, aspect or \
         matrix failure rather than an anatomy claim",
        ink.height(),
        EXTENT[1]
    );
    assert!(
        ink.distinct_luminance > 1,
        "the drawn region holds ONE luminance ({}), so geometry drew and \
         the shading is dead -- a wrong normal offset, an absent normal, \
         unnormalised normals, a light direction in the wrong space or a \
         rig that never reached the shader. SCOPED TO A CHARACTER ON \
         PURPOSE: a single flat triangle, or any geometry with one surface \
         normal, legitimately has one luminance, and this assertion must \
         never be lifted to a general renderer check",
        ink.min_luminance
    );
    assert!(
        identical >= 0.999,
        "drawing the parts in reverse order changed {:.3}% of texels, so \
         DRAW ORDER is ordering the picture rather than the depth buffer. \
         The 0.1% slack is deliberate: composited parts share seams, and \
         coplanar triangles at an exact depth tie resolve by draw order \
         legitimately",
        (1.0 - identical) * 100.0
    );
}

/// **THE TEXTURED PICTURE.** The same character as above, with its skin
/// and armour atlases built on the CPU out of the retail archive and
/// sampled per material layer, lit by the game's own ambient.
///
/// This is the one test that exercises the whole chain end to end:
/// `CompositeData` -> `resolve` -> `plan_component` -> ATEX sub-code decode ->
/// RGBA expansion -> `composite::execute` -> `upload_atlas` -> the layer's
/// combine selector -> `MeshDraw::atlas`. Every link is separately tested on
/// the CPU; this is the only place they meet real bytes.
///
/// Expect the same body the geometry picture shows, now with skin texels
/// on it and **wearing armour**. Face and hair resolve, so the head is
/// present — and a head item among the worn pieces *replaces* the hair
/// part rather than drawing over it.
///
/// A synthetic appearance word carries no worn items, so this test
/// chooses worn pieces out of the retail item table ([`worn_candidates`])
/// so the worn branch runs: the branch `part.composite_type` is `None`
/// on, which a loop can skip in silence. The geometry picture above still draws the bare
/// body, and its part-count assertion says so.
///
/// **What this test does NOT assert, and why it says so out loud.** It
/// cannot check that each part sampled the *right* atlas by looking at
/// the image — that is the whole point of the atlas-mapping defect:
/// a wrong mapping draws every
/// part, shaded, in the right place, with the wrong texels. The mapping
/// is checked in `composite::layout`'s CPU tests against the game's own
/// table, and this test's job is only to prove the chain runs on retail
/// bytes and produces something other than flat colour.
#[test]
#[ignore = "requires the retail archive (4.2 GB) and a Vulkan device; not present in CI"]
#[allow(
    clippy::too_many_lines,
    reason = "one linear harness: plan, decode, composite, upload, map, draw, report"
)]
fn draws_the_textured_retail_character() {
    // The composite-type -> component table is installed from the game executable at
    // run time; this test has made-up rows.
    eden_assets::composite::use_test_components();
    let Some(device) = device_or_skip("the mesh textured picture") else {
        return;
    };
    let Some(mut archive) = open_archive() else {
        return;
    };

    println!("--- the TEXTURED mesh picture ---");

    // The game's own pregame ambient, taken from the SCENE rather than
    // from a renderer constant: `((112, 98, 98), 1.0)`. Chapters 3 and 4 set no
    // ambient at all, so the fallback is named here rather than hidden inside
    // the rig.
    let scene = eden_assets::pregame::Chapter::Prophecies.scene();
    let ambient = scene
        .lights
        .first()
        .and_then(|light| light.ambient)
        .map_or(DIAGNOSTIC_AMBIENT, eden_assets::pregame::Ambient::rgb);
    println!("ambient:        {ambient:?}  (client bytes (112, 98, 98), B, G, R, / 255)");
    assert!(
        ambient
            .iter()
            .zip(DIAGNOSTIC_AMBIENT.iter())
            .any(|(a, b)| (a - b).abs() > f32::EPSILON),
        "Chapter 1 sets an ambient; falling back to Eden's diagnostic here \
         means the scene table stopped carrying it, and the picture would \
         be lit by a number that is not the client's"
    );

    // ---------------------------------------------------------------
    // 1. The plan, and its execution into atlases.
    // ---------------------------------------------------------------
    let bytes = read_file(&mut archive, COMPOSITE_DATA_FILE_ID)
        .expect("the composite data file is readable");
    let data = CompositeData::parse(&bytes).expect("the retail composite data file parses");
    let res = CompositeRes::Full;

    // THE WORN PIECES. Chosen from the retail item table rather than
    // written down as ids: an id literal here would be a constant nobody
    // can check, and `worn_candidates` states the four record properties a
    // piece must have for this loop to reach it at all.
    let sex = resolve(&data, APPEARANCE_WORD, &[], CTOR_FLAGS)
        .expect("the appearance resolves")
        .appearance
        .sex;
    let worn = worn_candidates(&data, sex);
    println!("worn pieces:    {worn:?}");
    let model =
        resolve(&data, APPEARANCE_WORD, &worn, CTOR_FLAGS).expect("the appearance resolves");

    let mut atlases: BTreeMap<usize, Atlas> = BTreeMap::new();
    let mut blits = 0usize;
    let mut missing_sources = Vec::new();
    let mut clipped_total = 0u64;
    let mut written_total = 0u64;
    // How many WORN parts the loop below reached. A worn part carries no
    // `composite_type` -- the summary names the item, not the slot -- so a
    // loop that reads `part.composite_type` alone skips every one of them,
    // silently, and the picture is the bare body with extra steps.
    let mut worn_reached = 0usize;
    let mut worn_blits = 0usize;

    for part in &model.parts {
        let Some(item) = data.item(u32::from(part.item_id)) else {
            continue;
        };
        // For a worn piece the composite type is the top ten bits of the
        // item's flags word, which is why `ModelPart::composite_type` may be
        // `None`.
        let is_worn = part.composite_type.is_none();
        let composite_type = part.composite_type.unwrap_or_else(|| item.composite_type());
        let Some(component) = component_for_type(composite_type) else {
            continue;
        };
        if is_worn {
            worn_reached += 1;
        }
        let plan: Vec<TextureBlit> = plan_item(
            item,
            res,
            model.appearance.profession,
            model.appearance.sex,
            component,
            part.dye,
        );
        for blit in &plan {
            let Some(atlas) = atlases
                .entry(blit.slot.index())
                .or_insert_with(|| {
                    Atlas::new(blit.slot, res)
                        .unwrap_or_else(|| panic!("{:?} is not a composite destination", blit.slot))
                })
                .into()
            else {
                continue;
            };
            let Some(colour) = load_rgba(&mut archive, blit.colour_file_id) else {
                missing_sources.push(format!(
                    "type {composite_type}, slot {:?}, colour file {}",
                    blit.slot, blit.colour_file_id
                ));
                continue;
            };
            let mask = blit.mask_file_id.and_then(|id| load_rgba(&mut archive, id));
            let coverage = execute(
                atlas,
                blit,
                colour.as_image(),
                mask.as_ref().map(SourceImage::as_image),
            )
            .expect("the plan's own blit executes against its own atlas");
            written_total += coverage.written;
            clipped_total += coverage.clipped;
            blits += 1;
            if is_worn && coverage.written > 0 {
                worn_blits += 1;
            }
            println!(
                "blit: type {composite_type:2} slot {:?} file {:7} {}x{} -> \
                 {} written, {} clipped",
                blit.slot,
                blit.colour_file_id,
                colour.width,
                colour.height,
                coverage.written,
                coverage.clipped
            );
        }
    }

    println!("blits run:      {blits}");
    println!("worn:           {worn_reached} parts reached, {worn_blits} blits wrote texels");
    println!("texels:         {written_total} written, {clipped_total} clipped");
    if !missing_sources.is_empty() {
        println!("MISSING SOURCES ({}):", missing_sources.len());
        for line in &missing_sources {
            println!("  {line}");
        }
    }
    assert!(
        blits > 0,
        "the plan produced no blits, so nothing composited"
    );
    // **THE WORN-PART COUNT.** `worn_candidates` selected only pieces whose
    // record has a component and a pair-A colour image, so a loop that
    // reaches every worn part reaches all of them.
    //
    // Fails when the loop skips a worn part.
    assert_eq!(
        worn_reached,
        worn.len(),
        "the loop reached {worn_reached} of {} worn parts. A worn piece \
         carries `composite_type: None` -- the summary names the item, not \
         the slot -- so a loop that reads that field alone skips every one \
         of them and draws the bare body",
        worn.len()
    );
    assert!(
        worn_blits > 0,
        "no worn piece wrote a texel, so the worn parts are geometry \
         without armour texels. The blit list above says which source \
         images were missing"
    );

    // ---------------------------------------------------------------
    // 2. Upload the atlases, then the geometry, then draw.
    // ---------------------------------------------------------------
    let target = crate::OffscreenTarget::with_depth(&device, EXTENT).expect("a target with depth");
    let mut pass = MeshPass::with_rig(&device, target.subpass(), rig_uniform_with_ambient(ambient))
        .expect("the mesh pass builds with the scene ambient");

    let mut builder = target
        .begin_command_buffer()
        .expect("begin the command buffer");
    let mut atlas_ids: BTreeMap<usize, AtlasId> = BTreeMap::new();
    // What each handle actually points at, recorded at the upload. Kept as
    // an extent rather than as a slot on purpose: a slot recorded here
    // would be the same slot the insert below keys on, so comparing them
    // later would be a round trip through one map. The extent comes from
    // the `Atlas` the COMPOSITOR built, so it is evidence about which
    // atlas the handle names.
    let mut bound_extent: Vec<(AtlasId, (u32, u32))> = Vec::new();
    for (slot, atlas) in &atlases {
        let id = pass
            .upload_atlas(&mut builder, atlas.width(), atlas.height(), atlas.pixels())
            .expect("the atlas uploads");
        println!(
            "atlas:          slot {slot} {}x{} -> {id:?}",
            atlas.width(),
            atlas.height()
        );
        atlas_ids.insert(*slot, id);
        bound_extent.push((id, (atlas.width(), atlas.height())));
    }

    let mut meshes = Vec::new();
    let mut min = [f32::INFINITY; 3];
    let mut max = [f32::NEG_INFINITY; 3];
    let mut textured = 0usize;
    let mut untextured = Vec::new();

    for (index, part) in std::iter::once(&model.skeleton)
        .chain(&model.parts)
        .enumerate()
    {
        let Ok(chunk) = geometry_chunk(&mut archive, part.geometry) else {
            continue;
        };
        let materials = MaterialSection::parse(&chunk.geometry, chunk.texture_names).ok();
        let found = locate_geoset_array(&chunk.geometry, chunk.texture_names)
            .unwrap_or_else(|e| panic!("part {}: {e}", part.geometry));
        let walker = found.geosets().expect("count already checked by locate");

        for next in walker {
            let geoset = next.unwrap_or_else(|e| panic!("part {}: {e}", part.geometry));
            let desc = geoset.mesh_desc(Lod::L0);

            let stride = usize::from(desc.stride.get());
            let offset = usize::from(desc.position_offset);
            let bytes = geoset.vertex_bytes();
            for vertex in 0..(desc.vertex_count as usize) {
                let at = vertex * stride + offset;
                let Some(slice) = bytes.get(at..at + 12) else {
                    break;
                };
                for axis in 0..3 {
                    let mut buf = [0u8; 4];
                    buf.copy_from_slice(&slice[axis * 4..axis * 4 + 4]);
                    let value = f32::from_le_bytes(buf);
                    if value.is_finite() {
                        min[axis] = min[axis].min(value);
                        max[axis] = max[axis].max(value);
                    }
                }
            }

            // **The mapping.** Per material layer, never per sub-model.
            let slot = materials
                .as_ref()
                .and_then(|m| layer_slot(m, geoset.material()));
            let atlas = slot.and_then(|s| atlas_ids.get(&s.index()).copied());
            if let (Some(id), Some(named)) = (atlas, slot) {
                // **THE PER-DRAW CHECK, ABSOLUTE.** The atlas this draw
                // will bind must have the extent of the slot
                // the MATERIAL named. `textured > 0` below cannot see a
                // mis-join -- it is satisfied by one atlas bound to every
                // part -- and no picture can, because the wrong texels
                // arrive on correct geometry with correct shading. The
                // negative control is
                // `the_three_composited_slots_have_extents_that_tell_them_apart`.
                let (_, actual) = bound_extent
                    .iter()
                    .find(|(held, _)| *held == id)
                    .expect("every handle came from the loop above");
                let expected = slot_extent(named, res).expect("a bound slot is a composited one");
                assert_eq!(
                    *actual,
                    expected,
                    "part {}, geoset {}, material {}: its layer names {named:?}, \
                     whose atlas is {expected:?} by its slot, but the handle it \
                     resolved to holds {actual:?}. The join from slot to atlas \
                     is wrong, and the picture would show a fully drawn, \
                     correctly shaded character wearing another slot's texels",
                    part.geometry,
                    geoset.index(),
                    geoset.material().0
                );
            }
            if atlas.is_some() {
                textured += 1;
            } else {
                untextured.push(format!(
                    "part {}, geoset {}, material {}, slot {slot:?}",
                    part.geometry,
                    geoset.index(),
                    geoset.material().0
                ));
            }

            let range = geoset.lod_range(Lod::L0);
            let indices = geoset
                .index_bytes()
                .get(2 * range.start as usize..2 * range.end as usize)
                .expect("the LOD range is inside the index block");
            meshes.push((
                pass.upload_mesh(desc, geoset.vertex_bytes(), indices)
                    .unwrap_or_else(|e| panic!("part {}: {e}", part.geometry)),
                index,
                atlas,
            ));
        }
    }

    println!("geosets:        {} ({textured} textured)", meshes.len());
    if !untextured.is_empty() {
        println!("UNTEXTURED ({}):", untextured.len());
        for line in untextured.iter().take(20) {
            println!("  {line}");
        }
    }

    let camera =
        frame_bounding_box(min, max, GAME_UP, VIEW_AXIS, FOV, 1.0).expect("the box frames");
    let draws: Vec<MeshDraw<'_>> = meshes
        .iter()
        .map(|(mesh, index, atlas)| MeshDraw {
            cull: crate::FaceCull::None,
            mesh,
            transform: Transform::IDENTITY,
            base_colour: PART_COLOURS[index % PART_COLOURS.len()],
            atlas: *atlas,
            // A synthetic fixture, or the retail picture: opaque, and no
            // alpha test. These exercise geometry and lighting, not the
            // material's blend state.
            blend: None,
            alpha_test: None,
            palette: None,
            stages: None,
            depth: crate::DepthRule::OPAQUE,
            band: crate::DrawBand::OPAQUE,
            pass: 0,
            alpha: crate::DrawAlpha::FULL,
            lights: crate::NO_LIGHTS,
        })
        .collect();

    target
        .begin(&mut builder, CLEAR_COLOUR)
        .expect("begin the render pass");
    pass.record(&mut builder, target.extent(), &camera, &draws)
        .expect("record the mesh draws");
    let pixels = target.finish(builder).expect("submit and read back");

    // Written BEFORE any assertion, so a failing run leaves the image
    // that explains it.
    let path = write_bmp(&pixels, EXTENT, "mesh-character-textured");
    let ink = measure(&pixels, EXTENT);
    println!("BMP:            {}", path.display());
    println!("ink fraction:   {:.4}", ink.fraction());
    println!(
        "ink {} px / luminance values {} / range {}..{}",
        ink.inked, ink.distinct_luminance, ink.min_luminance, ink.max_luminance
    );

    assert!(
        !meshes.is_empty(),
        "no geoset was uploaded, so nothing could draw"
    );
    assert!(
        clipped_total == 0,
        "{clipped_total} of {} composited texels fell outside their source \
         image. The plan's bounding box is the source's own extent on a \
         correct decode, so a non-zero clip count means the decoded image \
         is not the size the layout says it is -- a DECODE finding, not a \
         framing one",
        written_total + clipped_total
    );
    assert!(
        textured > 0,
        "no geoset has a composited atlas. Either `blit_slot_for` is wrong, or every \
            character material is in the binary dialect, which has no layer partition per \
            material; see the untextured list above"
    );
    assert!(
        ink.distinct_luminance > 1,
        "the drawn region holds ONE luminance, so the texture and the \
         shading are both dead"
    );
    assert!(
        ink.fraction() > 0.005 && ink.fraction() < 0.90,
        "ink fraction {:.4} is outside (0.005, 0.90)",
        ink.fraction()
    );
}

/// One decoded source image, owned for the length of a blit.
struct SourceImage {
    width: u32,
    height: u32,
    pixels: Vec<u8>,
}

impl SourceImage {
    fn as_image(&self) -> eden_assets::composite::Image<'_> {
        eden_assets::composite::Image {
            width: self.width,
            height: self.height,
            pixels: &self.pixels,
        }
    }
}

/// Reads one `.dat` record, walks it as ATEX, decodes level 0 and expands
/// it to straight `R8G8B8A8`.
///
/// `None` for every failure, deliberately: the caller collects them and
/// prints the list, because *"which source images did not decode"* is the
/// finding, not a panic.
fn load_rgba(archive: &mut LegacyArchive<File>, file_id: u32) -> Option<SourceImage> {
    let bytes = read_file(archive, file_id)?;
    let image = AtexImage::parse(&bytes, DEFAULT_DIMENSION_CAP).ok()?;
    let desc = image.desc();
    let (width, height) = desc.level_dimensions(0);

    let mut blocks = vec![0u8; usize::try_from(desc.level_bytes(0)).ok()?];
    let use_ = image.decode_level_into(0, &mut blocks).ok()?;
    assert!(
        use_.is_exact(),
        "file {file_id} leaves {} words over: the decoder is wrong",
        use_.residue()
    );

    let mut pixels = vec![0u8; rgba8_len(width, height)?];
    expand_into(desc.format, width, height, &blocks, &mut pixels).ok()?;
    Some(SourceImage {
        width,
        height,
        pixels,
    })
}

/// The worn composite item ids the textured picture wears, chosen out of
/// the **retail item table** rather than written down.
///
/// A literal id here would be a constant nobody can check: the archive
/// decides which items exist, and an id that stopped resolving would make
/// this test silently draw a bare body again. What is written down is the
/// predicate instead — a record that exists, that names geometry for this
/// sex, whose own composite type maps to a body component, and whose
/// pair-A colour image is present so the piece can composite at all.
///
/// At most one piece per component, so several pieces exercise several
/// rect sets rather than overwriting one rect.
///
/// **This is a fixture chooser, not a check.** It selects on record
/// properties only; whether the loop under test then *reaches* the pieces
/// is what the caller asserts, and the two are independent.
#[allow(
    clippy::expect_used,
    clippy::panic,
    reason = "test scaffolding; clippy.toml grants both inside tests and this is a test helper"
)]
fn worn_candidates(data: &CompositeData, sex: Sex) -> Vec<u16> {
    /// Enough to cover more than one component without lengthening the
    /// picture's part list past what a reader can check by eye.
    const WANTED: usize = 3;

    let mut out = Vec::new();
    let mut components: Vec<u8> = Vec::new();
    // Item id 0 has no record by definition.
    for id in 1..u16::MAX {
        let Some(item) = data.item(u32::from(id)) else {
            continue;
        };
        let files = item.files(sex);
        if files.geometry == 0 || files.colour_a == 0 {
            continue;
        }
        let Some(component) = component_for_type(item.composite_type()) else {
            continue;
        };
        if components.contains(&component.index()) {
            continue;
        }
        components.push(component.index());
        out.push(id);
        if out.len() == WANTED {
            break;
        }
    }
    assert!(
        !out.is_empty(),
        "the item table names no wearable piece for sex {}: a record with geometry, a known \
            composite type and a pair-A colour image. The item record is read wrong or the table \
            did not load",
        sex.index()
    );
    out
}

/// The texel extent an atlas for `slot` must have at `res`, or `None` for
/// a slot the compositor never writes.
///
/// **This is the external referent the per-draw check is absolute
/// against.** It reads the composite dimension table
/// (`512x256 | 512x512 | 256x128 | 0x0 | 0x0 | 0x0`) through
/// `slot_desc`, and `Atlas::new` sizes its allocation the same way from
/// the slot the *compositor plan* named. A draw's expectation comes from
/// the slot the *material section* named. Two independent producers of a
/// slot, compared against one table neither of them wrote — which is what
/// makes the comparison a measurement rather than a round trip through
/// the map that performed the join.
fn slot_extent(slot: TexBlitId, res: CompositeRes) -> Option<(u32, u32)> {
    let desc = slot_desc(slot);
    desc.format?;
    Some((desc.width / res.scale(), desc.height / res.scale()))
}

/// **The negative control for the per-draw atlas check**, and the reason
/// that check discriminates at all.
///
/// The check compares the bound atlas's extent against
/// [`slot_extent`] for the slot the material named. It can only catch a
/// mis-join if the three composited slots have **distinct** extents, so
/// that is asserted here rather than assumed — and then the one-atlas
/// defect is constructed and the comparison is asserted to fail.
///
/// The one-atlas defect is one a domain check misses:
/// binding a single atlas for the whole character leaves *"some geoset
/// resolved to an atlas"* passing, because that assertion is about the domain
/// of `layer → slot → atlas` and the defect lives in `slot → atlas`.
///
/// Fails on two composited slots given one extent — which would be a wrong
/// dimension-table read, since its three are `512x256`, `512x512` and
/// `256x128`; or an extent comparison that ignores one axis, since no two of
/// the three differ in width alone.
#[test]
fn the_three_composited_slots_have_extents_that_tell_them_apart() {
    for res in [CompositeRes::Full, CompositeRes::Half] {
        let extents: Vec<(TexBlitId, (u32, u32))> =
            [TexBlitId::Skin, TexBlitId::Armour, TexBlitId::Emblem]
                .into_iter()
                .map(|slot| {
                    (
                        slot,
                        slot_extent(slot, res).expect("a composited slot has an extent"),
                    )
                })
                .collect();

        for (i, (slot, extent)) in extents.iter().enumerate() {
            for (other, other_extent) in extents.iter().skip(i + 1) {
                assert_ne!(
                    extent, other_extent,
                    "{slot:?} and {other:?} share an extent at {res:?}, so an \
                     atlas bound to the wrong one of them is invisible to \
                     the per-draw check"
                );
            }
        }

        // THE DEFECT, CONSTRUCTED: every part bound the SKIN atlas. A
        // geoset whose material names ARMOUR then carries skin texels,
        // and the check must fail on it.
        let bound = slot_extent(TexBlitId::Skin, res).expect("skin has an extent");
        let named = slot_extent(TexBlitId::Armour, res).expect("armour has an extent");
        assert_ne!(
            bound, named,
            "the one-atlas defect must be RED at {res:?}; if this passes, \
             the per-draw check in the retail test is loaded and does not \
             fire"
        );
    }
}

/// **The atlas mapping, applied.** Which composite atlas a geoset's
/// material samples, or `None` when it samples the model's own textures.
///
/// Takes the **first layer that names a composited slot**. A material's
/// layers are a multi-texture stack and Eden binds one image, so the choice is
/// stated rather than implied: the base albedo is the layer whose selector
/// reaches a composite destination, and the later ones are detail passes Eden
/// does not draw.
///
/// The **binary dialect returns `None`**, and that is a gap rather than a
/// result: `BinaryMaterials` deliberately offers no `layers_of`, because
/// the binary material record counts *textures*, not layers, so the layer
/// array has no per-material partition.
fn layer_slot(materials: &MaterialSection, index: MaterialIndex) -> Option<TexBlitId> {
    let material = materials.layered.materials.get(usize::from(index.0))?;
    materials
        .layered
        .layers_of(material)
        .iter()
        .filter_map(|layer| blit_slot_for(layer.combine))
        .find(|slot| is_composited(*slot))
}

#[allow(
    clippy::expect_used,
    clippy::panic,
    reason = "test scaffolding; clippy.toml grants both inside tests and this is a test helper"
)]
fn open_archive() -> Option<LegacyArchive<File>> {
    let Some(path) = eden_core::retail::game_dat_path() else {
        announce_skip("EDEN_GAME_DAT not set");
        return None;
    };
    let file = match File::open(&path) {
        Ok(file) => file,
        Err(error) => {
            if let Some(reason) = skip_reason(&error) {
                announce_skip(&reason);
                return None;
            }
            panic!("open {}: {error}", path.display());
        }
    };
    Some(LegacyArchive::open(file).expect("parse the archive header/mft/directory"))
}

#[allow(
    clippy::expect_used,
    clippy::panic,
    reason = "test scaffolding; clippy.toml grants both inside tests and this is a test helper"
)]
fn resolve_character(archive: &mut LegacyArchive<File>) -> ResolvedModel {
    let bytes = read_file(archive, COMPOSITE_DATA_FILE_ID)
        .unwrap_or_else(|| panic!("composite data file {COMPOSITE_DATA_FILE_ID} is not readable"));
    let data = CompositeData::parse(&bytes).expect("the retail composite data file parses");
    resolve(&data, APPEARANCE_WORD, &[], CTOR_FLAGS).expect("the synthetic appearance resolves")
}

struct GeometryChunk {
    geometry: Vec<u8>,
    texture_names: u32,
}

/// The reason is returned rather than folded into a `None`: *"no geometry
/// chunk"*, *"the container did not parse"* and *"the file is
/// unreadable"* are three different findings.
fn geometry_chunk(
    archive: &mut LegacyArchive<File>,
    file_id: u32,
) -> Result<GeometryChunk, &'static str> {
    let plain = read_file(archive, file_id).ok_or("unreadable or over the size ceiling")?;
    let chunks = MapChunks::parse(&plain).map_err(|_| "not an FFNA container")?;
    let mut geometry = None;
    let mut texture_names = 0;
    for chunk in chunks.iter() {
        match raw_chunk_id(chunk) {
            GEOMETRY_CHUNK_ID => geometry = Some(chunk.bytes.to_vec()),
            STRING_TABLE_CHUNK_ID => texture_names = leading_u32(chunk.bytes).unwrap_or(0),
            _ => {}
        }
    }
    Ok(GeometryChunk {
        geometry: geometry.ok_or("an FFNA container with no 0x0FA0 geometry chunk")?,
        texture_names,
    })
}

fn read_file(archive: &mut LegacyArchive<File>, file_id: u32) -> Option<Vec<u8>> {
    let mft = archive.find_mft_index(file_id)?;
    let stream = u16::from(archive.entry(mft)?.stream_index);
    let raw = archive
        .read_raw(SourceKey::Archive { file_id, stream })
        .ok()?;
    plaintext(raw)
}

fn plaintext(raw: RawStream) -> Option<Vec<u8>> {
    match raw.compression {
        Compression::Stored => Some(raw.bytes),
        Compression::Compressed => {
            // The trailer record is not compressed data.
            let (body, len) = eden_container::legacy::split_plain_size_trailer(&raw.bytes)?;
            if u64::from(len) >= MAX_PLAIN {
                return None;
            }
            let mut out = vec![0u8; usize::try_from(len).ok()?];
            eden_compress::decompress_into(body, &mut out, None).ok()?;
            Some(out)
        }
    }
}

fn raw_chunk_id(chunk: &eden_assets::map::RawChunk<'_>) -> u32 {
    chunk.id.base.id() | (u32::from(chunk.id.variant) << 24) | (u32::from(chunk.id.stage) << 28)
}

fn leading_u32(bytes: &[u8]) -> Option<u32> {
    let mut buf = [0u8; 4];
    buf.copy_from_slice(bytes.get(..4)?);
    Some(u32::from_le_bytes(buf))
}

/// Announces a skip, or turns it into a failure under [`REQUIRE_ENV`].
///
/// The wording is deliberate: a bare `skipping:` reads as a pass in a
/// scrolling log and `SKIPPED -- NOT A PASS` does not.
///
/// # Panics
///
/// If `EDEN_REQUIRE_GAME_DAT=1` and the archive was not reachable.
fn announce_skip(reason: &str) {
    let required = std::env::var_os(REQUIRE_ENV).is_some_and(|value| value == "1");
    assert!(
        !required,
        "{REQUIRE_ENV}=1 but the archive is unusable: {reason}"
    );
    println!("SKIPPED -- NOT A PASS: {reason}");
}

fn skip_reason(error: &std::io::Error) -> Option<String> {
    const ERROR_SHARING_VIOLATION: i32 = 32;
    let path = eden_core::retail::game_dat_path().unwrap_or_default();
    let path = path.display();
    if error.kind() == std::io::ErrorKind::NotFound {
        return Some(format!(
            "{path} not present -- set EDEN_GAME_DAT to an archive on this machine"
        ));
    }
    if error.raw_os_error() == Some(ERROR_SHARING_VIOLATION) {
        return Some(format!(
            "{path} is locked by another process -- the retail client \
             opens it with a share mode that excludes readers, so point \
             EDEN_GAME_DAT at a copy rather than closing the game"
        ));
    }
    None
}

/// One geoset's two palettes: at rest, and at the moved tick.
///
/// Named because `clippy::type_complexity` refuses the bare tuple, and the
/// PAIR is the point rather than an implementation detail: the test's whole
/// proof is that the two differ.
type RestAndMoved = (Vec<[[f32; 4]; 3]>, Vec<[[f32; 4]; 3]>);

/// **THE SKINNED PICTURE: a real retail character drawn through the transform
/// palette, and the same character at a different tick.**
///
/// Three frames of one subject, all written before any assertion:
///
/// | BMP | palette | what it is |
/// |---|---|---|
/// | `mesh-skinned-none` | `None` | the unskinned picture: every part at `pc.model` |
/// | `mesh-skinned-rest` | `Pose::rest` | the palette path, at the rest pose |
/// | `mesh-skinned-moved` | `Pose::at_tick` | the same character, posed |
///
/// # Why three frames and not one, which is the whole design
///
/// A single skinned screenshot proves nothing here, and the reason is in
/// `Pose::rest`'s own docs: for a skeleton with no keys *"every matrix here
/// is exactly the identity, so the geoset's vertex positions are already in
/// the right place and the palette is a formality."* **Most retail
/// skeletons are bind-pose** (`real_model_pose.rs`),
/// so the obvious version of this test would upload an identity palette,
/// produce a correct-looking character, and be **bit-identical to the
/// unskinned frame** — passing whether the palette path worked or not. That
/// is the *check that agrees* shape arriving as a screenshot.
///
/// So the load-bearing comparison is **rest against moved**. Everything
/// else about those two frames is identical — same meshes, same camera,
/// same rig, same draw order, same base colours — so a difference between
/// them can only have come through the palette.
///
/// # The lookup, and why it is `uncompacted_lookup` rather than `Pose::matrix`
///
/// Skeleton file 15018 sets flag bit `0x1000_0000` on all of its transforms,
/// so the compaction empties the palette and `Pose::matrix` refuses every id
/// this character's geosets name; they resolve against the uncompacted array.
/// What bit 28 means is assumed (`skeleton.rs`). **The choice sits at this call
/// site on purpose**: when bit 28 is settled, this line changes and nothing
/// else does.
#[test]
#[ignore = "requires the retail archive (4.2 GB) and a Vulkan device; not present in CI"]
#[allow(
    clippy::too_many_lines,
    reason = "one linear harness: resolve, pose, upload, compose, render three frames, report"
)]
fn draws_the_retail_character_skinned() {
    use eden_assets::model::{
        Pose, SKELETON_CHUNK_ID, Skeleton, group_palette_rows, uncompacted_lookup,
    };
    // The composite-type -> component table is installed from the game executable at
    // run time; this test has made-up rows.
    eden_assets::composite::use_test_components();

    let Some(device) = device_or_skip("the mesh skinned retail picture") else {
        return;
    };
    let Some(mut archive) = open_archive() else {
        return;
    };
    let model = resolve_character(&mut archive);

    // The composite's ONE skeleton. The parts are
    // pushed into the skeleton's model; none of the six part files carries a
    // `0x0FA1` chunk of its own.
    let skeleton_bytes =
        read_file(&mut archive, model.skeleton.geometry).expect("the skeleton file is readable");
    let chunks = MapChunks::parse(&skeleton_bytes).expect("the skeleton file is an FFNA");
    let chunk = chunks
        .iter()
        .find(|c| raw_chunk_id(c) == SKELETON_CHUNK_ID)
        .expect("the skeleton file carries a 0x0FA1 chunk");
    let skeleton = Skeleton::parse(chunk.bytes).expect("the retail skeleton parses");
    let rest = Pose::rest(&skeleton).expect("the rest pose composes");

    // A tick at which a bone has actually moved. SCANNED rather than
    // assumed: a hard-coded tick that happened to land inside every track's
    // clamp would give two identical frames, and the assertion below would
    // then read as a palette failure when it was a fixture failure.
    // The tick with the LARGEST departure from rest, not the first one
    // that differs at all: a small move is enough for an assertion and not
    // enough for a human to see, which is the wrong trade for a picture
    // whose stated instrument is somebody opening it.
    let mut moved: Option<(i32, Pose, f32)> = None;
    for tick in [
        1_000, 10_000, 25_000, 50_000, 100_000, 250_000, 500_000, 1_000_000, 2_000_000, 5_000_000,
    ] {
        let Ok(pose) = Pose::at_tick(&skeleton, tick) else {
            continue;
        };
        // Largest per-bone translation delta: the component a viewer sees.
        let delta = pose
            .world_matrices()
            .iter()
            .zip(rest.world_matrices())
            .map(|(a, b)| {
                (0..3)
                    .map(|axis| (a.rows[axis][3] - b.rows[axis][3]).abs())
                    .fold(0.0_f32, f32::max)
            })
            .fold(0.0_f32, f32::max);
        if moved.as_ref().is_none_or(|(_, _, best)| delta > *best) {
            moved = Some((tick, pose, delta));
        }
    }
    let moved = moved.filter(|(_, _, delta)| *delta > 0.0);
    let (tick, moved, delta) = moved.expect(
        "no scanned tick moves a bone, so a skinned picture of this subject \
         could not be distinguished from an unskinned one and would prove \
         nothing",
    );
    println!("--- the skinned mesh picture ---");
    println!(
        "skeleton {}: {} transforms, bind_pose {}, largest bone move {delta:.2} \
         world units at tick {tick}",
        model.skeleton.geometry,
        skeleton.transforms().len(),
        skeleton.is_bind_pose()
    );

    let (target, mut pass) = depth_target_and_pass(&device);
    let mut meshes = Vec::new();
    let mut palettes: Vec<RestAndMoved> = Vec::new();
    let mut min = [f32::INFINITY; 3];
    let mut max = [f32::NEG_INFINITY; 3];

    for (index, part) in std::iter::once(&model.skeleton)
        .chain(&model.parts)
        .enumerate()
    {
        let Ok(chunk) = geometry_chunk(&mut archive, part.geometry) else {
            continue;
        };
        let Ok(found) = locate_geoset_array(&chunk.geometry, chunk.texture_names) else {
            continue;
        };
        let Ok(walker) = found.geosets() else {
            continue;
        };
        for geoset in walker.flatten() {
            let desc = geoset.mesh_desc(Lod::L0);
            let range = geoset.lod_range(Lod::L0);
            let Some(indices) = geoset
                .index_bytes()
                .get(2 * range.start as usize..2 * range.end as usize)
            else {
                continue;
            };

            let groups = geoset.groups();
            let rest_palette = group_palette_rows(groups, uncompacted_lookup(&rest))
                .unwrap_or_else(|e| panic!("part {} rest palette: {e}", part.geometry));
            let moved_palette = group_palette_rows(groups, uncompacted_lookup(&moved))
                .unwrap_or_else(|e| panic!("part {} moved palette: {e}", part.geometry));

            // The framing box is taken from the POSED vertices and not the
            // stored ones. A palette that moves a limb moves the
            // silhouette, and framing on the unposed box would crop exactly
            // the difference this test exists to show.
            let stride = usize::from(desc.stride.get());
            let bytes = geoset.vertex_bytes();
            for vertex in 0..(desc.vertex_count as usize) {
                let at = vertex * stride + usize::from(desc.position_offset);
                let Some(slice) = bytes.get(at..at + 12) else {
                    break;
                };
                let mut p = [0.0_f32; 3];
                for axis in 0..3 {
                    let mut buf = [0u8; 4];
                    buf.copy_from_slice(&slice[axis * 4..axis * 4 + 4]);
                    p[axis] = f32::from_le_bytes(buf);
                }
                let group = geoset
                    .group_of_vertex(vertex as u32)
                    .map_or(0usize, |g| g.0 as usize);
                for palette in [&rest_palette, &moved_palette] {
                    let Some(m) = palette.get(group.min(palette.len().saturating_sub(1))) else {
                        continue;
                    };
                    for axis in 0..3 {
                        let r = m[axis];
                        let v = r[0] * p[0] + r[1] * p[1] + r[2] * p[2] + r[3];
                        if v.is_finite() {
                            min[axis] = min[axis].min(v);
                            max[axis] = max[axis].max(v);
                        }
                    }
                }
            }

            meshes.push((
                pass.upload_mesh(desc, geoset.vertex_bytes(), indices)
                    .unwrap_or_else(|e| panic!("part {}: {e}", part.geometry)),
                index,
            ));
            palettes.push((rest_palette, moved_palette));
        }
    }

    assert!(
        !meshes.is_empty(),
        "no geoset uploaded, so nothing could draw"
    );
    println!("geosets {}, posed box {min:?} .. {max:?}", meshes.len());

    let camera =
        frame_bounding_box(min, max, GAME_UP, VIEW_AXIS, FOV, 1.0).expect("the box frames");

    // Every geoset's rest palette, then every one's moved palette.
    let posed: Vec<&[crate::mesh::PaletteMatrix]> = palettes
        .iter()
        .map(|(rest_p, _)| rest_p.as_slice())
        .chain(palettes.iter().map(|(_, moved_p)| moved_p.as_slice()))
        .collect();
    let rows = crate::mesh::PaletteRows::new(&device, &posed).expect("rows");
    let build = |which: Option<bool>| -> Vec<MeshDraw<'_>> {
        meshes
            .iter()
            .enumerate()
            .map(|(at, (mesh, index))| MeshDraw {
                cull: crate::FaceCull::None,
                mesh,
                transform: Transform::IDENTITY,
                base_colour: PART_COLOURS[index % PART_COLOURS.len()],
                atlas: None,
                blend: None,
                alpha_test: None,
                palette: match which {
                    None => None,
                    Some(false) => rows.window(at),
                    Some(true) => rows.window(palettes.len() + at),
                },
                stages: None,
                depth: crate::DepthRule::OPAQUE,
                band: crate::DrawBand::OPAQUE,
                pass: 0,
                alpha: crate::DrawAlpha::FULL,
                lights: crate::NO_LIGHTS,
            })
            .collect()
    };

    let none_px = render(&target, &mut pass, &camera, &build(None));
    let none_path = write_bmp(&none_px, EXTENT, "mesh-skinned-none");
    let rest_px = render(&target, &mut pass, &camera, &build(Some(false)));
    let rest_path = write_bmp(&rest_px, EXTENT, "mesh-skinned-rest");
    let moved_px = render(&target, &mut pass, &camera, &build(Some(true)));
    let moved_path = write_bmp(&moved_px, EXTENT, "mesh-skinned-moved");

    let rest_vs_none = identical_fraction(&rest_px, &none_px);
    let moved_vs_rest = identical_fraction(&moved_px, &rest_px);
    println!("no palette:  {}", none_path.display());
    println!(
        "rest:        {}  ({rest_vs_none:.5} identical to no-palette)",
        rest_path.display()
    );
    println!(
        "moved:       {}  ({moved_vs_rest:.5} identical to rest)",
        moved_path.display()
    );
    for (label, px) in [("none", &none_px), ("rest", &rest_px), ("moved", &moved_px)] {
        let ink = measure(px, EXTENT);
        println!(
            "  {label:5}: ink {:6} px, {} x {} silhouette, {} luminance values",
            ink.inked,
            ink.width(),
            ink.height(),
            ink.distinct_luminance
        );
    }

    assert!(
        measure(&rest_px, EXTENT).inked > 0,
        "the skinned frame is empty; the palette put every vertex somewhere \
         off screen, which is a composition failure rather than a framing one"
    );
    // THE LOAD-BEARING ASSERTION, and the two other frames exist to make a
    // failure of it interpretable rather than to be asserted themselves.
    assert!(
        moved_vs_rest < 0.999,
        "the posed frame is {moved_vs_rest:.5} identical to the rest frame. \
         Either the palette is not reaching the vertex stage, or the tick \
         scan found a bone no vertex is bound to. Compare {} against {}",
        moved_path.display(),
        rest_path.display()
    );
}
