//! The guild emblemer's tabard designer (service 9): the design, its pattern
//! emblem and colour pickers, the doll's zoom, and the Accept order.
//!
//! | Here | Client |
//! |---|---|
//! | [`TabardPage::new`] | at open (the price is the service's value): no guild → the empty page (`[VnGuildTabard-Empty]`: help `0x40d`, Cancel); else the full page: the design starts as the guild's tabard (while the guild's level is above `0x13`), else a random one |
//! | [`TabardPage::accept_enabled`] | not pending, a guild, `price ≤` the gold, the guild rank `> 4`, and the design differs from the guild's tabard in a word (or the guild has none) |
//! | [`TabardPage::accept`] | the set-tabard order `(price, design)` (`CtoS 56`), Accept off, pending |
//! | [`TabardPage::on_success`] / [`TabardPage::on_error`] | success / error for transaction 9 while pending: not pending; success closes the page, an error re-reads Accept and shows the error text in a message box |
//! | [`TabardPage::toggle_zoom`], [`DOLL_ZOOM_CREATE`] | the full page zooms the doll to 1; the zoom button flips the zoom (it starts on) and the doll gets 6 if it was on, else 1 |
//! | [`PatternPicker`] | the pattern picker: the background ([`BACKGROUNDS`]) and the pattern ([`PATTERNS`]) |
//! | [`EmblemPicker`], [`slot_image`] | the emblem picker: one slot per valid emblem ([`valid_emblems`]) |
//! | [`ColourPicker`], [`ColorGuild`] | the colour picker: the background, emblem and pattern colours as packed guild colours, the radio buttons, the colour swatches and the brightness slider |

use crate::tabard::GuildTabard;

/// The page's transaction id.
pub const SERVICE: u8 = 9;

/// The client strings.
pub mod text {
    /// The empty page's help (no guild).
    pub const HELP_EMPTY: u32 = 0x40d;
    /// The full page's help.
    pub const HELP: u32 = 0x403;
    /// Accept.
    pub const ACCEPT: u32 = 0x23;
    /// Random.
    pub const RANDOM: u32 = 0x22;
    /// The pattern picker's label.
    pub const PATTERN: u32 = 0x404;
    /// The colour picker's emblem button.
    pub const COLOUR_EMBLEM: u32 = 0x405;
    /// The colour picker's background button.
    pub const COLOUR_BACKGROUND: u32 = 0x406;
    /// The colour picker's pattern button.
    pub const COLOUR_PATTERN: u32 = 0x407;
}

/// The number of guild backgrounds.
pub const BACKGROUNDS: u32 = 9;
/// The guild pattern file count.
pub const PATTERNS: u32 = 0x20;
/// The guild emblem file count (the table is `tabard::emblem_file_ids`).
pub const EMBLEMS: u32 = 0xae;
/// The valid emblem count is the file count
/// less this.
pub const INVALID_EMBLEMS: u32 = 2;
/// The emblem slot's art: 64 × 64 cells on 256 × 64.
pub const SLOT_ART: u32 = 61_201;
/// … its cells: the frame (layer 2, or 3 over the selection), the
/// selection (layer 2), the backdrop (layer 0).
pub mod slot_cell {
    /// The frame, on top.
    pub const FRAME: u32 = 0;
    /// The selection, under the frame.
    pub const SELECTED: u32 = 1;
    /// The backdrop, under the emblem.
    pub const BACKDROP: u32 = 2;
}
/// A slot's side.
pub const SLOT_SIDE: u32 = 64;
/// The emblem slot's colour,
/// guild colour `{colorId 15, brightness 15}`, as a packed
/// guild colour (`colorId << 4 | brightness`).
pub const SLOT_COLOUR: u32 = 0xff;
/// The doll's zoom when the full page is built, and after every second zoom
/// press.
pub const DOLL_ZOOM_CREATE: u32 = 1;
/// The doll's zoom after the first zoom press.
pub const DOLL_ZOOM_TOGGLED: u32 = 6;
/// The guild rank Accept needs to pass.
pub const RANK_ABOVE: u8 = 4;
/// The guild tabard: a record's level must pass this.
pub const TABARD_LEVEL_FLOOR: u32 = crate::agent_model::dress::TABARD_LEVEL_FLOOR;

