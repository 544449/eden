//! The composition root's sound: one `eden_audio::SoundEngine` per process,
//! shared by whichever surface is hosted (the pregame screens, the game demo,
//! the world), so music and voices survive a host switch.
//!
//! - **The engine** reads `.dat` files through `eden_client::sound_files`
//!   over `EDEN_GAME_DAT`, and plays through `eden_audio::open_output()`
//!   (`EDEN_AUDIO=0` → the null device). No archive → no engine, and every
//!   call here is a no-op.
//! - **UI sounds** (`GameFrame::sounds`, `eden_ui::game::UiSound`) are played as
//!   the client plays a local player's UI effect: id `id`, flags
//!   `0x2042`. Each id is a sound script the engine runs.
//! - **The pregame scene**: when the screens
//!   are hosted, sound 96693 with flags `0x41` (ambience) at once and
//!   sound 134812 with flags `0x43` (the music director) once the file is present.
//!   Started again when the screens come back from the world, as the client
//!   rebuilds its scene frame.
//! - **A map**: on a map change
//!   a 500 ms stop, then chunk 18's ambience and music selectors follow the
//!   camera target every frame (`eden_audio::map_sound`). The listener is at
//!   the camera.
//! - **The Options Sound tab** (`eden_client::options`):
//!   master, the five buses, "play in the background"
//!   (`SoundGlobalFocus`) and `SoundQuality`, read from Eden's prefs file and
//!   re-read whenever the file changes (the Options window saves on every
//!   change). The window's focus drives the sound foreground state.
//!
//! Eden-original glue.

use crate::agent_view::effects::SoundFollow;
use std::cell::RefCell;
use std::path::{Path, PathBuf};
use std::rc::Rc;
use std::sync::Arc;
use std::task::Poll;
use std::time::{Duration, Instant, SystemTime};

pub(crate) use crate::world_types::MEMORY_FILE_BASE;
use eden_audio::map_sound::{MapSound, MapSoundData, Region};
use eden_audio::music_director::MusicDirector;
use eden_audio::{SoundEngine, SoundFiles, SoundType, flags};
use eden_client::options::{EdenPref, OptionsPrefs, PrefId, flag, value, wire};
use eden_ui::game::UiSound;

impl crate::world_ui::audio_settings::PreviewAudio for Audio {
    fn preview(&mut self, file_id: u32) -> Option<eden_audio::SoundHandle> {
        self.preview(file_id)
    }

    fn stop_preview(&mut self, handle: eden_audio::SoundHandle) {
        self.stop_preview(handle);
    }

    fn preview_playing(&self, handle: eden_audio::SoundHandle) -> bool {
        self.preview_playing(handle)
    }

    fn read_file(&mut self, file_id: u32) -> Poll<Option<Arc<[u8]>>> {
        self.read_file(file_id)
    }

    fn sound_block(&mut self) -> Option<&mut eden_audio::block::SoundBlock> {
        self.sound_block()
    }
}

/// The engine, shared between hosts on the window thread.
pub(crate) type SharedAudio = Rc<RefCell<Audio>>;

/// How often the prefs file's modification time is looked at.
const PREFS_POLL: Duration = Duration::from_millis(250);

/// The pregame scene's ambience script and flags at create (`0x41`: type 1, no
/// handle; its script moves it to `ambloop`/`ambone`).
const SCENE_AMBIENCE: (u32, u32) = (96_693, 0x41);
/// The pregame scene's music director and flags on its timer (`0x43`: type 3, no
/// handle).
const SCENE_MUSIC: (u32, u32) = (134_812, 0x43);
/// The map-load sound stop's fade, ms.
const MAP_LOAD_STOP_MS: u32 = 500;

/// Files held in memory (the GWToolbox voice's MP3s),
/// under ids from [`MEMORY_FILE_BASE`] up, which no archive file uses.
type MemoryFiles = Arc<std::sync::Mutex<std::collections::BTreeMap<u32, Arc<[u8]>>>>;

/// `eden_client::sound_files` as the engine's byte source, beside the
/// in-memory files.
struct DatFiles(eden_client::sound_files::SoundFiles, MemoryFiles);

impl SoundFiles for DatFiles {
    fn read(&mut self, file_id: u32) -> Poll<Option<Arc<[u8]>>> {
        if file_id >= MEMORY_FILE_BASE {
            return Poll::Ready(self.1.lock().ok().and_then(|m| m.get(&file_id).cloned()));
        }
        self.0.poll(file_id)
    }
}

/// What the pregame scene has started.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
enum Scene {
    /// Not hosted, or the ambience waits for its file.
    Off,
    /// The ambience is playing; the music director waits for its file.
    Ambience,
    /// Both started.
    Both,
}

/// (OURS) The fade a `/weather clear` stops the weather's sounds over, ms.
const WEATHER_STOP_MS: u32 = 250;

/// The engine and the prefs it follows.
pub(crate) struct Audio {
    engine: Option<SoundEngine>,
    store: Option<PathBuf>,
    /// The client's LOCAL INI pairs, under Eden's file.
    local: Vec<(&'static str, String)>,
    prefs_seen: Option<SystemTime>,
    prefs_checked: Option<Instant>,
    foreground: Option<bool>,
    scene: Scene,
    /// The map on screen and its selectors (`None` while the map's file is on
    /// its way).
    map: Option<(u32, Option<MapSound>)>,
    /// The session instance the map-load ids were last set for.
    instance: Option<eden_client::instance::Instance>,
    /// Events, cues and battle music.
    director: MusicDirector,
    /// The running cinematic's sounds.
    cinematic_sounds: Vec<eden_audio::SoundHandle>,
    /// The weather's claps and condition sounds still playing
    /// ([`Self::stop_weather`]).
    weather_plays: Vec<eden_audio::SoundHandle>,
    /// `caption` sound triggers since the last
    /// [`Self::take_caption_triggers`] (`eden_client::cinematic::CAPTION_TRIGGER`).
    caption_triggers: usize,
    /// The speakers' lip-synced voices.
    lip_voices: Vec<LipVoice>,
    /// The agents' movable sounds still playing, the
    /// model instance each follows and whether it loops ([`Self::follow_agents`]).
    followers: Vec<(SoundFollow, eden_audio::SoundHandle, bool)>,
    /// The map props' looping sounds playing and the prop each is of
    /// ([`Self::stop_props`]).
    prop_loops: Vec<(usize, eden_audio::SoundHandle)>,
    /// Their deformer orders since [`Self::take_lip_sync`].
    lip_casts: Vec<eden_client::casting::CastView>,
    /// The in-memory files the engine reads.
    memory: MemoryFiles,
    /// The next in-memory file id past [`MEMORY_FILE_BASE`].
    next_memory: u32,
    /// The GWToolbox voice's lines playing, one per speaker
    /// (`playing_audio_map`).
    tts_voices: Vec<TtsVoice>,
    /// The last sweep of [`Self::tts_voices`] (`Update`'s once a second).
    tts_swept: Option<Instant>,
    /// Played lines' in-memory ids the engine may still hold (a buffer a
    /// voice plays from, or a decode not yet filed): forgotten again each
    /// sweep until the engine holds nothing for them.
    tts_retired: Vec<u32>,
    /// The Sound page's "Environmental effects" (`flag::SOUND_SOFTWARE_3D`,
    /// on): the client's EAX switch, the reverb, room sends and occlusion.
    environmental_effects: bool,
    /// The game data, for the NPC voice's death-sound read
    /// ([`Self::dat_file`]); `None` without it.
    files: Option<eden_client::sound_files::SoundFiles>,
}

/// One speaker's GWToolbox voice line (`PendingNPCAudio` once playing).
#[derive(Debug)]
struct TtsVoice {
    agent: u32,
    /// The line's cache key (GWToolbox's `path`).
    key: String,
    handle: Option<eden_audio::SoundHandle>,
    started: Instant,
    /// `EstimateAudioDuration`: the MP3's bytes over 16000, whole seconds,
    /// at least 500 ms.
    duration: std::time::Duration,
}

impl TtsVoice {
    /// Whether it still plays: within its estimated duration.
    fn playing(&self, now: Instant) -> bool {
        now.saturating_duration_since(self.started) < self.duration
    }
}

/// `EstimateAudioDuration(bytes)` (514–524): `(size / 16000.0f)` cut to
/// whole seconds, at least 500 ms.
fn tts_duration(bytes: usize) -> std::time::Duration {
    let secs = u64::try_from(bytes.checked_div(16_000).unwrap_or(0)).unwrap_or(u64::MAX);
    std::time::Duration::from_secs(secs).max(std::time::Duration::from_millis(500))
}

/// `Update` (1466–1483): a line is stopped once past the longer of its
/// estimated duration and this.
const TTS_LONGEST: std::time::Duration = std::time::Duration::from_secs(10);

/// One speaker's voice and its lip-sync reader
/// (`eden_audio::lip_sync`).
#[derive(Debug)]
struct LipVoice {
    agent: u32,
    handle: eden_audio::SoundHandle,
    reader: eden_audio::lip_sync::LipSyncReader,
    /// The last sound frame.
    last: Instant,
    /// The track while a worker still analyses it
    /// ([`lip_sync_worker`]); the mouth holds until it comes, then reads
    /// from where the voice is.
    pending: Option<std::sync::mpsc::Receiver<Vec<f32>>>,
    /// The voice's file while it is on its way: neither the voice nor the
    /// analysis has started.
    unread: Option<u32>,
    /// When the voice started, for a late track's read position.
    started: Instant,
}

/// The lip-sync filter's analysis of a `.dat` voice's `bytes` (its
/// decoded PCM, `eden_audio::lip_sync`); `None` for a script or a file that
/// does not decode (Assumed: no filter then; the mouth holds the deformer's
/// start).
fn lip_sync_track(bytes: &[u8]) -> Option<Vec<f32>> {
    if eden_audio::engine::is_script(bytes) {
        return None;
    }
    let pcm = eden_audio::decode::decode_full(bytes).ok()?;
    let samples: Vec<i16> = pcm
        .samples
        .iter()
        .map(|&s| eden_audio::lip_sync::to_i16(s))
        .collect();
    Some(eden_audio::lip_sync::lip_sync_track(
        &samples,
        pcm.format.samples_per_sec,
    ))
}

/// [`lip_sync_track`] of voice `file` on a worker
/// thread, as the client's filter runs while decoding; the file read stays here
/// (the engine's cache). `Pending` while the file is on its way; `None` when it
/// will not read or no thread starts.
fn lip_sync_worker(
    engine: &mut SoundEngine,
    file: u32,
) -> Poll<Option<std::sync::mpsc::Receiver<Vec<f32>>>> {
    engine.read_file(file).map(|bytes| {
        let bytes = bytes?;
        let (send, receive) = std::sync::mpsc::channel();
        std::thread::Builder::new()
            .name("lip-sync".into())
            .spawn(move || {
                let _ = send.send(lip_sync_track(&bytes).unwrap_or_default());
            })
            .ok()?;
        Some(receive)
    })
}

impl std::fmt::Debug for Audio {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("Audio")
            .field("engine", &self.engine)
            .field("scene", &self.scene)
            .field("map", &self.map.as_ref().map(|(id, _)| *id))
            .finish_non_exhaustive()
    }
}

