//! The map viewer's triage capture: with the world's interface, `/bug` and
//! **Ctrl+Shift+F9** put its text and frame in the bug report's archive
//! (`crate::bug_report`); without it, Ctrl+Shift+F9
//! writes `triage_<stamp>.txt` and `triage_<stamp>.png` in the captures
//! folder ([`capture_dir`]: the profile's `captures` beside its logs, as the
//! auto screenshots), so a visual bug seen in the window can be re-rendered
//! headlessly and pinned to a part without seeing the player's screen.
//!
//! One button plus a hotkey, an image and a text report in a known folder,
//! the written path shown on screen.
//!
//! # The part under the cursor
//!
//! A CPU ray from the eye through the cursor pixel is tested against every
//! loaded prop and foliage part: its box, then every triangle, two-sided
//! (props draw with culling off). The depth texel alone cannot name the part:
//! a blended part writes no depth, and those are exactly
//! the parts a blending bug is about. The hit's texcoord samples the part's
//! layer-0 texture so a cut-out texel can be told from a solid one. A posed
//! prop (`prop_clock`) is crossed per instance, its template skinned by that
//! instance's palette; a depth point no listed part sits at gets a line saying
//! so.

use std::fmt::Write as _;
use std::path::{Path, PathBuf};

use crate::part_draw::blend_name;
pub(crate) use crate::part_draw::draw_state_words;
use crate::prop_clock::{PropClock, PropEffectsInfo};
pub(crate) use crate::ray::{Mesh, Skin, ray_box, ray_mesh, ray_sprite};
use eden_client::map_content::geometry::PartOrigin;
use eden_client::props::animation::PropAnimation;
use eden_math::v3::{add, scale, sub};
use eden_render::controls::Orbit;

/// The hotkey's key, taken with Ctrl and Shift only ([`is_hotkey`]): a plain
/// F9 is the client's bound action `0xb8` (toggle all bags)
/// (`crate::inventory_feed`), so it goes to the game binds.
pub(crate) const HOTKEY: egui::Key = egui::Key::F9;

/// Whether `key` with `modifiers` is the hotkey: [`HOTKEY`] with exactly
/// Ctrl and Shift (either side, as the OS state reports them).
pub(crate) fn is_hotkey(key: Option<egui::Key>, modifiers: egui::Modifiers) -> bool {
    key == Some(HOTKEY) && modifiers.ctrl && modifiers.shift && !modifiers.alt
}

/// Frames to wait for the depth texel before writing without it: a request
/// outside the frame, or on a device that cannot copy depth, never lands.
pub(crate) const DEPTH_WAIT_FRAMES: u32 = 10;

/// How many ray hits the report lists, nearest first.
const MAX_HITS: usize = 8;
/// How many parts the nearest-to-the-point fallback lists.
const MAX_NEAREST: usize = 5;

/// Variables the repro line sets itself, or that would change the mode it
/// runs in (`EDEN_GAME_PKT` opens a replay; `EDEN_CAMERA` overrides a spawn).
const REPRO_OWNED: [&str; 8] = [
    "EDEN_GAME_DAT",
    "EDEN_MAP",
    "EDEN_CAMERA",
    "EDEN_SHOT",
    "EDEN_SHOT_SIZE",
    "EDEN_SPAWN",
    "EDEN_GAME_PKT",
    "EDEN_GAME_PKT_REQUIRED",
];

/// The captures folder, the auto screenshot's (`map_view::shots_dir`);
/// without a profile, `captures` in the working directory.
pub(crate) fn capture_dir() -> PathBuf {
    crate::map_view::shots_dir().unwrap_or_else(|| PathBuf::from(crate::map_view::SHOTS_DIR))
}

/// A capture in flight: asked for on one frame, written once the frame was
/// presented and read back and the depth texel has landed (or timed out).
#[derive(Debug)]
pub(crate) struct Pending {
    /// Milliseconds since the Unix epoch when it was asked for.
    pub(crate) unix_ms: u64,
    /// The cursor's last pixel over the map, physical, top-left origin.
    pub(crate) pixel: Option<[u32; 2]>,
    /// The pose the frame was drawn with.
    pub(crate) orbit: Orbit,
    /// The vertical field of view the frame was drawn with, radians
    /// (`MapView::fov_y`): the ray and the depth point use it.
    pub(crate) fov_y: f32,
    /// The window's physical size.
    pub(crate) extent: [u32; 2],
    pub(crate) pixels_per_point: f32,
    /// The depth texel under `pixel`, once it arrived.
    pub(crate) depth: Option<f32>,
    /// The presented frame, or why there is none; `None` until presented.
    pub(crate) screenshot: Option<Result<eden_render::Screenshot, String>>,
    /// Frames drawn since it was asked for.
    pub(crate) frames: u32,
    /// How `pixel` was chosen ([`Aim::frame`]).
    pub(crate) aimed: &'static str,
    /// Ctrl+Shift+H hid the interface (`crate::hide_ui`): the PNG holds the
    /// scene alone.
    pub(crate) ui_hidden: bool,
    /// The map clock's seconds when it was asked for (the repro's
    /// `EDEN_ANIM_T`); `None` without a map clock.
    pub(crate) anim_t: Option<f32>,
    /// The presented frame's lights of the night, so that a mark made later
    /// is read with them.
    pub(crate) lights: Option<crate::light_report::FrameLights>,
}

impl Pending {
    /// Takes `sample` when it is the texel this capture asked for.
    pub(crate) fn offer_depth(&mut self, sample: &eden_render::depth_pick::DepthSample) -> bool {
        let mine = self.depth.is_none()
            && self.pixel == Some(sample.pixel)
            && self.extent == sample.extent;
        if mine {
            self.depth = Some(sample.depth);
        }
        mine
    }

    /// Whether everything that can arrive has.
    pub(crate) fn ready(&self) -> bool {
        self.screenshot.is_some()
            && (self.pixel.is_none() || self.depth.is_some() || self.frames >= DEPTH_WAIT_FRAMES)
    }
}

/// `YYYYMMDD_HHMMSS_mmm` in UTC.
#[allow(
    clippy::arithmetic_side_effects,
    clippy::integer_division,
    reason = "civil-from-days on a u64 millisecond count; every term is bounded far below u64::MAX"
)]
pub(crate) fn stamp(unix_ms: u64) -> String {
    let millis = unix_ms % 1000;
    let secs = unix_ms / 1000;
    let (days, day_secs) = (secs / 86_400, secs % 86_400);
    // Howard Hinnant's `civil_from_days`, for days since 1970-01-01 >= 0.
    let z = days + 719_468;
    let era = z / 146_097;
    let doe = z - era * 146_097;
    let yoe = (doe - doe / 1_460 + doe / 36_524 - doe / 146_096) / 365;
    let doy = doe - (365 * yoe + yoe / 4 - yoe / 100);
    let mp = (5 * doy + 2) / 153;
    let day = doy - (153 * mp + 2) / 5 + 1;
    let month = if mp < 10 { mp + 3 } else { mp - 9 };
    let year = yoe + era * 400 + u64::from(month <= 2);
    format!(
        "{year:04}{month:02}{day:02}_{:02}{:02}{:02}_{millis:03}",
        day_secs / 3_600,
        day_secs % 3_600 / 60,
        day_secs % 60
    )
}

/// The orbit in `EDEN_CAMERA`'s syntax (`map_shot::parse_camera`). `{}` on an
/// `f32` prints the shortest text that parses back to the same value.
pub(crate) fn camera_arg(orbit: &Orbit) -> String {
    let [x, y, z] = orbit.focus();
    format!(
        "{x},{y},{z},{},{},{}",
        orbit.yaw(),
        orbit.pitch(),
        orbit.distance()
    )
}

/// What the report writes for a variable whose value it does not print.
const HIDDEN: &str = "<set>";

/// Whether the report may print `name`'s `value`: the repro's own variables,
/// the launch-only renderer switches, the Options window's switches, the
/// animation time, and any purely numeric value (ASCII digits, `+`, `-`,
/// `.`, `,`: a flag, a count, a camera tuple). Any other value may be a
/// credential, a player's name or a private path, and the report is made
/// to be shared.
fn value_shown(name: &str, value: &str) -> bool {
    let numeric = !value.is_empty()
        && value
            .bytes()
            .all(|b| b.is_ascii_digit() || matches!(b, b'+' | b'-' | b'.' | b','));
    numeric
        || REPRO_OWNED.contains(&name)
        || LAUNCH_ONLY.contains(&name)
        || name == crate::prop_clock::ANIM_T_ENV
        || eden_client::options::EdenPref::ALL
            .iter()
            .any(|p| p.env() == Some(name))
}

