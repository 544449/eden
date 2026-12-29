//! GWToolbox's Target Info window's rules
//! (`Windows/TargetInfoWindow.{h,cpp}`, `upstream/dev`): the wiki search for
//! the target's name, the page's parse, and the per-name cache. Sans-IO: the
//! composition root fetches ([`TargetInfo::take_fetch`],
//! `eden_cli::web_feeds::target_info`) and answers [`TargetInfo::fetched`].
//!
//! | GWToolbox | Eden |
//! |---|---|
//! | `agent_info_by_name` (encoded name → `AgentInfo`), `ClearAgentInfo` on `kMapLoaded` (only `Done` ones) | [`TargetInfo`], [`TargetInfo::map_loaded`] |
//! | `UpdateAgentInfos`: empty name → `Done`; else `SanitizePlayerName`, `trim`, `UrlEncode(term, '_')` after `wiki.guildwars.com/wiki/?search=` | [`TargetInfo::set_target`], [`search_term`], [`search_url`] |
//! | `OnFetchedWikiPage`: a failure → `Done` (empty) | [`TargetInfo::fetched`] with `None` |
//! | `AgentInfo::ParseContent` (the `ctre` patterns) | [`parse_page`] |
//! | `strip_tags`, `from_html`, `native_html_to_text` | [`strip_tags`], [`from_html`], [`decode_entities`] |
//!
//! **OURS:** the infobox and armour rows keep the page's order (GWToolbox's
//! `unordered_map`s have none; a repeated key keeps its first place, the
//! last value); entities decode in one pass (GWToolbox's chained replaces
//! decode `&amp;lt;` twice) and in the infobox / notes text too; an infobox
//! is any `<table>` whose class names `infobox` (GWToolbox's pattern needs
//! another attribute before `class` and a class word before `infobox`);
//! `SanitizePlayerName` drops the space before a bracket only (GWToolbox
//! drops whatever character is there); one fetch at a time (GWToolbox
//! downloads every pending name at once). `ctre`'s `.` is taken to match a
//! line break (assumed): the patterns run over the whole page.
//!
//! Source: behaviour transcribed from GWToolbox++
//! `TargetInfoWindow.{h,cpp}`, `Utils/TextUtils.cpp` (`UrlEncode`,
//! `SanitizePlayerName`), `upstream/dev`.

use std::collections::BTreeMap;
use std::fmt::Write as _;

/// The wiki's host.
pub const WIKI_HOST: &str = "wiki.guildwars.com";
/// GWToolbox's search URL, before the encoded term.
pub const WIKI_SEARCH: &str = "https://wiki.guildwars.com/wiki/?search=";
/// The largest page accepted (**OURS**: a creature page is a few hundred
/// KiB).
pub const MAX_PAGE: usize = 4 * 1024 * 1024;
/// Redirects followed from the search to the page (**OURS**: the search
/// answers one when the title matches).
pub const MAX_REDIRECTS: usize = 3;

/// A section's heading (`<h2><span class="mw-headline" id="…">`).
const HEADLINE: &str = "<h2><span class=\"mw-headline\"";

/// What a wiki page says of the target (`AgentInfo`'s wiki fields).
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct WikiPage {
    /// The infobox image's file name (`image_url`; not drawn: Eden fetches
    /// no wiki images).
    pub image: Option<String>,
    /// The infobox's rows (`infobox_deets`).
    pub infobox: Vec<(String, String)>,
    /// "Skills" section's skill names (`wiki_skills`, before the name →
    /// id match), first place kept.
    pub skills: Vec<String>,
    /// "Skills offered" (`skills_offered`, before the match).
    pub skills_offered: Vec<String>,
    /// "Armor ratings": damage type and rating (`wiki_armor_ratings`).
    pub armor_ratings: Vec<(String, String)>,
    /// "Items dropped" (`items_dropped`).
    pub items_dropped: Vec<String>,
    /// "Notes" list items (`notes`).
    pub notes: Vec<String>,
}

