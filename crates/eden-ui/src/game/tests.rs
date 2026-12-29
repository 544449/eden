use super::*;

fn dev(x: f32) -> DeviceRect {
    DeviceRect {
        x,
        y: 0.0,
        w: 10.0,
        h: 10.0,
    }
}

#[test]
fn quads_merge_only_on_same_state() {
    let full = DeviceRect {
        x: 0.0,
        y: 0.0,
        w: 100.0,
        h: 100.0,
    };
    let mut l = DrawList::new(full);
    l.push_quad(
        dev(0.0),
        [0.0, 0.0, 1.0, 1.0],
        TextureRef(1),
        [255; 4],
        Blend::Alpha,
    );
    l.push_quad(
        dev(10.0),
        [0.0, 0.0, 1.0, 1.0],
        TextureRef(1),
        [255; 4],
        Blend::Alpha,
    );
    l.push_quad(
        dev(20.0),
        [0.0, 0.0, 1.0, 1.0],
        TextureRef(1),
        [255; 4],
        Blend::Mod2x,
    );
    l.with_clip(
        DeviceRect {
            x: 5.0,
            y: 5.0,
            w: 500.0,
            h: 5.0,
        },
        |l| {
            l.push_quad(
                dev(30.0),
                [0.0, 0.0, 1.0, 1.0],
                TextureRef(1),
                [255; 4],
                Blend::Mod2x,
            );
        },
    );
    let d = l.draws();
    assert_eq!(d.len(), 3);
    assert_eq!(d.first().map(|d| d.mesh.vertices.len()), Some(8));
    assert_eq!(
        d.get(2).map(|d| d.clip),
        Some(DeviceRect {
            x: 5.0,
            y: 5.0,
            w: 95.0,
            h: 5.0
        })
    );
    assert_eq!(l.clip(), full, "clip restored");
}

/// **A scene is pushed once per frame**: a second slot of the same
/// scene (two dialogue items sharing their window's portrait) is
/// dropped, the first kept, another scene still taken. Fails if both slots are
/// kept: `record_segments` fails the whole frame ("scene 8449 appears twice in
/// one frame").
#[test]
fn a_scene_is_one_slot_per_frame() {
    // The slots as `to_device` hands them: with the D3D9 centre bias,
    // which `push_viewport` takes back.
    let b = scale::PIXEL_CENTRE_BIAS;
    let mut l = DrawList::new(dev(0.0));
    l.push_viewport(ViewportId(8449), dev(0.0 + b));
    l.push_viewport(ViewportId(8449), dev(20.0 + b));
    l.push_viewport(ViewportId(8448), dev(40.0 + b));
    let ids: Vec<_> = l.viewports().iter().map(|v| (v.id, v.rect.x)).collect();
    assert_eq!(ids, [(ViewportId(8449), 0.0), (ViewportId(8448), 40.0)]);
}

#[test]
fn colour_bytes_are_carried_straight() {
    let mut l = DrawList::new(dev(0.0));
    l.push_quad(
        dev(0.0),
        [0.0; 4],
        TextureRef(3),
        [200, 100, 50, 128],
        Blend::Alpha,
    );
    let c = l
        .draws()
        .first()
        .and_then(|d| d.mesh.vertices.first())
        .map(|v| v.color.to_array());
    assert_eq!(c, Some([200, 100, 50, 128]));
}

#[test]
fn tex_ops() {
    assert_eq!(Blend::from_tex_op(7), Some(Blend::Alpha));
    assert_eq!(Blend::from_tex_op(14), Some(Blend::Mod2x));
    assert_eq!(Blend::from_tex_op(5), None);
}

/// The key of a band of the test face whose text hashes to `text`.
fn band_key(r: &mut Resources, text: u64) -> text::BandKey {
    text::BandKey {
        face: text::FaceId(r.face(0, 0, 0).unwrap()),
        text,
        effects: 0,
        colour: [255; 4],
        reach: 1,
    }
}

/// Caches a one-texel band under [`band_key`]; its texture.
fn cache_band(r: &mut Resources, text: u64) -> TextureRef {
    let tex = r.register([1, 1], Arc::from([0_u8; 4].as_slice()));
    let key = band_key(r, text);
    let band = text::Band {
        tex,
        size: [1, 1],
        pad: [0, 0],
    };
    r.sheets().insert(key, Arc::new(band));
    tex
}

