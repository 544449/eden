//! The world map's tile art read off the frame thread, so a zoom or a pan
//! does not hitch.
//!
//! A tile the frame wants and the resources do not hold yet goes to a loader
//! thread (the same kind as the agent models', `agent_view::model_loads`: one
//! thread, a job channel, its own `UiArt` on the archive); the decoded image
//! comes back and is staged ([`eden_ui::game::Resources::stage_image`]), and the
//! resources register it inside their per-frame decode budget, so the uploads
//! per frame stay bounded. Until then the tile is not drawn: the coarser
//! layer under it shows (zoomed in, the parchment under each detail chunk,
//! the zoomed-in render's order). The detail chunks around the visible ones are
//! asked for too, so a pan finds them read.
//!
//! Without `Gw.dat` a tile may have to be downloaded: it holds up no other,
//! and a failed download is tried again ([`UiArt::poll_image`]).
//!
//! The client reads its map art on the frame thread; the thread, the prefetch
//! ring (one chunk) and the order (visible first, then the ring) are Eden's.
//! Without a decode budget (a still picture) the art is read where it is drawn,
//! as before.

use std::collections::BTreeSet;
use std::sync::{Arc, mpsc};
use std::task::Poll;
use std::time::Duration;

use eden_client::ui_art::{UiArt, UiImage};
use eden_ui::game::Resources;

/// A decoded tile, or `None` when there is none.
type Landed = (u32, Option<Arc<UiImage>>);

/// How often the thread looks at the tiles that are on their way.
const LATE_POLL: Duration = Duration::from_millis(50);

/// The loader thread's ends.
struct Worker {
    jobs: mpsc::Sender<u32>,
    done: mpsc::Receiver<Landed>,
}

/// The tiles asked for and the thread that reads them.
#[derive(Default)]
pub struct TileLoader {
    worker: Option<Worker>,
    /// No thread would start: every read is the frame's.
    no_thread: bool,
    /// Asked, not back yet.
    pending: BTreeSet<u32>,
    /// No such tile, or no texture: never asked again (the frame skips them).
    failed: BTreeSet<u32>,
    /// Read, waiting for a frame's staging room
    /// ([`STAGED_PER_FRAME`]).
    ready: std::collections::VecDeque<Arc<UiImage>>,
    /// The staged tiles registered (so uploaded) this frame.
    uploaded: usize,
}

/// The tiles registered (so uploaded) per frame (8 tiles of 1 MiB in one frame
/// cost 17-33 ms of upload in a debug build); 2 MiB a frame keeps a landing
/// frame near a still one's cost.
const STAGED_PER_FRAME: usize = 2;

impl std::fmt::Debug for TileLoader {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("TileLoader")
            .field("pending", &self.pending.len())
            .field("failed", &self.failed.len())
            .finish_non_exhaustive()
    }
}

impl TileLoader {
    /// The tiles read since the last frame, staged into `res`.
    pub fn land(&mut self, res: &mut Resources) {
        self.uploaded = 0;
        let Some(worker) = self.worker.as_ref() else {
            return;
        };
        let mut ended = false;
        loop {
            match worker.done.try_recv() {
                Ok((_, Some(image))) => self.ready.push_back(image),
                Ok((file, None)) => {
                    self.pending.remove(&file);
                    self.failed.insert(file);
                }
                Err(mpsc::TryRecvError::Empty) => break,
                Err(mpsc::TryRecvError::Disconnected) => {
                    ended = true;
                    break;
                }
            }
        }
        if ended {
            // The thread ended (no art, or a panic) with tiles still asked:
            // the frame reads them from now on.
            self.worker = None;
            self.no_thread = true;
            self.pending.clear();
        }
        // Staged as they land; the uploads are bounded where they register
        // ([`Self::ready`]): a prefetched tile can wait staged for frames.
        for image in self.ready.drain(..) {
            self.pending.remove(&image.file_id);
            res.stage_image(image);
        }
    }

    /// Whether the frame may draw `file` now ([`Resources::image`] answers
    /// it without an art read); else it is asked of the thread (once) and
    /// `false`. Without a budget or a thread: `true` (the frame reads it).
    pub fn ready(&mut self, res: &Resources, file: u32) -> bool {
        if !res.budgeted() || self.no_thread || res.image_registered(file) {
            return true;
        }
        if res.image_known(file) {
            // Staged: registered (uploaded) while this frame has room.
            if self.uploaded < STAGED_PER_FRAME {
                self.uploaded = self.uploaded.saturating_add(1);
                return true;
            }
            return false;
        }
        self.ask(res, file);
        false
    }

    /// Asks the thread for `file` when the resources lack it (a prefetch).
    pub fn ask(&mut self, res: &Resources, file: u32) {
        if !res.budgeted()
            || self.no_thread
            || res.image_known(file)
            || self.pending.contains(&file)
            || self.failed.contains(&file)
        {
            return;
        }
        let Some(worker) = self.worker() else {
            return;
        };
        if worker.jobs.send(file).is_ok() {
            self.pending.insert(file);
        } else {
            // The thread ended (no art): the frame reads from now on.
            self.worker = None;
            self.no_thread = true;
        }
    }

