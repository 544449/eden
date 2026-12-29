//! GWToolbox's `/version` in the world (`eden_client::qol::
//! version_cmd`): three local Global lines, nothing sent — the selected
//! game executable's build and Eden's version (`crate::version`, the Options
//! window's own lines), then the operating system read as `CmdVersion`
//! reads it: `ntdll`'s `RtlGetVersion`, and its Wine exports
//! (`wine_get_version`, `wine_get_host_version`) when present.
//!
//! Source: the reads from GWToolbox++ `ChatCommands.cpp`
//! `CmdVersion` (`0990981f2`).

use eden_client::qol::version_cmd::{self, OsVersion, Wine};

use super::super::WorldUi;

impl WorldUi {
    /// `/version`: the three lines, local.
    pub(super) fn cmd_version(&mut self) {
        tracing::info!("/version: three local lines");
        for line in version_lines() {
            self.cmd_text(&line);
        }
    }
}

/// The three lines (`version_cmd::lines`).
pub(super) fn version_lines() -> [String; 3] {
    let os = version_cmd::os_line(os_version().as_ref(), wine().as_ref());
    version_cmd::lines(
        eden_base::version::client_line(eden_feeds::options::client_build()),
        crate::version::eden_version(),
        &os,
    )
}

/// `RtlGetVersion` (`None`: no `ntdll`, no export, or a failing status).
#[cfg(windows)]
fn os_version() -> Option<OsVersion> {
    use winsafe::{HINSTANCE, OSVERSIONINFOEX, co};
    /// `RtlGetVersion`'s signature.
    type RtlGetVersion = unsafe extern "system" fn(*mut OSVERSIONINFOEX) -> i32;
    let ntdll = HINSTANCE::GetModuleHandle(Some("ntdll.dll")).ok()?;
    let proc = ntdll.GetProcAddress("RtlGetVersion").ok()?;
    // SAFETY: `proc` is `ntdll`'s non-null `RtlGetVersion` export, whose
    // signature is `NTSTATUS NTAPI RtlGetVersion(PRTL_OSVERSIONINFOW)`;
    // `OSVERSIONINFOEX` is winsafe's `#[repr(C)]` `OSVERSIONINFOEXW`, which
    // the function accepts when `dwOSVersionInfoSize` says so (its
    // `Default` sets it).
    let get: RtlGetVersion =
        unsafe { std::mem::transmute::<*const std::ffi::c_void, RtlGetVersion>(proc) };
    let mut info = OSVERSIONINFOEX::default();
    // SAFETY: `info` is a live, writable, size-tagged `OSVERSIONINFOEXW`.
    let status = unsafe { get(&raw mut info) };
    (status == 0).then(|| OsVersion {
        major: info.dwMajorVersion,
        minor: info.dwMinorVersion,
        build: info.dwBuildNumber,
        workstation: info.wProductType == co::VER_NT::WORKSTATION,
    })
}

#[cfg(not(windows))]
const fn os_version() -> Option<OsVersion> {
    None
}

/// `ntdll`'s Wine exports, when Eden runs under Wine.
#[cfg(windows)]
fn wine() -> Option<Wine> {
    use std::ffi::{CStr, c_char};

    use winsafe::HINSTANCE;
    /// `const char* wine_get_version(void)`.
    type GetVersion = unsafe extern "C" fn() -> *const c_char;
    /// `void wine_get_host_version(const char** sysname, const char** release)`.
    type GetHostVersion = unsafe extern "C" fn(*mut *const c_char, *mut *const c_char);
    /// A C string Wine owns, copied.
    fn text(p: *const c_char) -> Option<String> {
        // SAFETY: Wine's exports return null or a static NUL-terminated
        // string that lives as long as `ntdll`.
        (!p.is_null()).then(|| unsafe { CStr::from_ptr(p) }.to_string_lossy().into_owned())
    }
    let ntdll = HINSTANCE::GetModuleHandle(Some("ntdll.dll")).ok()?;
    let proc = ntdll.GetProcAddress("wine_get_version").ok()?;
    // SAFETY: a non-null `wine_get_version` export of `ntdll` has the
    // signature above (Wine's `ntdll.spec`, `cdecl`).
    let get: GetVersion =
        unsafe { std::mem::transmute::<*const std::ffi::c_void, GetVersion>(proc) };
    // SAFETY: it takes nothing and returns a static string.
    let version = text(unsafe { get() })?;
    let host = ntdll
        .GetProcAddress("wine_get_host_version")
        .ok()
        .and_then(|proc| {
            // SAFETY: as above, `wine_get_host_version`'s signature.
            let get: GetHostVersion =
                unsafe { std::mem::transmute::<*const std::ffi::c_void, GetHostVersion>(proc) };
            let (mut system, mut release) = (std::ptr::null(), std::ptr::null());
            // SAFETY: two live out-pointers; Wine writes static strings to them.
            unsafe { get(&raw mut system, &raw mut release) };
            Some((text(system)?, text(release)?))
        });
    Some(Wine { version, host })
}

#[cfg(not(windows))]
const fn wine() -> Option<Wine> {
    None
}

#[cfg(test)]
mod tests {
    use super::super::super::WorldUi;

    fn u(s: &str) -> Vec<u16> {
        s.encode_utf16().collect()
    }

    /// `/version` writes three local lines and sends nothing: the client's
    /// line and Eden's version (the Options window's own), then
    /// GWToolbox's operating-system line. Fails when the OS line is dropped.
    #[test]
    fn version_writes_three_local_lines_and_sends_nothing() {
        let mut ui = WorldUi::default();
        let before = ui.chat.queued();
        assert!(ui.chat_command(&u("/version")));
        assert_eq!(ui.chat.queued(), before + 3);
        assert!(ui.take_requests().is_empty(), "nothing sent");
        let [client, eden, os] = super::version_lines();
        assert_eq!(
            client,
            eden_base::version::client_line(eden_feeds::options::client_build())
        );
        assert_eq!(eden, crate::version::eden_version());
        assert!(
            os.starts_with(eden_client::qol::version_cmd::OS_PREFIX),
            "{os}"
        );
        // This machine answers RtlGetVersion: a numbered Windows line.
        #[cfg(windows)]
        assert!(os.contains(" build "), "{os}");
    }
}
