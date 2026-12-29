//! The pregame window's loading screen (`eden_ui::game::screens::loading`):
//! built on the session flow's
//! [`GameJoin`] — the client's `kMapChange` — fed a progress reading, and
//! closed.
//!
//! - **The progress** is "Connecting" from the join, then Eden's own
//!   map-load reading ([`LoadingProgress::map_load`]): the
//!   shell feeds its worker's fraction ([`LoadingHost::progress`]).
//! - **While the map's files are still on their way** (a Live session with no
//!   archive fetching on demand), the bar is the download track instead
//!   ([`LoadingProgress::download`], from
//!   `eden_client::setup::download::reader_wait`); once nothing waits, the
//!   map-load reading again.
//! - **The close and its 1.5 s fade** happen over the world: when the viewer
//!   takes the window, the shell builds the same screen in the world's game
//!   layer (`crate::world_ui`) and closes it at once, so it fades out over
//!   the first world frames as the client's does.
//!   **Divergence:** the client closes on the agent reporting init, or a
//!   cinematic start; Eden closes when its map is on screen.
//!
//! The loading frame sits on the window's root at [`LAYER`], over the
//! pregame screen or the world's layer (the client destroys the `Game`
//! frame's children instead).
//!
//! Eden-original.

use std::time::Instant;

use eden_client::loading_art::loading_screen_file;
use eden_client::session::flow::GameJoin;
use eden_client::ui_forms::UiForms;
use eden_client::ui_missions::MissionNames;
use eden_ui::game::screens::loading::{
    LoadingClose, LoadingPhase, LoadingProgress, LoadingScreen, LoadingSpec, ServerAddress,
};
use eden_ui::game::{Resources, Tree};

/// The loading frame's layer on the window's root: over the pregame screen.
pub const LAYER: i32 = 1;

/// What the flow said since the last frame.
#[derive(Clone, Copy, Debug, PartialEq)]
enum Cue {
    /// `StoC 405`: the map is Eden's to load now.
    MapLoad,
    /// The map load's fraction, `0..=1`.
    Progress(f32),
    /// The world is on screen: the close, then the fade.
    Close,
    /// Back to the login screen: the screen goes at once.
    Abandoned,
}

/// The loading screen's life on a game layer (the pregame screens', then the
/// world's).
#[derive(Debug)]
pub struct LoadingHost {
    screen: Option<LoadingScreen>,
    cues: Vec<Cue>,
    clock: Instant,
    /// The map load's last fraction (after `StoC 405`).
    fraction: Option<f32>,
    /// The screen's download track: the readers' answered count, the wire
    /// bytes and the time when the first wait was seen.
    track: Option<(u64, u64, u64)>,
    /// The bar shows the download track.
    downloading: bool,
    /// Pref flag `0x71` (the mobile interface): every screen built is
    /// `LoadingMobile`'s ([`LoadingSpec::mobile`]).
    pub mobile: bool,
}

impl Default for LoadingHost {
    fn default() -> Self {
        Self {
            screen: None,
            cues: Vec::new(),
            clock: Instant::now(),
            fraction: None,
            track: None,
            downloading: false,
            mobile: false,
        }
    }
}

/// The spec a join gives: the destination's screen (by its region), its
/// name and the server's address.
pub fn spec_for(join: GameJoin, missions: &MissionNames) -> LoadingSpec {
    let mission = u16::try_from(join.map_id).ok();
    LoadingSpec {
        mission: mission.unwrap_or(0),
        image_file: loading_screen_file(mission.and_then(|m| missions.region(m))),
        name_id: mission.and_then(|m| missions.name_id(m)),
        server_address: join.server.map(ServerAddress::new),
        mobile: false,
    }
}

impl LoadingHost {
    fn now_ms(&self) -> u64 {
        u64::try_from(self.clock.elapsed().as_millis()).unwrap_or(u64::MAX)
    }

    /// Whether a screen is up (showing or fading): the window keeps drawing.
    pub const fn is_up(&self) -> bool {
        self.screen.is_some()
    }

    /// The screen's phase; `None` with no screen.
    pub fn phase(&self) -> Option<LoadingPhase> {
        self.screen.as_ref().map(LoadingScreen::phase)
    }

