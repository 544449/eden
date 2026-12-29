//! The interaction list's host: each frame the list
//! (`eden_client::proximity`) is fed the agents near the controlled agent,
//! and the frame (`eden_ui::game::proximity_interactions`) exists while the
//! pad is the input, nobody is observing and no cinematic plays. RS click
//! (`0x138`) selects the next entry; X (`0x137`) runs the selected one's
//! listed action without a call. A Pickup row shows the ground item's icon.
//!
//! Eden-original glue; the rules are the modules' named above.

use eden_client::proximity::ProximityList;
use eden_client::ui_strings::{StringKey, StringService, WireHandle};
use eden_ui::game::proximity_interactions::{
    CODE, FORM_CONTROL, ProximityInteractions, Row, TITLE_TEXT,
};
use eden_ui::game::strings::TextSlot;
use eden_ui::game::text::LabelText;
use eden_ui::game::{FrameId, FrameSpec, Rect, Resources, Tree};

use super::WorldUi;

/// The gamepad-only "activate the selected interaction".
pub(super) const PAD_ACTIVATE: u16 = 0x137;
/// The gamepad-only "next interaction".
pub(super) const PAD_NEXT: u16 = 0x138;
/// The frame's rect without the forms file.
const FALLBACK: Rect = Rect {
    x: 10.0,
    y: 200.0,
    w: 260.0,
    h: 160.0,
};

/// The list, its frame and the names' wire strings.
#[derive(Debug, Default)]
pub(crate) struct ProximityHost {
    list: ProximityList,
    frame: Option<FrameId>,
    wires: Vec<(u32, WireHandle)>,
    /// The shot page asked ([`SHOT_PAGE`]); its rows are made once.
    pub(super) shot: bool,
}

impl ProximityHost {
    /// The shot page closed: its frame goes (its invented names stay with
    /// the string service until the shot ends).
    pub(super) fn close_shot(&mut self, tree: &mut Tree) {
        if self.shot
            && let Some(id) = self.frame.take()
        {
            tree.remove(id);
        }
        self.shot = false;
    }

    /// Removes the frame, empties the list and drops the names.
    fn close(&mut self, tree: &mut Tree, service: &mut StringService) {
        if let Some(id) = self.frame.take() {
            tree.remove(id);
        }
        self.list.clear();
        for (_, handle) in self.wires.drain(..) {
            service.release(handle);
        }
    }

    /// The frame, made on first need under the game view, placed by its
    /// `[GmView]` row.
    fn open(&mut self, tree: &mut Tree) -> FrameId {
        if let Some(id) = self.frame {
            return id;
        }
        let root = tree.root();
        let spec = || FrameSpec::new(FALLBACK, Box::new(ProximityInteractions::default()));
        let form = eden_maps::maps_hud::map_forms().and_then(|f| f.form("GmView"));
        let id = form
            .and_then(|form| {
                eden_ui::game::forms::add_form_window(
                    tree,
                    root,
                    spec(),
                    form,
                    FORM_CONTROL,
                    eden_ui::game::forms::SafeZone::NONE,
                )
                .ok()
            })
            .unwrap_or_else(|| tree.add(root, spec()));
        tree.set_identity(id, Some(CODE), None);
        tree.set_mouse_enabled(id, false);
        tracing::debug!(title = TITLE_TEXT, rect = ?tree.rect(id), "interaction list: opened");
        self.frame = Some(id);
        id
    }
}

/// Whether the target's glyph shows for its default world action: not for
/// none, nor for a proximity action (interact, pickup, use), which the
/// interaction list's glyph shows.
fn target_glyph_shown(action: super::calls::WorldAction) -> bool {
    use super::calls::WorldAction as W;
    matches!(action, W::Attack | W::Follow)
}

#[cfg(test)]
#[test]
fn the_target_glyph_skips_none_and_proximity_actions() {
    use super::calls::WorldAction as W;
    let shown: Vec<bool> = [
        W::Attack,
        W::Follow,
        W::Interact,
        W::Pickup,
        W::Use,
        W::None,
    ]
    .into_iter()
    .map(target_glyph_shown)
    .collect();
    assert_eq!(shown, [true, true, false, false, false, false]);
}

