//! A synthetic snapshot, so the grid can be run and looked at with no account
//! data of any kind.
//!
//! # Every value here is invented
//!
//! **No real character name may enter this repository.** The names below are
//! not merely fake — they are **visibly** fake, which is the property anyone
//! can check.
//!
//! The rest of a card is invented too.
//!
//! # This is not the live path
//!
//! The card grid can be populated from game messages, and the
//! live path is the session machine's. Both
//! are wired by the composition root, not here. This module exists so that
//! the character select has an input during development that requires neither.
//!
//! # What it exercises
//!
//! Four cards, chosen to cover the layout's branches rather than to look
//! plausible: a named campaign and a named pair of professions, a `PvP`
//! character, a guild member, and — the row that matters — one card whose
//! campaign and secondary profession ids are **outside** the classifiers'
//! ranges, so the `None` path draws in every run rather than only in a test.
//!
//! Ten more follow them (Echo … November: more
//! characters to test the card roll), so the roster outgrows the ring's eight
//! visible cards and it scrolls, wraps and rolls. They vary every field a
//! `Sort` order could read: level 1 to 20, all ten primary professions and a
//! card with no secondary, campaigns 0 to 3 (`PvP` exactly when campaign 0), guild or not, and the
//! last outpost. Some deliberately tie with another card (a level, a profession, an outpost) so an
//! order's tie-break is exercised.
//!
//! # The demo snapshot carries NO labels, deliberately
//!
//! [`demo_characters`] leaves [`PregameLabels`] empty, so a demo run draws a
//! row of bare the coded text ids. That is not an oversight and it must not be
//! "fixed" by pasting the client's words in: a dead text pipeline must not be
//! able to produce a screen that reads
//! correctly, and the demo is what `eden-cli` draws when nothing else is
//! available. Synthetic labels there would make the *default* run look
//! resolved.
//!
//! [`demo_labels`] is the opposite fixture and is for **tests and the
//! offscreen harness**, where a human is looking at the resolved branch on
//! purpose. Its text is visibly synthetic for the same reason the names are.
//!
//! # Every card is dressed, and no two look alike
//!
//! The character-select ring renders every card's character, so the fixture
//! reads as a roster: the first four are two sexes, four professions, four
//! faces and hair styles, each in a full armour set of its own profession. A
//! card may carry a decoded appearance word and worn item ids; these are
//! invented on exactly the terms the names are — chosen slot
//! by slot out of the retail tables, nothing from any account.
//!
//! The armour is four **composite item ids**,
//! one each of composite type 14, 15, 16 and 18 from the `(type, race,
//! profession)` id lists of the composite data file (`fileId 0x33EA`), taken as
//! a consecutive run — the file stores a set's pieces side by side. The
//! campaign of origin (appearance bits 30..31) is the race whose lists carry
//! the profession, so every card resolves its own base body and needs no
//! fallback.
//!
//! **Only those four sets are used.** No other worn id has been shown to
//! load, so the ten later cards each wear one of the four, on that set's own
//! body (the appearance word's profession and race are the set's), and differ
//! by sex, height, face, hair and dye. Their *card* primary profession is set
//! independently, which is how the roster reaches all ten professions: the
//! body a card draws and the profession its info line names are separate
//! fields of the summary.
//!
//! Every piece is **dyed**, because an undyed piece keeps its authored grey
//! wherever the item is dyeable (its colour is the identity → no shift,
//! `eden_assets::composite::dye`) and a roster of grey characters reads as a
//! texturing bug. The dyes are `{color, material}` in dye mode: `material` 1,
//! the first palette row, and `color` one dye colour index per nibble (blue 2,
//! green 3, purple 4, red 5, yellow 6, brown 7, orange 8, silver 9, black 10,
//! gray 11, white 12, pink 13). Invented, like everything here.
//!
//! Alpha was created with all three beta modes (invented too), so the
//! character select's Info block draws its mode icons; every other card none.

