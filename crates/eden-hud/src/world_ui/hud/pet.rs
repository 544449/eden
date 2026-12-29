//! The pet panels (`eden_ui::game::pet_panel`): the player's pet and the
//! pets of the player's heroes, each opened and closed by its pet button in
//! the party window, its clicks as the client's pet commander button sends
//! them.
//!
//! - **Open.** A pet button toggles its pet's panel (the client's toggle:
//!   close when open, else open). Assumed: a pet first seen opens its panel
//!   when its slot's preference-window row is visible, as a hero's commander
//!   panel does. The close box closes it until its button opens it again.
//! - **Slot.** The player's pet takes slot 0, a hero's pet slot `1 + n`,
//!   `n` the hero's commander slot (`PetCommanderHero0..6`).
//! - **Gone.** A pet leaving closes its panel (the client destroys the frame
//!   when its pet goes).
//! - **Fight tip.** The Fight button's tip names the pet and whom it would
//!   attack ([`FightTarget`]); "(Unknown)" for an agent out of view.

use eden_feeds::wire_release::release_all;
use std::collections::{BTreeMap, BTreeSet};

use eden_client::agent_text::names;
use eden_client::game_order::GameOrder;
use eden_client::qol::pet_hotkey::{self, Pet, PetOrder};
use eden_client::ui_strings::{StringKey, StringService, WireHandle, WireText};
use eden_ui::game::pet_panel::{PetAction, PetPanel, PetView, slot_window};
use eden_ui::game::stat_globe::StatView;
use eden_ui::game::{Notify, Tree, ViewportId};

use eden_client::inventory::ItemOrder;

/// The title: "Pet %num1%: %str1%".
const TITLE: u32 = 0xf727;
/// The name of a pet with no pet data.
const NO_NAME: u32 = 0x2c0;

/// One pet as the HUD projects it.
#[derive(Clone, Debug)]
pub(crate) struct PetRow {
    /// The pet's record.
    pub pet: Pet,
    /// The panel's slot: 0 the player's pet, `1 + n` hero commander slot
    /// `n`'s.
    pub slot: usize,
    /// Its coded name (`178`'s).
    pub name: Option<Vec<u16>>,
    /// Its number in the party window: the player's active heroes, then
    /// its place among the pets.
    pub number: u32,
    /// The health bar.
    pub health: StatView,
    /// The Fight button's tip's names.
    pub fight: FightNames,
}

/// The Fight button's tip: the pet's coded name, and the agent it would attack.
/// A name is `None` for an agent that is no character in view (the client's
/// "(Unknown)").
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub(crate) struct FightNames {
    /// The pet's.
    pub pet: Option<WireText>,
    /// Whom.
    pub target: FightTarget,
}

/// Whom the Fight button's tip names.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub(crate) enum FightTarget {
    /// The pet's own target (its record's): `0xdbde`.
    Own(Option<WireText>),
    /// No own target; the selection, a neutral or hostile character:
    /// `0xdbdd`.
    Selected(Option<WireText>),
    /// Neither: `0xdbdf`, the pet alone.
    #[default]
    Nobody,
}

/// The Fight tip's text for `names` (`None`: the mode's own tip).
fn fight_text(names: &FightNames) -> Option<WireText> {
    /// The pet's own target.
    const OWN: u32 = 0xdbde;
    /// A hostile selection.
    const SELECTED: u32 = 0xdbdd;
    /// The pet alone.
    const ALONE: u32 = 0xdbdf;
    let unknown = || names::hero_name(NO_NAME);
    let pet = names.pet.clone().or_else(unknown)?;
    match &names.target {
        FightTarget::Own(n) => names::naming_two(OWN, &pet, &n.clone().or_else(unknown)?),
        FightTarget::Selected(n) => names::naming_two(SELECTED, &pet, &n.clone().or_else(unknown)?),
        FightTarget::Nobody => names::naming(ALONE, &pet, None),
    }
}

/// A submitted text kept while it stays (`held`): the key for `text`, the
/// one it replaced going to `stale`.
fn keep_text(
    held: &mut Option<(WireText, WireHandle)>,
    stale: &mut Vec<WireHandle>,
    service: &mut StringService,
    text: Option<WireText>,
) -> Option<StringKey> {
    if let (Some((built, handle)), Some(t)) = (&*held, &text)
        && built == t
    {
        return Some(StringKey::Wire(*handle));
    }
    stale.extend(held.take().map(|(_, h)| h));
    let text = text?;
    let handle = service.submit_wire(text.clone());
    *held = Some((text, handle));
    Some(StringKey::Wire(handle))
}

