//! How a geoset's material draws: its blend, depth, band and alpha test.

use super::SceneTexture;

/// A material's alpha test, resolved into the two values a shader needs:
/// `(keep alpha >= reference, reference in 0..=1)`. `None` is **no test**.
///
/// # Why a tuple of primitives and not an `eden-assets` type
///
/// `eden_assets::material::AlphaTest` is a parser output type and
/// `eden-render`'s `AlphaTest` is pipeline state; neither may cross into the
/// other (the crate boundaries). So the value that travels is
/// a `bool` and an `f32`, exactly as
/// [`crate::scene::geometry::BlendState`]'s second half already does on the
/// pregame path — the composition root builds `eden_render::AlphaTest` from
/// it and nothing on either side of the seam names the other's enum.
///
/// # The two values, and the one that is easy to get wrong
///
/// `bool` rather than a comparison enum because **only** `GEQUAL` and
/// `LESSEQUAL` occur — see `alpha_test_of`. The reference is **normalised
/// here**, because a material's reference is `0..=255` and a shader's alpha is
/// `0..=1`: a reference handed over unnormalised exceeds every alpha, so every
/// textured part vanishes on a `GEQUAL` and every part survives on a
/// `LESSEQUAL`.
pub type PartAlphaTest = Option<(bool, f32)>;

/// A part's draw state beyond its alpha test, as plain values the composition
/// root maps into `eden_render`'s `Blend`, `DepthRule` and `DrawBand`.
///
/// Plain values for the reason [`PartAlphaTest`] is a tuple: neither side of
/// the seam may name the other's types.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct PartDrawState {
    /// The framebuffer equation as `(src, dst)` `D3DBLEND` integers
    /// (`eden_assets::material::blend(texOps[0])`), or `None` for op 0 and for
    /// an op Eden did not read -- both draw unblended.
    pub blend: Option<(u32, u32)>,
    /// Whether the part writes depth (at pass 0,
    /// `crate::geometry::BlendInputs::depth_write_off`).
    pub depth_write: bool,
    /// The render-queue band, `1..=16`: layered the sort band, binary the
    /// `.amat` file's `GRMT +0x0B`.
    pub band: u8,
    /// The face-cull mode (`crate::cull_mode`).
    pub cull: eden_assets::material::Cull,
    /// Whether it is see-through as a whole (a ghost, a beam of light), told
    /// from a cut-out with soft rims by its texture
    /// ([`SceneTexture::see_through`]); for an agent, whether its figure is.
    pub see_through: bool,
}

impl PartDrawState {
    /// Whether its band is drawn back to front, part by part.
    #[must_use]
    pub const fn back_to_front(&self) -> bool {
        matches!(self.band, 4..=11 | 15 | 16)
    }

    /// Whether the part blends over what is behind it and writes depth, as a
    /// see-through figure, hair and leaves alike do.
    pub(crate) fn blends_over_with_depth(&self) -> bool {
        use eden_assets::material::BlendFactor::{InvSrcAlpha, SrcAlpha};
        self.depth_write && self.blend == Some((SrcAlpha.d3d_value(), InvSrcAlpha.d3d_value()))
    }

    /// Whether it only adds light to what is behind it.
    #[must_use]
    pub fn adds_light(&self) -> bool {
        use eden_assets::material::BlendFactor::One;
        !self.depth_write && self.blend.is_some_and(|(_, dst)| dst == One.d3d_value())
    }

    /// Whether it covers what is behind it and writes no depth, as smoke
    /// and spray do.
    #[must_use]
    pub fn covers(&self) -> bool {
        use eden_assets::material::BlendFactor::InvSrcAlpha;
        !self.depth_write
            && self
                .blend
                .is_some_and(|(_, dst)| dst == InvSrcAlpha.d3d_value())
    }

    /// What a part with no material resolved draws as: unblended, depth
    /// written, band 2, two-sided -- exactly what every part drew as before
    /// the state.
    pub const OPAQUE: Self = Self {
        blend: None,
        depth_write: true,
        band: 2,
        cull: eden_assets::material::Cull::None,
        see_through: false,
    };
}

