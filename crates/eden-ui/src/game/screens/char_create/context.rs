//! The create context:
//! what the creation screen has chosen so far. It holds no text: the typed
//! name stays in the `Name` page's edit box.
//!
//! | Here | Client |
//! |---|---|
//! | [`CreateContext::new`] | the create context |
//! | [`CreateContext::enter`] | entering PvM / PvP creation |
//! | [`CreateContext::set_state`] | a state change |
//! | [`CreateContext::create_flags`] | sending Create (ctx `8→0x1`, `4→0x2`, `0x10→0x4`) |
//! | [`CreateRng`] | the client's `Rand()`: **a recorded divergence**, seeded so shots are deterministic |

use eden_client::ui_creation::{self, AppearanceChoice, AppearanceProperty};

/// Creation state (6 is "none").
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, PartialOrd, Ord)]
pub enum CreateState {
    /// 0: `CharCreate-StateChapterSelection`.
    Campaign,
    /// 1: `CharCreate-StateProfession`.
    Profession,
    /// 2: `CharCreate-StateSex`.
    Sex,
    /// 3: `CharCreate-StateAppearance`.
    Appearance,
    /// 4: `CharCreate-StateBody`.
    Body,
    /// 5: `CharCreate-StateName`.
    Name,
}

impl CreateState {
    /// Every state, in order.
    pub const ALL: [Self; 6] = [
        Self::Campaign,
        Self::Profession,
        Self::Sex,
        Self::Appearance,
        Self::Body,
        Self::Name,
    ];

    /// The state's number (creation state).
    pub const fn index(self) -> usize {
        match self {
            Self::Campaign => 0,
            Self::Profession => 1,
            Self::Sex => 2,
            Self::Appearance => 3,
            Self::Body => 4,
            Self::Name => 5,
        }
    }

    /// State `i`; `None` past 5.
    pub fn from_index(i: usize) -> Option<Self> {
        Self::ALL.get(i).copied()
    }

    /// The state before (`StatePrev`), `None` from the first.
    pub fn prev(self) -> Option<Self> {
        self.index().checked_sub(1).and_then(Self::from_index)
    }

    /// The state after (`StateNext`: the state set `(state + 1)` if `state ≤ 4`).
    pub fn next(self) -> Option<Self> {
        Self::from_index(self.index().saturating_add(1))
    }

    /// Its bit in the child table's state masks (`1 << state`).
    pub const fn bit(self) -> u8 {
        1 << self.index()
    }
}

/// The create context flag bits.
pub mod flag {
    /// A `PvP`-only character (the PvP create entry).
    pub const PVP: u32 = 0x2;
    /// "Dhuum's Covenant (Beta)" (`0x137ae`).
    pub const DHUUM: u32 = 0x4;
    /// "Reforged Mode (Beta)" (`0x137b0`).
    pub const REFORGED: u32 = 0x8;
    /// "Melandru's Accord (Beta)" (`0x13806`).
    pub const MELANDRU: u32 = 0x10;
    /// Every flag the PvP create entry clears (`~0x1e`).
    pub const MODES: u32 = PVP | DHUUM | REFORGED | MELANDRU;
}

/// Profession id 1, the Warrior: the first and fallback profession.
pub const WARRIOR: u8 = 1;

/// The profession's chapter: 0 for a profession every campaign offers, else the
/// one campaign whose race has its appearance options
/// (`eden_client::ui_creation::creation_chapter`). 0 past 10.
pub fn profession_chapter(profession: u8) -> u8 {
    ui_creation::creation_chapter(profession)
}

/// The wire's `createFlags` bits: what [`CreateContext::create_flags`]
/// returns.
pub mod wire {
    /// Reforged.
    pub const REFORGED: u8 = 0x1;
    /// Dhuum's Covenant.
    pub const DHUUM: u8 = 0x2;
    /// Melandru's Accord.
    pub const MELANDRU: u8 = 0x4;
}

/// The client's `Rand()` stands in as a seeded generator (splitmix64): a
/// recorded divergence, so every shot and test is deterministic. Only its low
/// bits are used, as the client's are.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct CreateRng {
    state: u64,
}

