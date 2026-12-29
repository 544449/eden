//! An offline `174 OverrideClass` for the headless shots (the
//! offline sets have no server to send one; Eden's check, no client
//! counterpart).
//!
//! `EDEN_CLASS_OVERRIDE=<model file hex>[,<frame>[,<part hex>…]]`: at that
//! frame (default 30) the stand-in server tells the local player to draw as
//! an NPC class whose `86` model file is that file (with `87`'s parts, if
//! given) — `174 {agent, class}` onto the set's kinds through
//! `class_override::OverrideFeed` (the switch off: the offline sets have
//! no Options), and the scene's redraw plays the class's state 15
//! (`AgentScene::class_override`). The class id is [`DEMO_CLASS`], invented
//! (no record names it offline). GWToolbox's five dervish avatar files are
//! `class_override::AVATAR_MODEL_FILES`: `86` skeletons (`0x3F4B` is also
//! the mock heroes' skeleton), which draw nothing without their `87` parts;
//! the avatars' parts are not known offline.

use eden_client::agent_model::AgentKind;
use eden_client::agent_model::class_override::{OverrideFeed, override_tag};
use eden_client::agent_model::synthetic::SyntheticAgents;

use super::Live;

/// The offline override's variable.
const ENV: &str = "EDEN_CLASS_OVERRIDE";
/// [`ENV`]'s default frame.
const DEFAULT_FRAME: u32 = 30;
/// The invented NPC class the override names (**Eden's**: offline, no
/// `86` record exists; any id clear of the sets' own NPCs).
pub(super) const DEMO_CLASS: u32 = 0x7FF0;

/// The most parts [`ENV`] takes (**Eden's** bound).
const MAX_PARTS: usize = 8;

/// [`ENV`]'s request, until issued.
#[derive(Clone, Debug, PartialEq, Eq)]
struct Request {
    model_file_id: u32,
    delay: u32,
    /// `87`'s parts: none draws the file alone (`AgentKind::Npc`).
    parts: Vec<u32>,
}

impl Request {
    /// `<model file hex>[,<frame>[,<part hex>…]]`, if well formed.
    fn parse(text: &str) -> Option<Self> {
        let hex = |s: &str| u32::from_str_radix(s.trim_start_matches("0x"), 16).ok();
        let mut fields = text.split(',').map(str::trim);
        let model_file_id = hex(fields.next()?)?;
        let delay = match fields.next() {
            Some(frame) => frame.parse().ok()?,
            None => DEFAULT_FRAME,
        };
        let parts: Vec<u32> = fields.map(hex).collect::<Option<_>>()?;
        (parts.len() <= MAX_PARTS).then_some(Self {
            model_file_id,
            delay,
            parts,
        })
    }

    /// What the class draws as: its `86` file, with `87`'s parts if given.
    fn kind(&self) -> AgentKind {
        if self.parts.is_empty() {
            AgentKind::Npc {
                model_file_id: self.model_file_id,
            }
        } else {
            AgentKind::CompositeNpc {
                skeleton_file_id: self.model_file_id,
                parts: self.parts.clone(),
            }
        }
    }
}

/// The offline override between frames.
#[derive(Debug, Default)]
pub(super) struct AvatarDemo {
    request: Option<Request>,
    read: bool,
    feed: OverrideFeed,
}

/// The stand-in server's `174 {local player, class}` onto `set`: the class's
/// kind first (as its `86` would give it), then the override through `feed`.
/// The scene's redraws to make: `(agent, on)`.
pub(super) fn override_local_player(
    set: &mut SyntheticAgents,
    feed: &mut OverrideFeed,
    class: u32,
    kind: AgentKind,
) -> Vec<(u32, bool)> {
    let Some(player) = set.local_player() else {
        return Vec::new();
    };
    let kinds = set.kinds_mut();
    if let Some(tag) = override_tag(class) {
        kinds.insert(tag, kind);
    }
    feed.apply(kinds, (player.0, class), Some(player.0));
    feed.take()
}

