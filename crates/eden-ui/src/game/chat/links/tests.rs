#![allow(
    clippy::arithmetic_side_effects,
    clippy::type_complexity,
    reason = "test fixtures"
)]

use super::*;

/// Codes for the scan: `S` a skill bar, `E` equipment, anything else none.
fn kind(code: &str) -> Option<TemplateType> {
    match code {
        "S" => Some(TemplateType::Skill),
        "E" => Some(TemplateType::Equipment),
        _ => None,
    }
}

fn names<'t>(text: &'t str, found: &[Found]) -> Vec<&'t str> {
    found
        .iter()
        .map(|f| text.get(f.open + 1..f.semi).unwrap_or_default())
        .collect()
}

/// The client's scan: `[`, the first `;` after it, the first `]` after
/// that, name and code non-empty, a code that decodes; the first candidate
/// that fails ends the scan. **Fails if** a bad candidate is skipped over
/// (GWToolbox's regex scan) or the name stops at an earlier `]`.
#[test]
fn the_scan_stops_at_the_first_candidate_that_is_not_a_link() {
    let text = "a [one;S] b [two;E] [bad;x] [three;S]";
    let found = find(text, &kind);
    assert_eq!(names(text, &found), ["one", "two"]);
    assert_eq!(
        found.iter().map(|f| f.kind).collect::<Vec<_>>(),
        [TemplateType::Skill, TemplateType::Equipment]
    );
    // The name runs to the first `;`, over a `]`.
    let text = "[x] y [z;E]";
    assert_eq!(names(text, &find(text, &kind)), ["x] y [z"]);
    for stop in ["[;E] [a;E]", "[a;] [b;E]", "[a;E", "[aE]", "no link"] {
        assert!(find(stop, &kind).is_empty(), "{stop}");
    }
}

/// Each link is three anchors sharing one id from 2: `[` and the type's
/// text in `@Quest`, the name in the line's colour, `]` in `@Quest`; the
/// code dropped, the text around it plain. **Fails if** the brackets take
/// the name's colour, the type text is missing, or the code is drawn.
#[test]
fn a_link_is_marked_as_the_client_marks_it() {
    let body = "go [Build;S] or [https://a.invalid;E] now";
    let mut rich = RichText::from_text("x: ");
    rich.runs.push(TextRun {
        content: RunContent::Slot(0),
        ..rich.runs[0].clone()
    });
    let mut slots = vec![SlotValue::Glyphs(body)];
    let base = [1, 2, 3, 0xff];
    let type_text = [vec!['S', ':'], vec!['E', ':']];
    let marks = Marks {
        kind_of: &kind,
        type_text: &type_text,
        base,
        client: true,
        open_links: true,
    };
    let anchors = link(&mut rich, &mut slots, &marks);
    let shown: Vec<(String, Option<([u8; 4], Option<u32>)>)> = rich.runs[1..]
        .iter()
        .map(|r| {
            let text = match &r.content {
                RunContent::Slot(n) => slots[usize::from(*n)].literal().to_owned(),
                RunContent::Text(c) => c.iter().collect(),
            };
            let anchor = r.style.anchor.map(|a| {
                let style = rich.anchors[usize::from(a)];
                (style.colour, style.id)
            });
            (text, anchor)
        })
        .collect();
    let quest = Some((BRACKETS, Some(2)));
    let quest3 = Some((BRACKETS, Some(3)));
    let want: Vec<(String, Option<([u8; 4], Option<u32>)>)> = [
        ("go ", None),
        ("[S:", quest),
        ("Build", Some((base, Some(2)))),
        ("]", quest),
        (" or ", None),
        ("[E:", quest3),
        ("https://a.invalid", Some((base, Some(3)))),
        ("]", quest3),
        (" now", None),
    ]
    .into_iter()
    .map(|(s, a)| (s.to_owned(), a))
    .collect();
    assert_eq!(shown, want);
    assert_eq!(BRACKETS, [0, 0xff, 0, 0xff]);
    // Under the pointer each part is lighter, at most white.
    let hover: Vec<[u8; 4]> = rich.anchors.iter().rev().take(3).map(|a| a.hover).collect();
    let quest = [0x1e, 0xff, 0x1e, 0xff];
    assert_eq!(hover, [quest, [0x1f, 0x20, 0x21, 0xff], quest]);
    // Six anchors; the web link's three carry its address.
    assert_eq!(anchors.len(), 6);
    let web: Vec<&str> = anchors
        .iter()
        .filter_map(|l| l.web.as_ref().map(WebLink::url))
        .collect();
    assert_eq!(web, ["https://a.invalid"; 3]);
    assert!(anchors[..3].iter().all(|l| l.web.is_none()));
    assert!(anchors.iter().all(|l| l.marked));
    assert_eq!(format!("{:?}", anchors[3].web), "Some(WebLink(..))");
}

