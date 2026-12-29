//! The client's own Party Search window (not GWToolbox's,
//! [`crate::qol::party_search`]), apart from the window: the district's
//! listings by id with the player's own search and the invitations, and the
//! rules of its Players rows, page buttons and orders.
//!
//! | Message | Effect |
//! |---|---|
//! | `478` | a listing added, or replaced under its id (its invitations stay) |
//! | `479` | the player's own listing (0: none); every invitation goes |
//! | `480` | the listing and its invitations go |
//! | `481` / `482` | a listing's counts / its mode and hard mode |
//! | `476` / `477` | an invitation from or to the player's own listing added / removed |
//!
//! An invitation counts only while both of its listings are known.
//!
//! Ids are 16 bits wide, so the store holds at most 65,536 listings.
//! Nothing here sends: the orders are handed back.

use std::cmp::Ordering;
use std::collections::{BTreeMap, BTreeSet};

use crate::game_order::{GameOrder, search_begin_for};
use crate::qol::party_search::{Here, Listing, SearchUpdate};
use crate::ui_strings::{NO_STRING, StringKey};

#[cfg(test)]
mod tests;

/// The party errors (`444`) that refuse a search: the window goes back to
/// what the server last said.
pub const SEARCH_REFUSED: [u8; 2] = [0x3f, 0x49];

/// Europe's territory: the only one whose listings show their language.
const EUROPE: i32 = 2;

/// The invitations between a listing and the player's own, in the order the
/// list shows them.
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord)]
pub enum Invitation {
    /// Sent and received: the parties are about to join.
    Both,
    /// The player's party invited it.
    Sent,
    /// It invited the player's party.
    Received,
    /// None.
    None,
}

/// The search table.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct PartyListings {
    by_id: BTreeMap<u16, Listing>,
    /// The player's own listing.
    own: Option<u16>,
    /// The listings the player's party invited.
    sent: BTreeSet<u16>,
    /// The listings that invited the player's party.
    received: BTreeSet<u16>,
}

/// One purpose's rows.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Category<'a> {
    /// The listings shown, in the list's order.
    pub shown: Vec<&'a Listing>,
    /// How many there are with those the language filter hides.
    pub total: usize,
}

impl PartyListings {
    /// One message.
    pub fn apply(&mut self, update: &SearchUpdate) {
        match *update {
            SearchUpdate::Add(ref listing) => {
                self.by_id.insert(listing.id, listing.clone());
            }
            SearchUpdate::Remove { id } => {
                self.by_id.remove(&id);
                self.sent.remove(&id);
                self.received.remove(&id);
            }
            SearchUpdate::Count {
                id,
                party_size,
                hero_count,
            } => {
                if let Some(l) = self.by_id.get_mut(&id) {
                    l.party_size = party_size;
                    l.hero_count = hero_count;
                }
            }
            SearchUpdate::Mode {
                id,
                search_type,
                hard_mode,
            } => {
                if let Some(l) = self.by_id.get_mut(&id) {
                    l.search_type = search_type;
                    l.hard_mode = hard_mode;
                }
            }
            SearchUpdate::Own { id } => {
                self.own = (id != 0).then_some(id);
                self.sent.clear();
                self.received.clear();
            }
            SearchUpdate::Invitation { from, to, added } => self.set_invitation(from, to, added),
        }
    }

    fn set_invitation(&mut self, from: u16, to: u16, added: bool) {
        if !self.by_id.contains_key(&from) || !self.by_id.contains_key(&to) {
            return;
        }
        let (set, other) = if self.own == Some(from) {
            (&mut self.sent, to)
        } else if self.own == Some(to) {
            (&mut self.received, from)
        } else {
            return;
        };
        if added {
            set.insert(other);
        } else {
            set.remove(&other);
        }
    }

    /// A new instance: everything goes.
    pub fn clear(&mut self) {
        *self = Self::default();
    }

    /// Listing `id`.
    #[must_use]
    pub fn get(&self, id: u16) -> Option<&Listing> {
        self.by_id.get(&id)
    }

