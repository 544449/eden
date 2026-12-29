//! An item's names as plain text, for UI that needs the words rather than a
//! drawn label (GWToolbox's `InventoryManager` `PendingItem::set`,
//! `origin/dev`): the complete name in the session's language and GWToolbox's
//! English "wiki name".
//!
//! | here | client / GWToolbox |
//! |---|---|
//! | [`ItemName::name`] | The coded name `(item, 0xff, 0)`, the client's complete name ([`naming::coded_name_with`]), decoded in the session's language |
//! | [`wiki_coded_name`] | `ItemDescriptionHandler::GetItemEncNameWithoutMods`: the base name, with the prefix only when `!IsPrefixUpgradable` (interaction bit 14 set) and the suffix only when `!IsSuffixUpgradable` (bit 15 set), in `0xa31` / `0xa30` / `0xa33` (`GetName`'s `0x931` / `0x930` / `0x933`) |
//! | [`ItemName::name_en`] | `wiki_name->language(English)`: the wiki name decoded in English; GWToolbox's "Wiki" search and `GWMarketWindow::SearchItem` both take it |
//!
//! GWToolbox finds the affixes by scanning the complete name for the
//! undyed templates' units (`wcschr`); [`wiki_coded_name`] takes them from
//! the composer's parts ([`naming::name_parts`]) instead, so a count does
//! not hide them. Type 8's name (`0xdbc5`) matches no template: the base
//! name. **OURS:** a dye colour is never kept (GWToolbox drops a prefix too
//! when the item is dyed, `0x932` matching none of its templates; the
//! prefix is kept here), and a nested suffix (a ranked attribute, a skill)
//! is left out where GWToolbox's scan, which stops at the first `0x1`,
//! would cut it short.
//!
//! The decode is the string service's ([`StringService::request_in`], one
//! named-language job per name), so nothing here reads a table. A wire
//! literal (a customised item's character name) is a parameter slot and is
//! left out of the plain text (only `eden-ui` reads it).
//!
//! Source: behaviour transcribed from GWToolbox++
//! `ItemDescriptionHandler.cpp`, `InventoryItem.h`, `InventoryManager.cpp`
//! (`origin/dev`).

use std::collections::{BTreeMap, BTreeSet};

use eden_text::{TERM_FINAL, TERM_INTERMEDIATE, encode_u32};

use crate::inventory::Item;
use crate::inventory::naming::{self, AffixB, ItemTables, affix, name_parts};
use crate::ui_art::RunContent;
use crate::ui_strings::{Language, StringKey, StringService, UiText, WireHandle, WireText};

#[cfg(test)]
mod tests;

/// `IsPrefixUpgradable` is this interaction bit clear.
const PREFIX_FIXED: u32 = 1 << 14;
/// `IsSuffixUpgradable` is this interaction bit clear.
const SUFFIX_FIXED: u32 = 1 << 15;

/// `GetItemEncNameWithoutMods`: the base name with only the affixes that are
/// part of it (not upgradable). `None` without high detail or a base name.
#[must_use]
pub fn wiki_coded_name(item: &Item, tables: &dyn ItemTables) -> Option<WireText> {
    let base = item.high.as_ref()?.name.as_ref()?;
    if item.data.item_type == naming::TYPE_UPGRADE {
        return Some(base.clone());
    }
    let parts = name_parts(item, naming::flag::NONE, tables);
    let flags = item.data.flags;
    let prefix = parts.affix_a.filter(|_| flags & PREFIX_FIXED != 0);
    let suffix = match parts.affix_b {
        Some(AffixB::Rune(id) | AffixB::Text(id)) if flags & SUFFIX_FIXED != 0 => Some(id),
        _ => None,
    };
    let (template, affixes) = match (prefix, suffix) {
        (Some(a), Some(b)) => (affix::AB[0], vec![a, b]),
        (Some(a), None) => (affix::A, vec![a]),
        (None, Some(b)) => (affix::B[0], vec![b]),
        (None, None) => return Some(base.clone()),
    };
    let base = base.units();
    let base = base.strip_suffix(&[TERM_FINAL]).unwrap_or(base);
    let mut units = encode_u32(template);
    units.push(eden_text::PARAM_SEGMENT_FIRST);
    units.extend_from_slice(base);
    units.push(TERM_INTERMEDIATE);
    for (tag, id) in (eden_text::PARAM_SEGMENT_FIRST + 1..).zip(affixes) {
        units.push(tag);
        units.extend(encode_u32(id));
        units.push(TERM_INTERMEDIATE);
    }
    units.push(TERM_FINAL);
    crate::chat::line::valid(&units).then(|| WireText::from_wire(units))
}

