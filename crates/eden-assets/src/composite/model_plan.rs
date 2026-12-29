//! The blits a whole resolved character contributes, in the client's order and
//! with the client's colours.
//!
//! [`super::plan`] answers for one component of one item. A character is
//! several of those, and two things are decided at the character level that
//! no single plan can see:
//!
//! **Order.** The composite player's update walks the eight components and,
//! inside each, blits the
//! **base** component **before** the **item** component. A base part a worn
//! item replaced still blits ([`ResolvedModel::blit_only`]), and it blits
//! *under* that item: the item's pixels are the ones left in the shared rects.
//! Walking `parts` then `blit_only` would put every replaced base part *last*,
//! overwriting the worn piece's dyed armour-atlas rect with the naked body's
//! undyed one.
//!
//! **Colour.** A worn piece's colour is its summary dye, on both pairs
//! ([`super::plan::plan_item`]). A base part's colour is the character's own
//! skin and hair, assigned per component by the base-component set
//! ([`base_colours`]). The two colours come from the caller
//! ([`BodyColours`]): their tables are client const data that must come
//! through `eden-exedata`; without them the base body composites uncoloured.

use super::color::ColorShift;
use super::data::CompositeData;
use super::item::CompositeItem;
use super::layout::{Component, CompositeRes, component_for_type};
use super::plan::{TextureBlit, plan_component, plan_item};
use super::resolver::{ModelPart, ResolvedModel};

/// One part in blit order: which component it fills and whether it is the
/// base or the worn item there.
#[derive(Clone, Copy, Debug)]
pub struct OrderedPart<'a> {
    /// The body region, `component_for_type` of the part's type.
    pub component: Component,
    /// `true` for a worn item, `false` for a base part (body, face, hair).
    pub worn: bool,
    /// The part as the resolver produced it.
    pub part: &'a ModelPart,
    /// Its item record.
    pub item: &'a CompositeItem,
}

/// The parts of `model` that composite anything — `parts` **and**
/// `blit_only` — in the composite player's update's order: component `0..8`,
/// base before worn inside each.
///
/// A part with no item record or no component (the skeleton, types `0..=2`)
/// is left out. Parts sharing a component and a kind keep the resolver's order
/// (a stable sort).
#[must_use]
pub fn blit_order<'a>(data: &'a CompositeData, model: &'a ResolvedModel) -> Vec<OrderedPart<'a>> {
    let mut out: Vec<OrderedPart<'a>> = model
        .parts
        .iter()
        .chain(&model.blit_only)
        .filter_map(|part| {
            let item = data.item(u32::from(part.item_id))?;
            // A worn piece carries no `composite_type`; its record's own top
            // ten bits name the slot.
            let ty = part.composite_type.unwrap_or_else(|| item.composite_type());
            Some(OrderedPart {
                component: component_for_type(ty)?,
                worn: part.composite_type.is_none(),
                part,
                item,
            })
        })
        .collect();
    out.sort_by_key(|p| (p.component.index(), p.worn));
    out
}

/// The character's own colours, the skin-colour / hair-colour getters;
/// `None` composites that pair uncoloured.
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct BodyColours {
    /// The skin-colour set's colour.
    pub skin: Option<ColorShift>,
    /// The hair-colour set's colour.
    pub hair: Option<ColorShift>,
}

/// The two colours the base-component set assigns a **base**
/// component, as `(pair A, pair B)` — `plan_component`'s `colour_a` and
/// `colour_b`.
///
/// Keyed by component because the client's setters are: each call names one composite
/// component slot, whatever part is in it. Components `1` and `7` hold no base part
/// and get nothing.
#[must_use]
pub fn base_colours(
    component: Component,
    body: BodyColours,
) -> (Option<ColorShift>, Option<ColorShift>) {
    match component.index() {
        0 => (body.hair, body.skin),
        2 => (body.hair, None),
        3..=6 => (None, body.skin),
        _ => (None, None),
    }
}

/// Every [`TextureBlit`] the character's atlases take, in issue order.
///
/// Worn parts take [`plan_item`] with their dye; base parts take
/// [`plan_component`] with the colours [`base_colours`] assigns their
/// component from `body`.
#[must_use]
pub fn plan_model(
    data: &CompositeData,
    model: &ResolvedModel,
    res: CompositeRes,
    body: BodyColours,
) -> Vec<TextureBlit> {
    let a = &model.appearance;
    let mut out = Vec::new();
    for p in blit_order(data, model) {
        if p.worn {
            out.extend(plan_item(
                p.item,
                res,
                a.profession,
                a.sex,
                p.component,
                p.part.dye,
            ));
        } else {
            let (colour_a, colour_b) = base_colours(p.component, body);
            out.extend(plan_component(
                p.item,
                res,
                a.profession,
                a.sex,
                p.component,
                colour_a,
                colour_b,
            ));
        }
    }
    out
}

#[cfg(test)]
mod tests;
