//! **GPU timestamps for `EDEN_FRAME_TIMING`**: where one frame's GPU time
//! went, pass by pass.
//!
//! A frame writes a timestamp at its start and after each pass
//! ([`GpuTimer::stamp`]); once the frame's fence has signalled,
//! [`GpuTimer::read`] turns them into one duration per pass (the time from
//! the previous stamp to this one). The stamps are `BOTTOM_OF_PIPE`: a stamp
//! is written when every command before it has finished, so a pass's time
//! is how long the GPU took to drain it after the one before.
//!
//! Built only while `EDEN_FRAME_TIMING` is set ([`GpuTimer::from_env`]); off,
//! a frame holds `None` and records nothing. Two pools, alternating frame by
//! frame (frame N+1 records before frame N is read), each reset
//! by its frame itself, so a caller reads a frame only after waiting on its
//! fence (`OffscreenTarget::finish` waits every frame; the window reads at
//! its gate wait).
//!
//! A stamp is legal in a primary only outside a render pass or in a subpass
//! begun for inline contents. Every place a stamp is recorded is one of
//! those: between the passes, and in `world_order`'s splices, which every
//! scene phase runs inline (`OitPhase::execute_untracked` begins its
//! secondary-contents pass and ends it again around one secondary).
//!
//! Eden-original.

use std::cell::{Cell, RefCell};
use std::sync::Arc;

use vulkano::{
    command_buffer::{AutoCommandBufferBuilder, PrimaryAutoCommandBuffer},
    query::{QueryPool, QueryPoolCreateInfo, QueryResultFlags, QueryType},
    sync::PipelineStage,
};

use crate::{device::RenderDevice, error::RenderError};

/// The variable that turns the stamps on: `eden-cli`'s frame timing
/// (`frame_timing::FRAME_TIMING_ENV`), any value.
pub const FRAME_TIMING_ENV: &str = "EDEN_FRAME_TIMING";

/// The label of the GPU's idle time between the previous
/// frame's last stamp and this frame's start, the first phase when known.
/// Not GPU work: `eden-cli`'s `gpu_total_ms` leaves it out, so the busy
/// passes plus it sum to the frame period.
pub const IDLE_LABEL: &str = "idle before";

/// The most stamps one frame writes, its start included.
const MAX_STAMPS: u32 = 64;

/// Nanoseconds per second, for the tick-to-duration scale.
const NANOS_PER_SECOND: f64 = 1.0e9;

/// The command buffer every pass records into.
type Builder = AutoCommandBufferBuilder<PrimaryAutoCommandBuffer>;

