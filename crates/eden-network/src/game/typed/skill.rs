//! The skill wire, typed: the account's unlocked skills (`29`), the
//! character's learned skills (`219`), the bar (`217`, `218`) and the per-slot
//! events — adrenaline (`207`–`210`), the pending order (`226`–`228`) and
//! recharge (`229`–`232`) — plus what else the bar reads: the client flag
//! word (`91`), the combo state (`92`) and the hero-slot AI commands (`100`,
//! `101`, `104`, `105`).
//!
//! # `29` and `219` are two different sets
//!
//! Both are `{u32 count; u32 bits[≤128]}`, 520 unpacked bytes, bitmaps over the
//! same skill-id space — a size or type check cannot tell them apart. **`29`
//! is the account's unlock set** and **`219`
//! is the character's learned-skill inventory**. The community labels (GWCA's
//! among them) call `219`
//! `SKILLS_UNLOCKED`, which is wrong. So they are two variants with two names here,
//! [`SkillMessage::AccountUnlocked`] and [`SkillMessage::CharacterLearned`],
//! and nothing converts one into the other.
//!
//! # What is the client's, not the wire's
//!
//! These are the messages, not the bar: the carry-over rule on `218`
//! (`flag == 0`), the recharge deadline arithmetic (seconds → local ms, the
//! `0`/`u32::MAX` sentinel dodge, the 1 ms hold), the adrenaline display latch
//! and the pending refcount (`228` ignored for the player's own agent) are
//! the consumer's.
//!
//! # Field meanings
//!
//! Descriptor lists: [`crate::game::table::RECV_TABLE`]. The bit order of
//! [`SkillBits`]: skill `i` is bit `i % 32` (LSB first) of word `i / 32`.

use crate::game::opcode::StocOpcode;

use super::wire::{Value, id, u};
use super::{AgentId, Reader, TypedError};

/// The most words a skill bitmap carries: `0x802b`'s reserve, 128 × 32 =
/// 4,096 bits (the skill table has ~3,500 rows).
pub const SKILL_BITS_WORDS: usize = 128;

/// Bits per bitmap word.
const BITS_PER_WORD: u32 = u32::BITS;

/// Slots on a bar: `218`'s two `0x82b` arrays reserve 8, and the count is
/// clamped to 8. One copy, in
/// `eden-orders`.
pub use eden_orders::HOT_KEYS;

/// A skill id: a `u16` on most rows, a `u32` in `218`'s array.
#[derive(Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash, Debug, Default)]
pub struct SkillId(pub u32);

/// A skill and which copy of it: the key every per-slot event names.
///
/// `copy` is a `0x404` slot; it tells two copies of one skill on one bar apart.
#[derive(Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash, Debug, Default)]
pub struct SkillKey {
    /// The skill.
    pub skill: SkillId,
    /// The copy.
    pub copy: u32,
}

/// A per-skill-id bitmap (`29`, `219`): skill `i` is bit `i % 32` of word
/// `i / 32`. At most [`SKILL_BITS_WORDS`] words.
#[derive(Clone, PartialEq, Eq, Default)]
pub struct SkillBits(Vec<u32>);

impl SkillBits {
    /// The words as received.
    #[must_use]
    pub fn words(&self) -> &[u32] {
        &self.0
    }

    /// Whether `skill`'s bit is set. A skill past the words received is not.
    #[must_use]
    pub fn contains(&self, skill: SkillId) -> bool {
        let word = skill
            .0
            .checked_div(BITS_PER_WORD)
            .and_then(|w| usize::try_from(w).ok());
        word.and_then(|w| self.0.get(w))
            .is_some_and(|w| w & (1 << (skill.0 % BITS_PER_WORD)) != 0)
    }

    /// Every set skill id, ascending.
    pub fn skills(&self) -> impl Iterator<Item = SkillId> + '_ {
        (0u32..)
            .zip(&self.0)
            .flat_map(|(index, &word)| {
                (0..BITS_PER_WORD)
                    .filter(move |bit| word & (1 << bit) != 0)
                    .map(move |bit| index.saturating_mul(BITS_PER_WORD).saturating_add(bit))
            })
            .map(SkillId)
    }

    /// From words; `None` past [`SKILL_BITS_WORDS`].
    #[must_use]
    pub fn from_words(words: Vec<u32>) -> Option<Self> {
        (words.len() <= SKILL_BITS_WORDS).then_some(Self(words))
    }
}

