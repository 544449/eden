//! GWToolbox's Account Inventory
//! (`eden_client::account_inv`) in the world. **OURS**; nothing is sent
//! but the gather's rerolls.
//!
//! - **The snapshot**: about once a second ([`CAPTURE_FRAMES`], **OURS**)
//!   the player's inventory is read into the account's snapshot (in an
//!   explorable the storage is not loaded, so the account's part is kept).
//!   It is written when the player leaves an outpost: GWToolbox saves in
//!   outposts only ("to avoid impacting gameplay", `PostMapLoad`), and on
//!   leaving one the snapshot holds the outpost's state, storage included.
//! - **The files** are under Eden's local data directory, per account:
//!   `AccountInventory/<key>.txt` (the friend aliases' files are
//!   `super::friend_alias`'s), `<key>` the
//!   chat log's digest of the account `Guid` (`chat_feed::disk`): never in
//!   `eden.container`, no name or `Guid` in a path. A test build touches
//!   no file. Reports name the path and the error only.
//! - **The window** lists the snapshot (`AccountInventory::rows`) in the
//!   list window (`SkillStatsWindow::open_titled`) while
//!   `EdenAccountInvWindow` is on; its close box turns the option off.
//!   A row is the item's location (the character, a hero, "(Chest)"), its icon
//!   and its name, as GWToolbox's items table; the hovered row shows the
//!   inventory's item tip of its kept name and description. The other accounts'
//!   files in the directory are listed after the account's, grey, unless
//!   `EdenAccountInvHideOtherAccounts`; `EdenAccountInvMergeStacks` merges
//!   (`account_inv::merge_stacks`); a "Model ID" filter box. With
//!   `EdenAccountInvGather` (off) it has GWToolbox's "Gather Inventories"
//!   button (`gather`): the only part that sends, and only after the player's
//!   press and yes.
//!
//! Eden-original glue; the rules are `eden_client::account_inv`'s.

use eden_feeds::wire_release::release_all;
use std::path::{Path, PathBuf};

use eden_client::account_inv::{self, AccountInventory, InvRow, Location};
use eden_client::agent_text::filter::MissionMap;
use eden_client::eden_text::EdenText;
use eden_client::options::{EdenPref, PrefId};
use eden_client::session::flow::AccountId;
use eden_client::ui_strings::{StringKey, StringService, WireHandle, WireText};
use eden_ui::game::skill_stats::{SkillStatsWindow, StatLine};
use eden_ui::game::{Notify, Resources, Tree};

use eden_base::saved_file::Held;

use eden_base::saved_file::Saved;

#[cfg(test)]
pub(super) use eden_base::account_store::{TEST_ROOT, set_test_root};
pub(super) use eden_base::account_store::{account_file, read, root, test_root};
use eden_base::saved_file::write;

pub mod gather;
// The account's window layout file.
pub mod layout_file;

/// The snapshot directory's name in Eden's local data directory.
pub const INVENTORY_DIR: &str = "AccountInventory";
/// The most other accounts' files read (**OURS**).
const MAX_OTHER_ACCOUNTS: usize = 32;
/// Frames between two reads of the inventory (**OURS**).
pub const CAPTURE_FRAMES: u32 = 60;
/// The window's frame name.
pub const FRAME_NAME: &str = "EdenAccountInventory";

/// The other accounts' snapshots under `root`: every `.txt` but
/// `own`, by file name, at most [`MAX_OTHER_ACCOUNTS`]; one that does not
/// read or decode is skipped (reported).
fn read_others(root: &Path, own: &Path) -> Vec<AccountInventory> {
    other_files(root, own)
        .into_iter()
        .filter_map(|path| {
            let text = read(&path, account_inv::MAX_FILE_BYTES)?;
            AccountInventory::decode(&text)
                .map_err(|e| eden_base::report(&format_args!("{}: {e}", path.display())))
                .ok()
        })
        .collect()
}

/// The other accounts' files under `root`: every `.txt` but `own`, by
/// file name, at most [`MAX_OTHER_ACCOUNTS`].
pub(super) fn other_files(root: &Path, own: &Path) -> Vec<PathBuf> {
    let Ok(dir) = std::fs::read_dir(root) else {
        return Vec::new();
    };
    let mut paths: Vec<PathBuf> = dir
        .filter_map(Result::ok)
        .map(|e| e.path())
        .filter(|p| p != own && p.extension().is_some_and(|e| e == "txt"))
        .collect();
    paths.sort();
    paths.truncate(MAX_OTHER_ACCOUNTS);
    paths
}

/// What a tag's sections were built from: GWToolbox's cache ignores a
/// settings change for 60 s; Eden's builds again on one (OURS).
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
struct TagInputs {
    switches: [bool; 4],
    colours: eden_client::qol::item_tag::Colours,
    language: u8,
    /// `high_price_threshold`.
    high_price: u32,
}

/// `name_tag_sections_cache` (`ItemTooltipModule.cpp` 420-436): per item,
/// its sections and when they were built, reused for 60 s; past 64 entries a
/// new item first drops the stale ones.
#[derive(Debug, Default)]
struct TagCache {
    inputs: TagInputs,
    entries: std::collections::BTreeMap<u32, (i64, Vec<(WireText, u32)>)>,
}

/// `current_time - built_time < 60`.
const TAG_CACHE_SECONDS: i64 = 60;
/// `name_tag_sections_cache.size() > 64`.
const TAG_CACHE_PRUNE: usize = 64;

impl TagCache {
    /// `item`'s sections built under `inputs` less than 60 s before `now`.
    fn get(&mut self, item: u32, inputs: TagInputs, now: i64) -> Option<Vec<(WireText, u32)>> {
        if self.inputs != inputs {
            self.inputs = inputs;
            self.entries.clear();
        }
        self.entries
            .get(&item)
            .filter(|(built, _)| now.saturating_sub(*built) < TAG_CACHE_SECONDS)
            .map(|(_, lines)| lines.clone())
    }

