//! The name filters: the `ShowNames` and near-names masks, the Alt and Control holds that flip
//! them, the account prefs behind them, and the character half of the type test the masks are
//! tested with — plus the consider colour, the tag's colour.
//!
//! **Eden has no relation**, status word or class flags yet, so a character without
//! them passes only the type test's shortcuts, and every mask the keys and prefs
//! build admits none: the filters are wired, and show nothing until those
//! inputs exist. The relation comes from the agent's team token against the
//! player's. On the player's token it is `1` for a player or class flags `& 0x30`,
//! else `6` for `0x200`, `5` for `0x100` and `4` otherwise; the token `'mina'` gives
//! `2`, any other non-combatant token ? `6`: `3`.
//!
//! Source: the relation names from GWCA `Allegiance`, as labels only.

/// The relation id, labelled with GWCA's `Allegiance` names; each value means what
/// the client's does.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Relation {
    /// `1`: ally.
    Ally = 1,
    /// `2`: neutral.
    Neutral = 2,
    /// `3`: enemy.
    Enemy = 3,
    /// `4`: spirit or pet.
    SpiritPet = 4,
    /// `5`: minion.
    Minion = 5,
    /// `6`: NPC or minipet.
    Npc = 6,
}

impl Relation {
    /// The mask bit the type test requires for this relation:
    #[must_use]
    pub const fn type_bit(self) -> u32 {
        match self {
            Self::Ally => 0x1,
            Self::Neutral => 0x2,
            Self::Enemy => 0x8,
            Self::SpiritPet => 0x10,
            Self::Minion => 0x40,
            Self::Npc => 0x80,
        }
    }

    /// `rel − 1`, the shift of the "skip living/dead of relation r" bits.
    const fn shift(self) -> u32 {
        match self {
            Self::Ally => 0,
            Self::Neutral => 1,
            Self::Enemy => 2,
            Self::SpiritPet => 3,
            Self::Minion => 4,
            Self::Npc => 5,
        }
    }
}

/// The type word of a character: every character has `0xDB`.
pub const LIVING_TYPE_WORD: u32 = 0xDB;

/// The character status bits the type test and the consider colour read.
pub mod status {
    /// `mask & 4` admits a character with this bit (GWCA "has quest").
    pub const QUEST: u32 = 0x2;
    /// The player's own character.
    pub const OWN: u32 = 0x4;
    /// Dead.
    pub const DEAD: u32 = 0x8;
    /// `mask & 0x2000000` skips it (GWCA "being observed").
    pub const OBSERVED: u32 = 0x40_0000;
}

/// The character class bits the type test reads.
pub mod class_flag {
    /// Selectable dead.
    pub const DEAD_SELECTABLE: u32 = 0x8;
    /// `mask & 0x20` admits the class.
    pub const MASK_20: u32 = 0x10;
    /// Never selectable.
    pub const NEVER: u32 = 0x1_0000;
}

/// The type test's mask bits that are not relation bits.
pub mod mask {
    /// The quest shortcut (`status::QUEST`).
    pub const QUEST: u32 = 0x4;
    /// The class shortcut (`class_flag::MASK_20`).
    pub const CLASS: u32 = 0x20;
    /// The player shortcut.
    pub const PLAYER: u32 = 0x100;
    /// `0x800 << (rel − 1)`: skip a dead character of that relation.
    pub const SKIP_DEAD_BASE: u32 = 0x800;
    /// With status word bit `4`, skip a dead character.
    pub const SKIP_DEAD_STATE: u32 = 0x2_0000;
    /// `0x40000 << (rel − 1)`: skip a living character of that relation.
    pub const SKIP_LIVING_BASE: u32 = 0x4_0000;
    /// Skip a character with `status::OBSERVED`.
    pub const SKIP_OBSERVED: u32 = 0x200_0000;
}

/// The status word bit `mask::SKIP_DEAD_STATE` tests.
pub const STATE_WORD_SKIP: u32 = 0x4;

