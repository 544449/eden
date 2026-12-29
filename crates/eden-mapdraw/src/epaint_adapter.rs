//! `epaint` -> `eden-render` neutral types.
//!
//! Uploads `epaint`'s tessellated meshes and font atlas: everything below the
//! neutral types is already in `eden-render`, and everything above them is
//! `eden-ui`. This file is the join.
//!
//! The game layer (`eden_ui::game`) has its own arm,
//! [`UiFrame::from_game_ui`] and [`UiTextures::from_game_ui`]: device pixels already,
//! straight colour, a [`UiBlend`] per draw, and no `pixels_per_point`.
//!
//! # Why here
//!
//! `egui` is admitted to `eden-cli`. `egui`'s backend is behind `eden-render`,
//! which takes no `egui` type, so the adapter cannot live there -- but the
//! reason this crate is *right* rather than merely available is structural.
//! `crates/eden-cli/src/` has no `lib.rs` and no crate depends on `eden-cli`, so
//! it has **no inter-crate ABI** for `egui`'s types to leak into. That is
//! exactly the property the confinement exists to protect; admitting `egui` to a
//! library crate would give its types a public surface, and admitting it here
//! cannot.
//!
//! # No text passes through here
//!
//! `CharacterName::as_str_for_glyph` is confined to `crates/eden-ui/`. Nothing
//! below carries text: `str` and `String` do not appear in this file, and
//! `eden-render`'s UI seam types are positions, indices, scissor rectangles, an
//! integer id and RGBA bytes. A character name reaches the screen only as
//! texels in an atlas `eden-ui` tessellated.

use std::sync::Arc;

use eden_render::ui::{UiBlend, UiSegment};
use eden_render::{UiMesh, UiRect, UiTextureId, UiTextureUpload, UiVertex};
use eden_ui::game::{Blend, DeviceRect, GameFrame};
use egui::TexturesDelta;
use egui::epaint::{ClippedPrimitive, ImageData, ImageDelta, Primitive, TextureId};

/// Flattens `egui`'s two texture-id spaces into one `u64`.
///
/// `Managed` and `User` are separate counters, so a bare cast would collide.
/// The top bit distinguishes them; egui allocates from zero upwards and will
/// not reach 2^63.
#[must_use]
pub fn texture_id(id: TextureId) -> UiTextureId {
    match id {
        TextureId::Managed(index) => UiTextureId(index),
        TextureId::User(index) => UiTextureId(index | (1 << 63)),
    }
}

/// The texture work in one `TexturesDelta`, owned.
///
/// # Takes the delta by value, and that is not a style choice
///
/// `epaint::TexturesDelta` has a `Drop` impl that **debug-asserts it is empty**
/// (`epaint 0.36.1, textures.rs:335`): dropping one with unapplied deltas
/// panics, because silently discarding a font atlas is a bug that would
/// otherwise surface much later as missing glyphs. Borrowing it here would
/// leave that obligation with the caller; consuming it and clearing it means
/// the obligation cannot be forgotten.
///
/// # Owned pixels
///
/// `ColorImage` stores `Vec<Color32>`; the `&[u8]` view over it,
/// `ColorImage::as_raw`, is `#[cfg(feature = "bytemuck")]`, and the workspace
/// does not enable that feature. `Color32` is `#[repr(C)] ([u8; 4])` so the
/// reinterpretation is sound, but doing it here would mean `unsafe` in the
/// composition root to save one copy of an atlas that is uploaded once.
/// Adding `features = ["bytemuck"]` to the workspace `egui` entry would let
/// this borrow instead.
#[derive(Debug, Default)]
pub struct UiTextures {
    entries: Vec<OwnedUpload>,
    frees: Vec<UiTextureId>,
}

#[derive(Debug)]
struct OwnedUpload {
    id: UiTextureId,
    offset: [u32; 2],
    size: [u32; 2],
    pixels: Vec<u8>,
    /// `ImageDelta::pos == None`: [`UiTextureUpload::whole`].
    whole: bool,
    /// [`UiTextureUpload::nearest`].
    nearest: bool,
}