/// The arrow and zoom buttons' art, 21 × 21 cells on 128 × 64.
pub const BUTTON_ART: u32 = 111_776;
/// … its cells (up, pushed) by button kind: left large 0/1, left 2/3, right
/// 4/5, right large 6/7, zoom 8/9.
#[must_use]
pub const fn button_cell(kind: ArrowKind, pushed: bool) -> u32 {
    let up = match kind {
        ArrowKind::LeftLarge => 0,
        ArrowKind::Left => 2,
        ArrowKind::Right => 4,
        ArrowKind::RightLarge => 6,
        ArrowKind::Zoom => 8,
    };
    if pushed { up | 1 } else { up }
}

/// The art button kinds.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum ArrowKind {
    /// The pattern picker's large left arrow.
    LeftLarge,
    /// Its left arrow.
    Left,
    /// Its right arrow.
    Right,
    /// Its large right arrow.
    RightLarge,
    /// The page's zoom button.
    Zoom,
}

/// The pattern picker's state: the background and the pattern.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct PatternPicker {
    /// `tabard[3]`.
    pub background: u32,
    /// `tabard[4]`.
    pub pattern: u32,
}

impl PatternPicker {
    /// From the design's background and pattern.
    #[must_use]
    pub const fn from_tabard(t: &GuildTabard) -> Self {
        Self {
            background: t.background,
            pattern: t.pattern,
        }
    }

    /// Into the design; the dye becomes the guild's tabard's, or 0 without
    /// one.
    pub fn write(&self, t: &mut GuildTabard, current: Option<&GuildTabard>) {
        t.background = self.background;
        t.pattern = self.pattern;
        t.dye = current.map_or(0, |c| c.dye);
    }

    /// A random background, then a random pattern.
    pub fn randomize(&mut self, mut rand: impl FnMut() -> u32) {
        self.background = rand() % BACKGROUNDS;
        self.pattern = rand() % PATTERNS;
    }

    /// A button's click. Left large and right large step the
    /// background; left and right the pattern, carrying into the
    /// background; both wrap.
    pub fn step(&mut self, kind: ArrowKind) {
        match kind {
            ArrowKind::LeftLarge => {
                self.background = self.background.checked_sub(1).unwrap_or(BACKGROUNDS - 1);
            }
            ArrowKind::Left => {
                if self.pattern == 0 {
                    self.pattern = PATTERNS;
                    self.background = self.background.checked_sub(1).unwrap_or(BACKGROUNDS - 1);
                }
                self.pattern = self.pattern.saturating_sub(1);
            }
            ArrowKind::Right => {
                self.pattern = self.pattern.saturating_add(1);
                if self.pattern == PATTERNS {
                    self.pattern = 0;
                    self.next_background();
                }
            }
            ArrowKind::RightLarge => self.next_background(),
            ArrowKind::Zoom => {}
        }
    }

    /// The background one on, wrapping at [`BACKGROUNDS`].
    fn next_background(&mut self) {
        self.background = self.background.saturating_add(1);
        if self.background == BACKGROUNDS {
            self.background = 0;
        }
    }
}

/// The valid emblem count: the build's emblem files less
/// [`INVALID_EMBLEMS`].
#[must_use]
pub fn valid_emblems() -> u32 {
    u32::try_from(crate::tabard::emblem_file_ids().len())
        .unwrap_or(EMBLEMS)
        .saturating_sub(INVALID_EMBLEMS)
}

/// The emblem picker's state: the selected emblem, `None` before one.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct EmblemPicker {
    /// The selected emblem.
    pub selected: Option<u32>,
}

impl EmblemPicker {
    /// From the design's emblem.
    #[must_use]
    pub const fn from_tabard(t: &GuildTabard) -> Self {
        Self {
            selected: Some(t.emblem),
        }
    }

    /// Into the design's emblem.
    pub fn write(&self, t: &mut GuildTabard) {
        if let Some(e) = self.selected {
            t.emblem = e;
        }
    }

    /// Randomize: a draw modulo `count`, the one after (wrapping) when that is
    /// the selection, so the emblem always changes.
    pub fn randomize(&mut self, count: u32, mut rand: impl FnMut() -> u32) {
        if count == 0 {
            return;
        }
        let r = rand().checked_rem(count).unwrap_or(0);
        let pick = if self.selected == Some(r) {
            let next = r.saturating_add(1);
            if next == count { 0 } else { next }
        } else {
            r
        };
        self.selected = Some(pick);
    }

