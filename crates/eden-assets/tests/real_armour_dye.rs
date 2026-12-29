//! Armour dye end to end on the game's own images: a dyed piece's atlas differs from the
//! undyed one, only where the dye mask applies, and keeps the undyed alpha.
//!
//! Each piece is composited undyed, black and white (the lightness extremes, material 1).
//! Fails when a dye changes no texel, the two dyes give the same atlas, every written texel
//! changes, or any alpha changes.
//!
//! ```text
//! cargo test -p eden-assets --test all -- real_armour_dye:: --ignored --nocapture
//! ```
//!
//! `#[ignore]`d because it needs the game's archive (`EDEN_GAME_DAT`); the skip path runs
//! everywhere. Only counts and texel differences are asserted and printed.

use std::collections::BTreeMap;
use std::fs::File;

use eden_assets::composite::{
    Atlas, BodyColours, COMPOSITE_DATA_FILE_ID, CompositeData, CompositeRes, Image, PieceDye,
    ResolvedModel, TexBlitId, TextureBlit, WornPiece, blt_rects, component_for_type, execute,
    plan_item, plan_model, resolve, resolve_dyed,
};
use eden_assets::texture::{AtexImage, DEFAULT_DIMENSION_CAP, expand_into, rgba8_len};
use eden_container::legacy::LegacyArchive;
use eden_core::SourceKey;

use crate::common::{announce_skip, plaintext, skip_reason};

/// The appearance word of the synthetic character.
const SYNTHETIC_APPEARANCE: u32 = 1 << 20;

/// The black and white dye colour indices, the palette's lightness
/// extremes.
const BLACK: u16 = 10;
const WHITE: u16 = 12;

/// The first item material id a piece can name: material `0` selects the packed-`ColorShift`
/// encoding and never reaches the palette.
const MATERIAL: u8 = 1;

/// One decoded source image.
struct SourceImage {
    width: u32,
    height: u32,
    pixels: Vec<u8>,
}

/// The atlases one character's worn pieces composite into, keyed by slot
/// index.
type Atlases = BTreeMap<usize, Atlas>;

