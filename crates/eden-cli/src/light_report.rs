//! The lights of the night in the bug report and the triage capture
//! (`crate::triage`): every light of the grabbed frame, drawn or left out,
//! what gives it, where it is, and which reach the marked spot. Read only when
//! a report is made. No names of players or characters.

use eden_client::day_night::lights::{KnownLight, LightSettings, Origin};
use eden_math::v3::{add, cross, dot, length, normalize, scale, sub};

use crate::map_load::clock::MapClock;
use crate::map_load::content::MapContent;

/// The most lights listed: as many as a frame draws at most.
const MAX_ROWS: usize = 32;

/// The lights of one frame, and what gives each.
#[derive(Debug)]
pub(crate) struct FrameLights {
    /// `None`: nothing gives light.
    lit: Option<(LightSettings, f32)>,
    lights: Vec<(KnownLight, String)>,
    /// What glows on the screen lights the world, too.
    screen: bool,
}

impl FrameLights {
    /// Those of the last frame.
    pub(crate) fn now(clock: &MapClock, content: &MapContent) -> Self {
        let known = clock.lights.known();
        let (lit, lights) = known.map_or((None, Vec::new()), |(settings, night, lights)| {
            (Some((settings, night)), lights)
        });
        let source = |light: &KnownLight| {
            let agent = |key: u64| content.agents.light_source(u32::try_from(key).unwrap_or(0));
            let of_agent = |key: u64| agent(key >> 32);
            match light.origin {
                Origin::Effect(id) | Origin::Sparks(id) => agent(id),
                Origin::Carried(key) => of_agent(key),
                Origin::Glow(key) if !light.light.fixed => of_agent(key),
                of_the_map => {
                    let position = light.light.position;
                    clock
                        .props
                        .light_source(&content.props, of_the_map, position)
                }
            }
        };
        Self {
            lit,
            lights: lights.into_iter().map(|l| (l, source(&l))).collect(),
            screen: clock.day.screen_light(),
        }
    }

    /// The lights that are listed, each with its rank: if they are too many,
    /// those that reach `spot` before the others.
    fn listed(&self, spot: Option<[f32; 3]>) -> Vec<(usize, &(KnownLight, String))> {
        let away = |(known, _): &(KnownLight, String)| {
            let light = &known.light;
            !spot.is_some_and(|spot| length(sub(light.position, spot)) < light.radius)
        };
        let mut rows: Vec<_> = (1..).zip(&self.lights).collect();
        rows.sort_by_key(|&(_, light)| away(light));
        rows.truncate(MAX_ROWS);
        rows.sort_by_key(|&(rank, _)| rank);
        rows
    }

    /// The report's lines, for a camera at `eye` that looks at `focus`, and
    /// the marked `spot`.
    pub(crate) fn lines(
        &self,
        (eye, focus): ([f32; 3], [f32; 3]),
        spot: Option<[f32; 3]>,
    ) -> Vec<String> {
        let on = |on: bool| if on { "on" } else { "off" };
        let Some((settings, night)) = self.lit else {
            let screen = on(self.screen);
            return vec![format!(
                "none: no Day and Night here, or its lights are off; light of the screen {screen}"
            )];
        };
        let drawn = self.lights.iter().filter(|(light, _)| light.drawn).count();
        let left = self.lights.len().saturating_sub(drawn);
        let mut out = vec![
            format!(
                "night {night:.2}; {drawn} drawn, {left} left out, {} places; strength {:.2}, \
                 reach {:.0}; of effects {}, of glowing things {}; shadows in all of them {}; \
                 light of the screen {}",
                settings.count,
                settings.intensity,
                settings.reach,
                on(settings.effects),
                on(settings.glowing),
                on(settings.shadows),
                on(self.screen)
            ),
            spot.map_or_else(
                || "the marked spot: its place is not known".to_owned(),
                |[x, y, z]| format!("the marked spot: ({x:.0}, {y:.0}, {z:.0})"),
            ),
        ];
        let ahead = normalize(sub(focus, eye));
        // The game's up is -Z.
        let right = normalize(cross([0.0, 0.0, -1.0], ahead));
        let up = cross(ahead, right);
        for (rank, (known, source)) in self.listed(spot) {
            let light = &known.light;
            let ([x, y, z], [red, green, blue]) = (light.position, light.colour);
            let to = sub(light.position, eye);
            let near = spot.map_or_else(String::new, |spot| {
                let apart = length(sub(light.position, spot));
                let reaches = if apart < light.radius {
                    "REACHES the spot"
                } else {
                    "does not reach the spot"
                };
                format!("; {apart:.0} from the spot, {reaches}")
            });
            out.push(format!(
                "{rank:3} {} {}: {source}; at ({x:.0}, {y:.0}, {z:.0}), seen {:.0} right, {:.0} \
                 up, {:.0} ahead; colour {red:.2} {green:.2} {blue:.2}, strength {:.2}, reach \
                 {:.0}, size {:.0}, {:.0}% in, {}{near}",
                if known.drawn { "drawn" } else { "LEFT OUT" },
                kind(known),
                dot(to, right),
                dot(to, up),
                dot(to, ahead),
                light.gain,
                light.radius,
                light.size,
                light.share * 100.0,
                if known.drawn && settings.shadows {
                    "casts shadows"
                } else {
                    "no shadow"
                },
            ));
        }
        if let Some(more) = self
            .lights
            .len()
            .checked_sub(MAX_ROWS)
            .filter(|&more| more > 0)
        {
            out.push(format!("... and {more} more"));
        }
        out
    }
}

