//! The texture-pack hook: a decode
//! site hands over a texture record's bytes and gets the enabled packs'
//! replacement for it, or `None`.
//!
//! - **The sites**: UI art and the world/mission map tiles
//!   (`ui_art::decode_texture`), terrain tiles (`map_content::textures::decode_tile`)
//!   and model textures (`geometry::atlas::load_scene_image`, which the
//!   shore's foam also loads through), the sky layers
//!   (`map_content::sky::resolve_layer`) and water (`map_content::water::water_texture`).
//!   Loading screens are UI art. A runtime
//!   composite (dyed armour, item icons) is never a record, so it is out of
//!   reach.
//! - **No pack, no cost**: [`swap`] is one atomic load until [`install`] is
//!   given an entry.
//! - **Lazy**: a pack is indexed at [`install`]; an entry's image is read and
//!   decoded when a loaded texture's hash first names it, and the site owns
//!   the pixels afterwards (each site caches by file id, so nothing is kept
//!   here).
//! - **`DXTA`, `DXTL` and `DXTN` originals are swapped too**.
//!   The client uploads all three as `D3DFMT_DXT5` and every channel rule
//!   is the consumer's, so a replacement stands for the device's texel `(r, g,
//!   b, a)`. [`swap`] gives it the way `expand_into` gives that texel for the
//!   original's format ([`as_expanded`]: `DXTL` folds `rgb·a`, `DXTN` moves
//!   alpha to red); [`swap_device`] gives the texel itself, for a site that
//!   samples the device's (scene `DXTN`, the sky's shell). UI art swaps a
//!   `DXTL` original folded (`ui_art::decode_texture` says why).
//! - **A list change** takes effect where a site decodes again: the next map
//!   load for terrain and model textures, the next UI art load for the UI
//!   (`UiArt` drops its decoded images when [`generation`] moves). Textures
//!   already on the GPU are not re-uploaded.
//!
//! Process-wide because the decode sites are free functions on worker
//! threads with no state to carry a table through. No test installs a pack
//! whose hash a fixture texture has, so no test's decode is replaced.
//!
//! Source: gMod (GPL-3.0; behaviour only, no code transcribed) for the hash rules, which are
//! `eden_assets::texmod`'s.

use std::collections::BTreeSet;
use std::sync::atomic::{AtomicBool, AtomicU64, Ordering};
use std::sync::{Arc, Mutex, RwLock};

use eden_assets::texmod::hash::{UploadLevel0, atex_upload, dds_upload};
use eden_assets::texmod::image::{self, Replacement};
use eden_assets::texmod::pack::Pack;
use eden_assets::texmod::table::{EntryRef, PackList, TextureKind};
use eden_assets::texture::dds::DdsImage;
use eden_assets::texture::{AtexImage, DEFAULT_DIMENSION_CAP, TextureFormat};

/// Bytes of one RGBA8 texel.
const RGBA: usize = 4;

/// Whether some enabled pack has an entry: the one check a site pays.
static ON: AtomicBool = AtomicBool::new(false);
/// Counts [`install`] calls, for a cache that must forget its decodes.
static GENERATION: AtomicU64 = AtomicU64::new(0);
static ACTIVE: RwLock<Option<Arc<Active>>> = RwLock::new(None);

/// The enabled packs, top first, and what they have replaced so far.
struct Active {
    list: PackList,
    /// As `list.packs`, by place.
    packs: Vec<Pack>,
    /// Every entry a loaded texture's hash has named.
    hits: Mutex<BTreeSet<EntryRef>>,
}

/// Replaces the enabled packs with `packs` (name and pack, top first, the
/// top winning a shared hash). An empty list turns the hook off.
pub fn install(packs: Vec<(String, Pack)>) {
    let mut list = PackList::default();
    let mut opened = Vec::with_capacity(packs.len());
    for (name, pack) in packs {
        list.push(name, pack.index().clone());
        opened.push(pack);
    }
    let on = !list.is_empty();
    let active = on.then(|| {
        Arc::new(Active {
            list,
            packs: opened,
            hits: Mutex::default(),
        })
    });
    if let Ok(mut slot) = ACTIVE.write() {
        *slot = active;
        ON.store(on, Ordering::Release);
        GENERATION.fetch_add(1, Ordering::Release);
    }
}