    /// The join: a new screen showing `first`, replacing any old one at once.
    /// The flow starts at [`LoadingProgress::CONNECTING`]; a shot's still
    /// passes the reading it pictures.
    pub fn begin(
        &mut self,
        tree: &mut Tree,
        res: &mut Resources,
        forms: Option<&UiForms>,
        spec: &LoadingSpec,
        first: LoadingProgress,
    ) {
        self.drop_screen(tree);
        self.cues.clear();
        self.fraction = None;
        self.track = None;
        self.downloading = false;
        let root = tree.root();
        let spec = LoadingSpec {
            mobile: self.mobile,
            ..*spec
        };
        let mut screen = LoadingScreen::build(tree, res, root, forms, &spec);
        tree.set_layer(screen.frame, LAYER);
        // Not UI: Ctrl+Shift+H keeps the screen's own art, not its children.
        tree.set_ui(screen.frame, false);
        let now = self.now_ms();
        screen.update(tree, res, first, now);
        self.screen = Some(screen);
    }

    /// `StoC 405` arrived.
    pub fn map_load(&mut self) {
        self.cues.push(Cue::MapLoad);
    }

    /// The map load's reading, `0..=1` (the shell's worker).
    pub fn progress(&mut self, fraction: f32) {
        self.cues.push(Cue::Progress(fraction));
    }

    /// The world is on screen: the screen closes and fades (module docs).
    pub fn close(&mut self) {
        self.cues.push(Cue::Close);
    }

    /// The flow went back to the login screen.
    pub fn abandon(&mut self) {
        self.cues.push(Cue::Abandoned);
    }

    /// One window frame: the cues since the last one, then the fade.
    pub fn frame(&mut self, tree: &mut Tree, res: &mut Resources) {
        let now = self.now_ms();
        let wait = eden_client::setup::download::reader_wait();
        self.frame_at(tree, res, now, wait);
        self.warn(tree, res, eden_base::card_memory::CARD.is_short());
    }

    /// The card's memory is `short`: the screen up says so. Not before the
    /// map's load, which asks: an older answer may be past.
    fn warn(&mut self, tree: &mut Tree, res: &mut Resources, short: bool) {
        if short
            && self.fraction.is_some_and(|f| f > 0.0)
            && let Some(screen) = self.screen.as_mut()
        {
            screen.warn(tree, res, eden_base::card_memory::WARNING);
        }
    }

    /// [`Self::frame`] at `now` milliseconds on the host's clock, with the
    /// on-demand readers' `wait`.
    fn frame_at(
        &mut self,
        tree: &mut Tree,
        res: &mut Resources,
        now: u64,
        wait: Option<eden_client::setup::download::ReaderWait>,
    ) {
        let waiting = wait.filter(|w| w.waiting > 0);
        for cue in std::mem::take(&mut self.cues) {
            match cue {
                Cue::Abandoned => self.drop_screen(tree),
                Cue::MapLoad | Cue::Progress(_) => {
                    let fraction = if let Cue::Progress(f) = cue { f } else { 0.0 };
                    self.fraction = Some(fraction);
                    if waiting.is_none()
                        && self.update(tree, res, LoadingProgress::map_load(fraction), now)
                    {
                        self.downloading = false;
                    }
                }
                Cue::Close => {
                    if let Some(screen) = self.screen.as_mut() {
                        screen.close(LoadingClose::AgentInit, now);
                    }
                }
            }
        }
        if let Some(w) = waiting {
            let (fetched, wire, since) = *self.track.get_or_insert((w.fetched, w.wire_bytes, now));
            let done = u32::try_from(w.fetched.saturating_sub(fetched)).unwrap_or(u32::MAX);
            let bytes = w.wire_bytes.saturating_sub(wire);
            let rate = bytes
                .saturating_mul(1000)
                .checked_div(now.saturating_sub(since))
                .unwrap_or(0);
            let reading = LoadingProgress::download(
                done,
                w.waiting,
                u32::try_from(bytes).unwrap_or(u32::MAX),
                u32::try_from(rate).unwrap_or(u32::MAX),
            );
            self.update(tree, res, reading, now);
            self.downloading = true;
        } else if self.downloading
            && let Some(fraction) = self.fraction
        {
            // Back to the map load; retried each frame past the 100 ms gate.
            self.downloading = !self.update(tree, res, LoadingProgress::map_load(fraction), now);
        }
        if let Some(screen) = self.screen.as_mut()
            && screen.advance(tree, now) == LoadingPhase::Gone
        {
            self.screen = None;
        }
    }

    /// One progress reading for the screen up, if any; whether it showed.
    fn update(
        &mut self,
        tree: &mut Tree,
        res: &mut Resources,
        reading: LoadingProgress,
        now: u64,
    ) -> bool {
        self.screen
            .as_mut()
            .is_some_and(|screen| screen.update(tree, res, reading, now))
    }