/// What the type test reads off a character.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Default)]
pub struct CharType {
    /// The type word ([`LIVING_TYPE_WORD`]).
    pub type_word: u32,
    /// The relation; `None`: Eden has none (see the module docs).
    pub relation: Option<Relation>,
    /// The status bits ([`status`]).
    pub status: u32,
    /// The class flags ([`class_flag`]).
    pub class_flags: u32,
    /// A player.
    pub player: bool,
    /// The status word.
    pub state_word: u32,
}

/// The character type test.
#[must_use]
pub const fn char_test_type(m: u32, c: &CharType) -> bool {
    if c.class_flags & class_flag::NEVER != 0 {
        return false;
    }
    let shortcut = (m & mask::PLAYER != 0 && c.player)
        || (m & mask::CLASS != 0 && c.class_flags & class_flag::MASK_20 != 0)
        || (m & mask::QUEST != 0 && c.status & status::QUEST != 0);
    if !shortcut {
        let related = match c.relation {
            Some(r) => m & r.type_bit() != 0,
            None => false,
        };
        if c.type_word & m == 0 || !related {
            return false;
        }
    }
    if c.status & status::DEAD == 0 {
        if let Some(r) = c.relation
            && m & mask::SKIP_LIVING_BASE.wrapping_shl(r.shift()) != 0
        {
            return false;
        }
    } else {
        if c.class_flags & class_flag::DEAD_SELECTABLE == 0 {
            return false;
        }
        let skip = match c.relation {
            Some(r) => m & mask::SKIP_DEAD_BASE.wrapping_shl(r.shift()) != 0,
            None => false,
        };
        if skip || (m & mask::SKIP_DEAD_STATE != 0 && c.state_word & STATE_WORD_SKIP != 0) {
            return false;
        }
    }
    !(m & mask::SKIP_OBSERVED != 0 && c.status & status::OBSERVED != 0)
}

/// The mission's map: what the masks branch on.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum MissionMap {
    /// `0`.
    Outpost,
    /// `1`.
    Explorable,
    /// `2`.
    Loading,
}

/// The game-flag bits the `ShowNames` mask is built from.
pub mod game_flag {
    /// Show ally names.
    pub const ALLY_NAMES: u32 = 0x4000;
    /// Show foe names.
    pub const FOE_NAMES: u32 = 0x8000;
    /// The gamepad's `0x130` toggle (`NameFilter::toggle_all`).
    pub const ALL_NAMES_TOGGLE: u32 = 0x10_0000;
}

/// The `ShowNames` masks.
pub mod show_mask {
    /// Foes, explorable.
    pub const FOES_EXPLORABLE: u32 = 0x0000_2008;
    /// Foes, elsewhere.
    pub const FOES_ELSEWHERE: u32 = 0x0200_0001;
    /// Allies, explorable.
    pub const ALLIES_EXPLORABLE: u32 = 0x0A00_0693;
    /// Allies, explorable, observing.
    pub const ALLIES_EXPLORABLE_OBSERVER: u32 = 0x0800_0693;
    /// Allies, elsewhere.
    pub const ALLIES_ELSEWHERE: u32 = 0x0000_06A0;
    /// The nearby mask by default.
    pub const NEARBY: u32 = 0x404;
    /// The nearby mask with pref `0x3b` on a team-coloured explorable map.
    pub const NEARBY_PVP: u32 = 0x0A00_249F;
    /// [`NEARBY_PVP`] while observing.
    pub const NEARBY_PVP_OBSERVER: u32 = 0x0800_249F;
}

/// The mission flags' bit the nearby mask needs (team colours).
pub const MISSION_TEAM_FLAG: u32 = 0x4_0000;

/// The show-names mask from the game flags.
#[must_use]
pub const fn show_names_mask(game_flags: u32, map: MissionMap, observer: bool) -> u32 {
    let explorable = matches!(map, MissionMap::Explorable);
    let mut m = 0;
    if game_flags & game_flag::FOE_NAMES != 0 {
        m |= if explorable {
            show_mask::FOES_EXPLORABLE
        } else {
            show_mask::FOES_ELSEWHERE
        };
    }
    if game_flags & game_flag::ALLY_NAMES != 0 {
        m |= match (explorable, observer) {
            (true, true) => show_mask::ALLIES_EXPLORABLE_OBSERVER,
            (true, false) => show_mask::ALLIES_EXPLORABLE,
            (false, _) => show_mask::ALLIES_ELSEWHERE,
        };
    }
    m
}

