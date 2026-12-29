#![allow(
    clippy::arithmetic_side_effects,
    reason = "test arithmetic on small fixtures"
)]

use super::{
    AnchorStyle, Break, FaceHeights, Files, RichText, RunContent, RunStyle, Template, TextRun,
    UiArt, UiArtError, rich_text, ui_glyph,
};
use eden_assets::font::{
    AtlasRect, FontRecord, FontTable, GlyphMetrics, KernProfile, RANGE_COUNT, UvRect,
};
use std::collections::BTreeMap;
use std::sync::atomic::{AtomicUsize, Ordering};
use std::sync::{Arc, Mutex};
use std::task::Poll;

/// Files from a map, counting reads.
struct MapFiles {
    files: BTreeMap<u32, Vec<u8>>,
    reads: Arc<AtomicUsize>,
}

impl Files for MapFiles {
    fn read(&self, file_id: u32) -> Result<Arc<[u8]>, UiArtError> {
        self.reads.fetch_add(1, Ordering::Relaxed);
        self.files
            .get(&file_id)
            .map(|b| b.as_slice().into())
            .ok_or_else(|| UiArtError::Archive(format!("no file {file_id}")))
    }
}

fn art(files: &[(u32, Vec<u8>)], records: Vec<FontRecord>) -> (UiArt, Arc<AtomicUsize>) {
    let reads = Arc::new(AtomicUsize::new(0));
    let files = MapFiles {
        files: files.iter().cloned().collect(),
        reads: Arc::clone(&reads),
    };
    let fonts = FontTable::new(records).unwrap();
    (UiArt::with_parts(Box::new(files), fonts), reads)
}

/// A 128-byte `A8R8G8B8` `DDS ` header, then `texels` (BGRA in memory).
fn dds_argb(width: u32, height: u32, texels: &[u8]) -> Vec<u8> {
    let mut b = b"DDS ".to_vec();
    for w in [0x7c, 0x1007, height, width, 0, 0, 0] {
        b.extend_from_slice(&u32::to_le_bytes(w));
    }
    b.extend_from_slice(&[0; 44]);
    for w in [
        32,
        0x41,
        0,
        32,
        0x00ff_0000,
        0x0000_ff00,
        0x0000_00ff,
        0xff00_0000,
        0x1000,
        0,
        0,
        0,
        0,
    ] {
        b.extend_from_slice(&u32::to_le_bytes(w));
    }
    assert_eq!(b.len(), 128);
    b.extend_from_slice(texels);
    b
}

fn record(language: u32, size_step: u32, face: u32, height: u32) -> FontRecord {
    FontRecord {
        language,
        size_step,
        face,
        extents: [height, height],
        files: [None; RANGE_COUNT],
    }
}

// ---- images -------------------------------------------------------------

#[test]
fn a_dds_skin_decodes_straight_and_is_cached() {
    let dds = dds_argb(2, 1, &[0x10, 0x20, 0x30, 0x00, 1, 2, 3, 0xff]);
    let (mut art, reads) = art(&[(7, dds)], Vec::new());
    let image = art.image(7).unwrap();
    assert_eq!((image.file_id, image.width, image.height), (7, 2, 1));
    // Alpha 0 keeps its colour: straight, not premultiplied.
    assert_eq!(&image.rgba[..], [0x30, 0x20, 0x10, 0, 3, 2, 1, 0xff]);
    let again = art.image(7).unwrap();
    assert!(Arc::ptr_eq(&image, &again));
    assert_eq!(reads.load(Ordering::Relaxed), 1);
}

#[test]
fn a_non_texture_is_refused_once_and_remembered() {
    let (mut art, reads) = art(&[(9, b"ffna\x02rest".to_vec())], Vec::new());
    for _ in 0..3 {
        assert!(matches!(
            art.image(9),
            Err(UiArtError::Texture { file_id: 9 })
        ));
    }
    assert_eq!(reads.load(Ordering::Relaxed), 1);
}

#[test]
fn a_truncated_or_empty_texture_is_refused() {
    let mut truncated = dds_argb(4, 4, &[0; 63]);
    truncated.truncate(128 + 63);
    let (mut art, _) = art(
        &[(1, truncated), (2, Vec::new()), (3, b"ATEX".to_vec())],
        Vec::new(),
    );
    for id in [1, 2, 3] {
        assert!(
            matches!(art.image(id), Err(UiArtError::Texture { .. })),
            "{id}"
        );
    }
}

#[test]
fn a_missing_file_is_an_archive_error_and_is_not_remembered() {
    let (mut art, reads) = art(&[], Vec::new());
    assert!(matches!(art.image(5), Err(UiArtError::Archive(_))));
    assert!(matches!(art.image(5), Err(UiArtError::Archive(_))));
    assert_eq!(reads.load(Ordering::Relaxed), 2);
}

/// Files on their way until the test lands them (`None`: there is no such
/// file), counting what is asked for. A read that waits fails the test.
#[derive(Clone, Default)]
struct Late {
    here: Arc<Mutex<BTreeMap<u32, Option<Vec<u8>>>>>,
    asked: Arc<Mutex<BTreeMap<u32, usize>>>,
}

impl Late {
    fn land(&self, file_id: u32, bytes: Option<Vec<u8>>) {
        self.here.lock().unwrap().insert(file_id, bytes);
    }

    fn asked(&self, file_id: u32) -> usize {
        let asked = self.asked.lock().unwrap();
        asked.get(&file_id).copied().unwrap_or(0)
    }

    fn art(&self) -> UiArt {
        UiArt::with_parts(Box::new(self.clone()), FontTable::new(Vec::new()).unwrap())
    }
}

impl Files for Late {
    fn read(&self, file_id: u32) -> Result<Arc<[u8]>, UiArtError> {
        panic!("a read that waits, of file {file_id}");
    }

    fn poll(&self, file_id: u32) -> Poll<Result<Arc<[u8]>, UiArtError>> {
        *self.asked.lock().unwrap().entry(file_id).or_default() += 1;
        match self.here.lock().unwrap().get(&file_id) {
            None => Poll::Pending,
            Some(Some(bytes)) => Poll::Ready(Ok(bytes.as_slice().into())),
            Some(None) => Poll::Ready(Err(UiArtError::Archive("no such file".into()))),
        }
    }

