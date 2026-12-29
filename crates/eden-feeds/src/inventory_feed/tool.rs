//! A kit's tool drag (`eden_client::inventory::use_tool`): a double click on a kit lights its
//! slot, plays the start sound and holds the tool's cursor; the slot under
//! the pointer lights while it takes the tool; the next press applies the
//! tool there (`CtoS 119` for a salvage kit, `108` for a generic tool, the
//! apply sound) or, anywhere else, ends the drag. Assumed: any press ends it,
//! as do Escape and a world click (`crate::world_ui`, `crate::map_view`).
//!
//! An upgrade component's drag (kind `0xb`)
//! lights the items that take it; the press on one plays
//! the component apply's sound and keeps the drop for the upgrade
//! session (`crate::world_ui` `hud::upgrade`), which sends `CtoS 128`.
//!
//! The salvage kit applied is kept as the client keeps it, and read when the
//! salvage begins: the salvage window's route reads its tool
//! ([`InventoryHost::salvage_kit`]).
//!
//! Eden-original glue; the rules are `use_tool`'s.

use eden_client::inventory::tools::{self, Kind};
use eden_client::inventory::use_tool::{self, ToolMode, effect};
use eden_ui::game::cursor::CursorKind;
use eden_ui::game::inventory::storage::StorageWindow;
use eden_ui::game::inventory::{play_on_page, set_tool_marks};
use eden_ui::game::{FrameId, Tree, UiSound};

use super::InventoryHost;

/// GWToolbox's `auto_reuse_salvage_kit` / `auto_reuse_id_kit`
/// (`InventoryManager.cpp` `OnPostUIMessage` 1199–1235): a kit applied by its
/// drag is held again once its uses change. Without GWToolbox's 500 ms window
/// (Eden's salvage waits on its window's choice); a kit gone, used up or
/// another drag started drops the wait.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) struct KitReuse {
    drag: ToolDrag,
    uses: u32,
}

/// The tool cursors carry no hotspot.
const HOTSPOT: [u16; 2] = [0, 0];

/// The drag in progress.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) struct ToolDrag {
    kit: u32,
    mode: ToolMode,
    /// The kit's page and slot (the light cell).
    page: FrameId,
    slot: usize,
    /// The tree's presses when it started ([`Tree::presses`]): the next one
    /// is the click.
    presses: u32,
}

impl InventoryHost {
    /// The bag pages a tool can be held over: the Inventory Bags window's,
    /// the equipment window's docked bag while it shows, the storage window's page.
    pub(super) fn bag_pages(&self, tree: &Tree) -> Vec<FrameId> {
        let mut pages: Vec<_> = self.window.as_ref().map_or_default(|w| w.pages().to_vec());
        pages.extend(self.equip.as_ref().and_then(|e| e.docked_page(tree)));
        pages.extend(self.storage.as_ref().map(StorageWindow::page));
        pages
    }

    /// The page, slot and item under `point` (absolute).
    fn slot_item_under(&self, tree: &mut Tree, point: [f32; 2]) -> Option<(FrameId, usize, u32)> {
        if let Some(w) = self.window.as_ref()
            && let Some((bag, slot)) = w.slot_under(tree, point)
        {
            let page = *w.pages().get(bag)?;
            return Some((page, slot, self.item_at(bag, slot)?));
        }
        if let Some(e) = self.equip.as_ref()
            && let Some((bag, slot)) = e.docked_under(tree, point)
        {
            let page = e.docked_page(tree)?;
            return Some((
                page,
                slot,
                self.storage_item(u8::try_from(bag).ok()?, slot)?,
            ));
        }
        let s = self.storage.as_ref()?;
        let (pane, slot) = s.active_pane().zip(s.slot_under(tree, point))?;
        Some((s.page(), slot, self.storage_item(pane, slot)?))
    }

