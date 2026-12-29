//! An `eden_client::setup::machine::Screen` laid out with the
//! client's control set.
//!
//! Four layout families, three of them the client's:
//!
//! | Family | Client builder | Screens |
//! |---|---|---|
//! | option list (the option dialog: header, path box, the text button lines) | the option-list builder | The home screen (exact rects), the welcome screen, the mode screen, Settings (its lines grouped in two columns, OURS) |
//! | choose folder (path box + the buttons) | the choose-folder builder | The import screen, the folders screen, the game-files screen, the data-source screen, the port screen, the download screen, Check / repair data, the acquire-exe screen, the account-folders screen |
//! | error box (`0xF0804040` fill, black frame, white bold text, OK) | the error-box builders | The problem screen |
//! | progress (the repair dialog: size-2 text, `#464646` line) | the progress builder | The pre-flight screen, Starting |
//!
//! **OURS** (no client equivalent; built from the client's controls): the
//! second and third folder boxes and their labels, the check-box rows (a
//! sunken the box draw with a filled centre), the radio rows (a sunken
//! **round** indicator with a dot, so a choice of one no longer looks like a check
//! box; the client has neither), the home screen's warning band above the logo and its
//! footer, the right-aligned button row, the disabled look, and the `"Eden"`
//! header drawn when no game executable gives the logo. Without art, no publisher
//! image is drawn at all.
//!
//! **The disabled look**: Windows' classic etched text, `COLOR_3DHILIGHT`
//! `#FFFFFF` one pixel down and right under `COLOR_GRAYTEXT` `#808080` (the
//! state draw's `DSS_DISABLED`), the look of a disabled button on the classic
//! `#D4D0C8` face these buttons already use. The client draws no disabled state;
//! this is OURS.
//!
//! **Interaction** ([`Interaction`]): the pressed control is drawn with the
//! button's pressed look, and a hovered text button underlines. The client's
//! button has no hover look, so a push button has none here either.

use eden_client::setup::line_edit::LineEdit;
use eden_client::setup::machine::{
    Button, Check, CheckRow, Choice, ChoiceRow, Field, FieldBox, FolderBox, Line, Screen, ScreenId,
    Tone, TypedPath,
};

use super::text::TextPainter;
use super::{Argb, Canvas, Image, LOGICAL_H, LOGICAL_W, Rect, STRIPES, flags, text_flags};

/// The art read from the user's game executable: the 460×136 logo and the
/// 16×16 folder icon, decoded. `None` everywhere when no game executable is
/// available: then the canvas draws the stripes and Eden's text only.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct LauncherArt {
    /// The game logo.
    pub logo: Image,
    /// The folder icon.
    pub folder: Option<Image>,
    /// The 512×84 choose-folder shadows, which older clients drew behind its
    /// path box and buttons ([`layout::BOX_SHADOW`]); `None` when the game
    /// executable has none.
    pub shadows: Option<Image>,
}

/// The colours, from the client's builders unless marked.
pub mod colour {
    use super::Argb;
    /// Dialog text, progress line (the repair dialog, the option dialog header).
    pub const TEXT: Argb = Argb(0xFF46_4646);
    /// Path text, button labels.
    pub const BLACK: Argb = Argb(0xFF00_0000);
    /// Error text.
    pub const WHITE: Argb = Argb(0xFFFF_FFFF);
    /// Button face and the choose-folder path box.
    pub const FACE: Argb = Argb(0xFFD4_D0C8);
    /// The option dialog's path box.
    pub const OPTION_BOX: Argb = Argb(0xFF94_9088);
    /// Every path box's frame.
    pub const BOX_FRAME: Argb = Argb(0xFF40_4040);
    /// The option dialog's red line (its string 2).
    pub const WARNING: Argb = Argb(0xFFCF_0000);
    /// A focused the text button.
    pub const FOCUS_TEXT: Argb = Argb(0xFFE0_E0E0);
    /// The error box.
    pub const ERROR_FILL: Argb = Argb(0xF080_4040);
    /// OURS: a disabled label, Windows' classic `COLOR_GRAYTEXT` (module
    /// docs: drawn etched, over [`DISABLED_HILIGHT`]).
    pub const DISABLED: Argb = Argb(0xFF80_8080);
    /// OURS: the etch under a disabled label, `COLOR_3DHILIGHT`.
    pub const DISABLED_HILIGHT: Argb = Argb(0xFFFF_FFFF);
    /// OURS: selected text's background, Windows'
    /// classic `COLOR_HIGHLIGHT` (the scheme of [`FACE`]).
    pub const HIGHLIGHT: Argb = Argb(0xFF0A_246A);
    /// OURS: selected text, `COLOR_HIGHLIGHTTEXT`.
    pub const HIGHLIGHT_TEXT: Argb = Argb(0xFFFF_FFFF);
}