impl CreateRng {
    /// A generator from `seed` (the shell's `EDEN_UI_CREATE_SEED`, default 1).
    pub const fn new(seed: u64) -> Self {
        Self { state: seed }
    }

    /// The next 32-bit value.
    pub fn next_u32(&mut self) -> u32 {
        self.state = self.state.wrapping_add(0x9e37_79b9_7f4a_7c15);
        let mut z = self.state;
        z = (z ^ (z >> 30)).wrapping_mul(0xbf58_476d_1ce4_e5b9);
        z = (z ^ (z >> 27)).wrapping_mul(0x94d0_49bb_1331_11eb);
        z ^= z >> 31;
        // The high half: the low bits of a splitmix output are as good.
        u32::try_from(z >> 32).unwrap_or(0)
    }

    /// `Rand() % n`; 0 for `n == 0` (the client's callers check the count
    /// first).
    pub fn below(&mut self, n: u32) -> u32 {
        self.next_u32().checked_rem(n).unwrap_or(0)
    }
}

/// The pre-rolled looks: 3 races × 2 sexes × 11 professions.
const ROLLS: usize = 3 * 2 * 11;

/// A random look in UI indices: face and hair style from every option, the
/// colours from the flagged candidates, height `(Rand() & 0xf) − 8`. `None`
/// (the client's
/// word 0) when any count or candidate list is empty.
fn randomize(race: u8, sex: u8, profession: u8, rng: &mut CreateRng) -> Option<AppearanceChoice> {
    let count = |p| ui_creation::option_count(race, sex, profession, p);
    let pick = |p: AppearanceProperty, rng: &mut CreateRng| {
        let n = count(p);
        let list: Vec<u8> = ui_creation::random_candidates(race, profession, p)
            .iter()
            .copied()
            .filter(|&i| i < n)
            .collect();
        let at = usize::try_from(rng.below(u32::try_from(list.len()).unwrap_or(0))).ok()?;
        list.get(at).copied()
    };
    let (faces, hairs) = (
        count(AppearanceProperty::Face),
        count(AppearanceProperty::HairStyle),
    );
    let face = u8::try_from(rng.below(u32::from(faces))).ok();
    let hair_style = u8::try_from(rng.below(u32::from(hairs))).ok();
    let hair_colour = pick(AppearanceProperty::HairColour, rng);
    let skin_colour = pick(AppearanceProperty::SkinColour, rng);
    let nibble = i8::try_from(rng.next_u32() & 0xf).unwrap_or(0);
    let height = nibble.saturating_add(ui_creation::HEIGHT_MIN);
    if faces == 0 || hairs == 0 {
        return None;
    }
    Some(AppearanceChoice {
        face: face?,
        hair_style: hair_style?,
        hair_colour: hair_colour?,
        skin_colour: skin_colour?,
        height,
    })
}

/// The pre-roll slot of `(race, sex, profession)`.
fn roll_index(race: u8, sex: u8, profession: u8) -> usize {
    usize::from(race)
        .saturating_mul(2)
        .saturating_add(usize::from(sex))
        .saturating_mul(11)
        .saturating_add(usize::from(profession))
}

/// What the preview stands: the appearance word, the chapter whose starter
/// clothing it wears, and the slot-0 dye.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub struct PreviewLook {
    /// The appearance read.
    pub appearance: u32,
    /// The chapter (at least 1).
    pub chapter: u8,
    /// The starter dye (dye colour index).
    pub dye: u8,
}