    /// The player's own listing's id, while the party seeks.
    #[must_use]
    pub const fn own(&self) -> Option<u16> {
        self.own
    }

    /// The invitations between listing `id` and the player's own.
    #[must_use]
    pub fn invitation(&self, id: u16) -> Invitation {
        match (self.sent.contains(&id), self.received.contains(&id)) {
            (true, true) => Invitation::Both,
            (true, false) => Invitation::Sent,
            (false, true) => Invitation::Received,
            (false, false) => Invitation::None,
        }
    }

    /// The listing whose invitation to the player's party `update` brings,
    /// for its chat line; `update` is applied already.
    #[must_use]
    pub fn invited_by(&self, update: &SearchUpdate) -> Option<&Listing> {
        match *update {
            SearchUpdate::Invitation {
                from,
                to,
                added: true,
            } if self.own == Some(to) && self.received.contains(&from) => self.get(from),
            _ => None,
        }
    }

    /// The order that seeks with the purpose `mode` and the description
    /// `text`: with the same description up already only the purpose
    /// changes, and with the same purpose too there is none. `target` is the
    /// listing "Join" was pressed on.
    #[must_use]
    pub fn begin(&self, mode: u8, text: &[u16], target: Option<u16>) -> Option<GameOrder> {
        if let Some(own) = self.own.and_then(|id| self.get(id))
            && own.message == text
        {
            return (own.search_type != mode).then_some(GameOrder::SearchUpdateMode { mode });
        }
        let target = target.filter(|id| self.by_id.contains_key(id));
        Some(search_begin_for(mode, text, target.unwrap_or(0)))
    }

    /// What `press` on the `selected` listing sends; `None` while its button
    /// cannot be pressed. "Join" without a search of one's own begins one,
    /// with the purpose `mode` and the description `text`.
    #[must_use]
    pub fn press(
        &self,
        press: PlayerPress,
        selected: Option<u16>,
        party: Party,
        here: Here,
        (mode, text): (u8, &[u16]),
    ) -> Option<GameOrder> {
        let id = selected?;
        let buttons = self.player_buttons(selected, party, here);
        let (state, order) = match press {
            PlayerPress::Accept => (
                buttons.accept,
                Some(GameOrder::SearchInviteAdd { party: id }),
            ),
            PlayerPress::Reject => (
                buttons.reject,
                Some(GameOrder::SearchInviteRemove { party: id }),
            ),
            PlayerPress::Uninvite => (
                buttons.uninvite,
                Some(GameOrder::SearchInviteRemove { party: id }),
            ),
            PlayerPress::Join if self.own.is_some() => {
                (buttons.join, Some(GameOrder::SearchInviteAdd { party: id }))
            }
            PlayerPress::Join => (buttons.join, self.begin(mode, text, Some(id))),
        };
        order.filter(|_| state == ButtonState::Enabled)
    }

