//! From a character's appearance word to the `.dat` geometry file ids its
//! model is built from.
//!
//! This is the piece between the wire and the composite data file: it unpacks
//! the appearance word ([`super::appearance`]), indexes the already-parsed
//! archive record ([`super::data::CompositeData`]), and reads each selected
//! item's geometry field ([`super::CompositeItem::files`]). Nothing here is a
//! hash, a name lookup or a string — it is table indexing all the way down,
//! and every table it needs is either compiled into the client or in `.dat`
//! file id 13290.
//!
//! # A character is many files, not one
//!
//! ```text
//! appearance u32 ──► (race, sex, profession, face, hair)      [appearance]
//!                          │
//!    skeleton   type (ctorFlags & 1) + 1 ─┐
//!    base body  types 3, 4, 5, 6 ─────────┤──► id_list(type, race, prof)[0]
//!                                         │        └─ campaign fallback
//!    face       type 11 (sex 0) / 10 ─────┤──► id_list(type, SPLIT race, prof)
//!    hair       type 13 (sex 0) / 12 ─────┘        [split index % count]
//!                                         │        └─ [style] does the split
//!    worn items ── composite ids from the summary ──┐
//!                                                   ▼
//!                                  item(id) -> 12 words
//!                                                   ▼
//!                          geometry file id = word 1 (sex 0) / word 6 (sex 1)
//!                                                   ▼
//!                    a base part whose component slot is claimed by a worn
//!                    item is DROPPED — see the next section
//! ```
//!
//! **Face and hair are the two parts chosen by an *index into* a list rather
//! than by `[0]`**; the index needs the client's four option-count tables.
//! See [`super::style`], and "What this resolver does not do" below for what
//! is open.
//!
//! The skeleton's id is the one the client passes to
//! the composite player-model create — the model itself. Every other id
//! goes into the array the composite geometry set takes. The overlay bit never
//! reaches that call (see [`ITEM_FLAG_OVERLAY`]). [`ResolvedModel`] is shaped
//! the way it is on purpose: it is where the pregame path stops and where model
//! assembly starts.
//!
//! # A worn item replaces the base part's GEOMETRY — and not its texture
//!
//! A character is **not** the base body *plus* its armour. For the ordinary
//! armour piece the base part underneath **contributes no geometry**, and
//! the client decides that per **component slot** — the
//! body region a part occupies ([`ModelPart::component`]). The deciding bit is
//! [`ITEM_FLAG_OVERLAY`] on the **worn** item, and its polarity is the
//! opposite of what its name suggests:
//!
//! | the worn item's bit 14 | geometry drawn in that slot | texture blitted |
//! |---|---|---|
//! | **clear** | the worn item **only** — the base part is dropped | **both, always** |
//! | set | both: the worn item *and* the base part under it | both |
//!
//! A suppressed base component still runs its **texture blit**, and that blit
//! is where the character's skin comes from. See [`ResolvedModel::blit_only`].
//!
//! The composite player's update submits a base component's geometry only when
//! `!itemLive || itemGeom == 0 || overlay != 0`, and only the **item**
//! component's bit is consulted. A live base component's texture blit runs
//! whatever that condition says.
//!
//! Components 1 and 7 have no base part beneath them.
//!
//! The rule applies in all eight slots: a head item of type 17 (component 2)
//! replaces the hair part and a face item (component 0) replaces the face.
//!
//! # Face and hair
//!
//! Their composite types are 11/10 and 13/12, by sex. Choosing an index
//! *within* a list needs two compiled-in tables; [`super::style`] holds them
//! and the two splits, and [`resolve`] indexes the split race's id list with
//! `index % count`, which is the client's own out-of-range behaviour rather
//! than a bound of Eden's.
//!
//! The two *colour* remaps (hair and skin colour) are not known, so a
//! character's skin and hair *tint* is unavailable even though the option-count
//! tables that bound them are in [`super::style`]. That is a separate path (the
//! skin-colour set / the hair-colour set, not a file id) and it does not reach
//! [`ResolvedModel`].
//!
//! # What this resolver does not do, and why
//!
//! **The substitution search is not implemented.** The client's constructor
//! wraps an asset-completeness check in a triple-nested search over
//! `(race, sex, profession)` and silently renders a *neighbouring* triple when
//! a character's own has no complete asset set (the composite player
//! constructor). Reproducing it needs that
//! completeness check, whose skin-colour and hair-colour option counts are
//! [`super::style::SKIN_COLOUR_OPTION_COUNT`] and
//! [`super::style::HAIR_COLOUR_OPTION_COUNT`]. A *partial* completeness check
//! would substitute differently from the client, which is worse than not
//! substituting: it would be wrong quietly. So [`resolve`] fails with
//! [`ResolveError::NoIds`] where the client would substitute, and says so.
//!
//! # What this resolver rejects
//!
//! The appearance word's three bounded fields ([`super::appearance`]), a
//! composite item id with no record (id `0` included, as in the client), an id
//! list that is empty even after the campaign fallback, and a base-body item whose
//! record has no geometry for the character's sex. A **worn** item with no geometry
//! for that sex is *not* rejected: the component's set stores the field unchecked,
//! so the resolver carries the record's `0` through, which [`super::ItemFiles`]
//! already documents as "absent".
//!
//! **Face and hair are rejected by neither rule, and that is the client's
//! asymmetry rather than a leniency.** The completeness check
//! tests the *base body* for both a non-empty list and
//! a non-zero geometry field, and tests face and hair for a **non-empty list
//! only** — no item lookup and no geometry read. So a face record with no
//! geometry for this sex is carried through as `0`, exactly like a worn item,
//! and an empty face or hair list is reported through
//! [`ResolvedModel::unresolved`] rather than failing the whole model. The
//! reason to differ from the base body here is the consequence: with no torso
//! there is nothing to draw, while with no face there is still a character,
//! and the client's own answer to both is the substitution search this module
//! does not run.
//!
//! # The sex/resolution selector
//!
//! This module follows the client's selector.

