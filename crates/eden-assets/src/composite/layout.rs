//! The composite atlas layout: which rectangle of which blit slot each body
//! region occupies, per profession and sex.
//!
//! This is the whole spec of where a composited character's pixels go.
//!
//! # The tables
//!
//! | Table | What |
//! |---|---|
//! | slot dimensions (6) | slot dimensions ([`slot_desc`]) |
//! | slot formats (6) | slot pixel format |
//! | the component table (20 entries) | composite type -> component ([`component_for_type`]) |
//! | the resolution scale (2) | `{1, 2}` ([`CompositeRes`]) |
//! | the layouts | per `(prof, sex, blitId)`: a component-indexed offsets block over a rect array |
//!
//! A component has `offsets[component + 1] - offsets[component]` rects from
//! index `offsets[component]`. [`blt_rects`] reads that; Eden keeps the 17
//! distinct `(offsets, rects)` pairs once (`LAYOUTS`) and an index
//! (`LAYOUT_INDEX`, built from each profession and sex's skin and armour
//! layouts). The emblem rect is the whole of slot 2, from [`slot_desc`].
//!
//! # Blit slot 0 is not universal
//!
//! Blit slot 0 is **not** identical for all 11 professions x both sexes (a
//! universal body/skin atlas). The professions 5/6 and 7 have their
//! own skin layouts:
//!
//! * professions 0-4 and 8-10 share one layout (8 rects),
//! * professions 5 and 6 share another (5 rects),
//! * profession 7 has its own (7 rects).
//!
//! Assumed: on the usual profession id ordering those are Mesmer, Elementalist
//! and Assassin, three professions with distinctive skin exposure; the
//! constants below are numbered, not named.
//!
//! Every slot is a *partition*: each skin, armour and emblem layout's
//! distinct rects tile their slot exactly, with no overlap and no gap. The
//! test module asserts it.

use std::cell::Cell;

use crate::material::CombineOp;

/// The number of blit-texture slots.
pub const MODEL_NUM_TEX_BLITIDS: usize = 6;
/// The number of composite components.
pub const COMPOSITE_COMPONENTS: usize = 8;
/// The number of professions.
pub const CHAR_PROFESSIONS: usize = 11;
/// The number of sexes.
pub const CHAR_APPEARANCE_SEXES: usize = 2;
/// The number of composite type values the component table maps
/// ([`component_for_type`]).
pub const COMPOSITE_TYPES: usize = 20;

/// A rect out of the layout tables: `[x0, y0)` to `[x1, y1)`, in texels of the
/// destination slot at full resolution.
#[derive(Clone, Copy, PartialEq, Eq, Hash, Debug)]
pub struct Rect {
    /// Left edge, inclusive.
    pub x0: u32,
    /// Top edge, inclusive.
    pub y0: u32,
    /// Right edge, exclusive.
    pub x1: u32,
    /// Bottom edge, exclusive.
    pub y1: u32,
}

impl Rect {
    /// Width in texels, saturating at zero for a degenerate rect.
    #[must_use]
    pub const fn width(&self) -> u32 {
        self.x1.saturating_sub(self.x0)
    }

    /// Height in texels, saturating at zero for a degenerate rect.
    #[must_use]
    pub const fn height(&self) -> u32 {
        self.y1.saturating_sub(self.y0)
    }

    /// Area in texels. Cannot overflow: both edges come from the tables below
    /// and are bounded by 512.
    #[must_use]
    #[allow(
        clippy::arithmetic_side_effects,
        reason = "both edges come from the shipped tables and are bounded by 512; the product cannot overflow u64"
    )]
    pub const fn area(&self) -> u64 {
        (self.width() as u64) * (self.height() as u64)
    }

    /// Whether this rect covers no texels.
    #[must_use]
    pub const fn is_empty(&self) -> bool {
        self.width() == 0 || self.height() == 0
    }

    /// This rect at the given resolution: every edge divided by the scale, as
    /// the texture blit does.
    ///
    /// Half resolution is *exactly* an integer divide of the layout rects by
    /// 2 — there is no separate half-resolution table. Every coordinate in the
    /// shipped tables is a multiple of 64, so no rect is distorted by it.
    #[must_use]
    pub const fn scaled(&self, res: CompositeRes) -> Self {
        let s = res.scale();
        #[allow(
            clippy::integer_division,
            clippy::arithmetic_side_effects,
            reason = "the client's own integer divide by the resolution's scale, which is 1 or 2 and never 0"
        )]
        Self {
            x0: self.x0 / s,
            y0: self.y0 / s,
            x1: self.x1 / s,
            y1: self.y1 / s,
        }
    }

    /// Whether two rects share at least one texel.
    #[must_use]
    pub const fn overlaps(&self, other: &Self) -> bool {
        self.x0 < other.x1 && other.x0 < self.x1 && self.y0 < other.y1 && other.y0 < self.y1
    }
}