/// The rects, logical `{l, t, r, b}`; from the client unless marked OURS.
pub mod layout {
    use super::Rect;
    /// The logo's area.
    pub const LOGO_AREA: Rect = Rect::new(28, 50, 488, 186);
    /// Choose folder: the path box (fill + frame).
    pub const FOLDER_BOX: Rect = Rect::new(15, 230, 404, 254);
    /// Choose folder: "Change...".
    pub const CHANGE: Rect = Rect::new(417, 230, 496, 254);
    /// How far a shadow reaches above its box or button.
    pub const SHADOW_ABOVE: u32 = 16;
    /// The shadow of [`FOLDER_BOX`]: parts of the older clients' choose-folder
    /// image, each with where it goes, `y` from [`SHADOW_ABOVE`] over the box.
    ///
    /// OURS: that image lay once behind the page, from 16 px above the box,
    /// and holds three shadows in one: the box's, that of [`CHANGE`] and that
    /// of a second button 28 px under it. Eden's rows differ, so each box and
    /// button takes its own out of it; where two shadows meet in the image,
    /// the part comes from the other control's free side.
    pub const BOX_SHADOW: [(Rect, (u32, u32)); 3] = [
        (Rect::new(0, 0, 404, 56), (0, 0)),
        (Rect::new(496, 0, 512, 28), (404, 0)),
        (Rect::new(496, 56, 512, 84), (404, 28)),
    ];
    /// The shadow of [`CHANGE`], as [`BOX_SHADOW`].
    pub const CHANGE_SHADOW: [(Rect, (u32, u32)); 3] = [
        (Rect::new(0, 0, 15, 28), (402, 0)),
        (Rect::new(417, 0, 512, 28), (417, 0)),
        (Rect::new(402, 56, 512, 84), (402, 28)),
    ];
    /// The option dialog: the header line.
    pub const OPTION_HEADER: Rect = Rect::new(54, 180, 502, 204);
    /// The option dialog: the path box.
    pub const OPTION_BOX: Rect = Rect::new(54, 204, 466, 228);
    /// The option dialog: the folder icon.
    pub const OPTION_ICON: Rect = Rect::new(61, 208, 77, 224);
    /// The option dialog: the path.
    pub const OPTION_PATH: Rect = Rect::new(81, 208, 464, 226);
    /// Install errors: the box.
    pub const ERROR_BOX: Rect = Rect::new(32, 158, 480, 294);
    /// Install errors: OK.
    pub const ERROR_OK: Rect = Rect::new(388, 258, 468, 282);
    /// The repair dialog: the text.
    pub const PROGRESS_TEXT: Rect = Rect::new(80, 298, 404, 326);
    /// The repair dialog: the line.
    pub const PROGRESS: Rect = Rect::new(80, 330, 404, 334);
    /// OURS: the top of the right-aligned button row.
    pub const BUTTON_ROW_T: u32 = 324;
    /// OURS: where form content must end.
    pub const CONTENT_END: u32 = 320;
    /// OURS: where folder rows must end, clear of the button row.
    pub const FOLDERS_END: u32 = BUTTON_ROW_T - 2;
}

const BUTTON_W: u32 = 79;
const BUTTON_H: u32 = 24;
const LINE_H: u32 = 16;
/// A size-0 text line's full height, descenders included.
const FOOTER_LINE_H: u32 = 17;
/// A size-1 text-button row's height at least (the home screen's row pitch): under it the
/// label is cut.
const OPTION_ROW_MIN: u32 = 20;

/// OURS: the Settings screen's rows in named groups — the heading, the column
/// it stands in ([`SETTINGS_COLUMNS`]) and its rows, top to bottom. A row no
/// group names (Advanced..., Back) is a full-width line under them.
const SETTINGS_GROUPS: [(&str, usize, &[Button]); 1] = [(
    "Game data",
    0,
    &[
        Button::GameFiles,
        Button::ChangeFolders,
        Button::ImportEarlier,
    ],
)];
/// The Advanced sub-page's groups, as
/// [`SETTINGS_GROUPS`].
const ADVANCED_GROUPS: [(&str, usize, &[Button]); 2] = [
    (
        "Maintenance",
        0,
        &[Button::ClearCache, Button::ResetSettings],
    ),
    ("Network", 1, &[Button::Servers]),
];
/// The two columns' `(left, right)`.
const SETTINGS_COLUMNS: [(u32, u32); 2] = [(54, 296), (304, 502)];
/// The lines the groups and Back take: the taller column's five, and one.
const SETTINGS_SLOTS: u32 = 6;
/// A Settings line's height at most (the home screen's row pitch).
const SETTINGS_STEP: u32 = 20;

fn line_colour(line: &Line) -> Argb {
    match line.tone {
        Tone::Normal => colour::TEXT,
        Tone::Warning | Tone::Error => colour::WARNING,
    }
}

/// A line's words. Its code stays in the log and on the problem screen's heading.
pub(super) fn line_text(line: &Line) -> String {
    line.text.clone()
}

/// What a press on a drawn control means: the machine's own
/// button, check box or radio choice, so a press is an `Event` without a
/// second layout.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Target {
    /// `Event::Press`.
    Button(Button),
    /// `Event::Toggle`.
    Check(Check),
    /// `Event::Choose`.
    Choice(Choice),
    /// `Event::Focus`: a text field (the Servers screen's).
    Field(Field),
    /// The typed-path prompt's text.
    Typed,
}

/// A control's logical rect, recorded as it is drawn.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Hit {
    /// Logical `{l, t, r, b}`.
    pub rect: Rect,
    /// The control.
    pub target: Target,
    /// A text target's text, for a click's caret
    /// ([`char_at`]).
    pub text: Option<TextAt>,
}

/// Where a drawn edit's text sits.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct TextAt {
    /// The logical x of the view's left edge.
    pub l: u32,
    /// How far the text is scrolled left: the width of the characters
    /// scrolled out (a Win32 `EDIT` scrolls by whole characters).
    pub scroll: u32,
}

/// OURS: the caret a click `x` logical pixels into
/// `text` (from its first character) lands on: the nearer character edge,
/// as a Win32 `EDIT`'s.
pub fn char_at(painter: &mut TextPainter, text: &str, x: u32) -> usize {
    let mut left = 0;
    for (n, (i, c)) in text.char_indices().enumerate() {
        let right = painter
            .measure(
                0,
                text.get(..i.saturating_add(c.len_utf8())).unwrap_or(text),
                None,
            )
            .0;
        if x < u32::midpoint(left, right) {
            return n;
        }
        left = right;
    }
    text.chars().count()
}

/// What the pointer is doing to the controls, for the
/// pressed and hover looks.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct Interaction {
    /// The control the primary button went down on, while it is down
    /// (`0x40`).
    pub pressed: Option<Target>,
    /// The control under the pointer (`0x100`).
    pub hovered: Option<Target>,
    /// The blink's hidden half, the focused text's caret
    /// bar not drawn (its selection still is).
    pub caret_hidden: bool,
}