/// The create context: state, flags, chapter, profession, sex, the pre-rolled
/// appearances and the starter dye.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct CreateContext {
    /// `None` until [`Self::enter`] ("none", 6).
    state: Option<CreateState>,
    /// The [`flag`] bits.
    flags: u32,
    /// 0 until the Campaign page sets it (1..3).
    chapter: u8,
    /// The primary profession, 1 (Warrior) at first.
    profession: u8,
    /// `Rand() & 1`; 0 male, 1 female.
    sex: u8,
    /// Whether Create is enabled: the Name page's validity.
    create_enabled: bool,
    /// The pre-rolled looks by [`roll_index`]; `None` = word 0.
    rolls: Vec<Option<AppearanceChoice>>,
    /// The starter dye every item-colour slot starts on, then the last one
    /// picked: the preview's (the client's one-dye starter look).
    dye: u8,
    /// Each armour slot's dye ([`ArmourSlot`] order): `CtoS 0x84`.
    slot_dyes: [u8; ArmourSlot::ALL.len()],
    /// The head's "Show" box (`0x199`): a preview-only flag, no wire bit.
    show_head: bool,
    rng: CreateRng,
}

/// The armour slots of the colour groups (labels `0x181`..).
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum ArmourSlot {
    /// `Head`, "Head" `0x181`.
    Head,
    /// `Torso`, "Chest" `0x182`.
    Torso,
    /// `Legs`, "Legs" `0x183`.
    Legs,
    /// `Hands`, "Hands" `0x184`.
    Hands,
    /// `Feet`, "Feet" `0x185`.
    Feet,
}

impl ArmourSlot {
    /// Every slot.
    pub const ALL: [Self; 5] = [Self::Head, Self::Torso, Self::Legs, Self::Hands, Self::Feet];

    /// Its label.
    pub const fn label(self) -> u32 {
        match self {
            Self::Head => 0x181,
            Self::Torso => 0x182,
            Self::Legs => 0x183,
            Self::Hands => 0x184,
            Self::Feet => 0x185,
        }
    }

    /// Its index in [`Self::ALL`].
    pub const fn index(self) -> usize {
        match self {
            Self::Head => 0,
            Self::Torso => 1,
            Self::Legs => 2,
            Self::Hands => 3,
            Self::Feet => 4,
        }
    }
}

/// Professions whose head is `HeadNoColor` (Elementalist 6, Paragon 9).
pub const fn head_has_no_colour(profession: u8) -> bool {
    matches!(profession, 6 | 9)
}

impl CreateContext {
    /// State none, flags 0, chapter 0, Warrior, a random sex, then every (race,
    /// sex, profession) look pre-rolled and one random starter dye.
    pub fn new(seed: u64) -> Self {
        let mut rng = CreateRng::new(seed);
        let sex = u8::from(rng.next_u32() & 1 == 1);
        let mut rolls = Vec::with_capacity(ROLLS);
        for race in 0..ui_creation::RACES {
            for s in 0..2 {
                for profession in 0..11 {
                    rolls.push(randomize(race, s, profession, &mut rng));
                }
            }
        }
        let n = u32::try_from(ui_creation::STARTER_DYES.len()).unwrap_or(1);
        let dye = usize::try_from(rng.below(n))
            .ok()
            .and_then(|i| ui_creation::STARTER_DYES.get(i).copied())
            .unwrap_or(ui_creation::STARTER_DYES[0]);
        Self {
            state: None,
            flags: 0,
            chapter: 0,
            profession: 1,
            sex,
            create_enabled: false,
            rolls,
            dye,
            slot_dyes: [dye; ArmourSlot::ALL.len()],
            show_head: true,
            rng,
        }
    }

    /// `slot`'s dye.
    pub fn slot_dye(&self, slot: ArmourSlot) -> u8 {
        self.slot_dyes
            .get(slot.index())
            .copied()
            .unwrap_or(self.dye)
    }

    /// Dyes `slot` (a starter dye only); it becomes the preview's dye.
    /// Returns whether anything changed.
    pub fn set_slot_dye(&mut self, slot: ArmourSlot, dye: u8) -> bool {
        if !ui_creation::STARTER_DYES.contains(&dye) {
            return false;
        }
        let Some(d) = self.slot_dyes.get_mut(slot.index()) else {
            return false;
        };
        let changed = *d != dye || self.dye != dye;
        *d = dye;
        self.dye = dye;
        changed
    }

    /// The head's "Show" box.
    pub fn show_head(&self) -> bool {
        self.show_head
    }

