//! Sounds whose file is still on its way (a player with no archive): the
//! archive is scripted, each file arrives when the test puts it there.
#![allow(
    clippy::arithmetic_side_effects,
    clippy::integer_division,
    reason = "test arithmetic on small fixtures"
)]

use std::cell::RefCell;
use std::collections::BTreeMap;
use std::rc::Rc;
use std::sync::Arc;
use std::task::Poll;
use std::time::{Duration, Instant};

use eden_assets::sound::category::{CATEGORY_FILE_ID, DEFAULT_CATEGORY_ID};
use eden_assets::sound::reverb::REVERB_FILE_ID;
use eden_assets::sound::script::{BYTECODE_CHUNK_ID, Opcode, STRING_POOL_CHUNK_ID};
use eden_math::Vec3;

use super::{Heard, Recorder, silent_mp3};
use crate::engine::{CATEGORY_HOLD_MS, Kind, LATE_MS, SoundEngine, SoundHandle};
use crate::mixer::{SoundType, range_to_millibels};
use crate::{SoundFiles, flags};

/// Files by id; `None`: there is no such file.
type Files = BTreeMap<u32, Option<Arc<[u8]>>>;

/// The files that have arrived and how often each file was asked for.
#[derive(Clone, Default)]
struct Arriving {
    here: Rc<RefCell<Files>>,
    asked: Rc<RefCell<BTreeMap<u32, u32>>>,
}

impl Arriving {
    fn put(&self, file: u32, bytes: Option<Arc<[u8]>>) {
        self.here.borrow_mut().insert(file, bytes);
    }

    fn asked(&self, file: u32) -> u32 {
        self.asked.borrow().get(&file).copied().unwrap_or(0)
    }
}

impl SoundFiles for Arriving {
    fn read(&mut self, file_id: u32) -> Poll<Option<Arc<[u8]>>> {
        *self.asked.borrow_mut().entry(file_id).or_default() += 1;
        self.here
            .borrow()
            .get(&file_id)
            .map_or(Poll::Pending, |f| Poll::Ready(f.clone()))
    }
}

/// An engine over [`Arriving`] with nothing there but "no such file" for the
/// two tables.
fn engine() -> (SoundEngine, Arriving, Rc<RefCell<Heard>>) {
    let files = Arriving::default();
    files.put(CATEGORY_FILE_ID, None);
    files.put(REVERB_FILE_ID, None);
    let (engine, heard) = engine_over(&files);
    (engine, files, heard)
}

fn engine_over(files: &Arriving) -> (SoundEngine, Rc<RefCell<Heard>>) {
    let heard = Rc::new(RefCell::new(Heard::default()));
    let engine = SoundEngine::new(
        Box::new(Recorder(Rc::clone(&heard))),
        Box::new(files.clone()),
    );
    (engine, heard)
}

/// `ms` pass for the engine.
fn pass(engine: &mut SoundEngine, ms: u32) {
    engine.origin = engine
        .origin
        .checked_sub(Duration::from_millis(ms.into()))
        .expect("the machine has been up that long");
}

/// Updates until `count` voices have started (5 s at most); the decode runs
/// on its own thread.
fn until_started(engine: &mut SoundEngine, heard: &RefCell<Heard>, count: usize) {
    let began = Instant::now();
    while heard.borrow().starts.len() < count {
        assert!(began.elapsed() < Duration::from_secs(5), "no voice starts");
        engine.update();
        std::thread::sleep(Duration::from_millis(2));
    }
}

fn waits(engine: &SoundEngine, handle: SoundHandle) -> bool {
    matches!(
        engine.sounds.get(&handle).map(|s| &s.kind),
        Some(Kind::Unread(_))
    )
}

/// A script container: `code`, its constant pool naming `file`.
fn script(file: u32, code: &[(Opcode, Option<u32>)]) -> Arc<[u8]> {
    let first = u16::try_from(file + 0xFF).expect("a small id");
    let pool: Vec<u8> = [first, 0x100, 0]
        .iter()
        .flat_map(|u| u.to_le_bytes())
        .collect();
    let mut program = Vec::new();
    for (op, literal) in code {
        program.push(op.to_byte());
        program.extend(literal.iter().flat_map(|v| v.to_le_bytes()));
    }
    let mut bytes = b"ffna\x08".to_vec();
    for (id, payload) in [(STRING_POOL_CHUNK_ID, pool), (BYTECODE_CHUNK_ID, program)] {
        bytes.extend_from_slice(&id.to_le_bytes());
        bytes.extend_from_slice(&u32::try_from(payload.len()).expect("small").to_le_bytes());
        bytes.extend_from_slice(&payload);
    }
    Arc::from(bytes)
}

