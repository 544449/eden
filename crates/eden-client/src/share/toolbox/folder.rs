//! `GWToolbox`'s folder, read (never written): the newer JSON files in
//! `<GWToolboxpp>/<computer>/configs/default`, the older `.ini` ones in
//! `<GWToolboxpp>/<computer>`; another config's folder holds both.
//!
//! **Bounds**: a file is read to [`MAX_FILE`] bytes ([`MAX_JSON`] for JSON,
//! the reader's own), at most [`MAX_MODULES`] module files; a larger one is
//! left out.

use std::collections::BTreeMap;
use std::io::Read as _;
use std::path::{Path, PathBuf};
use std::time::SystemTime;

use super::ini::Ini;
use super::lists;
use super::{ShareFile, Toolbox, Value, json, number};
use crate::maps::shapes;
use crate::qol::builds::{self, save};
use crate::qol::hotkeys;
use crate::qol::lists::ListId;

/// The folder's name in the user's Documents.
pub const NAME: &str = "GWToolboxpp";
/// The newer files' folder below the computer's.
const DEFAULT_CONFIG: [&str; 2] = ["configs", "default"];
/// The modules' files.
const MODULES: &str = "modules";
/// All sections in one file (before [`MODULES`]).
const WHOLE: &str = "GWToolbox.json";
/// All sections in the older file.
const OLD: &str = "GWToolbox.ini";
/// The most bytes read of one file.
const MAX_FILE: u64 = 4 << 20;
/// The most bytes read of one JSON file.
const MAX_JSON: u64 = json::MAX_INPUT as u64;
/// The most module files read.
const MAX_MODULES: usize = 512;
/// The most folders looked into for one with settings.
const MAX_FOLDERS: usize = 64;

/// The settings folder in one of `documents` (the user's Documents, wherever
/// they may be): this `computer`'s, else the one used last.
#[must_use]
pub fn find(documents: &[PathBuf], computer: Option<&str>) -> Option<PathBuf> {
    let roots: Vec<PathBuf> = documents.iter().map(|d| d.join(NAME)).collect();
    computer
        .into_iter()
        .flat_map(|c| roots.iter().map(move |r| r.join(c)))
        .find(|f| has_settings(f))
        .or_else(|| roots.iter().find_map(|r| newest(r)))
}

/// Whether `folder` is one of settings: newer ([`Dirs`]) or older files.
fn has_settings(folder: &Path) -> bool {
    Dirs::of(folder).is_some()
}

/// The folder below `root` whose settings were written last.
fn newest(root: &Path) -> Option<PathBuf> {
    std::fs::read_dir(root)
        .ok()?
        .take(MAX_FOLDERS)
        .filter_map(|e| Some(e.ok()?.path()))
        .filter_map(|f| Some((Dirs::of(&f)?.written(), f)))
        .max_by_key(|(at, _)| *at)
        .map(|(_, f)| f)
}

/// Where the newer and the older files of one config are.
struct Dirs {
    new: PathBuf,
    old: PathBuf,
}

impl Dirs {
    /// The files `folder` holds, itself or in its default config; the
    /// default config's own folder finds its older files too.
    fn of(folder: &Path) -> Option<Self> {
        let newer = |f: &Path| f.join(MODULES).is_dir() || f.join(WHOLE).is_file();
        let config = DEFAULT_CONFIG
            .iter()
            .fold(folder.to_owned(), |f, d| f.join(d));
        if newer(&config) {
            return Some(Self {
                new: config,
                old: folder.to_owned(),
            });
        }
        if !newer(folder) && !folder.join(OLD).is_file() {
            return None;
        }
        let suffix: PathBuf = DEFAULT_CONFIG.iter().collect();
        let old = if folder.ends_with(&suffix) {
            folder.ancestors().nth(DEFAULT_CONFIG.len())?
        } else {
            folder
        };
        Some(Self {
            new: folder.to_owned(),
            old: old.to_owned(),
        })
    }

    /// When the settings were last written.
    fn written(&self) -> SystemTime {
        [
            self.new.join(MODULES),
            self.new.join(WHOLE),
            self.old.join(OLD),
        ]
        .iter()
        .filter_map(|f| std::fs::metadata(f).ok()?.modified().ok())
        .max()
        .unwrap_or(SystemTime::UNIX_EPOCH)
    }

