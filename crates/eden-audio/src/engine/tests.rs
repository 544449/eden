//! The per-frame voice pass, offline. A device that
//! plays nothing records what the engine asks of it; the asset is a few
//! silent MPEG-1 Layer III frames built here (no retail data).

use std::cell::RefCell;
use std::collections::BTreeSet;
use std::rc::Rc;
use std::sync::Arc;
use std::task::Poll;
use std::time::{Duration, Instant};

use eden_math::Vec3;

use super::{SoundEngine, gain_to_millibels};
use crate::SoundFiles;
use crate::device::{SoundData, SoundDevice, VoiceId, VoiceStart};
use crate::listener::{self, Listener};
use crate::mixer::{DEFAULT_TYPE_VOLUME, clamp_millibels, range_to_millibels};

mod on_its_way;

/// The one file the test archive holds.
const FILE: u32 = 7;

/// What the device was asked.
#[derive(Default)]
struct Heard {
    starts: Vec<(VoiceId, VoiceStart)>,
    volumes: Vec<(VoiceId, i32)>,
    pans: Vec<(VoiceId, f32)>,
    ended: BTreeSet<u64>,
    rooms: Vec<(VoiceId, i32)>,
    occlusions: Vec<i32>,
    muffles: Vec<(f32, f32)>,
    airs: Vec<f32>,
    listeners: Vec<eden_assets::sound::Reverb>,
}

/// A device that plays nothing and remembers what it was asked.
struct Recorder(Rc<RefCell<Heard>>);

impl SoundDevice for Recorder {
    fn name(&self) -> &'static str {
        "recorder"
    }
    fn is_null(&self) -> bool {
        false
    }
    fn play(&mut self, _data: &SoundData, start: &VoiceStart) -> Option<VoiceId> {
        let mut heard = self.0.borrow_mut();
        let id = VoiceId(u64::try_from(heard.starts.len()).unwrap_or(u64::MAX));
        heard.starts.push((id, *start));
        Some(id)
    }
    fn is_playing(&self, voice: VoiceId) -> bool {
        !self.0.borrow().ended.contains(&voice.0)
    }
    fn stop(&mut self, voice: VoiceId) {
        self.0.borrow_mut().ended.insert(voice.0);
    }
    fn update_volume(&mut self, voice: VoiceId, millibels: i32) {
        self.0.borrow_mut().volumes.push((voice, millibels));
    }
    fn update_frequency(&mut self, _: VoiceId, _: f32) {}
    fn update_panning(&mut self, voice: VoiceId, pan: f32) {
        self.0.borrow_mut().pans.push((voice, pan));
    }
    fn update_occlusion(&mut self, _: VoiceId, millibels: i32) {
        self.0.borrow_mut().occlusions.push(millibels);
    }
    fn update_muffle(&mut self, _: VoiceId, low: f32, high: f32) {
        self.0.borrow_mut().muffles.push((low, high));
    }
    fn update_air(&mut self, _: VoiceId, loss_db: f32) {
        self.0.borrow_mut().airs.push(loss_db);
    }
    fn update_room_send(&mut self, voice: VoiceId, millibels: i32) {
        self.0.borrow_mut().rooms.push((voice, millibels));
    }
    fn update_listener_effects(&mut self, reverb: &eden_assets::sound::Reverb) {
        self.0.borrow_mut().listeners.push(*reverb);
    }
    fn update(&mut self) {}
}

/// An archive of one file.
struct OneFile(Arc<[u8]>);

impl SoundFiles for OneFile {
    fn read(&mut self, file_id: u32) -> Poll<Option<Arc<[u8]>>> {
        Poll::Ready((file_id == FILE).then(|| Arc::clone(&self.0)))
    }
}

/// Twenty silent mono MPEG-1 Layer III frames, 128 kbit/s at 44.1 kHz
/// (header `FF FB 90 C0`, 417 bytes each, all side information zero).
fn silent_mp3() -> Arc<[u8]> {
    silent_frames(20)
}

