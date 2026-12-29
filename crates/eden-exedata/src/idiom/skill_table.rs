//! The four tables a skill description needs, located together.

//!
//! All four are ordinary [`super::find`] tables: one search of the image, then each name located
//! and validated exactly as `find` does it, with relocations refused (all four are flat
//! `.rdata`).
//!
//! Row lengths and columns are the decoder's business: this module hands back bytes and each
//! table's `(count, stride)`.

use crate::pe::PeImage;

use super::{Accessor, ConstTable, FindOptions, IdiomError, build, locate, scan_all};

/// The skill table's name.
pub const SKILL_TABLE: &str = "s_skill";
/// The energy table's name.
pub const ENERGY_TABLE: &str = "s_energyTable";
/// The attribute table's name.
pub const ATTRIB_TABLE: &str = "s_attrib";
/// The title table's name.
pub const TITLE_TABLE: &str = "s_titleClientData";

/// The four tables, borrowed from the caller's image buffer.
#[derive(Clone, Debug)]
pub struct SkillTables<'a> {
    /// The skill table.
    pub skill: ConstTable<'a>,
    /// The energy table.
    pub energy: ConstTable<'a>,
    /// The attribute table.
    pub attrib: ConstTable<'a>,
    /// The title table.
    pub title: ConstTable<'a>,
}

/// Locates all four tables in one search.
///
/// # Errors
///
/// The first table that [`super::find`] would refuse, with `find`'s error.
pub fn skill_tables<'a>(image: &PeImage<'a>) -> Result<SkillTables<'a>, IdiomError> {
    skill_tables_in(image, &scan_all(image))
}

/// [`skill_tables`] over a search already made of `image`.
pub(crate) fn skill_tables_in<'a>(
    image: &PeImage<'a>,
    all: &[Accessor<'a>],
) -> Result<SkillTables<'a>, IdiomError> {
    let one = |name: &str| -> Result<ConstTable<'a>, IdiomError> {
        let chosen = locate(all, name)?;
        let table = build(image, chosen, all, FindOptions::default());
        let failed = table.checks.failed_required();
        if failed > 0 {
            return Err(IdiomError::CheckFailed {
                name: name.to_owned(),
                base_va: table.base_va,
                failed,
                report: table.checks,
            });
        }
        Ok(table)
    };
    Ok(SkillTables {
        skill: one(SKILL_TABLE)?,
        energy: one(ENERGY_TABLE)?,
        attrib: one(ATTRIB_TABLE)?,
        title: one(TITLE_TABLE)?,
    })
}

#[cfg(test)]
mod tests;
