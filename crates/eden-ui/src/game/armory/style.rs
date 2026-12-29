//! The Armory's appearance column (**OURS**: the character creation screen's
//! appearance rows, one row per char-create choice): the
//! creation screen's own controls, one row each, restyling the previewed
//! character — drawn, never sent.
//!
//! - Hair style, hair colour, face, skin: the appearance pick ([`AppearancePick`], label
//!   `0x19f`..), its faces creation dolls (`create_scene`).
//! - Height: the creation screen's height slider ([`HeightSlider`], "Body Scale" `0x1a2`), on a
//!   short ruler.
//! - Sex, profession: a drop list (`widgets::drop_list::DropList`) of the creation screen's texts
//!   ("Male" `0x1a5` / "Female" `0x1a4`; the profession's name), under the Sex / Profession pages'
//!   titles (`StateTitle`) on the picks' header art.
//!
//! The picks offer the makeover's ranges (every race's styles, the hair style limits,
//! `eden_client::armory::style`), up to 32 faces a pick; an expanded pick is whole faces high at
//! the column's width (the face's side at that width), and the rows below it move down; the column
//! scrolls.
//!
//! Divergences, recorded: the picks are stacked and one is expanded at a
//! time by a press (the client puts them two by two and expands on hover;
//! stacked, a hover would re-stack the column under the pointer); the Sex and
//! Profession pages' card rings do not fit a column, so their choices are drop
//! lists.

use eden_client::profession_string_id;
use eden_client::ui_creation::AppearanceProperty;

use super::super::screens::char_create::appearance::{
    self as picks, AppearancePick, EXTRA_H, FACE_GAP, FACE_SPARE_W, LABEL_H, PICK_LABELS,
};
use super::super::screens::char_create::body::{HEIGHT_SOUND, HeightSlider, height_of_index};
use super::super::screens::char_create::pages::SEX_TEXT;
use super::super::screens::char_create::{STATE_TITLES, art};
use super::super::text::{LabelText, LayoutFlags};
use super::super::widgets::drop_list::DropList;
use super::super::widgets::label::Label;
use super::super::{
    Control, DrawList, FrameId, FrameSpec, FrameView, Notify, Rect, Resources, TextSource, Tree,
    UiSound, Unit,
};

/// The creation screen's professions, profession id 1..=10.
pub const PROFESSIONS: std::ops::RangeInclusive<u8> = 1..=10;
/// The Sex and Profession pages' titles (`STATE_TITLES` by `CreateState`).
const SEX_TITLE: u32 = STATE_TITLES[2];
const PROFESSION_TITLE: u32 = STATE_TITLES[1];
/// The height row (**OURS**): the ruler's length and its ends' inset.
const HEIGHT_ROW: Unit = 130.0;
const HEIGHT_PAD: Unit = 16.0;
/// The most faces a pick shows: the makeover's ranges reach 32 hair styles (the most hair styles);
/// a stored hair style is `< 0x40`.
const MAKEOVER_MAX_FACES: u8 = 0x40;
/// The gap between two rows (**OURS**).
const ROW_GAP: Unit = 4.0;
/// The "Body Scale" label's height.
const HEIGHT_LABEL_H: Unit = 50.0;
/// The picks' label style, colour and effect.
const HEADER_STYLE: u32 = 8;
const HEADER_EFFECT: u32 = 0x10;

/// What the column shows: the previewed character as the creation screen's
/// controls show it.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct StyleRows {
    /// The four picks in [`AppearanceProperty::PICKERS`] order: the option
    /// count and the selected option.
    pub picks: [(u8, Option<u8>); 4],
    /// The expanded pick (its faces show).
    pub expanded: usize,
    /// `-8..=7`.
    pub height: i8,
    /// 0 male, 1 female.
    pub sex: u8,
    /// The profession id.
    pub profession: u8,
}

/// What a row reported.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum StyleNotify {
    /// A collapsed pick pressed: expand it.
    Expand(usize),
    /// A face picked: pick `pick`'s option `index`.
    Pick {
        /// The pick ([`AppearanceProperty::PICKERS`] index).
        pick: usize,
        /// The option.
        index: u8,
    },
    /// The height.
    Height(i8),
    /// The sex.
    Sex(u8),
    /// The profession.
    Profession(u8),
}

/// A row's title on the picks' header art.
#[derive(Debug)]
struct RowHeader {
    label: Label,
}

impl Control for RowHeader {
    fn kind(&self) -> &'static str {
        "armory_style_header"
    }

    /// As a pick draws its label (the header art behind it).
    fn draw(&self, view: &FrameView<'_>, out: &mut DrawList, res: &mut Resources) {
        let r = view.rect;
        let label = Rect::new(
            r.x + picks::LABEL_X,
            r.y,
            picks::LABEL_W.min(r.w - picks::LABEL_X),
            LABEL_H,
        );
        art::pick_header(out, res, label, view.scale, u8::MAX);
        self.label
            .draw(&FrameView::new(view.id, label, view.scale), out, res);
    }
}