use super::appearance::{Appearance, AppearanceError};
use super::data::CompositeData;
use super::dye::PieceDye;
use super::item::CompositeItem;
use super::layout::{Component, Sex, component_for_type};
use super::style;

/// The four composite types that make up the base body, in the order the
/// client's completeness check walks them.
pub const BASE_COMPOSITE_TYPES: [u32; 4] = [3, 4, 5, 6];

/// Item flags bit 14, the client's own `overlay` bit — and it is a
/// **suppression** flag: when it is **clear**, the base-body part in this
/// item's component slot is *not drawn*.
///
/// [`ModelPart::keeps_base_part`] is where the bit lands, and this module's
/// docs carry the rule it decides. The composite player's update consumes it,
/// one value per component; it never reaches the composite geometry set.
pub const ITEM_FLAG_OVERLAY: u32 = 0x4000;

/// The skeleton's composite type: `(ctorFlags & 1) + 1`.
///
/// The meaning of bit 0 of the constructor's flags word is unknown. The same
/// word also decides whether the player model create allocates the skin atlas
/// and the guild-emblem texture (`(flags & 1) == 0` allocates both), so,
/// assumed, the two skeleton types are a full and a reduced character; this
/// returns a number.
#[must_use]
pub const fn skeleton_type(ctor_flags: u32) -> u32 {
    (ctor_flags & 1).wrapping_add(1)
}

/// The face composite type for a sex: 11 for sex 0, 10 for sex 1.
#[must_use]
pub const fn face_type(sex: Sex) -> u32 {
    if sex.index() == 0 { 11 } else { 10 }
}

/// The hair composite type for a sex: 13 for sex 0, 12 for sex 1.
#[must_use]
pub const fn hair_type(sex: Sex) -> u32 {
    if sex.index() == 0 { 13 } else { 12 }
}

