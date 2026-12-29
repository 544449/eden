//! One map load running on a worker thread, as the map window sees it.
//!
//! **The CPU half only.** Fetch, decode and bake run on the worker; the GPU
//! upload stays on the render thread, which owns the device. The window keeps
//! drawing and stays steerable meanwhile, and reads the worker's
//! [`LoadProgress`] to draw the bar.
//!
//! **Superseding is dropping.** A second click cancels the running load and
//! replaces it: the old worker sees [`LoadProgress::is_cancelled`] at its next
//! check and stops, and because its receiver is gone its result, if it still
//! produces one, is discarded rather than swapped in.
//!
//! The load itself: [`content`] decodes a map into what the viewer draws,
//! [`parts`] its foliage, props and water, through [`loaders`]' asset chains;
//! [`clock`] is the clock the loaded map then moves on.

use std::sync::Arc;
use std::sync::mpsc::{Receiver, TryRecvError, channel};

use eden_client::load_progress::LoadProgress;

pub mod clock;
pub mod content;
pub mod loaders;
pub mod parts;
pub mod spawn;

/// A load running on its own thread.
pub struct Background<T> {
    /// What is being loaded, for the status line.
    pub id: u32,
    /// Shared with the worker: it writes, the window reads.
    pub progress: Arc<LoadProgress>,
    result: Receiver<Option<T>>,
}

/// What [`Background::poll`] found.
#[derive(Debug, PartialEq, Eq)]
pub enum Poll<T> {
    /// Still running.
    Pending,
    /// Finished: `None` is "would not load".
    Ready(Option<T>),
    /// The worker ended without an answer -- it panicked.
    Lost,
}

impl<T: Send + 'static> Background<T> {
    /// Starts `work` on a named thread. `work` is handed the shared progress
    /// and should return early once it is cancelled.
    pub fn spawn(
        id: u32,
        work: impl FnOnce(&LoadProgress) -> Option<T> + Send + 'static,
    ) -> std::io::Result<Self> {
        let progress = Arc::new(LoadProgress::new());
        let worker = Arc::clone(&progress);
        let (send, result) = channel();
        std::thread::Builder::new()
            .name(format!("map-load-{id}"))
            .spawn(move || {
                // A failed send means the load was superseded; nobody wants it.
                let _ = send.send(work(&worker));
            })?;
        Ok(Self {
            id,
            progress,
            result,
        })
    }

    /// The worker's answer, without waiting.
    pub fn poll(&self) -> Poll<T> {
        match self.result.try_recv() {
            Ok(value) => Poll::Ready(value),
            Err(TryRecvError::Empty) => Poll::Pending,
            Err(TryRecvError::Disconnected) => Poll::Lost,
        }
    }

    /// Tells the worker to stop at its next check. The result, if any, is
    /// thrown away when `self` drops.
    pub fn cancel(&self) {
        self.progress.cancel();
    }
}

impl<T> Drop for Background<T> {
    /// A load nobody holds any more is told to stop at its next check, so
    /// every holder that lets one go cancels it, not only those that call
    /// [`Background::cancel`].
    fn drop(&mut self) {
        self.progress.cancel();
    }
}

#[cfg(test)]
mod tests {
    #![allow(clippy::expect_used, clippy::arithmetic_side_effects)]

    use super::{Background, Poll};
    use eden_client::load_progress::LoadStage;
    use std::sync::mpsc::channel;
    use std::time::{Duration, Instant};

    /// Polls until the load stops being `Pending`, or fails after a while.
    fn wait<T: Send + 'static>(load: &Background<T>) -> Poll<T> {
        let deadline = Instant::now() + Duration::from_secs(10);
        loop {
            match load.poll() {
                Poll::Pending if Instant::now() < deadline => {
                    std::thread::sleep(Duration::from_millis(5));
                }
                other => return other,
            }
        }
    }

    #[test]
    fn a_load_reports_progress_and_then_its_result() {
        let (go, gate) = channel::<()>();
        let load = Background::spawn(7, move |progress| {
            progress.begin(LoadStage::Props, 4);
            progress.advance_to(LoadStage::Props, 2);
            gate.recv().ok()?;
            Some("map")
        })
        .expect("a thread");
        // Held at the gate: pending, and its progress is visible from here.
        let deadline = Instant::now() + Duration::from_secs(10);
        while load.progress.snapshot().done < 2 && Instant::now() < deadline {
            std::thread::sleep(Duration::from_millis(1));
        }
        assert_eq!(load.poll(), Poll::Pending);
        let snap = load.progress.snapshot();
        assert_eq!(
            (snap.stage, snap.done, snap.total),
            (LoadStage::Props, 2, 4)
        );
        go.send(()).expect("the worker waits");
        assert_eq!(wait(&load), Poll::Ready(Some("map")));
    }

    /// A load let go without `cancel` (the session left the world while it
    /// loaded) is told to stop all the same. **Fails if** only an explicit
    /// cancel stops the worker.
    #[test]
    fn a_dropped_load_is_told_to_stop() {
        let (seen, saw) = channel::<bool>();
        let load = Background::spawn(4, move |progress| {
            let deadline = Instant::now() + Duration::from_secs(10);
            while !progress.is_cancelled() && Instant::now() < deadline {
                std::thread::sleep(Duration::from_millis(1));
            }
            let _ = seen.send(progress.is_cancelled());
            None::<u32>
        })
        .expect("a thread");
        drop(load);
        assert_eq!(saw.recv_timeout(Duration::from_secs(10)), Ok(true));
    }

    #[test]
    fn a_worker_that_panics_is_lost_not_pending_forever() {
        let load: Background<u32> = Background::spawn(3, |_| -> Option<u32> {
            // The panic is the point of the test.
            #[allow(clippy::panic)]
            {
                panic!("decode failed")
            }
        })
        .expect("a thread");
        assert_eq!(wait(&load), Poll::Lost);
        let failed = Background::spawn(4, |_| None::<u32>).expect("a thread");
        assert_eq!(wait(&failed), Poll::Ready(None));
    }
}
