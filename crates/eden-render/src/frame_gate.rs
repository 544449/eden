//! **The frame in flight's gate** (two
//! frames in flight). Under [`crate::FramesInFlight::Two`] `present`
//! returns with the frame still on the GPU and leaves its fence here; the next
//! frame's CPU work (scene, props, agents, pose, world UI) then overlaps that
//! GPU work, and **every host write into a buffer a submitted frame may still
//! read waits the gate first**:
//!
//! - the render waits it before its own uploads (`WindowUi::render`);
//! - the writes that can come between a frame's start and its render wait it
//!   where they write: `MeshPass::upload_mesh` (a page a tracked draw holds:
//!   vulkano's `check_cpu_write` would refuse it with `AccessConflict`),
//!   `set_rig` / `set_fog` (mesh and translated passes), the terrain's
//!   `set_environment`, the prop program's `set_lights`.
//!
//! A wait with nothing held is a lock and a `None`. At most one frame is held,
//! and a wait on any thread returns only once it has finished
//! ([`FrameGate::wait`]).
//!
//! **Deferred host writes.** With [`FrameGate::set_deferred`]
//! on (the window, `frames_in_flight` 2), frame N+1 records while frame N is
//! still on the GPU: every host write a submitted frame may read goes through
//! [`FrameGate::write`], which queues it, and [`FrameGate::apply`] (the
//! render, after its record, before its submit; every other submission
//! first) waits the held frame and runs the queue in order. Recording names
//! buffers but never touches their bytes, so I2 holds with the writes behind
//! the gate instead of the record. Off, `write` waits and writes at once, as
//! before.
//!
//! Eden-original.

use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Mutex, PoisonError};

use crate::error::RenderError;

/// Proof that no earlier frame was in flight when it was made:
/// only [`FrameGate::waited`] makes one. `crate::untracked::Recorder` takes
/// one at its start, so an untracked secondary is never recorded while a
/// frame that could still read what it names is on the GPU (I2).
#[derive(Debug, Clone, Copy)]
pub struct Waited(());

/// The held frame's wait: blocks until its fence signals.
type Wait = Box<dyn FnOnce() -> Result<(), RenderError> + Send>;

/// A deferred host write ([`FrameGate::write`]): runs once the held frame
/// has finished.
pub type HostWrite = Box<dyn FnOnce() -> Result<(), RenderError> + Send>;

/// The presented frame still on the GPU, if any.
#[derive(Default)]
pub struct FrameGate {
    held: Mutex<Option<Wait>>,
    /// Host writes queue instead of waiting (module docs).
    deferred: AtomicBool,
    /// The queued writes, in call order.
    writes: Mutex<Vec<HostWrite>>,
    /// Held across a whole [`FrameGate::apply`].
    applying: Mutex<()>,
    /// A held frame's wait found the device lost ([`FrameGate::finish`]).
    lost: AtomicBool,
}

impl std::fmt::Debug for FrameGate {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("FrameGate")
            .field("holds", &self.holds())
            .finish()
    }
}

impl FrameGate {
    /// Holds a presented frame's `wait`; a frame already held finishes first.
    ///
    /// # Errors
    ///
    /// The earlier frame's wait failing (device lost).
    pub fn hold(&self, wait: Wait) -> Result<(), RenderError> {
        // The earlier frame is waited under the lock, as in `wait`.
        let mut held = self.held.lock().unwrap_or_else(PoisonError::into_inner);
        let earlier = self.finish(held.take());
        *held = Some(wait);
        earlier
    }

    /// Waits for the held frame, if any; a no-op otherwise. Returns only once
    /// that frame has finished, on every thread that calls it.
    ///
    /// **The wait runs WITH THE LOCK HELD**: a second thread's wait
    /// blocks until the first one's has finished and vulkano has released the
    /// frame's resources. Taken out and waited outside the lock, the second
    /// wait found nothing held and returned with the frame still on the GPU:
    /// the card preload's `set_fog` took the window's frame, and the frame
    /// thread's camera uniform write failed with `AccessConflict(DeviceRead)`
    /// after its acquire.
    ///
    /// Holding the lock cannot deadlock, because the held wait never reaches
    /// the gate again. Its only maker is `SwapchainTarget::present`, and its
    /// body is `FenceSignalFuture::wait` and then the drop of the future, a
    /// `FenceSignalFuture<PresentFuture<Box<dyn GpuFuture>>>` over the
    /// frame's `CommandBufferExecFuture` and its `SwapchainAcquireFuture`
    /// (joined with the atlas `SemaphoreSignalFuture` when there is one,
    /// `WindowUi::render_segments`). The wait runs `signal_finished`, which
    /// unlocks buffers and images. The drop releases the primary and its
    /// executed `UntrackedSecondary`s, whose kept objects are vulkano
    /// pipelines, layouts, descriptor sets and buffers (`untracked::Recorder::hold`).
    /// None of those runs Eden code: eden-render's only `Drop` impls are
    /// `mesh::registry::Claim`, `pipeline_cache`'s `Running`, and
    /// `render_workers`' `Finish`, `WaitAll` and `RenderWorkers`. None of them
    /// is held by a command buffer, and none calls `frame_gate()`.
    ///
    /// # Errors
    ///
    /// The held frame's wait failing (device lost).
    pub fn wait(&self) -> Result<(), RenderError> {
        let mut held = self.held.lock().unwrap_or_else(PoisonError::into_inner);
        self.finish(held.take())
    }

