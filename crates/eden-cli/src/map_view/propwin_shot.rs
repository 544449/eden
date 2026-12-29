//! `EDEN_PROPWIN_SHOT=<dir>` beside `EDEN_MAP` and `EDEN_PROPWIN_PROP`: the
//! viewer's Prop window, headless (the in-window check, done
//! with no window). A dev tool.
//!
//! ```text
//! EDEN_GAME_DAT=<archive> EDEN_MAP=<file id> EDEN_PROPWIN_PROP=<map prop index> \
//!     EDEN_PROPWIN_SHOT=<dir> [EDEN_SHOT_SIZE=WxH] eden-cli
//! ```
//!
//! The map is drawn as `EDEN_SHOT` draws it (no occluder fade, as the
//! standalone viewer), the prop is selected through the explorer's own
//! selection (`select::by_index`) and framed (its box centre at the window's
//! middle, the arm fitted; `EDEN_CAMERA` is not read). Then one picture per step,
//! each switch exercised once through the same calls the window makes:
//!
//! | step | switch |
//! |---|---|
//! | `base` | none |
//! | `idle_off` | `PropClock::set_offline_idle(false)` |
//! | `override` | `PropClock::set_prop_override(prop, Sequence0)` |
//! | `particles_off` | `PropClock::set_prop_effect(prop, Particles, false)` |
//! | `sounds_off` | `PropClock::set_prop_sound(prop, false)` |
//! | `lamps_off` | `PropLamps::set(prop, false)` |
//! | `physics_prop` | the overlay's cylinders, collision and pathing on |
//! | `physics_all` | and `all_props` |
//! | `cloth_off` | `PropClock::set_prop_effect(prop, Cloth, false)` |
//! | `timeline_step` | `select::apply_timeline(Step)`: paused, one step on |
//! | `timeline_once` | `apply_timeline`: seek to mid-clip, then once |
//!
//! Each picture is the map frame under one egui pass of the real window
//! (`SelectHost::show`, its sections open) with the selection's wireframe
//! and the physics overlay's lines, and a report line names the window's
//! numbers. The Maps panel and the Props window are not drawn.

use std::path::Path;
use std::process::ExitCode;

use eden_client::props::animation::SequenceOverride;
use eden_client::props::effects::EffectKind;
use eden_render::OffscreenUi;

use super::physics::{self, PhysicsOverlay};
use super::select::{PhysicsRows, STEP_TICKS, SelectHost, TimelineAsk};
use crate::epaint_adapter::UiFrame;
use crate::explorer::sweep::SweepFrom;

/// The output directory. See the module docs.
pub(crate) const SHOT_ENV: &str = "EDEN_PROPWIN_SHOT";
/// The map prop index to select.
const PROP_ENV: &str = "EDEN_PROPWIN_PROP";
/// `EDEN_PROPWIN_MAPS=<points>` adds a last picture,
/// `maps`: the Maps panel (`MapList::show`) opened at that width, the width
/// it then takes reported (its content's minimum when wider).
const MAPS_ENV: &str = "EDEN_PROPWIN_MAPS";
/// `EDEN_PROPWIN_MAPS_FROM=gwdat|container`: the Maps picture's list read as
/// the explorer reads it (`MapList::start_sweep`), waited for; unset, the
/// recorded map files alone.
const MAPS_FROM_ENV: &str = "EDEN_PROPWIN_MAPS_FROM";
/// The longest [`MAPS_FROM_ENV`]'s sweep is waited for.
const SWEEP_WAIT: std::time::Duration = std::time::Duration::from_mins(30);
/// [`PROP_ENV`]'s word for "the first prop with cloth".
const CLOTH_PROP: &str = "cloth";
/// [`PROP_ENV`]'s word for "the first prop playing a
/// clip" (`PropAnimation::timeline`).
const POSED_PROP: &str = "posed";

/// The framing's yaw and pitch when no `EDEN_CAMERA` is given.
const FRAME_YAW: f32 = 0.7;
const FRAME_PITCH: f32 = 0.6;
/// The framing's arm over the box's fitted one (room for the window).
const FRAME_ROOM: f32 = 2.0;
/// egui passes per picture: the window sizes itself on the first.
const PASSES: usize = 3;
/// One step of the shot: a switch, then a picture.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
#[allow(clippy::enum_variant_names, reason = "each step's own name")]
enum Step {
    Base,
    IdleOff,
    Override,
    ParticlesOff,
    SoundsOff,
    LampsOff,
    PhysicsProp,
    PhysicsAll,
    /// `PropClock::set_prop_effect(prop, Cloth, false)`.
    ClothOff,
    /// The window's step forward
    /// (`select::apply_timeline`, `Step`: paused, one step on).
    TimelineStep,
    /// Then seek to the middle of the clip and choose once.
    TimelineOnce,
    /// [`MAPS_ENV`]: the Maps panel, not the Prop window.
    Maps,
}

