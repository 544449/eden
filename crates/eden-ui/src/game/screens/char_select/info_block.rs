//! The character info block: its lines, rows, fades and mode icons.

use super::lines::{BandGen, line_request, measure_key, measure_rich, slot_line};
use crate::game::measure::Measure;
use crate::game::strings::{Shown, Strings, TextSlot, id_digits, shown};
use crate::game::text::{self, SlotValue, effect};
use crate::game::ui_art::RichText;
use crate::game::widgets::edit_box::scale_alpha;
use crate::game::{
    Control, DrawList, FrameView, Notify, Rect, Resources, TextSource, UiScale, Unit, skin,
};
use eden_client::pregame::{CharacterCard, PregameCharacters};
use eden_client::profession_string_id;
use eden_client::skills_window::capture::CHAPTER_PRODUCT_NAMES;
use eden_client::skills_window::grouping::text::CAMPAIGN as CAMPAIGN_NAMES;
use eden_client::ui_missions::MissionNames;
use eden_client::ui_strings::StringKey;
use std::cell::RefCell;
use std::sync::Arc;

/// Info-block string ids.
///
/// The lines stack top-down, each shown one taking its own height, left margin
/// `+15`; the name has text style 8. What each holds:
///
/// | Line | Text |
/// |---|---|
/// | name | the character's name |
/// | professions | `0x2ff(prof, prof)`, string `3` for no secondary |
/// | mode | [`PVP`](info::PVP) for a PvP character, else [`ROLEPLAY`](info::ROLEPLAY) |
/// | campaign | the campaign name (campaign 1..=5); hidden with [`PVP`](info::PVP) |
/// | level | `0x1ca(%num1% = level)` |
/// | place | `0x1c7(place)`: `0x1ff` with a guild, else the last outpost's map name |
/// | no summary | [`NO_SUMMARY`](info::NO_SUMMARY) |
pub mod info {
    /// The level line (`%num1%`).
    pub const LEVEL: u32 = 0x1ca;
    /// The mode line of a roleplay character: the campaign line is filled. A
    /// PvP character gets [`PVP`](Self::PVP), and no campaign line.
    pub const ROLEPLAY: u32 = 0x1c8;
    /// The mode line of a PvP character.
    pub const PVP: u32 = 0x1c9;
    /// The location line.
    pub const LOCATION: u32 = 0x1c7;
    /// The location's place for a character with a guild.
    pub const GUILD_PLACE: u32 = 0x1ff;
    /// Shown when the character summary is absent.
    pub const NO_SUMMARY: u32 = 0x1cc;
    /// The profession pair.
    pub const PROFESSIONS: u32 = 0x2ff;
    /// The profession line with no primary.
    pub const NO_PROFESSION: u32 = 3;
    /// The name's default text style.
    pub const NAME_STYLE: u32 = 8;
}

/// The info block's native size. It measures what is placed ([`info_rows`]: the
/// left inset, each shown line after half a text height) plus one more
/// half-height gap at the bottom, then floors it: height at least 140, width at
/// least the widest line + 15 + the inset, and at
/// least 256. These are the floors; [`info_native`] adds the measure.
pub const INFO_NATIVE: [Unit; 2] = [256.0, 140.0];

/// The stand-in where nothing can be measured (no `Resources`, or no card):
/// the fullest card's rows (name and five: 118 at `Normal`, 131 at `Small`,
/// 146 at `Small` under a 1280 diagonal) and no text width, so the width is
/// the 256 floor. `CharSelectScreen::place_measured` measures instead.
pub fn info_native(scale: &UiScale) -> [Unit; 2] {
    info_native_for(scale, 5, 0.0)
}

/// [`INFO_NATIVE`]'s rule for `lines` lines under the name, the widest
/// (name included) `widest` wide.
pub fn info_native_for(scale: &UiScale, lines: usize, widest: Unit) -> [Unit; 2] {
    let rows = info_rows(Rect::new(0.0, 0.0, INFO_NATIVE[0], 0.0), scale, lines);
    let measured = rows.last().map_or(0.0, Rect::bottom) + text_height(u32::MAX, scale) * 0.5;
    [
        (INFO_LEFT + widest + 15.0).max(INFO_NATIVE[0]),
        measured.max(INFO_NATIVE[1]),
    ]
}