/// The near-names mask.
#[must_use]
pub const fn nearby_mask(
    prefs: &NamePrefs,
    map: MissionMap,
    mission_flags: u32,
    observer: bool,
) -> u32 {
    let pvp = prefs.nearby_pvp
        && matches!(map, MissionMap::Explorable)
        && mission_flags & MISSION_TEAM_FLAG != 0;
    match (pvp, observer) {
        (true, true) => show_mask::NEARBY_PVP_OBSERVER,
        (true, false) => show_mask::NEARBY_PVP,
        (false, _) => show_mask::NEARBY,
    }
}

/// The account prefs behind the tags, at the client's defaults (`0x3b` is set
/// to 1, `0x3c`, `0x59`, `0x5a` to 0). **Eden-local**: the account blob's flag
/// record is not read yet.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
#[allow(
    clippy::struct_excessive_bools,
    reason = "four independent pref flags, not a mode"
)]
pub struct NamePrefs {
    /// Flag `0x3b` (GWCA `AlwaysShowNearbyNamesPvP`).
    pub nearby_pvp: bool,
    /// Flag `0x3c`: **the fade runs while it is clear** (GWCA's name
    /// `FadeDistantNameTags` is the reverse polarity).
    pub no_fade: bool,
    /// Flag `0x59` (GWCA `AlwaysShowAllyNames`).
    pub ally_names: bool,
    /// Flag `0x5a` (GWCA `AlwaysShowFoeNames`).
    pub foe_names: bool,
}

impl Default for NamePrefs {
    fn default() -> Self {
        Self {
            nearby_pvp: true,
            no_fade: false,
            ally_names: false,
            foe_names: false,
        }
    }
}

/// The control actions that hold a name filter flipped.
pub mod action {
    /// `0x89` (GWCA `ShowOthers`, default Alt): allies.
    pub const SHOW_OTHERS: u16 = 0x89;
    /// `0x94` (GWCA `ShowTargets`, default Control): foes.
    pub const SHOW_TARGETS: u16 = 0x94;
}

/// The game flags the masks read, as the prefs set them and the Alt and
/// Control holds flip them.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct NameFilter {
    prefs: NamePrefs,
    game_flags: u32,
}

/// The default prefs, no key held.
impl Default for NameFilter {
    fn default() -> Self {
        Self::new(NamePrefs::default())
    }
}

impl NameFilter {
    /// The flags `prefs` set (no key held).
    #[must_use]
    pub const fn new(prefs: NamePrefs) -> Self {
        let mut game_flags = 0;
        if prefs.ally_names {
            game_flags |= game_flag::ALLY_NAMES;
        }
        if prefs.foe_names {
            game_flags |= game_flag::FOE_NAMES;
        }
        Self { prefs, game_flags }
    }

    /// The prefs.
    #[must_use]
    pub const fn prefs(&self) -> &NamePrefs {
        &self.prefs
    }

    /// The game flags.
    #[must_use]
    pub const fn game_flags(&self) -> u32 {
        self.game_flags
    }

    /// Control action `action` went down (the key down: the bit becomes the
    /// inverse of its pref) or up (the key up: the pref's value). `true` when
    /// it is one of the two and the flags may have changed.
    pub const fn key(&mut self, action: u16, pressed: bool) -> bool {
        let (bit, pref) = match action {
            action::SHOW_OTHERS => (game_flag::ALLY_NAMES, self.prefs.ally_names),
            action::SHOW_TARGETS => (game_flag::FOE_NAMES, self.prefs.foe_names),
            _ => return false,
        };
        // Down: the pref's inverse; up: the pref.
        if pref == pressed {
            self.game_flags &= !bit;
        } else {
            self.game_flags |= bit;
        }
        true
    }

