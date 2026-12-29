//! The in-game doll moves as the game view's doll does.
//!
//! - **The animation.** One looping sequence picked by the lead item's type
//!   (`eden_client::agent_model::pregame_idle::select_animation_sequence`),
//!   animated by the frame's time every frame.
//! - **The weapons.** The lead (slot 0) and the offhand (slot 1) are linked models
//!   at their links (`eden_client::agent_model::link`), as in the world. The
//!   doll's items are the agent's equipped ones: the active set.
//! - **The cloth.** The cape runs every frame under the animation. The model
//!   itself never turns: a drag moves the camera round it, so turning the doll
//!   does not swing the cloth.
//!
//! Eden plays it through the world's own agent scene
//! (`eden_client::agent_model::AgentScene`): the doll is one agent whose
//! sequence is set by index (`AgentScene::set_sequence_index`), its weapons
//! linked agents (`AgentScene::set_link`), each posed every frame as the
//! world poses them. No map, so no wind.
//!
//! **One draw path with the world.** Each frame the model runs its own emitters
//! and texture animation, and the doll's scene is fed by the world's own agent
//! feeds every frame (`agent_view::feed_doll_effects`): the particle clouds and
//! lightning, the translated parts' texture transforms, and the scrolling
//! stages. The doll keeps only its camera, lights, depth-only clear and haze
//! off.
//!
//! **Costume auras** are **OURS**: the client's doll draws none. The doll links
//! the auras its worn costume pieces' sets carry
//! (`eden_client::armory::CostumeSets::worn_auras`) as the world links an aura
//! on an agent: a looping ghost following its link point, located, placed and
//! posed by the world's own code (`agent_view::aura_link`).

use eden_client::agent_model::ghost::{DURATION_FOREVER, GhostId, GhostList};
use eden_client::agent_model::link::{LINK_COUNT, LinkedItem, Links};
use eden_client::agent_model::pregame_idle::{DOLL_SEQUENCE_FLAGS_CUT, select_animation_sequence};
use eden_client::agent_model::sequences::DEFAULT_WIELD;
use eden_client::agent_model::{
    AgentFrame, AgentKind, AgentModel, AgentScene, ModelKey, ModelSound, Placement,
};
use eden_client::props::animation::PaletteRows;
use eden_render::{PartId, Scene};

use crate::doll_draw::siblings::Siblings;

/// The doll's agent id in its own scene.
const DOLL_AGENT: u32 = 1;
/// A costume aura's agent id in the doll's scene, `+` its index (past the
/// links').
const AURA_AGENT_BASE: u32 = 0x100;

/// **Eden's**: the longest step a frame hands the doll's clock. A doll
/// shown again after a stall (the dialog closed, a long load) would
/// otherwise jump its cloth by the whole gap.
const MAX_STEP_SECONDS: f32 = 0.25;

/// Link `link`'s item's agent id in the doll's scene.
fn link_agent(link: usize) -> Option<u32> {
    u32::try_from(link)
        .ok()
        .and_then(|l| DOLL_AGENT.checked_add(1)?.checked_add(l))
}

/// The model a linked item draws, as the world loads it
/// (`agent_view::link_frames`): its model file as an NPC's.
pub fn link_key(item: &LinkedItem) -> ModelKey {
    AgentKind::Npc {
        model_file_id: item.file_id,
    }
    .into()
}

/// The lead item's item type (slot 0's), where a link holds it: what
/// the animation sequence selection picks the doll's sequence by.
fn lead_type(links: &Links) -> Option<u8> {
    links
        .iter()
        .flatten()
        .find(|item| item.slot == 0)
        .map(|item| item.item_type)
}

/// One drawn model of the doll: its agent and its scene parts by model part.
#[derive(Debug)]
struct Drawn {
    agent: u32,
    linked: bool,
    parts: Vec<Option<PartId>>,
    siblings: Option<Siblings>,
}

/// One costume aura on the doll: its ghost, its agent, its model file, the
/// model's skeleton class flags (where a linked child is drawn) and its scene parts.
#[derive(Debug)]
struct DollAura {
    ghost: GhostId,
    agent: u32,
    file: u32,
    flags: u32,
    parts: Vec<Option<PartId>>,
    siblings: Option<Siblings>,
}

