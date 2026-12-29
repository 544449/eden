//! The map-change loading screen: the destination's image, the map name, the
//! game server's address, a progress bar and two status lines, faded out on the
//! game's close event.
//!
//! - [`LoadingScreen::build`]: the screen and its download controls
//! - [`CoverImage`]: the destination's image
//! - [`TopBar`]: the top bar
//! - [`ProgressBar`]: the progress bar (skin 1)
//! - [`fill_quads`]: the bar's fill
//! - [`LoadingScreen::update`]: a progress reading
//! - [`LoadingScreen::resize`]: the placement
//! - [`LoadingScreen::close`] / [`LoadingScreen::advance`]: the close: a fade from 1 to 0 over 1.5
//!   s, then gone
//!
//! **There is no ad.** The download controls exist from [`LoadingScreen::build`], nothing
//! can hold the fade, and no ad and no beta disclaimer are ever shown.
//!
//! **Deliberate differences, recorded:**
//! - the canned image always (the same-mission snapshot of the design is not built);
//! - the progress bar draws the client's fill, percent text and frame, and
//!   no glow (the loading screen never starts one). The content rect
//!   is frame-local, so the fill's round is from the bar's left edge;
//! - the desktop `Loading` form only (no `LoadingMobile`);
//! - the frame-rate cap (60) is the composition root's, not here.
//!
//! **The server address** (`ServerIp`) is drawn like retail's:
//! a dotted quad, no port — **on screen only**. It is runtime text: it is
//! formatted inside [`LoadingText`]'s draw and nowhere else,
//! [`ServerAddress`]'s `Debug` prints nothing of it, and nothing here logs. Not
//! modelled: the client shows a pseudo-DNS name instead when one is registered
//! for the address; Eden has no such table.

use std::cell::Cell;
use std::rc::Rc;

use eden_client::eden_text::EdenText;
use eden_client::ui_art::{Break, RichText, RunContent, RunStyle, TextRun};
use eden_client::ui_forms::UiForms;
use eden_client::ui_strings::StringKey;
use egui::epaint::{Color32, Mesh, Vertex, pos2};

use super::super::forms::plain::PlainForms;
use super::super::forms::{SafeZone, place_form};
use super::super::layout::frame_flags;
use super::super::measure::{Measure, label_size, text_size};
use super::super::skin::{NineSlice, SliceAxis, image_uv};
use super::super::strings::TextSlot;
use super::super::text::{self, LabelText, LayoutFlags, SlotValue, TextRequest, effect};
use super::super::widgets::edit_box::scale_alpha;
use super::super::{
    Blend, Control, DrawList, FrameId, FrameSpec, FrameView, Rect, Resources, TextSource, Tree,
    UiScale, Unit,
};

/// The download controls' form.
pub const FORM: &str = "Loading";
/// The same under pref flag `0x71` (the mobile interface).
pub const FORM_MOBILE: &str = "LoadingMobile";

/// Eden's own layout, for a run without the archive.
pub(in crate::game) static PLAIN: PlainForms = PlainForms::new(
    "\
[Loading] 1024 768
20 ServerIp~:~120 .
20
60 . Mission:400 .
[LoadingMobile] 1024 768
20 ServerIp~:~120 .
60 . Mission:400 .",
);

/// Child codes.
pub mod code {
    /// The bottom band.
    pub const BAND: u32 = 0;
    /// `ServerIp`.
    pub const SERVER_IP: u32 = 1;
    /// The progress bar.
    pub const BAR: u32 = 2;
    /// `Mission`: the map name.
    pub const MISSION: u32 = 3;
    /// The status line.
    pub const STATUS: u32 = 4;
    /// The files-remaining line.
    pub const REMAINING: u32 = 5;
    /// The fullscreen image.
    pub const IMAGE: u32 = 6;
    /// The top bar.
    pub const TOP_BAR: u32 = 8;
    /// OURS: the warning over the status line, only when there is one.
    pub const WARNING: u32 = 0x100;
}

/// Each part's layer: the image under everything, the bands, then the texts
/// and the bar, then the address.
pub mod layer {
    /// The image.
    pub const IMAGE: i32 = -1;
    /// The two bands.
    pub const BANDS: i32 = 0;
    /// The texts and the bar.
    pub const CONTENT: i32 = 1;
    /// The address.
    pub const SERVER_IP: i32 = 2;
}

/// Texture file ids.
pub mod art {
    /// The top bar: 512×128 A8R8G8B8, black, opaque rows 0–63.
    pub const TOP_BAR: u32 = 205_455;
    /// The bottom band: 8×32 DXT5, black, transparent row 0 → opaque by row 16.
    pub const BAND: u32 = 205_453;
    /// The progress bar's four fill skins (purple, red, orange, green).
    pub const BAR_SKINS: [u32; 4] = [205_419, 205_420, 205_421, 205_422];
    /// The skin the loading screen uses.
    pub const BAR_SKIN: usize = 1;
    /// The bar's frame template, 32×32.
    pub const BAR_FRAME: u32 = 205_424;
    /// The two glow templates, modes 0 and 1. The loading screen never starts a
    /// glow, so nothing here draws them.
    pub const BAR_GLOWS: [u32; 2] = [205_423, 205_425];
}

/// String ids.
pub mod strings {
    /// "Connecting": states 0/1, and the initial text of the status and count lines.
    pub const CONNECTING: u32 = 0x2a8;
    /// "Downloading %num1%KB (%num2%KB/sec)".
    pub const DOWNLOADING_KB: u32 = 0x2a9;
    /// "Downloading %num1%.%num2%MB (%num3%KB/sec)".
    pub const DOWNLOADING_MB: u32 = 0x2aa;
    /// "Decompressing".
    pub const DECOMPRESSING: u32 = 0x2ab;
    /// "Loading".
    pub const LOADING: u32 = 0x2ac;
    /// "Download failed!".
    pub const FAILED: u32 = 0x2ad;
    /// "%num1% files remaining".
    pub const FILES_REMAINING: u32 = 0x2ae;
    /// The empty string: the count line with no count.
    pub const EMPTY: u32 = 1;
}

