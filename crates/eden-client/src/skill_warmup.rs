//! The client's cast bar, and GWToolbox's `remove_min_skill_warmup_duration`
//! (`GameSettings.cpp` 1505, 1933–1936; `.h` 122, off).
//!
//! | here | the client |
//! |---|---|
//! | [`SkillWarmup::apply`] `Warmup` | a cast of the controlled agent longer than 1.5 s: a row with the next key, the skill and the duration, on a new top layer, fading in over 1 s |
//! | `Executed` | the newest row finishes and fades out over 1 s; the key moves on |
//! | `Interrupted` | the newest row is interrupted with a 2 s fade out (Assumed: then the key moves on as after `Executed`) |
//! | [`SkillWarmup::advance`] | the fill ran out: a 1 s fade out |
//!
//! GWToolbox removes the `> 1.5` compare: every warmup of the controlled agent
//! shows ([`SkillWarmup::apply`]'s `no_minimum`).
//!
//! **OURS**: with [`CROSSFADE`]
//! off (the default) a new cast replaces every row at once, at full opacity
//! (no fade in, older rows gone). The END of a cast keeps the client's fades:
//! execute 1 s, interrupt 2 s, a finished fill 1 s. The client's crossfade
//! stays behind the switch.
//!
//! Source: GWToolbox's behaviour.

use std::collections::BTreeMap;

use crate::casting::{SkillUsage, UsageEntry};

/// The display threshold, seconds.
pub const MIN_DURATION: f32 = 1.5;
/// A row's fade in, seconds.
pub const FADE_IN: f32 = 1.0;
/// The fade out after an execute or a finished fill, seconds.
pub const FADE_OUT: f32 = 1.0;
/// The fade out after an interrupt, seconds.
pub const FADE_OUT_INTERRUPTED: f32 = 2.0;
/// The first key.
pub const KEY_FIRST: u32 = 0x100_0000;
/// The key that wraps back to [`KEY_FIRST`].
pub const KEY_WRAP: u32 = 0x1FF_FFFF;
/// The client's crossfade on a new cast; off: OURS, a new cast shows at once.
/// The end-of-cast fades run either way.
pub const CROSSFADE: bool = false;

/// One row.
#[derive(Clone, Copy, Debug, PartialEq)]
struct Row {
    entry: UsageEntry,
    layer: u64,
    created: f64,
    /// The fade out: its start and length.
    fade: Option<(f64, f32)>,
}

/// The skill warmup: the rows by key.
#[derive(Clone, Debug, PartialEq)]
pub struct SkillWarmup {
    next_key: u32,
    next_layer: u64,
    rows: BTreeMap<u32, Row>,
    /// The client's fades ([`CROSSFADE`]).
    crossfade: bool,
}

impl Default for SkillWarmup {
    fn default() -> Self {
        Self::with_crossfade(CROSSFADE)
    }
}

/// `++key`, wrapping at [`KEY_WRAP`].
const fn bump(key: u32) -> u32 {
    let next = key.wrapping_add(1);
    if next >= KEY_WRAP { KEY_FIRST } else { next }
}

impl SkillWarmup {
    /// An empty bar with the client's fades on or off ([`CROSSFADE`]).
    #[must_use]
    pub const fn with_crossfade(crossfade: bool) -> Self {
        Self {
            next_key: KEY_FIRST,
            next_layer: 0,
            rows: BTreeMap::new(),
            crossfade,
        }
    }

