//! The content page's two lists ("View Content Rights"): what the account
//! owns, from the login's content bits (`AtoC 17`'s `major` / `minor` words,
//! raw) and its access features.
//!
//! - `ListMajor`: [`MAJOR_ROWS`]; then [`text::DEMO_ONLY`] when a demo row (and no
//!   release) showed; then, still empty and without major bit 62, the empty line
//!   (by billing and two features).
//! - `ListMinor`: [`MINOR_ROWS`], [`DEMO_ROWS`], then one line per owned feature of
//!   [`FEATURES`]; empty: [`text::NO_FEATURES`].
//!
//! A content row shows when the account's territory and billing are in its
//! masks (a zero mask takes all) and its `major` / `minor` masks each are
//! zero or share a bit with the account's words. Its line is its text with
//! the campaign name ([`CAMPAIGN_NAMES`]) as `%str1%`; a demo row whose
//! `used` bit is set in `minor` takes its second text. A row whose `major`
//! mask is bit 62 alone (the time cards) is never listed here.
//!
//! Content bits, features and billing are account data: never logged.

use eden_client::PregameCharacters;
use eden_client::ui_strings::StringKey;

/// The client's string ids.
pub mod text {
    /// `TextMajor`: "Your account is authorized to play the following ...".
    pub const MAJOR_HEADING: u32 = 0x7e;
    /// `TextMinor`: "You have added the following extra features ...".
    pub const MINOR_HEADING: u32 = 0x7f;
    /// `TextStore`: the store line (its link is not built).
    pub const STORE: u32 = 0xd1d4;
    /// `ChinaBilling`: in place of [`STORE`] on billing 10 / 12.
    pub const CHINA_BILLING: u32 = 0xe979;
    /// `ListMajor`'s line when only a demo row showed.
    pub const DEMO_ONLY: u32 = 0x7d;
    /// `ListMajor` empty.
    pub const NO_RELEASE: u32 = 0x7b;
    /// `ListMajor` empty on billing 17.
    pub const NO_RELEASE_BILLING_17: u32 = 0x13b12;
    /// `ListMajor` empty on billing 10 / 12.
    pub const NO_RELEASE_CHINA: u32 = 0xe97a;
    /// `ListMajor` empty with feature [`super::FEATURE_NO_RELEASE_A`].
    pub const NO_RELEASE_FEATURE_A: u32 = 0x143a9;
    /// `ListMajor` empty with feature [`super::FEATURE_NO_RELEASE_B`].
    pub const NO_RELEASE_FEATURE_B: u32 = 0x164f5;
    /// `ListMinor` empty.
    pub const NO_FEATURES: u32 = 0x7c;
    /// A counted feature's line: `%num1%` the count, `%str1%` the name.
    pub const COUNTED: u32 = 0x78;
}

/// The feature that turns the empty release line into
/// [`text::NO_RELEASE_FEATURE_A`].
pub const FEATURE_NO_RELEASE_A: u16 = 0x44;
/// The feature that turns it into [`text::NO_RELEASE_FEATURE_B`].
pub const FEATURE_NO_RELEASE_B: u16 = 0x46;
/// Billing 17 (the release line's own empty text).
const BILLING_17: u32 = 17;
/// The two billings with [`text::CHINA_BILLING`].
pub const CHINA_BILLINGS: [u32; 2] = [10, 12];
/// Major bit 62: the account has time cards (the page then asks for them;
/// not built). An empty release list stays empty under it.
pub const MAJOR_TIME_CARDS: u64 = 1 << 62;

/// The campaign names a content row's text takes as `%str1%`, by the row's
/// campaign index.
pub const CAMPAIGN_NAMES: [u32; 6] = [0xa374, 0xa375, 0xa376, 0xa377, 0xe228, 0x11b81];

