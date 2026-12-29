//! A part that is see-through as a whole (a ghost, a light beam: source alpha
//! over, depth written) is one smooth layer over what is behind it, the same at
//! every anti-aliasing level, with the order-independent transparency (OIT) pair
//! and without it. Leaves keep alpha-to-coverage: they overlap by the thousand
//! and must not depend on which of them draws first.
//!
//! An opaque green wall and, before it, unlit quads of one alpha each. Inside
//! the quads every pixel must be the same, and the one the blend equation gives
//! when the layers draw in order. Needs a GPU device.

#![allow(
    clippy::expect_used,
    clippy::indexing_slicing,
    clippy::cast_possible_truncation,
    clippy::cast_sign_loss,
    clippy::arithmetic_side_effects,
    clippy::integer_division
)]

use std::num::NonZeroU16;
use std::sync::{Mutex, PoisonError};

use eden_assets::model::MeshDesc;
use eden_render::antialias::{AntiAlias, samples_for};
use eden_render::{
    AlphaTest, Blend, BlendFactor, DepthFunc, DepthRule, DrawBand, LaterPass, MAX_TSS_STAGES,
    PartAppearance, PartGeometry, ReflectClass, SceneCamera, ScenePose, SoftAlpha, StageDesc,
    StageMaterial, StageProgram, StageTexCoord, Subject, Transform, TssArg, TssChannel, TssOp,
    WorldFrame, offscreen_map::OffscreenMap, switches,
};

use crate::common;

const EXTENT: [u32; 2] = [64, 64];
const UP: [f32; 3] = [0.0, 0.0, -1.0];
const FOV_Y: f32 = std::f32::consts::FRAC_PI_6;
/// The eye, level with the middle of the quads.
const EYE: [f32; 3] = [0.0, -1000.0, 0.0];
const OVER: Blend = Blend {
    src: BlendFactor::SrcAlpha,
    dst: BlendFactor::InvSrcAlpha,
};
/// `EDEN_ANTIALIAS`' rows: none, FXAA, MSAA 2x, 4x and 8x.
const MODES: [&str; 5] = ["0", "1", "2", "4", "5"];

/// The switches are the process's: one frame at a time.
static SWITCHES: Mutex<()> = Mutex::new(());

/// Quads of side `2 * half` in the x / z plane, one per `y`, in index order,
/// facing an eye on `-y`.
fn quads(half: f32, ys: &[f32]) -> (MeshDesc, Vec<u8>, Vec<u8>) {
    let (mut vertices, mut indices) = (Vec::new(), Vec::new());
    for (first, &y) in (0_u16..).step_by(4).zip(ys) {
        for (x, z, u, v) in [
            (-half, half, 0.0_f32, 1.0_f32),
            (half, half, 1.0, 1.0),
            (-half, -half, 0.0, 0.0),
            (half, -half, 1.0, 0.0),
        ] {
            for value in [x, y, z, u, v] {
                vertices.extend_from_slice(&value.to_le_bytes());
            }
        }
        for index in [0, 1, 2, 2, 1, 3] {
            indices.extend_from_slice(&(first + index).to_le_bytes());
        }
    }
    let desc = MeshDesc {
        texcoord0_offset: NonZeroU16::new(12),
        ..MeshDesc::bare(
            4 * ys.len() as u32,
            NonZeroU16::new(20).expect("20 is not zero"),
            6 * ys.len() as u32,
        )
    };
    (desc, vertices, indices)
}

/// One part: its quads, its texel, what its half alpha is (`None`: unblended),
/// its band, its model opacity, and whether it is an agent's.
#[derive(Clone, Copy)]
#[allow(
    clippy::struct_excessive_bools,
    reason = "a test card's independent switches"
)]
struct Card<'a> {
    half: f32,
    ys: &'a [f32],
    texel: [u8; 4],
    soft: Option<SoftAlpha>,
    band: u8,
    opacity: f32,
    agent: bool,
    /// Whether it writes its depth.
    writes: bool,
    /// A second pass of this texel, blended over the first where its depth is.
    glow: Option<[u8; 4]>,
    /// Drawn as two instances, one beside the middle and then this one.
    instanced: bool,
    /// Instanced, with one more instance far behind the wall.
    far: bool,
}