    /// `item`'s sections, built at `now`.
    fn put(&mut self, item: u32, inputs: TagInputs, now: i64, lines: Vec<(WireText, u32)>) {
        self.inputs = inputs;
        if !self.entries.contains_key(&item) && self.entries.len() > TAG_CACHE_PRUNE {
            self.entries
                .retain(|_, (built, _)| now.saturating_sub(*built) < TAG_CACHE_SECONDS);
        }
        self.entries.insert(item, (now, lines));
    }
}

/// The window's and the snapshot's state.
#[derive(Debug, Default)]
pub struct AccountInvHost {
    account: Option<AccountId>,
    /// The playing character's name (UTF-16; never logged).
    character: Option<Vec<u16>>,
    inv: AccountInventory,
    /// Whether the account's file did not read: then not saved over.
    held: Held,
    /// The other accounts' snapshots (read with the account's).
    others: Vec<AccountInventory>,
    /// The items as icon cells (`detailed_view` off).
    grid: bool,
    frames: u32,
    instance: Option<MissionMap>,
    /// The window's rows and their wire handles, while open.
    pub window: Option<SkillStatsWindow>,
    rows: Vec<InvRow>,
    wires: Vec<(WireText, WireHandle)>,
    /// Each line's tip texts (name, description).
    tips: Vec<(StringKey, Option<StringKey>)>,
    /// The hovered line and its rect, this frame.
    hovered: Option<(usize, eden_ui::game::Rect)>,
    /// The row tip's state.
    tip: eden_ui::game::widgets::item_tip::ItemTipLayer,
    /// The shot page's (the window open whatever the option).
    shot: bool,
    /// "Gather Inventories" (`gather`).
    pub gather: gather::GatherHost,
    /// The tooltip recap per hovered item, kept while the same
    /// items stay hovered (GWToolbox's `item_inventory.item_id` cache,
    /// `e69354062`).
    recaps: Vec<(u32, Vec<eden_ui::game::widgets::item_tip::AccountLine>)>,
    /// The ground item tags' sections (`name_tag_sections_cache`).
    tag_cache: TagCache,
    /// What the last write would have written (a test build's disk).
    #[cfg(any(test, feature = "test-support"))]
    pub written: Option<String>,
    /// The account's window layout file.
    layout_file: layout_file::LayoutHost,
}

impl Drop for AccountInvHost {
    fn drop(&mut self) {
        self.save_on_close();
    }
}

impl AccountInvHost {
    /// The logged-in account: its snapshot read.
    pub fn set_account(&mut self, account: AccountId) {
        if self.account == Some(account) {
            return;
        }
        self.account = Some(account);
        self.layout_file.set_account(account);
        let inventories = root(INVENTORY_DIR);
        self.others = inventories
            .as_ref()
            .map_or_default(|r| read_others(r, &account_file(r, account)));
        self.held = Held::default();
        self.inv = inventories
            .and_then(|r| {
                self.held.load(
                    &account_file(&r, account),
                    account_inv::MAX_FILE_BYTES,
                    AccountInventory::decode,
                )
            })
            .unwrap_or_default();
    }

    /// The shot page: the invented snapshot, the window open.
    pub fn open_shot(&mut self) {
        self.inv = account_inv::shot_inventory();
        self.shot = true;
    }

    /// Closes the window (a shot page's reset); the wire texts go with the
    /// next rows.
    pub fn close(&mut self, tree: &mut Tree) {
        self.shot = false;
        self.rows.clear();
        // Its row tip goes with it.
        self.hovered = None;
        if let Some(w) = self.window.take() {
            w.close(tree);
        }
    }

    /// The playing character (`StoC 181`'s, the Options' key).
    pub fn set_character(&mut self, name: &str) {
        self.character = Some(name.encode_utf16().collect());
    }

    /// The logged-in account (the Completion window's file).
    pub(super) const fn account(&self) -> Option<AccountId> {
        self.account
    }

    /// The playing character's name (the Completion
    /// window's).
    pub(super) fn character(&self) -> Option<&[u16]> {
        self.character.as_deref()
    }

    /// The world closing in an outpost (character select, quit) leaves it
    /// too: its last capture goes to the file, as on leaving it.
    fn save_on_close(&mut self) {
        if self.instance == Some(MissionMap::Outpost) && self.character.is_some() {
            self.save_inventory();
        }
    }

    /// The snapshot to its file; not over one that does not read
    /// ([`Held`]).
    fn save_inventory(&mut self) {
        let path = self
            .account
            .and_then(|account| Some(account_file(&root(INVENTORY_DIR)?, account)));
        if let Some(path) = &path {
            match self
                .held
                .before_save(path, account_inv::MAX_FILE_BYTES, AccountInventory::decode)
            {
                Saved::Unreadable(_) => return,
                Saved::Loaded(on_disk) => {
                    let since = std::mem::replace(&mut self.inv, on_disk);
                    self.inv.overlay(since);
                }
                Saved::Absent => {}
            }
        }
        let text = self.inv.encode();
        #[cfg(any(test, feature = "test-support"))]
        {
            self.written = Some(text.clone());
        }
        if let Some(path) = path {
            write(&path, &text);
        }
    }

    /// The hovered row's item tip (placed as an inventory slot's).
    pub(super) fn paint_tip(
        &mut self,
        tree: &Tree,
        out: &mut eden_ui::game::DrawList,
        res: &mut eden_ui::game::Resources,
    ) {
        use eden_ui::game::strings::TextSlot;
        use eden_ui::game::text::LabelText;
        use eden_ui::game::widgets::item_tip::{self, ItemTip};
        let Some((i, owner)) = self.hovered else {
            return;
        };
        let (Some(&(name, desc)), Some(placement)) = (self.tips.get(i), item_tip::placement(0))
        else {
            return;
        };
        let label = |k| LabelText::Client(TextSlot::new(k));
        let tip = ItemTip {
            name: label(name),
            description: desc.map(label),
            salvage: Vec::new(),
            prices: Vec::new(),
            nicholas: None,
            account: Vec::new(),
        };
        self.tip
            .paint(&[tip], owner, &placement, out, res, tree.scale());
    }

