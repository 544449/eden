//! The selection and the markers under agents: the selection rings, the
//! footprints, the ground rings and quest ribbon, the agents' looks and
//! the name tags' view.

use std::collections::BTreeMap;

use eden_client::agent_model::{AgentScene, Placement};
#[cfg(test)]
use eden_render::select_ring::CONSIDER_FRIENDLY;
use eden_render::select_ring::{
    RingClock, RingImage, RingState, RingSubject, SelectArt, SelectionRing, select_colour,
};

use super::{GHOST_ID_BASE, Live};
use super::{inner_of, live_mut_of};
use eden_base::world_types::TagView;

/// The selection ring's images: art 1's breathing
/// annulus and art 0's spinning one.
const RING_PULSE_FILE: u32 = 9089;

/// See [`RING_PULSE_FILE`].
const RING_SPIN_FILE: u32 = 9091;

/// The footprints' normal map (the high tier).
const FOOTPRINT_NORMAL_FILE: u32 = 191_423;

/// `EDEN_FOOTPRINT_PLANT=x,y`: plant a grid of prints there (`Live::plant_footprints`).
pub(super) const FOOTPRINT_PLANT_ENV: &str = "EDEN_FOOTPRINT_PLANT";

/// The footstep's usual footprint kind: payload 0 -> 2, payload 1 -> 3.
pub(super) const FOOTPRINT_KIND_PAYLOAD_0: u8 = 2;

/// See [`FOOTPRINT_KIND_PAYLOAD_0`].
pub(super) const FOOTPRINT_KIND_PAYLOAD_1: u8 = 3;

/// One drawn agent as the UI typed it this frame
/// (`crate::world_ui::WorldUi::agent_types`).
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct AgentLook {
    /// The consider colour, ARGB: the ring's and the bar's colour.
    pub consider: u32,
    /// The name flag word: hovered, selected, ...
    pub name_flags: u32,
    /// The own and dead bits.
    pub type_bits: u32,
    /// The health fraction.
    pub health: f32,
    /// A living character (gadgets and items have no character bar).
    pub living: bool,
    /// The click's type test fails
    /// (`eden_client::qol::select_guard`): never picked, hovered or sent
    /// as `CtoS 193`.
    pub refused: bool,
}

/// The viewer's selection and the overlay clock its ring animates on —
/// kept apart from the GPU state so the rules are pinned headless.
#[derive(Debug, Default, Clone, Copy, PartialEq)]
pub(super) struct Selection {
    /// The agent the last agent click picked, kept as the selection.
    pub(super) agent: Option<u32>,
    /// The selection overlay's clock.
    pub(super) clock: RingClock,
    /// The selected agent's own selected look is off:
    /// a gadget marked unselectable loses its selected look (its overlay),
    /// but the selection, the target
    /// and `CtoS 193` stay. Back on the next changed selection, not when the
    /// bit clears.
    pub(super) unshown: bool,
}

impl Selection {
    /// An agent click (the manual selection); `true` when the target
    /// changed, which is `CtoS 193 {agent, 0}` (sent by the caller;
    /// the secondary is Eden's absent auto-selection, assumed 0); the same
    /// target sends nothing.
    pub(super) fn select(&mut self, agent: u32) -> bool {
        let changed = self.agent != Some(agent);
        self.agent = Some(agent);
        if changed {
            self.unshown = false;
        }
        changed
    }

    /// The agent whose selected ring draws: the selection unless
    /// [`Selection::unshown`].
    pub(super) fn shown(&self) -> Option<u32> {
        self.agent.filter(|_| !self.unshown)
    }

    /// One frame: a selected agent no longer drawn (despawned) leaves no
    /// selection; then the clock runs while an overlay exists and resets to `0`
    /// while none does.
    pub(super) fn frame(&mut self, dt: f32, drawn: impl Fn(u32) -> bool) {
        if self.agent.is_some_and(|agent| !drawn(agent)) {
            self.agent = None;
        }
        self.clock.advance(dt, self.shown().is_some());
    }

