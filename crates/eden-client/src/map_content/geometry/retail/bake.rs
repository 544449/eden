//! The retail prop bake: hidden geosets, cut-outs, shading and the budget.

use super::{archive_source, chosen_maps};
use crate::map_content::geometry::{PropPolicy, load_map, load_props};

/// **A model's default state hides its other states' geosets**.
///
/// The models are `real_vis_tracks.rs`' examples: 38319 hides
/// geoset {2} of 3, 89507 {1} of 2, 91260 {1, 2} of 3; 17141 hides every
/// geoset, which must be `Ok(0)` rather than a refused model.
///
/// Fails when the filter is dropped, the hidden set is taken as "shown", or an
/// all-hidden model is reported as an error.
#[test]
#[ignore = "requires the real Gw.dat (4.2 GB); set EDEN_REQUIRE_GAME_DAT=1 to make a skip a failure"]
fn a_models_default_state_hides_its_other_geosets() {
    let Some(source) = archive_source() else {
        return;
    };
    for (model, parts_expected) in [(38_319_u32, 2_usize), (89_507, 1), (91_260, 1), (17_141, 0)] {
        let mut parts = Vec::new();
        let decoded = crate::geometry::load_model_parts(&source, model, None, &mut parts)
            .unwrap_or_else(|reason| panic!("model {model} refused: {reason}"));
        assert_eq!(
            (decoded, parts.len()),
            (parts_expected, parts_expected),
            "model {model}: its default state should leave {parts_expected} geosets drawn"
        );
    }
}

