//! Day and Night's disc against the game's, in the pass that draws both.

use std::sync::Arc;

use vulkano::image::view::ImageView;

use super::*;
use crate::antialias::{AntiAlias, MsaaLevel};
use crate::day_shot::noise;
use crate::day_water::DayWater;
use crate::texture::MipChain;
use crate::water::shore::{ShoreDraw, ShoreTexture, ShoreUpload, VERTEX_STRIDE};

/// An evening over a coast, all of it on.
const EVENING: DayWater = DayWater {
    drift: [0.127, 0.191, -0.254, 0.064],
    control: [0.76, 0.896, 0.46, 0.48],
    light: [0.0, -0.447, 0.894, 0.34],
    glint: [2.905, 2.254, 1.482, 0.0],
    incident: [0.681, 0.528, 0.347, 0.225],
    sky: [0.882, 0.743, 0.579, 0.34],
    cloud_colour: [0.0, 0.0, 1.0, 0.0],
    cloud_drift: [3.25, -1.5, 1.1, 0.245],
    cloud_frame: [0.8, -0.6, 0.72, 0.96],
    cloud_shape: [0.42, 4.0, 0.95, 0.0],
    steps: [[0.0, 0.0, 0.0, 1.0]; 2],
};

/// A sea with ripples, a pattern, a reflection and fog on it.
struct Sea {
    device: RenderDevice,
    target: OffscreenTarget,
    pass: WaterPass,
    mesh: crate::water::WaterMesh,
    frame: WaterFrame,
}

/// The square texture of `rgba`, `side` texels wide.
fn sheet(device: &RenderDevice, side: u32, rgba: &[u8]) -> Arc<ImageView> {
    crate::water::upload_texture(device, side, side, rgba, MipChain::Single).expect("a texture")
}

/// Checks of 4 texels, 128 a side: a mirrored scene in which a small bend
/// shows.
fn checks() -> Vec<u8> {
    let light = |at: u32| (at / 4 + at / 512).is_multiple_of(2);
    (0..128 * 128)
        .flat_map(|at| [if light(at) { 255 } else { 40 }; 4])
        .collect()
}

impl Sea {
    fn new(device: &RenderDevice) -> Self {
        let mut sea = Self::flat(device);
        let ripples = noise(5);
        let ripples = Some((16, 16, ripples.as_slice()));
        sea.pass.set_perturb(ripples).expect("the ripples");
        sea
    }

    /// Of a map without a ripple texture.
    fn flat(device: &RenderDevice) -> Self {
        let target = OffscreenTarget::with_depth(device, EXTENT).expect("a depth target");
        let disc = fixture_disc(0.0);
        let mut pass =
            WaterPass::new(device, target.subpass(), disc.desc()).expect("the water pass builds");
        pass.set_pattern(16, 16, &noise(3)).expect("a pattern");
        pass.set_reflection(Some(sheet(device, 128, &checks())))
            .expect("a reflection");
        pass.set_shading(test_shading(0.6, 0.8)).expect("a shading");
        pass.set_fog([-0.0003, 1.0, 0.0, 0.0], [0.2, 0.3, 0.4, 0.0])
            .expect("a haze");
        let mesh = pass
            .upload(disc.vertices(), disc.indices())
            .expect("upload the disc");
        let frame = WaterFrame {
            pattern_uv_scale: 4.0,
            perturb_uv_scale: 8.0,
            bump_env_scale: 1.0,
            time: 3.0,
            // Near enough for the rain's rings, and flat enough for the
            // mirrored scene.
            ..frame_for([0.0, -200.0, -80.0], [0.0; 3], 0.0)
        };
        Self {
            device: device.clone(),
            target,
            pass,
            mesh,
            frame,
        }
    }

    /// The disc with `terms`.
    fn draw(&mut self, terms: Option<DayWater>, sheet: Option<&Arc<ImageView>>) -> Vec<u8> {
        self.pass.set_day(terms, sheet).expect("the day's disc");
        let mut builder = self.target.begin_command_buffer().expect("commands");
        self.target.begin(&mut builder, CLEAR).expect("a pass");
        self.pass
            .draw(&mut builder, EXTENT, &self.mesh, &self.frame)
            .expect("the disc");
        self.target.finish(builder).expect("a picture")
    }