/// The lines' left margin inside the block: 15 plus `floor(safe_zone().x ×
/// 0.5)`, which is 0 with no safe zone, as Eden's screens place
/// (`SafeZone::NONE`).
pub const INFO_LEFT: Unit = 15.0;

/// The frame's default text height: the cell height of text style `style`'s face at the scale's
/// step, times `font_unit` (the pixel → frame-unit factor, `scale.rs`). `u32::MAX` is the frame
/// default ([`text::style_row`]). It is the line height `text.rs` lays out. The cell is the
/// scale's language's, so a CJK face's line is its own cell: `zh_cn`'s face 3 at step 3 is 30
/// rows, English's 24 ([`eden_client::ui_art::text_cell`]).
pub fn text_height(style: u32, scale: &UiScale) -> Unit {
    let face = text::style_row(style).face;
    let step = scale.text_step().max(0);
    eden_client::ui_art::text_cell(scale.inputs.language, step, face) * scale.font_unit
}

/// The block's rows: its rect less [`INFO_LEFT`] on the left; then each shown line
/// in the order name, professions, mode, campaign, level, place, left and top, stacking at its
/// native height after a gap of `h / 2`, `h` = the block's default text height. So
/// each line sits half a line below the last. The name is style 8; the others and
/// `h` take the frame default, Body. Returns the name's row, then `lines` rows.
pub fn info_rows(r: Rect, scale: &UiScale, lines: usize) -> Vec<Rect> {
    let body = text_height(u32::MAX, scale);
    let gap = body * 0.5;
    let (x, w) = (r.x + INFO_LEFT, (r.w - INFO_LEFT).max(0.0));
    let mut y = r.y;
    std::iter::once(text_height(info::NAME_STYLE, scale))
        .chain(std::iter::repeat_n(body, lines))
        .map(|h| {
            y += gap;
            let row = Rect::new(x, y, w, h);
            y += h;
            row
        })
        .collect()
}

/// The beta-mode icons on the name line, one square per shown mode (`count`),
/// left to right. With the name shown, the side is `s = h / 2 + the name's
/// native height` (`h` = the block's default text height); the first icon's
/// left edge is `h / 2` right of the name's native width, from the
/// [`INFO_LEFT`]-trimmed rect's left; its top is the block's top (y-up: `top −
/// s`), so it ends level with the name's bottom; each later set mode one `s`
/// further, no gap. The block's size does not count them.
pub fn mode_icon_rects(r: Rect, scale: &UiScale, name_w: Unit, count: usize) -> Vec<Rect> {
    let half = text_height(u32::MAX, scale) * 0.5;
    let side = half + text_height(info::NAME_STYLE, scale);
    let mut x = r.x + INFO_LEFT + half + name_w;
    (0..count)
        .map(|_| {
            let icon = Rect::new(x, r.y, side, side);
            x += side;
            icon
        })
        .collect()
}

/// One info-block line other than the name.
#[derive(Debug)]
pub(super) enum InfoLine {
    /// A client string by key.
    Client(TextSlot),
    /// Eden-authored digits (the location's outpost id).
    Authored(RichText),
}

/// The top-left character info block: name, professions, the PvP/roleplay
/// label, campaign, level, location of the SELECTED character.
#[derive(Debug)]
pub struct InfoBlock {
    roster: Arc<PregameCharacters>,
    missions: MissionNames,
    slot: Option<usize>,
    pub(super) lines: Vec<InfoLine>,
    generation: u32,
    band: BandGen,
    /// The frame's opacity (the frame fade), panel and text alike.
    opacity: f32,
    /// What it fades to: 1 shown, 0 faded out.
    target: f32,
    /// GWToolbox's Obfuscator's name per roster card
    /// ([`CharSelectScreen::set_hidden_names`]);
    /// empty while off.
    aliases: Vec<Option<String>>,
    /// The mode icons last painted, frame-local: the only
    /// points the block takes the pointer at ([`Control::hit_test`]).
    icon_hits: RefCell<Vec<Rect>>,
}

