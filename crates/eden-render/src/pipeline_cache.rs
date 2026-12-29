//! The device's `VkPipelineCache`, kept in a file between runs.
//!
//! The vendored vulkano
//! sorts the vertex attributes and the specialization constants, so the same
//! pipeline is the same create-info in every run.
//! Every `GraphicsPipeline::new` in this crate passes `of`'s cache.
//!
//! **The file** (`EDENPC02`): magic, the Eden frame version, the driver
//! version, the body's length and XXH3-64,
//! then the body exactly as `vkGetPipelineCacheData` returned it. A body is
//! handed to the driver only when the frame checks AND the body's own Vulkan
//! header (version one: vendor, device, `pipelineCacheUUID`) names this
//! device; anything else is discarded and the cache starts empty.
//! `PipelineCache::new` is `unsafe` because the driver trusts those bytes.
//! `EDENPC01` framed the body with a bit-at-a-time CRC-32,
//! 261 ms of a 57 MB file on each load and each save; XXH3-64 takes
//! 2 ms. An `EDENPC01` file is refused once (its own reason in the log) and
//! the next save writes `EDENPC02`.
//!
//! **Writes** ([`save`]): through a temporary file and a rename, only when the
//! data's length changed since the last write (a driver reorders the same
//! entries; a new pipeline grows the data), and never past [`MAX_BODY`]: a larger
//! body is not written and the file already there is kept as it is (a good
//! cache is never thrown away for growing), with one warning per run that
//! names both sizes.
//!
//! **Reads** (`open`) allocate at most the frame + [`MAX_READ`] bytes: a
//! larger file is refused unread, the session starts an empty cache and the
//! next save replaces the file. The frame's own length field never sizes an
//! allocation.
//!
//! **Reads only after a build** ([`pending`]): `get_data` of a full cache is
//! not free (measured on a 46-48 MB file: 82-160 ms),
//! so [`save`] reads the data only when a pipeline was built (`of` was
//! asked) since the last read, or within [`SETTLE`] before it, or when the
//! file did not give the cache its data. [`spawn_save`] runs a save on a
//! worker: a `VkPipelineCache` is internally synchronised (Vulkan spec, "Host
//! Synchronization"; not created `EXTERNALLY_SYNCHRONIZED`), so `get_data`
//! may run beside a build, and the list's lock is not held across it.
//!
//! **Stated limit:** without the vendored sort every multi-attribute pipeline
//! still misses; the file then holds hits for the few-attribute passes
//! only and grows each run until [`MAX_BODY`] stops it growing.

use std::path::PathBuf;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex, MutexGuard, Weak};
use std::time::{Duration, Instant};

use vulkano::device::{Device, DeviceOwned};
use vulkano::pipeline::cache::{PipelineCache, PipelineCacheCreateInfo};

use crate::error::RenderError;

/// The frame's magic.
const MAGIC: [u8; 8] = *b"EDENPC02";
/// The previous frame's magic (its check a CRC-32): refused, rebuilt.
const MAGIC_CRC32: [u8; 8] = *b"EDENPC01";
/// Bytes before the body: magic, driver version, body length, XXH3-64.
const FRAME: usize = 8 + 4 + 8 + 8;
/// The largest body written, Eden's own bound.
pub const MAX_BODY: usize = 256 * 1024 * 1024;
/// The largest body read, Eden's own bound: past it the cache starts anew.
/// The driver takes the whole body in at every start (one AMD driver: 216 MB
/// cost about 550 ms, 7 MB nothing seen). There an executable of another file
/// name (its case too; the folder is no matter) used none of the entries and
/// added its own, 15 to 24 MB each time, which never leave the file.
/// A file refused costs every map its first load again where the driver holds
/// nothing of its own: up to 2 s of standstill for a map. That driver keeps a
/// second cache by the executable's path, so there it is felt mostly under a
/// new name or folder. Lower on Android, where a save's copy of the data is a
/// larger part of the memory.
pub const MAX_READ: usize = if cfg!(target_os = "android") { 96 } else { 192 } * 1024 * 1024;
/// `VkPipelineCacheHeaderVersionOne`: size, version, vendor, device, UUID.
const VK_HEADER: usize = 4 + 4 + 4 + 4 + 16;
/// `VK_PIPELINE_CACHE_HEADER_VERSION_ONE`.
const VK_HEADER_VERSION_ONE: u32 = 1;

