//! The popup of a colour's mixes.

use super::super::screens::char_create::body::stage_mix_swatch;
use super::super::{
    Control, DrawList, FrameEvent, FrameId, FrameSpec, FrameView, Notify, Rect, Resources, Tree,
    Unit, skin,
};
use super::layout::swatch_rect;
use super::swatch::{PICKER_PAD, blit, draw_mix_arrow, draw_swatch, draw_swatch_image};
use super::{
    ARROW_W, ArmoryWindow, DYE_NONE, DYE_SLOTS, GAP, LINE, MIX_IMAGE_BASE, SWATCH, SWATCH_GAP,
};
use super::{ArmoryNotify, DyeTarget};

/// How many of a colour's mixes are listed.
const MATCH_ROWS: usize = 5;

/// The match picker's largest cell side and its inset (**OURS**).
/// The colour field's largest scale: texels to units (**OURS**).
const MATCH_FIELD_SCALE: Unit = 3.0;

/// The colour field's staged image (an Eden id after the mix swatches').
const MATCH_FIELD_KEY: u32 = 0xf002_0000;

/// The field marker's half side and its colours (**OURS**).
const MATCH_MARK: Unit = 4.0;

const MATCH_MARK_RING: [u8; 4] = [0xff; 4];

const MATCH_MARK_CORE: [u8; 4] = [0, 0, 0, 0xff];

const MATCH_PAD: Unit = PICKER_PAD;

/// The match picker's opaque backing (the window body's black: the tip
/// skin's middle is see-through, and the client's color pick sits on its
/// host window's opaque body, assumed).
const MATCH_BACKING: [u8; 4] = [0, 0, 0, 0xff];

/// **OURS** (neither the client nor GWToolbox has one): the mixes that make the
/// picked colour, one row each: the four dyes, `=>` and the mix's result
/// swatch. A press on a row notifies `Selected { index: row }`.
#[derive(Debug, Default)]
pub(super) struct MatchRows {
    /// The colour words listed (none: no rows).
    pub(super) words: Vec<u16>,
}

impl MatchRows {
    /// A row's height.
    pub(super) fn row_h(line: Unit) -> Unit {
        line.max(SWATCH) + SWATCH_GAP
    }

    /// The height of `count` rows.
    #[allow(clippy::cast_precision_loss, reason = "five rows")]
    pub(super) fn height(count: usize, line: Unit) -> Unit {
        count as Unit * Self::row_h(line)
    }

    /// A row's width: the four swatches, the arrow and the result.
    #[allow(clippy::cast_precision_loss, reason = "four")]
    pub(super) fn width() -> Unit {
        DYE_SLOTS as Unit * (SWATCH + SWATCH_GAP) + ARROW_W + SWATCH
    }
}

impl Control for MatchRows {
    fn kind(&self) -> &'static str {
        "armory_dye_matches"
    }

    fn draw(&self, view: &FrameView<'_>, out: &mut DrawList, res: &mut Resources) {
        let r = view.rect;
        let row_h = Self::row_h(LINE);
        for (i, &word) in self.words.iter().enumerate() {
            #[allow(clippy::cast_precision_loss, reason = "five rows")]
            let y = r.y + i as Unit * row_h;
            let dyes = eden_client::armory::reverse_dye::dyes_of(word);
            for slot in 0..DYE_SLOTS {
                let dye = dyes.get(slot).copied().unwrap_or(DYE_NONE);
                let lit = view.pointer.is_some_and(|p| (y..y + row_h).contains(&p[1]));
                draw_swatch(out, res, view, swatch_rect(r.x, y, slot, row_h), dye, lit);
            }
            #[allow(clippy::cast_precision_loss, reason = "four")]
            let at = r.x + DYE_SLOTS as Unit * (SWATCH + SWATCH_GAP);
            draw_mix_arrow(out, res, view, Rect::new(at, y, ARROW_W, row_h));
            let key = MIX_IMAGE_BASE + u32::from(word);
            if res.image(key).is_none() {
                stage_mix_swatch(res, key, word);
            }
            let result = Rect::new(at + ARROW_W, y + (row_h - SWATCH) * 0.5, SWATCH, SWATCH);
            draw_swatch_image(out, res, view, result, Some(key), false);
        }
    }

    fn event(&mut self, view: &FrameView<'_>, ev: FrameEvent) -> Option<Notify> {
        let FrameEvent::Press(local) = ev else {
            return None;
        };
        #[allow(
            clippy::cast_possible_truncation,
            clippy::cast_sign_loss,
            reason = "a row index from a non-negative offset"
        )]
        let row = (local[1].max(0.0) / Self::row_h(LINE)) as usize;
        (row < self.words.len()).then(|| Notify::Selected {
            id: view.id,
            index: u32::try_from(row).unwrap_or(u32::MAX),
        })
    }
}