    /// A file both generations share: the newer folder's, else the older's.
    fn either(&self, name: &str) -> Option<String> {
        text(&self.new.join(name)).or_else(|| text(&self.old.join(name)))
    }
}

/// `path`'s text, at most [`MAX_FILE`] bytes.
fn text(path: &Path) -> Option<String> {
    capped(path, MAX_FILE)
}

/// `path`'s text when it is at most `cap` bytes; bytes that are no UTF-8
/// become the replacement character.
fn capped(path: &Path, cap: u64) -> Option<String> {
    let file = std::fs::File::open(path).ok()?;
    let mut bytes = Vec::new();
    file.take(cap.saturating_add(1))
        .read_to_end(&mut bytes)
        .ok()?;
    (u64::try_from(bytes.len()).ok()? <= cap).then(|| String::from_utf8_lossy(&bytes).into_owned())
}

/// `path` as JSON.
fn read_json(path: &Path) -> Option<Value> {
    json::parse(&capped(path, MAX_JSON)?).ok()
}

/// `path` as an `.ini`; an absent one is empty.
fn read_ini(path: &Path) -> Ini {
    text(path).map_or_default(|t| Ini::parse(&t))
}

/// The settings in `folder` (one [`find`] gave, or one the user picked: the
/// computer's folder, a config's, or the one above them); `None` when it holds
/// none.
#[must_use]
pub fn read(folder: &Path) -> Option<Toolbox> {
    let dirs = Dirs::of(folder).or_else(|| Dirs::of(&newest(folder)?))?;
    let mut out = Toolbox::default();
    read_sections(&mut out, &dirs);
    let old = read_ini(&dirs.old.join(OLD));
    out.fill_from(&old);
    if !matches!(out.get("Health", "thresholds"), Some(Value::Array(_))) {
        let ini = read_ini(&dirs.old.join("HealthThreshold.ini"));
        out.sections
            .entry("Health".to_owned())
            .or_default()
            .insert("thresholds".to_owned(), lists::thresholds_of(&ini));
    }
    read_hotkeys(&mut out, &dirs, &old);
    read_files(&mut out, &dirs);
    for (name, id) in [
        ("FilterByContent.txt", ListId::ChatWords),
        ("FilterByContent_regex.txt", ListId::ChatPatterns),
        ("FilterByAuthor.txt", ListId::ChatAuthors),
        ("AlertKeywords.txt", ListId::TradeAlerts),
    ] {
        if let Some(text) = dirs.either(name) {
            out.lists.push((id, lists::lines(&text)));
        }
    }
    read_places(&mut out, &dirs);
    Some(out)
}

/// The newer files' sections: a file each, or all in one.
fn read_sections(out: &mut Toolbox, dirs: &Dirs) {
    let mut add = |name: String, value: Value| {
        if let Value::Object(keys) = value {
            // A section's file is its name without what no file name may hold.
            let name = if name == "gModuModTexmod" {
                "gMod/uMod/Texmod".to_owned()
            } else {
                name
            };
            out.sections.entry(name).or_default().extend(keys);
        }
    };
    let modules = std::fs::read_dir(dirs.new.join(MODULES));
    if let Ok(files) = modules {
        for path in files.take(MAX_MODULES).filter_map(|e| Some(e.ok()?.path())) {
            if path.extension().is_some_and(|x| x == "json")
                && let Some(name) = path.file_stem().and_then(|n| n.to_str())
                && let Some(value) = read_json(&path)
            {
                add(name.to_owned(), value);
            }
        }
    } else if let Some(Value::Object(sections)) = read_json(&dirs.new.join(WHOLE)) {
        for (name, value) in sections {
            add(name, value);
        }
    }
}