impl Step {
    const ALL: [Self; 11] = [
        Self::Base,
        Self::IdleOff,
        Self::Override,
        Self::ParticlesOff,
        Self::SoundsOff,
        Self::LampsOff,
        Self::PhysicsProp,
        Self::PhysicsAll,
        Self::ClothOff,
        Self::TimelineStep,
        Self::TimelineOnce,
    ];

    const fn name(self) -> &'static str {
        match self {
            Self::Base => "base",
            Self::IdleOff => "idle_off",
            Self::Override => "override",
            Self::ParticlesOff => "particles_off",
            Self::SoundsOff => "sounds_off",
            Self::LampsOff => "lamps_off",
            Self::PhysicsProp => "physics_prop",
            Self::PhysicsAll => "physics_all",
            Self::ClothOff => "cloth_off",
            Self::TimelineStep => "timeline_step",
            Self::TimelineOnce => "timeline_once",
            Self::Maps => "maps",
        }
    }
}

/// `EDEN_MAP` + [`SHOT_ENV`]: the pictures, then exit.
pub(crate) fn run(file_id: u32, dir: &Path) -> ExitCode {
    crate::report(&format_args!(
        "{}={file_id} {SHOT_ENV}={}: the Prop window, no window",
        crate::MAP_ENV,
        dir.display()
    ));
    crate::headless_picture::run(|| {
        crate::map_shot::shoot::ShotRequest::from_env()
            .and_then(|request| shoot(file_id, dir, &request))
    })
}

/// `asks` on the posed prop, as the window applies them,
/// and the clip after (or why nothing moved).
fn timeline_note(
    clock: &mut crate::map_load::clock::MapClock,
    at: Option<usize>,
    asks: &[TimelineAsk],
) -> String {
    let Some(at) = at else {
        return "static prop: no timeline".to_owned();
    };
    let animation = clock.props.animation_mut();
    let taken: Vec<bool> = asks
        .iter()
        .map(|&ask| super::select::apply_timeline(animation, at, ask))
        .collect();
    format!("{asks:?} taken {taken:?}: {:?}", animation.timeline(at))
}

