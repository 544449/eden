//! The mission HUD: the link's
//! `ItemMessage::Mission` into `eden_client::mission_hud`'s state, and the
//! three windows (`eden_ui::game::mission`). Wire strings are submitted to the
//! string service once per distinct text.
//!
//! At each map load (every server change) the game clock, the score boxes and
//! the progress bars are cleared.
//!
//! The status window holds the party clock, the tournament's waiting clock and
//! the game clock, in that order ([`ClockView`]); a score box goes to its
//! position's slot.
//!
//! A clock's buttons: the party clock has Cancel when the server's message
//! says so, the game clock when it starts in an outpost (no guild hall) while
//! the leader's party waits to go somewhere, the waiting clock by
//! `eden_client::auto_tourn::Waiting`. Cancel greys and asks the server once
//! (`WorldUi::cmd_enter_cancel`); the clock goes with the server's answer.
//!
//! **Eden's** choices: the party clock is cleared with them; a score or label
//! colour with a zero alpha byte draws white; the goals are shown by the quest
//! log's mission row, not here.
//!
//! Eden-original glue; the rules are `eden_client::mission_hud`'s.

use std::collections::{BTreeMap, BTreeSet};

use eden_client::agent_text::filter::MissionMap;
use eden_client::agent_text::names::wire_name;
use eden_client::auto_tourn::{WaitFacts, Waiting};
use eden_client::mission_hud::{
    Blurbs, CLOCK_HIGHLIGHT, Coded, Goals, MissionClock, PartyWait, ProgressBar, ProgressBars,
    ScoreCreate, ScoreTable, elapsed_short, score_flag,
};
use eden_client::ui_strings::{StringKey, StringService};
use eden_link::game::MissionMessage as M;
use eden_ui::game::mission::{
    CLOCK_GAME, CLOCK_PARTY_WAIT, CLOCK_REDIRECT, ClockButton, ClockPress, ClockView, Panel,
    PanelWindow, Row, ScoreView,
};
use eden_ui::game::{Notify, Resources, Tree};

use super::super::WorldUi;

/// White, opaque.
const WHITE: u32 = 0xffff_ffff;
/// No colour set: the text style's (a zero-alpha colour draws in the
/// style's).
const STYLE_COLOUR: u32 = 0;
/// The most wire strings kept before the cache starts over.
const MAX_TEXTS: usize = 256;
/// The map type whose game clock has no Cancel: a guild hall.
const GUILD_HALL: u32 = 4;

/// What the clocks' buttons depend on besides the server's messages.
#[derive(Clone, Debug, Default)]
pub(crate) struct ClockFacts {
    /// A game clock that starts now has Cancel.
    pub(crate) game_cancel: bool,
    /// The tournament's window is open.
    pub(crate) information_open: bool,
    /// The tournament's waiting clock.
    pub(crate) waiting: Option<Waiting>,
}

/// What a clock's pressed button asks for.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum ClockAction {
    /// The party no longer waits.
    Cancel,
    /// Into this tournament's match.
    Enter(u32),
    /// This tournament's window.
    Information(u32),
}

/// The state and the windows.
#[derive(Debug, Default)]
pub(crate) struct MissionHost {
    goals: Goals,
    blurbs: Blurbs,
    clock: Option<MissionClock>,
    scores: ScoreTable,
    progress: ProgressBars,
    party: PartyWait,
    facts: ClockFacts,
    /// The game clock started, or was set again, since the last frame.
    clock_new: bool,
    /// The game clock has a Cancel button, as when it started.
    clock_cancel: bool,
    /// The clocks whose Cancel was pressed: it stays grey.
    cancelled: BTreeSet<u8>,
    /// The party clock's text while the leader picks a battle; no time.
    selecting: Option<StringKey>,
    texts: BTreeMap<Coded, StringKey>,
    /// Each blurb text's last flags (bit `0x1` = a heading).
    blurb_flags: BTreeMap<Coded, u32>,
    windows: [Option<PanelWindow>; 3],
    last_ms: Option<u64>,
    /// The observer flag: no mission progress panel while set (the blurb and
    /// status windows stay).
    observing: bool,
}

/// A blurb's heading flag.
const BLURB_HEADING: u32 = 0x1;