    /// `rows` as the list window's lines.
    fn lines(&mut self, service: &mut StringService) -> Vec<StatLine> {
        let language = service.language();
        // Each text's handles, one per line that had it.
        let mut old = std::collections::BTreeMap::<WireText, Vec<WireHandle>>::new();
        for (text, handle) in std::mem::take(&mut self.wires) {
            old.entry(text).or_default().push(handle);
        }
        let mut new = Vec::new();
        let mut key = |text: &WireText| {
            let handle = old
                .get_mut(text)
                .and_then(Vec::pop)
                .unwrap_or_else(|| service.submit_wire(text.clone()));
            new.push((text.clone(), handle));
            StringKey::Wire(handle)
        };
        let heroes = super::completion::hero_names();
        let grid = self.grid;
        let mut tips = Vec::with_capacity(self.rows.len());
        let lines = self
            .rows
            .iter()
            .map(|r: &InvRow| {
                let location = match &r.location {
                    Location::Chest => Some(StringKey::Eden {
                        text: EdenText::AccountInvChest,
                        num: None,
                    }),
                    Location::Character(name) => Some(key(name)),
                    Location::Hero(h) => heroes
                        .and_then(|n| n.get(usize::from(*h)))
                        .map(|&id| StringKey::Id(id)),
                };
                let name = key(&r.name);
                tips.push((name, r.desc.as_ref().map(&mut key)));
                let (file, color, flags, material) = r.icon;
                StatLine {
                    label: Some(name),
                    location,
                    icon: (file != 0).then_some(eden_client::qol::material_prices::ItemIcon {
                        file,
                        color,
                        flags,
                        material,
                    }),
                    // A merged stack's count, another account's grey,
                    // the model id for its filter; a grid cell shows any
                    // count past 1 (the row's name carries it).
                    numbers: if grid {
                        (r.quantity > 1).then(|| r.quantity.to_string())
                    } else {
                        r.count.map(|c| c.to_string())
                    }
                    .unwrap_or_default(),
                    dim: r.foreign,
                    model: (r.model_id != 0).then_some(r.model_id),
                    // GWToolbox's location text.
                    // In the UI language.
                    place: r
                        .place
                        .map(|(t, n)| eden_client::eden_text::resolve(t, n, language)),
                    ..StatLine::default()
                }
            })
            .collect();
        release_all(service, old.into_values().flatten());
        self.wires = new;
        self.tips = tips;
        lines
    }
}

impl super::WorldUi {
    /// The logged-in account (the shell's, once the world's UI is up).
    pub fn set_account(&mut self, account: AccountId) {
        self.account_inv.set_account(account);
        self.friend_alias.set_account(account);
    }

    /// The login's account blob's window records, or the session's rows
    /// once a map changed them: the client's windows' placements
    /// (`layout_file::LayoutHost::set_account_layout`).
    pub fn set_account_layout(&mut self, blob: &[u8], session: Option<&eden_ui::game::LayoutFile>) {
        self.account_inv
            .layout_file
            .set_account_layout(blob, session);
    }

    /// Whether the tree holds the account's window rows
    /// (`layout_file::LayoutHost::settled`).
    pub fn account_layout_settled(&self) -> bool {
        self.account_inv.layout_file.settled()
    }

    /// The shot pass (`shot_names`): the window's page only.
    pub(super) fn account_inv_shot(&mut self, tree: &mut Tree, service: &mut StringService) {
        if self.account_inv.shot {
            self.account_inv_frame(tree, service);
        }
    }

    /// GWToolbox's `show_account_inventory`: the hovered items'
    /// account-inventory recap (`eden_client::qol::account_recap`) handed to
    /// the item tip; none while the switch (or the Item Tooltip module) is
    /// off. Each item's recap is computed once while it stays hovered.
    pub(super) fn account_recap_frame(&mut self) {
        use eden_client::options::{EdenPref, PrefId};
        use eden_client::qol::account_recap;
        use eden_ui::game::widgets::item_tip::AccountLine;
        let get = |p| self.options.prefs().get(PrefId::Eden(p));
        if get(EdenPref::ShowAccountInventory) == 0 || get(EdenPref::ItemTooltipModule) == 0 {
            self.account_inv.recaps.clear();
            self.inventory_host.set_account_recaps(Vec::new());
            return;
        }
        let ids = self.inventory_host.tip_item_ids();
        let same = ids.len() == self.account_inv.recaps.len()
            && ids
                .iter()
                .zip(&self.account_inv.recaps)
                .all(|(id, (r, _))| id == r);
        if same {
            return;
        }
        let inv = &self.account_inv.inv;
        let store = &self.inventory_host;
        let language = self.chat_language();
        let recaps: Vec<(u32, Vec<AccountLine>)> = ids
            .into_iter()
            .map(|id| {
                let lines = store
                    .item(id)
                    .and_then(account_recap::key)
                    .map_or_default(|(model, name)| {
                        account_recap::lines(&account_recap::recap(inv, model, &name), language)
                    })
                    .into_iter()
                    .map(|l| AccountLine {
                        text: l.text,
                        grey: l.grey,
                    })
                    .collect();
                (id, lines)
            })
            .collect();
        self.account_inv.recaps.clone_from(&recaps);
        self.inventory_host.set_account_recaps(recaps);
    }

    /// GWToolbox's `show_nicholas_info`: the
    /// hovered items' Nicholas line (`eden_client::qol::nicholas_tip::line`,
    /// by the item's base coded name) handed to the item tip, composed once
    /// per hovered set; none while the switch (or the Item Tooltip module) is
    /// off.
    pub(super) fn nicholas_frame(&mut self) {
        let prefs = self.options.prefs();
        let on = prefs.get(PrefId::Eden(EdenPref::ShowNicholasInfo)) != 0
            && prefs.get(PrefId::Eden(EdenPref::ItemTooltipModule)) != 0;
        let ids = if on {
            self.inventory_host.tip_item_ids()
        } else {
            Vec::new()
        };
        if ids == self.inventory_host.nicholas_ids() {
            return;
        }
        let now = std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .map_or(0, |d| i64::try_from(d.as_secs()).unwrap_or(i64::MAX));
        let pre_searing = !ids.is_empty() && self.gold_pre_searing();
        let language = self.chat_language();
        let lines = ids
            .into_iter()
            .map(|id| {
                let line = self.inventory_host.item(id).and_then(|i| {
                    eden_client::qol::nicholas_tip::item_line(i, now, pre_searing, language)
                });
                (id, line)
            })
            .collect();
        self.inventory_host.set_nicholas_lines(lines);
    }