    /// Starts the tool drag of the kit `kit` used in `page`'s slot `slot`.
    pub(super) fn start_tool(
        &mut self,
        tree: &mut Tree,
        page: FrameId,
        slot: usize,
        kit: u32,
        mode: ToolMode,
    ) {
        tracing::info!(kit, kind = mode.kind(), "inventory: tool drag starts");
        self.kit_reuse = None;
        self.tool = Some(ToolDrag {
            kit,
            mode,
            page,
            slot,
            presses: tree.presses().0,
        });
        play_on_page(
            tree,
            page,
            UiSound {
                file_id: use_tool::START_SOUND,
            },
        );
    }

    /// Ends the tool drag; `true` when one was on.
    pub fn cancel_tool(&mut self, tree: &mut Tree) -> bool {
        let Some(t) = self.tool.take() else {
            return false;
        };
        tracing::info!(kit = t.kit, "inventory: tool drag ends");
        for page in self.bag_pages(tree) {
            set_tool_marks(tree, page, None, None);
        }
        tree.set_drag_cursor(None);
        true
    }

    /// A tool drag is on (a world click ends it, `crate::map_view`).
    pub const fn tool_active(&self) -> bool {
        self.tool.is_some()
    }

    /// The last salvage kit applied.
    pub const fn salvage_kit(&self) -> Option<u32> {
        self.salvage_kit
    }

    /// The kit waiting for re-use ([`KitReuse`]) is held again
    /// once its uses moved (none left, or gone: the wait ends); a drag
    /// already on keeps waiting.
    fn reuse_kit(&mut self, tree: &mut Tree) {
        let Some(r) = self.kit_reuse else {
            return;
        };
        if self.tool.is_some() {
            return;
        }
        let uses = self.store.item(r.drag.kit).map(tools::uses);
        if uses == Some(r.uses) {
            return;
        }
        self.kit_reuse = None;
        if uses.is_some_and(|u| u > 0) {
            let d = r.drag;
            self.start_tool(tree, d.page, d.slot, d.kit, d.mode);
        }
    }

    /// The upgrade drag's press (kind `0xb`): on an item that
    /// takes the component, the component is applied: its sound plays, and the
    /// drop is kept for the upgrade session ([`Self::take_upgrade_drops`]).
    fn drop_component(
        &mut self,
        tree: &mut Tree,
        component: u32,
        under: Option<(FrameId, usize, u32, u32)>,
    ) {
        let Some((page, _, target, e)) = under else {
            return;
        };
        if e != effect::UPGRADE {
            return;
        }
        let Some(inventory) = self.store.inventory_of(target) else {
            return;
        };
        let Some(apply) = use_tool::apply_component(&self.store, component, target) else {
            return;
        };
        tracing::info!(
            component,
            target,
            slot = apply.slot,
            "inventory: component applied"
        );
        play_on_page(
            tree,
            page,
            UiSound {
                file_id: apply.sound,
            },
        );
        self.upgrade_drops.push((apply, inventory));
    }

    /// The components dropped since the last call, each with its target's
    /// inventory.
    pub fn take_upgrade_drops(&mut self) -> Vec<(use_tool::ComponentApply, u16)> {
        std::mem::take(&mut self.upgrade_drops)
    }