/// The wall behind everything.
const WALL: Card<'_> = Card {
    half: 200.0,
    ys: &[100.0],
    texel: [0, 255, 0, 255],
    soft: None,
    band: 2,
    opacity: 1.0,
    agent: false,
    writes: true,
    glow: None,
    instanced: false,
    far: false,
};
/// A red figure that is see-through as a whole.
const GHOST: Card<'_> = Card {
    half: 150.0,
    ys: &[0.0],
    texel: [255, 0, 0, 153],
    soft: Some(SoftAlpha::Whole),
    band: 11,
    ..WALL
};
/// A blue rim: under half alpha, so all of it is the pair's.
const RIM: Card<'_> = Card {
    texel: [0, 0, 255, 100],
    soft: Some(SoftAlpha::Rim),
    ..GHOST
};

/// `texel` blended over `under`.
fn over(under: [u8; 3], texel: [u8; 4]) -> [u8; 3] {
    let alpha = f32::from(texel[3]) / 255.0;
    std::array::from_fn(|c| {
        f32::from(texel[c])
            .mul_add(alpha, f32::from(under[c]) * (1.0 - alpha))
            .round() as u8
    })
}

/// The wall's colour under `texels`, the farthest first.
fn layers(texels: &[[u8; 4]]) -> [u8; 3] {
    texels
        .iter()
        .fold([0, 255, 0], |under, &texel| over(under, texel))
}

/// A pass that writes `texel` over pass 0 where the depth is pass 0's.
fn glow_pass(texel: eden_render::AtlasId) -> LaterPass {
    let colour = TssChannel::new(TssOp::SelectArg1, TssArg::Texture, TssArg::Current);
    let program = StageProgram::new(&[StageDesc {
        colour,
        alpha: colour,
        texture: Some(0),
        tex_coord: StageTexCoord::Uv(0),
    }])
    .expect("a one-stage program");
    let mut textures = [None; MAX_TSS_STAGES];
    textures[0] = Some(texel);
    LaterPass {
        stages: StageMaterial {
            program,
            textures,
            tfactor: StageMaterial::WHITE,
            uv_transforms: StageMaterial::NO_UV_TRANSFORMS,
        },
        blend: Some(OVER),
        alpha_test: None,
        depth_func: DepthFunc::Equal,
        biased: false,
    }
}

/// The middle 24 x 24 pixels of a frame of each of `cases` in turn, on one map
/// under `EDEN_ANTIALIAS=mode` and the pair `oit`; `None` after a skip.
fn middles(mode: &'static str, oit: bool, cases: &[&[Card<'_>]]) -> Option<Vec<Vec<[u8; 3]>>> {
    common::take_turn();
    let _serial = SWITCHES.lock().unwrap_or_else(PoisonError::into_inner);
    let mut map = map_in(mode, oit)?;
    let picture = |cards: &&[Card<'_>]| middle(&mut map, cards, EYE);
    Some(cases.iter().map(picture).collect())
}

/// An empty map under `EDEN_ANTIALIAS=mode` and the pair `oit`; the caller
/// holds [`SWITCHES`].
fn map_in(mode: &'static str, oit: bool) -> Option<OffscreenMap> {
    switches::set("EDEN_ANTIALIAS", mode);
    switches::set("EDEN_OIT", if oit { "1" } else { "0" });
    common::map_or_skip(
        "see-through parts under MSAA",
        EXTENT,
        SceneCamera {
            up: UP,
            axis: [0.0, -1.0, 0.0],
            fov_y_radians: FOV_Y,
        },
        &eden_render::light::rig_uniform(),
    )
}

/// The MSAA rows of [`MODES`] that the device draws at their own sample count.
/// A count it lacks is drawn at a lower one, 2x then without any MSAA.
///
/// # Panics
///
/// If the device has none of them: MSAA would then be untested.
fn msaa_modes() -> Option<Vec<&'static str>> {
    let device = common::device_or_skip("the MSAA levels")?;
    let (offered, lacking): (Vec<_>, Vec<_>) = ["2", "4", "5"].into_iter().partition(|mode| {
        let mode = AntiAlias::from_client_row(mode.parse().expect("a row"));
        samples_for(&device, mode) == mode.sample_count()
    });
    if !lacking.is_empty() {
        println!("not tested, the device lacks them: anti-aliasing rows {lacking:?}");
    }
    assert!(!offered.is_empty(), "the device has no MSAA level");
    Some(offered)
}