    /// A still ribbon of the map's, wherever it lies.
    fn add_ribbon(&mut self) {
        let texture = ShoreTexture {
            width: 1,
            height: 1,
            rgba: &WHITE_TEXEL,
            blocks: None,
        };
        let upload = ShoreUpload {
            vertices: &[0; 3 * VERTEX_STRIDE as usize],
            indices: &[0, 1, 2],
            draws: &[ShoreDraw {
                first_index: 0,
                index_count: 3,
                vertex_offset: 0,
                texture: 0,
                period: 0.0,
            }],
            textures: &[texture],
            tint: [1.0; 3],
            ambient: [0.0; 3],
        };
        self.pass.set_shore(Some(&upload)).expect("a ribbon");
    }
}

/// The most two pictures differ anywhere.
fn apart(a: &[u8], b: &[u8]) -> u8 {
    let pairs = a.iter().zip(b);
    pairs.fold(0, |most, (a, b)| most.max(a.abs_diff(*b)))
}

/// At strength 0 the second shader is the game's water but for its rounding,
/// with its fog, its rain and its alpha; and off, the game's disc is back.
///
/// Fails when `reflect_shift` leaves out the rain.
#[test]
fn strength_zero_is_the_clients_water() {
    let Some(device) = device_or_skip("the day's water at strength 0") else {
        return;
    };
    let mut sea = Sea::new(&device);
    sea.pass.set_rain(0.0).expect("dry");
    let dry = sea.draw(None, None);
    sea.pass.set_rain(0.7).expect("rain");
    let client = sea.draw(None, None);
    assert!(apart(&client, &dry) > 8, "no rain to see");
    let [_, ripples, sparkle, tint] = EVENING.control;
    let none = DayWater {
        control: [0.0, ripples, sparkle, tint],
        ..EVENING
    };
    let off = apart(&sea.draw(Some(none), None), &client);
    assert!(off <= 1, "strength 0: {off} apart");
    let evening = apart(&sea.draw(Some(EVENING), None), &client);
    assert!(evening > 8, "an evening: {evening} apart");
    assert!(sea.pass.day.is_some());
    assert!(sea.draw(None, None) == client, "off again");
    assert!(sea.pass.day.is_none());
}

/// Pixels of the picture below: every 32nd across, every 24th down from the
/// 80th.
#[rustfmt::skip]
const AFAR: [[u32; 8]; 6] = [
    [0x804a_96cb, 0x854d_9cca, 0x8044_97ca, 0x8b4b_a1c9, 0x8c49_a1c8, 0x8b46_a0c8, 0x8947_9fc8, 0x7c3f_92c9],
    [0x9f0d_a6c0, 0x6255_a1ca, 0x9025_95bf, 0x9228_95c0, 0xa42a_a9bf, 0x8643_9cc4, 0x9929_a7c0, 0x990f_9fbf],
    [0xaf1c_b9c2, 0x8344_9dc0, 0xa433_a1bf, 0x9135_aac0, 0xb34a_ccbf, 0xab29_b2c0, 0xa433_a6bf, 0xab1f_a9c1],
    [0xbf0a_c1c9, 0xae17_b5c3, 0xa02c_a4c0, 0xc10b_c2cb, 0xa024_aabf, 0xad1e_b9c3, 0xb50b_b9c7, 0xb20c_b7c6],
    [0xcb09_cbd1, 0x921f_9dc0, 0x883a_bec0, 0x8733_b1c0, 0xae19_b0c1, 0xc30c_c7cc, 0xce05_d0d5, 0xb20f_b8c7],
    [0xcc0a_d0d1, 0xb618_b7c4, 0xa916_b8c2, 0xa81d_adc1, 0xb119_b3c3, 0xa015_9ebf, 0xa920_b9c2, 0xdf02_e0e2],
];

