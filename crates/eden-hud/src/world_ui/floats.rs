//! The floaters over the world's agents: the link's
//! `AgentNotify` and `PlayerStatUpdate` through `eden_client::floaters::
//! FloaterFeed` into `eden_ui::game::floaters::Floaters`, placed each frame
//! with the name tags on the same camera. Receiving only: nothing is sent.
//!
//! Pref flag `0x11` (skill floater text) picks a skill's name over its icon
//! at the notify; pref value 7 (`FloaterScale`) scales each model floater at
//! its birth.
//!
//! `EDEN_FLOATERS` raises a demo set over the drawn agents (every `<seconds>`,
//! default 2) so the floaters show with no server, and
//! `EDEN_FLOATERS_AT=<seconds>` holds every floater at that age (the headless
//! shot).

use std::collections::BTreeMap;
use std::time::Instant;

use eden_client::agent_text::filter::Relation;
use eden_client::agent_text::place::dist_sq;
use eden_client::floaters::{
    FeedContext, FloaterFeed, FloaterType, LineSpawn, NumberSpawn, SkillMode, Spawn, TextSpawn,
    XP_COLOUR, XP_STRING, encode_amount, line_lift, miss_string, model_lift, project,
};
use eden_client::options::{OptionsPrefs, PrefId, flag, value};
use eden_client::skill::{SkillData, SkillId};
use eden_client::ui_strings::{StringService, WireHandle};
use eden_link::game::ItemMessage;
use eden_ui::game::floaters::{FloatAnchor, FloatPrefs, Floaters, SkillLook};
use eden_ui::game::{Resources, Tree};

use super::{AgentType, TagView};
use eden_feeds::chat_feed::Sinks;

/// The demo's variable.
const DEMO_ENV: &str = "EDEN_FLOATERS";
/// The hold's variable.
const HOLD_ENV: &str = "EDEN_FLOATERS_AT";
/// The demo's default period, seconds.
const DEMO_PERIOD: f32 = 2.0;
/// The skill the demo's hit carries (Healing Signet, id 1).
const DEMO_SKILL: u32 = 1;
/// The longest frame step the floaters take (a stall does not skip them).
const MAX_STEP: f32 = 0.25;

/// GWToolbox's combined numbers (`GameSettings.cpp` 983–992,
/// `combine_overhead_numbers`): a number's agent's live number floater goes
/// and its amount is added to the new one.
fn combine_number(floaters: &mut Floaters, tree: &mut Tree, spawn: &mut Spawn) {
    if let Spawn::Number(n) = spawn
        && let Some(amount) = floaters.take_number(tree, n.agent)
    {
        n.amount = n.amount.saturating_add(amount);
    }
}

/// The skill table as the numbers read it.
struct Skills(SkillData);

impl SkillLook for Skills {
    /// The plain picture whatever the pref `HdUi`: the client's floaters
    /// never take the HD one.
    fn icon(&self, skill: u32) -> Option<u32> {
        self.0.icon_file_id(SkillId(skill), false, false)
    }

    fn name(&self, skill: u32) -> Option<u32> {
        self.0.get(SkillId(skill)).map(|r| r.name_id)
    }
}

/// The demo's state.
#[derive(Debug)]
struct Demo {
    period: f32,
    /// Seconds to the next set; a held shot raises one set only.
    next: f32,
    raised: bool,
}

/// A hit with a skill: a health floater of at most 0 points.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) struct Hit {
    /// The victim.
    pub victim: u32,
    /// The skill.
    pub skill: u32,
    /// The points (at most 0).
    pub points: i32,
    /// A spell adjust whose fraction is positive (a heal rounded to 0).
    pub heal: bool,
}

/// The floaters' feed, their frames and their clock.
#[derive(Debug)]
pub(crate) struct FloatHost {
    feed: FloaterFeed,
    pending: Vec<Spawn>,
    floaters: Floaters,
    /// The hits with a skill since [`Self::take_hits`].
    hits: Vec<Hit>,
    /// The closed floaters' handles, released next frame (with the service).
    released: Vec<WireHandle>,
    clock: Option<Instant>,
    demo: Option<Demo>,
}

