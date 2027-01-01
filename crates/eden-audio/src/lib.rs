//! Eden's sound engine: the client's sound subsystem.
//!
//! # Layers, and where each lives
//!
//! | Client layer | Here |
//! |---|---|
//! | device backend | [`device`] (the seam, [`NullDevice`]) and [`rodio_device`] (output through Eden's own mixer source, `mix`) |
//! | engine core: sounds, cache, categories | [`engine`], [`mixer`], [`envelope`], [`listener`] |
//! | sound thread: decode and stream tasks | [`decode`], and two workers (`decode_worker`, `stream_worker`) |
//! | script engine and music | the VM is `eden_assets::sound::vm`; its scheduler and host calls are [`engine`]; music is [`music`] |
//! | game/view layer: map sound, agent-view music | [`map_sound`], [`music_director`] |
//!
//! # Threads (Eden owns the mixer)
//!
//! The game thread runs the engine and computes every voice's gains; the
//! audio thread runs one rodio source, Eden's mixer, which never allocates,
//! locks or decodes; a stream worker fills streaming voices' rings and a
//! decode worker decodes small assets whole.
//!
//! # Boundary
//!
//! **This is the only crate that may name `rodio`**
//! (the crate-boundary check), as
//! `eden-render` is for vulkano. The asset formats (script container, VM,
//! `AMP`, `CategorySettings.ini`, map chunk 18) are parsed in `eden-assets`
//! and never name an audio crate. Storage is reached only through
//! [`SoundFiles`], which the composition root implements.
//!
//! Behaviour follows the client's.

pub mod acoustics;
pub mod block;
pub mod decode;
mod decode_worker;
pub mod device;
pub mod engine;
pub mod envelope;
pub mod filter;
pub mod flags;
pub mod listener;
// The client's lip-sync filter.
pub mod lip_sync;
pub mod map_sound;
mod mix;
pub mod mixer;
pub mod music;
pub mod music_director;
pub mod occlusion;
pub mod reverb;
pub mod reverb_dsp;
pub mod rodio_device;
mod stream_worker;

pub use device::{NullDevice, Pcm, SoundData, SoundDevice, VoiceId, VoiceStart, WaveFormat};
/// The position type of this crate's API, re-exported so a
/// caller need not name `eden-math` to build one.
pub use eden_math::Vec3;
pub use engine::{SoundEngine, SoundHandle};
pub use mixer::SoundType;
pub use rodio_device::RodioDevice;

use std::sync::Arc;
use std::task::Poll;

/// The environment variable that turns output off: `EDEN_AUDIO=0`.
pub const AUDIO_ENV: &str = "EDEN_AUDIO";

/// Where the engine reads `.dat` files from. The composition root implements
/// it over the archive; nothing here knows the container.
pub trait SoundFiles {
    /// The decompressed file `file_id`; `Ready(None)` when there is no such
    /// file, which is final. `Pending` while it is on its way: the engine asks
    /// again each update. Called on the game thread, so it must not wait for
    /// the network.
    fn read(&mut self, file_id: u32) -> Poll<Option<Arc<[u8]>>>;
}

/// The output device the environment asks for: [`NullDevice`] when
/// `EDEN_AUDIO=0`, else a [`RodioDevice`] opening in the background. Never
/// blocks and never panics; a lost or failed stream is reopened, and becomes
/// null only when reopening keeps failing.
#[must_use]
pub fn open_output() -> Box<dyn SoundDevice> {
    if std::env::var(AUDIO_ENV).is_ok_and(|v| v.trim() == "0") {
        tracing::info!("audio: {AUDIO_ENV}=0, sound is off");
        return Box::new(NullDevice);
    }
    Box::new(RodioDevice::open())
}

/// Decodes `.dat` file `file_id` to PCM: `AMP` header, MP3 frames, trims.
/// `None` when the file is missing or not here yet, is a sound script
/// (`ffna` type 8), or does not decode.
pub fn decode_file(files: &mut dyn SoundFiles, file_id: u32) -> Option<Pcm> {
    let Poll::Ready(Some(bytes)) = files.read(file_id) else {
        return None;
    };
    if engine::is_script(&bytes) {
        return None;
    }
    match decode::decode_full(&bytes) {
        Ok(pcm) => Some(pcm),
        Err(e) => {
            tracing::debug!(file_id, error = %e, "audio: decode failed");
            None
        }
    }
}
