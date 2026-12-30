//! The Skills window's skill card: the selected skill, docked at the list's
//! bottom, [`CARD_H`] tall.
//!
//! It shows the skill's icon, its name, a tag ("(Known)", else "(Unlocked)",
//! hidden otherwise), its stats ([`STATS`]: sacrifice / upkeep / overcast,
//! energy or adrenaline, activation, recharge) and its description (with an
//! agent, at its attributed level). They are placed by the form
//! `GmCtlSkList-Description-Tag` (with a tag) or `-NoTag`.
//!
//! Eden's: one control draws every part; the description is drawn in its
//! rect, not a scrolled view; the description is the skill's range form
//! (assumed: the unlock page's agent levels are not at hand); the tag's text
//! style is the list row's (assumed).

use eden_client::ui_forms::{UiForm, UiForms};
use eden_client::ui_strings::StringKey;

use super::super::forms::plain::PlainForms;
use super::super::forms::{FormSpace, SafeZone, default_rect};
use super::super::skin::{self, ImageCell};
use super::super::strings::{Shown, TextSlot, shown, slot_values};
use super::super::text::{self as gwtext, LayoutFlags, TextRequest, effect};
use super::super::widgets::skill_tooltip::{STAT_ICONS, STAT_STYLE, StatType, stats_for};
use super::super::{Blend, Control, DrawList, FrameView, Rect, Resources, Unit};
use super::{NAME_STYLE, SkillView, parts};

/// The card's height.
pub const CARD_H: Unit = 145.0;

/// The name's text style and colour: the list title's.
const CARD_NAME_STYLE: u32 = super::TITLE_STYLE;
const CARD_NAME_COLOUR: [u8; 4] = [0xff, 0xea, 0xb8, 0xff];

/// The form with a tag.
const FORM_TAG: &str = "GmCtlSkList-Description-Tag";
/// The form without one.
const FORM_NO_TAG: &str = "GmCtlSkList-Description-NoTag";

/// Eden's own layout, for a run without the archive.
pub(in crate::game) static PLAIN: PlainForms = PlainForms::new(
    "\
[GmCtlSkList-Description-Tag] 400 145
26 ImgIcon:58 TxtName~ TxtTag~:100
26 ImgIcon:58 SkillStat1:40 SkillStat2:40 SkillStat3:40 SkillStat4:40 .
*  TxtDesc
[GmCtlSkList-Description-NoTag] 400 145
26 ImgIcon:58 TxtName~
26 ImgIcon:58 SkillStat1:40 SkillStat2:40 SkillStat3:40 SkillStat4:40 .
*  TxtDesc",
);

/// The stat boxes in form order, each the stat kinds it shows.
pub const STATS: [(&str, &[StatType]); 4] = [
    (
        "SkillStat1",
        &[StatType::Sacrifice, StatType::Upkeep, StatType::Overcast],
    ),
    ("SkillStat2", &[StatType::Energy, StatType::Adrenaline]),
    ("SkillStat3", &[StatType::Activation]),
    ("SkillStat4", &[StatType::Recharge]),
];

/// What the card shows: the selected skill.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct CardView {
    /// The skill and its row.
    pub skill: SkillView,
    /// `TxtTag`'s text ("(Unlocked)", "(Known)"); `None` hides it.
    pub tag: Option<StringKey>,
    /// `TxtDesc`'s text (the skill's description key).
    pub description: StringKey,
}

/// The card (the skill card), blank with no skill.
#[derive(Debug, Default)]
pub struct SkillCard {
    view: Option<CardView>,
    name: Option<TextSlot>,
    tag: Option<TextSlot>,
    description: Option<TextSlot>,
    /// The archive's forms when they hold the two sections.
    forms: Option<UiForms>,
}

impl SkillCard {
    /// A blank card placed from `forms` (or [`PLAIN`]).
    #[must_use]
    pub fn new(forms: Option<&UiForms>) -> Self {
        let forms = forms.filter(|f| f.form(FORM_TAG).is_some()).cloned();
        Self {
            forms,
            ..Self::default()
        }
    }

    /// Shows `view`.
    pub fn set(&mut self, view: Option<CardView>) {
        if self.view == view {
            return;
        }
        self.name = view.map(|v| TextSlot::new(StringKey::Id(v.skill.row.name)));
        self.tag = view.and_then(|v| v.tag).map(TextSlot::new);
        self.description = view.map(|v| TextSlot::new(v.description));
        self.view = view;
    }

    /// What it shows (tests).
    #[must_use]
    pub const fn view(&self) -> Option<CardView> {
        self.view
    }

    /// The form its children are placed from.
    fn form(&self) -> Option<&UiForm> {
        let name = if self.tag.is_some() {
            FORM_TAG
        } else {
            FORM_NO_TAG
        };
        PLAIN.or(self.forms.as_ref(), name).form(name)
    }

    /// Child `name`'s absolute rect in the card `r`, `native_h` for a zero-high text line.
    fn child(
        form: &UiForm,
        name: &'static str,
        r: Rect,
        native_h: Unit,
        root: [Unit; 2],
    ) -> Option<Rect> {
        let ctl = form.control(name)?;
        #[allow(
            clippy::cast_possible_truncation,
            clippy::cast_sign_loss,
            reason = "frame units"
        )]
        let space = FormSpace {
            parent: [r.w.max(0.0) as u32, r.h.max(0.0) as u32],
            root,
            origin: [0, 0],
            safe: SafeZone::NONE,
        };
        let at = default_rect(form, ctl, &space, [0.0, native_h], [0.0, 0.0]);
        Some(at.translate([r.x, r.y]))
    }
}