    /// GWToolbox's item name tag
    /// sections (`ItemTooltipModule.cpp` `OnUIMessage`
    /// `kSetAgentNameTagAttribs` 404–446): a hovered ("underlined") ground
    /// item's tag, unowned or the player's, takes the salvage materials
    /// (`show_salvage_info`), the Nicholas line (`show_nicholas_info`) and the
    /// account recap (`show_account_inventory`) under its name, a line each
    /// in its section's colour (`eden_client::qol::item_tag::lines`); empty
    /// otherwise. Eden draws them as the tag's title lines
    /// (`agent_text::AgentNames::set_title_lines`).
    pub(in crate::world_ui) fn item_tag_title(
        &mut self,
        agent: u32,
        hovered: bool,
        language: eden_client::ui_strings::Language,
    ) -> Vec<(WireText, u32)> {
        let now = std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .map_or(0, |d| i64::try_from(d.as_secs()).unwrap_or(i64::MAX));
        self.item_tag_title_at(agent, hovered, language, now)
            .unwrap_or_default()
    }

    /// [`Self::item_tag_title`] at `now` (Unix seconds): the sections come
    /// from [`TagCache`] while built less than 60 s ago for the same item.
    fn item_tag_title_at(
        &mut self,
        agent: u32,
        hovered: bool,
        language: eden_client::ui_strings::Language,
        now: i64,
    ) -> Option<Vec<(WireText, u32)>> {
        use eden_client::qol::{account_recap, item_tag, nicholas_tip, salvage_info};
        let prefs = self.options.prefs();
        // Every line here is the Item Tooltip module's.
        let tooltip = prefs.get(PrefId::Eden(EdenPref::ItemTooltipModule)) != 0;
        let on = |p| tooltip && prefs.get(PrefId::Eden(p)) != 0;
        let salvage_on = on(EdenPref::ShowSalvageInfo);
        let nicholas_on = on(EdenPref::ShowNicholasInfo);
        let account_on = on(EdenPref::ShowAccountInventory);
        let prices_on = on(EdenPref::TraderPrices);
        if !hovered || !(salvage_on || prices_on || nicholas_on || account_on) {
            return None;
        }
        let colours = eden_client::qol::colour::FeatureColours::from_prefs(prefs);
        let is_item = self
            .agent_types
            .get(&agent)
            .is_some_and(|t| t.object == Some(eden_client::target_cycle::type_word::ITEM));
        if !is_item {
            return None;
        }
        let item = self.name_context.identities.get(&agent)?.model_id;
        // `agent->owner && agent->owner != GetControlledCharacterId()`: skip.
        let owner = self
            .inventory_host
            .reservation_owner(item)
            .map_or(0, u32::from);
        if owner != 0 && Some(owner) != self.party_host.controlled() {
            return None;
        }
        let inputs = TagInputs {
            switches: [salvage_on, prices_on, nicholas_on, account_on],
            colours: item_tag::Colours {
                salvage: colours.salvage,
                price: colours.price,
                nicholas: colours.nicholas,
            },
            language: language.0,
            high_price: prefs.get(PrefId::Eden(EdenPref::HighPriceThreshold)),
        };
        if let Some(lines) = self.account_inv.tag_cache.get(item, inputs, now) {
            return Some(lines);
        }
        let pre_searing = nicholas_on && self.gold_pre_searing();
        let record = self.inventory_host.item(item)?;
        let salvage = salvage_on.then(|| salvage_info::of_item(record)).flatten();
        // `AppendPriceInfo` (the tip's switches: `TraderPrices`, Melandru's Accord).
        let prices = if prices_on {
            self.inventory_host.tag_prices(item)
        } else {
            Vec::new()
        };
        let nicholas = nicholas_on
            .then(|| nicholas_tip::item_line(record, now, pre_searing, language))
            .flatten();
        let account = if account_on {
            account_recap::key(record).map_or_default(|(model, name)| {
                account_recap::lines(
                    &account_recap::recap(&self.account_inv.inv, model, &name),
                    language,
                )
            })
        } else {
            Vec::new()
        };
        let labels = [
            eden_client::eden_text::template(EdenText::QolSalvageCommon, language),
            eden_client::eden_text::template(EdenText::QolSalvageRare, language),
        ];
        let lines = item_tag::lines(
            &item_tag::Sections {
                salvage: salvage.as_ref().map(|s| (s, labels)),
                prices: &prices,
                high_price: inputs.high_price,
                nicholas: nicholas.as_deref(),
                account: &account,
            },
            inputs.colours,
        );
        self.account_inv
            .tag_cache
            .put(item, inputs, now, lines.clone());
        Some(lines)
    }