/// What kind of light `known` is.
const fn kind(known: &KnownLight) -> &'static str {
    match known.origin {
        Origin::Place | Origin::Burner(_) if known.flickers => "fire",
        Origin::Place | Origin::Burner(_) => "coloured glow of the map",
        Origin::Carried(_) => "carried fire",
        Origin::Glow(_) if known.light.fixed => "glowing part of the map",
        Origin::Glow(_) => "glowing thing",
        Origin::Effect(_) => "effect",
        Origin::Sparks(_) => "sparks of an effect",
    }
}

/// How far along the unit `dir` a ray `from` a point over the ground goes
/// under it; `ground`: its height at a place. The marked spot of a frame whose
/// depth is gone.
pub(crate) fn ground_ahead(
    from: [f32; 3],
    dir: [f32; 3],
    ground: impl Fn([f32; 2]) -> Option<f32>,
) -> Option<f32> {
    /// A grid cell of the ground is 96 wide.
    const STEP: f32 = 48.0;
    const STEPS: u16 = 400;
    let under = |t: f32| {
        let [x, y, z] = add(from, scale(dir, t));
        // Z points down.
        ground([x, y]).is_some_and(|height| z >= height)
    };
    if under(0.0) {
        return None;
    }
    let mut far = (1..=STEPS)
        .map(|step| f32::from(step) * STEP)
        .find(|&t| under(t))?;
    let mut near = far - STEP;
    for _ in 0..8 {
        let middle = f32::midpoint(near, far);
        if under(middle) {
            far = middle;
        } else {
            near = middle;
        }
    }
    Some(far)
}

#[cfg(test)]
mod tests {
    use super::*;
    use eden_client::day_night::lights::PointLight;

    fn known(origin: Origin, x: f32, drawn: bool) -> (KnownLight, String) {
        let light = PointLight {
            position: [x, 0.0, -100.0],
            radius: 300.0,
            colour: [1.0, 0.5, 0.2],
            gain: 1.5,
            wrap: 0.4,
            fixed: true,
            share: 1.0,
            size: 20.0,
            narrow: false,
        };
        let known = KnownLight {
            origin,
            flickers: origin == Origin::Place,
            drawn,
            light,
        };
        (known, "model 7 (0x7), prop 3".to_owned())
    }

    fn frame(lights: Vec<(KnownLight, String)>) -> FrameLights {
        FrameLights {
            lit: Some((LightSettings::default(), 1.0)),
            lights,
            screen: true,
        }
    }

    const CAMERA: ([f32; 3], [f32; 3]) = ([0.0, 0.0, -100.0], [100.0, 0.0, -100.0]);

