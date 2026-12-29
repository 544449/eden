//! The interaction dialog's session: the NPC's (`StoC` 126/128/129) and the
//! gadget's (266/267/268) body, options and reply.
//!
//! | Here | What it does |
//! |---|---|
//! | [`DialogUpdate::Data`] | a body chunk, appended |
//! | [`DialogUpdate::Finalize`] | the body is complete: the dialog opens and the accumulator is zeroed |
//! | [`DialogUpdate::Button`] | one option |
//! | [`NpcDialogs::respond`] | one reply per dialog, by `mode` `CtoS 83` or `CtoS 59`; the window then closes |
//!
//! Assumed: a finalize with an empty body closes the open dialog; a new finalize replaces the open
//! dialog; an option that arrives with no dialog open is dropped. Icon type `0xc`
//! ([`ICON_BOTTOM_BUTTON`]) is kept as an option: the window draws it as a bottom button. The
//! player's turn to face the speaker is not built.
//!
//! `eden-client` has no `eden-network` edge: the composition root copies the link's messages into
//! [`DialogUpdate`]. Bodies and option texts are coded strings, made into [`WireText`] once
//! validated.

use eden_text::TERM_FINAL;

use crate::chat::line::valid;
use crate::ui_strings::WireText;

/// A client string's id as wire units (the encoding `(id)`, unterminated): for
/// a shot or a mock that speaks for the server.
pub fn string_units(id: u32) -> Vec<u16> {
    eden_text::encode_u32(id)
}

/// Wire units (no terminator on the wire, `wstr`) as a coded string: a terminator (`TERM_FINAL`) is
/// added, then it is validated, as the chat path does (`crate::chat::line`).
fn coded(mut units: Vec<u16>) -> Option<WireText> {
    if units.last() != Some(&TERM_FINAL) {
        units.push(TERM_FINAL);
    }
    valid(&units).then(|| WireText::from_wire(units))
}

/// The "open your browser?" box's texts: the body, the string between it and the wiki's line, the
/// wiki's line, the check box's label, and its buttons (open; do not).
pub mod url_ask {
    /// The body.
    pub const BODY: u32 = 0x10bfc;
    /// Appended before [`WIKI`].
    pub const JOIN: u32 = 7;
    /// A wiki URL's extra line.
    pub const WIKI: u32 = 0x10deb;
    /// The check box's label.
    pub const CHECK: u32 = 0x10bfd;
    /// The opening button: `(slot, text)`.
    pub const OPEN: (u32, u32) = (5, 0x17);
    /// The declining button: `(slot, text)`.
    pub const DECLINE: (u32, u32) = (2, 0x18);
    /// The box's id.
    pub const CHILD: u32 = 9;
}

/// A wiki URL's box body: [`url_ask::BODY`], [`url_ask::JOIN`] and
/// [`url_ask::WIKI`], one coded string.
#[must_use]
pub fn url_ask_wiki_body() -> Option<WireText> {
    let ids = [url_ask::BODY, url_ask::JOIN, url_ask::WIKI];
    coded(ids.into_iter().flat_map(string_units).collect())
}

/// Whether wire units validate as a coded string the dialog can show
/// ([`DialogOption::text`] is `None` otherwise): a diagnostic for the host.
pub fn validates(units: &[u16]) -> bool {
    coded(units.to_vec()).is_some()
}

/// The interact button data's icon type that is not an option row but a
/// bottom button of the dialog (a text button, whose click replies with the
/// option's id as any option's does).
pub const ICON_BOTTOM_BUTTON: u32 = 0xc;

/// The option id that only closes the dialog and sends nothing.
pub const OPTION_CLOSE: u32 = 0x80;

/// The icon type of a URL option: its click launches the URL whose id is the option's last word
/// (the skill field) when that is not 0, and the reply follows once the launch was made or
/// declined.
pub const ICON_URL: u32 = 0x1c;

/// The reply opcode the dialog answers on.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum DialogMode {
    /// 0: a gadget or an item use — `CtoS 83 OrderUseResponse`.
    Use,
    /// 1: an NPC interaction — `CtoS 59 OrderInteractResponse`.
    Interact,
}