    /// One message at `now`; `controlled` is the controlled agent, `no_minimum`
    /// GWToolbox's switch.
    #[allow(
        clippy::neg_cmp_op_on_partial_ord,
        reason = "a NaN duration is below the minimum"
    )]
    pub fn apply(
        &mut self,
        usage: SkillUsage,
        controlled: Option<u32>,
        now: f64,
        no_minimum: bool,
    ) {
        if Some(usage.agent()) != controlled {
            return;
        }
        match usage {
            SkillUsage::Warmup {
                skill, duration, ..
            } => {
                if !no_minimum && !(duration > MIN_DURATION) {
                    return;
                }
                if !self.crossfade {
                    self.rows.clear();
                }
                self.next_key = bump(self.next_key);
                let layer = self.next_layer;
                self.next_layer = self.next_layer.wrapping_add(1);
                self.rows.insert(
                    self.next_key,
                    Row {
                        entry: UsageEntry::warmup(skill, duration, now),
                        layer,
                        created: now,
                        fade: None,
                    },
                );
            }
            SkillUsage::Executed { .. } | SkillUsage::Interrupted { .. } => {
                let executed = matches!(usage, SkillUsage::Executed { .. });
                if let Some(r) = self.rows.get_mut(&self.next_key) {
                    if executed {
                        r.entry.execute(now);
                        r.fade = Some((now, FADE_OUT));
                    } else {
                        r.entry.interrupt(now);
                        r.fade = Some((now, FADE_OUT_INTERRUPTED));
                    }
                }
                self.next_key = bump(self.next_key);
            }
            SkillUsage::Used { .. } => {}
        }
    }

    /// Each frame: a row whose fill ran out fades; faded rows go.
    pub fn advance(&mut self, now: f64) {
        for r in self.rows.values_mut() {
            if r.fade.is_none() && r.entry.fraction(now) >= 1.0 {
                r.fade = Some((now, FADE_OUT));
            }
        }
        self.rows
            .retain(|_, r| r.fade.is_none_or(|(at, len)| now < at + f64::from(len)));
    }

    /// The rows at `now`, the oldest layer first, with their opacity (the fade
    /// in, times the fade out).
    #[must_use]
    pub fn rows(&self, now: f64) -> Vec<(UsageEntry, f32)> {
        let mut v: Vec<&Row> = self.rows.values().collect();
        v.sort_by_key(|r| r.layer);
        v.into_iter()
            .map(|r| {
                #[allow(clippy::cast_possible_truncation, reason = "a frame's seconds")]
                let since = (now - r.created) as f32;
                let fade_in = if self.crossfade {
                    (since / FADE_IN).clamp(0.0, 1.0)
                } else {
                    1.0
                };
                let fade_out = r.fade.map_or(1.0, |(at, len)| {
                    #[allow(clippy::cast_possible_truncation, reason = "a frame's seconds")]
                    let t = (now - at) as f32;
                    (1.0 - t / len).clamp(0.0, 1.0)
                });
                (r.entry, fade_in * fade_out)
            })
            .collect()
    }

    /// Whether any row is up (the window shows).
    #[must_use]
    pub fn is_empty(&self) -> bool {
        self.rows.is_empty()
    }

    /// A new instance: every row goes.
    pub fn clear(&mut self) {
        self.rows.clear();
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::skill::SkillId;

    const ME: u32 = 5;

    fn warmup(agent: u32, duration: f32) -> SkillUsage {
        SkillUsage::Warmup {
            agent,
            skill: SkillId(9),
            duration,
        }
    }

    /// The `> 1.5` filter and the controlled agent: a 1.5 s cast and another
    /// agent's show nothing, a 2 s one a row; GWToolbox's switch drops the
    /// minimum. Fails when the minimum is not applied.
    #[test]
    fn only_the_players_long_casts_show_unless_the_switch() {
        let mut w = SkillWarmup::default();
        w.apply(warmup(ME, 1.5), Some(ME), 0.0, false);
        w.apply(warmup(7, 3.0), Some(ME), 0.0, false);
        assert!(w.is_empty());
        w.apply(warmup(ME, 2.0), Some(ME), 0.0, false);
        assert_eq!(w.rows(0.0).len(), 1);
        let mut g = SkillWarmup::default();
        g.apply(warmup(ME, 0.75), Some(ME), 0.0, true);
        assert_eq!(g.rows(0.0).len(), 1, "no minimum");
    }

    fn interrupted(agent: u32) -> SkillUsage {
        SkillUsage::Interrupted {
            agent,
            skill: SkillId(9),
        }
    }

    /// With [`CROSSFADE`] on: cast A interrupted, then cast B, both show:
    /// A fading out over 2 s, B fading in over 1 s, in one rect (the
    /// client's crossfade).
    #[test]
    fn with_the_crossfade_an_old_cast_fades_under_the_new_one() {
        let mut w = SkillWarmup::with_crossfade(true);
        w.apply(warmup(ME, 3.0), Some(ME), 0.0, false);
        w.apply(interrupted(ME), Some(ME), 1.0, false);
        let b = SkillUsage::Warmup {
            agent: ME,
            skill: SkillId(10),
            duration: 3.0,
        };
        w.apply(b, Some(ME), 1.0, false);
        w.advance(1.5);
        let rows = w.rows(1.5);
        assert_eq!(rows.len(), 2);
        assert_eq!(rows[0].0.skill, SkillId(9));
        assert!((rows[0].1 - 0.75).abs() < 1e-4, "A fading out");
        assert_eq!(rows[1].0.skill, SkillId(10));
        assert!((rows[1].1 - 0.5).abs() < 1e-4, "B fading in");
    }

    /// The default (OURS, [`CROSSFADE`] off): cast A then cast B shows only
    /// B, at full opacity on B's first frame (a fading row goes too); an
    /// interrupt (2 s), an execute (1 s) and a finished fill (1 s) still fade
    /// out as the client. Fails when the default has the crossfade: A still
    /// shows and B is at 0.
    #[test]
    fn a_new_cast_shows_at_once_and_an_ended_cast_fades() {
        let mut w = SkillWarmup::default();
        w.apply(warmup(ME, 3.0), Some(ME), 0.0, false);
        assert!((w.rows(0.0)[0].1 - 1.0).abs() < 1e-6, "no fade in");
        let b = SkillUsage::Warmup {
            agent: ME,
            skill: SkillId(10),
            duration: 3.0,
        };
        w.apply(b, Some(ME), 1.0, false);
        w.advance(1.0);
        let rows = w.rows(1.0);
        assert_eq!(rows.len(), 1, "A gone");
        assert_eq!(rows[0].0.skill, SkillId(10));
        assert!((rows[0].1 - 1.0).abs() < 1e-6, "B at full opacity");
        w.apply(interrupted(ME), Some(ME), 1.5, false);
        w.advance(2.5);
        assert!(
            (w.rows(2.5)[0].1 - 0.5).abs() < 1e-4,
            "1 s into the 2 s interrupt fade"
        );
        w.advance(3.5);
        assert!(w.is_empty(), "the interrupt fade ended");
        w.apply(warmup(ME, 2.0), Some(ME), 10.0, false);
        let executed = SkillUsage::Executed {
            agent: ME,
            skill: SkillId(9),
        };
        w.apply(executed, Some(ME), 11.0, false);
        w.advance(11.5);
        assert!(
            (w.rows(11.5)[0].1 - 0.5).abs() < 1e-4,
            "the execute fades over 1 s"
        );
        let c = SkillUsage::Warmup {
            agent: ME,
            skill: SkillId(11),
            duration: 3.0,
        };
        w.apply(c, Some(ME), 11.5, false);
        let rows = w.rows(11.5);
        assert_eq!(rows.len(), 1, "a new cast clears a fading row at once");
        assert!((rows[0].1 - 1.0).abs() < 1e-6);
        w.clear();
        w.apply(warmup(ME, 2.0), Some(ME), 20.0, false);
        w.advance(22.0);
        w.advance(22.5);
        assert!(
            (w.rows(22.5)[0].1 - 0.5).abs() < 1e-4,
            "the finished fill fades"
        );
        w.advance(23.0);
        assert!(w.is_empty());
    }
}
