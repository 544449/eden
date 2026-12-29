//! The world's draw order after the terrain, one copy for both surfaces
//! (`WindowUi::render` and `OffscreenMap::render`): the opaque bands, the sky
//! bracket, band 4, the water, band 5, the shore, then bands 6 to 16.
//!
//! The client queues every world draw by its sort order and draws the buckets
//! 1 → 16. The sky and water are queued
//! like any model: terrain 1, sky atmosphere 3, sun 4, water 5, sky clouds 7.
//! So the sky is under every translucent draw: after the opaque pass, before
//! the sorted transparent pass.
//!
//! Eden's sky, sun and water are their own passes, so they are [`Splice`]s
//! recorded inside the scene's queue at their band. With the sky recorded
//! last, a translucent draw that writes no depth (a portal, band 11) was
//! painted over wherever only the sky was behind it.

use vulkano::command_buffer::{AutoCommandBufferBuilder, PrimaryAutoCommandBuffer};

use crate::{
    day_sky::{DaySkyPass, SkyCamera},
    error::RenderError,
    mesh::DrawBand,
    scene::Scene,
    select_ring::{RingFrame, SelectRingPass, SelectionRing},
    sky::{CloudSheetPass, SheetFrames, SkyFrame, SkyMesh, SkyPass, SunPass},
    water::{WaterFrame, WaterMesh, WaterPass},
};

/// The command buffer every pass records into.
type Builder = AutoCommandBufferBuilder<PrimaryAutoCommandBuffer>;

/// A splice's recording.
type Record<'a> = Box<dyn FnMut(&mut Builder) -> Result<(), RenderError> + 'a>;

/// A splice's recording into an untracked secondary the frame's
/// [`crate::oit::OitPhase`] executes ([`Splice::with_untracked`]).
type Untracked<'a> =
    Box<dyn FnMut(&mut Builder, &mut dyn crate::oit::OitPhase) -> Result<(), RenderError> + 'a>;

/// The sky bracket (atmosphere band 3, sun band 4) goes before band 4.
const SKY_BEFORE: DrawBand = band(4);
/// The cloud sheet seen from above goes before band 16,
/// after every translucent band (`splices`).
const SHEET_OVER_BEFORE: DrawBand = band(16);
/// The water (band 5) goes before band 5.
const WATER_BEFORE: DrawBand = band(5);
/// The selection ring (band 4, the overlay material's sort order) goes
/// before band 5 too, and ahead of the water.
const RING_BEFORE: DrawBand = band(5);
/// The shore foam (band 6) goes before band 6, so the
/// band-5 scene draws land between the disc and the foam.
const SHORE_BEFORE: DrawBand = band(6);

/// Whether a draw of `band` is recorded after the air
/// fog's apply (a splice after the sky bracket, [`fog_splice`]) and so fogs
/// itself: bands 4 to 16.
pub(crate) const fn fogs_itself(band: DrawBand) -> bool {
    band.get() >= SKY_BEFORE.get()
}

const fn band(n: u8) -> DrawBand {
    match DrawBand::new(n) {
        Some(band) => band,
        None => DrawBand::OPAQUE,
    }
}

/// A place in the scene's queue, the draw of `band` at `rank`:
/// its index among the draws of its band (and frame phase, `DrawPhase`) in
/// the frame's order ([`queue_ranks`]). Rank 0 is the band's first draw.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord)]
pub(crate) struct QueueAt {
    pub(crate) band: DrawBand,
    pub(crate) rank: u32,
}

/// Each draw's [`QueueAt`] rank, in the order given: its index since the
/// last change of `(phase, band)`.
pub(crate) fn queue_ranks<K: PartialEq + Copy>(keys: impl IntoIterator<Item = K>) -> Vec<u32> {
    let mut last = None;
    let mut rank = 0_u32;
    keys.into_iter()
        .map(|key| {
            rank = if last == Some(key) {
                rank.saturating_add(1)
            } else {
                0
            };
            last = Some(key);
            rank
        })
        .collect()
}