    fn read_download_form(&self, _: u32) -> Result<Arc<[u8]>, UiArtError> {
        Err(UiArtError::Archive("no other form".into()))
    }
}

/// An image on its way is pending, not refused, and is there once its file
/// is. One of Eden's own picture keys is answered without asking for a file.
/// Catches a frame that waits for a download, or art missing for the session
/// because its first read was too early.
#[test]
fn an_image_on_its_way_is_pending_until_its_file_is_here() {
    let files = Late::default();
    let mut art = files.art();
    assert!(art.poll_image(7).is_pending());
    assert!(art.poll_image(7).is_pending());
    files.land(7, Some(dds_argb(1, 1, &[1, 2, 3, 0xff])));
    let Poll::Ready(Ok(image)) = art.poll_image(7) else {
        panic!("its file is here");
    };
    assert_eq!(&image.rgba[..], [3, 2, 1, 0xff]);
    assert!(art.poll_image(7).is_ready());
    assert_eq!(files.asked(7), 3, "then from the cache");

    files.land(8, None);
    assert!(matches!(
        art.poll_image(8),
        Poll::Ready(Err(UiArtError::Archive(_)))
    ));
    let own = crate::tabard::UI_KEY_BASE;
    assert!(matches!(art.poll_image(own), Poll::Ready(Err(_))));
    assert!(art.image(own).is_err(), "nor by a read that waits");
    assert_eq!(files.asked(own), 0);
}

/// An item icon is pending while any file it needs is on its way: the
/// composite data, the model, the two fallback pictures (both asked for at
/// once). A model without an icon of its own is read once. Catches an icon left
/// out for the session, or a model read again every frame while the fallback
/// downloads.
#[test]
fn an_item_icon_waits_for_every_file_it_needs() {
    use super::{ICON_FALLBACK, ICON_FALLBACK_MASK, ItemDye};
    const MODEL: u32 = 20;
    let files = Late::default();
    let mut art = files.art();
    let dye = ItemDye {
        // The identity colour, packed.
        color: super::ITEM_COLOR_IDENTITY,
        ..ItemDye::default()
    };
    assert!(art.poll_item_icon(MODEL, dye).is_pending());
    files.land(MODEL, Some(b"no model".to_vec()));
    assert!(art.poll_item_icon(MODEL, dye).is_pending(), "the fallback");
    files.land(
        ICON_FALLBACK,
        Some(dds_argb(2, 1, &[9, 9, 9, 0xff, 9, 9, 9, 0xff])),
    );
    assert!(art.poll_item_icon(MODEL, dye).is_pending(), "its mask");
    assert_eq!(files.asked(ICON_FALLBACK_MASK), 2, "asked for beside it");
    files.land(ICON_FALLBACK_MASK, None);
    let Poll::Ready(Ok(icon)) = art.poll_item_icon(MODEL, dye) else {
        panic!("every file is here");
    };
    assert_eq!((icon.width, icon.height), (2, 1));
    assert_eq!(files.asked(MODEL), 2, "read once it was here, once");

    let composite = ItemDye {
        flags: crate::agent_model::dress::ITEM_FLAG_COMPOSITE,
        ..dye
    };
    assert!(art.poll_item_icon(660, composite).is_pending());
    files.land(super::COMPOSITE_DATA_FILE_ID, None);
    assert!(matches!(
        art.poll_item_icon(660, composite),
        Poll::Ready(Ok(white)) if white.rgba[..] == [u8::MAX; 4]
    ));
}

// ---- faces --------------------------------------------------------------

#[test]
fn the_system_font_is_no_face() {
    let (mut art, _) = art(&[], Vec::new());
    assert!(matches!(
        art.face(0, 0, 0),
        Err(UiArtError::NoFace {
            language: 0,
            size_step: 0,
            face: 0
        })
    ));
}

#[test]
fn a_face_carries_the_resolved_key_and_the_spacing_metrics() {
    let (mut art, _) = art(&[], vec![record(0, 0, 0, 12), record(0, 1, 0, 24)]);
    let face = art.face(3, 1, 5).unwrap();
    // Language 3 falls back to 0; face 5 walks down to 0.
    assert_eq!((face.language, face.size_step, face.face), (0, 1, 0));
    assert_eq!(face.cell_height, 24);
    assert_eq!((face.letter_spacing, face.space_gap), (1, 6));
    assert!((face.extra_scale - 1.0).abs() < f32::EPSILON);
    assert!(face.glyphs.is_empty());
}

#[test]
fn a_step_past_the_last_shares_the_atlas_with_a_larger_scale() {
    let (mut art, _) = art(&[], vec![record(0, 0, 0, 12)]);
    let base = art.face(0, 0, 0).unwrap();
    let over = art.face(0, 2, 0).unwrap();
    assert_eq!(over.size_step, 0);
    assert!((over.extra_scale - 1.3).abs() < 1e-6);
    assert!(Arc::ptr_eq(&base.coverage, &over.coverage));
    assert!(Arc::ptr_eq(&over, &art.face(0, 2, 0).unwrap()));
    // Small (-1) is step 0 drawn at the Small factor, on the same atlas.
    let small = art.face(0, -1, 0).unwrap();
    assert_eq!(small.size_step, 0);
    assert!((small.extra_scale - crate::ui_art::SMALL_TEXT_SCALE).abs() < 1e-6);
    assert!(Arc::ptr_eq(&base.coverage, &small.coverage));
}

/// `n` opaque 1x1 glyph records (lead 0, width-1 0,
/// height-1 0, mode 0xf, one run of 1; byte-aligned).
fn dots(n: usize) -> Vec<u8> {
    [0x00, 0xf0, 0x00].repeat(n)
}

/// ASCII in file 1, Hangul (range 9) in file 2, CJK Unified (range 10)
/// named as file 3, which the archive lacks.
fn cjk_record() -> FontRecord {
    let mut r = record(1, 0, 0, 12);
    r.files[0] = Some(1);
    r.files[9] = Some(2);
    r.files[10] = Some(3);
    r
}

