//! The pipelines of the passes between the world and the interface
//! ([`super::aa`]): the FXAA, the downsample, Day and Night's finish and the
//! agents' bars over it.
//!
//! The first frame of a world built them inside its record, a hitch as the
//! map came on screen. A load now asks for the ones its picture needs
//! ([`WindowUi::prepare_post`]) and a build worker makes them beside the
//! upload. A record that comes earlier waits for the one being built, and
//! builds one nobody asked for, which the pipeline statistics then name.
//!
//! Eden-original.

use std::sync::{Arc, OnceLock};
use std::time::Instant;

use vulkano::pipeline::GraphicsPipeline;
use vulkano::render_pass::Subpass;

use super::WindowUi;
use crate::build_queue::Level;
use crate::device::RenderDevice;
use crate::error::RenderError;
use crate::mesh::registry::BuildSite;

/// Builds one pass's pipeline for a subpass.
type Build = fn(&RenderDevice, &Subpass) -> Result<Arc<GraphicsPipeline>, RenderError>;

/// One pass's pipeline, built once: by the worker a load asked, or by the
/// first record that needs it.
#[derive(Debug)]
pub(super) struct PostPipeline {
    /// The pass, for the pipeline statistics.
    name: &'static str,
    build: Build,
    /// `None` inside: the device refused it.
    built: Arc<OnceLock<Option<Arc<GraphicsPipeline>>>>,
}

impl PostPipeline {
    /// `name`'s pipeline, not built yet.
    fn new(name: &'static str, build: Build) -> Self {
        Self {
            name,
            build,
            built: Arc::default(),
        }
    }

    /// Has a worker build it for `subpass`; nothing when it is built.
    fn ahead(&self, device: &RenderDevice, subpass: &Subpass) {
        if self.built.get().is_some() {
            return;
        }
        let (name, build, held) = (self.name, self.build, Arc::clone(&self.built));
        let (device, subpass) = (device.clone(), subpass.clone());
        let job = move || {
            held.get_or_init(|| make(name, build, (&device, &subpass), BuildSite::Background));
        };
        crate::build_queue::global().push(0, Level::Waited, name, Box::new(job));
    }

    /// The pipeline for `subpass`, from inside a record.
    ///
    /// # Errors
    ///
    /// The build's.
    pub(super) fn get(
        &self,
        device: &RenderDevice,
        subpass: &Subpass,
    ) -> Result<Arc<GraphicsPipeline>, RenderError> {
        if self.built.get().is_none() {
            let (began, mut here) = (Instant::now(), false);
            self.built.get_or_init(|| {
                here = true;
                make(self.name, self.build, (device, subpass), BuildSite::Record)
            });
            if !here {
                let pipelines = device.mesh_pipelines();
                pipelines.note_wait(BuildSite::Record, Some(began));
            }
        }
        match self.built.get() {
            Some(Some(pipeline)) => Ok(Arc::clone(pipeline)),
            // Refused before: the caller gets the reason.
            _ => (self.build)(device, subpass),
        }
    }
}

/// Builds `name`'s pipeline, counted at `site`; `None`, logged, if the
/// device refuses it.
fn make(
    name: &'static str,
    build: Build,
    (device, subpass): (&RenderDevice, &Subpass),
    site: BuildSite,
) -> Option<Arc<GraphicsPipeline>> {
    let began = Instant::now();
    match build(device, subpass) {
        Ok(pipeline) => {
            let pipelines = device.mesh_pipelines();
            pipelines.note_build_by(site, began.elapsed(), name);
            Some(pipeline)
        }
        Err(error) => {
            tracing::warn!(%error, pass = name, "a post pipeline would not build");
            None
        }
    }
}

/// All of them, for one interface pass.
#[derive(Debug)]
pub(super) struct PostPipelines {
    pub(super) fxaa: PostPipeline,
    pub(super) downsample: PostPipeline,
    pub(super) finish: PostPipeline,
    pub(super) markers: PostPipeline,
}

impl PostPipelines {
    /// None built yet.
    pub(super) fn new() -> Self {
        Self {
            fxaa: PostPipeline::new("FXAA", crate::fxaa::FxaaPass::pipeline),
            downsample: PostPipeline::new(
                "downsample",
                crate::render_scale::DownsamplePass::pipeline,
            ),
            finish: PostPipeline::new(
                "Day and Night finish",
                crate::render_scale::DayFinishPass::pipeline,
            ),
            markers: PostPipeline::new(
                "bars over the finish",
                crate::render_scale::MarkerOverPass::pipeline,
            ),
        }
    }

    /// Has the worker build, for `subpass`, what the next world's frames
    /// draw: the FXAA when it is on, and the finish with the bars over it or,
    /// with none, the downsample (a render scale, MSAA's copy, the death tint).
    pub(super) fn ahead(
        &self,
        device: &RenderDevice,
        subpass: &Subpass,
        (fxaa, finish): (bool, bool),
    ) {
        if fxaa {
            self.fxaa.ahead(device, subpass);
        }
        if finish {
            self.finish.ahead(device, subpass);
            self.markers.ahead(device, subpass);
        } else {
            self.downsample.ahead(device, subpass);
        }
    }
}

impl WindowUi {
    /// Has a worker build the pipelines the next world's picture goes through
    /// before the interface, so its first frame does not; `finish`: Day and
    /// Night finishes that picture. Call it when a map starts to load. Nothing
    /// on a window with no world.
    ///
    /// # Errors
    ///
    /// [`RenderError::Vulkan`] if the interface's pass has no subpass.
    pub fn prepare_post(&self, finish: bool) -> Result<(), RenderError> {
        match self.aa.as_ref() {
            Some(aa) => aa.prepare_post(&self.device, finish),
            None => Ok(()),
        }
    }
}
