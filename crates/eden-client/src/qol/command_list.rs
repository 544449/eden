//! Every chat command Eden knows, as data: its names, its arguments and one
//! line about it ([`table`]). [`suggest`] looks a typed line up in it for
//! the chat box's suggestions.
//!
//! **OURS**: neither the client nor GWToolbox lists its commands. This is no
//! parser: `chat_commands`, `dialog`, `transmo`, `hide_names`, `timers`,
//! `armory` and `chat::compose` still decide what a line does, and the tests
//! hold the list to them. The commands the server answers
//! ([`Side::Server`], [`Side::Emote`]) are named nowhere in the client's
//! files: their names and arguments follow the official wiki's lists, the words
//! about them are Eden's. Nothing here sends or logs; the typed line is the
//! player's.

mod table;
#[cfg(test)]
mod tests;
mod values;

pub use table::COMMANDS;
pub use values::Value;

use crate::eden_text::EdenText;
use crate::options::EdenPref;

/// Who answers a command.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Side {
    /// Eden (GWToolbox's commands and Eden's own).
    Eden,
    /// The client's own local commands.
    Client,
    /// The server.
    Server,
    /// The server, with an emote.
    Emote,
}

/// Whether an argument must be typed.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Need {
    /// It must: `<name>`.
    Required,
    /// It may: `[name]`.
    Optional,
    /// One or more: `<name>...`.
    Rest,
}

/// A list Eden holds at run time that an argument is taken from.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Source {
    /// Outposts, travel aliases and favourites.
    Outpost,
    /// The windows `/show` knows.
    Window,
    /// The character's heroes not in the party.
    Hero,
    /// The player's heroes in the party, by number.
    PartyHero,
    /// Henchmen.
    Henchman,
    /// The party's members.
    PartyMember,
    /// The account's own characters.
    Character,
    /// Saved builds.
    Build,
    /// Titles.
    Title,
    /// Weather conditions.
    Condition,
    /// The preferences `/pref` sets.
    Preference,
    /// Eden's settings keys.
    Setting,
    /// The Armory's pieces.
    Piece,
    /// The transmo list's names.
    Transmo,
    /// The saved settings profiles (`/tb load`).
    Profile,
}

/// What an argument takes.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Kind {
    /// One of these words.
    Words(&'static [&'static str]),
    /// One of these words, or something else.
    WordsOr(&'static [&'static str], &'static Kind),
    /// A whole number in this range; [`u32::MAX`]: no upper bound to show.
    Number(u32, u32),
    /// Free text up to the line's end.
    Text,
    /// A value of one of Eden's lists.
    Source(Source),
    /// A word that decides the arguments after it or, for any other word,
    /// the second list's arguments, the first of which is that word.
    Sub(&'static [(&'static str, &'static [Arg])], &'static [Arg]),
}

/// One argument.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Arg {
    /// Its name in the hint.
    pub name: EdenText,
    /// Whether it must be typed.
    pub need: Need,
    /// What it takes.
    pub kind: Kind,
}

/// One command.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Command {
    /// Its names without the `/`; the first is the one shown.
    pub names: &'static [&'static str],
    /// Its arguments.
    pub args: &'static [Arg],
    /// What it does, in one line.
    pub about: EdenText,
    /// Who answers it.
    pub side: Side,
    /// The module whose switch must be on (`ChatCommand::module`).
    pub module: Option<EdenPref>,
}

/// What the suggestions need from the running client.
#[derive(Clone, Default, PartialEq, Eq)]
pub struct Context {
    /// The player's own aliases: the word after `/`, and what it stands for.
    pub aliases: Vec<(String, String)>,
    /// The modules that are off: their commands are not suggested.
    pub off: Vec<EdenPref>,
    /// The values of the list the typed line is at ([`source_at`]).
    pub values: Option<(Source, Vec<Value>)>,
    /// More values are on their way: ask again next frame.
    pub pending: bool,
}