    /// This frame's tool drag: the marks, the cursor, and a press's
    /// outcome. Runs after `page_feedback`.
    pub(super) fn tool_frame(&mut self, tree: &mut Tree) {
        self.reuse_kit(tree);
        let Some(t) = self.tool else {
            return;
        };
        if self.store.item(t.kit).is_none() {
            self.cancel_tool(tree);
            return;
        }
        // Not the held button: a finger that scrolls the bags holds one too,
        // and a tap is over by now, its pointer gone.
        let (count, at) = tree.presses();
        let pressed = count != t.presses;
        let point = if pressed { Some(at) } else { tree.pointer() };
        let under = point
            .and_then(|p| self.slot_item_under(tree, p))
            .map(|(page, slot, item)| {
                let e = use_tool::target_effect(&self.store, t.mode, item, t.kit);
                (page, slot, item, e)
            });
        if pressed && t.mode == ToolMode::Upgrade {
            self.drop_component(tree, t.kit, under);
            self.cancel_tool(tree);
            return;
        }
        if pressed {
            let sent = under.and_then(|(page, _, item, e)| {
                use_tool::apply(&self.store, t.mode, item, t.kit, e).map(|c| (page, item, c))
            });
            if let Some((page, item, command)) = sent {
                tracing::info!(kit = t.kit, item, ?command, "inventory: tool applied, sent");
                if t.mode == ToolMode::Salvage {
                    self.salvage_kit = Some(t.kit);
                }
                self.commands.push(command);
                let reused = self.store.item(t.kit).and_then(|k| {
                    let on = match tools::kind(k) {
                        Kind::IdentificationKit => self.features.reuse_id_kit,
                        Kind::SalvageKit | Kind::ExpertSalvageKit | Kind::PerfectSalvageKit => {
                            self.features.reuse_salvage_kit
                        }
                        Kind::Other => false,
                    };
                    on.then(|| tools::uses(k))
                });
                play_on_page(
                    tree,
                    page,
                    UiSound {
                        file_id: use_tool::APPLY_SOUND,
                    },
                );
                self.cancel_tool(tree);
                self.kit_reuse = reused.map(|uses| KitReuse { drag: t, uses });
                return;
            }
            self.cancel_tool(tree);
            return;
        }
        let lit = under.filter(|&(.., e)| e != effect::NONE);
        for page in self.bag_pages(tree) {
            let source = (page == t.page).then_some(t.slot);
            let slot = lit.filter(|&(p, ..)| p == page).map(|(_, s, ..)| s);
            set_tool_marks(tree, page, source, slot);
        }
        let e = under.map_or(effect::NONE, |(.., e)| e);
        tree.set_drag_cursor(Some(CursorKind::Layered {
            files: t.mode.cursor(e),
            hotspot: HOTSPOT,
        }));
    }
}

#[cfg(test)]
mod tests {
    use eden_client::inventory::{
        BagId, HighDetail, InventoryUpdate, ItemData, ItemOrder, PLAYER_INVENTORY_KIND, bag_type,
    };
    use eden_ui::game::{FaceHeights, GameInput, Resources, ScaleInputs, UiScale, UiScaleLevel};

    use super::*;

    const INV: u16 = 1;
    const BAG: BagId = BagId(5);
    /// A salvage kit (tool 2) in slot 0, a plain weapon in slot 1.
    const KIT: u32 = 1;
    const WEAPON: u32 = 2;

    fn tree() -> Tree {
        let res = Resources::synthetic(FaceHeights {
            per_step: vec![12, 14, 16, 22, 26],
            base: 12,
        });
        Tree::new(UiScale::new(
            ScaleInputs::desktop(UiScaleLevel::Normal),
            &res.heights(0),
            [1280, 800],
        ))
    }

    fn put(host: &mut InventoryHost, id: u32, item_type: u8, codes: Vec<u32>, slot: u8) {
        assert!(host.store.apply(InventoryUpdate::Detail {
            item: id,
            data: ItemData {
                file_id: 1,
                item_type,
                material: 0,
                color: 0,
                value: 0,
                flags: 0x100_0000,
            },
            formula: 0x10,
            salvageable: 0,
            high: Some(HighDetail {
                model_id: 0,
                count: 1,
                name: None,
                codes,
            }),
        }));
        assert!(host.store.apply(InventoryUpdate::Place {
            inventory: INV,
            item: id,
            bag: BAG,
            slot,
        }));
    }

    fn host(tree: &mut Tree) -> InventoryHost {
        let mut host = InventoryHost::default();
        assert!(host.store.apply(InventoryUpdate::Create {
            inventory: INV,
            kind: PLAYER_INVENTORY_KIND,
        }));
        assert!(host.store.apply(InventoryUpdate::AddBag {
            inventory: INV,
            bag_type: bag_type::INVENTORY,
            index: 0,
            bag: BAG,
            slots: 10,
            item: 0,
        }));
        // Code `0x25e`: tool 2, an expert salvage kit.
        put(
            &mut host,
            KIT,
            use_tool::KIT_TYPE,
            vec![(0x25e << 20) | (2 << 8)],
            0,
        );
        put(&mut host, WEAPON, 2, vec![], 1);
        host.toggle(tree);
        host
    }

