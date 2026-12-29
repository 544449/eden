//! GWToolbox's user shapes (`CustomRenderer`
//! lines, markers and polygons, `e5189c58c`) read from its markers file
//! format (`Markers.json`, `CustomRenderer.h` `MarkersFile` 24–66, glaze;
//! `LoadMarkers` 76–128), and the lines' mission-map rule
//! (`MissionMapWidget::EnqueueMinimapLines` 566–590).
//!
//! A loaded line keeps `CustomLine`'s defaults for the fields the file does
//! not carry: `draw_on_mission_map` (true), `created_by_toolbox` (false),
//! `world_coords` (false). So every visible loaded line of the map draws on
//! the mission map, whatever "Draw all terrain / minimap lines" say.
//!
//! [`Shapes::minimap_lines`], `CustomRenderer::Render`'s
//! minimap pass (`DrawCustomMarkers` 910-936, `DrawCustomLines` 938-,
//! `CustomMarker::Render` 874-890, `CustomPolygon::Render` 840-846): the
//! visible shapes of map 0 (any) or the current map, none in a Domain of
//! Anguish outpost (`Minimap::ShouldMarkersDrawOnMap`; a file line's
//! `draw_everywhere` is false). Eden's compass draws lines only, so a
//! full-circle marker and a filled polygon are their outlines;
//! a marker with no alpha takes `CustomRenderer::color` (`0xFFFFFFFF`).
//!
//! Assumed: a colour that does not parse keeps the field's default (glaze's
//! `read_color` leaves the value unchanged); a member of the wrong type is
//! skipped likewise (`error_on_unknown_keys = false` covers unknown keys only;
//! glaze would fail the file, Eden keeps the rest).
//!
//! The lines and markers as the Options list
//! editor's rows ([`line_rows`] / [`lines_from_rows`], [`marker_rows`] /
//! [`markers_from_rows`]) and the file written back ([`to_json`],
//! `SaveMarkers`' format: the same members, the colour as `"0xAARRGGBB"`).
//! A row the editor did not change keeps its shape as read (its fractional
//! coordinates included: the editor's cells are whole numbers).
//! The polygons' rows too ([`polygon_rows`] /
//! [`polygons_from_rows`]), their points as one cell ([`points_text`]).
//!
//! Source: file schema transcribed from GWToolbox++ `CustomRenderer.h`.

use crate::maps::line_width::{self, LineWidth};
use crate::qol::builds::json::{self, JsonError, Value};
use crate::qol::lists::{self, ListId};

/// `CustomPolygon::max_points`: the points read per polygon.
pub const MAX_POINTS: usize = 1800;
/// The shapes read per list (OURS bound).
pub const MAX_SHAPES: usize = 4096;
/// The name's bytes (`char name[128]`, with its terminator).
pub const NAME_MAX: usize = 127;

/// `CustomRenderer::Shape`.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum MarkerShape {
    /// `LineCircle` (0).
    LineCircle,
    /// `FullCircle` (1).
    FullCircle,
}

/// A `MarkersFile::Line`.
#[derive(Clone, Debug, PartialEq)]
pub struct Line {
    /// `name`.
    pub name: String,
    /// `x1, y1` (game units).
    pub p1: [f32; 2],
    /// `x2, y2` (game units).
    pub p2: [f32; 2],
    /// ARGB.
    pub colour: u32,
    /// `map` (a map id).
    pub map: u32,
    /// `visible`.
    pub visible: bool,
    /// `draw_on_terrain`.
    pub draw_on_terrain: bool,
    /// `width` (`d2c512e62`; one pixel by default): its width on the world
    /// map ([`Shapes::world_lines`]).
    pub width: LineWidth,
}

/// A `MarkersFile::Marker`.
#[derive(Clone, Debug, PartialEq)]
pub struct Marker {
    /// `name`.
    pub name: String,
    /// `x, y` (game units).
    pub pos: [f32; 2],
    /// `size` (game units).
    pub size: f32,
    /// `shape`.
    pub shape: MarkerShape,
    /// ARGB.
    pub colour: u32,
    /// `map` (a map id).
    pub map: u32,
    /// `visible`.
    pub visible: bool,
    /// `draw_on_terrain`.
    pub draw_on_terrain: bool,
}

