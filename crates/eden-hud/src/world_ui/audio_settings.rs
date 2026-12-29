//! GWToolbox's Audio Settings
//! (`Modules/AudioSettings.cpp`, `eden_audio::block`) in the world.
//! **OURS**; nothing is sent.
//!
//! - **The rule** is GWToolbox's only audio rule: a sound in the blocked
//!   list is not played (`PlayAudioInternal`). The list starts empty, so
//!   nothing changes until the player blocks a sound. The client's own
//!   "mute in the background" is already in Eden's Sound options
//!   (`crate::audio`); GWToolbox adds no minimise or background rule of its own
//!   (`AudioSettings.cpp`, `GameSettings.cpp` `DrawAudioSettings` 1268–1276
//!   only opens the client's dev window).
//! - **The window** (`EdenAudioWindow`, hidden by default,
//!   `eden_ui::game::audio_window`): "Blocked In-Game Sounds" with a row per
//!   file, then "In-Game Sound Log" with "Clear Logged Sounds" and a row per
//!   file played since the window opened (GWToolbox logs while its header is
//!   open and clears the log when it closes, 353–363). A row's "Block" box
//!   blocks or unblocks its file; its
//!   Play plays the file (blocked or not, not logged) and Stop stops it. A
//!   sound is its file id (GWToolbox: the file hash as text).
//! - **The file**: `AudioSettings/blocked_sounds.txt` under Eden's local
//!   data directory: [`HEADER`], then one decimal file id
//!   a line (GWToolbox's `blocked_sounds` setting). At most [`MAX_BLOCKED`]
//!   ids and [`MAX_FILE_BYTES`] bytes are read; a line that does not parse
//!   is skipped; another header is refused. A test build touches no file.
//!
//! Eden-original glue; the rule is `eden_audio::block`'s.

use std::collections::BTreeSet;
use std::path::PathBuf;
use std::task::Poll;

use eden_client::options::{EdenPref, PrefId};
use eden_ui::game::audio_window::{AudioAction, AudioView, AudioWindow};
use eden_ui::game::{Notify, Tree};

use super::account_inv::root;
use eden_base::saved_file::Held;

use eden_base::saved_file::Saved;

use eden_base::saved_file::write;

/// The directory's name in Eden's local data directory.
pub const DIR: &str = "AudioSettings";
/// The file's name.
const FILE: &str = "blocked_sounds.txt";
/// The file's first line.
pub const HEADER: &str = "eden-blocked-sounds 1";
/// The most ids kept.
pub const MAX_BLOCKED: usize = 4096;
/// The most bytes read.
pub const MAX_FILE_BYTES: u64 = 64 << 10;

/// `text` as a blocked list; `None` for another header.
pub fn decode(text: &str) -> Option<BTreeSet<u32>> {
    let mut lines = text.lines();
    if lines.next().map(str::trim_end) != Some(HEADER) {
        return None;
    }
    Some(
        lines
            .filter_map(|l| l.trim().parse::<u32>().ok())
            .take(MAX_BLOCKED)
            .collect(),
    )
}

/// [`decode`] for the file's load.
fn decode_file(text: &str) -> Result<BTreeSet<u32>, &'static str> {
    decode(text).ok_or("not a blocked-sounds file")
}

/// The list as the file's text.
pub fn encode(blocked: &BTreeSet<u32>) -> String {
    let mut out = format!("{HEADER}\n");
    for id in blocked {
        out.push_str(&id.to_string());
        out.push('\n');
    }
    out
}

/// What the window asks of the program's sound (`crate::audio::Audio`).
pub trait PreviewAudio {
    /// Play: the file's voice, `None` without an engine or a voice.
    fn preview(&mut self, file_id: u32) -> Option<eden_audio::SoundHandle>;
    /// Stop.
    fn stop_preview(&mut self, handle: eden_audio::SoundHandle);
    /// Whether its voice still plays.
    fn preview_playing(&self, handle: eden_audio::SoundHandle) -> bool;
    /// A file of the game data, read through the engine's archive.
    fn read_file(&mut self, file_id: u32) -> Poll<Option<std::sync::Arc<[u8]>>>;
    /// The engine's blocked sounds and log; `None` without an engine.
    fn sound_block(&mut self) -> Option<&mut eden_audio::block::SoundBlock>;
}

/// The program's sound, as the window is handed it.
pub type Sound = std::cell::RefCell<dyn PreviewAudio>;