    fn slot_centre(tree: &Tree, host: &InventoryHost, slot: usize) -> [f32; 2] {
        let page = host.bag_pages(tree)[0];
        let at = tree.abs_rect(page).expect("the page");
        let r = eden_ui::game::inventory::slot_rect(slot, eden_ui::game::inventory::columns(at.w));
        [at.x + r.x + r.w * 0.5, at.y + r.y + r.h * 0.5]
    }

    fn press(tree: &mut Tree, p: [f32; 2], pressed: bool) {
        tree.input(GameInput::PointerButton {
            pos: p,
            primary: true,
            pressed,
        });
    }

    /// Double click on the kit, release, click the weapon: `CtoS 119`, the
    /// kit kept for the route, the drag over.
    #[test]
    fn a_kit_applied_to_an_item_begins_the_salvage() {
        let mut tree = tree();
        let mut host = host(&mut tree);
        let page = host.bag_pages(&tree)[0];
        host.use_item(&mut tree, page, 0, KIT);
        assert!(host.tool_active());
        let target = slot_centre(&tree, &host, 1);
        tree.input(GameInput::PointerMoved(target));
        host.tool_frame(&mut tree);
        assert!(host.tool_active(), "no press yet");
        assert_eq!(host.commands, Vec::<ItemOrder>::new());
        press(&mut tree, target, true);
        host.tool_frame(&mut tree);
        assert_eq!(
            host.commands,
            [ItemOrder::SalvageBegin {
                inventory: INV,
                kit: KIT,
                item: WEAPON
            }]
        );
        assert_eq!(host.salvage_kit(), Some(KIT));
        assert!(!host.tool_active());
    }

    /// An axe prefix (usable, `0x10000`, target group `0x28`) double
    /// clicked, then pressed on an axe: the drop is kept for the session
    /// (slot 0), nothing is sent here, the drag ends.
    #[test]
    fn a_component_dropped_on_an_item_is_kept_for_the_session() {
        use eden_client::inventory::use_tool::upgrade_slot;
        const COMPONENT: u32 = 3;
        const AXE: u32 = 4;
        // The client's item types: an axe (type 2) takes group `0x28` and a
        // prefix.
        let mut tree = tree();
        let mut host = host(&mut tree);
        put(&mut host, AXE, 2, vec![], 3);
        put(
            &mut host,
            COMPONENT,
            8,
            vec![(0x25b << 20) | (0x28 << 8)],
            2,
        );
        let data = host.store.item(COMPONENT).map(|i| i.data).expect("put");
        assert!(host.store.apply(InventoryUpdate::Detail {
            item: COMPONENT,
            data: ItemData {
                flags: data.flags | use_tool::upgrade_flag::PREFIX,
                ..data
            },
            formula: 0,
            salvageable: 0,
            high: host.store.item(COMPONENT).and_then(|i| i.high.clone()),
        }));
        let page = host.bag_pages(&tree)[0];
        host.use_item(&mut tree, page, 2, COMPONENT);
        assert!(host.tool.is_some_and(|t| t.mode == ToolMode::Upgrade));
        let target = slot_centre(&tree, &host, 3);
        tree.input(GameInput::PointerMoved(target));
        host.tool_frame(&mut tree);
        press(&mut tree, target, true);
        host.tool_frame(&mut tree);
        let drops = host.take_upgrade_drops();
        assert_eq!(drops.len(), 1);
        assert_eq!(drops[0].0.target, AXE);
        assert_eq!(drops[0].0.slot, upgrade_slot::PREFIX);
        assert_eq!(drops[0].1, INV);
        assert_eq!(host.commands, Vec::<ItemOrder>::new());
        assert!(!host.tool_active());
    }

