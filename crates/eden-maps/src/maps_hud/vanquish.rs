//! The Vanquish overlay's host (a
//! mod, off): every update in an explorable area - the overlay shown or not
//! (all explorable areas) - the foe tracker fed from the session's agent table and the
//! explore grid swept round the player; the grid built on the map load on a
//! worker, rebuilt on a closed-plane change or when the player stands on an
//! unreachable trapezoid (once each); its fog image registered here; the
//! static layer (`eden_client::maps::vanquish_overlay::draw::static_draw`) kept
//! until the grid changes.

use std::collections::BTreeMap;
use std::sync::Arc;
use std::time::{Duration, Instant};

use eden_client::agent_text::filter::status;
use eden_client::maps::pathing_overlay::draw::PathingDraw;
use eden_client::maps::vanquish_overlay::draw::{VanquishColours, static_draw};
use eden_client::maps::vanquish_overlay::grid::{BuiltGrid, ExploreGridBuild, RebuildGate};
use eden_client::maps::vanquish_overlay::{FoeSample, VanquishTracker, player_dead};
use eden_ui::game::{Resources, TextureRef};

use eden_base::world_types::AgentType;

use eden_base::world_types::TagView;

/// GWToolbox's update rate (`FrameRateCheck(last_check, 30)`).
const UPDATE: Duration = Duration::from_millis(33);

/// The overlay's prefs (`EdenPref::Vanquish*`).
#[derive(Clone, Copy, Debug, Default, PartialEq)]
#[allow(
    clippy::struct_excessive_bools,
    reason = "one field per EdenPref switch, as the options store them"
)]
pub struct VanquishPrefs {
    /// The switch (off).
    pub on: bool,
    /// The mission map surface (on under the switch).
    pub mission_map: bool,
    /// The compass surface (off).
    pub compass: bool,
    /// The world map surface, the current zone (off).
    pub world_map: bool,
    /// The colours and marker size.
    pub colours: VanquishColours,
}

/// What a surface draws this frame.
#[derive(Clone, Copy, Debug)]
pub struct VanquishLayer<'a> {
    /// The static layer, game units.
    pub static_draw: &'a Arc<PathingDraw>,
    /// The fog image.
    pub image: Option<TextureRef>,
    /// The foes.
    pub tracker: &'a VanquishTracker,
    /// The player's game position.
    pub player: Option<[f32; 2]>,
    /// The colours.
    pub colours: VanquishColours,
    /// `(killed, to_kill)`, for the count label.
    pub status: (u32, u32),
    /// Navigating to the closest foe (the menu offers Stop).
    pub navigating: bool,
}

/// [`VanquishLayer`] owned, for the world map host.
#[derive(Clone, Debug)]
pub struct WorldVanquish {
    /// The static layer, game units.
    pub static_draw: Arc<PathingDraw>,
    /// The foes.
    pub tracker: VanquishTracker,
    /// The player's game position.
    pub player: Option<[f32; 2]>,
    /// The colours.
    pub colours: VanquishColours,
}

/// The overlay on the compass this frame: the static layer and the markers
/// projected into normalised canvas units and cut at the disc; the markers
/// sized `marker_size` px on a canvas `side` units across.
pub fn on_compass(
    l: &VanquishLayer<'_>,
    origin: eden_client::maps::compass::GamePos,
    basis: eden_client::maps::compass::CompassBasis,
    side: f32,
) -> (PathingDraw, Option<TextureRef>, PathingDraw) {
    use eden_client::maps::compass::pathing::{canvas_projection, disc_clip};
    use eden_client::maps::pathing_overlay::draw::clip_draw;
    use eden_client::maps::vanquish_overlay::draw::{markers, projected};
    let project = canvas_projection(origin, basis);
    let disc = disc_clip();
    // Only the outline segments near the disc are projected (the largest
    // grid has 22k of them).
    let reach = eden_client::maps::vanquish_overlay::COMPASS_RANGE + 200.0;
    let near = |p: [f32; 2]| (p[0] - origin.x).hypot(p[1] - origin.y) < reach;
    // The near outline is copied, not the whole layer.
    let s = &**l.static_draw;
    let (outline, outline_rgba) = s
        .outline
        .iter()
        .zip(&s.outline_rgba)
        .filter(|(seg, _)| near(seg[0]) || near(seg[1]))
        .map(|(&seg, &rgba)| (seg, rgba))
        .unzip();
    let local = PathingDraw {
        shadow: s.shadow.clone(),
        shadow_rgba: s.shadow_rgba.clone(),
        fill: s.fill.clone(),
        fill_rgba: s.fill_rgba.clone(),
        ground_uv: s.ground_uv.clone(),
        outline,
        outline_rgba,
        ..*s
    };
    let static_layer = clip_draw(&projected(&local, &project), &disc);
    let colours = VanquishColours {
        marker_size: l.colours.marker_size / side.max(1.0),
        ..l.colours
    };
    let px = 1.0 / side.max(1.0);
    let live = clip_draw(&markers(l.tracker, &project, l.player, &colours, px), &disc);
    (static_layer, l.image, live)
}

