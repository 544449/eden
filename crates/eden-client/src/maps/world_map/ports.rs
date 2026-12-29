//! The port list of `world`: the ports a landmark's info panel lists, and the
//! list whose emptiness the tag pass tests for landmark zones
//! ([`super::TagEnvironment::has_ports`]).
//!
//! [`CHAPTER_PORTS`] is the client's own table.
//!
//! ```text
//! observer → empty
//! not prebuilt: for chapter n = 5 .. 1 with (1 << n) & chapterMaskPvm:
//!                   port = the chapter's port; push if it has one and it is unlocked
//!               then, if anything was pushed, push chapter 0's port (no unlock test)
//! prebuilt: push chapter 0's port unless world == 3
//! then, if a port's world is Embark Beach's (0x359) and 0x359 is unlocked, push 0x359
//! ```
//!
//! | Rule |
//! |---|
//! | The order above |
//! | The chapters' ports: [`CHAPTER_PORTS`] (7 chapters; a chapter with no port stores the mission table's row count, Eden's `None`) |
//! | The tests are: prebuilt, the PvM chapter mask, observer |
//!
//! **OURS:** Eden has no chapter mask (the
//! account's campaigns): [`ALL_CHAPTERS`] stands in, so the unlock bits alone
//! decide. Eden never observes and is never prebuilt.

use super::zone::ZoneMapData;

/// Each chapter's port (its outpost's map id), by chapter; `None`: the
/// chapter has none.
pub const CHAPTER_PORTS: [Option<u32>; 7] = [
    Some(248),
    Some(55),
    Some(194),
    Some(449),
    None,
    None,
    Some(883),
];
/// The last chapter the port loop tests (module docs: `n = 5 .. 1`).
const LAST_LISTED_CHAPTER: usize = 5;
/// The zone added after the chapter ports (`0x359`).
pub const EMBARK_BEACH: u32 = 0x359;
/// Every chapter bit the loop tests (`1 << n`, `n = 1..=5`): Eden's stand-in
/// for the account's chapter mask (module docs).
pub const ALL_CHAPTERS: u32 = 0x3e;
/// The world in which a prebuilt character gets no chapter-0 port.
const WORLD_PREBUILT_NONE: u32 = 3;

/// The session inputs of [`port_list`].
#[derive(Clone, Copy, Debug)]
pub struct PortInputs<'a> {
    /// Whether the player observes.
    pub observer: bool,
    /// Whether the player is prebuilt.
    pub prebuilt: bool,
    /// The PvM chapter mask.
    pub chapters: u32,
    /// The unlocked bits by `EMission` (`StoC 148`); past the end is locked.
    pub unlocked: &'a [bool],
}

/// The port list of `world` (module docs).
#[must_use]
pub fn port_list(zones: &[ZoneMapData], world: u32, inputs: &PortInputs<'_>) -> Vec<u32> {
    let mut out = Vec::new();
    if inputs.observer {
        return out;
    }
    let unlocked = |m: u32| {
        usize::try_from(m)
            .ok()
            .and_then(|i| inputs.unlocked.get(i))
            .copied()
            .unwrap_or(false)
    };
    let [first, ..] = CHAPTER_PORTS;
    if inputs.prebuilt {
        if world != WORLD_PREBUILT_NONE
            && let Some(first) = first
        {
            out.push(first);
        }
    } else {
        let listed = CHAPTER_PORTS
            .iter()
            .enumerate()
            .take(LAST_LISTED_CHAPTER.saturating_add(1))
            .skip(1)
            .rev();
        for (n, &port) in listed {
            let bit = 1u32.checked_shl(u32::try_from(n).unwrap_or(u32::MAX));
            if let Some(port) = port
                && bit.is_some_and(|b| b & inputs.chapters != 0)
                && unlocked(port)
            {
                out.push(port);
            }
        }
        if !out.is_empty()
            && let Some(first) = first
        {
            out.push(first);
        }
    }
    let world_of = |m: u32| zones.get(usize::try_from(m).ok()?).map(|z| z.world);
    let beach = world_of(EMBARK_BEACH);
    if beach.is_some() && out.iter().any(|&m| world_of(m) == beach) && unlocked(EMBARK_BEACH) {
        out.push(EMBARK_BEACH);
    }
    out
}

#[cfg(test)]
mod tests {
    use super::{CHAPTER_PORTS, PortInputs, port_list};

    /// Chapters 5 .. 1 in that order, those without a port skipped, then
    /// chapter 0's; the seventh chapter's port is outside the loop even with
    /// its mask bit set; a prebuilt character gets chapter 0's alone.
    #[test]
    fn the_port_list_walks_chapters_five_to_one_then_zero() {
        let unlocked = vec![true; 1000];
        let mut inputs = PortInputs {
            observer: false,
            prebuilt: false,
            chapters: 0x7e,
            unlocked: &unlocked,
        };
        let port = |n: usize| CHAPTER_PORTS.get(n).copied().flatten().unwrap_or_default();
        assert_eq!(
            port_list(&[], 0, &inputs),
            [port(3), port(2), port(1), port(0)]
        );
        assert!(CHAPTER_PORTS[4].is_none() && CHAPTER_PORTS[5].is_none());
        assert!(!port_list(&[], 0, &inputs).contains(&port(6)));
        inputs.prebuilt = true;
        assert_eq!(port_list(&[], 0, &inputs), [port(0)]);
        inputs.observer = true;
        assert_eq!(port_list(&[], 0, &inputs), []);
    }
}