impl Live {
    /// [`ENV`]'s override when due (before the frame's sync, with the
    /// session's `174`s).
    pub(super) fn avatar_demo_frame(&mut self) {
        let demo = &mut self.avatar_demo;
        if !demo.read {
            demo.read = true;
            let text = std::env::var(ENV).ok();
            demo.request = text.as_deref().and_then(Request::parse);
            if text.is_some() && demo.request.is_none() {
                eden_base::report(&format_args!(
                    "class override: {ENV} is not <model file hex>[,<frame>]"
                ));
            }
        }
        let Some(request) = demo.request.as_mut() else {
            return;
        };
        if request.delay > 0 {
            request.delay = request.delay.saturating_sub(1);
            return;
        }
        let Some(request) = demo.request.take() else {
            return;
        };
        let Some(set) = self.synthetic.as_mut() else {
            eden_base::report(&format_args!(
                "class override: no offline set (EDEN_AGENTS=1)"
            ));
            return;
        };
        let redraws = override_local_player(set, &mut demo.feed, DEMO_CLASS, request.kind());
        for &(agent, on) in &redraws {
            self.world.class_override(agent, on);
        }
        eden_base::report(&format_args!(
            "class override: 174 {{class {DEMO_CLASS:#x}}} as {:?} on the local player, redraws {redraws:?}",
            request.kind()
        ));
    }
}

#[cfg(test)]
mod tests {
    use eden_client::agent_model::AgentKind;
    use eden_client::agent_model::class_override::{AVATAR_MODEL_FILES, OverrideFeed};
    use eden_client::agent_model::synthetic::SyntheticAgents;
    use eden_client::world::AgentId;

    use super::{DEMO_CLASS, Request, override_local_player};

    /// Fails on a bad value taken, the frame ignored, or the override not reaching the local
    /// player's drawn kind: `<file hex>[,<frame>]`; the local player draws as the class's
    /// model file and the scene is told to play its state 15; `BlockAvatarForm` on keeps your
    /// look.
    #[test]
    fn the_offline_174_draws_the_local_player_as_the_class() {
        assert_eq!(
            Request::parse("0x3F8B, 12"),
            Some(Request {
                model_file_id: 0x3F8B,
                delay: 12,
                parts: Vec::new()
            })
        );
        assert_eq!(Request::parse("3f8b").map(|r| r.delay), Some(30));
        assert_eq!(Request::parse("avatar"), None);
        assert_eq!(Request::parse("3f4b,1,3bd21,x"), None);
        assert_eq!(
            Request::parse("3f4b,1,3bd21").map(|r| r.kind()),
            Some(AgentKind::CompositeNpc {
                skeleton_file_id: 0x3F4B,
                parts: vec![0x3BD21]
            })
        );
        let player = AgentKind::Player {
            appearance: 0,
            worn: Vec::new(),
        };
        let npc = AgentKind::Npc {
            model_file_id: 270_415,
        };
        let mut set = SyntheticAgents::around([0.0, 0.0], &[player, npc]);
        let me = set.local_player().expect("a player").0;
        let mut feed = OverrideFeed::default();
        let avatar = AgentKind::Npc {
            model_file_id: AVATAR_MODEL_FILES[0],
        };
        let redraws = override_local_player(&mut set, &mut feed, DEMO_CLASS, avatar.clone());
        assert_eq!(redraws, [(me, true)]);
        let snapshot = set.snapshot(&|_: eden_pathing::MapPoint| Some(0.0));
        let row = snapshot.agent(AgentId(me)).expect("drawn");
        assert_eq!(set.kinds().for_row(row), Some(&avatar));
        // `BlockAvatarForm` on: your own avatar form is dropped.
        let mut set = SyntheticAgents::around(
            [0.0, 0.0],
            &[AgentKind::Player {
                appearance: 0,
                worn: Vec::new(),
            }],
        );
        let mut blocked = OverrideFeed::default();
        blocked.block = true;
        assert_eq!(
            override_local_player(&mut set, &mut blocked, DEMO_CLASS, avatar),
            []
        );
    }
}
