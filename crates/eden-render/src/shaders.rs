//! The checked-in SPIR-V, and the one place it is turned into shader modules.
//!
//! `vulkano-shaders` is refused. Its build chain measures as
//! `vulkano-shaders -> shaderc -> shaderc-sys -> cmake -> cc`, so a build
//! would need `CMake` and a C++ compiler, on Windows too.
//! The `.spv` artefacts therefore live beside their GLSL sources in
//! `crates/eden-render/shaders/` and are compiled by a *developer tool*.
//!
//! # Rebuilding
//!
//! ```text
//! cargo run -p eden-render --example build-shaders                    # rebuild the .spv
//! cargo run -p eden-render --example build-shaders -- --check --require-compiler   # CI guard
//! ```
//!
//! The `build-shaders` example pins glslang `11:16.6.0` -- both halves, because the
//! first is the SPIR-V generator id that lands in header word 2, so a different
//! glslang produces different bytes from identical source. The `--check` mode is
//! the rebuild-and-compare guard. It **skips loudly and exits 0** when the
//! pinned compiler is absent, so CI must pass `--require-compiler` to turn that
//! skip into a failure; without the flag the guard is decorative.
//!
//! # Alignment
//!
//! `include_bytes!` yields a `&[u8]` with no alignment guarantee, and SPIR-V is
//! a `u32` stream. [`vulkano::shader::spirv::bytes_to_words`] returns a borrowed
//! slice when the bytes happen to be aligned and an owned copy when they are
//! not, which is the whole of the problem and needs no `unsafe` here.

use std::sync::Arc;

use vulkano::{
    device::Device,
    shader::{EntryPoint, ShaderModule, ShaderModuleCreateInfo, spirv::bytes_to_words},
};

use crate::error::RenderError;

/// The offscreen quad, vertex stage.
pub(crate) const QUAD_VERT: &[u8] = include_bytes!("../shaders/quad.vert.spv");
/// The offscreen quad, fragment stage.
pub(crate) const QUAD_FRAG: &[u8] = include_bytes!("../shaders/quad.frag.spv");
/// The UI pass, vertex stage.
pub(crate) const UI_VERT: &[u8] = include_bytes!("../shaders/ui.vert.spv");
/// The UI pass, fragment stage.
pub(crate) const UI_FRAG: &[u8] = include_bytes!("../shaders/ui.frag.spv");

/// glslang's default entry point name, which every shader here uses.
const ENTRY_POINT: &str = "main";

/// Builds a shader module from checked-in SPIR-V and returns its entry point.
///
/// `name` appears in any error and should name the artefact, e.g. `"ui.vert"`.
///
/// # Errors
///
/// [`RenderError::Vulkan`] if the bytes are not a whole number of words, if
/// vulkano rejects the module, or if it carries no `main` entry point.
pub(crate) fn entry_point(
    device: &Arc<Device>,
    name: &'static str,
    spirv: &[u8],
) -> Result<EntryPoint, RenderError> {
    entry_point_named(device, name, spirv, ENTRY_POINT)
}

/// [`entry_point`] of the checked-in `shaders/<name>.spv`, `name` in any error.
macro_rules! shader {
    ($device:expr, $name:literal) => {
        $crate::shaders::entry_point(
            $device,
            $name,
            include_bytes!(concat!(
                env!("CARGO_MANIFEST_DIR"),
                "/shaders/",
                $name,
                ".spv"
            )),
        )
    };
}
pub(crate) use shader;

/// [`shader!`] as a pipeline stage.
macro_rules! stage {
    ($device:expr, $name:literal) => {
        $crate::shaders::shader!($device, $name)
            .map(vulkano::pipeline::PipelineShaderStageCreateInfo::new)
    };
}
pub(crate) use stage;

