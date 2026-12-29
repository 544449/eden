//! The backdrop's decoded files: a chapter's scene, its effects and its
//! water, decoded side by side off the frame thread.
//!
//! [`start`] begins the decode before the window opens, so the art, the
//! strings and the renderer open beside it; [`take`] waits for it. The files
//! are then kept for the process: the return to character select and a new
//! device upload them again without a read. They hold no GPU object.

use std::path::PathBuf;
use std::sync::{Arc, Mutex, MutexGuard, PoisonError};
use std::thread::JoinHandle;

use eden_client::props::effects::PropEffects;
use eden_client::scene::water::PregameWater;
use eden_client::{PregameLoader, SceneGeometry};

/// One chapter's files as they were decoded.
#[derive(Debug)]
pub(super) struct SceneFiles {
    pub(super) scene: SceneGeometry,
    /// At their start: a backdrop steps its own copy.
    pub(super) effects: PropEffects,
    pub(super) water: Option<PregameWater>,
}

impl SceneFiles {
    fn decode(loader: &PregameLoader, chapter_pref: u32) -> Self {
        std::thread::scope(|scope| {
            let effects = scope
                .spawn(|| loader.scene_effects(chapter_pref, eden_client::ScenePolicy::default()));
            let water = scope.spawn(|| loader.water(chapter_pref));
            let scene = loader.scene(chapter_pref);
            Self {
                scene,
                effects: joined(effects.join()),
                water: joined(water.join()),
            }
        })
    }
}

impl SceneFiles {
    /// Whether every file was there (data may still be downloading).
    fn whole(&self) -> bool {
        self.scene.whole()
            && self.water.as_ref().is_none_or(|w| {
                w.water.pattern_texture.is_some() && w.water.perturb_texture.is_some()
            })
    }
}

/// A worker's value; its panic goes on here.
pub(super) fn joined<T>(result: std::thread::Result<T>) -> T {
    result.unwrap_or_else(|panic| std::panic::resume_unwind(panic))
}

/// What a decode depends on.
#[derive(Debug, Clone, PartialEq, Eq)]
struct Key {
    chapter_pref: u32,
    game_dat: Option<PathBuf>,
    /// The texture packs' list.
    mods: u64,
}

impl Key {
    fn now(chapter_pref: u32) -> Self {
        Self::of(chapter_pref, crate::launcher::profile::game_dat())
    }

    fn of(chapter_pref: u32, game_dat: Option<PathBuf>) -> Self {
        Self {
            chapter_pref,
            game_dat,
            mods: eden_client::texmod_hook::generation(),
        }
    }
}

enum Files {
    /// `None`: no source would open.
    Coming(JoinHandle<Option<SceneFiles>>),
    Ready(Arc<SceneFiles>),
}

/// The last chapter's files, coming or ready.
struct Store(Mutex<Option<(Key, Files)>>);

static HELD: Store = Store::new();

/// Starts decoding `chapter_pref`'s files on a worker, unless they are held.
/// Without a thread, [`take`] decodes them.
pub(super) fn start(chapter_pref: u32) {
    HELD.start(Key::now(chapter_pref));
}

/// [`start`] before the session has its archive: `game_dat` is the one the
/// launcher will hand it.
pub(super) fn start_from(chapter_pref: u32, game_dat: PathBuf) {
    HELD.start(Key::of(chapter_pref, Some(game_dat)));
}

/// Waits for a running decode, which holds the game data open, and drops the
/// files: the game data is about to change.
pub(super) fn end() {
    HELD.end();
}

/// `chapter_pref`'s files: the held ones, waited for, else decoded here from
/// `loader`. Kept for the next call when they are whole.
pub(super) fn take(loader: &PregameLoader, chapter_pref: u32) -> Arc<SceneFiles> {
    HELD.take(loader, Key::now(chapter_pref))
}

impl Store {
    const fn new() -> Self {
        Self(Mutex::new(None))
    }