/// What `water.frag` hands to the day's two functions: a low look over a wide
/// sea, a white sky with dark clouds in it, and a foot in warm water in the
/// middle, half as far as the ripples go. The pixels are Eden's own; the
/// functions themselves are held to the source's pixels in `day_water::tests`.
///
/// Fails when any one argument of the two calls changes.
#[test]
fn the_day_gets_the_discs_own_numbers() {
    let Some(device) = device_or_skip("the day's water from afar") else {
        return;
    };
    let mut sea = Sea::new(&device);
    let placement = PlanePlacement::game_water(0.0).expect("a finite plane z");
    let wide = build_water_disc(20_000.0, &placement).expect("a positive radius");
    let mesh = sea.pass.upload(wide.vertices(), wide.indices());
    sea.mesh = mesh.expect("upload the disc");
    let eye = [0.0, -2000.0, -650.0];
    sea.frame = WaterFrame {
        view_proj: frame_for(eye, [0.0; 3], 0.0).view_proj,
        camera: eye,
        ..sea.frame
    };
    let haze = [-0.000_05, 1.0, 0.0, 0.0];
    sea.pass
        .set_fog(haze, [0.2, 0.3, 0.4, 0.0])
        .expect("a haze");
    let [red, green, blue, _] = EVENING.glint;
    let evening = DayWater {
        light: [0.0, 0.951, 0.309, 0.34],
        glint: [red, green, blue, 1.0],
        sky: [1.0; 4],
        cloud_colour: [0.0; 4],
        steps: [[27.0, 0.0, 5.0, 0.3], [-300.0, 200.0, -8.0, 0.6]],
        ..EVENING
    };
    let clouds = sheet(&device, 16, &noise(13));
    let picture = sea.draw(Some(evening), Some(&clouds));
    let got: Vec<[u8; 4]> = (0..6)
        .flat_map(|y| (0..8).map(move |x| (32 * x, 80 + 24 * y)))
        .map(|(x, y)| texel(&picture, x, y))
        .collect();
    let want: Vec<u8> = AFAR
        .as_flattened()
        .iter()
        .flat_map(|v| v.to_be_bytes())
        .collect();
    let off = apart(got.as_flattened(), &want);
    assert!(off <= 2, "{off} off\n{got:02x?}");
}

/// Ripples of the zone before do not stay in the water.
///
/// Fails when `set_perturb(None)` keeps the old texture.
#[test]
fn a_zone_without_ripples_has_none() {
    let Some(device) = device_or_skip("the water after another zone's") else {
        return;
    };
    let flat = Sea::flat(&device).draw(Some(EVENING), None);
    let mut sea = Sea::new(&device);
    assert!(sea.draw(Some(EVENING), None) != flat, "no ripples to see");
    sea.pass.set_perturb(None).expect("the next zone");
    assert!(sea.draw(Some(EVENING), None) == flat);
}

/// Where the game's water is lost in the fog, so is the day's.
///
/// Fails when the day's colour is put after the fog.
#[test]
fn the_fog_covers_the_days_water() {
    let Some(device) = device_or_skip("the day's water in the fog") else {
        return;
    };
    let mut sea = Sea::new(&device);
    sea.pass
        .set_fog([0.0; 4], [0.2, 0.3, 0.4, 0.0])
        .expect("a haze");
    let client = sea.draw(None, None);
    assert!(sea.draw(Some(EVENING), None) == client);
}

/// Fails without `DayDisc::set`'s test of the sheet, or with the old set kept.
#[test]
fn without_their_sheet_there_are_no_clouds() {
    let Some(device) = device_or_skip("the clouds in the water") else {
        return;
    };
    let mut sea = Sea::new(&device);
    // Every texel is over the cutoff, or under it.
    let [full, empty] = [255, 0].map(|v| sheet(&sea.device, 16, &[v; 16 * 16 * 4]));
    let [cutoff, slope, _, foam] = EVENING.cloud_shape;
    let clear = DayWater {
        // Below 0: the black texel would be a cloud.
        cloud_shape: [cutoff - 1.0, slope, 0.0, foam],
        ..EVENING
    };
    let cloudy = DayWater {
        cloud_shape: [cutoff - 1.0, slope, 0.95, foam],
        ..EVENING
    };
    let bare = sea.draw(Some(clear), None);
    assert!(sea.draw(Some(cloudy), None) == bare, "no sheet yet");
    assert!(sea.draw(Some(EVENING), Some(&full)) != bare, "clouds");
    assert!(sea.draw(Some(EVENING), Some(&empty)) == bare, "a clear sky");
}

/// The map's ribbons are its foam; a map without them gets the disc's.
///
/// Fails when the factor is always 1, or always 0.
#[test]
fn the_shores_foam_is_drawn_once() {
    let Some(device) = device_or_skip("the foam in the water") else {
        return;
    };
    let mut sea = Sea::new(&device);
    let disc = sea.draw(Some(EVENING), None);
    sea.add_ribbon();
    let ribbons = sea.draw(Some(EVENING), None);
    let brighter = |a: &[u8], b: &[u8]| a.iter().zip(b).filter(|(a, b)| a > b).count();
    assert!(brighter(&disc, &ribbons) > 1000, "the disc's own foam");
    assert_eq!(brighter(&ribbons, &disc), 0, "foam only adds");
}