/// The composite resolution — there are exactly two, with scales `{1, 2}`.
#[derive(Clone, Copy, PartialEq, Eq, Hash, Debug)]
pub enum CompositeRes {
    /// Full size: the slot's own dimensions, scale 1.
    Full,
    /// Half size in each axis, scale 2.
    Half,
}

impl CompositeRes {
    /// the resolution scale at `res`.
    #[must_use]
    pub const fn scale(self) -> u32 {
        match self {
            Self::Full => 1,
            Self::Half => 2,
        }
    }
}

/// The blit-texture slot — which of a model's six blit-texture slots.
#[derive(Clone, Copy, PartialEq, Eq, Hash, Debug)]
pub enum TexBlitId {
    /// `0` — 512 x 256 DXT1. The body/skin atlas.
    Skin,
    /// `1` — 512 x 512 DXT5. The armour atlas, per profession *and* sex.
    Armour,
    /// `2` — 256 x 128 DXT5. The guild tabard / emblem.
    Emblem,
    /// `3` — no dimensions, no format. Never composited into.
    Slot3,
    /// `4` — no dimensions, no format. Externally supplied: the environment
    /// cube map. A player's slot 4 holds the map's cube map and, when the map
    /// has none, the cube texture `fileId 296939`, so it is never empty: a layer
    /// naming it samples a cube, the map's or 296939. No layered layer names
    /// it; a few binary (`DX9S` technique) layers do (items 1985..=1988,
    /// 2023..=2025). Eden gives them the map's first cube-map sample, else
    /// 296939 (`eden_client::dx9s_material::Dx9sTechnique::env_cubes`).
    EnvironmentCube,
    /// `5` — no dimensions, no format. Never composited into.
    Slot5,
}

impl TexBlitId {
    /// This slot's index, `0..=5`.
    #[must_use]
    pub const fn index(self) -> usize {
        match self {
            Self::Skin => 0,
            Self::Armour => 1,
            Self::Emblem => 2,
            Self::Slot3 => 3,
            Self::EnvironmentCube => 4,
            Self::Slot5 => 5,
        }
    }

    /// The slot with this index, or `None` past the last.
    #[must_use]
    pub const fn from_index(index: usize) -> Option<Self> {
        match index {
            0 => Some(Self::Skin),
            1 => Some(Self::Armour),
            2 => Some(Self::Emblem),
            3 => Some(Self::Slot3),
            4 => Some(Self::EnvironmentCube),
            5 => Some(Self::Slot5),
            _ => None,
        }
    }
}

/// The pixel format of a composite destination slot.
///
/// Only DXT1 (pixel format `15`) and DXT5 (`19`) appear. Slots 3-5 have no
/// format.
///
/// A composite destination being block-compressed is not a contradiction: the
/// DXT colour adjust transforms block *endpoints* in place.
#[derive(Clone, Copy, PartialEq, Eq, Hash, Debug)]
pub enum SlotFormat {
    /// pixel format 15, 4 bits/texel, 8-byte blocks.
    Dxt1,
    /// pixel format 19, 8 bits/texel, 16-byte blocks.
    Dxt5,
}

impl SlotFormat {
    /// The pixel format ordinal.
    #[must_use]
    pub const fn gr_pixel_format(self) -> u32 {
        match self {
            Self::Dxt1 => 15,
            Self::Dxt5 => 19,
        }
    }
}

/// A composite slot's destination texture description at full resolution.
#[derive(Clone, Copy, PartialEq, Eq, Hash, Debug)]
pub struct SlotDesc {
    /// Width in texels.
    pub width: u32,
    /// Height in texels.
    pub height: u32,
    /// The slot's format, or `None` for the three slots that have none.
    pub format: Option<SlotFormat>,
}