/// Whether a splice falls inside a band right before each of `at` (a rank
/// above 0): a run of draws recorded together must end there.
pub(crate) fn cut_points(
    splices: &[Splice<'_>],
    at: impl IntoIterator<Item = QueueAt>,
) -> Vec<bool> {
    let inside: Vec<QueueAt> = splices
        .iter()
        .map(Splice::at)
        .filter(|at| at.rank > 0)
        .collect();
    at.into_iter().map(|at| inside.contains(&at)).collect()
}

/// Another pass recorded inside the scene's queue, before its first draw at
/// [`QueueAt`] `(before, rank)` or later. A list of splices is sorted by
/// [`Splice::at`].
pub(crate) struct Splice<'a> {
    before: DrawBand,
    /// Inside the band, before its draw of this rank (a
    /// translated part in a painter-sorted band, `scene::dx9s`); 0 for the
    /// band's first draw.
    rank: u32,
    record: Record<'a>,
    /// A translucent that writes no depth and is not the OIT pair's: while the
    /// frame has the pair, it is recorded after the composite
    /// (`crate::oit::PhaseTrack`).
    late: bool,
    /// It samples the scene copy ([`Splice::post`]).
    copy: bool,
    /// Its untracked recording, used instead of `record` while the frame has
    /// an [`crate::oit::OitPhase`] to execute it in.
    untracked: Option<Untracked<'a>>,
    /// Its recording reads the pair's scene depth copy ([`Splice::with_phase`]).
    reads_depth: bool,
}

impl<'a> Splice<'a> {
    pub(crate) fn new(
        before: DrawBand,
        record: impl FnMut(&mut Builder) -> Result<(), RenderError> + 'a,
    ) -> Self {
        Self {
            before,
            rank: 0,
            record: Box::new(record),
            late: false,
            copy: false,
            untracked: None,
            reads_depth: false,
        }
    }

    /// This splice, recorded by `untracked` instead while the frame has an
    /// [`crate::oit::OitPhase`] (never for a [`Splice::post`], which runs
    /// over a copy made this frame).
    pub(crate) fn with_untracked(
        self,
        untracked: impl FnMut(&mut Builder, &mut dyn crate::oit::OitPhase) -> Result<(), RenderError>
        + 'a,
    ) -> Self {
        Self {
            untracked: Some(Box::new(untracked)),
            ..self
        }
    }

    /// This splice, recorded by `record` instead while the frame has
    /// an [`crate::oit::OitPhase`], with the phase to ask: a TRACKED
    /// recording that reads [`crate::oit::OitPhase::scene_depth_copied`] (a
    /// soft weather run, `scene::particles`). It takes the untracked slot.
    pub(crate) fn with_phase(
        self,
        record: impl FnMut(&mut Builder, &mut dyn crate::oit::OitPhase) -> Result<(), RenderError> + 'a,
    ) -> Self {
        Self {
            reads_depth: true,
            ..self.with_untracked(record)
        }
    }

    /// Whether its recording reads the pair's scene depth copy
    /// ([`Splice::with_phase`]): a frame holding it keeps the pair pass,
    /// which writes the copy, even with no OIT draw.
    pub(crate) const fn reads_depth(&self) -> bool {
        self.reads_depth
    }

    /// [`Splice::new`] for a translucent that writes no depth: after the OIT
    /// composite while the frame has the pair.
    pub(crate) fn late(
        before: DrawBand,
        record: impl FnMut(&mut Builder) -> Result<(), RenderError> + 'a,
    ) -> Self {
        Self {
            late: true,
            ..Self::new(before, record)
        }
    }

    /// Where this splice is recorded: before the draw at this place.
    pub(crate) const fn at(&self) -> QueueAt {
        QueueAt {
            band: self.before,
            rank: self.rank,
        }
    }

    /// This splice inside its band, before the band's draw of
    /// `rank` ([`QueueAt`]).
    pub(crate) fn with_rank(self, rank: u32) -> Self {
        Self { rank, ..self }
    }

