//! The one diagnostics channel out of `eden-ui`: a returned value.
//!
//! `eden-ui` cannot log, so a caller asks for a [`Probe`] (what is under a
//! pixel) or a [`Snapshot`] (every frame). Every row is `Copy + 'static` with
//! no lifetime, so it can hold only numbers and `&'static str`; the
//! compile-time test below enforces it. A frame showing runtime text appears as
//! [`TextSource::Runtime`], never as its content or its length; a typed edit as
//! [`TextSource::Typed`], a masked credential edit as
//! [`TextSource::Credential`] (`masked`, nothing else).

use super::scale::{DeviceRect, UiScale};
use super::tree::{FrameId, Tree};

/// Where a frame's text comes from.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum TextSource {
    /// No text.
    None,
    /// Authored text: the coded text id, or a demo literal index.
    Authored(u32),
    /// Runtime text (a name, a chat line). Its content never leaves the crate.
    Runtime,
    /// Text the user types into an edit control:
    /// runtime text, and nothing derived from it (length, caret, selection)
    /// is ever shown.
    Typed,
    /// A masked credential edit (the login screen's password):
    /// typed text under every [`Self::Typed`] rule. The probe shows `masked`
    /// and nothing else: no text, no length, no emptiness.
    Credential,
}

impl TextSource {
    /// The probe's tag for it: `none`, `authored:<id>`, `runtime`,
    /// `runtime:typed`, `masked`. Callers
    /// print this rather than matching, so a new source is not a break.
    pub fn label(self) -> String {
        match self {
            Self::None => "none".to_owned(),
            Self::Authored(id) => format!("authored:{id}"),
            Self::Runtime => "runtime".to_owned(),
            Self::Typed => "runtime:typed".to_owned(),
            Self::Credential => "masked".to_owned(),
        }
    }

    /// Typed by the user ([`Self::Typed`] or [`Self::Credential`]): nothing
    /// derived from the text may be shown.
    pub fn is_typed(self) -> bool {
        matches!(self, Self::Typed | Self::Credential)
    }
}

/// A frame's enabled state as the probe shows it.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Enabled {
    /// Enabled, with every ancestor.
    On,
    /// It or an ancestor is disabled.
    Off,
    /// Enabled but for a credential gate ([`Tree::set_credential_gate`],
    /// credential gate): whether the gate is open is never shown, since it is derived
    /// from the login fields' emptiness.
    CredentialGated,
}

impl Enabled {
    /// The probe's tag for it: `1`, `0`, `credential-gated`. Callers print
    /// this rather than matching.
    pub fn label(self) -> &'static str {
        match self {
            Self::On => "1",
            Self::Off => "0",
            Self::CredentialGated => "credential-gated",
        }
    }
}

/// One frame's observable state.
#[derive(Clone, Copy, Debug, PartialEq)]
#[allow(clippy::struct_excessive_bools)] // independent observable states, not a mode
pub struct ProbeRow {
    /// The frame.
    pub id: FrameId,
    /// Its Eden-authored kind tag (`Control::kind`).
    pub kind: &'static str,
    /// Its authored frame name (`Tree::set_identity`), never runtime text.
    pub name: Option<&'static str>,
    /// Its child code (`child_offset_id`).
    pub code: Option<u32>,
    /// Its parent (`None` for the root; the root for a popup).
    pub parent: Option<FrameId>,
    /// Depth below the root (the root is 0).
    pub depth: u16,
    /// This is the focused top-level window ([`Tree::focused_window`]).
    pub focused: bool,
    /// The drawn skin extent in device px, when the control reports one
    /// (`Control::skin_rect`); `rect` stays the frame rect.
    pub skin: Option<DeviceRect>,
    /// Resizable in x, in y (the frame's `Nonclient`; both false without one).
    /// The grip regions themselves are [`grip_rects`].
    pub resizable: [bool; 2],
    /// Absolute rect, device pixels.
    pub rect: DeviceRect,
    /// Hovered.
    pub hovered: bool,
    /// Pressed.
    pub pressed: bool,
    /// Enabled (with every ancestor), or credential-gated. A
    /// [`Enabled::CredentialGated`] row reports `hovered`, `pressed` and
    /// `focused` as `false`: the label is its only state fact.
    pub enabled: Enabled,
    /// Text class.
    pub text: TextSource,
}

/// The frames under one pixel, root first, innermost last.
#[derive(Clone, Debug, PartialEq)]
pub struct Probe(pub Vec<ProbeRow>);

/// Every frame in paint order (z-order), with the scale it was laid out at.
#[derive(Clone, Debug, PartialEq)]
pub struct Snapshot {
    /// The scale, inputs included.
    pub scale: UiScale,
    /// One row per frame, painted first first.
    pub rows: Vec<ProbeRow>,
}

fn row(tree: &Tree, id: FrameId) -> Option<ProbeRow> {
    let (kind, rect, hovered, pressed, enabled, text) = tree.facts(id)?;
    let enabled = match (enabled, tree.is_credential_gated(id)) {
        (false, _) => Enabled::Off,
        (true, true) => Enabled::CredentialGated,
        (true, false) => Enabled::On,
    };
    // A credential-gated frame's state facts are the one label:
    // the tree delivers it every event ungated, so they would not differ
    // anyway, but no reader has to know that.
    let gated = enabled == Enabled::CredentialGated;
    Some(ProbeRow {
        id,
        kind,
        name: tree.name(id),
        code: tree.code(id),
        parent: tree.parent(id),
        depth: tree.depth(id),
        focused: !gated && tree.focused_window() == Some(id),
        skin: tree.skin_rect(id).map(|r| tree.scale().to_device(r)),
        resizable: tree.resizable(id),
        rect: tree.scale().to_device(rect),
        hovered: !gated && hovered,
        pressed: !gated && pressed,
        enabled,
        text,
    })
}

/// What is under a device pixel, by the tree's own hit rule.
#[allow(clippy::cast_precision_loss)] // pixel coordinates
pub fn probe(tree: &Tree, at_device_px: [i32; 2]) -> Probe {
    let p = tree
        .scale()
        .to_frame([at_device_px[0] as f32, at_device_px[1] as f32]);
    Probe(
        tree.hit_path(p)
            .into_iter()
            .filter_map(|id| row(tree, id))
            .collect(),
    )
}

/// The exact resize-grip hit regions of frame `id`, device px: what F6 should
/// outline. They come from the hit-test's own code path (`Tree::grip_rects`),
/// so they follow any change to the grip geometry. Empty when not resizable.
pub fn grip_rects(tree: &Tree, id: FrameId) -> Vec<DeviceRect> {
    tree.grip_rects(id)
        .into_iter()
        .map(|r| tree.scale().to_device(r))
        .collect()
}

/// Every frame.
pub fn snapshot(tree: &Tree) -> Snapshot {
    Snapshot {
        scale: *tree.scale(),
        rows: tree
            .paint_order()
            .into_iter()
            .filter_map(|id| row(tree, id))
            .collect(),
    }
}

#[cfg(test)]
mod tests;