/// `Info`'s fades, 0.25 s either way, linear. A fade resumes from the current
/// opacity. A new `Info` fades in from 0; a selection with no name fades out `1
/// → 0`.
pub const INFO_FADE: f32 = 0.25;

impl InfoBlock {
    pub(super) fn new(roster: Arc<PregameCharacters>, missions: MissionNames) -> Self {
        Self {
            roster,
            missions,
            slot: None,
            lines: Vec::new(),
            generation: 0,
            band: BandGen::default(),
            opacity: 0.0,
            target: 0.0,
            aliases: Vec::new(),
            icon_hits: RefCell::new(Vec::new()),
        }
    }

    /// The Obfuscator's names by roster card; a change
    /// redraws the name.
    pub(super) fn set_aliases(&mut self, aliases: Vec<Option<String>>) {
        if self.aliases != aliases {
            self.aliases = aliases;
            self.generation = self.generation.wrapping_add(1);
        }
    }

    /// The name the block shows for `slot`: the
    /// Obfuscator's, else the card's.
    pub(super) fn shown_name<'a>(&'a self, slot: usize, card: &'a CharacterCard) -> &'a str {
        self.aliases
            .get(slot)
            .and_then(Option::as_deref)
            .unwrap_or_else(|| card.name.as_str_for_glyph())
    }

    /// The measure: the native size for the card shown, its
    /// lines laid out as they draw (a line still loading counts nothing).
    /// `None` with no card or no face: the caller keeps [`info_native`].
    pub(super) fn native(&self, res: &mut Resources, scale: &UiScale) -> Option<[Unit; 2]> {
        let slot = self.slot?;
        let card = self.roster.characters().get(slot)?;
        // As `line_request` draws them: one line, the hard shadow.
        let m = |style| Measure::line(style).effects(effect::SHADOW);
        let name = slot_line();
        let glyphs = [SlotValue::Glyphs(self.shown_name(slot, card))];
        let mut widest = measure_rich(res, scale, &name, &glyphs, m(info::NAME_STYLE))?[0];
        for line in &self.lines {
            let size = match line {
                InfoLine::Authored(t) => measure_rich(res, scale, t, &[], m(0)),
                InfoLine::Client(slot) => measure_key(res, scale, slot.key(), &[], m(0)),
            };
            widest = widest.max(size.map_or(0.0, |s| s[0]));
        }
        Some(info_native_for(scale, self.lines.len(), widest))
    }

    /// Each line's text (`None` while its string loads) and the one band
    /// generation every line of this draw uses.
    pub(super) fn resolve(&self, strings: &mut Strings) -> (Vec<Option<Shown>>, u32) {
        let mut state = vec![self.generation];
        let shown_lines = self
            .lines
            .iter()
            .map(|line| match line {
                InfoLine::Authored(_) => {
                    state.push(0);
                    None
                }
                InfoLine::Client(slot) => {
                    let got = shown(slot, strings);
                    state.push(got.as_ref().map_or(0, |&(_, g)| g));
                    got.map(|(s, _)| s)
                }
            })
            .collect();
        (shown_lines, self.band.get(&state))
    }

    /// Shows `slot` and fades in from the current opacity ([`INFO_FADE`]): from 0 on the
    /// first show, a reversal mid fade-out, no change when shown. `None` clears the block
    /// and hides it at once: without a character the client never creates `Info`.
    pub fn set_slot(&mut self, slot: Option<usize>) {
        self.load(slot);
        if self.slot.is_some() {
            self.target = 1.0;
        } else {
            (self.opacity, self.target) = (0.0, 0.0);
        }
    }

    /// Fades out from the current opacity ([`INFO_FADE`]); the lines stay as
    /// they are while it runs.
    pub fn fade_out(&mut self) {
        self.target = 0.0;
    }