/// A build asked for this long before a read is in the data it read: one
/// build takes well under a second (`pipeline_cache_file`: 138 in 30 s cold).
pub const SETTLE: Duration = Duration::from_secs(5);

/// A temporary file unchanged for this long belongs to no running save.
const LEFT_OVER: Duration = Duration::from_secs(60);

/// One device's cache and the length of the data last written for it. The
/// cache is the [`crate::RenderDevice`]'s to keep: a vulkano cache owns its
/// `Arc<Device>`, so a strong one here would keep every device alive.
struct Held {
    cache: Weak<PipelineCache>,
    written: usize,
    /// The file did not give the cache its data (none, or refused), and no
    /// read has happened since.
    unsaved: bool,
    /// The latest [`of`]: a build about to add to the cache.
    asked: Option<Instant>,
    /// How many times [`of`] was asked since the last read.
    asks: u32,
    /// When the latest successful [`save`] began its read.
    read: Option<Instant>,
}

impl Held {
    /// What [`pending`] reports for this cache at `now`.
    fn pending(&self, now: Instant) -> Pending {
        let Some(asked) = self.asked else {
            return if self.unsaved {
                Pending::Due
            } else {
                Pending::Clean
            };
        };
        let in_read = self
            .read
            .is_some_and(|read| asked.checked_add(SETTLE).is_some_and(|done| done <= read));
        if in_read && !self.unsaved {
            Pending::Clean
        } else if now.saturating_duration_since(asked) < SETTLE {
            Pending::Building
        } else {
            Pending::Due
        }
    }
}

/// Whether the first live device's cache holds data the file may lack.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Pending {
    /// No file, no live device, or nothing built since the last read.
    Clean,
    /// A build was asked within [`SETTLE`]: more may follow, and the latest
    /// may not be in the data yet.
    Building,
    /// Data the file may lack, and no build for [`SETTLE`].
    Due,
}

/// Every live device's cache. A process has one or two devices.
static CACHES: Mutex<Vec<Held>> = Mutex::new(Vec::new());
/// The file ([`set_file`]); `None`: no file, an empty cache per device.
static FILE: Mutex<Option<PathBuf>> = Mutex::new(None);

fn lock<T>(mutex: &Mutex<T>) -> MutexGuard<'_, T> {
    mutex
        .lock()
        .unwrap_or_else(std::sync::PoisonError::into_inner)
}

/// Names the file every device created from now on loads, and [`save`]
/// writes. `None` turns the file off.
pub fn set_file(path: Option<PathBuf>) {
    *lock(&FILE) = path;
}

/// `device`'s cache, for a pipeline build (noted for [`pending`]).
pub(crate) fn of(device: &Arc<Device>) -> Option<Arc<PipelineCache>> {
    lock(&CACHES).iter_mut().find_map(|held| {
        let cache = held.cache.upgrade()?;
        Arc::ptr_eq(cache.device(), device).then(|| {
            held.asked = Some(Instant::now());
            held.asks = held.asks.saturating_add(1);
            cache
        })
    })
}