/// Poses a model's scene `parts` by the frame's `palettes`, one per model
/// part, and keys its `siblings` by where they stand.
fn pose_parts(
    scene: &mut Scene,
    parts: &[Option<PartId>],
    siblings: Option<&Siblings>,
    palettes: &[Vec<PaletteRows>],
) {
    for (part, palette) in parts.iter().zip(palettes) {
        if let Some(part) = part
            && !palette.is_empty()
        {
            let _ = scene.set_palette(*part, Some(palette));
        }
    }
    if let Some(siblings) = siblings {
        siblings.key(scene, &|i| parts.get(i).copied().flatten(), palettes);
    }
}

/// The doll's animated agents and the scene parts they pose.
#[derive(Debug)]
pub struct DollMotion {
    agents: AgentScene,
    drawn: Vec<Drawn>,
    /// The costume auras' ghosts (module docs).
    ghosts: GhostList,
    auras: Vec<DollAura>,
    /// The scene's uploads, which the frame's feeds read.
    uploads: crate::doll_draw::DollUploads,
    /// The last [`Self::advance`]'s step, and the global model clock.
    clock: (f32, f32),
}

/// What [`DollMotion::new`] takes: the subject (its key, model and scene
/// parts), each link's item (its link, item and scene parts), the items'
/// models, one per [`link_key`], each costume aura (its model file, model
/// and scene parts), and the scene's uploads.
pub struct DollParts {
    pub subject: (ModelKey, AgentModel, Vec<Option<PartId>>),
    pub links: Vec<(usize, LinkedItem, Vec<Option<PartId>>)>,
    pub models: Vec<(ModelKey, AgentModel)>,
    pub auras: Vec<(u32, AgentModel, Vec<Option<PartId>>)>,
    pub uploads: crate::doll_draw::DollUploads,
}

impl DollMotion {
    /// The doll standing at the origin at `scale`, its links' items in
    /// hand, playing the animation sequence selection's sequence for its lead.
    /// `None` when the subject will not spawn.
    pub fn new(parts: DollParts, links: &Links, scale: f32) -> Option<Self> {
        let sequence = parts
            .subject
            .1
            .skeleton()
            .and_then(|s| select_animation_sequence(&s, lead_type(links)));
        Self::playing(parts, scale, sequence, DOLL_SEQUENCE_FLAGS_CUT)
    }

    /// A model alone at the origin at `scale` playing sequence
    /// `index` under `flags` (the reward screen's model); `None` when it will
    /// not spawn.
    pub fn single(
        (subject, uploads): (
            (ModelKey, AgentModel, Vec<Option<PartId>>),
            crate::doll_draw::DollUploads,
        ),
        index: Option<u32>,
        flags: u32,
        scale: f32,
    ) -> Option<Self> {
        let parts = DollParts {
            subject,
            links: Vec::new(),
            models: Vec::new(),
            auras: Vec::new(),
            uploads,
        };
        Self::playing(parts, scale, index, flags)
    }

