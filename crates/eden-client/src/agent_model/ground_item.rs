//! A ground item's model: the item agent's model create,
//! the def-4 agent whose create data is the item id.
//!
//! [`ground_model`] ports the client's choice: a non-composite item is a
//! model created from its file id (`(file, pos, 2, 0)`); a composite one goes
//! through the player composite's item model create (the controlled
//! character, the item, the position).
//!
//! The item model create: `rec` = the item record of `data.fileId`; `rec[0] < 0x380_0000`
//! → a placeholder model (not drawn here); `rec[11]` → that model file
//! alone; else the piece's geometry `rec[sex ? 6 : 1]` (the other sex's
//! when that is 0) on the skeleton of the record's profession
//! (`(rec[0] >> 18) & 0xf`, race the profession's chapter − 1, `0` for
//! chapter 0), textured and dyed as worn (component set + blit). The
//! sex is the controlled character's (written only when the
//! controlled character is set).
//!
//! The model's dye and pose. A non-composite item's blit texture 1
//! is recoloured unless the item colour is the identity `(color, flags)`:
//! the texture colour adjust by the item colour shift `(color, flags, material)`
//! ([`ItemDye::shift`]; the agent view draws the copy). Every ground model
//! then plays the sequence set `(model, 0x303e5306, 3)` ([`GROUND_SEQUENCE`],
//! `AgentScene::set_ground_item`): the flag stands up.
//!
//! Not here: the glow card, the drop tumble.

use eden_assets::composite::{
    Appearance, CompositeData, PieceDye, Profession, Race, Sex, WornPiece,
};

use eden_assets::composite::ColorShift;
use eden_assets::composite::dye::{ITEM_COLOR_IDENTITY, dye_color_shift, unpack_shift};

use super::dress::ITEM_FLAG_COMPOSITE;

/// The item model create's pose: sequence set `(model,
/// 0x303e5306, 3)` on every ground model.
pub const GROUND_SEQUENCE: u32 = 0x303e_5306;
/// [`GROUND_SEQUENCE`]'s flags: start at the end, no cross-fade.
pub const GROUND_SEQUENCE_FLAGS: u32 = 3;

/// `ItemData.flags`' encoding selector for the colour word
/// (the colour identity test and the colour shift):
/// set, four item colour dye nibbles;
/// clear, a packed `ColorShift`.
pub const ITEM_FLAG_DYE_NIBBLES: u32 = 0x2000_0000;

/// An item's three dye fields, as the item colour shift takes
/// them: the colour word, the flags and the material.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub struct ItemDye {
    /// The colour word.
    pub color: u16,
    /// `ItemData.flags` (only [`ITEM_FLAG_DYE_NIBBLES`] is read).
    pub flags: u32,
    /// The material id.
    pub material: u8,
}

impl ItemDye {
    /// No dye: the packed encoding's identity word.
    pub const NONE: Self = Self {
        color: ITEM_COLOR_IDENTITY,
        flags: 0,
        material: 0,
    };

    /// The colour identity test `(color, flags)`: `color ==
    /// 0` under [`ITEM_FLAG_DYE_NIBBLES`], else `color == 0xE038`.
    #[must_use]
    pub const fn is_identity(self) -> bool {
        if self.flags & ITEM_FLAG_DYE_NIBBLES != 0 {
            self.color == 0
        } else {
            self.color == ITEM_COLOR_IDENTITY
        }
    }

    /// The item colour shift `(color, flags, material)` behind the identity
    /// gate, as the item model create and
    /// the composite's update call it: the dye nibbles
    /// under [`ITEM_FLAG_DYE_NIBBLES`], else the packed shift. `None`: no
    /// recolouring (or a dye word the palette refuses).
    #[must_use]
    pub fn shift(self) -> Option<ColorShift> {
        if self.is_identity() {
            None
        } else if self.flags & ITEM_FLAG_DYE_NIBBLES != 0 {
            dye_color_shift(self.color, self.material)
        } else {
            Some(unpack_shift(self.color))
        }
    }