use eden_client::qol::beta_modes::BetaModes;
use eden_client::{
    CharacterCard, CharacterName, DeleteOutcome, PROFESSION_COUNT, PieceDye, PregameButton,
    PregameCharacters, PregameLabels, profession_string_id,
};

/// One dye-mode piece dye: `color` nibbles on palette row 1.
const fn dye(color: u16) -> PieceDye {
    PieceDye { color, material: 1 }
}

/// One appearance word, packed by the appearance-slot table
/// (written out because `eden-ui` may not name `eden-assets`): sex bit 0,
/// height bits 1..4, skin colour 5..9, hair colour 10..14, face style
/// 15..19, primary profession 20..23, hair style 24..29, campaign of origin
/// 30..31.
#[allow(clippy::too_many_arguments)] // one argument per appearance slot
const fn appearance(
    sex: u32,
    height: u32,
    skin: u32,
    hair_colour: u32,
    face: u32,
    profession: u32,
    hair_style: u32,
    campaign: u32,
) -> u32 {
    (sex & 1)
        | ((height & 0xf) << 1)
        | ((skin & 0x1f) << 5)
        | ((hair_colour & 0x1f) << 10)
        | ((face & 0x1f) << 15)
        | ((profession & 0xf) << 20)
        | ((hair_style & 0x3f) << 24)
        | ((campaign & 0x3) << 30)
}

/// Alpha: a male Warrior (profession 1, campaign 0), items 50/51/52/54.
const ALPHA_APPEARANCE: u32 = appearance(0, 2, 2, 3, 4, 1, 5, 0);
const ALPHA_WORN: [u16; 4] = [50, 51, 52, 54];
/// Red, with brown boots.
const ALPHA_DYE: [PieceDye; 4] = [dye(5), dye(5), dye(5), dye(7)];
/// Bravo: a female Assassin (profession 7, campaign 1), items 955..=958.
const BRAVO_APPEARANCE: u32 = appearance(1, 0, 4, 1, 2, 7, 3, 1);
const BRAVO_WORN: [u16; 4] = [955, 956, 957, 958];
/// Black, with silver gloves.
const BRAVO_DYE: [PieceDye; 4] = [dye(10), dye(10), dye(9), dye(10)];
/// Charlie: a female Mesmer (profession 5, campaign 0), items 665..=668.
const CHARLIE_APPEARANCE: u32 = appearance(1, 1, 1, 6, 6, 5, 8, 0);
const CHARLIE_WORN: [u16; 4] = [665, 666, 667, 668];
/// Purple, and a two-dye blue+white (`0xC2`) on the legs.
const CHARLIE_DYE: [PieceDye; 4] = [dye(4), dye(4), dye(4), dye(0xC2)];
/// Delta: a male Dervish (profession 10, campaign 2), items 3214..=3217.
const DELTA_APPEARANCE: u32 = appearance(0, 3, 8, 2, 3, 10, 2, 2);
const DELTA_WORN: [u16; 4] = [3214, 3215, 3216, 3217];
/// Yellow and orange.
const DELTA_DYE: [PieceDye; 4] = [dye(6), dye(8), dye(6), dye(8)];

/// One of the later cards: its look (a body wearing one of the four sets
/// above) and the summary fields a `Sort` order could read. The name is
/// `"Synthetic "` + `name`.
struct Extra {
    name: &'static str,
    appearance: u32,
    worn: [u16; 4],
    dye: [PieceDye; 4],
    last_outpost: u16,
    campaign: u8,
    level: u8,
    is_pvp: bool,
    has_guild: bool,
    primary: u8,
    secondary: u8,
}