/// `Mission`'s text style: 8, Header2.
pub const MISSION_STYLE: u32 = 8;
/// `Mission`'s colour, `0xffffffff`.
pub const MISSION_COLOUR: [u8; 4] = [0xff, 0xff, 0xff, 0xff];
/// `ServerIp`'s text style: 2, Deemphasis.
pub const SERVER_IP_STYLE: u32 = 2;
/// `ServerIp`'s colour, `0xff7f7f7f`.
pub const SERVER_IP_COLOUR: [u8; 4] = [0x7f, 0x7f, 0x7f, 0xff];

/// The canned image's declared native size (1024×768 over a 1024×512 texture).
pub const IMAGE_NATIVE: [f32; 2] = [1024.0, 768.0];
/// The canned image's UV scale, `(1 − 1/1024, 1 − 1/512)`.
pub const IMAGE_UV_SCALE: [f32; 2] = [1.0 - 1.0 / 1024.0, 1.0 - 1.0 / 512.0];
/// The canned image's UV offset, a half-texel inset `(0.5/1024, 0.5/512)`.
pub const IMAGE_UV_OFFSET: [f32; 2] = [0.5 / 1024.0, 0.5 / 512.0];

/// The bar's width, a fraction of the frame's (`0.8`).
pub const BAR_WIDTH: f32 = 0.8;
/// The bar's bottom sits `H / 48` above the frame's bottom.
pub const BAR_LIFT_DIVISOR: f32 = 48.0;
/// The status lines sit this far above the bar, frame units.
pub const TEXT_GAP: Unit = 4.0;
/// The band's height, a fraction of the frame's (`0.13020833` = 100/768).
pub const BAND_HEIGHT: f32 = 0.130_208_33;
/// Added to the default text height for the bar's native height.
pub const BAR_HEIGHT_PAD: Unit = 2.0;
/// The fill art's leading edge: texel columns 180..186 sit at the fill's end.
pub const FILL_HEAD: [Unit; 2] = [180.0, 186.0];
/// The fill art's native width, texels (the art is 256 × 16).
pub const FILL_NATIVE_W: Unit = 256.0;
/// The frame template's margin on every side, frame units.
pub const BAR_FRAME_MARGIN: Unit = 16.0;
/// The frame template's art size, texels.
pub const BAR_FRAME_ART: Unit = 32.0;
/// How far the frame reaches past the bar: left, top, right, bottom.
pub const BAR_FRAME_OUTSET: [Unit; 4] = [3.0, 2.0, 4.0, 3.0];
/// The percent text shows only on a bar at least this many default lines
/// tall (`0.7`, in `f32`).
pub const BAR_TEXT_MIN_LINES: f32 = 0.7;
/// The percent text's colour, `0xfff0f0f0`.
pub const BAR_TEXT_COLOUR: [u8; 4] = [0xf0, 0xf0, 0xf0, 0xff];
/// The percent text's layout, `0x15`: centred both ways, no wrap.
pub const BAR_TEXT_FLAGS: u32 =
    LayoutFlags::H_CENTRE | LayoutFlags::V_CENTRE | LayoutFlags::NO_WRAP;
/// The percent: `curr · 100 / max` of this `max`.
const PERCENT_MAX: u8 = 100;

/// The top bar's cap width, frame units.
pub const TOP_BAR_CAP: Unit = 384.0;
/// The cap's inner `u` (0.75: 384 of the texture's 512 texels).
pub const TOP_BAR_CAP_U: f32 = 0.75;
/// The cap's outer `u` on the left, `1/1024` (on the right it is 0).
pub const TOP_BAR_OUTER_U: f32 = 1.0 / 1024.0;
/// The bar's height, frame units.
pub const TOP_BAR_HEIGHT: Unit = 128.0;
/// `v` at the top and bottom edges, `0.5/128` and `127.5/128`.
pub const TOP_BAR_V: [f32; 2] = [0.5 / 128.0, 127.5 / 128.0];

/// The frame fade's duration at the close, milliseconds (1.5 s).
pub const FADE_MS: u16 = 1500;
/// The per-frame update applies a reading at most this often, milliseconds.
pub const UPDATE_MS: u64 = 100;

/// `Downloading` switches from KB to MB at this many bytes.
pub const MB_THRESHOLD: u32 = 1_024_000;
/// One "MB" tenth, bytes (`(bytes / 102400) % 10`).
pub const MB_TENTH: u32 = 102_400;
/// Bytes per "KB" for the rate, and its rounding half.
const KB_SHIFT: u32 = 10;
const KB_HALF: u32 = 512;

/// The game server's IPv4 address, as `AtoC 9` carried it. `Debug` prints
/// nothing of it; the digits exist only while its label draws.
#[derive(Clone, Copy, PartialEq, Eq)]
pub struct ServerAddress([u8; 4]);

impl ServerAddress {
    /// The address `a.b.c.d`.
    pub const fn new(octets: [u8; 4]) -> Self {
        Self(octets)
    }

    /// The dotted quad, for [`SlotValue::Glyphs`] and nothing else (the
    /// label's draw is its one caller).
    fn dotted_for_glyph(self) -> String {
        let [a, b, c, d] = self.0;
        format!("{a}.{b}.{c}.{d}")
    }
}

impl std::fmt::Debug for ServerAddress {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str("ServerAddress([redacted])")
    }
}

/// What the shell knows when the map changes.
/// Ids only, and the address, which is drawn and never printed.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct LoadingSpec {
    /// The destination map id.
    pub mission: u16,
    /// `loading_screen_file(region)` (`eden_client::loading_art`).
    pub image_file: u32,
    /// The map name's string id; `None` draws no name. Eden's no-table
    /// fallback: the client always has the mission's row, so it is
    /// not a client behaviour.
    pub name_id: Option<u32>,
    /// The game server's address; `None` keeps `ServerIp` hidden.
    pub server_address: Option<ServerAddress>,
    /// Pref flag `0x71` (the mobile interface): placed by [`FORM_MOBILE`].
    pub mobile: bool,
}

