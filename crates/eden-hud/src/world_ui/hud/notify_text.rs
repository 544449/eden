//! The client's `NotifyText` window on the world UI
//! (`eden_ui::game::notify_text`): `379 BlurbFinalize` shows `431`'s
//! mission text buffer (kept by `super::game_label`) as one line, queued
//! behind the one shown.
//!
//! Eden-original glue; the rules are the module named above.

use std::time::Instant;

use eden_client::ui_strings::{StringKey, StringService, WireHandle};
use eden_ui::game::notify_text::{NotifyTextEvent, NotifyTextWindow};
use eden_ui::game::strings::TextSlot;
use eden_ui::game::text::LabelText;
use eden_ui::game::{Resources, Tree};

use super::super::WorldUi;

/// The window and what waits for it.
#[derive(Debug, Default)]
pub(crate) struct NotifyTextHost {
    window: Option<NotifyTextWindow>,
    /// Coded lines asked since the last frame.
    pending: Vec<Vec<u16>>,
    /// Each line's coded text, released when its frame goes.
    wires: Vec<(u32, WireHandle)>,
    last_tick: Option<Instant>,
    /// A map load since the last frame: the window and its lines go.
    cleared: bool,
}

impl NotifyTextHost {
    /// One `379`: the buffer's coded text (an empty one shows nothing).
    pub(super) fn push(&mut self, text: Vec<u16>) {
        self.pending.push(text);
    }

    /// A map load: as on the client, the shown line and every queued one go at
    /// once, unfaded; lines asked before it never show. Lines asked after it
    /// show on the new map.
    pub(super) fn map_loaded(&mut self) {
        self.pending.clear();
        self.cleared = true;
    }

    /// The lines' frames (a probe).
    #[cfg(test)]
    pub(super) fn frames(&self) -> Vec<(u32, eden_ui::game::FrameId)> {
        self.window
            .as_ref()
            .map_or_else(Vec::new, NotifyTextWindow::frames)
    }
}

impl WorldUi {
    /// Each frame: the asked lines, the timers, the layout.
    pub fn notify_text_frame(
        &mut self,
        tree: &mut Tree,
        res: &mut Resources,
        service: &mut StringService,
    ) {
        let host = &mut self.hud.notify_text;
        let now = Instant::now();
        let dt = host
            .last_tick
            .replace(now)
            .map_or(0.0, |t| now.duration_since(t).as_secs_f32());
        if std::mem::take(&mut host.cleared) {
            if let Some(w) = host.window.take() {
                w.close(tree);
            }
            for (_, h) in host.wires.drain(..) {
                service.release(h);
            }
        }
        for text in std::mem::take(&mut host.pending) {
            let Some(wire) = eden_client::agent_text::names::wire_name(&text) else {
                continue;
            };
            let h = service.submit_wire(wire);
            let w = host
                .window
                .get_or_insert_with(|| NotifyTextWindow::open(tree));
            let id = w.add(tree, LabelText::Client(TextSlot::new(StringKey::Wire(h))));
            host.wires.push((id, h));
        }
        let Some(w) = host.window.as_mut() else {
            return;
        };
        for e in w.advance(tree, res, dt) {
            if let NotifyTextEvent::Gone(id) = e {
                host.wires.retain(|&(i, h)| {
                    if i == id {
                        service.release(h);
                    }
                    i != id
                });
            }
        }
        w.layout(tree, res);
    }
}
