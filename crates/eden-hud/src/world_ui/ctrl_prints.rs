//! The world's half of GWToolbox's Ctrl+click prints
//! (`eden_client::qol::ctrl_prints`): a click leaves a print whose names
//! (string keys) the string tables decode; once all have landed the line is
//! composed and queued, and the queue **sends** one line per 600 ms to team
//! chat (`CtoS 100`, a typed `#` line), never while loading. A name that
//! fails to decode drops its print.
//!
//! Eden-original glue; the formats are `ctrl_prints`'.

use std::time::Instant;

use eden_client::agent_text::filter::MissionMap;
use eden_client::chat::{ChatTab, compose};
use eden_client::options::{EdenPref, PrefId};
use eden_client::qol::ctrl_prints::{DamageEntry, TeamQueue, damage_line, health_line, skill_line};
use eden_client::ui_strings::StringKey;
use eden_ui::game::strings::{StringState, plain_text};
use eden_ui::game::{Notify, Resources};

use super::{WorldRequest, WorldUi};

/// One print waiting for its names.
#[derive(Clone, Debug)]
pub(super) enum Print {
    /// `HealthWidget`: the target's name, health fraction and maximum.
    Health {
        name: StringKey,
        fraction: f32,
        max: u32,
    },
    /// `PartyDamage::WriteDamageOf`: the line's numbers, the name and the
    /// two professions' acronyms (`None`: no professions known).
    Damage {
        entry: DamageEntry,
        name: StringKey,
        professions: Option<[StringKey; 2]>,
    },
    /// `GetSkillString`: the member's name, the skill's, the count.
    Skill {
        name: StringKey,
        skill: StringKey,
        count: u32,
    },
}

/// The prints and the send queue.
#[derive(Debug)]
pub(super) struct CtrlPrints {
    pending: Vec<Print>,
    queue: TeamQueue,
    epoch: Instant,
}

impl Default for CtrlPrints {
    fn default() -> Self {
        Self {
            pending: Vec::new(),
            queue: TeamQueue::default(),
            epoch: Instant::now(),
        }
    }
}

/// A key's text: `Ok(None)` while it decodes, `Err` when it failed.
fn text(res: &mut Resources, key: StringKey) -> Result<Option<String>, ()> {
    match res.strings().get(key) {
        StringState::Ready(t) => Ok(Some(plain_text(&t))),
        StringState::Pending => Ok(None),
        StringState::Failed(_) => Err(()),
    }
}

/// What a print is this frame.
enum Outcome {
    /// A name still decodes.
    Waiting,
    /// Its line.
    Line(String),
    /// Nothing to send (a name failed, no damage): dropped.
    Spent,
}

impl Print {
    /// The line once every name landed.
    fn line(&self, res: &mut Resources) -> Outcome {
        self.try_line(res).map_or(Outcome::Spent, |l| match l {
            None => Outcome::Waiting,
            Some(Some(line)) => Outcome::Line(line),
            Some(None) => Outcome::Spent,
        })
    }

    #[allow(clippy::option_option, reason = "waiting / spent / a line")]
    fn try_line(&self, res: &mut Resources) -> Result<Option<Option<String>>, ()> {
        Ok(match self {
            Self::Health {
                name,
                fraction,
                max,
            } => text(res, *name)?.map(|n| Some(health_line(&n, *fraction, *max))),
            Self::Damage {
                entry,
                name,
                professions,
            } => {
                let profs = match professions {
                    Some([p, s]) => match (text(res, *p)?, text(res, *s)?) {
                        (Some(p), Some(s)) => Some(format!("{p}/{s}")),
                        _ => None,
                    },
                    None => Some(String::new()),
                };
                match (text(res, *name)?, profs) {
                    (Some(n), Some(p)) => Some(damage_line(&DamageEntry {
                        name: n,
                        professions: p,
                        ..entry.clone()
                    })),
                    _ => None,
                }
            }
            Self::Skill { name, skill, count } => match (text(res, *name)?, text(res, *skill)?) {
                (Some(n), Some(s)) => Some(Some(skill_line(&n, &s, *count))),
                _ => None,
            },
        })
    }
}

impl WorldUi {
    /// The four widgets' Ctrl+clicks: the Timer's, the damage meter's, the
    /// skill statistics', the Health widget's (`HealthWidget::Draw` 251–262:
    /// the target's line). Whether `n` was one of theirs.
    pub(super) fn ctrl_prints_click(&mut self, tree: &mut eden_ui::game::Tree, n: Notify) -> bool {
        if self.timers_timer_click(n)
            || self.damage_click(tree, n)
            || self.skill_stats_click(tree, n)
        {
            return true;
        }
        let Some(target) = self.qol_health_click(n) else {
            return false;
        };
        let on = self
            .options
            .prefs()
            .get(PrefId::Eden(EdenPref::HealthClickPrint))
            != 0;
        if on
            && self.alert_held()
            && let Some((agent, fraction, max)) = target
            && let Some(name) = self.party_host.name_of(agent)
        {
            self.ctrl_print(Print::Health {
                name,
                fraction,
                max,
            });
        }
        true
    }

    /// A click's print (the caller checked Ctrl and the switch).
    /// `line` into the team-chat send queue (one line
    /// per 600 ms, GWToolbox's `Build::EnqueueSend`).
    pub(in crate::world_ui) fn team_send(&mut self, line: String) {
        self.ctrl_prints.queue.push(line);
    }

    pub(super) fn ctrl_print(&mut self, print: Print) {
        self.ctrl_prints.pending.push(print);
    }

    /// Each frame: the prints whose names landed into the queue, then one
    /// line out when the gap passed (not while loading).
    pub(super) fn ctrl_prints_frame(&mut self, res: &mut Resources) {
        let mut waiting = Vec::new();
        for print in std::mem::take(&mut self.ctrl_prints.pending) {
            match print.line(res) {
                Outcome::Line(line) => self.ctrl_prints.queue.push(line),
                Outcome::Waiting => waiting.push(print),
                Outcome::Spent => tracing::info!("ctrl+click print: nothing to send, dropped"),
            }
        }
        self.ctrl_prints.pending = waiting;
        if matches!(self.name_context.map, None | Some(MissionMap::Loading)) {
            // A map load drops what waits (GWToolbox's `Build::Update`).
            if self.name_context.map == Some(MissionMap::Loading) {
                self.ctrl_prints.queue.clear();
            }
            return;
        }
        let now = u64::try_from(self.ctrl_prints.epoch.elapsed().as_millis()).unwrap_or(u64::MAX);
        let Some(line) = self.ctrl_prints.queue.next(now) else {
            return;
        };
        let typed: Vec<u16> = format!("#{line}").encode_utf16().collect();
        if let Ok(compose::Outgoing::Send { agent, text }) =
            compose::compose(ChatTab::All, &typed, &[], self.selected)
        {
            tracing::info!("ctrl+click print: team chat line (CtoS 100) sent");
            self.requests.push(WorldRequest::Chat { agent, text });
        }
    }
}