impl Default for FloatHost {
    fn default() -> Self {
        let mut floaters = Floaters::default();
        let hold = std::env::var(HOLD_ENV)
            .ok()
            .and_then(|v| v.trim().parse::<f32>().ok())
            .filter(|t| t.is_finite() && *t >= 0.0);
        floaters.set_hold(hold);
        let demo = std::env::var(DEMO_ENV).ok().map(|v| Demo {
            period: v
                .trim()
                .parse::<f32>()
                .ok()
                .filter(|p| p.is_finite() && *p > 0.0)
                .unwrap_or(DEMO_PERIOD),
            next: 0.0,
            raised: false,
        });
        Self {
            feed: FloaterFeed::default(),
            pending: Vec::new(),
            floaters,
            hits: Vec::new(),
            released: Vec::new(),
            clock: None,
            demo,
        }
    }
}

impl FloatHost {
    /// A map load or the UI's reset: every floater and spawn goes.
    pub(crate) fn close(&mut self, tree: &mut Tree) {
        self.pending.clear();
        let handles = self.floaters.close(tree);
        self.released.extend(handles);
    }

    /// The hits with a skill since the last call, whatever the floaters'
    /// filters hide.
    pub(crate) fn take_hits(&mut self) -> Vec<Hit> {
        std::mem::take(&mut self.hits)
    }

    /// The link's messages since the last frame: each notify and stat
    /// update through the feed (`own`: the controlled agent; `max_health`:
    /// an agent's maximum as the bars hold it, before these messages; a
    /// maximum among them applies from where it arrives).
    pub(crate) fn pump(
        &mut self,
        messages: &[ItemMessage],
        own: Option<u32>,
        prefs: &OptionsPrefs,
        max_health: impl Fn(u32) -> u32,
    ) {
        let ctx = FeedContext {
            own,
            skill_text: prefs.flag(flag::SKILL_FLOATER_TEXT),
        };
        // A maximum set earlier in this batch (`0x2a`, a foe's first hit
        // carries it): the client applies the notifies in order, so its
        // visible-health adjustment reads it (else the first floater
        // reads 0).
        let mut maxima: BTreeMap<u32, u32> = BTreeMap::new();
        // GWToolbox's floating-number filters
        // (`eden_client::qol::floaters`).
        let filter = eden_client::qol::QolPrefs::from_prefs(prefs).floaters;
        for m in messages {
            let spawn = match *m {
                ItemMessage::AgentNotify {
                    id,
                    agent,
                    src,
                    value,
                    float,
                } => {
                    if id == eden_client::agent_stats::notify::MAX_HEALTH && !float {
                        maxima.insert(agent, value);
                    }
                    let max = maxima
                        .get(&agent)
                        .copied()
                        .unwrap_or_else(|| max_health(agent));
                    self.feed.notify(id, agent, src, value, float, ctx, max)
                }
                ItemMessage::PlayerStatUpdate { stat, delta } => {
                    FloaterFeed::stat_update(stat, delta, own)
                        .filter(|_| !filter.blocks_stat(stat, delta))
                }
                _ => None,
            };
            if let Some(Spawn::Number(n)) = &spawn
                && n.ty == FloaterType::Health
                && n.amount <= 0
                && let Some((skill, _)) = n.skill
            {
                let heal = matches!(*m, ItemMessage::AgentNotify { id, value, float: true, .. }
                    if id == eden_client::floaters::notify::HEALTH_ADJUST
                        && f32::from_bits(value) > 0.0);
                self.hits.push(Hit {
                    victim: n.agent,
                    skill,
                    points: n.amount,
                    heal,
                });
            }
            let spawn = spawn.filter(|s| match s {
                Spawn::Number(n) => !filter.blocks_number(n, own),
                Spawn::Text(_) | Spawn::Line(_) => true,
            });
            if let Some(spawn) = spawn {
                tracing::trace!(?spawn, "floater");
                self.pending.push(spawn);
            }
        }
    }