/// One link message, as the link typed it.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum DialogUpdate {
    /// `128` / `267`: a body chunk.
    Data {
        /// The coded units.
        units: Vec<u16>,
    },
    /// `129` / `268`: the body is complete.
    Finalize {
        /// NPC (`Interact`) or gadget (`Use`).
        mode: DialogMode,
        /// The speaker.
        agent: u32,
    },
    /// `126` / `266`: an option.
    Button {
        /// The icon type.
        icon: u32,
        /// The coded option text.
        units: Vec<u16>,
        /// The option id.
        id: u32,
        /// The skill word (a bounty option's skill, `0xFFFFFFFF` for none:
        /// `crate::qol::dialog::bounty`).
        skill: u32,
    },
}

/// One option.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct DialogOption {
    /// The icon type (`eden_ui`'s `dialog_icon`).
    pub icon: u32,
    /// The coded text; `None` when it did not validate.
    pub text: Option<WireText>,
    /// The id the reply carries.
    pub id: u32,
    /// The skill word (`DialogUpdate::Button`'s).
    pub skill: u32,
}

/// The open dialog.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Dialog {
    /// The reply opcode.
    pub mode: DialogMode,
    /// The speaker.
    pub agent: u32,
    /// The coded body; `None` when it did not validate.
    pub body: Option<WireText>,
    /// The options, in arrival order.
    pub options: Vec<DialogOption>,
    /// Bumped when a new dialog opens (a finalize; the window rebuilds on it).
    /// Options append without bumping it, so a cache of the options keys on
    /// `(generation, options.len())`.
    pub generation: u32,
}

/// An option picked: what to send.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct DialogResponse {
    /// `Use` → `CtoS 83`, `Interact` → `CtoS 59`.
    pub mode: DialogMode,
    /// The option id.
    pub option: u32,
}

/// The accumulating body and the open dialog.
#[derive(Clone, Debug, Default)]
pub struct NpcDialogs {
    pending: Vec<u16>,
    open: Option<Dialog>,
    generation: u32,
}

/// The longest body kept, units (a bound on the accumulator, OURS).
pub const MAX_BODY_UNITS: usize = 4096;

impl NpcDialogs {
    /// An empty session.
    pub fn new() -> Self {
        Self::default()
    }

    /// The open dialog.
    pub const fn open(&self) -> Option<&Dialog> {
        self.open.as_ref()
    }

    /// Applies one message; `true` when the open dialog changed.
    pub fn apply(&mut self, update: DialogUpdate) -> bool {
        match update {
            DialogUpdate::Data { units } => {
                let room = MAX_BODY_UNITS.saturating_sub(self.pending.len());
                self.pending.extend(units.into_iter().take(room));
                false
            }
            DialogUpdate::Finalize { mode, agent } => {
                let units = std::mem::take(&mut self.pending);
                if units.is_empty() {
                    return self.open.take().is_some();
                }
                self.generation = self.generation.wrapping_add(1);
                self.open = Some(Dialog {
                    mode,
                    agent,
                    body: coded(units),
                    options: Vec::new(),
                    generation: self.generation,
                });
                true
            }
            DialogUpdate::Button {
                icon,
                units,
                id,
                skill,
            } => {
                let Some(open) = self.open.as_mut() else {
                    return false;
                };
                open.options.push(DialogOption {
                    icon,
                    text: coded(units),
                    id,
                    skill,
                });
                true
            }
        }
    }

    /// The player picked `option`: the dialog closes (one reply per dialog) and
    /// the reply is returned, `None` when no dialog is open or the option is
    /// not one of its.
    pub fn respond(&mut self, option: u32) -> Option<DialogResponse> {
        let open = self
            .open
            .take_if(|d| d.options.iter().any(|o| o.id == option))?;
        Some(DialogResponse {
            mode: open.mode,
            option,
        })
    }

    /// The player picked the option made from a body anchor (`<a=option>`,
    /// its id is the anchor's, not one of [`Dialog::options`]): the dialog
    /// closes and the reply is returned, `None` when no dialog is open.
    pub fn respond_anchor(&mut self, option: u32) -> Option<DialogResponse> {
        let open = self.open.take()?;
        Some(DialogResponse {
            mode: open.mode,
            option,
        })
    }

    /// Forgets everything (a new instance).
    pub fn clear(&mut self) {
        self.pending.clear();
        self.open = None;
    }
}
