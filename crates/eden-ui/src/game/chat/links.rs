//! Template links in chat, as the client marks them, and GWToolbox's web
//! links among them.
//!
//! **The client's markup**: in a player's text (Eden: everything after the sender's anchor,
//! whichever runs hold it), on every channel but All (3) and Trade (12), a link is a `[`, the first
//! `;` after it, the first `]` after that; the name (`[`..`;`) and the code (`;`..`]`) both
//! non-empty, and the code a template that decodes ([`type_from_code`]). The first candidate that
//! fails any of these ends the scan: the rest of the text stays plain. Each link becomes three
//! anchors sharing one id (2, 3, ... per row): `[` and the decoded text for the template's type
//! (string `0x12780` for a skill bar, `0x1277f` for equipment) in `@Quest`, the name in the line's
//! base colour, and `]` in `@Quest`. The code is not shown. The anchor under the pointer alone is
//! drawn lighter ([`lighter`]).
//!
//! **A click** on any of a link's anchors (on the press, a double click's second press
//! too) finds the link by its anchor id and opens the template: an open Code dialog of
//! that type closes and opens again on the code and name ([`TemplateLink`]).
//!
//! **Web links**: GWToolbox's "Open web links from templates"
//! (`ChatSettings.cpp` 594-596, `openlinks`) through GWCA's
//! `OnOpenTemplate_UIMessage` (`UIMgr.cpp` 271-280): a click on a template
//! link whose name starts with `http://` or `https://` opens the name in the
//! browser, with no confirm. Off (`Marks::open_links`; Eden's default, as
//! the client alone does), the link opens as any other template.
//!
//! **Eden's own web links**: GWToolbox's `auto_url` sends `[url;url]`, whose
//! code is no template, so the client marks none and GWToolbox adds no chat
//! hook of its own; links in All and Trade are not marked either. Eden draws
//! any `[http(s)://...;code]` the client leaves unmarked as `[name]` under one
//! anchor, in the row's anchor colour, the code dropped ([`find_web`]).
//!
//! Source: GWToolbox++ `ChatSettings.cpp` (`727a07bbb`), GWCA `UIMgr.cpp`.

use eden_client::chat::CommType;
use eden_client::chat::channel::colour;
use eden_client::template::{TemplateTables, TemplateType, type_from_code};
use eden_client::ui_art::{ANCHOR_EFFECTS, AnchorStyle, Break, RichText, RunContent, TextRun};

use super::super::text::SlotValue;

/// A clicked link's address: player text, so its `Debug` shows none.
#[derive(Clone, PartialEq, Eq)]
pub struct WebLink(pub(super) String);

impl WebLink {
    /// The address, `http://` or `https://` first.
    pub fn url(&self) -> &str {
        &self.0
    }
}

impl std::fmt::Debug for WebLink {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str("WebLink(..)")
    }
}

/// A clicked template link: the template's type, code and name. Player text, so its `Debug` shows
/// none.
#[derive(Clone, PartialEq, Eq)]
pub struct TemplateLink {
    kind: TemplateType,
    code: String,
    name: String,
}

impl TemplateLink {
    /// The template's type, from its code.
    pub const fn kind(&self) -> TemplateType {
        self.kind
    }

    /// The code, as sent.
    pub fn code(&self) -> &str {
        &self.code
    }

    /// The name, as sent.
    pub fn name(&self) -> &str {
        &self.name
    }
}

impl std::fmt::Debug for TemplateLink {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        write!(f, "TemplateLink({:?}, ..)", self.kind)
    }
}

/// The decoded text before a link's name, by template type: a skill bar's,
/// then equipment's.
pub(super) const TYPE_TEXT: [u32; 2] = [0x12780, 0x1277f];

/// The first anchor id a row's links take (1 is the sender's name).
const FIRST_LINK_ID: u32 = 2;

/// The client's `@Quest`: a link's brackets.
const BRACKETS: [u8; 4] = colour::rgba(colour::QUEST);

/// How much lighter, per channel, a link's part is under the pointer.
const HOVER_LIGHTER: u8 = 0x1e;

/// `colour` under the pointer: each channel [`HOVER_LIGHTER`] up, at most
/// white; the alpha stays. The client's rule for an anchor whose markup names
/// its colour and no other for the pointer.
const fn lighter([r, g, b, a]: [u8; 4]) -> [u8; 4] {
    [
        r.saturating_add(HOVER_LIGHTER),
        g.saturating_add(HOVER_LIGHTER),
        b.saturating_add(HOVER_LIGHTER),
        a,
    ]
}