impl UiTextures {
    /// Converts `delta`, consuming it.
    ///
    /// **One texture can carry several deltas in one frame.**
    /// `TexturesDelta::set` is a `HashMap<TextureId, SmallVec<[ImageDelta; 1]>>`
    /// in epaint 0.36 -- egui pushes a whole-texture delta and then patches onto
    /// it as glyphs are rasterised -- so this flattens rather than taking the
    /// first, and the per-texture order is preserved because that order is the
    /// apply order.
    ///
    /// Textures are emitted sorted by id. `HashMap` and `HashSet` iteration
    /// order is not stable between runs, and an offscreen render whose command
    /// buffer varies run to run is not a regression harness.
    #[must_use]
    pub fn from_delta(mut delta: TexturesDelta) -> Self {
        let mut set: Vec<_> = delta.set.iter().collect();
        set.sort_by_key(|(id, _)| texture_id(**id));

        let entries = set
            .into_iter()
            .flat_map(|(id, deltas)| {
                deltas
                    .iter()
                    .map(move |image_delta| owned_upload(texture_id(*id), image_delta))
            })
            .collect();

        let mut frees: Vec<UiTextureId> = delta.free.iter().copied().map(texture_id).collect();
        frees.sort_unstable();

        delta.clear();
        Self { entries, frees }
    }

    /// Appends `later`'s work after this one's.
    ///
    /// **This exists because a skipped frame must not lose a texture.** `egui`
    /// emits each delta exactly once: if a frame is dropped because the
    /// swapchain went out of date mid-resize, the atlas it carried is never
    /// offered again, and every later frame then names a texture the renderer
    /// does not have. The first frame is both the one that creates the font
    /// atlas and the one most likely to be skipped -- the window is still
    /// settling its size -- so this is a likely path, not a corner.
    ///
    /// Order is append-only and never sorted across the join: `self` is the
    /// older frame's work and `later` is the newer's, and within a texture the
    /// sequence *whole delta, then patches* is what makes the patches land on
    /// the right pixels.
    pub fn append(&mut self, later: Self) {
        self.entries.extend(later.entries);
        self.frees.extend(later.frees);
    }

    /// Borrows the uploads as `eden-render`'s view.
    #[must_use]
    pub fn uploads(&self) -> Vec<UiTextureUpload<'_>> {
        self.entries
            .iter()
            .map(|entry| UiTextureUpload {
                id: entry.id,
                offset: entry.offset,
                size: entry.size,
                pixels: &entry.pixels,
                whole: entry.whole,
                nearest: entry.nearest,
            })
            .collect()
    }

    /// The game layer's uploads and frees.
    ///
    /// Whole textures, or a registered texture's patch (`GameUpload::patch`),
    /// **straight** RGBA8 (nothing converts at upload; the drawing
    /// mesh's [`UiBlend`] says how to read them). Ids go
    /// through [`texture_id`] as `TextureId::User`, so they cannot meet egui's
    /// `Managed` atlas.
    #[must_use]
    pub fn from_game_ui(frame: &GameFrame) -> Self {
        let entries = frame
            .uploads
            .iter()
            .map(|upload| OwnedUpload {
                id: texture_id(upload.tex.texture_id()),
                offset: upload.patch.unwrap_or([0, 0]),
                size: upload.size,
                pixels: upload.rgba.to_vec(),
                whole: upload.patch.is_none(),
                nearest: upload.nearest,
            })
            .collect();
        let frees = frame
            .frees
            .iter()
            .map(|tex| texture_id(tex.texture_id()))
            .collect();
        Self { entries, frees }
    }

    /// The textures to release **after** painting.
    #[must_use]
    pub fn frees(&self) -> &[UiTextureId] {
        &self.frees
    }

    /// Ends the frame `drawn` that was given this work, and returns what the
    /// next frame still owes: nothing once presented (`free` then gets each
    /// texture to release), else all of it ([`Self::owed`]). Every upload
    /// and every free thus reaches a live renderer once.
    #[must_use]
    pub fn settle(
        self,
        drawn: &Result<eden_render::Frame, eden_render::RenderError>,
        free: impl FnMut(UiTextureId),
    ) -> Self {
        if !matches!(drawn, Ok(eden_render::Frame::Presented)) {
            return self.owed();
        }
        self.frees.into_iter().for_each(free);
        Self::default()
    }

    /// The work of a frame that did not present, for the next one's
    /// [`Self::append`]. The uploads of a texture it frees go: no later
    /// frame draws it (ids are not reused), and a window whose renderer will
    /// not build would pile them up. The frees stay: the renderer may hold
    /// the texture from an earlier frame.
    #[must_use]
    pub fn owed(mut self) -> Self {
        let frees = &self.frees;
        self.entries.retain(|entry| !frees.contains(&entry.id));
        self
    }
}