/// How many times [`install`] has run.
#[must_use]
pub fn generation() -> u64 {
    GENERATION.load(Ordering::Acquire)
}

/// Each enabled pack's name, how many of its entries a loaded texture has
/// named so far, and how many it has; top first.
#[must_use]
pub fn hits() -> Vec<(String, usize, usize)> {
    let Some(active) = ACTIVE.read().ok().and_then(|slot| slot.clone()) else {
        return Vec::new();
    };
    let hits = active.hits.lock().map_or_default(|h| h.clone());
    active
        .list
        .packs()
        .iter()
        .enumerate()
        .map(|(pack, slot)| {
            let hit = hits.iter().filter(|e| e.pack == pack).count();
            (slot.name.clone(), hit, slot.index.entries.len())
        })
        .collect()
}

/// The replacement for texture record `record` (an `ATEX`/`ATTX` or `DDS `
/// file), decoded now, with the channels `expand_into` gives the original's
/// format ([`as_expanded`]); `None` when no enabled pack names its hash or
/// the entry will not decode.
#[must_use]
pub fn swap(record: &[u8]) -> Option<Replacement> {
    let (mut image, format) = swap_device(record)?;
    if let Some(format) = format {
        as_expanded(format, &mut image);
    }
    Some(image)
}

/// [`swap`] with the replacement as the device's texel, untouched, and the
/// original's ATEX format (`None` for a `DDS `).
#[must_use]
pub fn swap_device(record: &[u8]) -> Option<(Replacement, Option<TextureFormat>)> {
    if !ON.load(Ordering::Acquire) {
        return None;
    }
    let active = ACTIVE.read().ok()?.clone()?;
    active.swap(record)
}

/// Turns a device texel image into what `expand_into` writes for `format`:
/// `DXTL` folds the colour by alpha and is opaque (`(c·a + 0x80) / 0xff`),
/// `DXTN` takes red from alpha and is opaque; every other format is the
/// texel as it is.
pub fn as_expanded(format: TextureFormat, image: &mut Replacement) {
    for texel in image
        .levels
        .iter_mut()
        .flat_map(|level| level.as_chunks_mut::<RGBA>().0)
    {
        let [r, g, b, a] = *texel;
        // 255 · 255 + 0x80 fits a `u16`: nothing saturates.
        let fold = |c: u8| {
            let scaled = u16::from(c)
                .saturating_mul(u16::from(a))
                .saturating_add(0x80);
            u8::try_from(scaled.div_euclid(0xFF)).unwrap_or(u8::MAX)
        };
        *texel = match format {
            TextureFormat::Dxtl => [fold(r), fold(g), fold(b), u8::MAX],
            TextureFormat::Dxtn => [a, g, b, u8::MAX],
            _ => continue,
        };
    }
}

/// `record`'s upload view and, for an ATEX, its format.
fn upload_view(record: &[u8]) -> Option<(UploadLevel0<'_>, Option<TextureFormat>)> {
    let magic = record.get(..4)?;
    if magic == b"ATEX" || magic == b"ATTX" {
        let image = AtexImage::parse(record, DEFAULT_DIMENSION_CAP).ok()?;
        return Some((atex_upload(&image).ok()?, Some(image.format())));
    }
    if magic == b"DDS " {
        let image = DdsImage::parse(record).ok()?;
        return Some((dds_upload(&image)?, None));
    }
    None
}