    /// Each frame (with the string service): the snapshot, its write on
    /// leaving an outpost, and the window.
    pub fn account_inv_frame(&mut self, tree: &mut Tree, service: &mut StringService) {
        // The account's window placements; a moved client window goes to
        // the account save.
        self.account_inv.layout_file.frame(tree);
        if let Some(change) = self.account_inv.layout_file.take_account_change() {
            self.requests.push(super::WorldRequest::SaveWindows(change));
        }
        let instance = self.name_context.map.unwrap_or(super::VIEWER_MAP);
        let host = &mut self.account_inv;
        let left_outpost =
            host.instance == Some(MissionMap::Outpost) && instance != MissionMap::Outpost;
        host.instance = Some(instance);
        host.frames = host.frames.wrapping_add(1);
        if instance != MissionMap::Loading
            && host.frames.is_multiple_of(CAPTURE_FRAMES)
            && let Some(character) = host.character.clone()
            && let Some(mut captured) = account_inv::capture(self.inventory_host.store())
        {
            let outpost = instance == MissionMap::Outpost;
            if !outpost {
                captured.chest.clone_from(&host.inv.chest);
            }
            host.inv.update(&character, captured);
            // the gold update; the storage's with the panes.
            let (gold, storage) = self.inventory_host.store().gold();
            host.inv
                .set_gold(&character, gold, outpost.then_some(storage));
            host.gather.captures = host.gather.captures.saturating_add(1);
        }
        if left_outpost && host.character.is_some() {
            host.save_inventory();
        }
        // The button, its boxes and a scan's step.
        self.gather_frame(tree, instance);
        let host = &mut self.account_inv;
        let on = host.shot
            || self
                .options
                .prefs()
                .get(PrefId::Eden(EdenPref::AccountInvWindow))
                != 0;
        if !on {
            host.hovered = None;
            if let Some(w) = host.window.take() {
                w.close(tree);
            }
            return;
        }
        // The Options rows' filters.
        let filter = eden_client::account_inv::RowFilter::from_prefs(|p| {
            self.options.prefs().get(PrefId::Eden(p))
        });
        let rows = host.inv.window_rows(&host.others, filter);
        // `detailed_view` off is GWToolbox's grid.
        let grid = self
            .options
            .prefs()
            .get(PrefId::Eden(EdenPref::AccountInvDetailedView))
            == 0;
        let regrid = host.grid != grid;
        host.grid = grid;
        if host.window.is_none() || rows != host.rows || regrid {
            host.rows = rows;
            let lines = host.lines(service);
            if let Some(w) = host.window.as_ref() {
                w.update(tree, &lines);
            } else {
                let mut w = SkillStatsWindow::open_sized(
                    tree,
                    &lines,
                    EdenText::AccountInvTitle,
                    FRAME_NAME,
                    eden_ui::game::skill_stats::ACCOUNT_INV_WIDTH,
                );
                // GWToolbox's headers and item filter.
                w.enable_filter(tree);
                host.window = Some(w);
                self.gather_button(tree);
            }
        }
        let host = &mut self.account_inv;
        if let Some(w) = host.window.as_ref() {
            w.set_grid(tree, host.grid);
        }
        host.hovered = host.window.as_ref().and_then(|w| {
            let hovered = w.hovered_line(tree);
            // The shot page shows the first row's tip.
            if hovered.is_none() && host.shot {
                return Some((0, w.line_rect(tree, 0)?));
            }
            hovered
        });
    }

    /// The window's search and sort over the names as they land (each frame,
    /// after input).
    pub(super) fn account_inv_filter(&mut self, tree: &mut Tree, res: &mut Resources) {
        if let Some(w) = self.account_inv.window.as_ref() {
            w.sync_filter(tree, res);
        }
    }

    /// The window's close box turns the option off; its button and the
    /// gather boxes (`gather`).
    pub fn account_inv_notify(&mut self, n: Notify) -> bool {
        let button = self
            .account_inv
            .window
            .as_ref()
            .is_some_and(|w| w.button_pressed(n));
        if self.account_inv.gather.on_notify(button, n) {
            return true;
        }
        if !self
            .account_inv
            .window
            .as_ref()
            .is_some_and(|w| w.closes(n))
        {
            return false;
        }
        self.options
            .set_pref(PrefId::Eden(EdenPref::AccountInvWindow), 0);
        true
    }
}

#[cfg(test)]
mod tests {
    use eden_client::account_inv::{Captured, SavedItem};
    use eden_client::agent_text::filter::MissionMap;
    use eden_client::options::{EdenPref, PrefId};
    use eden_client::ui_strings::StringService;
    use eden_ui::game::{Notify, Tree};

    use super::super::{NameContext, WorldUi};
    use super::FRAME_NAME;
    use crate::world_ui::test_support::plain_1280x800 as tree;

    fn units(s: &str) -> Vec<u16> {
        s.encode_utf16().collect()
    }

    /// With "Show account inventory in item tooltip" on, the
    /// hovered item's recap (its model file and coded name matched in the
    /// account file) is handed to the tip; off, nothing. Fails when the switch
    /// is not read.
    #[test]
    fn the_hovered_item_gets_its_account_recap_only_with_the_switch() {
        use eden_client::agent_text::names::literal_name;
        use eden_client::inventory::naming::NoTables;
        use eden_client::inventory::{HighDetail, InventoryUpdate, ItemData};
        use eden_client::qol::account_recap;
        const ID: u32 = 5;
        let mut tree = tree();
        let mut service = StringService::unavailable();
        let mut ui = WorldUi::default();
        ui.inventory_host.put_test_item(InventoryUpdate::Detail {
            item: ID,
            data: ItemData {
                file_id: 0x77,
                item_type: 2,
                ..ItemData::default()
            },
            formula: 0,
            salvageable: 0,
            high: Some(HighDetail {
                model_id: 0,
                count: 1,
                name: literal_name("A"),
                codes: Vec::new(),
            }),
        });
        let (model, name) = ui
            .inventory_host
            .item(ID)
            .and_then(account_recap::key)
            .expect("a key");
        let saved = |bag, quantity| SavedItem {
            bag,
            slot: 0,
            model,
            quantity,
            name: name.clone(),
            ..SavedItem::default()
        };
        ui.account_inv.inv.chest = vec![saved(8, 4)];
        ui.account_inv
            .inv
            .characters
            .insert(units("Alpha"), vec![saved(1, 2)]);
        let owner = eden_ui::game::Rect::new(10.0, 10.0, 40.0, 40.0);
        let one = Some((eden_feeds::inventory_feed::TipItems::One(ID), owner));
        ui.inventory_host
            .hover_tip(&mut tree, &mut service, one, &NoTables);
        assert_eq!(ui.inventory_host.tip_item_ids(), [ID]);
        ui.account_recap_frame();
        assert!(ui.account_inv.recaps.is_empty(), "off by default");
        ui.options
            .set_pref(PrefId::Eden(EdenPref::ShowAccountInventory), 1);
        ui.account_recap_frame();
        let lines: Vec<(String, bool)> = ui
            .account_inv
            .recaps
            .iter()
            .flat_map(|(_, l)| l.iter().map(|l| (l.text.clone(), l.grey)))
            .collect();
        assert_eq!(
            lines,
            [
                ("Account quantity: 6 (Storage: 4)".to_owned(), false),
                ("  - Alpha: 2".to_owned(), true),
            ]
        );
    }

