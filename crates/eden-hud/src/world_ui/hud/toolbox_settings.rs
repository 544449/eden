//! GWToolbox's "Toolbox Settings" block (`ToolboxSettings.cpp`) over Eden's
//! toolbox windows, each frame: the Outpost / Explorable boxes of the close
//! button, the cog and the screenshot button (a loading instance takes the
//! outpost's, as GWToolbox's `is_in_explorable`), "Clamp growing windows to
//! screen bounds", "Hide toolbox on loading screens" (the windows and the
//! widgets: off, they sit over the loading screen) and "Save Location Data"
//! (`eden_client::qol::location_log`, the professions decoded in the
//! client's language).
//!
//! The screenshot is a PNG in the captures folder (`crate::map_view`'s
//! automatic screenshots), named `eden_<window>_<unix ms>.png`; the location
//! logs go to the profile's `location logs` folder.
//!
//! Source: GWToolbox++ `ToolboxSettings.cpp`.

use std::io::Write as _;
use std::time::Instant;

use eden_client::eden_text::resolve;
use eden_client::options::{EdenPref, PrefId};
use eden_client::qol::location_log::{self, LocationLog, Sample, Write};
use eden_client::ui_strings::{Language, StringKey};
use eden_ui::game::strings::{StringState, plain_text};
use eden_ui::game::toolbox::{self, Clamped, Shared, TitleTool, TitleTools, ToolClick};
use eden_ui::game::{Resources, Tree};

use super::super::{TagView, WorldUi};

/// Frames the title tools stay hidden for a window screenshot: the frame
/// before the request, the requested frame, one spare (GWToolbox hides
/// them on the captured frame).
const SHOT_HIDE_FRAMES: u8 = 3;

/// The widgets without "Snap to Frame" rows, by frame name: the Clock and
/// the Bonds widget.
const WIDGETS_UNSNAPPED: [&str; 2] = [eden_ui::game::clock_widget::FRAME_NAME, "QolBonds"];

/// A toolbox window's screenshot, for the shell's read-back.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct WindowShot {
    /// The window's drawn rect, device px: x, y, width, height.
    pub rect: [u32; 4],
    /// The file name's window part (lower case, `_` for the rest).
    pub slug: String,
}

/// The block's state between frames.
#[derive(Debug, Default)]
pub struct ToolboxSettingsHost {
    /// The windows the clamp holds.
    clamped: Clamped,
    /// Frames left with the title tools hidden.
    hide_tools: u8,
    /// A screenshot clicked; `true` once its tools are gone.
    shot: Option<(WindowShot, bool)>,
    /// "Save Location Data".
    log: LocationLog,
    /// Its open file.
    log_file: Option<std::fs::File>,
    /// The log's clock.
    started: Option<Instant>,
}

impl WorldUi {
    /// The block, each frame, after the per-window layout rows' sources
    /// (`toolbox::apply_shared` takes them as well).
    pub(in crate::world_ui) fn toolbox_settings_frame(
        &mut self,
        tree: &mut Tree,
        language: Language,
    ) {
        use EdenPref as P;
        let on = |p| self.options.pref(PrefId::Eden(p)) != 0;
        let explorable = self.qol_outpost() == Some(false);
        let zone = |outpost, explorable_box| on(if explorable { explorable_box } else { outpost });
        let close = zone(P::ToolboxCloseOutpost, P::ToolboxCloseExplorable);
        let cog = zone(P::ToolboxCogOutpost, P::ToolboxCogExplorable);
        let camera = zone(P::ToolboxShotOutpost, P::ToolboxShotExplorable);
        let clamp = on(P::ToolboxClampWindows);
        let over_loading = self.loading.is_up() && !on(P::ToolboxHideOnLoading);
        let host = &mut self.hud.qol.toolbox;
        let hidden = host.hide_tools > 0;
        host.hide_tools = host.hide_tools.saturating_sub(1);
        if let Some((_, ready)) = host.shot.as_mut() {
            *ready = hidden;
        }
        let shared = Shared {
            close,
            tools: if hidden {
                TitleTools::default()
            } else {
                TitleTools { cog, camera }
            },
            layer: if over_loading {
                eden_feeds::loading::LAYER.saturating_add(1)
            } else {
                0
            },
        };
        let clicks = toolbox::apply_shared(tree, |p| self.options.pref(p), shared);
        // The widgets go with the windows (GWToolbox's `CanRenderToolbox`
        // gates every element's draw).
        let root = tree.root();
        let widgets = super::qol_layout::SNAP_NAMES
            .iter()
            .chain(&WIDGETS_UNSNAPPED);
        for &name in widgets {
            if let Some(widget) = tree.find_child_by_name(root, name) {
                tree.set_layer(widget, shared.layer);
            }
        }
        toolbox::clamp_to_screen(tree, &mut self.hud.qol.toolbox.clamped, clamp);
        for click in clicks {
            match click.tool {
                TitleTool::Cog => {
                    self.options
                        .show_toolbox_window(tree, self.forms.as_ref(), click.slot);
                }
                TitleTool::Camera => {
                    if let Some(shot) = window_shot(tree, click, language) {
                        let host = &mut self.hud.qol.toolbox;
                        host.shot = Some((shot, false));
                        host.hide_tools = SHOT_HIDE_FRAMES;
                    }
                }
            }
        }
    }

