//! `EDEN_MAP` + `EDEN_SHOT`: the request a shot is taken with, the shot
//! itself, and the timed frames `EDEN_SHOT_FRAMES` asks for after it.

use crate::map_load::clock::MapClock;
use crate::map_load::content::load_map_content;
use crate::map_load::loaders::{foliage_loader, map_loader, surface_loader};
use crate::map_view::{aim_map, upload_map};
use crate::{
    MAP_WINDOW_HEIGHT, MAP_WINDOW_WIDTH, load_clock, map_scene_camera, map_shot, map_view, report,
    triage,
};

/// What a shot is taken with, besides the map and the path.
///
/// **Parsed once, from the environment, by [`run_shot`](crate::run_shot) --
/// and passed in rather than read inside [`shoot_map`]**, so a test can take a
/// shot without writing process-global variables (which edition 2024 makes
/// `unsafe`, and which race between parallel tests).
#[derive(Debug, Clone, Copy, PartialEq)]
pub(crate) struct ShotRequest {
    /// `EDEN_SPAWN`: stand the camera on the ground at `(x, y)`.
    pub(crate) spawn: Option<(f32, f32)>,
    /// `EDEN_CAMERA` or `EDEN_CAMERA_EYE`, overriding the pose.
    pub(crate) camera: Option<map_shot::ShotCamera>,
    /// `EDEN_SHOT_SIZE`, or the window's opening size.
    pub(crate) extent: [u32; 2],
    /// `EDEN_SKY`, validated here so a malformed value fails the shot instead
    /// of drawing a sky, and printed on the camera line. The draw reads the
    /// same variable (`map_shot::sky_enabled`), so the two cannot disagree.
    pub(crate) sky: bool,
    /// `EDEN_SKIP`, validated and printed for `sky`'s reasons; the load
    /// reads it through `map_shot::skip`.
    pub(crate) skip: map_shot::Skip,
    /// `EDEN_EXPLORER_START` is set: with no `EDEN_SPAWN`, the shot stands on
    /// the map's start point as a list click does (`map_view::explorer_spawn`).
    /// Unset, a shot frames the map as before.
    pub(crate) explorer_start: bool,
}

impl ShotRequest {
    /// The camera a shot looks through and its vertical field of view:
    /// `EDEN_CAMERA`'s pose, else the viewer's opening one over `bounds`.
    ///
    /// # Errors
    ///
    /// A pose no orbit takes, as a sentence.
    pub(crate) fn orbit(
        &self,
        bounds: ([f32; 3], [f32; 3]),
        spawn: Option<[f32; 3]>,
    ) -> Result<(eden_render::controls::Orbit, f32), String> {
        let orbit = match self.camera {
            Some(camera) => crate::map_controls::map_basis()
                .and_then(|basis| {
                    eden_render::controls::Orbit::new(
                        basis,
                        camera.focus,
                        camera.yaw,
                        camera.pitch,
                        camera.distance,
                    )
                })
                .map_err(|error| format!("{}: {error}", map_shot::CAMERA_ENV))?,
            None => crate::replay::opening_orbit(bounds, spawn)
                .map_err(|error| format!("no opening camera: {error}"))?,
        };
        let fov_y = self
            .camera
            .and_then(|camera| camera.fov_y)
            .unwrap_or(crate::map_controls::FOV_Y);
        Ok((orbit, fov_y))
    }

