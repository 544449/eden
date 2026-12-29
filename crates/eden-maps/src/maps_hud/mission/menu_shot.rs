//! The mission map's window for the mobile menu's shot page: one map of the
//! game's tables, seven heroes and no session.

use eden_client::maps::compass::{GamePos, Rect4f};
use eden_client::maps::mission_map::layers::Markers;
use eden_ui::game::hero_flags::TileState;
use eden_ui::game::{Resources, Tree};

use super::super::carto::CartoDraw;
use super::super::{MISSION_MAP, NO_POINT, map_tables};
use super::{LayerInputs, MissionInputs, MissionMapHost};

/// The shown mission.
const MISSION: u32 = 10;
/// Game units in one world-map unit.
const GAME_UNITS: f32 = 96.0;

/// The page's window.
#[derive(Debug)]
pub struct MenuShot {
    host: MissionMapHost,
    inputs: MissionInputs,
}

/// Nothing over the map.
fn with_layers<T>(f: impl FnOnce(&LayerInputs<'_>) -> T) -> T {
    f(&LayerInputs {
        markers: &Markers::default(),
        fog: None,
        party: NO_POINT,
        heroes: &std::collections::BTreeMap::new(),
        quest: None,
        dots: &[],
        dots_pick: false,
        viewpoint: None,
        overlay: &[],
        playbook: &[],
        frontier: &[],
        carto: &CartoDraw::default(),
        pathing: None,
        pathing_style: Default::default(),
        vanquish: None,
        terrain: None,
        range_circles: &[],
        range_extra: &[],
        strokes: None,
        symbols: None,
    })
}

impl MenuShot {
    /// Opens the window, the player in the middle of the map; no window
    /// without the game's tables.
    pub fn open(tree: &mut Tree) -> Self {
        #[allow(clippy::cast_precision_loss, reason = "world-map units")]
        let side = map_tables().zone(MISSION).map_or([0.0; 2], |z| {
            let r = z.rect_b;
            [r.x1.abs_diff(r.x0), r.y1.abs_diff(r.y0)].map(|v| v as f32 * GAME_UNITS)
        });
        let inputs = MissionInputs {
            mission: Some(MISSION),
            map: MISSION_MAP,
            agent: Some(GamePos {
                x: side[0] * 0.5,
                y: side[1] * 0.5,
            }),
            observer: false,
            camera: [0.0, 1.0],
            query: Rect4f {
                x0: 0.0,
                y0: 0.0,
                x1: side[0],
                y1: side[1],
            },
        };
        let mut host = MissionMapHost::default();
        with_layers(|l| host.open_window(tree, map_tables(), inputs, l));
        host.set_flag_row(tree, 7, |_| TileState::default());
        host.sync_vanquish_button(tree, true, false);
        Self { host, inputs }
    }

    /// The map at the window's size.
    pub fn frame(&mut self, tree: &mut Tree, res: &mut Resources) {
        let host = &mut self.host;
        let Some(open) = host.open.as_mut() else {
            return;
        };
        let (tables, s, zoom) = (map_tables(), self.inputs, host.zoom);
        let rect = tree.rect(open.ui.content).unwrap_or_default();
        open.pane.resize([rect.w, rect.h], zoom);
        open.pane.sync_history(tables, s);
        open.pane.map.prepare(0.0, s.agent, s.query, zoom);
        let draw = with_layers(|l| open.pane.draw(tables, res, &mut host.tinted, zoom, s, l));
        open.ui.set_draw(tree, draw);
    }

    /// The window goes with its page.
    pub fn close(mut self, tree: &mut Tree) {
        self.host.close(tree);
    }
}