#[test]
fn a_range_loads_on_the_first_code_point_that_needs_it_and_once() {
    let (mut art, reads) = art(&[(1, dots(2)), (2, dots(2))], vec![cjk_record()]);
    let western = art.face(1, 0, 0).unwrap();
    assert!(western.glyphs.contains_key(&'!'));
    assert!(!western.glyphs.contains_key(&'\u{ac00}'));
    assert_eq!(
        reads.load(Ordering::Relaxed),
        1,
        "Hangul read before a miss"
    );
    // Latin needs nothing new: the same face, no read.
    let same = art.face_covering(1, 0, 0, &['!', '"']).unwrap();
    assert!(Arc::ptr_eq(&western, &same));

    let hangul = art.face_covering(1, 0, 0, &['!', '\u{ac01}']).unwrap();
    assert!(hangul.glyphs.contains_key(&'\u{ac00}'));
    assert!(hangul.glyphs.contains_key(&'\u{ac01}'));
    assert!(hangul.glyphs.contains_key(&'!'));
    assert_eq!(reads.load(Ordering::Relaxed), 2);
    // Loaded once; `face` now answers with it.
    let again = art.face_covering(1, 0, 0, &['\u{ac00}']).unwrap();
    assert!(Arc::ptr_eq(&hangul, &again));
    assert!(Arc::ptr_eq(&hangul, &art.face(1, 0, 0).unwrap()));
    assert_eq!(reads.load(Ordering::Relaxed), 2);
}

#[test]
fn a_missing_range_is_tried_once_and_its_glyphs_stay_absent() {
    let (mut art, reads) = art(&[(1, dots(1))], vec![cjk_record()]);
    for _ in 0..3 {
        let face = art.face_covering(1, 0, 0, &['\u{4e00}']).unwrap();
        assert!(!face.glyphs.contains_key(&'\u{4e00}'));
        assert!(face.glyphs.contains_key(&'!'));
    }
    // ASCII, then file 3 once.
    assert_eq!(reads.load(Ordering::Relaxed), 2);
    // A code point in a range the record has no file for reads nothing.
    art.face_covering(1, 0, 0, &['\u{3042}']).unwrap();
    assert_eq!(reads.load(Ordering::Relaxed), 2);
}

#[test]
fn a_range_loading_repacks_every_scale_onto_one_coverage() {
    let (mut art, _) = art(&[(1, dots(1)), (2, dots(1))], vec![cjk_record()]);
    let base = art.face(1, 0, 0).unwrap();
    let over = art.face_covering(1, 2, 0, &['\u{ac00}']).unwrap();
    assert!(over.glyphs.contains_key(&'\u{ac00}'));
    assert!(!Arc::ptr_eq(&base.coverage, &over.coverage));
    let base = art.face(1, 0, 0).unwrap();
    assert!(base.glyphs.contains_key(&'\u{ac00}'));
    assert!(Arc::ptr_eq(&base.coverage, &over.coverage));
}

#[test]
fn face_heights_are_face_zero_per_authored_step() {
    let mut records: Vec<_> = [12, 14, 16, 22, 26]
        .iter()
        .zip(0..)
        .map(|(&h, step)| record(0, step, 0, h))
        .collect();
    records.push(record(0, 0, 1, 99)); // another face: not an input
    records.push(record(1, 0, 0, 13));
    records.push(record(1, 1, 0, 15));
    let (art, _) = art(&[], records);
    assert_eq!(
        art.face_heights(0),
        FaceHeights {
            per_step: vec![12, 14, 16, 22, 26],
            base: 12
        }
    );
    assert_eq!(
        art.face_heights(1),
        FaceHeights {
            per_step: vec![13, 15],
            base: 12
        }
    );
    // A language with no rows is language 0's, as Select falls back.
    assert_eq!(art.face_heights(4).per_step, vec![12, 14, 16, 22, 26]);
}

/// Over the client's font table, read from no file: language 0's face-0
/// heights per step, and language 1's, whose step 0 is 12 as well.
#[test]
fn the_client_font_table_gives_the_face_zero_heights() {
    let art = UiArt::with_parts(
        Box::new(MapFiles {
            files: BTreeMap::new(),
            reads: Arc::new(AtomicUsize::new(0)),
        }),
        FontTable::client(),
    );
    let heights = |language| art.face_heights(language).per_step;
    assert_eq!(heights(0), [12, 14, 16, 22, 26]);
    assert_eq!(heights(1), [12, 14, 16, 22, 25]);
    assert_eq!(heights(4), heights(0), "no rows: language 0's");
    assert_eq!(art.face_heights(8).base, 12);
}

#[test]
fn face_heights_of_an_empty_table_are_empty() {
    let (art, _) = art(&[], Vec::new());
    assert_eq!(
        art.face_heights(0),
        FaceHeights {
            per_step: Vec::new(),
            base: 0
        }
    );
}

#[test]
fn a_glyph_converts_field_by_field() {
    let metrics = GlyphMetrics {
        rect: AtlasRect {
            x: 1,
            y: 2,
            width: 3,
            height: 4,
        },
        uv: UvRect::default(),
        bearing_y: 5,
        advance: 3,
        kern: KernProfile {
            left: [0, 1, u32::MAX, 2],
            width: [3, 2, 0, 1],
            kerned: true,
        },
    };
    let g = ui_glyph(&metrics);
    assert_eq!(g.atlas, [1, 2, 3, 4]);
    assert_eq!((g.bearing_y, g.advance, g.kerned), (5, 3, true));
    assert_eq!(g.kern_left, [0, 1, u32::MAX, 2]);
    assert_eq!(g.kern_width, [3, 2, 0, 1]);
}

// ---- proportional faces --------------------------------------------------

/// A face with an `H` at `(top row, height)` in a `cell`-row cell, over
/// its own coverage.
fn cap_face(step: u32, cell: u16, top: u16, cap: u16) -> Arc<super::UiGlyphFace> {
    let g = super::UiGlyph {
        atlas: [0, 0, 1, cap],
        bearing_y: top,
        advance: 1,
        kern_left: [0; 4],
        kern_width: [0; 4],
        kerned: false,
    };
    Arc::new(super::UiGlyphFace {
        language: 0,
        size_step: step,
        face: 0,
        extra_scale: 1.0,
        cell_height: cell,
        letter_spacing: 1,
        space_gap: 3,
        atlas_size: [1, u32::from(cap)],
        coverage: vec![255u8; usize::from(cap)].into(),
        glyphs: [('H', g)].into_iter().collect(),
    })
}