/// The aliases and the values are the player's: counts only.
impl std::fmt::Debug for Context {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("Context")
            .field("aliases", &self.aliases.len())
            .field("off", &self.off)
            .field("values", &self.values.as_ref().map(|(s, v)| (s, v.len())))
            .field("pending", &self.pending)
            .finish()
    }
}

/// What stands beside a suggestion.
#[derive(Clone, PartialEq, Eq)]
pub enum About {
    /// Nothing.
    None,
    /// Eden's line about a command.
    Text(EdenText),
    /// What the player's alias stands for, or the name of a number.
    Literal(String),
}

/// An alias or a name is the player's: its kind only.
impl std::fmt::Debug for About {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            Self::None => f.write_str("None"),
            Self::Text(text) => f.debug_tuple("Text").field(text).finish(),
            Self::Literal(_) => f.write_str("Literal"),
        }
    }
}

/// One suggestion.
#[derive(Clone, PartialEq, Eq)]
pub struct Suggestion {
    /// The command with its `/`, or an argument's value.
    pub label: String,
    /// The other name the typed letters found it by.
    pub by: Option<&'static str>,
    /// What stands beside it.
    pub about: About,
    /// The whole line with it filled in.
    pub fill: String,
}

/// Its texts may be the player's: what stands beside it only.
impl std::fmt::Debug for Suggestion {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("Suggestion")
            .field("about", &self.about)
            .finish_non_exhaustive()
    }
}

/// One piece of a hint after the command's name.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Part {
    /// A word typed that decided the rest.
    Word(&'static str),
    /// An argument: its name, need and, for a bounded number, its range.
    Arg(EdenText, Need, Option<(u32, u32)>),
}

/// The line that shows a command's arguments.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Hint {
    /// The command's first name.
    pub command: &'static str,
    /// Its pieces, in order.
    pub parts: Vec<Part>,
    /// The piece being typed; `None` past the last one.
    pub current: Option<usize>,
}

/// What to show for a typed line.
#[derive(Clone, PartialEq, Eq)]
pub struct Suggestions {
    /// The arguments, once the command's name is typed.
    pub hint: Option<Hint>,
    /// The letters that found the rows, lowercase.
    pub typed: String,
    /// The suggestions, best first.
    pub rows: Vec<Suggestion>,
}

/// The rows hold the typed line: counts only.
impl std::fmt::Debug for Suggestions {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("Suggestions")
            .field("hint", &self.hint)
            .field("rows", &self.rows.len())
            .finish_non_exhaustive()
    }
}

/// How well `typed` finds `name`, both lowercase: 0 the same, 1 its start,
/// 2 inside it, 3 its letters in order; `None` when one is missing.
#[must_use]
pub fn rank(typed: &str, name: &str) -> Option<u8> {
    if typed == name {
        return Some(0);
    }
    if name.starts_with(typed) {
        return Some(1);
    }
    if name.contains(typed) {
        return Some(2);
    }
    let mut letters = name.chars();
    typed.chars().all(|c| letters.any(|n| n == c)).then_some(3)
}

/// Which characters of `text` the lowercase `typed` found, by [`rank`]'s
/// rules: where it stands together, else its letters in order, as close
/// together as they end first. Empty when it does not find it.
#[must_use]
pub fn matched(typed: &str, text: &str) -> Vec<usize> {
    let low = |c: char| c.to_lowercase().next().unwrap_or(c);
    let text: Vec<char> = text.chars().map(low).collect();
    let typed: Vec<char> = typed.chars().collect();
    if typed.is_empty() {
        return Vec::new();
    }
    if let Some(at) = text.windows(typed.len()).position(|w| w == typed) {
        return (at..at.saturating_add(typed.len())).collect();
    }
    let mut letters = text.iter();
    if !typed.iter().all(|c| letters.any(|t| t == c)) {
        return Vec::new();
    }
    // Back from the last letter found, each as late as it can stand.
    let mut end = text.len().saturating_sub(letters.len());
    let mut found = Vec::with_capacity(typed.len());
    for c in typed.iter().rev() {
        let before = text.get(..end).unwrap_or_default();
        end = before.iter().rposition(|t| t == c).unwrap_or(0);
        found.push(end);
    }
    found.reverse();
    found
}