/// One frame's GPU time of one pass: its label and how long the GPU took
/// from the stamp before it.
pub type GpuPhase = (&'static str, std::time::Duration);

/// A timestamp pool and the labels of the stamps the frame wrote. See the
/// module docs.
#[derive(Debug)]
pub struct GpuTimer {
    /// Two frames' stamps, alternating: frame N+1 records (and
    /// resets its pool) before frame N is read.
    slots: [Slot; 2],
    /// The slot the frame being recorded writes.
    current: Cell<usize>,
    /// Nanoseconds per tick (`VkPhysicalDeviceLimits::timestampPeriod`).
    period_ns: f64,
    /// The queue family's valid timestamp bits, as a mask.
    mask: u64,
    /// The last read frame's final stamp, raw ticks (for [`IDLE_LABEL`]).
    last_end: Cell<Option<u64>>,
    /// The read stamps as Tracy GPU zones (`crate::profile`).
    zones: RefCell<crate::profile::GpuZones>,
}

/// One frame's timestamp pool and the labels of its stamps.
#[derive(Debug)]
struct Slot {
    pool: Arc<QueryPool>,
    /// The labels of the frame's stamps after the start, in order.
    labels: RefCell<Vec<&'static str>>,
    /// Whether the frame's start stamp was written and not yet read.
    begun: Cell<bool>,
}

impl GpuTimer {
    /// A timer while [`FRAME_TIMING_ENV`] is set and the queue writes
    /// timestamps; `None` otherwise.
    ///
    /// # Errors
    ///
    /// [`RenderError::Vulkan`] if the pool cannot be created.
    pub fn from_env(device: &RenderDevice) -> Result<Option<Self>, RenderError> {
        if crate::switches::var(FRAME_TIMING_ENV).is_none() {
            return Ok(None);
        }
        Self::new(device)
    }

    /// A timer on `device`'s queue, or `None` when the queue's family has
    /// no valid timestamp bits.
    ///
    /// # Errors
    ///
    /// [`RenderError::Vulkan`] if the pool cannot be created.
    pub fn new(device: &RenderDevice) -> Result<Option<Self>, RenderError> {
        let queue = device.queue();
        let physical = queue.device().physical_device();
        let family = usize::try_from(queue.queue_family_index())
            .ok()
            .and_then(|index| physical.queue_family_properties().get(index));
        let Some(bits) = family.and_then(|family| family.timestamp_valid_bits) else {
            return Ok(None);
        };
        let mask = u64::MAX
            .checked_shr(u64::BITS.saturating_sub(bits))
            .unwrap_or(u64::MAX);
        let slot = || -> Result<Slot, RenderError> {
            Ok(Slot {
                pool: QueryPool::new(
                    Arc::clone(queue.device()),
                    QueryPoolCreateInfo {
                        query_count: MAX_STAMPS,
                        ..QueryPoolCreateInfo::query_type(QueryType::Timestamp)
                    },
                )
                .map_err(RenderError::vulkan("create the GPU timestamp pool"))?,
                labels: RefCell::new(Vec::new()),
                begun: Cell::new(false),
            })
        };
        Ok(Some(Self {
            slots: [slot()?, slot()?],
            current: Cell::new(0),
            period_ns: f64::from(physical.properties().timestamp_period),
            mask,
            last_end: Cell::new(None),
            zones: RefCell::default(),
        }))
    }

    /// The slot the frame being recorded writes.
    fn current(&self) -> &Slot {
        let [first, second] = &self.slots;
        if self.current.get() == 0 {
            first
        } else {
            second
        }
    }

    /// Starts a frame: resets the pool and writes the start stamp. Call it
    /// outside a render pass, first in the frame's command buffer.
    ///
    /// # Errors
    ///
    /// [`RenderError::Vulkan`] if the commands cannot be recorded.
    pub fn begin(&self, builder: &mut Builder) -> Result<(), RenderError> {
        // The other slot; a frame left there unread is dropped.
        self.current.set(usize::from(self.current.get() == 0));
        let slot = self.current();
        slot.labels.borrow_mut().clear();
        // SAFETY: the slot's previous frame (two frames back) has finished --
        // every caller waits on a frame's fence before recording the one
        // after the next (module docs) -- so no query in the range is in use.
        unsafe { builder.reset_query_pool(Arc::clone(&slot.pool), 0..MAX_STAMPS) }
            .map_err(RenderError::vulkan("reset the GPU timestamp pool"))?;
        slot.begun.set(true);
        self.write(builder, 0)?;
        Ok(())
    }

    /// Writes the stamp that ends the pass `label`. Ignored before
    /// [`GpuTimer::begin`] and once the pool is full.
    ///
    /// # Errors
    ///
    /// [`RenderError::Vulkan`] if the command cannot be recorded.
    pub fn stamp<L>(
        &self,
        builder: &mut AutoCommandBufferBuilder<L>,
        label: &'static str,
    ) -> Result<(), RenderError> {
        let slot = self.current();
        if !slot.begun.get() {
            return Ok(());
        }
        let mut labels = slot.labels.borrow_mut();
        let Some(query) = u32::try_from(labels.len())
            .ok()
            .and_then(|written| written.checked_add(1))
            .filter(|query| *query < MAX_STAMPS)
        else {
            return Ok(());
        };
        labels.push(label);
        drop(labels);
        self.write(builder, query)
    }

    /// One stamp at the bottom of the pipe.
    fn write<L>(
        &self,
        builder: &mut AutoCommandBufferBuilder<L>,
        query: u32,
    ) -> Result<(), RenderError> {
        // SAFETY: `query` is inside the pool and was reset by this frame's
        // `begin`; the stamp is recorded outside a render pass or in an
        // inline subpass (module docs).
        unsafe {
            builder.write_timestamp(
                Arc::clone(&self.current().pool),
                query,
                PipelineStage::BottomOfPipe,
            )
        }
        .map_err(RenderError::vulkan("write a GPU timestamp"))?;
        Ok(())
    }

    /// The finished frame's passes, in stamp order, which ends the frame.
    /// `None` when no frame is pending or its stamps are not all written yet
    /// (the frame is still pending then). Never waits: a frame whose command
    /// buffer was never submitted would never write them, so the caller
    /// reads after the frame's fence and the next [`GpuTimer::begin`] drops
    /// a frame that never finished.
    pub fn read(&self) -> Option<Vec<GpuPhase>> {
        self.read_slot(false)
    }

    /// [`GpuTimer::read`] of the frame before the one being
    /// recorded only: the current one's reset is in a command buffer not yet
    /// submitted, so its queries are not initialised.
    pub fn read_previous(&self) -> Option<Vec<GpuPhase>> {
        self.read_slot(true)
    }

    /// The older frame first (the one before the frame being recorded, when
    /// it is unread), else, unless `previous_only`, the current one.
    fn read_slot(&self, previous_only: bool) -> Option<Vec<GpuPhase>> {
        let [first, second] = &self.slots;
        let (older, current) = if self.current.get() == 0 {
            (second, first)
        } else {
            (first, second)
        };
        let slot = if older.begun.get() || previous_only {
            older
        } else {
            current
        };
        if !slot.begun.get() {
            return None;
        }
        let written = slot.labels.borrow().len();
        let count = u32::try_from(written).ok()?.checked_add(1)?;
        let mut ticks = vec![0_u64; written.saturating_add(1)];
        if !matches!(
            slot.pool
                .get_results(0..count, &mut ticks, QueryResultFlags::empty()),
            Ok(true)
        ) {
            return None;
        }
        slot.begun.set(false);
        let labels = std::mem::take(&mut *slot.labels.borrow_mut());
        let span = |from: u64, to: u64| {
            self.duration((to & self.mask).wrapping_sub(from & self.mask) & self.mask)
        };
        let idle = self
            .last_end
            .get()
            .zip(ticks.first())
            // A start before the last end (a frame read out of order) is
            // no gap: dropped rather than wrapped.
            .filter(|(end, start)| (*end & self.mask) <= (**start & self.mask))
            .map(|(end, start)| (IDLE_LABEL, span(end, *start)));
        self.last_end.set(ticks.last().copied());
        if cfg!(feature = "tracy") {
            let stamps: Vec<i64> = ticks
                .iter()
                .map(|tick| i64::try_from(tick & self.mask).unwrap_or(i64::MAX))
                .collect();
            self.zones
                .borrow_mut()
                .frame(self.period_ns, &stamps, &labels);
        }
        Some(
            idle.into_iter()
                .chain(
                    labels
                        .iter()
                        .zip(ticks.iter().zip(ticks.iter().skip(1)))
                        .map(|(label, (from, to))| (*label, span(*from, *to))),
                )
                .collect(),
        )
    }

    /// `ticks` of this device's timestamp clock as a duration.
    fn duration(&self, ticks: u64) -> std::time::Duration {
        #[expect(
            clippy::cast_precision_loss,
            reason = "a frame's ticks are far below 2^52"
        )]
        let nanos = ticks as f64 * self.period_ns;
        std::time::Duration::from_secs_f64((nanos / NANOS_PER_SECOND).max(0.0))
    }
}