    /// Each light says what it is, whether it is drawn, where it is from the
    /// camera and whether it reaches the spot; past the cap they are counted.
    ///
    /// Fails when `drawn` is not asked, the reach is not compared, or there is
    /// no cap.
    #[test]
    fn the_lines_say_which_lights_reach_the_spot() {
        let frame_of = frame(vec![
            known(Origin::Place, 400.0, true),
            known(Origin::Glow(4), 900.0, false),
        ]);
        let lines = frame_of.lines(CAMERA, Some([600.0, 0.0, -100.0]));
        assert!(
            lines[0].starts_with("night 1.00; 1 drawn, 1 left out, 16 places;"),
            "{lines:#?}"
        );
        assert!(lines[0].ends_with("light of the screen on"), "{lines:#?}");
        assert!(lines[2].starts_with("  1 drawn fire: model 7 (0x7), prop 3; at (400, 0, -100)"));
        assert!(lines[2].contains("0 right, 0 up, 400 ahead"), "{lines:#?}");
        assert!(lines[2].ends_with("200 from the spot, REACHES the spot"));
        assert!(lines[3].starts_with("  2 LEFT OUT glowing part of the map:"));
        assert!(lines[3].ends_with("300 from the spot, does not reach the spot"));
        let without = frame_of.lines(CAMERA, None);
        assert!(!without[2].contains("the spot"), "{without:#?}");

        let many = frame(vec![known(Origin::Place, 400.0, true); 70]).lines(CAMERA, None);
        assert_eq!(many.len(), 2 + 32 + 1);
        assert_eq!(many.last().map(String::as_str), Some("... and 38 more"));
    }

    /// Right and up are those of the picture: of a light in its upper right
    /// quarter both are positive.
    ///
    /// Fails when the sides of `cross` are changed.
    #[test]
    fn right_and_up_are_the_pictures() {
        let (eye, target) = ([10.0, 20.0, -300.0], [500.0, 700.0, -200.0]);
        let view = eden_render::camera::PickView {
            eye,
            target,
            up: crate::run_env::MAP_GAME_UP,
            fov_y_radians: 1.0,
            aspect: 2.0,
            near: 1.0,
            far: 10_000.0,
        };
        let pixel = [900.0, 100.0];
        let (_, dir) = eden_render::camera::view_ray(&view, pixel, [1000.0, 500.0]).expect("a ray");
        let (mut light, source) = known(Origin::Place, 0.0, true);
        light.light.position = add(eye, scale(dir, 1000.0));
        let lines = frame(vec![(light, source)]).lines((eye, target), None);
        let seen = lines[2].split("seen ").nth(1).expect("where it is seen");
        let mut numbers = seen.split(' ').filter_map(|word| word.parse::<f32>().ok());
        let (right, up) = (numbers.next(), numbers.next());
        assert!(right > Some(100.0) && up > Some(100.0), "{seen}");
    }

    /// Of too many, one left out that reaches the spot is still listed.
    ///
    /// Fails when only the first ones are taken.
    #[test]
    fn what_reaches_the_spot_is_never_cut() {
        let mut lights = vec![known(Origin::Place, 400.0, true); 40];
        lights.push(known(Origin::Place, 2_000.0, false));
        let lines = frame(lights).lines(CAMERA, Some([2_100.0, 0.0, -100.0]));
        assert!(lines[33].starts_with(" 41 LEFT OUT"), "{lines:#?}");
        assert!(lines[32].starts_with(" 31 drawn"), "{lines:#?}");
    }

    /// Without a day, or with the lights off, the report says so.
    #[test]
    fn without_lights_the_report_says_why() {
        let none = FrameLights {
            lit: None,
            ..frame(Vec::new())
        };
        let lines = none.lines(CAMERA, None);
        assert_eq!(lines.len(), 1);
        assert!(lines[0].starts_with("none: no Day and Night here"));
    }

    /// A mark on bare ground is where the ray meets it.
    ///
    /// Fails without the halving after the step.
    #[test]
    fn a_ray_finds_the_ground() {
        let slope = |[x, _]: [f32; 2]| (x < 5_000.0).then_some(0.0);
        let down = normalize([1.0, 0.0, 1.0]);
        let t = ground_ahead([0.0, 0.0, -500.0], down, slope).expect("the ground");
        assert!((t - 500.0 * 2.0_f32.sqrt()).abs() < 1.0, "{t}");
        assert_eq!(
            ground_ahead([0.0, 0.0, -500.0], [1.0, 0.0, 0.0], slope),
            None
        );
        assert_eq!(
            ground_ahead([0.0, 0.0, 10.0], down, slope),
            None,
            "under it"
        );
    }
}