impl Audio {
    /// The process's engine over `EDEN_GAME_DAT`; silent (no engine) without
    /// one or when the archive will not open.
    pub(crate) fn open_shared() -> SharedAudio {
        Rc::new(RefCell::new(Self::open()))
    }

    fn open() -> Self {
        let dat = crate::launcher::profile::game_dat();
        let memory = MemoryFiles::default();
        // The container first, the archive behind it.
        let source = eden_client::setup::profile::game_source(None, dat.as_deref());
        let engine = match &source {
            Ok(source) => Some(SoundEngine::new(
                eden_audio::open_output(),
                Box::new(DatFiles(
                    eden_client::sound_files::SoundFiles::open_source(Arc::clone(source)),
                    Arc::clone(&memory),
                )),
            )),
            Err(e) => {
                tracing::warn!(error = %e, "audio: no game data opens; sound is off");
                None
            }
        };
        // One startup line: whether there is an engine, and why not.
        match (&engine, dat.is_some()) {
            (Some(engine), _) => crate::report(&format_args!(
                "audio: sound engine on, output {} ({}=0 silences it)",
                engine.device_name(),
                eden_audio::AUDIO_ENV
            )),
            (None, true) => {
                crate::report(&format_args!("audio: the archive will not open; no sound"));
            }
            (None, false) => {
                crate::report(&format_args!("audio: no {}; no sound", crate::GAME_DAT_ENV));
            }
        }
        let local = dat
            .as_ref()
            .and_then(|dat| wire::read_local(Path::new(dat)).ok())
            .unwrap_or_default();
        let mut director = MusicDirector::default();
        if engine.is_some() {
            director.set_cues(eden_client::music_cues::MUSIC_CUES.to_vec());
        }
        let mut audio = Self::hosting(engine, local, director, memory);
        audio.files = source
            .ok()
            .map(eden_client::sound_files::SoundFiles::open_source);
        audio.store = crate::chat_feed::prefs::store();
        audio.apply_prefs();
        audio
    }

    /// A test's host over `engine` (no prefs file).
    #[cfg(test)]
    pub(crate) fn over(engine: SoundEngine) -> SharedAudio {
        let (director, memory) = (MusicDirector::default(), MemoryFiles::default());
        let audio = Self::hosting(Some(engine), Vec::new(), director, memory);
        Rc::new(RefCell::new(audio))
    }

