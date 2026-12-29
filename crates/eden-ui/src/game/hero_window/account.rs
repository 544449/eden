//! The Hero window's account page: the account ladder.
//!
//! An intro text ([`INTRO`]); above it the account name's line ([`NAME_TEXT`]),
//! shown when the account data has a name; below, a list with the header
//! [`HEADER`] (style 8) and one stat line ([`LADDER_STAT`]) holding that stat's
//! word of the account data ([`STAT_FIELDS`]). `StoC 48` carries the name and
//! the six words; `49` / `50` update the name / the words ([`AccountView`]).
//!
//! The name line and the intro are docked across the top, each followed by a
//! default text height; the list takes its native width, at least 120
//! ([`AccountPage::layout`]).
//!
//! Eden's divergences, recorded: the stat's tip (`0xf697`… table)
//! is not drawn; the list's own box art (`0xafc`) is not known.

use eden_client::ui_strings::StringKey;

use super::pages::{StatLine, line_h};
use crate::game::measure::{Measure, label_size};
use crate::game::screens::char_select::text_height;
use crate::game::strings::TextSlot;
use crate::game::text::{LabelText, LayoutFlags};
use crate::game::widgets::label::Label;
use crate::game::{FrameId, FrameSpec, Rect, Resources, TextSource, Tree, Unit};

/// The intro text.
pub const INTRO: u32 = 0xea2a;
/// The account name's line: `%str1%` the account name.
pub const NAME_TEXT: u32 = 0xea2b;
/// The stat list's header.
pub const HEADER: u32 = 0x1_0bf8;
/// The header's text style.
pub const HEADER_STYLE: u32 = 8;
/// The one stat listed.
pub const LADDER_STAT: usize = 2;
/// The stat labels.
pub const STAT_LABELS: [u32; 6] = [0x1_0bf3, 0xf0df, 0x1_0bf6, 0xea2d, 0xea2e, 0xf0e0];
/// Each stat's word of `StoC 48`'s six.
pub const STAT_FIELDS: [usize; 6] = [4, 1, 5, 3, 2, 0];
/// The stat list's least width.
const LIST_MIN_W: Unit = 120.0;

/// What the page shows.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct AccountView {
    /// [`NAME_TEXT`] with the name; `None` hides the name line.
    pub name: Option<StringKey>,
    /// `StoC 48`'s six words; `None` before it.
    pub stats: Option<[u32; 6]>,
}

/// The ladder stat's value: its word of `stats`.
#[must_use]
pub fn ladder_value(stats: &[u32; 6]) -> Option<u32> {
    let field = STAT_FIELDS.get(LADDER_STAT)?;
    stats.get(*field).copied()
}

/// The page's frames.
#[derive(Clone, Copy, Debug)]
pub struct AccountPage {
    name: FrameId,
    intro: FrameId,
    header: FrameId,
    stat: FrameId,
}

fn text(tree: &mut Tree, body: FrameId, key: StringKey, style: u32, flags: u32) -> FrameId {
    let id = tree.add(
        body,
        FrameSpec::new(
            Rect::default(),
            Box::new(Label::new(
                LabelText::Client(TextSlot::new(key)),
                TextSource::Runtime,
                style,
                0,
                LayoutFlags(flags),
            )),
        ),
    );
    tree.set_mouse_enabled(id, false);
    id
}

impl AccountPage {
    /// The frames under the page's `body`; the name line hidden.
    pub fn open(tree: &mut Tree, body: FrameId) -> Self {
        let name = text(tree, body, StringKey::Id(NAME_TEXT), u32::MAX, 0);
        tree.set_visible(name, false);
        let intro = text(tree, body, StringKey::Id(INTRO), u32::MAX, 0);
        let header = text(
            tree,
            body,
            StringKey::Id(HEADER),
            HEADER_STYLE,
            LayoutFlags::NO_WRAP,
        );
        let label = STAT_LABELS.get(LADDER_STAT).copied().unwrap_or(0);
        let stat = tree.add(
            body,
            FrameSpec::new(Rect::default(), Box::new(StatLine::with_label(label))),
        );
        tree.set_mouse_enabled(stat, false);
        Self {
            name,
            intro,
            header,
            stat,
        }
    }

    /// The ladder stat's line frame.
    #[must_use]
    pub const fn stat_frame(&self) -> FrameId {
        self.stat
    }

    /// Sets the name and the stat's value.
    pub fn set(&self, tree: &mut Tree, view: &AccountView) {
        if let Some(key) = view.name
            && let Some(l) = tree.control_mut::<Label>(self.name)
        {
            l.set_key(key);
        }
        tree.set_visible(self.name, view.name.is_some());
        let value = view.stats.as_ref().and_then(ladder_value);
        if let (Some(v), Some(l)) = (value, tree.control_mut::<StatLine>(self.stat)) {
            l.set_value(i32::try_from(v).unwrap_or(i32::MAX));
        }
    }

    /// Places the page over a body `w` wide from `[x0, y0]`: the texts wrapped
    /// at the width (one line each until `res` measures them). Returns the
    /// last frame's bottom: the page's height in its view.
    pub fn layout(
        &self,
        tree: &mut Tree,
        [x0, y0]: [Unit; 2],
        w: Unit,
        mut res: Option<&mut Resources>,
    ) -> Unit {
        let scale = *tree.scale();
        let t = text_height(u32::MAX, &scale);
        let mut y = y0;
        for (id, key) in [(self.name, None), (self.intro, Some(StringKey::Id(INTRO)))] {
            if !tree.visible(id) {
                continue;
            }
            let measured = key.zip(res.as_deref_mut()).and_then(|(key, r)| {
                label_size(
                    r,
                    &scale,
                    &LabelText::Client(TextSlot::new(key)),
                    &[],
                    Measure::wrapped(u32::MAX, w),
                )
            });
            let h = measured.map_or(t, |s| s[1].max(t));
            tree.set_rect(id, Rect::new(x0, y, w, h));
            y += h + t;
        }
        // The list at its native size, at least 120 wide: its stat line's
        // (`StatLine::native_width`), so the value sits after the label (the
        // list's own border is taken as none).
        let native = res.and_then(|r| {
            tree.control_mut::<StatLine>(self.stat)
                .and_then(|l| l.native_width(r, &scale))
        });
        let list_w = native.unwrap_or(0.0).max(LIST_MIN_W);
        let header_h = text_height(HEADER_STYLE, &scale);
        tree.set_rect(self.header, Rect::new(x0, y, list_w, header_h));
        let stat_h = line_h(&scale);
        tree.set_rect(self.stat, Rect::new(x0, y + header_h, list_w, stat_h));
        y + header_h + stat_h
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Stat 2 reads the sixth word.
    #[test]
    fn the_ladder_stat_is_the_sixth_word() {
        assert_eq!(ladder_value(&[1, 2, 3, 4, 5, 6]), Some(6));
    }
}
