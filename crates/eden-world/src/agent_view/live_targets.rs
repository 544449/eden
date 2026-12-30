//! What the UI reads off the drawn agents: the tag view, a walk to a point, the agent targets, selection rings, character bars.

use super::selection::Selection;
use super::{
    AgentId, AgentKind, AgentTarget, CONSIDER_FRIENDLY, GHOST_ID_BASE, Instant, LazyPosed, Live,
    MapPoint, OrderMove, RingState, SelectionRing, TagAgent, TagView, qol_guard,
};

impl Live {
    /// The name tags' view of this frame (`tag_view`).
    pub(super) fn tag_view(&self) -> Option<TagView> {
        let camera = self.camera_view?;
        let agents = self
            .world
            .agents()
            .filter(|&(id, _)| id < GHOST_ID_BASE)
            .filter_map(|(id, _)| {
                let (placement, model) = self.world.placement(id)?;
                let kind = self.kinds.get(&id);
                // The agent's height, as `follow_target` reads it.
                let height = self.world.model(model).map_or(0.0, |model| {
                    let cylinder = model.pick_cylinder();
                    cylinder.top - cylinder.bottom
                });
                Some(TagAgent {
                    id,
                    position: placement.position,
                    facing: placement.facing,
                    height: height * placement.scale,
                    hovered: self.hover == Some(id),
                    selected: self.selection.agent == Some(id),
                    player: matches!(kind, Some(AgentKind::Player { .. })),
                    name: self.names.get(&id).cloned(),
                    plate: self.plates.get(&id).cloned(),
                    // The offline set's agents have no records: their kinds
                    // name them.
                    kind: self.synthetic.as_ref().and(kind.cloned()),
                    pickable: eden_client::qol::select_guard::gadget_pickable(
                        self.gadget_state(id),
                    ),
                })
            })
            .collect();
        Some(TagView {
            camera,
            viewpoint: self.own_position(),
            viewpoint_plane: self
                .player_id()
                .and_then(|id| self.planes.get(&id).copied())
                .unwrap_or(0),
            own: self.player_id(),
            agents,
            table: self.table.clone(),
        })
    }

    /// A move order to `dest`: the local player's prediction in
    /// the synthetic set's world, and the order it would send. `Err` names
    /// why nothing was ordered.
    /// A ground click's walk to the point:
    /// autorun off, the walk advanced by 0.0 so the key
    /// change's stop goes out first, then the order
    /// (`SyntheticAgents::walk_to_point`, `SessionPlayer::walk_to_point`).
    pub(super) fn walk_to_point(&mut self, dest: MapPoint) -> Result<OrderMove, String> {
        self.keys.stop_auto();
        let Some(synthetic) = self.synthetic.as_mut() else {
            // The session's controlled agent: the prediction on the session's
            // world, its `CtoS 71` / `62` queued for the link.
            if let Some(session) = self.session.as_ref()
                && self.session_player.agent.is_some()
            {
                return self.session_player.walk_to_point(session, dest);
            }
            return Err("no agents, so no player to move".to_owned());
        };
        synthetic
            .walk_to_point(dest)
            .map_err(|error| error.to_string())
    }

    /// The player's order (attack, follow, interact, pickup, use) took the
    /// client control: autorun off and the session player's walk stops
    /// sending (`SessionPlayer::drop_own_control`), so a held autorun
    /// does not run the character past the target it was sent to.
    pub fn drop_own_control(&mut self) {
        self.keys.stop_auto();
        if let Some(session) = self.session.as_ref()
            && self.session_player.agent.is_some()
        {
            self.session_player.order_took_control(session);
        }
    }