    /// A slot's click. An index past `count` is refused; otherwise the
    /// selection moves and the page re-reads the design.
    pub fn click(&mut self, index: u32, count: u32) -> bool {
        if index >= count {
            return false;
        }
        self.selected = Some(index);
        true
    }
}

/// The guild colour count.
pub const GUILD_COLOURS: u32 = 0x10;
/// The brightness step count; the slider runs `0..=BRIGHTNESSES - 1`.
pub const BRIGHTNESSES: u32 = 0x10;
/// The colour picker at open: the brightness of its swatches and of the three
/// colours without a tabard.
pub const DEFAULT_BRIGHTNESS: u32 = 8;
/// The swatches' rows (`columns = ceil(count / rows)`).
pub const PICK_ROWS: u32 = 4;

/// A guild colour and its brightness step.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct ColorGuild {
    /// The colour, `< GUILD_COLOURS`.
    pub colour: u32,
    /// `brightness`, `< BRIGHTNESSES`.
    pub brightness: u32,
}

impl ColorGuild {
    /// Packs: `colorId << 4 | brightness`; Eden masks both to 4 bits.
    #[must_use]
    pub const fn pack(self) -> u32 {
        ((self.colour & 0xf) << 4) | (self.brightness & 0xf)
    }

    /// Unpacks: the high nibble the colour, the low the brightness. Eden takes
    /// the low byte.
    #[must_use]
    pub const fn unpack(packed: u32) -> Self {
        Self {
            colour: (packed >> 4) & 0xf,
            brightness: packed & 0xf,
        }
    }
}

/// The colour picker's radio buttons: which part's colour the swatches and the
/// slider edit.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum ColourTarget {
    /// The background's button.
    Background,
    /// The emblem's button, checked at open.
    Emblem,
    /// The pattern's button.
    Pattern,
}

impl ColourTarget {
    /// The three in button order.
    pub const ALL: [Self; 3] = [Self::Background, Self::Emblem, Self::Pattern];

    /// The colour list's index.
    #[must_use]
    pub const fn index(self) -> usize {
        match self {
            Self::Background => 0,
            Self::Emblem => 1,
            Self::Pattern => 2,
        }
    }

    /// The button's label.
    #[must_use]
    pub const fn text(self) -> u32 {
        match self {
            Self::Background => text::COLOUR_BACKGROUND,
            Self::Emblem => text::COLOUR_EMBLEM,
            Self::Pattern => text::COLOUR_PATTERN,
        }
    }
}

/// The colour picker's state: the three colours (by [`ColourTarget`]) and the
/// edited one. Also the value the brightness slider was last sent: randomize
/// does not send one, so the slider can show another brightness than the
/// colour's until the next button click or re-read.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct ColourPicker {
    /// Background, emblem, pattern.
    pub colours: [ColorGuild; 3],
    /// The edited part.
    pub current: ColourTarget,
    /// The slider's value.
    pub slider: u32,
    /// Counts the values the slider was sent, so a view re-sets it only then (a
    /// drag keeps its own position between steps).
    pub slider_sends: u32,
}

impl Default for ColourPicker {
    /// At open without a tabard: every colour `{0, 8}`, the emblem's
    /// button checked, the slider sent 8.
    fn default() -> Self {
        let none = ColorGuild {
            colour: 0,
            brightness: DEFAULT_BRIGHTNESS,
        };
        Self {
            colours: [none; 3],
            current: ColourTarget::Emblem,
            slider: DEFAULT_BRIGHTNESS,
            slider_sends: 1,
        }
    }
}

impl ColourPicker {
    /// From a tabard's three colours; the slider is sent the edited colour's
    /// brightness.
    pub fn read(&mut self, t: &GuildTabard) {
        self.colours = [
            ColorGuild::unpack(t.background_colour),
            ColorGuild::unpack(t.emblem_colour),
            ColorGuild::unpack(t.pattern_colour),
        ];
        self.send_slider();
    }

