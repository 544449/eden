//! A map's placed props beyond their baked geometry.
//!
//! [`animation`] poses the props that move or face the camera, [`effects`] runs the particle
//! clouds, lightning and cloth they carry, [`occlusion`] fades the props between the camera and
//! its target, and [`physics`] is a prop's physical side for the explorer. [`index`] lists which
//! maps place a model, and where.

pub mod animation;
pub mod effects;
pub mod index;
pub mod occlusion;
pub mod physics;
