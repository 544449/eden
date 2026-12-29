//! The retail-archive checks and surveys of the character and material decode.

use std::collections::BTreeMap;

use super::super::CharacterGeometry;

/// **THE WHOLE PRODUCTION CLIENT CHAIN, AGAINST REAL RETAIL BYTES, WITH NO
/// WINDOW AND NO NETWORK.**
///
/// `load_character` -> `rest_pose` -> `load_model_parts` ->
/// `group_palette_rows` -> `CharacterGeometry::palette`. Every one of those
/// is the function the viewer calls; nothing here is a stand-in.
///
/// # Why this exists when the renderer already has a skinned picture
///
/// `eden-render`'s retail picture composes its palettes **in the test**,
/// because `eden-render` cannot name `Pose`. So it proves the *upload and
/// the shader*, and proves nothing about the path the window actually
/// takes. This is the other half, and the two together are the chain.
///
/// # The assertion is `posed > 0`, and it is the only one that can fail
/// usefully
///
/// **A character drawn unskinned is indistinguishable from one drawn
/// correctly in a still frame**, because a bind pose is the identity, as many
/// retail skeletons' are. So no picture and no
/// bounding box can tell the two apart, and a count of parts that actually
/// received a palette is the only cheap discriminator. That is what
/// `CharacterGeometry::posed` exists for and what this asserts.
///
/// `eden_store::LegacyArchiveSource` and not the provisioned container: it
/// reads the archive directly, so this touches **no network**.
///
/// The posse doll's head camera reads the same character. In the retail archive
/// there is **no** [`super::super::SPHERE_POINT`] on the player skeleton, so the
/// client takes point `0x9a20` and cylinder slot 1.
#[test]
#[ignore = "requires the real Gw.dat (4.2 GB); set EDEN_REQUIRE_GAME_DAT=1 to make a skip a failure"]
fn the_retail_character_decodes_posed_with_a_head_point_and_no_sphere() {
    let Some(path) = crate::retail_dat::game_dat() else {
        return;
    };
    let source = match eden_store::LegacyArchiveSource::open(&path) {
        Ok(source) => source,
        Err(error) => {
            crate::retail_dat::skip(&format!("the retail archive would not open: {error}"));
            return;
        }
    };

    let geometry = super::super::load_character(
        &source,
        super::super::PREGAME_APPEARANCE_WORD,
        Vec::new(),
        super::super::PREGAME_CTOR_FLAGS,
    )
    .expect("the pregame character decodes from the retail archive");

    let lengths: Vec<usize> = (0..geometry.len())
        .map(|i| geometry.palette(i).map_or(0, <[[[f32; 4]; 3]]>::len))
        .collect();
    println!(
        "parts {}, skipped {}, posed {}, palette lengths {lengths:?}",
        geometry.len(),
        geometry.skipped(),
        geometry.posed()
    );

    assert!(!geometry.is_empty(), "no part decoded at all");
    assert!(
        geometry.posed() > 0,
        "every part decoded UNSKINNED. The geometry is fine and the picture \
         would look correct, because a bind pose is the identity -- which is \
         exactly why this is asserted on a count rather than on an image. \
         Look for `no pose:` in the log for which of the four reasons fired."
    );
    assert_eq!(
        geometry.posed(),
        geometry.len(),
        "some parts are posed and others are not, which means the shared \
         skeleton resolves for some geosets and not others -- a geoset/\
         skeleton pairing finding, not a plumbing one"
    );
    // A palette with one entry per GROUP, and a character's parts are
    // multi-group: a length of 1 everywhere would mean the group table was
    // read as a single group and every vertex would draw at one bone.
    assert!(
        lengths.iter().any(|&n| n > 1),
        "every palette has at most one entry, so no part is actually \
         segmented: palette lengths {lengths:?}"
    );

    let ids: Vec<String> = geometry
        .points
        .iter()
        .map(|(id, at)| format!("{id:#x}@{at:?}"))
        .collect();
    println!(
        "sphere {:?}; cylinders {:?}; points {ids:?}; bounds {:?}",
        geometry.bounding_sphere(),
        geometry.cylinders,
        geometry.union_bounds()
    );
    assert_eq!(
        geometry.bounding_sphere(),
        None,
        "a player has no sphere point"
    );
    assert!(geometry.action_point(0x9a20).is_some(), "the head point");
    // The parts' seams weld (`geometry::seams`).
    let weld = geometry.seam_weld();
    println!("seam weld {weld:?}");
    assert!(weld.vertices > 0, "the pregame character has seam vertices");
    // Chapter 4's breath reads the head point's direction too.
    println!(
        "0x9a20 at {:?} facing {:?}",
        geometry.action_point(0x9a20),
        geometry.action_point_direction(0x9a20)
    );
    assert!(
        geometry.action_point_direction(0x9a20).is_some(),
        "the head point's direction"
    );
    assert!(geometry.bounding_cylinder(1).is_some(), "cylinder slot 1");
}

