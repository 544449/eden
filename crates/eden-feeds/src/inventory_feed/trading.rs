//! The trade with another player: its window, names and offers.

use eden_client::agent_text::names;
use eden_client::inventory::trade::{MAX_OFFER_ITEMS, TradeItem};
use eden_client::ui_forms::UiForms;
use eden_client::ui_strings::{StringKey, StringService, WireText};
use eden_ui::game::forms::{SafeZone, add_form_window};
use eden_ui::game::inventory::SlotItem;
use eden_ui::game::inventory::trade::{self, TradeNames, TradeView};
use eden_ui::game::screens::logout::BUTTON_H;
use eden_ui::game::text::LabelText;
use eden_ui::game::widgets::button::{Button, ButtonSkin};
use eden_ui::game::{FrameSpec, Rect, TextSource, Tree};

use super::{HUD_FORM, InventoryHost, PartnerNames};

const TRADE_BUTTON: &str = "BtnTrade";

/// "Trade".
const TRADE_BUTTON_TEXT: u32 = 0x446;

/// `[GmView] BtnTrade`'s width (100, minimum 100).
const TRADE_BUTTON_W: f32 = 100.0;

impl InventoryHost {
    /// A host whose Trade button is `button` (tests: a frame keyed as it).
    #[cfg(any(test, feature = "test-support"))]
    pub fn with_trade_button(button: eden_ui::game::FrameId) -> Self {
        Self {
            trade_button: Some(button),
            ..Self::default()
        }
    }

    /// Game control `0x7e` (`BtnTrade`, a floating button,
    /// [`TRADE_BUTTON_TEXT`], placed by `[GmView]`): shown while `target` is a
    /// valid trade partner (a player, not me; the ally relation is not
    /// checked).
    pub fn set_trade_target(
        &mut self,
        tree: &mut Tree,
        forms: Option<&UiForms>,
        target: Option<u32>,
    ) {
        if self.trade_button.is_none() {
            let form = forms.and_then(|f| f.form(HUD_FORM));
            if let Some(form) = form {
                let button = Button::new(
                    LabelText::client(TRADE_BUTTON_TEXT),
                    TextSource::Authored(TRADE_BUTTON_TEXT),
                    ButtonSkin::Standard,
                );
                let spec = FrameSpec::new(
                    Rect::new(0.0, 0.0, TRADE_BUTTON_W, BUTTON_H),
                    Box::new(button),
                );
                let root = tree.root();
                self.trade_button =
                    add_form_window(tree, root, spec, form, TRADE_BUTTON, SafeZone::NONE).ok();
                // Its saved row, window preference 0x25; a form window, so the window path's key.
                if let Some(b) = self.trade_button {
                    tree.set_window_key(b, eden_ui::game::layout::hud::BTN_TRADE);
                }
            }
        }
        self.trade_target = target;
        // The game control's show: the frame only, never the saved row's
        // visible bit (no account change, no upload).
        if let Some(b) = self.trade_button {
            tree.set_shown(b, target.is_some());
        }
    }

    /// The trade window's view of the session.
    pub(super) fn trade_view(&self) -> TradeView {
        let s = self.store.trade();
        let items = |offer: &[TradeItem]| -> Vec<SlotItem> {
            offer
                .iter()
                .filter_map(|i| {
                    let mut slot = self.slot_item(i.item)?;
                    slot.quantity = u16::from(i.quantity);
                    Some(slot)
                })
                .collect()
        };
        let [my_items, partner_items] = [0, 1].map(|side: usize| {
            let named = self.offer_names.get(side)?.as_ref()?;
            Some(StringKey::Wire(named.1))
        });
        let mut names = self
            .partner_names
            .as_ref()
            .map_or_else(TradeNames::default, |n| {
                let count = usize::try_from(s.partner_count).unwrap_or(usize::MAX);
                let status = if s.partner_revised {
                    &n.changing
                } else {
                    &n.pending
                };
                TradeNames {
                    title: Some(n.title),
                    partner_offer: Some(n.offer),
                    status: status.get(count.min(MAX_OFFER_ITEMS)).copied(),
                    prompt: Some(n.prompt),
                    ..TradeNames::default()
                }
            });
        names.my_items = my_items;
        names.partner_items = partner_items;
        TradeView {
            mine: items(&s.mine.items),
            partner: items(&s.partner.items),
            partner_gold: s.partner.gold,
            partner_submitted: s.partner_submitted,
            partner_changed: s.partner_revised,
            submitted: s.submitted,
            can_accept: s.submitted && s.partner_submitted && !s.confirmed && s.pending.is_none(),
            busy: s.pending.is_some() || s.settled(),
            names,
            // The gold edit's spin maximum.
            own_gold: self.store.gold().0,
        }
    }

