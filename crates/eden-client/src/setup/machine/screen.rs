//! The view model of one screen: what `eden_ui::canvas` draws.

use super::super::line_edit::LineEdit;
use super::{Button, Check, Choice, Field, FolderKind};

/// Which screen shows.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum ScreenId {
    /// The home screen.
    Home,
    /// The welcome screen.
    Welcome,
    /// The import screen.
    Import,
    /// The folders screen.
    Folders,
    /// The game-files screen.
    GameFiles,
    /// The data-source screen.
    DataSource,
    /// The port screen.
    PortGameDat,
    /// The download screen.
    DownloadData,
    /// Check / repair data: the check, the repair, the result.
    CheckData,
    /// The acquire-exe screen.
    AcquireExe,
    /// The account-folders screen.
    AccountFolders,
    /// The home screen → "Settings and folders" (the entries).
    Settings,
    /// The pre-flight screen.
    Preflight,
    /// The mode screen.
    Mode,
    /// The problem screen.
    Problem,
    /// After Play: "Starting..." while the game window is made.
    Starting,
    /// Settings → "Reset Eden settings": the confirmation.
    ConfirmReset,
    /// Advanced → "Servers...": custom auth / portal / file servers and the
    /// key.
    Servers,
    /// Settings → "Advanced...": Clear cache, Reset, Servers;
    /// Back returns to Settings.
    Advanced,
}

/// How a line reads.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Tone {
    /// Plain text.
    Normal,
    /// A warning (`5116`, `5117`, `4504`).
    Warning,
    /// A refusal (`4503`).
    Error,
}

/// A line of text, with its code when it reports one.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Line {
    /// The text.
    pub text: String,
    /// How it reads.
    pub tone: Tone,
    /// Its `EDEN-` code.
    pub code: Option<u16>,
}

impl Line {
    pub(super) fn plain(text: impl Into<String>) -> Self {
        Self {
            text: text.into(),
            tone: Tone::Normal,
            code: None,
        }
    }

    /// A warning with no code.
    pub(super) fn warning(text: impl Into<String>) -> Self {
        Self {
            text: text.into(),
            tone: Tone::Warning,
            code: None,
        }
    }

    pub(super) fn coded(code: u16, tone: Tone, text: impl Into<String>) -> Self {
        Self {
            text: text.into(),
            tone,
            code: Some(code),
        }
    }
}

/// A folder box (the client's "Choose folder" path box).
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct FolderBox {
    /// Which folder.
    pub which: FolderKind,
    /// The label above it.
    pub label: String,
    /// The path in it.
    pub path: String,
    /// A note under it (`4503`, `4504`, `5117`).
    pub note: Option<Line>,
}

/// A text field (the Servers screen's).
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct FieldBox {
    /// Which field.
    pub field: Field,
    /// Its label.
    pub label: String,
    /// What it draws (never a pasted key).
    pub text: String,
    /// It takes the typing (drawn with a caret).
    pub focused: bool,
    /// Its caret and selection while focused (not the
    /// key, which is not edited in place).
    pub edit: Option<LineEdit>,
}

/// A radio row.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct ChoiceRow {
    /// The choice.
    pub choice: Choice,
    /// Its label.
    pub label: String,
    /// Selected.
    pub selected: bool,
    /// Selectable.
    pub enabled: bool,
}

/// A check-box row.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct CheckRow {
    /// The check box.
    pub check: Check,
    /// Its label.
    pub label: String,
    /// Ticked.
    pub ticked: bool,
    /// Toggleable.
    pub enabled: bool,
}

/// A button.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct ButtonRow {
    /// The button.
    pub button: Button,
    /// Its label.
    pub label: String,
    /// Pressable.
    pub enabled: bool,
    /// The default button.
    pub default: bool,
}

/// The view model of the screen showing.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Screen {
    /// Which screen.
    pub id: ScreenId,
    /// Its heading.
    pub heading: String,
    /// Lines above the controls; warnings first.
    pub lines: Vec<Line>,
    /// Folder boxes.
    pub folders: Vec<FolderBox>,
    /// Text fields.
    pub fields: Vec<FieldBox>,
    /// Radio rows.
    pub choices: Vec<ChoiceRow>,
    /// Check-box rows.
    pub checks: Vec<CheckRow>,
    /// `Some(0..=PROGRESS_FULL)` when a progress line shows.
    pub progress: Option<u16>,
    /// Buttons, in reading order.
    pub buttons: Vec<ButtonRow>,
    /// Footer lines (versions and folders).
    pub footer: Vec<String>,
    /// The typed-path prompt, drawn first above the
    /// lines (the launcher's wiring sets it; the machine never does).
    pub typed: Option<TypedPath>,
}

/// A typed path, edited in place.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct TypedPath {
    /// The path, its caret and selection.
    pub edit: LineEdit,
    /// Drawn after the path while it fits on the line.
    pub hint: String,
}

impl Screen {
    pub(super) fn new(id: ScreenId, heading: impl Into<String>) -> Self {
        Self {
            id,
            heading: heading.into(),
            lines: Vec::new(),
            folders: Vec::new(),
            fields: Vec::new(),
            choices: Vec::new(),
            checks: Vec::new(),
            progress: None,
            buttons: Vec::new(),
            footer: Vec::new(),
            typed: None,
        }
    }

    pub(super) fn button(&mut self, button: Button, label: impl Into<String>, enabled: bool) {
        self.buttons.push(ButtonRow {
            button,
            label: label.into(),
            enabled,
            default: false,
        });
    }

    pub(super) fn default_button(
        &mut self,
        button: Button,
        label: impl Into<String>,
        enabled: bool,
    ) {
        self.button(button, label, enabled);
        if let Some(row) = self.buttons.last_mut() {
            row.default = true;
        }
    }

    /// An enabled "Back".
    pub(super) fn back_button(&mut self) {
        self.button(Button::Back, "Back", true);
    }

    /// The row of `button`, when this screen shows it.
    pub fn find_button(&self, button: Button) -> Option<&ButtonRow> {
        self.buttons.iter().find(|row| row.button == button)
    }

    /// `true` when `button` shows and is enabled.
    pub fn is_enabled(&self, button: Button) -> bool {
        self.find_button(button).is_some_and(|row| row.enabled)
    }
}