/// The window's state.
#[derive(Debug, Default)]
#[allow(clippy::struct_excessive_bools, reason = "independent host switches")]
pub struct AudioHost {
    /// The blocked files; `None` until the file was read.
    pub blocked: Option<BTreeSet<u32>>,
    /// Whether the file did not read: then not saved over.
    held: Held,
    /// The engine needs the list again.
    pub push: bool,
    /// The log since the window opened (the engine's).
    logged: Vec<u32>,
    /// "Clear Logged Sounds" pressed, for the engine.
    clear: bool,
    pub window: Option<AudioWindow>,
    /// The window's clicks since the last frame.
    pub actions: Vec<AudioAction>,
    /// The file a Play started and its voice (`None` in a shot or without
    /// an engine: shown playing until Stop).
    playing: Option<(u32, Option<eden_audio::SoundHandle>)>,
    closed: bool,
    shot: bool,
    /// The resized shot page: the grip and an edge dragged once it opens.
    pub(super) shot_drag: bool,
    /// The Auto Size shot pages: the window fitted to its rows each frame.
    pub(super) shot_auto: bool,
    /// What the last write would have written (a test build's disk).
    #[cfg(test)]
    written: Option<String>,
}

/// The file's path; `None` in a test build.
fn path() -> Option<PathBuf> {
    root(DIR).map(|r| r.join(FILE))
}

impl AudioHost {
    /// The list, read once.
    fn blocked(&mut self) -> &mut BTreeSet<u32> {
        self.blocked.get_or_insert_with(|| {
            self.push = true;
            path()
                .and_then(|p| self.held.load(&p, MAX_FILE_BYTES, decode_file))
                .unwrap_or_default()
        })
    }

    /// The list to its file.
    fn save(&mut self) {
        if let Some(p) = path() {
            match self.held.before_save(&p, MAX_FILE_BYTES, decode_file) {
                Saved::Unreadable(_) => return,
                // Once a held file reads, its sounds come in beside this
                // session's.
                Saved::Loaded(on_disk) => {
                    self.blocked().extend(on_disk);
                    self.push = true;
                }
                Saved::Absent => {}
            }
        }
        let text = encode(self.blocked());
        #[cfg(test)]
        {
            self.written = Some(text.clone());
        }
        if let Some(p) = path() {
            write(&p, &text);
        }
    }

    /// The shot page: invented blocked and logged files, the window open.
    pub fn open_shot(&mut self) {
        self.blocked = Some([4_242, 31_337].into());
        self.logged = vec![96_693, 31_337, 134_812];
        self.playing = Some((96_693, None));
        self.shot = true;
    }

    /// The Auto Size shot pages: [`Self::open_shot`] with `extra` more
    /// logged files.
    pub fn open_auto_shot(&mut self, extra: u32) {
        self.open_shot();
        self.logged
            .extend(200_001..=200_000_u32.saturating_add(extra));
        self.shot_auto = true;
    }

    /// Closes the window (a shot page's reset).
    pub fn close(&mut self, tree: &mut Tree) {
        self.shot = false;
        self.shot_auto = false;
        if let Some(w) = self.window.take() {
            w.close(tree);
        }
    }

    /// What the window shows.
    pub fn view(&mut self) -> AudioView {
        let blocked = self.blocked().clone();
        AudioView {
            blocked: blocked.iter().copied().collect(),
            logged: self
                .logged
                .iter()
                .map(|&id| (id, blocked.contains(&id)))
                .collect(),
            playing: self.playing.map(|(id, _)| id),
        }
    }

    /// A file blocked (`on`) or freed, the list saved.
    fn set_blocked(&mut self, id: u32, on: bool) {
        let b = self.blocked();
        let changed = if on {
            b.len() < MAX_BLOCKED && b.insert(id)
        } else {
            b.remove(&id)
        };
        if changed {
            self.push = true;
            self.save();
        }
    }