/// The middle 24 x 24 pixels of one frame of `cards` before [`WALL`], from
/// `eye`.
fn middle(map: &mut OffscreenMap, cards: &[Card<'_>], eye: [f32; 3]) -> Vec<[u8; 3]> {
    let scene = map.scene();
    scene.clear_subject(Subject::Props);
    for card in std::iter::once(&WALL).chain(cards) {
        let atlas = scene
            .upload_atlas(1, 1, &card.texel)
            .expect("the texel uploads");
        // An instanced part's geometry is not at the origin of its places.
        let shift = if card.instanced { 60.0 } else { 0.0 };
        let ys: Vec<f32> = card.ys.iter().map(|y| y + shift).collect();
        let (desc, vertices, indices) = quads(card.half, &ys);
        let (near, far) = ys
            .iter()
            .fold((f32::MAX, f32::MIN), |(n, f), &y| (n.min(y), f.max(y)));
        let (min, max) = ([-card.half, near, -card.half], [card.half, far, card.half]);
        let moved = |by: [f32; 3]| {
            let at = |p: [f32; 3]| std::array::from_fn(|c| p[c] + by[c]);
            let row =
                |c: usize| std::array::from_fn(|k| [f32::from(k == c), by[c]][usize::from(k == 3)]);
            (
                Transform::from_rows([row(0), row(1), row(2)]),
                at(min),
                at(max),
            )
        };
        // An instanced part's own place is behind the eye.
        let own = moved([0.0, if card.instanced { -1.0e5 } else { 0.0 }, 0.0]);
        let id = scene
            .load(
                Subject::Props,
                PartGeometry {
                    desc,
                    vertices: &vertices,
                    indices: &indices,
                    min: own.1,
                    max: own.2,
                },
                own.0,
                PartAppearance {
                    base_colour: [1.0, 1.0, 1.0],
                    atlas: Some(atlas),
                    blend: card.soft.map(|_| OVER),
                    alpha_test: card.soft.map(|_| AlphaTest {
                        greater_equal: true,
                        reference: 1.0 / 255.0,
                    }),
                },
            )
            .expect("the quads upload");
        assert!(scene.set_draw_state(
            id,
            DepthRule {
                write: card.writes,
                ..DepthRule::OPAQUE
            },
            DrawBand::new(card.band).expect("a band"),
        ));
        assert!(scene.set_soft_alpha(id, card.soft.unwrap_or_default()));
        for x in [250.0, 0.0].into_iter().filter(|_| card.instanced) {
            let (transform, min, max) = moved([x, -shift, 0.0]);
            assert!(scene.add_instance(id, transform, min, max));
        }
        if card.far {
            let (transform, min, max) = moved([0.0, 2000.0, 0.0]);
            assert!(scene.add_instance(id, transform, min, max));
        }
        if card.agent {
            assert!(scene.set_reflect_class(id, ReflectClass::Agents));
        }
        if card.opacity < 1.0 {
            assert!(scene.set_opacity(id, card.opacity));
        }
        if let Some(texel) = card.glow {
            let atlas = scene.upload_atlas(1, 1, &texel).expect("the glow uploads");
            assert!(scene.set_later_passes(id, vec![glow_pass(atlas)]));
        }
    }
    scene.set_pose(Some(ScenePose {
        eye,
        target: [0.0, 0.0, 0.0],
    }));
    let pixels = map.render([0.0, 0.0, 0.0, 1.0]).expect("render the frame");
    let side = EXTENT[0] as usize;
    (20..44)
        .flat_map(|y| (20..44).map(move |x| (y * side + x) * 4))
        .map(|at| [pixels[at], pixels[at + 1], pixels[at + 2]])
        .collect()
}

/// The least and the greatest of each channel.
fn range(pixels: &[[u8; 3]]) -> [[u8; 3]; 2] {
    pixels.iter().fold([[255; 3], [0; 3]], |[lo, hi], p| {
        [
            std::array::from_fn(|c| lo[c].min(p[c])),
            std::array::from_fn(|c| hi[c].max(p[c])),
        ]
    })
}

/// A picture: its name, its cards and the colour it must have all over.
type Case<'a> = (String, Vec<Card<'a>>, [u8; 3]);