/// A play of a file on its way returns a handle at once and starts nothing;
/// when the file comes the sound starts under that handle, at the volume set
/// meanwhile. One stopped before that never starts, and one whose file does
/// not exist ends, for good. Catches a play that waits, a failed first read
/// taken as "no such file", or a volume lost on the way.
#[test]
fn a_sound_waits_for_its_file_and_starts_under_its_handle() {
    let (mut engine, files, heard) = engine();
    let ambience = engine.play(7, 0).expect("a handle at once");
    let stopped = engine.play(8, 0).expect("a handle at once");
    let missing = engine.play(9, 0).expect("a handle at once");
    engine.set_sound_volume(ambience, 0.5);
    for _ in 0..3 {
        engine.update();
    }
    assert!(waits(&engine, ambience) && engine.is_playing(ambience));
    assert!(engine.holds_file(7));
    engine.stop(stopped, 0);
    assert_eq!(heard.borrow().starts, []);

    files.put(7, Some(silent_mp3()));
    files.put(8, Some(silent_mp3()));
    files.put(9, None);
    until_started(&mut engine, &heard, 1);
    assert!(engine.is_playing(ambience), "under its handle");
    let bus = engine.mixer.type_volume(SoundType::Background);
    let (_, start) = *heard.borrow().starts.first().expect("one voice");
    assert_eq!(start.millibels, bus + range_to_millibels(0.5));

    assert!(!engine.is_playing(missing));
    let asked = files.asked(9);
    assert_eq!(engine.play(9, 0), None, "no such file is final");
    assert_eq!(files.asked(9), asked, "and not asked for again");
    for _ in 0..3 {
        engine.update();
    }
    assert_eq!(heard.borrow().starts.len(), 1, "the stopped one is silent");
    assert_eq!(files.asked(8), 1 + 3, "nor asked for once stopped");
}

/// A one-shot effect or interface sound is dropped once it is [`LATE_MS`]
/// late, before its file comes or as it does; one in time starts. Ambience,
/// a loop, dialog and the Audio Settings' Play wait. Catches every step taken
/// during a long fetch heard at once when it ends, or a map's ambience lost to
/// a slow one.
#[test]
fn a_late_one_shot_is_dropped_and_the_rest_wait() {
    let (mut engine, files, heard) = engine();
    let effect = SoundType::Effects as u32;
    let one_shots = [effect, SoundType::Ui as u32].map(|f| engine.play(7, f).expect("a handle"));
    let waiting = [
        engine.play(7, SoundType::Background as u32),
        engine.play(7, SoundType::Dialog as u32),
        engine.play(7, effect | flags::LOOPING),
        engine.play_preview(7),
    ]
    .map(|h| h.expect("a handle"));
    engine.update();
    assert!(one_shots.iter().all(|&h| waits(&engine, h)), "in time yet");
    pass(&mut engine, LATE_MS + 1);
    engine.update();
    assert!(!one_shots.iter().any(|&h| engine.is_playing(h)), "too late");
    assert!(waiting.iter().all(|&h| waits(&engine, h)));

    let in_time = engine.play(7, effect).expect("a handle");
    files.put(7, Some(silent_mp3()));
    until_started(&mut engine, &heard, 5);
    assert!(engine.is_playing(in_time));
    assert!(waiting.iter().all(|&h| engine.is_playing(h)));
    engine.update();
    assert_eq!(heard.borrow().starts.len(), 5);
}

/// A script on its way takes the variables and the position set meanwhile
/// and hands them over as it starts; its own voice waits for its file too,
/// and the script counts it as playing. Catches a hit's "critical" or a moving
/// model's place lost on the way.
#[test]
fn a_script_on_its_way_keeps_its_variables_and_place() {
    const KEY: u32 = 11;
    const GLOBAL: u32 = 12;
    let (mut engine, files, heard) = engine();
    let handle = engine
        .play_3d(
            5,
            SoundType::Effects as u32 | flags::MOVABLE,
            Vec3::ZERO,
            0.0,
        )
        .expect("a handle");
    engine.set_script_var(handle, KEY, 42);
    let place = Vec3::new(1.0, 2.0, 3.0);
    engine.set_position(handle, place);
    // global[GLOBAL] = own[KEY]; play the pool's file; wait for it.
    let code = [
        (Opcode::PushImm, Some(KEY)),
        (Opcode::GetKeyVal, None),
        (Opcode::PushImm, Some(GLOBAL)),
        (Opcode::SetGlobalVar, None),
        (Opcode::PushImm, Some(0)),
        (Opcode::Play, None),
        (Opcode::WaitPlayback, None),
    ];
    files.put(5, Some(script(7, &code)));
    engine.update();
    assert_eq!(engine.global(GLOBAL), 42);
    let Some(Kind::Script(running)) = engine.sounds.get(&handle).map(|s| &s.kind) else {
        panic!("the script runs under its handle");
    };
    assert_eq!(running.ctx.position(), [1.0, 2.0, 3.0]);
    let [child] = running.children[..] else {
        panic!("one voice");
    };
    assert!(waits(&engine, child), "its file is asked for only now");

    files.put(7, Some(silent_mp3()));
    until_started(&mut engine, &heard, 1);
    assert!(engine.is_playing(handle) && engine.is_playing(child));
}