/// One geometry file the character's model is built from.
#[derive(Clone, Copy, PartialEq, Eq, Hash, Debug)]
pub struct ModelPart {
    /// The composite type this part was selected by, or `None` for a worn
    /// item: a base part is chosen *by* type, a worn item arrives *by* id.
    ///
    /// The slot a worn item fills is in the item record's own flags word
    /// ([`CompositeItem::composite_type`]) — and [`ModelPart::component`] is
    /// it. This field stays `None` for a worn item because it records *how
    /// this part was chosen*, which is the thing a caller cannot reconstruct.
    pub composite_type: Option<u32>,
    /// The composite component — the body region — this part occupies, or
    /// `None` for a part that is composited into none of them (the skeleton:
    /// its types `1` and `2` map to the component table's "not composited" `8`).
    ///
    /// This is what makes the replacement rule in this module's docs
    /// decidable: a worn item and the base part it replaces are exactly the
    /// two parts that share a component.
    ///
    /// **The two kinds of part reach it by different routes, and the split is
    /// the client's rather than a convenience.**
    /// * A **base** part: `component_for_type(composite_type)`, the type it was
    ///   looked up by. The composite player's base-component set never reads
    ///   the record's own type field.
    /// * A **worn** item: `component_for_type(flags >> 22)`, the record's own
    ///   declared type, because a summary piece is an id with no type attached.
    ///   The composite player's item set takes the component of `item[0] >>
    ///   0x16`.
    ///
    /// The second route is **not** used for both kinds: the two agree only
    /// where a base record's declared type matches the list it was found in,
    /// and the client never depends on that.
    pub component: Option<Component>,
    /// The composite item id: an index into the item table, **not** a `.dat`
    /// file id. This is the id space the id lookup returns and the one the
    /// character summary's pieces carry.
    pub item_id: u16,
    /// The `.dat` geometry file id — word 1 or word 6 of the item record,
    /// selected by sex.
    ///
    /// `0` means the record names no geometry for this sex, which
    /// [`super::ItemFiles`] documents as "absent". Only a worn item can carry
    /// a `0` here: a base-body or skeleton part with no geometry is
    /// [`ResolveError::NoGeometry`], as in the client.
    pub geometry: u32,
    /// Whether the base part in this part's [`component`] slot **survives**
    /// this one: item flags bit [`ITEM_FLAG_OVERLAY`], carried with the bit's
    /// own polarity, so `true` is the bit *set*.
    ///
    /// It never reaches the composite geometry set — see
    /// [`ITEM_FLAG_OVERLAY`].
    ///
    /// **Named for the consequence rather than for the client's spelling.**
    /// The flag is [`ITEM_FLAG_OVERLAY`]; the *field* is not named for it,
    /// because "overlay" answers *"is this part drawn on top?"*: true, and not
    /// the half that decides anything. The branch in the composite player's
    /// update is about whether something **else** is dropped, and a reader who
    /// skims `overlay: false` on a chest piece concludes "not an overlay,
    /// nothing special" when the truth is that the naked torso is gone. Eden
    /// also already spells a different thing `overlay` (`eden-client`'s texture
    /// detail overlay) and the two referents differ sharply in how much a
    /// misread costs.
    ///
    /// Only a **worn** item's value is ever consulted. A base part carries its
    /// record's bit because the record has one; the composite player's update
    /// never reads the base component's bit.

    ///
    /// [`component`]: ModelPart::component
    pub keeps_base_part: bool,
    /// The piece's dye, when the caller supplied one.
    ///
    /// `None` on every part [`resolve`] produces, and on the base body and
    /// skeleton even under [`resolve_dyed`]: the character summary carries a
    /// `(color, material)` pair **only** for its worn pieces, and the base
    /// body's colours come from the skin-colour set / the hair-colour set, which are a
    /// different path this resolver does not touch.
    ///
    /// Raw rather than decoded, so [`ModelPart`] keeps its `Eq` and `Hash`.
    /// [`PieceDye::shift`] is the decode, and
    /// [`super::plan::plan_item`] is what to hand it to.
    pub dye: Option<PieceDye>,
}

