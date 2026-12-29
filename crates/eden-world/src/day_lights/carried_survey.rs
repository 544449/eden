//! What light the fires give that the Armory's weapons and a Repair Kit carry,
//! standing still and running.

use eden_assets::model::PoseMatrix;
use eden_client::agent_model::clouds::CloudSims;
use eden_client::agent_model::{AgentKind, AgentModel};

use super::{CarriedFlame, PointLight, lit_while_held};

const STEP: f32 = 1.0 / 60.0;

fn root(x: f32) -> PoseMatrix {
    PoseMatrix {
        rows: [
            [1.0, 0.0, 0.0, x],
            [0.0, 1.0, 0.0, 0.0],
            [0.0, 0.0, 1.0, 0.0],
        ],
    }
}

/// The lights that the fires of `model` give while a character stands with it,
/// and the mean share of its texture's light that each gives over a second.
pub(crate) fn carried_fires(model: &AgentModel) -> (Vec<PointLight>, Vec<f32>) {
    let flames = CarriedFlame::all_of(model, true);
    let mut sims = CloudSims::new(model.clouds(), 7);
    let mut shares = vec![0.0_f32; flames.len()];
    let at = root(0.0);
    let posed = model.cloud_frames_at(model.rest_vis_tick(), at, &at.rows);
    let posed = posed.expect("its frames");
    for frame in 0..180_u8 {
        sims.advance_framed(model.clouds(), None, (STEP, None), &posed);
        if frame < 120 {
            continue;
        }
        for draw in sims.draws(model.clouds()) {
            if let Some(Some(flame)) = flames.get(draw.cloud)
                && let Some(source) = flame.source(&draw, 0, false)
            {
                shares[draw.cloud] += source.share / 60.0;
            }
        }
    }
    let lights = lit_while_held(|shown| {
        for (key, draw) in (0_u64..).zip(sims.draws(model.clouds())) {
            if let Some(Some(flame)) = flames.get(draw.cloud) {
                shown.see_carried(flame, &draw, (key, false));
            }
        }
    });
    shares.retain(|&share| share > 0.0);
    (lights, shares)
}

/// A torch gives the same light on every map: one that halves the particles'
/// colour doubles it again as it draws them. One that a gadget holds gives the
/// whole light of its texture.
///
/// Fails with `Sprite::halved` in `CarriedFlame::source`.
#[test]
#[ignore = "requires the real Gw.dat (4.2 GB), not present in CI"]
fn a_torch_is_as_bright_on_every_map() {
    const FIREBRAND: u32 = 23_940;
    let Some(path) = eden_core::retail::game_dat_path() else {
        assert!(
            std::env::var("EDEN_REQUIRE_GAME_DAT").as_deref() != Ok("1"),
            "EDEN_REQUIRE_GAME_DAT=1 and EDEN_GAME_DAT is not set"
        );
        println!("SKIPPED -- NOT A PASS: EDEN_GAME_DAT not set");
        return;
    };
    let source = eden_store::LegacyArchiveSource::open(&path).expect("the archive opens");
    let kind = AgentKind::Npc {
        model_file_id: FIREBRAND,
    };
    let model = AgentModel::load(&source, &kind).expect("the Firebrand");
    let mut sims = CloudSims::new(model.clouds(), 7);
    let at = root(0.0);
    let frames = model.cloud_frames_at(model.rest_vis_tick(), at, &at.rows);
    let frames = frames.expect("its frames");
    for _ in 0..120 {
        sims.advance_framed(model.clouds(), None, (STEP, None), &frames);
    }
    let draws = sims.draws(model.clouds());
    let share = |mod2x, gadget| {
        let flame = CarriedFlame::all_of(&model, mod2x)[0].expect("its flame");
        assert_eq!(model.clouds()[0].look.halves_colour(mod2x), mod2x);
        flame.source(&draws[0], 0, gadget).expect("particles").share
    };
    for mod2x in [false, true] {
        assert!(share(mod2x, true) > 0.99, "halved {mod2x}: a gadget's");
    }
    let [plain, halved] = [false, true].map(|mod2x| share(mod2x, false));
    assert!((plain - halved).abs() < 1e-5, "{plain}, halved {halved}");
}