/// The index into [`TYPE_TEXT`] for `kind`.
pub(super) const fn type_index(kind: TemplateType) -> usize {
    match kind {
        TemplateType::Skill => 0,
        TemplateType::Equipment => 1,
    }
}

/// The channels whose lines take links: all but All and Trade.
pub(super) fn channel_links(comm: CommType) -> bool {
    !matches!(comm, CommType::All | CommType::Trade)
}

/// Skill tables with no skill: before the exe's tables are read only
/// equipment codes decode.
struct NoSkills;

impl TemplateTables for NoSkills {
    fn skill_count(&self) -> u32 {
        0
    }

    fn skill_columns(&self, _: u32) -> Option<(u8, u8)> {
        None
    }

    fn skill_alias(&self, _: u32) -> Option<u32> {
        None
    }

    fn attribute(&self, _: u32) -> Option<(u8, u32)> {
        None
    }
}

/// `code`'s template type against `tables` (none: equipment only).
pub(super) fn kind_of(
    code: &str,
    tables: Option<&eden_client::skill::SkillData>,
) -> Option<TemplateType> {
    let units: Vec<u16> = code.encode_utf16().collect();
    match tables {
        Some(t) => type_from_code(&units, t),
        None => type_from_code(&units, &NoSkills),
    }
}

/// GWCA's test on the template's name.
fn is_web_name(name: &str) -> bool {
    name.starts_with("http://") || name.starts_with("https://")
}

/// One link in a text: the byte offsets of its `[`, `;` and `]`, and its type.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) struct Found {
    open: usize,
    semi: usize,
    close: usize,
    pub(super) kind: TemplateType,
}

/// The client's scan of `text`: each link until the first candidate that
/// is not one.
#[allow(
    clippy::arithmetic_side_effects,
    reason = "offsets of one-byte characters found inside `text`"
)]
pub(super) fn find(text: &str, kind_of: &dyn Fn(&str) -> Option<TemplateType>) -> Vec<Found> {
    let mut out = Vec::new();
    let mut at = 0;
    while let Some(open) = text.get(at..).and_then(|r| r.find('[')).map(|i| at + i) {
        let Some(semi) = text.get(open..).and_then(|r| r.find(';')).map(|i| open + i) else {
            break;
        };
        let Some(close) = text.get(semi..).and_then(|r| r.find(']')).map(|i| semi + i) else {
            break;
        };
        if semi == open + 1 || close == semi + 1 {
            break;
        }
        let Some(kind) = text.get(semi + 1..close).and_then(kind_of) else {
            break;
        };
        out.push(Found {
            open,
            semi,
            close,
            kind,
        });
        at = close + 1;
    }
    out
}

/// What a row's links draw with.
pub(super) struct Marks<'k> {
    /// A code's template type ([`kind_of`]).
    pub kind_of: &'k dyn Fn(&str) -> Option<TemplateType>,
    /// The decoded [`TYPE_TEXT`]s.
    pub type_text: &'k [Vec<char>; 2],
    /// The line's base colour: the name's.
    pub base: [u8; 4],
    /// The line's channel takes the client's links ([`channel_links`]).
    pub client: bool,
    /// "Open web links from templates" (`openlinks`): off, a marked link
    /// with a web name is a template like any other (GWCA's hook is off).
    pub open_links: bool,
}

/// Eden's own web links: GWToolbox's `auto_url` scan (`\[([^\];]+);([^\]]*)\]`,
/// `ChatSettings.cpp` 232-233) in the player's text, a web name only, any code.
/// Each as the byte offsets of its `[`, `;` and `]`.
#[allow(
    clippy::arithmetic_side_effects,
    reason = "offsets of one-byte characters found inside `text`"
)]
fn find_web(text: &str) -> Vec<(usize, usize, usize)> {
    let mut out = Vec::new();
    let mut at = 0;
    while let Some(open) = text.get(at..).and_then(|r| r.find('[')).map(|i| at + i) {
        let name = open + 1;
        let semi = text
            .get(name..)
            .and_then(|r| r.find([';', ']']))
            .map(|i| name + i)
            .filter(|&i| i > name && text.as_bytes().get(i) == Some(&b';'));
        let close = semi.and_then(|s| {
            let code = s + 1;
            text.get(code..).and_then(|r| r.find(']')).map(|i| code + i)
        });
        let (Some(semi), Some(close)) = (semi, close) else {
            at = name;
            continue;
        };
        if text.get(name..semi).is_some_and(is_web_name) {
            out.push((open, semi, close));
        }
        at = close + 1;
    }
    out
}

/// A link in a slot's text.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) enum Span {
    /// The client's: marked.
    Marked(Found),
    /// Eden's own web link, the client marks none there.
    Web(usize, usize, usize),
}