    /// [`Self::new`] with the sequence given.
    #[allow(
        clippy::too_many_lines,
        reason = "one setup pass: clip, sequence, effects, auras"
    )]
    fn playing(parts: DollParts, scale: f32, sequence: Option<u32>, flags: u32) -> Option<Self> {
        let DollParts {
            subject: (key, model, subject_parts),
            links: linked,
            models: link_models,
            auras: aura_models,
            mut uploads,
        } = parts;
        let siblings = Siblings::of(&model);
        let mut models: Vec<(ModelKey, AgentModel)> = vec![(key.clone(), model)];
        models.extend(link_models);
        let mut frames = vec![AgentFrame {
            agent_id: DOLL_AGENT,
            kind: key.kind.clone(),
            placement: Placement {
                position: [0.0; 3],
                facing: [0.0, 1.0],
                scale,
            },
            state: None,
            wield: DEFAULT_WIELD,
            cape: key.cape,
        }];
        let mut drawn = vec![Drawn {
            agent: DOLL_AGENT,
            linked: false,
            parts: subject_parts,
            siblings,
        }];
        let mut link_ids = Vec::new();
        for (link, item, parts) in linked {
            let Some(agent) = link_agent(link) else {
                continue;
            };
            let key = link_key(&item);
            let siblings = models
                .iter()
                .find(|(k, _)| *k == key)
                .and_then(|(_, model)| Siblings::of(model));
            frames.push(AgentFrame {
                agent_id: agent,
                kind: key.kind.clone(),
                placement: Placement {
                    position: [0.0; 3],
                    facing: [0.0, 1.0],
                    scale: 1.0,
                },
                state: None,
                wield: DEFAULT_WIELD,
                cape: None,
            });
            drawn.push(Drawn {
                agent,
                linked: true,
                parts,
                siblings,
            });
            link_ids.push((agent, link));
        }
        // Each aura's model as a ghost's (`Live::effect_model`): its link
        // point, skeleton class flags and sequence 0, looping.
        let mut aura_specs = Vec::new();
        for (i, (file, model, parts)) in aura_models.into_iter().enumerate() {
            let Some(agent) = u32::try_from(i)
                .ok()
                .and_then(|i| AURA_AGENT_BASE.checked_add(i))
            else {
                continue;
            };
            let key: ModelKey = AgentKind::Npc {
                model_file_id: file,
            }
            .into();
            frames.push(AgentFrame {
                agent_id: agent,
                kind: key.kind.clone(),
                placement: Placement {
                    position: [0.0; 3],
                    facing: [0.0, 1.0],
                    scale: 1.0,
                },
                state: None,
                wield: DEFAULT_WIELD,
                cape: None,
            });
            let sequence = model.skeleton().and_then(|s| s.sequence(0).copied());
            let spec = (
                agent,
                file,
                model.preferred_link_point(),
                model.skeleton_class_flags(),
                sequence,
                model.sequence_seconds(0).unwrap_or(0.0),
                (parts, Siblings::of(&model)),
            );
            models.push((key, model));
            aura_specs.push(spec);
        }
        let mut agents = AgentScene::default();
        let report = agents.sync_ready(
            |key| {
                let at = models.iter().position(|(k, _)| k == key)?;
                Some(Ok(models.swap_remove(at).1))
            },
            &frames,
        );
        if !report.spawned.iter().any(|(id, _)| *id == DOLL_AGENT) {
            return None;
        }
        if let Some(index) = sequence {
            let _ = agents.set_sequence_index(DOLL_AGENT, index, flags);
        }
        for (agent, link) in link_ids {
            let _ = agents.set_link(agent, DOLL_AGENT, link);
        }
        drawn.retain(|d| report.spawned.iter().any(|(id, _)| *id == d.agent));
        // A scrolling part reads its own agent's sequence time.
        for d in &drawn {
            for part in d.parts.iter().flatten() {
                uploads.scroll_with(*part, d.agent);
            }
        }
        // The links take their frames on the first step.
        agents.advance(0.0);
        // `Live::aura`: each linked at its point, following the doll.
        let mut ghosts = GhostList::default();
        let mut auras = Vec::new();
        for (agent, file, preferred, flags, sequence, length, (parts, siblings)) in aura_specs {
            if !report.spawned.iter().any(|(id, _)| *id == agent) {
                continue;
            }
            let (point, at) =
                crate::doll_draw::aura_link::aura_point(&agents, DOLL_AGENT, preferred);
            let ghost = ghosts.create(
                file,
                at.unwrap_or([0.0; 3]),
                DURATION_FOREVER,
                sequence.as_ref(),
                length,
            );
            ghosts.set_follow(ghost, DOLL_AGENT, Some(point));
            for part in parts.iter().flatten() {
                uploads.scroll_with(*part, agent);
            }
            auras.push(DollAura {
                ghost,
                agent,
                file,
                flags,
                parts,
                siblings,
            });
        }
        let mut motion = Self {
            agents,
            drawn,
            ghosts,
            auras,
            uploads,
            clock: (0.0, 0.0),
        };
        motion.place_auras(0.0);
        Some(motion)
    }

    /// Action point `point` of the doll's subject as it stands now
    /// (its animation and placement): where the client's action-point query
    /// finds it on the drawn model. `None` when the model has no such point.
    pub fn point(&self, point: u32) -> Option<[f32; 3]> {
        let rows = self.agents.point_frame(DOLL_AGENT, point)?;
        Some([rows[0][3], rows[1][3], rows[2][3]])
    }

    /// How many of the items in its hands have a place now, for the log.
    pub fn placed_links(&self) -> usize {
        self.drawn
            .iter()
            .filter(|d| d.linked && self.agents.link_pose(d.agent).is_some())
            .count()
    }

    /// Every drawn vertex of the doll's subject as it stands now, what its
    /// hands hold left out.
    pub fn subject_vertices(&self) -> Vec<[f32; 3]> {
        use eden_client::agent_model::emitter_vertices::PartVertices;
        let subject = self.drawn.iter().find(|d| d.agent == DOLL_AGENT);
        let (Some(subject), Some(model), Some(pose)) = (
            subject,
            self.agents.agent_model(DOLL_AGENT),
            self.agents.pose(DOLL_AGENT),
        ) else {
            return Vec::new();
        };
        let vertices = PartVertices::new(model, &pose.palettes);
        subject
            .parts
            .iter()
            .enumerate()
            .filter(|(_, part)| part.is_some())
            .flat_map(|(i, _)| vertices.positions(i))
            .collect()
    }

    /// One step: the clock, the cloth and the links move `dt` seconds on.
    pub fn advance(&mut self, dt: f32) {
        let dt = dt.clamp(0.0, MAX_STEP_SECONDS);
        self.place_auras(dt);
        self.agents.advance(dt);
        self.clock = (dt, self.clock.1 + dt);
    }

    /// The placed sounds the last [`Self::advance`] reached. The looping ones
    /// a model starts with itself are not among them: they came with the
    /// step that set the doll up.
    pub fn sounds(&self) -> &[ModelSound] {
        self.agents.model_sounds()
    }

    /// The auras' ghosts `dt` seconds on, each where its link point is now
    /// and placed in the scene (the world's `follow_ghosts` and placement,
    /// `agent_view::aura_link`).
    fn place_auras(&mut self, dt: f32) {
        if self.auras.is_empty() {
            return;
        }
        let _ = self.ghosts.advance(dt);
        let agents = &self.agents;
        let auras = &self.auras;
        self.ghosts.follow(None, |agent, point, file| {
            let flags = auras.iter().find(|a| a.file == file).map_or(0, |a| a.flags);
            crate::doll_draw::aura_link::ghost_locate(agents, agent, point, flags)
        });
        for aura in &self.auras {
            if let Some(ghost) = self.ghosts.get(aura.ghost) {
                crate::doll_draw::aura_link::place_ghost(&mut self.agents, aura.agent, ghost);
            }
        }
    }

    /// Poses every drawn part in `scene` as the agents stand now, and feeds
    /// it the frame's effects as the world's agents are fed
    /// (`agent_view::feed_doll_effects`).
    pub fn pose(&mut self, scene: &mut Scene) {
        if let Some(pose) = scene.pose() {
            let (eye, target) = (pose.eye, pose.target);
            self.agents
                .set_view([target[0] - eye[0], target[1] - eye[1], target[2] - eye[2]]);
        }
        for drawn in &self.drawn {
            let pose = if drawn.linked {
                self.agents.link_pose(drawn.agent)
            } else {
                self.agents.pose(drawn.agent)
            };
            let Some(pose) = pose else {
                continue;
            };
            pose_parts(scene, &drawn.parts, drawn.siblings.as_ref(), &pose.palettes);
        }
        for aura in &self.auras {
            let pose = self
                .ghosts
                .get(aura.ghost)
                .and_then(|g| crate::doll_draw::aura_link::ghost_pose(&self.agents, aura.agent, g));
            let Some(pose) = pose else {
                continue;
            };
            pose_parts(scene, &aura.parts, aura.siblings.as_ref(), &pose.palettes);
        }
        let parts: Vec<(u32, &[Option<PartId>])> = self
            .drawn
            .iter()
            .map(|d| (d.agent, d.parts.as_slice()))
            .chain(self.auras.iter().map(|a| (a.agent, a.parts.as_slice())))
            .collect();
        crate::doll_draw::feed_doll_effects(
            scene,
            (&self.agents, &parts),
            &mut self.uploads,
            self.clock,
        );
    }
}