/// A colour word as `0xAARRGGBB`: white when it carries no alpha.
fn colour(word: u32) -> u32 {
    if word >> 24 == 0 { WHITE } else { word }
}

/// The host clock as the client's `u32` ms tick.
fn tick(now_ms: u64) -> u32 {
    u32::try_from(now_ms & u64::from(u32::MAX)).unwrap_or(0)
}

impl MissionHost {
    /// One message at `now_ms`.
    #[allow(clippy::too_many_lines, reason = "one arm per message, nothing else")]
    pub(crate) fn pump(&mut self, m: &M, now_ms: u64) {
        let t = tick(now_ms);
        match m {
            M::Blurb { text, flags } => {
                if self.blurb_flags.len() >= MAX_TEXTS {
                    self.blurb_flags.clear();
                }
                self.blurb_flags.insert(text.0.clone(), *flags);
                self.blurbs.add(text.0.clone(), *flags, now_ms);
            }
            M::BlurbsClear => self.blurbs.clear(now_ms),
            M::GoalAdd { id, kind, text } => {
                let _ = self.goals.add(*id, *kind, text.0.clone());
            }
            M::GoalComplete { id } => {
                let _ = self.goals.complete(*id);
            }
            M::GoalUpdate { id, text } => {
                let _ = self.goals.update(*id, text.0.clone());
            }
            M::ClockClear => self.clock = None,
            M::ClockRefresh { elapsed_ms } => {
                if let Some(c) = self.clock.as_mut() {
                    self.clock_new |= c.refresh(*elapsed_ms, t);
                }
            }
            M::ClockStart {
                text,
                flags,
                elapsed_ms,
                limit_ms,
            } => {
                self.clock = Some(MissionClock::start(
                    text.0.clone(),
                    *flags,
                    *elapsed_ms,
                    *limit_ms,
                    t,
                ));
                self.clock_new = true;
            }
            M::ClockStop { frozen_ms } => {
                if let Some(c) = self.clock.as_mut() {
                    c.stop(*frozen_ms);
                }
            }
            M::ClockUpdateText { text, bit } => {
                if let Some(c) = self.clock.as_mut() {
                    c.text.clone_from(&text.0);
                    c.flags = (c.flags & !1) | (bit & 1);
                    self.clock_new = true;
                }
            }
            M::ProgressCreate {
                id,
                text_a,
                text_b,
                orientation,
                rate_bits,
                value_bits,
                colors,
            } => {
                let _ = self.progress.create(
                    *id,
                    ProgressBar {
                        text: [text_a.0.clone(), text_b.0.clone()],
                        orientation: *orientation,
                        rate: f32::from_bits(*rate_bits),
                        value: f32::from_bits(*value_bits),
                        colors: *colors,
                    },
                );
            }
            M::ProgressDestroy { id } => self.progress.destroy(*id),
            M::ProgressUpdate {
                id,
                orientation,
                rate_bits,
                value_bits,
                colors,
            } => self.progress.update(
                *id,
                *orientation,
                f32::from_bits(*rate_bits),
                f32::from_bits(*value_bits),
                *colors,
            ),
            M::ProgressText { id, text_a, text_b } => self
                .progress
                .update_text(*id, [text_a.0.clone(), text_b.0.clone()]),
            M::ScoreCreate {
                pos,
                flags,
                limit_ms,
                label,
                label_color,
                value,
                value_color,
                icon,
                icon_color,
            } => self.scores.create(
                ScoreCreate {
                    pos: *pos,
                    flags: *flags,
                    limit_ms: *limit_ms,
                    label: (label.0.clone(), *label_color),
                    value: (value.0.clone(), *value_color),
                    icon: (*icon, *icon_color),
                },
                t,
            ),
            M::ScoreDestroy { pos } => self.scores.destroy(*pos),
            M::ScoreClockStart { pos } => self.scores.clock_start(*pos, t),
            M::ScoreClockStop { pos, frozen_ms } => self.scores.clock_stop(*pos, *frozen_ms),
            M::EnterCountdown {
                seconds,
                flag,
                text,
            } => {
                self.party
                    .countdown(text.0.clone(), *flag, u32::from(*seconds), now_ms);
                self.cancelled.remove(&CLOCK_REDIRECT);
            }
            M::RedirectState { state, b, text } => {
                if self.party.redirect(text.0.clone(), *state, *b, now_ms) {
                    self.cancelled.remove(&CLOCK_REDIRECT);
                }
            }
            _ => {}
        }
    }