impl core::fmt::Debug for SkillBits {
    /// Counts, not the set: thousands of bits help no log line.
    fn fmt(&self, f: &mut core::fmt::Formatter<'_>) -> core::fmt::Result {
        write!(
            f,
            "SkillBits({} words, {} set)",
            self.0.len(),
            self.skills().count()
        )
    }
}

/// `218 GAME_SMSG_SKILLBAR_UPDATE`: a whole bar, `{agent, u32 skills[≤8], u32
/// copies[≤8], u8 flag}`.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
#[non_exhaustive]
pub struct HotKeyBar {
    /// The agent whose bar this is (the player or a hero).
    pub agent: AgentId,
    /// Live entries in [`Self::skills`].
    pub skill_len: u8,
    /// Skill id per slot; past [`Self::skill_len`], zero.
    pub skills: [u32; HOT_KEYS],
    /// Live entries in [`Self::copies`]. This count is not used; `copies[i]`
    /// pairs with `skills[i]` up to [`Self::skill_len`].
    pub copy_len: u8,
    /// Per slot. Assumed: the copy index;
    /// past [`Self::copy_len`], zero.
    pub copies: [u32; HOT_KEYS],
    /// `0` selects the carry-over path: slots whose `(skill, copy)` match the
    /// previous bar keep their recharge and adrenaline. Any other value resets.
    pub flag: u8,
}

impl HotKeyBar {
    /// A full bar of [`HOT_KEYS`] slots for `agent` (both counts full): the
    /// offline flow's scripted `218` (`eden-cli`'s mock HUD feed).
    #[must_use]
    pub const fn full(
        agent: AgentId,
        skills: [u32; HOT_KEYS],
        copies: [u32; HOT_KEYS],
        flag: u8,
    ) -> Self {
        // `HOT_KEYS` is 8: it fits a `u8`.
        #[allow(clippy::cast_possible_truncation, reason = "HOT_KEYS is 8")]
        let len = HOT_KEYS as u8;
        Self {
            agent,
            skill_len: len,
            skills,
            copy_len: len,
            copies,
            flag,
        }
    }

    /// The bar as slots, in hotkey order.
    pub fn slots(&self) -> impl Iterator<Item = SkillKey> + '_ {
        self.skills
            .iter()
            .zip(&self.copies)
            .take(usize::from(self.skill_len))
            .map(|(&skill, &copy)| SkillKey {
                skill: SkillId(skill),
                copy,
            })
    }

    /// Whether slots carry their state forward (`flag == 0`).
    #[must_use]
    pub const fn carries_over(&self) -> bool {
        self.flag == 0
    }
}

