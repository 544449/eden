//! The day sky's four textures ([`eden_client::day_night::textures`]) off the
//! frame's thread: each is read from `<profile>/cache/`, or baked (a few
//! seconds) and written there for the next run.
//!
//! A file is the texture's raw bytes. One of another length (cut short, or
//! not ours) is baked again. The file's name carries [`VERSION`]; a write goes
//! to a temp file first, so a run that ends in the middle leaves no half file.
//!
//! Source: GWToolbox++ `Windows/GwForever/SkyTextures.cpp`, `Prepare`,
//! `ReadImage`, `WriteImage` (MIT).

use std::path::{Path, PathBuf};
use std::sync::mpsc::{Receiver, Sender, channel};

use eden_client::day_night::textures::{CloudMass, Image, SkyTexture};
use eden_client::setup::settings::write_atomic;

/// Raised when a bake's bytes change, so that older files are not read. (An
/// older night dome holds stars in its alpha, which nothing reads.)
const VERSION: u32 = 1;

/// What the worker sends, each once.
#[derive(Debug)]
enum Baked {
    /// A texture to upload.
    Image(SkyTexture, Image),
    /// The clouds' averages for the CPU.
    Mass(CloudMass),
}

/// The work and the averages it leaves. Dropped early, the worker still
/// fills the cache.
#[derive(Debug)]
pub struct SkyTextures {
    done: Receiver<Baked>,
    mass: Option<CloudMass>,
}

impl SkyTextures {
    /// Starts reading or baking all four, with the cache in the `cache`
    /// folder (`eden_client::setup::cache::cache_dir`; `None`: nothing is
    /// kept). `None` when no thread starts.
    pub fn start(cache: Option<PathBuf>) -> Option<Self> {
        let (send, done) = channel();
        let spawned = std::thread::Builder::new()
            .name("sky-textures".to_owned())
            .spawn(move || work(cache.as_deref(), &send, SkyTexture::bake));
        match spawned {
            Ok(_) => Some(Self { done, mass: None }),
            Err(error) => {
                tracing::warn!(%error, "day sky: the texture thread would not start");
                None
            }
        }
    }

    /// All four made by `bake`, finished.
    #[cfg(any(test, feature = "test-support"))]
    pub fn made_by(bake: impl Fn(SkyTexture) -> Image + Sync) -> Self {
        let (send, done) = channel();
        work(None, &send, bake);
        Self { done, mass: None }
    }

    /// The next finished texture to upload, if any, each once; never waits.
    pub fn poll(&mut self) -> Option<(SkyTexture, Image)> {
        loop {
            match self.done.try_recv().ok()? {
                Baked::Image(texture, image) => return Some((texture, image)),
                Baked::Mass(mass) => self.mass = Some(mass),
            }
        }
    }

    /// [`Self::poll`], waiting for the next; `None` once all are handed over.
    pub fn wait(&mut self) -> Option<(SkyTexture, Image)> {
        loop {
            match self.done.recv().ok()? {
                Baked::Image(texture, image) => return Some((texture, image)),
                Baked::Mass(mass) => self.mass = Some(mass),
            }
        }
    }

    /// The clouds' averages, once [`Self::poll`] has met them (after both
    /// cloud textures).
    pub const fn cloud_mass(&self) -> Option<&CloudMass> {
        self.mass.as_ref()
    }
}

/// Makes all four side by side and sends them, then the clouds' averages. A
/// receiver that is gone is no reason to stop: the files are still written.
fn work(cache: Option<&Path>, send: &Sender<Baked>, bake: impl Fn(SkyTexture) -> Image + Sync) {
    let get = |texture| load_or_bake(cache, texture, &bake);
    let (clouds, variants) = std::thread::scope(|scope| {
        for texture in [SkyTexture::Stars, SkyTexture::Aurora] {
            let (send, get) = (send.clone(), &get);
            scope.spawn(move || {
                let _ = send.send(Baked::Image(texture, get(texture)));
            });
        }
        let variants = scope.spawn(|| get(SkyTexture::CloudVariants));
        (get(SkyTexture::Clouds), variants.join())
    });
    // A panicked bake has been reported by the panic hook.
    let Ok(variants) = variants else {
        return;
    };
    let mass = CloudMass::new(&clouds, &variants);
    let _ = send.send(Baked::Image(SkyTexture::Clouds, clouds));
    let _ = send.send(Baked::Image(SkyTexture::CloudVariants, variants));
    if let Some(mass) = mass {
        let _ = send.send(Baked::Mass(mass));
    }
}