/// What to show for the typed `line`: the commands that match while the
/// first word is typed, then the command's arguments. `None` for a line that
/// is no command, for an unknown one and when nothing matches.
#[must_use]
pub fn suggest(line: &str, context: &Context) -> Option<Suggestions> {
    let rest = line.strip_prefix('/')?;
    match rest.split_once(' ') {
        None => commands(&rest.to_lowercase(), context),
        Some((name, args)) => arguments(line, &name.to_lowercase(), args, context),
    }
}

/// A found command's place in the list: by [`rank`], the shorter name, the
/// alphabet. With nothing typed the alphabet alone, the emotes last.
fn order<'a>(typed: &str, rank: u8, emote: bool, name: &'a str) -> (u8, bool, usize, &'a str) {
    if typed.is_empty() {
        (0, emote, 0, name)
    } else {
        (rank, false, name.len(), name)
    }
}

/// The commands `typed` finds, best first ([`order`]). An alias hides the
/// command of its name, as it fires first.
fn commands(typed: &str, context: &Context) -> Option<Suggestions> {
    let mut found = Vec::new();
    for c in COMMANDS {
        let Some(&shown) = c.names.first() else {
            continue;
        };
        let off = c.module.is_some_and(|m| context.off.contains(&m));
        if off || context.aliases.iter().any(|(a, _)| a == shown) {
            continue;
        }
        let best = c
            .names
            .iter()
            .filter_map(|&n| Some((rank(typed, n)?, n != shown, n)))
            .min_by_key(|&(r, other, n)| (r, other, n.len()));
        let Some((r, other, name)) = best else {
            continue;
        };
        let space = if c.args.is_empty() { "" } else { " " };
        found.push((
            order(typed, r, c.side == Side::Emote, name),
            Suggestion {
                label: format!("/{shown}"),
                by: other.then_some(name),
                about: About::Text(c.about),
                fill: format!("/{shown}{space}"),
            },
        ));
    }
    for (alias, stands_for) in &context.aliases {
        // An alias with capitals never fires (`matching_aliases`).
        let Some(r) = rank(typed, alias).filter(|_| *alias == alias.to_lowercase()) else {
            continue;
        };
        found.push((
            order(typed, r, false, alias),
            Suggestion {
                label: format!("/{alias}"),
                by: None,
                about: About::Literal(stands_for.lines().next().unwrap_or_default().to_owned()),
                fill: format!("/{alias}"),
            },
        ));
    }
    found.sort_by(|a, b| a.0.cmp(&b.0));
    let rows: Vec<Suggestion> = found.into_iter().map(|(_, s)| s).collect();
    (!rows.is_empty()).then(|| Suggestions {
        hint: None,
        typed: typed.to_owned(),
        rows,
    })
}

/// Whether `row` of `found` is a line to send as it is: a value with no
/// argument after it that must be typed, or a command that takes none. Any
/// other command shows its arguments first.
#[must_use]
pub fn sendable(found: &Suggestions, row: &Suggestion, context: &Context) -> bool {
    let current = |hint: &Hint| hint.current.and_then(|i| hint.parts.get(i).copied());
    if !row.fill.ends_with(' ') {
        return true;
    }
    let Some(hint) = &found.hint else {
        return false;
    };
    let next = suggest(&row.fill, context).and_then(|s| current(&s.hint?));
    match next {
        Some(Part::Arg(_, Need::Required, _)) => false,
        // One or more: the row may be the one that must be there.
        Some(Part::Arg(_, Need::Rest, _)) => next == current(hint),
        _ => true,
    }
}

/// The command `name` (lowercase) is one of.
#[must_use]
pub fn find(name: &str) -> Option<&'static Command> {
    COMMANDS.iter().find(|c| c.names.contains(&name))
}

/// The most values shown at once (**OURS**): every row is measured when the
/// list fills, and a letter more finds the rest.
const VALUES_MAX: usize = 300;