/// [`entry_point`] for a module whose entry point is `entry`.
///
/// # Errors
///
/// As [`entry_point`], for `entry`.
pub(crate) fn entry_point_named(
    device: &Arc<Device>,
    name: &'static str,
    spirv: &[u8],
    entry: &str,
) -> Result<EntryPoint, RenderError> {
    let words = bytes_to_words(spirv).map_err(RenderError::vulkan("read the SPIR-V artefact"))?;

    // SAFETY: `ShaderModule::new` is unsafe because vulkano cannot prove the
    // SPIR-V is valid for this device -- an invalid module is undefined
    // behaviour in the driver. The invariant is met by construction: these
    // words are not runtime input. They come from `include_bytes!` of an
    // artefact produced by glslang from source in this repository, targeting
    // `vulkan1.0`, which is at or below every device Eden creates; and
    // the `build-shaders` example's `--check --require-compiler` fails CI if
    // the artefact has drifted from that source.
    let module =
        unsafe { ShaderModule::new(Arc::clone(device), ShaderModuleCreateInfo::new(&words)) }
            .map_err(RenderError::vulkan("create the shader module"))?;

    module.entry_point(entry).ok_or(RenderError::Vulkan {
        context: "find the shader entry point",
        source: format!("`{name}` has no `{entry}` entry point").into(),
    })
}

#[cfg(test)]
mod tests {
    use super::{QUAD_FRAG, QUAD_VERT, UI_FRAG, UI_VERT};
    use vulkano::shader::ShaderStages;

    /// SPIR-V magic number, little-endian, from the SPIR-V specification §2.3.
    const SPIRV_MAGIC: [u8; 4] = [0x03, 0x02, 0x23, 0x07];

    #[test]
    fn every_artefact_is_spirv_1_0() {
        for (name, bytes) in [
            ("quad.vert", QUAD_VERT),
            ("quad.frag", QUAD_FRAG),
            ("ui.vert", UI_VERT),
            ("ui.frag", UI_FRAG),
        ] {
            assert_eq!(bytes.len() % 4, 0, "{name} is not a whole number of words");
            assert_eq!(&bytes[..4], &SPIRV_MAGIC, "{name} lacks the SPIR-V magic");
            // Header word 1 is the version, `0x0000MmMM00`: major in byte 2,
            // minor in byte 1. The capability floor is Vulkan 1.0, where a
            // newer SPIR-V fails to load.
            assert_eq!(bytes[6], 1, "{name}: SPIR-V major version");
            assert_eq!(bytes[5], 0, "{name}: SPIR-V minor version");
        }
    }

    /// `EDEN PATCH 3` in the vendored vulkano: an image read only through
    /// `texelFetch` (`OpImageFetch`) is reflected as a read, so the auto-sync
    /// barrier before the pass orders it.
    /// `probe_fade.comp` reads the capture (set 0, binding 0), written by
    /// this frame's faces, through `texelFetch` alone.
    #[test]
    fn a_texel_fetch_only_image_is_reflected_as_a_compute_read() {
        let spv = include_bytes!("../shaders/probe_fade.comp.spv");
        let Some(read) = reflected_read("probe_fade.comp", spv, (0, 0)) else {
            return;
        };
        assert!(read.contains(ShaderStages::COMPUTE), "capture: {read:?}");
    }

    /// `EDEN PATCH 7` in the vendored vulkano: an image a shader reads only in a
    /// function it is handed to is reflected as a read. `day_stars_test.frag`
    /// hands both its pictures on, as the surfaces do the sun shadow's map.
    #[test]
    fn an_image_handed_to_a_function_is_reflected_as_read() {
        let spv = include_bytes!("../shaders/day_stars_test.frag.spv");
        for picture in [(0, 1), (0, 2)] {
            let Some(read) = reflected_read("day_stars_test.frag", spv, picture) else {
                return;
            };
            assert!(
                read.contains(ShaderStages::FRAGMENT),
                "{picture:?}: {read:?}"
            );
        }
    }

    /// The stages vulkano reflects as reading `binding` of the shader `spv`;
    /// `None` without a device.
    fn reflected_read(name: &'static str, spv: &[u8], binding: (u32, u32)) -> Option<ShaderStages> {
        let device = crate::gpu_tests::device_or_skip(name)?;
        let entry = super::entry_point(device.device(), name, spv).expect("the shader loads");
        let bindings = &entry.info().descriptor_binding_requirements;
        let of = bindings.get(&binding).expect("the binding is reflected");
        let reads = of.descriptors.values().map(|d| d.memory_read);
        Some(reads.fold(ShaderStages::empty(), |all, one| all | one))
    }
}
