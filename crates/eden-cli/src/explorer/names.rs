//! A map file's name: the profile's map-files table's map ids for the file
//! (`eden_client::map_content::files`), each mission's `name_id`
//! (`eden_client::ui_missions`), and the string tables
//! (`eden_client::ui_strings`). See `catalog`'s module docs.
//!
//! Eden-original.

use std::collections::BTreeMap;
use std::path::Path;
use std::time::{Duration, Instant};

use eden_client::map_content::files::MapFiles;
use eden_client::ui_art::RunContent;
use eden_client::ui_missions::MissionNames;
use eden_client::ui_strings::{Language, StringKey, StringService, UiText};

/// One file's name.
#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) struct MapName {
    /// The server's map file id.
    pub(crate) file_id: u32,
    /// Its missions' names, joined with `" / "`.
    pub(crate) name: String,
}

/// How long the string tables may take to answer every request.
const RESOLVE_DEADLINE: Duration = Duration::from_secs(30);

/// `(file id, name)` for every file `table` pairs, names of one file's
/// missions joined with `" / "` in map id order. A mission with no row, no
/// name id or no text adds nothing; a file none of whose missions resolve
/// is left out (the list shows its id).
#[must_use]
pub(crate) fn resolve(
    table: &MapFiles,
    missions: &MissionNames,
    text: &mut dyn FnMut(&[u32]) -> BTreeMap<u32, String>,
) -> Vec<MapName> {
    let ids: Vec<u32> = table
        .rows()
        .filter_map(|r| missions.name_id(r.map_id))
        .collect();
    let texts = text(&ids);
    let mut by_file: BTreeMap<u32, Vec<String>> = BTreeMap::new();
    for row in table.rows() {
        if let Some(name) = missions
            .name_id(row.map_id)
            .and_then(|id| texts.get(&id))
            .filter(|n| !n.is_empty())
        {
            let names = by_file.entry(row.file_id).or_default();
            if !names.contains(name) {
                names.push(name.clone());
            }
        }
    }
    by_file
        .into_iter()
        .map(|(file_id, names)| MapName {
            file_id,
            name: names.join(" / "),
        })
        .collect()
}

/// [`resolve`] against the archive at `game_dat` and its executable.
pub(crate) fn resolve_from(game_dat: &Path, table: &MapFiles) -> Vec<MapName> {
    if table.is_empty() {
        return Vec::new();
    }
    let exe = crate::ui_demo::game_exe(game_dat);
    let Ok(missions) = MissionNames::open(&exe) else {
        crate::report(&format_args!("map names: the mission table did not read"));
        return Vec::new();
    };
    let Ok(mut strings) = StringService::open(game_dat, &exe, Language::ENGLISH) else {
        crate::report(&format_args!("map names: the string tables did not open"));
        return Vec::new();
    };
    resolve(table, &missions, &mut |ids| fetch(&mut strings, ids))
}

/// Requests every id and waits for the answers, at most [`RESOLVE_DEADLINE`].
pub(crate) fn fetch(strings: &mut StringService, ids: &[u32]) -> BTreeMap<u32, String> {
    let mut want: std::collections::BTreeSet<u32> = ids.iter().copied().collect();
    for &id in &want {
        strings.request(StringKey::Id(id));
    }
    let mut out = BTreeMap::new();
    let started = Instant::now();
    while !want.is_empty() && started.elapsed() < RESOLVE_DEADLINE {
        for landed in strings.poll() {
            if let StringKey::Id(id) = landed.key
                && want.remove(&id)
                && let Ok(text) = landed.result
            {
                out.insert(id, plain(&text));
            }
        }
        std::thread::sleep(Duration::from_millis(2));
    }
    out
}

fn plain(text: &UiText) -> String {
    text.rich()
        .runs
        .iter()
        .filter_map(|r| match &r.content {
            RunContent::Text(c) => Some(c.iter().collect::<String>()),
            RunContent::Slot(_) => None,
        })
        .collect()
}

#[cfg(test)]
mod tests {
    use std::collections::BTreeMap;

    use eden_client::map_content::files::MapFiles;
    use eden_client::ui_missions::MissionNames;

    use super::{MapName, resolve};

    /// One `0x7c` row per mission, `name_id` at `+0x74`.
    fn missions(name_ids: &[u32]) -> MissionNames {
        let mut bytes = Vec::new();
        for &id in name_ids {
            let mut row = [0u8; 0x7c];
            if let Some(slot) = row.get_mut(0x74..0x78) {
                slot.copy_from_slice(&id.to_le_bytes());
            }
            bytes.extend_from_slice(&row);
        }
        MissionNames::from_rows(&bytes).expect("rows")
    }

    /// A join on the wrong column, one name per file only (an outpost and its
    /// zone share a file), or a made-up name for an id with no text.
    #[test]
    fn a_files_names_are_its_missions_names_in_order() {
        let table = MapFiles::parse(
            "0\t500\tload\t1\n1\t500\tmanifest\t1\n2\t600\tload\t1\n3\t700\tload\t1\n9\t800\tload\t1\n",
        );
        let missions = missions(&[0x10, 0x11, 0x12, 0x13]);
        let mut text = |ids: &[u32]| -> BTreeMap<u32, String> {
            assert!(ids.contains(&0x10));
            [(0x10, "Outpost"), (0x11, "Zone"), (0x12, "Lion's Arch")]
                .into_iter()
                .map(|(id, t)| (id, t.to_owned()))
                .collect()
        };
        let got: Vec<(u32, String)> = resolve(&table, &missions, &mut text)
            .into_iter()
            .map(|n| (n.file_id, n.name))
            .collect();
        assert_eq!(
            got,
            vec![
                (500, "Outpost / Zone".to_owned()),
                (600, "Lion's Arch".to_owned()),
            ],
            "700 has no text, 800's mission no row"
        );
    }

    /// A file named only through Kryta's rows is marked; one wire row on
    /// the file clears the mark.
    #[test]
    fn a_name_from_kryta_alone_is_marked() {
        let wire = MapFiles::parse("1\t500\tload\t1\n");
        let table = wire.with_fallback(&MapFiles::parse_kryta("0\t500\n2\t600\n"));
        let missions = missions(&[0x10, 0x11, 0x12]);
        let mut text = |_: &[u32]| -> BTreeMap<u32, String> {
            [(0x10, "A"), (0x11, "B"), (0x12, "C")]
                .into_iter()
                .map(|(id, t)| (id, t.to_owned()))
                .collect()
        };
        let got = resolve(&table, &missions, &mut text);
        assert_eq!(
            got,
            vec![
                MapName {
                    file_id: 500,
                    name: "B".to_owned(),
                },
                MapName {
                    file_id: 600,
                    name: "C".to_owned(),
                },
            ],
            "map 0 is not a Kryta map id (zero is skipped); 500 is the wire's"
        );
    }
}