/// The list the argument being typed in `line` takes its values from, for
/// the host to hand over in [`Context::values`].
#[must_use]
pub fn source_at(line: &str) -> Option<Source> {
    let (name, args) = line.strip_prefix('/')?.split_once(' ')?;
    let command = find(&name.to_lowercase())?;
    let (done, _) = split(args);
    let (_, source) = place(command.args, args, &done, &[]).offers();
    source.map(|(source, _)| source)
}

/// The arguments of command `name`: the hint, and the fixed words and the
/// values of the one being typed. `None` for a command without any.
fn arguments(line: &str, name: &str, args: &str, context: &Context) -> Option<Suggestions> {
    let command = find(name).filter(|c| !c.args.is_empty())?;
    let (done, partial) = split(args);
    let given = context.values.as_ref().map_or(&[][..], |(_, v)| v);
    let place = place(command.args, args, &done, given);
    let typed = place.from.and_then(|i| args.get(i..)).unwrap_or(partial);
    let before = line.strip_suffix(typed).unwrap_or(line);
    let typed = typed.trim_start_matches('"').to_lowercase();
    let (words, source) = place.offers();
    // A rank, and whether the note was found instead of the word.
    let mut found: Vec<((u8, bool), Suggestion)> = Vec::new();
    let end = |more: bool| if more { " " } else { "" };
    for (word, more) in words {
        if let Some(r) = rank(&typed, &word.to_lowercase())
            && !found.iter().any(|(_, s)| s.label == word)
        {
            let row = Suggestion {
                label: word.to_owned(),
                by: None,
                about: About::None,
                fill: format!("{before}{word}{}", end(more)),
            };
            found.push(((r, false), row));
        }
    }
    if let Some((source, more)) = source {
        let own = values::own(source);
        let values = match (&own, &context.values) {
            (Some(own), _) => own.as_slice(),
            (None, Some((of, given))) if *of == source => given.as_slice(),
            _ => &[],
        };
        for value in values {
            if let Some(r) = value.rank(&typed) {
                let fill = format!("{before}{}{}", value.typed(source), end(more));
                found.push((r, value.row(fill)));
            }
        }
    }
    // Stable: as listed within a rank.
    found.sort_by_key(|f| f.0);
    found.truncate(VALUES_MAX);
    Some(Suggestions {
        hint: Some(Hint {
            command: command.names.first().copied().unwrap_or_default(),
            parts: place.parts,
            current: place.current,
        }),
        typed,
        rows: found.into_iter().map(|(_, row)| row).collect(),
    })
}

/// `args`' finished words, each with the byte it starts at, and the one
/// being typed (empty after a space). A quoted text is one word, as
/// `/armory` reads it.
fn split(args: &str) -> (Vec<(usize, &str)>, &str) {
    let mut done = Vec::new();
    let mut start = 0_usize;
    let mut quoted = false;
    for (i, c) in args.char_indices() {
        match c {
            '"' => quoted = !quoted,
            ' ' if !quoted => {
                let word = args.get(start..i).unwrap_or_default();
                if !word.is_empty() {
                    done.push((start, word));
                }
                start = i.saturating_add(1);
            }
            _ => {}
        }
    }
    (done, args.get(start..).unwrap_or_default())
}

/// Where the typed words stand among a command's arguments.
struct Place {
    parts: Vec<Part>,
    current: Option<usize>,
    /// The arguments from the one being typed on.
    ahead: &'static [Arg],
    /// The byte the argument being typed starts at, when it holds finished
    /// words already.
    from: Option<usize>,
}

