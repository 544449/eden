//! MP3 → PCM, through rodio's decoder (symphonia), with the client's `AMP`
//! trims applied after a full decode.
//!
//! # Not the client's decoder
//!
//! The client carries its own MPEG decoder, so a sample-exact comparison does
//! not
//! carry between them, let alone to symphonia. **Gapless trimming is off**:
//! the client trims only by the `AMP` header, never by LAME/Xing metadata, so
//! symphonia must not trim on its own.
//!
//! # Bounds
//!
//! A full decode stops at [`MAX_DECODED_SAMPLES`]; the stream path decodes as
//! it plays and holds one packet at a time. Assets reach the full-decode path
//! only below 256 KiB or when trimmed and looping, so the cap is never
//! reached by a retail asset.

use std::io::Cursor;
use std::sync::Arc;

use eden_assets::sound::amp::{AmpFile, apply_trims};
use rodio::{Decoder, Source};

use crate::device::{Pcm, WaveFormat};

/// Samples a full decode will produce before it gives up: 64 MiB of `f32`.
pub const MAX_DECODED_SAMPLES: usize = 16 * 1024 * 1024;

/// Bits per sample of the client's decoder output, the unit `AMP` trims count.
const CLIENT_BITS_PER_SAMPLE: u16 = 16;

/// Why an asset did not decode.
#[derive(Debug, thiserror::Error)]
pub enum DecodeError {
    /// rodio/symphonia refused the bytes.
    #[error("mp3 decode: {0}")]
    Decoder(String),
    /// The decode produced more than [`MAX_DECODED_SAMPLES`].
    #[error("decoded audio exceeds {MAX_DECODED_SAMPLES} samples")]
    TooLong,
}

/// The rodio decoder over a shared byte buffer.
pub(crate) type Mp3Decoder = Decoder<Cursor<Arc<[u8]>>>;

/// Opens a decoder over raw MPEG frames.
pub(crate) fn open_mp3(mpeg: Arc<[u8]>) -> Result<Mp3Decoder, DecodeError> {
    let len = u64::try_from(mpeg.len()).unwrap_or(u64::MAX);
    Decoder::builder()
        .with_data(Cursor::new(mpeg))
        .with_byte_len(len)
        .with_hint("mp3")
        .with_gapless(false)
        .build()
        .map_err(|e| DecodeError::Decoder(e.to_string()))
}

/// The client's MP3 decode task: decodes a whole asset (an optional `AMP` header and
/// MPEG frames) and applies its trims.
///
/// # Errors
///
/// [`DecodeError`] when the frames do not decode or decode too long.
pub fn decode_full(asset: &[u8]) -> Result<Pcm, DecodeError> {
    let file = AmpFile::parse(asset);
    let mut decoder = open_mp3(Arc::from(file.mpeg))?;
    let channels = decoder.channels().get();
    let rate = decoder.sample_rate().get();
    let mut samples = Vec::new();
    for sample in decoder.by_ref() {
        if samples.len() >= MAX_DECODED_SAMPLES {
            return Err(DecodeError::TooLong);
        }
        samples.push(sample);
    }
    let (head, tail) = file.trim_samples();
    apply_trims(&mut samples, head, tail);
    Ok(Pcm {
        format: WaveFormat {
            channels,
            samples_per_sec: rate,
            bits_per_sample: CLIENT_BITS_PER_SAMPLE,
        },
        samples: Arc::from(samples),
    })
}

/// The MPEG frames of an asset for the stream path: the bytes after an `AMP`
/// header, if any. The stream path applies no trims, which is why a
/// trimmed looping asset never streams.
#[must_use]
pub fn stream_payload(asset: &[u8]) -> Arc<[u8]> {
    Arc::from(AmpFile::parse(asset).mpeg)
}
