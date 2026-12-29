//! The map list: the maps a retail archive holds, their names, and ordering
//! and filtering what it holds.
//!
//! # The list is read from the archive at run time
//!
//! No client assets in the repository. The map list —
//! every file id, its second id and its declared grid — is client data, so it
//! is **not checked in**: when the explorer is given a retail archive
//! (`EDEN_GAME_DAT`), `explorer::sweep` runs the map predicate
//! (`eden_assets::map::sweep`, walked by `eden_client::map_content::sweep`) on a worker
//! thread and [`Catalog::merge`] makes its result the list. The result is
//! cached in `<profile>/cache/map-sweep.tsv`, keyed by the archive's size,
//! used MFT slot count and modification time.
//!
//! Without an archive (a fresh profile, a container-only install) the same
//! sweep reads Eden's container instead, cached in `map-sweep-container.tsv`
//! beside it. Until a sweep answers, and when none can, the list is the map
//! files the profile's `map-files.tsv` names ([`Catalog::from_table`]), with
//! no grid size.
//!
//! # The names come from the game itself
//!
//! The client holds no static map file -> mission table: the server names the
//! file. Eden records each pair it sees (`eden_client::map_content::files`,
//! `<profile>/cache/map-files.tsv`: the `409`/`405` load, `420`, and the mission
//! manifests the sweep asks for), so a map's name is **that table's map ids ->
//! each mission's `name_id` (`eden_client::ui_missions`) -> the string tables**
//! (`explorer::names`), joined with `" / "` when one file hosts several missions
//! (an outpost and the zone around it). **A map with no pair shows its file id**
//! — the number, yes; a word, never.
//!
//! **Fallback: Kryta's pairs** (`eden_client::map_content::files::KRYTA_TABLE`,
//! map id and file id only). Where the profile's cache has no pair for a map
//! id, Kryta's is used; a cache pair always wins.
//!
//! Eden-original. No name table is checked in; Kryta's id pairs are.

use std::collections::BTreeMap;

use eden_client::map_content::files::MapFiles;

use super::names::MapName;

/// One map, as the list shows it.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) struct MapEntry {
    /// The archive file id the explorer loads: the lowest of the ids naming
    /// this payload.
    pub(crate) file_id: u32,
    /// The second directory id naming the same bytes, where there is one.
    ///
    /// **Almost every retail map has one.** A server-sent file id may be either;
    /// [`Catalog::merge`] names a map by whichever the table holds. `None`
    /// before a sweep.
    pub(crate) alt_file_id: Option<u32>,
    /// The `Terrain` chunk's declared grid width in cells, or `0` if the
    /// sweep could not decode one (or there was no sweep).
    pub(crate) cells_x: u32,
    /// The `Terrain` chunk's declared grid height in cells, or `0`.
    pub(crate) cells_y: u32,
    /// Every name the game gives this file, joined with `" / "`, or empty.
    pub(crate) name: String,
}

impl MapEntry {
    /// Whether the map has a name.
    #[must_use]
    pub(crate) fn has_name(&self) -> bool {
        !self.name.is_empty()
    }

    /// Cells in the declared grid, saturating. `0` when none decoded.
    #[must_use]
    pub(crate) const fn area(&self) -> u64 {
        (self.cells_x as u64).saturating_mul(self.cells_y as u64)
    }
}

/// How [`Catalog::view`] orders the list.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub(crate) enum Order {
    /// By name, then by file id. **Unnamed rows sort last**, among themselves
    /// by file id.
    #[default]
    Name,
    /// By file id, ascending. The order the archive itself is in.
    FileId,
    /// By declared grid area, largest first, then by file id.
    Cells,
}

impl Order {
    /// Every ordering, for a picker to iterate.
    pub(crate) const ALL: [Self; 3] = [Self::Name, Self::FileId, Self::Cells];

    /// A short word for a button.
    #[must_use]
    pub(crate) const fn as_str(self) -> &'static str {
        match self {
            Self::Name => "name",
            Self::FileId => "file id",
            Self::Cells => "size",
        }
    }
}

/// One swept map, as [`Catalog::merge`] takes it: the archive's own row.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) struct ArchiveMap {
    /// The lowest id naming the payload.
    pub(crate) file_id: u32,
    /// The second, where there is one.
    pub(crate) alt_file_id: Option<u32>,
    /// The declared grid width, or `0`.
    pub(crate) cells_x: u32,
    /// The declared grid height, or `0`.
    pub(crate) cells_y: u32,
}