/// `n` such frames.
fn silent_frames(n: usize) -> Arc<[u8]> {
    const HEADER: [u8; 4] = [0xFF, 0xFB, 0x90, 0xC0];
    const BODY: [u8; 413] = [0; 413];
    let mut bytes = Vec::new();
    for _ in 0..n {
        bytes.extend_from_slice(&HEADER);
        bytes.extend_from_slice(&BODY);
    }
    Arc::from(bytes)
}

/// An archive of every file id below `count`, each `bytes` (file ids from
/// `big` up are `big_bytes` instead).
struct ManyFiles {
    count: u32,
    bytes: Arc<[u8]>,
    big: u32,
    big_bytes: Arc<[u8]>,
}

impl SoundFiles for ManyFiles {
    fn read(&mut self, file_id: u32) -> Poll<Option<Arc<[u8]>>> {
        Poll::Ready((file_id < self.count).then(|| {
            if file_id >= self.big {
                Arc::clone(&self.big_bytes)
            } else {
                Arc::clone(&self.bytes)
            }
        }))
    }
}

/// **A DISCARDABLE SOUND NEEDING A NEW DECODE IS DROPPED AT THE CACHE-MISS BUDGET'S
/// DECODES IN FLIGHT** (10 at the default quality 2), a
/// looping one is not, and a second play of a file already decoding joins
/// it. Catches the budget not applied, applied to a non-discardable sound, or
/// applied to a play that needs no new decode.
#[test]
fn a_discardable_sound_past_the_decode_budget_is_dropped() {
    let heard = Rc::new(RefCell::new(Heard::default()));
    let mut engine = SoundEngine::new(
        Box::new(Recorder(Rc::clone(&heard))),
        Box::new(ManyFiles {
            count: 64,
            bytes: silent_mp3(),
            big: 64,
            big_bytes: silent_mp3(),
        }),
    );
    let budget = super::quality_profile(super::DEFAULT_QUALITY).max_cache_misses;
    assert_eq!(budget, 10);
    // No update runs, so no decode is collected: each play below waits.
    for file in 0..10 {
        assert!(
            engine.play(file, 1).is_some(),
            "file {file} within the budget"
        );
    }
    assert!(
        engine.play(10, 1).is_none(),
        "the eleventh decode is refused"
    );
    assert!(engine.play(3, 1).is_some(), "file 3 is already decoding");
    let looping = crate::flags::LOOPING | 1;
    assert!(
        engine.play(11, looping).is_some(),
        "a looping sound is not discardable"
    );
}

/// **THE RAW-FILE CACHE STAYS UNDER ITS LIMIT, LEAST RECENTLY USED OUT
/// FIRST, AND `forget_file` DROPS A FILE AT ONCE.** Three 6 MiB streamed
/// files pass 16 MiB: the least recently used one's bytes go; a replay of a
/// file stamps it. Catches an unbounded cache, a wrong victim, or a byte count
/// that drifts.
#[test]
fn the_raw_file_cache_is_bounded_and_forgets_on_request() {
    let heard = Rc::new(RefCell::new(Heard::default()));
    // ~6 MiB of frames (15,087 × 417 bytes): past the 256 KiB stream
    // threshold; two fit under 16 MiB, three do not.
    let big = silent_frames(15_087);
    let big_len = big.len();
    let mut engine = SoundEngine::new(
        Box::new(Recorder(Rc::clone(&heard))),
        Box::new(ManyFiles {
            count: 8,
            bytes: silent_mp3(),
            big: 4,
            big_bytes: big,
        }),
    );
    assert!(engine.play(4, 1).is_some());
    assert!(engine.play(5, 1).is_some());
    assert!(engine.play(4, 1).is_some(), "4 is now the newer of the two");
    assert!(engine.play(6, 1).is_some());
    assert!(engine.raw_bytes <= super::RAW_CACHE_MAX_BYTES);
    assert_eq!(engine.raw_bytes, big_len.saturating_mul(2));
    assert!(engine.files_cache.contains_key(&4));
    assert!(
        !engine.files_cache.contains_key(&5),
        "5 was least recently used"
    );
    assert!(engine.files_cache.contains_key(&6));

    engine.forget_file(4);
    assert_eq!(engine.raw_bytes, big_len);
    assert!(!engine.files_cache.contains_key(&4));
    assert!(
        engine.play(4, 1).is_some(),
        "a forgotten file is read again"
    );
}

