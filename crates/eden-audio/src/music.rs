//! The music queue, its state machine, and the fade a replaced
//! track leaves behind.
//!
//! - **Every track is category `music` and streaming**: a track forces the
//!   streaming and category-valid flags and the `music` category, whatever the
//!   script set.
//! - **One track plays; the newest request wins.** A new track joins the
//!   tail; a head without `0x8000` is signalled for deletion at once. Each update
//!   steps the head only; when it dies, every queued entry but the newest is
//!   dropped and the newest becomes the head.
//! - **States** Queued → Playing → dead. Queued opens the file, refuses an
//!   `ffna` type-8 file (a script), and starts the stream. Playing ticks the
//!   volume envelope every 50 ms and ends when the device stops.
//!   Eden folds the client's Loading into Queued (a track whose file is on
//!   its way stays Queued) and Deleting/Dead into one state.
//! - **Signalling deletion hands a still-playing buffer to a fade** of the track's
//!   own fade time (default 1000 ms), linear in amplitude through the mB curve;
//!   the track object is gone without waiting for it. The fade is the engine's
//!   `Fades`.
//! - **The music layer never loops**; a stream loops only under `0x4010`,
//!   which the device's looping flag reproduces.
//!
//! Eden-original structure over those rules.

use std::task::Poll;

use crate::SoundFiles;
use crate::device::{SoundData, SoundDevice, VoiceId, VoiceStart};
use crate::engine::{Fades, is_script};
use crate::envelope::Envelope;
use crate::flags;
use crate::mixer::Mixer;

/// A track's default fade-out, ms.
pub const DEFAULT_FADE_MS: u32 = 1000;

/// The music fade's clamp, ms.
pub const MAX_FADE_MS: u32 = 3500;

/// The music envelope's fixed tick, ms.
pub const ENVELOPE_TICK_MS: u32 = 50;

/// The `music` category id.
pub const MUSIC_CATEGORY_ID: u32 = 0x300A_2B5B;

/// Bits every track forces: category valid and streaming.
const FORCED_FLAGS: u32 = flags::STREAMING | flags::CATEGORY_VALID;

/// A track's handle.
#[derive(Clone, Copy, PartialEq, Eq, Hash, Debug)]
pub struct MusicId(u32);

/// A track's state.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
enum State {
    Queued,
    Playing(VoiceId),
    Dead,
}

/// One track.
#[derive(Debug)]
struct Track {
    id: MusicId,
    file_id: u32,
    flags: u32,
    volume: i32,
    envelope: Envelope,
    last_tick: u32,
    last_mb: i32,
    fade_ms: u32,
    state: State,
}

/// What a track needs from the engine for one step.
pub(crate) struct MusicCtx<'a> {
    pub(crate) device: &'a mut dyn SoundDevice,
    pub(crate) files: &'a mut dyn SoundFiles,
    pub(crate) mixer: &'a Mixer,
    /// The `music` category's INI volume, mB.
    pub(crate) category_volume: Option<i32>,
    pub(crate) fades: &'a mut Fades,
    pub(crate) now: u32,
}

/// The music queue. See the module docs.
#[derive(Debug, Default)]
pub struct MusicPlayer {
    queue: Vec<Track>,
    next_id: u32,
}

impl MusicPlayer {
    /// Queues a track and returns its handle.
    pub(crate) fn play(
        &mut self,
        file_id: u32,
        request_flags: u32,
        volume: i32,
        envelope: Envelope,
        ctx: &mut MusicCtx<'_>,
    ) -> MusicId {
        self.next_id = self.next_id.wrapping_add(1);
        let id = MusicId(self.next_id);
        let preempt = self
            .queue
            .first()
            .is_some_and(|head| head.flags & flags::NO_PREEMPT == 0);
        if preempt && let Some(head) = self.queue.first_mut() {
            signal_delete(head, ctx);
        }
        // The client's music object copies the caller's whole play info, volume
        // included, and forces two bits.
        self.queue.push(Track {
            id,
            file_id,
            flags: request_flags | FORCED_FLAGS,
            volume,
            envelope,
            last_tick: ctx.now,
            last_mb: crate::mixer::MIN_MILLIBELS,
            fade_ms: DEFAULT_FADE_MS,
            state: State::Queued,
        });
        id
    }

    /// True while the track exists, fade included.
    #[must_use]
    pub fn is_playing(&self, id: MusicId) -> bool {
        self.queue.iter().any(|t| t.id == id)
    }

    /// The owner closed its handle. A queued
    /// entry is unlinked; the head is signalled for deletion.
    pub(crate) fn close(&mut self, id: MusicId, ctx: &mut MusicCtx<'_>) {
        let Some(pos) = self.queue.iter().position(|t| t.id == id) else {
            return;
        };
        if pos == 0 {
            if let Some(head) = self.queue.first_mut() {
                signal_delete(head, ctx);
            }
        } else {
            self.queue.remove(pos);
        }
    }

