//! The rodio output device.
//!
//! # rodio is the output and the decoder, nothing else
//!
//! The device plays **one** source, Eden's mixer
//! (`crate::mix::MixSource`), pulled on cpal's thread. No rodio `Player`,
//! spatial player or per-voice source. This side of the seam holds the voice
//! table, turns each voice's millibels and pan into left/right gains, and
//! sends commands over a lock-free ring; endings come back the same way.
//!
//! # Opening never blocks and never panics
//!
//! The OS stream (`rodio::MixerDeviceSink`, which owns a `cpal::Stream`) is
//! opened on its own thread, which adds the mixer source and then parks
//! holding the stream until the device is dropped. The frame thread polls the
//! answer in [`SoundDevice::update`] and is not [`SoundDevice::is_ready`]
//! until it arrives.
//!
//! # A lost stream is reopened
//!
//! A failed open, a panic inside it, or a stream error reported later (a
//! buffer underrun at a focus change, the stream lost on suspend, a device
//! change) closes the stream and opens a fresh one with a fresh mixer; the
//! voices in flight end. Only after [`MAX_REOPENS`] reopens in a row fail is
//! the device failed, and the engine switches to `NullDevice` the way the
//! client does on a fatal device error. A stream that played for
//! [`STABLE_FOR`] starts the count again.
//!
//! # Pan
//!
//! A balance law, **OURS**: the client's OpenAL device places a 2-D voice on
//! a ±30° head-relative arc and lets OpenAL pan it, which Eden does not
//! reproduce. Eden uses constant power normalised to unity at centre,
//! `min(1, √2·cos θ)` / `min(1, √2·sin θ)` with `θ = (p+1)·π/4`. An unpanned
//! voice plays on both channels at unity.
//!
//! Eden-original.

use std::any::Any;
use std::panic::{AssertUnwindSafe, catch_unwind};
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::mpsc::{self, Receiver, Sender, TryRecvError};
use std::time::{Duration, Instant};

use rodio::DeviceSinkBuilder;
use rtrb::{Consumer, Producer, RingBuffer};

use crate::device::{SoundData, SoundDevice, VoiceId, VoiceStart, millibels_to_gain};
use crate::mix::{Command, Ended, MAX_SLOTS, MixSource, SlotInput};
use crate::reverb_dsp::ReverbParams;
use crate::stream_worker::StreamWorker;

/// Commands the ring holds between two mixer polls.
const COMMAND_CAPACITY: usize = 4096;

/// Endings the return ring holds: every slot twice.
const ENDED_CAPACITY: usize = MAX_SLOTS * 2;

/// Reopens in a row that may fail before sound is turned off.
pub const MAX_REOPENS: u32 = 3;

/// How long a stream plays before its loss no longer counts toward
/// [`MAX_REOPENS`].
pub const STABLE_FOR: Duration = Duration::from_secs(2);

/// Opens an output playing `mix` on the stream thread. The value returned
/// holds the stream open until it is dropped (on the same thread); the stream
/// raises `error` when it fails.
type Opener =
    dyn Fn(MixSource, Arc<AtomicBool>) -> Result<Box<dyn Any>, String> + Send + Sync + 'static;

/// The output stream's state, as the frame thread sees it.
enum Output {
    /// The open thread has not answered yet.
    Opening {
        answer: Receiver<Result<(), String>>,
        _hold: Sender<()>,
    },
    /// Playing; dropping `_hold` ends the stream thread.
    Ready { _hold: Sender<()> },
    /// No output: the open failed or the stream reported an error.
    Failed,
}

/// The game-side record of one mixer slot.
#[derive(Clone, Copy, Debug, Default)]
struct SlotState {
    /// The mixer owns the slot (until its `Ended` comes back).
    busy: bool,
    /// Not stopped by the engine.
    live: bool,
    generation: u32,
    millibels: i32,
    pan: Option<f32>,
    /// The reverb send, mB (`-10000` = none).
    room: i32,
}

/// rodio's default output. See the module docs.
pub struct RodioDevice {
    output: Output,
    commands: Producer<Command>,
    ended: Consumer<Ended>,
    slots: Vec<SlotState>,
    streams: Option<StreamWorker>,
    /// Set by the current stream's error callback on the audio thread.
    stream_error: Arc<AtomicBool>,
    opener: Arc<Opener>,
    /// Losses in a row (see [`MAX_REOPENS`]).
    failures: u32,
    /// When the current stream became ready.
    ready_since: Option<Instant>,
    /// The listener reverb last pushed, sent again to a reopened mixer.
    listener: Option<ReverbParams>,
}