    /// Reads `EDEN_SPAWN`, `EDEN_CAMERA`, `EDEN_CAMERA_EYE`, `EDEN_SHOT_SIZE`,
    /// `EDEN_SKY` and whether `EDEN_EXPLORER_START` is set.
    ///
    /// # Errors
    ///
    /// The first variable that is set and does not parse, as a sentence.
    pub(crate) fn from_env() -> Result<Self, String> {
        let read =
            |name: &str| std::env::var_os(name).map(|raw| raw.to_string_lossy().into_owned());
        Ok(Self {
            spawn: read(map_shot::SPAWN_ENV)
                .map(|text| map_shot::parse_spawn(&text))
                .transpose()?,
            camera: map_shot::shot_camera(
                read(map_shot::CAMERA_ENV).as_deref(),
                read(map_shot::CAMERA_EYE_ENV).as_deref(),
            )?,
            extent: read(map_shot::SIZE_ENV)
                .map(|text| map_shot::parse_size(&text))
                .transpose()?
                .unwrap_or([MAP_WINDOW_WIDTH, MAP_WINDOW_HEIGHT]),
            sky: map_shot::sky_setting(eden_render::switches::var(map_shot::SKY_ENV).as_deref())?,
            skip: map_shot::skip_setting(read(map_shot::SKIP_ENV).as_deref())?,
            explorer_start: read(map_view::EXPLORER_START_ENV).is_some(),
        })
    }
}