/// One row of a content table.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct ContentRow {
    /// Territories it shows in (bit `1 << territory`); 0 = all.
    pub territories: u32,
    /// Billings it shows for (bit `1 << billing`); 0 = all.
    pub billings: u32,
    /// `major` bits, one of which the account must have; 0 = none needed.
    pub major: u64,
    /// `minor` bits, likewise.
    pub minor: u64,
    /// The `minor` bits that pick [`Self::used_text`].
    pub used: u64,
    /// Index into [`CAMPAIGN_NAMES`] for `%str1%`.
    pub campaign: u8,
    /// The line.
    pub text: u32,
    /// The line when a [`Self::used`] bit is set.
    pub used_text: u32,
}

/// The second text of the rows that have none.
const NO_USED_TEXT: u32 = 0x187ca;

const fn row(major: u64, minor: u64, campaign: u8, text: u32) -> ContentRow {
    ContentRow {
        territories: 0,
        billings: 0,
        major,
        minor,
        used: 0,
        campaign,
        text,
        used_text: NO_USED_TEXT,
    }
}

const fn regional(territories: u32, minor: u64, text: u32) -> ContentRow {
    ContentRow {
        territories,
        ..row(0, minor, 0, text)
    }
}

const fn demo(minor: u64, used: u64, campaign: u8, text: u32, used_text: u32) -> ContentRow {
    ContentRow {
        used,
        used_text,
        ..row(0, minor, campaign, text)
    }
}

/// `ListMajor`'s table: the releases.
pub const MAJOR_ROWS: [ContentRow; 5] = [
    row(1, 0, 1, 0x5b),
    row(2, 0, 2, 0x5c),
    row(4, 0, 3, 0xca33),
    row(0, 0x2_0000, 4, 0xe215),
    row(MAJOR_TIME_CARDS, 0, 0, 0x56),
];

/// `ListMinor`'s first table: packs and bonuses, some by territory.
pub const MINOR_ROWS: [ContentRow; 45] = [
    row(0, 0x40, 0, 0x70),
    row(0, 0x1, 0, 0x77),
    row(0, 0x2, 0, 0x72),
    row(0, 0x4, 0, 0x60),
    row(0, 0x8, 0, 0x5e),
    row(0, 0x10, 0, 0x61),
    row(0, 0x20, 0, 0x62),
    regional(0x2, 0x80, 0x76),
    regional(0x2, 0x100, 0x75),
    regional(0x2, 0x200, 0x5d),
    regional(0x2, 0x400, 0x5f),
    regional(0x2, 0x800, 0x71),
    regional(0x2, 0x1000, 0x74),
    regional(0x2, 0x2000, 0x63),
    regional(0x10, 0x80, 0x226c),
    regional(0x10, 0x100, 0x2587),
    regional(0x10, 0x200, 0x2536),
    regional(0x10, 0x400, 0x2336),
    regional(0x10, 0x800, 0x20fd),
    regional(0x10, 0x1000, 0x22a2),
    regional(0x10, 0x2000, 0x249b),
    regional(0x68, 0x80, 0x226d),
    regional(0x68, 0x100, 0x2588),
    regional(0x68, 0x200, 0x20fe),
    regional(0x68, 0x400, 0x2337),
    regional(0x68, 0x800, 0x22a3),
    regional(0x68, 0x1000, 0x249c),
    regional(0x68, 0x2000, 0x2537),
    regional(0x5, 0x80, 0x7c55),
    regional(0x5, 0x100, 0x7c56),
    regional(0x5, 0x200, 0x7c57),
    regional(0x5, 0x400, 0x7c58),
    regional(0x5, 0x800, 0x7c59),
    regional(0x5, 0x1000, 0x7c5a),
    regional(0x5, 0x2000, 0x7c5b),
    row(0, 0x20_0000, 0, 0x54c8),
    row(0, 0x20_0000, 0, 0x552a),
    row(0, 0x400_0000, 0, 0x6df7),
    row(0, 0x200_0000, 0, 0x81f8),
    row(0, 0x4000, 0, 0xc9d2),
    row(0, 0x100_0000, 0, 0xd35a),
    row(0, 0x1_0000, 0, 0x1191d),
    row(0, 0x1_0000, 0, 0x1191e),
    row(0, 0x1_0000, 0, 0x1191f),
    row(0, 0x2_0000_0000, 0, 0x11b80),
];