/// The `EDEN_*` variables a repro carries through unchanged: every one in
/// `all` whose value the report may print, except those the line sets or
/// that change its mode, sorted.
pub(crate) fn carried_env(all: &[(String, String)]) -> Vec<(String, String)> {
    let mut carried: Vec<_> = all
        .iter()
        .filter(|(name, value)| {
            name.starts_with("EDEN_")
                && !REPRO_OWNED.contains(&name.as_str())
                && value_shown(name, value)
        })
        .cloned()
        .collect();
    carried.sort();
    carried
}

/// Every `EDEN_*` variable in this process, with what was handed over in
/// memory at start and is absent from the environment: the saved switches
/// (`crate::options::export_env`) and the container (`EDEN_DATA_DIR`,
/// `launcher::profile::export_container`), sorted.
pub(crate) fn eden_env() -> Vec<(String, String)> {
    let process: Vec<_> = std::env::vars_os()
        .filter_map(|(name, value)| {
            let name = name.into_string().ok()?;
            name.starts_with("EDEN_")
                .then(|| (name, value.to_string_lossy().into_owned()))
        })
        .collect();
    let container = crate::launcher::profile::game_data().map(|(path, _)| path);
    eden_env_from(process, crate::options::handed_over(), container)
}

/// [`eden_env`] over its inputs: `process` is the environment's `EDEN_*`
/// variables, `handed` the switches handed over, `container` the container
/// handed over. A name the environment has keeps its value.
pub(crate) fn eden_env_from(
    process: Vec<(String, String)>,
    handed: &[(&str, &str)],
    container: Option<&Path>,
) -> Vec<(String, String)> {
    let mut all = process;
    // `EDEN_DATA_DIR` names the container directory itself.
    let container = container.map(|p| {
        (
            eden_client::setup::profile::DATA_DIR_VAR,
            p.to_string_lossy().into_owned(),
        )
    });
    let handed = handed
        .iter()
        .map(|&(name, value)| (name, value.to_owned()))
        .chain(container);
    for (name, value) in handed {
        if !all.iter().any(|(n, _)| n == name) {
            all.push((name.to_owned(), value));
        }
    }
    all.sort();
    all
}

/// The renderer switches read from the launch environment, which the
/// Options window cannot flip. Each is on unless its
/// value trims to `0` (`eden_render::switches::on`).
pub(crate) const LAUNCH_ONLY: [&str; 2] = ["EDEN_CONTACT", "EDEN_SHADOW_TRANSMIT"];

/// [`LAUNCH_ONLY`] as `lookup` reads them: `NAME=value (on|off)`, or `NAME
/// unset (on)`.
pub(crate) fn launch_only_line(lookup: impl Fn(&str) -> Option<String>) -> String {
    LAUNCH_ONLY
        .iter()
        .map(|name| match lookup(name) {
            Some(value) => {
                let on = if value.trim() == "0" { "off" } else { "on" };
                format!("{name}={value} ({on})")
            }
            None => format!("{name} unset (on)"),
        })
        .collect::<Vec<_>>()
        .join(", ")
}

/// The anti-aliasing in force and the render scale, which the Options window
/// sets and the launch env does not show; then the launch-only switches.
pub(crate) fn render_line(aa: eden_render::antialias::AntiAlias) -> String {
    format!(
        "render   anti-aliasing {aa:?} in force; render scale {}%; launch-only: {}",
        eden_render::render_scale::RenderScale::requested().percent(),
        launch_only_line(|name| std::env::var(name).ok())
    )
}

/// The headless re-render of a capture: `map_shot` with the same map, camera
/// and size, run from the repository root.
#[derive(Debug, Clone, PartialEq)]
pub(crate) struct Repro {
    pub(crate) game_dat: Option<String>,
    pub(crate) map: u32,
    pub(crate) camera: String,
    pub(crate) size: [u32; 2],
    /// Where the shot goes: beside the capture ([`capture_dir`]).
    pub(crate) shot: String,
    /// [`carried_env`].
    pub(crate) carried: Vec<(String, String)>,
    /// `EDEN_ANIM_T`, the map clock's seconds at the capture.
    pub(crate) anim_t: Option<f32>,
}

impl Repro {
    fn assignments(&self) -> Vec<(String, String)> {
        let mut all = Vec::new();
        if let Some(dat) = self.game_dat.as_ref() {
            all.push(("EDEN_GAME_DAT".to_owned(), dat.clone()));
        }
        all.extend(self.carried.iter().cloned());
        all.push(("EDEN_MAP".to_owned(), self.map.to_string()));
        all.push(("EDEN_CAMERA".to_owned(), self.camera.clone()));
        all.push((
            "EDEN_SHOT_SIZE".to_owned(),
            format!("{}x{}", self.size[0], self.size[1]),
        ));
        all.push(("EDEN_SHOT".to_owned(), self.shot.clone()));
        if let Some(t) = self.anim_t {
            all.push((crate::prop_clock::ANIM_T_ENV.to_owned(), format!("{t:.3}")));
        }
        all
    }

    /// For Git Bash / sh.
    pub(crate) fn bash(&self) -> String {
        let mut line = String::new();
        for (name, value) in self.assignments() {
            let _ = write!(line, "{name}={} ", sh_quote(&value));
        }
        line.push_str("target/debug/eden");
        line
    }

    /// For PowerShell; clears the four variables after so the next plain run
    /// opens the window rather than shooting.
    pub(crate) fn powershell(&self) -> String {
        let mut line = String::new();
        for (name, value) in self.assignments() {
            let _ = write!(line, "$env:{name}='{}'; ", value.replace('\'', "''"));
        }
        line.push_str(
            "& .\\target\\debug\\eden.exe; \
             Remove-Item Env:EDEN_SHOT,Env:EDEN_SHOT_SIZE,Env:EDEN_CAMERA,Env:EDEN_MAP",
        );
        if self.anim_t.is_some() {
            line.push_str(",Env:EDEN_ANIM_T");
        }
        line
    }
}

/// `value` as one POSIX shell word.
fn sh_quote(value: &str) -> String {
    let plain = !value.is_empty()
        && value
            .chars()
            .all(|c| c.is_ascii_alphanumeric() || "_./:,=+-".contains(c));
    if plain {
        value.to_owned()
    } else {
        format!("'{}'", value.replace('\'', "'\\''"))
    }
}

// ---------------------------------------------------------------------------
// The ray cast
// ---------------------------------------------------------------------------

/// The report's field-of-view line: the drawn one, and, when it is not the
/// viewer's default, that the repro shot draws at the default (`EDEN_CAMERA`
/// carries no field of view).
fn fov_line(fov_y: f32) -> String {
    let default = crate::map_controls::FOV_Y;
    if fov_y.to_bits() == default.to_bits() {
        format!("{fov_y} rad (the viewer's default)")
    } else {
        format!("{fov_y} rad drawn; the repro shot draws at the default {default} rad")
    }
}

/// The cursor's world ray `(eye, unit direction)`, as [`build`] casts it.
pub(crate) fn cursor_ray(pending: &Pending) -> Option<([f32; 3], [f32; 3])> {
    pixel_ray(pending, pending.pixel?)
}

/// The world ray through pixel `[x, y]` of `pending`'s frame.
pub(crate) fn pixel_ray(pending: &Pending, [x, y]: [u32; 2]) -> Option<([f32; 3], [f32; 3])> {
    let view = crate::map_controls::pick_view_at(&pending.orbit, pending.extent, pending.fov_y);
    let size = [
        crate::map_controls::pixels(pending.extent[0]),
        crate::map_controls::pixels(pending.extent[1]),
    ];
    let at = [
        crate::map_controls::pixels(x),
        crate::map_controls::pixels(y),
    ];
    eden_render::camera::view_ray(&view, at, size)
}

