//! the rich text control markup: the tag language the client renders on top of resolved
//! text.
//!
//! [`parse`] takes a string as UTF-16 code units. It returns [`Span`]s, which
//! are ranges into that input carrying the [`SpanStyle`] the open tags give
//! them, plus the anchors and image tags. It reports what the markup says and
//! nothing more. Tag-to-style *precedence* belongs to the consumer
//! (`resolve_run`).
//!
//! # PERSONAL DATA: MUST NOT log
//!
//! Through `eden-client` this parser sees authored templates only.
//! It is still general: chat is markup too and may be parsed later, and chat
//! is personal data.
//! **Nothing here names `tracing`**: no call takes the input or a span, and
//! none takes a count or a length of either. Eden reports nothing. A test,
//! `tests::the_module_never_names_tracing`, greps this file to keep it that
//! way.
//!
//! # How the client scans
//!
//! - **Tag and parameter names match by case-insensitive PREFIX; the first
//!   table entry wins.**
//!   - Each entry is compared over its own length, in table order.
//!   - So `<brx` is tried before `<br`, which is tried before `<b`. The
//!     order is load-bearing.
//!   - **`<bogus>` is `<b` with an invalid parameter `ogus`**, `</bogus>`
//!     closes a `<b`, and `<B>` is `<b>`. Case folding is ASCII only.
//! - **An unknown tag is skipped up to its `>`.** If there is no `>`, it is
//!   skipped to the end of the string, so `a < b` renders `a ` and the rest is
//!   gone.
//! - **A tag with no `>` still applies**: its parameter list ends at the end of
//!   the string.
//! - **Parameters:**
//!   - Separators are space and `0x09..=0x0D`.
//!   - An unknown name, or a value that fails to convert, skips to the next
//!     separator or `>`.
//!   - **A duplicate is ignored (first wins), and its value is then re-read as
//!     a parameter name.**
//!   - `text=` reads up to `>`, so it swallows spaces.
//!   - A coordinate list that ends in `>` consumes that `>`, and the parameter
//!     list carries on into the text after it.
//!   - `@Name` skips a leading space or `>` before the name.
//! - **Closes:** a close removes the **nearest open tag with the same id**,
//!   not everything above it. An unmatched close is ignored, and an unclosed
//!   tag lasts to the end of the string.
//! - **Resolving the open tags:** scalars (colour, font, anchor) are
//!   last-writer-wins, flags OR together, and indent counts. A close
//!   always removes the topmost entry *of its own id*, so that multiset is
//!   exactly one stack per id, which is how it is held here. A property test
//!   checks this.
//! - **Anchors:** a nested `<a>` inherits colour and hover from the enclosing
//!   one. `color=` without `hoverColor=` sets hover to the colour plus `0x1E`
//!   per RGB channel, saturating.
//! - **Quote:** `<quote>` makes the rest of the string literal, and
//!   `<quote=N>` makes the next `N` units literal. A `<quote=…>` whose value
//!   fails to parse behaves as the no-value form.
//! - A NUL (`0x0000`) ends the string.
//! - A `\n` (`0x000A`) stays in the text. A line ends after a text run that ends
//!   in one, so it belongs to line layout.
//!
//! # Deliberate divergences
//!
//! - **[`MAX_NESTING_DEPTH`].** Retail has no depth cap. An opening tag
//!   past the cap is emitted as literal text. So is an `<a>` past the
//!   `u16` anchor index. No authored string comes near either.
//! - **The quote budget.** `<quote=N>` counts down by the units *emitted*.
//!   This pass does no line wrap, so a wrap never costs budget.
//! - **`$Name` does not resolve.** It names a text style Eden does not hold.
//!   A `<c=$Name>` has colour `None`. Any other `$Name` counts as an unknown
//!   name.
//!
//! # Untrusted input
//!
//! - **Minimum valid input:** the empty slice, which yields no spans. Every
//!   `u16` sequence is valid input. `parse` is total: malformed markup is
//!   skipped exactly as retail skips it.
//! - **Maximum allocation:** linear in the input, and nothing is copied.
//!   - Spans, anchors and images hold ranges into the input.
//!   - Each span, anchor and image is pushed only after the forward cursor has
//!     consumed at least one input unit. The one exception is a break-only
//!     span, which follows a tag of at least two units.
//!   - The open-tag stacks hold at most [`MAX_NESTING_DEPTH`] entries.
//!   - No allocation is sized from a value read out of the input, and there
//!     is no recursion.
//! - **Truncation, unknown version, invalid offset:** there is no header,
//!   version or offset. A truncated tag applies with the parameters read so
//!   far. A read past the end sees NUL, which ends every scan, so no read goes
//!   out of bounds.

use core::ops::Range;

/// Maximum simultaneously open tags. **A deliberate incompatibility**: retail
/// has no cap. Deeper opens are literal text.
pub const MAX_NESTING_DEPTH: usize = 32;