/// The body of [`run_shot`](crate::run_shot), inside the runtime: the viewer's
/// own load, the viewer's own camera, [`upload_map`] and [`aim_map`] onto an
/// [`eden_render::offscreen_map::OffscreenMap`], one render, one PNG.
///
/// **An all-clear frame is a failure**, and the file is still written so it can
/// be looked at: a shot that reports success on an empty image is a command
/// that ran and measured nothing.
#[allow(clippy::too_many_lines, reason = "one headless shot, in order")]
pub(crate) fn shoot_map(
    file_id: u32,
    path: &std::path::Path,
    request: &ShotRequest,
) -> Result<(), String> {
    let (Some(loader), Some(surfaces), Some(foliage_chain)) = (
        map_loader(),
        surface_loader(),
        foliage_loader(crate::ui_flow::live::live_permit),
    ) else {
        return Err("no asset chain; see above".to_owned());
    };
    // A spawn stands the camera on the map's own ground there, exactly as a
    // replay leg's spawn does -- the easiest way to a ground-level view.
    let spawn = request.spawn.or_else(|| {
        request
            .explorer_start
            .then(|| map_view::explorer_spawn(file_id, &loader))
            .flatten()
    });
    crate::skill_feed::warm_exe_table();
    let content = load_map_content(file_id, &loader, &surfaces, &foliage_chain, spawn)
        .ok_or_else(|| format!("map {file_id} would not load; see above"))?;

    let extent = request.extent;
    let (orbit, fov_y) = request.orbit(content.bounds, content.spawn)?;
    // Printed in `EDEN_CAMERA`'s own syntax, so any shot can be re-taken or
    // nudged from its log line.
    let focus = orbit.focus();
    report(&format_args!(
        "map {file_id}: camera {}={},{},{},{},{},{} (eye {:?}), fov_y {fov_y}, sky {}, skip {}, {}x{}",
        map_shot::CAMERA_ENV,
        focus[0],
        focus[1],
        focus[2],
        orbit.yaw(),
        orbit.pitch(),
        orbit.distance(),
        orbit.eye(),
        if request.sky { "on" } else { "off" },
        request.skip.label(),
        extent[0],
        extent[1],
    ));
    let viewport =
        crate::map_controls::viewport_at(extent, fov_y).map_err(|error| error.to_string())?;

    let fail = |error: eden_render::RenderError| crate::map_frame::error_chain(&error);
    let began = std::time::Instant::now();
    let mut shot = eden_render::offscreen_map::OffscreenMap::headless(
        extent,
        map_scene_camera(),
        eden_render::light::rig_uniform(),
    )
    .map_err(fail)?;
    load_clock::report_since(&format!("map {file_id}: headless renderer built"), began);
    let mut clock = MapClock::new();
    // `EDEN_WEATHER=<condition>` starts it settled (a dev switch).
    // At `EDEN_WEATHER_FRAME`'s frame instead, when set.
    let weather_frame: Option<u16> = std::env::var(WEATHER_FRAME_ENV)
        .ok()
        .and_then(|s| s.trim().parse().ok());
    if let (None, Some(weather)) = (weather_frame, crate::map_weather::shot_weather()) {
        clock.weather = weather;
    }
    // `EDEN_DAY_NIGHT=<hour>:<map id>`.
    if let Some((day, lights)) = crate::day_clock::shot_day() {
        clock.day = day;
        clock.lights.set(lights);
    }
    crate::day_shadows::fit_shot(&mut shot, &clock.day).map_err(fail)?;
    // A shot draws as the standalone viewer it repros (no session,
    // no player): no occluder fade.
    clock.occluder_fade = false;
    // The key log's pre-warm, as the
    // window's load (`map_view::load::load_content`), so the shot times it.
    shot.scene().clear_pipeline_log();
    if let Some(log) = crate::pipeline_cache_file::read_key_log(file_id) {
        let keys = shot.prewarm_pipelines(&log);
        report(&format_args!(
            "map {file_id}: pre-warming {keys} pipeline keys"
        ));
    }
    let parts = upload_map(&content, &mut shot, &mut clock).map_err(fail)?;
    // As the window's load (`map_view::load`), so the shot times it too.
    load_clock::prepare_scene(file_id, &mut shot).map_err(fail)?;
    let saves = crate::pipeline_cache_file::shot_saves();
    if saves {
        crate::pipeline_cache_file::save_key_log(file_id, &shot.scene().pipeline_log());
    }
    // The props pose, and the water moves, at a fixed clock, `EDEN_ANIM_T`
    // (default 0): a shot is a function of its inputs.
    let held = crate::prop_clock::shot_time()?;
    crate::agent_view::hold(&mut clock, &content, held);
    // `EDEN_SHOT_OVERLAYS`, the rings and beacons around the focus.
    let view = crate::maps_hud::ribbon::shot_view(orbit.eye(), orbit.focus(), fov_y, extent[1]);
    super::overlay_shot::shot_feed(&content, &view, orbit.focus());
    let path_map = || loader.path_map(file_id).ok();
    super::overlay_shot::shot_quest_line(&content, path_map, &view);
    aim_map(&content, &orbit, &viewport, &mut clock, &mut shot);
    let finish = clock.day.finish(&clock.weather.applied());
    eden_render::WorldFrame::set_day_finish(&mut shot, finish);
    // At the day's hour, as the window clears.
    let [r, g, b, a] = crate::map_frame::clear_colour(content.sky.as_ref());
    let [r, g, b] = clock.day.haze([r, g, b]);
    let clear = [r, g, b, a];
    let began = std::time::Instant::now();
    let pixels = shot.render(clear).map_err(fail)?;
    load_clock::report_since(&format!("map {file_id}: first frame"), began);
    let built = shot.scene().pipeline_stats();
    report(&format_args!(
        "map {file_id}: pipelines by the first frame: {} at load, {} inside the record, \
         {:.0} ms building (the latest inside the record by {:?})",
        built.at_load, built.in_record, built.build_ms, built.last_in_record
    ));
    crate::pipeline_cache_file::save_shot(saves);
    let hold_frames = std::env::var_os(SHOT_HOLD_ENV).is_some_and(|v| v != "0");
    let mut frame = 0_u16;
    // Each frame's agent pose stage (`agents: pose`).
    let mut agent_poses = Vec::new();
    let mut pose_parts: [Vec<std::time::Duration>; 4] = Default::default();
    // The rest of aim per frame: the agents' advance, pick,
    // sync, and what is not the agents' (the props' clock, the camera).
    let mut aim_parts: [Vec<std::time::Duration>; 4] = Default::default();
    let last = shot_frame_times(
        file_id,
        (&mut shot, &mut clock),
        clear,
        &mut |shot, clock| {
            frame = frame.saturating_add(1);
            if weather_frame == Some(frame)
                && let Some(weather) = crate::map_weather::shot_weather()
            {
                clock.weather = weather;
            }
            if hold_frames {
                crate::agent_view::hold(clock, &content, held);
            }
            let orbit = turned(orbit, frame);
            let aimed = std::time::Instant::now();
            aim_map(&content, &orbit, &viewport, clock, shot);
            let aimed = aimed.elapsed();
            // The weather may have changed since the first frame.
            let finish = clock.day.finish(&clock.weather.applied());
            eden_render::WorldFrame::set_day_finish(shot, finish);
            let st = crate::agent_view::api::take_agent_stages(Some(&content));
            agent_poses.push(st.pose);
            let agents = st
                .advance
                .saturating_add(st.pick)
                .saturating_add(st.sync)
                .saturating_add(st.pose);
            for (list, t) in aim_parts.iter_mut().zip([
                st.advance,
                st.pick,
                st.sync,
                aimed.saturating_sub(agents),
            ]) {
                list.push(t);
            }
            for (list, t) in pose_parts.iter_mut().zip(st.pose_parts) {
                list.push(t);
            }
        },
    )
    .map_err(fail)?;
    if agent_poses.len() > 1 {
        let (p50, p99, max) = frame_spread(&mut agent_poses);
        let parts = ["world advance", "pose jobs", "apply", "of advance: links"]
            .iter()
            .zip(pose_parts.iter_mut())
            .map(|(name, t)| format!("{name} {:.2}", frame_spread(t).0))
            .collect::<Vec<_>>()
            .join(", ");
        report(&format_args!(
            "map {file_id}: agents: pose p50 {p50:.2} / p99 {p99:.2} / max {max:.2} ms (p50: {parts})"
        ));
        let rest = ["agents advance", "pick", "sync", "not the agents"]
            .iter()
            .zip(aim_parts.iter_mut())
            .map(|(name, t)| {
                let (p50, p99, _) = frame_spread(t);
                format!("{name} {p50:.2} / {p99:.2}")
            })
            .collect::<Vec<_>>()
            .join(", ");
        report(&format_args!(
            "map {file_id}: aim besides the pose, p50 / p99 ms: {rest}"
        ));
    }
    if let (Some(last), Some(at)) = (last, std::env::var_os(SHOT_LAST_ENV)) {
        let png = eden_render::png::rgba8_to_png(&map_shot::opaque(last), extent).map_err(fail)?;
        let at = std::path::PathBuf::from(at);
        std::fs::write(&at, png)
            .map_err(|error| format!("could not write {}: {error}", at.display()))?;
    }
    let drew = map_shot::drew_something(&pixels, clear);
    let png = eden_render::png::rgba8_to_png(&map_shot::opaque(pixels), extent).map_err(fail)?;
    std::fs::write(path, &png)
        .map_err(|error| format!("could not write {}: {error}", path.display()))?;
    report(&format_args!(
        "map {file_id}: {parts} prop parts; wrote {} ({} bytes)",
        path.display(),
        png.len()
    ));
    if drew {
        Ok(())
    } else {
        Err(format!(
            "map {file_id}: the frame is the clear colour everywhere -- nothing drew, \
             or everything is fogged to the clear. The image was written anyway: {}",
            path.display()
        ))
    }
}

