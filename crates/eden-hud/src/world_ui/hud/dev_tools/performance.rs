//! GWToolbox's Performance window on the world UI: open and
//! closed by `EdenPerformanceWindow` (hidden by default), fed by
//! `eden_base::perf_tap` (Eden's frame phases, armed only while the window is
//! open, as GWToolbox profiles only while it is visible), the numbers by
//! `eden_client::qol::performance`, drawn by
//! `eden_ui::game::performance_window`. Its first
//! tab is the frame profiler's graphs (`super::profiler`), from the same
//! frames; the GPU passes are timed only while that tab shows.
//!
//! "Stream timings to CSV" appends each second's rows to
//! `performance_log_<build>.csv` in Eden's settings folder (the profile
//! root, where `eden.toml` lives: GWToolbox's `Resources::GetSettingFile`),
//! a header first in a new file; the Compare tab lists the
//! `performance_log*.csv` files there. Numbers and Eden's stage names only.
//!
//! Source: GWToolbox++ `Windows/PerformanceWindow.cpp` (`upstream/dev`).

use std::io::Write as _;
use std::path::PathBuf;
use std::time::Instant;

use eden_client::eden_text::{EdenText, resolve};
use eden_client::options::{EdenPref, PrefId};
use eden_client::qol::performance::{self, CSV_HEADER, CSV_PREFIX, FrameSample, Recorder};
use eden_client::ui_strings::Language;
use eden_ui::game::Tree;
use eden_ui::game::performance_window::{
    PROFILER_TAB, PerformanceAction, PerformanceWindow, Words,
};

use crate::world_ui::WorldUi;

/// The build tag in the CSV's name (GWToolbox's `CompilerTag`: each build
/// writes its own file).
const CSV_TAG: &str = if cfg!(debug_assertions) {
    "eden-debug"
} else {
    "eden-release"
};

/// The Performance window's state between frames.
#[derive(Debug, Default)]
pub(crate) struct PerfHost {
    window: Option<PerformanceWindow>,
    recorder: Recorder,
    /// Clicks since the last frame.
    pub(super) actions: Vec<PerformanceAction>,
    /// The Compare tab's files.
    files: Vec<PathBuf>,
    /// The tick clock (`GetTickCount`'s stand-in).
    epoch: Option<Instant>,
    /// A second was flushed since the tables were set.
    dirty: bool,
    /// The Profiler tab's frames.
    profiler: super::profiler::ProfilerFeed,
    /// The profiler's shot page: the window open on synthetic frames.
    shot: bool,
}

impl PerfHost {
    /// The shot page (the window on the Profiler tab over
    /// synthetic frames, whatever the switch).
    pub(super) fn open_shot(&mut self) {
        self.shot = true;
        self.profiler.fill_shot();
    }

    /// The shot page's window closed.
    pub(super) fn close_shot(&mut self, tree: &mut Tree) {
        if std::mem::take(&mut self.shot)
            && let Some(w) = self.window.take()
        {
            w.close(tree);
            self.profiler = super::profiler::ProfilerFeed::default();
        }
    }

    /// The open window, for a notify.
    pub(super) const fn window(&self) -> Option<&PerformanceWindow> {
        self.window.as_ref()
    }
}

/// The settings folder (the profile root); `None` without a profile.
fn settings_folder() -> Option<PathBuf> {
    eden_base::profile::get().map(|p| p.root().to_path_buf())
}

/// `WriteCsvRows`: appends `rows`, the header first in a new file. A
/// failure is reported once per call and loses the second.
fn write_csv(rows: &str) {
    let Some(path) = settings_folder().map(|d| d.join(format!("{CSV_PREFIX}_{CSV_TAG}.csv")))
    else {
        return;
    };
    let file = std::fs::OpenOptions::new()
        .create(true)
        .append(true)
        .open(&path);
    let written = file.and_then(|mut f| {
        if f.metadata()?.len() == 0 {
            f.write_all(CSV_HEADER.as_bytes())?;
        }
        f.write_all(rows.as_bytes())
    });
    if let Err(error) = written {
        tracing::warn!(kind = ?error.kind(), "performance: the CSV did not take the rows");
    }
}

/// The `performance_log*.csv` files in the settings folder, by name.
fn csv_files() -> Vec<PathBuf> {
    let Some(dir) = settings_folder() else {
        return Vec::new();
    };
    let Ok(entries) = std::fs::read_dir(dir) else {
        return Vec::new();
    };
    let mut files: Vec<PathBuf> = entries
        .filter_map(Result::ok)
        .map(|e| e.path())
        .filter(|p| {
            p.is_file()
                && p.extension().is_some_and(|x| x == "csv")
                && p.file_name()
                    .and_then(|n| n.to_str())
                    .is_some_and(|n| n.starts_with(CSV_PREFIX))
        })
        .collect();
    files.sort();
    files
}

fn file_name(p: &std::path::Path) -> String {
    p.file_name()
        .map_or_default(|n| n.to_string_lossy().into_owned())
}