/// The skill messages, typed. See the module docs for which is which.
#[derive(Clone, PartialEq, Debug)]
#[non_exhaustive]
pub enum SkillMessage {
    /// `29`: the **account's** unlocked skills.
    AccountUnlocked(SkillBits),
    /// `219 GAME_SMSG_SKILLS_UNLOCKED`: the **character's** learned skills.
    CharacterLearned(SkillBits),
    /// `217 GAME_SMSG_SKILLBAR_UPDATE_SKILL`: one slot set. Also the server's echo of
    /// every accepted bar edit.
    HotKey {
        /// The bar's agent.
        agent: AgentId,
        /// The slot, `0..8`.
        hot_key: u8,
        /// What it now holds (`skill == 0`: empty).
        key: SkillKey,
    },
    /// `218 GAME_SMSG_SKILLBAR_UPDATE`: a whole bar.
    HotKeys(HotKeyBar),
    /// `207`: `amount` added to every slot's pending adrenaline (the
    /// per-slot cap applies).
    AdrenalineBoost {
        /// The bar's agent.
        agent: AgentId,
        /// The strikes added.
        amount: u32,
    },
    /// `208`: every slot's pending adrenaline to zero.
    AdrenalineClear {
        /// The bar's agent.
        agent: AgentId,
    },
    /// `209`: one slot's pending adrenaline set.
    AdrenalineSet {
        /// The bar's agent.
        agent: AgentId,
        /// The slot's skill.
        key: SkillKey,
        /// The new value.
        value: u32,
    },
    /// `210`: one slot's adrenaline spent.
    AdrenalineSpend {
        /// The bar's agent.
        agent: AgentId,
        /// The slot's skill.
        key: SkillKey,
    },
    /// `226` (`OrderCancel`): pending −1, the same effect as `227`.
    OrderCancel {
        /// The casting agent.
        agent: AgentId,
        /// The skill.
        key: SkillKey,
    },
    /// `227` (`OrderComplete`): pending −1.
    OrderComplete {
        /// The casting agent.
        agent: AgentId,
        /// The skill.
        key: SkillKey,
    },
    /// `228` (`OrderIssue`): pending +1 — **ignored for the player's own
    /// agent**, which added it optimistically.
    OrderIssue {
        /// The casting agent.
        agent: AgentId,
        /// The skill.
        key: SkillKey,
    },
    /// `229` (`Recharge`): a fresh recharge of `seconds` (clears the
    /// slot's adrenaline).
    Recharge {
        /// The bar's agent.
        agent: AgentId,
        /// The slot's skill.
        key: SkillKey,
        /// Duration, **seconds** (the state is milliseconds).
        seconds: u32,
    },
    /// `230`: recharged (`deadline = 0`).
    RechargeComplete {
        /// The bar's agent.
        agent: AgentId,
        /// The slot's skill.
        key: SkillKey,
    },
    /// `231`: disabled until further notice (`deadline = u32::MAX`).
    RechargePerm {
        /// The bar's agent.
        agent: AgentId,
        /// The slot's skill.
        key: SkillKey,
    },
    /// `232` (`RechargeSet`): re-seat a running recharge.
    RechargeSet {
        /// The bar's agent.
        agent: AgentId,
        /// The slot's skill.
        key: SkillKey,
        /// The nominal duration, seconds.
        total_seconds: u32,
        /// What is left, seconds (an `f32` in a `0x404` slot).
        remaining_seconds: f32,
    },
    /// `91` (`ClientFlags`): the character's flag word.
    /// The bar reads bit `2` as "edits allowed outside an outpost".
    ClientFlags {
        /// The whole word.
        flags: u32,
    },
    /// `92 GAME_SMSG_AGENT_DAGGER_STATUS` `(caster, target, combo state)`.
    Combo {
        /// The caster.
        caster: AgentId,
        /// The target.
        target: AgentId,
        /// The combo state, uninterpreted here.
        state: u32,
    },
    /// `100 GAME_SMSG_HERO_SKILL_STATUS`: one hero slot's AI-disabled bit.
    DisableAi {
        /// The hero.
        agent: AgentId,
        /// The slot, `0..8`.
        hot_key: u8,
        /// One wire byte: non-zero = disabled.
        disabled: u8,
    },
    /// `101 GAME_SMSG_HERO_SKILL_STATUS_BITMAP`: all eight bits at once.
    DisableAiBits {
        /// The hero.
        agent: AgentId,
        /// Bit `i` = slot `i`.
        bits: u8,
    },
    /// `104` (`Prioritize`): a hero's prioritized skill — by
    /// skill, not by slot.
    Prioritize {
        /// The hero.
        agent: AgentId,
        /// The skill.
        key: SkillKey,
    },
    /// `105` (`Unprioritize`).
    Unprioritize {
        /// The hero.
        agent: AgentId,
    },
    /// `220 SkillInventoryAdd` `(skill, copies)`: 0 copies are refused; the
    /// skill becomes learned.
    InventoryAdd {
        /// The skill (`u16` on the wire).
        skill: SkillId,
        /// Its copies.
        copies: u32,
    },
    /// `221 SkillInventoryCount` `(skill, count)`
    /// (Assumed: the copy count replaced).
    InventoryCount {
        /// The skill.
        skill: SkillId,
        /// The count.
        count: u32,
    },
    /// `222 SkillInventoryRemove` `(skill)`
    /// (Assumed: the learned bit cleared).
    InventoryRemove {
        /// The skill.
        skill: SkillId,
    },
    /// `223 SkillInventorySetSeal` `(agent, seed)`, in the Codex Arena's
    /// outpost: the number the day's skill pool is drawn from.
    InventorySetSeal {
        /// The player.
        agent: AgentId,
        /// The number.
        seed: u32,
    },
    /// `224 SkillList` `(int, count, skills)`: the first
    /// argument is whether the wire byte is 2; a trainer's / vendor's list.
    List {
        /// The wire byte (`== 2` sets the flag).
        kind: u8,
        /// The skills (`arr32(16)`).
        skills: Vec<u32>,
    },
    /// `225 SkillListFinalize` `(transaction)`.
    ListFinalize {
        /// The transaction id.
        transaction: u8,
    },
}