/// `ListMinor`'s second table: the demos (trial or used up).
pub const DEMO_ROWS: [ContentRow; 10] = [
    demo(0x1000_0000, 0x1000_0000_0000_0000, 1, 0xaa93, 0xaa94),
    demo(0x800_0000, 0x800_0000_0000_0000, 1, 0x6e, 0x6f),
    demo(0x8000_0000, 0x8000_0000_0000_0000, 1, 0x13cc9, 0x13cca),
    demo(0x80_0000, 0x400_0000_0000_0000, 2, 0xaa93, 0xaa94),
    demo(0x4000_0000, 0x4000_0000_0000_0000, 1, 0x13cc9, 0x13cca),
    demo(0x40_0000, 0x200_0000_0000_0000, 3, 0xaa93, 0xaa94),
    demo(0x2000_0000, 0x2000_0000_0000_0000, 1, 0x13cc9, 0x13cca),
    demo(0x4_0000_0000, 0x100_0000_0000_0000, 4, 0x1366d, 0x1366e),
    demo(0x8_0000_0000, 0x10_0000_0000, 0, 0x141e0, 0x141e1),
    demo(0x20_0000_0000, 0x40_0000_0000, 0, 0x141e2, 0x141e3),
];

/// The account features `ListMinor` names: `(feature id, text, counted)`. A
/// counted feature's line is [`text::COUNTED`] with the count; the others
/// the name alone. Ids 1..=142; the ids without a text are not listed.
pub const FEATURES: [(u16, u32, bool); 87] = [
    (1, 0x79, true),
    (2, 0x7a, true),
    (3, 0x9f7a, false),
    (4, 0x9f7b, false),
    (5, 0x9f7c, false),
    (6, 0x9f7e, false),
    (7, 0x9f7d, false),
    (8, 0x9f7f, false),
    (9, 0xac73, false),
    (10, 0xac74, false),
    (11, 0xac75, false),
    (12, 0xac76, false),
    (13, 0xac77, false),
    (14, 0xac78, false),
    (15, 0xac79, false),
    (16, 0xc71e, false),
    (17, 0xd3e3, false),
    (18, 0xd3e4, false),
    (19, 0xdfe3, false),
    (20, 0xe6a5, false),
    (21, 0xf0d8, false),
    (22, 0xf0da, false),
    (23, 0xf0d9, false),
    (24, 0x111f9, false),
    (25, 0x10a3a, false),
    (26, 0x11a01, false),
    (27, 0x13154, false),
    (28, 0x1314a, false),
    (29, 0x1314c, false),
    (30, 0x1314e, false),
    (31, 0x13150, false),
    (32, 0x13152, false),
    (33, 0x13156, false),
    (34, 0x13193, false),
    (37, 0x14003, false),
    (38, 0x14004, false),
    (39, 0x14005, false),
    (40, 0x14006, false),
    (41, 0x14007, false),
    (87, 0x1460c, false),
    (88, 0x13154, false),
    (89, 0x155e5, true),
    (90, 0x155e6, true),
    (91, 0x155e7, true),
    (92, 0x155e8, true),
    (93, 0x155e9, false),
    (94, 0x156ad, false),
    (95, 0x15796, false),
    (98, 0x15bd6, false),
    (99, 0x15bd7, false),
    (101, 0x15bd8, false),
    (102, 0x15fb4, false),
    (103, 0x15fb5, false),
    (104, 0x15fb6, false),
    (105, 0x16892, false),
    (106, 0x16893, false),
    (107, 0x16894, false),
    (108, 0x16895, false),
    (109, 0x16896, false),
    (110, 0x16897, false),
    (111, 0x16b91, false),
    (112, 0x16b92, false),
    (113, 0x16b93, false),
    (114, 0x16b94, false),
    (115, 0x16b95, false),
    (116, 0x16b96, false),
    (117, 0x16b97, false),
    (118, 0x16e10, true),
    (119, 0x16f79, true),
    (120, 0x16f7a, false),
    (121, 0x17839, false),
    (122, 0x1783a, false),
    (123, 0x1783b, false),
    (124, 0x17da3, false),
    (125, 0x17da4, false),
    (126, 0x17da5, false),
    (127, 0x17de4, false),
    (128, 0x17de5, false),
    (129, 0x17e3d, false),
    (130, 0x17e3e, false),
    (131, 0x17e3f, false),
    (132, 0x17e40, false),
    (134, 0x187b9, true),
    (135, 0x13aee, false),
    (140, 0x13bd0, false),
    (141, 0x13bd1, false),
    (142, 0x13bd2, false),
];

