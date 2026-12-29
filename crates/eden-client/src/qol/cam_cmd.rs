//! GWToolbox's `/cam` and `/camera` (`Modules/CameraUnlockModule.cpp`
//! `CmdCamera` 159-219, both words registered in `Initialize` 243-244;
//! the syntax lines are `CameraUnlockModule.h` `camera_syntax` 18-21).
//!
//! | GWToolbox | Eden |
//! |---|---|
//! | `lock` / `unlock`: `GW::CameraMgr::UnlockCam` | the free camera off / on (Ctrl+Shift+F) |
//! | `fog on` / `fog off`: `GW::CameraMgr::SetFog` | the map's fog drawn / not drawn |
//! | `speed [number\|default]`: `settings.cam_speed`, default 1000 | `EdenPref::FreeCamSpeed` |
//! | `distance [number\|default]`: `SetMaxDist`, default 900 | `EdenPref::CameraMaxDistance` |
//! | anything else: `Log::Warning(camera_syntax)` | [`CamCommand::Syntax`] |
//!
//! The first word and the argument are lowercased (`TextUtils::ToLower`);
//! numbers go through `TextUtils::ParseFloat` (here Rust's float parse, a
//! finite value). `fog` takes exactly one argument; `speed` and `distance`
//! read only the first, and without one report the current value.
//!
//! Source: behaviour transcribed from GWToolbox++ (MIT).

use crate::walk::camera::{
    FREE_CAM_SPEED_DEFAULT, FREE_CAM_SPEED_RANGE, MAX_DISTANCE, MAX_DISTANCE_RANGE,
};

/// One `/cam` line.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum CamCommand {
    /// `lock`: the free camera off.
    Lock,
    /// `unlock`: the free camera on, with its keys' line.
    Unlock,
    /// `fog on` (`true`) / `fog off`.
    Fog(bool),
    /// `speed`: the value to set (`None`: report the current one).
    Speed(Option<u32>),
    /// `distance`: the value to set (`None`: report the current one).
    Distance(Option<u32>),
    /// No word, an unknown word or a bad argument: the syntax lines.
    Syntax,
}

/// `CmdCamera`'s parse of the words after `/cam`.
#[must_use]
pub fn parse(args: &[String]) -> CamCommand {
    let Some(first) = args.first() else {
        return CamCommand::Syntax;
    };
    let arg = args.get(1).map(|a| a.to_lowercase());
    match first.to_lowercase().as_str() {
        "lock" => CamCommand::Lock,
        "unlock" => CamCommand::Unlock,
        "fog" => match (args.len(), arg.as_deref()) {
            (2, Some("on")) => CamCommand::Fog(true),
            (2, Some("off")) => CamCommand::Fog(false),
            _ => CamCommand::Syntax,
        },
        "speed" => value(arg.as_deref(), FREE_CAM_SPEED_DEFAULT, FREE_CAM_SPEED_RANGE)
            .map_or(CamCommand::Syntax, CamCommand::Speed),
        "distance" => value(arg.as_deref(), MAX_DISTANCE, MAX_DISTANCE_RANGE)
            .map_or(CamCommand::Syntax, CamCommand::Distance),
        _ => CamCommand::Syntax,
    }
}

/// `speed` / `distance`'s argument: none (`Some(None)`), `default`, or a
/// number rounded into the setting's range; `None`: not a number.
#[expect(
    clippy::option_option,
    reason = "none, a number, or not a number: three answers"
)]
fn value(arg: Option<&str>, default: f32, (lo, hi): (u32, u32)) -> Option<Option<u32>> {
    let Some(arg) = arg else {
        return Some(None);
    };
    let number = if arg == "default" {
        default
    } else {
        arg.parse::<f32>().ok().filter(|n| n.is_finite())?
    };
    Some(Some(clamp_round(number, lo, hi)))
}

/// `number` rounded and held to `lo..=hi`.
#[expect(
    clippy::cast_possible_truncation,
    clippy::cast_sign_loss,
    clippy::cast_precision_loss,
    reason = "clamped to a u32 range first"
)]
fn clamp_round(number: f32, lo: u32, hi: u32) -> u32 {
    number.round().clamp(lo as f32, hi as f32) as u32
}

#[cfg(test)]
mod tests {
    use super::{CamCommand, parse};

    fn words(line: &str) -> Vec<String> {
        line.split_whitespace().map(str::to_owned).collect()
    }

    /// **Every arm of `CmdCamera`**: lock / unlock in any case, fog only
    /// with exactly `on` or `off`, speed and distance with no argument,
    /// `default`, a number, a number out of range and a word, and the
    /// syntax for nothing and for an unknown word.
    ///
    /// **Fails if** fog accepts a third word (GWToolbox needs `argc == 3`),
    /// `default` is not 1000 / 900, a number is not rounded and clamped to
    /// the Options row's range, or a word is taken as a number.
    #[test]
    fn cam_parses_as_cmd_camera() {
        let cases = [
            ("", CamCommand::Syntax),
            ("LOCK", CamCommand::Lock),
            ("Unlock", CamCommand::Unlock),
            ("fog ON", CamCommand::Fog(true)),
            ("fog off", CamCommand::Fog(false)),
            ("fog", CamCommand::Syntax),
            ("fog on now", CamCommand::Syntax),
            ("fog maybe", CamCommand::Syntax),
            ("speed", CamCommand::Speed(None)),
            ("speed default", CamCommand::Speed(Some(1000))),
            ("speed 2500.4", CamCommand::Speed(Some(2500))),
            ("speed 5", CamCommand::Speed(Some(100))),
            ("speed 1e9", CamCommand::Speed(Some(10_000))),
            ("speed fast", CamCommand::Syntax),
            ("speed nan", CamCommand::Syntax),
            ("distance", CamCommand::Distance(None)),
            ("distance DEFAULT", CamCommand::Distance(Some(900))),
            ("distance 1500 more", CamCommand::Distance(Some(1500))),
            ("distance -3", CamCommand::Distance(Some(25))),
            ("distance far", CamCommand::Syntax),
            ("zoom 3", CamCommand::Syntax),
        ];
        for (line, want) in cases {
            assert_eq!(parse(&words(line)), want, "/cam {line}");
        }
    }
}