    fn held(&self) -> MutexGuard<'_, Option<(Key, Files)>> {
        self.0.lock().unwrap_or_else(PoisonError::into_inner)
    }

    fn start(&self, key: Key) {
        let mut held = self.held();
        if held.as_ref().is_some_and(|(of, _)| *of == key) {
            return;
        }
        // Another decode ends first: `end` could not wait for it any more.
        if let Some((_, Files::Coming(other))) = held.take() {
            drop(other.join());
        }
        let (game_dat, chapter_pref) = (key.game_dat.clone(), key.chapter_pref);
        let worker = std::thread::Builder::new()
            .name("eden-backdrop".to_owned())
            .spawn(move || {
                let loader =
                    PregameLoader::open_container_then_legacy(None, game_dat.as_deref()).ok()?;
                Some(SceneFiles::decode(&loader, chapter_pref))
            });
        if let Ok(worker) = worker {
            *held = Some((key, Files::Coming(worker)));
        }
    }

    fn end(&self) {
        let held = self.held().take();
        if let Some((_, Files::Coming(worker))) = held {
            drop(worker.join());
        }
    }

    fn take(&self, loader: &PregameLoader, key: Key) -> Arc<SceneFiles> {
        let held = self.held().take();
        let ours = match held {
            Some((of, files)) if of == key => Some((of, files)),
            Some((_, Files::Coming(other))) => {
                drop(other.join());
                None
            }
            _ => None,
        };
        let files = match ours {
            Some((_, Files::Ready(files))) => Some(files),
            Some((_, Files::Coming(worker))) => worker.join().ok().flatten().map(Arc::new),
            None => None,
        }
        .unwrap_or_else(|| Arc::new(SceneFiles::decode(loader, key.chapter_pref)));
        if files.whole() {
            *self.held() = Some((key, Files::Ready(Arc::clone(&files))));
        }
        files
    }
}

#[cfg(test)]
mod tests {
    use super::{Files, Key, Store};
    use crate::ui_pregame::backdrop::backdrop_loader;
    use std::sync::Arc;

    /// [`Store::end`] returns only when the decode has let go of the game
    /// data, and keeps nothing of it.
    ///
    /// Fails when `end` or `start` does not join.
    #[test]
    fn the_end_waits_for_the_decode() {
        use std::sync::atomic::{AtomicBool, Ordering};
        let done = Arc::new(AtomicBool::new(false));
        let slow = || {
            let done = Arc::clone(&done);
            Files::Coming(std::thread::spawn(move || {
                std::thread::sleep(std::time::Duration::from_millis(40));
                done.store(true, Ordering::SeqCst);
                None
            }))
        };
        let store = Store::new();
        *store.held() = Some((Key::of(0, None), slow()));
        store.end();
        assert!(done.swap(false, Ordering::SeqCst), "still decoding");
        assert!(store.held().is_none());
        // Another archive's decode in its place.
        *store.held() = Some((Key::of(0, None), slow()));
        store.start(Key::of(0, Some("no-such.dat".into())));
        assert!(done.load(Ordering::SeqCst), "replaced, still decoding");
        store.end();
    }

    /// Real archive: every chapter decodes whole, so what [`Store::start`]
    /// began is what the next loads take, until another chapter is asked for.
    ///
    /// Fails when `take` does not keep what it took, or keeps it for any
    /// chapter.
    #[test]
    fn the_started_files_serve_every_later_load_of_their_chapter() {
        let game_dat = std::env::var_os("EDEN_GAME_DAT").map(std::path::PathBuf::from);
        let Some(loader) = game_dat
            .as_deref()
            .and_then(|dat| backdrop_loader(None, Some(dat)))
        else {
            assert!(
                std::env::var("EDEN_REQUIRE_GAME_DAT").as_deref() != Ok("1"),
                "EDEN_REQUIRE_GAME_DAT=1 and no EDEN_GAME_DAT that opens"
            );
            println!("SKIPPED -- NOT A PASS: set EDEN_GAME_DAT to a copy of the retail archive");
            return;
        };
        // The packs' count held: a test beside this one may install some.
        let key = |chapter_pref| Key {
            chapter_pref,
            game_dat: game_dat.clone(),
            mods: 0,
        };
        let store = Store::new();
        for chapter in 0..4 {
            *store.held() = None;
            store.start(key(chapter));
            assert!(matches!(
                store.held().as_ref(),
                Some((of, Files::Coming(_))) if *of == key(chapter)
            ));
            let first = store.take(&loader, key(chapter));
            assert!(first.whole(), "chapter pref {chapter}");
            store.start(key(chapter));
            assert!(Arc::ptr_eq(&first, &store.take(&loader, key(chapter))));
            // Changed in the Options: nothing started it.
            let other = store.take(&loader, key((chapter + 1) % 4));
            assert!(!Arc::ptr_eq(&first, &other), "another chapter's files");
        }
    }
}