/// A `MarkersFile::Polygon`.
#[derive(Clone, Debug, PartialEq)]
pub struct Polygon {
    /// `name`.
    pub name: String,
    /// `points` (game units).
    pub points: Vec<[f32; 2]>,
    /// ARGB.
    pub colour: u32,
    /// `map` (a map id).
    pub map: u32,
    /// `visible`.
    pub visible: bool,
    /// `draw_on_terrain`.
    pub draw_on_terrain: bool,
    /// `filled`.
    pub filled: bool,
}

/// The markers file.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Shapes {
    /// `lines`.
    pub lines: Vec<Line>,
    /// `markers`.
    pub markers: Vec<Marker>,
    /// `polygons`.
    pub polygons: Vec<Polygon>,
}

/// `Colors::SettingColor`'s glaze reader: `strtoul(text, 16)` (an optional
/// `0x`); anything else keeps `default`.
#[must_use]
pub fn parse_colour(v: Option<&Value>, default: u32) -> u32 {
    let Some(s) = v.and_then(Value::as_str) else {
        return default;
    };
    let t = s.trim_start();
    let t = t
        .strip_prefix("0x")
        .or_else(|| t.strip_prefix("0X"))
        .unwrap_or(t);
    let digits: String = t.chars().take_while(char::is_ascii_hexdigit).collect();
    if digits.is_empty() {
        return default;
    }
    // `strtoul` saturates (ERANGE): glaze then keeps the old value.
    u32::from_str_radix(&digits, 16).unwrap_or(default)
}

/// A number member as an `f32`; one that is not finite as an `f32` (too
/// large for one, or not a number) reads as 0.
fn f(v: &Value, key: &str) -> f32 {
    match v.get(key) {
        #[allow(clippy::cast_possible_truncation, reason = "glaze reads a float")]
        Some(Value::Number(n)) => Some(*n as f32).filter(|x| x.is_finite()).unwrap_or(0.0),
        _ => 0.0,
    }
}

fn b(v: &Value, key: &str, default: bool) -> bool {
    v.get(key).and_then(Value::as_bool).unwrap_or(default)
}

fn name(v: &Value, default: &str) -> String {
    let s = v.get("name").and_then(Value::as_str).unwrap_or(default);
    let mut end = s.len().min(NAME_MAX);
    while !s.is_char_boundary(end) {
        end = end.saturating_sub(1);
    }
    s[..end].to_owned()
}

fn map(v: &Value) -> u32 {
    v.get("map").and_then(Value::as_u32).unwrap_or(0)
}

/// Parses a `Markers.json` (members missing: the struct's defaults).
///
/// # Errors
/// The text is not JSON.
pub fn parse(text: &str) -> Result<Shapes, JsonError> {
    let root = json::parse(text)?;
    let list = |key: &str| {
        root.get(key)
            .map_or(&[][..], Value::items)
            .iter()
            .take(MAX_SHAPES)
    };
    let lines = list("lines")
        .map(|v| Line {
            name: name(v, "line"),
            p1: [f(v, "x1"), f(v, "y1")],
            p2: [f(v, "x2"), f(v, "y2")],
            colour: parse_colour(v.get("color"), 0xFFFF_FFFF),
            map: map(v),
            visible: b(v, "visible", true),
            draw_on_terrain: b(v, "draw_on_terrain", false),
            width: LineWidth::from_json(v.get("width")),
        })
        .collect();
    let markers = list("markers")
        .map(|v| Marker {
            name: name(v, "marker"),
            pos: [f(v, "x"), f(v, "y")],
            size: f(v, "size"),
            // `static_cast<Shape>(int)`: only the two values draw.
            shape: if v.get("shape").and_then(Value::as_u32) == Some(1) {
                MarkerShape::FullCircle
            } else {
                MarkerShape::LineCircle
            },
            colour: parse_colour(v.get("color"), 0x00FF_FFFF),
            map: map(v),
            visible: b(v, "visible", true),
            draw_on_terrain: b(v, "draw_on_terrain", false),
        })
        .collect();
    let polygons = list("polygons")
        .map(|v| Polygon {
            name: name(v, "polygon"),
            points: v
                .get("points")
                .map_or(&[][..], Value::items)
                .iter()
                .take(MAX_POINTS)
                .map(|p| [f(p, "x"), f(p, "y")])
                .collect(),
            colour: parse_colour(v.get("color"), 0xA0FF_FFFF),
            map: map(v),
            visible: b(v, "visible", true),
            draw_on_terrain: b(v, "draw_on_terrain", false),
            filled: b(v, "filled", false),
        })
        .collect();
    Ok(Shapes {
        lines,
        markers,
        polygons,
    })
}