/// Creates `device`'s cache, from the file when it holds this device's data.
/// Returns the cache (the caller keeps it as long as the device), the bytes
/// loaded (0: started empty) and why the file was refused.
///
/// # Errors
///
/// [`RenderError::Vulkan`] if even an empty cache cannot be created.
pub(crate) fn open(
    device: &Arc<Device>,
) -> Result<(Arc<PipelineCache>, usize, Option<String>), RenderError> {
    let path = lock(&FILE).clone();
    let reading = Instant::now();
    let read = path.as_deref().map(|path| read_capped(path, MAX_READ));
    let (reading, checking) = (reading.elapsed(), Instant::now());
    let (body, refused) = match read {
        None | Some(Ok(None)) => (Vec::new(), None),
        Some(Err(why)) => (Vec::new(), Some(why)),
        Some(Ok(Some(mut bytes))) => match unframe(&bytes, device).map(<[u8]>::len) {
            // The body in place: the frame drained off its front.
            Ok(_) => {
                bytes.drain(..FRAME);
                (bytes, None)
            }
            Err(why) => (Vec::new(), Some(why)),
        },
    };
    let checking = checking.elapsed();
    let loaded = body.len();
    // SAFETY: `PipelineCache::new` requires `initial_data` to be data
    // `vkGetPipelineCacheData` returned. It is empty, or a body `unframe`
    // accepted: written by `save` from `get_data` (length and XXH3-64 match the
    // frame) on a device whose driver version, vendor, device id and
    // `pipelineCacheUUID` are this device's.
    let cache = unsafe {
        PipelineCache::new(
            Arc::clone(device),
            PipelineCacheCreateInfo {
                initial_data: body,
                ..Default::default()
            },
        )
    }
    .map_err(RenderError::vulkan("create the pipeline cache"))?;
    let mut caches = lock(&CACHES);
    caches.retain(|held| held.cache.strong_count() > 0);
    caches.push(Held {
        cache: Arc::downgrade(&cache),
        written: loaded,
        unsaved: loaded == 0,
        asked: None,
        asks: 0,
        read: None,
    });
    let ms = |d: Duration| d.as_secs_f64() * 1000.0;
    *lock(&OPENED) = Some(match (&path, &refused) {
        (None, _) => "no file (off)".to_owned(),
        (Some(path), None) => format!(
            "{} bytes from {} (read {:.1} ms, checked {:.1} ms)",
            loaded,
            path.display(),
            ms(reading),
            ms(checking)
        ),
        (Some(path), Some(why)) => format!("{} refused: {why}; started empty", path.display()),
    });
    Ok((cache, loaded, refused))
}

/// What the latest [`open`] did, once, for the caller's log.
static OPENED: Mutex<Option<String>> = Mutex::new(None);

/// `OPENED`'s line, taken (`None` once read, or before any device).
#[must_use]
pub fn take_opened() -> Option<String> {
    lock(&OPENED).take()
}

/// The body of `bytes` when the frame checks and its Vulkan header names
/// `device`; else why not.
fn unframe<'a>(bytes: &'a [u8], device: &Device) -> Result<&'a [u8], String> {
    let properties = device.physical_device().properties();
    let body = check_frame(bytes, properties.driver_version)?;
    let vk_word = |at: usize| -> u32 {
        body.get(at..at.saturating_add(4))
            .and_then(|b| b.try_into().ok())
            .map_or(0, u32::from_le_bytes)
    };
    let header_ok = usize::try_from(vk_word(0)).is_ok_and(|size| size >= VK_HEADER)
        && vk_word(4) == VK_HEADER_VERSION_ONE
        && vk_word(8) == properties.vendor_id
        && vk_word(12) == properties.device_id
        && body.get(16..32) == Some(&properties.pipeline_cache_uuid[..]);
    if !header_ok {
        return Err("written for another device".to_owned());
    }
    Ok(body)
}

/// The body of `bytes` when its frame is this version's, names
/// `driver_version`, and its length and XXH3-64 match; else why not.
fn check_frame(bytes: &[u8], driver_version: u32) -> Result<&[u8], String> {
    let (frame, body) = bytes
        .split_at_checked(FRAME)
        .ok_or_else(|| "shorter than its frame".to_owned())?;
    let field = |at: usize, len: usize| frame.get(at..at.saturating_add(len));
    match field(0, 8) {
        Some(magic) if magic == MAGIC => {}
        Some(magic) if magic == MAGIC_CRC32 => {
            return Err("an older frame (EDENPC01, a CRC-32): rebuilt".to_owned());
        }
        _ => return Err("not an Eden pipeline cache".to_owned()),
    }
    let word = field(8, 4)
        .and_then(|b| b.try_into().ok())
        .map(u32::from_le_bytes);
    if word != Some(driver_version) {
        return Err("written by another driver version".to_owned());
    }
    let long = |at: usize| {
        field(at, 8)
            .and_then(|b| b.try_into().ok())
            .map_or(u64::MAX, u64::from_le_bytes)
    };
    if usize::try_from(long(12)).ok() != Some(body.len()) || body.len() > MAX_BODY {
        return Err("its length does not match".to_owned());
    }
    if long(20) != xxhash_rust::xxh3::xxh3_64(body) {
        return Err("its checksum does not match".to_owned());
    }
    Ok(body)
}