/// `texture`'s file name in the cache folder.
fn file_name(texture: SkyTexture) -> String {
    let name = match texture {
        SkyTexture::Clouds => "clouds",
        SkyTexture::CloudVariants => "cloud-variants",
        SkyTexture::Stars => "stars",
        SkyTexture::Aurora => "aurora",
    };
    format!("sky-{name}-{VERSION}.rgba")
}

/// `texture` from its file, else baked and written; a failed write is only
/// logged.
fn load_or_bake(
    cache: Option<&Path>,
    texture: SkyTexture,
    bake: impl Fn(SkyTexture) -> Image,
) -> Image {
    let path = cache.map(|dir| dir.join(file_name(texture)));
    if let Some(image) = path.as_deref().and_then(|path| read(path, texture)) {
        return image;
    }
    let started = std::time::Instant::now();
    let image = bake(texture);
    tracing::info!(took = ?started.elapsed(), ?texture, "day sky: texture baked");
    if let Some(path) = path
        && let Err(error) = write_atomic(&path, &image.rgba)
    {
        tracing::warn!(%error, ?texture, "day sky: texture not kept");
    }
    image
}

/// The file at `path` when it has exactly `texture`'s length, which is
/// checked before anything is read.
fn read(path: &Path, texture: SkyTexture) -> Option<Image> {
    let (width, height) = texture.size();
    let length = width.checked_mul(height)?.checked_mul(4)?;
    if std::fs::metadata(path).ok()?.len() != u64::try_from(length).ok()? {
        return None;
    }
    let rgba = std::fs::read(path).ok()?;
    (rgba.len() == length).then_some(Image {
        width,
        height,
        rgba,
    })
}

#[cfg(test)]
mod tests {
    use std::cell::Cell;

    use super::{SkyTextures, file_name, load_or_bake, work};
    use eden_client::day_night::textures::{CloudMass, Image, SkyTexture};

    /// A quick stand-in of the right size, each texture with its own bytes.
    #[allow(
        clippy::arithmetic_side_effects,
        reason = "four textures of known sizes"
    )]
    fn stand_in(texture: SkyTexture) -> Image {
        let (width, height) = texture.size();
        Image {
            width,
            height,
            rgba: vec![texture as u8 + 1; 4 * width * height],
        }
    }

    /// Baked once, then read; a file cut short is baked and written again.
    /// Fails without the length check.
    #[test]
    fn a_truncated_sky_texture_is_baked_again() {
        let dir = std::env::temp_dir().join(format!("eden-sky-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        let bakes = Cell::new(0);
        let get = || {
            let image = load_or_bake(Some(&dir), SkyTexture::Aurora, |texture| {
                bakes.set(bakes.get() + 1);
                stand_in(texture)
            });
            let same = image == stand_in(SkyTexture::Aurora);
            assert!(same, "another picture");
            bakes.get()
        };
        assert_eq!(get(), 1, "no file yet");
        assert_eq!(get(), 1, "read back");
        let path = dir.join(file_name(SkyTexture::Aurora));
        std::fs::write(&path, [9; 1000]).expect("cut short");
        assert_eq!(get(), 2, "a short file is not taken");
        assert_eq!(get(), 2, "and was replaced");
        let _ = std::fs::remove_dir_all(&dir);
    }

    /// Every texture is handed over once, and the averages are kept.
    #[test]
    fn the_worker_hands_over_four_textures_and_keeps_the_mass() {
        let (send, done) = std::sync::mpsc::channel();
        let mut textures = SkyTextures { done, mass: None };
        assert!(textures.poll().is_none() && textures.cloud_mass().is_none());
        work(None, &send, stand_in);
        let mut seen = Vec::new();
        while let Some((texture, image)) = textures.poll() {
            assert!(image == stand_in(texture), "{texture:?}");
            seen.push(texture as u8);
        }
        seen.sort_unstable();
        assert_eq!(seen, [0, 1, 2, 3]);
        let expected = CloudMass::new(
            &stand_in(SkyTexture::Clouds),
            &stand_in(SkyTexture::CloudVariants),
        );
        assert!(expected.is_some() && textures.cloud_mass() == expected.as_ref());
    }
}