    /// Runs a taken frame's wait. A lost device stays lost, so **every later
    /// wait fails with it too**: a frame is waited once, by whoever comes
    /// first, and that may be a worker or an upload that only logs its
    /// error. The host must still hear of the loss to build a new renderer
    /// (whose device has its own gate).
    fn finish(&self, held: Option<Wait>) -> Result<(), RenderError> {
        let waited = held.map_or(Ok(()), |wait| wait());
        if waited.as_ref().is_err_and(RenderError::is_device_lost) {
            self.lost.store(true, Ordering::SeqCst);
        } else if self.lost.load(Ordering::SeqCst) {
            return Err(RenderError::device_lost("wait for a frame"));
        }
        waited
    }

    /// [`FrameGate::wait`], then the proof of it.
    ///
    /// # Errors
    ///
    /// The held frame's wait failing (device lost).
    pub fn waited(&self) -> Result<Waited, RenderError> {
        // Deferred, the proof is that every host write waits in
        // `apply`: recording itself reads no buffer bytes.
        if !self.deferred() {
            self.wait()?;
        }
        Ok(Waited(()))
    }

    /// Turns deferred host writes on or off. Turning them off
    /// applies what is queued.
    ///
    /// # Errors
    ///
    /// As [`FrameGate::apply`].
    pub fn set_deferred(&self, on: bool) -> Result<(), RenderError> {
        self.deferred.store(on, Ordering::SeqCst);
        if on { Ok(()) } else { self.apply() }
    }

    /// Whether host writes are deferred ([`FrameGate::set_deferred`]).
    #[must_use]
    pub fn deferred(&self) -> bool {
        self.deferred.load(Ordering::SeqCst)
    }

    /// A host write into a buffer a submitted frame may read: queued while
    /// deferred, else after [`FrameGate::wait`], at once. `write` must only
    /// write (it may run later, after other queued writes to the same
    /// buffer) and must not reach the gate.
    ///
    /// # Errors
    ///
    /// The wait failing, or `write`'s own error when it runs now.
    pub fn write(
        &self,
        write: impl FnOnce() -> Result<(), RenderError> + Send + 'static,
    ) -> Result<(), RenderError> {
        if self.deferred() {
            self.writes
                .lock()
                .unwrap_or_else(PoisonError::into_inner)
                .push(Box::new(write));
            return Ok(());
        }
        self.wait()?;
        write()
    }

    /// Drops `held` (images a frame in flight may still read through a
    /// descriptor set that no longer holds them) once that frame has
    /// finished, as [`FrameGate::write`] runs a write.
    pub fn retire(&self, held: impl Send + 'static) {
        let dropped = self.write(move || {
            drop(held);
            Ok(())
        });
        if let Err(error) = dropped {
            tracing::warn!(%error, "the frame before a release did not finish");
        }
    }

    /// Waits the held frame, then runs the queued writes in order. A no-op
    /// with nothing queued. Every submission that may read a queued buffer
    /// calls it first.
    ///
    /// **One apply at a time**: the queue is the device's, so a doll built on
    /// its worker took the window frame's writes, and the frame thread's apply
    /// found the queue empty and submitted while the worker still held the
    /// camera buffer's write lock (vulkano's `AlreadyInUse` panic at the
    /// submit). An apply now returns only once every write queued before it has
    /// run, whichever thread ran it.
    ///
    /// # Errors
    ///
    /// The wait failing (device lost), or the first write that fails (the
    /// rest still run).
    pub fn apply(&self) -> Result<(), RenderError> {
        let _applying = self.applying.lock().unwrap_or_else(PoisonError::into_inner);
        let writes =
            std::mem::take(&mut *self.writes.lock().unwrap_or_else(PoisonError::into_inner));
        if writes.is_empty() {
            return Ok(());
        }
        self.wait()?;
        let mut first = Ok(());
        for write in writes {
            if let Err(error) = write()
                && first.is_ok()
            {
                first = Err(error);
            }
        }
        first
    }