/// The retail caps (face 0: 8 at step 0, 15 at Large, 17 for face 3 at its
/// top step): Larger's target is 8 × 26 / 12 = 17.3, so face 3's 17 wins
/// over its own 15; the own face wins a tie.
#[test]
fn the_nearest_cap_to_step_zero_scaled_is_picked() {
    let others = [((0, 4), 15.0), ((3, 4), 17.0), ((4, 4), 20.0)];
    assert_eq!(
        super::nearest_cap(8.0 * 26.0 / 12.0, ((0, 4), 15.0), &others),
        (3, 4)
    );
    assert_eq!(
        super::nearest_cap(8.0 * 22.0 / 12.0, ((0, 3), 13.0), &others),
        (0, 4)
    );
    assert_eq!(
        super::nearest_cap(14.0, ((0, 3), 13.0), &[((3, 3), 15.0)]),
        (0, 3)
    );
}

/// A larger bitmap in Larger's 26-row cell keeps Larger's identity and cell,
/// its cap middle moved to step 0's fraction (rows 1..9 of 12: 5/12, so
/// 10.8 of 26): `H` at rows 4..21 (middle 12.5) moves up 2. The own face
/// with its cap already there is not rebuilt. Fails when not shifted.
#[test]
fn a_proportional_face_puts_its_cap_where_step_zero_does() {
    let base = cap_face(0, 12, 1, 8);
    let nominal = cap_face(4, 26, 2, 15);
    let src = cap_face(4, 34, 4, 17);
    let placed = super::placed_like(&base, &nominal, &src).unwrap();
    assert_eq!((placed.size_step, placed.cell_height), (4, 26));
    assert_eq!(placed.glyphs[&'H'].bearing_y, 2);
    assert_eq!(placed.glyphs[&'H'].atlas[3], 17);
    assert!(Arc::ptr_eq(&placed.coverage, &src.coverage));
    let level = cap_face(4, 26, 3, 15);
    assert!(super::placed_like(&base, &level, &level).is_none());
}

/// **Each script is placed by its own glyph** (a larger design's Cyrillic
/// sat 5 rows low against its Latin: Russian text hung past its rows and
/// Latin names rode high in it). `Н` at step 0 shares `H`'s rows; in the
/// source it sits 5 rows lower. Placed, both have their middle at step 0's
/// fraction, so `Н` moves 5 rows more than `H`; a script whose reference
/// glyph is missing moves with `H`. Fails with one shift for every glyph.
#[test]
fn each_script_is_placed_by_its_own_reference_glyph() {
    let with = |face: &Arc<super::UiGlyphFace>, extra: &[(char, u16, u16)]| {
        let mut f = (**face).clone();
        for &(ch, top, h) in extra {
            let mut g = f.glyphs[&'H'];
            g.bearing_y = top;
            g.atlas[3] = h;
            f.glyphs.insert(ch, g);
        }
        Arc::new(f)
    };
    let base = with(&cap_face(0, 12, 1, 8), &[('\u{41d}', 1, 8)]);
    let nominal = cap_face(4, 26, 2, 15);
    let src = with(
        &cap_face(4, 34, 4, 17),
        &[('\u{41d}', 9, 17), ('\u{4e2d}', 6, 20)],
    );
    let placed = super::placed_like(&base, &nominal, &src).unwrap();
    assert_eq!(placed.glyphs[&'H'].bearing_y, 2);
    assert_eq!(
        placed.glyphs[&'\u{41d}'].bearing_y, 2,
        "Cyrillic by its own glyph"
    );
    assert_eq!(
        placed.glyphs[&'\u{4e2d}'].bearing_y, 4,
        "no step-0 reference: as H"
    );
}

/// **A placed design must keep its glyphs in the step's line** (`zh_cn` at
/// Larger: faces 4 and 5 took step 4's design, whose `中` inks 34 rows in
/// a 26-row line; ja's face 1 a 23-row `中` in its 21-row line, a two-line
/// label inking past its row). Placed in 26 rows, a 34-row `中` does not
/// fit; a 22-row one does. In a 21-row cell a glyph ending at row 23 does
/// not fit, unless the nominal record's own reaches row 23 (the authored
/// CJK records run past their cells). The ranking keeps the nearest first
/// and the own face first on a tie, so the caller falls back in that order.
/// Fails when `fits_cell` is always true, or the limit is the cell + a sixth.
#[test]
fn a_design_that_overruns_the_cell_gives_way() {
    let with_zhong = |face: &Arc<super::UiGlyphFace>, top: u16, h: u16| {
        let mut f = (**face).clone();
        let mut g = f.glyphs[&'H'];
        g.bearing_y = top;
        g.atlas[3] = h;
        f.glyphs.insert('\u{4e2d}', g);
        Arc::new(f)
    };
    let base = with_zhong(&cap_face(0, 12, 1, 8), 0, 11);
    let nominal = with_zhong(&cap_face(3, 26, 2, 13), 1, 20);
    let tall = with_zhong(&cap_face(4, 37, 1, 21), 0, 34);
    let fits = |nominal: &super::UiGlyphFace, src: &super::UiGlyphFace| {
        super::fits_cell(&base, nominal, src, '\u{4e2d}')
    };
    assert!(!fits(&nominal, &tall), "34 rows in 26");
    let near = with_zhong(&cap_face(4, 25, 1, 17), 0, 22);
    assert!(fits(&nominal, &near), "22 rows in 26");
    // ja's face 1 at Level3: a 21-row cell.
    let ja = with_zhong(&cap_face(3, 21, 2, 13), 0, 19);
    let over = with_zhong(&cap_face(3, 21, 2, 15), 0, 23);
    assert!(!fits(&ja, &over), "23 rows in 21");
    let own_over = with_zhong(&cap_face(3, 21, 2, 13), 0, 23);
    assert!(fits(&own_over, &over), "as far as the record's own");
    let ranked = super::ranked_caps(
        17.0,
        ((4, 3), 13.0),
        &[((5, 4), 21.0), ((4, 4), 17.0), ((0, 4), 15.0)],
    );
    assert_eq!(ranked, [(4, 4), (0, 4), (4, 3), (5, 4)]);
}