    /// The ring under an agent standing at `placement` whose model's pick
    /// cylinder has radius `cylinder_radius`: the radius times the agent's
    /// scale, its facing, art 1, the friendly consider colour, selected.
    #[cfg(test)]
    pub(super) fn ring(placement: &Placement, cylinder_radius: f32) -> SelectionRing {
        Self::ring_as(
            placement,
            cylinder_radius,
            CONSIDER_FRIENDLY,
            RingState::Selected,
        )
    }

    /// `Selection::ring` in `consider` (the consider colour), selected or
    /// hovered (alpha `0xC0` / `0x60`, [`select_colour`]).
    pub(super) fn ring_as(
        placement: &Placement,
        cylinder_radius: f32,
        consider: u32,
        state: RingState,
    ) -> SelectionRing {
        SelectionRing {
            centre: [placement.position[0], placement.position[1]],
            radius: cylinder_radius * placement.scale,
            facing: placement.facing_unit(),
            colour_argb: select_colour(RingSubject::Living { consider }, state),
            art: SelectArt::Pulse,
            plane: 0,
        }
    }
}

/// The frame's selection ring:
/// the images once per surface, then the selected agent's ring on the
/// overlay clock (none without a selection).
pub fn rings(
    content: &crate::map_load::content::MapContent,
    renderer: &mut impl eden_mapdraw::map_surface::MapSurface,
) {
    let Some(inner) = content.agents.inner.as_ref() else {
        return;
    };
    let mut live = inner.live.borrow_mut();
    if !live.ring_images {
        live.ring_images = true;
        for (image, file_id) in [
            (RingImage::Pulse, RING_PULSE_FILE),
            (RingImage::Spin, RING_SPIN_FILE),
        ] {
            let Some(texture) = inner.loader.load_texture(file_id) else {
                eden_base::report(&format_args!("selection ring: {file_id} will not decode"));
                continue;
            };
            if let Err(error) =
                renderer.set_ring_image(image, texture.width(), texture.height(), texture.pixels())
            {
                eden_base::report(&format_args!("selection ring: {file_id}: {error}"));
            }
        }
    }
    if !live.ring_planes {
        live.ring_planes = true;
        let planes = inner
            .pick
            .as_deref()
            .map_or_default(eden_client::pick::MapPick::plane_triangles);
        let count = planes.len();
        let kept = renderer.set_ring_planes(planes);
        eden_base::report(&format_args!(
            "selection ring: {count} prop planes, {kept} triangles"
        ));
    }
    let rings = live.selection_rings();
    renderer.set_selection_rings(&rings, live.selection.clock.seconds());
    // The client's character shadows.
    live.agent_shadows_frame(inner, content, renderer);
    // The health bars and the target arrow (the character bar), images once.
    if !live.marker_images {
        live.marker_images = true;
        for file_id in eden_mapdraw::map_surface::markers::set_images(renderer, |id| {
            inner.loader.load_texture(id)
        }) {
            eden_base::report(&format_args!("agent markers: {file_id} will not decode"));
        }
    }
    let meshes = live.char_bar_meshes();
    let _ = eden_mapdraw::map_surface::markers::set_markers(renderer, &meshes);
}

/// The footprint texture array's layers (layer 0 the client's `.dat 191423`,
/// then one per model with generated prints) and each model's prints
/// (`eden_client::footprint_style`).
#[derive(Debug, Default)]
#[allow(clippy::type_complexity, reason = "each field is named in its doc")]
pub(super) struct PrintLayers {
    /// Whether the client's layer was read.
    loaded: bool,
    /// Every layer's extent: the client's.
    extent: [u32; 2],
    pub(super) layers: Vec<Vec<u8>>,
    /// The layers changed since the surface last took them.
    dirty: bool,
    /// By model index: its layer and feet, `None` where it generates none.
    styles: BTreeMap<usize, Option<(u16, [Option<eden_client::footprint_style::FootCell>; 2])>>,
}