/// The frame that goes before `body` in the file, for `driver_version`.
fn frame(body: &[u8], driver_version: u32) -> Vec<u8> {
    let mut bytes = Vec::with_capacity(FRAME);
    bytes.extend_from_slice(&MAGIC);
    bytes.extend_from_slice(&driver_version.to_le_bytes());
    bytes.extend_from_slice(&u64::try_from(body.len()).unwrap_or(u64::MAX).to_le_bytes());
    bytes.extend_from_slice(&xxhash_rust::xxh3::xxh3_64(body).to_le_bytes());
    bytes
}

/// What [`save`] did.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Saved {
    /// No file, or no live device.
    Nothing,
    /// The data's length had not changed since the last write.
    Unchanged,
    /// This many bytes written.
    Wrote(usize),
    /// The data (this many bytes) passed [`MAX_BODY`]: not written, the file
    /// already there kept.
    TooLarge(usize),
}

/// What a [`save_timed`] spent, for the caller's log.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub struct SaveCost {
    /// `get_data` (zero when the data was not read).
    pub read: Duration,
    /// The frame and its XXH3-64.
    pub frame: Duration,
    /// The temporary file's write and the rename.
    pub write: Duration,
}

/// One save at a time: [`spawn_save`]'s worker and a caller's [`save`].
static SAVING: Mutex<()> = Mutex::new(());
/// A [`spawn_save`] worker is running.
static SPAWNED: AtomicBool = AtomicBool::new(false);

/// Whether the first live device's cache holds data the file may lack.
#[must_use]
pub fn pending() -> Pending {
    if lock(&FILE).is_none() {
        return Pending::Clean;
    }
    let mut caches = lock(&CACHES);
    caches.retain(|held| held.cache.strong_count() > 0);
    caches
        .first()
        .map_or(Pending::Clean, |held| held.pending(Instant::now()))
}

/// The pipelines asked of the first live device since the last read of its
/// cache.
#[must_use]
pub fn asked_since_save() -> u32 {
    let caches = lock(&CACHES);
    let held = caches.iter().find(|held| held.cache.strong_count() > 0);
    held.map_or(0, |held| held.asks)
}

/// Writes the first live device's cache to the file when its data's length
/// changed; its data is read only when [`pending`] is not [`Pending::Clean`].
///
/// # Errors
///
/// The data read or the file write's failure, as text.
pub fn save() -> Result<Saved, String> {
    save_timed().0
}

/// [`save`] and what it spent.
pub fn save_timed() -> (Result<Saved, String>, SaveCost) {
    let _one = lock(&SAVING);
    let mut cost = SaveCost::default();
    let saved = save_now(&mut cost);
    (saved, cost)
}

/// Runs [`save_timed`] on a worker thread and hands `done` its outcome
/// there. `false`: a worker is still running (or would not start), and
/// nothing was started.
pub fn spawn_save(done: impl FnOnce(Result<Saved, String>, SaveCost) + Send + 'static) -> bool {
    /// Clears [`SPAWNED`] when the worker ends, a panic included.
    struct Running;
    impl Drop for Running {
        fn drop(&mut self) {
            SPAWNED.store(false, Ordering::Release);
        }
    }
    if SPAWNED.swap(true, Ordering::AcqRel) {
        return false;
    }
    let started = std::thread::Builder::new()
        .name("eden-pipeline-cache".to_owned())
        .spawn(move || {
            let running = Running;
            let (saved, cost) = save_timed();
            drop(running);
            done(saved, cost);
        });
    if started.is_err() {
        SPAWNED.store(false, Ordering::Release);
    }
    started.is_ok()
}