impl Span {
    /// The byte offsets of its `[`, `;` and `]`.
    pub(super) const fn at(self) -> (usize, usize, usize) {
        match self {
            Self::Marked(f) => (f.open, f.semi, f.close),
            Self::Web(o, s, c) => (o, s, c),
        }
    }
}

/// Every link in `text`: the client's ([`find`]) where the channel takes
/// them, then Eden's web links outside those, in text order.
pub(super) fn spans(text: &str, marks: &Marks<'_>) -> Vec<Span> {
    let marked = if marks.client {
        find(text, marks.kind_of)
    } else {
        Vec::new()
    };
    let mut out: Vec<Span> = marked.iter().copied().map(Span::Marked).collect();
    for (o, s, c) in find_web(text) {
        if !marked.iter().any(|f| o <= f.close && f.open <= c) {
            out.push(Span::Web(o, s, c));
        }
    }
    out.sort_by_key(|s| s.at().0);
    out
}

/// A new anchor of a row's links.
#[derive(Clone, Debug, PartialEq, Eq)]
pub(super) struct LinkAnchor {
    /// Its index in the row's anchors.
    pub anchor: u16,
    /// The address, when its link's name is a web address.
    pub web: Option<WebLink>,
    /// One of the client's marked links: it keeps its markup's colour.
    pub marked: bool,
    /// A marked link whose name is no web address: the template it shows.
    pub template: Option<TemplateLink>,
}