impl PrintLayers {
    /// The print `model`'s foot `payload` leaves: its generated one (made on
    /// the model's first footstep), else the client's.
    #[allow(
        clippy::single_match_else,
        reason = "cached or made on first use, as one match"
    )]
    pub(super) fn style(
        &mut self,
        world: &AgentScene,
        model: usize,
        payload: u8,
    ) -> eden_client::footprints::FootprintStyle {
        use eden_client::footprint_style::{DEFAULT_FLOOR_TINT, STYLE_EXTENT, generate_tinted};
        use eden_client::footprints::FootprintStyle;
        let generate = |model| generate_tinted(model, DEFAULT_FLOOR_TINT);
        // Generated layers share the client's extent; before it is read, or
        // when it differs, there is nothing to share it with.
        if self.layers.is_empty() || self.extent != [STYLE_EXTENT; 2] {
            return FootprintStyle::CLIENT;
        }
        let entry = match self.styles.get(&model) {
            Some(entry) => *entry,
            None => {
                let made = world.model(model).and_then(generate).and_then(|prints| {
                    let layer = u16::try_from(self.layers.len()).ok()?;
                    self.layers.push(prints.rgba);
                    self.dirty = true;
                    Some((layer, prints.feet))
                });
                self.styles.insert(model, made);
                made
            }
        };
        let foot = entry.and_then(|(layer, feet)| {
            Some((layer, feet.get(usize::from(payload))?.as_ref().copied()?))
        });
        match foot {
            Some((layer, foot)) => FootprintStyle {
                layer,
                cell: Some(foot.cell),
                size: foot.size,
                depth: Some(foot.depth),
            },
            None => FootprintStyle::CLIENT,
        }
    }
}

/// The frame's footprints: the normal maps
/// when they change, then the prints of the 3 x 3 chunks around the camera.
pub fn footprints(
    content: &crate::map_load::content::MapContent,
    renderer: &mut impl eden_mapdraw::map_surface::MapSurface,
    eye: [f32; 2],
) {
    let Some(inner) = content.agents.inner.as_ref() else {
        return;
    };
    let mut live = inner.live.borrow_mut();
    let Live { prints, world, .. } = &mut *live;
    // Each drawn model's print is made in the frame it is first drawn, not on
    // its first footstep (which would re-upload every layer mid-walk); the
    // frame's new models share one upload below. Only once the client's layer
    // is read.
    if prints.loaded {
        let models: Vec<usize> = world
            .agents()
            .filter(|&(id, _)| id < GHOST_ID_BASE)
            .map(|(_, model)| model)
            .collect();
        for model in models {
            let _ = prints.style(world, model, 0);
        }
    }
    if !prints.loaded {
        prints.loaded = true;
        match inner.loader.load_texture(FOOTPRINT_NORMAL_FILE) {
            Some(texture) => {
                prints.extent = [texture.width(), texture.height()];
                prints.layers.insert(0, texture.pixels().to_vec());
                prints.dirty = true;
            }
            None => eden_base::report(&format_args!(
                "footprints: {FOOTPRINT_NORMAL_FILE} will not decode"
            )),
        }
    }
    if std::mem::take(&mut prints.dirty) {
        let [width, height] = prints.extent;
        let layers: Vec<&[u8]> = prints.layers.iter().map(Vec::as_slice).collect();
        if let Err(error) = renderer.set_footprint_normal_maps(width, height, &layers) {
            eden_base::report(&format_args!("footprints: the normal maps: {error}"));
        }
    }
    let (vertices, indices) = live.footprints.mesh_near(eye);
    renderer.set_footprints(&eden_client::footprints::vertex_bytes(&vertices), &indices);
}

/// The quest path's ribbon triangles (`eden_maps::maps_hud::ribbon`), drawn
/// from the next frame on; empty draws none.
pub fn set_quest_ribbon(
    content: Option<&crate::map_load::content::MapContent>,
    triangles: &[eden_render::scene::particles::ParticleVertex],
    occludes: bool,
) {
    if let Some(inner) = inner_of(content) {
        let mut live = inner.live.borrow_mut();
        live.quest_ribbon.clear();
        live.quest_ribbon.extend_from_slice(triangles);
        live.quest_ribbon_occludes = occludes;
    }
}

