//! The plain skinned panel ([`Panel`]): the tab page's body.

use crate::game::skin;
use crate::game::{Blend, Control, DrawList, FrameView, Resources};

/// A plain skinned panel: a body nine-slice and an optional outline over it.
/// The demo's tab page uses 134714 and 134720 (assumed roles).
#[derive(Debug)]
pub struct Panel {
    body: u32,
    outline: Option<u32>,
}

impl Panel {
    /// A panel.
    pub fn new(body: u32, outline: Option<u32>) -> Self {
        Self { body, outline }
    }
}

impl Control for Panel {
    fn kind(&self) -> &'static str {
        "panel"
    }

    fn draw(&self, view: &FrameView<'_>, out: &mut DrawList, res: &mut Resources) {
        for art in std::iter::once(self.body).chain(self.outline) {
            skin::nine_slice(out, res, art, view.rect, view.scale, [255; 4], Blend::Alpha);
        }
    }
}