    /// Into the design's background, emblem and pattern colours.
    pub fn write(&self, t: &mut GuildTabard) {
        let [background, emblem, pattern] = self.colours;
        t.background_colour = background.pack();
        t.emblem_colour = emblem.pack();
        t.pattern_colour = pattern.pack();
    }

    /// Randomize: six draws of four bits, the brightness before the colour,
    /// background, emblem, pattern. The slider is not sent.
    pub fn randomize(&mut self, mut rand: impl FnMut() -> u32) {
        for c in &mut self.colours {
            c.brightness = rand() & 0xf;
            c.colour = rand() & 0xf;
        }
    }

    /// The edited colour.
    #[must_use]
    pub fn edited(&self) -> ColorGuild {
        self.colours
            .get(self.current.index())
            .copied()
            .unwrap_or_default()
    }

    fn edited_mut(&mut self) -> Option<&mut ColorGuild> {
        self.colours.get_mut(self.current.index())
    }

    fn send_slider(&mut self) {
        self.slider = self.edited().brightness;
        self.slider_sends = self.slider_sends.wrapping_add(1);
    }

    /// A radio button's click: it becomes the edited colour and the slider is
    /// sent its brightness. The design does not change.
    pub fn select(&mut self, target: ColourTarget) {
        self.current = target;
        self.send_slider();
    }

    /// A swatch's click: the edited colour's id. An index past
    /// [`GUILD_COLOURS`] is refused.
    pub fn pick(&mut self, colour: u32) -> bool {
        if colour >= GUILD_COLOURS {
            return false;
        }
        if let Some(c) = self.edited_mut() {
            c.colour = colour;
        }
        true
    }

    /// The slider's value: the edited colour's brightness. A value past the
    /// range is refused.
    pub fn set_brightness(&mut self, brightness: u32) -> bool {
        if brightness >= BRIGHTNESSES {
            return false;
        }
        if let Some(c) = self.edited_mut() {
            c.brightness = brightness;
        }
        self.slider = brightness;
        true
    }

    /// The sixteen swatches, each with the edited brightness, and the one
    /// checked (the edited colour's id).
    #[must_use]
    pub fn swatches(&self) -> ([u32; GUILD_COLOURS as usize], u32) {
        let edited = self.edited();
        let mut out = [0; GUILD_COLOURS as usize];
        for (i, s) in (0..).zip(&mut out) {
            *s = ColorGuild {
                colour: i,
                brightness: edited.brightness,
            }
            .pack();
        }
        (out, edited.colour)
    }
}

/// A guild colour swatch: `cell` (the swatch art, straight RGBA)
/// colour-adjusted by the guild colour `packed`. Alpha is kept.
#[must_use]
pub fn swatch_image(packed: u32, cell: &[u8], side: u32) -> crate::tabard::EmblemImage {
    let mut image = crate::tabard::EmblemImage {
        width: side,
        height: side,
        pixels: cell.to_vec(),
    };
    image.adjust(eden_assets::composite::emblem::guild_colour(packed));
    image
}

/// The slider's value at position `t` (0..=1) over `0..=BRIGHTNESSES - 1`:
/// `min + round(t · (max − min))`.
#[must_use]
pub fn brightness_at(t: f32) -> u32 {
    #[expect(clippy::cast_precision_loss, reason = "a nibble")]
    let span = (BRIGHTNESSES - 1) as f32;
    let v = (t.clamp(0.0, 1.0) * span).round();
    #[expect(
        clippy::cast_possible_truncation,
        clippy::cast_sign_loss,
        reason = "clamped to 0..=15"
    )]
    let v = v as u32;
    v.min(BRIGHTNESSES - 1)
}

/// The slider's position for `brightness`.
#[must_use]
pub fn brightness_position(brightness: u32) -> f32 {
    #[expect(clippy::cast_precision_loss, reason = "a nibble")]
    let t = brightness.min(BRIGHTNESSES - 1) as f32 / (BRIGHTNESSES - 1) as f32;
    t
}

/// The emblem strip's layout: slot `index` of `count` as
/// `(column, row)`. The first `floor(count / 2)` slots run along the top
/// row, the rest along the second.
#[must_use]
pub const fn slot_cell_at(index: u32, count: u32) -> (u32, u32) {
    let top = count >> 1;
    if index < top {
        (index, 0)
    } else {
        (index.saturating_sub(top), 1)
    }
}