/// The overlay's state for the session.
#[derive(Debug, Default)]
pub struct VanquishHost {
    /// The map file and the instance type the state is for.
    key: Option<(u32, u32)>,
    /// The load generation (a new key bumps it).
    load: u64,
    source: Option<eden_client::maps::cartography::bake::Source>,
    tracker: VanquishTracker,
    build: Option<ExploreGridBuild>,
    built: Option<BuiltGrid>,
    /// The prop states' version the grid was built under.
    built_version: u64,
    gate: RebuildGate,
    image: Option<TextureRef>,
    static_draw: Option<Arc<PathingDraw>>,
    /// The grid was replaced (or the colours changed) since the image and
    /// the static layer were made: both made again.
    dirty: bool,
    /// The image's pixels, for a sweep's patch.
    image_bytes: Vec<u8>,
    /// The colours the image and the static layer were made with.
    made_with: Option<VanquishColours>,
    /// Cells a sweep explored since the last frame: patched into the image,
    /// the static layer (its frontier) made again.
    explored: Vec<(i32, i32)>,
    player: Option<[f32; 2]>,
    last: Option<Instant>,
    freed: Vec<TextureRef>,
    /// "Navigate to closest enemy" (`eden_client::maps::vanquish_overlay::nav`).
    nav: eden_client::maps::vanquish_overlay::nav::Navigator,
    /// Its goal this update.
    nav_goal: Option<[f32; 2]>,
}

/// The agents present: the session's table (every agent, drawn or not),
/// else the drawn ones (the offline set); facing from the drawn copy.
fn samples(view: &TagView, types: &BTreeMap<u32, AgentType>) -> Vec<FoeSample> {
    let facing = |id: u32| {
        view.agents
            .iter()
            .find(|a| a.id == id)
            .map_or(0.0, |a| a.facing[1].atan2(a.facing[0]))
    };
    let foe_of = |id: u32, pos: [f32; 2]| {
        types.get(&id).map(|t| FoeSample {
            id,
            pos,
            facing: facing(id),
            ty: t.ty,
        })
    };
    if view.table.is_empty() {
        view.agents
            .iter()
            .filter_map(|a| foe_of(a.id, [a.position[0], a.position[1]]))
            .collect()
    } else {
        view.table
            .iter()
            .filter_map(|t| foe_of(t.id, t.position))
            .collect()
    }
}

impl VanquishHost {
    /// The drawn map's file and the asset chain, each frame (`crate::map_view`).
    pub fn set_map(
        &mut self,
        file: Option<u32>,
        mission_map: u32,
        on: bool,
        source: &dyn Fn() -> eden_client::maps::cartography::bake::Source,
    ) {
        if !on {
            let mut freed = std::mem::take(&mut self.freed);
            freed.extend(self.image.take());
            *self = Self {
                freed,
                ..Self::default()
            };
            return;
        }
        let key = file.map(|f| (f, mission_map));
        if key != self.key {
            self.key = key;
            self.load = self.load.wrapping_add(1);
            self.build = None;
            self.built = None;
            self.gate = RebuildGate::default();
            self.dirty = true;
            if self.source.is_none() {
                self.source = Some(source());
            }
        }
    }