/// [`GpuTimer::stamp`] on an optional timer: nothing when timing is off.
///
/// # Errors
///
/// As [`GpuTimer::stamp`].
pub(crate) fn stamp<L>(
    timer: Option<&GpuTimer>,
    builder: &mut AutoCommandBufferBuilder<L>,
    label: &'static str,
) -> Result<(), RenderError> {
    timer.map_or(Ok(()), |timer| timer.stamp(builder, label))
}

#[cfg(test)]
mod tests {
    use super::GpuTimer;
    use crate::{gpu_tests::device_or_skip, offscreen::OffscreenTarget};

    /// A frame with a stamp around its pass and one after its readback
    /// reads back one duration per stamp, in order, once its fence has
    /// signalled; a second read finds no pending frame, and a stamp before
    /// `begin` is ignored.
    #[test]
    fn a_frame_reads_one_duration_per_stamp_in_order() {
        let Some(device) = device_or_skip("the GPU timestamps") else {
            return;
        };
        let Some(timer) = GpuTimer::new(&device).expect("a timestamp pool") else {
            eprintln!("SKIPPED -- NOT A PASS: the queue writes no timestamps");
            return;
        };
        let target = OffscreenTarget::new(&device, [8, 8]).expect("a target");
        let mut builder = target.begin_command_buffer().expect("a command buffer");
        timer.stamp(&mut builder, "ignored").expect("a stamp");
        timer.begin(&mut builder).expect("the start stamp");
        target.begin(&mut builder, [0.0; 4]).expect("the pass");
        timer
            .stamp(&mut builder, "pass")
            .expect("a stamp in an inline subpass");
        let (_, _) = target
            .finish_timed(builder, Some(&timer))
            .expect("submit and read back");
        let phases = timer.read().expect("the frame's stamps");
        let labels: Vec<_> = phases.iter().map(|(label, _)| *label).collect();
        assert_eq!(labels, ["pass", "readback copy"]);
        assert!(timer.read().is_none());
    }
}
