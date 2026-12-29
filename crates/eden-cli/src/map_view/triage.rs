//! The map view's triage capture (`map_view`): where it is
//! aimed, the frame and depth it waits for, and the write.

use super::MapView;
use crate::report;

impl MapView {
    /// Tracks the cursor over the map; `/bug` (`bug`) opens the bug report
    /// grabbed at the frame's centre, Ctrl+Shift+F9
    /// ([`crate::triage::is_hotkey`]) at the pointer. Without the world's
    /// interface (no window to open) the hotkey writes today's triage files.
    pub(super) fn triage_input(
        &mut self,
        ctx: &egui::Context,
        map: Option<&egui::Response>,
        bug: bool,
    ) {
        if bug {
            self.start_bug(None);
        }
        let over_map = map
            .and_then(|response| crate::triage::map_pointer(ctx, response))
            .and_then(|pos| {
                crate::map_controls::pointer_pixel(
                    pos,
                    ctx.pixels_per_point(),
                    [self.size.width, self.size.height],
                )
            });
        let fired = self.aim.frame(crate::triage::AimInput {
            over_map,
            map_clicked: crate::agent_view::input::on_click(
                self.aim.armed(),
                self.content.as_ref().map(|c| &c.agents),
                map,
                over_map,
            ),
            // `/bug` no longer arms a click: it opens the window.
            bug: false,
            hotkey: std::mem::take(&mut self.hotkeys.triage)
                || ctx.input(|input| {
                    input.events.iter().any(|event| {
                        matches!(*event, egui::Event::Key {
                            key,
                            pressed: true,
                            repeat: false,
                            modifiers,
                            ..
                        } if crate::triage::is_hotkey(Some(key), modifiers))
                    })
                }),
            escape: std::mem::take(&mut self.hotkeys.escape)
                || ctx.input(|input| input.key_pressed(egui::Key::Escape)),
        });
        if let Some((pixel, aimed)) = fired {
            if self.overlay.is_some() {
                self.start_bug(Some((pixel, aimed)));
            } else {
                self.start_triage(pixel, aimed);
            }
        }
    }

    /// Starts a triage capture: asks for this frame's depth under the cursor
    /// and its readback. Written by [`MapView::finish_triage`].
    pub(super) fn start_triage(&mut self, pixel: Option<[u32; 2]>, aimed: &'static str) {
        if self.triage.is_some() {
            return;
        }
        let (Some(orbit), Some(renderer), true) =
            (self.orbit, self.renderer.as_mut(), self.content.is_some())
        else {
            self.triage_status = Some("no map on screen to capture".to_owned());
            return;
        };
        let unix_ms = std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .map_or(0, |since| {
                u64::try_from(since.as_millis()).unwrap_or(u64::MAX)
            });
        if let Some(pixel) = pixel {
            renderer.request_depth_pick(pixel);
        }
        renderer.request_screenshot();
        self.triage = Some(crate::triage::Pending {
            unix_ms,
            pixel,
            aimed,
            orbit,
            // The drawn field of view: the ray and the depth point unproject
            // at it.
            fov_y: self.fov_y,
            extent: renderer.extent(),
            pixels_per_point: self.ctx.pixels_per_point(),
            depth: None,
            screenshot: None,
            frames: 0,
            ui_hidden: self.ui_hidden,
            // The map clock's time, for the repro's `EDEN_ANIM_T`.
            anim_t: Some(self.clock.world_seconds()),
            lights: None,
        });
    }

    /// After a frame: collects the readback, and writes the capture once
    /// everything has arrived.
    pub(super) fn finish_triage(&mut self, presented: bool) {
        let items_ready = self.target_items_ready();
        let (Some(pending), Some(renderer)) = (self.triage.as_mut(), self.renderer.as_mut()) else {
            return;
        };
        pending.frames = pending.frames.saturating_add(1);
        if presented && pending.screenshot.is_none() {
            if let Some(content) = self.content.as_ref() {
                pending.lights = Some(crate::light_report::FrameLights::now(&self.clock, content));
            }
            pending.screenshot = Some(renderer.take_screenshot().ok_or_else(|| {
                if renderer.can_screenshot() {
                    "the presented frame could not be read back".to_owned()
                } else {
                    "this surface does not allow reading a presented frame (no TRANSFER_SRC)"
                        .to_owned()
                }
            }));
        }
        if !(pending.ready() && items_ready) {
            return;
        }
        let mesh = renderer
            .scene()
            .map(|scene| (scene.last_record_stats(), scene.pipeline_stats()));
        let render = crate::triage::render_line(renderer.anti_alias());
        let Some(mut pending) = self.triage.take() else {
            return;
        };
        let Some(content) = self.content.as_ref() else {
            self.bug.grab_lost();
            let _ = self.take_target_items();
            self.triage_status = Some("the map was unloaded before the capture finished".into());
            return;
        };
        let ray = crate::triage::cursor_ray(&pending);
        let mut effects = content.agents.triage_lines(ray);
        effects.extend(crate::triage::prop_triage_lines(&self.clock.props, ray));
        let mut frames = self.frame_stats.report_lines();
        frames.push(crate::perf_tap::report_line());
        frames.push(render);
        // The last record's verdict per prop part.
        let props = &self.clock.props;
        let scene = renderer.scene();
        let verdicts = |template: usize, posed: Option<(usize, usize)>| {
            scene
                .as_ref()?
                .part_verdict(props.part_id(template, posed)?)
        };
        // The bug report's grab: the text and the frame stay in memory for
        // its archive, written on Save (`bug`).
        if self.bug.grabbing() {
            let stamp = crate::triage::stamp(pending.unix_ms);
            let image =
                crate::bug_report::image_line(pending.screenshot.as_ref(), pending.ui_hidden);
            let text = crate::triage::report_text(
                &pending,
                (content, props.animation(), &verdicts),
                mesh,
                (effects, frames.clone()),
                (image.clone(), format!("triage_{stamp}_repro.png"), 0.0),
            );
            self.bug_grabbed(pending, (stamp, image, frames), text);
            return;
        }
        let written = crate::triage::write(
            &mut pending,
            (content, props.animation(), &verdicts),
            mesh,
            (effects, frames),
        );
        self.triage_status = Some(match written {
            Ok(path) => {
                report(&format_args!("triage capture: wrote {}", path.display()));
                format!("wrote {}", path.display())
            }
            Err(error) => {
                report(&format_args!("triage capture failed: {error}"));
                format!("capture failed: {error}")
            }
        });
    }
}