    /// The rows of the purpose `mode` (the search mode). In Europe a listing
    /// of another language is hidden, unless `all_languages` is set or an
    /// invitation ties it to the player.
    #[must_use]
    pub fn category(&self, mode: u8, here: Here, all_languages: bool) -> Category<'_> {
        let mut shown: Vec<&Listing> = self
            .by_id
            .values()
            .filter(|l| l.search_type == mode)
            .collect();
        let total = shown.len();
        if filters_languages(here) && !all_languages {
            shown.retain(|l| {
                l.language == here.language || self.invitation(l.id) != Invitation::None
            });
        }
        // By invitation, then the smaller timestamp first.
        shown.sort_by_key(|l| (self.invitation(l.id), l.timestamp));
        Category { shown, total }
    }

    /// A row's size text, "party/largest" and "(heroes)" when it has any,
    /// coloured by whether the merged party is short of, at or over the
    /// map's largest; the player's own is always plain. `members` is
    /// [`Party::members`].
    #[must_use]
    pub fn size_text(&self, listing: &Listing, members: u32, here: Here) -> Option<StringKey> {
        let largest = here.max_party_size;
        let fit = if self.own == Some(listing.id) {
            Ordering::Less
        } else {
            merged(listing, members).cmp(&largest)
        };
        let [alone, with_heroes] = match fit {
            Ordering::Less => SIZE_PLAIN,
            Ordering::Equal => SIZE_FULL,
            Ordering::Greater => SIZE_OVER,
        };
        let size = u32::from(listing.party_size);
        match u32::from(listing.hero_count) {
            0 => StringKey::numbered(alone, &[size, largest]),
            heroes => StringKey::numbered(with_heroes, &[size, largest, heroes]),
        }
    }

    /// A row's district text: in Europe the short language name and the
    /// number, else the number; green for another party in the player's own
    /// district.
    #[must_use]
    pub fn district_text(&self, listing: &Listing, here: Here) -> Option<StringKey> {
        let green = self.own != Some(listing.id)
            && listing.district == here.district
            && listing.language == here.language;
        let district = u32::from(listing.district);
        if here.region == EUROPE {
            let id = if green {
                DISTRICT_LANGUAGE_HERE
            } else {
                DISTRICT_LANGUAGE
            };
            StringKey::nested_numbered(id, &[short_language(listing.language)], district)
        } else {
            let id = if green { DISTRICT_HERE } else { DISTRICT };
            StringKey::numbered(id, &[district])
        }
    }

    /// The Players page's buttons for the `selected` listing.
    #[must_use]
    pub fn player_buttons(&self, selected: Option<u16>, party: Party, here: Here) -> Buttons {
        let mut buttons = Buttons::default();
        let Some(listing) = selected.and_then(|id| self.get(id)) else {
            return buttons;
        };
        if self.own == Some(listing.id) {
            buttons.whisper = ButtonState::shown(!party.leads);
            return buttons;
        }
        buttons.whisper = ButtonState::Enabled;
        buttons.report = ButtonState::shown(listing.district == here.district);
        if !party.leads {
            return buttons;
        }
        let fits = ButtonState::shown(merged(listing, party.members) <= here.max_party_size);
        match self.invitation(listing.id) {
            Invitation::Both => {}
            Invitation::Sent => buttons.uninvite = ButtonState::Enabled,
            Invitation::Received => {
                buttons.accept = fits;
                buttons.reject = ButtonState::Enabled;
            }
            Invitation::None => buttons.join = fits,
        }
        buttons
    }
}

/// The size of the listing's party and the player's together.
fn merged(listing: &Listing, members: u32) -> u32 {
    u32::from(listing.party_size).saturating_add(members)
}

/// The size texts, without and with heroes: the merged party has room.
const SIZE_PLAIN: [u32; 2] = [0xcc2f, 0xe1bc];
/// The merged party would be exactly full.
const SIZE_FULL: [u32; 2] = [0xcc30, 0xe1be];
/// The merged party would be too large.
const SIZE_OVER: [u32; 2] = [0xcc31, 0xe1c0];

/// The district's number.
const DISTRICT: u32 = 0xcc2d;
/// The same, green.
const DISTRICT_HERE: u32 = 0xcc2e;
/// The language and the district's number.
const DISTRICT_LANGUAGE: u32 = 0xe1a1;
/// The same, green.
const DISTRICT_LANGUAGE_HERE: u32 = 0xe1a2;

/// Language 0's short name; languages 1 to 9 follow it.
const SHORT_LANGUAGE_FIRST: u32 = 0xe1c4;
/// Language 10's short name.
const SHORT_LANGUAGE_10: u32 = 0xe59e;
/// Language 17's short name.
const SHORT_LANGUAGE_17: u32 = 0xe1ce;

/// A language's short name; [`NO_STRING`] for one without.
fn short_language(language: u8) -> u32 {
    match language {
        0..=9 => SHORT_LANGUAGE_FIRST + u32::from(language),
        10 => SHORT_LANGUAGE_10,
        17 => SHORT_LANGUAGE_17,
        _ => NO_STRING,
    }
}

/// Whether the listings of other languages can be hidden: in Europe.
#[must_use]
pub const fn filters_languages(here: Here) -> bool {
    here.region == EUROPE
}