/// The emblem strip's columns, the longer row's.
#[must_use]
pub const fn slot_columns(count: u32) -> u32 {
    let top = count >> 1;
    let bottom = count.saturating_sub(top);
    if top > bottom { top } else { bottom }
}

/// An emblem slot's texture for emblem `index`: its file
/// through `load`, colour-adjusted by
/// [`SLOT_COLOUR`], then turned upright as the slot turns it (the same turn as
/// the tabard frame's, [`crate::tabard::portrait`]). `None` when the file will
/// not load.
pub fn slot_image(
    index: u32,
    load: impl FnOnce(u32) -> Option<crate::tabard::EmblemImage>,
) -> Option<crate::tabard::EmblemImage> {
    let file = *crate::tabard::emblem_file_ids().get(usize::try_from(index).ok()?)?;
    if file == 0 {
        return None;
    }
    let mut image = load(file)?;
    image.adjust(eden_assets::composite::emblem::guild_colour(SLOT_COLOUR));
    Some(crate::tabard::portrait(&image))
}

/// The guild facts the page reads.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct GuildFacts {
    /// The player has a guild (id not 0).
    pub in_guild: bool,
    /// The player's guild rank.
    pub rank: u8,
    /// The guild's tabard.
    pub tabard: Option<GuildTabard>,
}

/// The guild's tabard: the record's cape while its level passes
/// [`TABARD_LEVEL_FLOOR`].
#[must_use]
pub fn guild_tabard(level: u32, cape: GuildTabard) -> Option<GuildTabard> {
    (level > TABARD_LEVEL_FLOOR).then_some(cape)
}

/// The page's state.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct TabardPage {
    /// The price.
    price: u32,
    /// The full page, else the empty one.
    full: bool,
    /// The design.
    design: GuildTabard,
    /// An Accept waits.
    pending: bool,
    /// The doll zoom flag (starts on).
    zoom: bool,
    /// The pattern picker.
    pattern: PatternPicker,
    /// The emblem picker.
    emblem: EmblemPicker,
    /// The colour picker.
    colour: ColourPicker,
}

impl TabardPage {
    /// At open for `price` (the service's value): full with a guild, the
    /// design the guild's tabard or a random one (`rand`).
    pub fn new(price: u32, guild: &GuildFacts, rand: impl FnMut() -> u32) -> Self {
        let mut page = Self {
            price,
            full: guild.in_guild,
            design: GuildTabard::default(),
            pending: false,
            zoom: true,
            pattern: PatternPicker::default(),
            emblem: EmblemPicker::default(),
            colour: ColourPicker::default(),
        };
        if guild.in_guild {
            page.create_full(guild, rand);
        }
        page
    }

    /// The full page: the guild's tabard to the pickers, else a random one.
    fn create_full(&mut self, guild: &GuildFacts, rand: impl FnMut() -> u32) {
        self.full = true;
        match guild.tabard {
            Some(t) => {
                self.design = t;
                self.pattern = PatternPicker::from_tabard(&t);
                self.emblem = EmblemPicker::from_tabard(&t);
                self.colour.read(&t);
            }
            None => self.random(guild, rand),
        }
    }

    /// The guild assigned on the empty page: the full page.
    pub fn on_guild_assigned(&mut self, guild: &GuildFacts, rand: impl FnMut() -> u32) {
        if !self.full && guild.in_guild {
            self.create_full(guild, rand);
        }
    }

    /// Random design: the colour, emblem and pattern pickers randomize, then
    /// write the design in that order, so the colour picker's six draws come
    /// first.
    pub fn random(&mut self, guild: &GuildFacts, mut rand: impl FnMut() -> u32) {
        self.colour.randomize(&mut rand);
        self.emblem.randomize(valid_emblems(), &mut rand);
        self.pattern.randomize(&mut rand);
        self.colour.write(&mut self.design);
        self.emblem.write(&mut self.design);
        self.pattern.write(&mut self.design, guild.tabard.as_ref());
    }

    /// A colour radio button: the picker edits that part's colour; the
    /// design does not change.
    pub fn select_colour(&mut self, target: ColourTarget) {
        self.colour.select(target);
    }