/// The column's sounds (the creation screen's: its screen plays them, not
/// the controls).
#[derive(Debug, Default)]
struct Chime {
    sounds: Vec<UiSound>,
}

impl Control for Chime {
    fn kind(&self) -> &'static str {
        "armory_style_sounds"
    }

    fn draw(&self, _: &FrameView<'_>, _: &mut DrawList, _: &mut Resources) {}

    fn take_sounds(&mut self, out: &mut Vec<UiSound>) {
        out.append(&mut self.sounds);
    }
}

/// The column's frames.
#[derive(Debug)]
pub struct StyleFrames {
    /// The four picks.
    pub picks: [FrameId; 4],
    /// The height slider.
    pub height: FrameId,
    sex_title: FrameId,
    /// The sex drop list.
    pub sex: FrameId,
    profession_title: FrameId,
    /// The profession drop list.
    pub profession: FrameId,
    chime: FrameId,
    /// The rows last projected.
    shown: Option<StyleRows>,
}

/// A row title with client string `id`.
fn header(tree: &mut Tree, parent: FrameId, id: u32) -> FrameId {
    let label = Label::new(
        LabelText::client(id),
        TextSource::Authored(id),
        HEADER_STYLE,
        HEADER_EFFECT,
        LayoutFlags(0),
    )
    .with_colour(picks::LABEL_COLOUR);
    let at = tree.add(
        parent,
        FrameSpec::new(Rect::default(), Box::new(RowHeader { label })),
    );
    tree.set_mouse_enabled(at, false);
    at
}

/// A pick's height at width `w` with `count` options: whole faces (the face's side at that width,
/// in as many rows as they need).
fn pick_height(w: Unit, count: u8) -> Unit {
    let side = ((w - FACE_SPARE_W) / f32::from(picks::COLUMNS)).max(0.0);
    let rows = f32::from(count.div_ceil(picks::COLUMNS).max(1));
    rows * (side + FACE_GAP) + EXTRA_H
}

impl StyleFrames {
    /// The column's frames under `parent`.
    pub fn build(tree: &mut Tree, parent: FrameId) -> Self {
        let add = |tree: &mut Tree, control: Box<dyn Control>| {
            tree.add(parent, FrameSpec::new(Rect::default(), control))
        };
        let picks = std::array::from_fn(|i| {
            let property = AppearanceProperty::PICKERS
                .get(i)
                .copied()
                .unwrap_or(AppearanceProperty::HairStyle);
            let label = PICK_LABELS.get(i).copied().unwrap_or_default();
            add(
                tree,
                Box::new(
                    AppearancePick::new(property, label)
                        .with_press_expands()
                        .with_max_faces(MAKEOVER_MAX_FACES),
                ),
            )
        });
        let height = add(tree, Box::<HeightSlider>::default());
        let sex_title = header(tree, parent, SEX_TITLE);
        let sex = add(
            tree,
            Box::new(DropList::new(
                SEX_TEXT.map(LabelText::client).to_vec(),
                TextSource::Authored(SEX_TEXT[0]),
                0,
            )),
        );
        let profession_title = header(tree, parent, PROFESSION_TITLE);
        let names: Vec<LabelText> = PROFESSIONS
            .filter_map(profession_string_id)
            .map(LabelText::client)
            .collect();
        let first = profession_string_id(*PROFESSIONS.start()).unwrap_or_default();
        let profession = add(
            tree,
            Box::new(DropList::new(names, TextSource::Authored(first), 0)),
        );
        let chime = add(tree, Box::<Chime>::default());
        tree.set_mouse_enabled(chime, false);
        Self {
            picks,
            height,
            sex_title,
            sex,
            profession_title,
            profession,
            chime,
            shown: None,
        }
    }

