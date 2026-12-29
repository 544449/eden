//! The equipment window: its figure, the posse's and what each wears.

use eden_client::inventory::BagSlot;
use eden_client::ui_forms::UiForms;
use eden_ui::game::Tree;
use eden_ui::game::inventory::equipment::{DollRequest, EquipView, EquipmentWindow};
use eden_ui::game::inventory::posse::{CELLS as POSSE_CELLS, PosseView};

use super::{InventoryHost, pvp};

impl InventoryHost {
    /// Re-projects the Inventory dialog.
    pub fn refresh_equip(&mut self, tree: &mut Tree, forms: Option<&UiForms>) {
        let view = self.equip_view();
        if let (Some(e), Some(forms)) = (self.equip.as_mut(), forms) {
            e.update(tree, &view, forms);
        }
    }

    /// The doll's frame this frame, for the composition root: the posse
    /// roster's selection, else `agent` (the controlled one).
    pub fn doll_request(&self, tree: &mut Tree, agent: Option<u32>) -> Option<DollRequest> {
        self.equip
            .as_ref()?
            .doll_request(tree, self.doll_agent(agent))
    }

    /// The part of the doll's frame its buttons leave free
    /// ([`EquipmentWindow::doll_room`]); `None` while the dialog is closed.
    pub fn doll_room(&self, tree: &Tree) -> Option<[f32; 2]> {
        self.equip.as_ref()?.doll_room(tree)
    }

    /// The doll's agent: the posse roster's selection, else `controlled`.
    pub const fn doll_agent(&self, controlled: Option<u32>) -> Option<u32> {
        match self.posse_selected {
            Some(agent) => Some(agent),
            None => controlled,
        }
    }

    /// The active hero of `agent` (`114 HeroActivate`).
    pub fn hero_of(&self, agent: u32) -> Option<u16> {
        self.store
            .heroes()
            .find_map(|(a, h)| (a == agent).then_some(h.hero))
    }

    /// The posse roster's dolls this frame: each shown agent's scene
    /// (`equipment::INVENTORY_POSSE_DOLLS` + its cell); empty while the
    /// dialog is closed or the roster hidden (`posse::shown`).
    pub fn posse_dolls(&self) -> Vec<(eden_ui::game::ViewportId, u32)> {
        use eden_ui::game::inventory::equipment::INVENTORY_POSSE_DOLLS;
        use eden_ui::game::inventory::posse::{doll_viewport, shown};
        let view = PosseView {
            agents: self.posse.clone(),
            selected: None,
        };
        // The PvP window's portraits.
        let mut dolls = self.pvp.dolls();
        if self.equip.is_none() || !shown(&view) {
            return dolls;
        }
        dolls.extend(
            self.posse
                .iter()
                .enumerate()
                .map(|(i, &agent)| (doll_viewport(INVENTORY_POSSE_DOLLS, i), agent)),
        );
        dolls
    }

    /// The posse: the controlled agent and the player's heroes; a
    /// selection that left falls back to the player.
    pub fn set_posse(
        &mut self,
        tree: &mut Tree,
        forms: Option<&UiForms>,
        controlled: Option<u32>,
        heroes: Vec<u32>,
    ) {
        let posse: Vec<u32> = controlled
            .into_iter()
            .chain(heroes)
            .take(POSSE_CELLS)
            .collect();
        if posse == self.posse && self.female == self.female_shown {
            return;
        }
        self.female_shown = self.female;
        self.posse = posse;
        if self
            .posse_selected
            .is_some_and(|a| !self.posse.contains(&a))
        {
            self.posse_selected = None;
        }
        // The PvP window's portraits too.
        let pvp_posse = self.pvp_posse();
        self.pvp.set_posse(tree, pvp_posse);
        self.refresh_equip(tree, forms);
    }

    /// The posse with each agent's inventory, for
    /// the `PvP` window's portraits (the agent's inventory).
    pub(super) fn pvp_posse(&self) -> Vec<(u32, Option<u16>)> {
        let controlled = self.posse.first().copied();
        self.posse
            .iter()
            .map(|&a| (a, self.store.inventory_of_agent(a, controlled)))
            .collect()
    }

    /// The player's sex for the silhouettes; applied at the next refresh.
    pub const fn set_female(&mut self, female: bool) {
        self.female = female;
    }

    /// The selected hero's agent, when the pane shows a hero.
    pub(super) fn posse_hero(&self) -> Option<u32> {
        self.posse_selected
            .filter(|&a| self.posse.first() != Some(&a))
    }

    /// The equipped items the pane shows: the equipment pane's agent set,
    /// the selected agent's inventory.
    pub(super) fn shown_equipped(&self) -> Option<&[Option<u32>]> {
        let controlled = self.posse.first().copied();
        match self.posse_selected.or(controlled) {
            Some(agent) if Some(agent) != controlled => self
                .store
                .inventory_of_agent(agent, controlled)
                .and_then(|i| self.store.equipped_in(i)),
            _ => self.store.equipped(),
        }
    }

    /// Per equip slot, the controlled character's equipped item's
    /// flags (the `PvP` create's two modals).
    pub(super) fn equipped_flags(&self) -> pvp::EquippedFlags {
        let mut out = [None; 9];
        if let Some(items) = self.store.equipped() {
            for (o, id) in out.iter_mut().zip(items) {
                *o = id.and_then(|id| self.store.item(id)).map(|i| i.data.flags);
            }
        }
        out
    }

    /// Whether the equipment pane is open.
    pub const fn equipment_open(&self) -> bool {
        self.equip.is_some()
    }

    /// `ToggleInventoryWindow` (`0x8b`): the equipment pane, or closes it;
    /// nothing without the forms file.
    pub fn toggle_equipment(&mut self, tree: &mut Tree, forms: Option<&UiForms>) {
        if self.equip.is_some() {
            self.close_equipment(tree);
        } else {
            let view = self.equip_view();
            self.equip = forms.and_then(|f| EquipmentWindow::open(tree, f, &view));
            // The docked bag as it was left.
            self.restore_docked();
            self.refresh_equip(tree, forms);
        }
    }

    /// The equipped items as the pane draws them.
    pub(super) fn equip_view(&self) -> EquipView {
        let mut view = EquipView {
            gold: self.store.gold().0,
            stat_vis: self.store.stat_vis(),
            storage: self.mobile.side.is_some(),
            bundle: self.bundle,
            ..EquipView::default()
        };
        let controlled = self.posse.first().copied();
        let agent = self.posse_selected.or(controlled);
        let equipped = self.shown_equipped();
        view.female = self.female;
        (view.prebuilt, view.mission_map) = self.template_context;
        view.guild_level = self.guild_level;
        view.posse = PosseView {
            agents: self.posse.clone(),
            selected: agent,
        };
        if let Some(items) = equipped {
            for (slot, id) in view.slots.iter_mut().zip(items) {
                *slot = id.and_then(|id| self.slot_item(id));
            }
        }
        // The strip: each carried bag's own item.
        if let Some(player) = self.store.player() {
            for (i, slot) in (0u8..).zip(view.bags.iter_mut()) {
                *slot = player
                    .bag_at(BagSlot(i))
                    .and_then(|b| self.slot_item(b.item));
            }
        }
        view.docked = self
            .equip
            .as_ref()
            .and_then(EquipmentWindow::docked_bag)
            .and_then(|b| u8::try_from(b).ok())
            .and_then(|b| self.bag_view(BagSlot(b)));
        view.selected = self.chosen_place();
        view
    }
}