fn owned_upload(id: UiTextureId, delta: &ImageDelta) -> OwnedUpload {
    let ImageData::Color(image) = &delta.image;
    let pos = delta.pos.unwrap_or([0, 0]);
    OwnedUpload {
        id,
        offset: [as_u32(pos[0]), as_u32(pos[1])],
        whole: delta.pos.is_none(),
        nearest: false,
        size: [as_u32(image.resolution()[0]), as_u32(image.resolution()[1])],
        pixels: image
            .pixels()
            .iter()
            .flat_map(egui::Color32::to_array)
            .collect(),
    }
}

/// One frame's tessellated geometry, converted to framebuffer pixels.
///
/// Owns its buffers because the conversion is not free: `epaint` emits
/// positions in *points* and `eden-render` wants *pixels*, so every vertex is
/// scaled by `pixels_per_point`. At a scale factor of 1.0 that is the identity
/// and this is a copy; it is not worth a second code path.
#[derive(Debug, Default)]
pub struct UiFrame {
    meshes: Vec<OwnedMesh>,
    /// 3D scene slots, sorted by `at` (the game tree emits them in paint order).
    scenes: Vec<SceneSlot>,
    /// Cached runs, sorted by `at`; their meshes follow the
    /// frame's in [`Self::meshes`].
    layers: Vec<LayerSlot>,
}

/// A [`eden_ui::game::GameLayer`]: draw it before mesh `at`.
#[derive(Debug, Clone)]
struct LayerSlot {
    at: usize,
    id: UiTextureId,
    generation: u64,
    origin: [i32; 2],
    size: [u32; 2],
    clip: UiRect,
    alpha: u8,
    meshes: Arc<[OwnedMesh]>,
}

/// Each layer's converted meshes while its generation holds,
/// so a still layer costs no conversion.
#[derive(Debug, Default)]
pub struct LayerMeshes(std::collections::HashMap<UiTextureId, (u64, Arc<[OwnedMesh]>)>);

/// A scene slot: draw scene `id` before mesh `at`.
#[derive(Debug, Clone, Copy)]
struct SceneSlot {
    at: usize,
    id: u32,
    viewport: UiRect,
    clip: UiRect,
}

/// A game device rect as a UI rect.
fn ui_rect(rect: DeviceRect) -> UiRect {
    UiRect {
        min: [rect.x, rect.y],
        max: [rect.x + rect.w, rect.y + rect.h],
    }
}

#[derive(Debug)]
struct OwnedMesh {
    texture: UiTextureId,
    clip_rect: UiRect,
    vertices: Vec<UiVertex>,
    indices: Vec<u32>,
    blend: UiBlend,
}

impl UiFrame {
    /// Converts `egui::Context::tessellate`'s output.
    ///
    /// `Primitive::Callback` and `Primitive::Clear` are **skipped**. Eden raises
    /// no paint callbacks -- they are how an application injects its own draw
    /// into egui's stream, and Eden's own passes are not routed that way -- and
    /// no `EmbeddedView`, the only source of the holes `Clear` cuts. Skipping is
    /// therefore correct rather than a gap; if that ever changes this is where
    /// it is noticed.
    #[must_use]
    pub fn from_primitives(primitives: &[ClippedPrimitive], pixels_per_point: f32) -> Self {
        let scale = if pixels_per_point.is_finite() && pixels_per_point > 0.0 {
            pixels_per_point
        } else {
            1.0
        };

        let meshes = primitives
            .iter()
            .filter_map(|primitive| match &primitive.primitive {
                Primitive::Mesh(mesh) => Some(OwnedMesh {
                    texture: texture_id(mesh.texture_id),
                    clip_rect: UiRect {
                        min: [
                            primitive.clip_rect.min.x * scale,
                            primitive.clip_rect.min.y * scale,
                        ],
                        max: [
                            primitive.clip_rect.max.x * scale,
                            primitive.clip_rect.max.y * scale,
                        ],
                    },
                    vertices: mesh
                        .vertices
                        .iter()
                        .map(|v| UiVertex {
                            position: [v.pos.x * scale, v.pos.y * scale],
                            tex_coord: [v.uv.x, v.uv.y],
                            color: v.color.to_array(),
                        })
                        .collect(),
                    indices: mesh.indices.clone(),
                    blend: UiBlend::Premultiplied,
                }),
                Primitive::Callback(_) | Primitive::Clear(_) => None,
            })
            .collect();

        Self {
            meshes,
            scenes: Vec::new(),
            layers: Vec::new(),
        }
    }