    /// The hovered ground item's agent and its item.
    const AGENT: u32 = 40;
    const ITEM: u32 = 7;

    /// A world UI with [`ITEM`], named `name`, on the ground as [`AGENT`]; and
    /// the account file's line for it, in no bag and of no quantity.
    fn hovered_item_ui(name: Option<eden_client::ui_strings::WireText>) -> (WorldUi, SavedItem) {
        use eden_client::inventory::{HighDetail, InventoryUpdate, ItemData};
        let mut ui = WorldUi::default();
        ui.inventory_host.put_test_item(InventoryUpdate::Detail {
            item: ITEM,
            data: ItemData {
                file_id: 0x77,
                ..ItemData::default()
            },
            formula: 0,
            salvageable: 0,
            high: Some(HighDetail {
                model_id: 0,
                count: 1,
                name,
                codes: Vec::new(),
            }),
        });
        ui.agent_types.insert(
            AGENT,
            eden_base::world_types::AgentType {
                ty: eden_client::agent_text::filter::CharType::default(),
                party_size: 0,
                consider: 0,
                team: None,
                word: 0,
                health: 1.0,
                living: false,
                object: Some(eden_client::target_cycle::type_word::ITEM),
                identifier: 0,
                profession: 0,
                boss: false,
                weapon: false,
                combat: false,
                enc_name: 0,
            },
        );
        std::rc::Rc::make_mut(&mut ui.name_context.identities).insert(
            AGENT,
            eden_world::agent_view::hud::Identity {
                model_id: ITEM,
                kind: eden_client::world::AgentKind::Item,
                team_token: 0,
                class_flags: 0,
                primary: 0,
            },
        );
        let (model, name) = ui
            .inventory_host
            .item(ITEM)
            .and_then(eden_client::qol::account_recap::key)
            .expect("a key");
        let held = SavedItem {
            model,
            name,
            ..SavedItem::default()
        };
        (ui, held)
    }

    /// A hovered ground item's tag
    /// takes its sections as the title: the Nicholas line in
    /// `nicholas_color`; with Nicholas off and the account recap on, the
    /// recap's lines (one text, a line each) in `price_color`; none when not
    /// hovered, for an agent that is no item, or with every switch off.
    /// Fails when the hover test is dropped, or the account section is not
    /// read.
    #[test]
    #[allow(clippy::too_many_lines, reason = "one hover, section by section")]
    fn a_hovered_ground_items_tag_takes_its_sections() {
        use eden_client::agent_text::names::wire_name;
        use eden_client::daily_quests::data::enc;
        use eden_client::qol::colour::FeatureColours;
        use eden_client::ui_strings::Language;
        const OTHER: u32 = 41;
        let (mut ui, held) = hovered_item_ui(wire_name(enc::RED_IRIS_FLOWERS));
        // An agent that is no item, over the same record.
        let other = eden_base::world_types::AgentType {
            object: None,
            ..ui.agent_types[&AGENT]
        };
        ui.agent_types.insert(OTHER, other);
        let record = ui.name_context.identities[&AGENT];
        std::rc::Rc::make_mut(&mut ui.name_context.identities).insert(OTHER, record);
        let en = Language(0);
        let colours = FeatureColours::from_prefs(ui.options.prefs());
        let now = std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .map_or(0, |d| i64::try_from(d.as_secs()).unwrap_or(i64::MAX));
        let line = eden_client::qol::nicholas_tip::line(enc::RED_IRIS_FLOWERS, now, false, en)
            .expect("Nicholas collects Red Iris Flowers");
        let wire = |s: &str| eden_client::completion::character_wire(&units(s)).expect("a text");
        assert_eq!(
            ui.item_tag_title(AGENT, true, en),
            [(wire(&line), colours.nicholas)]
        );
        assert_eq!(ui.item_tag_title(AGENT, false, en), [], "not hovered");
        assert_eq!(ui.item_tag_title(OTHER, true, en), [], "no item");
        // Step 2: the account recap alone.
        let saved = |bag, quantity| SavedItem {
            bag,
            quantity,
            ..held.clone()
        };
        ui.account_inv.inv.chest = vec![saved(8, 4)];
        ui.account_inv
            .inv
            .characters
            .insert(units("Alpha"), vec![saved(1, 2)]);
        ui.options
            .set_pref(PrefId::Eden(EdenPref::ShowNicholasInfo), 0);
        ui.options
            .set_pref(PrefId::Eden(EdenPref::ShowAccountInventory), 1);
        // The total in `price_color`, each character line grey.
        assert_eq!(
            ui.item_tag_title(AGENT, true, en),
            [
                (wire("Account quantity: 6 (Storage: 4)"), colours.price),
                (wire("  - Alpha: 2"), eden_client::qol::item_tag::RECAP_GREY),
            ]
        );
        for p in [EdenPref::ShowAccountInventory, EdenPref::ShowSalvageInfo] {
            ui.options.set_pref(PrefId::Eden(p), 0);
        }
        assert_eq!(ui.item_tag_title(AGENT, true, en), [], "every switch off");
    }

    /// `name_tag_sections_cache`: an item's sections are reused for 60 s
    /// (the account recap changing meanwhile shows only after), then built
    /// again; a settings change builds at once (OURS). Fails when the age test
    /// is dropped (a stale entry reused).
    #[test]
    fn a_tags_sections_are_kept_sixty_seconds() {
        use eden_client::ui_strings::Language;
        let literal = eden_client::agent_text::names::literal_name("A");
        let (mut ui, held) = hovered_item_ui(literal);
        ui.options
            .set_pref(PrefId::Eden(EdenPref::ShowAccountInventory), 1);
        let chest = |quantity| {
            vec![SavedItem {
                bag: 8,
                quantity,
                ..held.clone()
            }]
        };
        ui.account_inv.inv.chest = chest(1);
        let en = Language(0);
        let at = |ui: &mut WorldUi, now| {
            ui.item_tag_title_at(AGENT, true, en, now)
                .unwrap_or_default()
        };
        let first = at(&mut ui, 1000);
        assert_eq!(first.len(), 1, "Account quantity: 1");
        ui.account_inv.inv.chest = chest(3);
        assert_eq!(at(&mut ui, 1059), first, "kept for 60 s");
        let later = at(&mut ui, 1060);
        assert_ne!(later, first, "built again");
        ui.account_inv.inv.chest = chest(5);
        ui.options
            .set_pref(PrefId::Eden(EdenPref::SalvageColour), 0xFF12_3456);
        assert_ne!(at(&mut ui, 1061), later, "a settings change builds at once");
    }