/// A component of the character's model that this resolver cannot supply.
///
/// Face and hair normally resolve ([`super::style`]). Two narrow cases remain
/// where a *correct* implementation has nothing to return, and returning a
/// neighbouring index for either would be a wrong character that looks like a
/// right one:
///
/// | case | what it means |
/// |---|---|
/// | the split race's id list is empty even after the campaign fallback | the client would run its substitution search, which this module does not |
/// | Warrior at sex 0 with a hair style of `26..=31` | the client has no defined answer — see [`super::style::split_hair_style`] |
///
/// [`ResolvedModel::unresolved`] is empty for every character that resolves
/// fully, which is now the ordinary case.
#[derive(Clone, Copy, PartialEq, Eq, Hash, Debug)]
pub struct UnresolvedComponent {
    /// The composite type whose id list would be indexed. Pass it to
    /// [`CompositeData::ids_with_fallback`] to see the candidates.
    pub composite_type: u32,
    /// Why *this* character's component could not be supplied, naming the
    /// client behaviour Eden is declining to invent.
    pub reason: &'static str,
}

/// [`UnresolvedComponent::reason`] for a face or hair id list that is empty
/// even after the campaign fallback.
const REASON_NO_IDS: &str = "no composite item ids at the split race even after the campaign \
                             fallback; the client would run its substitution search and this \
                             resolver does not";

/// [`UnresolvedComponent::reason`] for the one hair split that has no defined
/// answer.
const REASON_HAIR_OUT_OF_DOMAIN: &str = "Warrior at sex 0 with a hair style of 26..=31: the client's race-2 arm \
     indexes an eight-entry remap by the raw style with no upper bound \
     and reads past its end, which has no defined answer and Eden will not guess";

/// Everything the appearance word and the worn-item list resolve to.
///
/// The split between [`ResolvedModel::skeleton`] and
/// [`ResolvedModel::parts`] is the client's: the skeleton's file id is the
/// argument to the composite player-model create, and the parts are the
/// array the composite geometry set receives afterwards.

#[derive(Clone, PartialEq, Eq, Debug)]
pub struct ResolvedModel {
    /// The unpacked appearance word, carried so a caller need not unpack it
    /// twice.
    pub appearance: Appearance,
    /// The skeleton — the model the parts are pushed into.
    pub skeleton: ModelPart,
    /// The **surviving** base body (composite type 3, 4, 5, 6, in that
    /// order), then the face and the hair, then the worn items in the order
    /// they were given.
    ///
    /// *Surviving*, because a base part whose component slot is claimed by a
    /// worn item with geometry and a clear [`ITEM_FLAG_OVERLAY`] is not here
    /// at all — see this module's "A worn item replaces the base part
    /// underneath it". So `parts.len()` is **not**
    /// `BASE_COMPOSITE_TYPES.len() + worn.len()`, and a caller that assumes it
    /// is will index the wrong part. **Face and hair are subject to that same
    /// rule** — they occupy components 0 and 2 — so a head item can remove the
    /// hair part exactly as a chest piece removes the naked torso.
    ///
    /// The order is Eden's, not the client's, and deliberately so: the client
    /// walks `for c in 0..8 { base(c); item(c) }` and there is no per-part
    /// draw order to get wrong, because ordering after the model combine is
    /// per-submodel and comes from the material's draw sort order.
    pub parts: Vec<ModelPart>,
    /// The base components whose **geometry** a worn item replaced, and whose
    /// **texture still composites**. Empty for a character wearing nothing
    /// that replaces a base part.
    ///
    /// **Geometry and texture are two independent outputs of one component,
    /// and the overlay bit reaches only the first.** The composite player's update skips a
    /// replaced base component's geometry and still blits it. Without that blit the skin
    /// atlas is left partly unwritten, and an unwritten atlas texel draws **opaque black**.
    ///
    /// **The two consumers want different answers and that is the whole
    /// reason this is a second vector rather than a flag on [`ModelPart`].**
    /// A geometry loop wants [`parts`] — the surviving parts, and nothing
    /// else, or the naked body draws through the armour again. A blit loop
    /// wants `parts` **and** this. A `bool` on `ModelPart` would have made
    /// `parts` mean "every live component" again and quietly required all five
    /// geometry loops in the workspace to learn it, with nothing in the
    /// compiler to catch one that did not. A new field cannot be forgotten
    /// into a wrong picture; it can only be forgotten into the old one.
    ///
    /// [`parts`]: ResolvedModel::parts
    pub blit_only: Vec<ModelPart>,
    /// The components this resolver could not supply — **empty for a
    /// character that resolves fully, the ordinary case.** A `Vec` because
    /// the two remaining cases ([`UnresolvedComponent`]) are conditional.
    pub unresolved: Vec<UnresolvedComponent>,
}