/// An entry's state (`TargetInfoState`; `DecodingName` is the caller's:
/// no entry until the name has landed).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum State {
    /// `FetchingWikiPage` / `ParsingWikiPage`.
    Fetching,
    /// `Done`.
    Done,
}

/// One name's info.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Entry {
    /// Where it is.
    pub state: State,
    /// `wiki_search_term`.
    pub term: String,
    /// The parsed page (empty until done, or after a failure).
    pub page: WikiPage,
    /// Handed to the fetch.
    asked: bool,
}

/// Every name seen since the map loaded and the one targeted.
#[derive(Clone, Debug, Default)]
pub struct TargetInfo {
    entries: BTreeMap<String, Entry>,
    current: Option<String>,
}

impl TargetInfo {
    /// `kChangeTarget`: the target's decoded name (`None`: not an NPC or
    /// gadget, or no name). A new name gets an entry; an empty one is done
    /// at once.
    pub fn set_target(&mut self, name: Option<&str>) {
        self.current = name.map(str::to_owned);
        let Some(name) = name else {
            return;
        };
        self.entries.entry(name.to_owned()).or_insert_with(|| {
            let term = search_term(name);
            Entry {
                state: if term.is_empty() {
                    State::Done
                } else {
                    State::Fetching
                },
                term,
                page: WikiPage::default(),
                asked: false,
            }
        });
    }

    /// `current_agent_info`.
    #[must_use]
    pub fn current(&self) -> Option<&Entry> {
        self.entries.get(self.current.as_ref()?)
    }

    /// `kMapLoaded`: no current info; the done entries dropped.
    pub fn map_loaded(&mut self) {
        self.current = None;
        self.entries.retain(|_, e| e.state != State::Done);
    }

    /// The next term to fetch, the current target's first; marked asked.
    pub fn take_fetch(&mut self) -> Option<String> {
        let current = self.current.clone();
        let entry = current
            .and_then(|c| self.entries.get_mut(&c))
            .filter(|e| e.state == State::Fetching && !e.asked)?;
        entry.asked = true;
        Some(entry.term.clone())
    }

    /// The fetch stopped before an answer (its switch went off): asked
    /// again when it is back on.
    pub fn fetch_dropped(&mut self) {
        for e in self.entries.values_mut() {
            if e.state == State::Fetching {
                e.asked = false;
            }
        }
    }

    /// `OnFetchedWikiPage`: the page for `term` (`None`: the fetch failed),
    /// parsed into every waiting entry with that term.
    pub fn fetched(&mut self, term: &str, html: Option<&str>) {
        let page = html.map_or_default(parse_page);
        for e in self.entries.values_mut() {
            if e.state == State::Fetching && e.term == term {
                e.state = State::Done;
                e.page = page.clone();
            }
        }
    }

    /// No fetch can run (offline, mock, shots): every waiting entry done,
    /// empty.
    pub fn fail_waiting(&mut self) {
        for e in self.entries.values_mut() {
            if e.state == State::Fetching {
                e.state = State::Done;
            }
        }
    }
}

/// `SanitizePlayerName` then `trim`: `[…]` and `(…)` dropped with the
/// space before them.
#[must_use]
pub fn search_term(name: &str) -> String {
    let mut out = String::new();
    let mut closing = None;
    for c in name.chars() {
        if let Some(end) = closing {
            if c == end {
                closing = None;
            }
            continue;
        }
        closing = match c {
            '[' => Some(']'),
            '(' => Some(')'),
            _ => None,
        };
        if closing.is_some() {
            if out.ends_with(' ') {
                out.pop();
            }
            continue;
        }
        out.push(c);
    }
    out.trim().to_owned()
}

/// GWToolbox's search URL for `term`: `UrlEncode(term, '_')` (letters,
/// digits, `*-._` kept, a space as `_`, every other byte `%XX`).
#[must_use]
pub fn search_url(term: &str) -> String {
    let mut url = String::from(WIKI_SEARCH);
    for b in term.bytes() {
        match b {
            b' ' => url.push('_'),
            b if b.is_ascii_alphanumeric() || matches!(b, b'*' | b'-' | b'.' | b'_') => {
                url.push(char::from(b));
            }
            b => {
                let _ = write!(url, "%{b:02X}");
            }
        }
    }
    url
}