    /// The host over `engine`, nothing started.
    fn hosting(
        engine: Option<SoundEngine>,
        local: Vec<(&'static str, String)>,
        director: MusicDirector,
        memory: MemoryFiles,
    ) -> Self {
        Self {
            engine,
            store: None,
            local,
            prefs_seen: None,
            prefs_checked: None,
            foreground: None,
            scene: Scene::Off,
            map: None,
            instance: None,
            director,
            cinematic_sounds: Vec::new(),
            weather_plays: Vec::new(),
            caption_triggers: 0,
            environmental_effects: true,
            lip_voices: Vec::new(),
            followers: Vec::new(),
            prop_loops: Vec::new(),
            lip_casts: Vec::new(),
            memory,
            next_memory: 0,
            tts_voices: Vec::new(),
            tts_swept: None,
            tts_retired: Vec::new(),
            files: None,
        }
    }

    /// File `file_id`'s bytes as the game data serves them (`None`: no
    /// game data, or no such file).
    pub(crate) fn dat_file(&self, file_id: u32) -> Option<Vec<u8>> {
        self.files.as_ref()?.read(file_id).map(|b| b.to_vec())
    }

    /// The GWToolbox voice's speech (`web_feeds::host::Voice`), each frame:
    /// an MP3 plays on the dialog bus as a new in-memory file, stopping only
    /// its speaker's line, unless the same line is still playing
    /// (`PendingNPCAudio::Play`, 574–610). A bubble's line plays at the
    /// speaker (`position_of`, its last drawn place; the origin when not
    /// seen, as `GetAgentVec3f`'s empty vector) with flags `Dialog |
    /// Positional` and radius 0, a dialog window's line in 2-D. A stop stops
    /// the speaker's line, or every line. Once a second a line past the
    /// longer of its estimated duration and 10 s is stopped (`Update`).
    /// Without an engine nothing plays. Returns the voice-log lines ("Playing audio file", 592).
    pub(crate) fn tts(
        &mut self,
        voices: &[crate::web_feeds::host::Voice],
        position_of: impl Fn(u32) -> Option<[f32; 3]>,
    ) -> Vec<String> {
        use crate::web_feeds::host::Voice;
        let mut log = Vec::new();
        let Some(engine) = self.engine.as_mut() else {
            return log;
        };
        let now = Instant::now();
        let dialog = eden_audio::SoundType::Dialog as u32;
        for voice in voices {
            match voice {
                Voice::Mp3 {
                    agent,
                    key,
                    mp3,
                    positional,
                } => {
                    if self
                        .tts_voices
                        .iter()
                        .any(|v| v.agent == *agent && v.key == *key && v.playing(now))
                    {
                        continue;
                    }
                    for v in self.tts_voices.iter().filter(|v| v.agent == *agent) {
                        if let Some(h) = v.handle {
                            engine.stop(h, 0);
                        }
                    }
                    self.tts_voices.retain(|v| v.agent != *agent);
                    let id = MEMORY_FILE_BASE.wrapping_add(self.next_memory);
                    self.next_memory = self.next_memory.wrapping_add(1) & !MEMORY_FILE_BASE;
                    if let Ok(mut m) = self.memory.lock() {
                        m.insert(id, Arc::from(mp3.as_slice()));
                    }
                    let duration = tts_duration(mp3.len());
                    log.push(format!(
                        "Playing audio file: {key} (estimated duration: {}ms)",
                        duration.as_millis()
                    ));
                    let handle = if *positional {
                        let [x, y, z] = position_of(*agent).unwrap_or_default();
                        engine.play_3d(id, dialog, eden_audio::Vec3::new(x, y, z), 0.0)
                    } else {
                        engine.play(id, dialog)
                    };
                    // The voice (or its decode) holds what it read; the copy
                    // here and the engine's cached bytes go now, and the
                    // decoded buffer once the sweep finds it free, so the
                    // per-line ids do not pile up.
                    if let Ok(mut m) = self.memory.lock() {
                        m.remove(&id);
                    }
                    engine.forget_file(id);
                    self.tts_retired.push(id);
                    // A line that would not play is not kept (`Play`'s
                    // failed `PlaySound`).
                    if handle.is_some() {
                        self.tts_voices.push(TtsVoice {
                            agent: *agent,
                            key: key.clone(),
                            handle,
                            started: now,
                            duration,
                        });
                    }
                }
                Voice::StopMp3(agent) => {
                    let stops = |v: &TtsVoice| agent.is_none_or(|a| a == v.agent);
                    for v in self.tts_voices.iter().filter(|v| stops(v)) {
                        if let Some(h) = v.handle {
                            engine.stop(h, 0);
                        }
                    }
                    self.tts_voices.retain(|v| !stops(v));
                }
                Voice::Log(_) => {}
            }
        }
        if self
            .tts_swept
            .is_none_or(|t| now.saturating_duration_since(t) >= std::time::Duration::from_secs(1))
        {
            self.tts_swept = Some(now);
            self.tts_voices.retain(|v| {
                let over = now.saturating_duration_since(v.started) > v.duration.max(TTS_LONGEST);
                if over && let Some(h) = v.handle {
                    engine.stop(h, 0);
                }
                !over
            });
            self.tts_retired.retain(|&id| {
                engine.forget_file(id);
                engine.holds_file(id)
            });
        }
        log
    }

    /// Plays the UI's sounds: the local player's UI sound, flags `0x2042`.
    fn play_ui(&mut self, sounds: impl IntoIterator<Item = UiSound>) {
        let Some(engine) = self.engine.as_mut() else {
            return;
        };
        for sound in sounds {
            let _ = engine.play(sound.file_id, flags::UI_EFFECT);
        }
    }

    /// The screens' frame (pregame or the game demo): the UI's sounds, the
    /// pregame scene's ambience and music, then [`Self::update`].
    pub(crate) fn screens_frame(
        &mut self,
        sounds: impl IntoIterator<Item = UiSound>,
        focused: bool,
    ) {
        if let Some(engine) = self.engine.as_mut()
            && self.map.take().is_some()
        {
            // Back from the world: the scene is built anew. Before this
            // frame's UI sounds, so the stop does not fade them.
            engine.stop_all(MAP_LOAD_STOP_MS);
            engine.set_listener(None);
        }
        self.play_ui(sounds);
        if let Some(engine) = self.engine.as_mut() {
            // Each plays once its file is here, both asked for from the first
            // frame. Flag `0x40`: no handle comes back, so nothing to check.
            if self.scene != Scene::Both {
                let music = engine.load_file(SCENE_MUSIC.0);
                if self.scene == Scene::Off && engine.load_file(SCENE_AMBIENCE.0).is_ready() {
                    let _ = engine.play(SCENE_AMBIENCE.0, SCENE_AMBIENCE.1);
                    self.scene = Scene::Ambience;
                }
                if self.scene == Scene::Ambience && music == Poll::Ready(true) {
                    let _ = engine.play(SCENE_MUSIC.0, SCENE_MUSIC.1);
                    self.scene = Scene::Both;
                }
            }
        }
        self.update(focused);
    }

    /// The world's frame: its game layer's sounds, a map change, the listener
    /// at the camera (target pulled back toward the eye by at most 360), the
    /// map's selectors at the camera target, then [`Self::update`].
    ///
    /// Assumed: the orbit's focus and eye are game world coordinates (the
    /// viewer draws the map in them). `instance` is the session's (mission,
    /// mission map kind), `None` offline.
    #[allow(clippy::too_many_arguments, reason = "the world frame's audio inputs")]
    pub(crate) fn world_frame(
        &mut self,
        gw: Option<&mut eden_ui::game::GameFrame>,
        focused: bool,
        (map, instance): (Option<u32>, Option<eden_client::instance::Instance>),
        camera: Option<([f32; 3], [f32; 3])>,
        cues: &[u32],
        steps: &[crate::agent_view::effects::AgentSound],
        effects: &[(u32, u32)],
        sight: Option<&mut dyn eden_audio::occlusion::SightRay>,
    ) {
        // The map change and the listener come before any of this frame's
        // plays: the map-load sound stop must not fade the new map's first
        // sounds, and a 3-D voice started with no listener gets no distance
        // gain (it would play at full volume on the first world frame).
        if let Some(engine) = self.engine.as_mut() {
            self.scene = Scene::Off;
            let map_changed = map != self.map.as_ref().map(|(id, _)| *id);
            if map_changed {
                // On a map load: a 500 ms stop, then the mission and event.
                engine.stop_all(MAP_LOAD_STOP_MS);
                self.followers.clear();
                self.prop_loops.clear();
                self.map = map.map(|id| (id, None));
            }
            if let Some((id, selectors @ None)) = self.map.as_mut()
                && let Poll::Ready(data) = load_map_sound(engine, *id)
            {
                *selectors = Some(MapSound::new(data));
            }
            // The sound mission id and the event id (mission map kind `== 0 ? 1 :
            // 0`, 0) on a map load, or when the session's instance arrives after
            // the map (Eden's map and instance need not land on one frame).
            // Offline (no session) both stay as they are.
            if let Some(i) = instance
                && (map_changed || self.instance != instance)
            {
                MusicDirector::map_load(engine, i.mission, i.map);
            }
            self.instance = instance;
            let v = |p: [f32; 3]| eden_audio::Vec3::new(p[0], p[1], p[2]);
            engine.set_listener(camera.map(|(eye, target)| {
                eden_audio::listener::Listener::from_camera(v(eye), v(target))
            }));
        }
        if let Some(gw) = gw {
            self.play_ui(gw.sounds.drain(..));
        }
        // The game view's own plays `(name, flags)` (the
        // player's death and resurrection, `eden_client::death_sound`).
        if let Some(engine) = self.engine.as_mut() {
            for &(file, flags) in effects {
                let _ = engine.play(file, flags);
            }
        }
        // The agents' sounds: footsteps (a play `(name,
        // 0x41, pos, 0.0)`, `eden_client::footstep_sound`) and the models'
        // placed sounds (the animation's new sounds: a play `(name, 0x801, pos,
        // param)`; a model's ambient loop, `0x811`). Only with a listener: the
        // client always has one in a map.
        if let Some(engine) = self.engine.as_mut()
            && camera.is_some()
        {
            for &(file, flags, [x, y, z], param, ref vars, follow) in steps {
                let handle = engine.play_3d(file, flags, eden_audio::Vec3::new(x, y, z), param);
                // The script variables on the handle (a hit's critical / dead).
                if let Some(handle) = handle {
                    for &(key, value) in vars.iter() {
                        engine.set_script_var(handle, key, value);
                    }
                    let looping = flags & eden_audio::flags::LOOPING != 0;
                    match follow {
                        Some(SoundFollow::Prop(prop)) if looping => {
                            self.prop_loops.push((prop, handle));
                        }
                        Some(SoundFollow::Prop(_)) | None => {}
                        Some(agent) => self.followers.push((agent, handle, looping)),
                    }
                }
            }
        }
        for &cue in cues {
            self.music_cue(cue.cast_signed());
        }
        if let Some(engine) = self.engine.as_mut() {
            if let (Some((_, Some(selectors))), Some((_, target))) = (self.map.as_mut(), camera) {
                selectors.update(engine, target[0], target[1]);
            }
            self.director.update(engine);
        }
        self.update_occluded(focused, sight);
    }

    /// Each arrived clap (`eden_client::weather::thunder`), the
    /// client's thunderclap at the strike's volume (`1/d`). A distant
    /// 2-D voice (`SoundEngine::play_distant`), low-passed at
    /// `clap_cutoff_hz(d)` and panned toward the strike's heading (degrees from
    /// east; assumed: world `(cos, sin)` in `x, y`). Not the 3-D path: its
    /// rolloff would silence a strike kilometres away. Each clap with its gain
    /// (its condition's share of the cross-fade), on top of its distance's
    /// volume.
    pub(crate) fn thunder(&mut self, claps: &[(eden_client::weather::thunder::Strike, f32)]) {
        let Some(engine) = self.engine.as_mut() else {
            if !claps.is_empty() {
                tracing::info!(
                    claps = claps.len(),
                    "thunder: no sound engine, the claps are dropped"
                );
            }
            return;
        };
        self.weather_plays.retain(|&h| engine.is_playing(h));
        for (clap, gain) in claps {
            self.weather_plays.extend(play_clap(engine, clap, *gain));
        }
    }

    /// The showing condition's own sounds
    /// (`eden_client::weather::sounds`), as GWToolbox's sound update plays
    /// them: `PlaySoundFileId(id)`, a 2-D play at the file's own level
    /// (volume 1); a `sound_3d` condition's at its offset from the weather's
    /// focus, `camera`'s target (its eye for a camera-centred condition),
    /// through the world sounds' 3-D path (assumed: a play `(name, 0, pos, 0)`,
    /// as the cinematic's positioned plays). OURS: at each sound's gain, its
    /// condition's share of the cross-fade (1 settled: the file's own level, as
    /// before).
    pub(crate) fn weather_sounds(
        &mut self,
        sounds: &[(eden_client::weather::sounds::ConditionSound, f32)],
        camera: Option<([f32; 3], [f32; 3])>,
    ) {
        let Some(engine) = self.engine.as_mut() else {
            if !sounds.is_empty() {
                tracing::info!(
                    sounds = sounds.len(),
                    "weather: no sound engine, the sounds are dropped"
                );
            }
            return;
        };
        self.weather_plays.retain(|&h| engine.is_playing(h));
        for (sound, gain) in sounds {
            self.weather_plays
                .extend(play_condition_sound(engine, sound, camera, *gain));
        }
    }

    /// `/weather clear`: the claps and condition sounds still playing stop
    /// over [`WEATHER_STOP_MS`].
    pub(crate) fn stop_weather(&mut self) {
        let plays = std::mem::take(&mut self.weather_plays);
        if let Some(engine) = self.engine.as_mut() {
            for handle in plays {
                engine.stop(handle, WEATHER_STOP_MS);
            }
        }
    }

    /// A cinematic's sound orders (`world_ui::cinematic::CineAudio`):
    /// its plays (kept for the end), its ducking, and the script's end.
    pub(crate) fn cinematic(&mut self, orders: &[crate::world_ui::cinematic::CineAudio]) {
        use crate::world_ui::cinematic::CineAudio;
        let Some(engine) = self.engine.as_mut() else {
            return;
        };
        for order in orders {
            match *order {
                CineAudio::Play {
                    file,
                    flags,
                    volume,
                    speaker,
                    at,
                } => {
                    // A cinematic sound plays `(name, flags, pos, 0.0)`
                    // for a found character or position token,
                    // the world sounds' 3-D path; else `(name, flags)`.
                    let handle = match at {
                        Some([x, y, z]) => {
                            engine.play_3d(file, flags, eden_audio::Vec3::new(x, y, z), 0.0)
                        }
                        None => engine.play(file, flags),
                    };
                    if let Some(handle) = handle {
                        if let Some(v) = volume {
                            engine.set_sound_volume(handle, v);
                        }
                        self.cinematic_sounds.push(handle);
                        // The speaker's lip sync starts on the sound.
                        if let Some(agent) = speaker {
                            Self::lip_sync_start(
                                (&mut self.lip_voices, &mut self.lip_casts),
                                engine,
                                u32::from(agent),
                                handle,
                                file,
                            );
                        }
                    }
                }
                CineAudio::Duck { ty, scale, ms } => {
                    engine.scale_volume(eden_audio::mixer::SoundType::from_flags(ty), scale, ms);
                }
                CineAudio::End => {
                    for handle in self.cinematic_sounds.drain(..) {
                        engine.stop(handle, eden_client::cinematic::SOUND_STOP_MS);
                    }
                    for ty in eden_audio::mixer::SoundType::ALL {
                        engine.scale_volume(ty, 1.0, eden_client::cinematic::DUCK_RESTORE_MS);
                    }
                }
            }
        }
    }

    /// A character's lip-sync start: the
    /// agent's previous voice stopped, the new one kept, and the model
    /// deformer `0x339ec012` added.
    fn lip_sync_start(
        (voices, casts): (&mut Vec<LipVoice>, &mut Vec<eden_client::casting::CastView>),
        engine: &mut SoundEngine,
        agent: u32,
        handle: eden_audio::SoundHandle,
        file: u32,
    ) {
        use eden_client::agent_model::deformer::{
            CHAR_DEFORMER_WEIGHT, LIP_SYNC_DEFORMER, LIP_SYNC_FLAGS,
        };
        use eden_client::casting::{CastView, DeformerOp};
        for old in voices.iter().filter(|v| v.agent == agent) {
            if engine.is_playing(old.handle) {
                engine.stop(old.handle, 0);
            }
        }
        voices.retain(|v| v.agent != agent);
        let (pending, unread) = match lip_sync_worker(engine, file) {
            Poll::Ready(pending) => (pending, None),
            Poll::Pending => (None, Some(file)),
        };
        let now = Instant::now();
        voices.push(LipVoice {
            agent,
            handle,
            reader: eden_audio::lip_sync::LipSyncReader::new(Vec::new()),
            last: now,
            pending,
            unread,
            started: now,
        });
        casts.push(CastView::Deformer {
            agent,
            id: LIP_SYNC_DEFORMER,
            op: DeformerOp::Add {
                weight: CHAR_DEFORMER_WEIGHT,
                flags: LIP_SYNC_FLAGS,
            },
        });
    }

    /// A character's lip-sync update for each
    /// speaker, once a sound frame: while the voice plays, the deformer at
    /// `min(lip-sync level, 1)`; after, the deformer removed.
    fn lip_sync_update(&mut self) {
        use eden_client::agent_model::deformer::LIP_SYNC_DEFORMER;
        use eden_client::casting::{CastView, DeformerOp};
        let Some(engine) = self.engine.as_mut() else {
            return;
        };
        let now = Instant::now();
        let casts = &mut self.lip_casts;
        self.lip_voices.retain_mut(|v| {
            if !engine.is_playing(v.handle) {
                casts.push(CastView::Deformer {
                    agent: v.agent,
                    id: LIP_SYNC_DEFORMER,
                    op: DeformerOp::Remove,
                });
                return false;
            }
            // The voice starts when its file comes.
            if let Some(file) = v.unread {
                v.started = now;
                if let Poll::Ready(pending) = lip_sync_worker(engine, file) {
                    (v.pending, v.unread) = (pending, None);
                }
            }
            // The worker's track, read from where the voice is.
            if let Some(track) = v.pending.as_ref().and_then(|r| r.try_recv().ok()) {
                v.pending = None;
                v.reader = eden_audio::lip_sync::LipSyncReader::new(track);
                let since = now.duration_since(v.started).as_millis();
                let _ = v.reader.next(u64::try_from(since).unwrap_or(u64::MAX));
                v.last = now;
            }
            let ms = u64::try_from(now.duration_since(v.last).as_millis()).unwrap_or(u64::MAX);
            v.last = now;
            casts.push(CastView::Deformer {
                agent: v.agent,
                id: LIP_SYNC_DEFORMER,
                op: DeformerOp::Offset(v.reader.next(ms).min(1.0)),
            });
            true
        });
    }

    /// A model instance's sound update,
    /// once a frame: each held movable sound still playing takes its record's
    /// position under its instance this frame (`at`,
    /// `AgentScene::sound_root`); a finished one, or one whose instance is
    /// gone (the agent left, or holds another model now), is let go. The
    /// client closes an instance's sounds with its model, and closing a
    /// looping sound's handle stops it: a looping one (a model's ambient
    /// sound) is stopped as it is let go, a one-shot plays out.
    pub(crate) fn follow_agents(
        &mut self,
        at: impl Fn(crate::agent_view::effects::SoundFollow) -> Option<[f32; 3]>,
    ) {
        let Some(engine) = self.engine.as_mut() else {
            self.followers.clear();
            return;
        };
        self.followers.retain(|&(follow, handle, looping)| {
            if !engine.is_playing(handle) {
                return false;
            }
            let Some([x, y, z]) = at(follow) else {
                if looping {
                    engine.stop(handle, 0);
                }
                return false;
            };
            engine.set_position(handle, eden_audio::Vec3::new(x, y, z));
            true
        });
        self.prop_loops
            .retain(|&(_, handle)| engine.is_playing(handle));
    }

    /// The map props in `props` lost their model's sounds (switched off,
    /// `PropEffects::start_ambient_sounds`): their looping sounds stop now,
    /// as closing a looping sound's handle stops it.
    pub(crate) fn stop_props(&mut self, props: &[usize]) {
        if props.is_empty() {
            return;
        }
        let Some(engine) = self.engine.as_mut() else {
            self.prop_loops.clear();
            return;
        };
        self.prop_loops.retain(|&(prop, handle)| {
            let stop = props.contains(&prop);
            if stop {
                engine.stop(handle, 0);
            }
            !stop
        });
    }

    /// The speakers' deformer orders since the last call, for the
    /// agents' models (through the cinematic host's casts).
    pub(crate) fn take_lip_sync(&mut self) -> Vec<eden_client::casting::CastView> {
        self.lip_sync_update();
        std::mem::take(&mut self.lip_casts)
    }

    /// The `caption` triggers fired since the last call,
    /// for the cinematic host (`CinematicHost::caption_trigger`).
    pub(crate) const fn take_caption_triggers(&mut self) -> usize {
        core::mem::replace(&mut self.caption_triggers, 0)
    }

    /// The Audio Settings window's Play
    /// ([`SoundEngine::play_preview`]); `None` without an engine or a voice.
    /// One log line each, so a silent Play shows where it stopped.
    pub(crate) fn preview(&mut self, file_id: u32) -> Option<eden_audio::SoundHandle> {
        let Some(engine) = self.engine.as_mut() else {
            crate::report(&format_args!("audio: Play {file_id}: no sound engine"));
            return None;
        };
        let handle = engine.play_preview(file_id);
        crate::report(&format_args!(
            "audio: Play {file_id}: {}",
            if handle.is_some() {
                "playing"
            } else {
                "no voice (missing, undecodable or refused)"
            }
        ));
        handle
    }

    /// A file of the game data, read through the engine's archive; `None`
    /// without an engine or the file, `Pending` while it is on its way (the
    /// Favor tracker's sound check).
    pub(crate) fn read_file(&mut self, file_id: u32) -> Poll<Option<Arc<[u8]>>> {
        self.engine
            .as_mut()
            .map_or(Poll::Ready(None), |e| e.read_file(file_id))
    }

    /// Whether its voice still plays.
    pub(crate) fn preview_playing(&self, handle: eden_audio::SoundHandle) -> bool {
        self.engine.as_ref().is_some_and(|e| e.is_playing(handle))
    }

    /// Its Stop (`h` stopped with no fade).
    pub(crate) fn stop_preview(&mut self, handle: eden_audio::SoundHandle) {
        if let Some(engine) = self.engine.as_mut() {
            engine.stop(handle, 0);
        }
    }

    /// The engine's blocked sounds and log
    /// (`eden_audio::block`); `None` without an engine.
    pub(crate) fn sound_block(&mut self) -> Option<&mut eden_audio::block::SoundBlock> {
        self.engine.as_mut().map(SoundEngine::block_mut)
    }

    /// `StoC 411`: the music cue. Receive-only.
    fn music_cue(&mut self, cue: i32) {
        if let Some(engine) = self.engine.as_mut() {
            self.director.music_cue(engine, cue);
        }
    }

    /// Once per frame: focus, prefs if the file changed, then the engine's
    /// update.
    pub(crate) fn update(&mut self, focused: bool) {
        self.update_occluded(focused, None);
    }

    /// [`Self::update`] with the map's sight test for EAX occlusion, used
    /// while environmental effects are on.
    fn update_occluded(
        &mut self,
        focused: bool,
        sight: Option<&mut dyn eden_audio::occlusion::SightRay>,
    ) {
        if self.foreground != Some(focused) {
            self.foreground = Some(focused);
            if let Some(engine) = self.engine.as_mut() {
                engine.set_foreground(focused);
            }
        }
        let due = self
            .prefs_checked
            .is_none_or(|at| at.elapsed() >= PREFS_POLL);
        if due {
            self.prefs_checked = Some(Instant::now());
            let modified = self
                .store
                .as_deref()
                .and_then(|p| std::fs::metadata(p).ok())
                .and_then(|m| m.modified().ok());
            if modified != self.prefs_seen {
                self.prefs_seen = modified;
                self.apply_prefs();
            }
        }
        let eax = self.environmental_effects;
        if let Some(engine) = self.engine.as_mut() {
            engine.update_effects(eax, sight);
            for key in engine.take_triggers() {
                if key == eden_client::cinematic::CAPTION_TRIGGER {
                    self.caption_triggers = self.caption_triggers.saturating_add(1);
                }
                self.director.trigger(engine, key);
            }
        }
    }

    /// The Options Sound tab's values into the mixer
    /// (a volume of `v/100` per bus, the master volume;
    /// the global focus; the quality; environmental effects).
    fn apply_prefs(&mut self) {
        let Some(engine) = self.engine.as_mut() else {
            return;
        };
        let mut prefs = self
            .store
            .as_deref()
            .and_then(crate::chat_feed::prefs::read_text)
            .map_or_else(OptionsPrefs::new, |text| OptionsPrefs::decode(&text).0);
        let _ = wire::import_ini(&mut prefs, &self.local);
        let percent = |id: u8| {
            #[expect(clippy::cast_precision_loss, reason = "a 0..=100 slider")]
            let v = prefs.get(PrefId::Value(id)).min(100) as f32 / 100.0;
            v
        };
        engine.set_master_volume(percent(value::VOL_MASTER));
        for (ty, id) in [
            (SoundType::Music, value::VOL_MUSIC),
            (SoundType::Background, value::VOL_BACKGROUND),
            (SoundType::Effects, value::VOL_EFFECT),
            (SoundType::Dialog, value::VOL_DIALOG),
            (SoundType::Ui, value::VOL_UI),
        ] {
            engine.set_type_volume(ty, percent(id));
        }
        engine.set_global_focus(prefs.on(PrefId::Flag(flag::SOUND_GLOBAL_FOCUS)));
        engine.set_quality(prefs.get(PrefId::Value(value::SOUND_QUALITY)));
        self.environmental_effects = prefs.on(PrefId::Flag(flag::SOUND_SOFTWARE_3D));
        engine.set_traced(
            self.environmental_effects && prefs.on(PrefId::Eden(EdenPref::TracedSound)),
        );
        let share = |pref| {
            let percent = u16::try_from(prefs.get(PrefId::Eden(pref))).unwrap_or(100);
            f32::from(percent) / 100.0
        };
        engine.set_traced_strength(eden_audio::acoustics::Strength {
            echo: share(EdenPref::TracedEcho),
            muffle: share(EdenPref::TracedMuffle),
        });
    }
}

/// One thunderclap ([`Audio::thunder`]), and one log line for it:
/// the strike's distance and travel time, the volume and cutoff it plays at,
/// whether the file is blocked and whether a handle came back.
fn play_clap(
    engine: &mut SoundEngine,
    clap: &eden_client::weather::thunder::Strike,
    gain: f32,
) -> Option<eden_audio::SoundHandle> {
    use eden_client::weather::thunder::{clap_cutoff_hz, clap_delay, clap_volume};
    let (sin, cos) = clap.heading_degrees.to_radians().sin_cos();
    let toward = eden_audio::Vec3::new(cos, sin, 0.0);
    let (volume, cutoff_hz) = (
        clap_volume(clap.metres) * gain.clamp(0.0, 1.0),
        clap_cutoff_hz(clap.metres),
    );
    let handle = engine.play_distant(clap.sound, 0, toward, (cutoff_hz, volume));
    tracing::info!(
        file = clap.sound,
        metres = clap.metres,
        delay_s = clap_delay(clap.metres),
        volume,
        cutoff_hz,
        blocked = engine.block_mut().blocked().contains(&clap.sound),
        handle = handle.is_some(),
        "thunder: clap"
    );
    handle
}

/// One condition sound ([`Audio::weather_sounds`]), and one log line
/// for it: the file, 2-D or where, whether the file is blocked and whether a
/// handle came back.
fn play_condition_sound(
    engine: &mut SoundEngine,
    sound: &eden_client::weather::sounds::ConditionSound,
    camera: Option<([f32; 3], [f32; 3])>,
    gain: f32,
) -> Option<eden_audio::SoundHandle> {
    let gain = gain.clamp(0.0, 1.0);
    let at = sound.offset.and_then(|[dx, dy, dz]| {
        let (eye, target) = camera?;
        let [x, y, z] = if sound.from_eye { eye } else { target };
        Some([x + dx, y + dy, z + dz])
    });
    let handle = match at {
        Some([x, y, z]) => {
            engine.play_3d_at_volume(sound.file, 0, eden_audio::Vec3::new(x, y, z), (0.0, gain))
        }
        None => engine.play_at_volume(sound.file, 0, gain),
    };
    tracing::info!(
        file = sound.file,
        at = ?at,
        gain,
        blocked = engine.block_mut().blocked().contains(&sound.file),
        handle = handle.is_some(),
        "weather: condition sound"
    );
    handle
}

/// Map `file_id`'s chunk 18, resolved (`eden_client::map_content::sound`); empty when
/// the map carries none, `Pending` while the map's file is on its way.
fn load_map_sound(engine: &mut SoundEngine, file_id: u32) -> Poll<MapSoundData> {
    engine
        .read_file(file_id)
        .map(|bytes| map_sound_data(file_id, bytes.as_deref()))
}

/// [`load_map_sound`] of the map's `bytes`.
fn map_sound_data(file_id: u32, bytes: Option<&[u8]>) -> MapSoundData {
    let Some(sound) = bytes.and_then(eden_client::map_content::sound::map_sound) else {
        tracing::debug!(file_id, "audio: no map sound data");
        return MapSoundData::default();
    };
    MapSoundData {
        ambience: sound.ambience,
        music: sound.music,
        regions: sound
            .regions
            .iter()
            .map(|r| Region {
                ambience: r.ambience,
                music: r.music,
                x: r.x,
                y: r.y,
                r0_sq: r.r0_sq,
                r1_sq: r.r1_sq,
                r2_sq: r.r2_sq,
            })
            .collect(),
    }
}

#[cfg(test)]
mod tests {
    use std::cell::RefCell;
    use std::path::Path;
    use std::rc::Rc;
    use std::task::Poll;
    use std::time::{Duration, Instant};