    /// [`FrameGate::write`] of `value` into `buffer`.
    ///
    /// # Errors
    ///
    /// As [`FrameGate::write`]; the map failing is `what`.
    pub fn write_value<T: vulkano::buffer::BufferContents + Send + Sync>(
        &self,
        buffer: &vulkano::buffer::Subbuffer<T>,
        value: T,
        what: &'static str,
    ) -> Result<(), RenderError> {
        let buffer = buffer.clone();
        self.write(move || {
            *buffer.write().map_err(RenderError::vulkan(what))? = value;
            Ok(())
        })
    }

    /// [`FrameGate::write`] of `rows` over the start of `buffer` (as many as
    /// fit; the rest of the buffer is kept).
    ///
    /// # Errors
    ///
    /// As [`FrameGate::write_value`].
    pub fn write_prefix<T: vulkano::buffer::BufferContents + Copy + Send + Sync>(
        &self,
        buffer: &vulkano::buffer::Subbuffer<[T]>,
        rows: Vec<T>,
        what: &'static str,
    ) -> Result<(), RenderError> {
        let buffer = buffer.clone();
        self.write(move || {
            let mut held = buffer.write().map_err(RenderError::vulkan(what))?;
            let n = held.len().min(rows.len());
            if let (Some(to), Some(from)) = (held.get_mut(..n), rows.get(..n)) {
                to.copy_from_slice(from);
            }
            Ok(())
        })
    }

    /// [`FrameGate::write`] running `edit` on `buffer`'s mapped contents.
    ///
    /// # Errors
    ///
    /// As [`FrameGate::write_value`].
    pub fn write_with<T: vulkano::buffer::BufferContents + ?Sized + Send + Sync>(
        &self,
        buffer: &vulkano::buffer::Subbuffer<T>,
        what: &'static str,
        edit: impl FnOnce(&mut T) + Send + 'static,
    ) -> Result<(), RenderError> {
        let buffer = buffer.clone();
        self.write(move || {
            edit(&mut *buffer.write().map_err(RenderError::vulkan(what))?);
            Ok(())
        })
    }

    /// How many host writes are queued.
    #[must_use]
    pub fn queued(&self) -> usize {
        self.writes
            .lock()
            .unwrap_or_else(PoisonError::into_inner)
            .len()
    }

    /// Whether a frame is held; behind a wait in progress, once it ends.
    #[must_use]
    pub fn holds(&self) -> bool {
        self.held
            .lock()
            .unwrap_or_else(PoisonError::into_inner)
            .is_some()
    }
}

#[cfg(test)]
mod tests {
    use std::sync::Arc;
    use std::sync::atomic::{AtomicUsize, Ordering};

    use super::FrameGate;

    /// **A HELD FRAME IS WAITED ONCE, BY THE FIRST WRITE AFTER IT; A SECOND
    /// HOLD WAITS THE FIRST.** Fails on a write that does not wait, or a frame
    /// waited twice.
    #[test]
    fn the_gate_waits_a_held_frame_once() {
        let gate = FrameGate::default();
        let waited = Arc::new(AtomicUsize::new(0));
        let wait = || -> super::Wait {
            let waited = Arc::clone(&waited);
            Box::new(move || {
                waited.fetch_add(1, Ordering::SeqCst);
                Ok(())
            })
        };
        assert!(gate.wait().is_ok(), "nothing held: no-op");
        gate.hold(wait()).expect("hold");
        assert!(gate.holds());
        gate.wait().expect("wait");
        assert_eq!(waited.load(Ordering::SeqCst), 1);
        gate.wait().expect("again");
        assert_eq!(waited.load(Ordering::SeqCst), 1, "waited once");
        gate.hold(wait()).expect("hold");
        gate.hold(wait()).expect("a second hold waits the first");
        assert_eq!(waited.load(Ordering::SeqCst), 2);
        assert!(gate.holds());
        // The proof is made only after the held frame's wait.
        let _proof = gate.waited().expect("waited");
        assert_eq!(waited.load(Ordering::SeqCst), 3);
        assert!(!gate.holds());
    }

    /// **A LOST DEVICE IS TOLD TO EVERY LATER WAIT**, not only to the first,
    /// which may be a worker's; another failure is told once. Fails on the loss
    /// given out once: the host never rebuilds.
    #[test]
    fn a_lost_device_fails_every_later_wait() {
        use crate::error::RenderError;

        let lost = |waited: Result<(), RenderError>| waited.is_err_and(|e| e.is_device_lost());
        let gate = FrameGate::default();
        gate.hold(Box::new(|| Err(RenderError::NoDepthAttachment)))
            .expect("hold");
        assert!(gate.wait().is_err());
        gate.wait().expect("another failure is told once");

        gate.set_deferred(true).expect("deferred");
        gate.hold(Box::new(|| Err(RenderError::device_lost("wait"))))
            .expect("hold");
        gate.write(|| Ok(())).expect("queued");
        assert!(lost(gate.apply()), "the first to wait");
        assert!(lost(gate.wait()), "and the next");
        assert!(lost(gate.hold(Box::new(|| Ok(())))));
        assert!(lost(gate.wait()), "whatever the later frame says");
    }

