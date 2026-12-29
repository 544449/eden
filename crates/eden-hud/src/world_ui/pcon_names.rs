//! The refill-only consumables' names from the game: each item of a refiller's
//! model the inventory feed sees (inventory, storage, a merchant's or trader's
//! list, a drop) has its own coded name decoded in the UI's language once, kept
//! in the profile's [`eden_client::pcons::live_names::FILE_NAME`], and shown by
//! the Options pcons list in place of Eden's table line
//! (`eden_ui::game::Strings`' `set_eden_name`). The items' model files are kept
//! with them, for the Pcons window's refiller icons ([`PconNames::file`]).
//!
//! Eden-original glue; the cache is `eden_client::pcons::live_names`'.

use eden_client::pcons::live_names::{FILE_NAME, LiveNames, MAX_LINES, MAX_NAME_CHARS};
use eden_client::ui_strings::StringService;
use eden_ui::game::Resources;

use super::WorldUi;

/// The largest names file read: every line at its longest.
const MAX_FILE_BYTES: u64 = (MAX_LINES * (MAX_NAME_CHARS * 4 + 64)) as u64;

/// The names file; none in a test build (a test never touches the user's
/// files).
fn path() -> Option<std::path::PathBuf> {
    if cfg!(any(test, feature = "test-support")) {
        None
    } else {
        eden_base::profile::data_file(FILE_NAME)
    }
}

/// The kept names, read from their file on the first frame.
#[derive(Debug, Default)]
pub(super) struct PconNames {
    names: Option<LiveNames>,
}

impl PconNames {
    /// The model file kept for `r` (the Pcons window's icon while none is
    /// held and the table names none).
    pub(super) fn file(&self, r: eden_client::pcons::Refiller) -> Option<u32> {
        self.names.as_ref().and_then(|n| n.file(r))
    }
}

impl WorldUi {
    /// The refillers' items seen since the last frame asked for their names,
    /// the names landed kept (the file rewritten) and shown.
    pub fn pcon_names_frame(&mut self, res: &mut Resources, service: &mut StringService) {
        let names = self.pcon_names.names.get_or_insert_with(|| {
            let names = path()
                .filter(|p| std::fs::metadata(p).is_ok_and(|m| m.len() <= MAX_FILE_BYTES))
                .and_then(|p| std::fs::read_to_string(p).ok())
                .map_or_default(|text| LiveNames::parse(&text));
            for (r, language, name) in names.iter() {
                res.strings().set_eden_name(r.name(), language, name);
            }
            names
        });
        let mut save = false;
        for (model, name, file) in self.inventory_host.take_pcon_names() {
            if let Some(name) = name {
                names.see(service, model, &name);
            }
            save |= names.see_file(model, file);
        }
        let landed = names.poll(service);
        if landed.is_empty() && !save {
            return;
        }
        for (r, language, name) in &landed {
            tracing::info!(
                key = r.key(),
                language = language.0,
                "pcons: the client's name kept"
            );
            res.strings().set_eden_name(r.name(), *language, name);
        }
        if let Some(path) = path() {
            let written = path
                .parent()
                .map_or(Ok(()), std::fs::create_dir_all)
                .and_then(|()| std::fs::write(&path, names.to_file()));
            if let Err(e) = written {
                tracing::warn!(error = %e, "pcons: the names file was not written");
            }
        }
    }
}