    /// The opacity the block draws at.
    pub fn opacity(&self) -> f32 {
        self.opacity
    }

    fn load(&mut self, slot: Option<usize>) {
        let card = slot.and_then(|s| self.roster.characters().get(s));
        self.slot = card.and(slot);
        // Each line's slot is kept, re-keyed: a line holds its old text until
        // the new one lands (the `strings` module doc's hold).
        let mut old = std::mem::take(&mut self.lines).into_iter();
        self.lines = card
            .map_or_default(|c| info_lines(c, &self.missions))
            .into_iter()
            .map(|line| match (line, old.next()) {
                (InfoLine::Client(slot), Some(InfoLine::Client(prev))) => {
                    InfoLine::Client(TextSlot::renew(Some(prev), slot.key()))
                }
                (line, _) => line,
            })
            .collect();
        self.generation = self.generation.wrapping_add(1);
    }

    pub(super) fn set_model(&mut self, roster: Arc<PregameCharacters>, missions: MissionNames) {
        self.roster = roster;
        self.missions = missions;
        self.load(self.slot);
        if self.slot.is_none() {
            (self.opacity, self.target) = (0.0, 0.0);
        }
    }

    /// The slot shown (while it fades out, the one it still shows).
    pub fn slot(&self) -> Option<usize> {
        self.slot
    }

    fn paint(&self, view: &FrameView<'_>, out: &mut DrawList, res: &mut Resources) {
        // The panel under the lines, layer 1, before the text.
        skin::info_panel(out, res, view.rect, view.scale);
        self.icon_hits.borrow_mut().clear();
        let Some(slot) = self.slot else {
            return;
        };
        let Some(card) = self.roster.characters().get(slot) else {
            return;
        };
        let rows = info_rows(view.rect, view.scale, self.lines.len());
        let Some((&name_row, line_rows)) = rows.split_first() else {
            return;
        };
        let (texts, band) = self.resolve(res.strings());
        let name = slot_line();
        text::frame_text(
            out,
            res,
            &line_request(
                &name,
                name_row,
                info::NAME_STYLE,
                view.id,
                band,
                &[SlotValue::Glyphs(self.shown_name(slot, card))],
            ),
            view,
        );
        self.paint_mode_icons(view, out, res, slot, card);
        for ((&rect, line), text) in line_rows.iter().zip(&self.lines).zip(&texts) {
            let rich = match (line, text) {
                (InfoLine::Authored(t), _) => t,
                (InfoLine::Client(_), Some(s)) => s.rich(),
                (InfoLine::Client(_), None) => continue,
            };
            let req = line_request(rich, rect, 0, view.id, band, &[]);
            text::frame_text(out, res, &req, view);
        }
    }

    /// The mode icons: mode-icon ids 0 (Dhuum's Covenant), 1
    /// (Melandru's Accord) and 3 (Reforged).
    /// [`BetaModes::shown`](eden_client::qol::beta_modes::BetaModes::shown) is
    /// that order. Placed by [`mode_icon_rects`] after the shown name's
    /// measure; nothing drawn while no face measures it.
    fn paint_mode_icons(
        &self,
        view: &FrameView<'_>,
        out: &mut DrawList,
        res: &mut Resources,
        slot: usize,
        card: &CharacterCard,
    ) {
        use crate::game::screens::char_create::name::{MODE_ICON_CELLS, MODE_ICONS};
        self.icon_hits.borrow_mut().clear();
        let shown: Vec<_> = card.beta_modes.shown().collect();
        if shown.is_empty() {
            return;
        }
        let m = Measure::line(info::NAME_STYLE).effects(effect::SHADOW);
        let glyphs = [SlotValue::Glyphs(self.shown_name(slot, card))];
        let Some([name_w, _]) = measure_rich(res, view.scale, &slot_line(), &glyphs, m) else {
            return;
        };
        let rects = mode_icon_rects(view.rect, view.scale, name_w, shown.len());
        self.icon_hits.borrow_mut().extend(
            rects
                .iter()
                .map(|r| Rect::new(r.x - view.rect.x, r.y - view.rect.y, r.w, r.h)),
        );
        // The hovered icon's tip, a plain text tip at the default place.
        let hovered = view.pointer.and_then(|[px, py]| {
            shown
                .iter()
                .zip(&rects)
                .find(|(_, r)| px >= r.x && px < r.right() && py >= r.y && py < r.bottom())
        });
        let tip = hovered.and_then(|(badge, &rect)| Some((rect, mode_icon_tip(badge.icon())?)));
        for (badge, rect) in shown.into_iter().zip(rects) {
            let Some(&index) = MODE_ICON_CELLS.get(usize::from(badge.icon())) else {
                continue;
            };
            let cell = skin::ImageCell {
                index,
                cell: [64, 64],
                sheet: [256, 64],
            };
            skin::image(
                out,
                res,
                MODE_ICONS,
                Some(cell),
                rect,
                view.scale,
                [255; 4],
                crate::game::Blend::Alpha,
            );
        }
        if let Some((rect, id)) = tip {
            crate::game::widgets::tooltip::draw_line_tip(
                out,
                res,
                view.scale,
                rect,
                &[StringKey::Id(id)],
            );
        }
    }
}