impl Control for SkillCard {
    fn kind(&self) -> &'static str {
        "skill_card"
    }

    #[allow(clippy::too_many_lines, reason = "one draw per child")]
    fn draw(&self, view: &FrameView<'_>, out: &mut DrawList, res: &mut Resources) {
        let Some(card) = self.view else {
            return;
        };
        let Some(form) = self.form() else {
            return;
        };
        let r = view.rect;
        let root = view.scale.screen;
        if let Some(icon) = Self::child(form, "ImgIcon", r, 0.0, root) {
            card.skill.draw_icon(icon, out, res, view.scale);
        }
        let stats = stats_for(&card.skill.row, card.skill.energy);
        for (k, (name, kinds)) in (0u32..).zip(STATS) {
            let Some(stat) = stats.iter().find(|s| kinds.contains(&s.kind)) else {
                continue;
            };
            let Some(col) = Self::child(form, name, r, 0.0, root) else {
                continue;
            };
            let icon = super::STAT_ICON;
            let at = Rect::new(col.right() - icon, col.y + (col.h - icon) * 0.5, icon, icon);
            skin::image(
                out,
                res,
                STAT_ICONS,
                Some(ImageCell {
                    index: stat.kind.icon_cell(),
                    cell: [16, 16],
                    sheet: [128, 32],
                }),
                at,
                view.scale,
                [0xff; 4],
                Blend::Alpha,
            );
            parts::line(
                &stat.value,
                u32::MAX.saturating_sub(k),
                Rect::new(col.x, col.y, (at.x - col.x).max(0.0), col.h),
                STAT_STYLE,
                effect::SHADOW,
                [0xff; 4],
                LayoutFlags::RIGHT | LayoutFlags::V_CENTRE,
                view,
                out,
                res,
            );
        }
        for (slot, name, style, colour) in [
            (
                self.name.as_ref(),
                "TxtName",
                CARD_NAME_STYLE,
                CARD_NAME_COLOUR,
            ),
            (
                self.tag.as_ref(),
                "TxtTag",
                NAME_STYLE,
                super::STATUS_COLOUR,
            ),
        ] {
            let Some((text, generation)) = slot.and_then(|s| shown(s, res.strings())) else {
                continue;
            };
            let line = super::super::screens::char_select::text_height(style, view.scale);
            let Some(at) = Self::child(form, name, r, line, root) else {
                continue;
            };
            let flags = if name == "TxtTag" {
                LayoutFlags::RIGHT
            } else {
                0
            };
            parts::line(
                text.rich(),
                generation,
                at,
                style,
                effect::SHADOW,
                colour,
                flags,
                view,
                out,
                res,
            );
        }
        if let (Some((text, generation)), Some(at)) = (
            self.description
                .as_ref()
                .and_then(|s| shown(s, res.strings())),
            Self::child(form, "TxtDesc", r, 0.0, root),
        ) {
            let slots = match &text {
                Shown::Text(resolved) => slot_values(resolved),
                Shown::Digits(_) => Vec::new(),
            };
            let req = TextRequest {
                text: text.rich(),
                rect: at,
                style: u32::MAX,
                extra_effects: 0,
                colour: None,
                flags: LayoutFlags(0),
                hovered_anchor: None,
                slots: &slots,
                frame: view.id,
                generation,
            };
            let _ = gwtext::frame_text(out, res, &req, view);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// The card's children stand clear of each other: the four stats on one
    /// row right of the icon, the name left of the tag, the description under
    /// them to the card's edges. Fails when a tagged card takes the `NoTag`
    /// form (the name runs under the tag).
    #[test]
    #[allow(clippy::float_cmp, reason = "one row, one y")]
    fn the_card_places_its_children_as_the_form_does() {
        let mut card = SkillCard::new(None);
        card.tag = Some(TextSlot::new(StringKey::Id(1)));
        let form = card.form().expect("tag form");
        let r = Rect::new(10.0, 20.0, 430.0, CARD_H);
        let at = |name| SkillCard::child(form, name, r, 14.0, [1280.0, 800.0]).expect(name);
        let (icon, tag, name) = (at("ImgIcon"), at("TxtTag"), at("TxtName"));
        assert_eq!((icon.x, icon.y, icon.w), (r.x, r.y, icon.h));
        let stats = STATS.map(|(name, _)| at(name));
        assert!(stats[0].x >= icon.right());
        for (a, b) in stats.iter().zip(stats.iter().skip(1)) {
            assert!(b.x >= a.right() && b.y == a.y, "{a:?} {b:?}");
        }
        assert_eq!(tag.right(), r.right());
        assert!(name.right() <= tag.x, "{name:?} under {tag:?}");
        let text = at("TxtDesc");
        assert!(text.y >= icon.bottom() && text.y >= stats[0].bottom());
        assert_eq!(
            (text.x, text.right(), text.bottom()),
            (r.x, r.right(), r.bottom())
        );
    }
}
