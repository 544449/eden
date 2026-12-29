//! The client's own network status light: a 16 × 16 light, green, orange or red
//! by the game server's ping, with a hover tip (frame rate, ping, the game
//! server's address, the download) and a download icon over it while files
//! arrive.
//!
//! | here | the client |
//! |---|---|
//! | [`light`] | no light while both ping times are 0, else cell 0 under 250 ms, 1 up to 749, 2 above |
//! | [`SHEET`], [`CELL`] | 16 × 16 cells in a 64 × 16 image; painted only for a cell ≤ 2; native size `{16, 16}` |
//! | [`TIP_PERIOD_S`] | every 1.0 s the ping times are read and the tip updated |
//! | [`tip_lines`] | string `0xb8fd` with `1` the frame rate, then the ping, the IP address and the download lines, each appending string `2` twice and its line |
//! | [`DownloadWatch`] | the download icon's show rule, the download tracking begin/bytes/end |
//! | [`DOWNLOAD_ICON`] | an image, 16 × 16, placed centred; hidden at first |
//!
//! The first line is the frame rate. Assumed: over the last second; Eden counts
//! the frames of the last whole second.
//!
//! The address shows without a port, as in GWToolbox's Server Info widget
//! ([`super::server_info::ServerHost::line`]). Nothing here sends anything.

use super::server_info::ServerHost;
use crate::ui_strings::StringKey;

/// The light's image list: 16 × 16 cells in 64 × 16.
pub const SHEET: u32 = 277_147;
/// A cell's size, and the light's native size.
pub const CELL: [u32; 2] = [16, 16];
/// The sheet's size.
pub const SHEET_SIZE: [u32; 2] = [64, 16];
/// The download icon's texture, 16 × 16.
pub const DOWNLOAD_ICON: u32 = 8_976;

/// Below this current ping (ms) the light is cell 0.
pub const SLOW_FROM_MS: u32 = 250;
/// Above this current ping (ms) the light is cell 2.
pub const SLOW_TO_MS: u32 = 749;
/// The tick that re-reads the ping and rebuilds the tip.
pub const TIP_PERIOD_S: f32 = 1.0;
/// How long the download icon stays after the last byte, with no request
/// outstanding.
pub const DOWNLOAD_LINGER_S: f32 = 3.0;

/// The tip's strings.
pub mod text {
    /// The frame rate, `%num1%`.
    pub const FRAME_RATE: u32 = 0xb8fd;
    /// The ping, `%num1%` current and `%num2%` average.
    pub const PING: u32 = 0xb8eb;
    /// The game server's address, `%str1%` (a literal).
    pub const ADDRESS: u32 = 0xb8ea;
    /// The download under 1,024,000 bytes: `%num1%` = bytes / 1024.
    pub const KILOBYTES: u32 = 0xb8e8;
    /// The download from 1,024,000 bytes: `%num1%` = bytes / 1,024,000,
    /// `%num2%` = the tenth (bytes / 102,400 mod 10).
    pub const MEGABYTES: u32 = 0xb8e9;
    /// String `2`, twice between the parts.
    pub const SEPARATOR: u32 = 2;
}

/// The light's cell.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Light {
    /// Cell 0: under [`SLOW_FROM_MS`].
    Good,
    /// Cell 1: [`SLOW_FROM_MS`] to [`SLOW_TO_MS`].
    Slow,
    /// Cell 2: above [`SLOW_TO_MS`].
    Bad,
}

impl Light {
    /// Its cell in [`SHEET`].
    #[must_use]
    pub const fn cell(self) -> u32 {
        match self {
            Self::Good => 0,
            Self::Slow => 1,
            Self::Bad => 2,
        }
    }
}

/// The ping update's light for the ping times `(current, average)`:
/// none while both are 0 (no game server), else by the current one.
#[must_use]
pub const fn light(current: u32, average: u32) -> Option<Light> {
    if current == 0 && average == 0 {
        None
    } else if current < SLOW_FROM_MS {
        Some(Light::Good)
    } else if current <= SLOW_TO_MS {
        Some(Light::Slow)
    } else {
        Some(Light::Bad)
    }
}

/// One tip line part.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum TipLine {
    /// A client string.
    Key(StringKey),
    /// [`text::ADDRESS`] with the address as its `%str1%`.
    Address(ServerHost),
}

/// What the tip shows.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct TipInputs {
    /// Frames in the last second.
    pub frame_rate: u32,
    /// The ping times: current, average.
    pub ping: (u32, u32),
    /// The current address, when it has a family.
    pub address: Option<ServerHost>,
    /// Bytes since the download tracking began.
    pub download_bytes: u32,
}