/// `EDEN_SHOT_FRAMES=<n>`: after a shot's first frame, `n` more at the same
/// camera (but see [`SHOT_TURN_ENV`]) and clock, and one line of their times
/// (the GPU back).
const SHOT_FRAMES_ENV: &str = "EDEN_SHOT_FRAMES";

pub(crate) use crate::run_env::WEATHER_FRAME_ENV;

/// `EDEN_SHOT_LAST=<png>`: also write the last of those frames, the picture
/// drawn from the lists the renderer kept for a still camera.
const SHOT_LAST_ENV: &str = "EDEN_SHOT_LAST";

/// `EDEN_SHOT_HOLD=1`: each of [`SHOT_FRAMES_ENV`]'s frames is held at the
/// shot's clock (`EDEN_ANIM_T`) as the first is, instead of running on the wall
/// clock, so the last frame is a function of the inputs (for A/Bs; off by
/// default, so timing laps keep the running clock).
const SHOT_HOLD_ENV: &str = "EDEN_SHOT_HOLD";

/// `EDEN_SHOT_TURN=<radians>`: the camera turns round its focus by this much
/// in each of [`SHOT_FRAMES_ENV`]'s frames, so a timing includes the
/// work that a still camera saves (off by default).
const SHOT_TURN_ENV: &str = "EDEN_SHOT_TURN";