/// Ways a character's model can fail to resolve.
#[derive(Debug, thiserror::Error, PartialEq, Eq, Clone, Copy)]
#[non_exhaustive]
pub enum ResolveError {
    /// The appearance word holds a race or profession the client refuses.
    #[error("appearance: {0}")]
    Appearance(#[from] AppearanceError),

    /// No item ids for this `(race, profession, composite type)`, even after
    /// the campaign fallback.
    ///
    /// The client does not fail here — it walks its substitution search to a
    /// neighbouring `(race, sex, profession)` and renders that instead. This
    /// module does not reproduce that search, for the reason its docs give,
    /// so it reports the condition rather than inventing a substitute.
    #[error(
        "no composite item ids for type {composite_type} at race {race}, profession {profession}"
    )]
    NoIds {
        /// The composite type whose list was empty.
        composite_type: u32,
        /// The race the lookup started at.
        race: u8,
        /// The profession the lookup used.
        profession: u8,
    },

    /// A composite item id with no record in the item table. Id `0` is
    /// included: the client refuses id 0 in both the item data lookup
    /// and the component's set.
    #[error("composite item id {item_id} has no record")]
    UnknownItem {
        /// The id that had no record.
        item_id: u16,
    },

    /// A base-body or skeleton item whose record names no geometry file for
    /// this sex.
    #[error("composite item {item_id} (type {composite_type}) has no geometry for sex {sex}")]
    NoGeometry {
        /// The composite type the item was selected for.
        composite_type: u32,
        /// The item whose record was empty.
        item_id: u16,
        /// The sex whose five-word field set was read.
        sex: u8,
    },
}

/// Resolves a character's model to `.dat` geometry file ids.
///
/// `appearance_word` is the character summary's `u32`, passed as a plain value:
/// this crate parses assets and does not know what a character summary is.
/// `worn` is that summary's piece list — **composite item ids**, not file ids.
/// `ctor_flags` is the constructor's flags word; only bit 0 is read here, and
/// it selects the skeleton ([`skeleton_type`]).
///
/// A worn item can **remove** a base part from [`ResolvedModel::parts`]: see
/// this module's "A worn item replaces the base part underneath it".
///
/// # Errors
///
/// [`ResolveError::Appearance`] for an out-of-range race or profession;
/// [`ResolveError::NoIds`], [`ResolveError::UnknownItem`] and
/// [`ResolveError::NoGeometry`] for the skeleton or any base-body part;
/// [`ResolveError::UnknownItem`] for a worn item id with no record. A worn
/// item that has a record always resolves, even to geometry `0`.
pub fn resolve(
    data: &CompositeData,
    appearance_word: u32,
    worn: &[u16],
    ctor_flags: u32,
) -> Result<ResolvedModel, ResolveError> {
    resolve_pieces(
        data,
        appearance_word,
        worn.iter().map(|&item_id| WornPiece { item_id, dye: None }),
        worn.len(),
        ctor_flags,
    )
}