/// The map list.
#[derive(Debug, Clone, Default)]
pub(crate) struct Catalog {
    entries: Vec<MapEntry>,
    /// Lines of the profile's `map-files.tsv` that did not parse.
    malformed: usize,
    /// The resolved names, by server file id ([`Catalog::set_names`]).
    names: BTreeMap<u32, MapName>,
}

impl Catalog {
    /// The list before a sweep: one row per map file `table` names, unnamed
    /// until [`Self::set_names`].
    #[must_use]
    pub(crate) fn from_table(table: &MapFiles) -> Self {
        let mut files: Vec<u32> = table.rows().map(|r| r.file_id).collect();
        files.sort_unstable();
        files.dedup();
        Self {
            entries: files
                .into_iter()
                .map(|file_id| MapEntry {
                    file_id,
                    alt_file_id: None,
                    cells_x: 0,
                    cells_y: 0,
                    name: String::new(),
                })
                .collect(),
            malformed: table.malformed(),
            names: BTreeMap::new(),
        }
    }

    /// The profile's table, then Kryta's fallback ([`Self::from_table`]).
    #[must_use]
    pub(crate) fn from_profile() -> Self {
        let dir = crate::launcher::profile::data_file(eden_client::setup::import::CACHE_DIR);
        Self::from_table(&MapFiles::cached_then_kryta(dir.as_deref()))
    }

    /// Makes an archive's own map list the list. Returns how many named file
    /// ids name no map in this archive.
    ///
    /// **An empty `swept` changes nothing**: an archive with no maps at all is
    /// a failed sweep, and merging it would empty the list.
    pub(crate) fn merge(&mut self, swept: &[ArchiveMap]) -> usize {
        if swept.is_empty() {
            return 0;
        }
        self.entries = swept
            .iter()
            .map(|map| MapEntry {
                file_id: map.file_id,
                alt_file_id: map.alt_file_id,
                cells_x: map.cells_x,
                cells_y: map.cells_y,
                name: String::new(),
            })
            .collect();
        self.apply_names()
    }

    /// The names `explorer::names` resolved, by server file id; returns as
    /// [`Self::merge`].
    pub(crate) fn set_names(&mut self, names: Vec<MapName>) -> usize {
        self.names = names
            .into_iter()
            .filter(|n| !n.name.is_empty())
            .map(|n| (n.file_id, n))
            .collect();
        self.apply_names()
    }

    /// Names every entry by its first id, else its second.
    fn apply_names(&mut self) -> usize {
        let mut used = std::collections::BTreeSet::new();
        for entry in &mut self.entries {
            let named = std::iter::once(entry.file_id)
                .chain(entry.alt_file_id)
                .find_map(|id| self.names.get(&id).map(|name| (id, name)));
            entry.name = named.map_or_else(String::new, |(id, name)| {
                used.insert(id);
                name.name.clone()
            });
        }
        self.names.len().saturating_sub(used.len())
    }

    /// Every map in the list, in file order.
    #[must_use]
    pub(crate) fn entries(&self) -> &[MapEntry] {
        &self.entries
    }

    /// How many maps the list holds.
    #[must_use]
    pub(crate) fn len(&self) -> usize {
        self.entries.len()
    }

    /// Whether the list holds nothing at all.
    #[cfg(test)]
    #[must_use]
    pub(crate) fn is_empty(&self) -> bool {
        self.entries.is_empty()
    }

    /// How many of them carry a name.
    #[must_use]
    pub(crate) fn named(&self) -> usize {
        self.entries.iter().filter(|e| e.has_name()).count()
    }

    /// How many `map-files.tsv` lines were not well-formed rows.
    #[must_use]
    pub(crate) const fn malformed(&self) -> usize {
        self.malformed
    }

    /// Indices into [`Catalog::entries`], ordered, optionally named-only.
    ///
    /// **Every order is total and breaks ties on `file_id`**, which is unique
    /// by construction, so two maps sharing a name keep their places.
    #[must_use]
    pub(crate) fn view(&self, order: Order, named_only: bool) -> Vec<usize> {
        let mut view: Vec<usize> = (0..self.entries.len())
            .filter(|index| !named_only || self.entries.get(*index).is_some_and(MapEntry::has_name))
            .collect();

        view.sort_by(|a, b| {
            let (Some(left), Some(right)) = (self.entries.get(*a), self.entries.get(*b)) else {
                return a.cmp(b);
            };
            match order {
                Order::Name => (
                    !left.has_name(),
                    left.name.to_ascii_lowercase(),
                    left.file_id,
                )
                    .cmp(&(
                        !right.has_name(),
                        right.name.to_ascii_lowercase(),
                        right.file_id,
                    )),
                Order::FileId => left.file_id.cmp(&right.file_id),
                Order::Cells => right
                    .area()
                    .cmp(&left.area())
                    .then(left.file_id.cmp(&right.file_id)),
            }
        });
        view
    }
}