/// A run's characters.
fn run_text<'a>(run: &'a TextRun, slots: &[SlotValue<'a>]) -> std::borrow::Cow<'a, str> {
    match &run.content {
        RunContent::Text(chars) => chars.iter().collect::<String>().into(),
        RunContent::Slot(n) => slots
            .get(usize::from(*n))
            .map_or_default(|s| s.literal().into()),
    }
}

/// The text a line's links are looked for in, and the first of its runs: all
/// after the sender's anchor, whatever runs it is in. (A client string with
/// the name and the code as its parameters is as much a link as typed text.)
/// `None` when no link can be in it.
fn body(rich: &RichText, slots: &[SlotValue<'_>]) -> Option<(usize, String)> {
    let start = rich
        .runs
        .iter()
        .rposition(|r| r.style.anchor.is_some())
        .map_or(0, |i| i.saturating_add(1));
    let runs = rich.runs.get(start..)?;
    // Most lines have none, and every row asks at each layout.
    let bracket = runs.iter().any(|r| match &r.content {
        RunContent::Text(chars) => chars.contains(&'['),
        RunContent::Slot(n) => slots
            .get(usize::from(*n))
            .is_some_and(|s| s.literal().contains('[')),
    });
    bracket.then(|| (start, runs.iter().map(|r| run_text(r, slots)).collect()))
}

/// The template types of the client's links in a line, each once.
pub(super) fn kinds(
    rich: &RichText,
    slots: &[SlotValue<'_>],
    kind_of: &dyn Fn(&str) -> Option<TemplateType>,
) -> Vec<TemplateType> {
    let mut kinds = Vec::new();
    if let Some((_, text)) = body(rich, slots) {
        for found in find(&text, kind_of) {
            if !kinds.contains(&found.kind) {
                kinds.push(found.kind);
            }
        }
    }
    kinds
}

/// The runs of a line's text while its links are put in.
struct Splitter<'r, 'a> {
    /// Each run with the byte its characters start at in the whole text.
    from: Vec<(usize, TextRun)>,
    /// The whole text.
    text: &'r str,
    slots: &'r mut Vec<SlotValue<'a>>,
    out: Vec<TextRun>,
}

impl Splitter<'_, '_> {
    /// The bytes `at` of the text under `anchor`, each run's part in its own
    /// style.
    fn copy(&mut self, at: std::ops::Range<usize>, anchor: Option<u16>) {
        for (i, (start, run)) in self.from.iter().enumerate() {
            let end = self
                .from
                .get(i.saturating_add(1))
                .map_or(self.text.len(), |r| r.0);
            let (a, b) = (at.start.max(*start), at.end.min(end));
            if a >= b {
                continue;
            }
            let content = match &run.content {
                RunContent::Slot(n) if a > *start || b < end => {
                    let part = self.slots.get(usize::from(*n)).and_then(|s| {
                        s.literal()
                            .get(a.saturating_sub(*start)..b.saturating_sub(*start))
                    });
                    let (Some(part), Ok(new)) = (part, u8::try_from(self.slots.len())) else {
                        continue;
                    };
                    self.slots.push(SlotValue::Glyphs(part));
                    RunContent::Slot(new)
                }
                RunContent::Slot(n) => RunContent::Slot(*n),
                RunContent::Text(_) => {
                    RunContent::Text(self.text.get(a..b).unwrap_or_default().chars().collect())
                }
            };
            self.out.push(piece(run, content, anchor, a == *start));
        }
    }

    /// `content` in place of the character at byte `at`, in its run's style.
    fn put(&mut self, at: usize, content: RunContent, anchor: Option<u16>) {
        if let Some((start, run)) = self.from.iter().rfind(|(start, _)| *start <= at) {
            self.out.push(piece(run, content, anchor, *start == at));
        }
    }
}

/// A part of `run`: its break and bullet stay with its first one.
fn piece(run: &TextRun, content: RunContent, anchor: Option<u16>, first: bool) -> TextRun {
    let mut style = run.style;
    style.anchor = anchor;
    TextRun {
        content,
        style,
        break_before: if first { run.break_before } else { Break::None },
        indent: run.indent,
        bullet: first && run.bullet,
    }
}

/// Splits `rich`'s text after the sender at its links (module docs). Returns
/// every new anchor.
#[allow(
    clippy::arithmetic_side_effects,
    reason = "offsets from `spans`, inside the text"
)]
pub(super) fn link(
    rich: &mut RichText,
    slots: &mut Vec<SlotValue<'_>>,
    marks: &Marks<'_>,
) -> Vec<LinkAnchor> {
    let mut anchors = Vec::new();
    let Some((first, text)) = body(rich, slots) else {
        return anchors;
    };
    let found = spans(&text, marks);
    // Slots are numbered by a `u8`: a cut adds at most two.
    let room = slots.len() + rich.runs.len() + 6 * found.len();
    if found.is_empty() || u8::try_from(room).is_err() {
        return anchors;
    }
    let mut at = 0;
    let from = rich
        .runs
        .split_off(first)
        .into_iter()
        .map(|run| {
            let start = at;
            at += run_text(&run, slots).len();
            (start, run)
        })
        .collect();
    let mut split = Splitter {
        from,
        text: &text,
        slots,
        out: Vec::new(),
    };
    let mut anchor = |colour: Option<[u8; 4]>, id: Option<u32>, link: LinkAnchor| {
        let index = u16::try_from(rich.anchors.len()).ok()?;
        // No colour: the row's anchor colours (the log sets them).
        let colour = colour.unwrap_or([0xff; 4]);
        rich.anchors.push(AnchorStyle {
            colour,
            hover: lighter(colour),
            id,
            effects: ANCHOR_EFFECTS,
        });
        anchors.push(LinkAnchor {
            anchor: index,
            ..link
        });
        Some(index)
    };
    let mut id = FIRST_LINK_ID;
    let mut at = 0;
    for span in found {
        let (open, semi, close) = span.at();
        split.copy(at..open, None);
        let name = text.get(open + 1..semi).unwrap_or_default();
        let web = is_web_name(name).then(|| WebLink(name.to_owned()));
        match span {
            Span::Marked(f) => {
                // GWCA's open template hook takes a web name to the browser
                // while `openlinks` is on; any other opens the template.
                let web = web.filter(|_| marks.open_links);
                let link = LinkAnchor {
                    anchor: 0,
                    marked: true,
                    template: web.is_none().then(|| TemplateLink {
                        kind: f.kind,
                        code: text.get(semi + 1..close).unwrap_or_default().to_owned(),
                        name: name.to_owned(),
                    }),
                    web,
                };
                let mut head = vec!['['];
                if let Some(t) = marks.type_text.get(type_index(f.kind)) {
                    head.extend(t.iter());
                }
                let a = anchor(Some(BRACKETS), Some(id), link.clone());
                split.put(open, RunContent::Text(head), a);
                let a = anchor(Some(marks.base), Some(id), link.clone());
                split.copy(open + 1..semi, a);
                let a = anchor(Some(BRACKETS), Some(id), link);
                split.put(close, RunContent::Text(vec![']']), a);
                id += 1;
            }
            Span::Web(..) => {
                // Eden's own: `[name` and `]` under one anchor, the code
                // dropped.
                let link = LinkAnchor {
                    anchor: 0,
                    web,
                    marked: false,
                    template: None,
                };
                let a = anchor(None, None, link);
                split.copy(open..semi, a);
                split.copy(close..close + 1, a);
            }
        }
        at = close + 1;
    }
    split.copy(at..text.len(), None);
    let out = split.out;
    rich.runs.extend(out);
    anchors
}

#[cfg(test)]
mod tests;
