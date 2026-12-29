//! The controlled player's death and resurrection sounds.
//!
//! When the controlled player dies the client plays one sound, and on resurrection
//! another; neither plays while observing.
//!
//! - The two-unit strings are `.dat` file names (`id = n0 + n1 · 0xff00 −
//!   0xff00ff`, as every encoded file name): [`DIED`] and [`RESURRECTED`],
//!   the ids of the client's sound table.
//!
//! Assumed: the sounds follow the controlled agent's status dead bit (`240` / `241`),
//! which is what Eden watches. The first status seen (a join) plays nothing.
//!
//! Eden-original glue around the client's ids.

/// `\x1298\x0104`: the death sound.
pub const DIED: u32 = 265_625;
/// `\x1299\x0104`: the resurrection sound.
pub const RESURRECTED: u32 = 265_626;
/// Both the plays' flags (`0x41`).
pub const FLAGS: u32 = 0x41;

/// The sound for the controlled player's dead bit going from `was` to
/// `now`, when not `observing`: [`DIED`] on a death, [`RESURRECTED`] on a
/// resurrection, nothing otherwise (no change, or `was` unknown).
#[must_use]
pub fn on_status(was: Option<bool>, now: bool, observing: bool) -> Option<u32> {
    match (was?, now) {
        _ if observing => None,
        (false, true) => Some(DIED),
        (true, false) => Some(RESURRECTED),
        _ => None,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// The ids decode from the client's strings; a death, a resurrection,
    /// no change, the first status and an observer. Fails without the observer
    /// gate.
    #[test]
    fn the_player_hears_its_death_and_resurrection() {
        let decode = |n0: u32, n1: u32| n0 + n1 * 0xff00 - 0x00ff_00ff;
        assert_eq!(decode(0x1298, 0x104), DIED);
        assert_eq!(decode(0x1299, 0x104), RESURRECTED);
        assert_eq!(on_status(Some(false), true, false), Some(DIED));
        assert_eq!(on_status(Some(true), false, false), Some(RESURRECTED));
        assert_eq!(on_status(Some(true), true, false), None);
        assert_eq!(on_status(None, true, false), None, "a join plays nothing");
        assert_eq!(on_status(Some(false), true, true), None, "observing");
    }
}