    /// The scale or the window changed: the form and the resize rule again.
    pub fn resize(&mut self, tree: &mut Tree, res: &mut Resources, forms: Option<&UiForms>) {
        if let Some(screen) = self.screen.as_mut() {
            screen.resize(tree, res, forms);
        }
    }

    fn drop_screen(&mut self, tree: &mut Tree) {
        if let Some(screen) = self.screen.take()
            && screen.phase() != LoadingPhase::Gone
        {
            tree.remove(screen.frame);
        }
    }
}

#[cfg(test)]
mod tests {
    use eden_client::session::flow::GameJoin;
    use eden_client::ui_missions::MissionNames;
    use eden_ui::game::screens::loading::{LoadingPhase, LoadingScreen, ServerAddress, code};
    use eden_ui::game::{FaceHeights, Resources, ScaleInputs, Tree, UiScale, UiScaleLevel};

    use super::{LoadingHost, spec_for};

    const CONNECTING: eden_ui::game::screens::loading::LoadingProgress =
        eden_ui::game::screens::loading::LoadingProgress::CONNECTING;

    fn res() -> Resources {
        Resources::synthetic(FaceHeights {
            per_step: vec![12, 14, 16, 22, 26],
            base: 12,
        })
    }

    fn tree(res: &Resources) -> Tree {
        Tree::new(UiScale::new(
            ScaleInputs::desktop(UiScaleLevel::Normal),
            &res.heights(0),
            [1280, 800],
        ))
    }

    /// A TEST-NET-1 address: a pin, never a host.
    const JOIN: GameJoin = GameJoin {
        map_id: 449,
        mission_map: None,
        server: Some([192, 0, 2, 1]),
        territory: None,
        prebuilt: false,
    };

    #[test]
    fn with_no_table_the_join_shows_the_default_screen_and_the_address() {
        let spec = spec_for(JOIN, &MissionNames::empty());
        assert_eq!(spec.mission, 449);
        assert_eq!(spec.image_file, 134_761, "no region: entry 0");
        assert_eq!(spec.name_id, None);
        assert_eq!(
            spec.server_address,
            Some(ServerAddress::new([192, 0, 2, 1]))
        );
        let far = spec_for(
            GameJoin {
                map_id: 70_000,
                mission_map: None,
                server: None,
                territory: None,
                prebuilt: false,
            },
            &MissionNames::empty(),
        );
        assert_eq!((far.mission, far.image_file), (0, 134_761), "past u16");
    }

    /// Well past the join's own reading (the screen's 100 ms update gate).
    const SETTLED_MS: u64 = 10_000;

    /// The shell's map-load reading moves the bar; the close
    /// fades the screen out over `FADE_MS`, and then it is gone.
    #[test]
    fn the_load_moves_the_bar_and_the_close_fades_the_screen_out() {
        use eden_ui::game::screens::loading::{FADE_MS, ProgressBar};
        let mut res = res();
        let mut tree = tree(&res);
        let mut host = LoadingHost::default();
        let spec = spec_for(JOIN, &MissionNames::empty());
        host.begin(&mut tree, &mut res, None, &spec, CONNECTING);
        let frame = host.screen.as_ref().map(|s| s.frame).expect("built");
        let bar = tree.child(frame, code::BAR).expect("the bar");
        let percent = |tree: &mut Tree| tree.control_mut::<ProgressBar>(bar).map(|b| b.percent());

        host.progress(0.5);
        host.frame_at(&mut tree, &mut res, SETTLED_MS, None);
        assert_eq!(percent(&mut tree), Some(50));

        host.close();
        host.frame_at(&mut tree, &mut res, SETTLED_MS, None);
        let half = SETTLED_MS + (u64::from(FADE_MS) >> 1);
        host.frame_at(&mut tree, &mut res, half, None);
        let opacity = host.screen.as_ref().map(LoadingScreen::opacity);
        assert!(
            opacity.is_some_and(|o| (o - 0.5).abs() < 0.01),
            "{opacity:?}"
        );
        host.frame_at(&mut tree, &mut res, SETTLED_MS + u64::from(FADE_MS), None);
        assert!(!host.is_up(), "gone after the fade");
        assert!(tree.rect(frame).is_none(), "its frames removed");
    }