/// `<b>`: bold.
pub const BOLD: u32 = 0x001;
/// `<s>`: strike-through.
pub const STRIKE: u32 = 0x080;
/// `<u>`: underline.
pub const UNDERLINE: u32 = 0x100;

/// An anchor's colour when no `color=` applies: the default link colour.
pub const ANCHOR_COLOUR: u32 = 0xFF64_BEEB;
/// An anchor's hover colour when neither `hoverColor=` nor `color=` applies.
pub const ANCHOR_HOVER: u32 = 0xFF78_D2FF;

/// The colour a bare `<c>`, or a `<c=…>` that fails to convert, puts over the
/// enclosing one. Its alpha is `0xFF`, so it draws white; only alpha 0 falls
/// back to the style colour.
pub const NO_VALUE: u32 = u32::MAX;

/// Units of a `text=` value retail keeps: 127.
const TEXT_PARAM_MAX_UNITS: usize = 0x80 - 1;

/// Units of an `@Name` token retail keeps: 79.
const NAME_TOKEN_MAX_UNITS: usize = 0x50 - 1;

const NUL: u16 = 0x0000;
const SPACE: u16 = 0x0020;
const HASH: u16 = 0x0023;
const DOLLAR: u16 = 0x0024;
const LPAREN: u16 = 0x0028;
const RPAREN: u16 = 0x0029;
const COMMA: u16 = 0x002C;
const ZERO: u16 = 0x0030;
const LT: u16 = 0x003C;
const GT: u16 = 0x003E;
const AT: u16 = 0x0040;
const LOWER_X: u16 = 0x0078;

/// The eighteen `@Name` colours, as `0xAARRGGBB`. The names are what
/// the archive strings' markup uses. `ItemDull`, `ItemCustom` and `SkillDull` are
/// all "dimmed".
pub const NAMED_COLOURS: [(&str, u32); 18] = [
    ("CinName", 0xffff_d373),
    ("ItemCommon", 0xffff_ffff),
    ("ItemEnhance", 0xffa0_f5f8),
    ("ItemUncommon", 0xffb3_8aec),
    ("ItemRare", 0xffff_d24f),
    ("ItemUnique", 0xff00_ff00),
    ("ItemUniquePvp", 0xffed_1c24),
    ("ItemDull", 0xffa0_a0a0),
    ("ItemBasic", 0xffff_ffff),
    ("ItemBonus", 0xffa0_f5f8),
    ("ItemAssign", 0xff6c_c16d),
    ("ItemCustom", 0xffa0_a0a0),
    ("ItemRestrict", 0xfff6_7d4d),
    ("ItemSell", 0xffff_ff00),
    ("Label", 0xffff_eab8),
    ("Quest", 0xff00_ff00),
    ("SkillDull", 0xffa0_a0a0),
    ("Warning", 0xffed_0002),
];

/// The named colour for `name`, given without the `@` sigil.
///
/// An exact match, ASCII case-insensitive.
pub fn named_colour(name: &[u16]) -> Option<u32> {
    Palette::CLIENT.named(name)
}

/// The `@Name` colours a parse answers, in [`NAMED_COLOURS`]' order
/// ([`parse_with`], [`parse_template_with`]): the client's
/// ([`Palette::CLIENT`]) unless the caller hands another
/// (GWToolbox's `chat_token_colors`, `ChatSettings.cpp` 33-52,
/// which its colour-label hook (95-107) answers). A value,
/// not process state: each parse says which palette it reads.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub struct Palette(pub [u32; NAMED_COLOURS.len()]);

impl Palette {
    /// The client's table.
    pub const CLIENT: Self = Self(client_palette());

    /// The colour for `name`, given without the `@` sigil: an exact match,
    /// ASCII case-insensitive, as [`named_colour`].
    #[must_use]
    pub fn named(&self, name: &[u16]) -> Option<u32> {
        NAMED_COLOURS
            .iter()
            .zip(&self.0)
            .find_map(|(&(key, _), &argb)| {
                let equal = key.len() == name.len()
                    && key
                        .bytes()
                        .zip(name)
                        .all(|(k, &u)| fold(u16::from(k)) == fold(u));
                equal.then_some(argb)
            })
    }
}

impl Default for Palette {
    fn default() -> Self {
        Self::CLIENT
    }
}

/// [`NAMED_COLOURS`]' colours as a [`Palette`]'s array.
#[expect(
    clippy::indexing_slicing,
    clippy::arithmetic_side_effects,
    reason = "i < NAMED_COLOURS.len() == out.len(); const-evaluated only (Palette::CLIENT)"
)]
const fn client_palette() -> [u32; NAMED_COLOURS.len()] {
    let mut out = [0; NAMED_COLOURS.len()];
    let mut i = 0;
    while i < NAMED_COLOURS.len() {
        out[i] = NAMED_COLOURS[i].1;
        i += 1;
    }
    out
}