impl std::fmt::Debug for RodioDevice {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        let state = match self.output {
            Output::Opening { .. } => "opening",
            Output::Ready { .. } => "ready",
            Output::Failed => "failed",
        };
        f.debug_struct("RodioDevice")
            .field("state", &state)
            .field("busy", &self.slots.iter().filter(|s| s.busy).count())
            .finish_non_exhaustive()
    }
}

impl RodioDevice {
    /// Starts opening the default output on its own thread. Returns at once.
    #[must_use]
    pub fn open() -> Self {
        Self::with_opener(Arc::new(open_default), StreamWorker::spawn())
    }

    fn with_opener(opener: Arc<Opener>, streams: Option<StreamWorker>) -> Self {
        let (commands, _) = RingBuffer::new(1);
        let (_, ended) = RingBuffer::new(1);
        let mut device = Self {
            output: Output::Failed,
            commands,
            ended,
            slots: vec![SlotState::default(); MAX_SLOTS],
            streams,
            stream_error: Arc::new(AtomicBool::new(false)),
            opener,
            failures: 0,
            ready_since: None,
            listener: None,
        };
        device.start_open();
        device
    }

    /// Closes the stream, if any, and opens a fresh one with fresh rings and
    /// mixer on its own thread. The voices in flight end; their slots keep
    /// their generations, so an old id never names a new voice.
    fn start_open(&mut self) {
        self.output = Output::Failed;
        self.ready_since = None;
        let (commands, command_rx) = RingBuffer::new(COMMAND_CAPACITY);
        let (ended_tx, ended) = RingBuffer::new(ENDED_CAPACITY);
        let mix = MixSource::new(command_rx, ended_tx);
        self.commands = commands;
        self.ended = ended;
        for slot in &mut self.slots {
            slot.busy = false;
            slot.live = false;
        }
        self.stream_error = Arc::new(AtomicBool::new(false));
        let flag = Arc::clone(&self.stream_error);
        let opener = Arc::clone(&self.opener);
        let (answer_tx, answer) = mpsc::channel();
        let (hold, hold_rx) = mpsc::channel::<()>();
        let spawned = std::thread::Builder::new()
            .name("eden-audio-out".to_owned())
            .spawn(move || stream_thread(&*opener, mix, &answer_tx, &hold_rx, flag));
        match spawned {
            Ok(_) => {
                self.output = Output::Opening {
                    answer,
                    _hold: hold,
                };
            }
            Err(e) => {
                tracing::warn!(error = %e, "audio: cannot start the output thread; sound is off");
            }
        }
    }

    /// The stream was lost or did not open: reopen it, or turn sound off
    /// after [`MAX_REOPENS`] reopens in a row failed.
    fn lost(&mut self, why: &str) {
        if self
            .ready_since
            .take()
            .is_some_and(|since| since.elapsed() >= STABLE_FOR)
        {
            self.failures = 0;
        }
        self.failures = self.failures.saturating_add(1);
        if self.failures > MAX_REOPENS {
            tracing::warn!(why, "audio: the output does not reopen; sound is off");
            self.output = Output::Failed;
            return;
        }
        tracing::warn!(
            why,
            attempt = self.failures,
            "audio: output lost; reopening"
        );
        self.start_open();
    }

    fn slot_of(&self, voice: VoiceId) -> Option<(u16, &SlotState)> {
        let index = u16::try_from(voice.0 & 0xFFFF).ok()?;
        let generation = u32::try_from(voice.0 >> 16).ok()?;
        let state = self.slots.get(usize::from(index))?;
        (state.busy && state.live && state.generation == generation).then_some((index, state))
    }

    fn send(&mut self, command: Command) -> bool {
        self.commands.push(command).is_ok()
    }

    fn send_gain(&mut self, slot: u16) {
        let Some(state) = self.slots.get(usize::from(slot)).copied() else {
            return;
        };
        let (left, right) = gains(state.millibels, state.pan);
        let _ = self.send(Command::Gain { slot, left, right });
        if state.room > crate::mixer::MIN_MILLIBELS {
            self.send_room(slot);
        }
    }