/// The ten later cards, in roster order after Delta. Each body is one of the
/// four sets' own (profession and campaign of origin as the set's) with sex,
/// height, skin, hair colour, face and hair style varied; skin and hair
/// colour tint is not known, face and hair land by the client's
/// `% count` (`eden_assets::composite::style`), so every value resolves.
const EXTRAS: [Extra; 10] = [
    // Female, Alpha's Warrior set; silver with blue boots.
    Extra {
        name: "Echo",
        appearance: appearance(1, 5, 2, 1, 3, 1, 2, 0),
        worn: ALPHA_WORN,
        dye: [dye(9), dye(9), dye(9), dye(2)],
        last_outpost: 55,
        campaign: 1,
        level: 20,
        is_pvp: false,
        has_guild: true,
        primary: 2,
        secondary: 4,
    },
    // Male, Charlie's Mesmer set; green, green+white legs.
    Extra {
        name: "Foxtrot",
        appearance: appearance(0, 4, 3, 2, 5, 5, 4, 0),
        worn: CHARLIE_WORN,
        dye: [dye(3), dye(3), dye(3), dye(0xC3)],
        last_outpost: 194,
        campaign: 1,
        level: 7,
        is_pvp: false,
        has_guild: false,
        primary: 3,
        secondary: 6,
    },
    // Male, Bravo's Assassin set; red and black.
    Extra {
        name: "Golf",
        appearance: appearance(0, 2, 3, 3, 4, 7, 5, 1),
        worn: BRAVO_WORN,
        dye: [dye(5), dye(10), dye(5), dye(10)],
        last_outpost: 248,
        campaign: 2,
        level: 12,
        is_pvp: false,
        has_guild: true,
        primary: 4,
        secondary: 7,
    },
    // Female, Delta's Dervish set; pink and white. Alpha's outpost.
    Extra {
        name: "Hotel",
        appearance: appearance(1, 1, 6, 4, 2, 10, 3, 2),
        worn: DELTA_WORN,
        dye: [dye(13), dye(12), dye(13), dye(12)],
        last_outpost: 449,
        campaign: 3,
        level: 3,
        is_pvp: false,
        has_guild: false,
        primary: 6,
        secondary: 10,
    },
    // Male, Alpha's set on another face; gray with brown boots. `PvP`.
    Extra {
        name: "India",
        appearance: appearance(0, 6, 4, 5, 1, 1, 7, 0),
        worn: ALPHA_WORN,
        dye: [dye(11), dye(11), dye(7), dye(7)],
        last_outpost: 0,
        campaign: 0,
        level: 20,
        is_pvp: true,
        has_guild: false,
        primary: 8,
        secondary: 5,
    },
    // Female, Bravo's set on another face; purple and silver. `PvP`.
    Extra {
        name: "Juliett",
        appearance: appearance(1, 3, 2, 5, 5, 7, 6, 1),
        worn: BRAVO_WORN,
        dye: [dye(4), dye(9), dye(4), dye(9)],
        last_outpost: 0,
        campaign: 0,
        level: 20,
        is_pvp: true,
        has_guild: true,
        primary: 9,
        secondary: 3,
    },
    // Female, Charlie's set on another face; orange and yellow. No
    // secondary profession, level 1.
    Extra {
        name: "Kilo",
        appearance: appearance(1, 2, 5, 7, 3, 5, 2, 0),
        worn: CHARLIE_WORN,
        dye: [dye(8), dye(6), dye(8), dye(6)],
        last_outpost: 148,
        campaign: 1,
        level: 1,
        is_pvp: false,
        has_guild: false,
        primary: 1,
        secondary: 0,
    },
    // Male, Delta's set on another face; blue and white. Bravo's level and
    // outpost.
    Extra {
        name: "Lima",
        appearance: appearance(0, 7, 10, 1, 6, 10, 5, 2),
        worn: DELTA_WORN,
        dye: [dye(2), dye(12), dye(2), dye(12)],
        last_outpost: 250,
        campaign: 2,
        level: 15,
        is_pvp: false,
        has_guild: true,
        primary: 7,
        secondary: 2,
    },
    // Female, Alpha's set; white and red.
    Extra {
        name: "Mike",
        appearance: appearance(1, 0, 6, 9, 7, 1, 9, 0),
        worn: ALPHA_WORN,
        dye: [dye(12), dye(5), dye(12), dye(5)],
        last_outpost: 857,
        campaign: 3,
        level: 9,
        is_pvp: false,
        has_guild: false,
        primary: 5,
        secondary: 8,
    },
    // Male, Bravo's set on another face; brown and green.
    Extra {
        name: "November",
        appearance: appearance(0, 5, 5, 8, 1, 7, 2, 1),
        worn: BRAVO_WORN,
        dye: [dye(7), dye(3), dye(7), dye(3)],
        last_outpost: 77,
        campaign: 1,
        level: 18,
        is_pvp: false,
        has_guild: true,
        primary: 10,
        secondary: 9,
    },
];