/// The volume a 3-D effect `d` units from the listener computes to: the
/// effects bus at its default plus the distance gain.
fn expected_mb(d: f32) -> i32 {
    let (reference, max) = listener::distances(0, 0.0);
    clamp_millibels(
        range_to_millibels(DEFAULT_TYPE_VOLUME)
            .saturating_add(gain_to_millibels(listener::gain(d, reference, max))),
    )
}

/// **THE AUDIO SETTINGS' PLAY STARTS AT THE INTERFACE VOLUME AND KEEPS
/// PLAYING.** With the listener far from the origin and the ambience bus
/// silenced, the preview's voice starts at the interface bus's volume (no
/// distance loss, not the ambience bus) and is still playing after 20
/// updates. Catches the preview back on the ambience bus (flags 0) or a voice
/// culled after its start. The 3-D script case is retail-gated in `eden-cli`
/// (`a_preview_of_a_3d_script_is_not_far_away`).
#[test]
fn a_preview_starts_at_the_interface_volume_and_keeps_playing() {
    let heard = Rc::new(RefCell::new(Heard::default()));
    let mut engine = SoundEngine::new(
        Box::new(Recorder(Rc::clone(&heard))),
        Box::new(OneFile(silent_mp3())),
    );
    engine.set_listener(Some(Listener {
        position: Vec3::new(-2642.0, -8339.0, -900.0),
        direction: Vec3::new(1.0, 0.0, 0.0),
    }));
    engine.set_type_volume(crate::mixer::SoundType::Background, 0.0);
    engine.set_type_volume(crate::mixer::SoundType::Ui, 0.5);
    let handle = engine.play_preview(FILE).expect("a handle");
    let began = Instant::now();
    while heard.borrow().starts.is_empty() && began.elapsed() < Duration::from_secs(5) {
        engine.update();
        std::thread::sleep(Duration::from_millis(5));
    }
    let (_, start) = *heard.borrow().starts.first().expect("the voice starts");
    let ui = engine.mixer.type_volume(crate::mixer::SoundType::Ui);
    assert_eq!(start.millibels, ui, "the interface bus, at full gain");
    assert!(start.millibels > crate::mixer::MIN_MILLIBELS);
    for _ in 0..20 {
        engine.update();
    }
    assert!(engine.is_playing(handle), "still playing");
}