/// Download-progress state: which status string shows.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum DownloadState {
    /// States 0 and 1.
    Connecting,
    /// State 2.
    Downloading,
    /// State 3.
    Decompressing,
    /// State 4.
    Loading,
    /// State 5.
    Failed,
}

/// One progress reading (the download progress). Numbers only.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct LoadingProgress {
    /// 0..=100.
    pub percent: u8,
    /// The status line's state.
    pub state: DownloadState,
    /// Bytes since the track began.
    pub bytes: u32,
    /// Bytes per second.
    pub rate: u32,
    /// Files left; `None` draws an empty line.
    pub remaining: Option<u32>,
}

impl LoadingProgress {
    /// Before anything is known: "Connecting", an empty bar, no count.
    pub const CONNECTING: Self = Self {
        percent: 0,
        state: DownloadState::Connecting,
        bytes: 0,
        rate: 0,
        remaining: None,
    };

    /// Eden's own map load at `fraction` (a deviation: the client's download
    /// track would sit empty on a local archive): "Loading", the bar at the
    /// fraction, no byte figures, no count.
    pub fn map_load(fraction: f32) -> Self {
        let clamped = if fraction.is_finite() {
            fraction.clamp(0.0, 1.0)
        } else {
            0.0
        };
        #[allow(
            clippy::cast_possible_truncation,
            clippy::cast_sign_loss,
            reason = "clamped to 0..=100 before the cast"
        )]
        let percent = (clamped * 100.0).round() as u8;
        Self {
            percent,
            state: DownloadState::Loading,
            ..Self::CONNECTING
        }
    }

    /// The map's files are still on their way, so the reading is the download
    /// track, as the client's download progress gives it: "Downloading",
    /// `bytes` and `rate` (bytes per second) since the track began, no file
    /// count (a travel's track flag: −1). The completion is `0x1000 · done /
    /// (done + waiting)`, then `· 100 >> 12`. Assumed: the client also weighs
    /// bytes and queue order; Eden does not know the map's files ahead, so it
    /// counts the files answered against those still waiting.
    pub fn download(done: u32, waiting: u32, bytes: u32, rate: u32) -> Self {
        let queued = u64::from(done).saturating_add(u64::from(waiting));
        let completion = (u64::from(done) << 12)
            .checked_div(queued)
            .unwrap_or(COMPLETE);
        let percent = u8::try_from(completion.saturating_mul(100) >> 12).unwrap_or(100);
        Self {
            percent,
            state: DownloadState::Downloading,
            bytes,
            rate,
            remaining: None,
        }
    }
}

/// The whole of a completion fraction (`0x1000`).
const COMPLETE: u64 = 0x1000;

/// The two things that close the screen. Which one the shell delivers
/// follows a bit of `StoC 405`; the screen takes either.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum LoadingClose {
    /// Agent init (bit 0 clear).
    AgentInit,
    /// Cinematic start (bit 0 set).
    CinematicStart,
}

/// Where the screen is.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum LoadingPhase {
    /// Up, taking progress.
    Showing,
    /// Fading out after the close; progress is ignored.
    Fading,
    /// Faded out and removed from the tree.
    Gone,
}

/// The status line's string for `p`.
pub fn status_key(p: LoadingProgress) -> StringKey {
    let rate_kb = p
        .rate
        .saturating_add(KB_HALF)
        .checked_shr(KB_SHIFT)
        .unwrap_or(0);
    let key = match p.state {
        DownloadState::Connecting => return StringKey::Id(strings::CONNECTING),
        DownloadState::Decompressing => return StringKey::Id(strings::DECOMPRESSING),
        DownloadState::Loading => return StringKey::Id(strings::LOADING),
        DownloadState::Failed => return StringKey::Id(strings::FAILED),
        DownloadState::Downloading if p.bytes < MB_THRESHOLD => StringKey::numbered(
            strings::DOWNLOADING_KB,
            &[p.bytes.checked_shr(KB_SHIFT).unwrap_or(0), rate_kb],
        ),
        DownloadState::Downloading => StringKey::numbered(
            strings::DOWNLOADING_MB,
            &[
                p.bytes.checked_div(MB_THRESHOLD).unwrap_or(0),
                p.bytes
                    .checked_div(MB_TENTH)
                    .and_then(|t| t.checked_rem(10))
                    .unwrap_or(0),
                rate_kb,
            ],
        ),
    };
    key.unwrap_or(StringKey::Id(strings::EMPTY))
}

/// The files-remaining line's string: the count, or the empty string.
pub fn remaining_key(p: LoadingProgress) -> StringKey {
    p.remaining
        .and_then(|n| StringKey::numbered(strings::FILES_REMAINING, &[n]))
        .unwrap_or(StringKey::Id(strings::EMPTY))
}

/// The image's centred cover fit: the UV scale and offset that show a
/// `native`-shaped image over a `frame`-shaped rect with its aspect kept and
/// the overflow cropped equally from both sides.
pub fn cover_uv(
    native: [f32; 2],
    uv_scale: [f32; 2],
    uv_offset: [f32; 2],
    frame: [Unit; 2],
) -> ([f32; 2], [f32; 2]) {
    let a = native[0] / native[1];
    let f = frame[0] / frame[1];
    let (sx, sy) = if !(a.is_finite() && f.is_finite() && f > 0.0) {
        (1.0, 1.0)
    } else if a < f {
        (1.0, a / f)
    } else {
        (f / a, 1.0)
    };
    let scale = [uv_scale[0] * sx, uv_scale[1] * sy];
    let offset = [
        uv_offset[0] + 0.5 * uv_scale[0] * (1.0 - sx),
        uv_offset[1] + 0.5 * uv_scale[1] * (1.0 - sy),
    ];
    (scale, offset)
}