/// The two lists' lines.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct ContentLists {
    /// `ListMajor`.
    pub major: Vec<StringKey>,
    /// `ListMinor`.
    pub minor: Vec<StringKey>,
}

/// The account facts the rows are matched against.
#[derive(Clone, Copy, Debug)]
struct Facts {
    territory: u32,
    billing: u32,
    major: u64,
    minor: u64,
}

/// `1 << value` as the client shifts it (the count taken mod 32).
const fn bit(value: u32) -> u32 {
    1 << (value & 31)
}

/// Adds `rows`' lines that show for `facts` to `out`; whether one of them
/// showed with no `used` bit set.
fn add_rows(rows: &[ContentRow], facts: Facts, out: &mut Vec<StringKey>) -> bool {
    let mut unused = false;
    for r in rows {
        let territory = r.territories == 0 || r.territories & bit(facts.territory) != 0;
        let billing = r.billings == 0 || r.billings & bit(facts.billing) != 0;
        let major = r.major == 0 || r.major & facts.major != 0;
        let minor = r.minor == 0 || r.minor & facts.minor != 0;
        if !(territory && billing && major && minor) || r.major == MAJOR_TIME_CARDS {
            continue;
        }
        let fresh = r.used & facts.minor == 0;
        let id = if fresh { r.text } else { r.used_text };
        let name = CAMPAIGN_NAMES
            .get(usize::from(r.campaign))
            .copied()
            .unwrap_or_default();
        out.push(StringKey::nested(id, &[name]).unwrap_or(StringKey::Id(id)));
        unused |= fresh;
    }
    unused
}

/// `ListMajor`'s line when nothing else is listed.
fn empty_major(account: &PregameCharacters) -> u32 {
    let billing = account.billing();
    if billing == BILLING_17 {
        text::NO_RELEASE_BILLING_17
    } else if CHINA_BILLINGS.contains(&billing) {
        text::NO_RELEASE_CHINA
    } else if account.feature_count(FEATURE_NO_RELEASE_A) != 0 {
        text::NO_RELEASE_FEATURE_A
    } else if account.feature_count(FEATURE_NO_RELEASE_B) != 0 {
        text::NO_RELEASE_FEATURE_B
    } else {
        text::NO_RELEASE
    }
}

/// The two lists for `account` (no content bits, as offline: both words 0).
#[must_use]
pub fn lists(account: &PregameCharacters) -> ContentLists {
    let [major, minor] = account.content_bits().unwrap_or([0, 0]);
    let facts = Facts {
        territory: account.territory(),
        billing: account.billing(),
        major,
        minor,
    };
    let mut out = ContentLists::default();
    let release = add_rows(&MAJOR_ROWS, facts, &mut out.major);
    add_rows(&MINOR_ROWS, facts, &mut out.minor);
    let demo = add_rows(&DEMO_ROWS, facts, &mut out.minor);
    for &(id, name, counted) in &FEATURES {
        let count = account.feature_count(id);
        if count == 0 {
            continue;
        }
        out.minor.push(if counted {
            StringKey::nested_numbered(text::COUNTED, &[name], count).unwrap_or(StringKey::Id(name))
        } else {
            StringKey::Id(name)
        });
    }
    if demo && !release {
        out.major.push(StringKey::Id(text::DEMO_ONLY));
    }
    if out.major.is_empty() && major & MAJOR_TIME_CARDS == 0 {
        out.major.push(StringKey::Id(empty_major(account)));
    }
    if out.minor.is_empty() {
        out.minor.push(StringKey::Id(text::NO_FEATURES));
    }
    out
}
