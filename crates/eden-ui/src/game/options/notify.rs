//! A notify or a key becomes a change of the prefs.

use super::super::list_edit::ListEvent;
use super::super::widgets::colour_pick::ColourButton;
use super::super::widgets::drop_list::{DropList, DropListPopup, route};
use super::super::widgets::edit_box::EditBox;
use super::super::widgets::list_box::ListBox;
use super::super::widgets::slider::Slider;
use super::super::{FrameId, Notify, Tree};
use super::keys::KeysEvent;
use super::pages::{Action, Row};
use super::sliders::{gamma_value, slider_value};
use super::{ACTION_SEARCH, OptionsEvent, OptionsWindow, setting_help};
use eden_client::keybinds::KeySlot;
use eden_client::options::{OptionsPrefs, PrefId, QUALITY_PRESETS, value};

impl OptionsWindow {
    /// A key went down: the Control page's armed key box takes it while its
    /// tab is shown. `true` when it did.
    pub fn capture_key(&mut self, tree: &mut Tree, slot: KeySlot) -> bool {
        if std::mem::take(&mut self.search_key_armed)
            && let Some((_, pane)) = self.keys.as_mut()
        {
            pane.bind(tree, slot, ACTION_SEARCH);
            self.binds_changed = true;
            return true;
        }
        let took = match self.keys.as_mut() {
            Some((tab, pane)) if *tab == self.active => pane.capture(tree, slot),
            _ => false,
        };
        if took {
            self.relayout(tree);
        }
        took
    }