    /// [`Splice::late`] for a draw that samples the scene copy (a refraction
    /// program): it runs last, over the copy the frame's phase makes
    /// ([`crate::oit::PhaseTrack::finish`]).
    pub(crate) fn post(
        before: DrawBand,
        record: impl FnMut(&mut Builder) -> Result<(), RenderError> + 'a,
    ) -> Self {
        Self {
            copy: true,
            ..Self::late(before, record)
        }
    }

    /// Whether this splice goes after the OIT composite ([`Splice::late`]).
    pub(crate) const fn is_late(&self) -> bool {
        self.late
    }

    /// Whether this splice reads the scene copy ([`Splice::post`]).
    pub(crate) const fn needs_copy(&self) -> bool {
        self.copy
    }

    /// Records the splice (for one wrapped in another list,
    /// `scene::record`'s translated draws).
    pub(crate) fn run(&mut self, builder: &mut Builder) -> Result<(), RenderError> {
        (self.record)(builder)
    }

    /// Whether the splice has its own recording for a frame with a phase
    /// ([`Splice::with_untracked`], [`Splice::with_phase`]).
    pub(crate) const fn has_untracked(&self) -> bool {
        self.untracked.is_some()
    }

    /// Records the splice as [`run_due`] does in a frame with `phase`: its
    /// untracked (or phase) recording, else its tracked one.
    pub(crate) fn run_in(
        &mut self,
        builder: &mut Builder,
        phase: &mut dyn crate::oit::OitPhase,
    ) -> Result<(), RenderError> {
        match self.untracked.as_mut() {
            Some(untracked) => untracked(builder, phase),
            None => (self.record)(builder),
        }
    }
}

/// Records every splice from `next` on that is due before a draw at `band`
/// (all of them for `None`), advancing `next`. `true` when any ran: the
/// caller's bound pipeline, sets, buffers and viewport are then stale.
///
/// # Errors
///
/// Whatever a splice's own recording returns.
pub(crate) fn run_due(
    splices: &mut [Splice<'_>],
    next: &mut usize,
    band: Option<QueueAt>,
    builder: &mut Builder,
) -> Result<bool, RenderError> {
    run_due_of(splices, next, (band, None), (builder, None))
}

/// [`run_due`] over the splices whose [`Splice::is_late`] is `late` alone
/// (every splice for `None`); the cursor `next` steps over the others. With
/// `oit` (the scene or the late pass, never the pair pass), a splice that has
/// an untracked recording ([`Splice::with_untracked`]) records that.
pub(crate) fn run_due_of(
    splices: &mut [Splice<'_>],
    next: &mut usize,
    (band, late): (Option<QueueAt>, Option<bool>),
    (builder, mut oit): (&mut Builder, Option<&mut (dyn crate::oit::OitPhase + '_)>),
) -> Result<bool, RenderError> {
    let mut ran = false;
    while let Some(splice) = splices.get_mut(*next) {
        // A refraction splice runs last, over its own scene copy
        // (`crate::oit::PhaseTrack::finish`), never in band order.
        if splice.copy || late.is_some_and(|late| late != splice.late) {
            *next = next.saturating_add(1);
            continue;
        }
        if band.is_some_and(|at| at < splice.at()) {
            break;
        }
        match (splice.untracked.as_mut(), oit.as_deref_mut()) {
            (Some(untracked), Some(phase)) => untracked(builder, phase)?,
            _ => (splice.record)(builder)?,
        }
        *next = next.saturating_add(1);
        ran = true;
    }
    Ok(ran)
}

/// What Day and Night draws on the sky and the camera it is drawn through.
pub(crate) type DaySkyDraw<'a> = (&'a DaySkyPass, SkyCamera);

/// The sky shell, the optional sun sprite and the frame both are drawn with.
#[derive(Clone, Copy)]
pub(crate) struct SkyDraw<'a> {
    pub(crate) pass: &'a SkyPass,
    pub(crate) mesh: &'a SkyMesh,
    pub(crate) sun: Option<(&'a SunPass, &'a SkyMesh)>,
    pub(crate) view: &'a SkyFrame,
    /// The overhead cloud sheet and its frame (the client's cloud), drawn after the sun.
    pub(crate) sheet: Option<(&'a CloudSheetPass, &'a SkyMesh, SheetFrames)>,
    /// What Day and Night draws on the atmosphere, under the rest, or in the
    /// place of all of these.
    pub(crate) day: Option<DaySkyDraw<'a>>,
}

/// The water disc and its frame.
#[derive(Clone, Copy)]
pub(crate) struct WaterDraw<'a> {
    pub(crate) pass: &'a WaterPass,
    pub(crate) mesh: &'a WaterMesh,
    pub(crate) view: &'a WaterFrame,
}

/// This frame's footprints and the pass that draws them (band 4, ahead of
/// the rings).
pub(crate) struct FootprintDraw<'a> {
    pub(crate) pass: &'a crate::footprints::FootprintPass,
    pub(crate) frame: crate::footprints::FootprintFrame<'a>,
}