/// One worn piece as the character summary carries it: which item, and what
/// colour it was dyed.
///
/// A summary piece is a `u16` item id, a `u16` color and a `u8` material, and
/// these are those three fields with the first named for what it indexes. The
/// two cosmetic ones travel together in a [`PieceDye`] because neither means
/// anything alone.
#[derive(Clone, Copy, PartialEq, Eq, Hash, Debug)]
pub struct WornPiece {
    /// The composite item id — the same id space [`resolve`]'s `worn` takes.
    pub item_id: u16,
    /// The piece's dye, or `None` for a piece whose colour is unknown or
    /// deliberately not applied.
    pub dye: Option<PieceDye>,
}

/// [`resolve`], plus each worn piece's dye carried onto its [`ModelPart`].
///
/// The client reaches the same place by a longer road: each of these pieces
/// is one character-model item add `(compositeId, color, material)`,
/// and it is
/// the composite player's item set that decides the
/// component and applies the colour to it. Eden splits that in two, because
/// the geometry half is offline-reachable and the colour half is a pure
/// function — see [`super::dye`].
///
/// **The dye does not affect which files resolve.** Geometry and source
/// images are chosen by item and sex alone; dye enters at
/// [`super::plan::plan_item`], one step later. So this function and
/// [`resolve`] return the same [`ModelPart::geometry`] for the same ids, and
/// a test asserts it.
///
/// # Errors
///
/// Exactly [`resolve`]'s.
pub fn resolve_dyed(
    data: &CompositeData,
    appearance_word: u32,
    worn: &[WornPiece],
    ctor_flags: u32,
) -> Result<ResolvedModel, ResolveError> {
    resolve_pieces(
        data,
        appearance_word,
        worn.iter().copied(),
        worn.len(),
        ctor_flags,
    )
}

fn resolve_pieces(
    data: &CompositeData,
    appearance_word: u32,
    worn: impl Iterator<Item = WornPiece>,
    worn_hint: usize,
    ctor_flags: u32,
) -> Result<ResolvedModel, ResolveError> {
    let appearance = Appearance::from_word(appearance_word)?;

    let skeleton = resolve_selected(data, &appearance, skeleton_type(ctor_flags))?;

    let mut parts = Vec::with_capacity(
        BASE_COMPOSITE_TYPES
            .len()
            .saturating_add(STYLE_PARTS)
            .saturating_add(worn_hint),
    );
    for composite_type in BASE_COMPOSITE_TYPES {
        parts.push(resolve_selected(data, &appearance, composite_type)?);
    }

    // Face and hair, the two parts chosen by an index into a list rather than
    // by its first entry. They go in with the base body because they are base
    // components — the base-component set fills them too — so a worn head item
    // can replace them under the same rule that lets a chest piece replace the
    // naked torso.
    let mut unresolved = Vec::new();
    let face = style::split_face_style(&appearance);
    push_style_part(
        data,
        &appearance,
        face_type(appearance.sex),
        Some(face),
        &mut parts,
        &mut unresolved,
    )?;
    let hair = style::split_hair_style(&appearance);
    push_style_part(
        data,
        &appearance,
        hair_type(appearance.sex),
        hair,
        &mut parts,
        &mut unresolved,
    )?;

    // The worn items are resolved into their own vector first because each of
    // them decides whether the base part in its slot is emitted at all — see
    // this module's "A worn item replaces the base part underneath it". The two
    // are then concatenated base body first, then worn in summary order. That
    // is *not* the client's `for c in 0..8 { base(c); item(c) }`, and it does
    // not need to be, because there is no per-part draw order to get wrong —
    // ordering after the model combine is per-submodel and comes from the
    // material's draw sort order.
    let mut worn_parts = Vec::with_capacity(worn_hint);
    for piece in worn {
        worn_parts.push(resolve_worn(data, appearance.sex, piece)?);
    }
    let replaced = replaced_components(&worn_parts);
    // **Partition, not retain.** A replaced base part loses its geometry and
    // keeps its texture blit — see [`ResolvedModel::blit_only`]. A part with no
    // component (the skeleton) stays in `parts`.
    let (blit_only, kept): (Vec<_>, Vec<_>) = parts.into_iter().partition(|part| {
        part.component
            .is_some_and(|component| replaced & component_bit(component) != 0)
    });
    let mut parts = kept;
    parts.extend(worn_parts);

    Ok(ResolvedModel {
        appearance,
        skeleton,
        parts,
        blit_only,
        unresolved,
    })
}