/// The links a doll draws: every link with an item.
pub fn drawn_links(links: &Links) -> impl Iterator<Item = (usize, LinkedItem)> + '_ {
    links
        .iter()
        .enumerate()
        .take(LINK_COUNT)
        .filter_map(|(link, item)| Some((link, (*item)?)))
}

#[cfg(test)]
mod tests {
    use super::*;
    use eden_client::agent_model::link::{LINK_1, LINK_3};
    use eden_client::agent_model::wield::item_type as t;

    /// **The doll's sequence follows the LEAD (slot 0), and each link's
    /// item is its own agent.** A sword in slot 0 and a shield in slot 1:
    /// the lead's type is the sword's whichever link comes first; no lead,
    /// none; the link agents differ from the doll's and each other.
    /// Fails with the offhand's type picked, or two links on one agent.
    #[test]
    fn the_lead_picks_the_sequence_and_each_link_is_an_agent() {
        let mut links: Links = [None; LINK_COUNT];
        links[LINK_3] = Some(LinkedItem {
            slot: 1,
            file_id: 0x2afc6,
            item_type: t::SHIELD,
            // The link's dye.
            dye: eden_client::agent_model::ground_item::ItemDye::NONE,
        });
        assert_eq!(lead_type(&links), None);
        links[LINK_1] = Some(LinkedItem {
            slot: 0,
            file_id: 0x383e,
            item_type: t::SWORD,
            // The link's dye.
            dye: eden_client::agent_model::ground_item::ItemDye::NONE,
        });
        assert_eq!(lead_type(&links), Some(t::SWORD));
        let ids: Vec<u32> = (0..LINK_COUNT).filter_map(link_agent).collect();
        assert_eq!(ids.len(), LINK_COUNT);
        assert!(!ids.contains(&DOLL_AGENT));
        assert!(ids.windows(2).all(|w| w[0] != w[1]));
        assert_eq!(drawn_links(&links).count(), 2);
    }