/// A glyph band still cached when the renderer changes goes with the old
/// cache: the new renderer gets no upload of it, now or at the next change.
/// Fails if the bands stay among the kept textures: each is uploaded again.
#[test]
fn a_new_renderer_drops_the_old_caches_bands() {
    let mut r = crate::game::test_support::resources();
    crate::game::test_support::insert_ascii_faces(&mut r);
    let tex = cache_band(&mut r, 0);
    let _ = r.drain();
    r.new_renderer();
    let (uploads, _, _) = r.drain();
    assert!(
        uploads.iter().all(|u| u.tex != tex),
        "the band is not uploaded"
    );
    r.new_renderer();
    let (uploads, _, _) = r.drain();
    assert!(
        uploads.iter().all(|u| u.tex != tex),
        "nor at the next change"
    );
}

#[test]
fn drain_frees_bands_no_frame_drew() {
    let mut r = crate::game::test_support::resources();
    crate::game::test_support::insert_ascii_faces(&mut r);
    let (a, b) = (cache_band(&mut r, 0), cache_band(&mut r, 1));
    let (_, frees, _) = r.drain(); // frame 1 drew both
    assert_eq!(frees, []);
    let first = band_key(&mut r, 0);
    assert!(r.sheets().get(&first).is_some()); // frame 2 draws only the first
    let (_, frees, _) = r.drain();
    assert_eq!(frees, vec![b], "the second was not drawn: it is freed");
    let (_, frees, _) = r.drain(); // frame 3 draws nothing
    assert_eq!(frees, vec![a]);
    assert!(r.sheets().is_empty());
}

#[test]
fn viewport_slot_is_snapped_and_quads_never_merge_across_it() {
    // The clip and the slot as `to_device` hands them: with the D3D9
    // centre bias, which `push_viewport` takes back.
    let b = scale::PIXEL_CENTRE_BIAS;
    let full = DeviceRect {
        x: b,
        y: b,
        w: 100.0,
        h: 100.0,
    };
    let mut l = DrawList::new(full);
    l.push_quad(dev(0.0), [0.0; 4], TextureRef(1), [255; 4], Blend::Alpha);
    l.push_viewport(
        ViewportId(9),
        DeviceRect {
            x: 10.2 + b,
            y: 20.7 + b,
            w: 30.1,
            h: 5.5,
        },
    );
    l.push_quad(dev(20.0), [0.0; 4], TextureRef(1), [255; 4], Blend::Alpha);
    l.push_quad(dev(40.0), [0.0; 4], TextureRef(1), [255; 4], Blend::Alpha);
    let (draws, vps, _) = l.into_parts();
    assert_eq!(
        draws.len(),
        2,
        "the quad after the slot starts a new draw; the next merges into it"
    );
    assert_eq!(
        vps,
        vec![GameViewport {
            id: ViewportId(9),
            at: 1,
            rect: DeviceRect {
                x: 11.0,
                y: 21.0,
                w: 30.0,
                h: 6.0
            },
            clip: DeviceRect {
                x: 11.0,
                y: 21.0,
                w: 30.0,
                h: 6.0
            },
        }]
    );
}

#[test]
fn a_freed_scene_target_is_never_handed_out_again() {
    let mut r = crate::game::test_support::resources();
    let a = r.scene_texture(ViewportId(7), [128, 128]);
    r.free(a);
    let b = r.scene_texture(ViewportId(7), [128, 128]);
    assert_ne!(a, b, "a new target after the free");
    assert_eq!(r.scene_texture(ViewportId(7), [128, 128]), b);
    let (_, frees, _) = r.drain();
    assert_eq!(frees, vec![a], "freed once");
}