    /// One frame: at most [`UPDATE`] apart, in an explorable area only.
    /// `hidden_too`: track while the switch is off as well (the Vanquish
    /// overlay tracks from the map load; the switch only shows it).
    #[allow(clippy::too_many_arguments, reason = "the update's inputs, each named")]
    pub fn frame(
        &mut self,
        res: &mut Resources,
        prefs: &VanquishPrefs,
        hidden_too: bool,
        explorable: bool,
        view: Option<&TagView>,
        types: &BTreeMap<u32, AgentType>,
        (states, version): (&BTreeMap<u16, u32>, u64),
        now: Instant,
    ) {
        for t in self.freed.drain(..) {
            res.free(t);
        }
        if !(prefs.on || hidden_too) || !explorable {
            self.nav.update(&self.tracker, None, false);
            self.nav_goal = None;
            // GWToolbox forgets leaving the explorable area.
            if self.built.is_some() || !self.tracker.foes().is_empty() {
                self.load = self.load.wrapping_add(1);
                self.tracker = VanquishTracker::default();
                self.built = None;
                self.build = None;
            }
            self.static_draw = None;
            if let Some(old) = self.image.take() {
                res.free(old);
            }
            return;
        }
        if self.last.is_some_and(|t| now.duration_since(t) < UPDATE) {
            self.finish_build(res, prefs);
            return;
        }
        self.last = Some(now);
        let player = view.and_then(|v| v.viewpoint).map(|[x, y, _]| [x, y]);
        self.player = player;
        let dead = types
            .values()
            .find(|t| t.ty.status & status::OWN != 0)
            .is_some_and(|t| player_dead(&t.ty));
        let samples = view.map_or_default(|v| samples(v, types));
        self.tracker.update(self.load, player, dead, &samples);
        // Navigation needs the overlay shown (its menu item does).
        self.nav_goal = self.nav.update(&self.tracker, player, prefs.on);
        // The grid: built once a player stands on the map; again on a
        // closed-plane change or an unreachable trapezoid underfoot.
        let rebuild = match (&self.built, player) {
            (Some(b), Some([x, y])) => {
                let on = eden_pathing::find_trapezoid(&b.path, x, y, 0);
                version != self.built_version || self.gate.check(on, &b.reachable)
            }
            _ => false,
        };
        if (self.built.is_none() && self.build.is_none() || rebuild)
            && let (Some((file, _)), Some(source), Some(p)) =
                (self.key, self.source.as_ref(), player)
        {
            self.build = Some(ExploreGridBuild::load(
                Arc::clone(source),
                file,
                Some((p, 0)),
                states.clone(),
            ));
            self.built_version = version;
        }
        if let (Some(b), Some(p)) = (self.built.as_mut(), player) {
            self.explored.extend(b.grid.sweep(p));
        }
        self.finish_build(res, prefs);
    }

    /// Takes a finished build (keeping the explored cells of the grid it
    /// replaces) and remakes the image and the static layer when dirty.
    fn finish_build(&mut self, res: &mut Resources, prefs: &VanquishPrefs) {
        if let Some(mut new) = self.build.as_ref().and_then(ExploreGridBuild::poll) {
            self.build = None;
            if let Some(old) = &self.built {
                new.grid.keep_explored(&old.grid);
            }
            if let Some(p) = self.player {
                new.grid.sweep(p);
            }
            self.built = Some(new);
            self.dirty = true;
        }
        if !prefs.on {
            // Hidden: nothing to draw; made whole when shown again.
            self.dirty = true;
            self.explored.clear();
            return;
        }
        if self.made_with != Some(prefs.colours) {
            self.dirty = true;
        }
        let Some(b) = &self.built else {
            self.static_draw = None;
            self.explored.clear();
            return;
        };
        if self.dirty {
            self.dirty = false;
            self.explored.clear();
            if let Some(old) = self.image.take() {
                res.free(old);
            }
            let (size, rgba) = b.grid.image(prefs.colours.grid());
            self.image = Some(res.register_nearest(size, rgba.as_slice().into()));
            self.image_bytes = rgba;
        } else if !self.explored.is_empty() {
            // Only the newly explored texels go up (a full bake is 8.9 ms on
            // the largest grid, debug).
            let changed = std::mem::take(&mut self.explored);
            let rect = b
                .grid
                .update_image(&mut self.image_bytes, &changed, prefs.colours.grid());
            if let (Some(tex), Some(rect)) = (self.image, rect) {
                res.patch(tex, self.image_bytes.as_slice().into(), rect);
            }
        } else {
            return;
        }
        self.made_with = Some(prefs.colours);
        self.static_draw = Some(Arc::new(static_draw(&b.grid, &prefs.colours)));
    }