#[test]
#[ignore = "requires the real Gw.dat (4.2 GB), not present in CI or on a machine without the game"]
// One long function on purpose: it is a linear script.
#[allow(clippy::too_many_lines)]
fn a_dyed_piece_composites_to_a_different_atlas_than_an_undyed_one() {
    let Some(path) = eden_core::retail::game_dat_path() else {
        announce_skip("EDEN_GAME_DAT not set");
        return;
    };
    let file = match File::open(&path) {
        Ok(f) => f,
        Err(e) => {
            if let Some(reason) = skip_reason(&path, &e) {
                announce_skip(&reason);
                return;
            }
            panic!("open {}: {e}", path.display());
        }
    };
    let mut archive = LegacyArchive::open(file).expect("parse Gw.dat header/mft/directory");
    let streams = head_streams(&archive);
    let table = read_file(&mut archive, &streams, COMPOSITE_DATA_FILE_ID)
        .expect("the composite item table, file id 0x33EA");
    let data = CompositeData::parse(&table).expect("parse the composite item table");

    // A worn piece worth dyeing: an item whose record names a mask for pair A
    // on this character's sex, since a maskless piece takes the undyed
    // overload and dye would be a no-op by design rather than by bug.
    let undyed_probe = resolve(&data, SYNTHETIC_APPEARANCE, &[], 0).expect("resolve the base body");
    let sex = undyed_probe.appearance.sex;
    let profession = undyed_probe.appearance.profession;

    let mut candidates: Vec<u16> = Vec::new();
    for id in 0..u16::MAX {
        let Some(item) = data.item(u32::from(id)) else {
            continue;
        };
        let files = item.files(sex);
        if files.colour_a != 0 && files.mask_a != 0 && item.mask_a_enabled(sex) {
            candidates.push(id);
        }
        if candidates.len() >= 64 {
            break;
        }
    }
    assert!(
        !candidates.is_empty(),
        "the retail item table names no maskable piece for sex {} -- either \
         the item record's mask bit is being read wrong or the table did not \
         load",
        sex.index()
    );
    println!(
        "{} maskable candidate pieces for sex {}",
        candidates.len(),
        sex.index()
    );

    // Composite each candidate three ways and keep the first that actually
    // produced texels. A piece can resolve, plan and execute and still write
    // nothing -- its component may have no rects in this profession's layout,
    // or its source records may be absent -- and that is not a dye failure.
    let mut examined = 0usize;
    let mut proved = 0usize;
    for &item_id in &candidates {
        let undyed = composite(&mut archive, &streams, &data, item_id, None);
        let Some((undyed, written)) = undyed else {
            continue;
        };
        if written == 0 {
            continue;
        }
        examined = examined.saturating_add(1);

        let black = composite(
            &mut archive,
            &streams,
            &data,
            item_id,
            Some(PieceDye {
                color: BLACK,
                material: MATERIAL,
            }),
        )
        .expect("the dyed plan resolves whenever the undyed one does")
        .0;
        let white = composite(
            &mut archive,
            &streams,
            &data,
            item_id,
            Some(PieceDye {
                color: WHITE,
                material: MATERIAL,
            }),
        )
        .expect("the dyed plan resolves whenever the undyed one does")
        .0;

        let vs_black = diff(&undyed, &black);
        let vs_white = diff(&undyed, &white);
        let black_vs_white = diff(&black, &white);

        // 1. The dye reached the pixels.
        assert!(
            vs_black.rgb_changed > 0,
            "item {item_id}: black dye changed no texel -- the ColorShift did \
             not reach the atlas"
        );
        assert!(
            vs_white.rgb_changed > 0,
            "item {item_id}: white dye changed no texel"
        );

        // 2. Two different dyes are two different atlases. This is what rules
        //    out a path that dyes with a constant.
        assert!(
            black_vs_white.rgb_changed > 0,
            "item {item_id}: black and white composite identically -- the dye \
             index is not reaching the palette"
        );

        // 3. The dye is confined: the mask is partial, so some written texel
        //    must be unchanged. A dye applied everywhere would leave none.
        assert!(
            vs_black.rgb_changed < vs_black.written,
            "item {item_id}: black dye changed every one of {} written texels \
             -- the mask is being treated as coverage rather than as a dye \
             mask",
            vs_black.written
        );

        // 4. Alpha survives. Op 3 preserves destination alpha, so the
        //    silhouette is the undyed one exactly.
        assert_eq!(
            vs_black.alpha_changed, 0,
            "item {item_id}: black dye changed {} alpha texels -- the dyed \
             pass is not preserving destination alpha",
            vs_black.alpha_changed
        );
        assert_eq!(
            vs_white.alpha_changed, 0,
            "item {item_id}: white dye changed alpha"
        );

        proved = proved.saturating_add(1);
        println!(
            "item {item_id}: {} texels written, black changed {} of them, \
             white {}, black vs white {}, alpha unchanged",
            vs_black.written,
            vs_black.rgb_changed,
            vs_white.rgb_changed,
            black_vs_white.rgb_changed
        );
        if proved >= 8 {
            break;
        }
    }

    assert!(
        proved > 0,
        "no candidate piece composited any texel at all for profession {} / \
         sex {} -- this test proved nothing, which is a failure rather than a \
         skip",
        profession.index(),
        sex.index()
    );
    println!("{proved} of {examined} composited pieces proved dye end to end");
}

/// The demo roster's synthesised Warrior (`eden-ui` `demo.rs`, "Synthetic
/// Alpha"): male, profession 1, race 0, skin 2, hair colour 3.
const ALPHA_APPEARANCE: u32 = (2 << 1) | (2 << 5) | (3 << 10) | (4 << 15) | (1 << 20) | (5 << 24);
/// Its worn set; item 54 is the legs (composite type 18, component 5), and
/// its base part underneath (type 6) ships an opaque armour-atlas image.
const ALPHA_WORN: [u16; 4] = [50, 51, 52, 54];
const ALPHA_LEGS: u16 = 54;
/// The red dye colour index.
const RED: u16 = 5;