    /// An item named by string `id` (one word, terminated).
    fn item(bag: u8, id: u16) -> SavedItem {
        SavedItem {
            bag,
            slot: 0,
            model: u32::from(id),
            quantity: 1,
            name: vec![0x100_u16.saturating_add(id), 0],
            ..SavedItem::default()
        }
    }

    /// A changed item leaves the other lines their text handles, also where
    /// two lines have the same text, and the text that went is released.
    ///
    /// Fails when a repeated text's handle is handed out twice, or the text
    /// that went is kept.
    #[test]
    fn a_changed_item_leaves_the_other_texts_their_handles() {
        let (mut tree, mut service) = (tree(), StringService::unavailable());
        let mut ui = WorldUi::default();
        ui.options
            .set_pref(PrefId::Eden(EdenPref::AccountInvWindow), 1);
        let mut names = |ui: &mut WorldUi, last: u16| {
            ui.account_inv.inv.chest = vec![item(7, 5), item(8, 5), item(9, last)];
            ui.account_inv_frame(&mut tree, &mut service);
            let mut names: Vec<_> = ui.account_inv.tips.iter().map(|t| t.0).collect();
            let gone = names.pop().expect("the last item's");
            (names, gone, service.wires())
        };
        let (kept, gone, held) = names(&mut ui, 6);
        assert_ne!(kept[0], kept[1], "a handle a line");
        let (after, new, now) = names(&mut ui, 4);
        assert!(after.iter().all(|name| kept.contains(name)) && after[0] != after[1]);
        assert_eq!(now, held, "the text that went is released");
        assert_ne!(new, gone);
    }

    /// The window is hidden by default; on, it lists the snapshot (each
    /// item with its location, icon and name; the tip's texts per line); its
    /// close box turns the option off. Catches the window ignoring its option
    /// or its close box, an item line without its location or icon, or a
    /// description not handed to the tip.
    #[test]
    fn the_window_lists_the_snapshot_while_on() {
        use eden_client::ui_strings::StringKey;
        let mut tree = tree();
        let mut service = StringService::unavailable();
        let mut ui = WorldUi::default();
        let mut described = item(0, 5);
        described.desc = vec![0x120, 0];
        ui.account_inv.inv.update(
            &units("Alpha"),
            Captured {
                character: vec![described],
                chest: vec![item(7, 6)],
            },
        );
        ui.account_inv_frame(&mut tree, &mut service);
        let root = tree.root();
        assert_eq!(tree.find_child_by_name(root, FRAME_NAME), None);
        ui.options
            .set_pref(PrefId::Eden(EdenPref::AccountInvWindow), 1);
        ui.account_inv_frame(&mut tree, &mut service);
        let window = ui.account_inv.window.as_ref().expect("open");
        let lines = window.lines(&mut tree);
        assert_eq!(lines.len(), 2, "the chest's item, then the character's");
        assert!(matches!(
            lines[0].location,
            Some(StringKey::Eden {
                text: eden_client::eden_text::EdenText::AccountInvChest,
                ..
            })
        ));
        assert!(matches!(lines[1].location, Some(StringKey::Wire(_))));
        assert_eq!(lines[1].icon.map(|i| i.file), Some(5));
        let tips = &ui.account_inv.tips;
        assert_eq!(tips.len(), 2);
        assert_eq!((tips[0].1.is_some(), tips[1].1.is_some()), (false, true));
        assert_eq!(Some(tips[1].0), lines[1].label);
        let close = Notify::CloseClicked(window.window);
        assert!(ui.account_inv_notify(close));
        ui.account_inv_frame(&mut tree, &mut service);
        assert_eq!(tree.find_child_by_name(root, FRAME_NAME), None);
    }

    /// The snapshot is written when the player leaves an outpost, not
    /// before. Catches a write on every frame or none on leaving.
    #[test]
    fn the_snapshot_is_written_on_leaving_an_outpost() {
        let mut tree = tree();
        let mut service = StringService::unavailable();
        let mut ui = WorldUi::default();
        ui.account_inv.set_character("Alpha");
        let at = |ui: &mut WorldUi, map| {
            ui.name_context = NameContext {
                map: Some(map),
                ..NameContext::default()
            };
        };
        at(&mut ui, MissionMap::Outpost);
        ui.account_inv_frame(&mut tree, &mut service);
        ui.account_inv_frame(&mut tree, &mut service);
        assert_eq!(ui.account_inv.written, None);
        at(&mut ui, MissionMap::Loading);
        ui.account_inv_frame(&mut tree, &mut service);
        let text = ui.account_inv.written.take().expect("written");
        assert!(text.starts_with(eden_client::account_inv::HEADER), "{text}");
        ui.account_inv_frame(&mut tree, &mut service);
        assert_eq!(ui.account_inv.written, None, "once");
    }

    /// A world that closes in an outpost writes the snapshot as leaving the
    /// outpost does; one that closes elsewhere writes nothing more. Fails if
    /// only leaving the outpost writes: character select or quit from an
    /// outpost loses its changes.
    #[test]
    fn the_snapshot_is_written_when_the_world_closes_in_an_outpost() {
        let mut tree = tree();
        let mut service = StringService::unavailable();
        let mut ui = WorldUi::default();
        ui.account_inv.set_character("Alpha");
        let at = |ui: &mut WorldUi, map| {
            ui.name_context = NameContext {
                map: Some(map),
                ..NameContext::default()
            };
        };
        at(&mut ui, MissionMap::Outpost);
        ui.account_inv_frame(&mut tree, &mut service);
        ui.account_inv.save_on_close();
        let text = ui.account_inv.written.take().expect("written");
        assert!(text.starts_with(eden_client::account_inv::HEADER), "{text}");
        at(&mut ui, MissionMap::Explorable);
        ui.account_inv_frame(&mut tree, &mut service);
        ui.account_inv.written = None;
        ui.account_inv.save_on_close();
        assert_eq!(ui.account_inv.written, None, "not from an explorable");
    }