/// The model bound sphere `(model, 2)`: the one [`super::super::SPHERE_POINT`] with
/// slot 2's cylinder radius; none with two such points or no skeleton.
#[test]
fn the_bounding_sphere_is_the_one_sphere_point_with_slot_2s_radius() {
    let mut g = CharacterGeometry::default();
    assert_eq!(g.bounding_sphere(), None, "no skeleton");
    g.points = vec![
        (0x9a20, [0.0, 0.0, -60.0]),
        (super::super::SPHERE_POINT, [1.0, 2.0, -70.0]),
    ];
    g.cylinders = Some([[10.0, 1.0, 0.0], [20.0, 2.0, 0.0], [9.5, 3.0, 0.0]]);
    assert_eq!(g.bounding_sphere(), Some(([1.0, 2.0, -70.0], 9.5)));
    assert_eq!(g.bounding_cylinder(1), Some([20.0, 2.0, 0.0]));
    g.points.push((super::super::SPHERE_POINT, [0.0; 3]));
    assert_eq!(g.bounding_sphere(), None, "two points: no sphere");
}

/// **Retail survey of the binary band/depth rule and the layered
/// `mf 0x40` rule**, per geoset (part) over every model in the archive
/// (deduplicated by MFT slot).
///
/// Prints the binary band histogram, how many binary parts write depth
/// under the client's rule against an op-only rule, and how many
/// layered parts `mf 0x40` stops writing. Asserts only what the client
/// makes certain: every band is one `GRMT_SORT_TABLE` can produce, and
/// no `GRMT` is refused.
///
/// ```text
/// EDEN_GAME_DAT=<archive> cargo test -p eden-client --lib -- --ignored --nocapture binary_draw_order_census
/// ```
#[test]
#[ignore = "requires the real Gw.dat (4.2 GB); set EDEN_REQUIRE_GAME_DAT=1 to make a skip a failure"]
#[allow(
    clippy::too_many_lines,
    reason = "one retail sweep whose counters read top to bottom"
)]
fn the_retail_binary_draw_order_census() {
    use eden_assets::material::amat::GRMT_SORT_TABLE;
    use std::collections::{BTreeMap, BTreeSet};

    let required = std::env::var("EDEN_REQUIRE_GAME_DAT").is_ok_and(|v| v == "1");
    let Some(path) = crate::retail_dat::game_dat() else {
        return;
    };
    let (source, archive) = match (
        eden_store::LegacyArchiveSource::open(&path),
        eden_container::legacy::LegacyArchive::open_path(&path),
    ) {
        (Ok(source), Ok(archive)) => (source, archive),
        (Err(error), _) => {
            assert!(!required, "EDEN_REQUIRE_GAME_DAT=1: {error}");
            println!("SKIPPED -- NOT A PASS: the retail archive would not open ({error}).");
            return;
        }
        (_, Err(error)) => {
            assert!(!required, "EDEN_REQUIRE_GAME_DAT=1: {error}");
            println!("SKIPPED -- NOT A PASS: the retail archive would not open ({error}).");
            return;
        }
    };
    let mut slots = BTreeSet::new();
    let ids: Vec<u32> = archive
        .directory_records()
        .filter(|r| slots.insert(r.mft_index))
        .map(|r| r.file_id)
        .collect();

    let mut models = 0_usize;
    let mut binary_band: BTreeMap<u8, usize> = BTreeMap::new();
    let (mut binary_parts, mut binary_write, mut interim_write) = (0_usize, 0_usize, 0_usize);
    let (mut binary_no_grmt, mut binary_refused) = (0_usize, 0_usize);
    let (mut layered_parts, mut layered_mf40, mut layered_flipped) = (0_usize, 0_usize, 0_usize);
    // Parts that write no depth yet sit in a band the queue does not
    // distance-sort (1..=3, 12..=14): their draw order is visible.
    let unsorted = |band: u8| !matches!(band, 4..=11 | 15 | 16);
    let (mut binary_unsorted_no_write, mut layered_unsorted_no_write) = (0_usize, 0_usize);
    for id in ids {
        let Ok(form) = super::super::fetch_runtime_form(&source, id) else {
            continue;
        };
        let Ok(chunks) = eden_assets::map::MapChunks::parse(&form) else {
            continue;
        };
        let found = super::super::model::model_chunks(&chunks);
        let Some(geometry) = found.geometry else {
            continue;
        };
        let Ok(section) =
            eden_assets::material::MaterialSection::parse(geometry, found.texture_names)
        else {
            continue;
        };
        let Ok(array) = eden_assets::model::locate_geoset_array(geometry, found.texture_names)
        else {
            continue;
        };
        let Ok(walker) = array.geosets() else {
            continue;
        };
        models += 1;
        let amats = super::super::model::binary_amats(&source, Some(&section), found.amat_table);
        let layered_len = section.layered.materials.len();
        for geoset in walker {
            let Ok(geoset) = geoset else {
                break;
            };
            let i = usize::from(geoset.material().0);
            if let Some(material) = section.layered.materials.get(i) {
                let layers = section.layered.layers_of(material);
                if layers.is_empty() {
                    continue;
                }
                layered_parts += 1;
                let (band, write) = super::super::material::layered_draw_order(material, layers);
                layered_unsorted_no_write += usize::from(!write && unsorted(band));
                if material.flags.word0 & 0x40 != 0 {
                    layered_mf40 += 1;
                    let mut without = *material;
                    without.flags.word0 &= !0x40;
                    if super::super::material::layered_draw_order(material, layers).1
                        != super::super::material::layered_draw_order(&without, layers).1
                    {
                        layered_flipped += 1;
                    }
                }
            } else if let Some(j) = i.checked_sub(layered_len)
                && let Some(material) = section.binary.materials.get(j)
            {
                let amat = amats.get(j).cloned().unwrap_or_default();
                binary_parts += 1;
                match amat.grmt {
                    None => binary_no_grmt += 1,
                    Some(grmt) if !grmt.accepted() => binary_refused += 1,
                    Some(_) => {}
                }
                let (band, write) =
                    super::super::material::binary_draw_order(amat.grmt, material.flags.word0);
                *binary_band.entry(band).or_default() += 1;
                binary_write += usize::from(write);
                binary_unsorted_no_write += usize::from(!write && unsorted(band));
                let interim_off = amat.op.is_some_and(|op| {
                    !matches!(op, 0..=2) && eden_assets::material::blend(op).is_some()
                });
                interim_write += usize::from(!interim_off);
            }
        }
    }
    println!("models {models}");
    println!(
        "binary parts {binary_parts}: band histogram {binary_band:?}; write depth {binary_write} \
         (interim rule: {interim_write}); no GRMT {binary_no_grmt}, GRMT refused {binary_refused}"
    );
    println!(
        "layered parts {layered_parts}: mf 0x40 on {layered_mf40}, depth write turned off on {layered_flipped}"
    );
    println!(
        "no depth write in an unsorted band: binary {binary_unsorted_no_write}, layered {layered_unsorted_no_write}"
    );
    assert!(binary_parts > 0, "no binary part was reached");
    assert_eq!(binary_refused, 0, "a retail GRMT is refused by the client");
    assert!(
        binary_band
            .keys()
            .all(|band| *band == 2 || GRMT_SORT_TABLE.contains(band)),
        "{binary_band:?}"
    );
}