    /// The voice's reverb send: its volume times its room level.
    fn send_room(&mut self, slot: u16) {
        let Some(state) = self.slots.get(usize::from(slot)).copied() else {
            return;
        };
        let gain = millibels_to_gain(state.millibels) * millibels_to_gain(state.room);
        let _ = self.send(Command::RoomSend { slot, gain });
    }
}

/// A voice's left and right gains from its volume and pan.
fn gains(millibels: i32, pan: Option<f32>) -> (f32, f32) {
    let g = millibels_to_gain(millibels);
    match pan {
        None => (g, g),
        Some(p) => {
            let p = if p.is_nan() { 0.0 } else { p.clamp(-1.0, 1.0) };
            let theta = (p + 1.0) * std::f32::consts::FRAC_PI_4;
            (
                g * (std::f32::consts::SQRT_2 * theta.cos()).min(1.0),
                g * (std::f32::consts::SQRT_2 * theta.sin()).min(1.0),
            )
        }
    }
}

/// rodio's default output, playing `mix`.
fn open_default(mut mix: MixSource, error: Arc<AtomicBool>) -> Result<Box<dyn Any>, String> {
    let on_error = move |e: rodio::cpal::Error| {
        if !error.swap(true, Ordering::Relaxed) {
            tracing::warn!(error = %e, "audio: output stream error");
        }
    };
    let mut sink = DeviceSinkBuilder::from_default_device()
        .map(|b| b.with_error_callback(on_error))
        .and_then(|b| b.open_sink_or_fallback())
        .map_err(|e| e.to_string())?;
    sink.log_on_drop(false);
    mix.set_out_rate(sink.config().sample_rate().get());
    sink.mixer().add(mix);
    Ok(Box::new(sink))
}

/// The stream thread: open, answer, then hold the stream until the device
/// drops `hold`'s sender (on drop, or to reopen).
fn stream_thread(
    opener: &Opener,
    mix: MixSource,
    answer: &Sender<Result<(), String>>,
    hold: &Receiver<()>,
    error: Arc<AtomicBool>,
) {
    let result = catch_unwind(AssertUnwindSafe(|| opener(mix, error)));
    let stream = match result {
        Ok(Ok(stream)) => stream,
        Ok(Err(e)) => {
            let _ = answer.send(Err(e));
            return;
        }
        Err(_) => {
            let _ = answer.send(Err("the output open panicked".to_owned()));
            return;
        }
    };
    if answer.send(Ok(())).is_err() {
        return;
    }
    // Blocks until the device drops its sender; the stream lives until then.
    let _ = hold.recv();
    drop(stream);
}

