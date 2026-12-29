//! The agent composite pipeline: how a character's texture is assembled from
//! parts rather than loaded finished.
//!
//! A game player character has no skin file. Its three appearance
//! textures — a body/skin atlas, an armour atlas and a guild-tabard slot — are
//! **built at runtime on the CPU** by blitting small per-item images into
//! fixed rectangles of each atlas, recolouring each piece through a five-float
//! `ColorShift` as it goes. There is no render target, no draw call, and no
//! shader anywhere in the path, and nothing about armour dye reaches the draw
//! call: it is already in the pixels.
//!
//! This module is the renderer-neutral half of that: the **layout tables**
//! (which rectangle of which atlas each body region occupies, per profession
//! and sex), the **colour transform** (exact, including its fixed-point
//! arithmetic), the **item record** that names each piece's source images, and
//! a **plan** — the ordered list of blits the client would perform — that
//! [`exec`] runs.
//!
//! # What comes from where — three categories, not two
//!
//! **In the archive** (Eden parses it):
//!
//! | Input | Where |
//! |---|---|
//! | The composite **item table** and the per-(race, profession, type) id lists | `.dat` file id **13290**, the composite data load (`0x33EA`) — [`data`] |
//! | The per-piece **source images** | `.dat` records named by an item record; each a pair, `N` full / `N+1` half |
//!
//! **Constructed at load time** (Eden must reproduce the construction — see
//! [`data`] for the full table, since this delta *is* the work):
//!
//! * the flat id pool, concatenated from 880 count-prefixed lists;
//! * the per-race index, which has **no on-disk counterpart at all**;
//! * each item record, scattered from a **variable-length** on-disk record by
//!   an 11-bit presence mask.
//!
//! **Only ever in live memory** — Eden cannot obtain these offline, and says
//! so rather than designing around them:
//!
//! * which items a given agent wears, and their dye ids (server-supplied);
//! * the guild tabard descriptor (server-supplied);
//! * the finished composite's pixels (built at runtime, never a file);
//! * the agent's geometry — combined at runtime by the model combine, frequently
//!   with no `.dat` file id at all.
//!
//! The atlas layout tables and the colour transform sit outside all three:
//! they are **constants compiled into the client**, baked
//! into [`layout`] and [`color`].
//!
//! So the compositor's rules and inputs are offline-reachable and only the
//! per-character *selection* is not. That is the opposite of the geometry
//! situation, and it is why this module is data-plus-algorithm rather than a
//! memory reader.
//!
//! # Which sub-model samples which atlas is NOT in the plan, and will not be
//!
//! **Do not add a field to [`plan::plan_component`] for it.** The mapping is
//! authored **per material layer, in the model file**: `mtl[0][layer] & 0x1F`
//! names one of the model's six blit-texture slots, and that array is what
//! Eden already parses as [`CombineOp`](crate::material::types::CombineOp).
//! The
//! plan's job is *"which rects of which slot get which pixels"*; the model's
//! is *"which layer samples which slot"*. They meet at the slot id and both
//! sides already have it — [`layout::blit_slot_for`] is the whole of the join.
//!
//! There are two
//! wrong versions of it that produce a picture in which every part still
//! draws, still shaded and still correctly placed, with the **wrong texels on
//! it**.
//!
//! # Two domains
//!
//! The client blits DXT to DXT; [`blt`] reproduces those block-domain
//! blitters, whose output is what a texture pack hashes. [`exec`] runs the
//! same plan on **straight `R8G8B8A8`**, where the whole of an op is its
//! three documented flag bits — and the result is checked against [`plan`]'s
//! independently derived net effect for the dyed pair.
//!
//! Also not here: NPCs. An ordinary monster does **not** rect-composite. It
//! uses its model's authored textures with an optional per-monster-class hue
//! shift baked in place by the same the texture colour adjust — i.e. the same
//! [`color`] transform, no [`layout`] involvement at all.
//!
//! # Two easy misreadings
//!
//! This module follows the client. Two readings are load-bearing here:
//!
//! 1. The colour matrix multiplies **`(blue, green, red)`**, not `(r, g, b)`
//!    — see [`color`]. Reading it the other way mirrors every hue rotation.
//! 2. Blit slot 0's rect layout is **not** identical across all 11
//!    professions; three professions have their own — see [`layout`].

pub mod appearance;
pub mod blt;
pub mod body_colour;
pub mod body_colour_tables;
pub mod color;
pub mod data;
pub mod dye;
pub mod emblem;
pub mod exec;
pub mod exec_blocks;
pub mod item;
pub mod layout;
pub mod model_plan;
pub mod plan;
pub mod resolver;
pub mod style;

pub use appearance::{
    Appearance, AppearanceError, AppearanceSlot, AppearanceSlotDesc, CHAR_APPEARANCE_RACES, Race,
    S_APPEARANCE_SLOT, unpack,
};
pub use body_colour::{BodyColourError, BodyColourTables, ColourTableBytes};
pub use color::{ColorMatrix, ColorShift, FixedColorMatrix, GREY_BASIS, GREY_BASIS_TRANSPOSE};
pub use data::{
    COMPOSITE_DATA_FILE_ID, CompositeData, DataError, PRESENCE_MASK, profession_chapter,
    use_test_profession_chapters,
};
pub use dye::{
    ITEM_COLOR_IDENTITY, ITEM_COLOURS, ItemColourTable, MAX_BLENDED_DYES, PALETTE_COLOURS,
    PALETTE_MATERIALS, PieceDye, dye_color_shift, dye_indices, is_identity, item_color_shift,
    unpack_shift, use_test_item_colours,
};
pub use exec::{Atlas, Coverage, ExecError, Image, apply, execute};
pub use item::{CompositeItem, ITEM_WORDS, ItemFiles, Quality};
pub use layout::{
    CHAR_APPEARANCE_SEXES, CHAR_PROFESSIONS, COMPOSITE_COMPONENTS, COMPOSITE_TYPES, Component,
    CompositeRes, MODEL_NUM_TEX_BLITIDS, Profession, Rect, Sex, SlotDesc, SlotFormat, TexBlitId,
    blit_slot_for, blt_rects, bounding_box, component_for_type, is_composited, slot_desc,
    use_test_components,
};
pub use model_plan::{BodyColours, OrderedPart, base_colours, blit_order, plan_model};
pub use plan::{
    BlitOp, BlitSource, BlitStep, PlacedRect, TextureBlit, WorkTexture, plan_component, plan_item,
};
pub use resolver::{
    BASE_COMPOSITE_TYPES, ITEM_FLAG_OVERLAY, ModelPart, ResolveError, ResolvedModel,
    UnresolvedComponent, WornPiece, face_type, hair_type, resolve, resolve_dyed, skeleton_type,
};
pub use style::{
    COLOUR_CLAMP, FACE_STYLE_OPTION_COUNT, HAIR_COLOUR_OPTION_COUNT, HAIR_STYLE_CLAMP,
    HAIR_STYLE_OPTION_COUNT, SKIN_COLOUR_OPTION_COUNT, StyleSplit, option_count, split_face_style,
    split_hair_colour, split_hair_style, split_skin_colour,
};
