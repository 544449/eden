//! The full-decode worker: the client's MP3 decode task on the sound
//! thread. A small asset (or a large trimmed
//! looping one) is decoded whole, trims applied, off the game thread; the
//! engine starts the voices waiting on it when the result arrives, as
//! the client's decode-complete query hands the cache entry its buffer.
//!
//! Eden-original.

use std::sync::Arc;
use std::sync::mpsc::{self, Receiver, Sender};

use crate::decode::{DecodeError, decode_full};
use crate::device::Pcm;

/// A finished decode.
pub(crate) struct Decoded {
    pub(crate) file_id: u32,
    pub(crate) result: Result<Pcm, DecodeError>,
}

/// The worker's handle.
pub(crate) struct DecodeWorker {
    jobs: Sender<(u32, Arc<[u8]>)>,
    results: Receiver<Decoded>,
}

impl std::fmt::Debug for DecodeWorker {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("DecodeWorker").finish_non_exhaustive()
    }
}

impl DecodeWorker {
    /// Spawns the worker. `None` if the thread will not start; the engine
    /// then decodes on its own thread.
    pub(crate) fn spawn() -> Option<Self> {
        Self::spawn_with(decode_full)
    }

    /// [`Self::spawn`] over `decode`. A decode that panics is a failed
    /// decode, not the end of the worker: the voices waiting on that file
    /// are answered, and later files still decode.
    fn spawn_with(decode: fn(&[u8]) -> Result<Pcm, DecodeError>) -> Option<Self> {
        let (jobs, job_rx) = mpsc::channel::<(u32, Arc<[u8]>)>();
        let (result_tx, results) = mpsc::channel();
        std::thread::Builder::new()
            .name("eden-audio-decode".to_owned())
            .spawn(move || {
                while let Ok((file_id, bytes)) = job_rx.recv() {
                    let result =
                        std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| decode(&bytes)))
                            .unwrap_or_else(|_| {
                                Err(DecodeError::Decoder("the decoder panicked".to_owned()))
                            });
                    if result_tx.send(Decoded { file_id, result }).is_err() {
                        return;
                    }
                }
            })
            .inspect_err(|e| tracing::warn!(error = %e, "audio: cannot start the decode worker"))
            .ok()?;
        Some(Self { jobs, results })
    }

    /// Queues a decode. `false` if the worker is gone.
    pub(crate) fn request(&self, file_id: u32, bytes: Arc<[u8]>) -> bool {
        self.jobs.send((file_id, bytes)).is_ok()
    }

    /// Decodes finished since the last call.
    pub(crate) fn finished(&self) -> impl Iterator<Item = Decoded> + '_ {
        self.results.try_iter()
    }
}

#[cfg(test)]
mod tests {
    use std::time::{Duration, Instant};

    use super::DecodeWorker;
    use crate::decode::DecodeError;
    use crate::device::{Pcm, WaveFormat};

    /// Panics on an empty asset, decodes anything else to one sample.
    #[expect(
        clippy::unnecessary_wraps,
        reason = "the worker's decoder signature is fallible"
    )]
    fn fragile(bytes: &[u8]) -> Result<Pcm, DecodeError> {
        assert!(!bytes.is_empty(), "a decoder defect");
        Ok(Pcm {
            format: WaveFormat {
                channels: 1,
                samples_per_sec: 22_050,
                bits_per_sample: 16,
            },
            samples: std::sync::Arc::from(vec![0.0_f32]),
        })
    }

    /// **A decode that panics is answered as a failure and the worker
    /// decodes on.** With no `catch_unwind`: the thread dies with the file, its
    /// voices wait for good and no later file decodes.
    #[test]
    fn a_panicking_decode_fails_its_file_and_the_worker_lives_on() {
        let worker = DecodeWorker::spawn_with(fragile).expect("the worker starts");
        assert!(worker.request(1, std::sync::Arc::from(Vec::new())));
        let mut answers = Vec::new();
        let deadline = Instant::now() + Duration::from_secs(5);
        let mut second_sent = false;
        while answers.len() < 2 && Instant::now() < deadline {
            answers.extend(worker.finished().map(|d| (d.file_id, d.result.is_ok())));
            if !second_sent && !answers.is_empty() {
                second_sent = worker.request(2, std::sync::Arc::from(vec![1_u8]));
                assert!(second_sent, "the worker is still there");
            }
            std::thread::sleep(Duration::from_millis(5));
        }
        assert_eq!(answers, vec![(1, false), (2, true)]);
    }
}
