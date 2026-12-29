//! The posed parts' palettes on the device: one buffer a scene, written once
//! per pose and read by every pass of the frame.

use std::sync::{Mutex, OnceLock, PoisonError};

use vulkano::buffer::Subbuffer;

use super::{SubjectPart, types::PartId};
use crate::{
    device::RenderDevice,
    error::RenderError,
    mesh::{PaletteRows, PaletteWindow},
};

/// Every posed part's rows, packed on the first ask after a pose changed.
///
/// Parts are posed before a frame records its first pass: a pose set between
/// two passes would move both, the buffer's write running at the submit.
#[derive(Debug, Default)]
pub(super) struct Poses {
    frame: OnceLock<PoseFrame>,
    /// The last buffer, written again while it is long enough. Its lock is
    /// held across an upload: the shadow casters are gathered on several
    /// threads.
    buffer: Mutex<Option<Subbuffer<[[f32; 4]]>>>,
}

/// The uploaded palettes, and whose they are.
#[derive(Debug)]
pub(super) struct PoseFrame {
    /// The posed parts, in part order (ascending).
    ids: Vec<PartId>,
    rows: PaletteRows,
}

impl Poses {
    /// A part's palette changed: the next [`Poses::frame`] uploads them all.
    pub(super) fn changed(&mut self) {
        if let Some(frame) = self.frame.take() {
            *self
                .buffer
                .get_mut()
                .unwrap_or_else(PoisonError::into_inner) = Some(frame.rows.into_buffer());
        }
    }

    /// The posed palettes of `parts`, uploaded unless they already are.
    ///
    /// # Errors
    ///
    /// As [`PaletteRows::new`].
    pub(super) fn frame(
        &self,
        device: &RenderDevice,
        parts: &[SubjectPart],
    ) -> Result<&PoseFrame, RenderError> {
        if let Some(frame) = self.frame.get() {
            return Ok(frame);
        }
        let mut buffer = self.buffer.lock().unwrap_or_else(PoisonError::into_inner);
        if let Some(frame) = self.frame.get() {
            return Ok(frame);
        }
        let posed = || parts.iter().filter(|part| part.palette.is_some());
        let rows = PaletteRows::upload(
            device,
            buffer.take(),
            posed().filter_map(|part| part.palette.as_deref()),
        )?;
        let ids = posed().map(|part| part.id).collect();
        Ok(self.frame.get_or_init(|| PoseFrame { ids, rows }))
    }
}

impl PoseFrame {
    /// How many parts are posed.
    pub(super) fn parts(&self) -> usize {
        self.ids.len()
    }

    /// `part`'s window, or `None` when it draws by its transform.
    pub(super) fn window(&self, part: &SubjectPart) -> Option<PaletteWindow<'_>> {
        part.palette.as_ref()?;
        let at = self.ids.binary_search_by_key(&part.id.0, |id| id.0).ok()?;
        self.rows.window(at)
    }
}
