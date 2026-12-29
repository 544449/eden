//! GWToolbox's Performance window rules
//! (`Windows/PerformanceWindow.{h,cpp}`, `upstream/dev`) on Eden's own frame
//! phases: per-second accumulators, the last five seconds merged for the
//! table, the CSV rows streamed once a second, and the Compare tab's
//! aggregate of two CSV files.
//!
//! | here | GWToolbox |
//! |---|---|
//! | [`Stats`] | `Stats` (`Record`, `Avg`, `Merge`; microseconds) |
//! | [`Recorder::frame`] | `Draw`'s accumulation: the frame period, each module's update and draw, the totals, `Present`; `FlushWindow` once a second ([`WINDOW_SECONDS`] kept) |
//! | `Recorder::overview` | the "Modules" tab's frame table: Frame (fps), the parts, and the rest |
//! | `Recorder::modules` | the module table's rows, by name (`DefaultSort` on "Module") |
//! | [`csv_rows`] | `StreamSnapshotToCsv` / `AppendCsvRow`: `tick_ms,category,name,metric,count,sum_us,min_us,max_us` |
//! | [`load_csv_aggregate`] | `LoadCsvAggregate`: every row pooled per `category/name/metric` |
//! | [`compare`] | the Compare tab's rows: A avg, B avg, avg %, A max, B max |
//! | [`colour_for`] | `ColorForTime`: red from 1000 us, amber from 100 us, else green |
//!
//! **Eden's parts** (GWToolbox's modules are its own `ToolboxModule`s): a
//! "module" is one of Eden's frame stages, by its name — the host's stages
//! (`eden-cli`'s `FrameSplit` marks) in the **Upd** columns, the record's
//! passes (`eden_render::WindowUi::last_cpu_phases`) in the **Draw**
//! columns. The overview's "TB Update" / "TB Draw" are the host's and the
//! record's totals ("Host", "Record"), "Present" is
//! `eden_render::FramePhases::present`, and GWToolbox's "GW" (the rest) is
//! what the frame period leaves ("Other"). Not built: the "UI Messages"
//! tab's numbers (Eden times no per-message callbacks).
//!
//! Source: behaviour transcribed from GWToolbox++
//! `PerformanceWindow.{h,cpp}` (`upstream/dev`).

use std::collections::BTreeMap;
use std::fmt::Write as _;

/// `WINDOW_SECONDS`: the table merges the last five one-second windows.
pub const WINDOW_SECONDS: usize = 5;
/// `Settings::slow_threshold_us`'s default.
pub const SLOW_THRESHOLD_US: u32 = 1000;
/// The threshold slider's right end (**OURS**: GWToolbox's `InputInt` has
/// no ceiling).
pub const SLOW_THRESHOLD_MAX_US: u32 = 20_000;
/// The CSV's header line.
pub const CSV_HEADER: &str = "tick_ms,category,name,metric,count,sum_us,min_us,max_us\n";
/// The CSV file's name before its build tag (`performance_log_<tag>.csv`).
pub const CSV_PREFIX: &str = "performance_log";

/// `Stats`: microseconds.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Stats {
    /// `min_us` (`u64::MAX` while empty).
    pub min_us: u64,
    /// `max_us`.
    pub max_us: u64,
    /// `sum_us`.
    pub sum_us: u64,
    /// `count`.
    pub count: u32,
}

impl Default for Stats {
    fn default() -> Self {
        Self {
            min_us: u64::MAX,
            max_us: 0,
            sum_us: 0,
            count: 0,
        }
    }
}

impl Stats {
    /// `Record`.
    pub fn record(&mut self, us: u64) {
        self.min_us = self.min_us.min(us);
        self.max_us = self.max_us.max(us);
        self.sum_us = self.sum_us.saturating_add(us);
        self.count = self.count.saturating_add(1);
    }

