//! What the chat feed holds for the qol lines: the items tapped and
//! GWToolbox's chat filter as the feed applies it.

use eden_client::qol::attention::pinged_name;
use eden_client::qol::resign::resigned_name;

use super::ChatFeedItem;

/// One feed item the qol lines read. Names are personal data: `Debug`
/// prints none.
#[derive(Clone, PartialEq, Eq)]
pub enum QolTap {
    /// A group "I'm following / targeting X" naming X (sanitized).
    Ping(Vec<u16>),
    /// `89`: slot `slot` is this player.
    Player {
        /// The player-table slot.
        slot: u16,
        /// The name.
        name: Vec<u16>,
    },
    /// `90`: slot `slot` is empty.
    Blank {
        /// The slot.
        slot: u16,
    },
    /// "`<name>` has resigned." naming this player (`ResignLogModule`).
    Resigned(Vec<u16>),
    /// `60`, slot `slot`'s badges `(old & !clear) | set`.
    Badges {
        /// The slot.
        slot: u16,
        /// The bits set.
        set: u32,
        /// The bits cleared first.
        clear: u32,
    },
}

impl std::fmt::Debug for QolTap {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            Self::Ping(_) => f.write_str("Ping"),
            Self::Resigned(_) => f.write_str("Resigned"),
            Self::Player { slot, .. } => write!(f, "Player({slot})"),
            Self::Blank { slot } => write!(f, "Blank({slot})"),
            Self::Badges { slot, set, clear } => write!(f, "Badges({slot}, {set:#x}, {clear:#x})"),
        }
    }
}

impl QolTap {
    /// What `item` holds for the qol lines, if anything.
    pub fn of(item: &ChatFeedItem) -> Option<Self> {
        match item {
            ChatFeedItem::Message(m) => pinged_name(m.channel.0, &m.text.0)
                .map(Self::Ping)
                .or_else(|| resigned_name(&m.text.0).map(Self::Resigned)),
            ChatFeedItem::Player { slot, name } => Some(Self::Player {
                slot: *slot,
                name: name.clone(),
            }),
            ChatFeedItem::Blank { slot } => Some(Self::Blank { slot: *slot }),
            ChatFeedItem::Badges { slot, set, clear } => Some(Self::Badges {
                slot: *slot,
                set: *set,
                clear: *clear,
            }),
        }
    }
}

/// GWToolbox's chat filter categories as the chat feed applies
/// them (`eden_client::qol::chat_filter`): the switches, the playing
/// character's player slot (its player number) and name. The name is
/// personal data: `Debug` prints none.
#[derive(Clone, Default)]
pub struct QolChatFilter {
    prefs: eden_client::qol::chat_filter::ChatFilterPrefs,
    me: Option<u16>,
    name: Option<Vec<u16>>,
    /// The content and author filters.
    content: eden_client::qol::chat_filter::ContentFilter,
    /// The player slots whose names the author list holds.
    blocked_slots: Vec<u16>,
    /// The Trade window's alert switches and patterns (its
    /// local trade filter).
    trade: (
        eden_client::web_feeds::trade::TradePrefs,
        Vec<eden_client::web_feeds::SearchPattern>,
    ),
}

impl std::fmt::Debug for QolChatFilter {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("QolChatFilter")
            .field("prefs", &self.prefs)
            .field("me", &self.me)
            .finish_non_exhaustive()
    }
}

impl QolChatFilter {
    /// The filter for `prefs`, our slot `me` and our `name`.
    pub fn new(
        prefs: eden_client::qol::chat_filter::ChatFilterPrefs,
        me: Option<u16>,
        name: Option<Vec<u16>>,
    ) -> Self {
        Self {
            prefs,
            me,
            name,
            content: eden_client::qol::chat_filter::ContentFilter::default(),
            blocked_slots: Vec::new(),
            trade: Default::default(),
        }
    }

    /// With the Trade window's alert filter (`prefs`' two
    /// switches and the alert patterns).
    pub fn with_trade(
        self,
        prefs: eden_client::web_feeds::trade::TradePrefs,
        alerts: Vec<eden_client::web_feeds::SearchPattern>,
    ) -> Self {
        Self {
            trade: (prefs, alerts),
            ..self
        }
    }

    /// With the content and author filters, and
    /// the player slots whose names the author list holds.
    pub fn with_content(
        self,
        content: eden_client::qol::chat_filter::ContentFilter,
        blocked_slots: Vec<u16>,
    ) -> Self {
        Self {
            content,
            blocked_slots,
            ..self
        }
    }

    /// `ShouldIgnore(message, sender)`: the sender is the playing character
    /// when its slot is ours (GWToolbox compares the names).
    pub fn blocks(&self, message: &eden_link::game::ChatMessage) -> bool {
        use eden_link::game::ChatSender;
        let sender_is_me = match message.sender {
            ChatSender::Slot(slot) | ChatSender::PlayerSlot(slot) => Some(slot) == self.me,
            _ => false,
        };
        let ctx = eden_client::qol::chat_filter::Context {
            sender_is_me,
            player_number: self.me.map(u32::from),
            player_name: self.name.as_deref(),
            // `IsInChallengeMission`: Eden does not read the region type.
            challenge: false,
        };
        if self.prefs.blocks(&message.text.0, &ctx) {
            return true;
        }
        // The Trade window's local trade filter.
        if message.channel.0 == eden_client::chat::CommType::Trade.wire()
            && eden_client::web_feeds::trade::local_trade_blocked(
                &self.trade.0,
                &self.trade.1,
                &message.text.0,
            )
        {
            return true;
        }
        // `ShouldIgnoreBySender`, then the content.
        let sender = match &message.sender {
            ChatSender::Slot(slot) | ChatSender::PlayerSlot(slot) => {
                if self.blocked_slots.contains(slot) {
                    return true;
                }
                None
            }
            ChatSender::Agent { name, .. } | ChatSender::External { name, .. } => {
                Some(name.0.as_slice())
            }
            _ => None,
        };
        self.content
            .blocks(&message.text.0, message.channel.0, sender)
    }
}
