//! The map view's half of the bug report (the archive is
//! `crate::bug_report`, the window `crate::world_ui`'s): the grab before the
//! window opens, the 3D-only frame, the mark's triage, the window's clicks.
//!
//! **The grab.** `/bug` (at the frame's centre) or Ctrl+Shift+F9 (at the
//! pointer) starts a triage capture of the frame on screen, interface
//! included, and of the same frame's 3D picture before its interface is
//! drawn (`WindowUi::request_scene_screenshot`): the interface never hides.
//! Once both are in, the report text, frames and camera are kept in memory
//! and the window opens. So neither picture holds the window.
//!
//! **With the interface hidden** (Ctrl+Shift+H) nobody would see the window:
//! each grab writes its archive at once (no note, no opt-ins) and opens
//! none. Once the interface shows again, one chat line names the last one.
//! A report window open before the interface was hidden is left as it is.
//!
//! **The mark** is made on the grabbed frame itself (the window's overlay),
//! so the triage is read again with the grabbed camera: a point through
//! its pixel, a rectangle at its centre and then over its ray grid
//! (`crate::bug_report::ray_grid`). The depth texel belongs to the frame on
//! screen, so a mark's triage goes without it.
//!
//! **The target's equipment** is a section of its own (`target_items`).
//!
//! Eden-original.

mod target_items;

use std::path::PathBuf;
use std::sync::Arc;

use eden_platform::Clipboard as _;
use eden_ui::game::bug_report::BugAction;

use super::MapView;
use crate::bug_report::{Captured, Mark};
use crate::report;

/// Where the bug report is.
#[derive(Debug, Default)]
enum Stage {
    /// Nothing open.
    #[default]
    Idle,
    /// The triage capture of the frame (with and without its interface) is in
    /// flight.
    Ui,
    /// The window is open.
    Open,
}

/// The bug report's state in the map view.
#[derive(Debug, Default)]
pub(crate) struct BugState {
    stage: Stage,
    /// What Save writes.
    captured: Option<Captured>,
    /// The grab's capture (its camera and frame size), for a mark's triage;
    /// gone with its map ([`Self::map_changed`]).
    grab: Option<crate::triage::Pending>,
    /// The report's line for the grabbed frame.
    image: String,
    /// The report's frame time lines, for a mark's triage too: by then the
    /// last seconds are the open window's.
    frames: Vec<String>,
    /// The target equipment of the grab in flight.
    asked: Option<target_items::TargetItems>,
    /// The report's target equipment section, for a mark's triage too.
    items: String,
    /// The saved archive.
    saved: Option<PathBuf>,
    /// The grabs made with the interface hidden, apart from the report above.
    hidden: HiddenGrabs,
}

/// The grabs made while the interface is hidden: archives with no window.
#[derive(Debug, Default)]
struct HiddenGrabs {
    /// The triage capture in flight is one of these.
    grabbing: bool,
    /// The last archive written, until the chat named it.
    last: Option<PathBuf>,
}

impl BugState {
    /// Whether the triage capture in flight is the bug report's.
    pub(crate) const fn grabbing(&self) -> bool {
        matches!(self.stage, Stage::Ui) || self.hidden.grabbing
    }

    /// Whether a grab may start: not over a report in progress, unless the
    /// interface is `hidden` (that grab has no window).
    const fn may_grab(&self, hidden: bool) -> bool {
        hidden || matches!(self.stage, Stage::Idle)
    }

    /// A grab's capture is in flight.
    fn grab_started(&mut self, hidden: bool) {
        self.hidden.grabbing = hidden;
        if !hidden {
            self.stage = Stage::Ui;
        }
    }

    /// The grab's capture was dropped before it finished (the map unloaded):
    /// the next press starts a new one. An open report stays.
    pub(super) fn grab_lost(&mut self) {
        self.hidden.grabbing = false;
        if matches!(self.stage, Stage::Ui) {
            self.stage = Stage::Idle;
        }
    }

    /// Another map is up: a mark's triage read now would name its props and
    /// agents beside the grabbed frame, so an open report keeps the text it
    /// was grabbed with.
    pub(super) fn map_changed(&mut self) {
        self.grab = None;
    }

    /// A mark on the grabbed frame, for the archive. The grab to read its
    /// triage with; none once its map is gone.
    fn mark(&mut self, mark: Mark) -> Option<crate::triage::Pending> {
        if let Some(c) = self.captured.as_mut() {
            c.mark = Some(mark);
        }
        self.grab.take()
    }

    /// A hidden grab is in: its archive in `dir`, with no note and no
    /// opt-ins.
    fn save_hidden(&mut self, dir: &std::path::Path, captured: &Captured) {
        self.hidden.grabbing = false;
        match crate::bug_report::save(dir, "", captured, &[]) {
            Ok(path) => {
                report(&format_args!("bug report: wrote {}", path.display()));
                self.hidden.last = Some(path);
            }
            Err(error) => report(&format_args!("bug report: not saved: {error}")),
        }
    }