/// A search redirect's target: an `https` URL on the wiki, or a path on
/// it; anything else `None` (not followed).
#[must_use]
pub fn redirect_target(location: &str) -> Option<String> {
    if location.starts_with('/') && !location.starts_with("//") {
        return Some(format!("https://{WIKI_HOST}{location}"));
    }
    let rest = location.strip_prefix("https://")?;
    let host = rest.split(['/', '?', '#']).next()?;
    host.eq_ignore_ascii_case(WIKI_HOST)
        .then(|| location.to_owned())
}

/// `strip_tags`: every `<…>` removed (an unclosed `<` stops it).
#[must_use]
pub fn strip_tags(html: &str) -> String {
    let mut out = String::with_capacity(html.len());
    let mut rest = html;
    while let Some(start) = rest.find('<') {
        let Some(len) = rest.get(start..).and_then(|r| r.find('>')) else {
            break;
        };
        out.push_str(rest.get(..start).unwrap_or_default());
        rest = rest
            .get(start.saturating_add(len).saturating_add(1)..)
            .unwrap_or_default();
    }
    out.push_str(rest);
    out
}

/// `native_html_to_text`'s entities, in one pass.
#[must_use]
pub fn decode_entities(text: &str) -> String {
    const ENTITIES: [(&str, char); 7] = [
        ("&nbsp;", ' '),
        ("&amp;", '&'),
        ("&lt;", '<'),
        ("&gt;", '>'),
        ("&quot;", '"'),
        ("&apos;", '\''),
        ("&#39;", '\''),
    ];
    let mut out = String::with_capacity(text.len());
    let mut rest = text;
    while let Some(at) = rest.find('&') {
        out.push_str(rest.get(..at).unwrap_or_default());
        rest = rest.get(at..).unwrap_or_default();
        if let Some((name, c)) = ENTITIES.iter().find(|(n, _)| rest.starts_with(n)) {
            out.push(*c);
            rest = rest.get(name.len()..).unwrap_or_default();
        } else {
            out.push('&');
            rest = rest.get(1..).unwrap_or_default();
        }
    }
    out.push_str(rest);
    out
}

/// `from_html`: the tags stripped, trimmed (**OURS**: entities decoded).
#[must_use]
pub fn from_html(html: &str) -> String {
    decode_entities(&strip_tags(html)).trim().to_owned()
}

/// `s` after the first `pat`.
fn after<'a>(s: &'a str, pat: &str) -> Option<&'a str> {
    s.find(pat)
        .and_then(|i| s.get(i.saturating_add(pat.len())..))
}

/// `(.*?)(?:a|b)`: `s` up to the earliest of `ends`.
fn until_any<'a>(s: &'a str, ends: &[&str]) -> Option<&'a str> {
    ends.iter()
        .filter_map(|e| s.find(e))
        .min()
        .and_then(|i| s.get(..i))
}

/// The page after section `id`'s heading.
fn section<'a>(html: &'a str, id: &str) -> Option<&'a str> {
    after(html, &format!("{HEADLINE} id=\"{id}\">"))
}

/// `<tag.*?>`: past the first `<tag` and its `>`.
fn past_open<'a>(s: &'a str, tag: &str) -> Option<&'a str> {
    after(after(s, tag)?, ">")
}

/// `<a href="[^"]+" title="([^"]+)"`, every match.
fn link_titles(s: &str) -> Vec<String> {
    let mut out = Vec::new();
    let mut rest = s;
    while let Some(href) = after(rest, "<a href=\"") {
        rest = href;
        let Some(q) = href.find('"').filter(|&q| q > 0) else {
            continue;
        };
        let Some(title) = href.get(q..).and_then(|t| t.strip_prefix("\" title=\"")) else {
            continue;
        };
        if let Some(e) = title.find('"').filter(|&e| e > 0) {
            out.push(title.get(..e).unwrap_or_default().to_owned());
            rest = title.get(e.saturating_add(1)..).unwrap_or_default();
        }
    }
    out
}

