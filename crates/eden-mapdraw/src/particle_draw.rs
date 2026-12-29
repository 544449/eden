//! `eden_client`'s particle and ribbon data as `eden_render`'s particle
//! batches, and the renderer's workers for the per-agent stages.

use std::collections::BTreeMap;

/// Whether agents' particle clouds draw: `EDEN_PARTICLES=0` turns them off
/// (the A/B).
pub fn particles_on() -> bool {
    eden_render::switches::on("EDEN_PARTICLES")
}

/// A cloud sprite as the renderer's.
pub fn sprite(
    sprite: &eden_client::agent_model::clouds::Sprite,
) -> eden_render::scene::particles::Sprite {
    use eden_client::agent_model::clouds::SpriteShape as Client;
    use eden_render::scene::particles::SpriteShape as Render;
    eden_render::scene::particles::Sprite {
        centre: sprite.centre,
        size: sprite.size,
        colour: sprite.colour,
        uvs: sprite.uvs,
        shape: match sprite.shape {
            Client::Billboard => Render::Billboard,
            Client::Ground(step) => Render::Ground(step),
            Client::Triangle => Render::Triangle,
        },
    }
}

/// The sprites that cover what is behind them (smoke, dust) lose the share
/// `dim` of their colour: no light reaches them, so at night they would glow
/// (`crate::day_clock::DayClock::dim`). Those that add light, flames, keep
/// it, and so do those that only tint.
pub fn dim_sprites(batches: &mut [eden_render::scene::particles::ParticleBatch], dim: f32) {
    use eden_render::BlendFactor::{InvSrcAlpha, One, SrcAlpha, Zero};
    if dim <= 0.0 {
        return;
    }
    #[allow(
        clippy::cast_possible_truncation,
        clippy::cast_sign_loss,
        reason = "a byte times a share under 1"
    )]
    let darker = |colour: &mut [u8; 4]| {
        for c in colour.iter_mut().take(3) {
            *c = (f32::from(*c) * (1.0 - dim)).round() as u8;
        }
    };
    for batch in batches {
        let covers = batch.blend.is_none_or(|blend| {
            matches!(
                (blend.src, blend.dst),
                (One, Zero) | (SrcAlpha | One, InvSrcAlpha)
            )
        });
        if covers {
            batch.sprites.iter_mut().for_each(|s| darker(&mut s.colour));
            batch
                .triangles
                .iter_mut()
                .for_each(|v| darker(&mut v.colour));
        }
    }
}

/// A streak-material particle batch (the streaks and the quest ribbon,
/// `agent_view::overlays::batch`): one layer of `texture` (white for `None`; its
/// atlas in `uploaded`) modulated by the vertex colour, texture op 7's
/// `SRCALPHA / INVSRCALPHA` (`D3DBLEND` 5 / 6), no depth write, in the
/// transparent band. `None` without a material or triangles.
pub fn modulate_batch(
    stages: &crate::stage_map::StageMapper,
    (texture, uploaded): (Option<u32>, &BTreeMap<u32, eden_render::AtlasId>),
    depth_test: bool,
    alpha_test: Option<eden_render::AlphaTest>,
    triangles: impl Iterator<Item = eden_render::scene::particles::ParticleVertex>,
) -> Option<eden_render::scene::particles::ParticleBatch> {
    use eden_client::part_stages::{
        PartArg, PartArgRef, PartChannel, PartStage, PartStages, PartTexCoord,
    };
    /// `D3DTOP_MODULATE`.
    const MODULATE: u32 = 4;
    /// `D3DBLEND_SRCALPHA` / `D3DBLEND_INVSRCALPHA`.
    const SRC_ALPHA: u32 = 5;
    const INV_SRC_ALPHA: u32 = 6;
    /// The default sort band of a transparent material.
    const TRANSPARENT_BAND: u8 = 11;
    let arg = |source| PartArgRef {
        source,
        complement: false,
    };
    let channel = PartChannel {
        d3d_op: MODULATE,
        arg1: arg(PartArg::Texture),
        arg2: arg(PartArg::Diffuse),
    };
    let program = PartStages {
        stages: vec![PartStage {
            colour: channel,
            alpha: channel,
            slot: Some(0),
            tex_coord: PartTexCoord::Uv(0),
            plate: false,
            blit: None,
            transform: None,
            matrix: false,
            address: eden_client::part_stages::StageAddress::WRAP,
        }],
        textures: vec![texture],
        uv_anims: None,
        tfactor_track: None,
        multi_pass: false,
        tfactor_halved: false,
        later: Vec::new(),
    };
    let material = stages.sprite_material(Ok(&program), uploaded)?;
    let triangles: Vec<_> = triangles.collect();
    (!triangles.is_empty()).then(|| eden_render::scene::particles::ParticleBatch {
        material,
        clamp: eden_render::scene::particles::SlotClamp::WRAP,
        blend: eden_render::Blend::from_d3d(SRC_ALPHA, INV_SRC_ALPHA),
        depth_write: false,
        depth_test,
        alpha_test,
        band: eden_render::DrawBand::new(TRANSPARENT_BAND).unwrap_or(eden_render::DrawBand::OPAQUE),
        sprites: Vec::new(),
        triangles,
        under: None,
    })
}

/// A lightning ribbon vertex as the renderer's.
pub const fn bolt_vertex(
    vertex: &eden_client::agent_model::lightning::BoltVertex,
) -> eden_render::scene::particles::ParticleVertex {
    eden_render::scene::particles::ParticleVertex {
        position: vertex.position,
        colour: vertex.colour,
        uv: vertex.uv,
    }
}

/// The renderer's workers for the agents' per-agent stages (and the props'
/// effects, `prop_clock`).
pub struct ScenePool<'a>(pub eden_render::Workers<'a>);

impl eden_client::agent_model::workers::AgentWorkers for ScenePool<'_> {
    fn for_each(&self, count: usize, work: &(dyn Fn(usize) + Sync)) {
        self.0.for_each(count, work);
    }
}
