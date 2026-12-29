//! The Servers screen's form (`[servers]` in the making) and the typing into its fields.

use std::path::PathBuf;

use super::super::line_edit::{EditOp, LineEdit};
use super::super::settings::ServersSettings;
use super::Machine;
use crate::servers::{Servers, ServersError, ServersInput};

/// A text field of the Servers screen.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Field {
    /// `[servers] auth`.
    Auth,
    /// `[servers] portal`.
    Portal,
    /// `[servers] file`, the hosts separated by commas.
    File,
    /// `[servers] key`: `exe` or the blob's hex. Never drawn once it is
    /// longer than a word.
    Key,
}

impl Field {
    /// The four, in screen order.
    pub const ALL: [Self; 4] = [Self::Auth, Self::Portal, Self::File, Self::Key];

    pub(super) const fn label(self) -> &'static str {
        match self {
            Self::Auth => "Auth server",
            Self::Portal => "Portal",
            Self::File => "File servers",
            Self::Key => "Key",
        }
    }
}

/// A key file's bytes, for the Servers screen's check. Never printed.
#[derive(Clone, PartialEq, Eq)]
pub struct KeyBytes(pub Vec<u8>);

impl std::fmt::Debug for KeyBytes {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str("KeyBytes { .. }")
    }
}

/// The longest text a Servers field takes, in characters.
pub const MAX_FIELD_CHARS: usize = 512;
/// A typed key no longer than this is drawn (it is `exe`, or being typed);
/// a longer one is a pasted key and only its length is.
const KEY_SHOWN_CHARS: usize = 8;

/// The Servers screen's fields as typed (`[servers]` in the making).
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct ServersForm {
    /// `auth`.
    pub auth: String,
    /// `portal`.
    pub portal: String,
    /// `file`, comma-separated.
    pub file: String,
    /// `key`.
    pub key: String,
    /// `key_file` and its bytes as read (`None`: it did not read).
    pub key_file: Option<(PathBuf, Option<KeyBytes>)>,
}

impl ServersForm {
    /// The form showing `settings`; `key_file_bytes`: the key file as the
    /// composition root read it.
    pub fn from_settings(settings: &ServersSettings, key_file_bytes: Option<Vec<u8>>) -> Self {
        Self {
            auth: settings.auth.clone().unwrap_or_default(),
            portal: settings.portal.clone().unwrap_or_default(),
            file: settings.file.join(", "),
            key: settings.key.clone().unwrap_or_default(),
            key_file: settings
                .key_file
                .clone()
                .map(|path| (path, key_file_bytes.map(KeyBytes))),
        }
    }

    /// `[servers]` as this form writes it (empty fields are absent keys).
    pub fn to_settings(&self) -> ServersSettings {
        let text = |s: &str| Some(s.trim().to_owned()).filter(|s| !s.is_empty());
        ServersSettings {
            auth: text(&self.auth),
            portal: text(&self.portal),
            file: self
                .file
                .split(',')
                .map(str::trim)
                .filter(|host| !host.is_empty())
                .map(str::to_owned)
                .collect(),
            key: text(&self.key),
            key_file: self.key_file.as_ref().map(|(path, _)| path.clone()),
        }
    }

    /// The form checked as the live start checks it
    /// (`Servers::resolve`); a key file that did not read is an empty one.
    ///
    /// # Errors
    ///
    /// [`ServersError`].
    pub fn check(&self) -> Result<Servers, ServersError> {
        let settings = self.to_settings();
        Servers::resolve(&ServersInput {
            authsrv: None,
            portal_arg: None,
            auth: settings.auth,
            portal: settings.portal,
            file: settings.file,
            key: settings.key,
            key_file: self
                .key_file
                .as_ref()
                .map(|(_, bytes)| bytes.as_ref().map_or_else(Vec::new, |b| b.0.clone())),
        })
    }

    pub(super) fn text_mut(&mut self, field: Field) -> &mut String {
        match field {
            Field::Auth => &mut self.auth,
            Field::Portal => &mut self.portal,
            Field::File => &mut self.file,
            Field::Key => &mut self.key,
        }
    }

    /// What `field` draws: its text, but for the key only a word, a
    /// length, or the key file's path.
    pub(super) fn shown(&self, field: Field) -> String {
        match field {
            Field::Auth => self.auth.clone(),
            Field::Portal => self.portal.clone(),
            Field::File => self.file.clone(),
            Field::Key => match &self.key_file {
                Some((path, _)) => format!("file: {}", path.display()),
                None if self.key.chars().count() <= KEY_SHOWN_CHARS => self.key.clone(),
                None => format!("({} characters, not shown)", self.key.chars().count()),
            },
        }
    }
}

impl Machine {
    /// Typed or pasted text into `field`: printable characters, up to
    /// [`MAX_FIELD_CHARS`]. Typing a key replaces a key file.
    pub(super) fn servers_type(&mut self, field: Field, text: &str) {
        if field == Field::Key {
            self.servers.key_file = None;
            let target = self.servers.text_mut(field);
            let room = MAX_FIELD_CHARS.saturating_sub(target.chars().count());
            target.extend(text.chars().filter(|c| !c.is_control()).take(room));
            return;
        }
        self.servers_edit(field, &EditOp::Insert(text.to_owned()));
    }

    /// The caret and selection `field` edits with: the last ones while its
    /// text is unchanged, else the caret at the end.
    pub(super) fn servers_line(&self, field: Field) -> LineEdit {
        let text = self.servers.shown(field);
        match &self.servers_edit {
            Some((f, edit)) if *f == field && edit.text() == text => edit.clone(),
            _ => LineEdit::new(&text),
        }
    }

    /// `op` on `field` (not the key: typing and Backspace only, as before).
    /// Typing keeps no control characters and stops at [`MAX_FIELD_CHARS`].
    pub(super) fn servers_edit(&mut self, field: Field, op: &EditOp) {
        if field == Field::Key {
            match op {
                EditOp::Insert(text) => self.servers_type(field, text),
                EditOp::Backspace => self.servers_erase(field),
                _ => {}
            }
            return;
        }
        let mut edit = self.servers_line(field);
        let op = match op {
            EditOp::Insert(text) => {
                let kept = edit
                    .text()
                    .chars()
                    .count()
                    .saturating_sub(edit.selected().chars().count());
                let room = MAX_FIELD_CHARS.saturating_sub(kept);
                EditOp::Insert(
                    text.chars()
                        .filter(|c| !c.is_control())
                        .take(room)
                        .collect(),
                )
            }
            other => other.clone(),
        };
        edit.apply(&op);
        edit.text().clone_into(self.servers.text_mut(field));
        self.servers_edit = Some((field, edit));
    }

    /// Backspace in `field`: one character; the whole key when it is a key
    /// file or a pasted key (it is not drawn, so it is not edited blind).
    pub(super) fn servers_erase(&mut self, field: Field) {
        if field == Field::Key
            && (self.servers.key_file.take().is_some()
                || self.servers.key.chars().count() > KEY_SHOWN_CHARS)
        {
            self.servers.key.clear();
            return;
        }
        if field == Field::Key {
            self.servers.key.pop();
        } else {
            self.servers_edit(field, &EditOp::Backspace);
        }
    }
}