#[test]
fn scene_textures_reserve_without_upload() {
    let mut r = crate::game::test_support::resources();
    let _ = r.drain();
    let a = r.scene_texture(ViewportId(1), [128, 128]);
    assert_eq!(
        r.scene_texture(ViewportId(1), [128, 128]),
        a,
        "reserved once"
    );
    let b = r.scene_texture(ViewportId(1), [256, 256]);
    assert_ne!(a, b);
    let (uploads, frees, _) = r.drain();
    assert!(uploads.is_empty(), "the composition root renders into it");
    assert_eq!(frees, vec![a], "a new size frees the old target");
    let mut l = DrawList::new(dev(0.0));
    for _ in 0..2 {
        l.push_scene_texture(
            ViewportId(1),
            b,
            [256, 256],
            dev(0.0),
            [0.0, 0.0, 1.0, 1.0],
            [255; 4],
            Blend::Opaque,
        );
    }
    let (draws, _, scenes) = l.into_parts();
    assert_eq!(
        scenes,
        vec![GameSceneTexture {
            id: ViewportId(1),
            tex: b,
            size: [256, 256]
        }],
        "recorded once"
    );
    assert_eq!(
        draws.first().map(|d| d.mesh.texture_id),
        Some(b.texture_id())
    );
}

#[test]
fn pixels_do_not_register_or_consume() {
    let mut r = crate::game::test_support::resources();
    let _ = r.drain(); // WHITE
    r.insert_image(ui_art::UiImage {
        file_id: 5,
        width: 1,
        height: 1,
        rgba: Arc::from([1_u8, 2, 3, 4].as_slice()),
    });
    let px = r.pixels(5).map(|i| i.rgba.to_vec());
    assert_eq!(px, Some(vec![1, 2, 3, 4]));
    assert_eq!(r.pixels(6).map(|i| i.file_id), None);
    let (uploads, _, _) = r.drain();
    assert!(uploads.is_empty(), "cursor art goes to the OS, not the GPU");
    assert_eq!(
        r.image(5).map(|(_, s)| s),
        Some([1, 1]),
        "still staged for image()"
    );
}

fn one_texel(file_id: u32) -> ui_art::UiImage {
    ui_art::UiImage {
        file_id,
        width: 1,
        height: 1,
        rgba: Arc::from([1_u8, 2, 3, 4].as_slice()),
    }
}

/// Over the budget an image is "not yet", not failed: `None` this frame,
/// the window told to draw again, and the image the next frame. A real
/// failure is still remembered and costs no read the next time.
#[test]
fn over_the_budget_an_image_waits_a_frame_and_a_failure_stays_failed() {
    let mut r = crate::game::test_support::resources();
    let _ = r.drain(); // WHITE
    r.set_decode_budget(Some(2));
    for id in 1..=3 {
        r.insert_image(one_texel(id));
    }
    // A broken image (its size and bytes disagree) fails once read.
    r.insert_image(ui_art::UiImage {
        file_id: 4,
        width: 2,
        height: 2,
        rgba: Arc::from([0_u8; 4].as_slice()),
    });
    assert!(r.image(1).is_some());
    assert!(r.image(4).is_none(), "read, and failed");
    assert!(r.image(2).is_none(), "over the budget");
    assert!(r.image(3).is_none(), "over the budget");
    assert!(r.image(1).is_some(), "a registered image costs nothing");
    let (uploads, _, _) = r.drain();
    assert_eq!(uploads.len(), 1, "image 1 only");
    assert!(r.images_waiting(), "the window draws again");

    assert!(r.image(4).is_none(), "remembered: no read spent on it");
    assert!(r.image(2).is_some(), "not yet is not failed");
    assert!(r.image(3).is_some());
    let (uploads, _, _) = r.drain();
    assert_eq!(uploads.len(), 2);
    assert!(!r.images_waiting());

    // Without a budget (a still picture) every use reads at once.
    r.set_decode_budget(None);
    for id in 10..20 {
        r.insert_image(one_texel(id));
    }
    assert!((10..20).all(|id| r.image(id).is_some()));
    let _ = r.drain();
    assert!(!r.images_waiting());
}

/// A renderer switch re-registers what was decoded without spending the
/// budget: the UI does not come back a few images per frame.
#[test]
fn re_registering_after_a_renderer_switch_is_free() {
    let mut r = crate::game::test_support::resources();
    for id in 1..=4 {
        r.insert_image(one_texel(id));
        assert!(r.image(id).is_some());
    }
    let _ = r.drain();
    r.set_decode_budget(Some(1));
    r.new_renderer();
    assert!((1..=4).all(|id| r.image(id).is_some()), "all four at once");
    let _ = r.drain();
    assert!(!r.images_waiting());
    // An image inserted again is a read again.
    r.insert_image(one_texel(1));
    r.insert_image(one_texel(2));
    assert!(r.image(1).is_some());
    assert!(r.image(2).is_none(), "over the budget of one");
}