/// Every achievable colour as ONE continuous field
/// (`eden_client::armory::reverse_dye::Field`: greys left, hue across,
/// lightness down), built once from the swatch art at its first draw and
/// drawn as one image. A press or a drag maps the point to its colour by the
/// field's index map (no per-colour scan) and notifies `Selected { index }`
/// whenever the colour under the pointer changes, so a drag re-dyes the
/// target every step; a release keeps the last. The picked point carries a
/// small marker.
#[derive(Debug, Default)]
struct MatchField {
    /// The picked palette colour.
    picked: Option<usize>,
    /// The marker (0..1 across and down); `None`: at the picked colour's
    /// first texel, found at draw.
    marker: Option<[Unit; 2]>,
    held: bool,
}

/// The session's colour field ([`MatchField::field`]).
static MATCH_FIELD: std::sync::OnceLock<eden_client::armory::reverse_dye::Field> =
    std::sync::OnceLock::new();

impl MatchField {
    /// The field, once built.
    fn built() -> Option<&'static eden_client::armory::reverse_dye::Field> {
        MATCH_FIELD.get()
    }

    /// The field, built once per session from the swatch art (every popup
    /// shares it), its image staged on first use.
    pub(super) fn field(
        res: &mut Resources,
    ) -> Option<&'static eden_client::armory::reverse_dye::Field> {
        let field = if let Some(f) = Self::built() {
            f
        } else {
            let cell = super::super::screens::char_create::body::swatch_cell(res)?;
            MATCH_FIELD.get_or_init(|| eden_client::armory::reverse_dye::Field::new(&cell))
        };
        if res.image(MATCH_FIELD_KEY).is_none() {
            let [w, h] = eden_client::armory::reverse_dye::FIELD_SIZE;
            res.insert_image(eden_client::ui_art::UiImage {
                file_id: MATCH_FIELD_KEY,
                width: w,
                height: h,
                rgba: field.rgba.clone().into(),
            });
        }
        Some(field)
    }

    /// The pick at field point `f` (0..1): `Selected` when the colour
    /// changed.
    pub(super) fn pick(&mut self, id: FrameId, f: [Unit; 2]) -> Option<Notify> {
        let f = f.map(|v| v.clamp(0.0, 1.0));
        self.marker = Some(f);
        let index = Self::built()?.at(f)?;
        if self.picked == Some(index) {
            return None;
        }
        self.picked = Some(index);
        Some(Notify::Selected {
            id,
            index: u32::try_from(index).ok()?,
        })
    }
}