/// The over-the-cap warning was given this run.
static OVER_CAP_TOLD: AtomicBool = AtomicBool::new(false);

/// Removes what a save that never ended left beside `path`: files named as
/// [`store`] names its temporary one, unchanged for `age` (another Eden may be
/// writing a younger one).
fn remove_left_over(path: &std::path::Path, age: Duration) {
    let (Some(dir), Some(stem)) = (path.parent(), path.file_stem()) else {
        return;
    };
    for entry in std::fs::read_dir(dir).into_iter().flatten().flatten() {
        let found = entry.path();
        let ours = found.file_stem() == Some(stem)
            && found
                .extension()
                .and_then(|extension| extension.to_str()?.strip_prefix("tmp"))
                .is_some_and(|id| !id.is_empty() && id.bytes().all(|b| b.is_ascii_digit()));
        let old = || {
            let changed = entry.metadata().and_then(|data| data.modified()).ok()?;
            Some(changed.elapsed().ok()? >= age)
        };
        if ours && old() == Some(true) {
            let _gone = std::fs::remove_file(found);
        }
    }
}

/// `body` behind its frame for `driver_version` written to `path`, through a
/// temporary file and a rename and with no second copy of `body`, when it is
/// within `cap`; past it nothing is written and the file at `path` is kept as
/// it is ([`Saved::TooLarge`]).
fn store(
    path: &std::path::Path,
    body: &[u8],
    driver_version: u32,
    cap: usize,
    cost: &mut SaveCost,
) -> Result<Saved, String> {
    use std::io::Write as _;
    if body.len() > cap {
        return Ok(Saved::TooLarge(body.len()));
    }
    let framing = Instant::now();
    let frame = frame(body, driver_version);
    cost.frame = framing.elapsed();
    let writing = Instant::now();
    if let Some(dir) = path.parent() {
        std::fs::create_dir_all(dir).map_err(|error| format!("{}: {error}", dir.display()))?;
    }
    remove_left_over(path, LEFT_OVER);
    let temporary = path.with_extension(format!("tmp{}", std::process::id()));
    std::fs::File::create(&temporary)
        .and_then(|mut file| {
            file.write_all(&frame)?;
            file.write_all(body)
        })
        .and_then(|()| std::fs::rename(&temporary, path))
        .map_err(|error| {
            let _gone = std::fs::remove_file(&temporary);
            format!("{}: {error}", path.display())
        })?;
    cost.write = writing.elapsed();
    Ok(Saved::Wrote(frame.len().saturating_add(body.len())))
}

/// The file at `path` when it is no longer than a frame and `cap` bytes of
/// body, read into an allocation of its own length; `Ok(None)` when there
/// is none. A longer file is refused unread.
fn read_capped(path: &std::path::Path, cap: usize) -> Result<Option<Vec<u8>>, String> {
    use std::io::Read as _;
    let file = match std::fs::File::open(path) {
        Ok(file) => file,
        Err(error) if error.kind() == std::io::ErrorKind::NotFound => return Ok(None),
        Err(error) => return Err(format!("unreadable ({error})")),
    };
    let len = file
        .metadata()
        .map_err(|error| format!("unreadable ({error})"))?
        .len();
    let limit = FRAME.saturating_add(cap);
    let len = usize::try_from(len)
        .ok()
        .filter(|&len| len <= limit)
        .ok_or_else(|| format!("{len} bytes, past the {limit}-byte cap"))?;
    let mut bytes = Vec::with_capacity(len);
    // No more than the length seen: a file that grew meanwhile reads short
    // of its frame's length and is refused there.
    file.take(u64::try_from(len).unwrap_or(u64::MAX))
        .read_to_end(&mut bytes)
        .map_err(|error| format!("unreadable ({error})"))?;
    Ok(Some(bytes))
}