/// What the open tags say about a span.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Default)]
pub struct SpanStyle {
    /// The innermost `<c=…>`, as `0xAARRGGBB`.
    /// - `#RRGGBB` gives alpha `FF`; `0xRRGGBB` gives alpha `00`, meaning
    ///   fall back to the style colour.
    /// - A bare `<c>`, or one whose value fails, gives [`NO_VALUE`].
    /// - `@Name` gives the named colour; a decimal is taken as written.
    /// - `$Name` gives `None`.
    pub colour: Option<u32>,
    /// [`BOLD`] | [`STRIKE`] | [`UNDERLINE`], accumulated across open tags.
    pub flags: u32,
    /// The innermost `<font=N>`: a text-style row, never a size. A bare
    /// `<font>` is `None`, which overrides an outer `<font=N>`.
    pub font_slot: Option<u32>,
    /// The innermost open `<a>`, as an index into [`Markup::anchors`].
    pub anchor: Option<u16>,
}

/// The break a span starts with.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Default)]
pub enum Break {
    /// No break.
    #[default]
    None,
    /// `<br>`: one line.
    Line,
    /// `<brx>`: one and a half lines.
    LineAndHalf,
    /// `<p>`: two lines.
    Paragraph,
}

/// A run of text, as a range into the parsed units.
///
/// `units` is empty only for a span that carries a break or a bullet with no
/// text after it.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Span {
    /// The units this span covers, as indices into the input.
    pub units: Range<usize>,
    /// What the open tags say.
    pub style: SpanStyle,
    /// The break before this span.
    pub break_before: Break,
    /// The number of open `<indent>` and `<li>` tags. The offset is
    /// `indent × 3 × base line height`.
    pub indent: u8,
    /// Marks the first span of an `<li>`. The bullet is drawn on a new
    /// line (`break_before` is then at least [`Break::Line`]) in the style in
    /// force *before* the `<li>`.
    pub bullet: bool,
}

/// One `<a>`, with retail's resolution applied.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct AnchorSpec {
    /// Resolved in this order: `color=`; else the enclosing `<a>`'s colour;
    /// else [`ANCHOR_COLOUR`].
    pub colour: u32,
    /// Resolved in this order: `hoverColor=`; else `color=` plus `0x1E` per
    /// RGB channel, saturating; else the enclosing `<a>`'s hover; else
    /// [`ANCHOR_HOVER`].
    pub hover: u32,
    /// The anonymous `=` value as written.
    pub target: Option<Range<usize>>,
    /// The `text=` value, cut to retail's 127 units. It is empty for
    /// `text=>`.
    pub text: Option<Range<usize>>,
}

/// One `<img>`: parsed, never drawn (the client draws none).
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct ImageSpec {
    /// The tag sits before `spans[at_span]`.
    pub at_span: usize,
    /// `fileId=`: an archive file id. It is never loaded here.
    pub file_id: Option<u32>,
    /// `size=(w, h)`: image geometry, never a text size.
    pub size: Option<[u32; 2]>,
    /// `artSize=(w, h)`.
    pub art_size: Option<[u32; 2]>,
    /// `viewPos=(x, y)`.
    pub view_pos: Option<[u32; 2]>,
    /// `viewSize=(w, h)`.
    pub view_size: Option<[u32; 2]>,
    /// `halign=`: `center` = 1, `left` = 2, `right` = 3.
    pub halign: Option<u8>,
    /// `consumeV=`, non-zero.
    pub consume_v: Option<bool>,
}

/// Parsed markup.
#[derive(Clone, Debug, PartialEq, Eq, Default)]
pub struct Markup {
    /// The spans, in string order.
    pub spans: Vec<Span>,
    /// Every `<a>` opened, in order. [`SpanStyle::anchor`] indexes this.
    pub anchors: Vec<AnchorSpec>,
    /// Every `<img>`, in order.
    pub images: Vec<ImageSpec>,
}

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
enum Tag {
    Br,
    Brx,
    Img,
    P,
    Quote,
    A,
    B,
    C,
    Font,
    Indent,
    Li,
    U,
    S,
}

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
enum Form {
    Void,
    Open,
    Close,
}