/// **The cut-out, on the real archive: how much of a real map cuts out,
/// and off which material ops.**
///
/// # Why this test exists rather than a picture
///
/// *"Foliage cuts out now"* is not checkable from a screenshot: a leaf card
/// drawn as an opaque rectangle and one drawn as a leaf are the same
/// geometry in the same place with the same texels on it, and the
/// difference is a few hundred discarded fragments. So the instrument is
/// the POPULATION — how many parts carry a test, and which references they
/// ask for — printed per map and asserted only where a zero would mean the
/// material op never reached the bake.
///
/// # What it asserts, and what it deliberately does not
///
/// It asserts that Divine Coast's foliage cuts out at all, that the
/// references are drawn from the closed set, and that props and foliage agree
/// on it. It does **not** assert which ops retail authors, or a ratio: that is
/// data, and it moves with a patch.
///
/// Fails on a `bake_instance` or `bake_one` that drops the test; an
/// `alpha_test_of` that returns `None` for everything (`parts_cut_out`
/// collapses to 0 and the assertion names it); one that returns `Some` for
/// everything, including op 0 and the modulate rows, which the closed-set check
/// catches; a reference handed over unnormalised, which leaves the `0..=1`
/// band; and a `parts_cut_out` counted over the model cache rather than the
/// baked parts, which would exceed the part count.
#[test]
#[ignore = "requires the real Gw.dat (4.2 GB); set EDEN_REQUIRE_GAME_DAT=1 to make a skip a failure"]
fn the_retail_bake_cuts_out_the_parts_whose_materials_ask_for_it() {
    /// Divine Coast: the reference map, all textured. The one id this test
    /// requires a cut-out on.
    const REFERENCE_MAP: u32 = 33_665;

    /// Every alpha reference a material can ask for, as a raw
    /// `0..=255` value:
    /// `0x00` (op 5), `0x01` and `0x80` (the two
    /// `GEQUAL` arms), `0xC0` (sharp cutout), and their `0xFF - ref`
    /// inversions `0xFF`, `0xFE`, `0x7F`, `0x3F`. A value outside this set
    /// means something invented one.
    const LADDER: [u8; 8] = [0x00, 0x01, 0x80, 0xC0, 0x3F, 0x7F, 0xFE, 0xFF];

    let Some(source) = archive_source() else {
        return;
    };
    let dat = eden_core::retail::game_dat_path().unwrap_or_default();
    let Some(tables) = crate::map_content::foliage::tables_beside(&dat) else {
        println!("SKIPPED -- NOT A PASS: no foliage tables in the Gw.exe beside the archive");
        return;
    };

    let mut maps = vec![REFERENCE_MAP];
    maps.extend(chosen_maps().into_iter().filter(|id| *id != REFERENCE_MAP));

    let mut reference_cut = 0_usize;
    let mut any_prop_cut = 0_usize;
    for file_id in maps {
        let props = load_props(&source, file_id, PropPolicy::default());
        let prop_outcome = props
            .outcome()
            .unwrap_or_else(|| panic!("map {file_id}: load_props reported nothing"));
        let foliage = crate::map_content::foliage::draw::load_map_foliage_models(
            &source,
            file_id,
            crate::map_content::foliage::draw::FoliagePolicy::default(),
            Some(&tables),
        );
        let foliage_outcome = foliage
            .outcome()
            .unwrap_or_else(|| panic!("map {file_id}: foliage reported nothing"));

        // The histogram is over `part`, not over the private field: the
        // value a composition root can reach is the one that matters.
        let mut hist: std::collections::BTreeMap<(bool, u8), usize> =
            std::collections::BTreeMap::new();
        let mut tested = 0_usize;
        let mut total = 0_usize;
        let mut index = 0_usize;
        while let Some(part) = props.part(index) {
            total += 1;
            if let Some((greater_equal, normalised)) = part.6 {
                tested += 1;
                hist.entry((greater_equal, raw_reference(normalised)))
                    .and_modify(|n| *n += 1)
                    .or_insert(1);
            }
            index += 1;
        }
        let prop_parts = total;
        let prop_tested = tested;
        index = 0;
        while let Some(part) = foliage.part(index) {
            total += 1;
            if let Some((greater_equal, normalised)) = part.6 {
                tested += 1;
                hist.entry((greater_equal, raw_reference(normalised)))
                    .and_modify(|n| *n += 1)
                    .or_insert(1);
            }
            index += 1;
        }
        println!(
            "map {file_id}: props {prop_tested} of {prop_parts} cut out \
             ({} with no op read), foliage {} of {} cut out ({} with no op \
             read); references {hist:?}",
            prop_outcome.parts_op_unread,
            tested - prop_tested,
            total - prop_parts,
            foliage_outcome.parts_op_unread,
        );

        // The counter and the accessor are ONE fact and must not drift.
        assert_eq!(
            prop_outcome.parts_cut_out, prop_tested,
            "map {file_id}: PropsOutcome::parts_cut_out and MapProps::part disagree"
        );
        assert_eq!(
            foliage_outcome.parts_cut_out,
            tested - prop_tested,
            "map {file_id}: FoliageOutcome::parts_cut_out and MapFoliage::part disagree"
        );
        assert!(
            prop_outcome.parts_cut_out <= prop_parts,
            "map {file_id}: more cut-out parts than parts"
        );
        // THE TWO KINDS OF ZERO MUST NOT MERGE. A part whose op was never
        // read cannot also be cut out, so the two buckets are disjoint and
        // together they cannot exceed the population. A `parts_op_unread`
        // that counted every part -- the shape a copy-paste of the
        // `parts_cut_out` filter would produce -- fails here.
        assert!(
            prop_outcome
                .parts_cut_out
                .saturating_add(prop_outcome.parts_op_unread)
                <= prop_parts,
            "map {file_id}: {} cut out + {} with no op read exceeds {prop_parts} prop parts",
            prop_outcome.parts_cut_out,
            prop_outcome.parts_op_unread,
        );
        assert!(
            foliage_outcome
                .parts_cut_out
                .saturating_add(foliage_outcome.parts_op_unread)
                <= total - prop_parts,
            "map {file_id}: {} cut out + {} with no op read exceeds {} foliage parts",
            foliage_outcome.parts_cut_out,
            foliage_outcome.parts_op_unread,
            total - prop_parts,
        );
        // Divine Coast is the reference map: every part with no op is one
        // whose draw is its DX9S pass. A regressed layered material walk
        // leaves a part with neither, and the cut-out count alone cannot
        // see that.
        //
        // A layered material that takes a fixed pixel-program technique
        // (`crate::layered_ps`) takes its blend from the `DX9S` pass and
        // leaves `op` `None` by design (`geometry::material::blend_inputs`):
        // such a part has a technique.
        if file_id == REFERENCE_MAP {
            let mut no_op = 0_usize;
            let mut neither = Vec::new();
            for i in 0..prop_parts {
                if props.part_origin(i).is_some_and(|o| o.op.is_none()) {
                    no_op += 1;
                    if props.part_dx9s(i).is_none() {
                        neither.push(props.part_origin(i));
                    }
                }
            }
            assert_eq!(
                no_op, prop_outcome.parts_op_unread,
                "map {REFERENCE_MAP}: PartOrigin::op and parts_op_unread disagree"
            );
            assert!(
                neither.is_empty(),
                "map {REFERENCE_MAP}: {} prop parts read no op and have no DX9S pass: {:?}",
                neither.len(),
                neither.iter().take(6).collect::<Vec<_>>()
            );
            assert_eq!(
                foliage_outcome.parts_op_unread, 0,
                "map {REFERENCE_MAP}: a foliage part read no op"
            );
        }

        for ((greater_equal, raw), count) in &hist {
            assert!(
                LADDER.contains(raw),
                "map {file_id}: {count} parts ask for ALPHAREF {raw:#04x} \
                 (greater_equal {greater_equal}), which the client's ladder \
                 cannot produce"
            );
        }

        if file_id == REFERENCE_MAP {
            reference_cut = tested - prop_tested;
        }
        any_prop_cut += prop_outcome.parts_cut_out;
    }

    assert!(
        reference_cut > 0,
        "map {REFERENCE_MAP} baked no cut-out FOLIAGE at all; the material \
         op is not reaching the bake, and every plant draws as a stack of \
         opaque rectangles"
    );
    assert!(
        any_prop_cut > 0,
        "no sampled map baked a cut-out PROP; the foliage half can pass on \
         its own if only `bake_one` carries the field"
    );
}