#[allow(
    clippy::too_many_lines,
    reason = "one shot in order: the map, the selection, the steps"
)]
fn shoot(
    file_id: u32,
    dir: &Path,
    request: &crate::map_shot::shoot::ShotRequest,
) -> Result<(), String> {
    std::fs::create_dir_all(dir).map_err(|e| format!("{}: {e}", dir.display()))?;
    // `cloth` picks the first prop carrying cloth.
    let wanted = std::env::var(PROP_ENV).unwrap_or_default();
    let first_cloth = wanted.trim() == CLOTH_PROP;
    let first_posed = wanted.trim() == POSED_PROP;
    let prop: usize = if first_cloth || first_posed {
        0
    } else {
        wanted.trim().parse().map_err(|_| {
            format!("{PROP_ENV}=<map prop index> (or `{CLOTH_PROP}` / `{POSED_PROP}`) is required")
        })?
    };
    let (Some(loader), Some(surfaces), Some(foliage)) = (
        crate::map_load::loaders::map_loader(),
        crate::map_load::loaders::surface_loader(),
        crate::map_load::loaders::foliage_loader(crate::ui_flow::live::live_permit),
    ) else {
        return Err("no asset chain; see above".to_owned());
    };
    crate::skill_feed::warm_exe_table();
    let content = crate::map_load::content::load_map_content(
        file_id,
        &loader,
        &surfaces,
        &foliage,
        request.spawn,
    )
    .ok_or_else(|| format!("map {file_id} would not load; see above"))?;
    let extent = request.extent;
    let fail = |error: eden_render::RenderError| crate::map_frame::error_chain(&error);
    let mut shot = eden_render::offscreen_map::OffscreenMap::headless(
        extent,
        crate::map_controls::map_scene_camera(),
        eden_render::light::rig_uniform(),
    )
    .map_err(fail)?;
    let mut clock = crate::map_load::clock::MapClock::new();
    // As the standalone viewer: no occluder fade.
    clock.occluder_fade = false;
    crate::upload_map(&content, &mut shot, &mut clock).map_err(fail)?;
    crate::load_clock::prepare_scene(file_id, &mut shot).map_err(fail)?;
    let held = crate::prop_clock::shot_time()?;
    crate::agent_view::hold(&mut clock, &content, held);
    let prop = if first_cloth {
        (0..content.props.len())
            .find(|&p| {
                crate::triage::prop_effects(&clock.props, &content, p, [0.0; 3])
                    .effects
                    .iter()
                    .any(|e| e.kind == EffectKind::Cloth)
            })
            .ok_or_else(|| format!("map {file_id}: no prop carries cloth"))?
    } else if first_posed {
        let posed = clock.props.animation();
        (0..content.props.len())
            .find(|&p| {
                posed
                    .instance_of_prop(p)
                    .and_then(|at| posed.timeline(at))
                    .is_some_and(|t| t.end > t.start)
            })
            .ok_or_else(|| format!("map {file_id}: no prop plays a clip"))?
    } else {
        prop
    };
    crate::report(&format_args!("propwin: prop {prop}"));

    let selected = super::select::by_index(&content.props, clock.props.animation(), prop)
        .ok_or_else(|| format!("map {file_id}: no prop {prop}"))?;
    let fov_y = request
        .camera
        .and_then(|camera| camera.fov_y)
        .unwrap_or(crate::map_controls::FOV_Y);
    // Always framed on the prop: `EDEN_CAMERA` is not read.
    let basis = crate::map_controls::map_basis().map_err(|e| e.to_string())?;
    let (centre, radius) = super::select::sphere((selected.min, selected.max));
    let arm = crate::map_controls::fit_distance(radius, fov_y) * FRAME_ROOM;
    let orbit = eden_render::controls::Orbit::new(basis, centre, FRAME_YAW, FRAME_PITCH, arm)
        .map_err(|e| e.to_string())?;
    let viewport = crate::map_controls::viewport_at(extent, fov_y).map_err(|e| e.to_string())?;
    let [near, far] = eden_render::camera::CLIENT_NEAR_FAR;
    let view_proj = orbit
        .camera(&viewport, near, far)
        .map_err(|e| e.to_string())?
        .to_col_major_array();
    let map_physics = loader.map_physics(file_id);
    if let Err(why) = &map_physics {
        crate::report(&format_args!("map {file_id}: no physics: {why}"));
    }
    let map_physics = map_physics.ok();

    let posed_at = selected.posed;
    let mut select = SelectHost::default();
    select.set(Some(selected));
    let mut overlay = PhysicsOverlay::default();
    let ctx = egui::Context::default();
    // No fade-in: a window's first passes are otherwise half transparent.
    ctx.all_styles_mut(|style| style.animation_time = 0.0);
    let mut ui = OffscreenUi::headless(extent).map_err(|e| e.to_string())?;
    let size = crate::headless_picture::egui_size(extent);
    let clear = crate::map_frame::clear_colour(content.sky.as_ref());
    let maps_width = std::env::var(MAPS_ENV)
        .ok()
        .and_then(|v| v.trim().parse::<f32>().ok());
    let mut maps = maps_width.map(|w| {
        let mut list = super::list::MapList::new();
        list.shot_width = Some(w);
        // The list as the explorer builds it: from the archive, or the
        // container (`EDEN_PROPWIN_MAPS_FROM=container`, a profile with none).
        match std::env::var(MAPS_FROM_ENV).as_deref() {
            Ok("container") => list.start_sweep_from(SweepFrom::Container(None)),
            Ok("gwdat") => list.start_sweep(),
            _ => {}
        }
        list.finish_sweep(SWEEP_WAIT);
        list
    });
    let steps = Step::ALL.into_iter().chain(maps_width.map(|_| Step::Maps));
    for (n, step) in steps.enumerate() {
        // The switch, through the call the window makes.
        let note = match step {
            Step::Base => String::new(),
            Step::IdleOff => format!("{} props changed", clock.props.set_offline_idle(false)),
            Step::Override => format!(
                "taken {}",
                clock
                    .props
                    .set_prop_override(prop, SequenceOverride::Sequence0)
            ),
            Step::ParticlesOff => format!(
                "{} instances",
                clock
                    .props
                    .set_prop_effect(prop, EffectKind::Particles, false)
            ),
            Step::SoundsOff => format!("{} instances", clock.props.set_prop_sound(prop, false)),
            Step::LampsOff => format!(
                "{} parts",
                clock
                    .prop_lamps
                    .set(shot.scene(), (&content, &clock.props), prop, false)
            ),
            Step::PhysicsProp => {
                overlay = PhysicsOverlay {
                    cylinders: true,
                    collision: true,
                    pathing: true,
                    all_props: false,
                };
                String::new()
            }
            Step::PhysicsAll => {
                overlay.all_props = true;
                String::new()
            }
            Step::ClothOff => format!(
                "{} instances",
                clock.props.set_prop_effect(prop, EffectKind::Cloth, false)
            ),
            Step::TimelineStep => {
                timeline_note(&mut clock, posed_at, &[TimelineAsk::Step(STEP_TICKS)])
            }
            Step::TimelineOnce => {
                let mid = posed_at
                    .and_then(|at| clock.props.animation().timeline(at))
                    .map_or(0, |t| super::select::scrub_tick(&t, 0.5));
                timeline_note(
                    &mut clock,
                    posed_at,
                    &[TimelineAsk::Seek(mid), TimelineAsk::Once(true)],
                )
            }
            Step::Maps => format!("Maps panel opened at {maps_width:?} points"),
        };
        crate::agent_view::hold(&mut clock, &content, held);
        crate::aim_map(&content, &orbit, &viewport, &mut clock, &mut shot);
        let map = crate::map_shot::opaque(shot.render(clear).map_err(fail)?);

        // The window's state, as `select_frame` fills it.
        let posed = clock.props.animation();
        select.follow_pose(posed);
        select.state = select
            .selected
            .as_ref()
            .and_then(|s| s.posed)
            .and_then(|i| posed.instance_state(i));
        select.timeline = posed_at.and_then(|i| posed.timeline(i));
        select.effects = Some(crate::triage::prop_effects(
            &clock.props,
            &content,
            prop,
            orbit.eye(),
        ));
        select.lamps_on = clock.prop_lamps.lamps_on(prop);
        let prop_physics = map_physics
            .as_ref()
            .and_then(|p| p.prop_physics(prop, true));

        // The overlay's lines (`segments_of`, as `physics_wireframe`).
        let gathered = std::time::Instant::now();
        let mut lines = Vec::new();
        if overlay.any() {
            if let Some(p) = prop_physics.as_ref() {
                physics::segments_of(p, overlay, &mut lines, physics::MAX_SEGMENTS);
            }
            if overlay.all_props
                && let Some(map) = map_physics.as_ref()
            {
                let near = physics::nearest_props(
                    map,
                    orbit.focus(),
                    physics::ALL_RADIUS,
                    physics::MAX_PROPS,
                );
                let mut read = 0_usize;
                for &i in &near {
                    if i != prop
                        && let Some(p) = map.prop_physics(i, false)
                    {
                        read = read.saturating_add(1);
                        physics::segments_of(&p, overlay, &mut lines, physics::MAX_SEGMENTS);
                    }
                }
                crate::report(&format_args!(
                    "propwin all props: {} of {} props within {} of the focus {:?}; {read} read",
                    near.len(),
                    map.len(),
                    physics::ALL_RADIUS,
                    orbit.focus()
                ));
            }
        }
        let cost = (lines.len(), gathered.elapsed());

        // The window, `PASSES` times so it has its size.
        let (output, textures) = crate::headless_picture::egui_passes(&ctx, size, PASSES, |ui| {
            if step == Step::Maps {
                if let Some(list) = maps.as_mut() {
                    list.show(ui, Some(file_id));
                }
                return;
            }
            let rows = PhysicsRows {
                overlay,
                selected: prop_physics.as_ref(),
                status: map_physics.is_none().then(|| "no physics".to_owned()),
                cost,
            };
            _ = select.show(ui.ctx(), rows);
        });
        let Some(mut output) = output else {
            continue;
        };

        // The wireframe and the overlay's lines, under the window.
        let mut shapes = select.wireframe(&view_proj, size);
        shapes.extend(overlay_shapes(&lines, &view_proj, size));
        output.shapes.splice(0..0, shapes);

        let primitives = ctx.tessellate(std::mem::take(&mut output.shapes), 1.0);
        let frame = UiFrame::from_primitives(&primitives, 1.0);
        let meshes = frame.meshes();
        let segments = frame.segments(&meshes);
        let under = Some((map.as_slice(), extent));
        let pixels = crate::headless_picture::render(&mut ui, clear, under, segments, &textures)
            .map_err(|e| e.to_string())?;
        let path = dir.join(format!("{file_id}-{prop}-{n}-{}.png", step.name()));
        crate::headless_picture::write_png(&path, pixels, extent)?;
        if step == Step::Maps {
            let drawn = maps.as_ref().and_then(|l| l.panel).map(|r| r.width());
            crate::report(&format_args!(
                "propwin maps: {note}; drawn {drawn:?} points wide -> {}",
                path.display()
            ));
            continue;
        }

        // What the window shows, in words.
        let state = select.state.as_ref().map_or_else(
            || "static".to_owned(),
            |s| {
                format!(
                    "seq {:?} id {:?} tick {:?} override {:?} idle {}",
                    s.sequence_index, s.sequence_id, s.tick, s.overridden, s.idle
                )
            },
        );
        let effects = select.effects.as_ref().map_or_else(String::new, |e| {
            format!(
                "{} effects ({} drawing, {} sound rows: {:?}, cloth: {:?}), {} lamps, lamps on {}",
                e.effects.len(),
                e.effects.iter().filter(|x| x.active).count(),
                e.effects
                    .iter()
                    .filter(|x| x.kind == EffectKind::Sounds)
                    .count(),
                e.effects
                    .iter()
                    .filter(|x| x.kind == EffectKind::Sounds)
                    .map(|x| x.why_not.unwrap_or("playing"))
                    .collect::<Vec<_>>(),
                e.effects
                    .iter()
                    .filter(|x| x.kind == EffectKind::Cloth)
                    .map(|x| (x.live, x.why_not.unwrap_or("simulated")))
                    .collect::<Vec<_>>(),
                e.lights.len(),
                select.lamps_on
            )
        });
        let phys = prop_physics.as_ref().map_or_else(
            || "no physics".to_owned(),
            |p| {
                format!(
                    "{} cylinders, {} collision triangles, {} walls, {} plane / {} ground trapezoids, {} obstacles",
                    p.cylinders.len(),
                    p.collision_triangles,
                    p.collision_walls.len(),
                    p.prop_planes.len(),
                    p.ground.len(),
                    p.obstacles.len()
                )
            },
        );
        crate::report(&format_args!(
            "propwin {}: {note}{}parts {}; {state}; {effects}; {phys}; {} overlay lines -> {}",
            step.name(),
            if note.is_empty() { "" } else { "; " },
            select.selected.as_ref().map_or(0, |s| s.parts.len()),
            lines.len(),
            path.display()
        ));
    }
    Ok(())
}