impl Control for MatchField {
    fn kind(&self) -> &'static str {
        "armory_match_field"
    }

    #[allow(
        clippy::many_single_char_names,
        reason = "the field's w, h and a texel's i, x, y"
    )]
    fn draw(&self, view: &FrameView<'_>, out: &mut DrawList, res: &mut Resources) {
        let r = view.rect;
        let Some(field) = Self::field(res) else {
            return;
        };
        blit(out, res, view, MATCH_FIELD_KEY, None, r);
        let marker = self.marker.or_else(|| {
            let i = field
                .index
                .iter()
                .position(|&c| Some(usize::from(c)) == self.picked)?;
            let [w, h] = eden_client::armory::reverse_dye::FIELD_SIZE;
            let w = usize::try_from(w).ok()?;
            #[allow(clippy::cast_precision_loss, reason = "a texel index")]
            let (x, y) = (
                i.checked_rem(w)? as Unit + 0.5,
                i.checked_div(w)? as Unit + 0.5,
            );
            #[allow(clippy::cast_precision_loss, reason = "the field's size")]
            Some([x / w as Unit, y / h as Unit])
        });
        if let Some([fx, fy]) = marker {
            let c = [r.x + fx * r.w, r.y + fy * r.h];
            let square = |half: Unit| Rect::new(c[0] - half, c[1] - half, 2.0 * half, 2.0 * half);
            skin::solid(out, square(MATCH_MARK), view.scale, MATCH_MARK_RING);
            skin::solid(out, square(MATCH_MARK - 1.0), view.scale, MATCH_MARK_CORE);
        }
    }

    fn event(&mut self, view: &FrameView<'_>, ev: FrameEvent) -> Option<Notify> {
        let r = view.rect;
        let frac = |p: [Unit; 2]| [p[0] / r.w.max(1.0), p[1] / r.h.max(1.0)];
        match ev {
            FrameEvent::Press(local) => {
                self.held = true;
                self.pick(view.id, frac(local))
            }
            FrameEvent::Drag(p) if self.held => self.pick(view.id, frac([p[0] - r.x, p[1] - r.y])),
            FrameEvent::Release { .. } => {
                self.held = false;
                None
            }
            _ => None,
        }
    }
}

/// The reverse-dye popup's body (**OURS**): the opaque backing and the tip
/// skin's border round the colour field and the mixes rows (its children).
#[derive(Debug, Default)]
struct MatchPanel;

impl Control for MatchPanel {
    fn kind(&self) -> &'static str {
        "armory_match_popup"
    }

    fn draw(&self, view: &FrameView<'_>, out: &mut DrawList, res: &mut Resources) {
        let (white, back) = ([0xff; 4], Some(MATCH_BACKING));
        super::super::widgets::tooltip::draw_box(out, res, view.rect, view.scale, white, back);
    }
}

/// An open reverse-dye popup: the result swatch it opened from, the popup,
/// its colour field and rows, and the dye row a pick fills.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) struct MatchPopup {
    pub(super) owner: FrameId,
    pub(super) popup: FrameId,
    pub(super) field: FrameId,
    pub(super) rows: FrameId,
    /// `None`: the global row; else the section.
    pub(super) section: Option<usize>,
}

impl ArmoryWindow {
    /// reverse-dye's shot page: the picker opened from the Head row's result
    /// swatch, palette colour `index` picked (its mixes listed, its first applied: the returned
    /// notify, for the host to apply).
    pub fn match_for_shot(&self, tree: &mut Tree, index: usize) -> ArmoryNotify {
        let Some(head) = self.sections.first() else {
            return ArmoryNotify::Consumed;
        };
        if self
            .match_popup
            .get()
            .is_none_or(|m| tree.popup_of(m.owner) != Some(m.popup))
        {
            self.toggle_match(tree, head.result, Some(0));
        }
        if let Some(m) = self.match_popup.get()
            && let Some(f) = tree.control_mut::<MatchField>(m.field)
        {
            f.picked = Some(index);
        }
        self.match_pick(tree, u32::try_from(index).unwrap_or(u32::MAX))
    }

    /// Palette colour `index` picked: its mixes listed under the grid and its
    /// first one applied at once (the pick re-dyes the armour).
    pub(super) fn match_pick(&self, tree: &mut Tree, index: u32) -> ArmoryNotify {
        let palette = eden_client::armory::reverse_dye::palette();
        let Some(colour) = usize::try_from(index).ok().and_then(|i| palette.get(i)) else {
            return ArmoryNotify::Consumed;
        };
        let words: Vec<u16> = colour.words.iter().copied().take(MATCH_ROWS).collect();
        let mut resized = false;
        if let Some(m) = self.match_popup.get()
            && let Some(r) = tree.control_mut::<MatchRows>(m.rows)
        {
            resized = r.words.len() != words.len();
            r.words = words;
        }
        // The popup follows its rows' count.
        if resized {
            self.layout(tree);
        }
        self.mix(colour.word())
    }