/// A normalised reference back to the raw `0..=255` value.
///
/// Exact: `alpha_test_of` divides a `u8` by `255.0`, which is lossless in
/// `f32`, so this round-trips every reachable value. Used only to print
/// and to check membership of the ladder's closed set — a value that did
/// NOT come from a `u8 / 255.0` lands outside it, which is the point.
fn raw_reference(normalised: f32) -> u8 {
    let scaled = normalised * 255.0;
    if scaled.is_finite() && (0.0..=255.0).contains(&scaled) {
        scaled.round() as u8
    } else {
        // Not reachable from the ladder; deliberately a value the closed
        // set above does not contain, so it fails loudly rather than
        // rounding into a legal one.
        0x55
    }
}

/// What a map's props cost to bake, on the maps the terrain sweep picked by
/// content. Every instance is baked into its own vertex block, so the cost is
/// instances x their models' geometry. Fails when a map exhausts the default
/// budget, or a counter does not close.
#[test]
#[ignore = "requires the real Gw.dat (4.2 GB); set EDEN_REQUIRE_GAME_DAT=1 to make a skip a failure"]
fn the_retail_prop_bake_fits_the_default_budget() {
    let Some(source) = archive_source() else {
        return;
    };
    let mut worst = 0_usize;
    let mut drew = 0_usize;
    for file_id in chosen_maps() {
        let started = std::time::Instant::now();
        let props = load_props(&source, file_id, PropPolicy::default());
        let elapsed = started.elapsed();
        let outcome = props
            .outcome()
            .unwrap_or_else(|| panic!("map {file_id}: load_props reported nothing"));
        println!(
            "map {file_id}: {outcome:?} parts={} bounds={:?} in {elapsed:?}",
            props.len(),
            props.bounds()
        );
        println!(
            "map {file_id} textures: {} named, {} decoded, {} refused; {} of {} parts \
             textured, {} fall back to the flat colour",
            outcome.textures_named,
            outcome.textures_decoded,
            outcome.textures_refused,
            outcome.parts_textured,
            props.len(),
            props.len() - outcome.parts_textured,
        );

        // **The texture counters must CLOSE.** A bucket that does not close
        // is how a silently dropped texture looks like a map whose props
        // simply name fewer -- the same reason the four instance counters
        // above close. Asserted rather than printed, because the printed
        // line is what a reader believes and nothing re-derives it.
        assert_eq!(
            outcome.textures_decoded + outcome.textures_refused,
            outcome.textures_named,
            "map {file_id}: every named texture is either decoded or refused"
        );
        assert_eq!(
            props.textures().len(),
            outcome.textures_decoded,
            "map {file_id}: the decoded list and its count are one fact"
        );
        assert!(
            outcome.parts_textured <= props.len(),
            "map {file_id}: a part cannot be textured twice"
        );
        // **A refused id must leave NO entry**, because an entry the caller
        // uploads is an empty atlas and an empty atlas draws opaque black.
        let mut named: Vec<u32> = Vec::new();
        let mut index = 0_usize;
        while let Some((_, _, _, _, _, texture, _)) = props.part(index) {
            if let Some(id) = texture
                && !named.contains(&id)
            {
                named.push(id);
            }
            // The stage program's layers are named too.
            // So are its later passes' layers, the picked DX9S technique's and
            // the instance lightmap: `load_prop_textures` decodes
            // `MaterialStages::texture_ids` plus `lightmap`.
            for mod2x in [false, true] {
                if let Some(Ok(stages)) = props.part_stages(index, mod2x) {
                    let later = stages
                        .later
                        .iter()
                        .filter_map(|pass| pass.as_ref().ok())
                        .flat_map(|pass| pass.program.textures.iter());
                    for id in stages.textures.iter().chain(later).flatten() {
                        if !named.contains(id) {
                            named.push(*id);
                        }
                    }
                }
            }
            let dx9s = props
                .part_dx9s(index)
                .into_iter()
                .flat_map(|technique| technique.textures.iter().flatten().copied());
            for id in dx9s.chain(props.part_lightmap(index)) {
                if !named.contains(&id) {
                    named.push(id);
                }
            }
            index += 1;
        }
        assert_eq!(
            named.len(),
            outcome.textures_named,
            "map {file_id}: the parts and the loader must name the same set"
        );
        for texture in props.textures() {
            assert!(
                named.contains(&texture.file_id()),
                "map {file_id}: texture {} is decoded and no part names it",
                texture.file_id()
            );
            assert_eq!(
                texture.pixels().len(),
                4 * texture.width() as usize * texture.height() as usize,
                "map {file_id}: texture {} is not R8G8B8A8",
                texture.file_id()
            );
        }

        // **How far baked prop geometry reaches outside the map rect, and
        // whether it is one prop or many.** `Scene` frames the union of what is
        // loaded, so spill widens the camera: a handful of enormous props
        // would be a bake defect, spread over hundreds it is what the game
        // authored.
        let map = load_map(&source, file_id);
        if let Some(terrain) = map.terrain() {
            let origin = terrain.origin();
            let cells = terrain.column_step()[0];
            let rect_min = [
                origin[0],
                origin[1] - cells * f32::from(u16::try_from(terrain.rows() - 1).unwrap_or(0)),
            ];
            let rect_max = [
                origin[0] + cells * f32::from(u16::try_from(terrain.columns() - 1).unwrap_or(0)),
                origin[1],
            ];
            let mut outside = 0_usize;
            let mut worst = 0.0_f32;
            let mut index = 0_usize;
            while let Some((_, _, _, min, max, _, _)) = props.part(index) {
                let over = (rect_min[0] - min[0])
                    .max(rect_min[1] - min[1])
                    .max(max[0] - rect_max[0])
                    .max(max[1] - rect_max[1]);
                if over > 0.0 {
                    outside += 1;
                    worst = worst.max(over);
                }
                index += 1;
            }
            println!(
                "map {file_id}: {outside} of {index} prop parts reach outside the \
                 map rect, worst by {worst:.0} world units ({:.1} cells)",
                worst / cells
            );
        }
        // A map that authors no props, or one with no path table, is a valid
        // state and not a gap.
        if matches!(
            outcome.skipped,
            Some("no props chunk" | "no props path table")
        ) {
            continue;
        }
        assert_eq!(outcome.skipped, None, "map {file_id} must load its props");
        assert!(
            !outcome.budget_spent,
            "map {file_id} exhausted the default budget at {} bytes; the \
             constant no longer covers retail",
            outcome.baked_bytes
        );
        assert_eq!(
            outcome.unresolved_indices, 0,
            "map {file_id}: every filename_index resolves on retail -- the \
             survey counted 297,916 of 297,916"
        );
        assert_eq!(
            outcome.skew_bases, 0,
            "map {file_id}: every retail basis is orthonormal to 1e-3"
        );
        // **The accounting identity, not "nothing was refused".** A model
        // that will not decode is a real state. What must hold is that every
        // instance is in exactly one bucket, because a bucket that does not
        // close is how a silently dropped instance looks like a map with fewer
        // props.
        assert_eq!(
            outcome.instances_drawn + outcome.unresolved_indices + outcome.instances_refused_model,
            outcome.instances,
            "map {file_id}: {outcome:?} does not account for every instance"
        );
        worst = worst.max(outcome.baked_bytes);
        drew += 1;
    }
    println!("worst baked_bytes over the spread: {worst} across {drew} maps");
    assert!(
        drew > 0,
        "at least one map in the spread must have authored props, or this \
         checked nothing"
    );
}