/// A synthetic snapshot for running the grid without an account.
///
/// The account-level fields are territory id 2, billing-info code 8 and five
/// access feature entries whose *count* is what a surface may use.
#[must_use]
pub fn demo_characters() -> PregameCharacters {
    let mut characters = PregameCharacters::from_login(2, 8, vec![1, 2, 3, 4, 5]);

    characters.push(CharacterCard {
        name: CharacterName::new("Synthetic Alpha".to_owned()),
        error: 0,
        last_outpost: 449,
        campaign: 1,
        level: 20,
        is_pvp: false,
        helm_shown: true,
        has_guild: true,
        primary_profession: 1,
        secondary_profession: 3,
        appearance_word: ALPHA_APPEARANCE,
        worn: ALPHA_WORN.to_vec(),
        dye: ALPHA_DYE.to_vec(),
        beta_modes: BetaModes::from_summary(true, true, true),
    });

    characters.push(CharacterCard {
        name: CharacterName::new("Synthetic Bravo".to_owned()),
        error: 0,
        last_outpost: 250,
        campaign: 2,
        level: 15,
        is_pvp: false,
        helm_shown: true,
        has_guild: false,
        primary_profession: 7,
        secondary_profession: 8,
        appearance_word: BRAVO_APPEARANCE,
        worn: BRAVO_WORN.to_vec(),
        dye: BRAVO_DYE.to_vec(),
        beta_modes: BetaModes::NONE,
    });

    characters.push(CharacterCard {
        name: CharacterName::new("Synthetic Charlie".to_owned()),
        error: 0,
        last_outpost: 0,
        campaign: 0,
        level: 20,
        is_pvp: true,
        helm_shown: true,
        has_guild: false,
        primary_profession: 5,
        secondary_profession: 6,
        appearance_word: CHARLIE_APPEARANCE,
        worn: CHARLIE_WORN.to_vec(),
        dye: CHARLIE_DYE.to_vec(),
        beta_modes: BetaModes::NONE,
    });

    // The unestablished-id card. Campaign 9 is reachable -- the field is four
    // bits wide -- and profession 0 exists in the client's own 11-entry table
    // with nothing establishing what it is. Both draw as numbers.
    characters.push(CharacterCard {
        name: CharacterName::new("Synthetic Delta".to_owned()),
        error: 3,
        last_outpost: 897,
        campaign: 9,
        level: 1,
        is_pvp: false,
        helm_shown: true,
        has_guild: false,
        primary_profession: 10,
        secondary_profession: 0,
        appearance_word: DELTA_APPEARANCE,
        worn: DELTA_WORN.to_vec(),
        dye: DELTA_DYE.to_vec(),
        beta_modes: BetaModes::NONE,
    });

    for extra in &EXTRAS {
        characters.push(CharacterCard {
            name: CharacterName::new(format!("Synthetic {}", extra.name)),
            error: 0,
            last_outpost: extra.last_outpost,
            campaign: extra.campaign,
            level: extra.level,
            is_pvp: extra.is_pvp,
            helm_shown: true,
            has_guild: extra.has_guild,
            primary_profession: extra.primary,
            secondary_profession: extra.secondary,
            appearance_word: extra.appearance,
            worn: extra.worn.to_vec(),
            dye: extra.dye.to_vec(),
            beta_modes: BetaModes::NONE,
        });
    }

    characters
}

/// The bytes of [`demo_slot_order`].
const DEMO_SLOT_ORDER: [u8; 14] = [4, 7, 11, 2, 9, 14, 12, 6, 13, 8, 3, 10, 1, 5];