/// Resolves a geoset's material into its [`PartDrawState`].
///
/// The equation is [`crate::scene::geometry`]'s `blend_state_of`, shared with
/// the pregame so the two paths cannot resolve one op two ways.
#[must_use]
pub(crate) fn draw_state_of(inputs: crate::geometry::BlendInputs) -> PartDrawState {
    PartDrawState {
        blend: crate::scene::geometry::blend_state_of(inputs).0,
        depth_write: !inputs.depth_write_off,
        band: if inputs.band == 0 { 2 } else { inputs.band },
        cull: inputs.cull,
        // Its texture's to say, once decoded.
        see_through: false,
    }
}

/// The textures among `asked` (the base textures of parts that blend over
/// with depth) that are see-through as a whole.
pub(crate) fn see_through_textures(
    textures: &[SceneTexture],
    asked: impl IntoIterator<Item = u32>,
) -> std::collections::BTreeSet<u32> {
    let mut asked: std::collections::BTreeSet<u32> = asked.into_iter().collect();
    asked.retain(|&id| {
        textures
            .iter()
            .find(|texture| texture.file_id() == id)
            .is_some_and(SceneTexture::see_through)
    });
    asked
}

/// `D3DBLEND_ONE`, the destination factor of an additive row.
const DST_ONE: u32 = eden_assets::material::BlendFactor::One.d3d_value();

/// A map prop part's [`PartDrawState`]: [`draw_state_of`], then no depth
/// write on an additive (`dst = ONE`) part.
///
/// **OURS, not the client's**: the client writes depth here. That write hides
/// the particles drawn after it, and an additive draw is order-independent and
/// needs no depth. No opaque or cut-out part is affected.
#[must_use]
pub(crate) fn prop_draw_state_of(inputs: crate::geometry::BlendInputs) -> PartDrawState {
    let mut state = draw_state_of(inputs);
    if state.blend.is_some_and(|(_, dst)| dst == DST_ONE) {
        state.depth_write = false;
    }
    state
}

/// Resolves a geoset's material into the alpha test a draw applies.
///
/// # The rules
///
/// The decode itself is `eden_assets::material::alpha_test`:
///
/// * Tex op `0` sets no state at all, so no test;
/// * otherwise these ops blend **without** a test: `{0, 3, 6, 9, 10,
///   11, 13, 14, 15, 16, 23}`;
/// * the reference is `0x80` for ops 1 and 2 and `0x01` above them, `0xC0`
///   when the layer carries texture flag bit 18, and op 5 short-circuits to
///   `GEQUAL 0x00`;
/// * ops 2 and 8 invert to `LESSEQUAL (0xFF - reference)`.
///
/// **So `op 1` — `ONE/ZERO` plus `GEQUAL 0x80` — is the cut-out class**, and
/// it is what carves a leaf card, a fence or a grate out of its quad.
///
/// # Layer 0, and why not the last layer
///
/// `texOps[0]`, which is [`crate::geometry::BlendInputs`]'s own contract.
/// Not the material's **last** layer: the blend comes from the first layer of
/// the pass. Eden draws one pass per part, so layer 0 is that layer.
///
/// # `None` covers three different things and all three draw uncut
///
/// No op read (the material is in the binary dialect, or the section did not
/// parse); op 0; and an op whose row asks for no
/// test. They are collapsed here **because they produce the same draw**, and
/// the distinction survives upstream in `GeometryPart::blend`.
#[must_use]
pub(crate) fn alpha_test_of(inputs: crate::geometry::BlendInputs) -> PartAlphaTest {
    let op = inputs.op?;
    let test = eden_assets::material::alpha_test(op, inputs.sharp_cutout)?;
    Some((
        matches!(test.func, eden_assets::material::CompareFunc::GreaterEqual),
        // The material's reference is 0..=255 and the shader's alpha is 0..=1.
        f32::from(test.reference) / 255.0,
    ))
}