    /// Borrows the frame as `eden-render`'s mesh view: the frame's meshes,
    /// then each layer's.
    #[must_use]
    pub fn meshes(&self) -> Vec<UiMesh<'_>> {
        self.meshes
            .iter()
            .chain(self.layers.iter().flat_map(|l| l.meshes.iter()))
            .map(|mesh| UiMesh {
                texture: mesh.texture,
                clip_rect: mesh.clip_rect,
                vertices: &mesh.vertices,
                indices: &mesh.indices,
                blend: mesh.blend,
            })
            .collect()
    }

    /// Converts the game layer's draw list.
    ///
    /// **No `pixels_per_point`, and the missing parameter is the rule**.
    /// `GameDraw` vertices are already device pixels, placed by the
    /// client's own scale model; egui's scale governs egui's dev tools only, and
    /// multiplying it in here would scale the game layer twice on a 150 % display.
    /// Colours are copied byte for byte: straight values in `Color32`'s bytes,
    /// which [`UiBlend`]'s game keys read as straight.
    #[must_use]
    pub fn from_game_ui(frame: &GameFrame) -> Self {
        Self::from_game_ui_with(frame, &mut LayerMeshes::default())
    }

    /// [`Self::from_game_ui`], a layer's meshes from `cache` while its generation
    /// holds.
    #[must_use]
    pub fn from_game_ui_with(frame: &GameFrame, cache: &mut LayerMeshes) -> Self {
        let meshes = frame.draws.iter().map(owned_mesh).collect();
        cache.0.retain(|id, _| {
            frame
                .layers
                .iter()
                .any(|l| texture_id(l.tex.texture_id()) == *id)
        });
        let layers = frame
            .layers
            .iter()
            .map(|layer| {
                let id = texture_id(layer.tex.texture_id());
                let meshes = match cache.0.get(&id) {
                    Some((generation, meshes)) if *generation == layer.generation => {
                        Arc::clone(meshes)
                    }
                    _ => {
                        let meshes: Arc<[OwnedMesh]> = layer.draws.iter().map(owned_mesh).collect();
                        cache.0.insert(id, (layer.generation, Arc::clone(&meshes)));
                        meshes
                    }
                };
                let whole = |v: f32| {
                    #[allow(
                        clippy::cast_possible_truncation,
                        clippy::cast_sign_loss,
                        reason = "whole, non-negative device pixels"
                    )]
                    let v = v.max(0.0).round() as u32;
                    v
                };
                let signed = |v: f32| {
                    #[allow(clippy::cast_possible_truncation, reason = "whole device pixels")]
                    let v = v.round() as i32;
                    v
                };
                LayerSlot {
                    at: layer.at,
                    id,
                    generation: layer.generation,
                    origin: [signed(layer.rect.x), signed(layer.rect.y)],
                    size: [whole(layer.rect.w), whole(layer.rect.h)],
                    clip: ui_rect(layer.clip),
                    alpha: layer.alpha,
                    meshes,
                }
            })
            .collect();
        // One mesh per draw, so a viewport's draw index is its mesh index.
        let scenes = frame
            .viewports
            .iter()
            .map(|slot| SceneSlot {
                at: slot.at,
                id: slot.id.0,
                viewport: ui_rect(slot.rect),
                clip: ui_rect(slot.clip),
            })
            .collect();
        Self {
            meshes,
            scenes,
            layers,
        }
    }

    /// Appends `later`'s meshes, which then draw on top: the game layer first and
    /// egui's dev tools second. `later`'s scene
    /// slots keep their place among its own meshes.
    pub fn append(&mut self, later: Self) {
        let offset = self.meshes.len();
        self.meshes.extend(later.meshes);
        self.scenes
            .extend(later.scenes.into_iter().map(|slot| SceneSlot {
                at: slot.at.saturating_add(offset),
                ..slot
            }));
        self.layers
            .extend(later.layers.into_iter().map(|slot| LayerSlot {
                at: slot.at.saturating_add(offset),
                ..slot
            }));
    }

    /// The frame as `eden-render`'s segments: `meshes` (this frame's
    /// [`UiFrame::meshes`]) split at every scene slot, in paint order.
    /// A slot draws before the mesh at its index,
    /// several at one index draw in their order, and an index past the end
    /// draws after everything. Empty mesh runs are left out.
    #[must_use]
    pub fn segments<'a>(&self, meshes: &'a [UiMesh<'a>]) -> Vec<UiSegment<'a>> {
        let (main, mut rest) = meshes.split_at(self.meshes.len().min(meshes.len()));
        // The scenes and the layers in one paint order (a
        // scene first at a shared index).
        let mut slots: Vec<(usize, UiSegment<'a>)> = self
            .scenes
            .iter()
            .map(|slot| {
                (
                    slot.at,
                    UiSegment::Scene {
                        id: slot.id,
                        viewport: slot.viewport,
                        clip: slot.clip,
                    },
                )
            })
            .collect();
        for layer in &self.layers {
            let (run, tail) = rest.split_at(layer.meshes.len().min(rest.len()));
            rest = tail;
            slots.push((
                layer.at,
                UiSegment::Layer {
                    id: layer.id,
                    generation: layer.generation,
                    origin: layer.origin,
                    size: layer.size,
                    clip: layer.clip,
                    alpha: layer.alpha,
                    meshes: run,
                },
            ));
        }
        slots.sort_by_key(|(at, _)| *at);
        let mut out = Vec::new();
        let mut start = 0;
        for (at, slot) in slots {
            let at = at.clamp(start, main.len());
            if let Some(run) = main.get(start..at).filter(|run| !run.is_empty()) {
                out.push(UiSegment::Meshes(run));
            }
            out.push(slot);
            start = at;
        }
        if let Some(run) = main.get(start..).filter(|run| !run.is_empty()) {
            out.push(UiSegment::Meshes(run));
        }
        out
    }

    /// One frame of the game demo: the game layer, then egui's overlay on top.
    ///
    /// `pixels_per_point` reaches the egui half only; the game half's call has
    /// nowhere to put it.
    #[must_use]
    pub fn game_then_egui(
        gw: &GameFrame,
        primitives: &[ClippedPrimitive],
        pixels_per_point: f32,
    ) -> Self {
        let mut frame = Self::from_game_ui(gw);
        frame.append(Self::from_primitives(primitives, pixels_per_point));
        frame
    }
}

/// One game draw as an owned mesh.
fn owned_mesh(draw: &eden_ui::game::GameDraw) -> OwnedMesh {
    OwnedMesh {
        texture: texture_id(draw.mesh.texture_id),
        // The clip is a viewport in the client, on whole
        // pixels; `to_device`'s D3D9 centre bias moves the geometry only (a
        // biased scissor would round a row off text).
        clip_rect: {
            let bias = eden_ui::game::scale::PIXEL_CENTRE_BIAS;
            UiRect {
                min: [draw.clip.x - bias, draw.clip.y - bias],
                max: [
                    draw.clip.x + draw.clip.w - bias,
                    draw.clip.y + draw.clip.h - bias,
                ],
            }
        },
        vertices: draw
            .mesh
            .vertices
            .iter()
            .map(|v| UiVertex {
                position: [v.pos.x, v.pos.y],
                tex_coord: [v.uv.x, v.uv.y],
                color: v.color.to_array(),
            })
            .collect(),
        indices: draw.mesh.indices.clone(),
        blend: ui_blend(draw.blend),
    }
}

/// The game blend's pipeline. One arm per key, no default: a new `Blend` fails
/// to compile here rather than drawing under the wrong pipeline.
const fn ui_blend(blend: Blend) -> UiBlend {
    match blend {
        Blend::Opaque => UiBlend::Opaque,
        Blend::CutOut => UiBlend::CutOut,
        Blend::CutOutInverse => UiBlend::CutOutInverse,
        Blend::Add => UiBlend::Add,
        Blend::AddAlpha => UiBlend::AddAlpha,
        Blend::Alpha => UiBlend::Alpha,
        Blend::Multiply => UiBlend::Multiply,
        Blend::Mod2x => UiBlend::Mod2x,
        Blend::Darken => UiBlend::Darken,
    }
}

/// A texel count as `u32`. Saturating: an image larger than 4 billion texels on
/// a side does not exist, and the renderer re-checks the extent against the
/// pixel length anyway.
fn as_u32(value: usize) -> u32 {
    u32::try_from(value).unwrap_or(u32::MAX)
}

#[cfg(test)]
mod tests;