    /// A colour swatch's click: the edited colour's id, then the page writes
    /// the design. `false` for an index past the swatches.
    pub fn pick_colour(&mut self, colour: u32) -> bool {
        if !self.colour.pick(colour) {
            return false;
        }
        self.colour.write(&mut self.design);
        true
    }

    /// The brightness slider's value: the edited colour's brightness, then
    /// the design is written. `false` past the range.
    pub fn set_brightness(&mut self, brightness: u32) -> bool {
        if !self.colour.set_brightness(brightness) {
            return false;
        }
        self.colour.write(&mut self.design);
        true
    }

    /// The colour picker.
    #[must_use]
    pub const fn colour(&self) -> ColourPicker {
        self.colour
    }

    /// A pattern picker button: the picker steps and writes the design.
    pub fn step_pattern(&mut self, kind: ArrowKind, guild: &GuildFacts) {
        self.pattern.step(kind);
        self.pattern.write(&mut self.design, guild.tabard.as_ref());
    }

    /// An emblem slot's click: the picker selects it and writes the design.
    /// `false` for an index past the strip.
    pub fn click_emblem(&mut self, index: u32) -> bool {
        if !self.emblem.click(index, valid_emblems()) {
            return false;
        }
        self.emblem.write(&mut self.design);
        true
    }

    /// The emblem picker.
    #[must_use]
    pub const fn emblem(&self) -> EmblemPicker {
        self.emblem
    }

    /// The zoom button: the zoom flips; the doll's preset (6 when it was set, else
    /// [`DOLL_ZOOM_CREATE`]).
    pub fn toggle_zoom(&mut self) -> u32 {
        let was = self.zoom;
        self.zoom = !was;
        if was {
            DOLL_ZOOM_TOGGLED
        } else {
            DOLL_ZOOM_CREATE
        }
    }

    /// The full page is shown (else the empty one).
    #[must_use]
    pub const fn full(&self) -> bool {
        self.full
    }

    /// The design.
    #[must_use]
    pub const fn design(&self) -> GuildTabard {
        self.design
    }

    /// The pattern picker.
    #[must_use]
    pub const fn pattern(&self) -> PatternPicker {
        self.pattern
    }

    /// The price.
    #[must_use]
    pub const fn price(&self) -> u32 {
        self.price
    }

    /// The Accept gate at `gold`.
    #[must_use]
    pub fn accept_enabled(&self, gold: u32, guild: &GuildFacts) -> bool {
        !self.pending
            && guild.in_guild
            && self.price <= gold
            && guild.rank > RANK_ABOVE
            && guild.tabard != Some(self.design)
    }

    /// Accept while enabled: `CtoS 56 {price, design}`, and the page waits.
    pub fn accept(&mut self, gold: u32, guild: &GuildFacts) -> Option<(u32, GuildTabard)> {
        if !self.full || !self.accept_enabled(gold, guild) {
            return None;
        }
        self.pending = true;
        Some((self.price, self.design))
    }

    /// Success for `transaction`: `true` when it closes the page.
    pub fn on_success(&mut self, transaction: u8) -> bool {
        if transaction != SERVICE || !self.pending {
            return false;
        }
        self.pending = false;
        true
    }

    /// Error for `transaction`: the error box's text while pending.
    pub fn on_error(&mut self, transaction: u8, error: u32) -> Option<u32> {
        if transaction != SERVICE || !self.pending {
            return None;
        }
        self.pending = false;
        Some(super::error_text(SERVICE, error))
    }
}

/// `CtoS 56`'s wire form of a tabard: the first five words as bytes, the
/// emblem as a word, the dye as a byte (the wire cape's shape).
#[must_use]
pub fn wire(t: &GuildTabard) -> ([u8; 5], u16, u8) {
    let byte = |v: u32| u8::try_from(v).unwrap_or(u8::MAX);
    (
        [
            byte(t.background_colour),
            byte(t.pattern_colour),
            byte(t.emblem_colour),
            byte(t.background),
            byte(t.pattern),
        ],
        u16::try_from(t.emblem).unwrap_or(u16::MAX),
        byte(t.dye),
    )
}

#[cfg(test)]
mod tests {
    use super::*;

    fn guild(rank: u8, tabard: Option<GuildTabard>) -> GuildFacts {
        GuildFacts {
            in_guild: true,
            rank,
            tabard,
        }
    }

