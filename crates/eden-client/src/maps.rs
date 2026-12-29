//! The map surfaces' models: the compass, the mission map and the world map, and what they
//! share.
//!
//! [`compass`] is the compass's own model, [`mission_map`] the mission map's and [`world_map`]
//! the world map's (its tile layers and tables serve the mission map too). [`transform`]
//! holds the coordinate frames every surface draws in and the transforms between them;
//! [`cartography`] is the exploration grid (fog of war) the surfaces draw with, and
//! [`cartographer`] the GWToolbox widget that reads it.
//! [`pathing_overlay`] and [`vanquish_overlay`] are drawn on every surface; [`overlay`] is the
//! mods' primitive list projected onto each, and [`marker`] the custom map marker the world map
//! places and the quest route follows. [`dots`] (the agent dot passes) and [`canvas`] (strokes
//! and pings) serve the compass and the mission map; [`shapes`] are GWToolbox's user shapes
//! (`Markers.json`), drawn on the compass and the mission map, and [`ground_shapes`] the ones
//! drawn on the ground. [`cursor`] is the world map's and the mission map's cursor art, and
//! [`clouds`] the world map's detail and cloud quads (the mission map draws the detail too).

pub mod canvas;
pub mod cartographer;
pub mod cartography;
pub mod clouds;
pub mod compass;
pub mod cursor;
pub mod dots;
pub mod ground_shapes;
pub mod line_width;
pub mod marker;
pub mod mission_map;
pub mod overlay;
pub mod pathing_overlay;
pub mod shapes;
pub mod transform;
pub mod vanquish_overlay;
pub mod world_map;
