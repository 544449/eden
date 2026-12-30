//! GWToolbox's AoE effect tracker
//! (`eden_client::qol::aoe_effects`) fed on the world UI, its circles handed
//! to the maps (the mission map's "Effects" row, the compass's switch;
//! `eden_maps::maps_hud`).
//!
//! - **The feed**: the item feed's `AgentNotify` (`159` = GWCA
//!   `GenericValue {agent, value_id, value}`, `160` = `GenericValueTarget`:
//!   Eden's `agent` the packet's first agent (GWCA `caster`), `src` its second
//!   (`target`)) and `EffectPoint` (`161`, the play-effect message), kept until the
//!   frame's tag pass, which knows the agents' sides (the pick-type test's relation:
//!   enemy, `Ally` = GWCA `Ally_NonAttackable`) and drawn positions.
//! - **The circles**: each active effect's 16-segment circle
//!   (`EffectRenderer::DrawAoeEffects` 75–98) in the side's colour
//!   (`EdenAoeEnemyColour`, `EdenAoeAllyColour`; alpha 0 hides a side).
//!
//! Assumed: an effect's agent is placed where the frame draws it (GWToolbox
//! reads the agent array at the packet); a map change clears the tracker
//! (`GameSrvTransfer`).
//!
//! Eden-original glue; the rules are `eden_client::qol::aoe_effects`'s.

use std::time::Instant;

use eden_client::agent_text::filter::{MissionMap, Relation};
use eden_client::options::{EdenPref, PrefId};
use eden_client::qol::aoe_effects::{AoeTracker, Side, Sides};
use eden_link::game::ItemMessage;

use super::super::TagView;

/// The events kept between two tag passes.
const MAX_EVENTS: usize = 128;
/// `DrawAoeEffects`' segments.
pub(crate) const SEGMENTS: u16 = 16;

/// One effect packet, as the item feed typed it.
#[derive(Clone, Copy, Debug, PartialEq)]
enum Event {
    /// `159` / `160`.
    Notify {
        id: u32,
        agent: u32,
        src: Option<u32>,
        value: u32,
    },
    /// `161`.
    Point {
        agent: u32,
        effect: u32,
        at: [f32; 2],
        plane: u32,
    },
}

/// The tracker, its pending packets and clock.
#[derive(Debug, Default)]
pub(crate) struct AoeHost {
    tracker: AoeTracker,
    events: Vec<Event>,
    epoch: Option<Instant>,
    map: Option<MissionMap>,
    /// A test's clock, ms.
    #[cfg(test)]
    now_at: Option<u64>,
}

impl AoeHost {
    fn now_ms(&mut self) -> u64 {
        #[cfg(test)]
        if let Some(t) = self.now_at {
            return t;
        }
        let epoch = *self.epoch.get_or_insert_with(Instant::now);
        u64::try_from(epoch.elapsed().as_millis()).unwrap_or(u64::MAX)
    }
}

/// The frame's agents as the tracker reads them.
struct FrameSides<'a> {
    view: &'a TagView,
    relation: &'a dyn Fn(u32) -> Option<Relation>,
}

impl Sides for FrameSides<'_> {
    fn side(&self, agent: u32) -> Side {
        match (self.relation)(agent)? {
            Relation::Enemy => Some(true),
            Relation::Ally => Some(false),
            _ => None,
        }
    }

    fn pos(&self, agent: u32) -> Option<([f32; 2], u32)> {
        self.view
            .agents
            .iter()
            .find(|a| a.id == agent)
            .map(|a| ([a.position[0], a.position[1]], 0))
    }
}

/// A circle of `radius` around `c`, [`SEGMENTS`] segments, closed.
fn circle(c: [f32; 2], radius: f32) -> Vec<[f32; 2]> {
    let step = std::f32::consts::TAU / f32::from(SEGMENTS);
    (0..=SEGMENTS)
        .map(|k| {
            let (sin, cos) = (step * f32::from(k)).sin_cos();
            [radius.mul_add(cos, c[0]), radius.mul_add(sin, c[1])]
        })
        .collect()
}