/// Asserts that each of `cases` is its colour all over, within 4, in every
/// anti-aliasing mode with and without the pair. Under MSAA without the pair a
/// leaf that does not fade is dots, and left out.
fn assert_pictures(cases: &[Case<'_>]) {
    let mut wrong = Vec::new();
    for mode in MODES {
        for oit in [false, true] {
            let dots = !oit && !["0", "1"].contains(&mode);
            let drawn: Vec<&Case<'_>> = cases
                .iter()
                .filter(|(_, cards, _)| {
                    let leaf =
                        |card: &Card<'_>| card.soft == Some(SoftAlpha::Leaf) && card.opacity >= 1.0;
                    !dots || !cards.iter().any(leaf)
                })
                .collect();
            let cards: Vec<&[Card<'_>]> = drawn.iter().map(|case| case.1.as_slice()).collect();
            let Some(pictures) = middles(mode, oit, &cards) else {
                return;
            };
            for ((name, _, want), picture) in drawn.into_iter().zip(&pictures) {
                let [lo, hi] = range(picture);
                if (0..3).any(|c| lo[c].abs_diff(want[c]) > 4 || hi[c].abs_diff(want[c]) > 4) {
                    wrong.push(format!(
                        "{name}: aa {mode} oit {oit}: {lo:?}..{hi:?} not {want:?}"
                    ));
                }
            }
        }
    }
    assert!(wrong.is_empty(), "{wrong:#?}");
}

/// **An evenly see-through part has no dots**, a ghost's or a rim's, below and
/// above the OIT split's 0.5, and the blend equation's colour; so does an
/// opaque part or a leaf that fades.
///
/// Fails on alpha-to-coverage for every depth-writing blended part (dots at 2x,
/// 4x and 8x).
#[test]
fn an_evenly_see_through_part_is_smooth_in_every_mode() {
    let mut cases = Vec::new();
    for alpha in [77, 153, 230] {
        let texel = [255, 0, 0, alpha];
        for soft in [SoftAlpha::Whole, SoftAlpha::Rim] {
            let card = Card {
                texel,
                soft: Some(soft),
                ..GHOST
            };
            cases.push((format!("{soft:?} at {alpha}"), vec![card], layers(&[texel])));
        }
        let fading = Card {
            texel: [255, 0, 0, 255],
            soft: None,
            opacity: f32::from(alpha) / 255.0,
            ..GHOST
        };
        for (agent, soft) in [(false, None), (true, None), (false, Some(SoftAlpha::Leaf))] {
            cases.push((
                format!("fading to {alpha}, agent {agent}, {soft:?}"),
                vec![Card {
                    soft,
                    agent,
                    ..fading
                }],
                layers(&[texel]),
            ));
        }
    }
    assert_pictures(&cases);
}

/// **A figure seen through itself shows its nearer layer alone**, as its depth
/// write leaves it (the near quad comes first in the index order), with the pair
/// as without it; a figure or a prop that fades too.
///
/// Fails on the part split into the pair, which draws both layers (more red
/// than one).
#[test]
fn a_figure_seen_through_itself_is_one_layer_in_every_mode() {
    let mut cases = Vec::new();
    for alpha in [77, 153] {
        let texel = [255, 0, 0, alpha];
        let ghost = Card {
            ys: &[0.0, 20.0],
            texel,
            ..GHOST
        };
        cases.push((format!("ghost at {alpha}"), vec![ghost], layers(&[texel])));
        let fading = Card {
            texel: [255, 0, 0, 255],
            soft: None,
            opacity: f32::from(alpha) / 255.0,
            ..ghost
        };
        for agent in [false, true] {
            cases.push((
                format!("fading to {alpha}, agent {agent}"),
                vec![Card { agent, ..fading }],
                layers(&[texel]),
            ));
        }
    }
    assert_pictures(&cases);
}

/// **What the pair draws keeps its place around a see-through figure**: a rim
/// behind it shows through it, one in front lies over it, and one of an
/// earlier band in front (a blade of grass, which writes its depth before the
/// figure draws) hides it. It shows through a wall that fades before the
/// camera, as does the rim behind both. A glow pass on the figure lies on all
/// of it.
///
/// Fails on the figure in the scene pass (it hides the rim behind); the faded
/// wall there (its depth hides the figure and the rim); no rim depth before it
/// (it covers the grass in front); no draw that follows it (it covers the rim
/// in front); its glow by an `EQUAL` test against a depth its first pass has
/// not written.
#[test]
fn a_see_through_figure_keeps_its_place_among_the_rims() {
    let behind = |card: Card<'static>| Card {
        ys: &[50.0],
        ..card
    };
    let before = |card: Card<'static>| Card {
        ys: &[-50.0],
        ..card
    };
    let grass = Card { band: 10, ..RIM };
    let leaf = Card {
        soft: Some(SoftAlpha::Leaf),
        ..grass
    };
    let (red, blue) = (GHOST.texel, RIM.texel);
    let faded = Card {
        texel: [255, 0, 0, 255],
        soft: None,
        opacity: 0.6,
        agent: true,
        ..GHOST
    };
    let mut cases = Vec::new();
    for (name, figure) in [("ghost", GHOST), ("fading agent", faded)] {
        for (rim, card, hides) in [
            ("a rim", RIM, false),
            ("grass", grass, true),
            ("a leaf", leaf, true),
        ] {
            cases.push((
                format!("{name} before {rim}"),
                vec![figure, behind(card)],
                layers(&[blue, red]),
            ));
            let want = if hides {
                layers(&[blue])
            } else {
                layers(&[red, blue])
            };
            cases.push((
                format!("{name} behind {rim}"),
                vec![figure, before(card)],
                want,
            ));
        }
        // What the camera fades between it and the player, at 0.2.
        let wall = Card {
            texel: [255; 4],
            soft: None,
            opacity: 0.2,
            ..GHOST
        };
        cases.push((
            format!("{name} behind a faded wall"),
            vec![behind(RIM), figure, before(wall)],
            layers(&[blue, red, [255, 255, 255, 51]]),
        ));
    }
    let glow = [0, 0, 255, 128];
    cases.push((
        "a glow".to_owned(),
        vec![Card {
            glow: Some(glow),
            ..GHOST
        }],
        layers(&[red, glow]),
    ));
    assert_pictures(&cases);
}

