//! The widgets' places, kept in one local-data file
//! (`eden_client::qol::widget_layout`, GWToolbox's layout file) and handed
//! to each open widget with the lock switch (`EdenPref::WidgetsUnlocked`,
//! GWToolbox's "Unlock Move All").
//!
//! The file is read the first time a widget asks and written when the user
//! finished moving or sizing one (a rare event: written at once). A test
//! build has no file (a test never touches the user's files).
//!
//! Eden-original glue; the rules are `eden_client::qol::widget_layout`'s.

use std::collections::BTreeMap;
use std::path::PathBuf;

use eden_client::options::PrefId;
use eden_client::qol::widget_layout::{MAX_ENTRIES, MAX_LINE, WidgetLayout, WidgetPlace};
use eden_ui::game::Tree;
use eden_ui::game::line_widget::LineWidget;
use eden_ui::game::widget_place::{self, Placement};

use eden_base::saved_file::Held;

use eden_base::saved_file::Saved;

use eden_base::saved_file::lenient;

use eden_base::saved_file::write;

/// The file's name in the local data directory.
const LAYOUT_FILE: &str = "widget_layout.txt";

/// The most bytes read back: every entry at its longest line.
#[allow(clippy::cast_possible_truncation, reason = "64 lines of 97 bytes")]
const MAX_BYTES: u64 = (MAX_ENTRIES * (MAX_LINE + 1)) as u64;

/// Where the file lives; none in a test build.
fn store_path() -> Option<PathBuf> {
    if cfg!(any(test, feature = "test-support")) {
        eden_base::account_store::test_root().map(|r| r.join(LAYOUT_FILE))
    } else {
        eden_base::profile::data_file(LAYOUT_FILE)
    }
}

/// The other widgets GWToolbox lets the user place, found
/// by their frame's name under the root (each keeps its default place until
/// moved): GWToolbox's Timer, Latency, Vanquish, Favor, Title Tracker and
/// Alcohol, Gold, FPS and Active Quest widgets (`ToolboxWidget`s:
/// `ToolboxUIElement::GetWinFlags` 248–251 locks move and size unless "Unlock
/// Move All"). Not the Bonds widget: `BondsWidget.cpp` 340 sets its place
/// beside the party window every frame (`SetNextWindowPos`), as Eden does.
pub(super) const PLACED_BY_NAME: [&str; 9] = [
    "TimerWidget",
    "LatencyWidget",
    super::timers::GOLD_NAME,
    super::timers::FPS_NAME,
    eden_ui::game::active_quest::FRAME_NAME,
    "VanquishWidget",
    eden_ui::game::favor::FRAME_NAME,
    eden_ui::game::title_track::FRAME_NAME,
    eden_ui::game::alcohol::FRAME_NAME,
];

/// The widgets with "Snap to Frame" rows, by
/// `eden_client::options::widget_snap::WIDGETS` index: their frame (and
/// snap record) names.
pub(super) const SNAP_NAMES: [&str; 10] = [
    "QolHealth",
    "QolDistance",
    "QolCorpses",
    "QolServerInfo",
    "TimerWidget",
    "LatencyWidget",
    "VanquishWidget",
    eden_ui::game::favor::FRAME_NAME,
    eden_ui::game::title_track::FRAME_NAME,
    eden_ui::game::alcohol::FRAME_NAME,
];

/// A snap record's key beside the widget's place.
fn snap_key(name: &str) -> String {
    format!("{name}Snap")
}

/// A lock record's key beside the widget's place.
fn lock_key(name: &str) -> String {
    format!("{name}Lock")
}

/// Whether `name` is a lock record.
pub(super) fn is_lock(name: &str) -> bool {
    name.ends_with("Lock")
}

/// The bias a snap offset is stored with (the file holds `u32`s).
/// Half the file's largest number
/// (`eden_client::options::PLACE_MAX_PX`).
const SNAP_BIAS: u32 = eden_client::options::PLACE_MAX_PX.div_euclid(2);