/// "Open web links from templates" off: a marked link with a web name is a
/// template like any other (GWCA's hook off); Eden's own links still open.
/// **Fails if** the marked link still carries its address, or has no
/// template.
#[test]
fn open_links_off_keeps_a_marked_web_link_a_template() {
    let (_, anchors) = linked_with("[https://a.invalid;E] [https://b.invalid;x]", true, false);
    let marked: Vec<_> = anchors.iter().filter(|l| l.marked).collect();
    assert_eq!(marked.len(), 3);
    assert!(marked.iter().all(|l| l.web.is_none()));
    assert!(marked.iter().all(|l| {
        l.template
            .as_ref()
            .is_some_and(|t| t.name == "https://a.invalid")
    }));
    let own: Vec<_> = anchors.iter().filter(|l| !l.marked).collect();
    assert_eq!(own.len(), 1);
    assert_eq!(
        own[0].web.as_ref().map(WebLink::url),
        Some("https://b.invalid")
    );
}

/// The row's text after `link`: (text, anchor) per run past the first.
fn linked(body: &'static str, client: bool) -> (Vec<(String, Option<u16>)>, Vec<LinkAnchor>) {
    linked_with(body, client, true)
}

/// [`linked`] with "Open web links from templates" `open_links`.
fn linked_with(
    body: &'static str,
    client: bool,
    open_links: bool,
) -> (Vec<(String, Option<u16>)>, Vec<LinkAnchor>) {
    let mut rich = RichText::from_text("x: ");
    rich.runs.push(TextRun {
        content: RunContent::Slot(0),
        ..rich.runs[0].clone()
    });
    let mut slots = vec![SlotValue::Glyphs(body)];
    let type_text = [vec!['S'], vec!['E']];
    let marks = Marks {
        kind_of: &kind,
        type_text: &type_text,
        base: [1, 2, 3, 0xff],
        client,
        open_links,
    };
    let anchors = link(&mut rich, &mut slots, &marks);
    let shown = rich.runs[1..]
        .iter()
        .map(|r| {
            let text = match &r.content {
                RunContent::Slot(n) => slots[usize::from(*n)].literal().to_owned(),
                RunContent::Text(c) => c.iter().collect(),
            };
            (text, r.style.anchor)
        })
        .collect();
    (shown, anchors)
}

/// Eden's own web links: a web-named link the client leaves
/// unmarked (GWToolbox's `[url;url]`, a bad or empty code, or any link in
/// All and Trade) still opens, drawn `[name]` under one anchor, the code
/// dropped, beside the client's marked links. **Fails if** a `[url;url]`
/// or an All line's link is plain text, a bare address or a non-web name
/// becomes a link, or a marked link is also taken as Eden's.
#[test]
fn web_links_the_client_leaves_unmarked_still_open() {
    let (shown, anchors) = linked("a [B;S] [https://a.invalid;https://a.invalid] z", true);
    let texts: Vec<(&str, bool)> = shown
        .iter()
        .map(|(t, x)| (t.as_str(), x.is_some()))
        .collect();
    assert_eq!(
        texts,
        [
            ("a ", false),
            ("[S", true),
            ("B", true),
            ("]", true),
            (" ", false),
            ("[https://a.invalid", true),
            ("]", true),
            (" z", false),
        ]
    );
    let a = Some(anchors[3].anchor);
    assert_eq!((shown[5].1, shown[6].1), (a, a), "one anchor");
    assert!(anchors[..3].iter().all(|l| l.marked) && !anchors[3].marked);
    assert_eq!(
        anchors[3].web.as_ref().map(WebLink::url),
        Some("https://a.invalid")
    );
    // All / Trade: no marked links, the web link still opens.
    let (shown, anchors) = linked("[http://c.invalid;] [B;S] http://d.invalid", false);
    assert_eq!(anchors.len(), 1);
    assert!(!anchors[0].marked);
    assert_eq!(
        shown[0],
        ("[http://c.invalid".to_owned(), Some(anchors[0].anchor))
    );
    assert!(
        shown
            .iter()
            .any(|(t, a)| t.contains("[B;S]") && a.is_none())
    );
    // A valid web-named template stays the client's.
    let (_, anchors) = linked("[https://a.invalid;E]", true);
    assert_eq!(anchors.len(), 3);
    assert!(anchors.iter().all(|l| l.marked));
}