/// The tags, in matching order: the order is what makes `<brx` win over `<br`
/// over `<b`.
const TAGS: [(&[u8], (Tag, Form)); 21] = [
    (b"<brx", (Tag::Brx, Form::Void)),
    (b"<br", (Tag::Br, Form::Void)),
    (b"<img", (Tag::Img, Form::Void)),
    (b"<p", (Tag::P, Form::Void)),
    (b"<quote", (Tag::Quote, Form::Void)),
    (b"<a", (Tag::A, Form::Open)),
    (b"</a", (Tag::A, Form::Close)),
    (b"<b", (Tag::B, Form::Open)),
    (b"</b", (Tag::B, Form::Close)),
    (b"<c", (Tag::C, Form::Open)),
    (b"</c", (Tag::C, Form::Close)),
    (b"<font", (Tag::Font, Form::Open)),
    (b"</font", (Tag::Font, Form::Close)),
    (b"<indent", (Tag::Indent, Form::Open)),
    (b"</indent", (Tag::Indent, Form::Close)),
    (b"<li", (Tag::Li, Form::Open)),
    (b"</li", (Tag::Li, Form::Close)),
    (b"<u", (Tag::U, Form::Open)),
    (b"</u", (Tag::U, Form::Close)),
    (b"<s", (Tag::S, Form::Open)),
    (b"</s", (Tag::S, Form::Close)),
];

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
enum ParamId {
    Halign,
    ArtSize,
    ConsumeV,
    FileId,
    Color,
    Size,
    HoverColor,
    TextFlow,
    ViewPos,
    ViewSize,
    Value,
    Text,
}

/// The parameter names, in matching order. `=` is the anonymous value.
const PARAMS: [(&[u8], ParamId); 12] = [
    (b"halign=", ParamId::Halign),
    (b"artSize=", ParamId::ArtSize),
    (b"consumeV=", ParamId::ConsumeV),
    (b"fileId=", ParamId::FileId),
    (b"color=", ParamId::Color),
    (b"size=", ParamId::Size),
    (b"hoverColor=", ParamId::HoverColor),
    (b"textFlow=", ParamId::TextFlow),
    (b"viewPos=", ParamId::ViewPos),
    (b"viewSize=", ParamId::ViewSize),
    (b"=", ParamId::Value),
    (b"text=", ParamId::Text),
];

/// The `halign=` names and their values.
const ALIGNS: [(&[u8], u8); 3] = [(b"center", 1), (b"left", 2), (b"right", 3)];

/// One tag's parameter block. `None` means the parameter was absent or
/// failed to convert.
#[derive(Clone, Debug, Default)]
struct Params {
    halign: Option<u8>,
    art_size: Option<[u32; 2]>,
    consume_v: Option<u32>,
    file_id: Option<u32>,
    color: Option<u32>,
    size: Option<[u32; 2]>,
    hover_color: Option<u32>,
    text_flow: Option<u32>,
    view_pos: Option<[u32; 2]>,
    view_size: Option<[u32; 2]>,
    value: Option<(u32, Range<usize>)>,
    /// The last `=` attempted was spelt `$Name`.
    value_is_style_name: bool,
    text: Option<Range<usize>>,
}

impl Params {
    fn has(&self, id: ParamId) -> bool {
        match id {
            ParamId::Halign => self.halign.is_some(),
            ParamId::ArtSize => self.art_size.is_some(),
            ParamId::ConsumeV => self.consume_v.is_some(),
            ParamId::FileId => self.file_id.is_some(),
            ParamId::Color => self.color.is_some(),
            ParamId::Size => self.size.is_some(),
            ParamId::HoverColor => self.hover_color.is_some(),
            ParamId::TextFlow => self.text_flow.is_some(),
            ParamId::ViewPos => self.view_pos.is_some(),
            ParamId::ViewSize => self.view_size.is_some(),
            ParamId::Value => self.value.is_some(),
            ParamId::Text => self.text.is_some(),
        }
    }

    fn value(&self) -> Option<u32> {
        self.value.as_ref().map(|(value, _)| *value)
    }
}

/// Parses `units` as the rich text control markup. This is total and never fails.
pub fn parse(units: &[u16]) -> Markup {
    parse_with(units, &Palette::CLIENT)
}

/// [`parse`] with `palette`'s `@Name` colours.
pub fn parse_with(units: &[u16], palette: &Palette) -> Markup {
    scan(units, false, palette).0
}

/// Marks a parameter slot in a template for [`parse_template`]. It is
/// `U+FFFF`, a Unicode noncharacter, and authored text must not contain it
/// (the bridge rejects it). [`parse`] treats it as an ordinary character.
pub const SLOT_MARKER: u16 = 0xFFFF;

/// A template parsed with its parameter slots split out.
#[derive(Clone, Debug, PartialEq, Eq, Default)]
pub struct TemplateMarkup {
    /// The parse. Each slot is a span of its own that covers exactly its
    /// marker unit. That span carries the style, indent, break and bullet in
    /// force at that point, and is never merged with its neighbours.
    pub markup: Markup,
    /// The indices into `markup.spans` of the markers in the text, in order.
    /// One that a tag consumed (in its parameters, in the skip after an
    /// unknown or unclosed `<`) or that follows a NUL has none: as the
    /// characters in its place, it is not drawn.
    pub slots: Vec<usize>,
}

/// Parses an authored template in which each parameter slot is one
/// [`SLOT_MARKER`] unit.
///
/// The template is parsed and the substituted
/// text never is. A slot takes the style open at its position, so a name
/// substituted inside `<c=…>` is drawn in that colour. The caller fills the
/// slot with a literal run. A marker inside a `<quote=N>` span is still a slot,
/// and counts as one unit of the budget.
pub fn parse_template(units: &[u16]) -> TemplateMarkup {
    parse_template_with(units, &Palette::CLIENT)
}

