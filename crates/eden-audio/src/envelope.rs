//! The client's relative envelope value.
//!
//! Key times are absolute offsets from the envelope's start, in ms. The value
//! interpolates linearly in the stored unit (millibels for volume, so
//! exponential in amplitude) and holds past the last key; the envelope's flag
//! clears there.

use eden_assets::sound::vm::EnvelopeKey;

/// One running envelope.
#[derive(Clone, PartialEq, Debug, Default)]
pub struct Envelope {
    keys: Vec<EnvelopeKey>,
    index: usize,
    elapsed: u32,
}

impl Envelope {
    /// An envelope over `keys` (as the VM appended them), at time 0.
    #[must_use]
    pub fn new(keys: Vec<EnvelopeKey>) -> Self {
        Self {
            keys,
            index: 0,
            elapsed: 0,
        }
    }

    /// Whether there is nothing to evaluate.
    #[must_use]
    pub fn is_empty(&self) -> bool {
        self.keys.is_empty()
    }

    /// Whether the clock is past the last key (the flag clears).
    #[must_use]
    pub fn finished(&self) -> bool {
        self.index.saturating_add(1) >= self.keys.len()
    }

    /// The value at time 0, before any step.
    #[must_use]
    pub fn first(&self) -> Option<f32> {
        self.keys.first().map(|k| k.value)
    }

    /// the envelope advance with `(dt)`: advance by `dt` ms and return the value.
    #[expect(
        clippy::cast_precision_loss,
        reason = "envelope times are milliseconds well under 2^24"
    )]
    pub fn step(&mut self, dt: u32) -> Option<f32> {
        self.elapsed = self.elapsed.saturating_add(dt);
        let time = |k: &EnvelopeKey| u32::try_from(k.time).unwrap_or(0);
        while let Some(next) = self.keys.get(self.index.saturating_add(1)) {
            if time(next) <= self.elapsed {
                self.index = self.index.saturating_add(1);
            } else {
                break;
            }
        }
        let current = self.keys.get(self.index)?;
        match self.keys.get(self.index.saturating_add(1)) {
            Some(next) => {
                let span = time(next).saturating_sub(time(current));
                if span == 0 {
                    return Some(current.value);
                }
                let t = self.elapsed.saturating_sub(time(current)) as f32 / span as f32;
                Some(current.value + (next.value - current.value) * t)
            }
            None => Some(current.value),
        }
    }
}