    /// A map load: the instance reset.
    pub(crate) fn reset(&mut self) {
        self.goals.clear();
        self.blurbs = Blurbs::default();
        self.blurb_flags.clear();
        self.clock = None;
        self.scores.clear();
        self.progress.clear();
        self.party = PartyWait::default();
        self.clock_new = false;
        self.cancelled.clear();
    }

    /// What the clocks' buttons depend on now, before [`Self::frame`].
    pub(crate) fn set_clock_facts(&mut self, facts: ClockFacts) {
        let shape = |w: &Option<Waiting>| {
            w.as_ref()
                .map(|w| (w.id, w.text.clone(), w.enter, w.cancel))
        };
        // Another clock: its Cancel was not pressed yet.
        if shape(&self.facts.waiting) != shape(&facts.waiting) {
            self.cancelled.remove(&CLOCK_PARTY_WAIT);
        }
        self.facts = facts;
    }

    /// A pressed button of a clock; Cancel is grey from here on.
    pub(crate) fn notify(&mut self, n: Notify) -> Option<ClockAction> {
        let [_, status, _] = &self.windows;
        let (child, press) = status.as_ref()?.notify(n)?;
        let tournament = self.facts.waiting.as_ref().map(|w| w.id);
        match press {
            ClockPress::Cancel => {
                self.cancelled.insert(child);
                Some(ClockAction::Cancel)
            }
            ClockPress::Enter => tournament.map(ClockAction::Enter),
            ClockPress::Information => tournament.map(ClockAction::Information),
        }
    }

    /// The clocks' buttons at their places, once a frame after
    /// [`Self::frame`].
    pub(crate) fn layout(&self, tree: &mut Tree, res: &mut Resources) {
        let [_, status, _] = &self.windows;
        if let Some(w) = status {
            w.layout(tree, res);
        }
    }

    /// The status window's button (tests).
    #[cfg(test)]
    pub(crate) fn clock_button(
        &self,
        child: u8,
        press: ClockPress,
    ) -> Option<eden_ui::game::FrameId> {
        let [_, status, _] = &self.windows;
        status.as_ref()?.button(child, press)
    }

    /// Clock `child`'s Cancel button, if it `has` one.
    fn cancel_button(&self, child: u8, has: bool) -> Vec<ClockButton> {
        has.then(|| ClockButton {
            press: ClockPress::Cancel,
            enabled: !self.cancelled.contains(&child),
        })
        .into_iter()
        .collect()
    }

    /// The waiting clock: tournament information, then Enter, then Cancel.
    fn waiting_view(&mut self, w: &Waiting, service: &mut StringService) -> ClockView {
        let mut buttons = vec![ClockButton {
            press: ClockPress::Information,
            enabled: !self.facts.information_open,
        }];
        if w.enter {
            buttons.push(ClockButton {
                press: ClockPress::Enter,
                enabled: true,
            });
        }
        buttons.extend(self.cancel_button(CLOCK_PARTY_WAIT, w.cancel));
        ClockView {
            child: CLOCK_PARTY_WAIT,
            label: self.label(&w.text, service),
            digits: Some(elapsed_short(w.seconds)),
            framed: true,
            buttons,
        }
    }

    /// How many goal texts the Mission Goals window holds (tests).
    #[cfg(test)]
    pub(crate) fn blurb_count(&self) -> usize {
        self.blurbs.entries().len()
    }

    /// Adds a goal as the server's message does.
    #[cfg(test)]
    pub(crate) fn test_goal(&mut self, id: u32, kind: u32, text: &[u16]) {
        let _ = self.goals.add(id, kind, text.to_vec());
    }

    /// The goals, for the quest log's mission row.
    pub(crate) fn goals(&self) -> &Goals {
        &self.goals
    }

