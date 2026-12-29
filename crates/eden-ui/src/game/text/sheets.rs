//! Baked bands kept by their look ([`SheetCache`]).

use super::{Converter, TextureRef, UiGlyphFace, UiScale};
use std::collections::HashMap;
use std::hash::Hash;
use std::hash::Hasher;
use std::sync::Arc;

/// What a band texture is cached under: everything `bake_band_scaled`
/// reads, the text as a hash and never itself, and nothing else. So equal
/// texts of one look share a band, whichever frame draws them and wherever,
/// and a changed text bakes its own band and no other's.
#[derive(Clone, Debug, PartialEq, Eq, Hash)]
pub struct BandKey {
    /// The face its glyphs come from.
    pub face: FaceId,
    /// Hash of the band's drawn characters with their columns in the band,
    /// its underline spans and its width.
    pub text: u64,
    /// Effect bits after `effect::one_of`.
    pub effects: u32,
    /// Straight RGBA, baked in.
    pub colour: [u8; 4],
    /// How far an effect reaches (`effect_scale`).
    pub reach: u32,
}

/// A loaded face by identity: equal only to itself. Its language, face and
/// size step do not name its glyphs' pictures: once another range loads,
/// `UiArt::face_covering` may choose another bitmap for them. Holding the
/// face keeps its address from being used again.
#[derive(Clone)]
pub struct FaceId(pub Arc<UiGlyphFace>);

impl PartialEq for FaceId {
    fn eq(&self, other: &Self) -> bool {
        Arc::ptr_eq(&self.0, &other.0)
    }
}

impl Eq for FaceId {}

impl Hash for FaceId {
    fn hash<H: Hasher>(&self, state: &mut H) {
        Arc::as_ptr(&self.0).hash(state);
    }
}

impl std::fmt::Debug for FaceId {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("FaceId")
            .field("language", &self.0.language)
            .field("face", &self.0.face)
            .field("size_step", &self.0.size_step)
            .finish_non_exhaustive()
    }
}

/// A registered band texture.
#[derive(Debug)]
pub struct Band {
    /// Straight RGBA8, one texel per glyph pixel.
    pub tex: TextureRef,
    /// Its size in texels.
    pub size: [u32; 2],
    /// Texels added left and above for a scaled effect's reach.
    pub pad: [u32; 2],
}

/// How many texels a text effect (shadow, halo, outline) reaches per texel
/// it reaches at the default size: the interface size factor, rounded, at
/// least 1. Eden's: the client keeps its effects one texel wide at every
/// size.
pub(super) fn effect_scale(scale: &UiScale) -> u32 {
    #[allow(
        clippy::cast_possible_truncation,
        clippy::cast_sign_loss,
        reason = "1..=3"
    )]
    let k = scale.chrome.round().max(1.0) as u32;
    k
}

/// The most device px a text effect at `scale` reaches past its reach at
/// the default size (the soft halo's, the widest; texels drawn 1:1).
#[must_use]
pub fn effect_extra_px(scale: &UiScale) -> f32 {
    let k = usize::try_from(effect_scale(scale)).unwrap_or(1);
    let (near, far) = Converter::Soft.extra_reach(k);
    f32::from(u16::try_from(near.max(far)).unwrap_or(u16::MAX))
}

/// Band textures by [`BandKey`], with a frame epoch so bands no frame drew
/// are freed. Lives in `Resources` (`Resources::sheets`).
#[derive(Debug, Default)]
pub struct SheetCache {
    pub(super) bands: HashMap<BandKey, (Arc<Band>, u64)>,
    pub(super) epoch: u64,
}

impl SheetCache {
    /// The band for `key`, if baked; marks it used this frame.
    pub fn get(&mut self, key: &BandKey) -> Option<Arc<Band>> {
        let epoch = self.epoch;
        self.bands.get_mut(key).map(|(b, used)| {
            *used = epoch;
            Arc::clone(b)
        })
    }

    /// Marks the bands among `textures` (sorted) used this frame.
    pub fn keep(&mut self, textures: &[TextureRef]) {
        let epoch = self.epoch;
        for (b, used) in self.bands.values_mut() {
            if textures.binary_search(&b.tex).is_ok() {
                *used = epoch;
            }
        }
    }

    /// Records a baked band, used this frame.
    pub fn insert(&mut self, key: BandKey, band: Arc<Band>) {
        crate::game::work::band();
        self.bands.insert(key, (band, self.epoch));
    }

    /// How many bands are cached.
    pub fn len(&self) -> usize {
        self.bands.len()
    }

    /// Whether none is.
    pub fn is_empty(&self) -> bool {
        self.bands.is_empty()
    }

    /// Ends a frame: drops every band not drawn in it and returns their
    /// textures, for the caller to free.
    pub fn end_frame(&mut self) -> Vec<TextureRef> {
        let epoch = self.epoch;
        let mut stale = Vec::new();
        self.bands.retain(|_, (b, used)| {
            let keep = *used == epoch;
            if !keep {
                stale.push(b.tex);
            }
            keep
        });
        self.epoch = epoch.wrapping_add(1);
        stale
    }
}
