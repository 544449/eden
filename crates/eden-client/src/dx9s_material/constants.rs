//! Which pixel-shader constant registers a pass's named constants fill, and
//! where each value comes from.
//!
//! A `SHAD` constant's word is `start register | register count << 16`. Its
//! name decides the source: a name starting `"gr"` that is one of
//! [`ENGINE_CONSTANTS`] is an ENGINE constant, filled by the engine; any other
//! name is MATERIAL-local, and its value comes per draw from the model's
//! constant array, then the device array, else `(0, 0, 0, 0)`. The names are the
//! ones the archive's shader constant sections use; the ids are Eden's own index
//! into the list.

/// The engine constants' names; a name's id is its index here (Eden's own
/// order).
pub const ENGINE_CONSTANTS: [&str; 55] = [
    // Transforms.
    "grProjection",
    "grView",
    "grViewProj",
    "grWorld",
    "grWorldView",
    "grWorldViewProj",
    // Lights.
    "grLightCount",
    "grLightAmbient",
    "grLightDirDiffuse0",
    "grLightDirDiffuse1",
    "grLightDirDiffuse2",
    "grLightDirDiffuse3",
    "grLightDirDiffuse4",
    "grLightDirDiffuse5",
    "grLightDirDiffuse6",
    "grLightDirDiffuse7",
    "grLightDirDir0",
    "grLightDirDir1",
    "grLightDirDir2",
    "grLightDirDir3",
    "grLightDirDir4",
    "grLightDirDir5",
    "grLightDirDir6",
    "grLightDirDir7",
    "grLightPtDiffuse0",
    "grLightPtDiffuse1",
    "grLightPtDiffuse2",
    "grLightPtDiffuse3",
    "grLightPtDiffuse4",
    "grLightPtDiffuse5",
    "grLightPtDiffuse6",
    "grLightPtDiffuse7",
    "grLightPtPos0",
    "grLightPtPos1",
    "grLightPtPos2",
    "grLightPtPos3",
    "grLightPtPos4",
    "grLightPtPos5",
    "grLightPtPos6",
    "grLightPtPos7",
    // Texture transforms.
    "grTexTrans0",
    "grTexTrans1",
    "grTexTrans2",
    "grTexTrans3",
    "grTexTrans4",
    "grTexTrans5",
    "grTexTrans6",
    "grTexTrans7",
    // The rest.
    "grCameraPosition",
    "grModelColor",
    "grTime",
    "grHazeColor",
    "grHazeHeight",
    "grHazeParams",
    "grBones",
];

/// `grLightDirDiffuse0`'s id: directional light 0's diffuse colour.
pub const GR_LIGHT_DIR_DIFFUSE0: u8 = id_of("grLightDirDiffuse0");
/// `grModelColor`'s id: the draw's model colour.
pub const GR_MODEL_COLOR: u8 = id_of("grModelColor");

/// `name`'s index in [`ENGINE_CONSTANTS`], at compile time; a name not in
/// the list fails the build.
#[allow(
    clippy::panic,
    reason = "const evaluation: an unknown name fails the build"
)]
const fn id_of(name: &str) -> u8 {
    let mut rest: &[&str] = &ENGINE_CONSTANTS;
    let mut id: u8 = 0;
    while let [first, tail @ ..] = rest {
        if same_bytes(first.as_bytes(), name.as_bytes()) {
            return id;
        }
        rest = tail;
        id = id.wrapping_add(1);
    }
    panic!("not an engine constant");
}

/// Byte equality in a `const fn`.
const fn same_bytes(mut a: &[u8], mut b: &[u8]) -> bool {
    loop {
        match (a, b) {
            ([], []) => return true,
            ([x, a_tail @ ..], [y, b_tail @ ..]) if *x == *y => {
                a = a_tail;
                b = b_tail;
            }
            _ => return false,
        }
    }
}

/// The prefix every engine constant's name has.
const ENGINE_PREFIX: &str = "gr";
/// A constant word's register count, in its high half.
const COUNT_SHIFT: u32 = 16;
const REGISTER_MASK: u32 = 0xFFFF;

/// Where a named constant's value comes from.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum ConstantSource {
    /// An engine constant: its common-constant id ([`ENGINE_CONSTANTS`]).
    Engine(u8),
    /// A material-local constant, by name: the model's per-draw value, else
    /// the device's, else zero.
    Material(String),
}

/// One named constant's registers.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ConstantBinding {
    /// The first register, `c#`.
    pub register: u16,
    /// How many registers it fills.
    pub count: u16,
    /// Where its value comes from.
    pub source: ConstantSource,
}

/// The engine id for `name`, as the client resolves it.
#[must_use]
pub fn engine_id(name: &str) -> Option<u8> {
    if !name.starts_with(ENGINE_PREFIX) {
        return None;
    }
    ENGINE_CONSTANTS
        .iter()
        .position(|&n| n == name)
        .and_then(|id| u8::try_from(id).ok())
}

/// The bindings of a program's `(name, word)` constant table.
#[must_use]
pub fn bindings(constants: &[(String, u32)]) -> Vec<ConstantBinding> {
    constants
        .iter()
        .map(|(name, word)| ConstantBinding {
            register: u16::try_from(word & REGISTER_MASK).unwrap_or(u16::MAX),
            count: u16::try_from(word >> COUNT_SHIFT).unwrap_or(u16::MAX),
            source: engine_id(name).map_or_else(
                || ConstantSource::Material(name.clone()),
                ConstantSource::Engine,
            ),
        })
        .collect()
}

#[cfg(test)]
mod tests;