    /// The window's clicks: a box, Play / Stop through `audio`, Clear.
    fn act(&mut self, audio: Option<&Sound>) {
        let mut engine = audio.and_then(|a| a.try_borrow_mut().ok());
        for action in std::mem::take(&mut self.actions) {
            match action {
                AudioAction::Block(id, on) => self.set_blocked(id, on),
                AudioAction::Play(_) | AudioAction::Stop => {
                    if let (Some((_, Some(h))), Some(e)) = (self.playing.take(), engine.as_mut()) {
                        e.stop_preview(h);
                    }
                    if let AudioAction::Play(id) = action {
                        if engine.is_none() && !self.shot {
                            eden_base::report(&format_args!(
                                "audio settings: Play {id}: no audio to reach (none here, or busy)"
                            ));
                        }
                        let handle = engine.as_mut().and_then(|e| e.preview(id));
                        self.playing = Some((id, handle));
                    }
                }
                AudioAction::Clear => {
                    self.logged.clear();
                    self.clear = true;
                }
                AudioAction::Closed => {}
            }
        }
        // A voice that ended frees its Stop.
        if let (Some((_, Some(h))), Some(e)) = (self.playing, engine.as_ref())
            && !e.preview_playing(h)
        {
            self.playing = None;
        }
    }

    /// The engine's side: the list when it changed, the log on while the
    /// window is open, a clear; the log read back.
    fn sync(&mut self, block: &mut eden_audio::block::SoundBlock, open: bool) {
        if std::mem::take(&mut self.push) {
            block.set_blocked(self.blocked().clone());
        }
        block.set_log(open);
        if std::mem::take(&mut self.clear) {
            block.clear_log();
        }
        // Not the in-memory files (a voice line's MP3, `crate::audio`): each
        // is held only while its line starts, so Play could not find it.
        let archive = |id: &&u32| **id < eden_base::world_types::MEMORY_FILE_BASE;
        if open && !block.logged().iter().filter(archive).eq(self.logged.iter()) {
            self.logged = block.logged().iter().filter(archive).copied().collect();
        }
    }
}

/// The resized shot page's grip drag, units (width, height).
const SHOT_GRIP_DRAG: [f32; 2] = [60.0, 80.0];
/// Its left-edge drag outward, units.
const SHOT_EDGE_DRAG: f32 = 40.0;

/// A press at `from`, a move to `to` and a release (device px).
fn pointer_drag(tree: &mut Tree, from: [f32; 2], to: [f32; 2]) {
    use eden_ui::game::GameInput;
    tree.input(GameInput::PointerMoved(from));
    tree.input(GameInput::PointerButton {
        pos: from,
        primary: true,
        pressed: true,
    });
    tree.input(GameInput::PointerMoved(to));
    tree.input(GameInput::PointerButton {
        pos: to,
        primary: true,
        pressed: false,
    });
    tree.input(GameInput::PointerLeft);
}

/// Window `id`'s grip dragged by [`SHOT_GRIP_DRAG`], then its left edge
/// out by [`SHOT_EDGE_DRAG`], from its default size (not a size an earlier
/// pass's drag saved).
fn shot_drags(tree: &mut Tree, id: eden_ui::game::FrameId) {
    tree.reset_window(eden_ui::game::toolbox::key::AUDIO);
    let k = tree.scale().px_per_unit;
    let Some(r) = tree.rect(id) else { return };
    let grip = [(r.right() - 4.0) * k, (r.bottom() - 4.0) * k];
    let [dw, dh] = SHOT_GRIP_DRAG;
    pointer_drag(tree, grip, [grip[0] + dw * k, grip[1] + dh * k]);
    let Some(r) = tree.rect(id) else { return };
    let edge = [(r.x + 2.0) * k, (r.y + r.h * 0.5) * k];
    pointer_drag(tree, edge, [edge[0] - SHOT_EDGE_DRAG * k, edge[1]]);
}

impl super::WorldUi {
    /// The shot pass: the window's page only; on the resized page, once
    /// open, its grip and then its left edge dragged with the pointer.
    pub(super) fn audio_shot(&mut self, tree: &mut Tree) {
        if !self.audio_settings.shot {
            return;
        }
        self.audio_frame(tree, None);
        if let Some(w) = self.audio_settings.window.as_ref()
            && std::mem::take(&mut self.audio_settings.shot_drag)
        {
            shot_drags(tree, w.window);
        }
        if self.audio_settings.shot_auto {
            use eden_client::options::toolbox_window as f;
            use eden_ui::game::toolbox::{apply_layout, key, slot_of};
            let audio = slot_of(key::AUDIO);
            apply_layout(tree, |p| match p {
                PrefId::ToolboxWindow(slot, f::AUTO_SIZE) if Some(slot) == audio => 1,
                PrefId::ToolboxWindow(_, at) => f::default(at).unwrap_or(0),
                _ => 0,
            });
        }
    }