/// One frame's overlay lines as window shapes: each gathered segment once,
/// projected through `view_proj` to `size` (a segment behind the eye is left
/// out).
fn overlay_shapes(
    lines: &[physics::Segment],
    view_proj: &[f32; 16],
    size: egui::Vec2,
) -> Vec<egui::epaint::ClippedShape> {
    let clip_rect = egui::Rect::from_min_size(egui::Pos2::ZERO, size);
    lines
        .iter()
        .filter_map(|&(a, b, colour)| {
            let line = [
                physics::project(view_proj, a, size)?,
                physics::project(view_proj, b, size)?,
            ];
            Some(egui::epaint::ClippedShape::new(
                clip_rect,
                egui::Shape::line_segment(line, egui::Stroke::new(1.0, colour)),
            ))
        })
        .collect()
}

#[cfg(test)]
mod overlay_tests {
    use super::overlay_shapes;

    /// One gathered segment gives one line in the frame, not the selected
    /// prop's segments a second time. **Fails if** a frame adds lines of its
    /// own beside the gathered ones.
    #[test]
    fn one_segment_in_one_line_out() {
        let identity = [
            1.0, 0.0, 0.0, 0.0, 0.0, 1.0, 0.0, 0.0, 0.0, 0.0, 1.0, 0.0, 0.0, 0.0, 0.0, 1.0,
        ];
        let segment = ([0.0, 0.0, 0.0], [0.5, 0.5, 0.0], egui::Color32::WHITE);
        let shapes = overlay_shapes(&[segment], &identity, egui::vec2(100.0, 100.0));
        assert_eq!(shapes.len(), 1);
    }
}
