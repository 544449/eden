//! Acoustic propagation primitives: a 3D ray tracer for direct paths, reflections, muffling and
//! room reverb. The core of `bevy-raytraced-audio` without its 2D half, its Bevy adapters, its
//! sample processing and its head-related filters (`vendor/README.md`).

mod acoustic_material;
mod band_absorption;
mod band_energy;
mod band_gain;
mod bvh;
mod cache_statistics;
mod emitter3d;
mod geometry_error;
mod listener3d;
mod math3d;
mod point3;
mod ray_trace;
mod ray_tracer3d;
mod reflection_path3d;
mod reflection_surface_index;
mod response;
mod scene3d;
mod solver_point3d;
mod triangle3d;

pub use self::acoustic_material::AcousticMaterial;
pub use self::band_absorption::BandAbsorption;
pub use self::band_energy::BandEnergy;
pub use self::band_gain::BandGain;
pub use self::cache_statistics::{TraceCacheStatistics, TraceScheduleStatistics};
pub use self::emitter3d::Emitter3d;
pub use self::geometry_error::GeometryError;
pub use self::listener3d::Listener3d;
pub use self::point3::Point3;
pub use self::ray_trace::{
    COHERENT_TRACE_MOTION_M, MuffleFilter, RayKind, RayTraceSettings, ReverbEstimate,
    SPEED_OF_SOUND_M_PER_S, SourceRayResponse, TraceResume, TraceStep, frame_ray_budget,
    muffle_strength,
};
pub use self::ray_tracer3d::{ListenerTrace3d, RaySegment3d};
pub use self::reflection_path3d::ReflectionPath3d;
pub use self::reflection_surface_index::ReflectionSurfaceIndex;
pub use self::response::{AcousticResponse, PathResponse};
pub use self::scene3d::AcousticScene3d;
pub use self::solver_point3d::SolverPoint3d;
pub use self::triangle3d::Triangle3d;
