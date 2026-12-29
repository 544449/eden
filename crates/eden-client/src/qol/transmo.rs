//! GWToolbox's Transmo commands (`Modules/
//! TransmoModule.cpp`), which draw a character as an NPC's model, locally.
//!
//! GWToolbox emulates two server messages on the game thread
//! (`TransmoAgent`, 168–255): `StoC 174` (GWCA's `AgentModel`) and `StoC 154`
//! (`AgentScale`); for a class the instance has no record of, first `StoC 86`
//! (`NpcGeneralStats`: the model file) and `87` (`NPCModelFile`: one piece).
//! Nothing is sent. Eden takes the same path: [`TransmoOrder`]s for the
//! session's own `174` handling (`agent_model::class_override`) and its class
//! records.
//!
//! | GWToolbox | Eden |
//! |---|---|
//! | `/transmo` (no argument): the target NPC's class onto me (`GetTargetTransmoInfo` 323–337; a player target is refused) | [`Who::Me`] + [`What::TargetClass`] |
//! | `/transmo <name>` / `/transmotarget <name>` / `/transmoparty [name]` / `/transmoagent <id> <name>` (`ParseTransmoArgs` 271–291: `reset`, a scale, or the first list entry whose name contains the word) | [`Who`] × [`What`] |
//! | `/transmo model NPC_ID MODEL_FILE_ID MODEL_FILE FLAGS [SCALE]` (359–379) | [`What::Model`] |
//! | the built-in list (`ResetNpcTransmoListToDefaults` 72–120) | [`DEFAULT_LIST`] |
//!
//! Not built: the scale (`154`: Eden draws no agent scale, so a scale word is
//! parsed and dropped, and a scale alone is refused), the NPC flags word
//! (Eden's NPC kind has no flags). The named list is the Options list editor's
//! ([`parse_with`], [`named`]). `/transmo add` and the list editor's "Add
//! current target" ([`What::AddTarget`], [`target_entry`]).
//!
//! Source: commands, list and rules transcribed from GWToolbox++
//! `TransmoModule.cpp` (`origin/dev` `090f4ef59`, MIT).

#[cfg(test)]
mod tests;

/// One built-in list entry (`DefaultEntry`): a name, the NPC class id, its
/// model file, its one piece (`0`: none) and its flags word.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct ListEntry {
    /// The name `/transmo <name>` matches.
    pub name: &'static str,
    /// The class id (`StoC 174`'s word; the record's tag is `+ 0x20000000`).
    pub npc_id: u32,
    /// `86`'s model file.
    pub model_file_id: u32,
    /// `87`'s one piece, `0` for none.
    pub model_file_data: u32,
    /// `86`'s flags word (not drawn by Eden).
    pub flags: u32,
}

const fn entry(
    name: &'static str,
    npc_id: u32,
    model_file_id: u32,
    model_file_data: u32,
    flags: u32,
) -> ListEntry {
    ListEntry {
        name,
        npc_id,
        model_file_id,
        model_file_data,
        flags,
    }
}

/// `ResetNpcTransmoListToDefaults`' table (`TransmoModule.cpp` 89–110).
pub const DEFAULT_LIST: [ListEntry; 20] = [
    entry("charr", 163, 0x0004_c409, 0, 98820),
    entry("reindeer", 5, 277_573, 277_576, 32780),
    entry("gwenpre", 244, 116_377, 116_759, 98820),
    entry("gwenchan", 245, 116_377, 283_392, 98820),
    entry("eye", 0x1f4, 0x9d07, 0, 0),
    entry("zhu", 298, 170_283, 170_481, 98820),
    entry("kuunavang", 309, 157_438, 157_527, 98820),
    entry("beetle", 329, 207_331, 279_211, 98820),
    entry("polar", 313, 277_551, 277_556, 98820),
    entry("celepig", 331, 279_205, 0, 0),
    entry("mallyx", 315, 243_812, 0, 98820),
    entry("bonedragon", 231, 16768, 0, 0),
    entry("destroyer", 312, 285_891, 285_900, 98820),
    entry("destroyer2", 146, 285_886, 285_890, 32780),
    entry("koss", 250, 243_282, 245_053, 98820),
    entry("smite", 346, 129_664, 0, 98820),
    entry("dorian", 8299, 86510, 0, 98820),
    entry("kanaxai", 317, 184_176, 185_319, 98820),
    entry("skeletonic", 359, 52356, 0, 98820),
    entry("moa", 504, 16689, 0, 98820),
];