    /// The reverse-dye popup for the row of result swatch `owner` (`section`
    /// `None`: the global row): opened as a tree popup, so a press outside
    /// closes it (the client's popup rule, `Tree::popup_press`); a second
    /// press on its swatch closes it.
    pub(super) fn toggle_match(&self, tree: &mut Tree, owner: FrameId, section: Option<usize>) {
        if let Some(m) = self.match_popup.take()
            && tree.popup_of(m.owner) == Some(m.popup)
        {
            tree.close_popup(m.popup);
            if m.owner == owner {
                return;
            }
        }
        let Some(popup) = tree.open_popup(owner, [1.0, 1.0], Box::new(MatchPanel)) else {
            return;
        };
        let field = tree.add(
            popup,
            FrameSpec::new(Rect::default(), Box::<MatchField>::default()),
        );
        let rows = tree.add(
            popup,
            FrameSpec::new(Rect::default(), Box::<MatchRows>::default()),
        );
        self.match_popup.set(Some(MatchPopup {
            owner,
            popup,
            field,
            rows,
            section,
        }));
        self.layout(tree);
    }

    /// The reverse-dye popup in `area` (window-local): the colour field as
    /// large as fits (its texels' aspect, at most [`MATCH_FIELD_SCALE`]) above
    /// the mixes rows' space, inside the panel's inset.
    #[allow(
        clippy::many_single_char_names,
        reason = "the popup m and its geometry"
    )]
    pub(super) fn place_match_popup(&self, tree: &mut Tree, m: MatchPopup, area: Rect) {
        if tree.popup_of(m.owner) != Some(m.popup) {
            self.match_popup.set(None);
            return;
        }
        let Some(win) = tree.abs_rect(self.window) else {
            return;
        };
        let rows_h = MatchRows::height(MATCH_ROWS, LINE);
        let inner = [
            (area.w - 2.0 * MATCH_PAD).max(0.0),
            (area.h - 2.0 * MATCH_PAD - GAP - rows_h).max(0.0),
        ];
        #[allow(clippy::cast_precision_loss, reason = "the field's texels")]
        let [fw, fh] = eden_client::armory::reverse_dye::FIELD_SIZE.map(|t| t as Unit);
        let k = (inner[0] / fw)
            .min(inner[1] / fh)
            .clamp(0.0, MATCH_FIELD_SCALE);
        let (cw, ch) = (fw * k, fh * k);
        // The popup is as tall as what it holds - the field, then the picked
        // colour's mixes rows (none before a pick); the field keeps its size,
        // sized with room for every row.
        let shown = tree
            .control_mut::<MatchRows>(m.rows)
            .map_or(0, |r| r.words.len());
        let shown_h = MatchRows::height(shown, LINE);
        let w = cw.max(MatchRows::width()) + 2.0 * MATCH_PAD;
        let rows_gap = if shown > 0 { GAP } else { 0.0 };
        let h = ch + rows_gap + shown_h + 2.0 * MATCH_PAD;
        let x = (area.x + area.w - w).min(area.x);
        tree.set_rect(m.popup, Rect::new(win.x + x, win.y + area.y, w, h));
        tree.set_rect(m.field, Rect::new(MATCH_PAD, MATCH_PAD, cw, ch));
        tree.set_rect(
            m.rows,
            Rect::new(
                MATCH_PAD,
                MATCH_PAD + ch + rows_gap,
                w - 2.0 * MATCH_PAD,
                shown_h,
            ),
        );
    }

    /// Whether the reverse-dye popup is open (tests).
    #[cfg(test)]
    pub(super) fn match_open(&self, tree: &Tree) -> bool {
        self.match_popup
            .get()
            .is_some_and(|m| tree.popup_of(m.owner) == Some(m.popup))
    }

    /// Mix `word` as an [`ArmoryNotify::Mix`] for the row whose result swatch
    /// opened the picker.
    pub(super) fn mix(&self, word: u16) -> ArmoryNotify {
        let Some(m) = self.match_popup.get() else {
            return ArmoryNotify::Consumed;
        };
        let targets: [DyeTarget; DYE_SLOTS] = match m.section {
            None => std::array::from_fn(DyeTarget::Global),
            Some(s) => std::array::from_fn(|i| DyeTarget::Section(s, i)),
        };
        let picked = eden_client::armory::reverse_dye::dyes_of(word);
        let dyes = std::array::from_fn(|i| picked.get(i).copied().unwrap_or(DYE_NONE));
        ArmoryNotify::Mix { targets, dyes }
    }
}