/// Adds the decoded titles not yet in `list`.
fn push_titles(list: &mut Vec<String>, html: &str) {
    // A set, not `list.contains`: a page of N titles would cost N^2 compares
    // on the frame thread.
    let mut seen: std::collections::HashSet<String> = list.iter().cloned().collect();
    for title in link_titles(html) {
        let text = decode_entities(&title);
        if seen.insert(text.clone()) {
            list.push(text);
        }
    }
}

/// Sets `key` in `rows`: a new key at the end, a known one's value
/// replaced in place.
fn put(rows: &mut Vec<(String, String)>, key: String, value: String) {
    if key.is_empty() || value.is_empty() {
        return;
    }
    match rows.iter_mut().find(|(k, _)| *k == key) {
        Some(row) => row.1 = value,
        None => rows.push((key, value)),
    }
}

/// `armor_cell_regex` (`<td>.*?title="([^"]+)".*?<td>([0-9 \(\)]+).*?</td>`),
/// every match.
fn armor_cells(table: &str, rows: &mut Vec<(String, String)>) {
    let rating = |c: char| c.is_ascii_digit() || matches!(c, ' ' | '(' | ')');
    let mut rest = table;
    while let Some(cell) = after(rest, "<td>") {
        rest = cell;
        let Some(title) = after(cell, "title=\"") else {
            return;
        };
        let Some(end) = title.find('"').filter(|&e| e > 0) else {
            continue;
        };
        let key = title.get(..end).unwrap_or_default();
        let mut tail = title.get(end..).unwrap_or_default();
        let mut found = None;
        while let Some(next) = after(tail, "<td>") {
            tail = next;
            let len = next.find(|c: char| !rating(c)).unwrap_or(next.len());
            if len > 0
                && let Some(close) = next.get(len..).and_then(|n| after(n, "</td>"))
            {
                found = Some((next.get(..len).unwrap_or_default(), close));
                break;
            }
        }
        // No rating cell after this title: every later `<td>` was scanned
        // and holds none, so no later title can find one either.
        let Some((value, next)) = found else {
            return;
        };
        put(rows, from_html(key), from_html(value));
        rest = next;
    }
}

/// `<tag…>` (`<tag>` or `<tag[^>]+>`) in `s`: what follows its `>`.
fn past_tag<'a>(s: &'a str, tag: &str) -> Option<&'a str> {
    let open = format!("<{tag}");
    let mut rest = s;
    loop {
        let at = after(rest, &open)?;
        if at.starts_with('>') || at.starts_with(|c: char| c.is_ascii_whitespace()) {
            return after(at, ">");
        }
        rest = at;
    }
}

/// `infobox_row_regex`, every match: each row's `<th>` and `<td>` texts.
fn infobox_rows(infobox: &str, rows: &mut Vec<(String, String)>) {
    let mut rest = infobox;
    while let Some(row) = past_tag(rest, "tr") {
        let Some(key_at) = past_tag(row, "th") else {
            return;
        };
        let Some((key, tail)) = key_at.split_once("</th>") else {
            return;
        };
        let Some(value_at) = past_tag(tail, "td") else {
            return;
        };
        let Some((value, tail)) = value_at.split_once("</td>") else {
            return;
        };
        let Some(next) = after(tail, "</tr>") else {
            return;
        };
        put(rows, from_html(key), from_html(value));
        rest = next;
    }
}

/// `infobox_image_regex`: the file name of the first `File:` link after
/// `infobox-image`.
fn infobox_image(infobox: &str) -> Option<String> {
    let mut rest = after(after(infobox, "infobox-image")?, "<a ")?;
    while let Some(href) = after(rest, "href=\"") {
        let value = href.get(..href.find('"')?)?;
        if let Some(file) = after(value, "File:").filter(|f| !f.is_empty()) {
            return Some(file.to_owned());
        }
        rest = href;
    }
    None
}