/// The category table may come after the engine starts: its caps then hold,
/// and a sound that waited for its file starts no sooner than the table (a
/// script reads its voices' bus there), but not past [`CATEGORY_HOLD_MS`].
/// Catches a first ambience started on the wrong bus, a table that never
/// arrives keeping the game silent, or one that arrives unused.
#[test]
fn a_category_table_on_its_way_is_waited_for_and_used() {
    let files = Arriving::default();
    let (mut engine, heard) = engine_over(&files);
    let first = engine.play(7, 0).expect("a handle");
    files.put(7, Some(silent_mp3()));
    engine.update();
    let second = engine.play(7, 0).expect("a handle");
    assert!(
        waits(&engine, first) && waits(&engine, second),
        "no table yet"
    );
    engine.stop(second, 0);
    pass(&mut engine, CATEGORY_HOLD_MS);
    until_started(&mut engine, &heard, 1);

    let table = b"[default]\r\nVolume=-300\r\nMinSounds=2\r\nMaxSounds=2\r\n";
    files.put(CATEGORY_FILE_ID, Some(Arc::from(&table[..])));
    files.put(REVERB_FILE_ID, None);
    engine.update();
    assert!(!engine.categories_due && !engine.presets_due);
    let asked = files.asked(CATEGORY_FILE_ID);
    // set the script's category; play the pool's file.
    let code = [
        (Opcode::PushImm, Some(DEFAULT_CATEGORY_ID)),
        (Opcode::SetCategory, None),
        (Opcode::PushImm, Some(0)),
        (Opcode::Play, None),
        (Opcode::WaitPlayback, None),
    ];
    files.put(5, Some(script(7, &code)));
    engine.play(5, 0).expect("a handle");
    until_started(&mut engine, &heard, 2);
    assert_eq!(files.asked(CATEGORY_FILE_ID), asked, "read once");
    let started = heard.borrow().starts.last().map(|(_, s)| s.millibels);
    let bus = engine.mixer.type_volume(SoundType::Background);
    assert_eq!(started, Some(bus - 300), "the category's volume");
    assert_eq!(engine.play(7, 0), None, "two live voices are the cap");
}

/// The wait for the category table is not lateness: a one-shot whose file is
/// here, or came within [`LATE_MS`], starts with the table however long that
/// takes; one whose own file is late is dropped all the same. Catches the first
/// clicks and the pregame's ambience lost to a slow table.
#[test]
fn waiting_for_the_category_table_makes_nothing_late() {
    let files = Arriving::default();
    files.put(7, Some(silent_mp3()));
    let (mut engine, heard) = engine_over(&files);
    let effect = SoundType::Effects as u32;
    let mut play = |file, flags| engine.play(file, flags).expect("a handle");
    let here = [play(7, effect), play(7, SoundType::Ui as u32)];
    let (in_time, late) = (play(8, effect), play(9, effect));
    pass(&mut engine, LATE_MS / 2);
    files.put(8, Some(silent_mp3()));
    engine.update();
    for _ in 0..2 {
        pass(&mut engine, LATE_MS + 1);
        engine.update();
    }
    assert!(here.iter().all(|&h| waits(&engine, h)));
    assert!(waits(&engine, in_time));
    assert!(!engine.is_playing(late), "its own file is late");

    files.put(CATEGORY_FILE_ID, None);
    until_started(&mut engine, &heard, 3);
    assert!(here.iter().all(|&h| engine.is_playing(h)));
    assert!(engine.is_playing(in_time));
}