    /// While a reader waits on the file service the bar is the download track
    /// (files answered against those waiting, "Downloading" with the bytes
    /// since the track began); a map-load fraction arriving meanwhile does not
    /// take the bar; once nothing waits, the bar is the map-load fraction
    /// again. Fails if the wait is ignored (map-load readings only).
    #[test]
    fn a_map_still_downloading_shows_the_download_track_then_the_load() {
        use eden_client::setup::download::ReaderWait;
        use eden_ui::game::screens::loading::{
            DownloadState, LoadingProgress, LoadingText, ProgressBar, status_key,
        };
        let mut res = res();
        let mut tree = tree(&res);
        let mut host = LoadingHost::default();
        let spec = spec_for(JOIN, &MissionNames::empty());
        host.begin(&mut tree, &mut res, None, &spec, CONNECTING);
        let frame = host.screen.as_ref().map(|s| s.frame).expect("built");
        let bar = tree.child(frame, code::BAR).expect("the bar");
        let status = tree.child(frame, code::STATUS).expect("the status");
        let read = |tree: &mut Tree| {
            let percent = tree.control_mut::<ProgressBar>(bar).map(|b| b.percent());
            let key = tree
                .control_mut::<LoadingText>(status)
                .and_then(|t| t.string_key());
            (percent, key)
        };
        let wait = |waiting, fetched, wire_bytes| {
            Some(ReaderWait {
                waiting,
                fetched,
                wire_bytes,
            })
        };
        host.map_load();
        let mut now = SETTLED_MS;
        // The map file itself is missing: one reader waits, none answered.
        host.frame_at(&mut tree, &mut res, now, wait(1, 40, 5_000));
        let downloading = |done, waiting, bytes, rate| {
            status_key(LoadingProgress::download(done, waiting, bytes, rate))
        };
        assert_eq!(read(&mut tree), (Some(0), Some(downloading(0, 1, 0, 0))));
        // Three files answered, one waiting; a map-load fraction meanwhile.
        now += 1_000;
        host.progress(0.3);
        host.frame_at(&mut tree, &mut res, now, wait(1, 43, 5_000 + 2_048_000));
        assert_eq!(
            read(&mut tree),
            (Some(75), Some(downloading(3, 1, 2_048_000, 2_048_000)))
        );
        assert_eq!(
            LoadingProgress::download(3, 1, 2_048_000, 2_048_000).state,
            DownloadState::Downloading
        );
        // Everything present: the map load's fraction again.
        now += 1_000;
        host.progress(0.6);
        host.frame_at(&mut tree, &mut res, now, wait(0, 44, 5_000 + 2_100_000));
        assert_eq!(
            read(&mut tree),
            (Some(60), Some(status_key(LoadingProgress::map_load(0.6))))
        );
    }

    /// A card short of memory is said on the screen once its map loads.
    ///
    /// Fails if the fraction is not asked: the warning shows before the load.
    #[test]
    fn a_short_card_is_said_while_the_map_loads() {
        let mut res = res();
        let mut tree = tree(&res);
        let mut host = LoadingHost::default();
        let spec = spec_for(JOIN, &MissionNames::empty());
        host.begin(&mut tree, &mut res, None, &spec, CONNECTING);
        let frame = host.screen.as_ref().map(|s| s.frame).expect("built");
        host.warn(&mut tree, &mut res, true);
        assert!(tree.child(frame, code::WARNING).is_none(), "not asked yet");
        host.progress(0.1);
        host.frame_at(&mut tree, &mut res, SETTLED_MS, None);
        host.warn(&mut tree, &mut res, false);
        assert!(tree.child(frame, code::WARNING).is_none(), "there is room");
        host.warn(&mut tree, &mut res, true);
        assert!(tree.child(frame, code::WARNING).is_some());
    }

    /// Join → screen up; the map's load reading; a failure removes it at once.
    #[test]
    fn the_flow_s_cues_run_the_screen_s_life() {
        let mut res = res();
        let mut tree = tree(&res);
        let mut host = LoadingHost::default();
        let spec = spec_for(JOIN, &MissionNames::empty());
        host.begin(&mut tree, &mut res, None, &spec, CONNECTING);
        assert!(host.is_up());
        let frame = host.screen.as_ref().map(|s| s.frame).expect("built");
        assert!(tree.child(frame, code::SERVER_IP).is_some());
        host.map_load();
        host.frame(&mut tree, &mut res);
        assert_eq!(
            host.screen.as_ref().map(LoadingScreen::phase),
            Some(LoadingPhase::Showing)
        );
        host.begin(&mut tree, &mut res, None, &spec, CONNECTING);
        assert!(tree.rect(frame).is_none(), "the old screen went at once");
        let frame = host.screen.as_ref().map(|s| s.frame).expect("built");
        host.abandon();
        host.frame(&mut tree, &mut res);
        assert!(!host.is_up());
        assert!(tree.rect(frame).is_none());
    }
}