/// A slot's dimensions and format.
#[must_use]
pub const fn slot_desc(slot: TexBlitId) -> SlotDesc {
    match slot {
        TexBlitId::Skin => SlotDesc {
            width: 512,
            height: 256,
            format: Some(SlotFormat::Dxt1),
        },
        TexBlitId::Armour => SlotDesc {
            width: 512,
            height: 512,
            format: Some(SlotFormat::Dxt5),
        },
        TexBlitId::Emblem => SlotDesc {
            width: 256,
            height: 128,
            format: Some(SlotFormat::Dxt5),
        },
        TexBlitId::Slot3 | TexBlitId::EnvironmentCube | TexBlitId::Slot5 => SlotDesc {
            width: 0,
            height: 0,
            format: None,
        },
    }
}

/// **Which atlas one material layer samples** — the composite's other half.
///
/// The mapping from a sub-model to an atlas is **not a property of the
/// composite plan and never will be**; it is authored per *material layer*, in
/// the model file. A layer's stored blit value (low five bits) names a blit
/// slot (`0..=5`; `>= 6` is none). If that slot has a composite texture it is
/// sampled; else the layer's own base texture, by its texture-path index; else
/// white.
///
/// That value is what Eden parses as [`CombineOp`], and
/// [`COMBINE_TABLE`](crate::material::types::COMBINE_TABLE) `= [6, 0, 1, 2, 3, 4, 5]`
/// is a **`+1`-biased encoding with disk `0` meaning "no blit texture"**. So
/// the whole of the mapping is
/// [`TexBlitId::from_index`] of the stored value, with `6` as the sentinel —
/// and that is what this function is.
///
/// **The `+1` bias is the trap.** Forget it and every layer shifts one slot:
/// skin layers draw armour and armour layers draw the empty emblem slot. Only
/// the second half of that is visible, and an implementer who fixes what they
/// can see binds one atlas everywhere — which draws the face and hands in a
/// vertically squashed patch of chest armour, right geometry, right shading,
/// right silhouette. **Nothing in the picture shows it.**
///
/// Returning `Some` does **not** mean the slot has a composite texture bound:
/// slots 3 and 5 are expressible on disk (bytes `4` and `6`), a correct decode
/// may produce them, and they never hold a composite texture, so the layer
/// falls back to its base texture. Ask
/// [`is_composited`] for that; this answers only *which slot the layer names*.
#[must_use]
pub const fn blit_slot_for(combine: CombineOp) -> Option<TexBlitId> {
    if (combine.value as usize) >= MODEL_NUM_TEX_BLITIDS {
        // `COMBINE_DEFAULT`, the sentinel. **Not slot 0.** Treating it as slot
        // 0 is invisible on every prop and NPC — their slot 0 holds nothing
        // so the fallback fires and the picture is right — and shows up only
        // on characters, as hair and eyes wearing skin.
        return None;
    }
    TexBlitId::from_index(combine.value as usize)
}

/// Whether the compositor ever writes this slot.
///
/// True for exactly [`TexBlitId::Skin`], [`TexBlitId::Armour`] and
/// [`TexBlitId::Emblem`] — the three with non-zero dimensions and a
/// format. The other three are `(0, 0)` with no format, so a layer naming one
/// always falls through to the model's own textures.
///
/// [`TexBlitId::EnvironmentCube`] is **legal and real** — it holds the map's
/// cube map — and is `false` here only because the *composite* path does not
/// write it. Do not read this as "illegal".
#[must_use]
pub const fn is_composited(slot: TexBlitId) -> bool {
    slot_desc(slot).format.is_some()
}

/// A profession index, `0..CHAR_PROFESSIONS`.
///
/// Deliberately not an enum of named professions: the profession ids'
/// names are not known, and naming them
/// from folklore would put an unverified claim behind a type.
#[derive(Clone, Copy, PartialEq, Eq, Hash, Debug)]
pub struct Profession(u8);