    /// Re-projects an open trade window.
    pub(super) fn refresh_trade(&self, tree: &mut Tree) {
        if let Some(t) = self.trade.as_ref() {
            let view = self.trade_view();
            if t.is_prompt() {
                t.set_names(tree, &view.names);
            } else {
                t.update(tree, &view);
            }
        }
    }

    /// Closes the trade window; its name keys go back to the service.
    pub(super) fn close_trade(&mut self, tree: &mut Tree) {
        if let Some(t) = self.trade.take() {
            t.close(tree);
        }
        if let Some(b) = self.offer_split.take() {
            b.close(tree);
        }
        if let Some(names) = self.partner_names.take() {
            self.stale_wires.extend(names.handles);
        }
        for named in &mut self.offer_names {
            self.stale_wires.extend(named.take().map(|n| n.1));
        }
    }

    /// A trade session is open (`TradeSession::open`; GWToolbox
    /// flashes the taskbar on `kTradeSessionStart`).
    pub fn trade_open(&self) -> bool {
        self.store.trade().open
    }

    /// `(model id, quantity)` of every item with high detail in
    /// the bag slots `bags` (GWToolbox's `CountItemByModelId` reads these).
    pub fn bag_models(&self, bags: std::ops::RangeInclusive<u8>) -> Vec<(u32, u16)> {
        bags.filter_map(|b| self.store.bag_items(eden_client::inventory::BagSlot(b)))
            .flatten()
            .filter_map(|id| {
                let item = self.store.item((*id)?)?;
                Some((item.high.as_ref()?.model_id, item.quantity))
            })
            .collect()
    }

    /// A completed trade's chat lines since the last call,
    /// coded. Whether the incoming trade prompt's View was pressed since the
    /// last call (a detached view comes back first).
    pub const fn take_trade_viewed(&mut self) -> bool {
        std::mem::replace(&mut self.trade_viewed, false)
    }

    pub fn take_trade_lines(&mut self) -> Vec<Vec<u16>> {
        std::mem::take(&mut self.trade_lines)
    }

    /// The active trade partner's player, while a trade session is open.
    pub fn active_trade_partner(&self) -> Option<u32> {
        let trade = self.store.trade();
        trade.open.then_some(trade.player)
    }

    /// The player the trade window still needs a name for.
    pub fn trade_partner(&self) -> Option<u32> {
        (self.trade.is_some() && self.partner_names.is_none()).then(|| self.store.trade().player)
    }

    /// The partner's coded name: every string
    /// the window names them in, composed and submitted once.
    pub fn name_trade(&mut self, tree: &mut Tree, service: &mut StringService, name: &WireText) {
        let mut handles = Vec::new();
        let mut submit = |template: u32, num: Option<u32>| {
            let wire = names::naming(template, name, num)?;
            let handle = service.submit_wire(wire);
            handles.push(handle);
            Some(StringKey::Wire(handle))
        };
        let (Some(title), Some(offer), Some(prompt)) = (
            submit(trade::text::TITLE, None),
            submit(trade::text::PARTNER_OFFER, None),
            submit(trade::text::PROMPT, None),
        ) else {
            return;
        };
        let counts = |submit: &mut dyn FnMut(u32, Option<u32>) -> Option<StringKey>, template| {
            (0..=MAX_OFFER_ITEMS)
                .filter_map(|n| submit(template, u32::try_from(n).ok()))
                .collect::<Vec<_>>()
        };
        let changing = counts(&mut submit, trade::text::PARTNER_CHANGING);
        let pending = counts(&mut submit, trade::text::PARTNER_PENDING);
        self.partner_names = Some(PartnerNames {
            title,
            offer,
            prompt,
            changing,
            pending,
            handles,
            coded: name.clone(),
        });
        self.refresh_trade(tree);
    }

    /// The item-name lines over the carts follow the offers.
    pub fn name_offers(&mut self, tree: &mut Tree, service: &mut StringService) {
        if self.trade.is_none() {
            return;
        }
        let trade = self.store.trade();
        let mut changed = false;
        for (named, items) in self
            .offer_names
            .iter_mut()
            .zip([&trade.mine.items, &trade.partner.items])
        {
            if named.as_ref().map_or(&[][..], |n| n.0.as_slice()) == items.as_slice() {
                continue;
            }
            let old = named.take().map(|n| n.1);
            changed |= old.is_some();
            self.stale_wires.extend(old);
            *named =
                eden_client::inventory::trade::cart_text(items, &|id| self.store.item(id).cloned())
                    .and_then(eden_client::guild_window::seal)
                    .map(|w| (items.clone(), service.submit_wire(w)));
            changed |= named.is_some();
        }
        if changed {
            self.refresh_trade(tree);
        }
    }
}