    /// "Navigate to closest enemy" (`true`) or "Stop navigating".
    pub fn navigate(&mut self, on: bool) {
        if on {
            self.nav.start();
        } else {
            self.nav.stop();
        }
        self.nav_goal = None;
    }

    /// The user placed or removed their own marker: navigation ends.
    pub fn user_marker_changed(&mut self) {
        self.nav.user_marker_changed();
        self.nav_goal = None;
    }

    /// The navigation's goal this frame, game units of the session map.
    pub const fn nav_goal(&self) -> Option<[f32; 2]> {
        self.nav_goal
    }

    /// The located foes (alive + stale) while the overlay is on: the
    /// Vanquish widget's Ctrl+click line (OURS: `None` while off).
    pub fn located(&self, prefs: &VanquishPrefs) -> Option<usize> {
        prefs.on.then(|| {
            let (alive, stale) = self.tracker.counts();
            alive.saturating_add(stale)
        })
    }

    /// The mission map's layer, while the overlay and its surface are on.
    pub fn mission_layer(
        &self,
        prefs: &VanquishPrefs,
        status: (u32, u32),
    ) -> Option<VanquishLayer<'_>> {
        self.layer(prefs.mission_map, prefs, status)
    }

    /// The compass's layer, while the overlay and its surface are on.
    pub fn compass_layer(&self, prefs: &VanquishPrefs) -> Option<VanquishLayer<'_>> {
        self.layer(prefs.compass, prefs, (0, 0))
    }

    /// The world map's layer, owned (the world host keeps it a frame).
    pub fn world_layer(&self, prefs: &VanquishPrefs) -> Option<WorldVanquish> {
        let l = self.layer(prefs.world_map, prefs, (0, 0))?;
        Some(WorldVanquish {
            static_draw: Arc::clone(l.static_draw),
            tracker: l.tracker.clone(),
            player: l.player,
            colours: l.colours,
        })
    }

    /// A surface's layer when `surface` and the overlay are on.
    fn layer(
        &self,
        surface: bool,
        prefs: &VanquishPrefs,
        status: (u32, u32),
    ) -> Option<VanquishLayer<'_>> {
        if !(prefs.on && surface) {
            return None;
        }
        Some(VanquishLayer {
            static_draw: self.static_draw.as_ref()?,
            image: self.image,
            tracker: &self.tracker,
            player: self.player,
            colours: prefs.colours,
            status,
            navigating: self.nav.active(),
        })
    }
}

#[cfg(test)]
mod tests {
    use std::collections::BTreeMap;
    use std::sync::Arc;
    use std::time::Instant;

    use eden_client::maps::pathing_overlay::draw::PathingDraw;

    use super::{VanquishHost, VanquishPrefs};

    /// Nothing is drawn outside an explorable area, and leaving one forgets
    /// the foes and the explored area (GWToolbox `Update` `:976-990`).
    /// Fails when the layer is kept in an outpost (the static draw not
    /// cleared).
    #[test]
    fn nothing_is_drawn_outside_an_explorable_area() {
        let mut res = eden_ui::game::test_support::resources();
        let prefs = VanquishPrefs {
            on: true,
            mission_map: true,
            ..VanquishPrefs::default()
        };
        let mut host = VanquishHost {
            static_draw: Some(Arc::new(PathingDraw::default())),
            ..VanquishHost::default()
        };
        assert!(
            host.mission_layer(&prefs, (0, 0)).is_some(),
            "explorable, built"
        );
        let types = BTreeMap::new();
        let states = BTreeMap::new();
        host.frame(
            &mut res,
            &prefs,
            true,
            false,
            None,
            &types,
            (&states, 0),
            Instant::now(),
        );
        assert!(
            host.mission_layer(&prefs, (0, 0)).is_none(),
            "an outpost draws nothing"
        );
        let off = VanquishPrefs { on: false, ..prefs };
        assert!(host.mission_layer(&off, (0, 0)).is_none(), "the switch off");
    }

