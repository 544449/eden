//! One loaded map's content, as owned data a renderer can draw.
//!
//! [`memo`] fetches the map file once per load for every part below. [`geometry`] is the terrain
//! heightfield and the placed props, [`textures`] the terrain's tile array and UVs and [`shiny`]
//! its additive shiny pass; [`lights`] are the placed point lights, [`water`] and [`shore`] the
//! sea and its foam ribbons, [`wind`] the one wind force cloth and clouds read, and [`vis`] the
//! terrain horizon cull. [`sky`] is the sky, haze and post grey, [`foliage`] the scattered plants,
//! [`path`] the navmesh, [`sound`] the sound regions and [`starts`] the authored start points.
//! [`files`] pairs map ids with map files and [`sweep`] lists a retail archive's maps for the
//! explorer. [`detail`] is the client's maximum detail preference the sky and the plants read.

pub mod detail;
pub mod files;
pub mod foliage;
pub mod geometry;
pub mod lights;
pub mod memo;
pub mod path;
pub mod shiny;
pub mod shore;
pub mod sky;
pub mod sound;
pub mod starts;
pub mod sweep;
pub mod textures;
pub mod vis;
pub mod water;
pub mod wind;