/// **A haze that writes no depth dims what is behind it and no more**: a rim, a
/// blade of grass and a leaf keep their colour under a faint black layer close
/// to the eye, and lie over one that is behind them. Layers, a glass and a
/// figure draw by band, then the farthest first.
///
/// Fails on the haze in the pair, which weighs it by its nearness: what is
/// behind it turns black. No rim depth before it: it covers the grass in front.
#[test]
fn a_haze_dims_the_rims_behind_it_and_no_more() {
    const NEAR: &[f32] = &[-900.0];
    let haze = Card {
        half: 40.0,
        ys: NEAR,
        texel: [0, 0, 0, 26],
        soft: Some(SoftAlpha::Rim),
        writes: false,
        ..GHOST
    };
    let red = Card {
        ys: &[-20.0],
        texel: [255, 0, 0, 153],
        half: 150.0,
        ..haze
    };
    let grass = Card { band: 10, ..RIM };
    let leaf = Card {
        soft: Some(SoftAlpha::Leaf),
        ..grass
    };
    let blue = RIM.texel;
    let mut cases = vec![(
        "two layers".to_owned(),
        vec![haze, red],
        layers(&[red.texel, haze.texel]),
    )];
    for (name, card, hides) in [
        ("rim", RIM, false),
        ("grass", grass, true),
        ("leaf", leaf, true),
    ] {
        cases.push((
            format!("a haze before a {name}"),
            vec![card, haze],
            layers(&[blue, haze.texel]),
        ));
        let behind = Card { ys: &[50.0], ..red };
        let want = if hides {
            layers(&[blue])
        } else {
            layers(&[red.texel, blue])
        };
        cases.push((format!("a layer behind a {name}"), vec![card, behind], want));
    }
    // What is see-through itself, before a layer and behind it, whichever loads
    // first; a band goes over an earlier one however far it is.
    let far = Card { ys: &[50.0], ..red };
    let pane = Card {
        ys: &[-50.0],
        texel: [255, 255, 255, 102],
        ..haze
    };
    let pane = Card {
        half: 150.0,
        ..pane
    };
    let early = Card { band: 10, ..pane };
    let ghost = Card {
        texel: [0, 0, 255, 153],
        ..GHOST
    };
    for (name, cards, want) in [
        ("a layer behind a figure", [ghost, far], [far, ghost]),
        ("a haze before a figure", [haze, ghost], [ghost, haze]),
        ("a layer behind a glass", [pane, far], [far, pane]),
        (
            "a layer behind a glass of band 10",
            [far, early],
            [early, far],
        ),
    ] {
        let want = layers(&want.map(|card| card.texel));
        let [one, other] = cards;
        cases.push((name.to_owned(), vec![one, other], want));
        cases.push((format!("{name}, turned"), vec![other, one], want));
    }
    assert_pictures(&cases);
}