/// The demo's `SlotOrder`, for `PregameModel::demo`:
/// **a fixture, in memory only, never persisted.** Retail keeps it in an
/// ACCT pref, which is uploaded, and Eden reads and writes no prefs. It
/// exists so `Sort`'s three orders visibly differ on the demo: the
/// NATO names are already in name order, so without it "None" would equal
/// "Alphabetize".
///
/// Byte `i` is 1 + the display position of the `i`-th card in name order
/// (for this roster, roster slot `i`). Deliberately shuffled: "None" shows
/// Mike, Delta, Kilo, Alpha, November, Hotel, Bravo, Juliett, Echo, Lima,
/// Charlie, Golf, India, Foxtrot, then the two empty slots (the demo's
/// capacity is 16), which the bytes leave last.
#[must_use]
pub fn demo_slot_order() -> Vec<u8> {
    DEMO_SLOT_ORDER.to_vec()
}

/// The server's half of a character delete, faked in memory so the demo can
/// show the flow: Eden does not dial the live server here, and the demo has
/// no session.
///
/// It answers every delete of an existing card with `NET_SUCCESS` and applies
/// it with [`PregameCharacters::remove`], the call `Session`'s success path
/// makes, so the list the screen then shows is the one a session would hold. It
/// keeps the deletes rather than a roster because a roster cannot be copied (a
/// card's name has no clone).
///
/// **Test-only now**: the demo no longer routes its deletes here (the flow
/// tests drive it as the fake server).
///
/// **It always starts from [`demo_characters`]**, so it is valid only beside
/// `PregameModel::demo()`'s roster. A model built from any other roster must
/// not route its deletes here: [`Self::roster`] would hand back the demo's.
#[derive(Debug, Default)]
pub struct DemoAccount {
    /// The roster slots deleted so far, each an index into the list as it was
    /// at that delete.
    deleted: Vec<usize>,
}

impl DemoAccount {
    /// The list as the server now holds it: [`demo_characters`] less every
    /// delete, in order.
    #[must_use]
    pub fn roster(&self) -> PregameCharacters {
        let mut roster = demo_characters();
        for &slot in &self.deleted {
            roster.remove(slot);
        }
        roster
    }

    /// `CtoA 7` for roster slot `slot`, answered at once: the outcome a
    /// session reports, or `None` for a slot past the list (the session's
    /// `NoSuchCharacter`: nothing is sent).
    pub fn delete(&mut self, slot: usize) -> Option<DeleteOutcome> {
        (slot < self.roster().characters().len()).then(|| {
            self.deleted.push(slot);
            DeleteOutcome::Deleted { index: slot }
        })
    }
}

/// Synthetic resolved labels, for exercising the drawn-text branch.
///
/// # Why it goes through the real resolver
///
/// [`PregameLabels`]'s fields are private and its only constructors resolve
/// something, so this cannot hand the row a hand-built value — it supplies a
/// lookup and lets `eden-client` walk the same ids, build the same coded
/// strings and run the same `eden-text` substitution a retail table would.
/// A fixture that skipped that would test the widget and not the seam.
///
/// `eden-ui` may name neither `eden-text` nor `eden-locale`, which is why the
/// entry point is [`PregameLabels::resolve_with`]'s closure form rather than
/// an `impl TemplateSource`.
///
/// # The text is visibly synthetic
///
/// `syn-1c3`, not *"Play"*. **No client string is committed here**, which is
/// the boundary on committed text, and the harder-won half: a fixture carrying the
/// real words would render a screen indistinguishable from a working
/// pipeline, and someone would eventually screenshot it as one.
#[must_use]
pub fn demo_labels() -> PregameLabels {
    // Buttons AND professions. Covering only the buttons would leave the card
    // grid's own resolved branch -- `profession_label`'s `Some` arm -- drawn by
    // nothing a person looks at, which is the gap the offscreen harness exists
    // to close and would have reopened one panel over.
    let mut wanted: Vec<u32> = PregameButton::ALL.iter().map(|b| b.string_id()).collect();
    wanted.extend(
        (0..u8::try_from(PROFESSION_COUNT).unwrap_or(u8::MAX)).filter_map(profession_string_id),
    );
    PregameLabels::resolve_with(move |id| {
        wanted
            .contains(&id)
            .then(|| format!("syn-{id:x}").encode_utf16().collect())
    })
}

