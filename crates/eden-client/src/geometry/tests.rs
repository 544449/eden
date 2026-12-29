#![allow(
    clippy::arithmetic_side_effects,
    clippy::indexing_slicing,
    clippy::cast_possible_truncation,
    clippy::float_cmp,
    clippy::integer_division,
    clippy::type_complexity,
    reason = "test scaffolding sizes synthetic fixtures from literal counts, and                   compares coordinates this module itself wrote byte for byte. The                   division is `encode_file_id`'s, which inverts the client's own                   `n0 + n1 * 0xff00` id arithmetic and is exact by construction"
)]

mod blend;
mod character;
mod dye;
mod failures;
mod fixtures;
mod retail;
mod runtime_form;
mod texture_mapping;

pub(crate) use dye::atex_dxt1;
pub(crate) use fixtures::{
    FakeSource, model_file, model_file_with_base_textures, model_file_with_cloud,
    model_file_with_layers,
};