/// A sex index, `0..CHAR_APPEARANCE_SEXES`. Which is which is not known.
///
/// It selects more than a layout table: an item record's two five-word field
/// sets are indexed by this same value (see
/// [`super::CompositeItem::files`]), so one value drives both halves of a
/// component's blit. Assumed: sex 1 is female (its scale is `0.06` less, and
/// face and hair take the lower composite type); the indices stay numbered.
#[derive(Clone, Copy, PartialEq, Eq, Hash, Debug)]
pub struct Sex(u8);

/// A composite component, `0..COMPOSITE_COMPONENTS`.
///
/// Assumed: each component is a body region, and the several composite types
/// feeding one ([`component_for_type`]) are the base body part plus the armour
/// piece(s) worn there. The components are numbered.
#[derive(Clone, Copy, PartialEq, Eq, Hash, Debug)]
pub struct Component(u8);

macro_rules! bounded_index {
    ($t:ty, $limit:expr, $what:literal) => {
        impl $t {
            #[doc = concat!("The ", $what, " with this index, or `None` at or past the client's own bound.")]
            #[must_use]
            pub const fn new(index: u8) -> Option<Self> {
                if (index as usize) < $limit {
                    Some(Self(index))
                } else {
                    None
                }
            }

            #[doc = concat!("This ", $what, "'s index.")]
            #[must_use]
            pub const fn index(self) -> u8 {
                self.0
            }
        }
    };
}

bounded_index!(Profession, CHAR_PROFESSIONS, "profession");
bounded_index!(Sex, CHAR_APPEARANCE_SEXES, "sex");
bounded_index!(Component, COMPOSITE_COMPONENTS, "component");

/// Which component each composite type contributes to, one per type. `8`
/// means "no composite component" (the valid range is `0..=7`).
const COMPONENTS: [u8; COMPOSITE_TYPES] =
    [8, 8, 8, 3, 6, 4, 5, 7, 7, 7, 0, 0, 2, 2, 6, 3, 4, 2, 5, 1];

thread_local! {
    /// A test's made-up table ([`use_test_components`]), this thread only.
    static TEST_COMPONENTS: Cell<Option<&'static [u8]>> = const { Cell::new(None) };
}

/// This thread's test table, else the shipped one.
fn components() -> &'static [u8] {
    TEST_COMPONENTS.get().unwrap_or(&COMPONENTS)
}

/// Makes a made-up component table this thread's: for tests (here and in
/// other crates). Not the real one: types 0..=2 have no
/// component; faces go to component 0, hair to 2 and the base body types
/// 3..=6 to components 3..=6 in order, as `base_colours` reads them; the rest
/// are invented (types 3..=19: `[3, 4, 5, 6, 7, 7, 7, 0, 0, 2, 2, 4, 3, 5, 2,
/// 6, 1]`), every component fed.
#[doc(hidden)]
pub fn use_test_components() {
    static MADE_UP: [u8; COMPOSITE_TYPES] =
        [8, 8, 8, 3, 4, 5, 6, 7, 7, 7, 0, 0, 2, 2, 4, 3, 5, 2, 6, 1];
    TEST_COMPONENTS.set(Some(&MADE_UP));
}

/// The component lookup: the component a composite type
/// contributes to, or `None` where the table says "not composited".
///
/// A type at or past the table also returns `None`.
#[must_use]
pub fn component_for_type(composite_type: u32) -> Option<Component> {
    let index = usize::try_from(composite_type).ok()?;
    Component::new(*components().get(index)?)
}

/// One `(offsets, rects)` pair: a component-indexed slice map over a rect
/// array.
#[derive(Clone, Copy, Debug)]
struct Layout {
    /// `offsets[component]..offsets[component + 1]` indexes `rects`.
    /// Nine entries; the ninth is the total, and equals `rects.len()`.
    offsets: [u8; COMPOSITE_COMPONENTS + 1],
    rects: &'static [Rect],
}

const fn r(x0: u32, y0: u32, x1: u32, y1: u32) -> Rect {
    Rect { x0, y0, x1, y1 }
}

const fn layout(offsets: [u8; COMPOSITE_COMPONENTS + 1], rects: &'static [Rect]) -> Layout {
    Layout { offsets, rects }
}

// --- Blit slot 0, the skin atlas (512 x 256) ---------------------------------