/// A title's pet coded name and number, the text it was built from.
type TitleKey = (Option<Vec<u16>>, u32);

/// An open panel.
#[derive(Debug)]
struct Open {
    panel: PetPanel,
    /// The title's text, by the name and number it was built from.
    title: Option<(TitleKey, WireHandle)>,
    /// The Fight tip's text.
    tip: Option<(WireText, WireHandle)>,
}

/// The panels and their clicks.
#[derive(Debug, Default)]
pub(crate) struct PetHost {
    /// By pet.
    open: BTreeMap<u32, Open>,
    /// The pets whose panel is wanted open.
    wanted: BTreeSet<u32>,
    /// The pets of the rows already seen.
    seen: BTreeSet<u32>,
    /// The last rows' records, for a click's rule.
    pets: BTreeMap<u32, Pet>,
    /// The clicks' `22` + `21`, for the host to send.
    orders: Vec<ItemOrder>,
    /// Titles of panels the close box shut, released on the next frame.
    stale: Vec<WireHandle>,
}

/// The title for `row`: the template with the pet's coded name (else the
/// no-name string) and its number, kept in `title` while those stay.
fn title(
    title: &mut Option<(TitleKey, WireHandle)>,
    service: &mut StringService,
    row: &PetRow,
) -> StringKey {
    let wanted = (row.name.clone(), row.number);
    if let Some((built, handle)) = &*title
        && *built == wanted
    {
        return StringKey::Wire(*handle);
    }
    if let Some((_, old)) = title.take() {
        service.release(old);
    }
    let name = row
        .name
        .as_deref()
        .and_then(names::wire_name)
        .or_else(|| names::hero_name(NO_NAME));
    let Some(text) = name.and_then(|n| names::naming(TITLE, &n, Some(row.number))) else {
        return StringKey::Id(NO_NAME);
    };
    let handle = service.submit_wire(text);
    *title = Some((wanted, handle));
    StringKey::Wire(handle)
}

impl PetHost {
    /// Closes `pet`'s panel, if open; its title is released on the next
    /// frame.
    fn close(&mut self, tree: &mut Tree, pet: u32) {
        if let Some(o) = self.open.remove(&pet) {
            o.panel.close(tree);
            self.stale.extend(o.title.map(|(_, handle)| handle));
            self.stale.extend(o.tip.map(|(_, handle)| handle));
        }
    }

    /// Opens, updates or closes the panels for `rows`; `ready`: the tree
    /// holds the account's rows, so a pet first seen opens by its slot's
    /// row visible bit (none is decided before).
    pub(crate) fn frame(
        &mut self,
        tree: &mut Tree,
        service: &mut StringService,
        rows: &[PetRow],
        ready: bool,
    ) {
        let gone: Vec<u32> = self
            .open
            .iter()
            .filter(|(pet, o)| {
                !rows
                    .iter()
                    .any(|r| r.pet.agent == **pet && r.slot == o.panel.slot())
            })
            .map(|(&pet, _)| pet)
            .collect();
        for pet in gone {
            self.close(tree, pet);
        }
        let here = |p: &u32| rows.iter().any(|r| r.pet.agent == *p);
        self.wanted.retain(here);
        self.seen.retain(here);
        self.pets = rows.iter().map(|r| (r.pet.agent, r.pet)).collect();
        for row in rows {
            let pet = row.pet.agent;
            if ready && self.seen.insert(pet) {
                let kept = slot_window(row.slot)
                    .and_then(|k| tree.placements().rows.get(&k))
                    .is_some_and(|r| r.visible);
                if kept {
                    self.wanted.insert(pet);
                }
            }
            if !self.wanted.contains(&pet) {
                self.close(tree, pet);
                continue;
            }
            let mut held = self
                .open
                .remove(&pet)
                .map_or((None, None, None), |o| (Some(o.panel), o.title, o.tip));
            let fight_tip = keep_text(
                &mut held.2,
                &mut self.stale,
                service,
                fight_text(&row.fight),
            );
            let view = PetView {
                agent: pet,
                name: title(&mut held.1, service, row),
                mode: (row.pet.mode < pet_hotkey::AI_MODES).then_some(row.pet.mode),
                health: row.health,
                fight_tip,
                fight_enabled: !matches!(row.fight.target, FightTarget::Nobody),
            };
            let panel = match held.0 {
                Some(mut panel) => {
                    panel.update(tree, &view);
                    panel
                }
                None => PetPanel::open(tree, row.slot, &view),
            };
            self.open.insert(
                pet,
                Open {
                    panel,
                    title: held.1,
                    tip: held.2,
                },
            );
        }
        release_all(service, self.stale.drain(..));
    }