    /// Ticks or clears the head's "Show" box.
    pub fn set_show_head(&mut self, show: bool) {
        self.show_head = show;
    }

    /// The appearance race: the chapter's campaign index (`chapter − 1`,
    /// 0 before the Campaign page sets it).
    pub fn race(&self) -> u8 {
        self.chapter
            .saturating_sub(1)
            .min(ui_creation::RACES.saturating_sub(1))
    }

    fn roll_slot(&self) -> usize {
        roll_index(self.race(), self.sex, self.profession)
    }

    /// The current look in UI indices (`None`: nothing to show, word 0).
    pub fn choice(&self) -> Option<AppearanceChoice> {
        self.rolls.get(self.roll_slot()).copied().flatten()
    }

    /// The look's `property` as the picker's index.
    pub fn appearance_value(&self, property: AppearanceProperty) -> Option<u8> {
        self.choice().map(|c| c.get(property))
    }

    /// The property value count for the current race, sex and profession.
    pub fn option_count(&self, property: AppearanceProperty) -> u8 {
        ui_creation::option_count(self.race(), self.sex, self.profession, property)
    }

    /// Sets `property` to `index`, below the count. Returns whether the look
    /// changed.
    pub fn set_appearance_value(&mut self, property: AppearanceProperty, index: u8) -> bool {
        if index >= self.option_count(property) {
            return false;
        }
        let slot = self.roll_slot();
        match self.rolls.get_mut(slot) {
            Some(Some(c)) if c.get(property) != index => {
                c.set(property, index);
                true
            }
            _ => false,
        }
    }

    /// The height, −8..=7.
    pub fn height(&self) -> Option<i8> {
        self.choice().map(|c| c.height)
    }

    /// Sets the height, clamped to −8..=7. Returns whether it changed.
    pub fn set_height(&mut self, height: i8) -> bool {
        let h = height.clamp(ui_creation::HEIGHT_MIN, ui_creation::HEIGHT_MAX);
        let slot = self.roll_slot();
        match self.rolls.get_mut(slot) {
            Some(Some(c)) if c.height != h => {
                c.height = h;
                true
            }
            _ => false,
        }
    }

    /// The appearance read: the packed word (0 with no look).
    pub fn appearance_word(&self) -> u32 {
        self.choice()
            .and_then(|c| ui_creation::appearance_word(self.race(), self.sex, self.profession, &c))
            .unwrap_or(0)
    }

    /// The starter dye (dye colour index).
    pub fn dye(&self) -> u8 {
        self.dye
    }

    /// A doll's look: sex `sex`'s pre-roll for the current race and
    /// profession, with `vary` (a property's index) and `height` replacing
    /// its own (a face: one property varied, height −1; a Sex card: each sex's
    /// look as rolled).
    pub fn doll_look(
        &self,
        sex: u8,
        vary: Option<(AppearanceProperty, u8)>,
        height: Option<i8>,
    ) -> Option<PreviewLook> {
        let race = self.race();
        let mut c = self
            .rolls
            .get(roll_index(race, sex, self.profession))
            .copied()
            .flatten()?;
        if let Some((property, index)) = vary {
            c.set(property, index);
        }
        if let Some(h) = height {
            c.height = h;
        }
        let appearance = ui_creation::appearance_word(race, sex, self.profession, &c)?;
        Some(PreviewLook {
            appearance,
            chapter: self.chapter.max(1),
            dye: self.dye,
        })
    }

    /// What the preview stands: `None` before a look exists.
    pub fn preview(&self) -> Option<PreviewLook> {
        let appearance = self.appearance_word();
        (appearance != 0).then(|| PreviewLook {
            appearance,
            chapter: self.chapter.max(1),
            dye: self.dye,
        })
    }

    /// The PvM create entry (clears flag 2) or the PvP create entry (clears the mode
    /// flags, sets 2), then the state set `(0)`.
    pub fn enter(&mut self, pvp: bool) {
        self.flags = if pvp {
            (self.flags & !flag::MODES) | flag::PVP
        } else {
            self.flags & !flag::PVP
        };
        self.state = Some(CreateState::Campaign);
    }