    /// Catches the account's records lost to a file that did not read at login:
    /// the snapshot saved over it on leaving an outpost, or, once it reads
    /// again, saved without the characters it held.
    ///
    /// It fails if a save does not ask `Held`, or drops what it returns.
    #[test]
    fn an_unreadable_snapshot_is_kept_and_taken_in_once_it_reads() {
        let dir = super::set_test_root("account-inv-held");
        let account = eden_client::session::flow::AccountId([9; 16]);
        let path = super::account_file(&dir, account);
        let session = |ui: &mut WorldUi, name: &str| {
            ui.account_inv.set_account(account);
            ui.account_inv.set_character(name);
            ui.account_inv.instance = Some(MissionMap::Outpost);
            let captured = Captured {
                character: vec![item(0, 5)],
                chest: Vec::new(),
            };
            ui.account_inv.inv.update(&units(name), captured);
        };
        let mut ui = WorldUi::default();
        session(&mut ui, "Alpha");
        ui.account_inv.save_on_close();
        let good = std::fs::read(&path).expect("an absent file is created");

        let bad = b"another version\n";
        std::fs::write(&path, bad).expect("write");
        let mut ui = WorldUi::default();
        session(&mut ui, "Beta");
        ui.account_inv.save_on_close();
        assert_eq!(std::fs::read(&path).expect("read"), bad);

        std::fs::write(&path, good).expect("write");
        ui.account_inv.save_on_close();
        let text = std::fs::read_to_string(&path).expect("read");
        let saved = super::AccountInventory::decode(&text).expect("decodes");
        let names: Vec<_> = saved.characters.into_keys().collect();
        assert_eq!(names, [units("Alpha"), units("Beta")]);
        drop(ui);
        super::TEST_ROOT.set(None);
        let _ = std::fs::remove_dir_all(&dir);
    }

    /// Each snapshot records the character's gold; the
    /// storage's only in an outpost (as its panes), kept elsewhere; the
    /// file carries both. Fails when `set_gold` is not called.
    #[test]
    fn the_snapshot_records_the_gold() {
        use eden_client::inventory::{InventoryUpdate, PLAYER_INVENTORY_KIND};
        const INV: u16 = 1;
        let mut tree = tree();
        let mut service = StringService::unavailable();
        let mut ui = WorldUi::default();
        ui.account_inv.set_character("Alpha");
        let gold = |ui: &mut WorldUi, account: bool, delta: i64| {
            ui.inventory_host.put_test_item(InventoryUpdate::Gold {
                inventory: INV,
                account,
                delta,
            });
        };
        ui.inventory_host.put_test_item(InventoryUpdate::Create {
            inventory: INV,
            kind: PLAYER_INVENTORY_KIND,
        });
        gold(&mut ui, false, 1234);
        gold(&mut ui, true, 50_000);
        let run = |ui: &mut WorldUi, tree: &mut Tree, service: &mut StringService, map| {
            ui.name_context = NameContext {
                map: Some(map),
                ..NameContext::default()
            };
            for _ in 0..super::CAPTURE_FRAMES {
                ui.account_inv_frame(tree, service);
            }
        };
        run(&mut ui, &mut tree, &mut service, MissionMap::Outpost);
        let inv = &ui.account_inv.inv;
        assert_eq!(inv.gold.get(&units("Alpha")), Some(&1234));
        assert_eq!(inv.chest_gold, Some(50_000));
        gold(&mut ui, false, -234);
        gold(&mut ui, true, -50_000);
        run(&mut ui, &mut tree, &mut service, MissionMap::Explorable);
        let inv = &ui.account_inv.inv;
        assert_eq!(inv.gold.get(&units("Alpha")), Some(&1000));
        assert_eq!(
            inv.chest_gold,
            Some(50_000),
            "storage kept outside outposts"
        );
        let text = inv.encode();
        assert!(
            text.contains("\ng 50000\n") && text.contains("\ng 1000\n"),
            "{text}"
        );
    }

    /// An Eden window moved in one world is where it was dropped in the next
    /// one: the account's layout file is written on the move and read back
    /// at the next world's first frame (the account set, the account's
    /// window records arrived). Fails when the layout host is not run each
    /// frame.
    #[test]
    fn a_moved_eden_window_comes_back_in_the_next_world() {
        use eden_client::session::flow::AccountId;
        use eden_ui::game::Rect;
        let root = super::set_test_root("layout-world");
        let account = AccountId([7; 16]);
        let blob = eden_client::options::save::PrefBlob::invented().encode();
        let open = |tree: &mut Tree, ui: &mut WorldUi, service: &mut StringService| {
            ui.set_account(account);
            ui.set_account_layout(&blob, None);
            ui.options
                .set_pref(PrefId::Eden(EdenPref::AccountInvWindow), 1);
            ui.account_inv_frame(tree, service);
            ui.account_inv_frame(tree, service);
            let root = tree.root();
            tree.find_child_by_name(root, FRAME_NAME).expect("open")
        };
        let mut service = StringService::unavailable();
        let mut first = tree();
        let mut ui = WorldUi::default();
        let window = open(&mut first, &mut ui, &mut service);
        let size = first.rect(window).expect("placed");
        first.set_window_rect(window, Rect::new(37.0, 41.0, size.w, size.h));
        ui.account_inv_frame(&mut first, &mut service);
        let file = super::account_file(&root, account);
        assert!(file.exists(), "the account's layout file is written");
        let mut next = tree();
        let mut ui = WorldUi::default();
        let window = open(&mut next, &mut ui, &mut service);
        let r = next.rect(window).expect("placed");
        assert_eq!([r.x, r.y], [37.0, 41.0]);
        let _ = std::fs::remove_dir_all(&root);
    }
}