/// `CustomRenderer::color`'s default (`CustomRenderer.h` 205): a marker's
/// colour when its own has no alpha (`EdenPref::MinimapMarkerColour`).
pub const MARKER_FALLBACK_COLOUR: u32 = 0xFFFF_FFFF;

/// A marker's drawn colour: its own, or `fallback` when its own has no
/// alpha (`CustomMarker::SyncGeometry`).
#[must_use]
pub const fn marker_colour(colour: u32, fallback: u32) -> u32 {
    if colour >> 24 == 0 { fallback } else { colour }
}

/// A number cell's text (whole game units).
fn num(v: f32) -> String {
    format!("{v:.0}")
}

fn flag(v: bool) -> String {
    if v { "1" } else { "0" }.to_owned()
}

/// A number cell (the editor cleaned it; anything else 0).
fn cell_f32(row: &[String], i: usize) -> f32 {
    row.get(i)
        .and_then(|c| c.trim().parse::<f32>().ok())
        .unwrap_or(0.0)
}

fn cell_u32(row: &[String], i: usize) -> u32 {
    row.get(i)
        .and_then(|c| c.trim().parse::<u32>().ok())
        .unwrap_or(0)
}

fn cell_flag(row: &[String], i: usize) -> bool {
    row.get(i).is_some_and(|c| c == "1")
}

fn cell_colour(row: &[String], i: usize, default: u32) -> u32 {
    row.get(i)
        .and_then(|c| crate::qol::colour::parse_hex(c))
        .unwrap_or(default)
}

fn cell_text(row: &[String], i: usize) -> String {
    row.get(i).cloned().unwrap_or_default()
}

/// The line's row: visible, name, x1, y1, x2, y2, map, colour, width (whole
/// units), its unit (0 gwinches / 1 pixels), on terrain.
#[must_use]
pub fn line_row(l: &Line) -> Vec<String> {
    vec![
        flag(l.visible),
        l.name.clone(),
        num(l.p1[0]),
        num(l.p1[1]),
        num(l.p2[0]),
        num(l.p2[1]),
        l.map.to_string(),
        crate::qol::colour::hex(l.colour),
        num(l.width.value),
        flag(!l.width.in_gwinches),
        flag(l.draw_on_terrain),
    ]
}

/// The marker's row: visible, name, x, y, size, shape (0 line / 1 full
/// circle), map, colour, on terrain.
#[must_use]
pub fn marker_row(m: &Marker) -> Vec<String> {
    vec![
        flag(m.visible),
        m.name.clone(),
        num(m.pos[0]),
        num(m.pos[1]),
        num(m.size),
        flag(m.shape == MarkerShape::FullCircle),
        m.map.to_string(),
        crate::qol::colour::hex(m.colour),
        flag(m.draw_on_terrain),
    ]
}

/// Every line's row.
#[must_use]
pub fn line_rows(s: &Shapes) -> Vec<Vec<String>> {
    s.lines.iter().map(line_row).collect()
}

/// Every marker's row.
#[must_use]
pub fn marker_rows(s: &Shapes) -> Vec<Vec<String>> {
    s.markers.iter().map(marker_row).collect()
}

/// `rows` as shapes: a row equal to an unused old shape's row, as list `id`
/// shows it, is that shape (as read), any other is built from its cells
/// (`row_of`, `build`). The old shapes past the list's last row were never
/// shown, so they follow as read.
fn from_rows<T: Clone>(
    id: ListId,
    old: &[T],
    rows: &[Vec<String>],
    row_of: impl Fn(&T) -> Vec<String>,
    build: impl Fn(&[String]) -> T,
) -> Vec<T> {
    let old_rows = lists::normalise(id, old.iter().map(&row_of).collect());
    let mut used = vec![false; old.len()];
    rows.iter()
        .map(|row| {
            let kept = old_rows
                .iter()
                .zip(used.iter_mut())
                .zip(old)
                .find(|((r, u), _)| !**u && *r == row)
                .map(|((_, u), shape)| {
                    *u = true;
                    shape.clone()
                });
            kept.unwrap_or_else(|| build(row))
        })
        .chain(old.iter().skip(old_rows.len()).cloned())
        .collect()
}