/// **The text height is the language's own cell** (`zh_cn`'s style-7 labels
/// laid on English's 24-row line inked 34 rows): face 3 at step 3 is 24
/// rows in English, 30 in `zh_cn`, 21 in `zh_tw`; Russian (no rows) takes
/// English's; past the last step the cell grows 15 % a step, truncated
/// (26 × 1.3 = 33.8 → 33). Fails with language 0's cell for all.
#[test]
#[allow(clippy::float_cmp, reason = "whole rows")]
fn the_text_cell_is_the_languages_own() {
    assert_eq!(super::text_cell(0, 3, 3), 24.0);
    assert_eq!(super::text_cell(7, 3, 3), 30.0);
    assert_eq!(super::text_cell(6, 3, 3), 21.0);
    assert_eq!(super::text_cell(10, 3, 3), 24.0);
    assert_eq!(super::text_cell(0, -2, 0), 12.0);
    assert_eq!(super::text_cell(0, 6, 0), 33.0);
}

/// `n` opaque glyph records one column wide, `height` rows from row `lead`
/// (both below 8).
fn bars(n: usize, lead: u8, height: u8) -> Vec<u8> {
    let run = height - 1;
    [lead, 0xf0 | run, run].repeat(n)
}

/// One face at a 12-row step 0 and a 24-row step 1, Latin and Hangul each:
/// step 1 puts its `H` 5 rows down and its `가` 8 to stand as step 0's do.
fn two_steps() -> UiArt {
    let files = [
        (1, bars(94, 1, 8)),
        (2, bars(1, 3, 6)),
        (3, bars(94, 1, 8)),
        (4, bars(1, 0, 8)),
    ];
    let mut records = vec![record(0, 0, 0, 12), record(0, 1, 0, 24)];
    for (r, first) in records.iter_mut().zip([1, 3]) {
        r.files[0] = Some(first);
        r.files[9] = Some(first + 1);
    }
    art(&files, records).0
}

/// **A range the record does not name comes from another record**: of the two
/// with Hangul the one of the nearer cell height, its glyphs moved to the
/// middle of this record's taller cell; the record's own glyphs stay.
///
/// Fails with no stand-in, or with the first record that has the range.
#[test]
fn a_range_the_record_lacks_is_drawn_from_the_nearest_size() {
    let files = [(1, bars(94, 1, 8)), (2, bars(1, 0, 4)), (3, bars(1, 2, 6))];
    let mut records = [
        record(0, 0, 0, 12),
        record(1, 0, 0, 20),
        record(1, 0, 1, 24),
    ];
    for r in &mut records {
        r.files[0] = Some(1);
    }
    records[0].files[9] = Some(2);
    records[1].files[9] = Some(3);
    let (mut art, _) = art(&files, records.to_vec());
    let face = art.face_covering(1, 0, 1, &['H', '\u{ac00}']).unwrap();
    assert_eq!(face.cell_height, 24);
    let rows = |ch| (face.glyphs[&ch].bearing_y, face.glyphs[&ch].atlas[3]);
    assert_eq!(rows('\u{ac00}'), (2 + 2, 6), "20 rows in a 24-row cell");
    assert_eq!(rows('H'), (1, 8));
}

/// **Drawing a text again does not choose its face again**, whichever of the
/// ranges seen so far it needs: at a larger interface size each new line of
/// text ranked every bitmap of the design, and walked every glyph loaded. So
/// for a face that is moved in its cell and for one that stays as it is.
///
/// Fails when `face_covering` does not test `chosen`, or `ranges` drops the
/// ones kept.
#[test]
fn a_face_is_chosen_once_for_the_ranges_seen() {
    let level = art(
        &[(1, bars(94, 1, 8)), (2, bars(1, 1, 8))],
        [0, 1]
            .map(|step| {
                let mut r = record(0, step, 0, 12);
                r.files[0] = Some(1);
                r.files[9] = Some(2);
                r
            })
            .to_vec(),
    )
    .0;
    let two_texts =
        |art: &mut UiArt| ['H', '\u{ac00}'].map(|ch| art.face_covering(0, 1, 0, &[ch]).unwrap());
    for mut art in [two_steps(), level] {
        two_texts(&mut art);
        let kept = two_texts(&mut art);
        assert!(kept[0].glyphs.contains_key(&'\u{ac00}'));
        // Choosing fills this again.
        art.designs.clear();
        for (kept, again) in kept.iter().zip(&two_texts(&mut art)) {
            assert!(Arc::ptr_eq(kept, again));
        }
        assert!(art.designs.is_empty(), "chosen again");
    }
}

/// **A script stands where step 0 puts it, whichever text came first**: step
/// 1 has its Hangul already (another face drew from it) when a Latin text
/// chooses the face, step 0 loads its own later, with the first Hangul text
/// at either step.
///
/// Fails when `face_covering` does not test the ranges, or `proportional`
/// leaves step 0's record out of `seen`.
#[test]
fn a_script_is_placed_again_when_step_zero_loads_it() {
    let mut at_once = two_steps();
    let wanted = at_once.face_covering(0, 1, 0, &['H', '\u{ac00}']).unwrap();
    let rows = |f: &super::UiGlyphFace| ['H', '\u{ac00}'].map(|ch| f.glyphs[&ch].bearing_y);
    assert_eq!(rows(&wanted), [6, 8]);

    for step in [1, 0] {
        let mut later = two_steps();
        later
            .record_face(0, 1, 0, super::ranges_of(&['\u{ac00}']))
            .unwrap();
        later.face_covering(0, 1, 0, &['H']).unwrap();
        later.face_covering(0, step, 0, &['\u{ac00}']).unwrap();
        let got = later.face_covering(0, 1, 0, &['H']).unwrap();
        assert_eq!(rows(&got), [6, 8], "Hangul first drawn at step {step}");
    }
}

