//! GWToolbox's "Save Location Data" (`ToolboxSettings::Update`): once a
//! second, in an explorable area, the player's place is appended to a log
//! file, one file per map entered. Leaving the explorable area closes the
//! file; entering another map opens a new one.
//!
//! - The file is
//!   `<year>-<month>-<day> - <hour>-<minute>-<second> - <map> - <primary>-<secondary>.log`
//!   (local time, no zero padding), `<map>`
//!   `DoA`, `Urgoz`, `Deep`, `UW`, `FoW` or `Map-<id>`; the professions part
//!   is left out without a controlled character. The professions are the
//!   client's abbreviation strings in the client's language
//!   (`ToolboxUtils::GetProfessionAcronym`), which the host decodes.
//! - Each line is `Time=<instance ms> X=<x> Y=<y>`, the coordinates as a
//!   C++ stream prints a float (six significant digits).
//!
//! Source: transcribed from GWToolbox++ `ToolboxSettings.cpp`.

use crate::timers::objectives::elite::map;

/// The folder's name under the profile (GWToolbox's `location logs`).
pub const DIR: &str = "location logs";

/// The sample period, ms (`TIMER_DIFF(location_timer) > 1000`).
pub const PERIOD_MS: u64 = 1000;

/// What the game shows this frame.
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct Sample {
    /// The instance is an explorable area.
    pub explorable: bool,
    /// `GetMapID()`.
    pub map: u32,
    /// The controlled character's professions (primary, secondary); `None`
    /// without one.
    pub professions: Option<(u8, u8)>,
    /// `GetInstanceTime()`, ms.
    pub instance_ms: u32,
    /// The controlled character's place on the game plane.
    pub position: Option<[f32; 2]>,
    /// Now, local time, as a `FILETIME` (100 ns since 1601).
    pub local_filetime: u64,
}

/// One file action for the host.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Write {
    /// Close the open file.
    Close,
    /// Close the open file and open this one (a name in [`DIR`]).
    Open(String),
    /// Append this line (newline included) to the open file.
    Line(String),
}

/// The log's state between samples.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct LocationLog {
    /// When the last sample was taken, ms on the host's clock.
    last_ms: Option<u64>,
    /// The map the open file is for.
    map: Option<u32>,
}

impl LocationLog {
    /// One frame at `now_ms`: with the switch `on`, at most one sample per
    /// [`PERIOD_MS`] (the first a period after the first frame), giving what
    /// to do with the file. `acronym` is a profession byte's abbreviation
    /// in the client's language.
    pub fn step(
        &mut self,
        on: bool,
        now_ms: u64,
        sample: &Sample,
        acronym: &dyn Fn(u8) -> String,
    ) -> Vec<Write> {
        let last = *self.last_ms.get_or_insert(now_ms);
        if !on || now_ms.saturating_sub(last) <= PERIOD_MS {
            return Vec::new();
        }
        self.last_ms = Some(now_ms);
        if !sample.explorable {
            self.map = None;
            return vec![Write::Close];
        }
        let mut out = Vec::new();
        if self.map != Some(sample.map) {
            self.map = Some(sample.map);
            out.push(Write::Open(file_name(sample, acronym)));
        }
        if let Some([x, y]) = sample.position {
            out.push(Write::Line(format!(
                "Time={} X={} Y={}\n",
                sample.instance_ms,
                stream_float(x),
                stream_float(y)
            )));
        }
        out
    }
}

/// The map's part of the file name.
#[must_use]
pub fn map_part(id: u32) -> String {
    match id {
        map::DOMAIN_OF_ANGUISH => "DoA".to_owned(),
        map::URGOZS_WARREN => "Urgoz".to_owned(),
        map::THE_DEEP => "Deep".to_owned(),
        map::THE_UNDERWORLD => "UW".to_owned(),
        map::THE_FISSURE_OF_WOE => "FoW".to_owned(),
        _ => format!("Map-{id}"),
    }
}