    /// A wire string's key (submitted once).
    pub(crate) fn key(&mut self, coded: &[u16], service: &mut StringService) -> Option<StringKey> {
        if let Some(k) = self.texts.get(coded) {
            return Some(*k);
        }
        let wire = wire_name(coded)?;
        if self.texts.len() >= MAX_TEXTS {
            for k in std::mem::take(&mut self.texts).into_values() {
                if let StringKey::Wire(h) = k {
                    service.release(h);
                }
            }
        }
        let k = StringKey::Wire(service.submit_wire(wire));
        self.texts.insert(coded.to_vec(), k);
        Some(k)
    }

    /// A clock's label: none for an empty text.
    fn label(&mut self, coded: &[u16], service: &mut StringService) -> Option<StringKey> {
        if coded.is_empty() {
            return None;
        }
        self.key(coded, service)
    }

    fn text_row(&mut self, coded: &[u16], c: u32, service: &mut StringService) -> Option<Row> {
        Some(Row::Text {
            key: self.key(coded, service)?,
            colour: c,
        })
    }

    /// The leader picks a battle: the party clock's text.
    pub(crate) const fn set_selecting(&mut self, line: Option<StringKey>) {
        self.selecting = line;
    }

    /// The observer flag, before [`Self::frame`].
    pub(crate) const fn set_observing(&mut self, on: bool) {
        self.observing = on;
    }

    /// One frame at `now_ms`: the bars advance, the windows follow.
    pub(crate) fn frame(&mut self, tree: &mut Tree, service: &mut StringService, now_ms: u64) {
        let dt = self.last_ms.map_or(0, |l| now_ms.saturating_sub(l));
        self.last_ms = Some(now_ms);
        #[allow(clippy::cast_precision_loss, reason = "a frame's ms")]
        self.progress.advance(dt as f32 / 1000.0);
        let t = tick(now_ms);
        // The blurbs.
        let blurbs: Vec<Coded> = self.blurbs.entries().to_vec();
        let rows: Vec<Row> = blurbs
            .iter()
            .filter_map(|b| {
                let heading = self
                    .blurb_flags
                    .get(b)
                    .is_some_and(|f| f & BLURB_HEADING != 0);
                Some(Row::Blurb {
                    key: self.key(b, service)?,
                    heading,
                })
            })
            .collect();
        let alpha = self.blurbs.opacity(now_ms);
        self.show(tree, Panel::Blurb, rows, alpha);
        // The status window: the party's clocks hide the score boxes.
        let mut rows = self.clock_rows(now_ms, service);
        let party = |r: &Row| matches!(r, Row::Clock(c) if c.child != CLOCK_GAME);
        if !rows.iter().any(party) {
            rows.extend(self.score_rows(t, service));
        }
        self.show(tree, Panel::Status, rows, 1.0);
        // The progress bars.
        let bars: Vec<ProgressBar> = self.progress.bars().values().cloned().collect();
        let mut rows = Vec::new();
        for b in bars {
            // The name shows whatever the server's orientation: the window's
            // shape picks it (orientation 0 while the room is wider than tall, as the
            // mission progress panel's is). No colour is set: 0 draws in the style's.
            rows.extend(self.text_row(&b.text[0], STYLE_COLOUR, service));
            rows.push(Row::Bar {
                fraction: b.value,
                colour: colour(b.colors[0]),
            });
        }
        self.show(tree, Panel::Progress, rows, 1.0);
    }

    /// The status window's clocks at `now_ms`, with their buttons.
    fn clock_rows(&mut self, now_ms: u64, service: &mut StringService) -> Vec<Row> {
        if std::mem::take(&mut self.clock_new) {
            self.clock_cancel = self.facts.game_cancel;
            self.cancelled.remove(&CLOCK_GAME);
        }
        let mut rows = Vec::new();
        if let Some(p) = self.party.clock().cloned() {
            rows.push(Row::Clock(ClockView {
                child: CLOCK_REDIRECT,
                label: self.label(&p.text, service),
                digits: p.seconds(now_ms).map(elapsed_short),
                framed: true,
                buttons: self.cancel_button(CLOCK_REDIRECT, p.can_cancel()),
            }));
        } else if self.selecting.is_some() {
            rows.push(Row::Clock(ClockView {
                child: CLOCK_REDIRECT,
                label: self.selecting,
                digits: None,
                framed: true,
                buttons: Vec::new(),
            }));
        }
        if let Some(w) = self.facts.waiting.clone() {
            rows.push(Row::Clock(self.waiting_view(&w, service)));
        }
        if let Some(c) = self.clock.clone() {
            rows.push(Row::Clock(ClockView {
                child: CLOCK_GAME,
                label: self.label(&c.text, service),
                digits: c.seconds(tick(now_ms)).map(elapsed_short),
                framed: c.flags & CLOCK_HIGHLIGHT != 0,
                buttons: self.cancel_button(CLOCK_GAME, self.clock_cancel),
            }));
        }
        rows
    }