    /// [`ItemDye::shift`] over straight `R8G8B8A8` texels as the client runs
    /// the texture colour adjust over `0xAARRGGBB` ones (`ColorShift::matrix`,
    /// 16.16, the client's linear colour adjust); alpha kept.
    /// `false` (texels untouched) for no recolouring.
    ///
    /// OURS: the client dyes a `DXTn` texture's block end colours and clamps
    /// them before they are mixed; here each texel, without that loss.
    pub fn recolour_rgba(self, rgba: &mut [u8]) -> bool {
        let Some(shift) = self.shift() else {
            return false;
        };
        let matrix = shift.matrix().to_fixed();
        for px in rgba.as_chunks_mut::<4>().0 {
            let [r, g, b, a] = *px;
            let argb = u32::from_be_bytes([a, r, g, b]);
            let [a, r, g, b] = matrix.adjust_argb8888(argb).to_be_bytes();
            *px = [r, g, b, a];
        }
        true
    }

    /// [`ItemDye::recolour_rgba`] as the composite's update dyes a linked
    /// item whose model names a dye mask
    /// ([`super::AgentModel::dye_mask`]): a copy is dyed, takes the mask's
    /// alpha, and blends over `rgba` by it, whose own alpha stays. Both are
    /// blitted from the corner, unscaled: past the mask the copy keeps its
    /// own alpha. `size` and `mask`'s are widths and heights.
    pub fn recolour_masked(
        self,
        rgba: &mut [u8],
        size: (u32, u32),
        ((mask_w, mask_h), mask): ((u32, u32), &[u8]),
    ) -> bool {
        let mut dyed = rgba.to_vec();
        if !self.recolour_rgba(&mut dyed) {
            return false;
        }
        let texels = |bytes: u32| usize::try_from(bytes).unwrap_or(usize::MAX).max(1);
        let inside = texels(mask_w.min(size.0));
        let covers = mask
            .as_chunks::<4>()
            .0
            .chunks(texels(mask_w))
            .take(texels(mask_h));
        let mut masks = covers.map(|row| row.get(..inside).unwrap_or(row));
        let rows = rgba.as_chunks_mut::<4>().0.chunks_mut(texels(size.0));
        for (row, dyed) in rows.zip(dyed.as_chunks::<4>().0.chunks(texels(size.0))) {
            let mask = masks.next().unwrap_or_default();
            for (x, (px, dyed)) in row.iter_mut().zip(dyed).enumerate() {
                let cover = u32::from(mask.get(x).unwrap_or(dyed)[3]);
                for (own, dyed) in px.iter_mut().zip(dyed).take(3) {
                    let (own_part, dyed_part) = (
                        u32::from(*own).saturating_mul(255_u32.saturating_sub(cover)),
                        u32::from(*dyed).saturating_mul(cover),
                    );
                    let sum = own_part.saturating_add(dyed_part).saturating_add(127);
                    *own = u8::try_from(sum.div_euclid(255)).unwrap_or(u8::MAX);
                }
            }
        }
        true
    }
}

/// The item model create's placeholder threshold: a record whose flags word is
/// below it has no item geometry.
pub const COMPOSITE_ITEM_MIN_FLAGS: u32 = 0x0380_0000;
/// The record flags' profession field: `(rec[0] >> 18) & 0xf`.
const PROFESSION_SHIFT: u32 = 18;
const PROFESSION_MASK: u32 = 0xf;

/// What a ground item is drawn from: its item data and the controlled
/// character's sex.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct GroundItem {
    /// `ItemData.fileId`: a model file, or a composite record id.
    pub file_id: u32,
    /// `ItemData.flags`.
    pub flags: u32,
    /// The dye colour word.
    pub color: u16,
    /// The material id.
    pub material: u8,
    /// The controlled character's sex index (0 without one).
    pub sex: u8,
}

impl GroundItem {
    /// Its dye fields.
    #[must_use]
    pub const fn dye(&self) -> ItemDye {
        ItemDye {
            color: self.color,
            flags: self.flags,
            material: self.material,
        }
    }
}