    /// Music stop: drop the queued entries, signal the head for deletion
    /// with its own fade time.
    pub(crate) fn stop(&mut self, ctx: &mut MusicCtx<'_>) {
        self.queue.truncate(1);
        if let Some(head) = self.queue.first_mut() {
            signal_delete(head, ctx);
        }
    }

    /// A stop over `min(ms, 3500)`.
    pub(crate) fn fade(&mut self, ms: u32, ctx: &mut MusicCtx<'_>) {
        let ms = ms.min(MAX_FADE_MS);
        for track in &mut self.queue {
            track.fade_ms = ms;
        }
        self.stop(ctx);
    }

    /// Music clear: every object gone now; a running fade survives.
    pub(crate) fn clear(&mut self, ctx: &mut MusicCtx<'_>) {
        for track in &mut self.queue {
            if let State::Playing(voice) = track.state {
                ctx.device.stop(voice);
            }
        }
        self.queue.clear();
    }

    /// Music update: step the head; on its death keep only the newest.
    pub(crate) fn update(&mut self, ctx: &mut MusicCtx<'_>) {
        let Some(head) = self.queue.first_mut() else {
            return;
        };
        step(head, ctx);
        if head.state == State::Dead {
            if let Some(newest) = self.queue.pop()
                && newest.state != State::Dead
            {
                self.queue.clear();
                self.queue.push(newest);
            } else {
                self.queue.clear();
            }
        }
    }

    /// The head's volume after a mixer change.
    pub(crate) fn update_volume(&mut self, ctx: &mut MusicCtx<'_>) {
        if let Some(head) = self.queue.first_mut()
            && let State::Playing(voice) = head.state
        {
            let mb = compute(head, ctx);
            if mb != head.last_mb {
                head.last_mb = mb;
                ctx.device.update_volume(voice, mb);
            }
        }
    }

    /// The file id of the head track, for diagnostics.
    #[must_use]
    pub fn current(&self) -> Option<u32> {
        self.queue.first().map(|t| t.file_id)
    }
}

/// The track's computed volume.
fn compute(track: &Track, ctx: &MusicCtx<'_>) -> i32 {
    ctx.mixer
        .compute(track.flags, track.volume, 0, ctx.category_volume)
}

/// Signal a track for deletion.
fn signal_delete(track: &mut Track, ctx: &mut MusicCtx<'_>) {
    if let State::Playing(voice) = track.state
        && ctx.device.is_playing(voice)
    {
        ctx.fades
            .start(voice, track.last_mb, track.fade_ms, ctx.now);
    }
    track.state = State::Dead;
}

/// The head's step.
fn step(track: &mut Track, ctx: &mut MusicCtx<'_>) {
    match track.state {
        State::Queued => {
            let bytes = match ctx.files.read(track.file_id) {
                // On its way: the track waits at the head, and a newer
                // request still replaces it.
                Poll::Pending => return,
                Poll::Ready(Some(bytes)) => bytes,
                Poll::Ready(None) => {
                    tracing::debug!(file_id = track.file_id, "audio: music file missing");
                    track.state = State::Dead;
                    return;
                }
            };
            if is_script(&bytes) {
                tracing::debug!(
                    file_id = track.file_id,
                    "audio: music names a script; refused"
                );
                track.state = State::Dead;
                return;
            }
            if let Some(v) = track.envelope.first()
                && track.flags & flags::VOLUME_ENVELOPE != 0
            {
                track.volume = envelope_mb(v);
            }
            let mb = compute(track, ctx);
            let start = VoiceStart {
                millibels: mb,
                pan: None,
                frequency_scale: 1.0,
                looping: track.flags & eden_assets::sound::amp::LOOP_FLAGS != 0,
                lowpass_hz: None,
            };
            let data = SoundData::Stream(crate::decode::stream_payload(&bytes));
            match ctx.device.play(&data, &start) {
                Some(voice) => {
                    track.last_mb = mb;
                    track.last_tick = ctx.now;
                    track.state = State::Playing(voice);
                }
                None => track.state = State::Dead,
            }
        }
        State::Playing(voice) => {
            if !ctx.device.is_playing(voice) {
                track.state = State::Dead;
                return;
            }
            let dt = ctx.now.wrapping_sub(track.last_tick);
            if dt >= ENVELOPE_TICK_MS && track.flags & flags::VOLUME_ENVELOPE != 0 {
                track.last_tick = ctx.now;
                if let Some(v) = track.envelope.step(dt) {
                    track.volume = envelope_mb(v);
                }
                if track.envelope.finished() {
                    track.flags &= !flags::VOLUME_ENVELOPE;
                }
            }
            let mb = compute(track, ctx);
            if mb != track.last_mb {
                track.last_mb = mb;
                ctx.device.update_volume(voice, mb);
            }
        }
        State::Dead => {}
    }
}

/// An envelope value (carried as `f32`) as millibels.
#[expect(
    clippy::cast_possible_truncation,
    reason = "envelope millibels are -10000..=0"
)]
fn envelope_mb(v: f32) -> i32 {
    crate::mixer::clamp_millibels(v as i32)
}
