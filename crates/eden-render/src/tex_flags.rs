//! A material layer's texFlags as sampler address modes: bit 7 (`0x80`)
//! clamps U, bit 8 (`0x100`) clamps V, neither repeats.
//!
//! The client clamps to the edge for these bits; it never mirrors.
//!
//! Users: the shore foam (`water::shore`), the agent markers
//! (`agent_markers`, texFlags `0x180`). The stage programs read the same
//! bits through `eden_client::part_stages::StageAddress`.

use vulkano::image::sampler::SamplerAddressMode;

/// texFlags bit 7: the stage's U clamps.
pub(crate) const CLAMP_U: u32 = 0x80;
/// texFlags bit 8: the stage's V clamps.
pub(crate) const CLAMP_V: u32 = 0x100;

/// U and V address modes for a layer's `tex_flags`.
#[must_use]
pub(crate) fn address(tex_flags: u32) -> [SamplerAddressMode; 2] {
    let mode = |bit: u32| {
        if tex_flags & bit != 0 {
            SamplerAddressMode::ClampToEdge
        } else {
            SamplerAddressMode::Repeat
        }
    };
    [mode(CLAMP_U), mode(CLAMP_V)]
}

#[cfg(test)]
mod tests {
    use super::{CLAMP_U, CLAMP_V, address};
    use vulkano::image::sampler::SamplerAddressMode::{ClampToEdge, Repeat};

    /// Each bit clamps its own axis; neither ever mirrors. Fails on: bit 7 or 8
    /// read as MIRROR.
    #[test]
    fn each_texflag_bit_clamps_its_axis_and_none_mirrors() {
        assert_eq!(address(0), [Repeat, Repeat]);
        assert_eq!(address(CLAMP_U), [ClampToEdge, Repeat]);
        assert_eq!(address(CLAMP_V), [Repeat, ClampToEdge]);
        assert_eq!(address(0x180), [ClampToEdge, ClampToEdge], "the markers'");
        assert_eq!(address(0x2900), [Repeat, ClampToEdge], "the foam's");
        // Other bits do not touch the address.
        assert_eq!(address(!(CLAMP_U | CLAMP_V)), [Repeat, Repeat]);
    }
}