    /// Every drawn agent but the ghosts, as the agent find sees it: a
    /// living character on its placement, its model's pick cylinder; and its
    /// drawn parts under this frame's pose, for the model fallback.
    ///
    /// Built once per frame and shared by the frame's clicks and hover
    /// ([`Live::targets`]); each agent's pose is the one the last frame drew
    /// ([`Live::drawn_poses`]: the picture the pointer is over), evaluated
    /// afresh only for an agent not drawn yet.
    pub(super) fn agent_targets(&self) -> &(Vec<AgentTarget>, Vec<LazyPosed>) {
        self.targets.get_or_init(|| {
            // Each agent's kind, for its class's bounds intersection (an item's
            // ×1.5 radius and 25 minimum height).
            let kinds: std::collections::BTreeMap<u32, eden_client::world::AgentKind> = self
                .session
                .as_ref()
                .and_then(|s| {
                    s.with_world(|w| {
                        self.world
                            .agents()
                            .filter_map(|(id, _)| {
                                w.identity(AgentId(id)).map(|(_, kind, _)| (id, kind))
                            })
                            .collect()
                    })
                })
                .unwrap_or_default();
            self.world
                .agents()
                .filter(|&(id, _)| id < GHOST_ID_BASE)
                .filter_map(|(id, _)| {
                    let (placement, index) = self.world.placement(id)?;
                    let model = self.world.model(index)?;
                    let mut target = AgentTarget::living_character(
                        id,
                        placement.position,
                        model.pick_cylinder(),
                        placement.scale,
                    );
                    if let Some(&kind) = kinds.get(&id) {
                        target = target.for_kind(kind);
                    }
                    // The pick-type test under the click's mask.
                    qol_guard::apply(
                        &mut target,
                        self.looks.get(&id),
                        self.gadget_state(id),
                        self.pickups.refuses(id),
                    );
                    let bounds = self
                        .drawn_poses
                        .get(&id)
                        .map_or_else(|| model.world_bounds(&placement), |pose| pose.bounds);
                    Some((target, LazyPosed::new(bounds)))
                })
                .unzip()
        })
    }

    /// The rings: the selected agent's, and the hovered agent's when it is
    /// another (the hover's /
    /// primary selection's overlay: one overlay per agent, selected beats
    /// hovered), each in the agent's consider colour as the name tags
    /// computed it (`set_agent_looks`; friendly green for an agent
    /// they did not type). Assumed: gadgets and items are drawn as living
    /// agents (their own colour is the same green, alpha `0xFF` selected).
    pub(super) fn selection_rings(&self) -> Vec<SelectionRing> {
        let ring = |id: u32, state: RingState| {
            let (placement, model) = self.world.placement(id)?;
            let radius = self.world.model(model)?.pick_cylinder().radius;
            let consider = self
                .looks
                .get(&id)
                .map_or(CONSIDER_FRIENDLY, |l| l.consider);
            Some(SelectionRing {
                plane: self.planes.get(&id).copied().unwrap_or(0),
                ..Selection::ring_as(&placement, radius, consider, state)
            })
        };
        // An unshown selection draws no ring.
        let selected = self.selection.shown();
        // `EDEN_HOVER` draws its agent hovered: the ring too.
        let hovered = self
            .forced_hover
            .or(self.hover)
            .filter(|&id| id < GHOST_ID_BASE && Some(id) != selected);
        selected
            .and_then(|id| ring(id, RingState::Selected))
            .into_iter()
            .chain(hovered.and_then(|id| ring(id, RingState::Hovered)))
            .collect()
    }

    /// This frame's character-bar health bars and arrow
    /// (`eden_client::char_bar::CharBars::frame`): every
    /// drawn living the tags typed, at its drawn feet (one unit up), its pick
    /// cylinder's height × scale, the tags' name flags, own/dead bits and
    /// consider colour, and its health fraction for both of the bar's health
    /// values (Eden keeps one fraction); seen through the last frame's camera.
    /// The arrow's pick quad is not handed to the click yet.
    pub(super) fn char_bar_meshes(&mut self) -> Vec<eden_client::char_bar::MarkerMesh> {
        use eden_client::char_bar::{CharAgent, CharBarView};
        let now = Instant::now();
        let dt = self
            .last_markers
            .replace(now)
            .map_or(0.0, |t| now.duration_since(t).as_secs_f32());
        let Some(camera) = self.camera_view else {
            return Vec::new();
        };
        let agents: Vec<CharAgent> = self
            .looks
            .iter()
            .filter(|&(&id, look)| look.living && id < GHOST_ID_BASE)
            .filter_map(|(&id, look)| {
                let (placement, model) = self.world.placement(id)?;
                let c = self.world.model(model)?.pick_cylinder();
                let [x, y, z] = placement.position;
                Some(CharAgent {
                    id,
                    position: [x, y, z + eden_client::pick::walk::FEET_OFFSET],
                    height: (c.top - c.bottom) * placement.scale,
                    flags: look.name_flags,
                    type_bits: look.type_bits,
                    health: [look.health; 2],
                    argb: look.consider,
                })
            })
            .collect();
        let view = CharBarView {
            eye: camera.eye,
            target: camera.target,
            map: self.look_map.unwrap_or(eden_base::world_types::VIEWER_MAP),
            // The UI is not visible while a cinematic
            // plays (a cinematic's start hides it).
            ui_visible: !self.cinematic && !self.detached,
        };
        self.bars.frame(&view, &agents, dt).meshes
    }
}
