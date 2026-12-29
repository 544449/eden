//! A draw's face-cull mode: the game's `D3DRS_CULLMODE`, lowered to Vulkan.
//!
//! The caller resolves it from the material (`eden_client::cull_mode`); this
//! module only maps it. It is in the pipeline
//! key, because the rasterization state is baked.
//!
//! # The winding convention
//!
//! D3D9 calls a triangle's front face the one wound **clockwise on screen**;
//! `D3DCULL_CCW` (the client's default) discards the counter-clockwise ones.
//! Eden reuses the game's index order verbatim, applies no mirroring transform, and
//! its projection (`camera::perspective`) negates `y` so the framebuffer is
//! `y`-down with east to the right of north-up, as D3D9's is. Vulkan measures
//! winding in that framebuffer, so `D3DCULL_CCW` is `front_face: Clockwise` +
//! `cull_mode: Back` — the pair DXVK emits for it.
//! `terrain::gpu_tests` proves it: terrain seen from above survives `Ccw`,
//! from below it is culled.

use vulkano::pipeline::graphics::rasterization::{CullMode, FrontFace, RasterizationState};

/// Which faces a draw discards, in D3D9's terms.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash, Default)]
pub enum FaceCull {
    /// `D3DCULL_NONE`: both faces. The default, and what every draw did
    /// before the rule.
    #[default]
    None,
    /// `D3DCULL_CCW`: discard faces wound counter-clockwise on screen.
    Ccw,
    /// `D3DCULL_CW`: discard faces wound clockwise on screen.
    Cw,
}

impl FaceCull {
    /// The Vulkan rasterization state for this mode. `front_face` is pinned
    /// to `Clockwise` on every mode (D3D9's front face), so only `cull_mode`
    /// varies.
    #[must_use]
    pub fn rasterization(self) -> RasterizationState {
        RasterizationState {
            cull_mode: match self {
                Self::None => CullMode::None,
                Self::Ccw => CullMode::Back,
                Self::Cw => CullMode::Front,
            },
            front_face: FrontFace::Clockwise,
            ..RasterizationState::default()
        }
    }
}

#[cfg(test)]
mod tests {
    use super::{CullMode, FaceCull, FrontFace};

    #[test]
    fn each_mode_maps_to_its_d3d9_equivalent_with_a_clockwise_front() {
        for (mode, cull) in [
            (FaceCull::None, CullMode::None),
            (FaceCull::Ccw, CullMode::Back),
            (FaceCull::Cw, CullMode::Front),
        ] {
            let state = mode.rasterization();
            assert_eq!(state.cull_mode, cull, "{mode:?}");
            assert_eq!(state.front_face, FrontFace::Clockwise, "{mode:?}");
        }
    }
}
