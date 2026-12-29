//! The unlock blurb ("Hero Unlocked!") on the world UI
//! (`eden_ui::game::unlock_blurb`).
//!
//! - **The wire**: `23 UnlockedHero {hero, profession, a, b, flag}` (the
//!   item feed's `ItemMessage::Unlock`) → only with `flag == 0`, a blurb queued
//!   in `UnlockBlurb`.
//! - **The texts**: the title `0xd9e9`; the hero's name and description
//!   (`eden_client::party::hero_name_ids`, `hero_blurb_ids`).
//! - **The portrait**: the monster composite from the files `(a, b)`
//!   (`eden_client::party::hero_doll_kind`) on viewport [`PORTRAIT_DOLL`],
//!   while its blurb is current.
//! - **Shown**: chat channel 10 gets the encoded text `0xd9ea` with `(10,
//!   name)`.
//!
//! Eden-original glue; the rules are the module named above.

use std::time::Instant;

use eden_client::agent_model::AgentKind;
use eden_client::ui_strings::{StringKey, StringService, WireHandle};
use eden_link::game::{ItemMessage, MiscMessage};
use eden_ui::game::unlock_blurb::{BlurbEvent, UnlockBlurb, UnlockBlurbWindow};
use eden_ui::game::{Notify, Resources, Tree, ViewportId};

use super::WorldUi;

/// The shot page: an invented hero's blurb.
pub(crate) const SHOT_PAGE: &str = "unlock_blurb";

/// The current blurb's portrait scene: its own, for the reward screen's host
/// takes whatever arrives at `REWARD_MODEL`.
pub(crate) const PORTRAIT_DOLL: ViewportId = ViewportId(0x2a00);

/// The chat channel for the line.
const CHAT_CHANNEL: u8 = 10;

/// One unlock waiting for the window.
#[derive(Clone, Copy, Debug)]
struct Pending {
    hero: u32,
    models: [u32; 2],
    /// The shot page's invented hero.
    invented: bool,
}

/// A queued blurb's own state.
#[derive(Debug)]
struct Queued {
    id: u32,
    hero: u32,
    models: [u32; 2],
    wires: Vec<WireHandle>,
}

/// The window and its blurbs.
#[derive(Debug, Default)]
pub(crate) struct UnlockBlurbHost {
    window: Option<UnlockBlurbWindow>,
    pending: Vec<Pending>,
    queued: Vec<Queued>,
    last_tick: Option<Instant>,
    shot: bool,
}

/// Each hero's description (`eden_client::party::hero_blurb_ids`).
#[expect(
    clippy::unnecessary_wraps,
    reason = "callers chain it with ? beside other lookups"
)]
fn hero_blurbs() -> Option<&'static [u32]> {
    Some(eden_client::party::hero_blurb_ids())
}

/// `s` in the literal wrapper.
fn literal(s: &str) -> Vec<u16> {
    [0x108, 0x107]
        .into_iter()
        .chain(s.encode_utf16())
        .chain([0x1])
        .collect()
}

impl UnlockBlurbHost {
    /// A close box press: `true` when it was one.
    pub(crate) fn on_notify(&mut self, tree: &mut Tree, notify: Notify) -> bool {
        let (Notify::CloseClicked(frame), Some(w)) = (notify, self.window.as_mut()) else {
            return false;
        };
        w.close_clicked(tree, frame)
    }

    /// The shot page asked: an invented hero (no portrait model).
    pub(crate) fn want_shot(&mut self) {
        self.shot = true;
        self.pending.push(Pending {
            hero: 0,
            models: [0, 0],
            invented: true,
        });
    }

    /// Whether the shot page is shown.
    pub(crate) const fn is_shot(&self) -> bool {
        self.shot
    }

    /// The shot page closed.
    pub(crate) fn close_shot(&mut self, tree: &mut Tree) {
        if !self.shot {
            return;
        }
        self.shot = false;
        if let Some(w) = self.window.take() {
            tree.remove(w.window);
        }
        self.pending.clear();
        self.queued.clear();
    }

    /// The window's layout, by its landed texts (the measured pass).
    pub(crate) fn layout(&self, tree: &mut Tree, res: &mut Resources) {
        if let Some(w) = self.window.as_ref() {
            w.layout(tree, res);
        }
    }

    /// The current blurb's portrait request (the posse doll path).
    pub(crate) fn dolls(&self) -> Vec<(ViewportId, u32)> {
        self.current_hero()
            .map_or_default(|_| vec![(PORTRAIT_DOLL, 0)])
    }

    /// The current blurb's portrait subject: its hero's `115` model words.
    pub(crate) fn doll_kind(&self, viewport: ViewportId) -> Option<AgentKind> {
        if viewport != PORTRAIT_DOLL {
            return None;
        }
        let q = self.current_hero()?;
        eden_client::party::hero_doll_kind(q.models[0], q.models[1])
    }

    fn current_hero(&self) -> Option<&Queued> {
        let id = self.window.as_ref()?.current()?;
        self.queued.iter().find(|q| q.id == id)
    }
}

impl WorldUi {
    /// One item message: `23` with `flag == 0`.
    pub(in crate::world_ui) fn unlock_blurb_item(&mut self, m: &ItemMessage) {
        if let ItemMessage::Unlock(MiscMessage::HeroUnlocked {
            hero, values, flag, ..
        }) = m
        {
            tracing::info!(hero, flag, "StoC 23 hero unlocked");
            if *flag == 0 {
                self.unlock_blurb.pending.push(Pending {
                    hero: u32::from(*hero),
                    models: *values,
                    invented: false,
                });
            }
        }
    }