    /// The state, `None` before entry.
    pub fn state(&self) -> Option<CreateState> {
        self.state
    }

    /// Sets the state. Returns whether it changed.
    pub fn set_state(&mut self, s: CreateState) -> bool {
        let changed = self.state != Some(s);
        self.state = Some(s);
        changed
    }

    /// Whether it is a PvP character.
    pub fn is_pvp(&self) -> bool {
        self.flags & flag::PVP != 0
    }

    /// Whether any of `bits` is set.
    pub fn flags_test(&self, bits: u32) -> bool {
        self.flags & bits != 0
    }

    /// Sets (`on`) or clears `bits`.
    pub fn set_flags(&mut self, bits: u32, on: bool) {
        if on {
            self.flags |= bits;
        } else {
            self.flags &= !bits;
        }
    }

    /// The create attempt's `createFlags`: ctx `8 → 0x1`, `4 → 0x2`,
    /// `0x10 → 0x4`.
    pub fn create_flags(&self) -> u8 {
        let mut out = 0;
        for (ctx, bit) in [
            (flag::REFORGED, wire::REFORGED),
            (flag::DHUUM, wire::DHUUM),
            (flag::MELANDRU, wire::MELANDRU),
        ] {
            if self.flags_test(ctx) {
                out |= bit;
            }
        }
        out
    }

    /// The chapter: 0 until set, then 1..3.
    pub fn chapter(&self) -> u8 {
        self.chapter
    }

    /// Sets the chapter, then the profession re-checked: one no longer
    /// available falls back to the Warrior. Returns whether the profession
    /// changed. The appearance race (`chapter − 1`) is not set here.
    pub fn set_chapter(&mut self, chapter: u8) -> bool {
        self.chapter = chapter;
        if self.is_profession_available(self.profession) {
            return false;
        }
        self.profession = WARRIOR;
        true
    }

    /// The primary profession.
    pub fn profession(&self) -> u8 {
        self.profession
    }

    /// A profession 1..10 whose chapter is 0 or the chosen chapter is
    /// available. Nothing is unlock-gated.
    pub fn is_profession_available(&self, profession: u8) -> bool {
        let needs = profession_chapter(profession);
        (1..=10).contains(&profession) && (needs == 0 || needs == self.chapter)
    }

    /// Changes the profession offline: the profession, if available (the wire's
    /// 50 ms debounce is not modelled). Returns whether it changed.
    pub fn set_profession(&mut self, profession: u8) -> bool {
        if profession == self.profession || !self.is_profession_available(profession) {
            return false;
        }
        self.profession = profession;
        true
    }

    /// The appearance's sex.
    pub fn sex(&self) -> u8 {
        self.sex
    }

    /// Sets the sex: 0 male, 1 female; anything else is ignored. Returns
    /// whether it changed.
    pub fn set_sex(&mut self, sex: u8) -> bool {
        if sex > 1 || sex == self.sex {
            return false;
        }
        self.sex = sex;
        true
    }

    /// Sets whether Create is enabled.
    pub fn set_create_enabled(&mut self, valid: bool) {
        self.create_enabled = valid;
    }

    /// The enabled creation.
    pub fn create_enabled(&self) -> bool {
        self.create_enabled
    }

