//! GWToolbox's Ctrl+click prints to team chat — the lines and
//! the send queue (`origin/dev` `e5189c58c`). Each **sends** (`CtoS 100`,
//! `'#'`, the player's own click), behind its switch.
//!
//! | here | GWToolbox |
//! |---|---|
//! | [`health_line`] | `HealthWidget::Draw` 251–262: `"{}'s health is {} of {} ({:.0f}%)."`, the name decoded, `(int)(hp * max_hp)` |
//! | [`damage_line`] | `PartyDamage::WriteDamageOf` 230–288 (a click's rank is the row's place, `Draw` 797), `"#%2d ~ %ls %ls ~ Dmg: %3.2f%% (%d)"` with `" ~ Heal: %3.2f%% (%d)"` when `show_healing` and healing, the professions' acronyms `"P/S"` |
//! | [`skill_line`] | `PartyStatisticsWindow` `GetSkillString` 152–159: `"%ls used %ls %d time."` / `"… times."` |
//! | [`TeamQueue`] | the windows' `send_queue` / `chat_queue`: one line per 600 ms (`Update`, `TIMER_DIFF(send_timer) > 600`) |
//!
//! Source: formats transcribed from GWToolbox++ `HealthWidget.cpp`,
//! `PartyDamage.cpp`, `PartyStatisticsWindow.cpp`.

use std::collections::VecDeque;

/// `TIMER_DIFF(send_timer) > 600`.
pub const SEND_GAP_MS: u64 = 600;
/// OURS: the most lines waiting (a party's skills, a few times over).
pub const MAX_QUEUED: usize = 64;

/// `"{name}'s health is {hp} of {max} ({pct:.0f}%)."`; `fraction` is the
/// target's health fraction, `max` its maximum.
#[must_use]
pub fn health_line(name: &str, fraction: f32, max: u32) -> String {
    #[allow(
        clippy::cast_possible_truncation,
        clippy::cast_sign_loss,
        clippy::cast_precision_loss,
        reason = "GWToolbox's static_cast<int>(hp * max_hp)"
    )]
    let current = (fraction * max as f32) as u32;
    format!(
        "{name}'s health is {current} of {max} ({:.0}%).",
        fraction * 100.0
    )
}

/// One member's damage (and healing) for [`damage_line`].
#[derive(Clone, Debug, PartialEq)]
pub struct DamageEntry {
    /// The rank (a click's: the row's place, `WriteDamageOf(i, i + 1)`).
    pub rank: u32,
    /// `"P/S"` from the professions' acronyms; empty without them.
    pub professions: String,
    /// The decoded name.
    pub name: String,
    /// Damage dealt and its share of the party's, percent.
    pub damage: (u32, f32),
    /// Healing done and its share, percent; `None` unless `show_healing`.
    pub healing: Option<(u32, f32)>,
}

/// `WriteDamageOf`'s line; `None` with neither damage nor healing, or no
/// name (GWToolbox returns).
#[must_use]
pub fn damage_line(e: &DamageEntry) -> Option<String> {
    let healing = e.healing.filter(|h| h.0 > 0);
    if (e.damage.0 == 0 && healing.is_none()) || e.name.is_empty() {
        return None;
    }
    let head = format!("#{:>2} ~ {} {}", e.rank, e.professions, e.name);
    let dmg = format!("Dmg: {:>3.2}% ({})", e.damage.1, e.damage.0);
    Some(match healing {
        Some((h, share)) if e.damage.0 > 0 => {
            format!("{head} ~ {dmg} ~ Heal: {share:>3.2}% ({h})")
        }
        Some((h, share)) => format!("{head} ~ Heal: {share:>3.2}% ({h})"),
        None => format!("{head} ~ {dmg}"),
    })
}

/// `GetSkillString`: `"{name} used {skill} {n} time."` (`times` past one).
#[must_use]
pub fn skill_line(name: &str, skill: &str, count: u32) -> String {
    let unit = if count == 1 { "time" } else { "times" };
    format!("{name} used {skill} {count} {unit}.")
}

/// The lines waiting to go to team chat, one per [`SEND_GAP_MS`].
#[derive(Clone, Debug, Default)]
pub struct TeamQueue {
    lines: VecDeque<String>,
    last_sent_ms: Option<u64>,
}

impl TeamQueue {
    /// Queues `line` (past [`MAX_QUEUED`] the oldest goes).
    pub fn push(&mut self, line: String) {
        if self.lines.len() >= MAX_QUEUED {
            self.lines.pop_front();
        }
        self.lines.push_back(line);
    }

    /// Every queued line dropped (`Build::Update` empties its
    /// `send_queue` while the map loads).
    pub fn clear(&mut self) {
        self.lines.clear();
    }

    /// The next line to send at `now_ms`, if one waits and the gap passed.
    pub fn next(&mut self, now_ms: u64) -> Option<String> {
        if self
            .last_sent_ms
            .is_some_and(|t| now_ms.saturating_sub(t) <= SEND_GAP_MS)
        {
            return None;
        }
        let line = self.lines.pop_front()?;
        self.last_sent_ms = Some(now_ms);
        Some(line)
    }
}

#[cfg(test)]
mod tests {
    use super::{DamageEntry, TeamQueue, damage_line, health_line, skill_line};

    /// GWToolbox's formats: the health line, the damage line with and
    /// without healing, the skill line's plural. Fails when `%2d`'s width is
    /// dropped.
    #[test]
    fn the_lines_follow_gwtoolboxs_formats() {
        assert_eq!(
            health_line("Bone Fiend", 0.5, 480),
            "Bone Fiend's health is 240 of 480 (50%)."
        );
        let e = DamageEntry {
            rank: 2,
            professions: "W/Mo".to_owned(),
            name: "Ann".to_owned(),
            damage: (1234, 45.678),
            healing: None,
        };
        assert_eq!(
            damage_line(&e).as_deref(),
            Some("# 2 ~ W/Mo Ann ~ Dmg: 45.68% (1234)")
        );
        let healed = DamageEntry {
            healing: Some((50, 100.0)),
            ..e.clone()
        };
        assert_eq!(
            damage_line(&healed).as_deref(),
            Some("# 2 ~ W/Mo Ann ~ Dmg: 45.68% (1234) ~ Heal: 100.00% (50)")
        );
        let none = DamageEntry {
            damage: (0, 0.0),
            ..e
        };
        assert_eq!(damage_line(&none), None);
        assert_eq!(
            skill_line("Ann", "Healing Breeze", 1),
            "Ann used Healing Breeze 1 time."
        );
        assert_eq!(
            skill_line("Ann", "Healing Breeze", 3),
            "Ann used Healing Breeze 3 times."
        );
    }

    /// One line per 600 ms, oldest first. Fails when the gap check is dropped.
    #[test]
    fn the_queue_sends_one_line_per_gap() {
        let mut q = TeamQueue::default();
        q.push("a".to_owned());
        q.push("b".to_owned());
        assert_eq!(q.next(1000).as_deref(), Some("a"));
        assert_eq!(q.next(1500), None);
        assert_eq!(q.next(1601).as_deref(), Some("b"));
        assert_eq!(q.next(5000), None);
        // A map load drops what waits.
        q.push("c".to_owned());
        q.clear();
        assert_eq!(q.next(9000), None);
    }
}