/// **The orange platforms the game draws in shade carry flag bit 3**:
/// on map 165811 some instances of model 127520, and not
/// all, take no directional light (`PROP_NO_DIRECTIONAL_FLAG`): the flag
/// is per placed instance. Fails when the flag is not read, is read off the
/// wrong byte, or is taken per model.
#[test]
#[ignore = "requires the real Gw.dat (4.2 GB); set EDEN_REQUIRE_GAME_DAT=1 to make a skip a failure"]
fn retail_the_shaded_platform_takes_no_directional_light() {
    const MAP: u32 = 165_811;
    const PLATFORM: u32 = 127_520;
    let Some(source) = archive_source() else {
        return;
    };
    let props = load_props(&source, MAP, PropPolicy::default());
    let (mut platform, mut platform_off, mut off) = (0_usize, 0_usize, 0_usize);
    let mut index = 0;
    while props.part(index).is_some() {
        let dark = props.part_no_directional(index);
        off += usize::from(dark);
        if props
            .part_origin(index)
            .is_some_and(|o| o.model_id == PLATFORM)
        {
            platform += 1;
            platform_off += usize::from(dark);
        }
        index += 1;
    }
    println!(
        "map {MAP}: {index} parts, {off} with no directional light; model {PLATFORM}: \
         {platform_off} of {platform}"
    );
    if platform == 0 {
        println!("SKIPPED -- NOT A PASS: map {MAP} bakes no part of model {PLATFORM}");
        return;
    }
    assert!(platform_off > 0, "some platform is flagged");
    assert!(
        platform_off < platform,
        "the flag is the instance's, not the model's"
    );
    assert!(off < index, "not every prop on the map is");
}