/// The editor's line rows as lines ([`line_row`]'s columns).
#[must_use]
pub fn lines_from_rows(old: &[Line], rows: &[Vec<String>]) -> Vec<Line> {
    from_rows(ListId::MinimapLines, old, rows, line_row, |r| Line {
        name: cell_text(r, 1),
        p1: [cell_f32(r, 2), cell_f32(r, 3)],
        p2: [cell_f32(r, 4), cell_f32(r, 5)],
        colour: cell_colour(r, 7, 0xFFFF_FFFF),
        map: cell_u32(r, 6),
        visible: cell_flag(r, 0),
        draw_on_terrain: cell_flag(r, 10),
        width: LineWidth {
            value: line_width::clamp_value(cell_f32(r, 8)),
            in_gwinches: !cell_flag(r, 9),
        },
    })
}

/// The editor's marker rows as markers ([`marker_row`]'s columns).
#[must_use]
pub fn markers_from_rows(old: &[Marker], rows: &[Vec<String>]) -> Vec<Marker> {
    from_rows(ListId::MinimapMarkers, old, rows, marker_row, |r| Marker {
        name: cell_text(r, 1),
        pos: [cell_f32(r, 2), cell_f32(r, 3)],
        size: cell_f32(r, 4),
        shape: if cell_flag(r, 5) {
            MarkerShape::FullCircle
        } else {
            MarkerShape::LineCircle
        },
        colour: cell_colour(r, 7, 0x00FF_FFFF),
        map: cell_u32(r, 6),
        visible: cell_flag(r, 0),
        draw_on_terrain: cell_flag(r, 8),
    })
}

/// A polygon's points as one cell, `x,y;x,y;…` (whole
/// game units). **OURS**: GWToolbox lists them under "Show Points (n)".
#[must_use]
pub fn points_text(points: &[[f32; 2]]) -> String {
    points
        .iter()
        .map(|p| format!("{},{}", num(p[0]), num(p[1])))
        .collect::<Vec<_>>()
        .join(";")
}

/// [`points_text`] read back: each `x,y` pair that reads as two finite
/// numbers, at most [`MAX_POINTS`].
#[must_use]
pub fn parse_points(text: &str) -> Vec<[f32; 2]> {
    text.split(';')
        .filter_map(|pair| {
            let (x, y) = pair.split_once(',')?;
            let p: [f32; 2] = [x.trim().parse().ok()?, y.trim().parse().ok()?];
            p.iter().all(|v| v.is_finite()).then_some(p)
        })
        .take(MAX_POINTS)
        .collect()
}

/// The polygon's row: visible, name, points, filled, map, colour, on
/// terrain.
#[must_use]
pub fn polygon_row(p: &Polygon) -> Vec<String> {
    vec![
        flag(p.visible),
        p.name.clone(),
        points_text(&p.points),
        flag(p.filled),
        p.map.to_string(),
        crate::qol::colour::hex(p.colour),
        flag(p.draw_on_terrain),
    ]
}

/// Every polygon's row.
#[must_use]
pub fn polygon_rows(s: &Shapes) -> Vec<Vec<String>> {
    s.polygons.iter().map(polygon_row).collect()
}

/// The editor's polygon rows as polygons ([`polygon_row`]'s columns).
#[must_use]
pub fn polygons_from_rows(old: &[Polygon], rows: &[Vec<String>]) -> Vec<Polygon> {
    from_rows(ListId::MinimapPolygons, old, rows, polygon_row, |r| {
        Polygon {
            name: cell_text(r, 1),
            points: parse_points(&cell_text(r, 2)),
            filled: cell_flag(r, 3),
            map: cell_u32(r, 4),
            colour: cell_colour(r, 5, 0xA0FF_FFFF),
            visible: cell_flag(r, 0),
            draw_on_terrain: cell_flag(r, 6),
        }
    })
}

