//! The client's Hint window on the world UI
//! (`eden_ui::game::hint`, rules `eden_client::qol::hints`) and GWToolbox's
//! "Only show hints once".
//!
//! - **The wire**: `122 Hint` adds a hint, `123 HintCancel` cancels one.
//! - **GWToolbox** (`HintsModule.cpp` 202–213): every hint id not seen is
//!   recorded; a seen one is dropped while `EdenPref::OnlyShowHintsOnce`
//!   (off) is on. The ids live in `eden-hints.txt` in Eden's local data
//!   (none in a test build), written on each new id
//!   (GWToolbox saves `hints_shown` with its settings, 361–372). With the
//!   Hints module off (`EdenPref::HintsModule`) nothing is kept or dropped.
//!
//! Eden-original glue; the rules are the modules named above.

use std::path::PathBuf;
use std::time::Instant;

use eden_client::options::{EdenPref, PrefId};
use eden_client::qol::hints::{Hint, SeenHints};
use eden_client::ui_strings::{StringKey, StringService, WireHandle};
use eden_link::game::{CharacterMisc, ItemMessage};
use eden_ui::game::hint::{HintEvent, HintWindow};
use eden_ui::game::strings::TextSlot;
use eden_ui::game::text::LabelText;
use eden_ui::game::{Notify, Resources, Tree};

use super::super::WorldUi;
use eden_base::saved_file::Held;

use eden_base::saved_file::Saved;

use eden_base::saved_file::lenient;

use eden_base::saved_file::write;

/// The seen list's file in Eden's local data.
const STORE_FILE: &str = "eden-hints.txt";
/// The most bytes read of it (some hundred thousand ids).
const MAX_FILE_BYTES: u64 = 1 << 20;

/// The shot page: a hint in its window.
pub const SHOT_PAGE: &str = "hud_hint";

/// What waits for the window.
#[derive(Debug)]
enum Pending {
    Add(Hint),
    Cancel(u32),
}

/// The Hint window and GWToolbox's seen list.
#[derive(Debug, Default)]
pub(crate) struct HintsHost {
    window: Option<HintWindow>,
    pending: Vec<Pending>,
    seen: Option<SeenHints>,
    /// The file (none in a test build).
    #[allow(clippy::option_option, reason = "not read yet / no store / a store")]
    store: Option<Option<PathBuf>>,
    /// Whether the file did not read: then not saved over.
    held: Held,
    /// Each hint's coded text, released when its frame goes.
    wires: Vec<(u32, WireHandle)>,
    last_tick: Option<Instant>,
    /// The shot page is shown ([`SHOT_PAGE`]).
    shot: bool,
}

impl HintsHost {
    fn store(&mut self) -> Option<PathBuf> {
        self.store
            .get_or_insert_with(|| {
                if cfg!(any(test, feature = "test-support")) {
                    None
                } else {
                    eden_base::profile::data_file(STORE_FILE)
                }
            })
            .clone()
    }

    fn seen(&mut self) -> &mut SeenHints {
        if self.seen.is_none() {
            self.seen = self.store().and_then(|p| {
                self.held
                    .load(&p, MAX_FILE_BYTES, lenient(SeenHints::decode))
            });
        }
        self.seen.get_or_insert_with(SeenHints::default)
    }

    fn save(&mut self) {
        let Some(path) = self.store() else {
            return;
        };
        let mut text = self.seen().encode();
        // Once a held file reads, its hints come in beside this session's.
        let both = |on_disk: &str| SeenHints::decode(&format!("{on_disk}\n{text}"));
        match self.held.before_save(&path, MAX_FILE_BYTES, lenient(both)) {
            Saved::Unreadable(_) => return,
            Saved::Loaded(seen) => {
                text = seen.encode();
                self.seen = Some(seen);
            }
            Saved::Absent => {}
        }
        write(&path, &text);
    }

    /// GWToolbox's rule for one hint: `false` drops it.
    fn admit(&mut self, id: u32, only_once: bool) -> bool {
        let before = self.seen().len();
        let shown = self.seen().admit(id, only_once);
        if self.seen().len() != before {
            self.save();
        }
        shown
    }

    /// A hint's close box: `true` when it was one.
    pub(crate) fn on_notify(&mut self, tree: &mut Tree, notify: Notify) -> bool {
        let (Notify::CloseClicked(frame), Some(w)) = (notify, self.window.as_mut()) else {
            return false;
        };
        w.close_clicked(tree, frame)
    }