    /// The gamepad-only action `0x130`: flags `^= 0x100000`; when the bit WAS
    /// set, both name bits are set; when it was clear, each is cleared unless
    /// its pref is on. Assumed: the bit starts clear.
    pub const fn toggle_all(&mut self) {
        self.show_all(self.game_flags & game_flag::ALL_NAMES_TOGGLE != 0);
    }

    /// Every name shown (`on`), or the two kinds back to their prefs: the
    /// mobile interface's name button, down and up, and
    /// [`Self::toggle_all`]'s two states.
    pub const fn show_all(&mut self, on: bool) {
        if on {
            self.game_flags &= !game_flag::ALL_NAMES_TOGGLE;
            self.game_flags |= game_flag::ALLY_NAMES | game_flag::FOE_NAMES;
        } else {
            self.game_flags |= game_flag::ALL_NAMES_TOGGLE;
            if !self.prefs.ally_names {
                self.game_flags &= !game_flag::ALLY_NAMES;
            }
            if !self.prefs.foe_names {
                self.game_flags &= !game_flag::FOE_NAMES;
            }
        }
    }

    /// Every key released (the window lost the focus: no key-up comes);
    /// the `0x130` toggle's bit is kept.
    pub const fn release_all(&mut self) {
        let toggle = self.game_flags & game_flag::ALL_NAMES_TOGGLE;
        *self = Self::new(self.prefs);
        self.game_flags |= toggle;
    }
}

/// The consider colours (the same values as
/// `eden_render::select_ring::CONSIDER_*`).
pub mod consider {
    /// Dead.
    pub const GREY: u32 = 0xFFA0_A0A0;
    /// Relation 3.
    pub const ENEMY: u32 = 0xFFFF_0000;
    /// Relation 6.
    pub const NPC: u32 = 0xFFA0_FF00;
    /// Any other.
    pub const FRIENDLY: u32 = 0xFF00_FF00;
    /// The own character, in an outpost.
    pub const OWN: u32 = 0xFF40_FF40;
    /// A player in a party, in an outpost.
    pub const PARTY: u32 = 0xFF60_60FF;
    /// A player alone, in an outpost.
    pub const ALONE: u32 = 0xFF9B_BEFF;
}

/// A gadget's tag colour: `0xFFFFFF00` (yellow), and `0xC0FFFF00` when transient only — a
/// constant, not the consider colour.
pub const GADGET_TAG_COLOUR: u32 = 0xFFFF_FF00;

/// The tag's colour for a gadget ([`GADGET_TAG_COLOUR`]) or a character
/// (its consider colour). An item's is [`item_tag`]'s.
#[must_use]
pub const fn tag_colour(gadget: bool, consider: u32) -> u32 {
    if gadget { GADGET_TAG_COLOUR } else { consider }
}

/// An item's tag is coloured by its name, not by the tag. Free to the viewer, the name is the
/// coded item name `(item, 0xff, 0)` — wrapped in its rarity template
/// (`inventory::naming::colour`) — and the tag colour is `0`, which is not applied (alpha `0`);
/// reserved for another agent, `0xfe` (no template) in grey. Both colours are the same (no
/// `0xC0` transient form) and the tag keeps its backing.
pub mod item_tag {
    /// The coded item name's flags for an item free to the viewer.
    pub const NAME_FLAGS_FREE: u32 = 0xff;
    /// The flags for one reserved for another agent: no colour template.
    pub const NAME_FLAGS_RESERVED: u32 = 0xfe;
    /// The tag colour for an item free to the viewer: alpha `0`, not
    /// applied, so the name's template colours it.
    pub const COLOUR_FREE: u32 = 0;
    /// The tag colour for one reserved for another agent.
    pub const COLOUR_RESERVED: u32 = 0xFF80_8080;

    /// The name flags and the tag colour.
    #[must_use]
    pub const fn of(reserved_for_other: bool) -> (u32, u32) {
        if reserved_for_other {
            (NAME_FLAGS_RESERVED, COLOUR_RESERVED)
        } else {
            (NAME_FLAGS_FREE, COLOUR_FREE)
        }
    }
}