/// The legs take their dye, and the naked legs do not paint over them: each component's base
/// part is blitted before its worn item.
///
/// Three assertions, each on the legs' own armour rects:
/// 1. where the dye mask is empty the atlas holds the worn piece's own
///    texels exactly (the worn piece is on top);
/// 2. red changes texels relative to undyed legs (the dye lands);
/// 3. the changed texels are red-dominant.
#[test]
#[ignore = "requires the real Gw.dat (4.2 GB), not present in CI or on a machine without the game"]
#[allow(clippy::too_many_lines)]
fn alpha_legs_are_dyed_over_the_base_legs() {
    let Some(path) = eden_core::retail::game_dat_path() else {
        announce_skip("EDEN_GAME_DAT not set");
        return;
    };
    let file = match File::open(&path) {
        Ok(f) => f,
        Err(e) => {
            if let Some(reason) = skip_reason(&path, &e) {
                announce_skip(&reason);
                return;
            }
            panic!("open {}: {e}", path.display());
        }
    };
    let mut archive = LegacyArchive::open(file).expect("parse Gw.dat header/mft/directory");
    let streams = head_streams(&archive);
    let table = read_file(&mut archive, &streams, COMPOSITE_DATA_FILE_ID)
        .expect("the composite item table, file id 0x33EA");
    let data = CompositeData::parse(&table).expect("parse the composite item table");

    let dressed = |legs: Option<PieceDye>| -> Vec<WornPiece> {
        ALPHA_WORN
            .iter()
            .map(|&item_id| WornPiece {
                item_id,
                dye: (item_id == ALPHA_LEGS).then_some(legs).flatten(),
            })
            .collect()
    };
    let red = Some(PieceDye {
        color: RED,
        material: MATERIAL,
    });
    let dyed = resolve_dyed(&data, ALPHA_APPEARANCE, &dressed(red), 0).expect("resolve");
    let undyed = resolve_dyed(&data, ALPHA_APPEARANCE, &dressed(None), 0).expect("resolve");
    assert!(
        !dyed.blit_only.is_empty(),
        "the legs must replace a base part, or this test measures nothing"
    );

    let a = dyed.appearance;
    let legs = data.item(u32::from(ALPHA_LEGS)).expect("item 54");
    let component = component_for_type(legs.composite_type()).expect("legs component");
    let files = *legs.files(a.sex);
    let colour = load_rgba(&mut archive, &streams, files.colour_a).expect("legs colour image");
    let mask = load_rgba(&mut archive, &streams, files.mask_a).expect("legs dye mask");

    let composite = |archive: &mut LegacyArchive<File>, model: &ResolvedModel| -> Atlas {
        let mut atlas = Atlas::new(TexBlitId::Armour, CompositeRes::Full).expect("armour atlas");
        for blit in plan_model(&data, model, CompositeRes::Full, BodyColours::default()) {
            if blit.slot != TexBlitId::Armour {
                continue;
            }
            let Some(src) = load_rgba(archive, &streams, blit.colour_file_id) else {
                continue;
            };
            let m = blit
                .mask_file_id
                .and_then(|id| load_rgba(archive, &streams, id));
            execute(&mut atlas, &blit, image(&src), m.as_ref().map(image))
                .expect("the plan and the images agree");
        }
        atlas
    };
    let with_dye = composite(&mut archive, &dyed);
    let without = composite(&mut archive, &undyed);

    let rects = blt_rects(a.profession, a.sex, TexBlitId::Armour, component);
    assert!(!rects.is_empty(), "the legs have armour rects");
    let bbox = eden_assets::composite::bounding_box(rects).expect("bbox");
    let (mut unmasked, mut unmasked_equal, mut changed) = (0u64, 0u64, 0u64);
    let mut sum = [0u64; 3];
    for r in rects {
        for y in r.y0..r.y1 {
            for x in r.x0..r.x1 {
                let (sx, sy) = (x - bbox.x0, y - bbox.y0);
                let (Some(src), Some(m)) = (texel(&colour, sx, sy), texel(&mask, sx, sy)) else {
                    continue;
                };
                let (d, u) = (
                    texel_of(&with_dye, x, y).expect("in atlas"),
                    texel_of(&without, x, y).expect("in atlas"),
                );
                if m[3] == 0 {
                    unmasked += 1;
                    if d == src {
                        unmasked_equal += 1;
                    }
                }
                if d[..3] != u[..3] {
                    changed += 1;
                    for k in 0..3 {
                        sum[k] += u64::from(d[k]);
                    }
                }
            }
        }
    }
    let mean = sum.map(|s| s.checked_div(changed).unwrap_or(0));
    println!(
        "legs: {unmasked_equal}/{unmasked} unmasked texels are the worn piece's own, \
         {changed} texels changed by the dye, mean {mean:?}"
    );
    assert!(unmasked > 0, "the legs mask is partial");
    assert_eq!(
        unmasked_equal, unmasked,
        "outside the dye mask the legs rect must hold the worn piece's texels -- \
         something blitted over it (the base legs blit after the item?)"
    );
    assert!(changed > 0, "red changed no texel of the legs");
    let [r, g, b] = mean;
    assert!(
        r > g.saturating_add(16) && r > b.saturating_add(16),
        "the dyed legs texels are not red-dominant: mean ({r}, {g}, {b})"
    );
}