    /// A notify from the tree: a tab, a control of the window, its close box
    /// or Escape. `prefs` takes the change.
    #[allow(clippy::too_many_lines, reason = "one arm per control of the window")]
    pub fn notify(&mut self, tree: &mut Tree, prefs: &mut OptionsPrefs, n: Notify) -> OptionsEvent {
        match n {
            Notify::CloseClicked(id) | Notify::EscapeClosed(id) if id == self.window => {
                return OptionsEvent::Closed;
            }
            Notify::Moved(id) | Notify::Resized(id) if id == self.window => {
                self.relayout(tree);
                return OptionsEvent::Handled;
            }
            _ => {}
        }
        // The "Reset" confirm's OK resets the favor sound; Cancel closes it.
        if let Some(choice) = self.confirm.as_ref().and_then(|c| c.notify(n)) {
            if let Some(c) = self.confirm.take() {
                c.close(tree);
            }
            if !matches!(choice, super::super::item_drop::DropChoice::Drop(_)) {
                return OptionsEvent::Handled;
            }
            let pref = PrefId::Eden(eden_client::options::EdenPref::FavorSoundFile);
            let changed = prefs.set(pref, eden_client::favor::DEFAULT_SOUND_FILE);
            self.sync(tree, prefs);
            return if changed {
                OptionsEvent::Changed(vec![pref])
            } else {
                OptionsEvent::Handled
            };
        }
        // Only this window's drop lists go through the router: another
        // window's would open twice.
        let n = if self.owns_drop(tree, n) {
            match route(tree, n) {
                Some(n) => n,
                None => return OptionsEvent::Handled,
            }
        } else {
            n
        };
        // The colour controls' pickers: only this window's (another
        // window's would toggle twice).
        let n = if super::super::widgets::colour_pick::owned_by(tree, n, self.window) {
            match super::super::widgets::colour_pick::route(tree, n) {
                Some(n) => n,
                None => return OptionsEvent::Handled,
            }
        } else {
            n
        };
        if let Notify::EditChanged(id) = n
            && id == self.find.field
        {
            self.search_changed(tree);
            return OptionsEvent::Handled;
        }
        if let Notify::Activated(id) = n
            && let Some(event) = self.search_activated(tree, id)
        {
            return event;
        }
        if let Notify::CheckedOn(id) | Notify::Activated(id) = n
            && let Some(i) = self.tabs.iter().position(|&t| t == id)
        {
            self.select(tree, i);
            return OptionsEvent::Handled;
        }
        if let Notify::CheckedOn(id) | Notify::Activated(id) = n
            && let Some(c) = self.category_tabs.iter().position(|&t| t == id)
        {
            self.select_category(tree, c);
            return OptionsEvent::Handled;
        }
        // A click in the section's feature list.
        if let Notify::Activated(id) = n
            && self.feature_lists.get(self.category) == Some(&id)
        {
            let row = tree.control_mut::<ListBox>(id).map_or(0, |l| l.selected());
            self.select_feature(tree, row);
            return OptionsEvent::Handled;
        }
        // The `/tb_setting` help's filter.
        if let Notify::EditChanged(id) = n
            && let Some(area) = setting_help::pane_of(tree, id)
        {
            setting_help::refilter(tree, area);
            self.relayout(tree);
            return OptionsEvent::Handled;
        }
        // The list editors' cells and buttons.
        for editor in &mut self.lists {
            match editor.notify(tree, n) {
                ListEvent::Pass(_) => {}
                ListEvent::Handled => return OptionsEvent::Handled,
                ListEvent::Changed => {
                    let id = editor.id();
                    if !self.lists_changed.contains(&id) {
                        self.lists_changed.push(id);
                    }
                    self.relayout(tree);
                    return OptionsEvent::Handled;
                }
                ListEvent::AddTarget => {
                    self.add_target = Some(editor.id());
                    return OptionsEvent::Handled;
                }
            }
        }
        if let Some((_, pane)) = self.keys.as_mut() {
            match pane.notify(tree, n) {
                KeysEvent::Pass => {}
                KeysEvent::Handled => {
                    self.relayout(tree);
                    return OptionsEvent::Handled;
                }
                KeysEvent::Changed => {
                    self.binds_changed = true;
                    self.relayout(tree);
                    return OptionsEvent::Handled;
                }
            }
        }
        let Some(built) = self
            .rows
            .iter()
            .find(|b| b.control.is_some_and(|c| Some(c) == id_of(n)))
        else {
            return OptionsEvent::Pass(n);
        };
        let Some(id) = built.control else {
            return OptionsEvent::Pass(n);
        };
        let row = built.row;
        let slider_at_t =
            |tree: &mut Tree| tree.control_mut::<Slider>(id).map_or(0.0, |s| s.value());
        let changed = match (row, n) {
            (Row::Check { pref, inverted, .. }, Notify::CheckedOn(_) | Notify::CheckedOff(_)) => {
                let checked = matches!(n, Notify::CheckedOn(_));
                set_one(prefs, pref, u32::from(checked != inverted))
            }
            (Row::Drop { pref, items, .. }, Notify::Activated(_)) => {
                let at = tree.control_mut::<DropList>(id).map_or(0, |d| d.selected());
                set_one(prefs, pref, items.get(at).map_or(0, |&(_, v)| v))
            }
            (Row::Slider { pref, min, max, .. }, Notify::Activated(_)) => {
                let t = slider_at_t(tree);
                set_one(prefs, pref, slider_value(t, min, max))
            }
            // A colour picked (`colour_pick::route`).
            (Row::Colour { pref, .. }, Notify::Activated(_)) => {
                let v = tree.control_mut::<ColourButton>(id).map(|c| c.value());
                v.and_then(|v| set_one(prefs, pref, v))
            }
            // A typed number applies at once, as `InputInt`'s.
            (
                Row::Number {
                    pref,
                    max,
                    decimal: false,
                    ..
                },
                Notify::EditChanged(_) | Notify::Activated(_),
            ) => {
                let v = tree.control_mut::<EditBox>(id).and_then(|e| e.number());
                v.filter(|&v| v <= max)
                    .and_then(|v| set_one(prefs, pref, v))
            }
            // A typed decimal applies at once, clamped to `0..=max`, as
            // `InputFloat`'s with the module's `std::clamp`.
            (
                Row::Number {
                    pref,
                    max,
                    decimal: true,
                    ..
                },
                Notify::EditChanged(_) | Notify::Activated(_),
            ) => {
                let v = tree.control_mut::<EditBox>(id).and_then(|e| e.decimal());
                // Below 0 (and -0) is 0.
                v.map(|v| {
                    if v > 0.0 {
                        v.min(f32::from_bits(max))
                    } else {
                        0.0
                    }
                })
                .and_then(|v| set_one(prefs, pref, v.to_bits()))
            }
            (Row::Quality, Notify::Activated(_)) => {
                let quality = slider_value(slider_at_t(tree), 0, 3);
                // The slider notifies while dragged: only a new step applies.
                (prefs.quality() != quality).then(|| {
                    prefs.apply_quality(quality);
                    QUALITY_PRESETS.iter().map(|&(id, _)| id).collect()
                })
            }
            (Row::Gamma, Notify::Activated(_)) => {
                let pref = PrefId::Value(value::FULLSCREEN_GAMMA);
                set_one(prefs, pref, gamma_value(slider_at_t(tree)))
            }
            (Row::Button { action, .. }, Notify::Activated(_)) => {
                self.button_pressed(tree, prefs, id, action)
            }
            _ => None,
        };
        // A preset or a switch moves other rows: show the model again.
        self.sync(tree, prefs);
        match changed {
            Some(ids) => OptionsEvent::Changed(ids),
            None => OptionsEvent::Handled,
        }
    }