/// Skin, professions 0-4 and 8-10.
static SKIN_COMMON: [Rect; 8] = [
    r(0, 0, 256, 128),
    r(0, 0, 256, 128),
    r(0, 0, 256, 128),
    r(256, 128, 512, 256),
    r(384, 0, 512, 128),
    r(256, 0, 384, 128),
    r(128, 128, 256, 256),
    r(0, 128, 128, 256),
];

/// Skin, professions 5 and 6.
static SKIN_PROF56: [Rect; 5] = [
    r(0, 0, 256, 128),
    r(0, 0, 256, 128),
    r(0, 0, 256, 128),
    r(256, 0, 512, 256),
    r(0, 128, 256, 256),
];

/// Skin, profession 7.
static SKIN_PROF7: [Rect; 7] = [
    r(0, 0, 256, 128),
    r(0, 0, 256, 128),
    r(0, 0, 256, 128),
    r(256, 128, 512, 256),
    r(384, 0, 512, 128),
    r(256, 0, 384, 128),
    r(0, 128, 256, 256),
];

// --- Blit slot 1, the armour atlas (512 x 512) -------------------------------

static ARMOUR_1: [Rect; 9] = [
    r(384, 448, 512, 512),
    r(256, 448, 384, 512),
    r(256, 256, 512, 384),
    r(256, 384, 512, 448),
    r(0, 0, 256, 256),
    r(256, 0, 512, 128),
    r(256, 128, 512, 256),
    r(0, 256, 256, 384),
    r(0, 384, 256, 512),
];

static ARMOUR_3: [Rect; 9] = [
    r(256, 448, 384, 512),
    r(256, 256, 512, 384),
    r(256, 384, 512, 448),
    r(384, 448, 512, 512),
    r(0, 0, 256, 256),
    r(256, 0, 512, 128),
    r(256, 128, 512, 256),
    r(0, 256, 256, 384),
    r(0, 384, 256, 512),
];

static ARMOUR_4: [Rect; 9] = [
    r(384, 448, 512, 512),
    r(256, 448, 384, 512),
    r(256, 256, 512, 384),
    r(256, 384, 512, 448),
    r(0, 0, 256, 256),
    r(384, 0, 512, 128),
    r(256, 128, 512, 256),
    r(0, 256, 256, 512),
    r(256, 0, 384, 128),
];

static ARMOUR_5: [Rect; 9] = [
    r(256, 448, 384, 512),
    r(256, 256, 512, 384),
    r(256, 384, 512, 448),
    r(384, 448, 512, 512),
    r(0, 0, 256, 256),
    r(384, 0, 512, 128),
    r(256, 128, 512, 256),
    r(0, 256, 256, 512),
    r(256, 0, 384, 128),
];

static ARMOUR_7: [Rect; 10] = [
    r(384, 448, 512, 512),
    r(256, 384, 384, 512),
    r(256, 256, 512, 384),
    r(384, 384, 512, 448),
    r(0, 0, 256, 256),
    r(256, 0, 384, 128),
    r(256, 128, 512, 256),
    r(384, 0, 512, 128),
    r(0, 256, 256, 384),
    r(0, 384, 256, 512),
];

static ARMOUR_8: [Rect; 9] = [
    r(256, 384, 384, 512),
    r(256, 256, 512, 384),
    r(384, 384, 512, 512),
    r(0, 0, 256, 256),
    r(256, 0, 384, 128),
    r(256, 128, 512, 256),
    r(384, 0, 512, 128),
    r(0, 256, 256, 384),
    r(0, 384, 256, 512),
];

static ARMOUR_10: [Rect; 10] = [
    r(384, 448, 512, 512),
    r(256, 384, 384, 512),
    r(256, 256, 512, 384),
    r(384, 384, 512, 448),
    r(0, 0, 256, 256),
    r(256, 0, 384, 128),
    r(0, 256, 256, 384),
    r(384, 0, 512, 128),
    r(256, 128, 512, 256),
    r(0, 384, 256, 512),
];

static ARMOUR_11: [Rect; 9] = [
    r(256, 384, 384, 512),
    r(256, 256, 512, 384),
    r(384, 384, 512, 512),
    r(0, 0, 256, 256),
    r(256, 0, 384, 128),
    r(0, 256, 256, 384),
    r(384, 0, 512, 128),
    r(256, 128, 512, 256),
    r(0, 384, 256, 512),
];

