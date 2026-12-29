//! Linux: the game pads among `/dev/input/event*` (`evdev` 0.13.2), polled
//! by `EVIOCGKEY` / `EVIOCGABS` each frame as the client polls
//! `XInputGetState` — no event reading, so nothing queues while Eden is not
//! looking. Pads are found by a rescan at most every [`RESCAN`] (hotplug),
//! which opens only the nodes it does not know: opening and closing a device
//! can hold the frame. A pad whose read fails is dropped and its slot frees.
//! A device Eden may not open (no read permission on its node) is not seen,
//! and tried again at the next rescan.
//!
//! Eden-original; no reference-project provenance.

use std::os::unix::fs::DirEntryExt;
use std::path::{Path, PathBuf};
use std::time::{Duration, Instant};

use evdev::{AbsoluteAxisCode, Device, KeyCode};

use super::evdev_map::{AbsAxis, is_gamepad, raw_pad};
use super::{MAX_PADS, PadSource, RawPad};

/// How often the device list is walked again for new pads.
const RESCAN: Duration = Duration::from_secs(2);

/// The pad reader.
#[derive(Default)]
pub(super) struct Evdev {
    pads: [Option<(PathBuf, Device)>; MAX_PADS],
    /// The listed nodes that were opened and are no pads, by inode: another
    /// device under the same name is another inode.
    refused: Vec<u64>,
    scanned: Option<Instant>,
}

/// The event devices listed in `dir`: path and inode.
fn event_nodes(dir: &Path) -> Vec<(PathBuf, u64)> {
    std::fs::read_dir(dir)
        .into_iter()
        .flatten()
        .flatten()
        .filter(|entry| entry.file_name().as_encoded_bytes().starts_with(b"event"))
        .map(|entry| (entry.path(), entry.ino()))
        .collect()
}

impl std::fmt::Debug for Evdev {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("Evdev")
            .field("pads", &self.pads.iter().filter(|p| p.is_some()).count())
            .finish_non_exhaustive()
    }
}

impl Evdev {
    /// New pads into the free slots, at most every [`RESCAN`].
    fn rescan(&mut self) {
        let now = Instant::now();
        if self.scanned.is_some_and(|t| now.duration_since(t) < RESCAN) {
            return;
        }
        self.scanned = Some(now);
        if self.pads.iter().all(Option::is_some) {
            return;
        }
        for (path, inode) in self.unknown(event_nodes(Path::new("/dev/input"))) {
            let Ok(device) = Device::open(&path) else {
                continue;
            };
            let has_key = |code: u16| {
                device
                    .supported_keys()
                    .is_some_and(|k| k.contains(KeyCode(code)))
            };
            let has_abs = |code: u16| {
                device
                    .supported_absolute_axes()
                    .is_some_and(|a| a.contains(AbsoluteAxisCode(code)))
            };
            if !is_gamepad(&has_key, &has_abs) {
                self.refused.push(inode);
                continue;
            }
            let Some(slot) = self.pads.iter_mut().find(|p| p.is_none()) else {
                break;
            };
            *slot = Some((path, device));
        }
    }

    /// The `listed` nodes to open: not a pad in use, not refused before. A
    /// refused node that is no longer listed is forgotten.
    fn unknown(&mut self, mut listed: Vec<(PathBuf, u64)>) -> Vec<(PathBuf, u64)> {
        self.refused
            .retain(|inode| listed.iter().any(|(_, i)| i == inode));
        listed.retain(|(path, inode)| {
            !self.refused.contains(inode)
                && !self.pads.iter().flatten().any(|(known, _)| known == path)
        });
        listed
    }
}

impl PadSource for Evdev {
    fn read(&mut self, index: u8) -> Option<RawPad> {
        if index == 0 {
            self.rescan();
        }
        let slot = self.pads.get_mut(usize::from(index))?;
        let read = slot.as_ref().map(|(_, device)| read_pad(device))?;
        if read.is_none() {
            // Unplugged (or gone unreadable): free the slot.
            *slot = None;
        }
        read
    }
}

/// One pad's state, `None` when either query fails.
fn read_pad(device: &Device) -> Option<RawPad> {
    let keys = device.get_key_state().ok()?;
    let states = device.get_abs_state().ok()?;
    let supported = device.supported_absolute_axes();
    let key_down = |code: u16| keys.contains(KeyCode(code));
    let axis = |code: u16| {
        if !supported.is_some_and(|a| a.contains(AbsoluteAxisCode(code))) {
            return None;
        }
        states.get(usize::from(code)).map(|info| AbsAxis {
            value: info.value,
            min: info.minimum,
            max: info.maximum,
        })
    };
    Some(raw_pad(&key_down, &axis))
}

#[cfg(test)]
mod tests {
    #![allow(clippy::expect_used, reason = "test assertions")]

    use super::{Evdev, event_nodes};

    /// Only the event nodes of a directory are listed; one refused is not
    /// opened again while it is listed, and another device under its name
    /// is. Catches every node opened at each rescan. No device is opened, so a
    /// pad in use is not covered.
    #[test]
    fn a_refused_node_is_not_opened_again() {
        let dir = std::env::temp_dir().join(format!("eden-event-nodes-{}", std::process::id()));
        std::fs::create_dir_all(&dir).expect("a temp dir");
        for name in ["event3", "js0", "mouse1"] {
            std::fs::write(dir.join(name), b"").expect("a file");
        }
        let listed = event_nodes(&dir);
        let _ = std::fs::remove_dir_all(&dir);
        let [(path, inode)] = listed.as_slice() else {
            panic!("not one event node: {listed:?}");
        };
        assert_eq!(*path, dir.join("event3"));

        let mut evdev = Evdev::default();
        assert_eq!(evdev.unknown(listed.clone()), listed);
        evdev.refused.push(*inode);
        assert_eq!(evdev.unknown(listed.clone()), []);
        let other = vec![(path.clone(), inode.wrapping_add(1))];
        assert_eq!(evdev.unknown(other.clone()), other);
        assert!(evdev.refused.is_empty(), "the old node is forgotten");
        assert!(event_nodes(&dir).is_empty(), "no directory, no nodes");
    }
}