/// **The population `map_content::geometry::prop_draw_state_of` changes** on three
/// maps: the prop parts the client's rule (`draw_state_of`) lets write depth
/// and Eden's additive rule does not, as placed parts and distinct `(model, geoset)` pairs. Every one is op
/// 4 `SRCALPHA/ONE` with a `GEQUAL 1/255` test: no opaque or cut-out part.
///
/// ```text
/// EDEN_GAME_DAT=<archive> cargo test -p eden-client --lib -- --ignored --nocapture additive_no_depth_write_population
/// ```
#[test]
#[ignore = "requires the real Gw.dat (4.2 GB); set EDEN_REQUIRE_GAME_DAT=1 to make a skip a failure"]
fn the_retail_additive_no_depth_write_population() {
    use super::super::GeometryPart;

    /// `(map, placed, distinct)`, measured. A posed model's shared template is
    /// in the parts once, not per instance; the models posed for their
    /// visibility tracks add model 20295 on map 290188, models 324448 and
    /// 325054 on map 292251, and models 320478 and 323159 on map 331704.
    const EXPECTED: [(u32, usize, usize); 3] =
        [(290_188, 49, 10), (292_251, 22, 8), (331_704, 10, 10)];
    /// `D3DBLEND_SRCALPHA` / `D3DBLEND_ONE`.
    const SRCALPHA_ONE: (u32, u32) = (5, 2);

    let required = std::env::var("EDEN_REQUIRE_GAME_DAT").is_ok_and(|v| v == "1");
    let Some(path) = crate::retail_dat::game_dat() else {
        return;
    };
    let (Ok(loader), Ok(source)) = (
        crate::map_content::geometry::MapLoader::open_legacy_archive(&path),
        eden_store::LegacyArchiveSource::open(&path),
    ) else {
        assert!(
            !required,
            "EDEN_REQUIRE_GAME_DAT=1 and the archive would not open"
        );
        println!("SKIPPED -- NOT A PASS: the retail archive would not open.");
        return;
    };
    let mut models: BTreeMap<u32, Vec<GeometryPart>> = BTreeMap::new();
    for (map, placed, distinct) in EXPECTED {
        let props = loader.props(map);
        let mut flipped = 0_usize;
        let mut pairs = BTreeMap::new();
        for index in 0..props.len() {
            let (Some(state), Some(origin), Some(part)) = (
                props.part_state(index),
                props.part_origin(index),
                props.part(index),
            ) else {
                continue;
            };
            let parts = models.entry(origin.model_id).or_insert_with(|| {
                let mut parts = Vec::new();
                crate::props::animation::decode_model(&source, origin.model_id, &mut parts, false)
                    .expect("a drawn prop's model decodes");
                parts
            });
            let client = parts
                .iter()
                .find(|p| p.geoset == origin.geoset)
                .map(|p| crate::map_content::geometry::draw_state_of(p.blend))
                .expect("the placed geoset is in its model");
            if client.depth_write == state.depth_write {
                continue;
            }
            assert!(client.depth_write, "the rule only removes a write");
            assert_eq!(state.blend, Some(SRCALPHA_ONE), "{origin:?}");
            assert_eq!(origin.op, Some(4), "{origin:?}");
            assert_eq!(part.6, Some((true, 1.0 / 255.0)), "{origin:?}");
            flipped += 1;
            *pairs
                .entry((origin.model_id, origin.geoset))
                .or_insert(0_usize) += 1;
        }
        println!(
            "map {map}: {flipped} placed, {} distinct {pairs:?}",
            pairs.len()
        );
        assert_eq!((flipped, pairs.len()), (placed, distinct), "map {map}");
    }
}