impl SoundDevice for RodioDevice {
    fn name(&self) -> &'static str {
        "rodio"
    }

    fn is_null(&self) -> bool {
        matches!(self.output, Output::Failed)
    }

    fn is_ready(&self) -> bool {
        matches!(self.output, Output::Ready { .. })
    }

    fn play(&mut self, data: &SoundData, start: &VoiceStart) -> Option<VoiceId> {
        if !self.is_ready() {
            return None;
        }
        let index = self.slots.iter().position(|s| !s.busy)?;
        let slot = u16::try_from(index).ok()?;
        let (input, channels, rate) = match data {
            SoundData::Pcm(pcm) => (
                SlotInput::Pcm(Arc::clone(&pcm.samples)),
                pcm.format.channels,
                pcm.format.samples_per_sec,
            ),
            SoundData::Stream(bytes) => {
                let s = self
                    .streams
                    .as_ref()?
                    .start(Arc::clone(bytes), start.looping)?;
                (s.input, s.channels, s.rate)
            }
        };
        let (left, right) = gains(start.millibels, start.pan);
        let sent = self.send(Command::Play {
            slot,
            input,
            channels,
            rate,
            pitch: start.frequency_scale,
            looping: start.looping,
            left,
            right,
            lowpass_hz: start.lowpass_hz,
        });
        if !sent {
            return None;
        }
        let state = self.slots.get_mut(index)?;
        state.generation = state.generation.wrapping_add(1);
        state.busy = true;
        state.live = true;
        state.millibels = start.millibels;
        state.pan = start.pan;
        state.room = crate::mixer::MIN_MILLIBELS;
        Some(VoiceId(
            (u64::from(state.generation) << 16) | u64::from(slot),
        ))
    }

    fn is_playing(&self, voice: VoiceId) -> bool {
        self.slot_of(voice).is_some()
    }

    fn stop(&mut self, voice: VoiceId) {
        // The voice stays addressable until its stop is queued: a stop the
        // full ring refused can be sent again.
        if let Some((slot, _)) = self.slot_of(voice)
            && self.send(Command::Stop { slot })
            && let Some(state) = self.slots.get_mut(usize::from(slot))
        {
            state.live = false;
        }
    }

    fn update_volume(&mut self, voice: VoiceId, millibels: i32) {
        if let Some((slot, _)) = self.slot_of(voice) {
            if let Some(state) = self.slots.get_mut(usize::from(slot)) {
                state.millibels = millibels;
            }
            self.send_gain(slot);
        }
    }

    fn update_frequency(&mut self, voice: VoiceId, scale: f32) {
        if let Some((slot, _)) = self.slot_of(voice) {
            let _ = self.send(Command::Pitch { slot, pitch: scale });
        }
    }

    fn update_panning(&mut self, voice: VoiceId, pan: f32) {
        if let Some((slot, _)) = self.slot_of(voice) {
            if let Some(state) = self.slots.get_mut(usize::from(slot)) {
                state.pan = Some(pan);
            }
            self.send_gain(slot);
        }
    }

    fn update_occlusion(&mut self, voice: VoiceId, millibels: i32) {
        if let Some((slot, _)) = self.slot_of(voice) {
            let (lf, hf) = crate::occlusion::Shelf::gains(millibels);
            let _ = self.send(Command::Occlusion { slot, lf, hf });
        }
    }

    fn update_muffle(&mut self, voice: VoiceId, low: f32, high: f32) {
        if let Some((slot, _)) = self.slot_of(voice) {
            let (lf, hf) = (low, high);
            let _ = self.send(Command::Occlusion { slot, lf, hf });
        }
    }

    fn update_air(&mut self, voice: VoiceId, loss_db: f32) {
        if let Some((slot, _)) = self.slot_of(voice) {
            let _ = self.send(Command::Air { slot, loss_db });
        }
    }

    fn update_room_send(&mut self, voice: VoiceId, millibels: i32) {
        if let Some((slot, _)) = self.slot_of(voice) {
            if let Some(state) = self.slots.get_mut(usize::from(slot)) {
                state.room = millibels;
            }
            self.send_room(slot);
        }
    }

    fn update_listener_effects(&mut self, reverb: &eden_assets::sound::Reverb) {
        let params = ReverbParams::from_listener(reverb);
        self.listener = Some(params);
        let _ = self.send(Command::Listener(params));
    }

    fn update_traced_room(&mut self, room: &crate::acoustics::Room) {
        let params = ReverbParams {
            taps: Some(room.taps),
            ..ReverbParams::from_listener(&room.reverb)
        };
        self.listener = Some(params);
        let _ = self.send(Command::Listener(params));
    }

    fn update(&mut self) {
        let answer = match &self.output {
            Output::Opening { answer, .. } => Some(answer.try_recv()),
            _ => None,
        };
        match answer {
            Some(Ok(Ok(()))) => {
                if let Output::Opening { _hold: hold, .. } =
                    std::mem::replace(&mut self.output, Output::Failed)
                {
                    tracing::info!("audio: output open");
                    self.output = Output::Ready { _hold: hold };
                    self.ready_since = Some(Instant::now());
                    if let Some(params) = self.listener {
                        let _ = self.send(Command::Listener(params));
                    }
                }
            }
            Some(Ok(Err(e))) => self.lost(&e),
            Some(Err(TryRecvError::Disconnected)) => self.lost("the output thread ended"),
            Some(Err(TryRecvError::Empty)) => {}
            None => {
                if matches!(self.output, Output::Ready { .. })
                    && self.stream_error.load(Ordering::Relaxed)
                {
                    self.lost("the output stream reported an error");
                }
            }
        }
        // Endings come home; their inputs drop here, off the audio thread.
        while let Ok(Ended { slot, input }) = self.ended.pop() {
            drop(input);
            if let Some(state) = self.slots.get_mut(usize::from(slot)) {
                state.busy = false;
                state.live = false;
            }
        }
    }

    fn fatal_error_occurred(&self) -> bool {
        matches!(self.output, Output::Failed)
    }
}

#[cfg(test)]
mod tests {
    use eden_math::{Vec3, look_at};