/// The distance from `point` to a box, `0` inside it.
pub(crate) fn box_distance(point: [f32; 3], min: [f32; 3], max: [f32; 3]) -> f32 {
    let mut gap = [0.0_f32; 3];
    for (((g, p), lo), hi) in gap.iter_mut().zip(point).zip(min).zip(max) {
        *g = (lo - p).max(p - hi).max(0.0);
    }
    gap[0].hypot(gap[1]).hypot(gap[2])
}

/// The alpha of the `R8G8B8A8` texel at `uv`, wrapped (the game's default address
/// mode), nearest texel.
pub(crate) fn alpha_at(width: u32, height: u32, pixels: &[u8], uv: [f32; 2]) -> Option<u8> {
    #[allow(
        clippy::cast_possible_truncation,
        clippy::cast_sign_loss,
        reason = "a wrapped coordinate in [0, 1) times a u32 side, floored"
    )]
    let texel = |c: f32, side: u32| -> Option<usize> {
        let wrapped = f64::from(c).rem_euclid(1.0);
        let at = (wrapped * f64::from(side)).floor() as u32;
        usize::try_from(at.min(side.checked_sub(1)?)).ok()
    };
    let (x, y) = (texel(uv[0], width)?, texel(uv[1], height)?);
    let row = y.checked_mul(usize::try_from(width).ok()?)?;
    let at = row.checked_add(x)?.checked_mul(4)?.checked_add(3)?;
    pixels.get(at).copied()
}

// ---------------------------------------------------------------------------
// The report
// ---------------------------------------------------------------------------

/// One part as the report names it.
#[derive(Debug, Clone, PartialEq)]
pub(crate) struct PartRow {
    pub(crate) foliage: bool,
    /// A posed prop's template part, crossed under one instance's palette
    /// (`prop_clock`); `index` is the template's.
    pub(crate) posed: bool,
    /// Index in `MapProps` (or `MapFoliage`) order.
    pub(crate) index: usize,
    pub(crate) origin: Option<PartOrigin>,
    /// `D3DBLEND` `(src, dst)`, `None` unblended.
    pub(crate) blend: Option<(u32, u32)>,
    pub(crate) depth_write: bool,
    pub(crate) band: u8,
    /// `(GEQUAL rather than LEQUAL, reference 0..=1)`.
    pub(crate) alpha_test: Option<(bool, f32)>,
    /// The layer-0 texture's `.dat` file id.
    pub(crate) texture: Option<u32>,
    /// Its decoded size; `None` when it did not decode (drawn flat).
    pub(crate) texture_size: Option<[u32; 2]>,
    /// The part's `DX9S` technique ([`dx9s_words`]), empty with none.
    pub(crate) dx9s: String,
    pub(crate) min: [f32; 3],
    pub(crate) max: [f32; 3],
}

/// A part's `DX9S` technique: its pass count, pass 0's own blend and alpha
/// test (which replace the row's on a translated draw) and its layers'
/// files. Empty with none.
fn dx9s_words(technique: Option<&eden_client::dx9s_material::Dx9sTechnique>) -> String {
    let Some(technique) = technique else {
        return String::new();
    };
    let pass = technique.passes.first().map_or_else(
        || "no pass".to_owned(),
        |p| {
            format!(
                "pass 0 blend {:?}, alpha test {:?}",
                p.state.blend, p.state.alpha_test
            )
        },
    );
    format!(
        "DX9S technique: {} pass(es), {pass}, layers {:?}",
        technique.passes.len(),
        technique.textures
    )
}

/// A part the cursor ray crosses.
#[derive(Debug, Clone, PartialEq)]
pub(crate) struct HitRow {
    pub(crate) part: PartRow,
    pub(crate) distance: f32,
    pub(crate) uv: Option<[f32; 2]>,
    /// The layer-0 texture's alpha at `uv`, 0..=255.
    pub(crate) alpha: Option<u8>,
    /// What Eden knows of this part's draw this frame
    /// ([`draw_state`]): its drop reason where one is readable, a posed
    /// prop's clock and visibility track.
    pub(crate) state: Vec<String>,
}

/// What the depth texel said.
#[derive(Debug, Clone, Copy, PartialEq)]
pub(crate) enum DepthRead {
    /// The cursor was never over the map.
    NoCursor,
    /// The texel did not arrive in [`DEPTH_WAIT_FRAMES`] frames.
    NotArrived,
    /// Nothing wrote depth there and no water was crossed.
    Nothing(f32),
    /// The world point it unprojects to (or the water surface in front).
    Point {
        depth: f32,
        point: [f32; 3],
        distance: f32,
    },
}

/// Everything a triage text holds.
#[derive(Debug, Clone, PartialEq)]
pub(crate) struct Report {
    pub(crate) stamp: String,
    pub(crate) map: u32,
    pub(crate) window: [u32; 2],
    pub(crate) pixels_per_point: f32,
    pub(crate) camera: String,
    pub(crate) eye: [f32; 3],
    /// The drawn vertical field of view, radians.
    pub(crate) fov_y: f32,
    pub(crate) repro: Repro,
    pub(crate) env: Vec<(String, String)>,
    pub(crate) cursor: Option<[u32; 2]>,
    /// How the cursor pixel was chosen.
    pub(crate) aimed: &'static str,
    pub(crate) depth: DepthRead,
    /// Nearest first, at most [`MAX_HITS`].
    pub(crate) hits: Vec<HitRow>,
    /// All crossings before truncation.
    pub(crate) hits_total: usize,
    /// Parts nearest the depth point by box distance; only when no ray hit.
    pub(crate) nearest: Vec<(PartRow, f32)>,
    /// Agents, their particles and the props' effect emitters under the
    /// cursor, pre-rendered by their owners ([`write()`]'s `effects`).
    pub(crate) effects: Vec<String>,
    /// The lights of the night ([`crate::light_report::FrameLights::lines`]).
    pub(crate) lights: Vec<String>,
    /// Pre-rendered counter lines.
    pub(crate) stats: Vec<String>,
    /// What the PNG is, or why there is none.
    pub(crate) image: String,
}

/// Whether a crossing `distance` from the eye is the depth point `depth`
/// from it (within 0.2 % plus one unit).
fn at_depth(depth: f32, distance: f32) -> bool {
    (depth - distance).abs() <= depth.mul_add(0.002, 1.0)
}

fn write_part(out: &mut String, part: &PartRow) {
    let kind = match (part.foliage, part.posed) {
        (true, _) => "foliage",
        (false, true) => "posed prop",
        (false, false) => "prop",
    };
    let _ = match part.origin {
        Some(o) => writeln!(
            out,
            "    {kind} part {}: model {} (0x{:X}), {} {}, geoset {}, foliage {}",
            part.index,
            o.model_id,
            o.model_id,
            if part.foliage {
                "placement"
            } else {
                "instance"
            },
            o.instance,
            o.geoset,
            if part.foliage { "yes" } else { "no" },
        ),
        None => writeln!(out, "    {kind} part {}: origin not recorded", part.index),
    };
    let op = part
        .origin
        .and_then(|o| o.op)
        .map_or_else(|| "none read".to_owned(), |op| op.to_string());
    let blend = part.blend.map_or_else(
        || "none (opaque)".to_owned(),
        |(src, dst)| format!("{}/{} ({src}/{dst})", blend_name(src), blend_name(dst)),
    );
    let test = part.alpha_test.map_or_else(
        || "none".to_owned(),
        |(geq, reference)| format!("{} {reference:.3}", if geq { "GEQUAL" } else { "LEQUAL" }),
    );
    let _ = writeln!(
        out,
        "    material: texOps[0] {op}; blend {blend}; depth write {}; band {}; alpha test {test}",
        if part.depth_write { "on" } else { "off" },
        part.band
    );
    let texture = match (part.texture, part.texture_size) {
        (Some(id), Some([w, h])) => format!("{id} (0x{id:X}), {w}x{h}, layer 0 only"),
        (Some(id), None) => format!("{id} (0x{id:X}), did not decode: drawn in the flat colour"),
        (None, _) => "none named".to_owned(),
    };
    let _ = writeln!(out, "    texture: {texture}");
    if !part.dx9s.is_empty() {
        let _ = writeln!(out, "    {}", part.dx9s);
    }
    let _ = writeln!(out, "    box: min {:?} max {:?}", part.min, part.max);
}