    use eden_audio::{SoundData, SoundDevice, SoundEngine, VoiceId, VoiceStart};
    use eden_client::weather::thunder::{CLAP_SOUNDS, Strike, clap_cutoff_hz, clap_volume};

    use super::{DatFiles, MemoryFiles, play_clap, play_condition_sound};

    /// What a [`Recorder`] was asked to play: each voice's start with its
    /// buffer's peak and length (seconds), and every volume update.
    #[derive(Default)]
    struct Heard {
        starts: Vec<(VoiceId, VoiceStart, f32, f32)>,
        volumes: Vec<(VoiceId, i32)>,
    }

    /// A device that plays nothing and remembers what it was asked.
    struct Recorder(Rc<RefCell<Heard>>, u64);

    impl SoundDevice for Recorder {
        fn name(&self) -> &'static str {
            "recorder"
        }
        fn is_null(&self) -> bool {
            false
        }
        fn play(&mut self, data: &SoundData, start: &VoiceStart) -> Option<VoiceId> {
            self.1 = self.1.saturating_add(1);
            let id = VoiceId(self.1);
            let (peak, seconds) = match data {
                SoundData::Pcm(pcm) => {
                    let peak = pcm.samples.iter().fold(0.0_f32, |m, s| m.max(s.abs()));
                    #[expect(clippy::cast_precision_loss, reason = "a test's clip length")]
                    let frames = pcm.samples.len() as f32 / f32::from(pcm.format.channels.max(1));
                    #[expect(clippy::cast_precision_loss, reason = "a sample rate")]
                    let rate = pcm.format.samples_per_sec.max(1) as f32;
                    (peak, frames / rate)
                }
                SoundData::Stream(_) => (f32::NAN, f32::NAN),
            };
            self.0.borrow_mut().starts.push((id, *start, peak, seconds));
            Some(id)
        }
        fn is_playing(&self, _: VoiceId) -> bool {
            true
        }
        fn stop(&mut self, _: VoiceId) {}
        fn update_volume(&mut self, voice: VoiceId, millibels: i32) {
            self.0.borrow_mut().volumes.push((voice, millibels));
        }
        fn update_frequency(&mut self, _: VoiceId, _: f32) {}
        fn update_panning(&mut self, _: VoiceId, _: f32) {}
        fn update(&mut self) {}
    }