/// The first `<table>` whose class names `infobox`: its text after
/// `infobox`, up to `</table>`.
fn infobox(html: &str) -> Option<&str> {
    let mut rest = html;
    while let Some(table) = after(rest, "<table") {
        rest = table;
        let tag = table.get(..table.find('>')?)?;
        let Some(class) = after(tag, "class=\"") else {
            continue;
        };
        let class = class.get(..class.find('"').unwrap_or(class.len()))?;
        if class.contains("infobox") {
            let body = after(table, "infobox")?;
            return body.find("</table>").and_then(|e| body.get(..e));
        }
    }
    None
}

/// `AgentInfo::ParseContent`: the page's sections.
#[must_use]
pub fn parse_page(html: &str) -> WikiPage {
    let mut page = WikiPage::default();
    if let Some(skills) = section(html, "Skills") {
        if let Some(list) =
            past_open(skills, "<ul").and_then(|l| until_any(l, &["</ul>", HEADLINE]))
        {
            push_titles(&mut page.skills, list);
        }
        // `skill_section_regex` / `build_table_regex`: the section's
        // skill-progression tables.
        if let Some(body) = until_any(skills, &[HEADLINE]) {
            let mut rest = body;
            while let Some(table) =
                after(rest, "<table class=\"skill-progression\" ").and_then(|t| after(t, ">"))
            {
                let Some((inner, tail)) = table.split_once("</table>") else {
                    break;
                };
                push_titles(&mut page.skills, inner);
                rest = tail;
            }
        }
    }
    if let Some(table) =
        section(html, "Armor_ratings").and_then(|s| until_any(s, &["</table>", HEADLINE]))
    {
        armor_cells(table, &mut page.armor_ratings);
    }
    if let Some(list) = section(html, "Items_dropped")
        .and_then(|s| after(s, "<ul"))
        .and_then(|l| until_any(l, &["</ul>", HEADLINE]))
    {
        push_titles(&mut page.items_dropped, list);
    }
    if let Some(table) = section(html, "Skills_offered")
        .and_then(|s| after(s, "<table"))
        .and_then(|t| until_any(t, &["</table>"]))
    {
        push_titles(&mut page.skills_offered, table);
    }
    if let Some(list) = section(html, "Notes")
        .and_then(|s| past_open(s, "<ul"))
        .and_then(|l| until_any(l, &["</ul>", HEADLINE]))
    {
        let mut rest = list;
        while let Some(item) = after(rest, "<li>") {
            let Some((line, tail)) = item.split_once("</li>") else {
                break;
            };
            let line = from_html(line);
            if !line.is_empty() {
                page.notes.push(line);
            }
            rest = tail;
        }
    }
    if let Some(infobox) = infobox(html) {
        page.image = infobox_image(infobox);
        infobox_rows(infobox, &mut page.infobox);
    }
    page
}

#[cfg(test)]
mod tests {
    use super::*;

    /// A small page in the wiki's markup: an infobox, the five sections.
    const FIXTURE: &str = concat!(
        "<table cellspacing=\"0\" class=\"npc infobox\">",
        "<tr><td class=\"infobox-image\" colspan=\"2\"><a href=\"/wiki/File:Grawl.jpg\" class=\"image\">",
        "<img src=\"x\"></a></td></tr>",
        "<tr><th>Species</th><td><a href=\"/wiki/Grawl\" title=\"Grawl\">Grawl</a></td></tr>",
        "<tr><th>Profession</th><td>Warrior &amp; friends</td></tr>",
        "</table>",
        "<h2><span class=\"mw-headline\" id=\"Skills\">Skills</span></h2>\n<ul>\n",
        "<li><a href=\"/wiki/Frenzy\" title=\"Frenzy\">Frenzy</a></li>\n",
        "<li><a href=\"/wiki/Healing_Signet\" title=\"Healing Signet\">x</a></li>\n",
        "<li><a href=\"/wiki/Frenzy\" title=\"Frenzy\">Frenzy</a></li>\n</ul>\n",
        "<table class=\"skill-progression\" style=\"a\"><tr><td>",
        "<a href=\"/wiki/Mark_of_Pain\" title=\"Mark of Pain\">M</a></td></tr></table>\n",
        "<h2><span class=\"mw-headline\" id=\"Armor_ratings\">Armor</span></h2><table><tr>",
        "<td><a href=\"/wiki/Blunt_damage\" title=\"Blunt damage\">B</a></td><td>60 (80)</td>",
        "<td><a href=\"/wiki/Fire_damage\" title=\"Fire damage\">F</a></td><td>40</td>",
        "</tr></table>\n",
        "<h2><span class=\"mw-headline\" id=\"Items_dropped\">Items</span></h2>\n<ul>",
        "<li><a href=\"/wiki/Grawl_Necklace\" title=\"Grawl Necklace\">N</a></li></ul>\n",
        "<h2><span class=\"mw-headline\" id=\"Skills_offered\">Offered</span></h2>",
        "<table><tr><td><a href=\"/wiki/Sprint\" title=\"Sprint\">S</a></td></tr></table>\n",
        "<h2><span class=\"mw-headline\" id=\"Notes\">Notes</span></h2>\n<ul>",
        "<li>Appears in <b>Hard mode</b> only.</li><li> </li></ul>\n",
        "<h2><span class=\"mw-headline\" id=\"Trivia\">Trivia</span></h2>",
    );