    /// The chat line for the last hidden grab's archive, once. It names the
    /// file alone: the folder's path may hold the user's name.
    fn take_hidden_notice(&mut self) -> Option<String> {
        let path = self.hidden.last.take()?;
        let name = path.file_name()?.to_string_lossy();
        Some(format!(
            "Bug report saved as {name} in the captures folder."
        ))
    }

    /// Forgets the report; the hidden grabs stay.
    fn forget_report(&mut self) {
        *self = Self {
            asked: self.asked.take(),
            hidden: std::mem::take(&mut self.hidden),
            ..Self::default()
        };
    }
}

impl MapView {
    /// Starts the grab at `at` (the pixel and how it was chosen), else at the
    /// frame's centre; nothing while a capture is in flight, or while a
    /// report is open with the interface shown.
    pub(super) fn start_bug(&mut self, at: Option<(Option<[u32; 2]>, &'static str)>) {
        if !self.bug.may_grab(self.ui_hidden) || self.triage.is_some() {
            return;
        }
        let centre = [self.size.width >> 1, self.size.height >> 1];
        let (pixel, aimed) = at.unwrap_or((Some(centre), "the frame's centre (/bug)"));
        self.start_triage(pixel, aimed);
        if self.triage.is_some() {
            self.bug.grab_started(self.ui_hidden);
            self.ask_target_items();
            // The same frame's 3D picture (none when the user hid the
            // interface: the grab is that picture already).
            if let Some(renderer) = self.renderer.as_mut().filter(|_| !self.ui_hidden) {
                let _ = renderer.take_scene_screenshot();
                renderer.request_scene_screenshot();
            }
        }
    }

    /// The frame with its interface is in (`finish_triage`): kept with the
    /// same frame's 3D picture, its report text and camera; the window
    /// opens. A grab of the hidden interface is written at once instead.
    pub(super) fn bug_grabbed(
        &mut self,
        mut pending: crate::triage::Pending,
        (stamp, image, frames): (String, String, Vec<String>),
        mut text: String,
    ) {
        let items = self.take_target_items();
        text.push_str(&items);
        let ui = pending
            .screenshot
            .take()
            .unwrap_or_else(|| Err("no frame was presented".to_owned()));
        let shot = self
            .renderer
            .as_mut()
            .and_then(eden_render::WindowUi::take_scene_screenshot);
        let captured = Captured {
            stamp,
            text,
            ui,
            scene: scene_picture(pending.ui_hidden, shot),
            mark: None,
            login: false,
        };
        if self.bug.hidden.grabbing {
            self.bug
                .save_hidden(&crate::triage::capture_dir(), &captured);
            // Shown again while the capture was in flight.
            if !self.ui_hidden {
                self.bug_interface_shown();
            }
            return;
        }
        self.bug.captured = Some(captured);
        self.bug.grab = Some(pending);
        self.bug.image = image;
        self.bug.frames = frames;
        self.bug.items = items;
        self.bug_open_window();
    }

    /// The interface shows again: the chat names the last archive written
    /// while it was hidden (without a world its log line is all there is).
    pub(super) fn bug_interface_shown(&mut self) {
        if let Some(text) = self.bug.take_hidden_notice() {
            let _ = self.world_ui(|ui, _, _| ui.eden_notice(&text));
        }
    }

    /// After a frame: the window's clicks.
    pub(super) fn bug_frame(&mut self) {
        if matches!(self.bug.stage, Stage::Open) {
            self.bug_actions();
        }
    }

    /// Opens the window over what was grabbed.
    fn bug_open_window(&mut self) {
        let captured = self.bug.captured.take();
        let frame = captured
            .as_ref()
            .and_then(|c| c.ui.as_ref().ok())
            .map(|s| (s.rgba.as_slice(), s.extent));
        let opened = self
            .world_ui(|ui, tree, res| ui.bug_open(tree, res, frame))
            .is_some();
        self.bug.captured = captured;
        if opened {
            self.bug.stage = Stage::Open;
        } else {
            report(&format_args!(
                "bug report: no interface to open its window in"
            ));
            self.bug.forget_report();
        }
    }

    /// The window's clicks: Save writes the archive; Mark the spot and its
    /// end; Open folder, Copy path; Close forgets the report.
    fn bug_actions(&mut self) {
        let Some((open, actions)) =
            self.world_ui(|ui, _, _| (ui.bug_is_open(), ui.take_bug_actions()))
        else {
            self.bug.forget_report();
            return;
        };
        for action in actions {
            match action {
                BugAction::Save => self.bug_save(),
                BugAction::Mark => {
                    let frame = self
                        .bug
                        .captured
                        .as_ref()
                        .and_then(|c| c.ui.as_ref().ok())
                        .map(|s| Arc::<[u8]>::from(s.rgba.as_slice()));
                    if let Some(frame) = frame {
                        let _ = self.world_ui(|ui, tree, res| ui.bug_start_mark(tree, res, frame));
                    }
                }
                BugAction::MarkDone => {
                    let mark = self
                        .world_ui(crate::world_ui::WorldUi::bug_finish_mark)
                        .flatten();
                    if let Some(mark) = mark {
                        self.bug_mark(mark);
                    }
                }
                BugAction::OpenFolder => {
                    if let Some(path) = self.bug.saved.as_deref() {
                        crate::bug_report::open_folder(path);
                    }
                }
                BugAction::CopyPath => {
                    if let Some(path) = self.bug.saved.as_ref() {
                        self.clipboard.write(path.display().to_string());
                    }
                }
                BugAction::Closed => {
                    let _ = self.world_ui(crate::world_ui::WorldUi::bug_close);
                    self.bug.forget_report();
                    return;
                }
            }
        }
        // Gone some other way (the interface rebuilt).
        if !open {
            self.bug.forget_report();
        }
    }

    /// A new mark: the triage read again through it with the grabbed
    /// camera, and kept for the report.
    fn bug_mark(&mut self, mark: Mark) {
        let Some(mut grab) = self.bug.mark(mark) else {
            return;
        };
        let (pixel, grid) = match mark {
            Mark::Point(p) => (p, None),
            Mark::Rect(r) => (
                crate::bug_report::rect_centre(r),
                Some(crate::bug_report::ray_grid(r, crate::bug_report::GRID_SIDE)),
            ),
        };
        grab.pixel = Some(pixel);
        grab.depth = None;
        grab.aimed = "the mark on the grabbed frame (no depth texel: it is the frame on screen's)";
        let text = self.bug_triage_text(&grab, grid.as_deref());
        self.bug.grab = Some(grab);
        if let (Some(c), Some(text)) = (self.bug.captured.as_mut(), text) {
            c.text = text;
        }
    }

    /// The triage text for `grab`, and for a rectangle's `grid` its union of
    /// crossed parts and of the agents' and effects' lines.
    fn bug_triage_text(
        &mut self,
        grab: &crate::triage::Pending,
        grid: Option<&[[u32; 2]]>,
    ) -> Option<String> {
        let renderer = self.renderer.as_mut()?;
        let content = self.content.as_ref()?;
        let props = &self.clock.props;
        let scene = renderer.scene();
        let mesh = scene
            .as_ref()
            .map(|s| (s.last_record_stats(), s.pipeline_stats()));
        let verdicts = |template: usize, posed: Option<(usize, usize)>| {
            scene
                .as_ref()?
                .part_verdict(props.part_id(template, posed)?)
        };
        let ray = crate::triage::cursor_ray(grab);
        let mut effects = content.agents.triage_lines(ray);
        effects.extend(crate::triage::prop_triage_lines(props, ray));
        let frames = self.bug.frames.clone();
        let stamp = crate::triage::stamp(grab.unix_ms);
        let mut text = crate::triage::report_text(
            grab,
            (content, props.animation(), &verdicts),
            mesh,
            (effects, frames),
            (
                self.bug.image.clone(),
                format!("triage_{stamp}_repro.png"),
                0.0,
            ),
        );
        text.push_str(&self.bug.items);
        if let Some(grid) = grid {
            use std::fmt::Write as _;
            let _ = writeln!(
                text,
                "\n--- the rectangle: parts the {} rays cross, nearest first ---",
                grid.len()
            );
            for line in crate::triage::rect_lines(grab, (content, props.animation()), grid) {
                let _ = writeln!(text, "{line}");
            }
            let _ = writeln!(text, "\n--- the rectangle: characters and effects ---");
            let mut seen = std::collections::BTreeSet::new();
            for &pixel in grid {
                let ray = crate::triage::pixel_ray(grab, pixel);
                let mut lines = content.agents.triage_lines(ray);
                lines.extend(crate::triage::prop_triage_lines(props, ray));
                for line in lines {
                    if seen.insert(line.clone()) {
                        let _ = writeln!(text, "{line}");
                    }
                }
            }
        }
        Some(text)
    }

    /// Save: the archive in the captures folder, and the window told.
    fn bug_save(&mut self) {
        let (note, opt) = self
            .world_ui(|ui, tree, _| (ui.bug_note(tree), ui.bug_opt_ins(tree)))
            .unwrap_or_default();
        let Some(captured) = self.bug.captured.as_ref() else {
            return;
        };
        match crate::bug_report::save_ticked(&note, opt, captured) {
            Ok(path) => {
                let name = path
                    .file_name()
                    .map_or_default(|n| n.to_string_lossy().into_owned());
                let _ = self.world_ui(|ui, tree, _| ui.bug_saved(tree, &name));
                self.bug.saved = Some(path);
            }
            Err(error) => {
                let _ = self.world_ui(|ui, tree, _| ui.bug_failed(tree, &error));
            }
        }
    }
}

/// The archive's 3D-only picture: `shot`, the grabbed frame's copy before
/// its interface, or why there is none. With the interface hidden by the
/// user (Ctrl+Shift+H) the grab is that picture already.
fn scene_picture(
    ui_hidden: bool,
    shot: Option<eden_render::Screenshot>,
) -> Result<eden_render::Screenshot, String> {
    if ui_hidden {
        return Err(
            "the interface was hidden (Ctrl+Shift+H): screenshot.png is the 3D view alone"
                .to_owned(),
        );
    }
    shot.ok_or_else(|| "the 3D-only frame could not be read back".to_owned())
}

#[cfg(test)]
mod tests;