/// `224`'s array bound (`0x102b`).
pub const SKILL_LIST_MAX: usize = 16;

impl SkillMessage {
    /// The agent a per-agent message is about (`None` for the two bitmaps and
    /// the flag word; the caster for a combo).
    #[must_use]
    pub const fn agent(&self) -> Option<AgentId> {
        match self {
            Self::AccountUnlocked(_)
            | Self::CharacterLearned(_)
            | Self::ClientFlags { .. }
            | Self::InventoryAdd { .. }
            | Self::InventoryCount { .. }
            | Self::InventoryRemove { .. }
            | Self::List { .. }
            | Self::ListFinalize { .. } => None,
            Self::HotKeys(bar) => Some(bar.agent),
            Self::Combo { caster, .. } => Some(*caster),
            Self::DisableAi { agent, .. }
            | Self::InventorySetSeal { agent, .. }
            | Self::DisableAiBits { agent, .. }
            | Self::Prioritize { agent, .. }
            | Self::Unprioritize { agent }
            | Self::HotKey { agent, .. }
            | Self::AdrenalineBoost { agent, .. }
            | Self::AdrenalineClear { agent }
            | Self::AdrenalineSet { agent, .. }
            | Self::AdrenalineSpend { agent, .. }
            | Self::OrderCancel { agent, .. }
            | Self::OrderComplete { agent, .. }
            | Self::OrderIssue { agent, .. }
            | Self::Recharge { agent, .. }
            | Self::RechargeComplete { agent, .. }
            | Self::RechargePerm { agent, .. }
            | Self::RechargeSet { agent, .. } => Some(*agent),
        }
    }

    /// Types one skill opcode's fields; `Ok(None)` for an opcode that is not
    /// one of them.
    #[allow(clippy::too_many_lines, reason = "one arm per opcode")]
    pub(super) fn read(
        named: StocOpcode,
        r: &mut Reader<'_, '_>,
    ) -> Result<Option<Self>, TypedError> {
        use StocOpcode as S;
        Ok(Some(match named {
            S::UnlockedSkillInit => Self::AccountUnlocked(r.skill_bits()?),
            S::SkillInventory => Self::CharacterLearned(r.skill_bits()?),
            S::SkillInventoryAdd => Self::InventoryAdd {
                skill: SkillId(r.u32()?),
                copies: r.u32()?,
            },
            S::SkillInventoryCount => Self::InventoryCount {
                skill: SkillId(r.u32()?),
                count: r.u32()?,
            },
            S::SkillInventoryRemove => Self::InventoryRemove {
                skill: SkillId(r.u32()?),
            },
            S::SkillInventorySetSeal => Self::InventorySetSeal {
                agent: r.agent()?,
                seed: r.u32()?,
            },
            S::SkillList => {
                let kind = r.u8()?;
                let (n, words) = r.dwords::<SKILL_LIST_MAX>()?;
                Self::List {
                    kind,
                    skills: words.iter().take(usize::from(n)).copied().collect(),
                }
            }
            S::SkillListFinalize => Self::ListFinalize {
                transaction: r.u8()?,
            },
            S::SkillHotKey => Self::HotKey {
                agent: r.agent()?,
                hot_key: r.u8()?,
                key: r.skill_key()?,
            },
            S::SkillHotKeys => {
                let agent = r.agent()?;
                let (skill_len, skills) = r.dwords::<HOT_KEYS>()?;
                let (copy_len, copies) = r.dwords::<HOT_KEYS>()?;
                Self::HotKeys(HotKeyBar {
                    agent,
                    skill_len,
                    skills,
                    copy_len,
                    copies,
                    flag: r.u8()?,
                })
            }
            S::SkillAdrenalineBoost => Self::AdrenalineBoost {
                agent: r.agent()?,
                amount: r.u32()?,
            },
            S::SkillAdrenalineClear => Self::AdrenalineClear { agent: r.agent()? },
            S::SkillAdrenalineSet => Self::AdrenalineSet {
                agent: r.agent()?,
                key: r.skill_key()?,
                value: r.u32()?,
            },
            S::SkillAdrenalineSpend => {
                let (agent, key) = r.agent_key()?;
                Self::AdrenalineSpend { agent, key }
            }
            S::SkillOrderCancel => {
                let (agent, key) = r.agent_key()?;
                Self::OrderCancel { agent, key }
            }
            S::SkillOrderComplete => {
                let (agent, key) = r.agent_key()?;
                Self::OrderComplete { agent, key }
            }
            S::SkillOrderIssue => {
                let (agent, key) = r.agent_key()?;
                Self::OrderIssue { agent, key }
            }
            S::SkillRecharge => {
                let (agent, key) = r.agent_key()?;
                Self::Recharge {
                    agent,
                    key,
                    seconds: r.u32()?,
                }
            }
            S::SkillRechargeComplete => {
                let (agent, key) = r.agent_key()?;
                Self::RechargeComplete { agent, key }
            }
            S::SkillRechargePerm => {
                let (agent, key) = r.agent_key()?;
                Self::RechargePerm { agent, key }
            }
            S::SkillRechargeSet => {
                let (agent, key) = r.agent_key()?;
                Self::RechargeSet {
                    agent,
                    key,
                    total_seconds: r.u32()?,
                    remaining_seconds: f32::from_bits(r.u32()?),
                }
            }
            S::ClientFlags => Self::ClientFlags { flags: r.u32()? },
            S::ComboState => Self::Combo {
                caster: r.agent()?,
                target: r.agent()?,
                state: r.u32()?,
            },
            S::CommandHotKeyDisableAi => Self::DisableAi {
                agent: r.agent()?,
                hot_key: r.u8()?,
                disabled: r.u8()?,
            },
            S::CommandHotKeyDisableAiBits => Self::DisableAiBits {
                agent: r.agent()?,
                bits: r.u8()?,
            },
            S::CommandSkillPrioritize => {
                let (agent, key) = r.agent_key()?;
                Self::Prioritize { agent, key }
            }
            S::CommandSkillUnprioritize => Self::Unprioritize { agent: r.agent()? },
            _ => return Ok(None),
        }))
    }