/// `SaveMarkers`: the file's text (GWToolbox's members; the colour
/// `"0xAARRGGBB"`, which [`parse_colour`] reads back).
#[must_use]
pub fn to_json(s: &Shapes) -> String {
    use crate::qol::builds::save::{Out, text};
    let (colours, [line_nums, marker_nums, poly_nums]) = json_texts(s);
    let mut colour = colours.iter();
    let mut next_colour = || Out::Str(colour.next().map_or("0x00000000", String::as_str));
    let lines = s
        .lines
        .iter()
        .zip(&line_nums)
        .map(|(l, n)| {
            let at = |i: usize| Out::Raw(n.get(i).map_or("0", String::as_str));
            Out::Object(vec![
                ("name", Out::Str(&l.name)),
                ("x1", at(0)),
                ("y1", at(1)),
                ("x2", at(2)),
                ("y2", at(3)),
                ("color", next_colour()),
                ("map", Out::Num(u64::from(l.map))),
                ("visible", Out::Bool(l.visible)),
                ("draw_on_terrain", Out::Bool(l.draw_on_terrain)),
                (
                    "width",
                    Out::Object(vec![
                        ("value", at(4)),
                        ("in_gwinches", Out::Bool(l.width.in_gwinches)),
                    ]),
                ),
            ])
        })
        .collect();
    let markers = s
        .markers
        .iter()
        .zip(&marker_nums)
        .map(|(m, n)| {
            let at = |i: usize| Out::Raw(n.get(i).map_or("0", String::as_str));
            Out::Object(vec![
                ("name", Out::Str(&m.name)),
                ("x", at(0)),
                ("y", at(1)),
                ("size", at(2)),
                (
                    "shape",
                    Out::Num(u64::from(m.shape == MarkerShape::FullCircle)),
                ),
                ("color", next_colour()),
                ("map", Out::Num(u64::from(m.map))),
                ("visible", Out::Bool(m.visible)),
                ("draw_on_terrain", Out::Bool(m.draw_on_terrain)),
            ])
        })
        .collect();
    let polygons = s
        .polygons
        .iter()
        .zip(&poly_nums)
        .map(|(p, n)| {
            let points = n
                .chunks(2)
                .map(|xy| {
                    let at = |i: usize| Out::Raw(xy.get(i).map_or("0", String::as_str));
                    Out::Object(vec![("x", at(0)), ("y", at(1))])
                })
                .collect();
            Out::Object(vec![
                ("name", Out::Str(&p.name)),
                ("points", Out::Array(points)),
                ("color", next_colour()),
                ("map", Out::Num(u64::from(p.map))),
                ("visible", Out::Bool(p.visible)),
                ("draw_on_terrain", Out::Bool(p.draw_on_terrain)),
                ("filled", Out::Bool(p.filled)),
            ])
        })
        .collect();
    text(&Out::Object(vec![
        ("lines", Out::Array(lines)),
        ("markers", Out::Array(markers)),
        ("polygons", Out::Array(polygons)),
    ]))
}

/// [`to_json`]'s texts: every shape's colour (lines, markers, then
/// polygons) and the numbers of each line, marker and polygon.
fn json_texts(s: &Shapes) -> (Vec<String>, [Vec<Vec<String>>; 3]) {
    let colours: Vec<String> = s
        .lines
        .iter()
        .map(|l| l.colour)
        .chain(s.markers.iter().map(|m| m.colour))
        .chain(s.polygons.iter().map(|p| p.colour))
        .map(|c| format!("0x{c:08X}"))
        .collect();
    let floats = |v: &[f32]| -> Vec<String> { v.iter().map(|x| format!("{x}")).collect() };
    let line_nums: Vec<Vec<String>> = s
        .lines
        .iter()
        .map(|l| floats(&[l.p1[0], l.p1[1], l.p2[0], l.p2[1], l.width.value]))
        .collect();
    let marker_nums: Vec<Vec<String>> = s
        .markers
        .iter()
        .map(|m| floats(&[m.pos[0], m.pos[1], m.size]))
        .collect();
    let poly_nums: Vec<Vec<String>> = s
        .polygons
        .iter()
        .map(|p| p.points.iter().flat_map(|q| floats(q)).collect())
        .collect();
    (colours, [line_nums, marker_nums, poly_nums])
}