/// [`Place::offers`]' answer: the fixed words and the list, each with whether
/// more may follow it.
type Offers = (Vec<(&'static str, bool)>, Option<(Source, bool)>);

impl Place {
    /// What the next word may be: the fixed words and the list, each with
    /// whether more may follow it. Those of the argument being typed and,
    /// past one that may be left out, the next one's.
    fn offers(&self) -> Offers {
        fn of(args: &'static [Arg], out: &mut Offers) {
            for (i, arg) in args.iter().enumerate() {
                let more = i.saturating_add(1) < args.len() || arg.need == Need::Rest;
                match arg.kind {
                    Kind::Words(words) => out.0.extend(words.iter().map(|&w| (w, more))),
                    Kind::WordsOr(words, other) => {
                        out.0.extend(words.iter().map(|&w| (w, more)));
                        if let Kind::Source(source) = *other {
                            out.1.get_or_insert((source, more));
                        }
                    }
                    Kind::Sub(arms, other) => {
                        out.0
                            .extend(arms.iter().map(|&(w, after)| (w, !after.is_empty())));
                        // Only what may stand first: the arms' place.
                        of(other.get(..1).unwrap_or_default(), out);
                        if let Some((_, after)) = out.1.as_mut() {
                            *after |= other.len() > 1;
                        }
                    }
                    Kind::Source(source) => {
                        out.1.get_or_insert((source, more));
                    }
                    Kind::Number(..) | Kind::Text => {}
                }
                if arg.need != Need::Optional {
                    break;
                }
            }
        }
        let mut out = (Vec::new(), None);
        of(self.ahead, &mut out);
        out
    }
}

/// `arg` in a hint.
fn part(arg: &Arg) -> Part {
    let range = match arg.kind {
        Kind::Number(low, high) | Kind::WordsOr(_, &Kind::Number(low, high))
            if high != u32::MAX =>
        {
            Some((low, high))
        }
        _ => None,
    };
    Part::Arg(arg.name, arg.need, range)
}

/// The finished words `done` of `text` walked along `args`; `values`: those
/// of the list the line is at, whose names may hold spaces.
fn place(args: &'static [Arg], text: &str, done: &[(usize, &str)], values: &[Value]) -> Place {
    let mut parts = Vec::new();
    let mut ahead = args;
    let mut from = None;
    let mut at = 0_usize;
    while let Some(&(start, word)) = done.get(at)
        && let Some((arg, after)) = ahead.split_first()
    {
        let is = |w: &str| w.eq_ignore_ascii_case(word);
        // Where the next argument's words start.
        let mut next = start.saturating_add(word.len());
        match arg.kind {
            Kind::Sub(arms, other) => {
                if let Some(&(arm, of_arm)) = arms.iter().find(|(w, _)| is(w)) {
                    parts.push(Part::Word(arm));
                    ahead = of_arm;
                    at = at.saturating_add(1);
                } else {
                    ahead = other;
                }
                continue;
            }
            // Left out: the word is the next argument's.
            Kind::Words(words)
                if arg.need == Need::Optional
                    && !after.is_empty()
                    && !words.iter().any(|w| is(w)) =>
            {
                parts.push(part(arg));
                ahead = after;
                continue;
            }
            _ if arg.need == Need::Rest => break,
            // These take every word up to the line's end.
            Kind::Text => {
                from = Some(start);
                break;
            }
            Kind::Source(_) | Kind::WordsOr(_, &(Kind::Source(_) | Kind::Text))
                if after.is_empty() =>
            {
                from = Some(start);
                break;
            }
            // A name of several words, then more arguments.
            Kind::Source(source) | Kind::WordsOr(_, &Kind::Source(source))
                if source.spaced()
                    && !matches!(arg.kind, Kind::WordsOr(w, _) if w.iter().any(|w| is(w))) =>
            {
                let typed = text.get(start..).unwrap_or_default();
                if let Some(len) = values.iter().filter_map(|v| v.heads(typed)).max() {
                    next = start.saturating_add(len);
                } else if values.is_empty() || values.iter().any(|v| v.holds(typed)) {
                    from = Some(start);
                    break;
                }
            }
            _ => {}
        }
        parts.push(part(arg));
        ahead = after;
        while done.get(at).is_some_and(|&(i, _)| i < next) {
            at = at.saturating_add(1);
        }
    }
    let current = (!ahead.is_empty()).then_some(parts.len());
    parts.extend(ahead.iter().map(part));
    Place {
        parts,
        current,
        ahead,
        from,
    }
}