fn image(s: &SourceImage) -> Image<'_> {
    Image {
        width: s.width,
        height: s.height,
        pixels: &s.pixels,
    }
}

fn texel(s: &SourceImage, x: u32, y: u32) -> Option<[u8; 4]> {
    if x >= s.width || y >= s.height {
        return None;
    }
    rgba_at(&s.pixels, s.width, x, y)
}

fn texel_of(atlas: &Atlas, x: u32, y: u32) -> Option<[u8; 4]> {
    rgba_at(atlas.pixels(), atlas.width(), x, y)
}

fn rgba_at(pixels: &[u8], width: u32, x: u32, y: u32) -> Option<[u8; 4]> {
    let texels = y.checked_mul(width)?.checked_add(x)?;
    let at = usize::try_from(texels).ok()?.checked_mul(4)?;
    pixels.get(at..at.checked_add(4)?)?.try_into().ok()
}

/// What one atlas-pair comparison found. Every field is a count of texels.
#[derive(Default, Debug)]
struct Diff {
    /// Texels either side wrote, i.e. non-transparent in at least one.
    written: u64,
    /// Texels whose RGB differs.
    rgb_changed: u64,
    /// Texels whose alpha differs.
    alpha_changed: u64,
}

fn diff(a: &Atlases, b: &Atlases) -> Diff {
    let mut out = Diff::default();
    for (slot, left) in a {
        let Some(right) = b.get(slot) else { continue };
        let (lp, rp) = (left.pixels(), right.pixels());
        for (l, r) in lp
            .as_chunks::<4>()
            .0
            .iter()
            .zip(rp.as_chunks::<4>().0.iter())
        {
            let touched = *l != [0u8; 4] || *r != [0u8; 4];
            if !touched {
                continue;
            }
            out.written = out.written.saturating_add(1);
            if l.get(..3) != r.get(..3) {
                out.rgb_changed = out.rgb_changed.saturating_add(1);
            }
            if l.get(3) != r.get(3) {
                out.alpha_changed = out.alpha_changed.saturating_add(1);
            }
        }
    }
    out
}