/// This frame's selection rings and the pass that draws them.
pub(crate) struct RingDraw<'a> {
    pub(crate) pass: &'a mut SelectRingPass,
    pub(crate) rings: &'a [SelectionRing],
    pub(crate) frame: RingFrame,
}

/// Records the scene with the sky bracket, the selection rings and the water
/// spliced in at their bands; with no scene, the sky, the rings, the water.
/// `apply`, the air fog's apply ([`fog_splice`]), right
/// after the sky bracket: the end of the opaque group.
///
/// # Errors
///
/// Whatever [`Scene::record`] and the sky, sun, ring and water draws return.
pub(crate) fn record_world(
    builder: &mut Builder,
    extent: [u32; 2],
    scene: Option<&mut Scene>,
    (sky, apply): (Option<SkyDraw<'_>>, Option<Splice<'_>>),
    (ring, prints): (Option<RingDraw<'_>>, Option<FootprintDraw<'_>>),
    (water, oit): (
        Option<WaterDraw<'_>>,
        Option<&mut (dyn crate::oit::OitPhase + '_)>,
    ),
    gpu: Option<&crate::gpu_timing::GpuTimer>,
) -> Result<(), RenderError> {
    let mut splices = splices(extent, sky, (ring, prints), water);
    if let Some(apply) = apply {
        // After the sky bracket (the first splice when there is one).
        let at = splices
            .iter()
            .position(|splice| splice.before > SKY_BEFORE)
            .unwrap_or(splices.len());
        splices.insert(at, apply);
    }
    if let Some(gpu) = gpu {
        stamp_splices(&mut splices, gpu);
    }
    match scene {
        Some(scene) => scene.record_spliced(builder, extent, (&mut splices, oit)),
        None => run_due(&mut splices, &mut 0, None, builder).map(|_| ()),
    }
}

/// The air fog's apply as a splice at the end of the
/// opaque group (after the sky bracket): the draws after it fog themselves
/// ([`fogs_itself`]).
pub(crate) fn fog_splice<'a>(
    record: impl FnMut(&mut Builder) -> Result<(), RenderError> + 'a,
) -> Splice<'a> {
    Splice::new(SKY_BEFORE, record)
}

/// A water draw at the world's water band, for a scene recorded
/// outside the world (a UI viewport's, `ui_viewport::scene_water`).
pub(crate) fn water_splice<'a>(
    record: impl FnMut(&mut Builder) -> Result<(), RenderError> + 'a,
) -> Splice<'a> {
    Splice::new(WATER_BEFORE, record)
}