    /// With `auto_reuse_salvage_kit` on, the applied kit waits,
    /// then is held again once its uses move. Fails if `tool_frame` does not
    /// call `reuse_kit`.
    #[test]
    fn a_reused_salvage_kit_is_held_again_when_its_uses_move() {
        let mut tree = tree();
        let mut host = host(&mut tree);
        // The tool code, then `0x25e8` (an expert kit) and `0x2458` (uses).
        let codes = |uses: u32| vec![(0x25e << 20) | (2 << 8), 0x25e8_0200, 0x2458_0000 | uses];
        let detail = |host: &mut InventoryHost, uses| {
            let data = host.store.item(KIT).map(|i| i.data).expect("put");
            assert!(host.store.apply(InventoryUpdate::Detail {
                item: KIT,
                data,
                formula: 0x10,
                salvageable: 0,
                high: Some(HighDetail {
                    model_id: 0,
                    count: 1,
                    name: None,
                    codes: codes(uses),
                }),
            }));
        };
        detail(&mut host, 10);
        host.features.reuse_salvage_kit = true;
        let page = host.bag_pages(&tree)[0];
        host.use_item(&mut tree, page, 0, KIT);
        let target = slot_centre(&tree, &host, 1);
        tree.input(GameInput::PointerMoved(target));
        host.tool_frame(&mut tree);
        press(&mut tree, target, true);
        host.tool_frame(&mut tree);
        assert_eq!(host.commands.len(), 1, "applied");
        host.tool_frame(&mut tree);
        assert!(!host.tool_active(), "the uses did not move: it waits");
        detail(&mut host, 9);
        host.tool_frame(&mut tree);
        assert!(host.tool_active(), "held again");
    }

    /// A kit in hand and a finger: a swipe that begins on the weapon scrolls
    /// the bags and salvages nothing, the kit stays in hand; a tap whose press
    /// and release come in one frame, the pointer gone after it, applies it.
    /// Fails if the button's state (`has_capture`) or the pointer is asked
    /// instead of `Tree::presses`.
    #[test]
    fn a_finger_scrolls_the_bags_with_a_kit_and_a_tap_applies_it() {
        use eden_ui::game::widgets::scroll_view::ScrollView;
        let mut tree = tree();
        tree.set_touch_slop(Some(12.0));
        let mut host = host(&mut tree);
        let page = host.bag_pages(&tree)[0];
        let view = tree.parent(page).expect("the bags' view");
        tree.control_mut::<ScrollView>(view)
            .expect("it scrolls")
            .set_content_height(10_000.0);
        host.use_item(&mut tree, page, 0, KIT);
        host.tool_frame(&mut tree);
        let target = slot_centre(&tree, &host, 1);
        press(&mut tree, target, true);
        host.tool_frame(&mut tree);
        let end = [target[0], target[1] - 30.0];
        tree.input(GameInput::PointerMoved(end));
        assert!(tree.swiping());
        host.tool_frame(&mut tree);
        press(&mut tree, end, false);
        tree.input(GameInput::PointerLeft);
        host.tool_frame(&mut tree);
        assert_eq!(host.commands, Vec::<ItemOrder>::new());
        assert!(host.tool_active(), "still in hand");

        let view = tree.control_mut::<ScrollView>(view).expect("the view");
        view.set_pos(0);
        press(&mut tree, target, true);
        press(&mut tree, target, false);
        tree.input(GameInput::PointerLeft);
        host.tool_frame(&mut tree);
        assert_eq!(host.commands.len(), 1, "salvaged");
        assert!(!host.tool_active());
    }

    /// The kit itself refuses the tool: a press on it ends the drag and
    /// sends nothing.
    #[test]
    fn a_press_on_a_refusing_slot_ends_the_drag() {
        let mut tree = tree();
        let mut host = host(&mut tree);
        let page = host.bag_pages(&tree)[0];
        host.use_item(&mut tree, page, 0, KIT);
        let kit = slot_centre(&tree, &host, 0);
        tree.input(GameInput::PointerMoved(kit));
        host.tool_frame(&mut tree);
        press(&mut tree, kit, true);
        host.tool_frame(&mut tree);
        assert_eq!(host.commands, Vec::<ItemOrder>::new());
        assert!(!host.tool_active());
        assert_eq!(host.salvage_kit(), None);
    }
}