/// The top bar's geometry for a `w × h` frame, top-down frame units: the four column `x`, their
/// `u`, and the band's top and bottom `y`. `align` rounds up to a whole pixel; it snaps the outer
/// columns and both rows (in the client's y-up space), not the inner columns.
pub fn top_bar_geometry(
    w: Unit,
    h: Unit,
    align: impl Fn(Unit) -> Unit,
) -> ([Unit; 4], [f32; 4], [Unit; 2]) {
    let (cap, inner_u) = if w - TOP_BAR_CAP >= TOP_BAR_CAP {
        (TOP_BAR_CAP, TOP_BAR_CAP_U)
    } else {
        // Sic, the client's: `/ 384`, not `/ 512` (only below w = 768).
        (w / 2.0, (w / 2.0) / TOP_BAR_CAP)
    };
    let xs = [align(0.0), cap, w - cap, align(w)];
    let us = [TOP_BAR_OUTER_U, inner_u, inner_u, 0.0];
    // y-up `top = align(H)`, `bottom = align(H − 128)`, flipped to top-down.
    let ys = [h - align(h), h - align(h - TOP_BAR_HEIGHT)];
    (xs, us, ys)
}

/// Where the resize rule puts the bar, the two status lines and the band,
/// top-down frame units. `n4`/`n5` are the status and count lines' native sizes,
/// `bar_h` the bar's native height. `None` for the count line: hidden, because it
/// would overlap the status line.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct LoadingLayout {
    /// The progress bar.
    pub bar: Rect,
    /// The status line.
    pub status: Rect,
    /// The count line, unless it would collide with the status line.
    pub remaining: Option<Rect>,
    /// The bottom band.
    pub band: Rect,
}

/// The placement, top-down.
pub fn layout(size: [Unit; 2], bar_h: Unit, n4: [Unit; 2], n5: [Unit; 2]) -> LoadingLayout {
    let [w, h] = size;
    let bw = BAR_WIDTH * w;
    let x2 = (w - bw) / 2.0;
    let lift = h / BAR_LIFT_DIVISOR;
    let bar = Rect::new(x2, h - lift - bar_h, bw, bar_h);
    // The lines' bottoms are `lift + bar_h + 4` above the frame's bottom.
    let text_bottom = h - (lift + bar_h + TEXT_GAP);
    let status = Rect::new(x2, text_bottom - n4[1], n4[0], n4[1]);
    let right = x2 + bw - n5[0];
    let remaining =
        (right >= x2 + n4[0]).then(|| Rect::new(right, text_bottom - n5[1], n5[0], n5[1]));
    let band_h = BAND_HEIGHT * h;
    let band = Rect::new(0.0, h - band_h, w, band_h);
    LoadingLayout {
        bar,
        status,
        remaining,
        band,
    }
}

// ---- the screen -----------------------------------------------------------------

/// The loading frame and its children on the tree.
#[derive(Debug)]
pub struct LoadingScreen {
    /// The loading frame.
    pub frame: FrameId,
    /// The fullscreen image.
    pub image: FrameId,
    /// `ServerIp`.
    pub server_ip: FrameId,
    /// `Mission`.
    pub mission: FrameId,
    /// The progress bar.
    pub bar: FrameId,
    /// The status line.
    pub status: FrameId,
    /// The files-remaining line.
    pub remaining: FrameId,
    /// The top bar.
    pub top_bar: FrameId,
    /// The bottom band.
    pub band: FrameId,
    /// OURS ([`Self::warn`]).
    warning: Option<FrameId>,
    opacity: Rc<Cell<f32>>,
    status_key: StringKey,
    remaining_key: StringKey,
    /// The last applied reading and when.
    last: Option<(LoadingProgress, u64)>,
    /// When the close arrived (the fade's start).
    closing: Option<u64>,
    gone: bool,
    /// [`FORM`] or [`FORM_MOBILE`].
    form: &'static str,
}