/// The sky bracket, the rings, the water disc and the shore as splices, in
/// band order; the rings and the water share a band and keep this order.
#[allow(
    clippy::large_types_passed_by_value,
    reason = "built once per frame and moved into the splice"
)]
fn splices<'a>(
    extent: [u32; 2],
    sky: Option<SkyDraw<'a>>,
    (ring, prints): (Option<RingDraw<'a>>, Option<FootprintDraw<'a>>),
    water: Option<WaterDraw<'a>>,
) -> Vec<Splice<'a>> {
    let mut splices = Vec::with_capacity(5);
    // With the eye ABOVE the cloud sheet, the sheet is the
    // nearest translucent over everything under it, and the client's model
    // sorter draws it after them: here a late splice after every band (and
    // after the OIT composite), so the foliage and blended props below are
    // covered. Below it, it stays in the sky bracket (unchanged). Each of the
    // (up to two) clouds goes by its own altitude.
    let mut over = None;
    if let Some(sky) = sky {
        match sky.sheet {
            Some((pass, mesh, frames)) => {
                let side = |above: bool| -> SheetFrames {
                    frames.map(|f| f.filter(|f| (f.z_from_eye > 0.0) == above))
                };
                let (above, below) = (side(true), side(false));
                if above.iter().any(Option::is_some) {
                    over = Some((pass, mesh, above));
                }
                let sheet = below
                    .iter()
                    .any(Option::is_some)
                    .then_some((pass, mesh, below));
                splices.push(sky_splice(extent, SkyDraw { sheet, ..sky }));
            }
            None => splices.push(sky_splice(extent, sky)),
        }
    }
    if let Some(FootprintDraw { pass, frame }) = prints {
        splices.push(Splice::new(RING_BEFORE, move |builder: &mut Builder| {
            pass.draw(builder, extent, &frame)
        }));
    }
    if let Some(ring) = ring {
        let RingDraw { pass, rings, frame } = ring;
        splices.push(Splice::new(RING_BEFORE, move |builder: &mut Builder| {
            pass.draw(builder, extent, rings, &frame)
        }));
    }
    if let Some(water) = water {
        splices.push(Splice::new(WATER_BEFORE, move |builder: &mut Builder| {
            water.pass.draw(builder, extent, water.mesh, water.view)
        }));
        if water.pass.shore().is_some() {
            let shore = Splice::new(SHORE_BEFORE, move |builder: &mut Builder| {
                water.pass.draw_shore(builder, extent, water.view)
            });
            // The ribbons after the first untracked, when the phase's
            // breaks are cheap (`OitPhase::cheap_breaks`).
            splices.push(shore.with_untracked(
                move |builder: &mut Builder, phase: &mut dyn crate::oit::OitPhase| {
                    if phase.cheap_breaks() {
                        water
                            .pass
                            .draw_shore_untracked(builder, extent, water.view, phase)
                    } else {
                        water.pass.draw_shore(builder, extent, water.view)
                    }
                },
            ));
        }
    }
    if let Some((pass, mesh, frames)) = over {
        splices.push(Splice::late(
            SHEET_OVER_BEFORE,
            move |builder: &mut Builder| pass.draw(builder, extent, mesh, &frames),
        ));
    }
    splices
}

/// `EDEN_FRAME_TIMING`'s GPU stamps among `splices` (`crate::gpu_timing`):
/// the opaque bands' end (before the sky), the sky's end, and the end of
/// band 4 with the rings and the water. A list without a sky or water still
/// gets the stamp at that band.
fn stamp_splices<'a>(splices: &mut Vec<Splice<'a>>, gpu: &'a crate::gpu_timing::GpuTimer) {
    let marks: [(DrawBand, bool, &'static str); 3] = [
        (SKY_BEFORE, false, "world bands 1-3"),
        (SKY_BEFORE, true, "sky"),
        (WATER_BEFORE, true, "band 4, rings, water"),
    ];
    for (before, after_band, label) in marks {
        // Ahead of the band's splices, or after the last of them.
        let at = splices
            .iter()
            .position(|splice| {
                if after_band {
                    splice.before > before
                } else {
                    splice.before >= before
                }
            })
            .unwrap_or(splices.len());
        splices.insert(
            at,
            Splice::new(before, move |builder: &mut Builder| {
                gpu.stamp(builder, label)
            }),
        );
    }
}

