//! Instance creation, with portability enumeration always on.
//!
//! `MoltenVK` devices are hidden from
//! `vkEnumeratePhysicalDevices` unless the instance enables
//! `VK_KHR_portability_enumeration` and sets `VK_INSTANCE_CREATE_ENUMERATE_
//! PORTABILITY_BIT_KHR`. Without it macOS reports **no Vulkan device** on a
//! machine that plainly has a GPU, which is a first failure nobody diagnoses
//! correctly. Eden therefore sets the flag unconditionally, on every platform.
//!
//! In vulkano 0.35.2 (`instance/mod.rs`, `Instance::new`), setting
//! [`vulkano::instance::InstanceCreateFlags::ENUMERATE_PORTABILITY`] makes
//! vulkano enable the `khr_portability_enumeration` *extension* itself when the
//! loader supports it, and silently drop the flag when it does not. So the flag
//! is safe to set on a Windows or Linux loader that has never heard of it, and
//! there is no `supported_extensions()` dance to write here.
//!
//! This module does not open a window and does not name `winit`.
//! [`windowed_instance`] takes a `raw-window-handle` display handle -- the
//! 40-line type neither side owns -- and asks vulkano which surface extensions
//! that display needs.

use std::sync::Arc;

use raw_window_handle::HasDisplayHandle;
use vulkano::{
    VulkanLibrary,
    instance::{Instance, InstanceCreateFlags, InstanceCreateInfo, InstanceExtensions},
    swapchain::Surface,
};

use crate::error::RenderError;

/// The name reported to the driver, so vendor control panels can key on it.
const APPLICATION_NAME: &str = "eden";

/// Creates an instance with no surface extensions.
///
/// This is the CI path: it needs no display server and no window system, which
/// lets the tests run on a headless runner.
///
/// # Errors
///
/// [`RenderError::Loader`] if no Vulkan loader is present;
/// [`RenderError::Vulkan`] if instance creation itself fails.
pub fn headless_instance() -> Result<Arc<Instance>, RenderError> {
    instance_with(InstanceExtensions::empty())
}

/// Creates an instance able to build a surface for `display`.
///
/// `display` is anything implementing `raw_window_handle::HasDisplayHandle` --
/// in practice a `winit` window or event loop, held by `eden-platform`, which
/// this crate never names.
///
/// # Errors
///
/// As [`headless_instance`], plus [`RenderError::Vulkan`] if the display handle
/// cannot be read.
pub fn windowed_instance(display: &impl HasDisplayHandle) -> Result<Arc<Instance>, RenderError> {
    let extensions = Surface::required_extensions(display)
        .map_err(RenderError::vulkan("read the display handle"))?;
    instance_with(extensions)
}

fn instance_with(enabled_extensions: InstanceExtensions) -> Result<Arc<Instance>, RenderError> {
    let library = VulkanLibrary::new().map_err(RenderError::Loader)?;

    Instance::new(
        library,
        InstanceCreateInfo {
            // Set on every platform: on a loader without the
            // extension vulkano clears the flag rather than failing, so there
            // is nothing to gain from making this conditional and one macOS
            // regression to lose.
            flags: InstanceCreateFlags::ENUMERATE_PORTABILITY,
            application_name: Some(APPLICATION_NAME.to_owned()),
            enabled_extensions,
            ..Default::default()
        },
    )
    .map_err(RenderError::vulkan("create the Vulkan instance"))
}

/// Enumerates the physical devices the instance can see.
///
/// # Errors
///
/// [`RenderError::NoPhysicalDevice`] when the loader reports none, and
/// [`RenderError::Vulkan`] if enumeration itself fails.
pub fn physical_devices(
    instance: &Arc<Instance>,
) -> Result<Vec<Arc<vulkano::device::physical::PhysicalDevice>>, RenderError> {
    let devices: Vec<_> = instance
        .enumerate_physical_devices()
        .map_err(RenderError::vulkan("enumerate physical devices"))?
        .collect();

    if devices.is_empty() {
        return Err(RenderError::NoPhysicalDevice);
    }
    Ok(devices)
}