    use std::sync::Arc;
    use std::sync::atomic::{AtomicBool, AtomicUsize, Ordering};
    use std::time::{Duration, Instant};

    use rtrb::{Consumer, RingBuffer};

    use super::{MAX_REOPENS, Output, RodioDevice, STABLE_FOR, SlotState, gains};
    use crate::device::{Pcm, SoundData, SoundDevice, VoiceStart, WaveFormat};
    use crate::engine::MAX_VOICES;
    use crate::flags;
    use crate::listener::{Listener, spatialise};
    use crate::mix::MixSource;
    use crate::mix::{Command, MAX_SLOTS};

    /// A device whose output counts as open, with no mixer behind it: its
    /// commands wait in a ring of `capacity` (returned) and no slot ever ends.
    fn ready_device(capacity: usize) -> (RodioDevice, Consumer<Command>) {
        let (commands, command_rx) = RingBuffer::new(capacity);
        let (_ended_tx, ended) = RingBuffer::new(1);
        let (hold, _) = std::sync::mpsc::channel();
        let device = RodioDevice {
            output: Output::Ready { _hold: hold },
            commands,
            ended,
            slots: vec![SlotState::default(); MAX_SLOTS],
            streams: None,
            stream_error: Arc::new(AtomicBool::new(false)),
            opener: Arc::new(|_, _| Err("no output in tests".to_owned())),
            failures: 0,
            ready_since: None,
            listener: None,
        };
        (device, command_rx)
    }

    /// A fake output: open number `n` (from 0) fails when `fails(n)`, else
    /// holds the mixer as its stream. Returns the open count with it.
    fn fake_output(
        fails: impl Fn(usize) -> bool + Send + Sync + 'static,
    ) -> (RodioDevice, Arc<AtomicUsize>) {
        let opens = Arc::new(AtomicUsize::new(0));
        let count = Arc::clone(&opens);
        let opener = move |mix: MixSource, _error| -> Result<Box<dyn std::any::Any>, String> {
            if fails(count.fetch_add(1, Ordering::SeqCst)) {
                return Err("the fake output failed".to_owned());
            }
            Ok(Box::new(mix))
        };
        (RodioDevice::with_opener(Arc::new(opener), None), opens)
    }

    /// Updates until the device is not opening (bounded).
    fn settle(device: &mut RodioDevice) {
        for _ in 0..5000 {
            device.update();
            if !matches!(device.output, Output::Opening { .. }) {
                return;
            }
            std::thread::sleep(Duration::from_millis(1));
        }
        panic!("the output never answered");
    }

    /// **A lost output stream is reopened; sound stays on.** An output that
    /// fails its first open and then works ends ready; a stream error on it
    /// reopens it: the voice in flight ends and a new one plays. Catches the
    /// first failure or the stream error turning the device failed.
    #[test]
    fn an_output_that_fails_once_reopens_and_plays_on() {
        let (mut device, opens) = fake_output(|n| n == 0);
        settle(&mut device);
        assert!(device.is_ready() && !device.fatal_error_occurred());
        assert_eq!(opens.load(Ordering::SeqCst), 2, "one reopen");
        let voice = device.play(&tone(), &START).expect("ready");

        device.stream_error.store(true, Ordering::Relaxed);
        device.update();
        settle(&mut device);
        assert!(device.is_ready() && !device.fatal_error_occurred());
        assert_eq!(opens.load(Ordering::SeqCst), 3);
        assert!(!device.is_playing(voice), "the old stream's voice ended");
        let next = device.play(&tone(), &START).expect("the new stream plays");
        assert_ne!(next, voice, "an old id never names a new voice");
    }

    /// **Sound turns off only when reopening keeps failing**: an output that
    /// never opens is tried once and reopened `MAX_REOPENS` times, then the
    /// device is failed. Losses spaced past `STABLE_FOR` never add up; the
    /// same losses back to back do. Catches retrying forever, or counting
    /// losses across a stable run.
    #[test]
    fn sound_turns_off_only_after_the_reopens_fail() {
        let (mut device, opens) = fake_output(|_| true);
        settle(&mut device);
        assert!(device.fatal_error_occurred());
        assert_eq!(
            opens.load(Ordering::SeqCst),
            1 + usize::try_from(MAX_REOPENS).expect("small")
        );

        let (mut device, _) = fake_output(|_| false);
        settle(&mut device);
        for _ in 0..=MAX_REOPENS * 2 {
            device.ready_since = Instant::now().checked_sub(STABLE_FOR);
            device.stream_error.store(true, Ordering::Relaxed);
            device.update();
            settle(&mut device);
            assert!(device.is_ready(), "a stable stream's loss reopens");
        }

        for _ in 0..=MAX_REOPENS {
            device.stream_error.store(true, Ordering::Relaxed);
            device.update();
            settle(&mut device);
        }
        assert!(device.fatal_error_occurred(), "back-to-back losses give up");
    }