impl LoadingScreen {
    /// Builds the loading frame under `parent`, filling it, with its eight
    /// parts, placed.
    #[allow(
        clippy::too_many_lines,
        reason = "one block per child, in the client's create order"
    )]
    pub fn build(
        tree: &mut Tree,
        res: &mut Resources,
        parent: FrameId,
        forms: Option<&UiForms>,
        spec: &LoadingSpec,
    ) -> Self {
        let opacity = Rc::new(Cell::new(1.0));
        let size = tree.content_size(parent);
        let all = frame_flags::LEFT | frame_flags::RIGHT | frame_flags::TOP | frame_flags::BOTTOM;
        let whole = Rect::new(0.0, 0.0, size[0], size[1]);
        let frame = tree.add_anchored(parent, FrameSpec::new(whole, Box::new(LoadingFrame)), all);
        tree.set_identity(frame, None, Some("Loading"));
        let fills = |tree: &mut Tree, control: Box<dyn Control>| {
            tree.add_anchored(frame, FrameSpec::new(whole, control), all)
        };
        let add = |tree: &mut Tree, control: Box<dyn Control>| {
            tree.add(
                frame,
                FrameSpec::new(Rect::new(0.0, 0.0, 0.0, 0.0), control),
            )
        };
        let text = |source, style, colour, flags, effects| {
            Box::new(LoadingText {
                source,
                style,
                colour,
                flags: LayoutFlags(flags),
                effects,
                opacity: Rc::clone(&opacity),
            })
        };

        let server_ip = add(
            tree,
            text(
                TextKind::Address(spec.server_address),
                SERVER_IP_STYLE,
                Some(SERVER_IP_COLOUR),
                0,
                0,
            ),
        );
        let image = fills(
            tree,
            Box::new(CoverImage {
                file: spec.image_file,
                opacity: Rc::clone(&opacity),
            }),
        );
        let mission = add(
            tree,
            text(
                TextKind::Client(spec.name_id.map(LabelText::client)),
                MISSION_STYLE,
                Some(MISSION_COLOUR),
                LayoutFlags::H_CENTRE | LayoutFlags::V_CENTRE,
                0,
            ),
        );
        let bar = add(
            tree,
            Box::new(ProgressBar {
                percent: 0,
                opacity: Rc::clone(&opacity),
            }),
        );
        let initial = StringKey::Id(strings::CONNECTING);
        let status = add(
            tree,
            text(
                TextKind::Client(Some(LabelText::Client(TextSlot::new(initial)))),
                u32::MAX,
                None,
                LayoutFlags::NO_WRAP,
                effect::OUTLINE,
            ),
        );
        let remaining = add(
            tree,
            text(
                TextKind::Client(Some(LabelText::Client(TextSlot::new(initial)))),
                u32::MAX,
                None,
                LayoutFlags::RIGHT | LayoutFlags::NO_WRAP,
                effect::OUTLINE,
            ),
        );
        let top_bar = fills(
            tree,
            Box::new(TopBar {
                opacity: Rc::clone(&opacity),
            }),
        );
        let band = add(
            tree,
            Box::new(Band {
                opacity: Rc::clone(&opacity),
            }),
        );

        for (id, code, name, layer) in [
            (
                server_ip,
                code::SERVER_IP,
                Some("ServerIp"),
                layer::SERVER_IP,
            ),
            (image, code::IMAGE, None, layer::IMAGE),
            (mission, code::MISSION, Some("Mission"), layer::CONTENT),
            (bar, code::BAR, None, layer::CONTENT),
            (status, code::STATUS, None, layer::CONTENT),
            (remaining, code::REMAINING, None, layer::CONTENT),
            (top_bar, code::TOP_BAR, None, layer::BANDS),
            (band, code::BAND, None, layer::BANDS),
        ] {
            tree.set_identity(id, Some(code), name);
            tree.set_layer(id, layer);
            tree.set_mouse_enabled(id, false);
        }
        tree.set_mouse_enabled(frame, false);
        tree.set_visible(server_ip, spec.server_address.is_some());

        let mut screen = Self {
            frame,
            image,
            server_ip,
            mission,
            bar,
            status,
            remaining,
            top_bar,
            band,
            warning: None,
            opacity,
            status_key: initial,
            remaining_key: initial,
            last: None,
            closing: None,
            gone: false,
            form: if spec.mobile { FORM_MOBILE } else { FORM },
        };
        screen.resize(tree, res, forms);
        screen
    }

    /// Places `Mission` and `ServerIp` by `Loading` (`LoadingMobile` under the flag), then
    /// the bar, the two lines and the band. Call it after [`Tree::set_scale`] or a device
    /// resize too.
    pub fn resize(&mut self, tree: &mut Tree, res: &mut Resources, forms: Option<&UiForms>) {
        if self.gone {
            return;
        }
        // `ServerIp` is 0 × 0 in the form ("native"): the frame's own size
        // stands in for the native size when the form places it, so it takes
        // its text's size first.
        let scale = *tree.scale();
        let address = tree
            .control_mut::<LoadingText>(self.server_ip)
            .and_then(|t| t.address_size(res, &scale));
        if let (Some([w, h]), Some(at)) = (address, tree.rect(self.server_ip)) {
            tree.set_rect(self.server_ip, Rect::new(at.x, at.y, w, h));
        }
        let forms = PLAIN.or(forms, self.form);
        // Every control of the form is a child here: it places.
        let _ = place_form(tree, self.frame, forms, self.form, SafeZone::NONE);
        self.relayout(tree, res);
    }

    /// The resize rule only.
    fn relayout(&self, tree: &mut Tree, res: &mut Resources) {
        let scale = *tree.scale();
        let size = tree.content_size(self.frame);
        let line = Measure::line(u32::MAX).effects(effect::OUTLINE);
        let height = default_text_height(res, &scale);
        // Measured through the frames' own slots, so a text held while its
        // new key lands keeps its width (the `strings` module doc's hold).
        let native = |tree: &mut Tree, res: &mut Resources, id: FrameId| {
            tree.control_mut::<LoadingText>(id)
                .and_then(|t| match &t.source {
                    TextKind::Client(Some(label)) => label_size(res, &scale, label, &[], line),
                    _ => None,
                })
                .unwrap_or([0.0, height])
        };
        let n4 = native(tree, res, self.status);
        let n5 = native(tree, res, self.remaining);
        let l = layout(size, height + BAR_HEIGHT_PAD, n4, n5);
        tree.set_rect(self.bar, l.bar);
        tree.set_rect(self.status, l.status);
        tree.set_rect(self.band, l.band);
        match l.remaining {
            Some(r) => {
                tree.set_rect(self.remaining, r);
                tree.set_visible(self.remaining, true);
            }
            None => tree.set_visible(self.remaining, false),
        }
        if let Some(id) = self.warning {
            let wrapped = Measure::wrapped(u32::MAX, l.bar.w).effects(effect::OUTLINE);
            let h = tree
                .control_mut::<LoadingText>(id)
                .and_then(|t| match &t.source {
                    TextKind::Client(Some(label)) => label_size(res, &scale, label, &[], wrapped),
                    _ => None,
                })
                .map_or(height, |[_, h]| h);
            let y = l.status.y - TEXT_GAP - h;
            tree.set_rect(id, Rect::new(l.bar.x, y, l.bar.w, h));
        }
    }

    /// OURS: Eden's own warning `text` over the status line, until the screen
    /// goes. Once per screen.
    pub fn warn(&mut self, tree: &mut Tree, res: &mut Resources, text: EdenText) {
        if self.warning.is_some() || self.closing.is_some() || self.gone {
            return;
        }
        let key = StringKey::Eden { text, num: None };
        let control = LoadingText {
            source: TextKind::Client(Some(LabelText::Client(TextSlot::new(key)))),
            style: u32::MAX,
            colour: None,
            flags: LayoutFlags(0),
            effects: effect::OUTLINE,
            opacity: Rc::clone(&self.opacity),
        };
        let none = Rect::new(0.0, 0.0, 0.0, 0.0);
        let id = tree.add(self.frame, FrameSpec::new(none, Box::new(control)));
        tree.set_identity(id, Some(code::WARNING), None);
        tree.set_layer(id, layer::CONTENT);
        tree.set_mouse_enabled(id, false);
        self.warning = Some(id);
        self.relayout(tree, res);
    }

    /// The per-frame update with a reading at `now_ms`. Applied only while the
    /// screen shows, and then only when at least [`UPDATE_MS`] have passed
    /// since the last applied reading and this one differs from it (the first
    /// always applies). Returns whether it was applied. The percent never
    /// closes the screen.
    pub fn update(
        &mut self,
        tree: &mut Tree,
        res: &mut Resources,
        progress: LoadingProgress,
        now_ms: u64,
    ) -> bool {
        if self.closing.is_some() || self.gone {
            return false;
        }
        if let Some((last, at)) = self.last {
            let due = at.saturating_add(UPDATE_MS);
            if now_ms < due || progress == last {
                return false;
            }
        }
        self.last = Some((progress, now_ms));
        if let Some(bar) = tree.control_mut::<ProgressBar>(self.bar) {
            bar.percent = progress.percent.min(100);
        }
        self.status_key = status_key(progress);
        self.remaining_key = remaining_key(progress);
        for (id, key) in [
            (self.status, self.status_key),
            (self.remaining, self.remaining_key),
        ] {
            if let Some(t) = tree.control_mut::<LoadingText>(id) {
                match &mut t.source {
                    TextKind::Client(Some(label)) => label.set_client(key),
                    source => {
                        *source = TextKind::Client(Some(LabelText::Client(TextSlot::new(key))));
                    }
                }
            }
        }
        // The native widths changed: the overlap rule again.
        self.relayout(tree, res);
        true
    }

    /// The close: the fade starts at `now_ms` (once; a second close
    /// changes nothing). Either sender closes the same way.
    pub fn close(&mut self, close: LoadingClose, now_ms: u64) {
        let _ = close;
        if self.closing.is_none() {
            self.closing = Some(now_ms);
        }
    }

    /// Advances the fade to `now_ms`: linear, 1 → 0 over [`FADE_MS`], then
    /// the whole subtree is removed.
    pub fn advance(&mut self, tree: &mut Tree, now_ms: u64) -> LoadingPhase {
        if self.gone {
            return LoadingPhase::Gone;
        }
        let Some(start) = self.closing else {
            return LoadingPhase::Showing;
        };
        let elapsed = now_ms.saturating_sub(start).min(u64::from(FADE_MS));
        let elapsed = u16::try_from(elapsed).unwrap_or(FADE_MS);
        if elapsed >= FADE_MS {
            self.opacity.set(0.0);
            tree.remove(self.frame);
            self.gone = true;
            return LoadingPhase::Gone;
        }
        self.opacity
            .set(1.0 - f32::from(elapsed) / f32::from(FADE_MS));
        LoadingPhase::Fading
    }

    /// The whole frame's opacity (the frame fade), 1 until the close.
    pub fn opacity(&self) -> f32 {
        self.opacity.get()
    }

    /// Where the screen is.
    pub fn phase(&self) -> LoadingPhase {
        match (self.gone, self.closing) {
            (true, _) => LoadingPhase::Gone,
            (false, Some(_)) => LoadingPhase::Fading,
            (false, None) => LoadingPhase::Showing,
        }
    }
}