/// The mode icon's tip text by mode-icon id.
/// The strings: "Dhuum's Covenant (Beta)", "Melandru's Accord (Beta)", (icon 2:
/// none), "Reforged Mode (Beta)". `None` for icon 2 and past the table.
pub(super) const fn mode_icon_tip(icon: u8) -> Option<u32> {
    match icon {
        0 => Some(0x137ae),
        1 => Some(0x13806),
        3 => Some(0x137b0),
        _ => None,
    }
}

/// The lines under the name: professions, mode, campaign, level, place.
pub(super) fn info_lines(card: &CharacterCard, missions: &MissionNames) -> Vec<InfoLine> {
    let id_line = |id: u32| InfoLine::Client(TextSlot::new(StringKey::Id(id)));
    let mut lines = Vec::new();
    // Professions: the primary clamped to `< 0xb` (else 0); a secondary in 1..=10 →
    // `0x2ff(prof, prof)`; otherwise the primary's name alone, or string `3` when
    // the primary is 0.
    let primary = if card.primary_profession < 0xb {
        card.primary_profession
    } else {
        0
    };
    let names = profession_string_id(primary).zip(
        (1..=10)
            .contains(&card.secondary_profession)
            .then(|| profession_string_id(card.secondary_profession))
            .flatten(),
    );
    let pair = names.and_then(|(p, s)| StringKey::nested(info::PROFESSIONS, &[p, s]));
    lines.push(match (pair, profession_string_id(primary)) {
        (Some(key), _) => InfoLine::Client(TextSlot::new(key)),
        (None, Some(p)) if primary != 0 => id_line(p),
        _ => id_line(info::NO_PROFESSION),
    });
    // Mode, and the campaign only with the roleplay label.
    if card.is_pvp {
        lines.push(id_line(info::PVP));
    } else {
        lines.push(id_line(info::ROLEPLAY));
        // Campaign 1..=5.
        let name = (1..=5)
            .contains(&card.campaign)
            .then(|| CAMPAIGN_NAMES.get(usize::from(card.campaign)))
            .flatten();
        if let Some(&id) = name {
            lines.push(id_line(id));
        }
    }
    // Level.
    if let Some(key) = StringKey::numbered(info::LEVEL, &[u32::from(card.level)]) {
        lines.push(InfoLine::Client(TextSlot::new(key)));
    }
    // Place: `0x1ff` with a guild; else no line for outpost 0; else `0x1c7`
    // of the outpost's map name, and `0x1c7`'s digits when the table has no
    // name (no exe).
    let place = if card.has_guild {
        Some(info::GUILD_PLACE)
    } else if card.last_outpost == 0 {
        None
    } else {
        Some(missions.name_id(card.last_outpost).unwrap_or(0))
    };
    match place.map(|id| (id, StringKey::nested(info::LOCATION, &[id]))) {
        Some((id, Some(key))) if id != 0 => lines.push(InfoLine::Client(TextSlot::new(key))),
        Some(_) => lines.push(InfoLine::Authored(id_digits(info::LOCATION))),
        None => {}
    }
    lines
}