/// `ParseScale`'s range (`TransmoModule.cpp` 295–298).
pub const SCALE_RANGE: (u32, u32) = (6, 255);

/// Whose model changes.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Who {
    /// `/transmo`: the controlled character.
    Me,
    /// `/transmotarget`: the target (any living agent).
    Target,
    /// `/transmoparty`: every hero, henchman and player of the party.
    Party,
    /// `/transmoagent <id>`.
    Agent(u32),
}

/// What it becomes.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum What {
    /// The target NPC's class (`GetTargetTransmoInfo`).
    TargetClass,
    /// Its own model back (`reset`: class 0).
    Reset,
    /// A list entry's or `/transmo model`'s class, created when the
    /// instance has no record of it.
    Model(ListEntry),
    /// `/transmo add` (`AddCurrentTargetToTransmoList`
    /// 122–165): the target NPC into the list ([`target_entry`]); no model
    /// changes.
    AddTarget,
}

/// The class record `AddCurrentTargetToTransmoList`
/// reads (`world_ctx->npcs[npc_id]`): the model file, its first piece and
/// the flags.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct ClassRecord {
    /// `model_file_id`.
    pub model_file_id: u32,
    /// `model_files[0]` (0 without pieces).
    pub model_file_data: u32,
    /// `npc_flags`.
    pub flags: u32,
}

/// Why "Add current target" adds nothing (122–133's `Log::Error` lines).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum AddRefusal {
    /// "No target selected".
    NoTarget,
    /// "Target must be an NPC".
    NotNpc,
}

/// `AddCurrentTargetToTransmoList`'s new row (name,
/// NPC id, scale, model file id, model file, flags — the list's columns):
/// the target's class (`class_of(model_id)`, GWToolbox's `player_number`
/// or untagged `transmog_npc_id`), its record when the instance has one
/// (zeros otherwise), scale 100, and its name lowercased with spaces as
/// `_` (`Update` 429–448), or `npc_<id>` without one.
///
/// # Errors
///
/// [`AddRefusal`] for no target or a player.
pub fn target_entry(
    model_id: Option<u32>,
    record: Option<ClassRecord>,
    name: Option<&str>,
) -> Result<Vec<String>, AddRefusal> {
    let model_id = model_id.ok_or(AddRefusal::NoTarget)?;
    let npc_id = class_of(model_id).ok_or(AddRefusal::NotNpc)?;
    let r = record.unwrap_or_default();
    let name = match name.map(str::trim).filter(|n| !n.is_empty()) {
        Some(n) => n.to_lowercase().replace(' ', "_"),
        None => format!("npc_{npc_id}"),
    };
    Ok(vec![
        name,
        npc_id.to_string(),
        DEFAULT_SCALE.to_string(),
        r.model_file_id.to_string(),
        r.model_file_data.to_string(),
        r.flags.to_string(),
    ])
}

/// A typed transmo line.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Command {
    /// Whose model.
    pub who: Who,
    /// What model.
    pub what: What,
    /// The scale word's percent (parsed, not drawn).
    pub scale: Option<u32>,
}

/// Why a transmo line did nothing (GWToolbox's `Log::Error` lines).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Refusal {
    /// "Unknown transmo '…'", a missing or malformed argument, or a scale
    /// outside [`SCALE_RANGE`].
    Unknown,
    /// A scale alone: not built in Eden.
    Unsupported,
}