impl Report {
    /// The text written to `triage_<stamp>.txt`.
    pub(crate) fn text(&self) -> String {
        let mut out = String::new();
        let _ = writeln!(out, "=== eden map viewer -- triage capture ===");
        let _ = writeln!(out, "stamp    {} (UTC)", self.stamp);
        let _ = writeln!(out, "map      {}", self.map);
        let _ = writeln!(
            out,
            "window   {}x{} physical pixels, {} pixels per point",
            self.window[0], self.window[1], self.pixels_per_point
        );
        let _ = writeln!(out, "camera   EDEN_CAMERA={}", self.camera);
        let _ = writeln!(out, "eye      {:?}", self.eye);
        let _ = writeln!(out, "fov      {}", fov_line(self.fov_y));

        let _ = writeln!(out, "\n--- repro: the same camera and size, headless ---");
        let _ = writeln!(out, "bash:       {}", self.repro.bash());
        let _ = writeln!(out, "powershell: {}", self.repro.powershell());
        let _ = writeln!(
            out,
            "(run from the repository root. The shot's water clock is t=0 and it has no UI \
             panels; everything else is the window's passes -- map_shot.rs.)"
        );

        let _ = writeln!(out, "\n--- EDEN_* in effect (launch values) ---");
        if self.env.is_empty() {
            let _ = writeln!(out, "(none)");
        }
        for (name, value) in &self.env {
            let note = if name == "EDEN_MAP" && *value != self.map.to_string() {
                "   <- the map the viewer OPENED with; the captured map is `map` above"
            } else {
                ""
            };
            let value = if value_shown(name, value) {
                value.as_str()
            } else {
                HIDDEN
            };
            let _ = writeln!(out, "{name}={value}{note}");
        }

        let _ = writeln!(out, "\n--- cursor ---");
        match self.cursor {
            Some([x, y]) => {
                let _ = writeln!(
                    out,
                    "pixel    [{x}, {y}] of {}x{} ({})",
                    self.window[0], self.window[1], self.aimed
                );
            }
            None => {
                let _ = writeln!(out, "pixel    none: the cursor was never over the map");
            }
        }
        let _ = match self.depth {
            DepthRead::NoCursor => writeln!(out, "depth    not asked (no cursor pixel)"),
            DepthRead::NotArrived => writeln!(
                out,
                "depth    the texel did not arrive in {DEPTH_WAIT_FRAMES} frames"
            ),
            DepthRead::Nothing(depth) => writeln!(
                out,
                "depth    {depth} -- nothing wrote depth here and no water was crossed (sky)"
            ),
            DepthRead::Point {
                depth,
                point,
                distance,
            } => writeln!(
                out,
                "depth    {depth} (depth-buffer readback)\nworld    {point:?}, {distance} from the eye"
            ),
        };

        self.write_parts(&mut out);

        let _ = writeln!(
            out,
            "\n--- agents, particles and effect emitters under the cursor ---"
        );
        let _ = writeln!(
            out,
            "method: the same ray against each drawn agent's posed box (its parts' draw states \
             listed) and against every live particle sprite of the agents and of the props' \
             effect emitters (camera-facing quad, its circumradius). Particles write no depth, so \
             one IN FRONT of the depth point is drawn over it."
        );
        if self.effects.is_empty() {
            let _ = writeln!(out, "(none crossed, or no cursor pixel)");
        }
        for line in &self.effects {
            let _ = writeln!(out, "{line}");
        }

        let _ = writeln!(out, "\n--- lights of the night ---");
        for line in &self.lights {
            let _ = writeln!(out, "{line}");
        }

        let _ = writeln!(out, "\n--- frame ---");
        for line in &self.stats {
            let _ = writeln!(out, "{line}");
        }
        let _ = writeln!(out, "\n--- image ---\n{}", self.image);
        out
    }

    fn write_parts(&self, out: &mut String) {
        let _ = writeln!(out, "\n--- parts under the cursor ---");
        let _ = writeln!(
            out,
            "method: CPU ray from the eye through the cursor pixel against every loaded prop \
             (a posed one per instance, under its palette) and foliage part (box, then every \
             triangle, two-sided). The hit is geometric; \
             `alpha` is the layer-0 texel at the hit's texcoord, so a cut-out texel can be \
             told from a solid one. The depth buffer holds depth-WRITING parts only, so a hit \
             in front of the depth point is a part that writes no depth (blended)."
        );
        if self.cursor.is_none() {
            let _ = writeln!(out, "(no cursor pixel, no ray)");
            return;
        }
        let depth_distance = match self.depth {
            DepthRead::Point { distance, .. } => Some(distance),
            _ => None,
        };
        if self.hits.is_empty() {
            let _ = writeln!(out, "the ray crosses no prop or foliage part");
        } else {
            let _ = writeln!(
                out,
                "{} part(s) crossed, nearest first{}:",
                self.hits_total,
                if self.hits_total > self.hits.len() {
                    format!(" (first {} listed)", self.hits.len())
                } else {
                    String::new()
                }
            );
        }
        for (rank, hit) in self.hits.iter().enumerate() {
            let relation = depth_distance.map_or_else(String::new, |depth| {
                let gap = depth - hit.distance;
                if at_depth(depth, hit.distance) {
                    " -- AT the depth point: this is the depth-writing surface".to_owned()
                } else if gap > 0.0 {
                    format!(" -- {gap:.1} IN FRONT of the depth point (writes no depth there)")
                } else {
                    format!(" -- {:.1} behind the depth point (hidden)", -gap)
                }
            });
            let _ = writeln!(
                out,
                "hit {}: {:.1} from the eye{relation}",
                rank.saturating_add(1),
                hit.distance
            );
            write_part(out, &hit.part);
            let alpha = match (hit.uv, hit.alpha) {
                (Some([u, v]), Some(alpha)) => {
                    let verdict = hit.part.alpha_test.map_or("", |(geq, reference)| {
                        let a = f32::from(alpha) / 255.0;
                        if (geq && a >= reference) || (!geq && a <= reference) {
                            " (passes the alpha test)"
                        } else {
                            " (DISCARDED by the alpha test)"
                        }
                    });
                    format!("uv [{u:.4}, {v:.4}], alpha {alpha}{verdict}")
                }
                (Some([u, v]), None) => format!("uv [{u:.4}, {v:.4}], no texture to sample"),
                (None, _) => "no texcoord 0".to_owned(),
            };
            let _ = writeln!(out, "    at hit: {alpha}");
            for line in &hit.state {
                let _ = writeln!(out, "    {line}");
            }
        }
        if let Some(depth) = depth_distance
            && !self.hits.iter().any(|hit| at_depth(depth, hit.distance))
        {
            let _ = writeln!(
                out,
                "NO listed part is AT the depth point ({depth:.1} from the eye): what wrote depth \
                 there is terrain, water, an agent, or a draw this ray does not walk"
            );
        }
        if !self.nearest.is_empty() {
            let _ = writeln!(
                out,
                "fallback: the {} parts whose boxes are nearest the depth point:",
                self.nearest.len()
            );
            for (part, distance) in &self.nearest {
                let _ = writeln!(out, "  {distance:.1} from the point:");
                write_part(out, part);
            }
        }
    }
}

// ---------------------------------------------------------------------------
// Gathering, from the loaded map
// ---------------------------------------------------------------------------

/// The textures a part can name, by `.dat` id: `(width, height, pixels)`.
type Textures<'a> = std::collections::BTreeMap<u32, (u32, u32, &'a [u8])>;

fn textures(content: &crate::map_load::content::MapContent) -> Textures<'_> {
    content
        .props
        .textures()
        .iter()
        .chain(content.foliage.textures())
        .map(|t| (t.file_id(), (t.width(), t.height(), t.pixels())))
        .collect()
}

/// Which part a [`parts`] entry is: enough to build its [`PartRow`] later
/// ([`part_row`]), so a capture names only the parts it reports.
#[derive(Clone, Copy, Debug)]
struct PartKey {
    foliage: bool,
    /// Index in `MapProps` (a posed part's template) or `MapFoliage` order.
    index: usize,
    /// A posed prop's instance and that instance's part box.
    posed: Option<(usize, [f32; 3], [f32; 3])>,
}