/// Over every composite item's two geometry files, how many
/// material layers name blit slot 4 (`TexBlitId::EnvironmentCube`, which
/// the client fills with the map's cube or 296939): layered (stage program) and
/// binary (`DX9S` technique) layers counted apart.
#[test]
#[ignore = "requires the real Gw.dat (4.2 GB)"]
fn every_composite_items_slot_4_layers() {
    use eden_assets::composite::{COMPOSITE_DATA_FILE_ID, CompositeData, TexBlitId, blit_slot_for};
    let Some(path) = std::env::var_os("EDEN_GAME_DAT").map(std::path::PathBuf::from) else {
        println!("SKIPPED -- NOT A PASS: set EDEN_GAME_DAT");
        return;
    };
    let provisioning = eden_store::bootstrap_legacy_archive(&path).expect("the archive opens");
    let source = provisioning.source();
    let bytes = super::super::runtime_form::fetch(source.as_ref(), COMPOSITE_DATA_FILE_ID)
        .expect("the composite data");
    let data = CompositeData::parse(&bytes).expect("it parses");
    let files: std::collections::BTreeSet<u32> = data
        .items()
        .iter()
        .flat_map(|item| [item.sex0.geometry, item.sex1.geometry])
        .filter(|&id| id != 0)
        .collect();
    let is_cube = |combine| blit_slot_for(combine) == Some(TexBlitId::EnvironmentCube);
    let (mut read, mut layered, mut binary, mut layered4, mut binary4) = (0, 0, 0, 0, 0);
    let mut with_slot_4 = Vec::new();
    for &file in &files {
        let Ok(form) = super::super::runtime_form::fetch_runtime_form(source.as_ref(), file) else {
            continue;
        };
        let Some(materials) = super::super::model::model_materials(&form) else {
            continue;
        };
        read += 1;
        let l = &materials.layered.layers;
        let b = &materials.binary.layers;
        layered += l.len();
        binary += b.len();
        let (l4, b4) = (
            l.iter().filter(|x| is_cube(x.combine)).count(),
            b.iter().filter(|x| is_cube(x.combine)).count(),
        );
        layered4 += l4;
        binary4 += b4;
        if l4 + b4 > 0 && with_slot_4.len() < 12 {
            with_slot_4.push(file);
        }
    }
    println!(
        "{} geometry files, {read} read: layered layers {layered} (slot 4: {layered4}), \
         binary layers {binary} (slot 4: {binary4}); files with slot 4 (first 12): {with_slot_4:?}",
        files.len()
    );
    assert!(read > 1000, "the survey read the items' files");
    let items: Vec<usize> = data
        .items()
        .iter()
        .enumerate()
        .filter(|(_, item)| {
            with_slot_4.contains(&item.sex0.geometry) || with_slot_4.contains(&item.sex1.geometry)
        })
        .map(|(id, _)| id)
        .take(12)
        .collect();
    println!("composite items with slot-4 layers (first 12): {items:?}");
    assert!(binary4 > 0, "technique layers name the environment cube");
    // The cube those layers then read without a map: it decodes as a cube.
    let fallback = crate::agent_model::model::load_cubes(
        source.as_ref(),
        [crate::dx9s_material::ENVIRONMENT_CUBE_FALLBACK],
    );
    assert_eq!(fallback.len(), 1, "296939 is a cube map");
    // A character wearing one of them decodes that cube for its technique
    // (`part_cube_ids`), for any profession and sex the item resolves on.
    let mut decoded = 0;
    for &item in &items {
        for sex in 0..2_u32 {
            for profession in 1..=10_u32 {
                let appearance = sex | (profession << 20);
                let worn = vec![eden_assets::composite::WornPiece {
                    item_id: u16::try_from(item).expect("an item id"),
                    dye: None,
                }];
                let Ok(geometry) = super::super::load_character(
                    source.as_ref(),
                    appearance,
                    worn,
                    super::super::PREGAME_CTOR_FLAGS,
                ) else {
                    continue;
                };
                if geometry
                    .cubes()
                    .iter()
                    .any(|c| c.file_id == crate::dx9s_material::ENVIRONMENT_CUBE_FALLBACK)
                {
                    decoded += 1;
                }
            }
        }
    }
    println!("characters wearing them that decode the fallback cube: {decoded}");
    assert!(decoded > 0, "a wearer samples the environment cube");
}
