//! The map explorer's catalogue: every retail map, by name and file id.
//!
//! **The explorer itself is the map viewer's list** (`map_view`), opened on
//! the list with no map loaded by `EDEN_MAP=list`. The old explorer -- a button
//! on the egui pregame and a CPU relief / offscreen textured picture of the
//! chosen map (`relief`, `textured`) -- was removed with that pregame: the
//! map explorer shows only the map list. The
//! catalogue stays at this path because the viewer's list names it.
//!
//! [`catalog`] carries the design: **the map list is read from the retail
//! archive at run time** ([`sweep`], cached per archive; no client assets
//! in the repo), and **the names are the game's
//! own** ([`names`]: the server-sent map file pairs Eden records, each
//! mission's `name_id`, the string tables). Nothing is checked in.

pub(crate) mod catalog;
pub(crate) mod names;
pub(crate) mod sweep;
