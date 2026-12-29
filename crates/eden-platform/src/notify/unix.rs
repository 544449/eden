//! Linux and the BSDs: `notify-send` (libnotify's tool, which calls
//! `org.freedesktop.Notifications.Notify` on the session bus), spawned when
//! it is on `PATH`. The children are reaped at the next notification and
//! when the backend drops, so none is left a zombie.

use std::path::{Path, PathBuf};
use std::process::{Child, Command, Stdio};

use super::{Capability, NotifyBackend, NotifyError, Unsupported};

/// The tool's name.
const TOOL: &str = "notify-send";
/// The application name it reports.
const APP: &str = "--app-name=Eden";

/// The `notify-send` backend.
#[derive(Debug)]
pub(super) struct NotifySend {
    tool: Option<PathBuf>,
    children: Vec<Child>,
}

impl NotifySend {
    /// The tool found on `PATH`, if any.
    pub(super) fn from_path() -> Self {
        let path = std::env::var_os("PATH").unwrap_or_default();
        Self {
            tool: super::find_in_path(TOOL, &path),
            children: Vec::new(),
        }
    }

    /// Reaps the finished children; the first that failed (no notification
    /// daemon, no session bus) is returned, so the failure is not silent.
    fn reap(&mut self) -> Option<std::process::ExitStatus> {
        let mut failed = None;
        self.children.retain_mut(|c| match c.try_wait() {
            Ok(None) => true,
            Ok(Some(status)) => {
                if !status.success() {
                    failed = failed.or(Some(status));
                }
                false
            }
            Err(_) => false,
        });
        failed
    }
}

impl NotifyBackend for NotifySend {
    fn capability(&self) -> Capability {
        if self.tool.is_some() {
            Capability::Supported
        } else {
            Capability::Unsupported(Unsupported::NoNotifySend)
        }
    }

    fn show(&mut self, title: &str, body: &str) -> Result<(), NotifyError> {
        let failed = self.reap();
        let Some(tool) = self.tool.as_deref() else {
            return Err(NotifyError::Unsupported(Unsupported::NoNotifySend));
        };
        let child = command(tool, title, body)
            .spawn()
            .map_err(|e| NotifyError::Failed(e.to_string()))?;
        self.children.push(child);
        // This one was sent; an earlier one's failure is still reported.
        match failed {
            Some(status) => Err(NotifyError::Failed(format!("{TOOL} {status}"))),
            None => Ok(()),
        }
    }
}

/// `notify-send --app-name=Eden -- title body`: `--` keeps a title that
/// starts with `-` from reading as an option. The daemon reads the body as
/// markup, so it goes escaped.
fn command(tool: &Path, title: &str, body: &str) -> Command {
    let mut command = Command::new(tool);
    command
        .arg(APP)
        .arg("--")
        .arg(title)
        .arg(super::escape_markup(body))
        .stdin(Stdio::null())
        .stdout(Stdio::null())
        .stderr(Stdio::null());
    command
}

impl Drop for NotifySend {
    fn drop(&mut self) {
        for child in &mut self.children {
            let _ = child.wait();
        }
    }
}

#[cfg(test)]
mod tests {
    use super::{APP, command};

    /// The arguments, the body escaped and the title not. Nothing is
    /// spawned. Catches a body passed as it came.
    #[test]
    fn the_tool_s_body_is_escaped() {
        let command = command(std::path::Path::new("tool"), "<t>", "<b>&");
        let args: Vec<_> = command.get_args().collect();
        assert_eq!(args, [APP, "--", "<t>", "&lt;b&gt;&amp;"]);
    }
}