/// The hotkeys, through Eden's own reader of their sections.
fn read_hotkeys(out: &mut Toolbox, dirs: &Dirs, old: &Ini) {
    let text = if let Some(Value::Array(entries)) = out.get("Hotkeys", "hotkeys") {
        lists::hotkey_sections(entries)
    } else {
        let own = lists::hotkey_text(&read_ini(&dirs.old.join("Hotkeys.ini")));
        if own.is_empty() {
            lists::hotkey_text(old)
        } else {
            own
        }
    };
    let (keys, notes) = hotkeys::decode(&text);
    if !keys.is_empty() {
        out.hotkeys = Some((hotkeys::encode(&keys), notes.len()));
    }
}

/// The builds, the hero builds and the markers; a file without any says
/// nothing (it would empty Eden's).
fn read_files(out: &mut Toolbox, dirs: &Dirs) {
    let newer = |name: &str| {
        let path = dirs.new.join(name);
        path.is_file().then(|| capped(&path, MAX_JSON))
    };
    let (teams, orders) = match newer("builds.json") {
        Some(text) => {
            let text = text.unwrap_or_default();
            (
                builds::parse_builds(&text).unwrap_or_default(),
                save::parse_preferred(&text).unwrap_or_default(),
            )
        }
        None => lists::builds_of(&read_ini(&dirs.old.join("builds.ini"))),
    };
    if !teams.is_empty() {
        let text = save::builds_json(&orders, &teams);
        out.files.push((ShareFile::Builds, text));
    }
    let orders = orders.into_iter().map(|code| vec![code]).collect();
    out.lists.push((ListId::PreferredSkillOrders, orders));
    let (teams, groups) = match newer("herobuilds.json") {
        Some(text) => {
            let text = text.unwrap_or_default();
            (
                builds::parse_hero_builds(&text).unwrap_or_default(),
                save::parse_groups(&text).unwrap_or_default(),
            )
        }
        None => lists::hero_builds_of(&read_ini(&dirs.old.join("herobuilds.ini"))),
    };
    if !teams.is_empty() {
        let text = save::hero_builds_json(&teams, &groups);
        out.files.push((ShareFile::HeroBuilds, text));
    }
    let markers = match newer("Markers.json") {
        Some(text) => text.and_then(|t| shapes::parse(&t).ok()).and_then(|s| {
            let any = !(s.lines.is_empty() && s.markers.is_empty() && s.polygons.is_empty());
            any.then(|| shapes::to_json(&s))
        }),
        None => lists::markers_of(&read_ini(&dirs.old.join("Markers.ini"))),
    };
    if let Some(text) = markers {
        out.files.push((ShareFile::Markers, text));
    }
}

/// The windows' places: the layout file's `[Window][<name>]` sections, over
/// them the place a module keeps itself (`normal_pos`, `normal_size`).
fn read_places(out: &mut Toolbox, dirs: &Dirs) {
    let mut places: BTreeMap<String, [u32; 4]> = BTreeMap::new();
    let pair = |v: Option<&str>| {
        let (a, b) = v?.split_once(',')?;
        Some([px(a.trim().parse().ok()?)?, px(b.trim().parse().ok()?)?])
    };
    if let Some(text) = dirs.either("interface.ini") {
        for (name, keys) in Ini::parse(&text).sections() {
            if let Some(window) = name.strip_prefix("Window][")
                && let Some([x, y]) = pair(keys.get("Pos"))
                && let Some([w, h]) = pair(keys.get("Size"))
            {
                places.insert(window.to_owned(), [x, y, w, h]);
            }
        }
    }
    let two = |v: Option<&Value>| match v?.items() {
        [a, b] => Some([px(number(a)?)?, px(number(b)?)?]),
        _ => None,
    };
    for (section, keys) in &out.sections {
        if let Some([x, y]) = two(keys.get("normal_pos"))
            && let Some([w, h]) = two(keys.get("normal_size"))
        {
            places.insert(section.clone(), [x, y, w, h]);
        }
    }
    out.places = places;
}

/// A place's number in whole px; `None` for one off the screen's top or left.
#[allow(
    clippy::cast_possible_truncation,
    clippy::cast_sign_loss,
    reason = "inside the layout file's own bound"
)]
fn px(v: f64) -> Option<u32> {
    let v = v.round();
    (0.0..=f64::from(crate::options::PLACE_MAX_PX))
        .contains(&v)
        .then_some(v as u32)
}