    /// The shot page asked.
    pub(crate) const fn want_shot(&mut self) {
        self.shot = true;
    }

    /// Whether the shot page is shown.
    pub(crate) const fn is_shot(&self) -> bool {
        self.shot
    }

    /// The shot page's window removed (the page's end; its hint is
    /// authored, no coded text to release).
    pub(super) fn close_shot(&mut self, tree: &mut Tree) {
        if std::mem::take(&mut self.shot)
            && let Some(w) = self.window.take()
        {
            tree.remove(w.window);
        }
    }

    /// The window's hint frames (a probe).
    #[cfg(test)]
    pub(super) fn frames(&self) -> Vec<(u32, eden_ui::game::FrameId)> {
        self.window
            .as_ref()
            .map_or_else(Vec::new, HintWindow::frames)
    }
}

impl WorldUi {
    /// One item message: `122` and `123`.
    pub(in crate::world_ui) fn hints_item(&mut self, m: &ItemMessage) {
        match m {
            ItemMessage::Service(CharacterMisc::Hint {
                id,
                texts,
                values,
                point,
            }) => {
                let get = |p| self.options.prefs().get(PrefId::Eden(p)) != 0;
                let only_once = get(EdenPref::OnlyShowHintsOnce);
                // The Hints module off: no id kept, every hint shown.
                let module = get(EdenPref::HintsModule);
                let host = &mut self.hud.hints;
                if module && !host.admit(*id, only_once) {
                    tracing::info!(id, "StoC 122 hint dropped (shown once already)");
                    return;
                }
                tracing::info!(id, "StoC 122 hint");
                let texts = [texts[0].0.clone(), texts[1].0.clone(), texts[2].0.clone()];
                host.pending
                    .push(Pending::Add(Hint::from_wire(*id, &texts, *values, *point)));
            }
            ItemMessage::Service(CharacterMisc::HintCancel { id }) => {
                tracing::info!(id, "StoC 123 hint cancel");
                self.hud.hints.pending.push(Pending::Cancel(*id));
            }
            _ => {}
        }
    }