/// The file name for `sample`'s map entry, `acronym` as for
/// [`LocationLog::step`].
#[must_use]
pub fn file_name(sample: &Sample, acronym: &dyn Fn(u8) -> String) -> String {
    let unix = crate::daily_quests::unix_of_filetime(sample.local_filetime);
    let (year, month, day) = crate::daily_quests::civil(unix.div_euclid(86_400));
    let (hour, minute, second) = crate::qol::clock::time_of_day(sample.local_filetime);
    let professions = sample.professions.map_or_else(String::new, |(p, s)| {
        format!(" - {}-{}", acronym(p), acronym(s))
    });
    format!(
        "{year}-{month}-{day} - {hour}-{minute}-{second} - {}{professions}.log",
        map_part(sample.map)
    )
}

/// `v` as `std::ostream << float` prints it: six significant digits,
/// trailing zeros dropped, exponent form below 1e-4 and from 1e6.
#[must_use]
pub fn stream_float(v: f32) -> String {
    let v = f64::from(v);
    if !v.is_finite() {
        return format!("{v}");
    }
    if v == 0.0 {
        return "0".to_owned();
    }
    let sci = format!("{v:.5e}");
    let (mantissa, exp) = sci.split_once('e').unwrap_or((&sci, "0"));
    let exp: i32 = exp.parse().unwrap_or(0);
    if (-4..6).contains(&exp) {
        let decimals = usize::try_from(5_i32.saturating_sub(exp)).unwrap_or(0);
        trim_zeros(format!("{v:.decimals$}"))
    } else {
        let sign = if exp < 0 { '-' } else { '+' };
        format!(
            "{}e{sign}{:02}",
            trim_zeros(mantissa.to_owned()),
            exp.unsigned_abs()
        )
    }
}

/// `s` without the trailing zeros of its fraction (and the point, if bare).
fn trim_zeros(s: String) -> String {
    if s.contains('.') {
        s.trim_end_matches('0').trim_end_matches('.').to_owned()
    } else {
        s
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn sample(explorable: bool, map: u32) -> Sample {
        Sample {
            explorable,
            map,
            professions: Some((1, 3)),
            instance_ms: 61_250,
            position: Some([-1234.5678, 250.0]),
            // 2026-03-04 05:06:07 (unix 1772600767).
            local_filetime: (1_772_600_767 + 11_644_473_600) * 10_000_000,
        }
    }

    /// The host's decoded abbreviations, here a German client's.
    fn acronym(profession: u8) -> String {
        ["X", "K", "W", "Mö", "N", "Me", "E", "A", "R", "P", "D"]
            .get(usize::from(profession))
            .map_or_else(String::new, |s| (*s).to_owned())
    }

    /// Catches the period, the explorable-only rule, the one file per map
    /// entered, the professions not being the host's (client-language)
    /// abbreviations, and the line's form drifting from GWToolbox's.
    #[test]
    fn location_log_samples_once_a_second_into_one_file_per_map() {
        let mut log = LocationLog::default();
        let fow = sample(true, map::THE_FISSURE_OF_WOE);
        let mut step = |now, s: &Sample| log.step(now != 4000, now, s, &acronym);
        assert!(step(0, &fow).is_empty(), "the first frame starts the timer");
        assert!(
            step(1000, &fow).is_empty(),
            "not before a second has passed"
        );
        assert_eq!(
            step(1001, &fow),
            vec![
                Write::Open("2026-3-4 - 5-6-7 - FoW - K-Mö.log".to_owned()),
                Write::Line("Time=61250 X=-1234.57 Y=250\n".to_owned()),
            ]
        );
        assert_eq!(step(2002, &fow).len(), 1, "the same map: a line only");
        assert!(step(4000, &fow).is_empty(), "off: nothing");
        assert_eq!(step(5001, &sample(false, 0)), vec![Write::Close]);
        let other = Sample {
            professions: None,
            ..sample(true, 101)
        };
        let out = step(6002, &other);
        assert_eq!(
            out.first(),
            Some(&Write::Open("2026-3-4 - 5-6-7 - Map-101.log".to_owned()))
        );
    }

    /// Catches the float form drifting from a C++ stream's.
    #[test]
    fn location_log_floats_print_as_a_cpp_stream() {
        assert_eq!(stream_float(0.0), "0");
        assert_eq!(stream_float(1.5), "1.5");
        assert_eq!(stream_float(-17_890.3), "-17890.3");
        assert_eq!(stream_float(123_456.0), "123456");
        assert_eq!(stream_float(1_234_567.0), "1.23457e+06");
        assert_eq!(stream_float(0.000_012_5), "1.25e-05");
    }
}