/// The word's commands (`Initialize` 409–413).
pub(super) const COMMANDS: [(&str, Who); 4] = [
    ("transmo", Who::Me),
    ("transmotarget", Who::Target),
    ("transmoparty", Who::Party),
    ("transmoagent", Who::Agent(0)),
];

/// `typed` as a transmo command: `None` when it is not one (the line goes
/// on), `Some(Err)` when it is one GWToolbox would refuse or Eden has not
/// built.
#[must_use]
pub fn parse(typed: &[u16]) -> Option<Result<Command, Refusal>> {
    parse_with(typed, &default_named())
}

/// [`parse`] over the user's list (`npc_transmo_list`,
/// the Options list editor's).
#[must_use]
pub fn parse_with(typed: &[u16], list: &[NamedNpc]) -> Option<Result<Command, Refusal>> {
    let text = String::from_utf16(typed).ok()?;
    let mut words = text.strip_prefix('/')?.split_whitespace();
    let name = words.next()?;
    let who = COMMANDS
        .iter()
        .find(|(n, _)| n.eq_ignore_ascii_case(name))
        .map(|&(_, who)| who)?;
    let args: Vec<&str> = words.collect();
    Some(command(who, &args, list))
}

/// The scale a new list entry and the built-in ones carry
/// (`TransmoEntrySetting::scale`).
pub const DEFAULT_SCALE: u32 = 100;

/// One entry of the user's list.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct NamedNpc {
    /// The name `/transmo <name>` matches.
    pub name: String,
    /// Its model (a list row's `name` empty: the name is [`Self::name`]).
    pub entry: ListEntry,
    /// `scale` (kept, not drawn).
    pub scale: i64,
}

/// The built-in list as [`NamedNpc`]s.
#[must_use]
pub fn default_named() -> Vec<NamedNpc> {
    DEFAULT_LIST
        .iter()
        .map(|e| NamedNpc {
            name: e.name.to_owned(),
            entry: *e,
            scale: i64::from(DEFAULT_SCALE),
        })
        .collect()
}

/// The transmo list's rows (name, NPC id, scale, model file id, model
/// file, flags) as entries. GWToolbox keeps them as `int`s and sends them
/// as the words they are (`TransmoAgent` casts to `uint32_t`): a negative
/// number reads as its two's complement.
#[must_use]
pub fn named(rows: &[crate::qol::lists::Row]) -> Vec<NamedNpc> {
    use crate::qol::lists::{number_at, text_at};
    #[allow(
        clippy::cast_possible_truncation,
        clippy::cast_sign_loss,
        reason = "an `int` cell sent as its `uint32_t` word"
    )]
    let word = |r: &[String], c: usize| number_at(r, c) as i32 as u32;
    rows.iter()
        .map(|r| NamedNpc {
            name: text_at(r, 0).to_owned(),
            entry: ListEntry {
                name: "",
                npc_id: word(r, 1),
                model_file_id: word(r, 3),
                model_file_data: word(r, 4),
                flags: word(r, 5),
            },
            scale: number_at(r, 2),
        })
        .collect()
}

fn command(who: Who, args: &[&str], list: &[NamedNpc]) -> Result<Command, Refusal> {
    match who {
        // `CmdTransmo`: `add`, `model …`, the arguments, or the target.
        Who::Me => match args {
            [] => Ok(target_class(Who::Me)),
            ["add", ..] => Ok(Command {
                who: Who::Me,
                what: What::AddTarget,
                scale: None,
            }),
            [first, rest @ ..] if first.starts_with("model") => model(rest),
            _ => arguments(Who::Me, args, list),
        },
        // `CmdTransmoTarget`: an argument is required.
        Who::Target => {
            if args.is_empty() {
                Err(Refusal::Unknown)
            } else {
                arguments(Who::Target, args, list)
            }
        }
        // `CmdTransmoParty`: the arguments, or the target's class.
        Who::Party => {
            if args.is_empty() {
                Ok(target_class(Who::Party))
            } else {
                arguments(Who::Party, args, list)
            }
        }
        // `CmdTransmoAgent`: an id and the arguments (`argc < 3` refused).
        Who::Agent(_) => match args {
            [id, rest @ ..] if !rest.is_empty() => {
                let id = parse_uint(id).ok_or(Refusal::Unknown)?;
                arguments(Who::Agent(id), rest, list)
            }
            _ => Err(Refusal::Unknown),
        },
    }
}