    /// **A SECOND THREAD'S WAIT RETURNS ONLY ONCE THE HELD FRAME IS FINISHED**,
    /// not while a first thread is still waiting it. Thread A waits a held
    /// frame whose wait blocks until released; thread B then waits the gate.
    /// Fails on: B returning at once, the frame still unfinished: the card
    /// preload's `set_fog` took the window's frame and the frame thread wrote a
    /// camera uniform the GPU was still reading.
    #[test]
    fn a_second_waiter_returns_only_once_the_held_frame_is_finished() {
        use std::sync::atomic::AtomicBool;
        use std::sync::mpsc::channel;
        use std::time::Duration;

        let gate = Arc::new(FrameGate::default());
        let finished = Arc::new(AtomicBool::new(false));
        let (started_tx, started) = channel();
        let (release, release_rx) = channel::<()>();
        {
            let finished = Arc::clone(&finished);
            gate.hold(Box::new(move || {
                started_tx.send(()).expect("started");
                release_rx.recv().expect("released");
                finished.store(true, Ordering::SeqCst);
                Ok(())
            }))
            .expect("hold");
        }
        let first = {
            let gate = Arc::clone(&gate);
            std::thread::spawn(move || gate.wait())
        };
        started
            .recv()
            .expect("the first waiter is inside the frame's wait");
        let (seen_tx, seen) = channel();
        let second = {
            let (gate, finished) = (Arc::clone(&gate), Arc::clone(&finished));
            std::thread::spawn(move || {
                let waited = gate.wait();
                seen_tx.send(finished.load(Ordering::SeqCst)).expect("seen");
                waited
            })
        };
        // The second waiter must still be waiting: an answer now came from
        // a wait that returned with the frame on the GPU.
        if let Ok(finished_then) = seen.recv_timeout(Duration::from_millis(100)) {
            panic!(
                "the second wait returned while the first still waited (finished: {finished_then})"
            );
        }
        release.send(()).expect("release");
        assert!(
            seen.recv().expect("the second wait returns"),
            "only after the frame finished"
        );
        first.join().expect("first").expect("first wait");
        second.join().expect("second").expect("second wait");
        assert!(!gate.holds());
    }

    /// **AN APPLY RETURNS ONLY ONCE THE WRITES QUEUED BEFORE IT HAVE RUN, EVEN
    /// WHEN ANOTHER THREAD'S APPLY TOOK THEM.** A worker's apply runs a write
    /// that blocks until released; the frame thread then applies. Fails on the
    /// frame thread's apply returning at once on the empty queue: the window
    /// submitted while the doll worker still held its camera buffer's write
    /// lock, and vulkano panicked.
    #[test]
    fn an_apply_waits_for_writes_another_thread_is_running() {
        use std::sync::atomic::AtomicBool;
        use std::sync::mpsc::channel;
        use std::time::Duration;

        let gate = Arc::new(FrameGate::default());
        gate.set_deferred(true).expect("deferred");
        let written = Arc::new(AtomicBool::new(false));
        let (started_tx, started) = channel();
        let (release, release_rx) = channel::<()>();
        {
            let written = Arc::clone(&written);
            gate.write(move || {
                started_tx.send(()).expect("started");
                release_rx.recv().expect("released");
                written.store(true, Ordering::SeqCst);
                Ok(())
            })
            .expect("queued");
        }
        let worker = {
            let gate = Arc::clone(&gate);
            std::thread::spawn(move || gate.apply())
        };
        started.recv().expect("the worker is inside the write");
        let (seen_tx, seen) = channel();
        let frame = {
            let (gate, written) = (Arc::clone(&gate), Arc::clone(&written));
            std::thread::spawn(move || {
                let applied = gate.apply();
                seen_tx.send(written.load(Ordering::SeqCst)).expect("seen");
                applied
            })
        };
        if let Ok(written_then) = seen.recv_timeout(Duration::from_millis(100)) {
            panic!(
                "the frame's apply returned while the worker still wrote (written: {written_then})"
            );
        }
        release.send(()).expect("release");
        assert!(
            seen.recv().expect("the frame's apply returns"),
            "only after the write"
        );
        worker.join().expect("worker").expect("worker apply");
        frame.join().expect("frame").expect("frame apply");
    }
}
