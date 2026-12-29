//! GWToolbox's blocked in-game sounds and sound log
//! (`Modules/AudioSettings.cpp`, `origin/dev` `090f4ef59`). **OURS** in
//! Eden (an Eden feature ported from GWToolbox).
//!
//! | Here | GWToolbox |
//! |---|---|
//! | [`SoundBlock::allows`] | `PlayAudioInternal` (88–119): a sound whose file is in `blocked_sounds` is not played; `OnPlaySound` (121–129) logs each file once while the log is on, blocked or not |
//! | [`SoundBlock::set_log`] | `log_sounds = CollapsingHeader("In-Game Sound Log")`, the log cleared while it is closed (353–363) |
//!
//! GWToolbox hooks the client's sound play; Eden checks
//! [`crate::SoundEngine::play`] and `play_3d`, its play. Not ported: the music
//! log and blocking a music file (`OnPlayMusicFromSoundScript`, 69–84: Eden's
//! music director picks its files elsewhere), the "Play" button
//! (`force_play_sound`), and `BlockSoundForMs` (`QuestModule`'s two quest
//! sounds).
//!
//! Source: behaviour from GWToolbox++ `AudioSettings.cpp`.

use std::collections::BTreeSet;

/// The most files the log keeps (**OURS**; GWToolbox's grows).
pub const MAX_LOGGED: usize = 256;

/// The blocked files and the log.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct SoundBlock {
    blocked: BTreeSet<u32>,
    /// The files played since the log was turned on, first play first.
    log: Option<Vec<u32>>,
}

impl SoundBlock {
    /// The blocked files replaced.
    pub fn set_blocked(&mut self, blocked: BTreeSet<u32>) {
        self.blocked = blocked;
    }

    /// The blocked files.
    #[must_use]
    pub const fn blocked(&self) -> &BTreeSet<u32> {
        &self.blocked
    }

    /// The log on, or off and cleared.
    pub fn set_log(&mut self, on: bool) {
        match (on, self.log.is_some()) {
            (true, false) => self.log = Some(Vec::new()),
            (false, true) => self.log = None,
            _ => {}
        }
    }

    /// The files logged (empty while off).
    #[must_use]
    pub fn logged(&self) -> &[u32] {
        self.log.as_deref().unwrap_or_default()
    }

    /// "Clear Logged Sounds".
    pub fn clear_log(&mut self) {
        if let Some(log) = self.log.as_mut() {
            log.clear();
        }
    }

    /// Whether the file may play: logged (once) while the log is on; `false` when
    /// the file is blocked.
    pub fn allows(&mut self, file_id: u32) -> bool {
        if let Some(log) = self.log.as_mut()
            && log.len() < MAX_LOGGED
            && !log.contains(&file_id)
        {
            log.push(file_id);
        }
        !self.blocked.contains(&file_id)
    }
}

#[cfg(test)]
mod tests {
    use super::{MAX_LOGGED, SoundBlock};

    /// A blocked file is refused, another played; the log keeps each file
    /// once, blocked ones too, only while on, and is cleared when turned
    /// off. Catches a block ignored, a log while off, or duplicates.
    #[test]
    fn a_blocked_sound_is_refused_and_the_log_follows_its_switch() {
        let mut b = SoundBlock::default();
        assert!(b.allows(7));
        assert!(b.logged().is_empty(), "off by default");
        b.set_blocked([7].into());
        assert!(!b.allows(7));
        assert!(b.allows(8));
        b.set_log(true);
        for f in [7, 8, 7] {
            let _ = b.allows(f);
        }
        assert_eq!(b.logged(), [7, 8]);
        b.clear_log();
        assert_eq!(b.logged(), []);
        let _ = b.allows(9);
        b.set_log(false);
        b.set_log(true);
        assert!(b.logged().is_empty(), "cleared while off");
        for f in 0..2000 {
            let _ = b.allows(f);
        }
        assert_eq!(b.logged().len(), MAX_LOGGED);
    }
}
