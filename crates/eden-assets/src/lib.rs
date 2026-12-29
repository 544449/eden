//! Parsers for the client's asset formats: textures, models, animation,
//! materials, maps, fonts and the rest, each producing a renderer-neutral
//! representation. Must never depend on vulkano.

pub mod animation;
pub mod composite;
pub mod font;
pub mod forms;
pub mod map;
pub mod material;
pub mod model;
pub mod particles;
pub mod pregame;
pub mod service_form;
pub mod sound;
pub mod texmod;
pub mod texture;