// ---- the controls ---------------------------------------------------------------

/// Paints `paint` at `opacity`: directly when opaque, aside and alpha-scaled
/// when fading (straight colours, as `char_select`'s `InfoBlock` does). The
/// name tags fade the same way (`game::agent_text`).
pub(crate) fn faded(opacity: f32, out: &mut DrawList, paint: impl FnOnce(&mut DrawList)) {
    let opacity = opacity.clamp(0.0, 1.0);
    if opacity <= 0.0 {
        return;
    }
    if opacity >= 1.0 {
        paint(out);
        return;
    }
    let mut aside = DrawList::new(out.clip());
    paint(&mut aside);
    for draw in aside.into_draws() {
        let mut mesh = draw.mesh;
        for v in &mut mesh.vertices {
            let [r, g, b, a] = v.color.to_array();
            v.color = Color32::from_rgba_premultiplied(r, g, b, scale_alpha(a, opacity));
        }
        out.with_clip(draw.clip, |out| out.push_mesh(mesh, draw.blend));
    }
}

/// White, straight RGBA: a texture drawn as it is.
const WHITE: [u8; 4] = [0xff; 4];

/// The loading frame itself: draws nothing, takes no input.
#[derive(Debug)]
pub struct LoadingFrame;

impl Control for LoadingFrame {
    fn kind(&self) -> &'static str {
        "loading"
    }

    fn draw(&self, _: &FrameView<'_>, _: &mut DrawList, _: &mut Resources) {}
}

/// The destination's image, centred cover, alpha blend.
#[derive(Debug)]
pub struct CoverImage {
    file: u32,
    opacity: Rc<Cell<f32>>,
}

impl Control for CoverImage {
    fn kind(&self) -> &'static str {
        "loading_image"
    }

    fn draw(&self, view: &FrameView<'_>, out: &mut DrawList, res: &mut Resources) {
        let Some((tex, _)) = res.image(self.file) else {
            return;
        };
        let (scale, offset) = cover_uv(
            IMAGE_NATIVE,
            IMAGE_UV_SCALE,
            IMAGE_UV_OFFSET,
            [view.rect.w, view.rect.h],
        );
        let uv = [
            offset[0],
            offset[1],
            offset[0] + scale[0],
            offset[1] + scale[1],
        ];
        let dev = view.scale.to_device(view.rect);
        faded(self.opacity.get(), out, |out| {
            out.push_quad(dev, uv, tex, WHITE, Blend::Alpha);
        });
    }
}

/// The top bar, an 8-vertex mesh of [`art::TOP_BAR`].
#[derive(Debug)]
pub struct TopBar {
    opacity: Rc<Cell<f32>>,
}

/// The mesh's indices: three quads, vertex `2k` the column's top, `2k + 1` its
/// bottom.
const TOP_BAR_INDICES: [u32; 18] = [0, 2, 3, 0, 3, 1, 2, 4, 5, 2, 5, 3, 4, 6, 7, 4, 7, 5];