/// **A script loaded later never changes the size of letters already shown**:
/// step 1 (6 rows) draws its letters from step 2's bitmap, whose `H` is 3 rows
/// as step 0's 2 scaled; its 8-row `가` overruns the line, so the Hangul comes
/// from step 1's own 5 rows and the `H` stays. The same whichever is first.
///
/// Fails when the other scripts are judged with the `H`.
#[test]
fn a_script_too_tall_for_the_line_is_sized_by_itself() {
    let files = [
        (1, bars(94, 1, 2)),
        (2, bars(1, 1, 2)),
        (3, bars(94, 1, 2)),
        (4, bars(1, 0, 5)),
        (5, bars(94, 0, 3)),
        (6, bars(1, 0, 8)),
    ];
    let mut records = [(0, 4), (1, 6), (2, 8)].map(|(step, cell)| record(0, step, 0, cell));
    for (r, first) in records.iter_mut().zip([1, 3, 5]) {
        r.files[0] = Some(first);
        r.files[9] = Some(first + 1);
    }
    let new = || art(&files, records.to_vec()).0;
    let rows = |f: &super::UiGlyphFace, ch| (f.glyphs[&ch].bearing_y, f.glyphs[&ch].atlas[3]);

    let mut later = new();
    let latin = later.face_covering(0, 1, 0, &['H']).unwrap();
    assert_eq!(rows(&latin, 'H'), (2, 3));
    let both = later.face_covering(0, 1, 0, &['\u{ac00}']).unwrap();
    assert_eq!(rows(&both, 'H'), (2, 3), "the letters stay");
    assert_eq!(rows(&both, '\u{ac00}'), (1, 5), "inside the 6 rows");
    for ch in ['H', '\u{ac00}'] {
        let ink = super::glyph_bitmap(&both, ch).unwrap();
        assert!(ink[2..].iter().all(|&texel| texel == 255), "{ch}'s pixels");
    }

    let mut first = new();
    first.face_covering(0, 1, 0, &['\u{ac00}']).unwrap();
    let again = first.face_covering(0, 1, 0, &['H']).unwrap();
    assert_eq!(again.glyphs, both.glyphs);
    // Another range loaded for another face: the Hangul is still in it.
    first
        .record_face(0, 2, 0, super::ranges_of(&['\u{3042}']))
        .unwrap();
    let again = first.face_covering(0, 1, 0, &['H']).unwrap();
    assert_eq!(again.glyphs, both.glyphs);
}

/// A script is sized by its reference glyph, so the range of that glyph comes
/// with any range of the script: kana and wide punctuation bring `中`, the
/// compatibility jamo `가`; the western ranges bring nothing.
///
/// Fails when `with_references` returns the ranges as asked.
#[test]
fn a_script_comes_with_its_reference_glyph() {
    let bits = |chars: &[char]| super::ranges_of(chars);
    for ch in ['\u{3042}', '\u{3001}', '\u{ff01}'] {
        assert_eq!(super::with_references(bits(&[ch])), bits(&[ch, '\u{4e2d}']));
    }
    let jamo = bits(&['\u{3131}']);
    assert_eq!(
        super::with_references(jamo),
        bits(&['\u{3131}', '\u{ac00}'])
    );
    let western = bits(&['H', '\u{e9}', '\u{2026}']);
    assert_eq!(super::with_references(western), western);
}

/// Two faces with the probe glyphs bitmap-identical are one design; one
/// glyph different, or missing, and they are not.
#[test]
fn a_design_is_told_by_identical_probe_glyphs() {
    let face = |shade: u8, skip: Option<char>| {
        let mut glyphs = BTreeMap::new();
        let mut coverage = Vec::new();
        for (i, ch) in super::DESIGN_PROBE.chars().enumerate() {
            if Some(ch) == skip {
                continue;
            }
            let x = u16::try_from(i).unwrap();
            let g = super::UiGlyph {
                atlas: [x, 0, 1, 1],
                bearing_y: 0,
                advance: 1,
                kern_left: [0; 4],
                kern_width: [0; 4],
                kerned: false,
            };
            glyphs.insert(ch, g);
            coverage.push(if ch == 'g' { shade } else { 255 });
        }
        coverage.resize(super::DESIGN_PROBE.len(), 0);
        super::UiGlyphFace {
            language: 0,
            size_step: 0,
            face: 0,
            extra_scale: 1.0,
            cell_height: 12,
            letter_spacing: 1,
            space_gap: 3,
            atlas_size: [u32::try_from(super::DESIGN_PROBE.len()).unwrap(), 1],
            coverage: coverage.into(),
            glyphs,
        }
    };
    assert!(super::same_design(&face(9, None), &face(9, None)));
    assert!(!super::same_design(&face(9, None), &face(8, None)));
    assert!(!super::same_design(
        &face(9, Some('W')),
        &face(9, Some('W'))
    ));
}

// ---- markup bridge --------------------------------------------------------

/// `'static` UTF-16 for a template; leaked, test-only.
fn units(s: &str) -> &'static [u16] {
    Box::leak(s.encode_utf16().collect::<Vec<_>>().into_boxed_slice())
}

fn text(run: &TextRun) -> String {
    match &run.content {
        RunContent::Text(t) => t.iter().collect(),
        RunContent::Slot(n) => format!("{{{n}}}"),
    }
}

fn texts(rich: &RichText) -> Vec<String> {
    rich.runs.iter().map(text).collect()
}

#[test]
fn plain_markup_is_one_default_run() {
    let rich = rich_text(&Template::from_static(units("Body text")));
    assert_eq!(texts(&rich), ["Body text"]);
    assert_eq!(rich.runs[0].style, RunStyle::default());
    assert_eq!(rich.runs[0].break_before, Break::None);
    assert_eq!(rich.anchors, []);
}

#[test]
fn tags_become_run_styles() {
    let rich = rich_text(&Template::from_static(units(
        "a<b>b</b><u>u</u><s>s</s><c=#ff8000>c</c><c=0x123456>d</c><font=7>f",
    )));
    assert_eq!(texts(&rich), ["a", "b", "u", "s", "c", "d", "f"]);
    let styles: Vec<RunStyle> = rich.runs.iter().map(|r| r.style).collect();
    assert_eq!(styles[1].flags, 0x001);
    assert_eq!(styles[2].flags, 0x100);
    assert_eq!(styles[3].flags, 0x080);
    assert_eq!(styles[4].colour, Some([0xff, 0x80, 0x00, 0xff]));
    // An alpha-less 0xRRGGBB keeps alpha 0: fall back to the style colour.
    assert_eq!(styles[5].colour, Some([0x12, 0x34, 0x56, 0x00]));
    assert_eq!(styles[6].font_slot, Some(7));
}