    /// The generator, for the pre-rolls that follow the sex.
    pub fn rng(&mut self) -> &mut CreateRng {
        &mut self.rng
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn states_step_in_order_and_stop_at_the_ends() {
        assert_eq!(CreateState::Campaign.prev(), None);
        assert_eq!(CreateState::Name.next(), None);
        for (i, s) in CreateState::ALL.into_iter().enumerate() {
            assert_eq!(s.index(), i);
            assert_eq!(CreateState::from_index(i), Some(s));
            assert_eq!(s.bit(), 1 << i);
        }
        assert_eq!(CreateState::from_index(6), None);
        assert_eq!(CreateState::Sex.next(), Some(CreateState::Appearance));
        assert_eq!(CreateState::Sex.prev(), Some(CreateState::Profession));
    }

    #[test]
    fn entering_sets_state_zero_and_the_pvp_flag_clears_the_modes() {
        let mut c = CreateContext::new(1);
        assert_eq!(c.state(), None, "none until entered");
        c.set_flags(flag::DHUUM | flag::MELANDRU, true);
        c.enter(false);
        assert_eq!(c.state(), Some(CreateState::Campaign));
        assert!(
            !c.is_pvp() && c.flags_test(flag::DHUUM),
            "PvE keeps the boxes"
        );
        c.enter(true);
        assert!(c.is_pvp());
        assert_eq!(c.create_flags(), 0, "PvP clears every box");
        c.enter(false);
        assert!(!c.is_pvp());
        assert!(c.set_state(CreateState::Body));
        assert!(!c.set_state(CreateState::Body), "no change, no broadcast");
    }

    /// Each box alone gives exactly its own wire bit. Fails with the mapping
    /// Reforged 0x2, Dhuum 0x4, Melandru 0x1.
    #[test]
    fn each_beta_box_alone_gives_exactly_its_wire_bit() {
        for (ctx, bit) in [
            (flag::REFORGED, 0x1),
            (flag::DHUUM, 0x2),
            (flag::MELANDRU, 0x4),
        ] {
            let mut c = CreateContext::new(1);
            c.enter(false);
            c.set_flags(ctx, true);
            assert_eq!(c.create_flags(), bit, "ctx {ctx:#x}");
        }
        let mut all = CreateContext::new(1);
        all.set_flags(flag::REFORGED | flag::DHUUM | flag::MELANDRU, true);
        assert_eq!(all.create_flags(), 0x7);
    }

    #[test]
    fn the_seed_decides_the_sex_and_nothing_else_is_random_yet() {
        let a = CreateContext::new(1);
        assert_eq!(a, CreateContext::new(1), "deterministic");
        let sexes: std::collections::BTreeSet<u8> =
            (0..32).map(|s| CreateContext::new(s).sex()).collect();
        assert_eq!(sexes.len(), 2, "both sexes over the seeds");
        assert_eq!((a.profession(), a.chapter()), (1, 0), "Warrior, no chapter");
        assert!(!a.create_enabled());
        assert_eq!(CreateRng::new(3).below(0), 0);
    }

    /// The random look's invariants over every pre-roll.
    #[test]
    fn pre_rolls_stay_in_range_and_colours_come_from_the_candidates() {
        let mut c = CreateContext::new(7);
        for chapter in 1..=3 {
            c.set_chapter(chapter);
            for p in 1..=10 {
                if !c.is_profession_available(p) {
                    continue;
                }
                c.set_profession(p);
                for sex in 0..2 {
                    c.set_sex(sex);
                    let choice = c.choice().expect("a look");
                    assert!((-8..=7).contains(&choice.height));
                    for prop in [AppearanceProperty::Face, AppearanceProperty::HairStyle] {
                        assert!(choice.get(prop) < c.option_count(prop));
                    }
                    for prop in [
                        AppearanceProperty::HairColour,
                        AppearanceProperty::SkinColour,
                    ] {
                        let cands = ui_creation::random_candidates(c.race(), p, prop);
                        assert!(cands.contains(&choice.get(prop)));
                    }
                    let word = c.appearance_word();
                    assert_ne!(word, 0);
                    assert_eq!((word >> 20) & 0xf, u32::from(p), "profession field");
                    assert_eq!(word >> 30, u32::from(chapter - 1), "race field");
                    assert_eq!(word & 1, u32::from(sex), "sex field");
                }
            }
        }
        assert!(
            c.set_appearance_value(AppearanceProperty::Face, 0)
                || c.appearance_value(AppearanceProperty::Face) == Some(0)
        );
        assert!(
            !c.set_appearance_value(AppearanceProperty::Face, 31),
            "past the count"
        );
        assert!(ui_creation::STARTER_DYES.contains(&c.dye()));
    }
}