    /// A toolbox window's screenshot due now, once (its title tools gone).
    pub fn take_window_shot(&mut self) -> Option<WindowShot> {
        let host = &mut self.hud.qol.toolbox;
        if host.shot.as_ref().is_some_and(|(_, ready)| *ready) {
            host.shot.take().map(|(shot, _)| shot)
        } else {
            None
        }
    }

    /// "Save Location Data": a sample a second while on, the professions'
    /// abbreviations decoded in the client's language.
    pub(in crate::world_ui) fn toolbox_location_log_frame(
        &mut self,
        res: &mut Resources,
        view: Option<&TagView>,
    ) {
        let on = self.options.pref(PrefId::Eden(EdenPref::SaveLocationData)) != 0;
        let me = self
            .party_host
            .controlled()
            .or_else(|| view.and_then(|v| v.own));
        let position = me.and_then(|me| {
            view.and_then(|v| v.agents.iter().find(|a| a.id == me))
                .map(|a| [a.position[0], a.position[1]])
        });
        let (utc, offset) = super::qol::clock_source(self.hud.qol.clock_at);
        let sample = Sample {
            explorable: self.qol_outpost() == Some(false),
            map: self.hud.timers.mission().unwrap_or(0),
            professions: me.and_then(|me| self.party_host.professions_of(me)),
            instance_ms: self.hud.timers.instance_ms().unwrap_or(0),
            position,
            local_filetime: eden_client::qol::clock::local_filetime(utc, offset),
        };
        // Asked every frame while on, so they have landed by the first file.
        let names: Vec<(u8, String)> = match sample.professions.filter(|_| on) {
            Some((p, s)) => vec![(p, acronym(res, p)), (s, acronym(res, s))],
            None => Vec::new(),
        };
        let acronym = |p: u8| {
            names
                .iter()
                .find(|(q, _)| *q == p)
                .map_or_else(String::new, |(_, t)| t.clone())
        };
        let host = &mut self.hud.qol.toolbox;
        let started = *host.started.get_or_insert_with(Instant::now);
        let now_ms = u64::try_from(started.elapsed().as_millis()).unwrap_or(u64::MAX);
        for write in host.log.step(on, now_ms, &sample, &acronym) {
            match write {
                Write::Close => host.log_file = None,
                Write::Open(name) => host.log_file = open_log(&name),
                Write::Line(line) => {
                    if let Some(file) = host.log_file.as_mut()
                        && let Err(error) = file.write_all(line.as_bytes())
                    {
                        tracing::warn!(%error, "location log: line not written");
                        host.log_file = None;
                    }
                }
            }
        }
    }
}

/// `ToolboxUtils::GetProfessionAcronym`: the profession's abbreviation
/// string (string 1 past the table) as decoded so far; empty until it lands.
fn acronym(res: &mut Resources, profession: u8) -> String {
    let id = eden_ui::game::party::PROFESSION_ABBREVIATIONS
        .get(usize::from(profession))
        .copied()
        .unwrap_or(1);
    match res.strings().get(StringKey::Id(id)) {
        StringState::Ready(text) => plain_text(&text),
        StringState::Pending | StringState::Failed(_) => String::new(),
    }
}

/// `name` created in the location logs' folder; `None` in a test build or
/// when it cannot be.
fn open_log(name: &str) -> Option<std::fs::File> {
    if cfg!(any(test, feature = "test-support")) {
        return None;
    }
    let dir = eden_base::profile::data_file(location_log::DIR)?;
    let opened = std::fs::create_dir_all(&dir).and_then(|()| std::fs::File::create(dir.join(name)));
    match opened {
        Ok(file) => Some(file),
        Err(error) => {
            tracing::warn!(%error, "location log: no file");
            None
        }
    }
}

/// `click`'s window as a screenshot: its drawn extent (the chrome
/// included) in device px, named by its title.
fn window_shot(tree: &mut Tree, click: ToolClick, language: Language) -> Option<WindowShot> {
    let rect = tree.rect(click.window)?;
    let drawn = tree
        .window_chrome_mut(click.window)
        .map_or(rect, |w| w.skin_extent(rect));
    let k = tree.scale().px_per_unit;
    #[allow(
        clippy::cast_possible_truncation,
        clippy::cast_sign_loss,
        reason = "a place on the screen, px"
    )]
    let px = |v: f32| (v * k).round().max(0.0) as u32;
    let title = toolbox::WINDOWS
        .get(usize::from(click.slot))
        .map_or_else(String::new, |s| resolve(s.title, None, language));
    Some(WindowShot {
        rect: [px(drawn.x), px(drawn.y), px(drawn.w), px(drawn.h)],
        slug: slug(&title),
    })
}

/// GWToolbox's `BuildScreenshotPath` slug: letters and digits in lower
/// case, each other run one `_`, none at the end; `window` when empty.
fn slug(name: &str) -> String {
    let mut out = String::new();
    for c in name.chars() {
        if c.is_ascii_alphanumeric() {
            out.push(c.to_ascii_lowercase());
        } else if !out.ends_with('_') {
            out.push('_');
        }
    }
    while out.ends_with('_') {
        out.pop();
    }
    if out.is_empty() {
        "window".to_owned()
    } else {
        out
    }
}

#[cfg(test)]
mod tests {
    /// Catches the file name's slug drifting from GWToolbox's.
    #[test]
    fn toolbox_window_shot_slug_as_gwtoolbox() {
        assert_eq!(super::slug("Hero Builds"), "hero_builds");
        assert_eq!(super::slug("  Trade -- Window! "), "_trade_window");
        assert_eq!(super::slug("???"), "window");
    }
}