    /// The challenge screen's banner playing in `scene`, and its scene parts
    /// by model part.
    fn banner(
        scene: &mut Scene,
        source: &eden_store::LegacyArchiveSource,
    ) -> (DollMotion, Vec<PartId>) {
        use eden_client::qol::reward_screen::{QUEST_MODEL, SEQUENCE_FLAGS};
        let kind = AgentKind::Npc {
            model_file_id: QUEST_MODEL,
        };
        let model = AgentModel::load(source, &kind).expect("the banner");
        let mut uploads = crate::doll_draw::DollUploads::new(scene);
        let parts = crate::doll_draw::load_doll_model_parts(scene, &mut uploads, &model, 1.0)
            .expect("its parts load");
        let ids = parts.iter().map(|part| part.expect("a part")).collect();
        let subject = ((kind.into(), model, parts), uploads);
        let motion = DollMotion::single(subject, Some(1), SEQUENCE_FLAGS, 1.0).expect("it spawns");
        (motion, ids)
    }

    /// Whether each of `ids` is hidden once `motion` has gone `seconds` on
    /// and is drawn, no frame between.
    fn hidden_after(
        scene: &mut Scene,
        seconds: u32,
        motion: &mut DollMotion,
        ids: &[PartId],
    ) -> Vec<bool> {
        for _ in 0..seconds {
            for _ in 0..10 {
                motion.advance(0.1);
            }
        }
        motion.pose(scene);
        ids.iter()
            .map(|&id| scene.is_hidden(id).expect("a live part"))
            .collect()
    }

    /// **A model's own tracks hide and show its parts in a UI scene too.** The
    /// challenge screen's banner: its roll of cloth shows only while the
    /// banner unrolls, the whole cloth only after, its rod always. And
    /// **a late frame shows what the time says**, not what the frames before
    /// it passed: a banner drawn once, late, has every part as one drawn all
    /// the way.
    /// Fails when `feed_doll_effects` leaves out the tracks.
    #[test]
    #[ignore = "requires a real Gw.dat (EDEN_GAME_DAT) and a Vulkan device"]
    fn a_banner_s_roll_shows_only_while_it_unrolls() {
        const ROD: usize = 0;
        const ROLL: usize = 1;
        const CLOTH: usize = 29;
        let required = std::env::var("EDEN_REQUIRE_GAME_DAT").as_deref() == Ok("1");
        let Some(dat) = std::env::var_os("EDEN_GAME_DAT").map(std::path::PathBuf::from) else {
            assert!(!required, "EDEN_REQUIRE_GAME_DAT=1 but no EDEN_GAME_DAT");
            println!("SKIPPED -- NOT A PASS: EDEN_GAME_DAT is not set");
            return;
        };
        let mut shot = match eden_render::offscreen_map::OffscreenMap::headless(
            [64, 64],
            eden_mapdraw::map_controls::map_scene_camera(),
            eden_render::light::rig_uniform(),
        ) {
            Ok(shot) => shot,
            Err(error) => {
                assert!(!required, "no Vulkan device ({error})");
                println!("SKIPPED -- NOT A PASS: no Vulkan device ({error})");
                return;
            }
        };
        let scene = shot.scene();
        let source = eden_store::LegacyArchiveSource::open(&dat).expect("archive");
        let (mut steady, steady_ids) = banner(scene, &source);
        let mut seen = Vec::new();
        for (second, want) in [
            (1, [false, true, true]),
            (2, [false, false, true]),
            (3, [false, false, true]),
            (4, [false, true, false]),
            (5, [false, true, false]),
        ] {
            let all = hidden_after(scene, 1, &mut steady, &steady_ids);
            assert_eq!([ROD, ROLL, CLOTH].map(|i| all[i]), want, "at {second} s");
            seen.push(all);
        }
        for (seconds, want) in (1..).zip(&seen) {
            let (mut late, ids) = banner(scene, &source);
            let late = hidden_after(scene, seconds, &mut late, &ids);
            assert_eq!(&late, want, "drawn first at {seconds} s");
        }
    }
}