    /// Button `id` of `action` was pressed: the prefs it changed.
    fn button_pressed(
        &mut self,
        tree: &mut Tree,
        prefs: &mut OptionsPrefs,
        id: FrameId,
        action: Action,
    ) -> Option<Vec<PrefId>> {
        match action {
            Action::FavorSoundReset => self.ask_reset(tree),
            Action::FavorCheckNow
            | Action::FavorSoundPlay
            | Action::TtsSignup
            | Action::BackupCreate
            | Action::BackupBrowse
            | Action::Teamspeak3Status
            | Action::Teamspeak5Status
            | Action::TwitchStatus
            | Action::TwitchGetToken
            | Action::ShareExport
            | Action::ShareImport
            | Action::ShareImportToolbox
            | Action::ShareUndo
            | Action::ToastTest => self.pressed.push(action),
            Action::SoundDefaults => {
                for &pref in SOUND_PREFS {
                    if let Some(default) = prefs.default_of(pref) {
                        prefs.set(pref, default);
                    }
                }
                return Some(SOUND_PREFS.to_vec());
            }
            Action::WindowDefaults => {
                let shown = prefs.show_all_windows();
                return Some(shown.into_iter().map(PrefId::WindowVisible).collect());
            }
            Action::BindSearchKey => self.search_key_armed = self.keys.is_some(),
            Action::SpawnBlockedDrops => self.spawn_blocked = true,
            Action::UndoChanges => {
                self.undo = true;
                // Off again until something moves (the customize notify).
                tree.set_enabled(id, false);
            }
            Action::Pending => {}
        }
        None
    }

    /// Whether `n` is about one of this window's drop lists or their lists.
    pub(super) fn owns_drop(&self, tree: &mut Tree, n: Notify) -> bool {
        // `Selected`: a key moved a drop list's value.
        let (Notify::Activated(id) | Notify::Selected { id, .. }) = n else {
            return false;
        };
        let owner = tree
            .control_mut::<DropListPopup>(id)
            .map_or(id, |p| p.owner());
        self.rows
            .iter()
            .any(|b| matches!(b.row, Row::Drop { .. }) && b.control == Some(owner))
    }
}

/// `value` set as `pref`: the change to report, if it was one.
fn set_one(prefs: &mut OptionsPrefs, pref: PrefId, value: u32) -> Option<Vec<PrefId>> {
    prefs.set(pref, value).then(|| vec![pref])
}

/// The prefs "Reset All" writes.
const SOUND_PREFS: &[PrefId] = &[
    PrefId::Value(value::VOL_MASTER),
    PrefId::Value(value::VOL_MUSIC),
    PrefId::Value(value::VOL_BACKGROUND),
    PrefId::Value(value::VOL_EFFECT),
    PrefId::Value(value::VOL_DIALOG),
    PrefId::Value(value::VOL_UI),
    PrefId::Flag(eden_client::options::flag::SOUND_GLOBAL_FOCUS),
    PrefId::Value(value::SOUND_QUALITY),
    PrefId::Flag(eden_client::options::flag::SOUND_SOFTWARE_3D),
    PrefId::Flag(eden_client::options::flag::SOUND_OPTIMIZE_STEREO),
];

/// The frame a notify is about.
const fn id_of(n: Notify) -> Option<FrameId> {
    match n {
        Notify::Activated(id)
        | Notify::CheckedOn(id)
        | Notify::CheckedOff(id)
        | Notify::EditChanged(id) => Some(id),
        _ => None,
    }
}