    /// Each frame: the engine's list and log (`audio`, `None` without
    /// sound), the window and its clicks.
    pub fn audio_frame(&mut self, tree: &mut Tree, audio: Option<&Sound>) {
        // The Favor tracker's sound (`AudioSettings::PlaySoundFileId`).
        if let Some(file) = self.favor_sound()
            && let Some(audio) = audio
            && let Ok(mut audio) = audio.try_borrow_mut()
        {
            let _ = audio.preview(file);
        }
        // Its Options lines; the sound file is checked through the engine's
        // archive.
        let read = audio.map(|a| {
            move |file| {
                a.try_borrow_mut()
                    .map_or(Poll::Pending, |mut a| a.read_file(file))
            }
        });
        self.favor_lines(tree, read);
        self.tts_option_rows(tree);
        self.voice_log_rows(tree);
        let on = self.audio_settings.shot
            || self
                .options
                .prefs()
                .get(PrefId::Eden(EdenPref::AudioWindow))
                != 0;
        let host = &mut self.audio_settings;
        if std::mem::take(&mut host.closed) {
            host.close(tree);
            self.options
                .set_pref(PrefId::Eden(EdenPref::AudioWindow), 0);
            return;
        }
        if !host.shot
            && let Some(audio) = audio
            && let Ok(mut audio) = audio.try_borrow_mut()
            && let Some(block) = audio.sound_block()
        {
            host.sync(block, on);
        }
        if !on {
            if let Some(w) = host.window.take() {
                w.close(tree);
            }
            return;
        }
        host.act(audio);
        let view = host.view();
        match host.window.as_mut() {
            Some(w) => w.update(tree, &view),
            None => host.window = Some(AudioWindow::open(tree, &view)),
        }
    }

    /// The window's clicks and close box.
    pub(super) fn audio_notify(&mut self, n: Notify) -> bool {
        let host = &mut self.audio_settings;
        let Some(w) = host.window.as_ref() else {
            return false;
        };
        if !w.owns(n) {
            return false;
        }
        match w.notify(n) {
            Some(AudioAction::Closed) => host.closed = true,
            Some(a) => host.actions.push(a),
            None => {}
        }
        true
    }
}

#[cfg(test)]
mod tests {
    use eden_audio::block::SoundBlock;
    use eden_client::options::{EdenPref, PrefId};
    use eden_ui::game::Notify;
    use eden_ui::game::audio_window::AudioAction;

    use super::super::WorldUi;
    use super::{HEADER, decode, encode};
    use crate::world_ui::test_support::plain_1280x800 as tree;

    /// The resized shot page drags the open window's grip and then its left
    /// edge with the pointer, once: the window grows by both. Fails when the
    /// edge bands are left to the layout's mode (only the grip's growth).
    #[test]
    fn the_resized_page_drags_its_grip_and_edge() {
        let mut tree = tree();
        let mut ui = WorldUi::default();
        ui.audio_settings.open_shot();
        ui.audio_shot(&mut tree);
        let id = ui.audio_settings.window.as_ref().expect("open").window;
        let r0 = tree.rect(id).expect("open");
        ui.audio_settings.close(&mut tree);
        ui.audio_settings.open_shot();
        ui.audio_settings.shot_drag = true;
        ui.audio_shot(&mut tree);
        let id = ui.audio_settings.window.as_ref().expect("open").window;
        let r1 = tree.rect(id).expect("open");
        let [dw, dh] = super::SHOT_GRIP_DRAG;
        let edge = super::SHOT_EDGE_DRAG;
        assert!((r1.w - r0.w - dw - edge).abs() < 0.01, "{r0:?} -> {r1:?}");
        assert!((r1.h - r0.h - dh).abs() < 0.01, "{r0:?} -> {r1:?}");
        assert!((r0.x - r1.x - edge).abs() < 0.01, "{r0:?} -> {r1:?}");
        ui.audio_shot(&mut tree);
        assert_eq!(tree.rect(id), Some(r1), "dragged once");
    }