    /// A clap goes
    /// from `play_clap` to a voice whose buffer decodes, low-passed at the
    /// strike's cutoff, at the strike's volume from its first sample: the
    /// same file at 6 km (its buffer cached by then, so it starts at once)
    /// starts and stays `range_to_millibels(clap_volume)` below the one at
    /// 300 m. Both client clap files. Retail-gated (`EDEN_GAME_DAT`); prints
    /// the numbers.
    ///
    /// Fails when the volume is set after the play (`set_sound_volume`): the
    /// cached 6 km voice then starts at the 300 m volume.
    #[test]
    fn a_clap_reaches_a_voice_that_decodes_at_the_strikes_volume() {
        let Ok(dat) = std::env::var(crate::GAME_DAT_ENV) else {
            eprintln!("skipped: no {}", crate::GAME_DAT_ENV);
            return;
        };
        let files =
            eden_client::sound_files::SoundFiles::open(Path::new(&dat)).expect("the archive opens");
        let heard = Rc::new(RefCell::new(Heard::default()));
        let mut engine = SoundEngine::new(
            Box::new(Recorder(Rc::clone(&heard), 0)),
            Box::new(DatFiles(files, MemoryFiles::default())),
        );
        let mut settled = Vec::new();
        for (sound, metres) in [
            (CLAP_SOUNDS[0], 300.0),
            (CLAP_SOUNDS[0], 6000.0),
            (CLAP_SOUNDS[1], 300.0),
        ] {
            let before = heard.borrow().starts.len();
            let clap = Strike {
                metres,
                heading_degrees: 90.0,
                sound,
            };
            assert!(
                play_clap(&mut engine, &clap, 1.0).is_some(),
                "{sound:#x}: no handle"
            );
            // The decode is off-thread, a script's voice starts on its own
            // clock: update until the device is asked, then a while more for
            // the volume to settle.
            let began = Instant::now();
            while heard.borrow().starts.len() == before && began.elapsed() < Duration::from_secs(5)
            {
                engine.update();
                std::thread::sleep(Duration::from_millis(10));
            }
            for _ in 0..30 {
                engine.update();
                std::thread::sleep(Duration::from_millis(10));
            }
            let heard = heard.borrow();
            let &(voice, start, peak, seconds) = heard
                .starts
                .get(before)
                .expect("the clap reaches the device");
            let mb = heard
                .volumes
                .iter()
                .rev()
                .find(|(v, _)| *v == voice)
                .map_or(start.millibels, |(_, mb)| *mb);
            eprintln!(
                "clap {sound:#x} at {metres} m: start {} mB, settled {mb} mB, low-pass {:?} Hz, \
                 peak {peak:.3}, {seconds:.2} s, volume {:.3}",
                start.millibels,
                start.lowpass_hz,
                clap_volume(metres)
            );
            assert!(peak > 0.05 && seconds > 0.5, "{sound:#x} decodes to sound");
            assert_eq!(start.lowpass_hz, Some(clap_cutoff_hz(metres)));
            settled.push((start.millibels, mb));
        }
        let want = eden_audio::mixer::range_to_millibels(clap_volume(6000.0));
        assert!(want < 0, "6 km plays below 300 m");
        for (what, at) in [
            ("starts", settled[1].0 - settled[0].0),
            ("settles", settled[1].1 - settled[0].1),
        ] {
            assert!(
                (at - want).abs() <= 1,
                "6 km {what} {at} mB from 300 m, not {want}"
            );
        }
    }

