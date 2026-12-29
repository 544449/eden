//! A list-clicked map's spawn: its authored start points and
//! `EDEN_EXPLORER_START`.

use eden_base::report;

/// `EDEN_EXPLORER_START`: which of a list-clicked map's start points it
/// spawns on (`eden_client::map_content::starts`): `<list>,<index>`, or `off` for the
/// terrain centre. Unset: list 0's first, else list 1's first.
pub const EXPLORER_START_ENV: &str = "EDEN_EXPLORER_START";

/// What `EDEN_EXPLORER_START` asks for.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum StartRequest {
    /// Unset: [`eden_client::map_content::starts::explorer_start`]'s default.
    Default,
    /// `off`: no start point, the terrain centre as before.
    Off,
    /// `<list>,<index>`: that record only.
    Pick(usize, usize),
}

/// `EDEN_EXPLORER_START`'s value; `Err` names what would not parse.
pub fn parse_start_request(text: Option<&str>) -> Result<StartRequest, String> {
    let Some(text) = text.map(str::trim) else {
        return Ok(StartRequest::Default);
    };
    if text.eq_ignore_ascii_case("off") {
        return Ok(StartRequest::Off);
    }
    let parsed = text
        .split_once(',')
        .and_then(|(list, index)| Some((list.trim().parse().ok()?, index.trim().parse().ok()?)));
    parsed
        .map(|(list, index)| StartRequest::Pick(list, index))
        .ok_or_else(|| format!("{text:?} is not `<list>,<index>` or `off`"))
}

/// A list-clicked map's spawn `(x, y)`: one of its authored start points
/// (`eden_client::map_content::starts`), reported; `None` (the terrain centre) when
/// `EDEN_EXPLORER_START=off` or the map has no such point. Facing is not applied:
/// the synthetic player spawns facing east. The headless shot calls it too when
/// `EDEN_EXPLORER_START` is set.
pub fn explorer_spawn(
    file_id: u32,
    loader: &eden_client::map_content::geometry::MapLoader,
) -> Option<(f32, f32)> {
    let raw = std::env::var(EXPLORER_START_ENV).ok();
    let pick = match parse_start_request(raw.as_deref()) {
        Ok(StartRequest::Off) => return None,
        Ok(StartRequest::Default) => None,
        Ok(StartRequest::Pick(list, index)) => Some((list, index)),
        Err(message) => {
            report(&format_args!(
                "{EXPLORER_START_ENV}: {message}; the default start"
            ));
            None
        }
    };
    let Some(mission) = loader.mission(file_id) else {
        report(&format_args!(
            "map {file_id}: no decodable Mission chunk, so no start point; the terrain centre"
        ));
        return None;
    };
    let counts = mission.starts.each_ref().map(Vec::len);
    let Some(start) = eden_client::map_content::starts::explorer_start(&mission, pick) else {
        report(&format_args!(
            "map {file_id}: no start point {pick:?} (lists hold {counts:?}); the terrain centre"
        ));
        return None;
    };
    let label = start.point.label_chars().map(|b| match b {
        0x20..=0x7E => char::from(b),
        _ => '.',
    });
    report(&format_args!(
        "map {file_id}: explorer start list {} index {} label '{}' at ({}, {}), facing {:.3} rad \
         (not applied); lists hold {counts:?}",
        start.list,
        start.index,
        label.iter().collect::<String>(),
        start.point.x,
        start.point.y,
        start.point.facing,
    ));
    Some((start.point.x, start.point.y))
}