/// A snap offset (device px) as the record stores it: rounded, biased.
#[allow(
    clippy::cast_possible_truncation,
    clippy::cast_sign_loss,
    reason = "a biased, rounded screen offset"
)]
fn biased(v: f32) -> u32 {
    (f64::from(v).round() as i64)
        .saturating_add(i64::from(SNAP_BIAS))
        .clamp(0, i64::from(eden_client::options::PLACE_MAX_PX)) as u32
}

/// The open widget `name`'s offset, device px,
/// from snap frame `frame`'s top-left (its number, 1 the first); `None`
/// while either is not shown.
fn widget_offset(tree: &Tree, name: &'static str, frame: u32) -> Option<[f32; 2]> {
    let index = usize::try_from(frame).ok()?.checked_sub(1)?;
    let origin = widget_place::snap_origin(tree, index)?;
    let body = tree.find_child_by_name(tree.root(), name)?;
    let r = tree.rect(body)?;
    let unit = tree.scale().px_per_unit.max(f32::EPSILON);
    Some([(r.x - origin[0]) * unit, (r.y - origin[1]) * unit])
}

/// The saved places.
#[derive(Debug, Default)]
pub(super) struct LayoutStore {
    layout: WidgetLayout,
    /// The file was read (or there is none).
    loaded: bool,
    /// Whether it did not read: then not saved over.
    held: Held,
    path: Option<PathBuf>,
    /// The [`PLACED_BY_NAME`] widgets' placement states.
    placements: BTreeMap<&'static str, Placement>,
    /// Shift held this frame (a finished move then
    /// chooses the snap frame).
    pub(super) gesture: bool,
    /// Each [`SNAP_NAMES`] widget's snap rows
    /// as last written (`[frame, x, y]`, the model's values).
    snap_rows: BTreeMap<&'static str, [u32; 3]>,
    /// Each [`SNAP_NAMES`] widget's place and lock rows as last written
    /// (`[x, y, w, h, lock_move, lock_size]`).
    layout_rows: BTreeMap<&'static str, [u32; 6]>,
}

impl LayoutStore {
    fn load(&mut self) {
        if self.loaded {
            return;
        }
        self.loaded = true;
        self.path = store_path();
        let Some(path) = self.path.as_deref() else {
            return;
        };
        self.layout = self
            .held
            .load(path, MAX_BYTES, lenient(WidgetLayout::parse))
            .unwrap_or_default();
    }

    /// `name`'s saved place.
    pub(super) fn get(&mut self, name: &str) -> Option<WidgetPlace> {
        self.load();
        self.layout.get(name)
    }

    /// Keeps `name` at `place`, and writes the file when that changed it.
    pub(super) fn put(&mut self, name: &str, place: WidgetPlace) {
        self.load();
        if self.layout.put(name, place) {
            self.save();
        }
    }

    /// Drops every record but those `keep` names, and writes the file.
    pub(super) fn forget(&mut self, keep: impl Fn(&str) -> bool) {
        self.load();
        if self.layout.forget(keep) {
            self.save();
        }
    }

    /// The open [`PLACED_BY_NAME`] widgets back at their default places.
    pub(super) fn reset_named(&mut self, tree: &mut Tree) {
        for (&name, placement) in &mut self.placements {
            if let Some(frame) = tree.find_child_by_name(tree.root(), name) {
                placement.reset(tree, frame);
            }
        }
    }

    /// Writes the file.
    fn save(&mut self) {
        let Some(path) = self.path.as_deref() else {
            return;
        };
        let mut text = self.layout.to_text();
        // Once a held file reads, this session's places go over its own.
        let both = |on_disk: &str| WidgetLayout::parse(&format!("{on_disk}\n{text}"));
        match self.held.before_save(path, MAX_BYTES, lenient(both)) {
            Saved::Unreadable(_) => return,
            Saved::Loaded(layout) => {
                text = layout.to_text();
                self.layout = layout;
            }
            Saved::Absent => {}
        }
        write(path, &text);
    }