/// **Instanced grass with its depth ahead of a layer writes each blade's draw
/// record once a half**, the rim's depth reading the rim's, and hides the layer
/// behind it like grass drawn one by one.
///
/// Fails on the depth pass writing records of its own (8 instead of 6), or
/// reading another draw's (it is not where the grass is, and the layer covers
/// it).
#[test]
fn the_depth_of_instanced_grass_reads_the_records_of_its_rims() {
    let grass = Card {
        band: 10,
        instanced: true,
        ..RIM
    };
    let behind = Card {
        ys: &[50.0],
        texel: [255, 0, 0, 153],
        writes: false,
        ..RIM
    };
    common::take_turn();
    let _serial = SWITCHES.lock().unwrap_or_else(PoisonError::into_inner);
    let Some(mut map) = map_in("4", true) else {
        return;
    };
    let picture = middle(&mut map, &[grass, behind], [0.0, -1000.0, 0.0]);
    let [lo, hi] = range(&picture);
    let want = layers(&[grass.texel]);
    assert!(
        (0..3).all(|c| lo[c].abs_diff(want[c]) <= 4 && hi[c].abs_diff(want[c]) <= 4),
        "{lo:?}..{hi:?} not {want:?}"
    );
    // The wall, the layer, and two blades in two halves.
    assert_eq!(map.scene().last_record_stats().instances, 6);
}

/// **Two tufts keep their order whatever else is in view**: without the pair
/// the farther one shows through the nearer one, whichever loads first, and a
/// plant of either kind far away, hidden behind the wall, changes nothing.
///
/// Fails on a kind drawn whole at its farthest plant: the far plant brings the
/// near tuft down first, and its depth hides the tuft behind it.
#[test]
fn a_far_plant_does_not_hide_the_tuft_behind_a_near_one() {
    // Narrow enough that the instance beside the middle stays out of it.
    let near = Card {
        half: 140.0,
        band: 10,
        instanced: true,
        ..RIM
    };
    let behind = Card {
        ys: &[50.0],
        texel: [255, 0, 0, 100],
        ..near
    };
    let want = layers(&[behind.texel, near.texel]);
    let mut wrong = Vec::new();
    for mode in ["0", "1"] {
        for far in [[false, false], [true, false], [false, true], [true, true]] {
            let near = Card {
                far: far[0],
                ..near
            };
            let behind = Card {
                far: far[1],
                ..behind
            };
            let Some(pictures) = middles(mode, false, &[&[near, behind], &[behind, near]]) else {
                return;
            };
            for (turned, picture) in pictures.iter().enumerate() {
                let [lo, hi] = range(picture);
                if (0..3).any(|c| lo[c].abs_diff(want[c]) > 4 || hi[c].abs_diff(want[c]) > 4) {
                    wrong.push(format!(
                        "aa {mode} far {far:?} turned {turned}: {lo:?}..{hi:?} not {want:?}"
                    ));
                }
            }
        }
    }
    assert!(wrong.is_empty(), "{wrong:#?}");
}