impl Active {
    fn swap(&self, record: &[u8]) -> Option<(Replacement, Option<TextureFormat>)> {
        let (upload, format) = upload_view(record)?;
        let at = self
            .list
            .resolve(TextureKind::Flat, upload.hash(self.list.needs_crc64()))?;
        let slot = self.list.packs().get(at.pack)?;
        let pack = self.packs.get(at.pack)?;
        let entry = slot.index.entries.get(at.entry)?;
        let decoded = pack
            .entry_data(at.entry)
            .map_err(|e| e.to_string())
            .and_then(|bytes| image::decode(&entry.extension(), &bytes).map_err(|e| e.to_string()));
        if let Ok(mut hits) = self.hits.lock()
            && hits.insert(at)
        {
            let hit = hits.iter().filter(|e| e.pack == at.pack).count();
            tracing::info!(
                pack = %slot.name,
                entry = %entry.name,
                hit,
                of = slot.index.entries.len(),
                kept = decoded.as_ref().err().map(String::as_str),
                "texture pack hit"
            );
        }
        Some((decoded.ok()?, format))
    }
}

/// `image`'s level 0 at `width × height`: its own when it is that size, else
/// point-sampled to it, for a site whose users measure the texture in
/// texels (the UI). `None` for an image whose level 0 is not its size.
#[must_use]
pub fn level0_at(image: Replacement, width: u32, height: u32) -> Option<Vec<u8>> {
    let (from_w, from_h) = (
        usize::try_from(image.width).ok()?,
        usize::try_from(image.height).ok()?,
    );
    let level = image.levels.into_iter().next()?;
    if level.len() != from_w.checked_mul(from_h)?.checked_mul(RGBA)? {
        return None;
    }
    let (w, h) = (usize::try_from(width).ok()?, usize::try_from(height).ok()?);
    if (w, h) == (from_w, from_h) {
        return Some(level);
    }
    let mut out = Vec::with_capacity(w.checked_mul(h)?.checked_mul(RGBA)?);
    for y in 0..h {
        let row = y.checked_mul(from_h)?.checked_div(h)?;
        for x in 0..w {
            let at = row
                .checked_mul(from_w)?
                .checked_add(x.checked_mul(from_w)?.checked_div(w)?)?
                .checked_mul(RGBA)?;
            out.extend_from_slice(level.get(at..at.checked_add(RGBA)?)?);
        }
    }
    Some(out)
}

/// A `side`-square RGBA8 level halved with a 2 × 2 box, for a site that
/// needs a whole mip chain from an image that brought one level.
#[must_use]
pub fn halved(level: &[u8], side: usize) -> Option<Vec<u8>> {
    let half = side.checked_div(2)?.max(1);
    let mut out = Vec::with_capacity(half.checked_mul(half)?.checked_mul(RGBA)?);
    for y in 0..half {
        for x in 0..half {
            for channel in 0..RGBA {
                let mut sum = 0_u32;
                for (dy, dx) in [(0, 0), (0, 1), (1, 0), (1, 1)] {
                    let sy = y.checked_mul(2)?.checked_add(dy)?.min(side.checked_sub(1)?);
                    let sx = x.checked_mul(2)?.checked_add(dx)?.min(side.checked_sub(1)?);
                    let at = sy
                        .checked_mul(side)?
                        .checked_add(sx)?
                        .checked_mul(RGBA)?
                        .checked_add(channel)?;
                    sum = sum.checked_add(u32::from(*level.get(at)?))?;
                }
                out.push(u8::try_from(sum.checked_add(2)?.checked_div(4)?).ok()?);
            }
        }
    }
    Some(out)
}

#[cfg(test)]
mod tests {
    use super::*;

    /// A replacement is the device's texel; `as_expanded` gives it the
    /// channels `expand_into` writes for the original's format.
    #[test]
    fn a_replacement_takes_the_originals_channel_rule() {
        let texel = [200_u8, 100, 50, 128];
        let expanded = |format| {
            let mut image = Replacement {
                width: 1,
                height: 1,
                levels: vec![texel.to_vec()],
            };
            as_expanded(format, &mut image);
            image.levels.concat()
        };
        // (c * 128 + 0x80) / 0xff, opaque.
        assert_eq!(expanded(TextureFormat::Dxtl), [100, 50, 25, 255]);
        // Red from alpha, opaque.
        assert_eq!(expanded(TextureFormat::Dxtn), [128, 100, 50, 255]);
        assert_eq!(expanded(TextureFormat::Dxta), texel);
        assert_eq!(expanded(TextureFormat::Dxt5), texel);
    }
}