    /// One frame: the spawns since the last one become frames, and every
    /// floater ages and follows its agent through `view`'s camera.
    #[allow(clippy::too_many_arguments, reason = "the world UI's parts")]
    pub(crate) fn frame(
        &mut self,
        tree: &mut Tree,
        res: &mut Resources,
        service: &mut StringService,
        view: Option<&TagView>,
        types: &BTreeMap<u32, AgentType>,
        skills: Option<SkillData>,
        prefs: &OptionsPrefs,
        own: Option<u32>,
    ) {
        let now = Instant::now();
        let dt = self
            .clock
            .map_or(0.0, |then| now.duration_since(then).as_secs_f32())
            .min(MAX_STEP);
        self.clock = Some(now);
        // The session's controlled agent, else the offline set's player.
        let own = own.or_else(|| view.and_then(|v| v.own));
        if let Some(view) = view {
            self.demo_step(view, own, prefs, dt);
        }
        let skills = skills.map(Skills);
        let look: Option<&dyn SkillLook> = match &skills {
            Some(s) => Some(s),
            None => None,
        };
        // An enemy, or an agent with no record (red). The player's own agent is
        // its own ally.
        let relation_foe = |agent: u32| {
            if Some(agent) == own {
                return false;
            }
            types
                .get(&agent)
                .and_then(|t| t.ty.relation)
                .is_none_or(|r| r == Relation::Enemy)
        };
        let combine = eden_client::qol::QolPrefs::from_prefs(prefs).combine_floaters;
        for mut spawn in std::mem::take(&mut self.pending) {
            if combine {
                combine_number(&mut self.floaters, tree, &mut spawn);
            }
            self.floaters
                .spawn(tree, service, spawn, look, &relation_foe);
        }
        let anchors: BTreeMap<u32, FloatAnchor> = view.map_or_default(|v| {
            v.agents
                .iter()
                .map(|a| {
                    let anchor = FloatAnchor {
                        model: project(&v.camera, a.position, model_lift(a.height)),
                        line: project(&v.camera, a.position, line_lift(a.height)),
                        dist_sq: dist_sq(v.camera.eye, a.position),
                    };
                    (a.id, anchor)
                })
                .collect()
        });
        let float_prefs = FloatPrefs {
            floater_scale: prefs.get(PrefId::Value(value::FLOATER_SCALE)),
        };
        let mut released = std::mem::take(&mut self.released);
        released.extend(self.floaters.frame(tree, res, &anchors, float_prefs, dt));
        let mut sinks = Sinks {
            service,
            strings: res.strings(),
        };
        for handle in released {
            eden_client::chat::WireSink::release(&mut sinks, handle);
        }
    }

    /// The demo's set over the drawn agents, by id: a hit with a skill (red), a
    /// heal (blue), an energy loss (magenta), a hit the player dealt (yellow),
    /// a miss, and "+38 XP" over the player (or the first agent).
    fn demo_step(&mut self, view: &TagView, own: Option<u32>, prefs: &OptionsPrefs, dt: f32) {
        let Some(demo) = self.demo.as_mut() else {
            return;
        };
        let held = std::env::var_os(HOLD_ENV).is_some();
        demo.next -= dt;
        if demo.next > 0.0 || (held && demo.raised) || view.agents.is_empty() {
            return;
        }
        demo.next = demo.period;
        demo.raised = true;
        let mut ids: Vec<u32> = view.agents.iter().map(|a| a.id).collect();
        ids.sort_unstable();
        let pick = |i: usize| {
            i.checked_rem(ids.len())
                .and_then(|i| ids.get(i))
                .copied()
                .unwrap_or(0)
        };
        let me = own.unwrap_or_else(|| pick(0));
        let mode = SkillMode::from_pref(prefs.flag(flag::SKILL_FLOATER_TEXT));
        let number = |agent, ty, amount, relation_agent, skill| {
            Spawn::Number(NumberSpawn {
                agent,
                ty,
                amount,
                relation_agent,
                skill,
            })
        };
        self.pending.extend([
            number(
                pick(0),
                FloaterType::Health,
                -123,
                0,
                Some((DEMO_SKILL, mode)),
            ),
            number(pick(1), FloaterType::Health, 45, me, None),
            number(pick(2), FloaterType::Energy, -7, pick(2), None),
            number(pick(3), FloaterType::Health, -58, me, None),
            Spawn::Text(TextSpawn {
                agent: pick(4),
                string_id: miss_string(0),
                colour: eden_client::floaters::MISS_COLOUR,
                style: eden_client::floaters::MISS_STYLE,
            }),
        ]);
        if let Some(text) = encode_amount(XP_STRING, 38) {
            self.pending.push(Spawn::Line(LineSpawn {
                agent: me,
                text,
                colour: XP_COLOUR,
                style: eden_client::floaters::LINE_STYLE,
                row: 1,
            }));
        }
    }
}