#[cfg(test)]
mod tests {

    use super::{
        ALPHA_APPEARANCE, ALPHA_WORN, BRAVO_APPEARANCE, BRAVO_WORN, CHARLIE_APPEARANCE,
        CHARLIE_WORN, DELTA_APPEARANCE, DELTA_WORN, DeleteOutcome, DemoAccount, demo_characters,
    };

    /// Every card is dressed and looks like nobody else: distinct words, both
    /// sexes, and the word's profession is the card's primary for the first
    /// four. Every card wears one of the four sets shown to load, on that
    /// set's own body (profession and campaign of origin).
    #[test]
    fn every_card_is_a_distinct_dressed_character() {
        eden_client::use_test_item_colours();
        let characters = demo_characters();
        let cards = characters.characters();
        let words: std::collections::BTreeSet<u32> =
            cards.iter().map(|c| c.appearance_word).collect();
        assert_eq!(words.len(), cards.len(), "no two cards share a look");
        assert!(words.iter().any(|w| w & 1 == 0) && words.iter().any(|w| w & 1 == 1));
        let sets = [
            (ALPHA_WORN, ALPHA_APPEARANCE),
            (BRAVO_WORN, BRAVO_APPEARANCE),
            (CHARLIE_WORN, CHARLIE_APPEARANCE),
            (DELTA_WORN, DELTA_APPEARANCE),
        ];
        // (profession, campaign of origin): bits 20..23 and 30..31.
        let body = |word: u32| ((word >> 20) & 0xf, word >> 30);
        for (i, card) in cards.iter().enumerate() {
            assert_eq!(card.worn.len(), 4, "a full four-piece set");
            assert_eq!(card.dye.len(), card.worn.len(), "one dye per piece");
            assert!(
                card.dye.iter().all(|d| d.shift().is_some()),
                "every piece dyed: an undyed piece draws its authored grey"
            );
            let (_, set_word) = sets
                .iter()
                .find(|(worn, _)| card.worn == worn)
                .unwrap_or_else(|| panic!("card {i} wears a set never shown to load"));
            assert_eq!(body(card.appearance_word), body(*set_word), "card {i}");
            if i < sets.len() {
                assert_eq!(
                    (card.appearance_word >> 20) & 0xf,
                    u32::from(card.primary_profession),
                    "the body's profession is the card's"
                );
            }
        }
    }

    /// The whole fixture is safe to format, for the same composed reason the
    /// panel is.
    #[test]
    fn the_fixture_never_format_prints_a_character_name() {
        let rendered = format!("{:?}", demo_characters());

        assert!(!rendered.contains("Synthetic"), "{rendered}");
        assert!(rendered.contains("[redacted character name]"), "{rendered}");
    }

    /// The fake account deletes by the index of the list as it stands, as a
    /// session does, and refuses a slot past it without recording anything.
    #[test]
    fn the_demo_account_deletes_in_order_and_refuses_past_the_list() {
        let mut account = DemoAccount::default();
        let full = demo_characters().characters().len();
        assert_eq!(account.delete(full), None);
        assert_eq!(account.roster().characters().len(), full);

        let third = demo_characters().characters()[2].appearance_word;
        assert_eq!(account.delete(0), Some(DeleteOutcome::Deleted { index: 0 }));
        assert_eq!(account.delete(0), Some(DeleteOutcome::Deleted { index: 0 }));
        let roster = account.roster();
        assert_eq!(roster.characters().len(), full - 2);
        assert_eq!(
            roster.characters()[0].appearance_word,
            third,
            "card 2 is first"
        );
    }
}