/// The skill rings' and AoE discs' triangles
/// (`eden_maps::maps_hud::ribbon`), drawn from the next frame on; empty draws
/// none.
pub fn set_ground_rings(
    content: Option<&crate::map_load::content::MapContent>,
    triangles: &[eden_render::scene::particles::ParticleVertex],
) {
    if let Some(inner) = inner_of(content) {
        let mut live = inner.live.borrow_mut();
        live.ground_rings.clear();
        live.ground_rings.extend_from_slice(triangles);
    }
}

/// The drawn agents as the name tags typed them (`WorldUi::agent_types`):
/// the consider colours
/// of the selection rings ([`Live::selection_rings`]) and
/// the character bar inputs ([`Live::char_bar_meshes`]); `map` is the current map,
/// `bars` how large the player has the health bars.
pub fn set_agent_looks(
    content: Option<&crate::map_load::content::MapContent>,
    map: Option<eden_client::agent_text::filter::MissionMap>,
    looks: BTreeMap<u32, AgentLook>,
    bars: eden_client::char_bar::BarSize,
) {
    if let Some(inner) = inner_of(content) {
        let mut live = inner.live.borrow_mut();
        live.looks = looks;
        live.look_map = map;
        live.bars.set_size(bars);
    }
}

/// A name tag's or a bar's click: the selection a world click on the agent
/// makes, if the agent is still drawn. `own`: `agent` is the session's
/// controlled agent (a party self-row or HUD bar click); over the synthetic set
/// (`EDEN_AGENTS`, whose ids are not the session's) the drawn local player
/// stands for it — the client draws one world, so its own agent's id is the one
/// it selects. `CtoS 193` carries the session's id either way.
///
/// With the dev menu's "Party select takes control" ([`super::DevSettings::party_control`],
/// Eden's own) a select of an agent stood by the set (a party member, the mock
/// heroes) makes it the controlled one (`SyntheticAgents::set_controlled`), and
/// the self row takes control back to the home player. The selects arrive as
/// one stream (a party bar and a name tag alike), so a tag
/// click on a member takes control too.
pub fn select(content: Option<&crate::map_load::content::MapContent>, agent: u32, own: bool) {
    let Some(mut live) = live_mut_of(content) else {
        return;
    };
    let take = live.dev.party_control;
    let drawn = own
        .then(|| {
            live.synthetic.as_ref().and_then(|set| {
                if take {
                    set.home_player()
                } else {
                    set.local_player()
                }
            })
        })
        .flatten()
        .map_or(agent, |p| p.0);
    if drawn < GHOST_ID_BASE && live.world.placement(drawn).is_some() {
        if take {
            live.take_control_of(drawn);
        }
        live.select_drawn(drawn, agent);
        if let Some(camera) = live.camera.as_mut() {
            camera.on_mouse_select();
        }
    }
}

/// The agents left clicks hit since the last call
/// (`crate::world_ui::WorldUi::world_clicks`).
pub fn take_agent_clicks(
    content: Option<&crate::map_load::content::MapContent>,
) -> Vec<(u32, bool)> {
    live_mut_of(content).map_or_default(|mut live| std::mem::take(&mut live.agent_clicks))
}

/// The agents holding an NPC bang, whose quest bit the name tags'
/// type test reads (`crate::world_ui::WorldUi::set_quest_npcs`); empty
/// without agents.
pub fn quest_npcs(
    content: Option<&crate::map_load::content::MapContent>,
) -> std::collections::BTreeSet<u32> {
    inner_of(content).map_or_default(|inner| inner.live.borrow().npc_bangs.quest_agents())
}

/// The clickable name tag under the pointer this frame
/// (`eden_ui::game::agent_text::AgentNames::hovered_agent`), for the next
/// hover frame.
pub fn set_tag_under(content: Option<&crate::map_load::content::MapContent>, agent: Option<u32>) {
    if let Some(mut live) = live_mut_of(content) {
        live.tag_under = agent;
    }
}

/// The name tags' input for this frame (`crate::world_ui::WorldUi::name_tags`):
/// the camera it was drawn through, the viewpoint, and each drawn agent with
/// its hover, selection and name; `None` without agents or before the first
/// frame.
pub fn tag_view(content: Option<&crate::map_load::content::MapContent>) -> Option<TagView> {
    let inner = inner_of(content)?;
    inner.live.borrow().tag_view()
}
