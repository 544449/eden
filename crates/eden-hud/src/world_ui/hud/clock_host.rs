//! GWToolbox's Clock widget on the HUD
//! (`eden_ui::game::clock_widget`): opened where it was left (its four place
//! prefs, `eden_client::options::CLOCK_PLACE_PREFS`), or at GWToolbox's first
//! place and size; a move or resize the user finished is handed back once
//! for the host to save.
//!
//! Eden-original glue; the widget's rules are `eden_ui::game::clock_widget`'s.

use eden_ui::game::Tree;
use eden_ui::game::clock_widget::{ClockPlace, ClockWidget, DEFAULT_PLACE};

/// The widget, while shown, and the place last saved or opened at.
#[derive(Debug, Default)]
pub(super) struct ClockHost {
    widget: Option<ClockWidget>,
    place: Option<ClockPlace>,
    /// The lock state applied to the open widget.
    unlocked: Option<bool>,
}

/// The place to open at: `saved` unless its width or height is 0 (never
/// placed).
const fn opening(saved: ClockPlace) -> ClockPlace {
    if saved[2] == 0 || saved[3] == 0 {
        DEFAULT_PLACE
    } else {
        saved
    }
}

impl ClockHost {
    /// One frame: shows `text` at `text_px` (`None`: closed), opening at
    /// `saved`; the place to save when the user moved or sized it.
    pub(super) fn frame(
        &mut self,
        tree: &mut Tree,
        text: Option<&str>,
        text_px: u32,
        saved: ClockPlace,
    ) -> Option<ClockPlace> {
        let Some(text) = text else {
            self.close(tree);
            return None;
        };
        let widget = self.widget.get_or_insert_with(|| {
            let at = opening(saved);
            self.place = Some(at);
            ClockWidget::open(tree, at)
        });
        widget.set(tree, text, text_px);
        let now = widget.place(tree)?;
        (self.place != Some(now)).then(|| {
            self.place = Some(now);
            now
        })
    }

    /// The widget closes; the next frame opens it again at its saved place.
    pub(super) fn close(&mut self, tree: &mut Tree) {
        if let Some(w) = self.widget.take() {
            w.close(tree);
        }
        self.unlocked = None;
    }

    /// The lock switch (`eden_ui::game::widget_place`): moved
    /// and sized only while unlocked, as GWToolbox's widgets.
    pub(super) fn set_unlocked(&mut self, tree: &mut Tree, unlocked: bool) {
        if let Some(w) = self.widget.as_ref()
            && self.unlocked != Some(unlocked)
        {
            eden_ui::game::widget_place::set_unlocked(tree, w.frame, unlocked);
            self.unlocked = Some(unlocked);
        }
    }

    /// The text shown, for the tests.
    #[cfg(test)]
    pub(super) fn texts(&self, tree: &mut Tree) -> Vec<String> {
        self.widget
            .as_ref()
            .and_then(|w| w.text(tree))
            .into_iter()
            .collect()
    }

    /// The widget's frame, for the tests.
    #[cfg(test)]
    pub(super) fn frame_id(&self) -> Option<eden_ui::game::FrameId> {
        self.widget.as_ref().map(|w| w.frame)
    }
}
