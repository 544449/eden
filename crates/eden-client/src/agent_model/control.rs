//! What the view asks of a drawn agent: its link, gadget or ground-item role,
//! a ghost's placement, its emitters, and the frame's wind and camera.

use super::{AgentScene, LinkHold, clouds, gadget, ghost, ground_item, link, rig};

impl AgentScene {
    /// Agent `id` is out of the client's agent working set this frame
    /// (the agent manager's render cull,
    /// `map_content::vis::MapVis::working_cells`; a linked item takes its agent's).
    /// Until it is kept again, as the client's render of a culled agent:
    /// a character advances its animation time alone, its cloth, clouds
    /// and lightning holding (the character view's render); a gadget
    /// holds everything, its clip too (the gadget's render);
    /// a linked item holds everything, as its agent's
    /// model animate never reaches the link loop. Default kept.
    pub fn set_culled(&mut self, id: u32, culled: bool) {
        if let Some(held) = self.agents.get_mut(&id) {
            held.culled = culled;
        }
    }

    /// Ghost `id`'s shape-2 emitters spawn on agent `parent`'s model from
    /// now on (the model emitter update under the model link); `None`: on nothing.
    pub fn set_vertex_parent(&mut self, id: u32, parent: Option<u32>) {
        if let Some(held) = self.agents.get_mut(&id) {
            held.vertex_parent = parent;
        }
    }

    /// Marks agent `id` (drawn) as the item linked at agent `parent`'s link
    /// `link` (the composite's update → the model link): from now on it is
    /// posed under that link ([`Self::link_pose`]) by its own clock, and its
    /// cloth runs there. `true` when the link is new.
    pub fn set_link(&mut self, id: u32, parent: u32, link: usize) -> bool {
        let Some(held) = self.agents.get_mut(&id) else {
            return false;
        };
        if held
            .link
            .as_ref()
            .is_some_and(|l| l.parent == parent && l.link == link)
        {
            return false;
        }
        held.link = Some(LinkHold {
            parent,
            link,
            clock: link::LinkClock::default(),
            frame: None,
        });
        true
    }

    /// The model's sequence-index set `(model, index, flags)` on drawn agent
    /// `id`'s model (`AgentAnimator::set_sequence_index`): a UI doll's
    /// sequence, played on its clock from now on; its cloth, points and
    /// linked items follow it as any agent's. `false` when `id` is not drawn
    /// or its model has no skeleton.
    pub fn set_sequence_index(&mut self, id: u32, index: u32, flags: u32) -> bool {
        let Some(held) = self.agents.get_mut(&id) else {
            return false;
        };
        let Some((model, skeleton)) = rig(&self.models, held.model) else {
            return false;
        };
        held.animator
            .set_sequence_index(model.animations_for(held.wield), &skeleton, index, flags);
        true
    }

    /// Marks agent `id` (drawn) as a gadget ([`gadget`]):
    /// the first call installs the constructor's sequence, then `state` (the last
    /// `277` word, if one came) is applied when it changed. `true` when the
    /// agent became a gadget.
    pub fn set_gadget(&mut self, id: u32, state: Option<u32>) -> bool {
        let Some(held) = self.agents.get_mut(&id) else {
            return false;
        };
        let Some((_, Some(model))) = self.models.get(held.model) else {
            return false;
        };
        let skeleton = model.skeleton();
        let new = held.gadget.is_none();
        let clock = held
            .gadget
            .get_or_insert_with(|| gadget::GadgetClock::new(skeleton.as_ref()));
        if let Some(state) = state {
            clock.set_state(skeleton.as_ref(), state);
        }
        new
    }

    /// Marks agent `id` (drawn) as a ground item:
    /// the item agent's model create ends in
    /// the model's sequence set `(model, 0x303e5306, 3)` on every ground model
    /// ([`ground_item::GROUND_SEQUENCE`]), held on that clip as a gadget's
    /// (no character states). `true` the first time.
    pub fn set_ground_item(&mut self, id: u32) -> bool {
        let Some(held) = self.agents.get_mut(&id) else {
            return false;
        };
        if held.gadget.is_some() {
            return false;
        }
        let Some((_, Some(model))) = self.models.get(held.model) else {
            return false;
        };
        held.gadget = Some(gadget::GadgetClock::with_sequence(
            model.skeleton().as_ref(),
            ground_item::GROUND_SEQUENCE,
            ground_item::GROUND_SEQUENCE_FLAGS,
        ));
        true
    }

    /// Ghost `id` is posed at `placed` (its frame and tick) from now on, its
    /// emitters too; `None` returns it to its placement.
    /// `carries`: the ghost follows an agent, so its live particles move
    /// with it; a projectile's stay where they were emitted (its trail).
    pub fn set_placed(
        &mut self,
        id: u32,
        placed: Option<(ghost::LinkFrame, Option<i32>)>,
        carries: bool,
    ) {
        if let Some(held) = self.agents.get_mut(&id) {
            held.placed = placed;
            held.placed_carries = carries;
        }
    }

    /// Holds agent `id`'s emitters off ([`clouds::CloudSims::set_muted`]).
    pub fn set_emitters_muted(&mut self, id: u32, muted: &[bool]) {
        if let Some(held) = self.agents.get_mut(&id) {
            held.clouds.set_muted(muted);
        }
    }

    /// Agent `id`'s clouds as authored with `edits` on top
    /// ([`clouds::CloudSims::apply_edits`]).
    pub fn set_cloud_edits(&mut self, id: u32, edits: &[Option<clouds::CloudEdit>]) {
        let Some(held) = self.agents.get_mut(&id) else {
            return;
        };
        if let Some((_, Some(model))) = self.models.get(held.model) {
            held.clouds.apply_edits(model.clouds(), edits);
        }
    }

    /// The model's stop-emitting `(model, 1)` on agent `id`
    /// ([`clouds::CloudSims::stop_emitting`]): its emitters stop, its
    /// particles stay. Returns the longest life left; `0.0` when nothing is
    /// alive or `id` is not drawn.
    pub fn stop_emitting(&mut self, id: u32) -> f32 {
        self.agents
            .get_mut(&id)
            .map_or(0.0, |held| held.clouds.stop_emitting())
    }

    /// Agent `id`'s cloth at geoset LOD `lod` (the client's cloth animate:
    /// cloth LOD 1 at LOD 1 and 2), each piece that carries one
    /// (`cloth::ClothSim::set_lod`).
    pub fn set_cloth_lod(&mut self, id: u32, lod: usize) {
        let Some(held) = self.agents.get_mut(&id) else {
            return;
        };
        let Some(model) = self.models.get(held.model).and_then(|m| m.1.as_ref()) else {
            return;
        };
        for ((_, record), sim) in model.cloths().iter().zip(&mut held.cloths) {
            sim.set_lod(record, usize::from(lod != 0));
        }
    }

    /// This frame's wind force (`crate::map_content::wind`), which every cloth reads.
    pub fn set_wind(&mut self, force: [f32; 3]) {
        self.wind = force;
    }

    /// This frame's camera, `target - eye`: the billboard transforms of every
    /// agent face it (the model's view change; a straight up or down view keeps
    /// the last bases, as the client returns early).
    pub fn set_view(&mut self, direction: [f32; 3]) {
        if let Some(view) = eden_assets::model::billboard::ViewBases::from_direction(direction) {
            self.view = Some(view);
        }
    }
}