/// **THE PER-FRAME PASS PUSHES WHAT THE VOICE COMPUTES TO, IN PLACE.** A
/// 3-D effect starts at its distance's volume and pan; moving the listener
/// pushes the new volume and the mirrored pan; the volume set with `(h, 0.5)` lowers
/// it by `range_to_millibels(0.5)`; a voice the device ended leaves the table.
/// Catches the borrowed pass reading a stale `Info`, a lost device push, or
/// `check_for_deletion`'s `retain` keeping an ended voice.
#[test]
fn the_voice_pass_pushes_each_voices_mix_and_drops_ended_voices() {
    let heard = Rc::new(RefCell::new(Heard::default()));
    let mut engine = SoundEngine::new(
        Box::new(Recorder(Rc::clone(&heard))),
        Box::new(OneFile(silent_mp3())),
    );
    let ahead = Vec3::new(1.0, 0.0, 0.0);
    engine.set_listener(Some(Listener {
        position: Vec3::ZERO,
        direction: ahead,
    }));
    let source = Vec3::new(0.0, -1000.0, 0.0);
    let handle = engine
        .play_3d(FILE, 1, source, 0.0)
        .expect("a handle while the decode runs");
    let began = Instant::now();
    while heard.borrow().starts.is_empty() && began.elapsed() < Duration::from_secs(5) {
        engine.update();
        std::thread::sleep(Duration::from_millis(5));
    }
    let (voice, start) = *heard.borrow().starts.first().expect("the voice starts");
    assert_eq!(start.millibels, expected_mb(1000.0));
    let first_pan = start.pan.expect("a 3-D voice is panned");
    assert!(first_pan > 0.5, "on the listener's right: {first_pan}");

    // The listener moves past the source: 4000 away, the source now on
    // its left.
    engine.set_listener(Some(Listener {
        position: Vec3::new(0.0, -5000.0, 0.0),
        direction: ahead,
    }));
    engine.update();
    {
        let heard = heard.borrow();
        let last = |v: &[(VoiceId, i32)]| v.iter().rev().find(|(id, _)| *id == voice).map(|e| e.1);
        assert_eq!(last(&heard.volumes), Some(expected_mb(4000.0)));
        let pan = heard
            .pans
            .iter()
            .rev()
            .find(|(id, _)| *id == voice)
            .map(|e| e.1)
            .expect("the pan is pushed");
        assert!(pan < -0.5, "now on the left: {pan}");
    }

    engine.set_sound_volume(handle, 0.5);
    engine.update();
    let pushed = heard
        .borrow()
        .volumes
        .iter()
        .rev()
        .find(|(id, _)| *id == voice)
        .map(|e| e.1);
    assert_eq!(
        pushed,
        Some(expected_mb(4000.0).saturating_add(range_to_millibels(0.5)))
    );

    assert!(engine.is_playing(handle));
    heard.borrow_mut().ended.insert(voice.0);
    engine.update();
    assert!(
        !engine.is_playing(handle),
        "an ended voice leaves the table"
    );
}

/// Environmental effects off (the client's EAX switch): the listener takes
/// the silent room and a 3-D voice's room send its floor, with or without
/// a map; on, the default room and an open send, even with no map's sight.
#[test]
fn environmental_effects_switch_the_reverb_and_room_sends() {
    let heard = Rc::new(RefCell::new(Heard::default()));
    let mut engine = SoundEngine::new(
        Box::new(Recorder(Rc::clone(&heard))),
        Box::new(OneFile(silent_mp3())),
    );
    engine.set_listener(Some(Listener {
        position: Vec3::ZERO,
        direction: Vec3::new(1.0, 0.0, 0.0),
    }));
    engine
        .play_3d(FILE, 1, Vec3::new(0.0, -1000.0, 0.0), 0.0)
        .expect("a handle while the decode runs");
    let began = Instant::now();
    while heard.borrow().starts.is_empty() && began.elapsed() < Duration::from_secs(5) {
        engine.update_effects(true, None);
        std::thread::sleep(Duration::from_millis(5));
    }
    engine.update_effects(true, None);
    let last_room = |heard: &Heard| heard.rooms.last().map(|e| e.1);
    {
        let heard = heard.borrow();
        assert_eq!(
            heard.listeners.first(),
            Some(&eden_assets::sound::Reverb::DEFAULT)
        );
        assert!(
            last_room(&heard).is_some_and(|mb| mb > crate::mixer::MIN_MILLIBELS),
            "on: the voice sends to the room"
        );
    }
    engine.update_effects(false, None);
    let heard = heard.borrow();
    assert_eq!(
        heard.listeners.last(),
        Some(&eden_assets::sound::Reverb::OFF)
    );
    assert_eq!(last_room(&heard), Some(crate::mixer::MIN_MILLIBELS));
}

/// A map of one wall between the listener and everything past x = 500. The
/// client's own test never finds it.
struct Wall;

