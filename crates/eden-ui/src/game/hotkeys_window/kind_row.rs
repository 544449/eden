//! The value row of each kind: its fields' places and prompts.

use super::super::strings::StringState;
use super::super::text::{LayoutFlags, TextRequest};
use super::super::{FrameId, Rect, Resources, Unit, text};
use super::model::{
    BUFF_OTHER, EQUIP_PARTS, EditorKind, FLAG_PARTS, MOVE_PARTS, PARTS, TARGET_TYPES,
};
use super::{PAD, key};
use eden_client::eden_text::EdenText;

/// The value row for `kind` with its name
/// field (GWToolbox draws it under the value; Eden's row has the room): the
/// value's rect, the number fields', the name's (`None`: no name) and its
/// prompt. Dialog: the name in the free list slot left of the value;
/// Target: the right half of the value; Move: a fifth number slot. `wide`:
/// the kind's wide list (Drop/Use Buff's "Skill", Use Item's "Use By"),
/// the fields after it; `channel`: the channel list's place.
#[allow(clippy::many_single_char_names, reason = "rect names")]
pub(super) fn name_rects(
    v: Rect,
    parts: [Rect; PARTS],
    kind: EditorKind,
    [wide, channel]: [Rect; 2],
) -> (Rect, [Rect; PARTS], Option<Rect>, Option<EdenText>) {
    match kind {
        // The Skill ID right of the wider
        // "Skill" list.
        EditorKind::DropUseBuff { .. } => {
            let x = wide.right() + PAD;
            (
                Rect {
                    x,
                    w: (v.right() - x).max(0.0),
                    ..v
                },
                parts,
                None,
                None,
            )
        }
        EditorKind::Dialog => {
            let left = Rect::new(channel.x, v.y, channel.w, v.h);
            (
                v,
                parts,
                Some(left),
                Some(EdenText::HotkeysDialogNamePrompt),
            )
        }
        // After the "Use By" list, the bag and slot
        // fields (the first two number slots, moved), no name.
        EditorKind::Item { by_slot: true } | EditorKind::EquipItem { by_item: false } => {
            let shift = (wide.right() + PAD - parts[0].x).max(0.0);
            (
                v,
                parts.map(|p| Rect {
                    x: p.x + shift,
                    ..p
                }),
                None,
                None,
            )
        }
        // …: the model id and the Item Name halves after it.
        EditorKind::Item { by_slot: false } => {
            let x = wide.right() + PAD;
            let half = ((v.right() - x - PAD) * 0.5).max(0.0);
            (
                Rect { x, w: half, ..v },
                parts,
                Some(Rect::new(x + half + PAD, v.y, half, v.h)),
                Some(EdenText::HotkeysItemNamePrompt),
            )
        }
        EditorKind::Target { .. } => {
            let half = (v.w - PAD) * 0.5;
            let value = Rect { w: half, ..v };
            let name = Rect::new(v.x + half + PAD, v.y, half, v.h);
            (
                value,
                parts,
                Some(name),
                Some(EdenText::HotkeysTargetLabelPrompt),
            )
        }
        // x, y, range, from and the name share the row by their prompts'
        // lengths ([`MOVE_SHARES`]).
        EditorKind::Move { .. } => {
            let (x0, right) = (parts[0].x, parts[PARTS - 1].right());
            #[allow(clippy::cast_precision_loss, reason = "five fields")]
            let room = (right - x0 - PAD * PARTS as Unit).max(0.0);
            let total: Unit = MOVE_SHARES.iter().sum();
            let mut x = x0;
            let mut fields = [Rect::default(); PARTS + 1];
            for (f, share) in fields.iter_mut().zip(MOVE_SHARES) {
                let w = room * share / total;
                *f = Rect::new(x, parts[0].y, w, parts[0].h);
                x += w + PAD;
            }
            let [a, b, c, d, name] = fields;
            (
                v,
                [a, b, c, d],
                Some(name),
                Some(EdenText::HotkeysMoveNamePrompt),
            )
        }
        _ => (v, parts, None, None),
    }
}

/// `Move`'s fields' shares of their row: x, y, "Trigger within range",
/// "Distance from location", Name (**OURS**).
const MOVE_SHARES: [Unit; PARTS + 1] = [1.0, 1.0, 3.0, 3.5, 1.5];