/// `orbit` after `frame` frames of [`SHOT_TURN_ENV`].
fn turned(orbit: eden_render::controls::Orbit, frame: u16) -> eden_render::controls::Orbit {
    let turn = std::env::var(SHOT_TURN_ENV).ok();
    let Some(turn) = turn.and_then(|turn| turn.trim().parse::<f32>().ok()) else {
        return orbit;
    };
    let yaw = orbit.yaw() + turn * f32::from(frame);
    let (focus, pitch, distance) = (orbit.focus(), orbit.pitch(), orbit.distance());
    eden_render::controls::Orbit::new(orbit.basis(), focus, yaw, pitch, distance).unwrap_or(orbit)
}

/// The median, p99 and worst of `times`, in ms (`times` non-empty).
fn frame_spread(times: &mut [std::time::Duration]) -> (f64, f64, f64) {
    times.sort();
    let at = |q: f64| {
        #[expect(
            clippy::cast_possible_truncation,
            clippy::cast_sign_loss,
            clippy::cast_precision_loss,
            reason = "an index into a short list of frames"
        )]
        let i = ((times.len().saturating_sub(1)) as f64 * q).round() as usize;
        times.get(i).map_or(0.0, |d| d.as_secs_f64() * 1000.0)
    };
    (at(0.5), at(0.99), at(1.0))
}