/// The Audio Settings' Play waits for a script's voices as for the script;
/// the same script played by the game drops a voice that comes late. Catches a
/// Play that is silent the first time.
#[test]
fn a_previewed_scripts_voices_wait_too() {
    let (mut engine, files, heard) = engine();
    // play the pool's file; wait for it.
    let code = [
        (Opcode::PushImm, Some(0)),
        (Opcode::Play, None),
        (Opcode::WaitPlayback, None),
    ];
    files.put(5, Some(script(7, &code)));
    let preview = engine.play_preview(5).expect("a handle");
    let played = engine.play(5, SoundType::Effects as u32).expect("a handle");
    engine.update();
    let voice = |engine: &SoundEngine, handle| match engine.sounds.get(&handle).map(|s| &s.kind) {
        Some(Kind::Script(running)) => running.children.first().copied(),
        _ => None,
    };
    let waiting = voice(&engine, preview).expect("its voice");
    let dropped = voice(&engine, played).expect("its voice");
    assert!(waits(&engine, waiting) && waits(&engine, dropped));
    pass(&mut engine, LATE_MS + 1);
    engine.update();
    assert!(waits(&engine, waiting), "the player asked for it");
    assert!(!engine.is_playing(dropped));

    files.put(7, Some(silent_mp3()));
    until_started(&mut engine, &heard, 1);
    assert!(engine.is_playing(preview) && engine.is_playing(waiting));
}

/// A thunderclap or a weather condition's sound, 2-D or placed, is a one-shot
/// though it plays on the background bus: dropped once it is late. A map's
/// own placed ambience on that bus waits. Catches every clap of a long fetch
/// heard at once when it ends.
#[test]
fn late_claps_are_dropped() {
    let (mut engine, files, heard) = engine();
    let place = Vec3::new(1.0, 2.0, 3.0);
    let weather = [
        engine.play_distant(7, 0, place, (1000.0, 0.5)),
        engine.play_at_volume(7, 0, 1.0),
        engine.play_3d_at_volume(7, 0, place, (0.0, 1.0)),
    ]
    .map(|h| h.expect("a handle"));
    let ambience = engine.play_3d(7, 0, place, 0.0).expect("a handle");
    engine.update();
    assert!(weather.iter().all(|&h| waits(&engine, h)), "in time yet");
    pass(&mut engine, LATE_MS + 1);
    engine.update();
    assert!(!weather.iter().any(|&h| engine.is_playing(h)));
    files.put(7, Some(silent_mp3()));
    until_started(&mut engine, &heard, 1);
    assert!(engine.is_playing(ambience));
    engine.update();
    assert_eq!(heard.borrow().starts.len(), 1);
}

/// A music track waits at the head for its file, the script that asked for
/// it counting it as playing; a newer request takes its place; when the file
/// comes it plays; one with no file ends. Catches a slow track dropped as
/// missing, or a playlist or map change stuck behind a track.
#[test]
fn a_music_track_waits_for_its_file() {
    let (mut engine, files, heard) = engine();
    let music = |file| {
        let code = [
            (Opcode::PushImm, Some(0)),
            (Opcode::PushImm, Some(0)),
            (Opcode::PushImm, Some(0)),
            (Opcode::PushImm, Some(0)),
            (Opcode::PlayMusic, None),
            (Opcode::WaitPlayback, None),
        ];
        script(file, &code)
    };
    files.put(5, Some(music(20)));
    files.put(6, Some(music(21)));
    let old = engine.play(5, SoundType::Music as u32).expect("a handle");
    for _ in 0..3 {
        engine.update();
    }
    assert_eq!(engine.current_music(), Some(20));
    assert!(engine.is_playing(old), "its script waits for it");

    engine.play(6, SoundType::Music as u32).expect("a handle");
    for _ in 0..3 {
        engine.update();
    }
    assert_eq!(engine.current_music(), Some(21), "the newer one's turn");
    assert_eq!(heard.borrow().starts, []);
    files.put(20, Some(silent_mp3()));
    files.put(21, Some(silent_mp3()));
    engine.update();
    assert_eq!(heard.borrow().starts.len(), 1);
    assert_eq!(engine.current_music(), Some(21));

    files.put(22, None);
    files.put(9, Some(music(22)));
    engine.play(9, SoundType::Music as u32).expect("a handle");
    for _ in 0..3 {
        engine.update();
    }
    assert!(files.asked(22) > 0);
    assert_eq!(engine.current_music(), None, "a missing track ends");
}

/// `load_file` has the engine hold a file for a play: nothing while it is on
/// its way, then whether it will play, read once.
#[test]
fn a_loaded_file_plays_without_another_read() {
    let (mut engine, files, _) = engine();
    assert_eq!(engine.load_file(7), Poll::Pending);
    files.put(7, Some(silent_mp3()));
    files.put(8, None);
    assert_eq!(engine.load_file(7), Poll::Ready(true));
    assert_eq!(engine.load_file(8), Poll::Ready(false));
    let asked = files.asked(7);
    let handle = engine.play(7, 0).expect("a handle");
    assert!(!waits(&engine, handle));
    assert_eq!(engine.read_file(7), Poll::Ready(Some(silent_mp3())));
    assert_eq!(files.asked(7), asked);
}