const fn target_class(who: Who) -> Command {
    Command {
        who,
        what: What::TargetClass,
        scale: None,
    }
}

/// `ParseTransmoArgs`: `reset` (a prefix match, `wcsncmp(…, 5)`), a scale,
/// or a list name; then an optional scale.
fn arguments(who: Who, args: &[&str], list: &[NamedNpc]) -> Result<Command, Refusal> {
    let [first, rest @ ..] = args else {
        return Err(Refusal::Unknown);
    };
    let what = if first.starts_with("reset") {
        What::Reset
    } else if parse_int(first).is_some() {
        // A scale alone ("scale only", `npc_id = INT_MAX - 1`): no scale is
        // drawn, so nothing would change.
        scale(first)?;
        return Err(Refusal::Unsupported);
    } else {
        What::Model(find_in(list, first).ok_or(Refusal::Unknown)?)
    };
    let scale = match rest.first() {
        Some(word) if parse_int(word).is_some() => Some(scale(word)?),
        _ => None,
    };
    Ok(Command { who, what, scale })
}

/// `/transmo model NPC_ID MODEL_FILE_ID MODEL_FILE FLAGS [SCALE]`; `SCALE`
/// is the raw percent, outside the range refused as GWToolbox's parse of
/// `ParseUInt` (here: [`SCALE_RANGE`]).
fn model(args: &[&str]) -> Result<Command, Refusal> {
    let [npc_id, file, data, flags, rest @ ..] = args else {
        return Err(Refusal::Unknown);
    };
    let int = |w: &str| parse_int(w).and_then(|v| u32::try_from(v).ok());
    let entry = ListEntry {
        name: "",
        npc_id: int(npc_id).ok_or(Refusal::Unknown)?,
        model_file_id: int(file).ok_or(Refusal::Unknown)?,
        model_file_data: int(data).ok_or(Refusal::Unknown)?,
        flags: int(flags).ok_or(Refusal::Unknown)?,
    };
    let scale = rest.first().map(|w| scale(w)).transpose()?;
    Ok(Command {
        who: Who::Me,
        what: What::Model(entry),
        scale,
    })
}

/// `ParseScale`: 6..=255.
fn scale(word: &str) -> Result<u32, Refusal> {
    parse_int(word)
        .and_then(|v| u32::try_from(v).ok())
        .filter(|v| (SCALE_RANGE.0..=SCALE_RANGE.1).contains(v))
        .ok_or(Refusal::Unknown)
}

/// `GetNPCInfoByName`: the first entry whose name contains `word`.
#[must_use]
pub fn find(word: &str) -> Option<ListEntry> {
    DEFAULT_LIST.iter().copied().find(|e| e.name.contains(word))
}

/// `GetNPCInfoByName` (252–270) over `list`.
#[must_use]
pub fn find_in(list: &[NamedNpc], word: &str) -> Option<ListEntry> {
    list.iter().find(|e| e.name.contains(word)).map(|e| e.entry)
}

/// The names of `list` the transmo commands take for their own entry, for
/// the chat's suggestions.
#[must_use]
pub fn values(list: &[NamedNpc]) -> Vec<crate::qol::command_list::Value> {
    list.iter()
        .filter(|npc| {
            let name = npc.name.as_str();
            let looks = arguments(Who::Target, &[name], list);
            let own = looks.is_ok_and(|c| c.what == What::Model(npc.entry));
            own && !name.contains(char::is_whitespace)
                && !name.is_empty()
                && name != "add"
                && !name.starts_with("model")
        })
        .map(|npc| crate::qol::command_list::Value::new(npc.name.as_str()))
        .collect()
}