/// [`parse_template`] with `palette`'s `@Name` colours.
pub fn parse_template_with(units: &[u16], palette: &Palette) -> TemplateMarkup {
    let (markup, slots) = scan(units, true, palette);
    TemplateMarkup { markup, slots }
}

/// The scan behind [`parse`] and [`parse_template`]. It returns the markup and,
/// when slots are split out, the span index of each slot.
fn scan(units: &[u16], slot_mode: bool, palette: &Palette) -> (Markup, Vec<usize>) {
    let end = units.iter().position(|&u| u == NUL).unwrap_or(units.len());
    let mut parser = Parser {
        palette,
        slot_mode,
        slot_spans: Vec::new(),
        units: units.get(..end).unwrap_or(units),
        out: Markup::default(),
        budget: 0,
        colours: Vec::new(),
        fonts: Vec::new(),
        open_anchors: Vec::new(),
        bold: 0,
        underline: 0,
        strike: 0,
        indents: 0,
        list_items: 0,
        open: 0,
        pending_break: Break::None,
        pending_bullet: false,
    };
    parser.run();
    (parser.out, parser.slot_spans)
}

/// The ASCII-only case fold the name comparison applies.
fn fold(unit: u16) -> u16 {
    if (0x41..=0x5A).contains(&unit) {
        unit | 0x20
    } else {
        unit
    }
}

fn is_separator(unit: u16) -> bool {
    unit == SPACE || (0x09..=0x0D).contains(&unit)
}

fn digit(unit: u16, radix: u32) -> Option<u32> {
    char::from_u32(u32::from(unit)).and_then(|c| c.to_digit(radix))
}

/// The hover colour for a `color=` given without `hoverColor=`: `+0x1E` on
/// each RGB channel, saturating, with alpha kept.
fn brighten(argb: u32) -> u32 {
    let [b, g, r, a] = argb.to_le_bytes();
    let up = |channel: u8| channel.saturating_add(0x1E);
    u32::from_le_bytes([up(b), up(g), up(r), a])
}

struct Parser<'a> {
    /// The `@Name` colours this parse answers.
    palette: &'a Palette,
    /// Whether [`SLOT_MARKER`] in text is a slot ([`parse_template`]) or a
    /// character ([`parse`]).
    slot_mode: bool,
    /// The index of each slot span in `out.spans`.
    slot_spans: Vec<usize>,
    units: &'a [u16],
    out: Markup,
    /// The `<quote` literal budget; `u32::MAX` means the rest of the string.
    budget: u32,
    colours: Vec<Option<u32>>,
    fonts: Vec<Option<u32>>,
    open_anchors: Vec<u16>,
    bold: u32,
    underline: u32,
    strike: u32,
    indents: u32,
    list_items: u32,
    /// The number of open tags of every kind, checked against
    /// [`MAX_NESTING_DEPTH`].
    open: usize,
    pending_break: Break,
    pending_bullet: bool,
}