    /// A condition
    /// sound goes from `play_condition_sound` to a voice whose buffer
    /// decodes, 2-D at the file's own level, as GWToolbox's
    /// `PlaySoundFileId(id)`: the level a full-volume clap of the same file
    /// starts at (a 300 m strike, volume 1; the file's script sets it, -193
    /// mB for 0x20ed0), with no low-pass. Both of Heavy and Light Rain's files
    /// (the two thunderclaps). Retail-gated (`EDEN_GAME_DAT`); prints the
    /// numbers.
    ///
    /// Fails when it plays at volume 0.5 (it starts 602 mB lower).
    #[test]
    fn a_condition_sound_reaches_a_voice_at_the_files_level() {
        use eden_client::weather::sounds::ConditionSound;
        let Ok(dat) = std::env::var(crate::GAME_DAT_ENV) else {
            eprintln!("skipped: no {}", crate::GAME_DAT_ENV);
            return;
        };
        let files =
            eden_client::sound_files::SoundFiles::open(Path::new(&dat)).expect("the archive opens");
        let heard = Rc::new(RefCell::new(Heard::default()));
        let mut engine = SoundEngine::new(
            Box::new(Recorder(Rc::clone(&heard), 0)),
            Box::new(DatFiles(files, MemoryFiles::default())),
        );
        let rain = eden_client::weather::condition::default_conditions()
            .into_iter()
            .find(|c| c.name == "Heavy Rain")
            .expect("a preset");
        assert_eq!(
            rain.sounds,
            CLAP_SOUNDS.to_vec(),
            "Heavy Rain's sounds are the claps"
        );
        // Each file's reference: a full-volume clap of it (a 300 m strike).
        let start_of = |engine: &mut SoundEngine, play: &dyn Fn(&mut SoundEngine) -> bool| {
            let before = heard.borrow().starts.len();
            assert!(play(engine), "no handle");
            let began = Instant::now();
            while heard.borrow().starts.len() == before && began.elapsed() < Duration::from_secs(5)
            {
                engine.update();
                std::thread::sleep(Duration::from_millis(10));
            }
            *heard
                .borrow()
                .starts
                .get(before)
                .expect("the sound reaches the device")
        };
        for file in rain.sounds {
            let clap = Strike {
                metres: 300.0,
                heading_degrees: 0.0,
                sound: file,
            };
            assert_eq!(clap_volume(300.0), 1.0);
            let (_, reference, _, _) =
                start_of(&mut engine, &|e| play_clap(e, &clap, 1.0).is_some());
            let sound = ConditionSound {
                file,
                offset: None,
                from_eye: false,
            };
            let (_, start, peak, seconds) = start_of(&mut engine, &|e| {
                play_condition_sound(e, &sound, None, 1.0).is_some()
            });
            eprintln!(
                "condition sound {file:#x}: start {} mB (a full clap's {} mB), low-pass {:?}, \
                 peak {peak:.3}, {seconds:.2} s",
                start.millibels, reference.millibels, start.lowpass_hz
            );
            assert!(peak > 0.05 && seconds > 0.5, "{file:#x} decodes to sound");
            assert_eq!(
                start.millibels, reference.millibels,
                "{file:#x} at the file's level"
            );
            assert_eq!(start.lowpass_hz, None, "{file:#x} unfiltered");
            // At a condition's share of ½, it starts
            // ½ (in millibels) below the file's level, unfiltered.
            let (_, half, _, _) = start_of(&mut engine, &|e| {
                play_condition_sound(e, &sound, None, 0.5).is_some()
            });
            assert_eq!(
                half.millibels,
                reference.millibels + eden_audio::mixer::range_to_millibels(0.5),
                "{file:#x} at half its share"
            );
            assert_eq!(half.lowpass_hz, None);
        }
    }

    /// Twenty silent mono MPEG-1 Layer III frames.
    fn silent_mp3() -> Vec<u8> {
        let mut bytes = Vec::new();
        for _ in 0..20 {
            bytes.extend_from_slice(&[0xFF, 0xFB, 0x90, 0xC0]);
            bytes.extend_from_slice(&[0; 413]);
        }
        bytes
    }

    /// The in-memory files alone, as the engine reads them in the game.
    struct Memory(MemoryFiles);

    impl eden_audio::SoundFiles for Memory {
        fn read(&mut self, file_id: u32) -> Poll<Option<std::sync::Arc<[u8]>>> {
            Poll::Ready(self.0.lock().ok().and_then(|m| m.get(&file_id).cloned()))
        }
    }

    /// An archive whose every file is [`silent_mp3`].
    struct SilentFiles;

    impl eden_audio::SoundFiles for SilentFiles {
        fn read(&mut self, _: u32) -> Poll<Option<std::sync::Arc<[u8]>>> {
            Poll::Ready(Some(std::sync::Arc::from(silent_mp3())))
        }
    }

    /// The GWToolbox voice keeps one line per speaker: a second speaker's
    /// line stops no one, the same line while it plays is kept (not
    /// restarted), another line replaces only its speaker's, and a stop is
    /// the speaker's or everyone's; the estimate is whole seconds of 16000
    /// bytes, at least 500 ms. Catches one speaker's MP3 stopping another's.
    #[test]
    #[allow(clippy::assert_is_empty, reason = "test fixtures")]
    fn each_speaker_keeps_its_own_tts_line() {
        use crate::web_feeds::host::Voice;
        let heard = Rc::new(RefCell::new(Heard::default()));
        let engine = SoundEngine::new(
            Box::new(Recorder(Rc::clone(&heard), 0)),
            Box::new(SilentFiles),
        );
        let audio = super::Audio::over(engine);
        let mp3 = |agent, key: &str| Voice::Mp3 {
            agent,
            key: key.to_owned(),
            mp3: vec![0; 40_000],
            positional: agent == 2,
        };
        let lines = |audio: &super::SharedAudio| {
            let a = audio.borrow();
            a.tts_voices
                .iter()
                .map(|v| (v.agent, v.key.clone(), v.started))
                .collect::<Vec<_>>()
        };
        let log = audio
            .borrow_mut()
            .tts(&[mp3(1, "a"), mp3(2, "b")], |_| Some([1.0, 2.0, 3.0]));
        assert_eq!(
            log.first().map(String::as_str),
            Some("Playing audio file: a (estimated duration: 2000ms)")
        );
        let first = lines(&audio);
        assert_eq!(first.len(), 2, "two speakers");
        audio.borrow_mut().tts(&[mp3(1, "a")], |_| None);
        assert_eq!(lines(&audio), first, "the same line kept");
        audio.borrow_mut().tts(&[mp3(1, "c")], |_| None);
        let keys: Vec<_> = lines(&audio).into_iter().map(|l| (l.0, l.1)).collect();
        assert_eq!(keys, [(2, "b".to_owned()), (1, "c".to_owned())]);
        audio.borrow_mut().tts(&[Voice::StopMp3(Some(2))], |_| None);
        assert_eq!(lines(&audio).len(), 1);
        audio.borrow_mut().tts(&[Voice::StopMp3(None)], |_| None);
        assert!(lines(&audio).is_empty());
        assert_eq!(super::tts_duration(40_000), Duration::from_secs(2));
        assert_eq!(super::tts_duration(100), Duration::from_millis(500));
    }