/// Every prop and foliage part, as `(key, mesh)`. A posed prop's template
/// part (model space) is listed once per instance, under that instance's
/// palette from `posed` (the window's clock, or the load's first pose).
fn parts<'a>(
    content: &'a crate::map_load::content::MapContent,
    posed: &'a PropAnimation,
) -> Vec<(PartKey, Mesh<'a>)> {
    let mut out = Vec::new();
    let templates: std::collections::BTreeSet<usize> = (0..posed.instance_count())
        .filter_map(|instance| posed.instance_parts(instance))
        .flat_map(|(range, _)| range)
        .collect();
    let key = |foliage, index| PartKey {
        foliage,
        index,
        posed: None,
    };
    let mut index = 0_usize;
    while let Some(part) = content.props.part(index) {
        if !templates.contains(&index) {
            out.push((key(false, index), mesh_of(part)));
        }
        index = index.saturating_add(1);
    }
    for instance in 0..posed.instance_count() {
        let Some((range, _)) = posed.instance_parts(instance) else {
            continue;
        };
        for (k, template) in range.enumerate() {
            let (Some(part), Some((palette, (min, max)))) =
                (content.props.part(template), posed.part_pose(instance, k))
            else {
                continue;
            };
            let group_at = part.0.group_offset.map(|at| usize::from(at.get()));
            out.push((
                PartKey {
                    posed: Some((instance, min, max)),
                    ..key(false, template)
                },
                Mesh {
                    min,
                    max,
                    skin: Some(Skin { palette, group_at }),
                    ..mesh_of(part)
                },
            ));
        }
    }
    let mut index = 0_usize;
    while let Some(part) = content.foliage.part(index) {
        // A foliage part's vertices are its template's, in model space.
        let transform = content.foliage.part_transform(index);
        out.push((
            key(true, index),
            Mesh {
                transform,
                ..mesh_of(part)
            },
        ));
        index = index.saturating_add(1);
    }
    out
}

/// What the capture can say about part `key`'s draw this frame.
///
/// - A static prop or foliage part: the visibility state applied at load
///   (`vis::default_state`) removed a hidden geoset before decode, so a part
///   the ray crosses is not vis-hidden.
/// - A posed prop's part ([`PropAnimation`]): its visibility track at the
///   instance's time (`part_hidden`), whether its clock runs and its tick
///   (`moving_tick`), and its model's sequence ids.
///
/// The last record's verdict (`verdicts`): drawn, faded, by its
/// translated passes, or dropped and why (`Scene::part_verdict`), and for a
/// posed part the playing sequence and its source and the visibility track
/// that hides its geoset (`PropAnimation::playing` / `hiding_track`).
fn draw_state(posed: &PropAnimation, key: PartKey, verdicts: Verdicts<'_>) -> Vec<String> {
    let mut out = Vec::new();
    let part = key.posed.and_then(|(instance, ..)| {
        posed
            .instance_parts(instance)
            .and_then(|(range, _)| key.index.checked_sub(range.start))
            .map(|k| (instance, k))
    });
    let verdict = if key.foliage {
        None
    } else {
        verdicts(key.index, part)
    };
    let scene = verdict.map_or_else(
        || "not read (no scene for this part)".to_owned(),
        |verdict| match verdict {
            eden_render::PartVerdict::Drawn => "drawn".to_owned(),
            eden_render::PartVerdict::Faded(opacity) => {
                format!("drawn faded, opacity {opacity:.3}")
            }
            eden_render::PartVerdict::Translated => {
                "drawn by its translated DX9S passes".to_owned()
            }
            eden_render::PartVerdict::Dropped(why) => format!("DROPPED: {why:?}"),
        },
    );
    out.push(format!("scene (last record): {scene}"));
    let Some((instance, ..)) = key.posed else {
        out.push(
            "draw: static part; the load-time visibility state keeps only shown geosets \
             (not vis-hidden)"
                .to_owned(),
        );
        return out;
    };
    let geoset = part.and_then(|(_, k)| posed.instance_state(instance)?.geosets.get(k).copied());
    let vis = match part.and_then(|(_, k)| posed.part_hidden(instance, k)) {
        Some(true) => {
            let track = geoset
                .and_then(|g| posed.hiding_track(instance, g))
                .map_or_else(|| "?".to_owned(), |t| t.to_string());
            format!(
                "HIDDEN by visibility track {track} at the instance's time: DROPPED (not drawn)"
            )
        }
        Some(false) => "shown by its visibility track at the instance's time".to_owned(),
        None => "not stepped (the instance's clock does not run, or no visibility lists): \
                 the load-time state decides"
            .to_owned(),
    };
    out.push(format!(
        "draw: posed prop instance {instance}, geoset {}; vis track: {vis}",
        geoset.map_or_else(|| "?".to_owned(), |g| g.to_string())
    ));
    let clock = posed.moving_tick(instance).map_or_else(
        || "not run here (a still model, no sequence set): the load's first pose".to_owned(),
        |tick| format!("runs, tick {tick}"),
    );
    let ids: Vec<String> = posed
        .sequence_ids(instance)
        .iter()
        .map(|id| format!("{id:#x}"))
        .collect();
    let playing = posed.playing(instance).map_or_else(
        || "none".to_owned(),
        |((index, id), source)| {
            let source = match source {
                eden_client::props::animation::SequenceSource::Override(with) => {
                    format!("the explorer's override {with:?}")
                }
                eden_client::props::animation::SequenceSource::Server => {
                    "the server's 270".to_owned()
                }
                eden_client::props::animation::SequenceSource::OfflineIdle => {
                    "the offline idle (the list's prop idle row)".to_owned()
                }
                eden_client::props::animation::SequenceSource::FirstRow => {
                    "the table's first row (unset)".to_owned()
                }
            };
            format!(
                "index {index} id {} from {source}",
                id.map_or_else(|| "?".to_owned(), |id| format!("{id:#x}"))
            )
        },
    );
    out.push(format!(
        "clock: {clock}; playing {playing}; model {} sequences [{}]",
        posed
            .model_id(instance)
            .map_or_else(|| "?".to_owned(), |m| m.to_string()),
        ids.join(", ")
    ));
    out
}

/// The report's row for the part `key` names.
fn part_row(
    content: &crate::map_load::content::MapContent,
    posed: &PropAnimation,
    textures: &Textures<'_>,
    key: PartKey,
) -> PartRow {
    let PartKey {
        foliage,
        index,
        posed: pose,
    } = key;
    let (origin, state, technique, part) = if foliage {
        (
            content.foliage.part_origin(index),
            content.foliage.part_state(index),
            content.foliage.part_dx9s(index),
            content.foliage.part(index),
        )
    } else {
        (
            content.props.part_origin(index),
            content.props.part_state(index),
            content.props.part_dx9s(index),
            content.props.part(index),
        )
    };
    let origin = match pose {
        Some((instance, ..)) => origin.map(|o| PartOrigin {
            instance: posed.prop_index(instance).unwrap_or(o.instance),
            ..o
        }),
        None => origin,
    };
    // `key` came from [`parts`], so the part is there; none reads as empty.
    let (part_min, part_max, texture, alpha_test) = part.map_or(
        ([0.0; 3], [0.0; 3], None, None),
        |(_, _, _, min, max, texture, alpha_test)| (min, max, texture, alpha_test),
    );
    let (min, max) = pose.map_or((part_min, part_max), |(_, min, max)| (min, max));
    let state = state.unwrap_or(eden_client::map_content::geometry::PartDrawState::OPAQUE);
    PartRow {
        foliage,
        posed: pose.is_some(),
        index,
        origin,
        blend: state.blend,
        depth_write: state.depth_write,
        band: state.band,
        alpha_test,
        texture,
        texture_size: texture.and_then(|id| textures.get(&id).map(|&(w, h, _)| [w, h])),
        dx9s: dx9s_words(technique),
        min,
        max,
    }
}