    fn tone() -> SoundData {
        SoundData::Pcm(Arc::new(Pcm {
            format: WaveFormat {
                channels: 1,
                samples_per_sec: 22_050,
                bits_per_sample: 16,
            },
            samples: Arc::from(vec![0.0_f32; 4]),
        }))
    }

    const START: VoiceStart = VoiceStart {
        millibels: 0,
        pan: None,
        frequency_scale: 1.0,
        looping: true,
        lowpass_hz: None,
    };

    /// **At the engine's voice cap, a stopped voice's slot still ramping out
    /// leaves room for the voice that replaces it.** Catches exactly
    /// `MAX_VOICES` slots: the replacement finds none free and is refused.
    #[test]
    fn a_voice_replacing_one_stopped_at_the_cap_gets_a_slot() {
        let (mut device, _rx) = ready_device(MAX_SLOTS * 4);
        let voices: Vec<_> = (0..MAX_VOICES)
            .map(|_| device.play(&tone(), &START).expect("under the cap"))
            .collect();
        device.stop(voices[0]);
        assert!(device.play(&tone(), &START).is_some());
    }

    /// **A stop the full command ring refused leaves the voice addressable**,
    /// so it can be stopped again. Catches the slot marked stopped before the
    /// send: a looping voice plays on and nothing can reach it.
    #[test]
    fn a_stop_refused_by_a_full_ring_can_be_sent_again() {
        let (mut device, mut rx) = ready_device(1);
        let voice = device.play(&tone(), &START).expect("the play fits");
        device.stop(voice);
        assert!(device.is_playing(voice), "the stop was not queued");
        let _play = rx.pop().expect("the play");
        device.stop(voice);
        assert!(!device.is_playing(voice), "queued this time");
        assert!(matches!(rx.pop(), Ok(Command::Stop { .. })));
    }

    /// **A SOUND ON THE VISUAL RIGHT PLAYS IN THE RIGHT CHANNEL.** The client's
    /// OpenAL right is `at × (0, 0, +1)`; the screen's right is the view `+X` of
    /// `look_at` with the game's up `(0, 0, −1)`. For cameras facing north, east
    /// and down-slanted south-west, a source on the view's `+X` side gets pan > 0
    /// and more right gain than left, and its mirror the reverse. Catches `dir ×
    /// −Z` (the mirrored pan).
    #[test]
    fn a_source_on_the_visual_right_lands_in_the_right_channel() {
        let world_up_axis = Vec3::new(0.0, 0.0, -1.0);
        let three_d = flags::POSITIONAL | flags::RADIUS;
        for (eye, target) in [
            (Vec3::new(0.0, -500.0, -300.0), Vec3::new(0.0, 0.0, 0.0)),
            (Vec3::new(-500.0, 0.0, -300.0), Vec3::new(0.0, 0.0, 0.0)),
            (Vec3::new(400.0, 400.0, -600.0), Vec3::new(0.0, 0.0, 0.0)),
        ] {
            let view = look_at(eye, target, world_up_axis).expect("a valid camera");
            // The view's +X axis in world space: the first row of the rotation.
            let right = Vec3::new(view.cols[0][0], view.cols[1][0], view.cols[2][0]);
            let listener = Listener::from_camera(eye, target);
            for (side, sign) in [(1.0f32, 1.0f32), (-1.0, -1.0)] {
                let source = target + right * (300.0 * side);
                let (_, pan) = spatialise(&listener, source, three_d, 0.0);
                assert!(pan * sign > 0.5, "{eye:?} side {side}: pan {pan}");
                let (left, right_gain) = gains(0, Some(pan));
                assert!(
                    (right_gain - left) * sign > 0.0,
                    "{eye:?} side {side}: L {left} R {right_gain}"
                );
            }
        }
    }
}