    /// The opcode and the values in descriptor order, for
    /// [`super::GameMessage::to_wire`].
    #[allow(clippy::too_many_lines, reason = "one arm per opcode")]
    pub(super) fn values(&self) -> (StocOpcode, Vec<Value>) {
        use StocOpcode as S;
        let key = |k: &SkillKey| [u(k.skill.0), u(k.copy)];
        match self {
            Self::AccountUnlocked(bits) => (S::UnlockedSkillInit, vec![bits_value(bits)]),
            Self::CharacterLearned(bits) => (S::SkillInventory, vec![bits_value(bits)]),
            Self::InventoryAdd { skill, copies } => {
                (S::SkillInventoryAdd, vec![u(skill.0), u(*copies)])
            }
            Self::InventoryCount { skill, count } => {
                (S::SkillInventoryCount, vec![u(skill.0), u(*count)])
            }
            Self::InventoryRemove { skill } => (S::SkillInventoryRemove, vec![u(skill.0)]),
            Self::InventorySetSeal { agent, seed } => {
                (S::SkillInventorySetSeal, vec![id(*agent), u(*seed)])
            }
            Self::List { kind, skills } => {
                let skills = skills.get(..SKILL_LIST_MAX).unwrap_or(skills);
                (
                    S::SkillList,
                    vec![
                        u(*kind),
                        Value::Array(skills.iter().flat_map(|w| w.to_le_bytes()).collect()),
                    ],
                )
            }
            Self::ListFinalize { transaction } => (S::SkillListFinalize, vec![u(*transaction)]),
            Self::HotKey {
                agent,
                hot_key,
                key: k,
            } => {
                let [s, c] = key(k);
                (S::SkillHotKey, vec![id(*agent), u(*hot_key), s, c])
            }
            Self::HotKeys(bar) => (
                S::SkillHotKeys,
                vec![
                    id(bar.agent),
                    dwords_value(&bar.skills, bar.skill_len),
                    dwords_value(&bar.copies, bar.copy_len),
                    u(bar.flag),
                ],
            ),
            Self::AdrenalineBoost { agent, amount } => {
                (S::SkillAdrenalineBoost, vec![id(*agent), u(*amount)])
            }
            Self::AdrenalineClear { agent } => (S::SkillAdrenalineClear, vec![id(*agent)]),
            Self::AdrenalineSet {
                agent,
                key: k,
                value,
            } => {
                let [s, c] = key(k);
                (S::SkillAdrenalineSet, vec![id(*agent), s, c, u(*value)])
            }
            Self::AdrenalineSpend { agent, key: k } => {
                agent_key(S::SkillAdrenalineSpend, *agent, *k)
            }
            Self::OrderCancel { agent, key: k } => agent_key(S::SkillOrderCancel, *agent, *k),
            Self::OrderComplete { agent, key: k } => agent_key(S::SkillOrderComplete, *agent, *k),
            Self::OrderIssue { agent, key: k } => agent_key(S::SkillOrderIssue, *agent, *k),
            Self::Recharge {
                agent,
                key: k,
                seconds,
            } => {
                let [s, c] = key(k);
                (S::SkillRecharge, vec![id(*agent), s, c, u(*seconds)])
            }
            Self::RechargeComplete { agent, key: k } => {
                agent_key(S::SkillRechargeComplete, *agent, *k)
            }
            Self::RechargePerm { agent, key: k } => agent_key(S::SkillRechargePerm, *agent, *k),
            Self::RechargeSet {
                agent,
                key: k,
                total_seconds,
                remaining_seconds,
            } => {
                let [s, c] = key(k);
                (
                    S::SkillRechargeSet,
                    vec![
                        id(*agent),
                        s,
                        c,
                        u(*total_seconds),
                        u(remaining_seconds.to_bits()),
                    ],
                )
            }
            Self::ClientFlags { flags } => (S::ClientFlags, vec![u(*flags)]),
            Self::Combo {
                caster,
                target,
                state,
            } => (S::ComboState, vec![id(*caster), id(*target), u(*state)]),
            Self::DisableAi {
                agent,
                hot_key,
                disabled,
            } => (
                S::CommandHotKeyDisableAi,
                vec![id(*agent), u(*hot_key), u(*disabled)],
            ),
            Self::DisableAiBits { agent, bits } => {
                (S::CommandHotKeyDisableAiBits, vec![id(*agent), u(*bits)])
            }
            Self::Prioritize { agent, key: k } => agent_key(S::CommandSkillPrioritize, *agent, *k),
            Self::Unprioritize { agent } => (S::CommandSkillUnprioritize, vec![id(*agent)]),
        }
    }
}

