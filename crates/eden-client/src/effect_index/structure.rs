//! The Effect viewer inspector's structure of one model file: its particle
//! clouds with their emitters, and its lightning records, as the file
//! stores them (`eden_assets::particles`, `eden_assets::model::lightning_record`).
//! OURS: a read-only summary for the window; nothing here is drawn.

use eden_assets::model::lightning_record::LightningRecord;
use eden_assets::particles::{EmitterShape, ParticleClouds, Range2f};
use eden_store::AssetSource;

/// One emitter of a cloud.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct EmitterInfo {
    /// The skeleton action point it sits on.
    pub action_point: u32,
    /// Its spawn shape.
    pub shape: EmitterShape,
    /// Seconds between spawns (rate = 1 / period).
    pub period: f32,
    /// The spawn spread.
    pub spread: Range2f,
    /// The spawn speed.
    pub speed: Range2f,
}

/// One particle cloud.
#[derive(Clone, Debug, PartialEq)]
pub struct CloudInfo {
    /// The record's flags.
    pub flags: u32,
    /// The particles' lifetime, seconds.
    pub lifetime: Range2f,
    /// The particle size.
    pub scale: f32,
    /// The drag.
    pub drag: f32,
    /// The flipbook's cells across and down, when it has one.
    pub flipbook: Option<(u32, u32)>,
    /// Its emitters, in the file's order.
    pub emitters: Vec<EmitterInfo>,
}

/// One lightning record.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct BoltInfo {
    /// The bolt lifetime `(min, max)`, seconds.
    pub lifetime: (f32, f32),
    /// Ribbon segments per bolt.
    pub segments: u32,
    /// The ribbon's half width.
    pub half_width: f32,
    /// The midpoint displacement amplitude.
    pub amplitude: f32,
    /// Its source and target action points, counted.
    pub sources: usize,
    /// See [`Self::sources`].
    pub targets: usize,
}

/// A model file's emitter structure.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Structure {
    /// The clouds.
    pub clouds: Vec<CloudInfo>,
    /// The lightning records.
    pub bolts: Vec<BoltInfo>,
}

impl Structure {
    /// From the parsed tables.
    #[must_use]
    pub fn of(clouds: Option<&ParticleClouds>, bolts: &[LightningRecord]) -> Self {
        let clouds = clouds.map_or_default(|table| {
            table
                .clouds
                .iter()
                .enumerate()
                .map(|(index, cloud)| CloudInfo {
                    flags: cloud.flags,
                    lifetime: cloud.lifetime,
                    scale: cloud.scale,
                    drag: cloud.drag,
                    flipbook: cloud.flipbook.map(|f| (f.cell_x, f.cell_y)),
                    emitters: table
                        .emitters
                        .iter()
                        .zip(&table.emitter_order)
                        .filter(|(_, order)| usize::from(order.cloud) == index)
                        .map(|(e, _)| EmitterInfo {
                            action_point: e.action_point_index,
                            shape: e.shape,
                            period: e.period,
                            spread: e.spread,
                            speed: e.speed,
                        })
                        .collect(),
                })
                .collect()
        });
        let bolts = bolts
            .iter()
            .map(|b| BoltInfo {
                lifetime: b.lifetime,
                segments: b.segments,
                half_width: b.half_width,
                amplitude: b.amplitude,
                sources: b.sources.len(),
                targets: b.targets.len(),
            })
            .collect();
        Self { clouds, bolts }
    }

    /// Model file `file`'s structure.
    ///
    /// # Errors
    ///
    /// The file will not read, or has no geometry.
    pub fn read(source: &dyn AssetSource, file: u32) -> Result<Self, String> {
        let form = crate::geometry::fetch_runtime_form(source, file)
            .map_err(|error| format!("file {file}: {error}"))?;
        let (clouds, bolts) = crate::geometry::model_emitter_records(&form)
            .ok_or_else(|| format!("file {file}: no geometry"))?;
        Ok(Self::of(clouds.as_ref(), &bolts))
    }
}