    /// The score boxes at the server's tick `t`.
    fn score_rows(&mut self, t: u32, service: &mut StringService) -> Vec<Row> {
        let boxes: Vec<_> = self
            .scores
            .boxes()
            .iter()
            .map(|(&pos, b)| (pos, b.clone()))
            .collect();
        let mut rows = Vec::new();
        for (pos, b) in boxes {
            let label = (!b.label.0.is_empty())
                .then(|| {
                    self.key(&b.label.0, service)
                        .map(|k| (k, colour(b.label.1)))
                })
                .flatten();
            let value = (!b.value.0.is_empty())
                .then(|| {
                    self.key(&b.value.0, service)
                        .map(|k| (k, colour(b.value.1)))
                })
                .flatten();
            rows.push(Row::Score(ScoreView {
                pos,
                icon: b.icon.0,
                icon_colour: b.icon.1,
                label,
                value,
                large: b.flags & score_flag::LARGE != 0,
                highlight: b.flags & score_flag::HIGHLIGHT != 0,
                // The score clock truncates.
                clock: b
                    .clock_ms(t)
                    .map(|ms| elapsed_short(ms.checked_div(1000).unwrap_or(0))),
            }));
        }
        rows
    }

    fn show(&mut self, tree: &mut Tree, which: Panel, rows: Vec<Row>, alpha: f32) {
        let [blurb, status, progress] = &mut self.windows;
        let slot = match which {
            Panel::Blurb => blurb,
            Panel::Status => status,
            Panel::Progress => progress,
        };
        let hidden = self.observing && which == Panel::Progress;
        if hidden || rows.is_empty() || alpha <= 0.0 {
            if let Some(w) = slot.take() {
                w.close(tree);
            }
            return;
        }
        let observing = self.observing;
        slot.get_or_insert_with(|| {
            let w = PanelWindow::open(tree, which);
            // Observer mode's own `MissionStatus` row.
            if observing && which == Panel::Status {
                tree.set_hud_key(
                    w.frame,
                    eden_ui::game::layout::hud::observer::MISSION_STATUS,
                );
            }
            w
        })
        .sync(tree, rows, alpha);
    }
}

impl WorldUi {
    /// What the clocks' buttons depend on, before the mission HUD's frame.
    pub(in crate::world_ui) fn mission_clock_facts(&mut self, now_ms: u64) {
        let party = &self.auto_sends.defeat;
        let map_type = self.hud.guild.map_type();
        let may_cancel = party.redirecting() && self.party_host.is_leader();
        let outpost = self.name_context.map == Some(MissionMap::Outpost);
        let facts = WaitFacts {
            map_type,
            entering: party.entering_tournament(),
            may_cancel,
        };
        self.hud.auto_tourn.set_now(now_ms);
        let facts = ClockFacts {
            game_cancel: outpost && map_type != Some(GUILD_HALL) && may_cancel,
            information_open: self.hud.auto_tourn.is_open(),
            waiting: self.hud.auto_tourn.book().waiting(&facts),
        };
        self.hud.mission.set_clock_facts(facts);
    }

    /// A clock's pressed button; `true` when the notify was one.
    pub(in crate::world_ui) fn mission_clock_notify(&mut self, tree: &mut Tree, n: Notify) -> bool {
        let Some(action) = self.hud.mission.notify(n) else {
            return false;
        };
        match action {
            ClockAction::Cancel => self.cmd_enter_cancel(),
            ClockAction::Enter(id) => {
                self.party_host.enter_tournament(id);
                self.send_party_commands(tree);
            }
            ClockAction::Information(id) => self.hud.auto_tourn.show(tree, id),
        }
        true
    }
}

#[cfg(test)]
mod tests;