/// Whether the invite row can be used: the leader's, while the party's
/// `[members, players]` (its heroes and henchmen are members) are below the
/// map's `largest` of each; in a guild hall always.
#[must_use]
pub const fn can_invite(leads: bool, hall: bool, party: [u32; 2], largest: [u32; 2]) -> bool {
    leads && (hall || (party[0] < largest[0] && party[1] < largest[1]))
}

/// The player's own party, as the rows and buttons read it.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct Party {
    /// The player leads it.
    pub leads: bool,
    /// Its players, heroes and reservations; henchmen do not count.
    pub members: u32,
}

/// One button of the window's bottom row.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum ButtonState {
    /// Not shown.
    #[default]
    Hidden,
    /// Shown greyed.
    Disabled,
    /// Shown, can be pressed.
    Enabled,
}

impl ButtonState {
    const fn shown(enabled: bool) -> Self {
        if enabled {
            Self::Enabled
        } else {
            Self::Disabled
        }
    }
}

/// The bottom row's buttons but Close, which does not depend on the page.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct Buttons {
    /// "Accept".
    pub accept: ButtonState,
    /// "Add Hero".
    pub add_hero: ButtonState,
    /// "Add Henchman".
    pub add_henchman: ButtonState,
    /// "Reject".
    pub reject: ButtonState,
    /// "Join".
    pub join: ButtonState,
    /// "Kick".
    pub kick: ButtonState,
    /// "Uninvite".
    pub uninvite: ButtonState,
    /// "Whisper".
    pub whisper: ButtonState,
    /// "Report".
    pub report: ButtonState,
}

/// The Players page's buttons that send.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum PlayerPress {
    /// "Accept": invites the listing back.
    Accept,
    /// "Reject": its invitation goes.
    Reject,
    /// "Uninvite": the player's own invitation goes.
    Uninvite,
    /// "Join": invites it, or seeks with it as the target.
    Join,
}

/// The Heroes and Henchmen pages' buttons that send.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum MemberPress {
    /// "Add Hero" or "Add Henchman".
    Add,
    /// "Kick".
    Kick,
}

impl Buttons {
    /// `press` can be pressed on the Heroes or the Henchmen page.
    #[must_use]
    pub fn allows(&self, press: MemberPress) -> bool {
        let states: &[ButtonState] = match press {
            MemberPress::Add => &[self.add_hero, self.add_henchman],
            MemberPress::Kick => &[self.kick],
        };
        states.contains(&ButtonState::Enabled)
    }

    /// The button a double click on a hero or a henchman presses: the adding
    /// one when it can be pressed, else "Kick".
    #[must_use]
    pub fn member_double_click(&self) -> MemberPress {
        if self.allows(MemberPress::Add) {
            MemberPress::Add
        } else {
            MemberPress::Kick
        }
    }

    /// The button a double click on a listing presses: "Join" when it can be
    /// pressed, else "Accept".
    #[must_use]
    pub fn double_click(&self) -> PlayerPress {
        if self.join == ButtonState::Enabled {
            PlayerPress::Join
        } else {
            PlayerPress::Accept
        }
    }
}

/// The Heroes page's buttons; `in_party` says whether the selected hero is
/// in the party, `None` with no hero selected. Any member may add a hero.
#[must_use]
pub fn hero_buttons(in_party: Option<bool>) -> Buttons {
    in_party.map_or_else(Buttons::default, |inside| Buttons {
        add_hero: ButtonState::shown(!inside),
        kick: ButtonState::shown(inside),
        ..Buttons::default()
    })
}

/// The Henchmen page's buttons, as [`hero_buttons`]; only for the leader.
#[must_use]
pub fn henchman_buttons(leads: bool, in_party: Option<bool>) -> Buttons {
    in_party
        .filter(|_| leads)
        .map_or_else(Buttons::default, |inside| Buttons {
            add_henchman: ButtonState::shown(!inside),
            kick: ButtonState::shown(inside),
            ..Buttons::default()
        })
}