/// Every part map prop `prop_index` draws, as the report lists
/// them ([`part_row`]): its baked parts, or a posed instance's template parts
/// under that instance's box (the same split as [`parts`]).
pub(crate) fn prop_rows(
    content: &crate::map_load::content::MapContent,
    posed: &PropAnimation,
    prop_index: usize,
) -> Vec<PartRow> {
    let textures = textures(content);
    if let Some(instance) = posed.instance_of_prop(prop_index)
        && let Some((range, _)) = posed.instance_parts(instance)
    {
        return range
            .enumerate()
            .filter_map(|(k, template)| {
                let (_, (min, max)) = posed.part_pose(instance, k)?;
                Some(part_row(
                    content,
                    posed,
                    &textures,
                    PartKey {
                        foliage: false,
                        index: template,
                        posed: Some((instance, min, max)),
                    },
                ))
            })
            .collect();
    }
    let mut out = Vec::new();
    let mut index = 0_usize;
    while content.props.part(index).is_some() {
        if content
            .props
            .part_origin(index)
            .is_some_and(|o| o.instance == prop_index)
        {
            out.push(part_row(
                content,
                posed,
                &textures,
                PartKey {
                    foliage: false,
                    index,
                    posed: None,
                },
            ));
        }
        index = index.saturating_add(1);
    }
    out
}

/// (the explorer's properties window): map prop
/// `prop_index`'s effects ([`PropEffectsInfo`]); `eye` is the camera, for
/// the bolts' facing.
pub(crate) fn prop_effects(
    clock: &PropClock,
    content: &crate::map_load::content::MapContent,
    prop_index: usize,
    eye: [f32; 3],
) -> PropEffectsInfo {
    let rows = prop_rows(content, clock.animation(), prop_index);
    let bounds = rows
        .iter()
        .fold(None, |acc: Option<([f32; 3], [f32; 3])>, row| {
            Some(acc.map_or((row.min, row.max), |(lo, hi)| {
                (
                    [
                        lo[0].min(row.min[0]),
                        lo[1].min(row.min[1]),
                        lo[2].min(row.min[2]),
                    ],
                    [
                        hi[0].max(row.max[0]),
                        hi[1].max(row.max[1]),
                        hi[2].max(row.max[2]),
                    ],
                )
            }))
        });
    let points = &content.lighting.points;
    let lights = bounds.map_or_else(Vec::new, |(lo, hi)| {
        eden_render::map_light::select_draw_lights(lo, hi, points)
            .indices()
            .filter_map(|i| {
                let i = usize::from(i);
                points.get(i).map(|light| (i, *light))
            })
            .collect()
    });
    PropEffectsInfo {
        effects: clock.effects().effects_of_prop(prop_index, eye),
        particles_on: clock
            .effects()
            .kind_on(eden_client::props::effects::EffectKind::Particles),
        bolts_on: clock
            .effects()
            .kind_on(eden_client::props::effects::EffectKind::Bolts),
        sounds_on: clock
            .effects()
            .kind_on(eden_client::props::effects::EffectKind::Sounds),
        lights,
    }
}

/// The props' triage lines: each prop effect emitter whose
/// live particles the ray `(eye, unit dir)` passes through, nearest
/// first, with the cloud's draw state. Empty with no ray.
pub(crate) fn prop_triage_lines(
    clock: &PropClock,
    ray: Option<([f32; 3], [f32; 3])>,
) -> Vec<String> {
    const MAX_ROWS: usize = 8;
    let Some((eye, dir)) = ray else {
        return Vec::new();
    };
    let mut rows: Vec<(f32, String)> = Vec::new();
    for draw in clock.effects().draws(eye) {
        let Some(model) = clock.effects().model(draw.model) else {
            continue;
        };
        for cloud in &draw.clouds {
            let near = cloud
                .sprites
                .iter()
                .filter_map(|s| ray_sprite(eye, dir, s.centre, s.size))
                .fold(None, |best: Option<f32>, t| {
                    Some(best.map_or(t, |b| b.min(t)))
                });
            let Some(t) = near else {
                continue;
            };
            let look = model.clouds().get(cloud.cloud).map(|c| &c.look);
            rows.push((
                t,
                format!(
                    "emitter: prop {} cloud {}, {} live sprite(s), nearest crossed {t:.1} from \
                     the eye; {}; alpha test {:?}",
                    draw.prop_index,
                    cloud.cloud,
                    cloud.sprites.len(),
                    look.map_or_else(|| "no look".to_owned(), |l| draw_state_words(&l.state)),
                    look.map(|l| l.alpha_test),
                ),
            ));
        }
    }
    rows.sort_by(|a, b| a.0.total_cmp(&b.0));
    rows.into_iter()
        .take(MAX_ROWS)
        .map(|(_, line)| line)
        .collect()
}

