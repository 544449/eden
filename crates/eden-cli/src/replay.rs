//! The recorded-capture viewer: what a `.pkt.txt` replay asks the map viewer
//! to show.
//!
//! `eden_link::transcript::replay_log` turns a capture into one
//! [`Instance`](eden_link::transcript::Instance) per `405 LoadMap`, each
//! carrying an archive map file id and a spawn point. Both are exactly what
//! the map path in `map_load` already takes, so **there is no adapter here and
//! no second loader**: this module decides *where the camera opens* and *which
//! leg is on screen*, and nothing else.
//!
//! # What is driven by the capture, and what is not
//!
//! Stated here because a viewer that looks right for the wrong reason is worse
//! than one that looks wrong:
//!
//! | on screen | source |
//! |---|---|
//! | which map is drawn | **the capture** — `405`'s map file id, per leg |
//! | where the camera opens | **the capture** — `405`'s spawn point, per leg; over the map's middle when there is none, see [`opening_orbit`] |
//! | the ground height under the camera | the map's own heightfield, sampled at the capture's spawn |
//! | how far the camera stands off | [`SPAWN_ARM`], **Eden's number**, on both arms |
//! | the opening yaw and pitch | `map_controls`, Eden's numbers |
//! | agents at the spawn | **nothing** — none is drawn, and none is stubbed |
//!
//! # No agent is drawn, and that absence is deliberate
//!
//! `87`/`89` are still `fields_known: false`, so a spawn marker here would be a
//! shape Eden invented standing where the client would put a character. The leg
//! strip reports the `32 Create` count instead, which is a number the capture
//! actually carries.

use eden_render::controls::{ControlError, Orbit};

use crate::map_controls::{OPENING_PITCH, OPENING_YAW, map_basis};

/// How far the camera stands off a spawn point, in game world units.
///
/// **Eden's number, and not a reading of the client.** GWToolbox++ carries camera
/// distances for fog (the view distance), LOD and shadow fitting — **none of them
/// the player camera's arm**, which is the quantity this is. So it is chosen, and
/// it is chosen in the unit the terrain is measured in:
/// `map_content::geometry::COLUMN_STEP` is one 96-unit cell, and this is sixteen of
/// them. The view plane through the focus is `2 · 1536 · tan(FOV_Y / 2)` ≈ 1,413
/// units (about fifteen cells) tall at [`FOV_Y`](crate::map_controls::FOV_Y), the
/// game camera's angle. It was chosen under Eden's former 30° (about nine cells)
/// and kept when the angle changed: it is a starting distance, and the wider angle
/// only shows more ground from it.
///
/// It is a **standoff, not a claim**: the wheel and the drag move it the
/// moment the window opens.
pub(crate) const SPAWN_ARM: f32 = 1536.0;

/// One instance the capture drove, reduced to what the viewer shows.
///
/// **A `Leg` is the whole of what this viewer takes from the replay**: a map
/// file id, a spawn point, and a count. Everything else the capture produced
/// stays in `eden-link`.
#[derive(Clone, Copy, PartialEq, Debug)]
pub(crate) struct Leg {
    /// `405 LoadMap`'s archive map file id. What the map loader is given.
    pub(crate) file_id: u32,
    /// `405 LoadMap`'s spawn point, `(x, y)` in game world space.
    pub(crate) spawn: (f32, f32),
    /// `32 Create` records this instance carried.
    ///
    /// **Reported, never drawn.** No agent is drawable yet, and a marker
    /// standing in for one would be Eden's invention at the client's spawn.
    pub(crate) agent_spawns: u64,
}

/// The legs a capture produced, and which one is on screen.
///
/// **Plural:** a capture can hold several instances.
pub(crate) struct Capture {
    /// In capture order.
    legs: Vec<Leg>,
    /// The leg whose map is drawn, once one has been loaded.
    shown: Option<usize>,
    /// A click held for the next frame, in the two-frame shape `MapList`
    /// documents: the frame that received the click has already been laid out.
    pending: Option<usize>,
    /// `StoC` records the capture held.
    records: u64,
    /// Records repacked and injected into the link.
    injected: u64,
    /// Records dropped for having no field list, and over how many opcodes.
    ///
    /// **Carried so the caption can say it.** A viewer that reported only what
    /// it injected would read as *"the capture drove all of this"*.
    dropped: (u64, usize),
}