/// An item's decoded names ([`ItemNames::get`]).
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct ItemName {
    /// The complete name in the session's language.
    pub name: String,
    /// GWToolbox's wiki name in English ([`wiki_coded_name`]).
    pub name_en: String,
}

/// One item's two texts: the coded strings asked for, their handles, the
/// epoch asked under, and what landed.
#[derive(Debug)]
struct Entry {
    coded: [WireText; 2],
    handles: [WireHandle; 2],
    epoch: u32,
    landed: [Option<String>; 2],
}

/// Resolves items' names through the string service: [`ItemNames::request`]
/// each frame an item is shown, [`ItemNames::poll`] after the service's
/// `poll`, then [`ItemNames::get`]. A language change asks again; a changed
/// name (an identify, a new upgrade) is composed and asked for anew.
#[derive(Debug, Default)]
pub struct ItemNames {
    entries: BTreeMap<u32, Entry>,
    /// Released handles whose result may still land (taken and dropped).
    released: BTreeSet<WireHandle>,
}

impl ItemNames {
    /// Asks for `item`'s names (item id `id`) unless they are asked for or
    /// landed under this epoch. English falls back to the session's language
    /// when the install has no English row.
    pub fn request(
        &mut self,
        service: &mut StringService,
        id: u32,
        item: &Item,
        tables: &dyn ItemTables,
    ) {
        let (Some(name), Some(wiki)) = (
            naming::coded_name_with(item, naming::flag::ALL, 0, tables),
            wiki_coded_name(item, tables),
        ) else {
            self.forget(service, id);
            return;
        };
        let coded = [name, wiki];
        let epoch = service.epoch();
        if let Some(e) = self.entries.get(&id) {
            if e.coded == coded && e.epoch == epoch {
                return;
            }
            if e.coded != coded {
                self.forget(service, id);
            }
        }
        let entry = self.entries.entry(id).or_insert_with(|| Entry {
            handles: [
                service.submit_wire(coded[0].clone()),
                service.submit_wire(coded[1].clone()),
            ],
            coded,
            epoch,
            landed: [None, None],
        });
        entry.epoch = epoch;
        entry.landed = [None, None];
        let current = service.language();
        let [name, en] = entry.handles;
        service.request_in(StringKey::Wire(name), current);
        if !service.request_in(StringKey::Wire(en), Language::ENGLISH) {
            service.request_in(StringKey::Wire(en), current);
        }
    }

    /// Takes this tracker's landed results (after `StringService::poll`).
    pub fn poll(&mut self, service: &mut StringService) {
        let ours: BTreeMap<WireHandle, (u32, usize)> = self
            .entries
            .iter()
            .flat_map(|(&id, e)| {
                e.handles
                    .iter()
                    .enumerate()
                    .map(move |(i, &h)| (h, (id, i)))
            })
            .collect();
        let released = &self.released;
        let landed = service.poll_in(|_, key| {
            matches!(key, StringKey::Wire(h) if ours.contains_key(&h) || released.contains(&h))
        });
        for (_, l) in landed {
            let StringKey::Wire(h) = l.key else {
                continue;
            };
            self.released.remove(&h);
            if let Some(&(id, i)) = ours.get(&h)
                && let Some(slot) = self.entries.get_mut(&id).and_then(|e| e.landed.get_mut(i))
            {
                *slot = Some(l.result.map_or_default(|t| plain(&t)));
            }
        }
    }

    /// `id`'s names once both landed (a failed decode is empty text).
    #[must_use]
    pub fn get(&self, id: u32) -> Option<ItemName> {
        let [Some(name), Some(name_en)] = &self.entries.get(&id)?.landed else {
            return None;
        };
        Some(ItemName {
            name: name.clone(),
            name_en: name_en.clone(),
        })
    }

    /// Drops every item (the owner closed).
    pub fn release(&mut self, service: &mut StringService) {
        let ids: Vec<u32> = self.entries.keys().copied().collect();
        for id in ids {
            self.forget(service, id);
        }
    }

    fn forget(&mut self, service: &mut StringService, id: u32) {
        if let Some(e) = self.entries.remove(&id) {
            for (h, landed) in e.handles.into_iter().zip(e.landed) {
                service.release(h);
                if landed.is_none() {
                    self.released.insert(h);
                }
            }
        }
    }
}

/// A resolved string's text runs (slots, wire literals, left out).
#[must_use]
pub fn plain(text: &UiText) -> String {
    text.rich()
        .runs
        .iter()
        .filter_map(|r| match &r.content {
            RunContent::Text(t) => Some(t.as_slice()),
            RunContent::Slot(_) => None,
        })
        .flatten()
        .collect()
}