/// How many parts the style splits contribute: the face and the hair.
const STYLE_PARTS: usize = 2;

/// Resolves one style-selected part into `parts`, or records why it could not
/// be into `unresolved`. Never does both and never does neither.
fn push_style_part(
    data: &CompositeData,
    appearance: &Appearance,
    composite_type: u32,
    split: Option<style::StyleSplit>,
    parts: &mut Vec<ModelPart>,
    unresolved: &mut Vec<UnresolvedComponent>,
) -> Result<(), ResolveError> {
    let Some(split) = split else {
        unresolved.push(UnresolvedComponent {
            composite_type,
            reason: REASON_HAIR_OUT_OF_DOMAIN,
        });
        return Ok(());
    };
    match resolve_style(data, appearance, composite_type, split)? {
        Some(part) => parts.push(part),
        None => unresolved.push(UnresolvedComponent {
            composite_type,
            reason: REASON_NO_IDS,
        }),
    }
    Ok(())
}

/// One component's bit in the mask [`replaced_components`] builds.
fn component_bit(component: Component) -> u8 {
    // `Component::new` bounds the index at `COMPOSITE_COMPONENTS`, which is 8,
    // so the shift is always in range and the wrapping form never wraps.
    1_u8.wrapping_shl(u32::from(component.index()))
}

/// The component slots the worn items take over entirely — the mask of
/// components whose base part must not be emitted.
///
/// This is the client's condition with its sense flipped from *keep the base*
/// to *drop it*. The client emits a base component's geometry when
/// `!itemLive || itemGeom == 0 || overlay != 0`, so the base is dropped
/// exactly where a live item in that slot has geometry **and** a clear overlay
/// bit. Eden's `itemLive` is "a worn piece resolved into this slot at all",
/// and the `itemGeom == 0` arm is why a worn item with no geometry for this
/// sex ([`ModelPart::geometry`]) replaces nothing rather than erasing the body
/// underneath it.
fn replaced_components(worn: &[ModelPart]) -> u8 {
    let mut mask = 0_u8;
    for part in worn {
        if let Some(component) = part.component
            && part.geometry != 0
            && !part.keeps_base_part
        {
            mask |= component_bit(component);
        }
    }
    mask
}

/// One part the appearance selects: the id lookup `(type, race, prof)[0]`, then
/// the item record's geometry for this sex.
///
/// The `[0]` is the client's: both the constructor and the completeness check
/// take the first id of the list and never look further. That the lists are
/// longer than one is what the face and hair selectors are for.
fn resolve_selected(
    data: &CompositeData,
    appearance: &Appearance,
    composite_type: u32,
) -> Result<ModelPart, ResolveError> {
    let race = usize::from(appearance.race.index());
    let profession = usize::from(appearance.profession.index());
    let type_index = usize::try_from(composite_type).unwrap_or(usize::MAX);

    let ids = data.ids_with_fallback(race, profession, type_index);
    let Some(&item_id) = ids.first() else {
        return Err(ResolveError::NoIds {
            composite_type,
            race: appearance.race.index(),
            profession: appearance.profession.index(),
        });
    };

    let item = lookup(data, item_id)?;
    let geometry = item.files(appearance.sex).geometry;
    if geometry == 0 {
        return Err(ResolveError::NoGeometry {
            composite_type,
            item_id,
            sex: appearance.sex.index(),
        });
    }

    Ok(ModelPart {
        composite_type: Some(composite_type),
        // The type this part was looked up by, not the type its record
        // declares — the base-component set does the same. See
        // `ModelPart::component`.
        component: component_for_type(composite_type),
        item_id,
        geometry,
        keeps_base_part: item.flags & ITEM_FLAG_OVERLAY != 0,
        // The base body's colours are the skin-colour set / the hair-colour set, not a
        // summary dye. See `ModelPart::dye`.
        dye: None,
    })
}