impl Control for TopBar {
    fn kind(&self) -> &'static str {
        "loading_top_bar"
    }

    fn draw(&self, view: &FrameView<'_>, out: &mut DrawList, res: &mut Resources) {
        let Some((tex, _)) = res.image(art::TOP_BAR) else {
            return;
        };
        let r = view.rect;
        let (xs, us, ys) = top_bar_geometry(r.w, r.h, |v| view.scale.align_ceil(v));
        let mut mesh = Mesh::with_texture(tex.texture_id());
        for (x, u) in xs.into_iter().zip(us) {
            for (y, v) in ys.into_iter().zip(TOP_BAR_V) {
                let p = view.scale.to_device(Rect::new(r.x + x, r.y + y, 0.0, 0.0));
                mesh.vertices.push(Vertex {
                    pos: pos2(p.x, p.y),
                    uv: pos2(u, v),
                    color: Color32::WHITE,
                });
            }
        }
        mesh.indices.extend_from_slice(&TOP_BAR_INDICES);
        faded(self.opacity.get(), out, |out| {
            out.push_mesh(mesh, Blend::Alpha);
        });
    }
}

/// The bottom band, [`art::BAND`] stretched over its rect.
#[derive(Debug)]
pub struct Band {
    opacity: Rc<Cell<f32>>,
}

impl Control for Band {
    fn kind(&self) -> &'static str {
        "loading_band"
    }

    fn draw(&self, view: &FrameView<'_>, out: &mut DrawList, res: &mut Resources) {
        let Some((tex, _)) = res.image(art::BAND) else {
            return;
        };
        let dev = view.scale.to_device(view.rect);
        faded(self.opacity.get(), out, |out| {
            out.push_quad(dev, [0.0, 0.0, 1.0, 1.0], tex, WHITE, Blend::Alpha);
        });
    }
}

/// The frame's default text height: one line of the default style, frame units.
fn default_text_height(res: &mut Resources, scale: &UiScale) -> Unit {
    text_size(
        res,
        scale,
        &RichText::plain("0"),
        &[],
        Measure::line(u32::MAX),
    )[1]
}

/// One quad of the fill: its `x` span from the bar's left edge, frame units,
/// and the `u` at each end.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct FillQuad {
    /// Left and right, frame units from the bar's left edge.
    pub x: [Unit; 2],
    /// `u` at the left and the right.
    pub u: [f32; 2],
}

/// The fill, horizontal: over a bar `width` wide at fraction `t`, the art's
/// head `FILL_HEAD` ends at `round(t · (width − 6))`; left of the art its first
/// column stretches to the bar's left edge, right of it its last column to the
/// right edge. `u` is the art's `[u0, u1]`. All `f32`, as the client computes
/// it; the round is `roundf`.
pub fn fill_quads(width: Unit, t: f32, u: [f32; 2]) -> Vec<FillQuad> {
    let [a, b] = FILL_HEAD;
    let gap = b - a;
    let (x0, x1) = (0.0, width);
    let end = (t * ((x1 - x0) - gap) + x0).round();
    let start = end - a;
    let left = start.max(x0);
    let right_raw = end + gap + (FILL_NATIVE_W - b);
    let right = right_raw.min(x1);
    let du = u[1] - u[0];
    let u_left = u[0] + ((left - start) / FILL_NATIVE_W) * du;
    let u_right = u[1] - ((right_raw - right) / FILL_NATIVE_W) * du;
    let mut quads = Vec::with_capacity(3);
    if x0 < start {
        quads.push(FillQuad {
            x: [x0, left],
            u: [u[0], u[0]],
        });
    }
    quads.push(FillQuad {
        x: [left, right],
        u: [u_left, u_right],
    });
    if right_raw < x1 {
        quads.push(FillQuad {
            x: [right, x1],
            u: [u[1], u[1]],
        });
    }
    quads
}

/// The frame template's rect: the bar grown by [`BAR_FRAME_OUTSET`].
pub fn frame_rect(bar: Rect) -> Rect {
    let [l, t, r, b] = BAR_FRAME_OUTSET;
    Rect::new(bar.x - l, bar.y - t, bar.w + l + r, bar.h + t + b)
}

/// The frame template's grid: [`BAR_FRAME_MARGIN`] on every side of a
/// [`BAR_FRAME_ART`]-square art.
pub fn frame_grid(bar: Rect) -> NineSlice {
    let r = frame_rect(bar);
    let (m, art) = (BAR_FRAME_MARGIN, BAR_FRAME_ART);
    NineSlice {
        x: SliceAxis::new(r.x, r.x + r.w, m, m, art),
        y: SliceAxis::new(r.y, r.y + r.h, m, m, art),
    }
}

/// The percent text's rect: the bar's, `device_px` lower (y-up: both edges
/// minus one device pixel).
pub fn text_rect(bar: Rect, device_px: Unit) -> Rect {
    Rect::new(bar.x, bar.y + device_px, bar.w, bar.h)
}

/// Whether a bar `height` tall shows its text, with `line` the default text
/// height.
pub fn shows_text(height: Unit, line: Unit) -> bool {
    height >= line * BAR_TEXT_MIN_LINES
}

/// The percent text, `"%u%%"`.
pub fn percent_glyphs(percent: u8) -> String {
    format!("{percent}%")
}

/// The progress bar with skin 1: its fill, its percent text
/// and its frame, at the bar's percent. No glow: the loading screen
/// never starts one.
#[derive(Debug)]
pub struct ProgressBar {
    percent: u8,
    opacity: Rc<Cell<f32>>,
}

impl ProgressBar {
    /// The fill, 0..=100.
    pub fn percent(&self) -> u8 {
        self.percent
    }