/// A face with no glyphs.
fn blank_face() -> Arc<ui_art::UiGlyphFace> {
    Arc::new(ui_art::UiGlyphFace {
        language: 0,
        size_step: 0,
        face: 0,
        extra_scale: 1.0,
        cell_height: 12,
        letter_spacing: 1,
        space_gap: 3,
        atlas_size: [8, 8],
        coverage: Arc::from(vec![0_u8; 64]),
        glyphs: BTreeMap::new(),
    })
}

/// A new renderer gets every texture again, white first, under new ids,
/// from the images already decoded; a failed image stays failed, a face
/// stays cached, and nothing queued for the old renderer reaches it.
#[test]
fn a_new_renderer_registers_every_texture_again_from_what_was_decoded() {
    let mut r = crate::game::test_support::resources();
    r.insert_image(ui_art::UiImage {
        file_id: 9,
        width: 1,
        height: 1,
        rgba: Arc::from([7_u8, 8, 9, 10].as_slice()),
    });
    let face = blank_face();
    r.insert_face(0, 0, 0, Arc::clone(&face));
    let (old, _) = r.image(9).expect("registered");
    assert_eq!(r.image(11), None, "absent");
    let target = r.scene_texture(ViewportId(3), [4, 4]);
    let band = r.register([1, 1], Arc::from([0_u8; 4].as_slice()));
    let _ = r.drain();
    r.free(band);

    r.new_renderer();
    let (uploads, frees, _) = r.drain();
    assert_eq!(
        uploads.iter().map(|u| u.tex).collect::<Vec<_>>(),
        vec![WHITE]
    );
    assert!(
        frees.is_empty(),
        "the old renderer's frees are not the new one's"
    );
    let (again, size) = r.image(9).expect("re-registered from the decoded image");
    assert_ne!(again, old, "ids are never reused");
    assert_eq!(size, [1, 1]);
    let (uploads, _, _) = r.drain();
    assert_eq!(
        uploads
            .iter()
            .map(|u| (u.tex, u.rgba.to_vec()))
            .collect::<Vec<_>>(),
        vec![(again, vec![7, 8, 9, 10])]
    );
    assert_eq!(r.image(11), None, "a failure is remembered");
    assert_ne!(
        r.scene_texture(ViewportId(3), [4, 4]),
        target,
        "a new target"
    );
    assert!(
        r.face(0, 0, 0).is_some_and(|f| Arc::ptr_eq(&f, &face)),
        "faces kept"
    );
}

/// A registered texture whose id its caller keeps (the
/// card selection's specular) is uploaded again by a new renderer under
/// the same id; a freed one is not. Fails if `new_renderer` does not re-queue
/// the kept textures.
#[test]
fn a_new_renderer_gets_the_registered_textures_again() {
    let mut r = crate::game::test_support::resources();
    let kept = r.register([1, 1], Arc::from([1_u8, 2, 3, 4].as_slice()));
    let freed = r.register([1, 1], Arc::from([0_u8; 4].as_slice()));
    r.free(freed);
    let _ = r.drain();
    r.new_renderer();
    let (uploads, _, _) = r.drain();
    assert_eq!(
        uploads
            .iter()
            .map(|u| (u.tex, u.rgba.to_vec()))
            .collect::<Vec<_>>(),
        vec![(WHITE, vec![0xff; 4]), (kept, vec![1, 2, 3, 4])]
    );
}