impl WorldUi {
    /// Each frame: the frame's existence, the list's update and its rows.
    pub fn proximity_frame(
        &mut self,
        tree: &mut Tree,
        _res: &mut Resources,
        service: &mut StringService,
    ) {
        // The target's glyph: A's badge over the selected agent while the pad
        // is active, unless its default world action is none or a proximity one
        // (interact, pickup, use: the interaction list's glyph shows those).
        let armed = self.armed();
        let target = self
            .selected
            .filter(|_| self.gamepad.pad_active())
            .filter(|&agent| target_glyph_shown(self.targeting.world_action(agent, armed)))
            .map(|agent| (agent, eden_ui::game::agent_text::TARGET_BUTTON));
        self.names.set_target_glyph(tree, target);
        let shown = !self.observer() && self.gamepad.pad_active() && !self.cinematic_playing();
        if !shown {
            self.proximity.close(tree, service);
            self.names.set_glyph(tree, None);
            return;
        }
        let candidates = self.targeting.proximity_candidates(self.armed());
        self.proximity.list.update(&candidates);
        let entries = self.proximity.list.entries().to_vec();
        // Names: one wire string per listed agent, dropped as it leaves.
        let host = &mut self.proximity;
        host.wires.retain(|&(agent, handle)| {
            let kept = entries.iter().any(|e| e.agent == agent);
            if !kept {
                service.release(handle);
            }
            kept
        });
        for e in &entries {
            if host.wires.iter().all(|&(a, _)| a != e.agent)
                && let Some(name) = self.targeting.name(e.agent)
            {
                host.wires.push((e.agent, service.submit_wire(name)));
            }
        }
        let rows: Vec<Row> = entries
            .iter()
            .map(|e| Row {
                agent: e.agent,
                action: e.action,
                name: host.wires.iter().find(|&&(a, _)| a == e.agent).map_or_else(
                    || LabelText::Authored(eden_client::ui_art::RichText::default()),
                    |&(_, h)| LabelText::Client(TextSlot::new(StringKey::Wire(h))),
                ),
                item: (e.action == eden_client::world_action::WorldAction::Pickup)
                    .then(|| self.targeting.item_id(e.agent))
                    .flatten()
                    .and_then(|item| self.inventory_host.item(item))
                    .map(|i| eden_client::qol::material_prices::ItemIcon {
                        file: i.data.file_id,
                        color: i.data.color,
                        flags: i.data.flags,
                        material: i.data.material,
                    })
                    .filter(|icon| icon.file != 0),
            })
            .collect();
        let selection = host.list.selection();
        let id = host.open(tree);
        if let Some(frame) = tree.control_mut::<ProximityInteractions>(id) {
            let same =
                frame.rows.len() == rows.len()
                    && frame.rows.iter().zip(&rows).all(|(a, b)| {
                        a.agent == b.agent && a.action == b.action && a.item == b.item
                    });
            if !same {
                frame.rows = rows;
            }
            frame.selection = selection;
            frame.pad_active = true;
        }
        // The selected entry's glyph (the activate badge over its agent),
        // while its default world action is not none.
        let glyph = self
            .proximity
            .list
            .selected()
            .map(|e| e.agent)
            .filter(|&agent| {
                self.targeting.world_action(agent, armed) != super::calls::WorldAction::None
            })
            .map(|agent| {
                (
                    agent,
                    eden_ui::game::proximity_interactions::ACTIVATE_BUTTON,
                )
            });
        self.names.set_glyph(tree, glyph);
    }

    /// RS click: the next entry.
    pub(super) fn proximity_next(&mut self) {
        self.proximity.list.next();
    }

    /// X: the selected entry's listed action, never with a call.
    pub(super) fn proximity_activate(&mut self) {
        use eden_client::world_action::WorldAction as W;
        if let Some(entry) = self.proximity.list.selected()
            && self.targeting.valid(entry.agent)
        {
            let action = match entry.action {
                W::Attack => super::calls::WorldAction::Attack,
                W::Follow => super::calls::WorldAction::Follow,
                W::Interact => super::calls::WorldAction::Interact,
                W::Pickup => super::calls::WorldAction::Pickup,
                W::Use => super::calls::WorldAction::Use,
                // Never listed (only 2, 3 and 5 join).
                W::Ui => super::calls::WorldAction::None,
            };
            self.world_action_on(entry.agent, action, false);
        }
    }
}

/// The shot page: three invented rows, the second selected.
pub(crate) const SHOT_PAGE: &str = "proximity";

impl WorldUi {
    /// The shot page asked: the frame with invented rows.
    pub fn proximity_shot(&mut self, tree: &mut Tree) {
        use eden_client::world_action::WorldAction as W;
        let host = &mut self.proximity;
        if !host.shot || host.frame.is_some() {
            return;
        }
        let id = host.open(tree);
        let mut rows = Vec::new();
        for (agent, action, name) in [
            (1, W::Interact, "Eden Merchant"),
            (2, W::Use, "Eden Chest"),
            (3, W::Pickup, "Eden Item"),
        ] {
            let name = LabelText::Authored(eden_client::ui_art::RichText::plain(name));
            rows.push(Row {
                agent,
                action,
                name,
                item: None,
            });
        }
        if let Some(frame) = tree.control_mut::<ProximityInteractions>(id) {
            frame.rows = rows;
            frame.selection = Some(1);
            frame.pad_active = true;
        }
    }
}