#[test]
fn a_slot_carries_the_style_open_at_its_position() {
    let template = Template::from_static(units("<c=#ff0000>Hello "))
        .with_slot(0)
        .then(units("!</c> done"));
    let rich = rich_text(&template);
    assert_eq!(texts(&rich), ["Hello ", "{0}", "!", " done"]);
    let red = Some([0xff, 0, 0, 0xff]);
    assert_eq!(rich.runs[1].content, RunContent::Slot(0));
    assert_eq!(rich.runs[1].style.colour, red);
    assert_eq!(rich.runs[2].style.colour, red);
    assert_eq!(rich.runs[3].style.colour, None);
}

/// Fails when the slots of a tag are drawn.
#[test]
fn a_slot_inside_a_tag_gives_no_value_and_is_not_drawn() {
    let rich = rich_text(
        &Template::from_static(units("a<a="))
            .with_slot(1)
            .then(units(">x</a> "))
            .with_slot(2),
    );
    assert_eq!(texts(&rich), ["a", "x", " ", "{2}"]);
    assert_eq!(rich.anchors[0].id, None);
    // Two adjacent slots stay two runs.
    let rich = rich_text(&Template::from_static(units("")).with_slot(2).with_slot(3));
    assert_eq!(texts(&rich), ["{2}", "{3}"]);
}

#[test]
fn breaks_and_bullets_ride_on_the_first_run_of_a_span() {
    let rich = rich_text(&Template::from_static(units("a<br><br>b<p>c")));
    let shape: Vec<(String, Break)> = rich
        .runs
        .iter()
        .map(|r| (text(r), r.break_before))
        .collect();
    assert_eq!(
        shape,
        [
            ("a".to_owned(), Break::None),
            (String::new(), Break::Line),
            ("b".to_owned(), Break::Line),
            ("c".to_owned(), Break::Paragraph),
        ]
    );
    // A slot straight after a break takes the break.
    let rich = rich_text(&Template::from_static(units("<br>")).with_slot(0));
    assert_eq!(rich.runs.len(), 1);
    assert_eq!(rich.runs[0].content, RunContent::Slot(0));
    assert_eq!(rich.runs[0].break_before, Break::Line);
}

#[test]
fn anchors_resolve_to_straight_colours() {
    let rich = rich_text(&Template::from_static(units(
        "x <a color=#a0f5f8 hoverColor=#ffffff>link</a> <a>two</a>",
    )));
    assert_eq!(
        rich.anchors,
        [
            AnchorStyle {
                colour: [0xa0, 0xf5, 0xf8, 0xff],
                hover: [0xff; 4],
                id: None,
                effects: super::ANCHOR_EFFECTS,
            },
            // eden_text::markup's defaults, 0xff64beeb / 0xff78d2ff.
            AnchorStyle {
                colour: [0x64, 0xbe, 0xeb, 0xff],
                hover: [0x78, 0xd2, 0xff, 0xff],
                id: None,
                effects: super::ANCHOR_EFFECTS,
            },
        ]
    );
    let link = rich.runs.iter().find(|r| text(r) == "link").unwrap();
    assert_eq!(link.style.anchor, Some(0));
}

#[test]
fn a_marker_unit_in_authored_text_does_not_misplace_the_slots() {
    // U+FFFF in authored text is a "slot" to parse_template, not here.
    let rich = rich_text(&Template::from_static(&[0x41, 0xffff, 0x42]).with_slot(4));
    let slots: Vec<&RunContent> = rich
        .runs
        .iter()
        .map(|r| &r.content)
        .filter(|c| matches!(c, RunContent::Slot(_)))
        .collect();
    assert_eq!(slots, [&RunContent::Slot(4)]);
    assert_eq!(texts(&rich).concat(), "A\u{ffff}B{4}");
}

#[test]
fn images_are_dropped() {
    let rich = rich_text(&Template::from_static(units("a<img fileId=5>b")));
    assert_eq!(texts(&rich).concat(), "ab");
}

#[test]
fn plain_does_not_parse() {
    assert_eq!(texts(&RichText::plain("<b>x")), ["<b>x"]);
}

#[test]
fn debug_prints_no_text_and_no_length() {
    let template = Template::from_static(units("secret words")).with_slot(0);
    let rich = rich_text(&template);
    for shown in [
        format!("{template:?}"),
        format!("{rich:?}"),
        format!("{:?}", rich.runs[0]),
        format!("{:?}", rich.runs[0].content),
    ] {
        assert!(!shown.contains("secret"), "{shown}");
        assert!(!shown.contains("12"), "{shown}");
    }
}

// ---- the retail archive ---------------------------------------------------

/// The UI art ids and the six cursors, 106 in all; the
/// same list `eden_assets::texture::dds`'s retail test sweeps.
#[allow(
    clippy::unreadable_literal,
    reason = "file ids, spelled as the archive's ids are usually written"
)]
const CHROME_IDS: [u32; 106] = [
    134731, 134712, 158484, 293020, 293021, 134711, 134710, 134733, 388480, 143778, 143762, 111776,
    134732, 164469, 144524, 156340, 134697, 191395, 134698, 143005, 284000, 134721, 134722, 134720,
    134714, 134702, 195338, 382135, 382137, 134705, 134704, 134703, 134700, 134709, 134708, 134707,
    134699, 134713, 300838, 134715, 134716, 134717, 8959, 134723, 134724, 386884, 386886, 386888,
    386890, 134725, 134726, 134727, 134728, 134729, 205451, 134730, 205452, 294789, 329728, 143760,
    388482, 193142, 122679, 122681, 122683, 151817, 344369, 151819, 151818, 151820, 108147, 31522,
    143780, 205419, 205420, 205421, 205422, 198581, 198582, 205426, 205427, 205428, 205429, 205430,
    205431, 205432, 205433, 205434, 205435, 205436, 143021, 143022, 143023, 143024, 265556, 265565,
    265566, 265567, 265568, 265569, 8957, 134682, 134688, 134690, 134692, 134694,
];