/// The control under logical `(x, y)`, the last drawn winning (drawn on
/// top). Disabled controls are recorded too: the machine ignores a press it
/// does not show enabled (`setup::machine`'s one check).
pub fn hit_at(hits: &[Hit], x: u32, y: u32) -> Option<Target> {
    hits.iter()
        .rev()
        .find(|h| x >= h.rect.l && x < h.rect.r && y >= h.rect.t && y < h.rect.b)
        .map(|h| h.target)
}

/// Draws `screen` at `dpi` (96 = 100 %). `art` is the decoded game executable art,
/// or `None` when no game executable is available.
pub fn draw_screen(
    screen: &Screen,
    art: Option<&LauncherArt>,
    painter: &mut TextPainter,
    dpi: u32,
) -> Canvas {
    draw_screen_with_hits(screen, art, painter, dpi).0
}

/// [`draw_screen`], and every button, check box and choice where it was
/// drawn ([`hit_at`]).
pub fn draw_screen_with_hits(
    screen: &Screen,
    art: Option<&LauncherArt>,
    painter: &mut TextPainter,
    dpi: u32,
) -> (Canvas, Vec<Hit>) {
    draw_screen_interactive(screen, art, painter, dpi, Interaction::default())
}

/// [`draw_screen_with_hits`] with the pointer's pressed and hovered
/// controls drawn as the client draws them ([`Interaction`]).
pub fn draw_screen_interactive(
    screen: &Screen,
    art: Option<&LauncherArt>,
    painter: &mut TextPainter,
    dpi: u32,
    ui: Interaction,
) -> (Canvas, Vec<Hit>) {
    let mut c = Canvas::for_dpi(dpi);
    c.pattern(Rect::new(0, 0, LOGICAL_W, LOGICAL_H), &STRIPES);
    match art {
        Some(art) => c.image(layout::LOGO_AREA, &art.logo),
        None => painter.draw(
            &mut c,
            colour::TEXT,
            layout::LOGO_AREA,
            text_flags::CENTRE | text_flags::VCENTRE | text_flags::BOLD | text_flags::SIZE3,
            "Eden",
        ),
    }
    let mut d = Drawer {
        c: &mut c,
        p: painter,
        art,
        ui,
        hits: Vec::new(),
        typed: screen.typed.as_ref(),
    };
    match screen.id {
        ScreenId::Home => d.home(screen),
        ScreenId::Welcome | ScreenId::Mode => d.option_list(screen),
        ScreenId::Settings => d.settings(screen, &SETTINGS_GROUPS),
        ScreenId::Advanced => d.settings(screen, &ADVANCED_GROUPS),
        ScreenId::Problem => d.error_box(screen),
        ScreenId::Preflight | ScreenId::Starting => d.progress(screen),
        ScreenId::Servers => d.servers(screen),
        _ => d.form(screen),
    }
    let hits = d.hits;
    (c, hits)
}

/// OURS: what of a folder row stands in its box: its label before the path,
/// its note in the path's place ([`Drawer::form`]).
#[derive(Clone, Copy)]
struct Inside {
    labels: bool,
    notes: bool,
}

impl Inside {
    /// The height of `folder`'s label above its box.
    const fn label_h(self, folder: &FolderBox) -> u32 {
        if self.labels || folder.label.is_empty() {
            0
        } else {
            LINE_H
        }
    }

    /// The height of `folder`'s note under its box.
    const fn note_h(self, folder: &FolderBox) -> u32 {
        if self.notes || folder.note.is_none() {
            0
        } else {
            LINE_H
        }
    }
}

struct Drawer<'a> {
    c: &'a mut Canvas,
    p: &'a mut TextPainter,
    art: Option<&'a LauncherArt>,
    ui: Interaction,
    hits: Vec<Hit>,
    /// The typed-path prompt, drawn by the first [`Drawer::lines`].
    typed: Option<&'a TypedPath>,
}