/// [`SHOT_FRAMES_ENV`]'s frames: per frame the host's aim (poses, particles,
/// agents), the scene's draw-list build, the mesh pass's CPU record, and the
/// whole `render` (record + submit + the GPU's frame + the readback, which the
/// window does not do). Nothing when the variable is unset. Returns the last
/// frame's pixels.
#[allow(clippy::too_many_lines, reason = "one timed shot run, step by step")]
fn shot_frame_times(
    file_id: u32,
    (shot, clock): (&mut eden_render::offscreen_map::OffscreenMap, &mut MapClock),
    clear: [f32; 4],
    aim: &mut dyn FnMut(&mut eden_render::offscreen_map::OffscreenMap, &mut MapClock),
) -> Result<Option<Vec<u8>>, eden_render::RenderError> {
    let frames: usize = std::env::var(SHOT_FRAMES_ENV)
        .ok()
        .and_then(|s| s.trim().parse().ok())
        .unwrap_or(0);
    if frames == 0 {
        return Ok(None);
    }
    let mut last = None;
    // Untracked runs kept / recorded over all the frames.
    let mut runs = (0_usize, 0_usize);
    let (mut aims, mut lists, mut records, mut renders) =
        (Vec::new(), Vec::new(), Vec::new(), Vec::new());
    // The render less its fence wait and readback (`RENDER_PHASE_NAMES` 5-6):
    // the shot waits each frame out, the window keeps two in flight.
    let mut hosts = Vec::new();
    let mut phases: Vec<Vec<std::time::Duration>> =
        vec![Vec::new(); eden_render::offscreen_map::RENDER_PHASES];
    // `EDEN_FRAME_TIMING`'s GPU stamps, by label in first-seen order.
    let mut gpu: Vec<(&'static str, Vec<std::time::Duration>)> = Vec::new();
    for _ in 0..frames {
        let started = std::time::Instant::now();
        {
            let _zone = eden_render::profile::zone("aim");
            aim(shot, clock);
        }
        aims.push(started.elapsed());
        let started = std::time::Instant::now();
        let pixels = shot.render(clear)?;
        renders.push(started.elapsed());
        // A headless frame's mark.
        eden_render::profile::frame();
        last = Some(pixels);
        lists.push(shot.scene().last_list_cpu());
        let recorded = shot.scene().last_record_stats();
        records.push(recorded.cpu);
        runs.0 = runs.0.saturating_add(recorded.runs_kept);
        runs.1 = runs.1.saturating_add(recorded.runs_recorded);
        for (list, time) in phases.iter_mut().zip(shot.last_phases()) {
            list.push(time);
        }
        let waited: std::time::Duration = shot.last_phases().into_iter().skip(5).sum();
        hosts.push(
            renders
                .last()
                .map_or_else(Default::default, |r| r.saturating_sub(waited)),
        );
        let mut total = std::time::Duration::ZERO;
        for &(label, time) in shot.last_gpu_phases() {
            total = total.saturating_add(time);
            gpu_push(&mut gpu, label, time);
        }
        if !shot.last_gpu_phases().is_empty() {
            gpu_push(&mut gpu, "total", total);
        }
    }
    let phase_line = eden_render::offscreen_map::RENDER_PHASE_NAMES
        .iter()
        .zip(phases.iter_mut())
        .map(|(name, times)| format!("{name} {:.2}", frame_spread(times).0))
        .collect::<Vec<_>>()
        .join(", ");
    if !gpu.is_empty() {
        let gpu_line = gpu
            .iter_mut()
            .map(|(name, times)| format!("{name} {:.2}", frame_spread(times).0))
            .collect::<Vec<_>>()
            .join(", ");
        report(&format_args!(
            "map {file_id}: gpu passes, p50 ms: {gpu_line}"
        ));
    }
    let (shadow, _) = shot.last_shadow();
    report(&format_args!(
        "map {file_id}: render phases, p50 ms: {phase_line}; shadow casters {} ({} cut-out, {} \
         posed), {} culled, {} commands, {} indirect sub-draws",
        shadow.casters,
        shadow.cutouts,
        shadow.posed,
        shadow.culled,
        shadow.commands,
        shadow.sub_draws
    ));
    report(&format_args!(
        "map {file_id}: launch-only switches: {}",
        triage::launch_only_line(|name| std::env::var(name).ok())
    ));
    let stats = shot.scene().last_record_stats();
    let line = |name: &str, times: &mut [std::time::Duration]| {
        let (p50, p99, max) = frame_spread(times);
        format!("{name} p50 {p50:.2} / p99 {p99:.2} / max {max:.2} ms")
    };
    report(&format_args!(
        "map {file_id}: {frames} frames: {}; {}; {}; {}; {}; last frame {} draws, {} culled, \
         {} commands, untracked runs {} kept / {} recorded (all frames {} / {})",
        line("aim", &mut aims),
        line("draw list", &mut lists),
        line("mesh record", &mut records),
        line("render+readback", &mut renders),
        line("host render (less the GPU wait and readback)", &mut hosts),
        stats.draws,
        stats.culled,
        stats.commands,
        stats.runs_kept,
        stats.runs_recorded,
        runs.0,
        runs.1
    ));
    // What the last frame's walks touched against what is
    // loaded.
    let (shown, parts) = shot.scene().visible_census();
    if let Some(c) = shot.scene().instanced_census() {
        report(&format_args!(
            "map {file_id}: last frame walks: {shown} of {parts} scene parts visible; instanced \
             parts {} walked ({} loaded placements), cells {} tested / {} kept, placements {} \
             tested / {} drawn by {} parts; {} per-draw records",
            c.parts,
            c.placements,
            c.cells,
            c.cells_kept,
            c.tested,
            c.kept,
            c.parts_drawn,
            stats.instances
        ));
    }
    Ok(last)
}

/// Adds one frame's `time` to `label`'s list in `lists`.
fn gpu_push(
    lists: &mut Vec<(&'static str, Vec<std::time::Duration>)>,
    label: &'static str,
    time: std::time::Duration,
) {
    match lists.iter_mut().find(|(name, _)| *name == label) {
        Some((_, times)) => times.push(time),
        None => lists.push((label, vec![time])),
    }
}
