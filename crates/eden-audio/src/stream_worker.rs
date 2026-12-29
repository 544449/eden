//! The stream decode worker: the client's MP3 streaming on the sound thread,
//! filling each streaming voice's ring.
//!
//! - Every music track and every large asset that is not trimmed-and-looping
//!   streams; the decoded PCM never exists whole.
//! - The ring holds [`RING_SECONDS`] of audio. **Eden's** size: the client's
//!   ring is 152 decoded MPEG frames (~3.97 s at 44.1 kHz stereo).
//! - **At the end of the stream a looping voice restarts the decoder on the
//!   same bytes**, as the client's buffer fill does under `flags & 0x4010`; a
//!   non-looping one drops its producer, which the mixer reads as the end.
//! - A voice the mixer ended abandons its consumer; the worker then drops
//!   the job.
//!
//! The worker sleeps [`IDLE_MS`] whenever no ring had room. Eden-original.

use std::sync::Arc;
use std::sync::mpsc::{self, Receiver, RecvTimeoutError, Sender};
use std::time::Duration;

use rodio::Source;
use rtrb::{Producer, RingBuffer};

use crate::decode::{Mp3Decoder, open_mp3};
use crate::mix::SlotInput;

/// Seconds of PCM one stream ring holds.
pub(crate) const RING_SECONDS: usize = 2;

/// How long the worker sleeps when every ring is full.
pub(crate) const IDLE_MS: u64 = 5;

/// Samples moved per job per pass, so one stream cannot starve the others.
const CHUNK: usize = 8192;

/// One stream being filled.
struct Job {
    bytes: Arc<[u8]>,
    decoder: Option<Mp3Decoder>,
    producer: Producer<f32>,
    looping: bool,
}

/// What [`StreamWorker::start`] hands the mixer.
pub(crate) struct StreamStart {
    pub(crate) input: SlotInput,
    pub(crate) channels: u16,
    pub(crate) rate: u32,
}

/// The worker thread's handle. Dropping it ends the thread once its jobs are
/// gone.
pub(crate) struct StreamWorker {
    jobs: Option<Sender<Job>>,
}

impl std::fmt::Debug for StreamWorker {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("StreamWorker").finish_non_exhaustive()
    }
}

impl StreamWorker {
    /// Spawns the worker. `None` if the thread will not start.
    pub(crate) fn spawn() -> Option<Self> {
        let (tx, rx) = mpsc::channel();
        std::thread::Builder::new()
            .name("eden-audio-stream".to_owned())
            .spawn(move || run(&rx))
            .inspect_err(|e| tracing::warn!(error = %e, "audio: cannot start the stream worker"))
            .ok()?;
        Some(Self { jobs: Some(tx) })
    }

    /// Opens a decoder over `mpeg`, makes its ring, and gives the producer
    /// half to the worker. `None` when the frames do not open.
    pub(crate) fn start(&self, mpeg: Arc<[u8]>, looping: bool) -> Option<StreamStart> {
        let decoder = match open_mp3(Arc::clone(&mpeg)) {
            Ok(d) => d,
            Err(e) => {
                tracing::debug!(error = %e, "audio: stream will not open");
                return None;
            }
        };
        let channels = decoder.channels().get();
        let rate = decoder.sample_rate().get();
        let capacity = usize::try_from(rate)
            .unwrap_or(48_000)
            .saturating_mul(usize::from(channels))
            .saturating_mul(RING_SECONDS);
        let (producer, consumer) = RingBuffer::new(capacity.max(CHUNK));
        self.jobs
            .as_ref()?
            .send(Job {
                bytes: mpeg,
                decoder: Some(decoder),
                producer,
                looping,
            })
            .ok()?;
        Some(StreamStart {
            input: SlotInput::Stream(consumer),
            channels,
            rate,
        })
    }
}

/// The worker loop.
fn run(jobs: &Receiver<Job>) {
    let mut active: Vec<Job> = Vec::new();
    loop {
        // Take new jobs; when idle, wait for one rather than spin.
        let wait = if active.is_empty() {
            Duration::from_secs(1)
        } else {
            Duration::from_millis(IDLE_MS)
        };
        match jobs.recv_timeout(wait) {
            Ok(job) => active.push(job),
            Err(RecvTimeoutError::Disconnected) if active.is_empty() => return,
            Err(_) => {}
        }
        while let Ok(job) = jobs.try_recv() {
            active.push(job);
        }
        active.retain_mut(fill);
    }
}

/// Fills one ring as far as it has room. `false` when the job is finished.
fn fill(job: &mut Job) -> bool {
    if job.producer.is_abandoned() {
        return false;
    }
    let room = job.producer.slots().min(CHUNK);
    for _ in 0..room {
        let sample = job.decoder.as_mut().and_then(Iterator::next);
        match sample {
            Some(s) => {
                let _ = job.producer.push(s);
            }
            None if job.looping => {
                job.decoder = open_mp3(Arc::clone(&job.bytes)).ok();
                if job.decoder.is_none() {
                    return false;
                }
            }
            // The end: dropping the producer tells the mixer.
            None => return false,
        }
    }
    true
}
