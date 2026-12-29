//! What keeps its colour in a finished frame: the signs of the scene, and the rings.

use super::*;
use crate::antialias::{AntiAlias, MsaaLevel};
use crate::render_scale::RenderScale;

/// Half as bright, and a flame's glow.
const DARK: DayFinish = DayFinish {
    grade: Some([0.5, 0.0, 0.0, 0.0]),
    glow: 0.8,
    ..BARE
};

const MODES: [(AntiAlias, RenderScale); 4] = [
    (AntiAlias::None, RenderScale::Off),
    (AntiAlias::None, RenderScale::X200),
    (AntiAlias::Fxaa, RenderScale::Off),
    (AntiAlias::Msaa(MsaaLevel::X4), RenderScale::X200),
];

/// A bright green card 200 units wide at `y`, of an opaque stage pass.
fn sign(scene: &mut crate::Scene, y: f32) -> crate::PartId {
    let green = scene.upload_atlas(1, 1, &[60, 200, 80, 255]);
    let atlas = Some(green.expect("an atlas"));
    quad_at(scene, (crate::Subject::Agents, None, atlas), (y, true))
}

/// **A sign keeps its colour in a finished frame**: before the box each pixel
/// of it is as with no finish, also under a see-through card; what is around
/// it is finished. Behind the box it keeps nothing of the box's pixels.
/// Without a finish, or without a sign, no picture is held for it.
///
/// Fails with: the part not marked, its picture not handed to the finish, no
/// depth test in its pass.
#[test]
fn a_sign_keeps_its_colour() {
    let Some(device) = crate::gpu_tests::device_or_skip("a sign over the finish") else {
        return;
    };
    let middle = [64, 48];
    for (mode, scale) in MODES {
        let what = format!("{mode:?} at {scale:?}");
        let shot = |finish, y, keeps, glass: bool| {
            let mut map = box_scene_at(&device, [128, 96], (mode, scale), finish, |scene| {
                let part = sign(scene, y);
                assert!(scene.set_keeps_colour(part, keeps));
                if glass {
                    let subject = crate::Subject::Props;
                    cloth(scene, (subject, 128, false), (-300.0, false));
                }
            });
            let frame = frame(&mut map);
            let held = map.world.kept_layer.is_some();
            assert_eq!(held, keeps && finish.is_some(), "{what}");
            frame
        };
        // The see-through card at the plain mode only.
        let plain_mode = (mode, scale) == (AntiAlias::None, RenderScale::Off);
        for glass in [false, true]
            .into_iter()
            .take(if plain_mode { 2 } else { 1 })
        {
            let [plain, finished] = [None, Some(DARK)].map(|on| shot(on, -200.0, false, glass));
            let kept = shot(Some(DARK), -200.0, true, glass);
            let [own, dark, got] = [&plain, &finished, &kept].map(|f| pixel(f, middle));
            assert!(alike(got, own), "{what}, {glass}: {got:?} for {own:?}");
            assert!(!alike(dark, own), "{what}: the finish changes it");
            let [dark, got] = [&finished, &kept].map(|f| pixel(f, [4, 48]));
            assert_eq!(got, dark, "{what}: beside it");
        }
        let [finished, kept] = [false, true].map(|keeps| shot(Some(DARK), 200.0, keeps, false));
        let [dark, got] = [&finished, &kept].map(|f| pixel(f, middle));
        assert_eq!(got, dark, "{what}: the box before it");
    }
}

/// **A ring under what is selected keeps its colour in a finished frame**,
/// and the ground beside it is finished. Once nothing is selected the frame is
/// as if nothing had been.
///
/// Fails with: the rings not drawn again, the rectangle round them empty, the
/// last frame's rings kept.
#[test]
fn a_ring_keeps_its_colour() {
    use crate::select_ring::{RingImage, SelectArt, SelectionRing};
    let Some(device) = crate::gpu_tests::device_or_skip("a ring over the finish") else {
        return;
    };
    for (mode, scale) in MODES {
        let what = format!("{mode:?} at {scale:?}");
        let shot = |finish, rings: bool| {
            let mut map = box_scene_at(&device, [128, 96], (mode, scale), finish, |_| ());
            // A steep slope before the box, seen from both sides.
            let [a, b, c, d] = [
                [-60.0, -240.0, 25.0],
                [60.0, -240.0, 25.0],
                [60.0, -160.0, -175.0],
                [-60.0, -160.0, -175.0],
            ];
            let slope = vec![a, b, c, a, c, d, a, c, b, a, d, c];
            assert!(map.set_ring_planes(vec![(1, slope)]) > 0);
            map.set_ring_image(RingImage::Pulse, 1, 1, &[255; 4])
                .expect("the image");
            let ring = SelectionRing {
                centre: [0.0, -200.0],
                radius: 25.0,
                facing: [1.0, 0.0],
                colour_argb: 0xFF20_D040,
                art: SelectArt::Static,
                plane: 1,
            };
            let all = [ring];
            map.set_selection_rings(if rings { &all } else { &[] }, 0.0);
            let shown = frame(&mut map);
            let held = map.world.kept_layer.is_some();
            assert_eq!(held, rings && finish.is_some(), "{what}");
            map.set_selection_rings(&[], 0.0);
            [shown, frame(&mut map)]
        };
        let [own, _] = shot(None, true);
        let [kept, after] = shot(Some(DARK), true);
        let [bare, _] = shot(Some(DARK), false);
        let [own, got] = [&own, &kept].map(|frame| pixel(frame, [64, 48]));
        assert!(alike(own, [0x20, 0xD0, 0x40]), "{what}: {own:?}, the ring");
        assert!(alike(got, own), "{what}: {got:?} for {own:?}");
        let [bare_beside, beside] = [&bare, &kept].map(|frame| pixel(frame, [44, 48]));
        assert_eq!(beside, bare_beside, "{what}: beside it");
        assert!(after == bare, "{what}: a ring that is gone");
    }
}