/// `{agent, skill, copy}`, the shape seven of the events share.
fn agent_key(opcode: StocOpcode, agent: AgentId, key: SkillKey) -> (StocOpcode, Vec<Value>) {
    (opcode, vec![id(agent), u(key.skill.0), u(key.copy)])
}

fn bits_value(bits: &SkillBits) -> Value {
    Value::Array(bits.words().iter().flat_map(|w| w.to_le_bytes()).collect())
}

fn dwords_value(words: &[u32; HOT_KEYS], len: u8) -> Value {
    Value::Array(
        words
            .iter()
            .take(usize::from(len))
            .flat_map(|w| w.to_le_bytes())
            .collect(),
    )
}

#[cfg(test)]
pub(super) mod tests;

impl Reader<'_, '_> {
    /// `{u16 skill, u32 copy}` (`0x204, 0x404`).
    fn skill_key(&mut self) -> Result<SkillKey, TypedError> {
        Ok(SkillKey {
            skill: SkillId(u32::from(self.u16()?)),
            copy: self.u32()?,
        })
    }

    /// `{agent, u16 skill, u32 copy}`.
    fn agent_key(&mut self) -> Result<(AgentId, SkillKey), TypedError> {
        Ok((self.agent()?, self.skill_key()?))
    }

    /// A `u32[≤128]` array (`0x802b`) as a [`SkillBits`].
    fn skill_bits(&mut self) -> Result<SkillBits, TypedError> {
        let (len, words) = self.dwords::<SKILL_BITS_WORDS>()?;
        SkillBits::from_words(words.get(..usize::from(len)).unwrap_or(&[]).to_vec())
            .ok_or(self.shape())
    }
}