    /// The arrows: large ones step the background, small ones the pattern
    /// carrying into the background, every step wrapping.
    #[test]
    fn the_pattern_arrows_step_and_wrap() {
        let mut p = PatternPicker::default();
        p.step(ArrowKind::LeftLarge);
        assert_eq!((p.background, p.pattern), (BACKGROUNDS - 1, 0));
        p.step(ArrowKind::RightLarge);
        assert_eq!(p.background, 0);
        p.step(ArrowKind::Left);
        assert_eq!((p.background, p.pattern), (BACKGROUNDS - 1, PATTERNS - 1));
        p.step(ArrowKind::Right);
        assert_eq!((p.background, p.pattern), (0, 0));
        p.step(ArrowKind::Right);
        assert_eq!((p.background, p.pattern), (0, 1));
    }

    /// The Accept gate: a guild, the gold, rank above 4, a changed
    /// design; Accept sends `{price, design}` once, until `204` or `198`.
    /// Fails when `accept_enabled` has no rank test.
    #[test]
    fn accept_needs_rank_gold_and_a_change() {
        let current = GuildTabard {
            background: 2,
            pattern: 5,
            dye: 3,
            ..GuildTabard::default()
        };
        let mut page = TabardPage::new(1_000, &guild(5, Some(current)), || 0);
        assert_eq!(page.design(), current, "the guild's tabard");
        assert!(
            !page.accept_enabled(1_000, &guild(5, Some(current))),
            "unchanged"
        );
        let g = guild(5, Some(current));
        page.step_pattern(ArrowKind::Right, &g);
        assert_eq!(page.design().pattern, 6);
        assert_eq!(page.design().dye, 3, "the guild's dye");
        assert!(!page.accept_enabled(999, &g), "gold");
        assert!(
            !page.accept_enabled(1_000, &guild(4, Some(current))),
            "rank"
        );
        assert!(page.accept_enabled(1_000, &g));
        assert_eq!(page.accept(1_000, &g), Some((1_000, page.design())));
        assert_eq!(page.accept(1_000, &g), None, "pending");
        assert_eq!(
            page.on_error(SERVICE, 0),
            Some(crate::vendor::error_text(SERVICE, 0))
        );
        assert!(page.accept(1_000, &g).is_some());
        assert!(!page.on_success(1));
        assert!(page.on_success(SERVICE));
    }

    /// No guild: the empty page; the assignment builds the full one with a
    /// random design (no tabard), its dye 0. The zoom starts on: the first
    /// press sends 6, the second 1.
    #[test]
    fn the_empty_page_becomes_full_on_assignment() {
        crate::tabard::use_test_emblems();
        let none = GuildFacts::default();
        let mut page = TabardPage::new(500, &none, || 0);
        assert!(!page.full());
        assert_eq!(page.accept(500, &none), None);
        let mut n = 0;
        page.on_guild_assigned(&guild(6, None), || {
            n += 7;
            n
        });
        assert!(page.full());
        // The random design's order: the colour picker's six draws (7..=42), then
        // the emblem (49), then the pattern (56, 63).
        assert_eq!(page.emblem().selected, Some(49));
        assert_eq!(
            page.pattern(),
            PatternPicker {
                background: 56 % BACKGROUNDS,
                pattern: 63 % PATTERNS
            }
        );
        assert_eq!(page.toggle_zoom(), DOLL_ZOOM_TOGGLED);
        assert_eq!(page.toggle_zoom(), DOLL_ZOOM_CREATE);
        assert_eq!(wire(&page.design()), ([0xe7, 0xa3, 0xc5, 2, 31], 49, 0));
    }