/// A part's ray mesh, in its own space (no transform, no skin).
fn mesh_of(part: eden_client::map_content::geometry::PropPartRef<'_>) -> Mesh<'_> {
    let (desc, vertices, indices, min, max, _, _) = part;
    Mesh {
        stride: usize::from(desc.stride.get()),
        position_at: usize::from(desc.position_offset),
        uv_at: desc.texcoord0_offset.map(|at| usize::from(at.get())),
        vertices,
        indices,
        min,
        max,
        transform: None,
        skin: None,
    }
}

/// The scene's last record and the device's pipeline builds so far.
pub(crate) type MeshStats = (eden_render::RecordStats, eden_render::PipelineStats);

/// The frame's cheap counters.
fn stats(
    content: &crate::map_load::content::MapContent,
    mesh: Option<MeshStats>,
    shown_parts: usize,
) -> Vec<String> {
    let mut lines = vec![format!(
        "parts    {} prop + {} foliage = {shown_parts}; textures {} prop + {} foliage decoded",
        content.props.len(),
        content.foliage.len(),
        content.props.textures().len(),
        content.foliage.textures().len(),
    )];
    if let Some(o) = content.props.outcome() {
        lines.push(format!(
            "props    {} of {} instances drawn from {} models ({} refused); {} parts cut out, \
             {} with no op read{}",
            o.instances_drawn,
            o.instances,
            o.models,
            o.models_refused,
            o.parts_cut_out,
            o.parts_op_unread,
            if o.budget_spent { "; BUDGET SPENT" } else { "" }
        ));
    }
    if let Some(o) = content.foliage.outcome() {
        lines.push(format!(
            "foliage  {} of {} placements drawn from {} models; {} parts cut out, {} with no op \
             read{}",
            o.placements_drawn,
            o.placements,
            o.models,
            o.parts_cut_out,
            o.parts_op_unread,
            if o.budget_spent { "; BUDGET SPENT" } else { "" }
        ));
    }
    lines.push(format!(
        "world    {} terrain patches, {} tile slices, sky {}, water {}",
        content.terrain.patches().len(),
        content.tiles.len(),
        if content.sky.is_some() { "yes" } else { "no" },
        if content.water.is_some() { "yes" } else { "no" },
    ));
    if let Some((_, p)) = mesh {
        // A build inside a record is a frame stall;
        // once every loader prepares, that count stops moving.
        lines.push(format!(
            "pipelines so far on this device: {} built at load, {} built inside a record{}, {} \
             built on a worker while their draws waited, {} reused, {:.1} ms building; {} \
             records waited {:.1} ms on another thread's build",
            p.at_load,
            p.in_record,
            if p.last_in_record.is_empty() {
                String::new()
            } else {
                format!(" (the latest by {})", p.last_in_record)
            },
            p.in_background,
            p.reused,
            p.build_ms,
            p.record_waits,
            p.record_wait_ms
        ));
        // The record-time build queue: the most at once and the busy wall
        // time, in all and per pass (busy vs build ms: the parallelism).
        let queue = eden_render::build_queue::load();
        let passes: Vec<String> = queue
            .passes
            .iter()
            .filter(|row| !row.pass.is_empty())
            .map(|row| format!("{} {} at once {:.1} ms", row.pass, row.peak, row.busy_ms))
            .collect();
        lines.push(format!(
            "background pipeline builds: at most {} at once, busy {:.1} ms ({})",
            queue.peak,
            queue.busy_ms,
            passes.join(", ")
        ));
    }
    lines.push(match mesh {
        Some((s, _)) => format!(
            "mesh     last frame (bindless path): {} draws handed in, {} recorded, {} culled, {} \
             commands, {} pipeline / {} set / {} buffer binds, {:.2} ms CPU record",
            s.draws,
            s.recorded,
            s.culled,
            s.commands,
            s.pipeline_binds,
            s.set_binds,
            s.buffer_binds,
            s.cpu.as_secs_f64() * 1000.0
        ),
        None => "mesh     no scene".to_owned(),
    });
    lines
}

/// The last record's verdict for a prop part, by its template
/// index and, posed, its `(instance, part)` (`PropClock::part_id` +
/// `Scene::part_verdict`); `None` where the window has none to give.
pub(crate) type Verdicts<'a> =
    &'a dyn Fn(usize, Option<(usize, usize)>) -> Option<eden_render::PartVerdict>;

/// No verdicts (the headless test, which has no scene).
#[cfg(test)]
pub(crate) const NO_VERDICTS: Verdicts<'static> = &|_, _| None;

/// Builds the report for `pending` over `content`, its posed props as
/// `posed` last posed them, the scene's verdicts from `verdicts`.
#[allow(clippy::too_many_lines, reason = "one triage window, row by row")]
pub(crate) fn build(
    pending: &Pending,
    (content, posed, verdicts): (
        &crate::map_load::content::MapContent,
        &PropAnimation,
        Verdicts<'_>,
    ),
    mesh: Option<MeshStats>,
    image: String,
) -> Report {
    let stamp = stamp(pending.unix_ms);
    let camera = camera_arg(&pending.orbit);
    let env = eden_env();
    let repro = Repro {
        game_dat: env
            .iter()
            .find(|(name, _)| name == "EDEN_GAME_DAT")
            .map(|(_, value)| value.clone()),
        map: content.file_id,
        camera: camera.clone(),
        size: pending.extent,
        shot: format!("captures/triage_{stamp}_repro.png"),
        carried: carried_env(&env),
        anim_t: pending.anim_t,
    };
    let water_z = content.water.as_ref().map(|(water, _)| -water.base_height);
    let eye = pending.orbit.eye();
    let depth = match (pending.pixel, pending.depth) {
        (None, _) => DepthRead::NoCursor,
        (Some(_), None) => DepthRead::NotArrived,
        (Some(pixel), Some(depth)) => crate::map_controls::pick_point_at(
            (&pending.orbit, pending.fov_y),
            pixel,
            pending.extent,
            depth,
            water_z,
        )
        .map_or(DepthRead::Nothing(depth), |point| DepthRead::Point {
            depth,
            point,
            distance: sub(point, eye).iter().fold(0.0_f32, |sum, d| sum.hypot(*d)),
        }),
    };

    let textures = textures(content);
    let all = parts(content, posed);
    let row = |key| part_row(content, posed, &textures, key);
    let ray = cursor_ray(pending);
    // The row is built for a crossed part only.
    let mut hits: Vec<HitRow> = ray.map_or_default(|(origin, dir)| {
        all.iter()
            .filter_map(|&(key, ref mesh)| {
                let hit = ray_mesh(origin, dir, mesh)?;
                let part = row(key);
                let alpha = hit.uv.zip(part.texture).and_then(|(uv, id)| {
                    let &(w, h, pixels) = textures.get(&id)?;
                    alpha_at(w, h, pixels, uv)
                });
                Some(HitRow {
                    part,
                    distance: hit.t,
                    uv: hit.uv,
                    alpha,
                    state: draw_state(posed, key, verdicts),
                })
            })
            .collect()
    });
    hits.sort_by(|a, b| a.distance.total_cmp(&b.distance));
    let hits_total = hits.len();
    hits.truncate(MAX_HITS);

    let nearest = match depth {
        DepthRead::Point { point, .. } if hits.is_empty() => {
            // The [`MAX_NEAREST`] smallest by `(distance, list order)`: what a
            // stable sort of every part kept, without sorting or naming them.
            let mut near: Vec<(f32, usize)> = all
                .iter()
                .enumerate()
                .map(|(at, (_, mesh))| (box_distance(point, mesh.min, mesh.max), at))
                .collect();
            let order =
                |a: &(f32, usize), b: &(f32, usize)| a.0.total_cmp(&b.0).then(a.1.cmp(&b.1));
            if let Some(last) = MAX_NEAREST.checked_sub(1).filter(|&last| last < near.len()) {
                near.select_nth_unstable_by(last, order);
            }
            near.truncate(MAX_NEAREST);
            near.sort_unstable_by(order);
            near.into_iter()
                .filter_map(|(distance, at)| Some((row(all.get(at)?.0), distance)))
                .collect()
        }
        _ => Vec::new(),
    };

    // A mark on the grabbed frame has no depth: the ray says where it is.
    let spot = match depth {
        DepthRead::Point { point, .. } => Some(point),
        _ => ray.and_then(|(from, dir)| {
            let ground = |xy| content.agents.fog_ground(xy);
            let ground = crate::light_report::ground_ahead(from, dir, ground);
            let hit = hits.first().map(|hit| hit.distance);
            let t = hit.into_iter().chain(ground).reduce(f32::min)?;
            Some(add(from, scale(dir, t)))
        }),
    };
    let lights = pending.lights.as_ref().map_or_else(
        || vec!["not read: no frame was presented".to_owned()],
        |lights| lights.lines((eye, pending.orbit.focus()), spot),
    );

    Report {
        stamp,
        map: content.file_id,
        window: pending.extent,
        pixels_per_point: pending.pixels_per_point,
        camera,
        eye,
        fov_y: pending.fov_y,
        repro,
        env,
        cursor: pending.pixel,
        aimed: pending.aimed,
        depth,
        hits,
        hits_total,
        nearest,
        effects: Vec::new(),
        lights,
        stats: stats(
            content,
            mesh,
            content.props.len().saturating_add(content.foliage.len()),
        ),
        image,
    }
}

/// How many parts a rectangle's ray grid lists ([`rect_lines`]).
pub(crate) const MAX_RECT_PARTS: usize = 16;

/// The parts the rays through `pixels` (of `pending`'s frame) cross, each
/// once at its nearest hit, nearest first, at most [`MAX_RECT_PARTS`]: one
/// line each, then a count of the rest.
pub(crate) fn rect_lines(
    pending: &Pending,
    (content, posed): (&crate::map_load::content::MapContent, &PropAnimation),
    pixels: &[[u32; 2]],
) -> Vec<String> {
    let all = parts(content, posed);
    let mut nearest: std::collections::BTreeMap<usize, f32> = std::collections::BTreeMap::new();
    for &pixel in pixels {
        let Some((origin, dir)) = pixel_ray(pending, pixel) else {
            continue;
        };
        for (at, (_, mesh)) in all.iter().enumerate() {
            if let Some(hit) = ray_mesh(origin, dir, mesh) {
                let best = nearest.entry(at).or_insert(hit.t);
                *best = best.min(hit.t);
            }
        }
    }
    let mut order: Vec<(usize, f32)> = nearest.into_iter().collect();
    order.sort_by(|a, b| a.1.total_cmp(&b.1).then(a.0.cmp(&b.0)));
    let textures = textures(content);
    let mut out: Vec<String> = order
        .iter()
        .take(MAX_RECT_PARTS)
        .filter_map(|&(at, t)| {
            let (key, _) = all.get(at)?;
            let mut line = String::new();
            write_part(&mut line, &part_row(content, posed, &textures, *key));
            let first = line.lines().next().unwrap_or_default().trim().to_owned();
            Some(format!("{t:9.1} units  {first}"))
        })
        .collect();
    if let Some(rest) = order.len().checked_sub(MAX_RECT_PARTS).filter(|&n| n > 0) {
        out.push(format!("... and {rest} more parts"));
    }
    out
}

/// Writes `triage_<stamp>.png` (when there is a frame) and `.txt` (home
/// folders hidden, `crate::launcher::crash::redact`), and returns the text
/// file's path.
///
/// # Errors
///
/// A sentence naming the file that could not be written.
pub(crate) fn write(
    pending: &mut Pending,
    content: (
        &crate::map_load::content::MapContent,
        &PropAnimation,
        Verdicts<'_>,
    ),
    mesh: Option<MeshStats>,
    (effects, frames): (Vec<String>, Vec<String>),
) -> Result<PathBuf, String> {
    let dir = capture_dir();
    std::fs::create_dir_all(&dir)
        .map_err(|error| format!("could not create {}: {error}", dir.display()))?;
    let stamp = stamp(pending.unix_ms);
    let png_path = dir.join(format!("triage_{stamp}.png"));
    let started = std::time::Instant::now();
    let image = match pending.screenshot.take() {
        Some(Ok(shot)) => {
            let line = format!(
                "{}: a readback of the presented swapchain frame, {}x{}, {} (encoded and \
                 written on a worker: the log says when)",
                png_path.display(),
                shot.extent[0],
                shot.extent[1],
                ui_note(pending.ui_hidden)
            );
            write_png_on_worker(png_path, shot, "triage capture");
            line
        }
        Some(Err(reason)) => format!("no PNG: {reason}. Render the repro line instead."),
        None => "no PNG: no frame was presented. Render the repro line instead.".to_owned(),
    };
    let png_ms = started.elapsed().as_secs_f64() * 1000.0;
    // The repro's shot beside the capture, wherever the folder is.
    let repro_shot = dir
        .join(format!("triage_{stamp}_repro.png"))
        .display()
        .to_string();
    let text = report_text(
        pending,
        content,
        mesh,
        (effects, frames),
        (image, repro_shot, png_ms),
    );
    // Home folders hidden, as in the bug report's archive.
    let text = crate::launcher::crash::redact(&text, crate::launcher::profile::process_env);
    let txt_path = dir.join(format!("triage_{stamp}.txt"));
    std::fs::write(&txt_path, text)
        .map_err(|error| format!("could not write {}: {error}", txt_path.display()))?;
    Ok(txt_path)
}

/// The report's text for `pending`: `image` says where its frame went,
/// `repro_shot` where the repro line renders, `png_ms` how long the frame's
/// hand-off took.
pub(crate) fn report_text(
    pending: &Pending,
    content: (
        &crate::map_load::content::MapContent,
        &PropAnimation,
        Verdicts<'_>,
    ),
    mesh: Option<MeshStats>,
    (effects, frames): (Vec<String>, Vec<String>),
    (image, repro_shot, png_ms): (String, String, f64),
) -> String {
    let started = std::time::Instant::now();
    let mut report = build(pending, content, mesh, image);
    report.repro.shot = repro_shot;
    report.effects = effects;
    // The window's frame-time histogram (`frame_stats`).
    report.stats.extend(frames);
    report
        .stats
        .push(format!("ui       {}", ui_note(pending.ui_hidden)));
    let build_ms = started.elapsed().as_secs_f64() * 1000.0;
    let since_press = std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map_or(0, |now| u64::try_from(now.as_millis()).unwrap_or(u64::MAX))
        .saturating_sub(pending.unix_ms);
    report.stats.push(format!(
        "capture  {since_press} ms from the press to this text, over {} frames; ray + report \
         {build_ms:.1} ms, PNG handed to a worker {png_ms:.1} ms",
        pending.frames
    ));
    report.text()
}

/// Encodes `shot` as a PNG and writes it to `path` on a
/// worker thread, logging the outcome as `what`; on this thread when no
/// worker starts.
pub(crate) fn write_png_on_worker(
    path: PathBuf,
    shot: eden_render::Screenshot,
    what: &'static str,
) {
    let job = move || {
        let started = std::time::Instant::now();
        let written = eden_render::png::rgba8_to_png(&shot.rgba, shot.extent)
            .map_err(|error| error.to_string())
            .and_then(|png| {
                std::fs::write(&path, &png)
                    .map(|()| png.len())
                    .map_err(|error| format!("{}: {error}", path.display()))
            });
        let ms = started.elapsed().as_secs_f64() * 1000.0;
        match written {
            Ok(bytes) => crate::report(&format_args!(
                "{what}: PNG written ({bytes} bytes, encode + write {ms:.1} ms, on a worker)"
            )),
            Err(error) => crate::report(&format_args!("{what}: no PNG: {error}")),
        }
    };
    let job = std::sync::Arc::new(std::sync::Mutex::new(Some(job)));
    let worker = std::sync::Arc::clone(&job);
    let spawned = std::thread::Builder::new()
        .name("eden-png".to_owned())
        .spawn(move || {
            if let Some(job) = worker.lock().ok().and_then(|mut job| job.take()) {
                job();
            }
        });
    if spawned.is_err()
        && let Some(job) = job.lock().ok().and_then(|mut job| job.take())
    {
        job();
    }
}

/// What the PNG holds besides the scene: the UI, or nothing while
/// Ctrl+Shift+H hides it.
const fn ui_note(ui_hidden: bool) -> &'static str {
    if ui_hidden {
        "the UI hidden (Ctrl+Shift+H): the scene alone"
    } else {
        "UI panels included"
    }
}