#[allow(
    clippy::arithmetic_side_effects,
    reason = "layout in the fixed 512 x 360 logical space: small literal offsets inside it"
)]
impl Drawer<'_> {
    fn text(&mut self, colour: Argb, rect: Rect, flags: u32, text: &str) {
        self.p.draw(self.c, colour, rect, flags, text);
    }

    /// A disabled label, etched (module docs).
    fn disabled_text(&mut self, rect: Rect, flags: u32, text: &str) {
        let one = |v: u32| v.saturating_add(1);
        let shifted = Rect::new(one(rect.l), one(rect.t), one(rect.r), one(rect.b));
        self.text(colour::DISABLED_HILIGHT, shifted, flags, text);
        self.text(colour::DISABLED, rect, flags, text);
    }

    /// OURS: `text` as one line no wider than `width`
    /// logical pixels, ending `...` when it was longer, so a long path or
    /// warning is not cut mid-glyph at its rect's or the window's edge.
    fn fit(&mut self, flags: u32, text: &str, width: u32) -> String {
        if self.p.measure(flags, text, None).0 <= width {
            return text.to_owned();
        }
        let mut cut = text.to_owned();
        while cut.pop().is_some() {
            let shown = format!("{}...", cut.trim_end());
            if self.p.measure(flags, &shown, None).0 <= width {
                return shown;
            }
        }
        String::new()
    }

    /// OURS: [`Self::fit`] for wrapped text: no taller than `height` when
    /// wrapped to `width`, ending `...` when it was cut.
    fn fit_rows(&mut self, flags: u32, text: &str, width: u32, height: u32) -> String {
        let flags = flags | text_flags::WRAP;
        if self.p.measure(flags, text, Some(width)).1 <= height {
            return text.to_owned();
        }
        let mut cut = text.to_owned();
        while cut.pop().is_some() {
            let shown = format!("{}...", cut.trim_end());
            if self.p.measure(flags, &shown, Some(width)).1 <= height {
                return shown;
            }
        }
        String::new()
    }

    /// [`Self::fit`] for a path: its end is kept, after `...` (else the account-folders screen's
    /// boxes cut the folder's own name off).
    fn fit_tail(&mut self, text: &str, width: u32) -> String {
        if self.p.measure(0, text, None).0 <= width {
            return text.to_owned();
        }
        let mut chars = text.chars();
        while chars.next().is_some() {
            let shown = format!("...{}", chars.as_str());
            if self.p.measure(0, &shown, None).0 <= width {
                return shown;
            }
        }
        String::new()
    }

    fn hit(&mut self, rect: Rect, target: Target) {
        self.hits.push(Hit {
            rect,
            target,
            text: None,
        });
    }

    /// OURS:
    /// `edit` in `view` as a Win32 `EDIT` draws it: scrolled by whole
    /// characters so the caret shows, the selection in [`colour::HIGHLIGHT`]
    /// with its text in [`colour::HIGHLIGHT_TEXT`], and with `caret` a bar
    /// one pixel wide (`SPI_GETCARETWIDTH`'s default) the text's height.
    fn edit_text(&mut self, view: Rect, edit: &LineEdit, caret: bool) -> TextAt {
        let text = edit.text();
        let width = |p: &mut TextPainter, n: usize| p.measure(0, edit.before(n), None).0;
        let len = text.chars().count();
        let caret_x = width(self.p, edit.caret());
        let text_w = width(self.p, len);
        let scroll = edit
            .clone()
            .keep_visible(caret_x, text_w, view.width().saturating_sub(1));
        let first = (0..=len)
            .find(|&n| width(self.p, n) >= scroll)
            .unwrap_or(len);
        let shift = width(self.p, first);
        let x =
            |p: &mut TextPainter, n: usize| (view.l + width(p, n.max(first)) - shift).min(view.r);
        let rest = text.get(edit.before(first).len()..).unwrap_or_default();
        self.text(colour::BLACK, view, 0, rest);
        if let Some((start, end)) = edit.selection() {
            let (l, r) = (x(self.p, start), x(self.p, end));
            if l < r {
                let h = self.p.measure(0, text, None).1;
                self.c
                    .fill(colour::HIGHLIGHT, Rect::new(l, view.t, r, view.t + h));
                let from = edit.before(start.max(first)).len();
                let selected = edit.before(end).get(from..).unwrap_or_default();
                self.text(
                    colour::HIGHLIGHT_TEXT,
                    Rect::new(l, view.t, view.r, view.b),
                    0,
                    selected,
                );
            }
        }
        if caret && !self.ui.caret_hidden {
            let at = x(self.p, edit.caret()).min(view.r - 1);
            let h = self.p.measure(0, "|", None).1;
            self.c
                .fill(colour::BLACK, Rect::new(at, view.t, at + 1, view.t + h));
        }
        TextAt {
            l: view.l,
            scroll: shift,
        }
    }

    /// OURS: the typed-path prompt: `> `, the path
    /// being edited, and its hint after it, or on the next line (while
    /// above `end`) when the path leaves it no room; returns the next `y`.
    fn typed_line(&mut self, typed: &TypedPath, l: u32, r: u32, y: u32, end: u32) -> u32 {
        const PROMPT: &str = "> ";
        let rect = Rect::new(l, y, r, y + LINE_H);
        self.text(colour::TEXT, rect, 0, PROMPT);
        let view = Rect::new(l + self.p.measure(0, PROMPT, None).0, y, r, y + LINE_H);
        let at = self.edit_text(view, &typed.edit, true);
        self.hits.push(Hit {
            rect,
            target: Target::Typed,
            text: Some(at),
        });
        let after = self.p.measure(0, typed.edit.text(), None).0 + self.p.measure(0, "   ", None).0;
        let (x, y) =
            if at.scroll == 0 && after + self.p.measure(0, &typed.hint, None).0 <= view.width() {
                (view.l + after, y)
            } else if y + 2 * LINE_H <= end {
                (view.l, y + LINE_H)
            } else {
                return y + LINE_H;
            };
        self.text(colour::TEXT, Rect::new(x, y, r, y + LINE_H), 0, &typed.hint);
        y + LINE_H
    }

    /// Wrapped size-0 lines from `y`, after the typed-path prompt when
    /// there is one; returns the next `y`.
    fn lines(&mut self, lines: &[Line], l: u32, r: u32, mut y: u32, end: u32) -> u32 {
        if let Some(typed) = self.typed.take()
            && y + LINE_H <= end
        {
            y = self.typed_line(typed, l, r, y, end);
        }
        for line in lines {
            let text = line_text(line);
            let (_, h) = self.p.measure(text_flags::WRAP, &text, Some(r - l));
            let h = h.max(LINE_H);
            if y + h > end {
                break;
            }
            self.text(
                line_colour(line),
                Rect::new(l, y, r, y + h),
                text_flags::WRAP,
                &text,
            );
            y += h;
        }
        y
    }

    /// The text button's draw: the second colour when focused, underlined
    /// when hovered. The default row is drawn focused (the dialog's tab gives
    /// focus to the default control).
    fn text_button(&mut self, rect: Rect, row: &eden_client::setup::machine::ButtonRow) {
        self.hit(rect, Target::Button(row.button));
        if !row.enabled {
            self.disabled_text(rect, text_flags::SIZE1, &row.label);
            return;
        }
        let colour = if row.default {
            colour::FOCUS_TEXT
        } else {
            colour::TEXT
        };
        let mut flags = text_flags::SIZE1;
        if self.ui.hovered == Some(Target::Button(row.button)) {
            flags |= text_flags::UNDERLINE;
        }
        self.text(colour, rect, flags, &row.label);
    }

    fn push_button(&mut self, rect: Rect, row: &eden_client::setup::machine::ButtonRow) {
        self.hit(rect, Target::Button(row.button));
        let mut ctl = flags::BUTTON | flags::TAB_STOP;
        if row.default && row.enabled {
            ctl |= flags::DEFAULT_CONTROL | flags::DEFAULT | flags::FOCUS;
        }
        if row.enabled && self.ui.pressed == Some(Target::Button(row.button)) {
            ctl |= flags::PRESSED;
        }
        if row.enabled {
            self.c
                .button(self.p, rect, colour::FACE, colour::BLACK, ctl, &row.label);
        } else {
            // The button's draw's label rect when not pressed, etched.
            self.c
                .button(self.p, rect, colour::FACE, colour::BLACK, ctl, "");
            let label = Rect::new(
                rect.l,
                rect.t,
                rect.r.saturating_sub(1),
                rect.b.saturating_sub(1),
            );
            self.disabled_text(label, text_flags::CENTRE | text_flags::VCENTRE, &row.label);
        }
    }

    /// OURS: the right-aligned row of push buttons (every button but a
    /// folder box's "Change..."), ending at `right`.
    fn button_row(
        &mut self,
        buttons: &[&eden_client::setup::machine::ButtonRow],
        t: u32,
        right: u32,
        left_limit: u32,
    ) {
        let mut x = right;
        for row in buttons.iter().rev() {
            let (tw, _) = self.p.measure(0, &row.label, None);
            let w = BUTTON_W.max(tw + 16);
            if x < left_limit + w {
                break;
            }
            self.push_button(Rect::new(x - w, t, x, t + BUTTON_H), row);
            x -= w + 8;
        }
    }

    /// The path box: fill + 2-px frame, the icon when the art has one,
    /// `prefix` and the path ([`Self::fit_tail`]) in black, or `note` in the
    /// path's place, in its own colour.
    fn path_box(&mut self, rect: Rect, prefix: &str, path: &str, note: Option<&Line>) {
        self.c.fill(colour::FACE, rect);
        self.c.frame(colour::BOX_FRAME, rect, 2);
        let icon = Rect::new(rect.l + 7, rect.t + 4, rect.l + 23, rect.t + 22);
        let path_l = if let Some(folder) = self.art.and_then(|a| a.folder.as_ref()) {
            self.c.image(icon, folder);
            rect.l + 27
        } else {
            rect.l + 7
        };
        let width = rect.r - 2 - path_l;
        let (colour, shown) = if let Some(note) = note {
            let text = format!("{prefix}{}", line_text(note));
            (line_colour(note), self.fit(0, &text, width))
        } else {
            let room = width.saturating_sub(self.p.measure(0, prefix, None).0);
            let path = self.fit_tail(path, room);
            (colour::BLACK, format!("{prefix}{path}"))
        };
        self.text(
            colour,
            Rect::new(path_l, rect.t + 4, rect.r - 2, rect.b - 2),
            0,
            &shown,
        );
    }

    fn indicator(&mut self, l: u32, y: u32, marked: bool) {
        let rect = Rect::new(l + 5, y + 3, l + 17, y + 15);
        self.c.bevel(colour::FACE, rect, 1, 1, -0x40, 0x40);
        if marked {
            self.c.fill(colour::TEXT, rect.inset(3));
        }
    }

    /// OURS: a radio row's round, sunken indicator (module docs): the
    /// ring dark on its upper left and light on its lower right, as the
    /// square one's box draw, the face inside, a dot when selected.
    #[allow(
        clippy::arithmetic_side_effects,
        reason = "float geometry inside a 12-logical-pixel square"
    )]
    fn radio(&mut self, y: u32, marked: bool) {
        let rect = Rect::new(20, y.saturating_add(3), 32, y.saturating_add(15));
        let (left, top, width, height) = self.c.device_rect(rect);
        let side = width.min(height);
        let diameter = f32::from(u16::try_from(side).unwrap_or(1));
        let radius = diameter / 2.0;
        let ring = (diameter / 12.0).max(1.0);
        let dot = radius * 0.45;
        for row in 0..side {
            for col in 0..side {
                let dx = f32::from(u16::try_from(col).unwrap_or(0)) + 0.5 - radius;
                let dy = f32::from(u16::try_from(row).unwrap_or(0)) + 0.5 - radius;
                let dist = (dx * dx + dy * dy).sqrt();
                let outer = (radius - dist + 0.5).clamp(0.0, 1.0);
                if outer <= 0.0 {
                    continue;
                }
                let base = if dist > radius - ring {
                    if dx + dy < 0.0 {
                        colour::FACE.offset(-0x40)
                    } else {
                        colour::FACE.offset(0x40)
                    }
                } else if marked && dist <= dot + 0.5 {
                    colour::TEXT
                } else {
                    colour::FACE
                };
                #[allow(
                    clippy::cast_possible_truncation,
                    clippy::cast_sign_loss,
                    reason = "a coverage in 0..=1, scaled to 0..=255"
                )]
                let alpha = (outer * 255.0).round() as u8;
                self.c.blend_px(
                    left.saturating_add(col),
                    top.saturating_add(row),
                    base.with_coverage(alpha),
                );
            }
        }
    }

    /// A radio row's height: 20, or what its label takes wrapped at the
    /// row's right edge (a long install row ran off the
    /// window).
    fn choice_h(&mut self, row: &ChoiceRow) -> u32 {
        let (_, h) = self.p.measure(text_flags::WRAP, &row.label, Some(497 - 38));
        (h + 3).max(20)
    }

    /// A radio row `h` tall ([`Self::choice_h`]).
    fn choice(&mut self, y: u32, h: u32, row: &ChoiceRow) {
        self.hit(Rect::new(15, y, 497, y + h), Target::Choice(row.choice));
        self.radio(y, row.selected);
        let rect = Rect::new(38, y + 1, 497, y + h - 2);
        if row.enabled {
            self.text(colour::TEXT, rect, text_flags::WRAP, &row.label);
        } else {
            self.disabled_text(rect, text_flags::WRAP, &row.label);
        }
    }

    /// A check row from `l` to `r`, its label cut to it ([`Self::fit`]).
    fn check(&mut self, l: u32, r: u32, y: u32, row: &CheckRow) {
        self.hit(Rect::new(l, y, r, y + 20), Target::Check(row.check));
        self.indicator(l, y, row.ticked);
        let rect = Rect::new(l + 23, y + 1, r, y + 18);
        let label = self.fit(0, &row.label, r - l - 23);
        if row.enabled {
            self.text(colour::TEXT, rect, 0, &label);
        } else {
            self.disabled_text(rect, 0, &label);
        }
    }

    /// The home screen: the option dialog's rects exactly, plus OURS: the warning band above
    /// the logo, the text lines at a 20-px pitch, and the footer.
    fn home(&mut self, s: &Screen) {
        for (line, y) in s.lines.iter().zip([4, 24]) {
            let text = self.fit(0, &line_text(line), 497 - 15);
            self.text(line_colour(line), Rect::new(15, y, 497, y + 20), 0, &text);
        }
        self.text(
            colour::TEXT,
            layout::OPTION_HEADER,
            text_flags::SIZE1,
            &s.heading,
        );
        if let Some(folder) = s.folders.first() {
            self.c.fill(colour::OPTION_BOX, layout::OPTION_BOX);
            self.c.frame(colour::BOX_FRAME, layout::OPTION_BOX, 2);
            let path_rect = if let Some(icon) = self.art.and_then(|a| a.folder.as_ref()) {
                self.c.image(layout::OPTION_ICON, icon);
                layout::OPTION_PATH
            } else {
                Rect::new(61, 208, 464, 226)
            };
            self.text(colour::BLACK, path_rect, 0, &folder.path);
        }
        let mut y = 232;
        for row in &s.buttons {
            self.text_button(Rect::new(54, y, 502, y + 20), row);
            y += 20;
        }
        let mut y = 313;
        // A 15-px pitch under the last row; each rect a full text line tall
        // (the last line's descenders were cut).
        for line in &s.footer {
            let text = self.fit(0, line, 497 - 15);
            let rect = Rect::new(15, y, 497, (y + FOOTER_LINE_H).min(LOGICAL_H));
            self.text(colour::TEXT, rect, 0, &text);
            y += 15;
        }
    }

    /// OURS: Settings — the option dialog header and
    /// the game-data line, then [`SETTINGS_GROUPS`] in two columns, every
    /// line one even step (it tightens toward one text line under a long
    /// wrapped game-data line, so Back is always drawn),
    /// each group under a bold size-0 heading; Back on a line of its own.
    /// `groups` is the page's ([`SETTINGS_GROUPS`] or
    /// [`ADVANCED_GROUPS`]).
    fn settings(&mut self, s: &Screen, groups: &[(&str, usize, &[Button])]) {
        self.text(
            colour::TEXT,
            layout::OPTION_HEADER,
            text_flags::SIZE1,
            &s.heading,
        );
        let top = self.lines(&s.lines, 54, 502, 206, 300).max(228);
        let step = LOGICAL_H
            .saturating_sub(top)
            .checked_div(SETTINGS_SLOTS)
            .unwrap_or(0)
            .clamp(LINE_H, SETTINGS_STEP);
        let mut used = [0_u32; 2];
        for &(name, column, buttons) in groups {
            let (Some(&(l, r)), Some(slot)) = (SETTINGS_COLUMNS.get(column), used.get_mut(column))
            else {
                continue;
            };
            let line = |slot: u32| Rect::new(l, top + slot * step, r, top + (slot + 1) * step);
            self.text(colour::BLACK, line(*slot), text_flags::BOLD, name);
            *slot += 1;
            for row in buttons.iter().filter_map(|&b| s.find_button(b)) {
                self.text_button(line(*slot), row);
                *slot += 1;
            }
        }
        let grouped = |b: Button| groups.iter().any(|(_, _, rows)| rows.contains(&b));
        let mut y = top + used.into_iter().max().unwrap_or(0) * step;
        for row in s.buttons.iter().filter(|row| !grouped(row.button)) {
            if y + step > LOGICAL_H {
                break;
            }
            self.text_button(Rect::new(54, y, 502, y + step), row);
            y += step;
        }
    }

    /// The welcome screen, the mode screen: the option dialog family without a path box.
    #[allow(
        clippy::integer_division,
        reason = "whole-pixel columns and rows of the option list"
    )]
    fn option_list(&mut self, s: &Screen) {
        self.text(
            colour::TEXT,
            layout::OPTION_HEADER,
            text_flags::SIZE1,
            &s.heading,
        );
        let mut y = self.lines(&s.lines, 54, 502, 206, 300);
        for row in &s.checks {
            self.check(15, 497, y, row);
            y += 20;
        }
        y = y.max(228);
        // When the rows at their least height would pass
        // the window's bottom (the mode screen under two wrapped warnings: the last modes
        // were cut and off the window) they stand in two columns, filled
        // top to bottom; only then do they tighten toward one text line.
        let count = u32::try_from(s.buttons.len()).unwrap_or(u32::MAX).max(1);
        let room = LOGICAL_H.saturating_sub(y);
        let columns = if count * OPTION_ROW_MIN > room { 2 } else { 1 };
        let per_column = count.div_ceil(columns);
        let step = room.checked_div(per_column).unwrap_or(0).clamp(LINE_H, 22);
        let width = (502 - 54) / columns;
        for (i, row) in (0_u32..).zip(&s.buttons) {
            let (column, line) = (i / per_column, i % per_column);
            let (l, t) = (54 + column * width, y + line * step);
            if t + step > LOGICAL_H {
                continue;
            }
            self.text_button(Rect::new(l, t, l + width, t + step), row);
        }
    }

    /// The problem screen: the client's install-error box, its buttons inside it, the
    /// footer under it.
    fn error_box(&mut self, s: &Screen) {
        self.c.fill(colour::ERROR_FILL, layout::ERROR_BOX);
        self.c.frame(colour::BLACK, layout::ERROR_BOX, 2);
        self.text(
            colour::WHITE,
            Rect::new(44, 166, 468, 190),
            text_flags::BOLD | text_flags::SIZE1,
            &s.heading,
        );
        // OURS: the coded reason wraps above; the uncoded next step keeps the
        // last row, so a long path cannot push it under the buttons.
        let flags = text_flags::WRAP | text_flags::BOLD;
        let join = |coded: bool| {
            let parts: Vec<&str> = s
                .lines
                .iter()
                .filter(|l| l.code.is_some() == coded)
                .map(|l| l.text.as_str())
                .collect();
            parts.join(" ")
        };
        let (reason, step) = (join(true), join(false));
        let (l, r, top, bottom) = (44, 468, 192, 254);
        if step.is_empty() {
            self.text(colour::WHITE, Rect::new(l, top, r, bottom), flags, &reason);
        } else {
            let row = self.p.measure(text_flags::BOLD, "Ag", None).1;
            let step_top = bottom.saturating_sub(row).max(top);
            let reason = self.fit_rows(text_flags::BOLD, &reason, r - l, step_top - top);
            self.text(
                colour::WHITE,
                Rect::new(l, top, r, step_top),
                flags,
                &reason,
            );
            let step = self.fit(text_flags::BOLD, &step, r - l);
            self.text(
                colour::WHITE,
                Rect::new(l, step_top, r, bottom),
                text_flags::BOLD,
                &step,
            );
        }
        let rows: Vec<&eden_client::setup::machine::ButtonRow> = s.buttons.iter().collect();
        self.button_row(&rows, layout::ERROR_OK.t, layout::ERROR_OK.r, 44);
        let mut y = 300;
        for line in &s.footer {
            let text = self.fit(0, line, 497 - 15);
            let rect = Rect::new(15, y, 497, y + FOOTER_LINE_H);
            self.text(colour::TEXT, rect, 0, &text);
            y += 16;
        }
    }

    /// The pre-flight screen, Starting: the repair dialog's text and line.
    fn progress(&mut self, s: &Screen) {
        self.lines(&s.lines, 15, 497, 192, 296);
        self.text(
            colour::TEXT,
            layout::PROGRESS_TEXT,
            text_flags::SIZE2,
            &s.heading,
        );
        if let Some(v) = s.progress {
            self.c.progress(colour::TEXT, layout::PROGRESS, v);
        }
        let rows: Vec<&eden_client::setup::machine::ButtonRow> = s.buttons.iter().collect();
        self.button_row(&rows, 322, 496, 410);
    }

    /// [`Self::form`]'s folder boxes from `y`, each with its label and note
    /// where `inside` does not put them into the box, "Change..." and `gap`
    /// under it; the `y` after them.
    fn folder_rows(&mut self, s: &Screen, inside: Inside, mut y: u32, gap: u32) -> u32 {
        let mut rows = Vec::new();
        for folder in &s.folders {
            let label_h = inside.label_h(folder);
            y += label_h;
            let change = s.find_button(Button::ChangeFolder(folder.which));
            rows.push((folder, change, label_h, y));
            y += BUTTON_H + inside.note_h(folder) + gap;
        }
        // Every shadow before the first word or box: it reaches into the rows
        // above and below its own.
        if let Some(shadows) = self.art.and_then(|a| a.shadows.as_ref()) {
            for &(_, change, _, y) in &rows {
                let button = change.map(|_| layout::CHANGE_SHADOW);
                for (part, (l, down)) in button.into_iter().chain([layout::BOX_SHADOW]).flatten() {
                    let t = y.saturating_sub(layout::SHADOW_ABOVE) + down;
                    let rect = Rect::new(l, t, l + part.width(), t + part.height());
                    self.c.shade(rect, shadows, (part.l, part.t));
                }
            }
        }
        for (folder, change, label_h, y) in rows {
            let label = Rect::new(15, y - label_h, 404, y);
            if label_h > 0 {
                self.text(colour::TEXT, label, 0, &folder.label);
            }
            let rect = Rect::new(layout::FOLDER_BOX.l, y, layout::FOLDER_BOX.r, y + BUTTON_H);
            let prefix = if inside.labels {
                format!("{}: ", folder.label)
            } else {
                String::new()
            };
            let (within, under) = if inside.notes {
                (folder.note.as_ref(), None)
            } else {
                (None, folder.note.as_ref())
            };
            self.path_box(rect, &prefix, &folder.path, within);
            if let Some(row) = change {
                self.push_button(
                    Rect::new(layout::CHANGE.l, y, layout::CHANGE.r, y + BUTTON_H),
                    row,
                );
            }
            if let Some(note) = under {
                let y = y + BUTTON_H;
                let text = self.fit(0, &line_text(note), 497 - 15);
                self.text(
                    line_colour(note),
                    Rect::new(15, y + 1, 497, y + 1 + FOOTER_LINE_H),
                    0,
                    &text,
                );
            }
        }
        y
    }

    /// OURS: one text field, a path box with its label
    /// inside at the left and the text after it; focused, a black frame and
    /// the caret (at its place, the selection shown,
    /// [`Self::edit_text`]). A text wider than the box shows its end.
    fn field(&mut self, y: u32, row: &FieldBox) {
        const VALUE_L: u32 = 110;
        let rect = Rect::new(layout::FOLDER_BOX.l, y, 496, y + BUTTON_H);
        self.c.fill(colour::FACE, rect);
        let frame = if row.focused {
            colour::BLACK
        } else {
            colour::BOX_FRAME
        };
        self.c.frame(frame, rect, 2);
        self.text(
            colour::TEXT,
            Rect::new(rect.l + 7, y + 4, VALUE_L, rect.b - 2),
            0,
            &row.label,
        );
        // The key is not edited in place: its caret stays at the end.
        let edit = row.edit.clone().unwrap_or_else(|| LineEdit::new(&row.text));
        let at = self.edit_text(
            Rect::new(VALUE_L, y + 4, rect.r - 4, rect.b - 2),
            &edit,
            row.focused,
        );
        self.hits.push(Hit {
            rect,
            target: Target::Field(row.field),
            text: Some(at),
        });
    }

    /// OURS: the Servers screen. Its line (the state,
    /// or the refusal in red) in the band above the logo, as the home screen's warnings;
    /// the heading, the four fields, the button row.
    fn servers(&mut self, s: &Screen) {
        self.lines(&s.lines, 15, 497, 4, 48);
        self.text(
            colour::TEXT,
            Rect::new(15, 188, 497, 210),
            text_flags::SIZE1 | text_flags::BOLD,
            &s.heading,
        );
        let mut y = 212;
        for row in &s.fields {
            self.field(y, row);
            y += BUTTON_H + 2;
        }
        let rows: Vec<&eden_client::setup::machine::ButtonRow> = s.buttons.iter().collect();
        self.button_row(&rows, layout::BUTTON_ROW_T, 496, 15);
    }

    /// The choose-folder family: heading, lines, folder boxes with their
    /// "Change...", radio rows, check rows, the progress line, the buttons.
    #[allow(
        clippy::integer_division,
        reason = "whole-pixel columns and rows of the check list"
    )]
    fn form(&mut self, s: &Screen) {
        self.text(
            colour::TEXT,
            Rect::new(15, 188, 497, 210),
            text_flags::SIZE1 | text_flags::BOLD,
            &s.heading,
        );
        let mut rows = u32::try_from(s.checks.len())
            .unwrap_or(u32::MAX)
            .saturating_mul(20);
        for row in &s.choices {
            rows = rows.saturating_add(self.choice_h(row));
        }
        let end = if s.folders.is_empty() {
            layout::CONTENT_END
        } else {
            layout::FOLDERS_END
        };
        let first_line = s.lines.first().map_or(0, |line| {
            let wrapped = Some(497 - 15);
            let (_, h) = self.p.measure(text_flags::WRAP, &line_text(line), wrapped);
            h.max(LINE_H)
        });
        // OURS: what would reach the button row moves, the first of these
        // that is enough: the labels into the boxes; the notes too, in the
        // place of the paths; the typed-path prompt above the logo, where the
        // home screen has its warnings.
        let stack = |inside: Inside| -> u32 {
            let row = |f| inside.label_h(f) + BUTTON_H + inside.note_h(f) + 2;
            s.folders.iter().map(row).sum()
        };
        let place = |text: u32| {
            [(false, false), (true, false), (true, true)]
                .map(|(labels, notes)| Inside { labels, notes })
                .into_iter()
                .find(|&inside| 212 + text + stack(inside) + rows <= end)
        };
        let prompt = self.typed.map_or(first_line, |_| 2 * LINE_H);
        let inside = place(prompt).unwrap_or_else(|| {
            if let Some(typed) = self.typed.take() {
                self.typed_line(typed, 15, 497, 4, 48);
            }
            place(first_line).unwrap_or(Inside {
                labels: true,
                notes: true,
            })
        });
        let boxes = stack(inside);
        // The controls get their room first; the text lines take what is left
        // above them (a line that does not fit is not drawn), so no row, box
        // or button is pushed off the window. The first line (a wrapped
        // size-0 line is up to two lines tall) always shows.
        let lines_end = end
            .saturating_sub(boxes)
            .saturating_sub(rows)
            .max(212 + 2 * LINE_H);
        let y = self.lines(&s.lines, 15, 497, 212, lines_end);
        // OURS: what is left goes between the folder rows, so a label stands
        // clear of the shadow above it, and over the first box where no label
        // parts it from the text.
        let used = y.saturating_add(boxes).saturating_add(rows);
        let spare = layout::CONTENT_END.saturating_sub(used);
        let gaps = u32::try_from(s.folders.len()).unwrap_or(u32::MAX) + u32::from(inside.labels);
        let more = spare.checked_div(gaps).unwrap_or(0).min(6);
        let top = if inside.labels { y + more } else { y };
        let mut y = self.folder_rows(s, inside, top, 2 + more);
        for row in &s.choices {
            let h = self.choice_h(row);
            if y + h > layout::CONTENT_END {
                break;
            }
            self.choice(y, h, row);
            y += h;
        }
        // Check rows that would pass the content's end
        // stand in two columns (the import screen listed four of its six files; the other
        // two were imported unseen).
        let count = u32::try_from(s.checks.len()).unwrap_or(u32::MAX);
        let columns = if count > layout::CONTENT_END.saturating_sub(y) / 20 {
            2
        } else {
            1
        };
        let per_column = count.div_ceil(columns).max(1);
        let width = (497 - 15) / columns;
        for (i, row) in (0_u32..).zip(&s.checks) {
            let (l, t) = (15 + i / per_column * width, y + i % per_column * 20);
            if t + 20 > layout::CONTENT_END {
                continue;
            }
            self.check(l, l + width, t, row);
        }
        let mut right_limit = 15;
        if let Some(v) = s.progress {
            self.c.progress(colour::TEXT, layout::PROGRESS, v);
            right_limit = layout::PROGRESS.r + 8;
        }
        let rows: Vec<&eden_client::setup::machine::ButtonRow> = s
            .buttons
            .iter()
            .filter(|b| !matches!(b.button, Button::ChangeFolder(_)))
            .collect();
        self.button_row(&rows, layout::BUTTON_ROW_T, 496, right_limit);
    }
}
