//! The world map's mission-map inset through the real host
//! ([`crate::maps_hud::world::WorldMapHost`]): an explorable instance by the
//! Sunspear Sanctuary outpost, the inset pref on, so the map opens with the
//! inset and its callout to the outpost icon.

use eden_client::maps::compass::GamePos;
use eden_client::maps::world_map::{AgentSample, PlayerSample, Rect4f, zone_placement};
use eden_client::ui_forms::UiForms;
use eden_render::ui_viewport::UiViewports;
use eden_ui::game::{Notify, Resources, Tree};

use super::TURNED;
use crate::maps_hud::mission::{LayerInputs, MissionInputs};
use crate::maps_hud::world::{InsetInputs, WorldMapHost};
use crate::ui_demo::Content;

/// The Sunspear Sanctuary outpost.
const SUNSPEAR_SANCTUARY: u32 = 387;

/// The inset page.
pub(super) const INSET_PAGES: [&str; 1] = ["world_inset"];

/// The host, opened on the page.
pub(super) struct InsetShot {
    host: WorldMapHost,
}

impl InsetShot {
    pub(super) fn build(
        _tree: &mut Tree,
        _res: &mut Resources,
        _forms: Option<UiForms>,
    ) -> Box<dyn Content> {
        Box::new(Self {
            host: WorldMapHost::default(),
        })
    }
}

/// The explorable zone in the outpost's continent, in instance mode with
/// an inset, whose icon is nearest the outpost's.
fn instance_by(
    tables: &eden_client::maps::world_map::tables::MapTables,
    outpost: u32,
) -> Option<u32> {
    let near = tables.zone(outpost)?;
    let bounds = tables.world(near.world)?.bounds;
    let d = |icon: [u32; 2]| {
        u64::from(icon[0].abs_diff(near.icon[0])).pow(2)
            + u64::from(icon[1].abs_diff(near.icon[1])).pow(2)
    };
    (0u32..)
        .zip(&tables.zones)
        .filter(|(_, z)| {
            z.world == near.world
                && zone_placement(z, eden_client::instance::EXPLORABLE, bounds).offer_inset
        })
        .min_by_key(|(_, z)| d(z.icon))
        .map(|(m, _)| m)
}

impl Content for InsetShot {
    fn on_notify(&mut self, _tree: &mut Tree, _res: &mut Resources, _notify: Notify) {}

    fn reset(&mut self, _tree: &mut Tree, _res: &mut Resources) {}

    fn load_viewports(&mut self, _viewports: Option<&mut UiViewports>) {}

    fn shot_pages(&self) -> &'static [&'static str] {
        &INSET_PAGES
    }

    fn shot_page(&mut self, tree: &mut Tree, res: &mut Resources, _page: usize) {
        let tables = crate::maps_hud::map_tables();
        let Some((mission, zone)) =
            instance_by(tables, SUNSPEAR_SANCTUARY).and_then(|m| Some((m, tables.zone(m)?)))
        else {
            println!("inset page: no instance by mission {SUNSPEAR_SANCTUARY}");
            return;
        };
        let r = zone.rect_b;
        let query = Rect4f {
            x0: 0.0,
            y0: 0.0,
            x1: (r.x1 - r.x0).max(1) as f32 * 96.0,
            y1: (r.y1 - r.y0).max(1) as f32 * 96.0,
        };
        let agent = GamePos {
            x: query.x1 * 0.5,
            y: query.y1 * 0.5,
        };
        let player = PlayerSample {
            agent: Some(AgentSample {
                pos: agent,
                facing: 0.0,
            }),
            camera: TURNED,
            map_rect: query,
        };
        println!(
            "inset page: mission {mission}, icon {:?} (outpost icon {:?}), rect {r:?}",
            zone.icon,
            tables.zone(SUNSPEAR_SANCTUARY).map(|z| z.icon)
        );
        self.host.mission_map = eden_client::instance::EXPLORABLE;
        self.host.unlock(mission, tables.zones.len());
        self.host.unlock(SUNSPEAR_SANCTUARY, tables.zones.len());
        // A page shot again (the next interface size) closes the open map
        // first: the toggle opens it again.
        if self.host.is_open() {
            self.host.toggle(tree, tables, Some(mission), player, true);
        }
        self.host.toggle(tree, tables, Some(mission), player, true);
        let markers = eden_client::maps::mission_map::layers::Markers::default();
        let heroes = std::collections::BTreeMap::new();
        let carto = crate::maps_hud::carto::CartoDraw::default();
        let mut zoom = 1.0;
        // The zoom runs on the wall clock, the open fade on the tree's
        // clock: frames for 1.5 s.
        for _ in 0..30 {
            self.host.frame(
                tree,
                res,
                tables,
                player,
                None,
                InsetInputs {
                    s: MissionInputs {
                        mission: Some(mission),
                        map: eden_client::instance::EXPLORABLE,
                        agent: Some(agent),
                        observer: false,
                        camera: TURNED,
                        query,
                    },
                    l: LayerInputs {
                        markers: &markers,
                        fog: None,
                        party: [0.0, 0.0],
                        heroes: &heroes,
                        quest: None,
                        dots: &[],
                        viewpoint: None,
                        overlay: &[],
                        playbook: &[],
                        frontier: &[],
                        pathing: None,
                        pathing_style: Default::default(),
                        vanquish: None,
                        terrain: None,
                        dots_pick: false,
                        carto: &carto,
                        range_circles: &[],
                        range_extra: &[],
                        strokes: None,
                        symbols: None,
                    },
                    zoom: &mut zoom,
                },
            );
            std::thread::sleep(std::time::Duration::from_millis(50));
            let _ = tree.advance(0.05);
        }
    }
}
