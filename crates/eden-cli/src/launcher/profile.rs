//! The profile is `eden_base::profile`. Its tests run here: they walk the whole
//! program's sources and start a portable profile the way `main` does.

pub(crate) use eden_base::profile::*;

#[cfg(test)]
mod tests;