    /// An observed match has no Vanquish overlay: the maps' frame tracks the
    /// player's own explorable area only. Fails when the observer flag is left
    /// out of `vanquish_here`.
    #[test]
    fn an_observed_match_draws_nothing() {
        use eden_ui::game::test_support::{resources, tree};

        let (mut tree, mut res) = (tree([1280, 800]), resources());
        let mut service = eden_client::ui_strings::StringService::unavailable();
        for observing in [false, true] {
            let mut hud = super::super::MapsHud {
                observing,
                ..Default::default()
            };
            hud.prefs.vanquish.on = true;
            hud.prefs.vanquish.mission_map = true;
            hud.vanquish.static_draw = Some(Arc::new(PathingDraw::default()));
            hud.frame(&mut tree, &mut res, &mut service, None, None);
            assert_eq!(hud.vanquish.last.is_none(), observing, "tracked");
            let layer = hud.vanquish.mission_layer(&hud.prefs.vanquish, (0, 0));
            assert!(layer.is_none() || !observing, "drawn while observing");
        }
    }

    /// **OURS**: the overlay tracks from the map load, the switch
    /// only shows it. Explored with the switch off, the cells and the foe
    /// count are there when it is turned on. Fails when the switch off forgets
    /// the record (a fresh one on every turn-on).
    #[test]
    fn tracking_runs_from_the_map_load_with_the_switch_off() {
        use std::collections::HashSet;
        use std::time::Duration;

        use eden_client::agent_text::filter::{CharType, LIVING_TYPE_WORD, Relation};
        use eden_client::maps::vanquish_overlay::grid::{BuiltGrid, ExploreGrid};
        use eden_client::maps::vanquish_overlay::{FoeSample, VanquishTracker};
        use eden_pathing::testing::{map, plane, rect};

        use eden_base::world_types::TagView;

        let path = Arc::new(map(vec![plane(&[rect(0.0, 20_000.0, 0.0, 20_000.0)], &[])]));
        let mut tracker = VanquishTracker::default();
        let ty = CharType {
            type_word: LIVING_TYPE_WORD,
            relation: Some(Relation::Enemy),
            status: 0,
            class_flags: 0,
            player: false,
            state_word: 0,
        };
        let foe = FoeSample {
            id: 1,
            pos: [1000.0, 9000.0],
            facing: 0.0,
            ty,
        };
        tracker.update(0, Some([1000.0, 1000.0]), false, &[foe]);
        let mut host = VanquishHost {
            key: Some((5, 1)),
            built: Some(BuiltGrid {
                grid: ExploreGrid::build(&path, &HashSet::new()),
                reachable: HashSet::new(),
                path: Arc::clone(&path),
                gates: Vec::new(),
                tags: BTreeMap::new(),
            }),
            tracker,
            ..VanquishHost::default()
        };
        let view = TagView {
            camera: eden_client::pick::PickCamera {
                eye: [0.0, 0.0, -100.0],
                target: [0.0, 100.0, -100.0],
                up: [0.0, 0.0, -1.0],
                fov_y_radians: 1.0,
                aspect: 1.0,
                far: 48_000.0,
            },
            viewpoint: Some([1000.0, 1000.0, 0.0]),
            viewpoint_plane: 0,
            own: None,
            agents: Vec::new(),
            table: Vec::new(),
        };
        let mut res = eden_ui::game::test_support::resources();
        let (types, states) = (BTreeMap::new(), BTreeMap::new());
        let off = VanquishPrefs {
            on: false,
            mission_map: true,
            ..VanquishPrefs::default()
        };
        let on = VanquishPrefs { on: true, ..off };
        let now = Instant::now();
        let mut step = |host: &mut VanquishHost, prefs: &VanquishPrefs, at: Instant| {
            host.set_map(Some(5), 1, true, &|| unreachable!("the same map"));
            host.frame(
                &mut res,
                prefs,
                true,
                true,
                Some(&view),
                &types,
                (&states, 0),
                at,
            );
        };
        step(&mut host, &off, now);
        let explored =
            |h: &VanquishHost, gx, gy| h.built.as_ref().is_some_and(|b| b.grid.explored(gx, gy));
        assert!(explored(&host, 12, 12), "explored with the switch off");
        assert!(!explored(&host, 200, 200), "out of range");
        assert!(host.mission_layer(&off, (0, 0)).is_none(), "nothing shown");
        step(&mut host, &on, now + Duration::from_millis(50));
        assert!(explored(&host, 12, 12), "kept when turned on");
        let (alive, stale) = host.tracker.counts();
        assert_eq!(alive + stale, 1, "the foe kept");
        assert!(host.mission_layer(&on, (0, 0)).is_some(), "shown");
    }