static ARMOUR_12: [Rect; 8] = [
    r(384, 448, 512, 512),
    r(256, 448, 384, 512),
    r(256, 256, 512, 384),
    r(256, 384, 512, 448),
    r(0, 0, 256, 256),
    r(256, 0, 512, 128),
    r(0, 256, 256, 512),
    r(256, 128, 512, 256),
];

static ARMOUR_13: [Rect; 8] = [
    r(256, 448, 384, 512),
    r(256, 256, 512, 384),
    r(256, 384, 512, 448),
    r(384, 448, 512, 512),
    r(0, 0, 256, 256),
    r(256, 0, 512, 128),
    r(0, 256, 256, 512),
    r(256, 128, 512, 256),
];

static ARMOUR_14: [Rect; 10] = [
    r(384, 448, 512, 512),
    r(256, 256, 512, 384),
    r(256, 384, 512, 448),
    r(256, 448, 384, 512),
    r(0, 0, 256, 128),
    r(256, 0, 384, 128),
    r(256, 128, 512, 256),
    r(0, 128, 256, 256),
    r(0, 256, 256, 512),
    r(384, 0, 512, 128),
];

static ARMOUR_15: [Rect; 7] = [
    r(256, 256, 512, 512),
    r(0, 0, 256, 128),
    r(256, 0, 384, 128),
    r(256, 128, 512, 256),
    r(0, 128, 256, 256),
    r(0, 256, 256, 512),
    r(384, 0, 512, 128),
];

// --- Blit slot 2, the emblem, and the unused slots: DERIVED ------------------

/// The emblem: the whole of slot 2, from its dimensions.
static EMBLEM: [Rect; 1] = [r(
    0,
    0,
    slot_desc(TexBlitId::Emblem).width,
    slot_desc(TexBlitId::Emblem).height,
)];

/// Slots 3..5: one zero rect, owned by the last component.
static UNUSED_SLOT: [Rect; 1] = [r(0, 0, 0, 0)];

/// A whole-slot layout's offsets: every rect belongs to the last component.
const LAST_COMPONENT_ONLY: [u8; COMPOSITE_COMPONENTS + 1] = [0, 0, 0, 0, 0, 0, 0, 0, 1];

/// The distinct layouts. Indices 2 and 16 are the derived emblem and
/// unused-slot layouts; the others are the shipped ones, numbered as listed.
static LAYOUTS: [Layout; 17] = [
    layout([0, 1, 2, 3, 5, 6, 7, 8, 8], &SKIN_COMMON),
    layout([0, 1, 2, 4, 6, 7, 8, 9, 9], &ARMOUR_1),
    layout(LAST_COMPONENT_ONLY, &EMBLEM),
    layout([0, 0, 1, 4, 6, 7, 8, 9, 9], &ARMOUR_3),
    layout([0, 1, 2, 4, 6, 7, 8, 9, 9], &ARMOUR_4),
    layout([0, 0, 1, 4, 6, 7, 8, 9, 9], &ARMOUR_5),
    layout([0, 1, 2, 3, 4, 4, 5, 5, 5], &SKIN_PROF56),
    layout([0, 1, 2, 4, 7, 8, 9, 10, 10], &ARMOUR_7),
    layout([0, 0, 1, 3, 6, 7, 8, 9, 9], &ARMOUR_8),
    layout([0, 1, 2, 3, 5, 6, 7, 7, 7], &SKIN_PROF7),
    layout([0, 1, 2, 4, 6, 7, 9, 10, 10], &ARMOUR_10),
    layout([0, 0, 1, 3, 5, 6, 8, 9, 9], &ARMOUR_11),
    layout([0, 1, 2, 4, 5, 6, 7, 8, 8], &ARMOUR_12),
    layout([0, 0, 1, 4, 5, 6, 7, 8, 8], &ARMOUR_13),
    layout([0, 1, 1, 4, 6, 7, 9, 10, 10], &ARMOUR_14),
    layout([0, 0, 0, 1, 3, 4, 6, 7, 7], &ARMOUR_15),
    layout(LAST_COMPONENT_ONLY, &UNUSED_SLOT),
];

