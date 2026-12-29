//! The experience bar:
//! `233`/`238` into `eden_client::player_stats::PlayerStats`, flushed once a
//! frame. The client may queue the flush with the agent view's actions; Eden
//! does not model that playback.
//!
//! A level change: the flush posts `0x149ba` on chat channel 10 (into the chat
//! feed, [`XpBarHost::take_lines`]); the flush and `233` set pref flag `0x31`,
//! which the Options model keeps (saved, so the button survives a relog,
//! [`XpBarHost::take_flag`]); the button's click clears it. The button stays
//! until clicked. The label is GWToolbox's progress label while
//! `EdenPref::XpProgressLabel` is on (`eden_client::player_stats::xp_label`).
//!
//! Eden-original glue; the rules are `eden_client::player_stats`'.

use eden_client::player_stats::{
    PlayerStats, STAT_EXPERIENCE, STAT_LEVEL, level_up_line, xp_bar, xp_label,
};
use eden_link::game::ItemMessage;
use eden_ui::game::xp_bar::{XpBar, XpView};
use eden_ui::game::{Notify, Tree};

impl super::HudHost {
    /// [`XpBarHost::take_open_skills`].
    pub fn take_open_skills(&mut self) -> bool {
        self.xp_bar.take_open_skills()
    }

    /// The experience bar's host, for the world UI's tests.
    #[cfg(test)]
    pub(crate) const fn xp_bar_mut(&mut self) -> &mut XpBarHost {
        &mut self.xp_bar
    }
}

/// The bar and its state.
#[allow(clippy::struct_excessive_bools, reason = "independent bar switches")]
#[derive(Debug)]
pub(crate) struct XpBarHost {
    stats: PlayerStats,
    /// A `233` arrived (the bar shows from then).
    known: bool,
    /// Pref flag `0x31`, as the Options model last gave it or this host set it.
    level_up: bool,
    /// A set of pref flag `0x31` to `v` the Options model has not taken yet.
    flag_write: Option<bool>,
    /// The button was clicked, or the mobile interface's bar; the Skills and
    /// Attributes window opens ([`Self::take_open_skills`]).
    open_skills: bool,
    /// New levels whose chat line is not posted yet.
    lines: Vec<u32>,
    /// `EdenPref::XpProgressLabel`.
    progress_label: bool,
    xp: Option<XpBar>,
    /// The observer flag: no `LevelProgress`.
    observing: bool,
}

impl Default for XpBarHost {
    fn default() -> Self {
        Self {
            stats: PlayerStats::default(),
            known: false,
            level_up: false,
            flag_write: None,
            open_skills: false,
            lines: Vec::new(),
            progress_label: true,
            xp: None,
            observing: false,
        }
    }
}

impl XpBarHost {
    /// One link message: the stats.
    pub(crate) fn pump(&mut self, m: &ItemMessage) {
        match *m {
            ItemMessage::PlayerStatInit { values } => {
                self.known = true;
                if self.stats.init(&values).contains(&STAT_LEVEL) {
                    self.set_flag(true);
                }
            }
            ItemMessage::PlayerStatUpdate { stat, delta } => {
                let _ = self.stats.update(stat, delta);
            }
            _ => {}
        }
    }

    /// Every stat's displayed value (the player's stat), once a `233`
    /// arrived (the Hero window's stats and factions).
    pub(crate) fn values(&self) -> Option<[i32; eden_client::player_stats::STATS]> {
        self.known
            .then(|| std::array::from_fn(|i| self.stats.get(i).cast_signed()))
    }

    /// The Options model's flag `0x31` and `EdenPref::XpProgressLabel`,
    /// before [`Self::frame`]; a write not taken yet wins over the flag.
    pub(crate) fn set_prefs(&mut self, level_up: bool, progress_label: bool) {
        self.level_up = self.flag_write.unwrap_or(level_up);
        self.progress_label = progress_label;
    }

    /// The observer flag, before [`Self::frame`].
    pub(crate) const fn set_observing(&mut self, on: bool) {
        self.observing = on;
    }

    /// Pref flag `0x31` set to `on`.
    fn set_flag(&mut self, on: bool) {
        self.level_up = on;
        self.flag_write = Some(on);
    }

    /// The flag write for the Options model, once.
    pub(crate) fn take_flag(&mut self) -> Option<bool> {
        self.flag_write.take()
    }

    /// The level-up lines since the last call, as chat-feed input
    /// (chat channel 10, the system's).
    pub(crate) fn take_lines(&mut self) -> Vec<eden_client::chat::Incoming> {
        use eden_client::chat::{ChatUnits, CommType, Incoming, Sender};
        self.lines
            .drain(..)
            .map(|level| Incoming {
                channel: CommType::Global.wire(),
                sender: Sender::System,
                text: ChatUnits::from_wire(level_up_line(level)),
            })
            .collect()
    }

    /// The level-up button's click: pref flag `0x31` clears and the Skills and
    /// Attributes window is shown (not toggled). `true` when taken.
    pub(crate) fn on_notify(&mut self, notify: Notify) -> bool {
        match (notify, self.xp.as_ref()) {
            (Notify::Activated(id), Some(xp)) if xp.button == id => {
                self.set_flag(false);
                self.open_skills = true;
                true
            }
            // A tap on the bar itself, the mobile interface's only: the same
            // window (there the Hero window's page with the points), shown.
            (Notify::Activated(id), Some(xp)) if xp.bar == id => {
                self.open_skills = true;
                true
            }
            _ => false,
        }
    }

    /// The level-up button, while the bar is up.
    #[cfg(test)]
    pub(crate) fn level_up_button(&self) -> Option<eden_ui::game::FrameId> {
        self.xp.as_ref().map(|x| x.button)
    }

    /// Whether the level-up button asked for the Skills
    /// and Attributes window since the last call.
    pub(crate) fn take_open_skills(&mut self) -> bool {
        std::mem::take(&mut self.open_skills)
    }

    /// One frame: the flush, the bar.
    pub(crate) fn frame(&mut self, tree: &mut Tree, controlled: Option<u32>) {
        if self.stats.flush().contains(&STAT_LEVEL) {
            self.lines.push(self.stats.get(STAT_LEVEL));
            self.set_flag(true);
        }
        if self.observing {
            if let Some(xp) = self.xp.take() {
                xp.close(tree);
            }
        } else if self.known {
            let xp = self.stats.get(STAT_EXPERIENCE);
            let level = self.stats.get(STAT_LEVEL);
            let view = XpView {
                bar: xp_bar(xp),
                level,
                label: xp_label(xp, level, self.progress_label),
                level_up: self.level_up,
                agent: controlled,
            };
            match self.xp.as_mut() {
                Some(xp) => xp.update(tree, &view),
                None => self.xp = Some(XpBar::open(tree, &view)),
            }
        }
    }
}