impl Control for InfoBlock {
    fn kind(&self) -> &'static str {
        "char_info"
    }

    fn text_source(&self) -> TextSource {
        TextSource::Runtime
    }

    /// Only a painted mode icon is the block's; every other
    /// point reaches what lies under it, as before.
    fn hit_test(&self, local: [Unit; 2], _: [Unit; 2]) -> bool {
        let [x, y] = local;
        self.icon_hits
            .borrow()
            .iter()
            .any(|r| x >= r.x && x < r.right() && y >= r.y && y < r.bottom())
    }

    fn draw(&self, view: &FrameView<'_>, out: &mut DrawList, res: &mut Resources) {
        let opacity = self.opacity.clamp(0.0, 1.0);
        if opacity <= 0.0 {
            self.icon_hits.borrow_mut().clear();
            return;
        }
        if opacity >= 1.0 {
            self.paint(view, out, res);
            return;
        }
        // The fade scales the whole frame: paint aside, then every vertex's
        // alpha (straight colours, `skin::colour32`).
        let mut aside = DrawList::new(out.clip());
        self.paint(view, &mut aside, res);
        for draw in aside.into_draws() {
            let mut mesh = draw.mesh;
            for v in &mut mesh.vertices {
                let [r, g, b, a] = v.color.to_array();
                v.color = egui::Color32::from_rgba_premultiplied(r, g, b, scale_alpha(a, opacity));
            }
            out.with_clip(draw.clip, |out| out.push_mesh(mesh, draw.blend));
        }
    }

    fn advance(&mut self, _: &FrameView<'_>, dt: f32) -> Option<Notify> {
        if dt.is_finite() {
            let step = dt.max(0.0) / INFO_FADE;
            self.opacity = if self.target > self.opacity {
                (self.opacity + step).min(self.target)
            } else {
                (self.opacity - step).max(self.target)
            };
        }
        None
    }

    fn next_tick(&self) -> Option<f32> {
        // The fade ends exactly on its target (`advance`'s min/max).
        ((self.opacity - self.target).abs() > 0.0).then_some(0.0)
    }
}

/// `TxtCharRestrict`'s text for `card` under the account's `masks`, `None` when
/// its chapter is owned. Primary profession `0xb` shows nothing; a PvP card's
/// chapter is its profession's, tested against the PvP mask, any other card's
/// its campaign against the PvM mask; not owned: `0x14fe0` (chapter 0), `0x4ec`
/// (chapter 6 or more), else `0x1cb` with `%str1%` = the chapter's product
/// name. Not done: `0x13b3e` in place of `0x1cb` for one account content bit
/// (the roster does not carry that bit). No masks (offline): `None`.
#[must_use]
pub fn char_restriction(
    card: &CharacterCard,
    masks: Option<eden_client::ChapterMasks>,
) -> Option<StringKey> {
    let masks = masks?;
    if card.primary_profession == 0xb {
        return None;
    }
    let (chapter, mask) = if card.is_pvp {
        // The profession's chapter, read from the game executable; core (0)
        // without it.
        let chapter = u32::from(
            eden_client::ui_creation::profession_chapter(card.primary_profession).unwrap_or(0),
        );
        (chapter, masks.pvp)
    } else {
        (u32::from(card.campaign), masks.pvm)
    };
    if (mask >> (chapter & 0x1f)) & 1 != 0 {
        return None;
    }
    match chapter {
        0 => Some(StringKey::Id(0x14fe0)),
        1..=5 => CHAPTER_PRODUCT_NAMES
            .get(usize::try_from(chapter).ok()?)
            .and_then(|&name| StringKey::nested(0x1cb, &[name])),
        _ => Some(StringKey::Id(0x4ec)),
    }
}