impl Shapes {
    /// `CustomRenderer::Render` on the minimap (the compass) for map
    /// `map_id` (`doa_outpost`: nothing): polygons, markers (circles of their
    /// size), then lines, as polylines in game units with their ARGB;
    /// `fallback` a marker's colour when its own has no alpha.
    #[must_use]
    pub fn minimap_lines(
        &self,
        map_id: u32,
        doa_outpost: bool,
        fallback: u32,
    ) -> Vec<(Vec<[f32; 2]>, u32)> {
        if doa_outpost {
            return Vec::new();
        }
        let here = |map: u32| map == 0 || map == map_id;
        let mut out = Vec::new();
        for p in self.polygons.iter().filter(|p| p.visible && here(p.map)) {
            if p.points.len() < if p.filled { 3 } else { 2 } {
                continue;
            }
            let mut points = p.points.clone();
            if p.filled {
                points.extend(p.points.first().copied());
            }
            out.push((points, p.colour));
        }
        for m in self.markers.iter().filter(|m| m.visible && here(m.map)) {
            out.push((
                super::compass::ranges::circle(m.pos, m.size),
                marker_colour(m.colour, fallback),
            ));
        }
        out.extend(
            self.lines
                .iter()
                .filter(|l| l.visible && here(l.map))
                .map(|l| (vec![l.p1, l.p2], l.colour)),
        );
        out
    }

    /// `EnqueueMinimapLines`: the visible lines of map `map_id` as
    /// mission-map polylines (game units, ARGB).
    #[must_use]
    pub fn mission_lines(&self, map_id: u32) -> Vec<(Vec<[f32; 2]>, u32)> {
        self.lines
            .iter()
            .filter(|l| l.visible && l.map == map_id)
            .map(|l| (vec![l.p1, l.p2], l.colour))
            .collect()
    }

    /// The world map's "Show toolbox minimap lines" (`WorldMapWidget::Draw`):
    /// the visible lines of map `map_id` (game units), each its own
    /// [`Line::width`] wide.
    #[must_use]
    pub fn world_lines(&self, map_id: u32) -> Vec<crate::maps::overlay::OverlayPrim> {
        use crate::maps::overlay::{OverlayPrim, Polyline, Space};
        self.lines
            .iter()
            .filter(|l| l.visible && l.map == map_id)
            .map(|l| {
                OverlayPrim::Polyline(Polyline {
                    points: vec![l.p1, l.p2],
                    planes: Vec::new(),
                    space: Space::Game,
                    width: l.width,
                    rgba: l.colour,
                })
            })
            .collect()
    }
}

#[cfg(test)]
mod tests {
    use super::{MARKER_FALLBACK_COLOUR, MarkerShape, parse, parse_colour, parse_points};
    use crate::qol::builds::json::Value;