    /// Navigation never writes the saved marker's prefs: its goal
    /// stands in for the marker this frame only; the user's own marker
    /// ends it and is the only thing written. Fails when navigation places the
    /// persisted marker (GWToolbox's way), or survives the user's marker.
    #[test]
    fn navigation_never_writes_the_saved_marker() {
        use eden_client::options::{MARKER_PREFS, PrefId};
        let mut hud = super::super::MapsHud {
            mission: Some(10),
            ..Default::default()
        };
        hud.mission_map.vanquish_nav.push(true);
        hud.vanquish.nav_goal = Some([1000.0, 0.0]);
        // The pick starts it (and clears the goal until the next update).
        assert_eq!(hud.vanquish_nav_goal(), None);
        assert!(hud.vanquish.nav.active());
        hud.vanquish.nav_goal = Some([1000.0, 0.0]);
        assert_eq!(hud.vanquish_nav_goal(), Some(([1000.0, 0.0], 10)));
        assert!(hud.prefs.quest_path.enabled, "the path draws, the mod off");
        assert_eq!(hud.take_pref_writes(), Vec::new(), "nothing persisted");
        hud.world
            .marker_actions
            .push(super::super::world::menu::MarkerAction::Remove);
        hud.marker_actions();
        assert!(!hud.vanquish.nav.active(), "the user's marker ends it");
        let writes = hud.take_pref_writes();
        assert!(
            writes
                .iter()
                .all(|(p, _)| MARKER_PREFS.iter().any(|m| PrefId::Eden(*m) == *p))
        );
        assert_eq!(hud.vanquish_nav_goal(), None);
    }

    /// The compass's foe markers keep their size: the live layer's fill
    /// stays within two outline radii (`marker_size + 1` px on a `side`-px
    /// canvas) of the foe. Fails when the outline's one-pixel margin is added
    /// in frame units on the normalised canvas (a black teardrop over the whole
    /// disc).
    #[test]
    fn compass_markers_stay_round_their_foe() {
        use eden_client::maps::compass::GamePos;
        use eden_client::maps::compass::pathing::canvas_projection;
        use eden_client::maps::vanquish_overlay::draw::VanquishColours;
        use eden_client::maps::vanquish_overlay::{FoeSample, VanquishTracker};
        let foe_at = [1000.0, 0.0];
        let mut tracker = VanquishTracker::default();
        let ty = eden_client::agent_text::filter::CharType {
            type_word: eden_client::agent_text::filter::LIVING_TYPE_WORD,
            relation: Some(eden_client::agent_text::filter::Relation::Enemy),
            status: 0,
            class_flags: 0,
            player: false,
            state_word: 0,
        };
        let foe = FoeSample {
            id: 1,
            pos: foe_at,
            facing: 0.3,
            ty,
        };
        tracker.update(1, Some([0.0, 0.0]), false, &[foe]);
        let static_draw = Arc::new(PathingDraw::default());
        let colours = VanquishColours::default();
        let layer = super::VanquishLayer {
            static_draw: &static_draw,
            image: None,
            tracker: &tracker,
            player: Some([0.0, 0.0]),
            colours,
            status: (0, 0),
            navigating: false,
        };
        let origin = GamePos { x: 0.0, y: 0.0 };
        let basis = eden_client::maps::compass::CompassBasis::LOCKED;
        let side = 244.5;
        let (_, _, live) = super::on_compass(&layer, origin, basis, side);
        assert!(!live.fill.is_empty(), "the foe is drawn");
        let c = canvas_projection(origin, basis)(foe_at);
        let reach = 2.0 * (colours.marker_size + 1.0) / side;
        for p in &live.fill {
            let d = (p[0] - c[0]).hypot(p[1] - c[1]);
            assert!(d <= reach, "{p:?} is {d} from the foe, past {reach}");
        }
    }
}