    /// Each frame: the asked hints, the timers, the layout.
    pub fn hints_frame(
        &mut self,
        tree: &mut Tree,
        res: &mut Resources,
        service: &mut StringService,
    ) {
        let host = &mut self.hud.hints;
        let now = Instant::now();
        let dt = host
            .last_tick
            .replace(now)
            .map_or(0.0, |t| now.duration_since(t).as_secs_f32());
        if host.shot && host.window.is_none() {
            // OURS: an authored hint for the shot page.
            let text = LabelText::Authored(eden_client::ui_art::RichText::from_text(
                "Press the spacebar to attack your target. Hold Ctrl and click an enemy to call it for your party.",
            ));
            let root = tree.root();
            let w = host
                .window
                .get_or_insert_with(|| HintWindow::open(tree, root));
            let hint = Hint {
                id: 1,
                text: Vec::new(),
                image: 0,
                duration_ms: 600_000,
                point: 0,
            };
            w.add(tree, &hint, Some(text));
        }
        for p in std::mem::take(&mut host.pending) {
            let root = tree.root();
            let w = host
                .window
                .get_or_insert_with(|| HintWindow::open(tree, root));
            match p {
                Pending::Add(hint) => {
                    let text = eden_client::agent_text::names::wire_name(&hint.text).map(|wire| {
                        let h = service.submit_wire(wire);
                        host.wires.push((hint.id, h));
                        LabelText::Client(TextSlot::new(StringKey::Wire(h)))
                    });
                    if !w.add(tree, &hint, text) {
                        // An id still there: its text is not needed.
                        if let Some(at) = host.wires.iter().rposition(|(id, _)| *id == hint.id) {
                            let (_, h) = host.wires.remove(at);
                            service.release(h);
                        }
                    }
                }
                Pending::Cancel(id) => w.cancel(tree, id),
            }
        }
        let Some(w) = host.window.as_mut() else {
            return;
        };
        for e in w.advance(tree, res, if host.shot { 0.0 } else { dt }) {
            if let HintEvent::Gone(id) = e {
                host.wires.retain(|&(i, h)| {
                    if i == id {
                        service.release(h);
                    }
                    i != id
                });
            }
        }
        w.layout(tree, res);
        if host.shot {
            for (_, f) in w.frames() {
                tree.set_opacity(f, 1.0);
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use eden_client::options::{EdenPref, PrefId};
    use eden_client::ui_strings::StringService;
    use eden_link::game::{CharacterMisc, ItemMessage};
    use eden_link::guild::EncodedText;
    use eden_ui::game::{ScaleInputs, Tree, UiScale, UiScaleLevel};

    use crate::world_ui::WorldUi;
    use eden_ui::game::test_support::stepped_resources as res;

    fn hint(id: u32) -> ItemMessage {
        ItemMessage::Service(CharacterMisc::Hint {
            id,
            texts: [
                EncodedText(vec![0x108, 0x107, 0x41, 0x1]),
                EncodedText(Vec::new()),
                EncodedText(Vec::new()),
            ],
            values: [0, 0, 0, 5000],
            point: 0,
        })
    }

    /// `122` opens a hint in the Hint window; `123` takes it away; with
    /// GWToolbox's "Only show hints once" on, a hint seen before is dropped
    /// (a new one still shows). Fails when the switch is not read.
    #[test]
    fn hints_show_and_cancel_and_show_once_when_asked() {
        let mut res = res();
        let mut tree = Tree::new(UiScale::new(
            ScaleInputs::desktop(UiScaleLevel::Normal),
            &res.heights(0),
            [1280, 800],
        ));
        let mut service = StringService::unavailable();
        let mut ui = WorldUi::default();
        ui.hints_item(&hint(7));
        ui.hints_frame(&mut tree, &mut res, &mut service);
        let frames = ui.hud.hints.frames();
        assert_eq!(frames.len(), 1, "the hint");
        let f = frames[0].1;
        ui.hints_item(&ItemMessage::Service(CharacterMisc::HintCancel { id: 7 }));
        ui.hints_frame(&mut tree, &mut res, &mut service);
        assert!(tree.is_fading(f), "cancelled: fades out");
        tree.advance(2.0);
        ui.hints_frame(&mut tree, &mut res, &mut service);
        assert!(ui.hud.hints.frames().is_empty(), "expected none");
        ui.hints_item(&hint(7));
        ui.hints_frame(&mut tree, &mut res, &mut service);
        assert_eq!(ui.hud.hints.frames().len(), 1, "switch off: again");
        ui.set_option_pref(PrefId::Eden(EdenPref::OnlyShowHintsOnce), 1);
        ui.hints_item(&ItemMessage::Service(CharacterMisc::HintCancel { id: 7 }));
        ui.hints_frame(&mut tree, &mut res, &mut service);
        tree.advance(2.0);
        ui.hints_frame(&mut tree, &mut res, &mut service);
        ui.hints_item(&hint(7));
        ui.hints_item(&hint(8));
        ui.hints_frame(&mut tree, &mut res, &mut service);
        let ids: Vec<u32> = ui.hud.hints.frames().iter().map(|&(id, _)| id).collect();
        assert_eq!(ids, [8], "7 dropped, 8 new");
    }

    /// Catches the seen hints lost to a file that did not read: saved over by
    /// the next new hint, or, once it reads, without its ids.
    ///
    /// It fails if `save` does not ask `Held`.
    #[test]
    fn an_unreadable_seen_list_is_kept_and_taken_in_once_it_reads() {
        use eden_client::qol::hints::SeenHints;
        let path = std::env::temp_dir().join(format!("eden-hints-held-{}", std::process::id()));
        let _ = std::fs::remove_file(&path);
        let host = || super::HintsHost {
            store: Some(Some(path.clone())),
            ..super::HintsHost::default()
        };
        let mut first = host();
        assert!(first.admit(7, true));
        let good = std::fs::read(&path).expect("an absent file is created");

        let bad = b"\xff\xfe7\0";
        std::fs::write(&path, bad).expect("write");
        let mut next = host();
        assert!(next.admit(8, true));
        assert_eq!(std::fs::read(&path).expect("read"), bad);

        std::fs::write(&path, good).expect("write");
        assert!(next.admit(9, true));
        let text = std::fs::read_to_string(&path).expect("read");
        assert_eq!(text, "7\n8\n9\n");
        assert_eq!(SeenHints::decode(&text).len(), 3);
        let _ = std::fs::remove_file(&path);
    }
}
