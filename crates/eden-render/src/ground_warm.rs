//! The ground's and the water's pipelines, built on workers while the map is
//! still read: into the device's pipeline cache, where the passes' own builds
//! (`TerrainPass::new`, `WaterPass::new` and the rest) find them.
//!
//! None of them depends on the map, and with nothing cached they are the
//! larger part of its ground's and water's upload: they were compiled there
//! one after another, on the frame thread. The passes build as before; one
//! that comes first waits for its group here, so nothing is compiled twice.
//!
//! Eden-original.

use std::thread::JoinHandle;

use vulkano::{pipeline::graphics::GraphicsPipelineCreateInfo, render_pass::Subpass};

use crate::{
    antialias::WorldPipeline, device::RenderDevice, error::RenderError, mesh::registry,
    shadow::surface::Surfaces,
};

/// What a group's builds are made from.
type Infos = Result<Vec<GraphicsPipelineCreateInfo>, RenderError>;

/// One group's thread, which builds side by side and ends with the last.
type Group = Option<JoinHandle<()>>;

/// The builds under way.
#[derive(Debug, Default)]
pub(crate) struct GroundWarm {
    terrain: Group,
    water: Group,
}

impl GroundWarm {
    /// Starts the builds for `subpass`: the ground with `surfaces`, and the
    /// water, the day's disc with it when `day`.
    pub(crate) fn start(
        device: &RenderDevice,
        subpass: &Subpass,
        surfaces: Option<Surfaces>,
        day: bool,
    ) -> Self {
        let group = |infos: fn(&RenderDevice, &Subpass, Option<Surfaces>, bool) -> Infos| {
            let (device, subpass) = (device.clone(), subpass.clone());
            std::thread::Builder::new()
                .name("ground-warm".to_owned())
                .stack_size(registry::BUILD_STACK)
                .spawn(move || {
                    let built = infos(&device, &subpass, surfaces, day).and_then(|infos| {
                        registry::build_side_by_side(&infos, |info| {
                            WorldPipeline::new(device.device(), info.clone())
                                .map(drop)
                                .map_err(RenderError::vulkan("build a ground pipeline ahead"))
                        })
                    });
                    // The pass builds it itself, and says why it cannot.
                    if let Err(error) = built {
                        tracing::debug!(%error, "a ground pipeline was not built ahead");
                    }
                })
                .ok()
        };
        Self {
            terrain: group(|device, subpass, surfaces, _| {
                crate::terrain::pass::pipeline_infos(device, subpass, surfaces)
            }),
            water: group(|device, subpass, _, day| {
                crate::water::pipeline_infos(device, subpass, day)
            }),
        }
    }

    /// Waits for the ground's builds, if any are under way.
    pub(crate) fn wait_terrain(&mut self) {
        wait(self.terrain.take());
    }

    /// Waits for the water's and the shore's.
    pub(crate) fn wait_water(&mut self) {
        wait(self.water.take());
    }
}

fn wait(group: Group) {
    if group.is_some_and(|group| group.join().is_err()) {
        tracing::warn!("a ground pipeline's build ahead panicked");
    }
}