impl Capture {
    /// The legs of a finished replay, in capture order.
    pub(crate) fn from_replay(replay: &eden_link::transcript::Replay) -> Self {
        let legs = replay
            .instances
            .iter()
            .map(|instance| Leg {
                file_id: instance.map_load.map_file_id,
                spawn: instance.map_load.spawn(),
                agent_spawns: instance.agent_spawns,
            })
            .collect();
        let counters = &replay.counters;
        Self {
            legs,
            shown: None,
            pending: None,
            records: counters.records,
            injected: counters.injected,
            dropped: (
                counters.dropped.iter().map(|(_, count)| *count).sum(),
                counters.dropped.len(),
            ),
        }
    }

    /// The leg strip's rows: `(index, label)`, in capture order.
    ///
    /// **A function rather than formatting inline in the panel**, because the
    /// index a row carries is the one `select` is called with, and that
    /// mapping is the whole of "the viewer can show both instances". The
    /// drawing around it is a loop over these pairs and nothing else.
    pub(crate) fn rows(&self) -> Vec<(usize, String)> {
        self.legs
            .iter()
            .enumerate()
            .map(|(index, leg)| {
                let (x, y) = leg.spawn;
                (
                    index,
                    format!(
                        "leg {}: map {}, spawn ({x:.2}, {y:.2}), {} agent spawns",
                        index.saturating_add(1),
                        leg.file_id,
                        leg.agent_spawns,
                    ),
                )
            })
            .collect()
    }

    /// What the panel says about the capture as a whole.
    ///
    /// **Says what was dropped, not only what was injected.** `eden-link`'s
    /// filter drops every record on an opcode with no field list, and a caption
    /// that reported the injected count alone would let a viewer claim the
    /// whole capture drove what is on screen.
    pub(crate) fn caption(&self) -> String {
        let (dropped, opcodes) = self.dropped;
        format!(
            "capture: {} StoC records, {} injected, {dropped} dropped over {opcodes} \
             undecodable opcodes",
            self.records, self.injected,
        )
    }

    /// Which leg is drawn, if one is.
    pub(crate) const fn shown(&self) -> Option<usize> {
        self.shown
    }

    /// The leg the viewer opens on: the first the capture loaded.
    pub(crate) fn opening(&self) -> Option<Leg> {
        self.legs.first().copied()
    }

    /// Records a click on one leg, to be acted on next frame.
    ///
    /// An index the capture has no leg for records nothing — a panel and a
    /// capture that disagree is not a reason to panic in a frame.
    pub(crate) fn select(&mut self, index: usize) {
        if index < self.legs.len() {
            self.pending = Some(index);
        }
    }

    /// Takes the click, if there is one, and marks that leg as shown.
    ///
    /// **Marked here rather than by the caller**, so a leg cannot be recorded
    /// as on screen without its content having been asked for.
    pub(crate) fn take_pending(&mut self) -> Option<(usize, Leg)> {
        let index = self.pending.take()?;
        let leg = self.legs.get(index).copied()?;
        self.shown = Some(index);
        Some((index, leg))
    }

    /// Marks a leg as the one on screen, for the leg loaded before the window
    /// opened.
    pub(crate) fn mark_shown(&mut self, index: usize) {
        if index < self.legs.len() {
            self.shown = Some(index);
        }
    }
}

/// Draws the leg strip and records a click for the next frame.
///
/// **Every decision in here is [`Capture`]'s and tested there**: the rows and
/// their indices come from [`Capture::rows`], the caption from
/// [`Capture::caption`], and the click goes to [`Capture::select`], which is what
/// makes this function a loop over pairs rather than a place where the two
/// instances could get confused.
pub(crate) fn show_legs(legs: &mut Capture, ui: &mut egui::Ui) {
    let rows = legs.rows();
    let caption = legs.caption();
    let shown = legs.shown();
    let mut clicked = None;

    egui::Panel::top("replay").show(ui, |ui| {
        ui.heading("Capture");
        if rows.is_empty() {
            ui.label("this capture holds no instance load, so there is no map to show");
        }
        ui.horizontal(|ui| {
            for (index, label) in &rows {
                if ui.selectable_label(shown == Some(*index), label).clicked() {
                    clicked = Some(*index);
                }
            }
        });
        ui.label(caption);
    });

    if let Some(index) = clicked {
        legs.select(index);
    }
}

/// What the environment asked this run to do about a capture.
#[derive(Clone, PartialEq, Eq, Debug)]
pub(crate) enum Request {
    /// Replay the capture at this path.
    Replay(std::path::PathBuf),
    /// No capture named, and none demanded: this is not a replay run.
    NotAsked,
    /// A capture was **demanded and not named**, so the run is refused.
    ///
    /// Falling through to the map browser here would be a green result from a
    /// command that replayed nothing.
    Refused,
}