#[cfg(test)]
mod tests {
    use eden_client::map_content::files::{MapFile, MapFiles, Source};

    use super::{ArchiveMap, Catalog, MapName, Order};

    fn name(file_id: u32, name: &str) -> MapName {
        MapName {
            file_id,
            name: name.to_owned(),
        }
    }

    fn archive(file_id: u32, alt_file_id: Option<u32>, cells: (u32, u32)) -> ArchiveMap {
        ArchiveMap {
            file_id,
            alt_file_id,
            cells_x: cells.0,
            cells_y: cells.1,
        }
    }

    fn names() -> Vec<MapName> {
        vec![
            name(14_936, "Diessa Lowlands / Grendich Courthouse"),
            name(10_682, "Riverside Province"),
            name(380_799, "Keyed On The Second Id"),
            name(100, ""),
        ]
    }

    /// The table's files are the list before a sweep, one row per file.
    #[test]
    fn the_start_list_is_the_tables_files() {
        let mut table = MapFiles::parse("4\t127484\tload\t1\n171\t127484\tmanifest\t1\nbad\n");
        table.insert(MapFile {
            map_id: 220,
            file_id: 157_179,
            source: Source::LoadMap,
            build: 1,
        });
        let catalog = Catalog::from_table(&table);
        let ids: Vec<u32> = catalog.entries().iter().map(|e| e.file_id).collect();
        assert_eq!(ids, vec![127_484, 157_179]);
        assert_eq!(catalog.named(), 0);
        assert_eq!(catalog.malformed(), 1);
        assert!(Catalog::from_table(&MapFiles::default()).is_empty());
    }

    /// A merge that invents a name for an unpaired map, names only by the first
    /// id, or empties the list on an empty sweep; names that arrive before or
    /// after the sweep give the same list.
    #[test]
    fn names_land_on_either_id_and_an_unpaired_map_has_none() {
        let swept = [
            archive(14_936, Some(380_720), (64, 32)),
            archive(12_000, Some(380_799), (64, 32)),
            archive(555, None, (64, 32)),
        ];
        let mut a = Catalog::default();
        a.merge(&swept);
        assert_eq!(a.set_names(names()), 1, "10682 names nothing here");
        let mut b = Catalog::default();
        b.set_names(names());
        assert_eq!(b.merge(&swept), 1);
        for catalog in [&a, &b] {
            let rows: Vec<(u32, &str)> = catalog
                .entries()
                .iter()
                .map(|e| (e.file_id, e.name.as_str()))
                .collect();
            assert_eq!(
                rows,
                vec![
                    (14_936, "Diessa Lowlands / Grendich Courthouse"),
                    (12_000, "Keyed On The Second Id"),
                    (555, ""),
                ]
            );
        }
        let len = a.len();
        assert_eq!(a.merge(&[]), 0);
        assert_eq!(a.len(), len, "an empty sweep changes nothing");
    }

    #[test]
    fn every_order_is_total_and_puts_the_unnamed_rows_last() {
        let mut catalog = Catalog::default();
        catalog.merge(&[
            archive(14_936, Some(380_720), (576, 448)),
            archive(14_040, None, (256, 256)),
            archive(10_682, Some(380_764), (768, 384)),
            archive(99, Some(100), (0, 0)),
        ]);
        catalog.set_names(vec![
            name(14_936, "Diessa"),
            name(10_682, "Riverside"),
            name(100, "No Terrain"),
        ]);
        let ids = |order| -> Vec<u32> {
            catalog
                .view(order, false)
                .into_iter()
                .filter_map(|i| catalog.entries().get(i).map(|e| e.file_id))
                .collect()
        };
        assert_eq!(ids(Order::Name), vec![14_936, 99, 10_682, 14_040]);
        assert_eq!(ids(Order::FileId), vec![99, 10_682, 14_040, 14_936]);
        assert_eq!(ids(Order::Cells), vec![10_682, 14_936, 14_040, 99]);
        assert_eq!(catalog.view(Order::FileId, true).len(), 3);
        assert_eq!(catalog.len(), 4, "the filter removes nothing");
    }
}