#[test]
fn resources_register_once_and_refuse_bad_sizes() {
    let mut r = Resources::synthetic(ui_art::FaceHeights {
        per_step: vec![12, 14],
        base: 12,
    });
    r.insert_image(ui_art::UiImage {
        file_id: 9,
        width: 2,
        height: 1,
        rgba: Arc::from([0_u8; 8].as_slice()),
    });
    r.insert_image(ui_art::UiImage {
        file_id: 10,
        width: 2,
        height: 2,
        rgba: Arc::from([0_u8; 8].as_slice()),
    });
    let a = r.image(9);
    assert_eq!(a, Some((TextureRef(1), [2, 1])));
    assert_eq!(r.image(9), a, "cached");
    assert_eq!(r.image(10), None, "length does not match size");
    assert_eq!(r.image(11), None, "absent");
    assert_eq!(r.white(), WHITE);
    r.free(WHITE);
    let (up, frees, _) = r.drain();
    assert_eq!(
        up.iter().map(|u| u.tex).collect::<Vec<_>>(),
        vec![WHITE, TextureRef(1)],
        "white first, before any draw can sample it"
    );
    assert!(frees.is_empty(), "white is never freed");
    assert_eq!(r.heights(5).per_step, vec![12, 14]);
}

#[test]
fn face_covering_without_an_archive_is_the_cached_face() {
    let mut r = crate::game::test_support::resources();
    assert!(
        r.face_covering(0, 0, 0, &['가']).is_none(),
        "nothing to load"
    );
    let face = blank_face();
    r.insert_face(0, 0, 0, Arc::clone(&face));
    let got = r.face_covering(0, 0, 0, &['가']);
    assert!(got.is_some_and(|g| Arc::ptr_eq(&g, &face)));
}

/// A recording list counts each on-top run that drew (an owner-drawn tip)
/// by its inked strings: a box with a string is 1, a box alone 0 (an empty
/// tip), a string with no ink 0, a run that drew nothing is not a run.
/// Catches inks drawn outside a run counted in it and an empty run counted.
#[test]
fn a_recording_list_counts_each_tips_inked_strings() {
    let screen = DeviceRect {
        x: 0.0,
        y: 0.0,
        w: 100.0,
        h: 100.0,
    };
    let ink = |w: f32| overflow::TextInk {
        frame: FrameId(1),
        visible: DeviceRect {
            x: 1.0,
            y: 1.0,
            w,
            h: 8.0,
        },
        wraps: false,
        lines: 1,
        centring: None,
    };
    let quad = || {
        let mut m = Mesh::default();
        m.add_colored_rect(
            egui::Rect::from_min_size(egui::pos2(0.0, 0.0), egui::vec2(9.0, 9.0)),
            Color32::WHITE,
        );
        m
    };
    let mut out = DrawList::recording(screen);
    out.push_text_ink(ink(5.0));
    out.on_top(|o| {
        o.push_mesh(quad(), Blend::Alpha);
        o.push_text_ink(ink(5.0));
    });
    out.on_top(|o| o.push_mesh(quad(), Blend::Alpha));
    out.on_top(|o| {
        o.push_mesh(quad(), Blend::Alpha);
        o.push_text_ink(ink(0.0));
    });
    out.on_top(|_| {});
    assert_eq!(out.top_runs(), [1, 0, 0]);
    assert_eq!(DrawList::new(screen).top_runs(), Vec::<usize>::new());
}

/// A 3D scene covers the pixels a picture on the same rect does, wherever
/// between two pixels the rect lies: no row of the head shows past its frame.
///
/// Fails when the slot is snapped outward.
#[test]
fn a_scene_covers_the_pixels_of_its_frame() {
    let full = dev(0.0);
    for tenth in 0..10_u8 {
        let y = 680.0 + f32::from(tenth) / 10.0;
        // As `to_device` hands it over.
        let r = DeviceRect {
            x: 361.0 + scale::PIXEL_CENTRE_BIAS,
            y: y + scale::PIXEL_CENTRE_BIAS,
            w: 42.0,
            h: 42.0,
        };
        let mut l = DrawList::new(full);
        l.push_viewport(ViewportId(9), r);
        let slot = l.into_parts().1[0].rect;
        // The rows whose centre lies in the drawn rect.
        let rows: Vec<f32> = (0..1000_u16)
            .map(f32::from)
            .filter(|p| p + 0.5 > r.y - 0.005 && p + 0.5 < r.y + r.h - 0.005)
            .collect();
        assert_eq!([slot.y, slot.h], [rows[0], 42.0], "at {y}");
        assert_eq!([slot.x, slot.w], [361.0, 42.0]);
    }
}