#[cfg(test)]
mod tests {
    use eden_client::agent_stats::notify::MAX_HEALTH;
    use eden_client::floaters::{Spawn, notify::DAMAGE};
    use eden_link::game::ItemMessage;

    use super::FloatHost;

    /// A foe's maximum in the same batch as the player's first hit sizes
    /// that hit. Catches the bars' pre-batch maximum (0) being read.
    #[test]
    fn a_maximum_earlier_in_the_batch_sizes_the_hit() {
        const OWN: u32 = 7;
        const FOE: u32 = 9;
        let notify = |id, value, float| ItemMessage::AgentNotify {
            id,
            agent: FOE,
            src: OWN,
            value,
            float,
        };
        let mut host = FloatHost::default();
        host.pump(
            &[
                notify(MAX_HEALTH, 480, false),
                notify(DAMAGE[0], (-0.25f32).to_bits(), true),
            ],
            Some(OWN),
            &eden_client::options::OptionsPrefs::default(),
            |_| 0,
        );
        let [Spawn::Number(n)] = host.pending.as_slice() else {
            panic!("one number: {:?}", host.pending);
        };
        assert_eq!(n.amount, -120);
    }

    /// The Options' floater filters reach the feed: "+0 XP" goes
    /// by default (GWToolbox's `block_zero_experience_gain = true`), a dealt
    /// hit goes with "damage you deal" on, and "+38 XP" stays.
    #[test]
    fn the_qol_filters_drop_floaters_at_the_feed() {
        use eden_client::options::{EdenPref, OptionsPrefs, PrefId};
        const OWN: u32 = 7;
        const FOE: u32 = 9;
        let hit = ItemMessage::AgentNotify {
            id: DAMAGE[0],
            agent: FOE,
            src: OWN,
            value: (-0.25f32).to_bits(),
            float: true,
        };
        let xp = |delta| ItemMessage::PlayerStatUpdate { stat: 0, delta };
        let mut prefs = OptionsPrefs::default();
        let mut host = FloatHost::default();
        host.pump(&[xp(0), xp(38), hit.clone()], Some(OWN), &prefs, |_| 100);
        assert_eq!(host.pending.len(), 2, "{:?}", host.pending);
        assert!(matches!(host.pending[0], Spawn::Line(_)));
        assert!(prefs.set(PrefId::Eden(EdenPref::BlockDamageDealtFloat), 1));
        let mut host = FloatHost::default();
        host.pump(&[hit], Some(OWN), &prefs, |_| 100);
        assert!(host.pending.is_empty(), "{:?}", host.pending);
    }

    /// A second hit on the same agent takes the first's
    /// floater and carries both amounts; another agent's stays.
    #[test]
    fn a_combined_number_carries_the_live_ones_amount() {
        use eden_client::chat::WireSink;
        use eden_client::floaters::{FloaterType, NumberSpawn};
        use eden_client::ui_strings::{WireHandle, WireText};
        use eden_ui::game::floaters::Floaters;
        struct Sink;
        impl WireSink for Sink {
            fn submit(&mut self, _: WireText) -> WireHandle {
                WireHandle(1)
            }
            fn release(&mut self, _: WireHandle) {}
        }
        let number = |agent, amount| {
            Spawn::Number(NumberSpawn {
                agent,
                ty: FloaterType::Health,
                amount,
                relation_agent: 0,
                skill: None,
            })
        };
        let mut tree = eden_ui::game::test_support::tree([800, 600]);
        let mut floaters = Floaters::default();
        for s in [number(5, -40), number(6, -7)] {
            floaters.spawn(&mut tree, &mut Sink, s, None, &|_| true);
        }
        let mut next = number(5, -25);
        super::combine_number(&mut floaters, &mut tree, &mut next);
        let Spawn::Number(n) = &next else {
            panic!("a number");
        };
        assert_eq!(n.amount, -65);
        assert_eq!(floaters.len(), 1, "agent 5's first floater went");
        let mut text = Spawn::Text(eden_client::floaters::TextSpawn {
            agent: 6,
            string_id: 1,
            colour: 0,
            style: 0,
        });
        super::combine_number(&mut floaters, &mut tree, &mut text);
        assert_eq!(floaters.len(), 1, "a text takes nothing");
    }
}