    /// The thread, started on first use; `None` (and the frame's reads
    /// from then on) when it will not start or there is no archive.
    fn worker(&mut self) -> Option<&Worker> {
        if self.worker.is_none() && !self.no_thread {
            // The container first, the archive behind it.
            let dat = eden_base::profile::game_dat();
            let (jobs, queue) = mpsc::channel::<u32>();
            let (finished, done) = mpsc::channel::<Landed>();
            let spawned = std::thread::Builder::new()
                .name("world-map-tiles".to_owned())
                .spawn(move || {
                    eden_render::profile::thread_name("world-map-tiles");
                    if let Ok(art) = UiArt::open_game(None, dat.as_deref()) {
                        serve(art, &queue, &finished);
                    }
                });
            match spawned {
                Ok(_) => self.worker = Some(Worker { jobs, done }),
                Err(error) => {
                    eden_base::report(&format_args!(
                        "world map: no tile thread ({error}); reading on the frame thread"
                    ));
                    self.no_thread = true;
                }
            }
        }
        self.worker.as_ref()
    }
}

/// The tile thread: reads each tile asked in `queue` and sends it. One that
/// is on its way is looked at again every [`LATE_POLL`], between the others.
/// Ends when the map's host goes.
pub fn serve(mut art: UiArt, queue: &mpsc::Receiver<u32>, finished: &mpsc::Sender<Landed>) {
    let mut late = Vec::new();
    loop {
        let look_at = if late.is_empty() {
            match queue.recv() {
                Ok(file) => vec![file],
                Err(mpsc::RecvError) => return,
            }
        } else {
            match queue.recv_timeout(LATE_POLL) {
                Ok(file) => vec![file],
                Err(mpsc::RecvTimeoutError::Timeout) => std::mem::take(&mut late),
                Err(mpsc::RecvTimeoutError::Disconnected) => return,
            }
        };
        for file in look_at {
            match art.poll_image(file) {
                Poll::Pending => late.push(file),
                Poll::Ready(tile) => {
                    if finished.send((file, tile.ok())).is_err() {
                        return;
                    }
                }
            }
        }
    }
}

/// Each tile's fog alpha grid
/// (`Cartography::alpha_grid` over its world-map rect), kept until the
/// exploration grid changes (its generation): a tile's rect is fixed, so a
/// zoom or a pan reads the same grids again. The client builds its alpha grids
/// once per chunk too.
#[derive(Debug, Default)]
pub struct FogCache {
    generation: Option<u64>,
    grids: std::collections::HashMap<[u32; 4], Option<eden_ui::game::world_map::FogGrid>>,
}

/// The most grids kept (every tile of the largest world twice).
const FOG_GRIDS_MAX: usize = 4096;

impl FogCache {
    /// `wm`'s grid under `fog`, from the cache when it is current.
    pub fn grid(
        &mut self,
        fog: Option<&eden_client::maps::cartography::Cartography>,
        wm: [f32; 4],
    ) -> Option<eden_ui::game::world_map::FogGrid> {
        let fog = fog?;
        if self.generation != Some(fog.generation()) || self.grids.len() >= FOG_GRIDS_MAX {
            self.generation = Some(fog.generation());
            self.grids.clear();
        }
        self.grids
            .entry(wm.map(f32::to_bits))
            .or_insert_with(|| super::fog_grid(Some(fog), wm))
            .clone()
    }
}

/// The world map's tile art and fog grids across frames.
#[derive(Debug, Default)]
pub struct TileCache {
    pub loader: TileLoader,
    pub fog: FogCache,
}

#[cfg(any(test, feature = "test-support"))]
impl TileCache {
    /// With the test in the tile thread's place, at the other ends.
    pub fn over(jobs: mpsc::Sender<u32>, done: mpsc::Receiver<Landed>) -> Self {
        Self {
            loader: TileLoader {
                worker: Some(Worker { jobs, done }),
                ..TileLoader::default()
            },
            ..Self::default()
        }
    }
}

#[cfg(test)]
mod worker_tests {
    use std::sync::mpsc;

    use eden_ui::game::{FaceHeights, Resources};

    use super::{TileLoader, Worker};

    /// A tile thread that ended with tiles still asked gives them back to
    /// the frame: they are no longer pending and every read is the frame's.
    /// **Fails if** the disconnect goes unnoticed (those tiles never draw).
    #[test]
    fn a_dead_tile_thread_hands_its_tiles_to_the_frame() {
        let (jobs, _queue) = mpsc::channel::<u32>();
        let (finished, done) = mpsc::channel();
        drop(finished);
        let mut loader = TileLoader {
            worker: Some(Worker { jobs, done }),
            ..TileLoader::default()
        };
        loader.pending.insert(7);
        let mut res = Resources::synthetic(FaceHeights {
            per_step: vec![12, 14, 16, 22, 26],
            base: 12,
        });
        loader.land(&mut res);
        assert!(loader.pending.is_empty());
        assert!(loader.no_thread);
        assert!(loader.worker.is_none());
    }
}