    /// A finished GWToolbox voice line leaves nothing in the engine under its
    /// one-off id: not the decoded buffer the decode worker files after the
    /// play, nor a failed decode's not-found mark. Catches a line's id
    /// forgotten before its decode lands, so the buffer sits in the cache until
    /// evicted.
    #[test]
    fn a_finished_tts_line_leaves_nothing_in_the_engine() {
        use crate::web_feeds::host::Voice;
        let heard = Rc::new(RefCell::new(Heard::default()));
        let memory = MemoryFiles::default();
        let engine = SoundEngine::new(
            Box::new(Recorder(Rc::clone(&heard), 0)),
            Box::new(Memory(std::sync::Arc::clone(&memory))),
        );
        let audio = Rc::new(RefCell::new(super::Audio::hosting(
            Some(engine),
            Vec::new(),
            super::MusicDirector::default(),
            memory,
        )));
        let silent = silent_mp3();
        let line = |agent, mp3: &Vec<u8>| Voice::Mp3 {
            agent,
            key: format!("line-{agent}"),
            mp3: mp3.clone(),
            positional: false,
        };
        // One line that decodes, one that does not.
        let ids = [super::MEMORY_FILE_BASE, super::MEMORY_FILE_BASE + 1];
        audio
            .borrow_mut()
            .tts(&[line(1, &silent), line(2, &vec![0; 8_000])], |_| None);
        audio.borrow_mut().tts(&[Voice::StopMp3(None)], |_| None);
        let held = |audio: &super::SharedAudio| {
            let a = audio.borrow();
            let engine = a.engine.as_ref().expect("an engine");
            ids.iter().filter(|&&id| engine.holds_file(id)).count()
        };
        let deadline = Instant::now() + Duration::from_secs(5);
        while held(&audio) > 0 && Instant::now() < deadline {
            std::thread::sleep(Duration::from_millis(10));
            let mut a = audio.borrow_mut();
            if let Some(engine) = a.engine.as_mut() {
                engine.update();
            }
            a.tts_swept = None;
            drop(a);
            audio.borrow_mut().tts(&[], |_| None);
        }
        assert_eq!(held(&audio), 0, "a finished line's id still held");
    }

    /// Bytes that do not decode give no track, so the
    /// worker sends an empty one and the mouth holds.
    #[test]
    fn an_undecodable_voice_has_no_lip_sync_track() {
        assert_eq!(super::lip_sync_track(&[]), None);
        assert_eq!(super::lip_sync_track(&[0x12, 0x34, 0x56]), None);
    }

    /// A scripted archive: what each file answers now, "no such file" for the
    /// rest.
    #[derive(Clone, Default)]
    struct Arriving(Rc<RefCell<std::collections::BTreeMap<u32, FileAnswer>>>);

    type FileAnswer = Poll<Option<std::sync::Arc<[u8]>>>;

    impl Arriving {
        fn put(&self, file: u32, answer: FileAnswer) {
            self.0.borrow_mut().insert(file, answer);
        }
    }

    impl eden_audio::SoundFiles for Arriving {
        fn read(&mut self, file_id: u32) -> FileAnswer {
            let held = self.0.borrow().get(&file_id).cloned();
            held.unwrap_or(Poll::Ready(None))
        }
    }

    /// A host over [`Arriving`].
    fn arriving() -> (super::Audio, Arriving, Rc<RefCell<Heard>>) {
        let files = Arriving::default();
        let (audio, heard) = host(Box::new(files.clone()));
        (audio, files, heard)
    }

    /// A host over `files`.
    fn host(files: Box<dyn eden_audio::SoundFiles>) -> (super::Audio, Rc<RefCell<Heard>>) {
        let heard = Rc::new(RefCell::new(Heard::default()));
        let engine = SoundEngine::new(Box::new(Recorder(Rc::clone(&heard), 0)), files);
        let audio = super::Audio::hosting(
            Some(engine),
            Vec::new(),
            super::MusicDirector::default(),
            MemoryFiles::default(),
        );
        (audio, heard)
    }

    /// Screen frames until `count` voices have started (5 s at most), and one
    /// more.
    fn screens_until(audio: &mut super::Audio, heard: &RefCell<Heard>, count: usize) {
        let (began, most) = (Instant::now(), Duration::from_secs(5));
        while heard.borrow().starts.len() < count && began.elapsed() < most {
            std::thread::sleep(Duration::from_millis(5));
            audio.screens_frame([], true);
        }
        audio.screens_frame([], true);
        assert_eq!(heard.borrow().starts.len(), count);
    }

    /// The pregame's ambience and music each start when their file comes,
    /// not with the first frame, and once. Catches a first frame that waits for
    /// the network, or a scene left silent because its ambience was asked for
    /// too early.
    #[test]
    fn the_pregame_scene_plays_as_its_files_come() {
        let (mut audio, files, heard) = arriving();
        let (ambience, music) = (super::SCENE_AMBIENCE.0, super::SCENE_MUSIC.0);
        files.put(ambience, Poll::Pending);
        files.put(music, Poll::Pending);
        audio.screens_frame([], true);
        assert_eq!(audio.scene, super::Scene::Off);
        let silent = eden_audio::SoundFiles::read(&mut SilentFiles, 0);
        files.put(ambience, silent.clone());
        audio.screens_frame([], true);
        assert_eq!(audio.scene, super::Scene::Ambience);
        files.put(music, silent);
        audio.screens_frame([], true);
        assert_eq!(audio.scene, super::Scene::Both);
        screens_until(&mut audio, &heard, 2);
    }

    /// The pregame's ambience, its music and a click of the first frame all
    /// start with a category table that takes over half a second. Catches a
    /// pregame that stays without its ambience, or a login screen without its
    /// clicks, because the table was slow.
    #[test]
    fn the_pregame_loses_nothing_to_a_slow_category_table() {
        const CLICK: u32 = 79;
        const TABLE: u32 = eden_assets::sound::category::CATEGORY_FILE_ID;
        let files = Arriving::default();
        files.put(TABLE, Poll::Pending);
        for file in [CLICK, super::SCENE_AMBIENCE.0, super::SCENE_MUSIC.0] {
            files.put(file, eden_audio::SoundFiles::read(&mut SilentFiles, 0));
        }
        let (mut audio, heard) = host(Box::new(files.clone()));
        audio.screens_frame([super::UiSound { file_id: CLICK }], true);
        let late = Duration::from_millis(u64::from(eden_audio::engine::LATE_MS) + 100);
        let began = Instant::now();
        while began.elapsed() < late {
            std::thread::sleep(Duration::from_millis(20));
            audio.screens_frame([], true);
        }
        assert!(heard.borrow().starts.is_empty(), "no table yet");
        files.put(TABLE, Poll::Ready(None));
        screens_until(&mut audio, &heard, 3);
    }