/// Reads the [`Request`] out of the two environment values.
///
/// **The values are arguments rather than read here**, so this is testable
/// without mutating process-global state under a parallel test runner.
pub(crate) fn request(
    capture: Option<std::ffi::OsString>,
    required: Option<&std::ffi::OsStr>,
) -> Request {
    match capture.filter(|value| !value.is_empty()) {
        Some(path) => Request::Replay(std::path::PathBuf::from(path)),
        None if required.is_some() => Request::Refused,
        None => Request::NotAsked,
    }
}

/// The opening camera for a map: the recorded spawn when there is one, a
/// standing-height view over the middle of the map when there is not.
///
/// # The no-spawn arm does not frame the whole map
///
/// `EDEN_MAP=` carries no spawn, so every map opened by hand takes this arm.
/// Fitting the eye to the scene's bounding sphere (`map_controls::frame_on`)
/// would start the camera far from the map, with zoom orbiting a far-away
/// point. Measured on map `214476`,
/// whose scene box is `[-18432, -21504, -4488.8] .. [21504, 22320.9, 5002]`:
/// **39,936 × 43,825 world units**, a half-diagonal near 30,000, and a framing
/// distance of order **10⁵**.
///
/// Every control in `eden_render::controls` is scaled by that arm —
/// `Tuning::fly_distance_fraction_per_second` is *"half a framing distance per
/// second"*, `map_controls::TRANSLATE_FRACTION_PER_NOTCH` is a tenth of one —
/// so a hundred-thousand-unit arm is not merely a distant view. **It sets the
/// speed of every other gesture**, so a far start and a slow zoom are one fault.
///
/// # Where it opens, and why every number comes from the map
///
/// - **Focus in `x`/`y`: the middle of the scene box.** The map's own centre;
///   nothing is chosen.
/// - **Focus in `z`: `min.z`, the HIGHEST point in the scene.** The game's world up
///   is `−Z`, so the smaller `z` is the higher ground — the same
///   sign `load_map_content` reports as *"the FIRST of those is the higher
///   ground"*. Using the box's mid-altitude instead would be the natural
///   reading and is **wrong in the expensive direction**: a map whose centre
///   stands above its mean would open with the eye *inside* the terrain, which
///   is an empty or garbage frame and reads as a decode fault rather than a
///   camera one.
/// - **Arm: [`SPAWN_ARM`], the same standoff the recorded-spawn arm uses.**
///   These are one quantity — how far a camera stands off a point on the ground
///   — and two constants for it would drift apart.
///
/// At [`OPENING_PITCH`] (0.9 rad) the eye is `1536 · sin(0.9) ≈ 1,203` units
/// above the focus and `1536 · cos(0.9) ≈ 955` units south of it. So the eye
/// clears the tallest thing in the scene by about 1,200 units — **guaranteed,
/// not typical**, since the focus is at the maximum — and the whole rig is two
/// orders of magnitude closer than it was.
///
/// # What this does NOT do
///
/// It does not sample the heightfield. `Ground::position` is right here and
/// would give the true ground altitude under the map's centre, but this
/// function is handed a bounding box and not a terrain, and threading one
/// through is a change in `main.rs`. The box's `min.z` is a real reading of the
/// map rather than a constant, and it errs upward, which is the safe side.
///
/// # Errors
///
/// [`ControlError`] for a pose the orbit refuses — a non-finite bounding box,
/// most of all, which would otherwise put a `NaN` focus into the orbit state.
pub(crate) fn opening_orbit(
    bounds: ([f32; 3], [f32; 3]),
    spawn: Option<[f32; 3]>,
) -> Result<Orbit, ControlError> {
    let at = match spawn {
        Some(at) => at,
        None => above_the_middle(bounds),
    };
    Orbit::new(map_basis()?, at, OPENING_YAW, OPENING_PITCH, SPAWN_ARM)
}

/// The point a map with no spawn opens looking at: its horizontal middle, at
/// the altitude of its highest point.
///
/// Non-finite components are passed straight through rather than repaired, so
/// [`Orbit::new`] refuses them and the caller reports *"no opening camera"* —
/// a substituted zero would be a camera at the world origin for a map that did
/// not decode, which is the failure that gets blamed on the decoder.
fn above_the_middle((min, max): ([f32; 3], [f32; 3])) -> [f32; 3] {
    let axis = |index: usize| {
        (
            min.get(index).copied().unwrap_or(0.0),
            max.get(index).copied().unwrap_or(0.0),
        )
    };
    let (min_x, max_x) = axis(0);
    let (min_y, max_y) = axis(1);
    // `min.z`, not the midpoint: world up is -Z, so this is the top of the box.
    let (top_z, _) = axis(2);
    [
        f32::midpoint(min_x, max_x),
        f32::midpoint(min_y, max_y),
        top_z,
    ]
}

#[cfg(test)]
mod tests;