impl WorldUi {
    /// Each frame: the window open (by its switch) or closed; open, the
    /// frames since the last one recorded, a second's rows streamed when
    /// asked, the tables set, the clicks answered.
    pub fn performance_frame(&mut self, tree: &mut Tree) {
        let get = |p: EdenPref| self.options.prefs().get(PrefId::Eden(p));
        let shown = get(EdenPref::PerformanceWindow) != 0 || self.hud.dev_tools.perf.shot;
        let slow = get(EdenPref::PerformanceSlowThreshold);
        let stream = get(EdenPref::PerformanceStreamCsv) != 0;
        let language = self.hud.qol.language.unwrap_or(Language::ENGLISH);
        eden_base::perf_tap::arm(shown);
        let host = &mut self.hud.dev_tools.perf;
        if !shown {
            host.actions.clear();
            host.recorder.reset();
            host.profiler = super::profiler::ProfilerFeed::default();
            if let Some(w) = host.window.take() {
                w.close(tree);
            }
            return;
        }
        if host.window.is_none() {
            let title = resolve(EdenText::OptionsPerformanceWindow, None, language);
            host.window = Some(PerformanceWindow::open(tree, words(&title)));
            host.actions.push(PerformanceAction::Refresh);
            host.dirty = true;
        }
        let epoch = *host.epoch.get_or_insert_with(Instant::now);
        for s in eden_base::perf_tap::drain() {
            host.profiler.sample(&s);
            let now_ms = u64::try_from(epoch.elapsed().as_millis()).unwrap_or(u64::MAX);
            let sample = FrameSample {
                period_us: s.period_us,
                host: &s.host,
                record: &s.record,
                present_us: s.present_us,
            };
            if let Some((tick, second)) = host.recorder.frame(sample, now_ms) {
                host.dirty = true;
                if stream {
                    write_csv(&performance::csv_rows(tick, &second));
                }
            }
        }
        let Some(w) = host.window.as_ref() else {
            return;
        };
        // The graphs, and the GPU passes' timer,
        // while the Profiler tab shows.
        eden_base::perf_tap::show_tab(w.page());
        if w.page() == PROFILER_TAB {
            let (view, texts) = host.profiler.view();
            w.set_profiler(tree, view, texts);
        }
        if std::mem::take(&mut host.dirty) {
            let shown = host.recorder.shown();
            w.set_modules(
                tree,
                &performance::overview(shown, ["Host", "Record", "Present", "Other"]),
                &performance::modules(shown, slow),
            );
        }
        for action in std::mem::take(&mut host.actions) {
            match action {
                PerformanceAction::Refresh => {
                    host.files = csv_files();
                    let names: Vec<String> = host.files.iter().map(|p| file_name(p)).collect();
                    w.set_files(tree, &names, &format!("({} found)", names.len()));
                }
                PerformanceAction::Compare(picked) => {
                    let load = |i: Option<usize>| {
                        let p = i.and_then(|i| host.files.get(i))?;
                        let text = std::fs::read_to_string(p).ok()?;
                        Some((file_name(p), performance::load_csv_aggregate(&text)))
                    };
                    let [a, b] = picked.map(load);
                    let label = |x: &Option<(String, _)>| {
                        x.as_ref().map_or("-".to_owned(), |x| x.0.clone())
                    };
                    let labels = format!("A = {}    B = {}", label(&a), label(&b));
                    let empty = std::collections::BTreeMap::new();
                    let (ma, mb) = (
                        a.as_ref().map_or(&empty, |x| &x.1),
                        b.as_ref().map_or(&empty, |x| &x.1),
                    );
                    let rows = if ma.is_empty() && mb.is_empty() {
                        Vec::new()
                    } else {
                        performance::compare(ma, mb)
                    };
                    w.set_compare(tree, &labels, &rows);
                }
            }
        }
        if w.take_closed(tree) {
            if let Some(w) = host.window.take() {
                w.close(tree);
            }
            host.recorder.reset();
            host.profiler = super::profiler::ProfilerFeed::default();
            host.shot = false;
            eden_base::perf_tap::arm(false);
            self.options
                .set_pref(PrefId::Eden(EdenPref::PerformanceWindow), 0);
        }
    }
}

/// GWToolbox's own words (English, as its window).
fn words(title: &str) -> Words<'_> {
    Words {
        title,
        tabs: eden_base::perf_tap::TABS,
        overview: ["", "avg (us)", "max (us)"],
        modules: [
            "Module", "Upd min", "Upd avg", "Upd max", "Draw min", "Draw avg", "Draw max",
        ],
        messages: [
            "Per-module, per-message-ID callback time (us, over last 5s).",
            "No UI message callback data yet. Data appears once messages fire.",
        ],
        compare_help: "Compare per-module timings from two exported CSVs. % is B relative to A; negative (green) means B is faster.",
        compare: [
            "category/name/metric",
            "A avg",
            "B avg",
            "avg %",
            "A max",
            "B max",
        ],
        buttons: ["Refresh file list", "Load / Compare"],
    }
}