    /// A pregame ambience that this machine has and cannot read is skipped,
    /// and the music plays. Catches one damaged file that keeps the login
    /// screen silent.
    #[test]
    fn a_damaged_ambience_does_not_hold_the_music() {
        use eden_store::{
            Asset, AssetSource, BoxFuture, Completion, FetchRequest, Presence, Provenance,
            StoreError, Verification,
        };

        /// Every file here is silent but the ambience, which will not read.
        #[derive(Debug)]
        struct Damaged;
        impl AssetSource for Damaged {
            fn name(&self) -> &'static str {
                "damaged"
            }
            fn fetch(&self, req: FetchRequest) -> BoxFuture<'_, Result<Asset, StoreError>> {
                Box::pin(async move {
                    let bytes = if req.id.raw() == u64::from(super::SCENE_AMBIENCE.0) {
                        None
                    } else {
                        match eden_audio::SoundFiles::read(&mut SilentFiles, 0) {
                            Poll::Ready(bytes) => bytes,
                            Poll::Pending => None,
                        }
                    };
                    bytes
                        .map(|bytes| Asset {
                            id: req.id,
                            bytes,
                            provenance: Provenance::Fixture,
                            verification: Verification::Unchecked,
                        })
                        .ok_or(StoreError::Unavailable { origin: "damaged" })
                })
            }
            fn probe(&self, _: eden_core::AssetId) -> Presence {
                Presence::Present
            }
            fn fetch_many(
                &self,
                _: Vec<eden_core::AssetId>,
                _: std::sync::mpsc::SyncSender<Completion>,
            ) -> BoxFuture<'_, ()> {
                Box::pin(async {})
            }
        }

        let source = std::sync::Arc::new(Damaged);
        let files = eden_client::sound_files::SoundFiles::open_source(source);
        let (mut audio, heard) = host(Box::new(DatFiles(files, MemoryFiles::default())));
        screens_until(&mut audio, &heard, 1);
        assert_eq!(audio.scene, super::Scene::Both);
    }

    /// A map whose file is on its way has no selectors yet and gets them the
    /// frame it comes. Catches a map change that waits for the network, or one
    /// that takes "not yet" for a map without sound.
    #[test]
    fn a_map_gets_its_sounds_when_its_file_comes() {
        const MAP: u32 = 77;
        let (mut audio, files, _) = arriving();
        files.put(MAP, Poll::Pending);
        let frame = |audio: &mut super::Audio| {
            audio.world_frame(None, true, (Some(MAP), None), None, &[], &[], &[], None);
            audio
                .map
                .as_ref()
                .map(|(id, selectors)| (*id, selectors.is_some()))
        };
        assert_eq!(frame(&mut audio), Some((MAP, false)));
        assert_eq!(frame(&mut audio), Some((MAP, false)));
        files.put(MAP, Poll::Ready(None));
        assert_eq!(frame(&mut audio), Some((MAP, true)));
    }

    /// A speaker whose voice file is on its way keeps its lip sync waiting;
    /// the analysis starts once the file comes. Catches a mouth that never
    /// moves on the first hearing of a line.
    #[test]
    fn lip_sync_waits_for_the_voice_file() {
        const VOICE: u32 = 78;
        let (mut audio, files, _) = arriving();
        files.put(VOICE, Poll::Pending);
        audio.cinematic(&[crate::world_ui::cinematic::CineAudio::Play {
            file: VOICE,
            flags: eden_audio::SoundType::Dialog as u32,
            volume: None,
            speaker: Some(3),
            at: None,
        }]);
        let _ = audio.take_lip_sync();
        let state = |audio: &super::Audio| {
            let [voice] = &audio.lip_voices[..] else {
                panic!("one speaker");
            };
            (voice.unread, voice.pending.is_some())
        };
        assert_eq!(state(&audio), (Some(VOICE), false));
        files.put(VOICE, eden_audio::SoundFiles::read(&mut SilentFiles, 0));
        audio.lip_sync_update();
        assert_eq!(state(&audio).0, None, "the analysis runs");
    }

    /// With the client's default options (Environmental effects on) and the
    /// top sound quality, a 3-D voice is tested against the map's sight: the
    /// host hands the sight to the engine, gated by nothing but that box.
    /// Catches a second, Eden-only switch that keeps occlusion off by default.
    #[test]
    fn client_defaults_test_a_three_d_voice_against_the_maps_sight() {
        /// A clear sight that counts its rays.
        struct Counted(u32);
        impl eden_audio::occlusion::SightRay for Counted {
            fn hit_fraction(
                &mut self,
                _: eden_audio::Vec3,
                _: eden_audio::Vec3,
                _: u32,
            ) -> Option<f32> {
                self.0 = self.0.saturating_add(1);
                None
            }
        }
        let memory = MemoryFiles::default();
        let engine = SoundEngine::new(
            Box::new(Recorder(Rc::new(RefCell::new(Heard::default())), 0)),
            Box::new(Memory(std::sync::Arc::clone(&memory))),
        );
        let mut audio = super::Audio::hosting(
            Some(engine),
            Vec::new(),
            super::MusicDirector::default(),
            std::sync::Arc::clone(&memory),
        );
        // No prefs file: the client's defaults, then the top sound quality
        // (the default 2 casts no ray: `eden_audio::occlusion::MIN_QUALITY`).
        audio.apply_prefs();
        let id = super::MEMORY_FILE_BASE;
        memory
            .lock()
            .expect("the memory files")
            .insert(id, std::sync::Arc::from(silent_mp3()));
        let engine = audio.engine.as_mut().expect("an engine");
        engine.set_quality(4);
        engine.set_listener(Some(eden_audio::listener::Listener {
            position: eden_audio::Vec3::new(0.0, 0.0, 0.0),
            direction: eden_audio::Vec3::new(1.0, 0.0, 0.0),
        }));
        let far = eden_audio::Vec3::new(1000.0, 0.0, 0.0);
        assert!(engine.play_3d(id, 0, far, 0.0).is_some(), "the voice plays");
        let mut sight = Counted(0);
        let deadline = Instant::now() + Duration::from_secs(5);
        while sight.0 == 0 && Instant::now() < deadline {
            audio.update_occluded(true, Some(&mut sight));
            std::thread::sleep(Duration::from_millis(10));
        }
        assert!(sight.0 > 0, "no sight ray for a 3-D voice on the defaults");
    }

    /// A clear line of sight: EAX on, nothing occludes.
    struct ClearSight;

    impl eden_audio::occlusion::SightRay for ClearSight {
        fn hit_fraction(
            &mut self,
            _: eden_audio::Vec3,
            _: eden_audio::Vec3,
            _: u32,
        ) -> Option<f32> {
            None
        }
    }

    /// The listener reverb in force on real maps: each map's ambience selectors
    /// at a spot (its first ambience region's centre, then far from every
    /// region: the global ambience), the engine updated with EAX on until it
    /// has a reverb source, at most 3 s, until one spot has one. With
    /// `EDEN_REVERB_MAPS` (map file ids, comma separated; default two caves and
    /// two open maps) every spot of the named maps runs the 3 s and prints the
    /// reverb sources' presets and the listener. Retail-gated
    /// (`EDEN_GAME_DAT`).
    #[test]
    #[allow(clippy::similar_names, reason = "test fixtures")]
    fn the_listener_reverb_in_force_on_real_maps() {
        let Ok(dat) = std::env::var(crate::GAME_DAT_ENV) else {
            eprintln!("skipped: no {}", crate::GAME_DAT_ENV);
            return;
        };
        let named = std::env::var("EDEN_REVERB_MAPS").ok();
        let in_full = named.is_some();
        let maps: Vec<u32> = named
            .unwrap_or_else(|| "215315,12040,51060,10682".to_owned())
            .split(',')
            .filter_map(|m| m.trim().parse().ok())
            .collect();
        let mut sourced = 0;
        for map in maps {
            let spots = {
                let files = eden_client::sound_files::SoundFiles::open(Path::new(&dat))
                    .expect("the archive opens");
                let heard = Rc::new(RefCell::new(Heard::default()));
                let mut engine = SoundEngine::new(
                    Box::new(Recorder(Rc::clone(&heard), 0)),
                    Box::new(DatFiles(files, MemoryFiles::default())),
                );
                let Poll::Ready(data) = super::load_map_sound(&mut engine, map) else {
                    panic!("map {map}: the archive answers at once");
                };
                let region = data
                    .regions
                    .iter()
                    .find(|r| r.ambience.is_some())
                    .map(|r| (r.x, r.y));
                [region, Some((1.0e7, 1.0e7))]
            };
            for (label, spot) in ["region", "global"].into_iter().zip(spots) {
                let Some((x, y)) = spot else { continue };
                let files = eden_client::sound_files::SoundFiles::open(Path::new(&dat))
                    .expect("the archive opens");
                let heard = Rc::new(RefCell::new(Heard::default()));
                let mut engine = SoundEngine::new(
                    Box::new(Recorder(Rc::clone(&heard), 0)),
                    Box::new(DatFiles(files, MemoryFiles::default())),
                );
                let Poll::Ready(data) = super::load_map_sound(&mut engine, map) else {
                    panic!("map {map}: the archive answers at once");
                };
                let mut sound = eden_audio::map_sound::MapSound::new(data);
                let began = Instant::now();
                while began.elapsed() < Duration::from_secs(3)
                    && (in_full || engine.listener_reverb().sources().is_empty())
                {
                    sound.update(&mut engine, x, y);
                    engine.update_occluded(Some(&mut ClearSight));
                    std::thread::sleep(Duration::from_millis(20));
                }
                let reverb = engine.listener_reverb();
                let sources = reverb.sources().len();
                sourced += usize::from(sources > 0);
                let l = reverb.current();
                eprintln!(
                    "map {map} {label} at ({x:.0}, {y:.0}): {sources} reverb sources; listener \
                     room {} mB, decay {:.2} s, reflections {} mB, reverb {} mB, diffusion {:.2}",
                    l.room, l.decay_time, l.reflections, l.reverb, l.diffusion
                );
                let named: Vec<_> = (0..reverb.presets().len())
                    .filter(|&i| reverb.presets().get(i) == Some(l))
                    .filter_map(|i| reverb.presets().name(i))
                    .collect();
                eprintln!("  the listener is preset {named:?}");
                if sourced > 0 && !in_full {
                    break;
                }
            }
            if sourced > 0 && !in_full {
                break;
            }
        }
        assert!(sourced > 0, "some map's ambience sets a reverb preset");
    }

    /// The voices' start volumes of the Audio Settings' Play of `file` with
    /// the listener at `at`, and whether it still plays 0.3 s after the first
    /// started (waited for 1.5 s at most).
    fn preview_volumes(dat: &str, file: u32, at: eden_audio::Vec3) -> (Vec<i32>, bool) {
        let files =
            eden_client::sound_files::SoundFiles::open(Path::new(dat)).expect("the archive opens");
        let heard = Rc::new(RefCell::new(Heard::default()));
        let mut engine = SoundEngine::new(
            Box::new(Recorder(Rc::clone(&heard), 0)),
            Box::new(DatFiles(files, MemoryFiles::default())),
        );
        let target = eden_audio::Vec3::new(at.x, at.y + 300.0, at.z + 300.0);
        engine.set_listener(Some(eden_audio::listener::Listener::from_camera(
            at, target,
        )));
        let handle = engine.play_preview(file).expect("a handle");
        let asked = Instant::now();
        while heard.borrow().starts.is_empty() && asked.elapsed() < Duration::from_millis(1500) {
            engine.update();
            std::thread::sleep(Duration::from_millis(10));
        }
        let began = Instant::now();
        while began.elapsed() < Duration::from_millis(300) {
            engine.update();
            std::thread::sleep(Duration::from_millis(10));
        }
        let starts = heard
            .borrow()
            .starts
            .iter()
            .map(|s| s.1.millibels)
            .collect();
        (starts, engine.is_playing(handle))
    }

    /// A silent Play: the files are sound scripts whose category is 3-D, so
    /// their voices are positional at the play's position. The preview's voices
    /// start, keep playing, and start within 20 dB as loud with the listener
    /// far from the world origin as with it at the origin. Retail-gated
    /// (`EDEN_GAME_DAT`); prints the numbers. Fails when the play is at the
    /// origin (-67 dB far away, -32 dB at the origin).
    #[test]
    fn a_preview_of_a_3d_script_is_not_far_away() {
        let Ok(dat) = std::env::var(crate::GAME_DAT_ENV) else {
            eprintln!("skipped: no {}", crate::GAME_DAT_ENV);
            return;
        };
        for file in [277_550, 85_833] {
            let near = preview_volumes(&dat, file, eden_audio::Vec3::ZERO);
            let far = preview_volumes(&dat, file, eden_audio::Vec3::new(-2642.0, -8339.0, -900.0));
            eprintln!("{file}: at the origin {near:?}, far away {far:?}");
            assert!(
                !near.0.is_empty() && !far.0.is_empty(),
                "{file}: a voice starts"
            );
            assert!(near.1 && far.1, "{file}: still playing");
            // The scripts pick a random volume per play (about 11 dB apart
            // over two plays here); the distance loss was over 30 dB.
            let quietest = far.0.iter().min().copied().unwrap_or(i32::MIN);
            let loudest = near.0.iter().max().copied().unwrap_or(i32::MAX);
            assert!(
                quietest > loudest.saturating_sub(2000),
                "{file}: far away {quietest} mB, at the origin {loudest} mB"
            );
        }
    }
}