    /// A pet button on `pet`: its panel opens when closed, else closes (on
    /// the next frame).
    pub(crate) fn toggle(&mut self, pet: u32) {
        if !self.wanted.remove(&pet) {
            self.wanted.insert(pet);
        }
    }

    /// Whether `pet`'s panel is open.
    pub(crate) fn is_open(&self, pet: u32) -> bool {
        self.open.contains_key(&pet)
    }

    /// A notify on a panel: `true` when taken. `selected` is the active
    /// selection (the Fight button's target).
    pub(crate) fn on_notify(
        &mut self,
        tree: &mut Tree,
        notify: Notify,
        selected: Option<u32>,
    ) -> bool {
        let Some(action) = self.open.values().find_map(|o| o.panel.action(notify)) else {
            return false;
        };
        match action {
            PetAction::Mode { agent, mode } => {
                let pet = self.pets.get(&agent).copied();
                for order in pet_hotkey::orders(pet, mode, selected) {
                    let command = match order {
                        PetOrder::Target { agent, target } => {
                            GameOrder::CommandAiPriorityTarget { agent, target }
                        }
                        PetOrder::Mode { agent, mode } => GameOrder::CommandAiMode { agent, mode },
                    };
                    self.orders.push(ItemOrder::Game(command));
                }
            }
            PetAction::Closed { agent } => {
                self.wanted.remove(&agent);
                self.close(tree, agent);
            }
        }
        true
    }

    /// Each open panel's doll scene and the pet in it.
    pub(crate) fn dolls(&self) -> Vec<(ViewportId, u32)> {
        self.open
            .values()
            .map(|o| (o.panel.doll(), o.panel.agent()))
            .collect()
    }

    /// The clicks since the last call.
    pub(crate) fn take_orders(&mut self) -> Vec<ItemOrder> {
        std::mem::take(&mut self.orders)
    }

    /// The pets whose panel is open.
    pub(crate) fn open_pets(&self) -> Vec<u32> {
        self.open.keys().copied().collect()
    }

    /// `pet`'s effects row from its list, when its panel is open.
    pub(crate) fn set_effects(
        &mut self,
        tree: &mut Tree,
        pet: u32,
        list: &eden_client::effects::EffectList,
        rows: &dyn eden_client::skillbar::SkillRows,
    ) {
        if let Some(o) = self.open.get_mut(&pet) {
            o.panel.set_effects(tree, list, rows);
        }
    }

    /// Every open panel's upkeep row from the source store: the buffs its pet
    /// maintains, their tips naming the targets by `name`.
    pub(crate) fn set_upkeeps(
        &mut self,
        tree: &mut Tree,
        store: &eden_client::buffs::BuffStore,
        skills: Option<&eden_client::skill::SkillData>,
        name: impl Fn(u32) -> Option<StringKey>,
    ) {
        for o in self.open.values_mut() {
            o.panel.set_upkeep(tree, store, skills.cloned());
            o.panel
                .upkeep_row()
                .name_targets(tree, |agent| name(agent.0));
        }
    }

    /// The upkeep rows' clicks since the last call, as the upkeep
    /// monitor's (`alive`: whether the agent is valid).
    pub(crate) fn take_upkeep_actions(
        &mut self,
        tree: &mut Tree,
        alive: impl Fn(u32) -> bool,
    ) -> Vec<eden_client::buffs::UpkeepAction> {
        self.open
            .values()
            .flat_map(|o| {
                o.panel
                    .upkeep_row()
                    .take_actions(tree, false, |a| alive(a.0))
            })
            .collect()
    }

    /// `pet`'s open panel (a probe).
    #[cfg(test)]
    pub(crate) fn panel(&self, pet: u32) -> Option<&PetPanel> {
        self.open.get(&pet).map(|o| &o.panel)
    }
}

#[cfg(test)]
mod tests;