    /// `Avg` (0 while empty).
    #[must_use]
    pub fn avg(&self) -> u64 {
        self.sum_us.checked_div(u64::from(self.count)).unwrap_or(0)
    }

    /// `Merge`.
    pub fn merge(&mut self, other: &Self) {
        if other.count == 0 {
            return;
        }
        self.min_us = self.min_us.min(other.min_us);
        self.max_us = self.max_us.max(other.max_us);
        self.sum_us = self.sum_us.saturating_add(other.sum_us);
        self.count = self.count.saturating_add(other.count);
    }
}

/// `ModuleStats`: one part's update and draw.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct PartStats {
    /// The **Upd** columns (a host stage).
    pub update: Stats,
    /// The **Draw** columns (a record pass).
    pub draw: Stats,
}

/// One second's (or the merged five seconds') numbers.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Snapshot {
    /// The frame period.
    pub frame: Stats,
    /// The host's stages, summed per frame (`tb_update`).
    pub host: Stats,
    /// The record's passes, summed per frame (`tb_draw`).
    pub record: Stats,
    /// `present`.
    pub present: Stats,
    /// Each part, by name.
    pub parts: BTreeMap<String, PartStats>,
}

impl Snapshot {
    fn merge(&mut self, other: &Self) {
        self.frame.merge(&other.frame);
        self.host.merge(&other.host);
        self.record.merge(&other.record);
        self.present.merge(&other.present);
        for (name, p) in &other.parts {
            let mine = self.parts.entry(name.clone()).or_default();
            mine.update.merge(&p.update);
            mine.draw.merge(&p.draw);
        }
    }
}

/// One frame as the window reads it, microseconds.
#[derive(Clone, Copy, Debug)]
pub struct FrameSample<'a> {
    /// Since the previous frame began (`None` for the first).
    pub period_us: Option<u64>,
    /// The host's stages, in order.
    pub host: &'a [(&'a str, u64)],
    /// The record's passes, in order.
    pub record: &'a [(&'a str, u64)],
    /// The present.
    pub present_us: u64,
}

/// The accumulators: the current second, the last [`WINDOW_SECONDS`] and
/// their merge.
#[derive(Clone, Debug, Default)]
pub struct Recorder {
    acc: Snapshot,
    hist: [Snapshot; WINDOW_SECONDS],
    index: usize,
    shown: Snapshot,
    /// When the current second began, ms on the caller's clock.
    window_start_ms: Option<u64>,
}

impl Recorder {
    /// One frame at `now_ms` (the caller's monotonic clock). Once a second
    /// the window flushes; the second's numbers are returned for the CSV
    /// (`FlushWindow`'s `StreamSnapshotToCsv`) with its tick.
    pub fn frame(&mut self, sample: FrameSample<'_>, now_ms: u64) -> Option<(u64, Snapshot)> {
        if let Some(p) = sample.period_us.filter(|&p| p > 0) {
            self.acc.frame.record(p);
        }
        let mut sum = |parts: &[(&str, u64)], draw: bool| {
            let mut total = 0u64;
            for &(name, us) in parts {
                let p = self.acc.parts.entry(name.to_owned()).or_default();
                if draw {
                    p.draw.record(us);
                } else {
                    p.update.record(us);
                }
                total = total.saturating_add(us);
            }
            total
        };
        let host = sum(sample.host, false);
        let record = sum(sample.record, true);
        if host > 0 {
            self.acc.host.record(host);
        }
        if record > 0 {
            self.acc.record.record(record);
        }
        if sample.present_us > 0 {
            self.acc.present.record(sample.present_us);
        }
        let start = *self.window_start_ms.get_or_insert(now_ms);
        if now_ms.saturating_sub(start) < 1000 {
            return None;
        }
        self.window_start_ms = Some(now_ms);
        Some((now_ms, self.flush()))
    }

