//! Eden's icon on its windows: the title bar, the taskbar and the window
//! switcher.
//!
//! Windows takes it from the executable's own icon resource
//! ([`ICON_RESOURCE`]), each at the size it is shown. An executable without
//! one (a test's) opens its windows with no icon. X11 takes the picture
//! [`set_window_icon`] was given. Wayland takes none from a program: there
//! the desktop looks it up by the window's `app_id`.
//!
//! Eden-original; no reference-project provenance.

use winit::event_loop::ActiveEventLoop;
#[cfg(any(not(target_os = "android"), test))]
use winit::window::Icon;
use winit::window::WindowAttributes;

/// The icon group's number among the executable's resources.
pub const ICON_RESOURCE: u16 = 1;

/// The picture for X11 windows.
#[cfg(any(not(any(windows, target_os = "android")), test))]
static PICTURE: std::sync::OnceLock<Icon> = std::sync::OnceLock::new();

/// Gives the windows opened from now on this picture: `width` × `height`
/// straight RGBA8 texels, rows top first. `false`: it was not taken (sizes
/// that do not fit, or one is set already). For systems whose windows do not
/// take it from the executable.
#[cfg(any(not(any(windows, target_os = "android")), test))]
pub fn set_window_icon(rgba: Vec<u8>, width: u32, height: u32) -> bool {
    Icon::from_rgba(rgba, width, height).is_ok_and(|icon| PICTURE.set(icon).is_ok())
}

/// The small and the large icon of the executable, for a screen of `scale`;
/// `None` for one it does not carry.
#[cfg(windows)]
fn from_executable(scale: f64) -> [Option<Icon>; 2] {
    use winit::platform::windows::IconExtWindows;
    [16.0, 32.0].map(|side: f64| {
        let size = winit::dpi::LogicalSize::new(side, side).to_physical(scale);
        Icon::from_resource(ICON_RESOURCE, Some(size)).ok()
    })
}

/// `attributes` with Eden's icon, where the system takes one from a window.
#[cfg_attr(
    not(windows),
    allow(unused_variables, reason = "only Windows picks a size by the screen")
)]
pub(crate) fn with_icon(
    attributes: WindowAttributes,
    event_loop: &ActiveEventLoop,
) -> WindowAttributes {
    #[cfg(windows)]
    {
        use winit::platform::windows::WindowAttributesExtWindows;
        let scale = event_loop
            .primary_monitor()
            .map_or(1.0, |monitor| monitor.scale_factor());
        let [small, large] = from_executable(scale);
        attributes.with_window_icon(small).with_taskbar_icon(large)
    }
    #[cfg(not(any(windows, target_os = "android")))]
    {
        attributes.with_window_icon(PICTURE.get().cloned())
    }
    #[cfg(target_os = "android")]
    attributes
}

#[cfg(test)]
mod tests {
    use super::*;

    /// An executable without the resource, as this test's own, gives no icon
    /// and no error. Catches a start that depends on the icon.
    #[cfg(windows)]
    #[test]
    fn an_executable_without_an_icon_gives_none() {
        assert!(from_executable(1.5).iter().all(Option::is_none));
    }

    /// A picture whose size does not fit its texels is refused, a good one is
    /// taken. Catches a wrong picture reaching the window.
    #[test]
    fn a_picture_must_fit_its_size() {
        assert!(!set_window_icon(vec![0; 15], 2, 2));
        assert!(set_window_icon(vec![0; 16], 2, 2));
    }
}