    /// Every frame of the column.
    fn frames(&self) -> impl Iterator<Item = FrameId> + '_ {
        self.picks.iter().copied().chain([
            self.height,
            self.sex_title,
            self.sex,
            self.profession_title,
            self.profession,
        ])
    }

    /// Projects `rows` (`None`: the column hidden).
    pub fn update(&mut self, tree: &mut Tree, rows: Option<&StyleRows>) {
        for id in self.frames() {
            tree.set_visible(id, rows.is_some());
        }
        let Some(rows) = rows else {
            self.shown = None;
            return;
        };
        for (i, (&id, &(count, selected))) in self.picks.iter().zip(&rows.picks).enumerate() {
            if let Some(p) = tree.control_mut::<AppearancePick>(id) {
                p.set_options(count, selected);
                p.set_expanded(i == rows.expanded);
            }
        }
        if let Some(s) = tree.control_mut::<HeightSlider>(self.height) {
            s.set_value(rows.height);
        }
        if let Some(d) = tree.control_mut::<DropList>(self.sex) {
            d.set_selected(usize::from(rows.sex));
        }
        if let Some(d) = tree.control_mut::<DropList>(self.profession) {
            d.set_selected(usize::from(
                rows.profession.saturating_sub(*PROFESSIONS.start()),
            ));
        }
        self.shown = Some(rows.clone());
    }

    /// Lays the column `area` out: the picks (the expanded one whole faces
    /// high at the column's width, the others their label), the height, the
    /// sex, the profession, each below the one before. The column's laid
    /// height (the armory's scroll view takes it).
    pub fn layout(&self, tree: &mut Tree, area: Rect, button_h: Unit) -> Unit {
        let Some(rows) = self.shown.as_ref() else {
            return 0.0;
        };
        let Rect { x, mut y, w, .. } = area;
        for (i, (&id, &(count, _))) in self.picks.iter().zip(&rows.picks).enumerate() {
            let h = if i == rows.expanded {
                pick_height(w, count)
            } else {
                LABEL_H
            };
            tree.set_rect(id, Rect::new(x, y, w, h));
            y += h + ROW_GAP;
        }
        // The slider's frame is the ruler's half (its hit strip); the label
        // left of it (`HeightSlider::set_geometry`, frame-relative).
        let half = w * 0.5;
        tree.set_rect(self.height, Rect::new(x + half, y, half, HEIGHT_ROW));
        if let Some(s) = tree.control_mut::<HeightSlider>(self.height) {
            s.set_geometry(
                Rect::new(0.0, 0.0, half, HEIGHT_ROW),
                [HEIGHT_PAD, HEIGHT_ROW - HEIGHT_PAD],
                Rect::new(
                    -half,
                    (HEIGHT_ROW - HEIGHT_LABEL_H) * 0.5,
                    half,
                    HEIGHT_LABEL_H,
                ),
            );
        }
        y += HEIGHT_ROW + ROW_GAP;
        for (title, list) in [
            (self.sex_title, self.sex),
            (self.profession_title, self.profession),
        ] {
            tree.set_rect(title, Rect::new(x, y, w, LABEL_H));
            y += LABEL_H;
            tree.set_rect(list, Rect::new(x, y, w, button_h));
            y += button_h + ROW_GAP;
        }
        y - area.y
    }

    /// `n` as a row's, after `drop_list::route`; `None` when not the column's.
    pub fn notify(&self, tree: &mut Tree, n: Notify) -> Option<StyleNotify> {
        let out = match n {
            Notify::Activated(id) if id == self.sex => {
                let at = tree.control_mut::<DropList>(id)?.selected();
                StyleNotify::Sex(u8::try_from(at).ok()?)
            }
            Notify::Activated(id) if id == self.profession => {
                let at = tree.control_mut::<DropList>(id)?.selected();
                let p = u8::try_from(at).ok()?.checked_add(*PROFESSIONS.start())?;
                StyleNotify::Profession(p)
            }
            Notify::Activated(id) => StyleNotify::Expand(self.picks.iter().position(|&p| p == id)?),
            Notify::Selected { id, index } if id == self.height => {
                self.chime(tree, HEIGHT_SOUND);
                StyleNotify::Height(height_of_index(index))
            }
            Notify::Selected { id, index } => {
                let pick = self.picks.iter().position(|&p| p == id)?;
                self.chime(tree, picks::PICK_SOUND);
                StyleNotify::Pick {
                    pick,
                    index: u8::try_from(index).ok()?,
                }
            }
            _ => return None,
        };
        Some(out)
    }

    /// Queues `sound` (the creation screen's, for its row's change).
    fn chime(&self, tree: &mut Tree, sound: UiSound) {
        if let Some(c) = tree.control_mut::<Chime>(self.chime) {
            c.sounds.push(sound);
        }
    }

    /// The expanded pick's property (its faces are the dolls to render).
    pub fn expanded(&self) -> Option<AppearanceProperty> {
        let rows = self.shown.as_ref()?;
        AppearanceProperty::PICKERS.get(rows.expanded).copied()
    }

    /// Every pick's fade at its end (a still picture: the shot).
    pub fn finish_fades(&self, tree: &mut Tree) {
        for &id in &self.picks {
            if let Some(p) = tree.control_mut::<AppearancePick>(id) {
                p.finish_fade();
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::pick_height;

    /// At the client's width the height is 68-unit faces on a 73 pitch. Catches a height off the
    /// face side.
    #[test]
    fn a_pick_is_whole_faces_high() {
        let w = super::picks::PICK_W;
        assert!((pick_height(w, 9) - super::picks::pick_size(9)[1]).abs() < 1e-3);
    }
}