/// **A see-through layer under the water is not drawn over its surface**, alone
/// in the frame or with a rim of any band, nor is a figure, with the pair and
/// without it; over the water they are seen.
///
/// Fails on the water without its depth write: what a later band draws covers
/// it.
#[test]
fn a_layer_under_the_water_does_not_cover_it() {
    // Down on the cards at 45 degrees, through the water when it is over them.
    const ABOVE: [f32; 3] = [0.0, -1000.0, -1000.0];
    common::take_turn();
    let _serial = SWITCHES.lock().unwrap_or_else(PoisonError::into_inner);
    let layer = Card {
        soft: Some(SoftAlpha::Rim),
        writes: false,
        ..GHOST
    };
    let early = Card { band: 10, ..layer };
    let rim = Card { ys: &[50.0], ..RIM };
    let mut wrong = Vec::new();
    for (mode, oit) in MODES
        .into_iter()
        .flat_map(|mode| [(mode, true), (mode, false)])
    {
        let Some(mut map) = map_in(mode, oit) else {
            return;
        };
        for (name, cards, without) in [
            ("a layer", vec![layer], vec![]),
            ("a figure", vec![GHOST], vec![]),
            ("a layer before a rim", vec![rim, layer], vec![rim]),
            ("an earlier layer", vec![rim, early], vec![rim]),
            ("a figure before a rim", vec![rim, GHOST], vec![rim]),
        ] {
            for (plane_z, hidden) in [(-300.0, true), (300.0, false)] {
                water_at(&mut map, ABOVE, plane_z);
                let seen = middle(&mut map, &cards, ABOVE);
                let clear = middle(&mut map, &without, ABOVE);
                if (seen == clear) != hidden {
                    let [seen, clear] = [range(&seen), range(&clear)];
                    wrong.push(format!(
                        "{name}, water at {plane_z}: aa {mode}, pair {oit}: {seen:?}, without it {clear:?}"
                    ));
                }
            }
        }
    }
    assert!(wrong.is_empty(), "{wrong:#?}");
}

/// Half clear water at `plane_z` for a frame from `eye` to the origin.
fn water_at(map: &mut OffscreenMap, eye: [f32; 3], plane_z: f32) {
    use eden_render::camera::{CLIENT_NEAR_FAR, camera};
    use eden_render::water::{
        WaterFrame, WaterShading,
        disc::{PlanePlacement, build_water_disc},
    };
    let placement = PlanePlacement::game_water(plane_z).expect("a plane");
    let disc = build_water_disc(50_000.0, &placement).expect("a disc");
    let shading = WaterShading::new([1.0, 1.0, 1.0, 0.5], [1.0, 1.0, 1.0, 0.5]);
    map.load_water(disc.desc(), disc.vertices(), disc.indices(), shading)
        .expect("the water loads");
    let [near, far] = CLIENT_NEAR_FAR;
    let look = eye.map(|v| -v);
    let from = camera([0.0; 3], look, UP, FOV_Y, 1.0, near, far).expect("a camera");
    map.set_water_view(WaterFrame {
        view_proj: from.view_projection().cols,
        camera: eye,
        plane_z,
        flow: [1.0, 0.0],
        time: 0.0,
        pattern_scroll_speed: 0.0,
        pattern_uv_scale: 1.0,
        fresnel_const: 1.0,
        perturb_uv_scale: 0.0,
        perturb_scroll_speed: 0.0,
        bump_env_scale: 0.0,
        technique: 3.0,
        noise_frame: None,
    });
}

/// **Two overlapping leaves make the same picture whichever draws first**
/// under MSAA, with the pair and without it: their alpha is sample coverage.
///
/// Fails on leaves blended like any other part: the far one first lies under
/// the near one, the near one first hides it.
#[test]
fn leaves_make_the_same_picture_in_either_order() {
    let leaf = |ys: &'static [f32]| {
        [Card {
            ys,
            soft: Some(SoftAlpha::Leaf),
            band: 10,
            ..GHOST
        }]
    };
    let (near_first, far_first) = (leaf(&[0.0, 20.0]), leaf(&[20.0, 0.0]));
    let Some(modes) = msaa_modes() else {
        return;
    };
    for mode in modes {
        for oit in [false, true] {
            let Some(pictures) = middles(mode, oit, &[&near_first, &far_first]) else {
                return;
            };
            assert_eq!(pictures[0], pictures[1], "anti-aliasing {mode} oit {oit}");
        }
    }
}
