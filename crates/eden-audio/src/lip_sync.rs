//! The client's lip-sync filter, the type-0 sound filter a voice
//! played with flag `0x10000` gets when the cache plays it, and how the
//! client's lip-sync query reads it.
//!
//! **The analysis** (run once over the decoded
//! 16-bit buffer): the samples (interleaved, every channel counted) in windows
//! of `nSamplesPerSec / 1000` (about a millisecond of mono); each window's peak
//! `|s|` drives a clamped spring, and one value per window goes into a ring:
//!
//! ```text
//! a = (peak · (1/32768) · 0.9 − pos) − vel, clamped to [−4e−5, 9e−5]
//! vel += a; pos += vel
//! pos < 0 → pos = 0, vel = 0;  pos > 0.4 → pos = 0.4, vel = 0
//! ```
//!
//! **The read**: the ring's read index starts at
//! [`LIP_SYNC_LEAD`] and its write index at 0, so the mouth leads the voice by
//! 200 windows. Each sound frame the voice is handed the milliseconds elapsed
//! since the last (`now − last`, at least 1) to advance by; the read answers
//! the entry at the read index, then moves it on by that many, never past the
//! write index; caught up, it answers `0`. Before the buffer is analysed it
//! answers the spring's position (`0`).
//!
//! Eden's decoder hands `f32` samples; they are taken back to 16 bits (`×
//! 32768`, rounded, clamped) before the analysis. A voice too short to reach
//! the lead reads `0` throughout (the client reads the ring's zeroed tail).

/// The read index's start: how many windows the lip sync leads the voice by.
pub const LIP_SYNC_LEAD: usize = 200;
/// `3.0517578e-05`: one 16-bit step.
pub const SAMPLE_SCALE: f32 = 1.0 / 32_768.0;
/// The peak's gain (`0.9`).
pub const PEAK_GAIN: f32 = 0.9;
/// The spring's step clamp, low (`-4e-05`).
pub const STEP_MIN: f32 = -4e-5;
/// The spring's step clamp, high (`9e-05`).
pub const STEP_MAX: f32 = 9e-5;
/// The most the mouth opens (`0.4`).
pub const OPEN_MAX: f32 = 0.4;
/// `nSamplesPerSec / 1000`: samples per window.
pub const WINDOWS_PER_SECOND: u32 = 1000;

/// A decoded `f32` sample as the client's 16-bit one.
#[must_use]
pub fn to_i16(sample: f32) -> i16 {
    #[expect(
        clippy::cast_possible_truncation,
        reason = "clamped to the i16 range first"
    )]
    let s = (sample * 32_768.0).round().clamp(-32_768.0, 32_767.0) as i16;
    s
}

/// The analysis of a whole decoded buffer: one value per window, in order.
#[must_use]
#[allow(clippy::integer_division, reason = "the window is whole samples")]
pub fn lip_sync_track(samples: &[i16], samples_per_sec: u32) -> Vec<f32> {
    let window = samples_per_sec / WINDOWS_PER_SECOND;
    let mut out = Vec::new();
    let (mut peak, mut count, mut pos, mut vel) = (0.0_f32, 0_u32, 0.0_f32, 0.0_f32);
    for &s in samples {
        if count == window {
            let step = ((peak * SAMPLE_SCALE * PEAK_GAIN - pos) - vel).clamp(STEP_MIN, STEP_MAX);
            vel += step;
            pos += vel;
            if pos < 0.0 || OPEN_MAX < pos {
                pos = if pos < 0.0 { 0.0 } else { OPEN_MAX };
                vel = 0.0;
            }
            out.push(pos);
            count = 0;
            peak = 0.0;
        }
        peak = peak.max(f32::from(s).abs());
        count = count.saturating_add(1);
    }
    out
}

/// The lip-sync query over a voice's track: the read side of the ring.
#[derive(Clone, Debug, PartialEq)]
pub struct LipSyncReader {
    track: Vec<f32>,
    read: usize,
}

impl LipSyncReader {
    /// A voice's reader over its analysed `track`, at [`LIP_SYNC_LEAD`].
    #[must_use]
    pub fn new(track: Vec<f32>) -> Self {
        Self {
            track,
            read: LIP_SYNC_LEAD,
        }
    }

    /// One sound frame `elapsed_ms` after the last (advance, then
    /// read): the value at the read index, which then moves on.
    pub fn next(&mut self, elapsed_ms: u64) -> f32 {
        let Some(&value) = self.track.get(self.read) else {
            return 0.0;
        };
        let step = usize::try_from(elapsed_ms.max(1)).unwrap_or(usize::MAX);
        self.read = self.read.saturating_add(step).min(self.track.len());
        value
    }
}

#[cfg(test)]
mod tests {
    #![allow(clippy::float_cmp, reason = "exact f32 values")]

    use super::{LIP_SYNC_LEAD, LipSyncReader, OPEN_MAX, STEP_MAX, lip_sync_track, to_i16};

    /// One window per millisecond of 1 kHz-per-window audio: silence holds
    /// the mouth shut; a loud window moves it by at most the step clamp, and
    /// it never opens past 0.4. Catches a missing clamp or a peak not reset per
    /// window.
    #[test]
    fn the_spring_opens_slowly_and_never_past_its_limit() {
        let rate = 2000; // two samples per window
        let silent = vec![0_i16; 20];
        assert!(lip_sync_track(&silent, rate).iter().all(|&v| v == 0.0));
        let loud = vec![i16::MAX; 20_000];
        let track = lip_sync_track(&loud, rate);
        assert_eq!(track.first(), Some(&STEP_MAX));
        assert!(track.iter().all(|&v| (0.0..=OPEN_MAX).contains(&v)));
        assert_eq!(to_i16(1.5), i16::MAX);
        assert_eq!(to_i16(-1.0), i16::MIN);
    }

    /// The read starts 200 windows in, moves by the elapsed milliseconds,
    /// stops at the end and then answers 0. Catches a read from 0 or past the
    /// end.
    #[test]
    fn the_reader_leads_by_two_hundred_and_ends_at_zero() {
        let track: Vec<f32> = (0..300_u16).map(f32::from).collect();
        let mut r = LipSyncReader::new(track);
        assert_eq!(LIP_SYNC_LEAD, 200);
        assert_eq!(r.next(16), 200.0);
        assert_eq!(r.next(0), 216.0, "at least one");
        assert_eq!(r.next(1000), 217.0);
        assert_eq!(r.next(16), 0.0);
        assert_eq!(LipSyncReader::new(vec![1.0; 10]).next(16), 0.0);
    }
}