impl super::super::WorldUi {
    /// The item feed's effect packets, kept for the next tag pass.
    pub(in crate::world_ui) fn aoe_pump(&mut self, messages: &[ItemMessage]) {
        for m in messages {
            let event = match *m {
                ItemMessage::AgentNotify {
                    id,
                    agent,
                    src,
                    value,
                    float: false,
                } => Event::Notify {
                    id,
                    agent,
                    src: (src != 0).then_some(src),
                    value,
                },
                ItemMessage::EffectPoint {
                    bits: [x, y],
                    plane,
                    agent,
                    effect,
                    ..
                } => Event::Point {
                    agent,
                    effect: u32::from(effect),
                    at: [f32::from_bits(x), f32::from_bits(y)],
                    plane: u32::from(plane),
                },
                _ => continue,
            };
            if self.aoe.events.len() >= MAX_EVENTS {
                self.aoe.events.remove(0);
            }
            self.aoe.events.push(event);
        }
    }

    /// The tag pass: the kept packets into the tracker with the frame's
    /// sides and positions; a map change clears it.
    pub(in crate::world_ui) fn aoe_frame(&mut self, view: Option<&TagView>) {
        let map = self.name_context.map;
        if self.aoe.map != map {
            self.aoe.map = map;
            self.aoe.tracker.clear();
        }
        let events = std::mem::take(&mut self.aoe.events);
        // The controlled agent's Recall
        // (`P153Callback`), whatever the AoE switches.
        let me = self.party_host.controlled();
        for e in &events {
            if let Event::Notify {
                id,
                agent,
                src: Some(src),
                value,
            } = *e
            {
                self.shadow_step
                    .recall
                    .on_value_target(me, agent, src, [id, value]);
            }
        }
        let Some(view) = view else {
            return;
        };
        let explorable = map == Some(MissionMap::Explorable);
        let now = self.aoe.now_ms();
        let types = &self.agent_types;
        let relation = |agent: u32| types.get(&agent).and_then(|t| t.ty.relation);
        let sides = FrameSides {
            view,
            relation: &relation,
        };
        let tracker = &mut self.aoe.tracker;
        for e in events {
            match e {
                Event::Notify {
                    id,
                    agent,
                    src: None,
                    value,
                } => tracker.generic_value(now, explorable, &sides, agent, id, value),
                Event::Notify {
                    id,
                    agent,
                    src: Some(src),
                    value,
                } => tracker.generic_value_target(now, explorable, &sides, agent, src, id, value),
                Event::Point {
                    agent,
                    effect,
                    at,
                    plane,
                } => tracker.play_effect(now, explorable, &sides, agent, effect, at, plane),
            }
        }
    }

    /// The shadow-step mark.
    pub const fn shadow_step_mark(&self) -> Option<[f32; 2]> {
        self.shadow_step.mark()
    }

    /// The controlled agent's Recall target.
    pub const fn recall_target(&self) -> Option<u32> {
        self.shadow_step.recall.target()
    }

    /// The minimap's range circles (the list
    /// `ListId::RangeCircles`).
    pub fn range_circles(&mut self) -> Vec<eden_client::maps::compass::ranges::UserCircle> {
        eden_client::maps::compass::ranges::user_circles(
            self.options
                .lists()
                .get(eden_client::qol::lists::ListId::RangeCircles),
        )
    }

    /// The Loot Beacons' name rules
    /// (`ListId::LootBeacons`).
    pub fn loot_rows(&mut self) -> &[Vec<String>] {
        self.options
            .lists()
            .get(eden_client::qol::lists::ListId::LootBeacons)
    }

    /// The active effects' circles (game units) and `0xAARRGGBB` colours,
    /// the hidden side (alpha 0) left out.
    pub fn aoe_circles(&mut self) -> Vec<(Vec<[f32; 2]>, u32)> {
        let prefs = self.options.prefs();
        let enemy = prefs.get(PrefId::Eden(EdenPref::AoeEnemyColour));
        let ally = prefs.get(PrefId::Eden(EdenPref::AoeAllyColour));
        let now = self.aoe.now_ms();
        self.aoe
            .tracker
            .active(now)
            .iter()
            .map(|e| (e, if e.from_enemy { enemy } else { ally }))
            .filter(|&(_, argb)| argb >> 24 != 0)
            .map(|(e, argb)| (circle(e.pos, e.range), argb))
            .collect()
    }