/// Small's text is Normal's times the size factor: below step 0 the face is
/// step 0's glyphs at 0.9, so its drawn cap is 0.9 x step 0's (the
/// bitmaps stop at step 0). Fails with the step-0 face at 1.0.
#[test]
#[ignore = "requires the real Gw.dat; set EDEN_REQUIRE_GAME_DAT=1 to make a skip a failure"]
fn the_small_face_is_step_zero_at_the_size_factor() {
    let required = std::env::var("EDEN_REQUIRE_GAME_DAT").is_ok_and(|v| v == "1");
    let Some(mut art) = eden_core::retail::game_dat_path().and_then(|d| UiArt::open(&d).ok())
    else {
        assert!(
            !required,
            "EDEN_REQUIRE_GAME_DAT=1 but the archive will not open"
        );
        println!("SKIPPED -- NOT A PASS: EDEN_GAME_DAT unset or will not open");
        return;
    };
    for language in [0, 3] {
        let normal = art.face(language, 0, 0).unwrap();
        let small = art.face(language, -1, 0).unwrap();
        let cap = |f: &super::UiGlyphFace| super::cap_of(f).unwrap().1 * f.extra_scale;
        assert!(
            (cap(&small) - 0.9 * cap(&normal)).abs() < 1.0e-4,
            "language {language}: Small cap {} vs Normal {}",
            cap(&small),
            cap(&normal)
        );
    }
}

/// The whole contract against the retail archive.
#[test]
#[ignore = "requires the real Gw.dat; set EDEN_REQUIRE_GAME_DAT=1 to make a skip a failure"]
fn the_retail_ui_art_loads() {
    let required = std::env::var("EDEN_REQUIRE_GAME_DAT").is_ok_and(|v| v == "1");
    let Some(dat) = crate::retail_dat::game_dat() else {
        return;
    };
    let mut art = match UiArt::open(&dat) {
        Ok(art) => art,
        Err(error) => {
            assert!(
                !required,
                "EDEN_REQUIRE_GAME_DAT=1 and UiArt::open failed: {error}"
            );
            println!("SKIPPED -- NOT A PASS: UiArt::open failed ({error}).");
            return;
        }
    };

    for id in CHROME_IDS {
        let image = art.image(id).unwrap_or_else(|e| panic!("{id}: {e}"));
        assert_eq!(
            image.rgba.len(),
            4 * (image.width * image.height) as usize,
            "{id}"
        );
    }
    let strip = art.image(134_731).unwrap();
    assert_eq!((strip.width, strip.height), (128, 32));
    assert!(matches!(
        art.image(157_020),
        Err(UiArtError::Texture { file_id: 157_020 })
    ));

    // Language 0's face-0 heights are 12, 14, 16, 22, 26.
    assert_eq!(
        art.face_heights(0),
        FaceHeights {
            per_step: vec![12, 14, 16, 22, 26],
            base: 12
        }
    );

    let body = art.face(0, 0, 0).unwrap();
    assert_eq!(
        (body.cell_height, body.letter_spacing, body.space_gap),
        (12, 1, 3)
    );
    for ch in ['A', 'g', 'é', 'Ł', '\u{2013}'] {
        assert!(body.glyphs.contains_key(&ch), "{ch:?}");
    }
    assert!(body.glyphs[&'A'].kerned && !body.glyphs[&'1'].kerned);
    // Hangul, kana and ideographs load on the first miss.
    assert!(!body.glyphs.contains_key(&'\u{d55c}'));
    let cjk = ['\u{d55c}', '\u{3042}', '\u{65e5}'];
    let wide = art.face_covering(0, 0, 0, &cjk).unwrap();
    for ch in cjk {
        assert!(wide.glyphs.contains_key(&ch), "{ch:?}");
    }
    let [w, h] = body.atlas_size;
    assert_eq!(body.coverage.len(), (w * h) as usize);
    let top = art.face(0, 6, 0).unwrap();
    assert_eq!((top.size_step, top.cell_height), (4, 26));
    assert!((top.extra_scale - 1.3).abs() < 1e-6);
    println!(
        "{} chrome ids decode; face 0 step 0: {} glyphs in {w}x{h}",
        CHROME_IDS.len(),
        body.glyphs.len()
    );
}

/// A composite item (flags `0x4`) is never read as a model file: its id
/// is a composite record's, and a record with no geometry (here: no
/// composite data at all) is a solid white texture. Fails when `item_icon`
/// skips the flag test.
#[test]
fn a_composite_item_icon_is_not_its_record_id_as_a_file() {
    use super::ItemDye;
    let (mut art, reads) = art(&[], Vec::new());
    let dye = ItemDye {
        flags: crate::agent_model::dress::ITEM_FLAG_COMPOSITE,
        color: 0,
        material: 0,
    };
    let icon = art.item_icon(660, dye).expect("a white icon");
    assert_eq!((icon.width, icon.height), (1, 1));
    assert_eq!(&icon.rgba[..], &[u8::MAX; 4]);
    // Only the composite data file was asked for.
    assert_eq!(reads.load(Ordering::Relaxed), 1);
}

/// Retail: record 660 (an armour piece, no word 11) gives each sex its own
/// geometry. Skips without `EDEN_GAME_DAT`.
#[test]
fn retail_composite_ui_geometry_follows_the_sex() {
    use eden_assets::composite::{COMPOSITE_DATA_FILE_ID, CompositeData};
    use eden_store::{AssetSource, FetchRequest, LegacyArchiveSource, block_on};
    let Some(source) = std::env::var_os("EDEN_GAME_DAT")
        .and_then(|p| LegacyArchiveSource::open(std::path::Path::new(&p)).ok())
    else {
        println!("SKIPPED -- NOT A PASS: EDEN_GAME_DAT unset or will not open");
        return;
    };
    let bytes = block_on(
        source.fetch(FetchRequest::one_off(eden_core::AssetId::from_raw(
            u64::from(COMPOSITE_DATA_FILE_ID),
        ))),
    )
    .expect("the composite data")
    .bytes;
    let data = CompositeData::parse(&bytes).expect("parses");
    let rec = data.item(660).expect("record 660");
    assert_eq!(rec.ground_file_id, 0);
    assert_eq!(
        super::composite_ui_geometry(&data, 660, 0),
        rec.sex0.geometry
    );
    assert_eq!(
        super::composite_ui_geometry(&data, 660, 1),
        rec.sex1.geometry
    );
    assert_ne!(rec.sex0.geometry, 0);
    // No record: no geometry.
    assert_eq!(super::composite_ui_geometry(&data, 0, 0), 0);
}