    /// The skin's fill.
    fn fill(&self, view: &FrameView<'_>, out: &mut DrawList, res: &mut Resources) {
        let skin = art::BAR_SKINS.get(art::BAR_SKIN).copied();
        let Some((tex, size)) = skin.and_then(|f| res.image(f)) else {
            return;
        };
        // The image list's cell, half a texel in.
        let [u0, v0, u1, v1] = image_uv([0, 0], size, size);
        let t = f32::from(self.percent.min(PERCENT_MAX)) / f32::from(PERCENT_MAX);
        let r = view.rect;
        for q in fill_quads(r.w, t, [u0, u1]) {
            let rect = Rect::new(r.x + q.x[0], r.y, q.x[1] - q.x[0], r.h);
            let uv = [q.u[0], v0, q.u[1], v1];
            out.push_quad(view.scale.to_device(rect), uv, tex, WHITE, Blend::Alpha);
        }
    }

    /// The percent text: default style, soft shadow.
    fn label(&self, view: &FrameView<'_>, out: &mut DrawList, res: &mut Resources) {
        let r = view.rect;
        if !shows_text(r.h, default_text_height(res, view.scale)) {
            return;
        }
        let percent = self.percent.min(PERCENT_MAX);
        let rich = RichText {
            runs: vec![TextRun {
                content: RunContent::Text(percent_glyphs(percent).chars().collect()),
                style: RunStyle::default(),
                break_before: Break::None,
                indent: 0,
                bullet: false,
            }],
            anchors: Vec::new(),
        };
        let req = TextRequest {
            text: &rich,
            rect: text_rect(r, 1.0 / view.scale.px_per_unit),
            style: u32::MAX,
            extra_effects: effect::SOFT_SHADOW,
            colour: Some(BAR_TEXT_COLOUR),
            flags: LayoutFlags(BAR_TEXT_FLAGS | LayoutFlags::CAP_BAND),
            hovered_anchor: None,
            slots: &[],
            frame: view.id,
            generation: u32::from(percent),
        };
        let _ = text::frame_text(out, res, &req, view);
    }
}

impl Control for ProgressBar {
    fn kind(&self) -> &'static str {
        "loading_bar"
    }

    fn text_source(&self) -> TextSource {
        TextSource::Runtime
    }

    /// The client's layers in order: the fill, the text, the frame template.
    fn draw(&self, view: &FrameView<'_>, out: &mut DrawList, res: &mut Resources) {
        faded(self.opacity.get(), out, |out| {
            self.fill(view, out, res);
            self.label(view, out, res);
            if let Some((tex, _)) = res.image(art::BAR_FRAME) {
                let grid = frame_grid(view.rect);
                out.push_mesh(grid.mesh(view.scale, tex, WHITE), Blend::Alpha);
            }
        });
    }
}

/// What a loading text shows.
#[derive(Debug)]
enum TextKind {
    /// A client string (`None`: nothing).
    Client(Option<LabelText>),
    /// The server address, drawn as a literal slot (module docs).
    Address(Option<ServerAddress>),
}

/// `ServerIp`, `Mission` and the two status lines: a text over the frame rect.
#[derive(Debug)]
pub struct LoadingText {
    source: TextKind,
    style: u32,
    colour: Option<[u8; 4]>,
    flags: LayoutFlags,
    effects: u32,
    opacity: Rc<Cell<f32>>,
}

/// One run that is parameter slot 0: the address's digits, literal.
fn slot_text() -> RichText {
    RichText {
        runs: vec![TextRun {
            content: RunContent::Slot(0),
            style: RunStyle::default(),
            break_before: Break::None,
            indent: 0,
            bullet: false,
        }],
        anchors: Vec::new(),
    }
}

impl LoadingText {
    /// The client string it shows, if it shows one.
    pub fn string_key(&self) -> Option<StringKey> {
        match &self.source {
            TextKind::Client(Some(LabelText::Client(slot))) => Some(slot.key()),
            _ => None,
        }
    }

    /// The address's native size (the form gives `ServerIp` 0 × 0: "native"),
    /// laid out as it draws; `None` for any other text.
    fn address_size(&self, res: &mut Resources, scale: &UiScale) -> Option<[Unit; 2]> {
        let TextKind::Address(Some(address)) = &self.source else {
            return None;
        };
        let digits = address.dotted_for_glyph();
        let slots = [SlotValue::Glyphs(&digits)];
        let m = Measure::line(self.style).effects(self.effects);
        Some(text_size(res, scale, &slot_text(), &slots, m))
    }

    fn request<'a>(
        &self,
        text: &'a RichText,
        view: &FrameView<'_>,
        generation: u32,
        slots: &'a [SlotValue<'a>],
    ) -> TextRequest<'a> {
        TextRequest {
            text,
            rect: view.rect,
            style: self.style,
            extra_effects: self.effects,
            colour: self.colour,
            flags: self.flags,
            hovered_anchor: None,
            slots,
            frame: view.id,
            generation,
        }
    }
}

impl Control for LoadingText {
    fn kind(&self) -> &'static str {
        "loading_text"
    }

    fn text_source(&self) -> TextSource {
        match &self.source {
            TextKind::Client(Some(_)) => self.string_key().map_or(TextSource::None, |k| match k {
                StringKey::Id(id) => TextSource::Authored(id),
                _ => TextSource::Runtime,
            }),
            TextKind::Address(Some(_)) => TextSource::Runtime,
            _ => TextSource::None,
        }
    }

    fn draw(&self, view: &FrameView<'_>, out: &mut DrawList, res: &mut Resources) {
        let opacity = self.opacity.get();
        match &self.source {
            TextKind::Client(Some(label)) => {
                let Some((now, generation)) = label.resolve(res) else {
                    return;
                };
                let req = self.request(now.rich(), view, generation, &[]);
                faded(opacity, out, |out| {
                    let _ = text::frame_text(out, res, &req, view);
                });
            }
            TextKind::Address(Some(address)) => {
                let digits = address.dotted_for_glyph();
                let rich = slot_text();
                let slots = [SlotValue::Glyphs(&digits)];
                let req = self.request(&rich, view, 0, &slots);
                faded(opacity, out, |out| {
                    let _ = text::frame_text(out, res, &req, view);
                });
            }
            _ => {}
        }
    }
}

#[cfg(test)]
mod tests;