    /// Nothing is blocked and nothing logged by default (the window off);
    /// a logged sound's "Block" box blocks it in the engine and writes the
    /// list; unticked, it is freed; Play marks its row playing (no engine:
    /// no voice) and Stop clears it; the close box turns the window off.
    /// Fails when `set_blocked` does not save.
    #[test]
    fn a_box_blocks_a_logged_sound_and_nothing_by_default() {
        let mut tree = tree();
        let mut ui = WorldUi::default();
        let mut engine = SoundBlock::default();
        ui.audio_frame(&mut tree, None);
        ui.audio_settings.sync(&mut engine, false);
        assert!(engine.allows(5), "nothing blocked by default");
        assert!(engine.logged().is_empty(), "no log while shut");
        ui.options.set_pref(PrefId::Eden(EdenPref::AudioWindow), 1);
        ui.audio_settings.sync(&mut engine, true);
        assert!(engine.allows(5));
        ui.audio_settings.sync(&mut engine, true);
        ui.audio_frame(&mut tree, None);
        assert_eq!(ui.audio_settings.view().logged, vec![(5, false)]);
        ui.audio_settings.actions.push(AudioAction::Block(5, true));
        ui.audio_settings.act(None);
        ui.audio_settings.sync(&mut engine, true);
        assert!(!engine.allows(5), "blocked");
        let written = ui.audio_settings.written.take().expect("saved");
        assert_eq!(decode(&written), Some([5].into()));
        ui.audio_settings.actions.push(AudioAction::Block(5, false));
        ui.audio_settings.act(None);
        ui.audio_settings.sync(&mut engine, true);
        assert!(engine.allows(5), "unblocked");
        ui.audio_settings.actions.push(AudioAction::Play(5));
        ui.audio_settings.act(None);
        assert_eq!(ui.audio_settings.view().playing, Some(5));
        ui.audio_settings.actions.push(AudioAction::Stop);
        ui.audio_settings.act(None);
        assert_eq!(ui.audio_settings.view().playing, None);
        ui.audio_frame(&mut tree, None);
        let w = ui.audio_settings.window.as_ref().expect("open");
        assert!(ui.audio_notify(Notify::CloseClicked(w.window)));
        ui.audio_frame(&mut tree, None);
        assert_eq!(
            ui.options.prefs().get(PrefId::Eden(EdenPref::AudioWindow)),
            0
        );
    }

    /// A voice line's in-memory file (such as `0xF000000E`) is not
    /// a row of the sound log; the archive files around it are. Fails when the
    /// filter is removed (the row whose Play found no voice).
    #[test]
    fn the_sound_log_leaves_out_in_memory_files() {
        let mut ui = WorldUi::default();
        let mut engine = SoundBlock::default();
        ui.audio_settings.sync(&mut engine, true);
        let line = eden_base::world_types::MEMORY_FILE_BASE + 0xE;
        for id in [277_550, line, 85_833] {
            assert!(engine.allows(id));
        }
        ui.audio_settings.sync(&mut engine, true);
        assert_eq!(ui.audio_settings.logged, vec![277_550, 85_833]);
    }

    /// The file round-trips; another header is refused, junk skipped.
    /// Catches a partial read of another format.
    #[test]
    fn the_blocked_list_file_round_trips() {
        let list = [3, 70_000].into();
        assert_eq!(decode(&encode(&list)), Some(list));
        assert_eq!(decode("x\n1\n"), None);
        assert_eq!(decode(&format!("{HEADER}\n9\nnope\n")), Some([9].into()));
    }

    /// Catches the blocked sounds lost to a file of another version: saved over
    /// by the next block, or, once it reads, without its ids.
    ///
    /// It fails if `save` does not ask `Held`.
    #[test]
    fn an_unreadable_blocked_list_is_kept_and_taken_in_once_it_reads() {
        use super::super::account_inv::{TEST_ROOT, set_test_root};
        let dir = set_test_root("audio-held");
        let mut first = super::AudioHost::default();
        first.set_blocked(7, true);
        let path = super::path().expect("the test's");
        let good = std::fs::read(&path).expect("an absent file is created");

        let bad = b"eden-blocked-sounds 2\n5\n";
        std::fs::write(&path, bad).expect("write");
        let mut next = super::AudioHost::default();
        next.set_blocked(8, true);
        assert_eq!(std::fs::read(&path).expect("read"), bad);

        std::fs::write(&path, good).expect("write");
        next.set_blocked(9, true);
        let text = std::fs::read_to_string(&path).expect("read");
        assert_eq!(super::decode(&text), Some([7, 8, 9].into()));
        TEST_ROOT.set(None);
        let _ = std::fs::remove_dir_all(&dir);
    }
}