/// A level ground `under` the sea; `None` on a device that cannot blend two
/// outputs.
fn ground(device: &RenderDevice, under: f32) -> Option<Arc<crate::terrain::pool::Grid>> {
    let able = device.device().enabled_features().dual_src_blend;
    let grid = crate::terrain::pool::Grid {
        columns: 2,
        rows: 2,
        origin: [0.0; 2],
        heights: vec![under; 4],
    };
    able.then(|| Arc::new(grid))
}

/// The disc that knows its depth covers more of what is behind it the deeper
/// it is, the game's and the day's alike, at any sample count; and without a
/// ground the disc is the one there was.
///
/// Fails when the ground's set is left out of the day's disc (a validation
/// error), or `DepthDisc` is kept for another ground or past `set_depth(None)`.
#[test]
fn the_water_covers_by_its_depth() {
    let Some(device) = device_or_skip("the water over a ground") else {
        return;
    };
    let (Some(shallow), Some(deep)) = (ground(&device, 1.0), ground(&device, 400.0)) else {
        return;
    };
    let mut sea = Sea::new(&device);
    let clear = {
        let builder = sea.target.begin_command_buffer().expect("commands");
        let mut builder = builder;
        sea.target.begin(&mut builder, CLEAR).expect("a pass");
        sea.target.finish(builder).expect("a picture")
    };
    let off = |a: &[u8]| -> u64 {
        let pairs = a.iter().zip(&clear);
        pairs.map(|(a, b)| u64::from(a.abs_diff(*b))).sum()
    };
    for samples in [None, Some(AntiAlias::Msaa(MsaaLevel::X4))] {
        if let Some(four) = samples {
            sea.target = OffscreenTarget::with_depth_aa(&device, EXTENT, four).expect("samples");
            let subpass = sea.target.subpass().clone();
            sea.pass.set_subpass(&subpass).expect("the discs rebuild");
        }
        for terms in [None, Some(EVENING)] {
            sea.pass.set_depth(None).expect("no ground");
            let plain = sea.draw(terms, None);
            sea.pass.set_depth(Some(&shallow)).expect("a shore");
            let shore = sea.draw(terms, None);
            sea.pass.set_depth(Some(&deep)).expect("a deep");
            let open = sea.draw(terms, None);
            assert!(off(&shore) * 2 < off(&open), "the bed shows at the shore");
            sea.pass.set_depth(None).expect("no ground");
            assert_eq!(sea.draw(terms, None), plain, "off is as it was");
        }
    }
}

/// The day's foam lies on the water: as strong at a shore that fades as on the
/// disc without its depth.
///
/// Fails when the foam is left in the colour that the shore fades.
#[test]
fn the_days_foam_does_not_fade_at_the_shore() {
    let Some(device) = device_or_skip("the foam at a soft shore") else {
        return;
    };
    let Some(shallow) = ground(&device, 0.5) else {
        return;
    };
    let mut sea = Sea::new(&device);
    sea.pass.set_day(Some(EVENING), None).expect("the day");
    let plain = sea.draw(Some(EVENING), None);
    sea.pass.set_depth(Some(&shallow)).expect("a shore");
    let soft = sea.draw(Some(EVENING), None);
    // The map's ribbons take the disc's foam away.
    sea.add_ribbon();
    let soft_bare = sea.draw(Some(EVENING), None);
    sea.pass.set_depth(None).expect("no ground");
    let plain_bare = sea.draw(Some(EVENING), None);
    let (mut seen, mut apart) = (0_u32, 0_u8);
    for at in 0..plain.len() {
        if plain[at] == 255 || soft[at] == 255 {
            continue;
        }
        let foam = plain[at].saturating_sub(plain_bare[at]);
        seen += u32::from(foam > 4);
        apart = apart.max(foam.abs_diff(soft[at].saturating_sub(soft_bare[at])));
    }
    assert!(seen > 500, "foam in the picture: {seen}");
    assert!(apart <= 2, "as strong as without the depth: {apart}");
}

/// Fails (a validation error) when `WaterPass::set_subpass` leaves out the
/// day's disc.
#[test]
fn the_days_disc_follows_the_sample_count() {
    let Some(device) = device_or_skip("the day's water with four samples") else {
        return;
    };
    let mut sea = Sea::new(&device);
    sea.pass.set_day(Some(EVENING), None).expect("one sample");
    let four = AntiAlias::Msaa(MsaaLevel::X4);
    sea.target = OffscreenTarget::with_depth_aa(&device, EXTENT, four).expect("four samples");
    let subpass = sea.target.subpass().clone();
    sea.pass.set_subpass(&subpass).expect("the disc rebuilds");
    let evening = sea.draw(Some(EVENING), None);
    assert!(sea.draw(None, None) != evening);
}