/// Composites the synthetic character wearing exactly `item_id`, with
/// `dye`, and returns its atlases plus the texels written.
///
/// `None` when the piece does not resolve at all, which is a property of the
/// item table rather than of dye.
#[allow(
    clippy::expect_used,
    reason = "a test helper: a plan that cannot allocate its own atlas, or that               disagrees with the images the plan itself named, is a failure to               report rather than a condition to handle"
)]
fn composite(
    archive: &mut LegacyArchive<File>,
    streams: &BTreeMap<u32, u16>,
    data: &CompositeData,
    item_id: u16,
    dye: Option<PieceDye>,
) -> Option<(Atlases, u64)> {
    let model: ResolvedModel =
        resolve_dyed(data, SYNTHETIC_APPEARANCE, &[WornPiece { item_id, dye }], 0).ok()?;
    let res = CompositeRes::Full;

    let mut atlases: Atlases = BTreeMap::new();
    let mut written = 0u64;
    // `model.blit_only` is not chained in: it holds base parts only, which the filter below
    // drops anyway.
    for part in &model.parts {
        // Worn pieces only: the base body is the skin-colour set's business and
        // carries no summary dye, so including it would add identical texels
        // to both sides and dilute every ratio this test asserts on.
        if part.composite_type.is_some() {
            continue;
        }
        let Some(item) = data.item(u32::from(part.item_id)) else {
            continue;
        };
        // A worn piece's composite type comes from the item's own flags word.
        let Some(component) = component_for_type(item.composite_type()) else {
            continue;
        };
        let plan: Vec<TextureBlit> = plan_item(
            item,
            res,
            model.appearance.profession,
            model.appearance.sex,
            component,
            part.dye,
        );
        for blit in &plan {
            let Some(colour) = load_rgba(archive, streams, blit.colour_file_id) else {
                continue;
            };
            let mask = match blit.mask_file_id {
                Some(id) => match load_rgba(archive, streams, id) {
                    Some(m) => Some(m),
                    // A dyed blit whose mask record is absent cannot execute;
                    // skipping it keeps the comparison honest, because the
                    // undyed side would have skipped nothing.
                    None => continue,
                },
                None => None,
            };
            let Some(atlas) = atlases
                .entry(blit.slot.index())
                .or_insert_with(|| Atlas::new(blit.slot, res).expect("a composite destination"))
                .into()
            else {
                continue;
            };
            let coverage = execute(
                atlas,
                blit,
                Image {
                    width: colour.width,
                    height: colour.height,
                    pixels: &colour.pixels,
                },
                mask.as_ref().map(|m| Image {
                    width: m.width,
                    height: m.height,
                    pixels: &m.pixels,
                }),
            )
            .expect("the plan and the images agree");
            written = written.saturating_add(coverage.written);
        }
    }
    Some((atlases, written))
}

fn load_rgba(
    archive: &mut LegacyArchive<File>,
    streams: &BTreeMap<u32, u16>,
    file_id: u32,
) -> Option<SourceImage> {
    let bytes = read_file(archive, streams, file_id)?;
    let image = AtexImage::parse(&bytes, DEFAULT_DIMENSION_CAP).ok()?;
    let desc = image.desc();
    let (width, height) = desc.level_dimensions(0);
    let mut blocks = vec![0u8; usize::try_from(desc.level_bytes(0)).ok()?];
    image.decode_level_into(0, &mut blocks).ok()?;
    let mut pixels = vec![0u8; rgba8_len(width, height)?];
    expand_into(desc.format, width, height, &blocks, &mut pixels).ok()?;
    Some(SourceImage {
        width,
        height,
        pixels,
    })
}

fn head_streams(archive: &LegacyArchive<File>) -> BTreeMap<u32, u16> {
    archive
        .directory_records()
        .filter_map(|r| {
            archive
                .entry(r.mft_index)
                .map(|e| (r.file_id, u16::from(e.stream_index)))
        })
        .collect()
}

fn read_file(
    archive: &mut LegacyArchive<File>,
    streams: &BTreeMap<u32, u16>,
    file_id: u32,
) -> Option<Vec<u8>> {
    let stream = *streams.get(&file_id)?;
    let raw = archive
        .read_raw(SourceKey::Archive { file_id, stream })
        .ok()?;
    plaintext(raw)
}