/// Where a capture points, and when it fires.
///
/// **Ctrl+Shift+F9 fires at once, at the pointer.** `/bug` cannot: the
/// pointer was wherever typing left it. So `/bug` **arms** the capture and
/// the next click on the map fires it at the clicked pixel; Esc disarms.
#[derive(Debug, Default)]
pub(crate) struct Aim {
    armed: bool,
    last: Option<[u32; 2]>,
}

/// One frame's input to [`Aim::frame`].
#[allow(
    clippy::struct_excessive_bools,
    reason = "four independent inputs of one frame, not a state"
)]
#[derive(Debug, Clone, Copy, Default)]
pub(crate) struct AimInput {
    /// The pointer's pixel when it is over the 3D view ([`map_pointer`]).
    pub(crate) over_map: Option<[u32; 2]>,
    /// A primary click landed on the map.
    pub(crate) map_clicked: bool,
    /// `/bug` was typed: arm.
    pub(crate) bug: bool,
    pub(crate) hotkey: bool,
    pub(crate) escape: bool,
}

impl Aim {
    /// Whether `/bug` has armed a capture that waits for a map click.
    pub(crate) const fn armed(&self) -> bool {
        self.armed
    }

    /// `Some((pixel, how))` when a capture fires this frame.
    pub(crate) fn frame(&mut self, input: AimInput) -> Option<(Option<[u32; 2]>, &'static str)> {
        if input.over_map.is_some() {
            self.last = input.over_map;
        }
        if input.hotkey {
            self.armed = false;
            return Some(match input.over_map {
                Some(pixel) => (Some(pixel), "the pointer when Ctrl+Shift+F9 was pressed"),
                None => (
                    self.last,
                    "Ctrl+Shift+F9 pressed over the UI: the last pointer position over the map",
                ),
            });
        }
        if input.bug {
            self.armed = true;
            return None;
        }
        if self.armed && input.escape {
            self.armed = false;
        }
        if self.armed && input.map_clicked && input.over_map.is_some() {
            self.armed = false;
            return Some((input.over_map, "clicked on the map after /bug"));
        }
        None
    }
}

/// Where the pointer is over the 3D view, or `None` when it is over egui
/// (the capture's own panel, another panel) or off the map.
pub(crate) fn map_pointer(ctx: &egui::Context, map: &egui::Response) -> Option<egui::Pos2> {
    let pos = map.hover_pos().filter(|_| map.hovered())?;
    (ctx.layer_id_at(pos) == Some(map.layer_id)).then_some(pos)
}

/// The capture's state, top right of the map, while there is one (armed by
/// `/bug`, capturing, or the last result): of `ui`'s space the side panels
/// left, so an open map list on the right keeps its top. Nothing shows
/// otherwise: there is no button (`/bug` and Ctrl+Shift+F9 start a capture).
pub(crate) fn show(ui: &egui::Ui, status: Option<&str>, busy: bool, armed: bool) {
    if !busy && !armed && status.is_none() {
        return;
    }
    let corner = ui
        .available_rect_before_wrap()
        .translate(CORNER_OFFSET)
        .right_top();
    egui::Area::new(area_id())
        .pivot(egui::Align2::RIGHT_TOP)
        .fixed_pos(corner)
        .show(ui.ctx(), |ui| {
            egui::Frame::popup(ui.style()).show(ui, |ui| {
                ui.set_max_width(STATUS_WIDTH);
                if busy {
                    ui.label("Capturing...");
                } else if armed {
                    ui.label("Click the spot on the map (Esc cancels)");
                }
                if let Some(status) = status {
                    ui.label(status);
                }
            });
        });
}

/// Width the status line wraps at, in points.
const STATUS_WIDTH: f32 = 360.0;

/// The panel's area.
pub(crate) fn area_id() -> egui::Id {
    egui::Id::unique("triage-capture")
}

/// The panel's top-right corner from the map's, points.
const CORNER_OFFSET: egui::Vec2 = egui::vec2(-12.0, 12.0);

#[cfg(test)]
mod tests;