/// One style-selected part — the face or the hair —
/// the id lookup `(type, SPLIT race, prof)[index % count]`.
///
/// The face and the hair differ only in where the split comes from: unpack the
/// style, split it, then index the split race's list.
///
/// **Three things this gets right that are easy to get wrong**, each of which
/// produces a plausible character rather than a visible failure:
///
/// * **The list is read at the SPLIT race**, not the character's. Reading it
///   at the character's race draws a Prophecies face on a Factions character
///   and nothing about the result looks broken.
/// * **`% count` is the client's own out-of-range behaviour**, not a bound
///   Eden added. It is what makes [`style::split_face_style`]'s uncovered
///   branch — where the index stays raw — terminate at all.
/// * **The campaign fallback still applies on top of the split.** An empty
///   list at the split race redirects through the profession-chapter table exactly as it
///   does for the base body, because the id lookup is the same function.
///
/// `Ok(None)` is an empty list even after that fallback: the client would
/// substitute a whole neighbouring `(race, sex, profession)` there, and the
/// caller records the condition rather than inventing a face. A geometry of
/// `0` is *not* that case — it is carried through, because the client's
/// completeness check reads no geometry field for face or hair and
/// The component's set stores it unchecked.
fn resolve_style(
    data: &CompositeData,
    appearance: &Appearance,
    composite_type: u32,
    split: style::StyleSplit,
) -> Result<Option<ModelPart>, ResolveError> {
    let profession = usize::from(appearance.profession.index());
    let type_index = usize::try_from(composite_type).unwrap_or(usize::MAX);

    let ids = data.ids_with_fallback(usize::from(split.race), profession, type_index);
    let Some(slot) = usize::try_from(split.index)
        .ok()
        .and_then(|index| index.checked_rem(ids.len()))
    else {
        // `checked_rem` is `None` exactly on an empty list, which is the one
        // condition this reports.
        return Ok(None);
    };
    let Some(&item_id) = ids.get(slot) else {
        return Ok(None);
    };

    let item = lookup(data, item_id)?;
    Ok(Some(ModelPart {
        composite_type: Some(composite_type),
        component: component_for_type(composite_type),
        item_id,
        geometry: item.files(appearance.sex).geometry,
        keeps_base_part: item.flags & ITEM_FLAG_OVERLAY != 0,
        // Face and hair take their colour from the hair-colour set / the skin-colour set,
        // not from a summary dye. See `ModelPart::dye`.
        dye: None,
    }))
}

/// One worn item: the summary already named the composite id, so there is no
/// list to index. The component's set stores the geometry field unchecked, so
/// a `0` is carried through rather than refused.
fn resolve_worn(
    data: &CompositeData,
    sex: Sex,
    piece: WornPiece,
) -> Result<ModelPart, ResolveError> {
    let item = lookup(data, piece.item_id)?;
    Ok(ModelPart {
        composite_type: None,
        // The slot an item takes when set: the record's declared type, since
        // the summary supplied none. See `ModelPart::component`.
        component: component_for_type(item.composite_type()),
        item_id: piece.item_id,
        geometry: item.files(sex).geometry,
        keeps_base_part: item.flags & ITEM_FLAG_OVERLAY != 0,
        dye: piece.dye,
    })
}

/// The item lookup, failing with one error.
fn lookup(data: &CompositeData, item_id: u16) -> Result<&CompositeItem, ResolveError> {
    data.item(u32::from(item_id))
        .ok_or(ResolveError::UnknownItem { item_id })
}

#[cfg(test)]
mod tests;