    /// The colour picker: the three colour words unpack into background,
    /// emblem, pattern; the emblem's button starts checked; a swatch sets
    /// the edited colour's id and the slider its brightness, each written
    /// back packed; a radio click moves the slider but not the design;
    /// randomize draws brightness then colour per part and leaves the
    /// slider. Fails when `write` stores the emblem's colour as the pattern's.
    #[test]
    fn the_colour_picker_edits_one_part_at_a_time() {
        assert_eq!(ColorGuild::unpack(0xc5).pack(), 0xc5);
        assert_eq!(
            ColorGuild::unpack(0x3a),
            ColorGuild {
                colour: 3,
                brightness: 10
            }
        );
        let current = GuildTabard {
            background_colour: 0x3a,
            pattern_colour: 0x8f,
            emblem_colour: 0xc5,
            ..GuildTabard::default()
        };
        let g = guild(5, Some(current));
        let mut page = TabardPage::new(1_000, &g, || 0);
        let c = page.colour();
        assert_eq!(c.current, ColourTarget::Emblem);
        assert_eq!(c.edited(), ColorGuild::unpack(0xc5));
        assert_eq!(c.slider, 5);
        let (swatches, checked) = c.swatches();
        assert_eq!((swatches[0], swatches[15], checked), (0x05, 0xf5, 12));
        assert!(page.pick_colour(2));
        assert_eq!(page.design().emblem_colour, 0x25);
        assert_eq!(page.design().pattern_colour, 0x8f, "only the edited part");
        assert!(page.accept_enabled(1_000, &g));
        assert!(!page.pick_colour(GUILD_COLOURS));
        let sends = page.colour().slider_sends;
        page.select_colour(ColourTarget::Pattern);
        assert_eq!(page.colour().slider, 0xf);
        assert_eq!(page.colour().slider_sends, sends.wrapping_add(1));
        assert!(page.set_brightness(4));
        assert_eq!(page.design().pattern_colour, 0x84);
        assert!(!page.set_brightness(BRIGHTNESSES));
        let mut n = 0;
        page.random(&g, || {
            n += 1;
            n
        });
        let [bg, emblem, pattern] = page.colour().colours;
        assert_eq!(
            (bg.brightness, bg.colour, emblem.brightness, emblem.colour),
            (1, 2, 3, 4)
        );
        assert_eq!((pattern.brightness, pattern.colour), (5, 6));
        assert_eq!(page.colour().slider, 4, "Random does not move the slider");
        assert_eq!(page.design().background_colour, 0x21);
        assert_eq!(page.design().emblem_colour, 0x43);
        assert_eq!(page.design().pattern_colour, 0x65);
        // The slider's integer value rounds.
        for b in 0..BRIGHTNESSES {
            assert_eq!(brightness_at(brightness_position(b)), b);
        }
        assert_eq!(brightness_at(0.5), 8);
        assert_eq!(brightness_at(2.0), BRIGHTNESSES - 1);
    }

    /// Randomize: the draw modulo the valid count, moved one on (and
    /// wrapping) when it is the selection. A click selects; an index past
    /// the strip is refused. Fails when `randomize` has no step.
    #[test]
    fn the_emblem_picker_always_changes_and_clicks_select() {
        assert_eq!(
            valid_emblems(),
            EMBLEMS - INVALID_EMBLEMS,
            "the client's table"
        );
        crate::tabard::use_test_emblems();
        let count = valid_emblems();
        assert_eq!(count, EMBLEMS - INVALID_EMBLEMS);
        let mut e = EmblemPicker::default();
        e.randomize(count, || count + 3);
        assert_eq!(e.selected, Some(3));
        e.randomize(count, || 3);
        assert_eq!(e.selected, Some(4), "the selection again: the next");
        e.selected = Some(count - 1);
        e.randomize(count, || count - 1);
        assert_eq!(e.selected, Some(0), "wraps");
        assert!(!e.click(count, count));
        assert!(e.click(9, count));
        let mut t = GuildTabard::default();
        e.write(&mut t);
        assert_eq!(t.emblem, 9);
        let current = GuildTabard {
            emblem: 40,
            ..GuildTabard::default()
        };
        let g = guild(5, Some(current));
        let mut page = TabardPage::new(1_000, &g, || 0);
        assert_eq!(page.emblem().selected, Some(40));
        assert!(page.click_emblem(41));
        assert_eq!(page.design().emblem, 41);
        assert!(page.accept_enabled(1_000, &g));
        assert!(!page.click_emblem(count));
        // The strip: two rows, the first half along the top.
        assert_eq!(slot_cell_at(0, count), (0, 0));
        assert_eq!(slot_cell_at(count >> 1, count), (0, 1));
        assert_eq!(
            slot_cell_at(count - 1, count),
            (count - (count >> 1) - 1, 1)
        );
        assert_eq!(slot_columns(count), 86);
        assert_eq!(slot_columns(5), 3);
    }
}