/// Whether an item is reserved for another: its owner (`0` none) is set, is a valid agent
/// (`owner_valid`), and is not the viewpoint agent (`viewpoint`).
#[must_use]
pub fn item_reserved_for_other(owner: u32, owner_valid: bool, viewpoint: Option<u32>) -> bool {
    owner != 0 && owner_valid && Some(owner) != viewpoint
}

/// The dead dimming of a team colour: each RGB byte `× 0xC0 >> 8`.
const TEAM_DEAD_SCALE: u32 = 0xC0;
/// See [`TEAM_DEAD_SCALE`].
const TEAM_DEAD_SHIFT: u32 = 8;

/// The team colouring, after [`consider_colour`] gave `base`. It applies on an explorable map
/// (map type 1) whose mission flags carry [`MISSION_TEAM_FLAG`], to everyone, an observer's
/// view included:
/// - a character with a team takes the team's text colour
///   (`crate::observer::team_text_colour`) , its RGB × `0xC0 / 256` when dead;
/// - one with none is grey when the mission has more than one team
///   (`team_count`) and it is an enemy.
#[must_use]
pub fn team_consider(
    base: u32,
    c: &CharType,
    team: u8,
    map: MissionMap,
    mission_flags: u32,
    team_count: usize,
) -> u32 {
    let inputs = (team, map, mission_flags, team_count);
    team_arm(base, c, inputs, crate::observer::team_text_colour)
}

/// [`team_consider`] for the compass's and the mission map's dots and the selection ring: the
/// team's colour (`crate::observer::team_colour`).
#[must_use]
pub fn team_consider_plain(
    base: u32,
    c: &CharType,
    team: u8,
    map: MissionMap,
    mission_flags: u32,
    team_count: usize,
) -> u32 {
    let inputs = (team, map, mission_flags, team_count);
    team_arm(base, c, inputs, crate::observer::team_colour)
}

/// The colour of `team` on a map that has teams, as [`team_consider_plain`]
/// gives it to a living character; `None` elsewhere and without a team.
#[must_use]
pub fn team_dot_colour(team: u8, map: MissionMap, mission_flags: u32) -> Option<u32> {
    (matches!(map, MissionMap::Explorable) && mission_flags & MISSION_TEAM_FLAG != 0)
        .then(|| crate::observer::team_colour(u32::from(team)))
        .flatten()
}

/// The team colouring over `table` (the text colour or the colour table).
fn team_arm(
    base: u32,
    c: &CharType,
    (team, map, mission_flags, team_count): (u8, MissionMap, u32, usize),
    table: fn(u32) -> Option<u32>,
) -> u32 {
    if c.player && matches!(map, MissionMap::Outpost)
        || !matches!(map, MissionMap::Explorable)
        || mission_flags & MISSION_TEAM_FLAG == 0
    {
        return base;
    }
    if let Some(colour) = table(u32::from(team)) {
        if c.status & status::DEAD == 0 {
            return colour;
        }
        let [blue, green, red, alpha] = colour.to_le_bytes();
        let dim = |byte: u8| {
            let scaled = u32::from(byte).saturating_mul(TEAM_DEAD_SCALE);
            u8::try_from(scaled.checked_shr(TEAM_DEAD_SHIFT).unwrap_or(0)).unwrap_or(byte)
        };
        return u32::from_le_bytes([dim(blue), dim(green), dim(red), alpha]);
    }
    if team_count > 1 && matches!(c.relation, Some(Relation::Enemy)) {
        consider::GREY
    } else {
        base
    }
}

/// The consider colour for a character `c` in party of `party_size`, before the team colouring
/// ([`team_consider`]).
#[must_use]
pub const fn consider_colour(c: &CharType, map: MissionMap, party_size: u32) -> u32 {
    if c.player && matches!(map, MissionMap::Outpost) {
        return if c.status & status::OWN != 0 {
            consider::OWN
        } else if party_size > 1 {
            consider::PARTY
        } else {
            consider::ALONE
        };
    }
    if c.status & status::DEAD != 0 {
        consider::GREY
    } else {
        match c.relation {
            Some(Relation::Enemy) => consider::ENEMY,
            Some(Relation::Npc) => consider::NPC,
            _ => consider::FRIENDLY,
        }
    }
}