/// The [`LAYOUTS`] index of the emblem layout.
const EMBLEM_LAYOUT: u8 = 2;
/// The [`LAYOUTS`] index of the unused-slot layout.
const UNUSED_LAYOUT: u8 = 16;

/// Each `(profession, sex)`'s skin and armour layouts, by profession then sex.
const SKIN_ARMOUR: [[[u8; 2]; CHAR_APPEARANCE_SEXES]; CHAR_PROFESSIONS] = [
    [[0, 1], [0, 3]],
    [[0, 1], [0, 3]],
    [[0, 1], [0, 3]],
    [[0, 4], [0, 5]],
    [[0, 3], [0, 3]],
    [[6, 7], [6, 8]],
    [[6, 1], [6, 3]],
    [[9, 10], [9, 11]],
    [[0, 12], [0, 13]],
    [[0, 1], [0, 3]],
    [[0, 14], [0, 15]],
];

/// The `(offsets, rects)` index per `slot + 6·sex + 12·profession`, built from
/// [`SKIN_ARMOUR`]: slot 2 is the emblem everywhere, slots 3..5 unused.
#[allow(
    clippy::indexing_slicing,
    clippy::arithmetic_side_effects,
    reason = "a const loop over the bounded profession / sex / slot shape"
)]
static LAYOUT_INDEX: [u8; CHAR_PROFESSIONS * CHAR_APPEARANCE_SEXES * MODEL_NUM_TEX_BLITIDS] = {
    let mut out = [UNUSED_LAYOUT; CHAR_PROFESSIONS * CHAR_APPEARANCE_SEXES * MODEL_NUM_TEX_BLITIDS];
    let mut entry = 0;
    let mut p = 0;
    while p < CHAR_PROFESSIONS {
        let mut s = 0;
        while s < CHAR_APPEARANCE_SEXES {
            let [skin, armour] = SKIN_ARMOUR[p][s];
            out[entry] = skin;
            out[entry + 1] = armour;
            out[entry + 2] = EMBLEM_LAYOUT;
            entry += MODEL_NUM_TEX_BLITIDS;
            s += 1;
        }
        p += 1;
    }
    out
};

/// The rects one component occupies in one blit slot, at **full** resolution.
///
/// Returns an empty slice for a component absent from the layout — several are,
/// which is normal and not an error.
///
/// Call [`Rect::scaled`] on each rect for half resolution.
#[must_use]
pub fn blt_rects(
    profession: Profession,
    sex: Sex,
    slot: TexBlitId,
    component: Component,
) -> &'static [Rect] {
    // `slot + 6·sex + 12·profession`. Every operand is bounded by its
    // newtype, so `12 * 10 + 6 * 1 + 5 == 131` is the largest value this can
    // produce and the multiplications cannot overflow a `usize`.
    #[allow(
        clippy::arithmetic_side_effects,
        reason = "operands bounded by Profession/Sex/TexBlitId; max index is 131"
    )]
    let entry = slot.index() + (sex.index() as usize) * 6 + (profession.index() as usize) * 12;
    let Some(layout) = LAYOUT_INDEX
        .get(entry)
        .and_then(|&i| LAYOUTS.get(i as usize))
    else {
        return &[];
    };
    let c = component.index() as usize;
    // `offsets` has COMPOSITE_COMPONENTS + 1 entries and `c < COMPOSITE_COMPONENTS`,
    // so both reads are in bounds; the slice is empty when the two agree.
    let (Some(&start), Some(&end)) = (layout.offsets.get(c), layout.offsets.get(c.wrapping_add(1)))
    else {
        return &[];
    };
    layout
        .rects
        .get((start as usize)..(end as usize))
        .unwrap_or(&[])
}

/// The union of `rects`, or `None` if there are none.
///
/// This is the bounding box a working texture is built for, and the origin
/// every source rect is relative to.
#[must_use]
pub fn bounding_box(rects: &[Rect]) -> Option<Rect> {
    let mut it = rects.iter();
    let first = *it.next()?;
    Some(it.fold(first, |acc, r| Rect {
        x0: acc.x0.min(r.x0),
        y0: acc.y0.min(r.y0),
        x1: acc.x1.max(r.x1),
        y1: acc.y1.max(r.y1),
    }))
}

#[cfg(test)]
mod tests;