    /// Each frame: the asked blurbs, the timers, the layout; a shown one's
    /// line goes to chat.
    pub fn unlock_blurb_frame(
        &mut self,
        tree: &mut Tree,
        res: &mut Resources,
        service: &mut StringService,
    ) {
        let host = &mut self.unlock_blurb;
        let now = Instant::now();
        let dt = host
            .last_tick
            .replace(now)
            .map_or(0.0, |t| now.duration_since(t).as_secs_f32());
        for p in std::mem::take(&mut host.pending) {
            let mut wires = Vec::new();
            let mut wire = |s: &str, wires: &mut Vec<WireHandle>| {
                let w = eden_client::agent_text::names::wire_name(&literal(s))?;
                let h = service.submit_wire(w);
                wires.push(h);
                Some(StringKey::Wire(h))
            };
            let texts = if p.invented {
                // An invented hero for the shot page.
                wire("Eden Hero", &mut wires).zip(wire(
                    "An invented hero for Eden's shot page. A sellsword of the southern coast, \
                     quick with a blade and quicker with a story.",
                    &mut wires,
                ))
            } else {
                let index = usize::try_from(p.hero).ok();
                let name = index.and_then(|i| {
                    eden_feeds::party_feed::PartyHost::hero_name_key(u32::try_from(i).ok()?)
                });
                let desc = index
                    .and_then(|i| hero_blurbs()?.get(i).copied())
                    .map(StringKey::Id);
                name.zip(desc)
            };
            let Some((name, desc)) = texts else {
                tracing::info!(
                    hero = p.hero,
                    "hero unlocked: no name / description strings"
                );
                continue;
            };
            let w = host
                .window
                .get_or_insert_with(|| UnlockBlurbWindow::open(tree));
            let id = w.add(tree, &UnlockBlurb::hero(name, desc, Some(PORTRAIT_DOLL)));
            host.queued.push(Queued {
                id,
                hero: p.hero,
                models: p.models,
                wires,
            });
        }
        let mut chat = Vec::new();
        if let Some(w) = host.window.as_mut() {
            for e in w.advance(tree, res, if host.shot { 0.0 } else { dt }) {
                match e {
                    BlurbEvent::Shown(id) => {
                        if let Some(q) = host.queued.iter().find(|q| q.id == id)
                            && let Some(name_id) = eden_feeds::party_feed::PartyHost::hero_name_key(
                                q.hero,
                            )
                            .and_then(|k| match k {
                                StringKey::Id(n) => Some(n),
                                _ => None,
                            })
                            && !host.shot
                        {
                            chat.extend(eden_client::party::hero_unlocked_line(name_id));
                        }
                    }
                    BlurbEvent::Gone(id) => host.queued.retain(|q| {
                        if q.id == id {
                            for &h in &q.wires {
                                service.release(h);
                            }
                        }
                        q.id != id
                    }),
                }
            }
            w.layout(tree, res);
            if host.shot {
                for (_, f) in w.frames() {
                    tree.set_opacity(f, 1.0);
                }
            }
        }
        // The chat line: text `0xd9ea` with the name as param 10.
        for units in chat {
            self.chat.system_line(CHAT_CHANNEL, units);
        }
    }
}

#[cfg(test)]
mod tests {
    use eden_link::game::{ItemMessage, MiscMessage};

    use crate::world_ui::WorldUi;

    /// The dolls' scenes share one worker, and a host takes what arrives at
    /// its id: no two hosts have the same. Fails when the blurb's is at
    /// `0x2200` (the reward screen's).
    #[test]
    fn every_doll_scene_has_its_own_id() {
        use eden_ui::game as ui;
        let ids = [
            super::PORTRAIT_DOLL,
            crate::world_ui::agent_dialogue::PORTRAIT_DOLLS,
            ui::reward_screen::REWARD_MODEL,
            ui::pvp_item::PVP_DOLLS,
            ui::vendor::unlock_hero::CARD_DOLL,
            ui::vendor::guild_tabard::TABARD_DOLL,
            ui::hair_stylist::HAIR_DOLL,
            ui::mercenary_roster::MERC_DOLL,
            ui::dye::DYE_DOLL,
            ui::pet_panel::PET_DOLL,
            ui::book::cipher::MODEL_VIEWPORT,
            ui::armory::ARMORY_DOLL,
            ui::hero_panel::PANEL_DOLLS,
            ui::hero_window::PORTRAIT_DOLL,
            ui::skills_window::POSSE_DOLLS,
        ];
        let distinct: std::collections::BTreeSet<u32> = ids.iter().map(|v| v.0).collect();
        assert_eq!(distinct.len(), ids.len());
    }

    /// `23` with `flag 0` asks a blurb; a non-zero flag (the login's
    /// list, a hero unlock `(.., flag)`) asks none. The chat line is
    /// `0xd9ea(10 name)`. Fails when every `23` is taken.
    #[test]
    fn only_a_flag_zero_unlock_asks_a_blurb() {
        let mut ui = WorldUi::default();
        let unlock = |flag| {
            ItemMessage::Unlock(MiscMessage::HeroUnlocked {
                hero: 5,
                profession: 1,
                values: [100, 0],
                flag,
            })
        };
        ui.unlock_blurb_item(&unlock(1));
        assert!(ui.unlock_blurb.pending.is_empty());
        ui.unlock_blurb_item(&unlock(0));
        assert_eq!(ui.unlock_blurb.pending.len(), 1);
        let line = eden_client::party::hero_unlocked_line(0x1234).expect("valid");
        assert!(line.contains(&0x10A));
    }
}