    /// One open widget: its saved place, the lock switch, and a finished
    /// user move or size kept.
    pub(super) fn place(&mut self, tree: &mut Tree, widget: &mut LineWidget, unlocked: bool) {
        let name = widget.name();
        let saved = self.get(name);
        let unlock = self.unlock(name, unlocked);
        let now = widget.layout(tree, saved, unlock);
        if let Some(now) = now {
            self.put(name, now);
        }
        if let Some(body) = widget.body_frame() {
            self.follow_snap(tree, (name, body), now.is_some(), self.gesture);
        }
    }

    /// The widgets' "Snap to Frame" / "Snap
    /// Offset" rows (`ToolboxUIElement.cpp` 378-410) over their snap records:
    /// a row edited in Options writes the record (a frame chosen takes its
    /// offset from where the widget is, as GWToolbox's
    /// `snap_offset_needs_init`; none shown: no offset; none chosen: the
    /// record cleared); then the rows show the record (a Shift-drag's too).
    pub(super) fn sync_snap_rows(
        &mut self,
        tree: &Tree,
        get: impl Fn(PrefId) -> u32,
        mut set: impl FnMut(PrefId, u32),
    ) {
        use eden_client::options::widget_snap::{self as ws, stored_of};
        #[allow(
            clippy::cast_possible_truncation,
            reason = "a rounded screen offset, px"
        )]
        let px = |v: f32| v.round() as i32;
        for (widget, &name) in SNAP_NAMES.iter().enumerate() {
            let Ok(widget) = u8::try_from(widget) else {
                continue;
            };
            let rows = [ws::FRAME, ws::X, ws::Y].map(|field| get(ws::pref(widget, field)));
            if let Some(&last) = self.snap_rows.get(name)
                && rows != last
            {
                let [frame, row_x, row_y] = rows;
                let offset = if frame == last[0] {
                    Some(
                        [row_x, row_y]
                            .map(|v| i16::try_from(ws::offset_of(v)).map_or(0.0, f32::from)),
                    )
                } else {
                    widget_offset(tree, name, frame)
                };
                let [off_x, off_y] = offset.unwrap_or_default();
                let record = if frame == 0 {
                    [0; 4]
                } else {
                    [frame, biased(off_x), biased(off_y), 0]
                };
                self.put(&snap_key(name), record);
            }
            let now = self
                .snap(name)
                .map_or([0, ws::BIAS, ws::BIAS], |(index, [off_x, off_y])| {
                    let frame = u32::try_from(index.saturating_add(1)).unwrap_or(0);
                    [frame, stored_of(px(off_x)), stored_of(px(off_y))]
                });
            for (field, (old, new)) in [ws::FRAME, ws::X, ws::Y]
                .into_iter()
                .zip(rows.into_iter().zip(now))
            {
                if old != new {
                    set(ws::pref(widget, field), new);
                }
            }
            self.snap_rows.insert(name, now);
        }
    }

    /// `name`'s "Lock Position" / "Lock Size" (its lock record
    /// `"<name>Lock"`: `[lock_move, lock_size, 0, 0]`; none: both on, as
    /// GWToolbox's `ToolboxWidget.h` 7).
    fn locks(&mut self, name: &str) -> [bool; 2] {
        self.get(&lock_key(name))
            .map_or([true; 2], |[m, s, ..]| [m != 0, s != 0])
    }

    /// What `name` takes: "Unlock Move All" (`unlocked`) frees both, else
    /// each its own lock (`ToolboxWidget::GetWinFlags`).
    fn unlock(&mut self, name: &str, unlocked: bool) -> widget_place::Unlock {
        let [lock_move, lock_size] = self.locks(name);
        widget_place::Unlock {
            moves: unlocked || !lock_move,
            sizes: unlocked || !lock_size,
        }
    }

    /// The widgets' "Position" / "Size" drags
    /// and "Lock Position" / "Lock Size" boxes (`ToolboxUIElement.cpp`
    /// 413-458): a lock row edited writes the lock record; a place row
    /// edited moves or sizes the open widget (kept on the screen; the move
    /// is then saved as a drag's); then the rows show the record and the
    /// widget's place (the saved one while it is closed).
    #[allow(clippy::many_single_char_names, reason = "rect names")]
    pub(super) fn sync_layout_rows(
        &mut self,
        tree: &mut Tree,
        get: impl Fn(PrefId) -> u32,
        mut set: impl FnMut(PrefId, u32),
    ) {
        use eden_client::options::widget_snap as ws;
        const FIELDS: [u8; 6] = [
            ws::POS_X,
            ws::POS_Y,
            ws::SIZE_W,
            ws::SIZE_H,
            ws::LOCK_MOVE,
            ws::LOCK_SIZE,
        ];
        let unit = tree.scale().px_per_unit.max(f32::EPSILON);
        #[allow(
            clippy::cast_possible_truncation,
            clippy::cast_sign_loss,
            reason = "a place on the screen, px"
        )]
        let px = |v: f32| (v * unit).round().max(0.0) as u32;
        let units = |v: u32| f32::from(u16::try_from(v).unwrap_or(u16::MAX)) / unit;
        for (widget, &name) in SNAP_NAMES.iter().enumerate() {
            let Ok(widget) = u8::try_from(widget) else {
                continue;
            };
            let rows = FIELDS.map(|field| get(ws::pref(widget, field)));
            let frame = tree.find_child_by_name(tree.root(), name);
            if let Some(&last) = self.layout_rows.get(name)
                && rows != last
            {
                let [x, y, w, h, lock_move, lock_size] = rows;
                if [lock_move, lock_size] != [last[4], last[5]] {
                    self.put(&lock_key(name), [lock_move, lock_size, 0, 0]);
                }
                if [x, y, w, h] != [last[0], last[1], last[2], last[3]]
                    && let Some(frame) = frame
                    && let Some(r) = tree.rect(frame)
                {
                    let size = if w > 0 && h > 0 {
                        [units(w), units(h)]
                    } else {
                        [r.w, r.h]
                    };
                    let rect = eden_ui::game::Rect::new(units(x), units(y), size[0], size[1]);
                    tree.set_rect(frame, rect);
                }
            }
            let place = frame
                .and_then(|f| tree.rect(f))
                .map(|r| [px(r.x), px(r.y), px(r.w), px(r.h)])
                .or_else(|| self.get(name))
                .unwrap_or_default();
            let [lock_move, lock_size] = self.locks(name).map(u32::from);
            let [x, y, w, h] = place;
            let c = |field, v| ws::clamp(field, v);
            let now = [
                c(ws::POS_X, x),
                c(ws::POS_Y, y),
                c(ws::SIZE_W, w),
                c(ws::SIZE_H, h),
                lock_move,
                lock_size,
            ];
            for ((field, old), new) in FIELDS.into_iter().zip(rows).zip(now) {
                if old != new {
                    set(ws::pref(widget, field), new);
                }
            }
            self.layout_rows.insert(name, now);
        }
    }

    /// `name`'s snap record (`"<name>Snap"`:
    /// `[frame + 1, x + BIAS, y + BIAS, 0]`, the offset device px from the
    /// snapped frame's top-left, [`widget_place::SNAP_FRAMES`]).
    fn snap(&mut self, name: &str) -> Option<(usize, [f32; 2])> {
        let [index, x, y, _] = self.get(&snap_key(name))?;
        let index = usize::try_from(index.checked_sub(1)?).ok()?;
        #[allow(clippy::cast_precision_loss, reason = "a screen offset")]
        let off = |v: u32| i64::from(v).saturating_sub(i64::from(SNAP_BIAS)) as f32;
        Some((index, [off(x), off(y)]))
    }

    /// `frame` (the widget `name`) after its placement: a finished move with
    /// `gesture` (Shift held: Eden's way to choose, GWToolbox's is the
    /// "Snap to Frame" combo) over one of the snap frames snaps it there at
    /// its offset, elsewhere clears the snap; a finished move without it
    /// keeps the snap at the new offset; then it follows its snapped frame
    /// (`UpdateLocationAgainstSnappedFrame`).
    pub(super) fn follow_snap(
        &mut self,
        tree: &mut Tree,
        (name, frame): (&str, eden_ui::game::FrameId),
        moved: bool,
        gesture: bool,
    ) {
        let Some(r) = tree.rect(frame) else {
            return;
        };
        let unit = tree.scale().px_per_unit.max(f32::EPSILON);
        let mut snap = self.snap(name);
        if moved {
            let target = if gesture {
                widget_place::snap_frame_at(tree, [r.x, r.y])
            } else {
                snap.map(|(i, _)| i)
            };
            snap = target.and_then(|i| {
                let o = widget_place::snap_origin(tree, i)?;
                Some((i, [(r.x - o[0]) * unit, (r.y - o[1]) * unit]))
            });
            let record = snap.map_or([0; 4], |(i, [x, y])| {
                [
                    u32::try_from(i.saturating_add(1)).unwrap_or(0),
                    biased(x),
                    biased(y),
                    0,
                ]
            });
            self.put(&snap_key(name), record);
        }
        if let Some((i, [x, y])) = snap {
            widget_place::follow_snap(tree, frame, i, [x / unit, y / unit]);
        }
    }

    /// The root's frame named `name` was moved by
    /// its host (kept on the screen), not by the user: not saved.
    pub(super) fn host_moved(&mut self, tree: &Tree, name: &'static str) {
        if let Some(frame) = tree.find_child_by_name(tree.root(), name)
            && let Some(p) = self.placements.get_mut(name)
        {
            p.host_moved(tree, frame);
        }
    }

    /// The root's frame named `name` is
    /// placed by its host (`eden_ui::game::widget_place::Placement::claim`).
    pub(super) fn host_claims(&mut self, tree: &Tree, name: &'static str) {
        if let Some(frame) = tree.find_child_by_name(tree.root(), name)
            && let Some(p) = self.placements.get_mut(name)
        {
            p.claim(frame);
        }
    }

    /// The root's frame named `name`, if open: its saved place, the lock
    /// switch, and a finished user move or size kept.
    pub(super) fn place_named(&mut self, tree: &mut Tree, name: &'static str, unlocked: bool) {
        let Some(frame) = tree.find_child_by_name(tree.root(), name) else {
            return;
        };
        let saved = self.get(name);
        let unlock = self.unlock(name, unlocked);
        let now = self
            .placements
            .entry(name)
            .or_default()
            .apply(tree, frame, saved, unlock);
        if let Some(now) = now {
            self.put(name, now);
        }
        self.follow_snap(tree, (name, frame), now.is_some(), self.gesture);
    }
}