/// The value row with its label column (the channel list's slot) at least
/// `col` wide: the column, the value after it and the number fields
/// across the value (**OURS**: the column fits its widest list row and the
/// Dialog Name prompt).
pub(super) fn label_row(
    channel: Rect,
    v: Rect,
    parts: [Rect; PARTS],
    col: Unit,
) -> (Rect, Rect, [Rect; PARTS]) {
    let col = channel.w.max(col);
    let x = channel.x + col + PAD;
    if x <= v.x {
        return (channel, v, parts);
    }
    let right = v.right();
    let value = Rect {
        x,
        w: (right - x).max(0.0),
        ..v
    };
    #[allow(clippy::cast_precision_loss, reason = "four fields")]
    let quarter = ((right - x - (PARTS - 1) as Unit * PAD) / PARTS as Unit).max(0.0);
    let mut at = x;
    let parts = parts.map(|p| {
        let r = Rect {
            x: at,
            w: quarter,
            ..p
        };
        at += quarter + PAD;
        r
    });
    (Rect { w: col, ..channel }, value, parts)
}

/// `t`'s one-line width in `frame`'s font, as an edit box or a list row
/// draws it; `None` while it is pending.
pub(super) fn field_text_w(
    res: &mut Resources,
    scale: &super::super::UiScale,
    t: EdenText,
    frame: FrameId,
) -> Option<Unit> {
    let key = key(t);
    let StringState::Ready(s) = res.strings().get(key) else {
        return None;
    };
    let rich = s.rich().clone();
    let req = TextRequest {
        text: &rich,
        rect: Rect::default(),
        style: u32::MAX,
        extra_effects: 0,
        colour: None,
        flags: LayoutFlags(LayoutFlags::V_CENTRE | LayoutFlags::NO_WRAP),
        hovered_anchor: None,
        slots: &[],
        frame,
        generation: 0,
    };
    Some(text::measure(res, &req, scale)[0])
}

/// `kind`'s value prompt, and whether the channel list and the value show.
pub(super) fn value_prompt(kind: EditorKind) -> (bool, bool, EdenText) {
    match kind {
        EditorKind::Chat { .. } => (true, true, EdenText::HotkeysMessagePrompt),
        EditorKind::Item { by_slot } => (false, !by_slot, EdenText::HotkeysModelPrompt),
        EditorKind::Dialog => (false, true, EdenText::HotkeysDialogPrompt),
        EditorKind::Target { target } => {
            let prompt = TARGET_TYPES
                .get(target)
                .map_or(EdenText::HotkeysTargetNpcPrompt, |&(_, p)| p);
            (false, true, prompt)
        }
        EditorKind::DropUseBuff { preset } => {
            (false, preset == BUFF_OTHER, EdenText::HotkeysSkillPrompt)
        }
        EditorKind::Tick
        | EditorKind::FlagHero
        | EditorKind::EquipItem { .. }
        | EditorKind::Move { .. }
        | EditorKind::CommandPet { .. }
        | EditorKind::Toggle { .. }
        | EditorKind::Group
        | EditorKind::Action { .. } => (false, false, EdenText::HotkeysMessagePrompt),
        EditorKind::UiKey => (false, true, EdenText::HotkeysActionPrompt),
    }
}

/// `kind`'s number fields' prompts (`None`: hidden).
pub(super) const fn part_prompts(kind: EditorKind) -> [Option<EdenText>; PARTS] {
    match kind {
        EditorKind::FlagHero => FLAG_PARTS,
        EditorKind::EquipItem { by_item: false } | EditorKind::Item { by_slot: true } => {
            EQUIP_PARTS
        }
        EditorKind::Move { .. } => MOVE_PARTS,
        _ => [None; PARTS],
    }
}

/// Every kind's prompted layout, for [`HotkeysWindow::measure`]: each kind
/// with each prompt it can show.
pub(super) const PROMPTED_KINDS: [EditorKind; 12] = [
    EditorKind::Chat { channel: 0 },
    EditorKind::Item { by_slot: false },
    EditorKind::Item { by_slot: true },
    EditorKind::Dialog,
    EditorKind::Target { target: 0 },
    EditorKind::Target { target: 1 },
    EditorKind::Target { target: 2 },
    EditorKind::DropUseBuff { preset: BUFF_OTHER },
    EditorKind::FlagHero,
    EditorKind::EquipItem { by_item: false },
    EditorKind::Move { to_target: false },
    EditorKind::UiKey,
];