/// `TextUtils::ParseInt`: decimal, or `0x` hexadecimal.
fn parse_int(word: &str) -> Option<i64> {
    match word.strip_prefix("0x").or_else(|| word.strip_prefix("0X")) {
        Some(hex) => i64::from_str_radix(hex, 16).ok(),
        None => word.parse().ok(),
    }
}

fn parse_uint(word: &str) -> Option<u32> {
    parse_int(word).and_then(|v| u32::try_from(v).ok())
}

/// The NPC record tag of class `npc_id` (`class + 0x20000000`).
#[must_use]
pub const fn class_tag(npc_id: u32) -> u32 {
    npc_id.wrapping_add(crate::agent_model::class_override::NPC_CLASS_TAG)
}

/// A target's class for [`What::TargetClass`] (`GetTargetTransmoInfo`): an
/// NPC's tagged model id less the tag; `None` for a player or anything
/// untagged.
#[must_use]
pub const fn class_of(model_id: u32) -> Option<u32> {
    const TAG_MASK: u32 = 0xF000_0000;
    let tag = crate::agent_model::class_override::NPC_CLASS_TAG;
    if model_id & TAG_MASK == tag {
        Some(model_id & !TAG_MASK)
    } else {
        None
    }
}

/// What the session does for one agent (`TransmoAgent`): create the class
/// record when it has none (`86` + `87`), then `174`.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct TransmoOrder {
    /// The agent.
    pub agent: u32,
    /// `174`'s class word: `0` reverts.
    pub class: u32,
    /// `86`'s model file and `87`'s piece (`0`: none), used only when the
    /// instance has no record of `class`.
    pub create: Option<(u32, u32)>,
}

/// One thing the session does for a [`TransmoOrder`].
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Step {
    /// `86`: NPC record `tag` draws `model_file_id`.
    CreateClass {
        /// The record's tagged model id ([`class_tag`]).
        tag: u32,
        /// Its model file.
        model_file_id: u32,
    },
    /// `87`: record `tag`'s one piece.
    Piece {
        /// The record's tagged model id.
        tag: u32,
        /// The piece's model file.
        file: u32,
    },
    /// `174`: the agent's class override.
    Override {
        /// The agent.
        agent: u32,
        /// The class word (`0` reverts).
        class: u32,
    },
}

/// `TransmoAgent`'s steps for `order`, `known` saying whether the instance
/// has a record of its class: an unknown class is created from its files
/// first, and without files nothing happens (168–255: `if
/// (!npc_model_file_id) return;`, and the final `174` waits for
/// `npcs[npc_id].model_file_id`).
#[must_use]
pub fn steps(order: &TransmoOrder, known: bool) -> Vec<Step> {
    let mut out = Vec::new();
    if order.class != 0 && !known {
        let Some((model_file_id, data)) = order.create else {
            return out;
        };
        let tag = class_tag(order.class);
        out.push(Step::CreateClass { tag, model_file_id });
        if data != 0 {
            out.push(Step::Piece { tag, file: data });
        }
    }
    out.push(Step::Override {
        agent: order.agent,
        class: order.class,
    });
    out
}

/// The orders for `command` over `agents`, the class already resolved
/// (`target_class`: the target's, for [`What::TargetClass`]).
#[must_use]
pub fn orders(command: &Command, agents: &[u32], target_class: Option<u32>) -> Vec<TransmoOrder> {
    let (class, create) = match command.what {
        What::Reset => (0, None),
        What::TargetClass => match target_class {
            Some(class) => (class, None),
            None => return Vec::new(),
        },
        What::Model(e) => (
            e.npc_id,
            (e.model_file_id != 0).then_some((e.model_file_id, e.model_file_data)),
        ),
        What::AddTarget => return Vec::new(),
    };
    agents
        .iter()
        .filter(|&&a| a != 0)
        .map(|&agent| TransmoOrder {
            agent,
            class,
            create,
        })
        .collect()
}