#[cfg(test)]
mod tests {
    use super::{LAYOUT_FILE, LayoutStore};

    /// Catches every widget's saved place lost when the layout file did not
    /// read and one widget was moved, or once the file reads again.
    ///
    /// It fails if `save` does not ask `Held`.
    #[test]
    fn an_unreadable_widget_layout_is_kept_and_taken_in_once_it_reads() {
        use eden_base::account_store::TEST_ROOT;

        use eden_base::account_store::set_test_root;
        let dir = set_test_root("widget-layout-held");
        let path = dir.join(LAYOUT_FILE);
        LayoutStore::default().put("A", [1, 2, 3, 4]);
        assert_eq!(std::fs::read(&path).expect("created"), b"A 1 2 3 4\n");
        let bad = b"\xff\xfeA\0";
        std::fs::write(&path, bad).expect("write");
        let mut store = LayoutStore::default();
        store.put("B", [5, 6, 7, 8]);
        assert_eq!(std::fs::read(&path).expect("read"), bad);
        std::fs::write(&path, "A 1 2 3 4\n").expect("write");
        store.put("B", [5, 6, 7, 9]);
        let text = std::fs::read_to_string(&path).expect("read");
        assert_eq!(text, "A 1 2 3 4\nB 5 6 7 9\n");
        TEST_ROOT.set(None);
        let _ = std::fs::remove_dir_all(&dir);
    }
}