    /// `FlushWindow`: the second into the ring, the ring merged; the second
    /// handed back.
    fn flush(&mut self) -> Snapshot {
        let second = std::mem::take(&mut self.acc);
        if let Some(slot) = self.hist.get_mut(self.index) {
            *slot = second.clone();
        }
        self.index = self.index.saturating_add(1) % WINDOW_SECONDS;
        let mut shown = Snapshot::default();
        for h in &self.hist {
            shown.merge(h);
        }
        self.shown = shown;
        second
    }

    /// The merged last five seconds.
    #[must_use]
    pub const fn shown(&self) -> &Snapshot {
        &self.shown
    }

    /// Forgets everything (the window closed: GWToolbox stops profiling).
    pub fn reset(&mut self) {
        *self = Self::default();
    }
}

/// One cell: its text and colour (`None`: the table's text colour).
pub type Cell = (String, Option<[u8; 4]>);

/// `ImVec4(1.f, 0.3f, 0.3f, 1.f)`: a slow part's name.
pub const SLOW_NAME: [u8; 4] = [0xff, 0x4c, 0x4c, 0xff];

/// `ColorForTime`.
#[must_use]
pub const fn colour_for(us: u64) -> [u8; 4] {
    if us >= 1000 {
        [255, 80, 80, 255]
    } else if us >= 100 {
        [255, 200, 50, 255]
    } else {
        [140, 255, 140, 255]
    }
}

/// The frame table's rows (`""`, "avg (us)", "max (us)"): Frame with its
/// fps, the parts with data, then the rest of the frame (`~avg`). Empty
/// before the first second.
#[must_use]
pub fn overview(s: &Snapshot, words: [&str; 4]) -> Vec<[Cell; 3]> {
    let f = &s.frame;
    if f.count == 0 {
        return Vec::new();
    }
    let plain = |t: String| (t, None);
    #[allow(clippy::cast_precision_loss, reason = "a frame period in us")]
    let fps = if f.avg() > 0 {
        1_000_000.0 / f.avg() as f32
    } else {
        0.0
    };
    let mut rows = vec![[
        plain(format!("Frame ({fps:.1} fps)")),
        plain(f.avg().to_string()),
        plain(f.max_us.to_string()),
    ]];
    for (word, st) in words.iter().take(3).zip([&s.host, &s.record, &s.present]) {
        if st.count > 0 {
            rows.push([
                plain(format!("  {word}")),
                plain(st.avg().to_string()),
                plain(st.max_us.to_string()),
            ]);
        }
    }
    let known = s
        .host
        .avg()
        .saturating_add(s.record.avg())
        .saturating_add(s.present.avg());
    let rest = f.avg().saturating_sub(known);
    rows.push([
        plain(format!("  {}", words[3])),
        plain(format!("~{rest}")),
        plain(String::new()),
    ]);
    rows
}

/// `DrawStatsColumns`: min, avg, max coloured, or three `-`.
fn stats_cells(s: &Stats) -> [Cell; 3] {
    if s.count == 0 {
        return std::array::from_fn(|_| ("-".to_owned(), None));
    }
    let avg = s.avg();
    [s.min_us, avg, s.max_us].map(|v| (v.to_string(), Some(colour_for(v))))
}

/// The module table's rows (Module, Upd min / avg / max, Draw min / avg /
/// max), by name; a part whose update and draw averages reach
/// `slow_threshold_us` has its name in [`SLOW_NAME`].
#[must_use]
pub fn modules(s: &Snapshot, slow_threshold_us: u32) -> Vec<[Cell; 7]> {
    s.parts
        .iter()
        .map(|(name, p)| {
            let total = p.update.avg().saturating_add(p.draw.avg());
            let slow = total >= u64::from(slow_threshold_us);
            let [upd_min, upd_avg, upd_max] = stats_cells(&p.update);
            let [draw_min, draw_avg, draw_max] = stats_cells(&p.draw);
            [
                (name.clone(), slow.then_some(SLOW_NAME)),
                upd_min,
                upd_avg,
                upd_max,
                draw_min,
                draw_avg,
                draw_max,
            ]
        })
        .collect()
}