    /// The active effects for GWToolbox's Danger Rings,
    /// each in its side's colour (the hidden side, alpha 0, left out), and
    /// the clock (ms) they were read at.
    pub fn danger_effects(&mut self) -> (Vec<eden_client::danger_rings::DangerEffect>, u64) {
        let prefs = self.options.prefs();
        let enemy = prefs.get(PrefId::Eden(EdenPref::AoeEnemyColour));
        let ally = prefs.get(PrefId::Eden(EdenPref::AoeAllyColour));
        let now = self.aoe.now_ms();
        let effects = self
            .aoe
            .tracker
            .active(now)
            .iter()
            .map(|e| eden_client::danger_rings::DangerEffect {
                uid: e.uid,
                pos: e.pos,
                plane: e.plane,
                range: e.range,
                argb: if e.from_enemy { enemy } else { ally },
                elapsed_ms: now.saturating_sub(e.start),
                duration_ms: e.duration_ms,
            })
            .filter(|e| e.argb >> 24 != 0)
            .collect();
        (effects, now)
    }
}

#[cfg(test)]
mod tests {
    use eden_client::agent_text::filter::{CharType, MissionMap, Relation};
    use eden_client::qol::aoe_effects::{EFFECT_ON_AGENT, effect};
    use eden_link::game::ItemMessage;

    use super::super::super::{AgentType, NameContext, TagAgent, TagView, WorldUi};
    use super::SEGMENTS;

    /// An enemy's Maelstrom on itself, then the frame: one red circle of 17
    /// points around it; the ally colour's alpha 0 would hide ours; a map
    /// change clears it. Fails when the side's colour is not read.
    #[test]
    fn an_enemy_effect_draws_its_circle() {
        let mut ui = WorldUi::default();
        ui.aoe.now_at = Some(0);
        ui.name_context = NameContext {
            map: Some(MissionMap::Explorable),
            ..NameContext::default()
        };
        ui.agent_types.insert(
            7,
            AgentType {
                ty: CharType {
                    relation: Some(Relation::Enemy),
                    ..CharType::default()
                },
                party_size: 0,
                consider: 0,
                team: None,
                word: 0,
                health: 1.0,
                living: true,
                object: None,
                identifier: 0,
                profession: 0,
                boss: false,
                weapon: false,
                combat: false,
                enc_name: 0,
            },
        );
        let view = TagView {
            camera: eden_client::pick::PickCamera {
                eye: [0.0, 0.0, -100.0],
                target: [0.0, 100.0, -100.0],
                up: [0.0, 0.0, -1.0],
                fov_y_radians: 1.0,
                aspect: 1.0,
                far: 48_000.0,
            },
            viewpoint: None,
            viewpoint_plane: 0,
            own: None,
            agents: vec![TagAgent {
                id: 7,
                position: [100.0, 200.0, 0.0],
                facing: [1.0, 0.0],
                height: 0.0,
                hovered: false,
                selected: false,
                player: false,
                name: None,
                plate: None,
                kind: None,
                pickable: true,
            }],
            table: Vec::new(),
        };
        ui.aoe_pump(&[ItemMessage::AgentNotify {
            id: EFFECT_ON_AGENT,
            agent: 7,
            src: 0,
            value: effect::MAELSTROM,
            float: false,
        }]);
        ui.aoe_frame(Some(&view));
        let circles = ui.aoe_circles();
        assert_eq!(circles.len(), 1);
        assert_eq!(circles[0].0.len(), usize::from(SEGMENTS) + 1);
        assert_eq!(circles[0].1, 0x33EB_2828, "GWToolbox's enemy red");
        ui.name_context = NameContext::default();
        ui.aoe_frame(Some(&view));
        assert!(ui.aoe_circles().is_empty(), "a map change clears");
    }
}