impl Parser<'_> {
    /// The unit at `at`, or NUL past the end, where the string stops.
    fn unit(&self, at: usize) -> u16 {
        self.units.get(at).copied().unwrap_or(NUL)
    }

    fn style(&self) -> SpanStyle {
        let mut flags = 0;
        if self.bold > 0 {
            flags |= BOLD;
        }
        if self.strike > 0 {
            flags |= STRIKE;
        }
        if self.underline > 0 {
            flags |= UNDERLINE;
        }
        SpanStyle {
            colour: self.colours.last().copied().flatten(),
            flags,
            font_slot: self.fonts.last().copied().flatten(),
            anchor: self.open_anchors.last().copied(),
        }
    }

    fn indent(&self) -> u8 {
        u8::try_from(self.indents.saturating_add(self.list_items)).unwrap_or(u8::MAX)
    }

    /// Returns the first entry of `table` whose key is a case-insensitive
    /// prefix of the input at `at`, with the position after
    /// the key.
    fn lookup_prefix<T: Copy>(&self, at: usize, table: &[(&[u8], T)]) -> Option<(T, usize)> {
        table.iter().find_map(|&(key, value)| {
            let matches = key
                .iter()
                .enumerate()
                .all(|(i, &k)| fold(self.unit(at.saturating_add(i))) == fold(u16::from(k)));
            matches.then(|| (value, at.saturating_add(key.len())))
        })
    }

    /// Reads one token: skips leading delimiters, then reads to the next
    /// delimiter or NUL. The result is the end position and the kept part,
    /// at most `keep` units, or `None` when it read nothing.
    fn token(
        &self,
        mut at: usize,
        delimiters: &[u16],
        keep: usize,
    ) -> (usize, Option<Range<usize>>) {
        while self.unit(at) != NUL && delimiters.contains(&self.unit(at)) {
            at = at.saturating_add(1);
        }
        let start = at;
        while self.unit(at) != NUL && !delimiters.contains(&self.unit(at)) {
            at = at.saturating_add(1);
        }
        let kept = start..at.min(start.saturating_add(keep));
        (at, (!kept.is_empty()).then_some(kept))
    }

    fn run(&mut self) {
        let len = self.units.len();
        let mut pos = 0usize;
        while pos < len {
            if self.slot_mode && self.unit(pos) == SLOT_MARKER {
                self.slot(pos);
                self.budget = self.budget.saturating_sub(1);
                pos = pos.saturating_add(1);
            } else if self.budget != 0 {
                let rest = len.saturating_sub(pos);
                let run = rest.min(usize::try_from(self.budget).unwrap_or(usize::MAX));
                let end = self.text_end(pos, pos.saturating_add(run), false);
                self.budget = self
                    .budget
                    .saturating_sub(u32::try_from(end.saturating_sub(pos)).unwrap_or(u32::MAX));
                self.text(pos..end);
                pos = end;
            } else if self.unit(pos) == LT {
                pos = self.tag(pos);
            } else {
                let end = self.text_end(pos, len, true);
                self.text(pos..end);
                pos = end;
            }
        }
        self.flush_pending(len);
    }

    /// Where a text run starting at `pos` ends, at or before `limit`: at the
    /// next slot marker in slot mode, and at the next `<` when `at_tag`.
    fn text_end(&self, pos: usize, limit: usize, at_tag: bool) -> usize {
        self.units
            .get(pos..limit)
            .and_then(|run| {
                run.iter()
                    .position(|&u| (at_tag && u == LT) || (self.slot_mode && u == SLOT_MARKER))
            })
            .map_or(limit, |offset| pos.saturating_add(offset))
    }

    /// Emits the slot at `at` as a span of its own covering the marker.
    fn slot(&mut self, at: usize) {
        self.slot_spans.push(self.out.spans.len());
        self.out.spans.push(Span {
            units: at..at.saturating_add(1),
            style: self.style(),
            break_before: core::mem::take(&mut self.pending_break),
            indent: self.indent(),
            bullet: core::mem::take(&mut self.pending_bullet),
        });
    }

    /// Emits a span. It merges into the previous span when the ranges touch,
    /// the style and indent match, no break or bullet is pending, and no image
    /// sits between the two.
    fn text(&mut self, units: Range<usize>) {
        let style = self.style();
        let indent = self.indent();
        let pending = self.pending_break != Break::None || self.pending_bullet;
        if units.is_empty() && !pending {
            return;
        }
        let spans = self.out.spans.len();
        let image_between = self.out.images.last().is_some_and(|i| i.at_span == spans);
        let after_slot = spans
            .checked_sub(1)
            .is_some_and(|last| self.slot_spans.last() == Some(&last));
        if !pending
            && !image_between
            && !after_slot
            && let Some(last) = self.out.spans.last_mut()
            && last.units.end == units.start
            && last.style == style
            && last.indent == indent
        {
            last.units.end = units.end;
            return;
        }
        self.out.spans.push(Span {
            units,
            style,
            break_before: core::mem::take(&mut self.pending_break),
            indent,
            bullet: core::mem::take(&mut self.pending_bullet),
        });
    }

    /// Emits a pending break or bullet as an empty span at `at`.
    fn flush_pending(&mut self, at: usize) {
        self.text(at..at);
    }

    fn line_break(&mut self, kind: Break, at: usize) {
        self.flush_pending(at);
        self.pending_break = kind;
    }

    /// Handles the tag at `at` (a `<`) and returns the position after it.
    fn tag(&mut self, at: usize) -> usize {
        let found = self.lookup_prefix(at, &TAGS);
        let mut pos = if let Some((_, after)) = found {
            after
        } else {
            // No tag matched: skip to `>` or NUL. Nothing applies.
            let mut p = at;
            while self.unit(p) != NUL && self.unit(p) != GT {
                p = p.saturating_add(1);
            }
            p
        };
        let params;
        (pos, params) = self.params(pos);
        if self.unit(pos) == GT {
            pos = pos.saturating_add(1);
        }
        if let Some(((tag, form), _)) = found {
            match form {
                Form::Void => self.void(tag, &params, pos),
                Form::Open => self.open(tag, params, at..pos),
                Form::Close => self.close(tag),
            }
        }
        pos
    }

    fn void(&mut self, tag: Tag, params: &Params, at: usize) {
        match tag {
            Tag::Br => self.line_break(Break::Line, at),
            Tag::Brx => self.line_break(Break::LineAndHalf, at),
            Tag::P => self.line_break(Break::Paragraph, at),
            Tag::Img => {
                self.flush_pending(at);
                self.out.images.push(ImageSpec {
                    at_span: self.out.spans.len(),
                    file_id: params.file_id,
                    size: params.size,
                    art_size: params.art_size,
                    view_pos: params.view_pos,
                    view_size: params.view_size,
                    halign: params.halign,
                    consume_v: params.consume_v.map(|v| v != 0),
                });
            }
            Tag::Quote => self.budget = params.value().unwrap_or(NO_VALUE),
            Tag::A | Tag::B | Tag::C | Tag::Font | Tag::Indent | Tag::Li | Tag::U | Tag::S => {}
        }
    }

    fn open(&mut self, tag: Tag, params: Params, units: Range<usize>) {
        let anchor_index = u16::try_from(self.out.anchors.len()).ok();
        if self.open >= MAX_NESTING_DEPTH || (tag == Tag::A && anchor_index.is_none()) {
            // Past Eden's cap: the tag's characters are text.
            self.text(units);
            return;
        }
        self.open = self.open.saturating_add(1);
        match tag {
            Tag::A => {
                let enclosing = self
                    .open_anchors
                    .last()
                    .and_then(|&i| self.out.anchors.get(usize::from(i)));
                let mut colour = enclosing.map_or(ANCHOR_COLOUR, |a| a.colour);
                let mut hover = enclosing.map_or(ANCHOR_HOVER, |a| a.hover);
                if let Some(c) = params.color {
                    colour = c;
                    hover = brighten(c);
                }
                if let Some(h) = params.hover_color {
                    hover = h;
                }
                if let Some(index) = anchor_index {
                    self.open_anchors.push(index);
                }
                self.out.anchors.push(AnchorSpec {
                    colour,
                    hover,
                    target: params.value.map(|(_, range)| range),
                    text: params.text,
                });
            }
            Tag::B => self.bold = self.bold.saturating_add(1),
            Tag::C => {
                let colour = match params.value() {
                    Some(value) => Some(value),
                    None if params.value_is_style_name => None,
                    None => Some(NO_VALUE),
                };
                self.colours.push(colour);
            }
            Tag::Font => self
                .fonts
                .push(params.value().filter(|&slot| slot != NO_VALUE)),
            Tag::Indent => self.indents = self.indents.saturating_add(1),
            Tag::Li => {
                self.line_break(Break::Line, units.end);
                self.pending_bullet = true;
                self.list_items = self.list_items.saturating_add(1);
            }
            Tag::U => self.underline = self.underline.saturating_add(1),
            Tag::S => self.strike = self.strike.saturating_add(1),
            Tag::Br | Tag::Brx | Tag::Img | Tag::P | Tag::Quote => {}
        }
    }

    /// Removes the nearest open tag with this id. The close is ignored when
    /// no such tag is open.
    fn close(&mut self, tag: Tag) {
        fn pop_count(count: &mut u32) -> bool {
            let open = *count > 0;
            *count = count.saturating_sub(1);
            open
        }
        let removed = match tag {
            Tag::A => self.open_anchors.pop().is_some(),
            Tag::B => pop_count(&mut self.bold),
            Tag::C => self.colours.pop().is_some(),
            Tag::Font => self.fonts.pop().is_some(),
            Tag::Indent => pop_count(&mut self.indents),
            Tag::Li => pop_count(&mut self.list_items),
            Tag::U => pop_count(&mut self.underline),
            Tag::S => pop_count(&mut self.strike),
            Tag::Br | Tag::Brx | Tag::Img | Tag::P | Tag::Quote => false,
        };
        if removed {
            self.open = self.open.saturating_sub(1);
        }
    }

    /// Reads parameters until `>` or NUL and returns the position of that
    /// terminator.
    fn params(&mut self, mut pos: usize) -> (usize, Params) {
        let mut params = Params::default();
        loop {
            let unit = self.unit(pos);
            if unit == NUL || unit == GT {
                return (pos, params);
            }
            let before = pos;
            while is_separator(self.unit(pos)) {
                pos = pos.saturating_add(1);
            }
            match self.lookup_prefix(pos, &PARAMS) {
                None => pos = self.skip_to_separator(pos),
                Some((id, after)) => {
                    pos = after;
                    // A duplicate: first wins, and the cursor stays after the
                    // name, so its value is re-read as a parameter name.
                    if !params.has(id) {
                        pos = match self.convert(id, pos, &mut params) {
                            Some(next) => next,
                            None => self.skip_to_separator(pos),
                        };
                    }
                }
            }
            if pos == before && self.unit(pos) != NUL && self.unit(pos) != GT {
                // Every arm above advances or stops at a terminator, so this
                // cannot happen. It stays so a future edit cannot turn a stall
                // into a hang.
                pos = pos.saturating_add(1);
            }
        }
    }

    fn skip_to_separator(&self, mut pos: usize) -> usize {
        loop {
            let unit = self.unit(pos);
            if unit == NUL || unit == GT || is_separator(unit) {
                return pos;
            }
            pos = pos.saturating_add(1);
        }
    }

    /// Converts one parameter value at `pos`. Returns the position after it,
    /// or `None` on failure.
    fn convert(&self, id: ParamId, pos: usize, params: &mut Params) -> Option<usize> {
        match id {
            ParamId::Halign => {
                let (align, next) = self.lookup_prefix(pos, &ALIGNS)?;
                params.halign = Some(align);
                Some(next)
            }
            ParamId::Value => {
                params.value_is_style_name = self.unit(pos) == DOLLAR;
                let (next, value) = self.unsigned(pos)?;
                params.value = Some((value, pos..next));
                Some(next)
            }
            ParamId::Color
            | ParamId::HoverColor
            | ParamId::ConsumeV
            | ParamId::FileId
            | ParamId::TextFlow => {
                let (next, value) = self.unsigned(pos)?;
                let slot = match id {
                    ParamId::Color => &mut params.color,
                    ParamId::HoverColor => &mut params.hover_color,
                    ParamId::ConsumeV => &mut params.consume_v,
                    ParamId::FileId => &mut params.file_id,
                    _ => &mut params.text_flow,
                };
                *slot = Some(value);
                Some(next)
            }
            ParamId::ArtSize | ParamId::Size | ParamId::ViewPos | ParamId::ViewSize => {
                let (next, value) = self.coordinates(pos)?;
                let slot = match id {
                    ParamId::ArtSize => &mut params.art_size,
                    ParamId::Size => &mut params.size,
                    ParamId::ViewPos => &mut params.view_pos,
                    _ => &mut params.view_size,
                };
                *slot = Some(value);
                Some(next)
            }
            ParamId::Text => {
                if self.unit(pos) == GT {
                    params.text = Some(pos..pos);
                    return Some(pos);
                }
                let (next, text) = self.token(pos, &[GT], TEXT_PARAM_MAX_UNITS);
                params.text = Some(text?);
                Some(next)
            }
        }
    }

    /// Reads an unsigned value in one of five forms: `#RRGGBB`, `@Name`,
    /// `$Name`, `0x…` and decimal. `$Name` always fails here because Eden holds
    /// no named styles.
    fn unsigned(&self, pos: usize) -> Option<(usize, u32)> {
        match self.unit(pos) {
            HASH => {
                let mut value = 0xFFu32;
                let mut p = pos.saturating_add(1);
                for _ in 0..6 {
                    value = value
                        .wrapping_mul(16)
                        .wrapping_add(digit(self.unit(p), 16)?);
                    p = p.saturating_add(1);
                }
                Some((p, value))
            }
            AT => {
                let (next, name) =
                    self.token(pos.saturating_add(1), &[SPACE, GT], NAME_TOKEN_MAX_UNITS);
                let argb = self.palette.named(self.units.get(name?)?)?;
                Some((next, argb))
            }
            ZERO if self.unit(pos.saturating_add(1)) == LOWER_X => {
                let mut p = pos.saturating_add(2);
                let mut value = 0u32;
                for _ in 0..8 {
                    let Some(d) = digit(self.unit(p), 16) else {
                        break;
                    };
                    value = value.wrapping_mul(16).wrapping_add(d);
                    p = p.saturating_add(1);
                }
                Some((p, value))
            }
            first if digit(first, 10).is_some() => {
                let mut p = pos;
                let mut value = 0u32;
                while let Some(d) = digit(self.unit(p), 10) {
                    value = value.wrapping_mul(10).wrapping_add(d);
                    p = p.saturating_add(1);
                }
                Some((p, value))
            }
            _ => None,
        }
    }

    /// Reads a two-part coordinate list `(x, y)`, kept as unsigned values. An
    /// ending `)` or `>` is consumed; a NUL is not.
    fn coordinates(&self, pos: usize) -> Option<(usize, [u32; 2])> {
        if self.unit(pos) != LPAREN {
            return None;
        }
        let mut out = [0u32; 2];
        let mut parsed = 0usize;
        let mut p = pos;
        loop {
            // Step past the `(`, a separator, or a `,`.
            p = p.saturating_add(1);
            let unit = self.unit(p);
            if is_separator(unit) {
                continue;
            }
            if unit == NUL || unit == RPAREN || unit == GT {
                // Too few dimensions.
                return None;
            }
            let (next, value) = self.unsigned(p)?;
            if let Some(slot) = out.get_mut(parsed) {
                *slot = value;
            }
            parsed = parsed.saturating_add(1);
            p = next;
            while is_separator(self.unit(p)) {
                p = p.saturating_add(1);
            }
            let unit = self.unit(p);
            if parsed == out.len() {
                return match unit {
                    NUL => Some((p, out)),
                    RPAREN | GT => Some((p.saturating_add(1), out)),
                    // No end after the last dimension.
                    _ => None,
                };
            }
            if unit != COMMA {
                // A `,` was expected.
                return None;
            }
        }
    }
}

#[cfg(test)]
mod tests;