/// [`save`]'s work, [`SAVING`] held. The list's lock is not held across the
/// read or the write, so a build's [`of`] never waits on them.
fn save_now(cost: &mut SaveCost) -> Result<Saved, String> {
    let Some(path) = lock(&FILE).clone() else {
        return Ok(Saved::Nothing);
    };
    let began = Instant::now();
    let (cache, written, asks) = {
        let mut caches = lock(&CACHES);
        caches.retain(|held| held.cache.strong_count() > 0);
        let Some(held) = caches.first() else {
            return Ok(Saved::Nothing);
        };
        if held.pending(began) == Pending::Clean {
            return Ok(Saved::Unchanged);
        }
        let Some(cache) = held.cache.upgrade() else {
            return Ok(Saved::Nothing);
        };
        (cache, held.written, held.asks)
    };
    let body = cache
        .get_data()
        .map_err(|error| format!("read the pipeline cache: {error}"))?;
    cost.read = began.elapsed();
    let saved = if same_data(&body, written) {
        Saved::Unchanged
    } else {
        let driver_version = cache.device().physical_device().properties().driver_version;
        let saved = store(&path, &body, driver_version, MAX_BODY, cost)?;
        if let Saved::TooLarge(len) = saved
            && !OVER_CAP_TOLD.swap(true, Ordering::Relaxed)
        {
            tracing::warn!(
                data = len,
                cap = MAX_BODY,
                "pipeline cache: the data is past the cap; not written, the file there kept"
            );
        }
        saved
    };
    if let Some(held) = lock(&CACHES)
        .iter_mut()
        .find(|held| std::ptr::eq(held.cache.as_ptr(), Arc::as_ptr(&cache)))
    {
        held.written = body.len();
        held.unsaved = false;
        held.asks = held.asks.saturating_sub(asks);
        held.read = Some(began);
    }
    Ok(saved)
}

/// Whether `body` counts as the data last written (`written` bytes): the same
/// length. A driver reorders its entries when a rebuild hits them (new bytes,
/// same length); a pipeline it did not hold grows the data.
fn same_data(body: &[u8], written: usize) -> bool {
    body.len() == written
}

#[cfg(test)]
mod tests {
    #![allow(clippy::expect_used, clippy::indexing_slicing)]

    use super::{
        Duration, FRAME, MAGIC_CRC32, SaveCost, Saved, check_frame, frame, read_capped,
        remove_left_over, same_data, store,
    };