/// The model [`ground_model`] picks.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum GroundModel {
    /// One model file.
    File(u32),
    /// A worn piece alone on the skeleton `appearance` resolves to.
    Piece {
        /// A bare appearance word: profession, race and sex.
        appearance: u32,
        /// The piece, dyed.
        piece: WornPiece,
    },
}

/// The item model create's choice; `None` where the client draws a
/// placeholder or nothing.
#[must_use]
pub fn ground_model(item: &GroundItem, data: Option<&CompositeData>) -> Option<GroundModel> {
    if item.flags & ITEM_FLAG_COMPOSITE == 0 {
        return (item.file_id != 0).then_some(GroundModel::File(item.file_id));
    }
    let rec = data?.item(item.file_id)?;
    if rec.flags < COMPOSITE_ITEM_MIN_FLAGS {
        return None;
    }
    if rec.ground_file_id != 0 {
        return Some(GroundModel::File(rec.ground_file_id));
    }
    let own = Sex::new(item.sex)?;
    let other = Sex::new(u8::from(item.sex == 0))?;
    let sex = [own, other]
        .into_iter()
        .find(|&s| rec.files(s).geometry != 0)?;
    let profession = u8::try_from((rec.flags >> PROFESSION_SHIFT) & PROFESSION_MASK).ok()?;
    // `Profession::new` below refuses a profession past the table; a table
    // not read gives chapter 0 (the core race).
    let chapter = eden_assets::composite::profession_chapter(usize::from(profession)).unwrap_or(0);
    let body = Appearance {
        face_style: 0,
        hair_colour: 0,
        hair_style: 0,
        profession: Profession::new(profession)?,
        race: Race::new(chapter.saturating_sub(1))?,
        height: 0,
        sex,
        skin_colour: 0,
    };
    Some(GroundModel::Piece {
        appearance: body.to_word().ok()?,
        piece: WornPiece {
            item_id: u16::try_from(item.file_id).ok()?,
            dye: Some(PieceDye {
                color: item.color,
                material: item.material,
            }),
        },
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_plain_item_is_its_model_file() {
        let item = GroundItem {
            file_id: 1234,
            flags: 0,
            color: 0,
            material: 0,
            sex: 0,
        };
        assert_eq!(ground_model(&item, None), Some(GroundModel::File(1234)));
        // A composite item needs the composite data.
        let piece = GroundItem {
            flags: ITEM_FLAG_COMPOSITE,
            ..item
        };
        assert_eq!(ground_model(&piece, None), None);
    }

    /// A ground item draws by its item id; a gadget whose model id is the
    /// same number does not take the item's kind (a def-4 model id is a bare
    /// item id). Fails if `frames_from` looks every row up by model id: the
    /// gadget draws as the item.
    #[test]
    fn a_ground_item_draws_by_item_id_and_only_as_an_item() {
        use crate::agent_model::{AgentKind, AgentKinds, frames_from};
        use crate::world::{AgentId, AgentKind as WorldKind, AgentSnapshot, WorldSnapshot};
        use eden_pathing::MapPoint;
        const ITEM: u32 = 0x185;
        let row = |id: u32, kind: WorldKind| AgentSnapshot {
            id: AgentId(id),
            model_id: ITEM,
            kind,
            flags: 0,
            point: MapPoint::new(0.0, 0.0, 0),
            z: Some(0.0),
            facing: 0.0,
            direction: [1.0, 0.0],
            velocity: [0.0; 2],
            moving: false,
            movement_animation: None,
            radius: 0.0,
        };
        let snapshot = WorldSnapshot {
            time_ms: 0,
            agents: vec![row(1, WorldKind::Item), row(2, WorldKind::Gadget(2))],
        };
        let kind = AgentKind::GroundItem(GroundItem {
            file_id: 1234,
            flags: 0,
            color: 0,
            material: 0,
            sex: 0,
        });
        let mut kinds = AgentKinds::default();
        kinds.insert_ground_item(ITEM, kind.clone());
        let (frames, skipped) = frames_from(&snapshot, &kinds);
        assert_eq!((frames.len(), skipped), (1, 1));
        assert_eq!((frames[0].agent_id, &frames[0].kind), (1, &kind));
    }

    /// Retail: composite record 660 (an armour
    /// piece, no word 11) is a piece on a skeleton for both sexes, and it
    /// loads with parts. Skips without `EDEN_GAME_DAT`.
    #[test]
    fn retail_armour_piece_loads_on_its_skeleton() {
        use crate::agent_model::{AgentKind, AgentModel};
        const PIECE: u32 = 660;
        let Some((source, _)) = super::super::survey::open() else {
            return;
        };
        for sex in [0, 1] {
            let item = GroundItem {
                file_id: PIECE,
                flags: ITEM_FLAG_COMPOSITE,
                color: 0,
                material: 0,
                sex,
            };
            let model =
                AgentModel::load(&source, &AgentKind::GroundItem(item)).expect("the piece loads");
            assert!(!model.is_empty(), "sex {sex}: no part");
        }
    }

    /// **AN ITEM'S DYE FOLLOWS ITS FLAGS' ENCODING BIT**
    /// (the colour identity test and the colour shift): the packed
    /// identity `0xE038` and the dye-mode `0` are no dye; a packed word is its
    /// shift; dye nibbles blend the palette. Fails if the encoding is taken
    /// from the material, as the worn path derives it (a ground item's flags
    /// carry the bit).
    #[test]
    fn an_items_dye_follows_its_flags_encoding_bit() {
        let dye = |color, flags, material| ItemDye {
            color,
            flags,
            material,
        };
        assert_eq!(ItemDye::NONE.shift(), None);
        assert_eq!(dye(0, ITEM_FLAG_DYE_NIBBLES, 3).shift(), None);
        assert_eq!(
            dye(0xE038, 0, 3).shift(),
            None,
            "packed, whatever the material"
        );
        assert_eq!(dye(0x1234, 0, 3).shift(), Some(unpack_shift(0x1234)));
        assert_eq!(
            dye(0x2, ITEM_FLAG_DYE_NIBBLES, 0).shift(),
            dye_color_shift(0x2, 0),
            "green nibble"
        );
        assert!(dye(0, 0, 0).shift().is_some(), "packed 0 is a real shift");
    }

    /// **A HELD ITEM'S DYE STAYS INSIDE ITS MASK**: the texels the mask
    /// leaves out keep their colour (a glow's black border stays black),
    /// half a mask is half a dye, the texture's own alpha stays, and past a
    /// smaller mask the texel's own alpha is the mask.
    ///
    /// Fails if the whole texture is dyed (`recolour_rgba`).
    #[test]
    fn a_held_items_dye_stays_inside_its_mask() {
        // Gray on material 3 lifts black: the Armory's undyed axe.
        let gray = ItemDye {
            color: 11,
            flags: ITEM_FLAG_DYE_NIBBLES,
            material: 3,
        };
        let black = [0, 0, 0, 77];
        let mut whole = black;
        assert!(gray.recolour_rgba(&mut whole));
        assert!(whole[..3].iter().all(|&c| c > 8), "{whole:?}: black stays");

        // Three texels by two, under a mask of two by one.
        let mut held = [[0, 0, 0, 77], [0, 0, 0, 77], [0, 0, 0, 0]]
            .as_flattened()
            .to_vec();
        held.extend([0, 0, 0, 255, 0, 0, 0, 0, 0, 0, 0, 255]);
        let mask = [255, 255, 255, 0, 255, 255, 255, 255];
        assert!(gray.recolour_masked(&mut held, (3, 2), ((2, 1), &mask)));
        let dyed = |alpha: u8| [whole[0], whole[1], whole[2], alpha];
        let want = [black, dyed(77), [0; 4], dyed(255), [0; 4], dyed(255)];
        assert_eq!(held.as_chunks::<4>().0, want);

        let mut half = black;
        assert!(gray.recolour_masked(&mut half, (1, 1), ((1, 1), &[0, 0, 0, 128])));
        assert!(
            half[0].abs_diff(whole[0].div_euclid(2)) <= 1,
            "{half:?} of {whole:?}"
        );
        let mut none = black;
        let undyed = ItemDye::NONE.recolour_masked(&mut none, (1, 1), ((1, 1), &[255; 4]));
        assert_eq!((undyed, none), (false, black));
    }

    /// Retail: the Chaos Axe's glow is black at its texture's border, so its
    /// card shows no edge undyed. The model names no dye mask, so Gray lifts
    /// that border too. Skips without `EDEN_GAME_DAT`.
    #[test]
    fn retail_an_undyed_glowing_axe_ends_in_black() {
        use crate::agent_model::{AgentKind, AgentModel};
        use crate::scene::geometry::SceneTexture;
        const CHAOS_AXE: u32 = 0x2_13b9;
        const GLOW: u32 = 136_119;
        let Some((source, _)) = super::super::survey::open() else {
            return;
        };
        let item = GroundItem {
            file_id: CHAOS_AXE,
            flags: 0,
            color: ItemDye::NONE.color,
            material: 0,
            sex: 0,
        };
        let axe = AgentModel::load(&source, &AgentKind::GroundItem(item)).expect("the axe loads");
        assert_eq!(axe.dye_mask(), None);
        let glow = SceneTexture::load(&source, GLOW).expect("the glow decodes");
        let (w, h) = (glow.width() as usize, glow.height() as usize);
        println!("{w}x{h}, blocks {:?}", glow.blocks().map(|(kind, _)| kind));
        let border = |pixels: &[u8]| {
            let texel = |x: usize, y: usize| pixels.as_chunks::<4>().0[y * w + x];
            let edge = (0..w)
                .flat_map(|x| [texel(x, 0), texel(x, h - 1)])
                .chain((0..h).flat_map(|y| [texel(0, y), texel(w - 1, y)]));
            edge.fold(([255; 4], [0; 4]), |(low, high): ([u8; 4], [u8; 4]), px| {
                (
                    std::array::from_fn(|i| low[i].min(px[i])),
                    std::array::from_fn(|i| high[i].max(px[i])),
                )
            })
        };
        let mut pixels = glow.pixels().to_vec();
        let undyed = border(&pixels);
        let gray = ItemDye {
            color: 11,
            flags: ITEM_FLAG_DYE_NIBBLES,
            material: 3,
        };
        assert!(gray.recolour_rgba(&mut pixels));
        let dyed = border(&pixels);
        println!("border undyed {undyed:?}, gray {dyed:?}");
        assert!(undyed.1[..3].iter().all(|&c| c <= 8), "{undyed:?}");
        assert!(dyed.0[..3].iter().all(|&c| c > 8), "{dyed:?}");
    }

    /// **A GROUND FLAG STANDS ON ITS ONE-FRAME POSE**
    /// (the item model create: sequence set `(model, 0x303e5306, 3)`):
    /// the flag item 94192's clip is `0x303e5306` at tick 10000, held. Fails if
    /// the one-frame clip is refused (no tick, the rest pose). Skips without
    /// `EDEN_GAME_DAT`.
    #[test]
    fn retail_a_ground_flag_holds_its_upright_pose() {
        use crate::agent_model::gadget::GadgetClock;
        use crate::agent_model::{AgentKind, AgentModel};
        const FLAG: u32 = 94_192;
        let Some((source, _)) = super::super::survey::open() else {
            return;
        };
        let item = GroundItem {
            file_id: FLAG,
            flags: 0,
            color: ItemDye::NONE.color,
            material: 0,
            sex: 0,
        };
        let model =
            AgentModel::load(&source, &AgentKind::GroundItem(item)).expect("the flag loads");
        let skeleton = model.skeleton().expect("a skeleton");
        let clock =
            GadgetClock::with_sequence(Some(&skeleton), GROUND_SEQUENCE, GROUND_SEQUENCE_FLAGS);
        assert_eq!(clock.tick(), Some(10_000), "held at the clip's one tick");
    }
}