    /// `ParseContent` on a fixture page (no network): every section's
    /// values, in page order, duplicates once, tags stripped, entities
    /// decoded. **Fails if** a section is missed or its pattern widened past
    /// its end (e.g. the skill-progression table's skill not under Skills).
    #[test]
    fn the_wiki_page_parser_reads_every_section_of_a_fixture() {
        let page = parse_page(FIXTURE);
        assert_eq!(page.image.as_deref(), Some("Grawl.jpg"));
        assert_eq!(
            page.infobox,
            vec![
                ("Species".to_owned(), "Grawl".to_owned()),
                ("Profession".to_owned(), "Warrior & friends".to_owned()),
            ]
        );
        assert_eq!(page.skills, ["Frenzy", "Healing Signet", "Mark of Pain"]);
        assert_eq!(
            page.armor_ratings,
            vec![
                ("Blunt damage".to_owned(), "60 (80)".to_owned()),
                ("Fire damage".to_owned(), "40".to_owned()),
            ]
        );
        assert_eq!(page.items_dropped, ["Grawl Necklace"]);
        assert_eq!(page.skills_offered, ["Sprint"]);
        assert_eq!(page.notes, ["Appears in Hard mode only."]);
        assert_eq!(search_term("Grawl Ulodyte [Hard] (x)"), "Grawl Ulodyte");
        assert_eq!(
            search_url("Grawl's Ulodyte"),
            "https://wiki.guildwars.com/wiki/?search=Grawl%27s_Ulodyte"
        );
        let mut info = TargetInfo::default();
        info.set_target(Some("Grawl"));
        assert_eq!(info.take_fetch().as_deref(), Some("Grawl"));
        assert_eq!(info.take_fetch(), None, "asked once");
        info.fetched("Grawl", Some(FIXTURE));
        assert_eq!(info.current().map(|e| e.state), Some(State::Done));
        info.map_loaded();
        assert!(info.current().is_none());
    }

    /// A page section of 60,000 distinct links (about 2 MiB, under
    /// `MAX_PAGE`) keeps each title once, in order, at once (comparing each
    /// title with every earlier one would be about 1.8e9 compares on the
    /// frame thread); a repeat is dropped.
    #[test]
    fn a_huge_link_list_is_deduplicated_at_once() {
        use std::fmt::Write as _;
        let mut html = String::new();
        for k in 0..60_000 {
            let _ = write!(html, "<a href=\"/wiki/S{k}\" title=\"Skill {k}\">x</a>");
        }
        html.push_str("<a href=\"/wiki/S0\" title=\"Skill 0\">x</a>");
        let started = std::time::Instant::now();
        let mut list = Vec::new();
        push_titles(&mut list, &html);
        assert!(started.elapsed() < std::time::Duration::from_secs(2));
        assert_eq!(list.len(), 60_000);
        assert_eq!(list.first().map(String::as_str), Some("Skill 0"));
        assert_eq!(list.last().map(String::as_str), Some("Skill 59999"));
    }
}