impl crate::occlusion::SightRay for Wall {
    fn hit_fraction(&mut self, _: Vec3, _: Vec3, _: u32) -> Option<f32> {
        None
    }
    fn surfaces(&self, _: Vec3, _: f32) -> crate::acoustics::Take {
        let [a, b, c, d] = [
            [500.0, -3000.0, -3000.0],
            [500.0, 3000.0, -3000.0],
            [500.0, 3000.0, 3000.0],
            [500.0, -3000.0, 3000.0],
        ];
        crate::acoustics::Take(Box::new(move || {
            [[a, b, c], [a, c, d]]
                .map(|corners| crate::acoustics::Surface {
                    corners,
                    material: crate::acoustics::Material::Wall,
                })
                .to_vec()
        }))
    }
}

/// The traced sound on: the voice behind the wall takes the traced gains and
/// the listener the traced room, and the air dulls it once. Off again: the client's occlusion (none
/// here) is sent once more and its reverb is back. **Fails if** the last
/// muffle or room stays on the device after the switch, or a
/// still voice is sent its gains every frame.
#[test]
fn the_traced_sound_takes_over_and_gives_back() {
    let heard = Rc::new(RefCell::new(Heard::default()));
    let mut engine = SoundEngine::new(
        Box::new(Recorder(Rc::clone(&heard))),
        Box::new(OneFile(silent_mp3())),
    );
    engine.set_listener(Some(Listener {
        position: Vec3::ZERO,
        direction: Vec3::new(1.0, 0.0, 0.0),
    }));
    engine.set_traced(true);
    engine
        .play_3d(FILE, 1, Vec3::new(1000.0, 0.0, 0.0), 0.0)
        .expect("a handle while the decode runs");
    let began = Instant::now();
    while heard.borrow().muffles.is_empty() && began.elapsed() < Duration::from_secs(5) {
        engine.update_effects(true, Some(&mut Wall));
        std::thread::sleep(Duration::from_millis(2));
    }
    {
        let heard = heard.borrow();
        assert!(heard.muffles.last().is_some_and(|m| m.1 < 0.5), "muffled");
        assert!(
            heard.rooms.last().is_some_and(|r| r.1 < -1000),
            "a voice behind a wall fed the room: {:?}",
            heard.rooms.last()
        );
        assert_ne!(
            heard.listeners.last(),
            Some(&eden_assets::sound::Reverb::DEFAULT),
            "the traced room"
        );
        assert_eq!(heard.occlusions, [0_i32; 0]);
        assert_eq!(heard.airs, [crate::filter::air_loss_db(1000.0)]);
    }
    // A voice that stays where it is settles and is sent no more.
    for _ in 0..200 {
        engine.update_effects(true, Some(&mut Wall));
    }
    let sent = heard.borrow().muffles.len();
    assert!(sent < 20, "sent {sent} times");
    engine.set_traced(false);
    engine.update_effects(true, Some(&mut Wall));
    let heard = heard.borrow();
    assert_eq!(heard.occlusions, [0]);
    assert_eq!(heard.airs.len(), 2);
    assert_eq!(heard.airs.last(), Some(&0.0), "no air left");
    assert_eq!(
        heard.listeners.last(),
        Some(&eden_assets::sound::Reverb::DEFAULT)
    );
}

/// Each higher sound-quality level allows more decodes in flight and more
/// sounds and updates envelopes more often; the first run sits in the middle
/// and a level past the top reads as the top.
#[test]
fn a_higher_sound_quality_allows_more() {
    for pair in super::QUALITY_PROFILES.windows(2) {
        if let [lo, hi] = pair {
            assert!(hi.max_cache_misses > lo.max_cache_misses, "{lo:?} {hi:?}");
            assert!(hi.max_sounds > lo.max_sounds, "{lo:?} {hi:?}");
            assert!(hi.envelope_ms < lo.envelope_ms, "{lo:?} {hi:?}");
        }
    }
    assert_eq!(super::DEFAULT_QUALITY, 2);
    assert_eq!(super::quality_profile(9), super::quality_profile(4));
    assert_eq!(
        super::quality_profile(super::DEFAULT_QUALITY),
        super::QualityProfile {
            max_cache_misses: 10,
            envelope_ms: 40,
            max_sounds: 44,
        }
    );
}