/// The sky bracket as a splice before band 4: the shell, the sun, the sheet,
/// and what Day and Night draws on it, on the atmosphere: the map's own cloud
/// shell and sheets, where they show, are nearer. A painted sky is alone.
#[allow(
    clippy::large_types_passed_by_value,
    reason = "moved into the splice it returns"
)]
pub(crate) fn sky_splice(extent: [u32; 2], sky: SkyDraw<'_>) -> Splice<'_> {
    Splice::new(SKY_BEFORE, move |builder: &mut Builder| {
        if let Some((pass, camera)) = sky.day.filter(|(pass, _)| pass.is_painted()) {
            return pass.draw(builder, extent, camera);
        }
        sky.pass
            .draw_atmosphere(builder, extent, sky.mesh, sky.view)?;
        if let Some((pass, camera)) = sky.day {
            pass.draw(builder, extent, camera)?;
        }
        sky.pass.draw_shell(builder, extent, sky.mesh, sky.view)?;
        // The sun last in the bracket: both emit z == w under LEQUAL with
        // no depth write, so submission order alone puts it on top
        // The same frame keeps it on the dome.
        if let Some((pass, mesh)) = sky.sun {
            pass.draw(builder, extent, mesh, sky.view)?;
        }
        // The sheet at its true depth over the terrain already drawn, after
        // the shells.
        if let Some((pass, mesh, frames)) = sky.sheet {
            pass.draw(builder, extent, mesh, &frames)?;
        }
        Ok(())
    })
}

#[cfg(test)]
mod tests {
    use super::{SKY_BEFORE, WATER_BEFORE};
    use crate::mesh::DrawBand;

    /// The splice bands are the client's: sky after the opaque group, water
    /// after band 4.
    #[test]
    fn the_sky_goes_after_the_opaque_group_and_the_water_after_band_four() {
        assert_eq!(SKY_BEFORE.get(), 4);
        assert_eq!(WATER_BEFORE.get(), 5);
        assert_eq!(DrawBand::new(3).map(DrawBand::phase), Some(0));
        assert_eq!(SKY_BEFORE.phase(), 1);
    }

    /// **A draw's rank counts from its band's first draw in its
    /// phase**, and a splice placed inside a band falls due before the draw
    /// of that rank, not before the band's first draw. **Fails if** ranks run
    /// across bands or phases, or `run_due_of` compares the band alone (the
    /// translated waterfall then lands after every band-11 draw again).
    #[test]
    fn a_splice_inside_a_band_falls_due_at_its_rank() {
        use super::{QueueAt, Splice, cut_points, queue_ranks, run_due_of};
        let band = |n| DrawBand::new(n).expect("a band");
        let ranks = queue_ranks([
            (0, band(2)),
            (0, band(11)),
            (0, band(11)),
            (0, band(11)),
            (1, band(11)),
        ]);
        assert_eq!(ranks, vec![0, 0, 1, 2, 0]);
        let mut splices = vec![
            Splice::new(band(11), |_| Ok(())).with_rank(2),
            Splice::new(band(12), |_| Ok(())),
        ];
        let at = |b, rank| QueueAt {
            band: band(b),
            rank,
        };
        assert_eq!(
            cut_points(&splices, [at(11, 1), at(11, 2), at(12, 0)]),
            vec![false, true, false]
        );
        // Before the rank-1 draw nothing is due; before rank 2 the first.
        let device = crate::gpu_tests::device_or_skip("a splice inside a band");
        let Some(device) = device else {
            return;
        };
        let mut builder = vulkano::command_buffer::AutoCommandBufferBuilder::primary(
            device.command_buffer_allocator(),
            device.queue().queue_family_index(),
            vulkano::command_buffer::CommandBufferUsage::OneTimeSubmit,
        )
        .expect("a command buffer");
        let mut next = 0;
        let ran = run_due_of(
            &mut splices,
            &mut next,
            (Some(at(11, 1)), None),
            (&mut builder, None),
        );
        assert!(!ran.expect("records"));
        let ran = run_due_of(
            &mut splices,
            &mut next,
            (Some(at(11, 2)), None),
            (&mut builder, None),
        );
        assert!(ran.expect("records"));
        assert_eq!(next, 1, "the band-12 splice waits");
    }
}