    /// A points cell's pair with an infinite or NaN number is dropped, and a
    /// `Markers.json` number too large for an `f32` reads as the default 0.
    /// **Fails if** they pass through (an infinite line end makes the ground
    /// drape cut it into about 4·10⁹ steps).
    #[test]
    fn non_finite_coordinates_are_refused() {
        assert_eq!(
            parse_points("1,2;inf,0;0,NaN;-inf,1;1e30,4"),
            vec![[1.0, 2.0], [1.0e30, 4.0]]
        );
        let s = parse(r#"{"lines":[{"x1":1e300,"y1":2,"x2":3,"y2":4}]}"#).expect("json");
        assert_eq!(s.lines[0].p1, [0.0, 2.0]);
    }

    /// A file as glaze writes it, with members missing: the defaults fill
    /// them; the mission map gets the visible lines of the map only.
    /// Fails when the `map` filter is dropped.
    #[test]
    fn a_markers_file_reads_with_its_defaults() {
        let text = r#"{"lines":[{"name":"a","x1":1,"y1":2,"x2":3,"y2":4,"color":"0xFF00FF00","map":7},
            {"x1":5,"map":7,"visible":false},{"map":8}],
          "markers":[{"x":10,"y":20,"size":300,"shape":1,"map":7}],
          "polygons":[{"points":[{"x":1,"y":1},{"x":2,"y":2}],"filled":true}]}"#;
        let s = parse(text).expect("json");
        assert_eq!(s.lines.len(), 3);
        assert_eq!(s.lines[0].colour, 0xFF00_FF00);
        assert_eq!(s.lines[1].colour, 0xFFFF_FFFF, "Line's default");
        assert_eq!(s.lines[2].name, "line");
        assert_eq!(s.markers[0].shape, MarkerShape::FullCircle);
        assert_eq!(s.markers[0].colour, 0x00FF_FFFF, "Marker's default");
        assert_eq!(s.polygons[0].points.len(), 2);
        assert_eq!(s.polygons[0].colour, 0xA0FF_FFFF);
        assert!(s.polygons[0].filled);
        let m = s.mission_lines(7);
        assert_eq!(m, vec![(vec![[1.0, 2.0], [3.0, 4.0]], 0xFF00_FF00)]);
        // The minimap pass: map 7 takes the marker (no alpha: the
        // fallback colour) and the visible map-7 line; the filled polygon
        // has 2 points (filled needs 3); a DoA outpost takes nothing.
        let mm = s.minimap_lines(7, false, MARKER_FALLBACK_COLOUR);
        assert_eq!(mm.len(), 2);
        assert_eq!(mm[0].1, MARKER_FALLBACK_COLOUR);
        // The row's colour replaces the fallback; a line keeps its own.
        let red = s.minimap_lines(7, false, 0xFFFF_0000);
        assert_eq!(red[0].1, 0xFFFF_0000);
        assert_eq!(red[1].1, 0xFF00_FF00);
        assert_eq!(mm[0].0.first(), Some(&[310.0, 20.0]));
        assert_eq!(mm[1], (vec![[1.0, 2.0], [3.0, 4.0]], 0xFF00_FF00));
        assert_eq!(
            s.minimap_lines(7, true, MARKER_FALLBACK_COLOUR),
            Vec::<(Vec<[f32; 2]>, u32)>::new()
        );
        // A third point: the polygon (map 0, any map) draws closed.
        // Fails when map 0 is not "any".
        let mut s3 = s.clone();
        s3.polygons[0].points.push([3.0, 1.0]);
        let mm3 = s3.minimap_lines(7, false, MARKER_FALLBACK_COLOUR);
        assert_eq!(mm3.len(), 3);
        assert_eq!(mm3[0].0.len(), 4, "closed");
    }

    /// `strtoul(…, 16)`: `0x` optional, trailing junk ignored, nothing
    /// numeric keeps the default.
    #[test]
    fn a_colour_reads_as_strtoul_does() {
        let s = |t: &str| Value::String(t.to_owned());
        assert_eq!(parse_colour(Some(&s("0xA0FFFFFF")), 0), 0xA0FF_FFFF);
        assert_eq!(parse_colour(Some(&s("ff00zz")), 0), 0xFF00);
        assert_eq!(parse_colour(Some(&s("zz")), 5), 5);
        assert_eq!(parse_colour(None, 5), 5);
    }

    /// A file read, its rows edited and written,
    /// reads back with the edit; an untouched row keeps its fractional
    /// coordinates; polygons pass through. Fails when every row is rebuilt from
    /// its cells (the fraction is lost).
    #[test]
    fn edited_rows_write_back_as_a_markers_file() {
        use super::{
            LineWidth, line_rows, lines_from_rows, marker_rows, markers_from_rows, to_json,
        };
        let text = r#"{"lines":[{"name":"a","x1":1.5,"y1":2,"x2":3,"y2":4,"color":"0xFF00FF00","map":7,
          "width":{"value":2.5,"in_gwinches":true}}],
          "markers":[{"name":"m","x":10,"y":20,"size":300,"shape":1,"map":7}],
          "polygons":[{"points":[{"x":1,"y":1},{"x":2,"y":2},{"x":3,"y":1}],"filled":true}]}"#;
        let s = parse(text).expect("json");
        let mut rows = line_rows(&s);
        rows.push(vec![
            "1".into(),
            "new".into(),
            "5".into(),
            "6".into(),
            "7".into(),
            "8".into(),
            "0".into(),
            "#FF0000FF".into(),
            "3".into(),
            "0".into(),
            "0".into(),
        ]);
        let mut out = s.clone();
        out.lines = lines_from_rows(&s.lines, &rows);
        out.markers = markers_from_rows(&s.markers, &marker_rows(&s));
        let back = parse(&to_json(&out)).expect("written json");
        assert_eq!(back.lines.len(), 2);
        assert!((back.lines[0].p1[0] - 1.5).abs() < 1e-6, "kept as read");
        assert_eq!(back.lines[1].name, "new");
        assert_eq!(back.lines[1].colour, 0xFFFF_0000, "#RRGGBBAA is ARGB");
        // The `width` member both ways; a line without one is one pixel.
        assert_eq!(back.lines[0].width, LineWidth::gwinches(2.5));
        assert_eq!(back.lines[1].width, LineWidth::gwinches(3.0));
        assert_eq!(s.lines[0].width, LineWidth::gwinches(2.5));
        let bare = parse(r#"{"lines":[{"map":7}]}"#).expect("json");
        assert_eq!(bare.lines[0].width, LineWidth::pixels(1.0));
        let written = to_json(&s);
        assert!(written.contains(r#""value": 2.5"#) && written.contains(r#""in_gwinches": true"#));
        let world = back.world_lines(7);
        assert_eq!(world.len(), 1, "the new row is map 0's");
        assert_eq!(
            world[0].polyline().map(|l| l.width),
            Some(LineWidth::gwinches(2.5))
        );
        assert_eq!(back.world_lines(8), Vec::new());
        assert_eq!(back.markers[0].shape, MarkerShape::FullCircle);
        assert_eq!(back.polygons[0].points.len(), 3);
        assert!(back.polygons[0].filled);
    }

    /// A polygon's row shows its points as one cell; an
    /// edited cell reads back (a pair that is not two numbers skipped), an
    /// untouched row keeps the polygon as read. Fails when `parse_points` fails
    /// the whole cell on one bad pair.
    #[test]
    fn polygon_rows_edit_their_points() {
        use super::{points_text, polygon_rows, polygons_from_rows};
        let text =
            r#"{"polygons":[{"points":[{"x":1.5,"y":1},{"x":2,"y":2}],"filled":true,"map":7}]}"#;
        let s = parse(text).expect("json");
        let rows = polygon_rows(&s);
        assert_eq!(rows[0][2], points_text(&s.polygons[0].points));
        assert_eq!(rows[0][2], "2,1;2,2");
        let kept = polygons_from_rows(&s.polygons, &rows);
        assert!((kept[0].points[0][0] - 1.5).abs() < 1e-6, "kept as read");
        let mut edited = rows.clone();
        edited[0][2] = "0,0; 10,0;x,1;10,10".into();
        let got = polygons_from_rows(&s.polygons, &edited);
        assert_eq!(got[0].points, [[0.0, 0.0], [10.0, 0.0], [10.0, 10.0]]);
        assert!(got[0].filled);
        assert_eq!(got[0].map, 7);
    }

    /// An edit of one shape leaves the others as read: a polygon whose points
    /// are past 512 characters, a line thinner than its cell can say.
    /// **Fails if** the points cell is cut, or an old row is compared before
    /// it is cleaned.
    #[test]
    fn an_edit_leaves_the_other_shapes_as_read() {
        use super::{
            Line, LineWidth, Polygon, line_rows, lines_from_rows, polygon_rows, polygons_from_rows,
        };
        use crate::qol::lists::{ListId, normalise};
        let polygon = |points: u16| Polygon {
            name: "p".into(),
            points: (0..points)
                .map(|i| [f32::from(i) + 10_000.25, -20_000.25])
                .collect(),
            colour: 0xFFFF_0000,
            map: 7,
            visible: true,
            draw_on_terrain: false,
            filled: false,
        };
        let line = |name: &str, width: f32| Line {
            name: name.into(),
            p1: [1.5, 2.5],
            p2: [3.5, 4.5],
            colour: 0xFFFF_0000,
            map: 7,
            visible: true,
            draw_on_terrain: false,
            width: LineWidth::pixels(width),
        };
        let s = super::Shapes {
            lines: vec![line("a", 1.0), line("b", 0.3)],
            markers: Vec::new(),
            polygons: vec![polygon(3), polygon(1800)],
        };
        let mut rows = normalise(ListId::MinimapPolygons, polygon_rows(&s));
        assert!(rows[1][2].len() > 512, "the cell shows every point");
        rows[0][0] = "0".into();
        let polygons = polygons_from_rows(&s.polygons, &rows);
        assert!(!polygons[0].visible);
        assert_eq!(polygons[1], s.polygons[1]);
        let mut rows = normalise(ListId::MinimapLines, line_rows(&s));
        rows[0][0] = "0".into();
        let lines = lines_from_rows(&s.lines, &rows);
        assert!(!lines[0].visible);
        assert_eq!(lines[1], s.lines[1]);
    }
}