/// A click on any of a marked link's three anchors shows its template:
/// type, code and name; a web-named one opens the browser instead and
/// Eden's own web link shows none. **Fails if** an anchor lacks the
/// template, the code or name is cut, or a web link opens a template.
#[test]
fn a_marked_link_carries_its_template() {
    let body = "[My Bar;S] [Kit;E] [https://a.invalid;E] [https://b.invalid;x]";
    let (_, anchors) = linked(body, true);
    let shown: Vec<Option<(TemplateType, &str, &str)>> = anchors
        .iter()
        .map(|l| l.template.as_ref().map(|t| (t.kind(), t.code(), t.name())))
        .collect();
    let bar = Some((TemplateType::Skill, "S", "My Bar"));
    let kit = Some((TemplateType::Equipment, "E", "Kit"));
    assert_eq!(
        shown,
        [bar, bar, bar, kit, kit, kit, None, None, None, None]
    );
    assert_eq!(
        format!("{:?}", anchors[0].template),
        "Some(TemplateLink(Skill, ..))"
    );
}

/// A client string's words with the link's name and code as its parameters:
/// the brackets, the name's end and the `;` are the string's own text.
/// **Fails if** each run is looked through alone, or a guild tag before the
/// sender's end starts the link.
#[test]
fn a_link_over_several_runs_is_one_link() {
    let mut rich = RichText::from_text("Ab [Cd]");
    rich.anchors.push(AnchorStyle {
        colour: [0xff; 4],
        hover: [0xff; 4],
        id: Some(1),
        effects: ANCHOR_EFFECTS,
    });
    let plain = rich.runs[0].clone();
    rich.runs[0].style.anchor = Some(0);
    let text = |s: &str| RunContent::Text(s.chars().collect());
    for content in [
        text(": My skills are ["),
        RunContent::Slot(0),
        text("'s Build;"),
        RunContent::Slot(1),
        text("] now"),
    ] {
        rich.runs.push(TextRun {
            content,
            ..plain.clone()
        });
    }
    let mut slots = vec![SlotValue::Glyphs("Ef"), SlotValue::Glyphs("S")];
    assert_eq!(kinds(&rich, &slots, &kind), [TemplateType::Skill]);
    let marks = Marks {
        kind_of: &kind,
        type_text: &[vec!['S', ':'], Vec::new()],
        base: [1, 2, 3, 0xff],
        client: true,
        open_links: true,
    };
    let anchors = link(&mut rich, &mut slots, &marks);
    let shown: Vec<(String, Option<u16>)> = rich
        .runs
        .iter()
        .map(|r| (run_text(r, &slots).into_owned(), r.style.anchor))
        .collect();
    let want = [
        ("Ab [Cd]", Some(0)),
        (": My skills are ", None),
        ("[S:", Some(1)),
        ("Ef", Some(2)),
        ("'s Build", Some(2)),
        ("]", Some(3)),
        (" now", None),
    ];
    assert_eq!(shown, want.map(|(s, a)| (s.to_owned(), a)));
    assert_eq!(anchors.len(), 3);
    for l in &anchors {
        let t = l.template.as_ref().expect("a template");
        assert_eq!((t.name(), t.code()), ("Ef's Build", "S"));
    }
}

/// Before the skill tables an equipment code still decodes; GWToolbox's
/// `[url;url]` code never does. All and Trade take no links. **Fails if**
/// the empty tables decode a skill bar or All lines get links.
#[test]
fn equipment_codes_decode_without_tables_and_all_and_trade_take_none() {
    assert_eq!(kind_of("PkJA", None), Some(TemplateType::Equipment));
    assert_eq!(kind_of("OgkjYxXYpS8Weh/GDZ8G0GbGCAA", None), None);
    assert_eq!(kind_of("https://a.invalid", None), None);
    assert!(!channel_links(CommType::All));
    assert!(!channel_links(CommType::Trade));
    assert!(channel_links(CommType::Guild));
    assert!(channel_links(CommType::Group));
}