/// `AppendCsvRow` for one second: `frame/frame/period`, the host, record and
/// present totals (`toolbox/…`), then each part's update and draw
/// (`module/<name>/…`); empty stats write nothing.
#[must_use]
pub fn csv_rows(tick_ms: u64, s: &Snapshot) -> String {
    let mut out = String::new();
    let mut row = |cat: &str, name: &str, metric: &str, st: &Stats| {
        if st.count == 0 {
            return;
        }
        let _ = writeln!(
            out,
            "{tick_ms},{cat},{name},{metric},{},{},{},{}",
            st.count, st.sum_us, st.min_us, st.max_us
        );
    };
    row("frame", "frame", "period", &s.frame);
    row("toolbox", "tb_update", "update", &s.host);
    row("toolbox", "tb_draw", "draw", &s.record);
    row("toolbox", "present", "present", &s.present);
    for (name, p) in &s.parts {
        let name = name.replace(',', " ");
        row("module", &name, "update", &p.update);
        row("module", &name, "draw", &p.draw);
    }
    out
}

/// `LoadCsvAggregate`: the header skipped, every 8-field row with a
/// non-zero count pooled under `category/name/metric`.
#[must_use]
pub fn load_csv_aggregate(text: &str) -> BTreeMap<String, Stats> {
    let mut out: BTreeMap<String, Stats> = BTreeMap::new();
    for line in text.lines().skip(1).filter(|l| !l.is_empty()) {
        let f: Vec<&str> = line.splitn(8, ',').collect();
        let [_, cat, name, metric, count, sum, min, max] = f.as_slice() else {
            continue;
        };
        let num = |s: &str| s.trim().parse::<u64>().unwrap_or(0);
        let s = Stats {
            count: u32::try_from(num(count)).unwrap_or(u32::MAX),
            sum_us: num(sum),
            min_us: num(min),
            max_us: num(max),
        };
        if s.count == 0 {
            continue;
        }
        out.entry(format!("{cat}/{name}/{metric}"))
            .or_default()
            .merge(&s);
    }
    out
}

/// `ImVec4(0.55f, 1.f, 0.55f, 1.f)`: B faster.
pub const FASTER: [u8; 4] = [140, 255, 140, 255];
/// `ImVec4(1.f, 0.45f, 0.45f, 1.f)`: B slower.
pub const SLOWER: [u8; 4] = [255, 115, 115, 255];

/// The Compare table's rows over the keys of both: key, A avg, B avg, avg %
/// (B against A, `-` without both), A max, B max.
#[must_use]
pub fn compare(a: &BTreeMap<String, Stats>, b: &BTreeMap<String, Stats>) -> Vec<[Cell; 6]> {
    let mut keys: Vec<&String> = a.keys().chain(b.keys()).collect();
    keys.sort();
    keys.dedup();
    keys.into_iter()
        .map(|key| {
            let sa = a.get(key);
            let sb = b.get(key);
            let avg = |s: Option<&Stats>| s.map_or(0, Stats::avg);
            let max = |s: Option<&Stats>| s.map_or(0, |s| s.max_us);
            let (a_avg, b_avg) = (avg(sa), avg(sb));
            let pct = if a_avg > 0 && sb.is_some() {
                #[allow(clippy::cast_precision_loss, reason = "a percentage")]
                let p = (b_avg as f64 - a_avg as f64) / a_avg as f64 * 100.0;
                (
                    format!("{p:+.1}%"),
                    Some(if p < 0.0 { FASTER } else { SLOWER }),
                )
            } else {
                ("-".to_owned(), None)
            };
            let plain = |v: u64| (v.to_string(), None);
            [
                (key.clone(), None),
                plain(a_avg),
                plain(b_avg),
                pct,
                plain(max(sa)),
                plain(max(sb)),
            ]
        })
        .collect()
}