    /// A fresh folder of the system's temporary one, for one test.
    fn scratch(name: &str) -> std::path::PathBuf {
        let dir =
            std::env::temp_dir().join(format!("eden-pipeline-cache-{name}-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).expect("a scratch folder");
        dir
    }

    /// `body` as [`store`] writes it: its frame, then itself.
    fn framed(body: &[u8], driver_version: u32) -> Vec<u8> {
        [&frame(body, driver_version), body].concat()
    }

    /// **Data over the cap keeps the good file**: nothing written, the file
    /// there byte-identical, the overflow reported with its size; data within
    /// the cap is written framed, as before. With the file removed instead, the
    /// next start compiles every pipeline again.
    #[test]
    fn data_over_the_cap_keeps_the_file_there() {
        let dir = scratch("over");
        let path = dir.join("pipeline-cache.bin");
        let good = framed(&[7; 64], 3);
        std::fs::write(&path, &good).expect("a good file");
        let mut cost = SaveCost::default();
        let saved = store(&path, &[9; 65], 3, 64, &mut cost).expect("no error");
        assert_eq!(saved, Saved::TooLarge(65));
        assert_eq!(std::fs::read(&path).expect("still there"), good);
        let saved = store(&path, &[5; 32], 3, 64, &mut cost).expect("written");
        assert_eq!(saved, Saved::Wrote(FRAME + 32));
        assert_eq!(std::fs::read(&path).expect("written"), framed(&[5; 32], 3));
        let _ = std::fs::remove_dir_all(&dir);
    }

    /// **A save cut off leaves nothing for good**: an old temporary file of
    /// ours goes; a young one, the cache and every other file stay.
    ///
    /// Fails when any extension that begins with `tmp` counts as ours, or when
    /// the age is not asked.
    #[test]
    fn only_an_old_temporary_file_of_ours_is_removed() {
        let dir = scratch("left-over");
        let path = dir.join("pipeline-cache.bin");
        let ours = "pipeline-cache.tmp4242";
        let others = [
            "pipeline-cache.bin",
            "pipeline-cache.tmp",
            "pipeline-cache.tmp42x",
            "pipeline-cache.tmpold",
            "pipeline-keys-7.tmp4242",
            "pipeline-cache.bin.tmp4242",
        ];
        for name in others.iter().chain([&ours]) {
            std::fs::write(dir.join(name), b"x").expect("a file");
        }
        remove_left_over(&path, Duration::from_secs(3600));
        assert!(dir.join(ours).exists(), "young: another Eden may write it");
        remove_left_over(&path, Duration::ZERO);
        assert!(!dir.join(ours).exists());
        for name in others {
            assert!(dir.join(name).exists(), "{name}");
        }
        let _ = std::fs::remove_dir_all(&dir);
    }

    /// **A file past the cap is refused unread**; one within it is read
    /// whole; none is nothing. Its frame's claimed length never sizes the
    /// read (a lying length is the frame check's refusal).
    #[test]
    fn a_file_past_the_cap_is_refused_unread() {
        let dir = scratch("read");
        let path = dir.join("pipeline-cache.bin");
        assert_eq!(read_capped(&path, 64), Ok(None));
        std::fs::write(&path, vec![1; FRAME + 65]).expect("a big file");
        let why = read_capped(&path, 64).expect_err("past the cap");
        assert!(why.contains("cap"), "{why}");
        let mut lying = framed(&[2; 16], 3);
        lying[12..20].copy_from_slice(&u64::MAX.to_le_bytes());
        std::fs::write(&path, &lying).expect("a lying file");
        let read = read_capped(&path, 64).expect("read").expect("there");
        assert_eq!(read.len(), FRAME + 16);
        assert_eq!(
            check_frame(&read, 3),
            Err("its length does not match".to_owned())
        );
        let _ = std::fs::remove_dir_all(&dir);
    }

    /// Data of the written length is "unchanged", whatever its bytes: a driver
    /// reorders its entries when a rebuild hits them, and a rewrite of the
    /// same entries is a wasted write. A new pipeline grows the data, and that
    /// is written. Catches a same-length reorder rewritten.
    #[test]
    fn a_same_length_result_is_unchanged() {
        assert!(same_data(b"abcd", 4));
        assert!(same_data(b"dcba", 4));
        assert!(!same_data(b"abcde", 4));
        assert!(!same_data(b"abc", 4));
    }

    /// **This version's frame round-trips, and every other file is
    /// refused with its reason, never handed on**: the `EDENPC01` CRC-32
    /// frame (rebuilt once), a flipped body byte, another driver, a short
    /// length, a truncated frame. Catches an old or damaged file reaching the
    /// driver, or the old frame refused as foreign.
    #[test]
    fn the_frame_round_trips_and_refuses_the_old_and_the_damaged() {
        let body: Vec<u8> = (0..4096_u32).map(|i| (i * 31 % 251) as u8).collect();
        let framed = framed(&body, 7);
        assert_eq!(framed.len(), FRAME + body.len());
        assert_eq!(check_frame(&framed, 7), Ok(&body[..]));

        let mut old = framed.clone();
        old[..8].copy_from_slice(&MAGIC_CRC32);
        let why = check_frame(&old, 7).expect_err("the old frame");
        assert!(why.contains("EDENPC01"), "{why}");

        let mut flipped = framed.clone();
        flipped[FRAME + 100] ^= 1;
        assert_eq!(
            check_frame(&flipped, 7),
            Err("its checksum does not match".to_owned())
        );
        assert_eq!(
            check_frame(&framed, 8),
            Err("written by another driver version".to_owned())
        );
        assert_eq!(
            check_frame(&framed[..framed.len() - 1], 7),
            Err("its length does not match".to_owned())
        );
        assert_eq!(
            check_frame(&framed[..FRAME - 1], 7),
            Err("shorter than its frame".to_owned())
        );
        assert_eq!(
            check_frame(&body, 7),
            Err("not an Eden pipeline cache".to_owned())
        );
    }
}