/// The tip update's text as parts, top first: the frame rate; then, each
/// after two [`text::SEPARATOR`]s, the ping (unless both times are 0), the
/// address (when known) and the download (unless no byte arrived).
#[must_use]
pub fn tip_lines(t: TipInputs) -> Vec<TipLine> {
    let key = |id, nums: &[u32]| StringKey::numbered(id, nums).map(TipLine::Key);
    let mut parts: Vec<TipLine> = key(text::FRAME_RATE, &[t.frame_rate]).into_iter().collect();
    let mut push = |part: Option<TipLine>| {
        if let Some(part) = part {
            let separator = TipLine::Key(StringKey::Id(text::SEPARATOR));
            parts.extend([separator, separator, part]);
        }
    };
    let (current, average) = t.ping;
    if current != 0 || average != 0 {
        push(key(text::PING, &[current, average]));
    }
    push(t.address.map(TipLine::Address));
    push(download_line(t.download_bytes));
    parts
}

/// The tip's download line for `bytes`: none for 0.
fn download_line(bytes: u32) -> Option<TipLine> {
    const MB: u32 = 0xfa000;
    const TENTH: u32 = 0x19000;
    let key = if bytes == 0 {
        return None;
    } else if bytes >= MB {
        let tenths = bytes
            .checked_div(TENTH)
            .unwrap_or(0)
            .checked_rem(10)
            .unwrap_or(0);
        StringKey::numbered(
            text::MEGABYTES,
            &[bytes.checked_div(MB).unwrap_or(0), tenths],
        )
    } else {
        StringKey::numbered(text::KILOBYTES, &[bytes >> 10])
    };
    key.map(TipLine::Key)
}

/// The download feed (a request outstanding, the running byte count
/// the download tracking measures from); `None` where the client has no
/// downloader.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct DownloadFeed {
    /// A request is outstanding.
    pub outstanding: bool,
    /// Bytes received so far (running).
    pub bytes: u64,
}

/// The download icon's show rule.
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct DownloadWatch {
    /// A track is open.
    tracking: bool,
    /// The running count at the track's begin (assumed: the track counts from
    /// its begin).
    base: u64,
    /// The tracked bytes at the last change.
    bytes: u32,
    /// Seconds since that change.
    since: f32,
    /// The icon is shown.
    shown: bool,
}

impl DownloadWatch {
    /// One frame of `dt` seconds. Returns whether the tracked bytes moved
    /// (the client then rebuilds the tip).
    pub fn advance(&mut self, dt: f32, feed: Option<DownloadFeed>) -> bool {
        self.since += dt;
        let (show, done, unchanged, now) = match feed {
            Some(f) if self.tracking || f.outstanding => {
                if !self.tracking {
                    self.tracking = true;
                    self.since = 0.0;
                    self.base = f.bytes;
                }
                let now = u32::try_from(f.bytes.saturating_sub(self.base)).unwrap_or(u32::MAX);
                if now != self.bytes || f.outstanding || self.since <= DOWNLOAD_LINGER_S {
                    (true, false, now == self.bytes, now)
                } else {
                    (false, true, true, now)
                }
            }
            _ => (false, true, true, self.bytes),
        };
        if self.shown != show {
            self.shown = show;
            if done && self.tracking {
                self.tracking = false;
            }
        }
        if unchanged {
            return false;
        }
        self.since = 0.0;
        self.bytes = now;
        true
    }

    /// The icon is shown.
    #[must_use]
    pub const fn shown(&self) -> bool {
        self.shown
    }

    /// The tracked bytes the tip names.
    #[must_use]
    pub const fn bytes(&self) -> u32 {
        self.bytes
    }
}

/// The frame rate the tip names: frames counted per whole second.
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct FrameRate {
    frames: u32,
    elapsed: f32,
    last: u32,
}

impl FrameRate {
    /// One frame of `dt` seconds.
    pub fn frame(&mut self, dt: f32) {
        self.frames = self.frames.saturating_add(1);
        self.elapsed += dt.max(0.0);
        if self.elapsed >= 1.0 {
            self.last = self.frames;
            self.frames = 0;
            self.elapsed %= 1.0;
        }
    }

    /// The last whole second's frames.
    #[must_use]
    pub const fn rate(&self) -> u32 {
        self.last
    }
}

#[cfg(test)]
mod tests;

#[cfg(test)]
mod retail;
