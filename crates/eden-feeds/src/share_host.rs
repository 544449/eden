//! The settings share's export (`eden_client::share`), on the world UI and the
//! pregame screens alike: Options > System > "Export settings..." opens the
//! picker (`eden_ui::game::share_picker`) over the prefs model, the lists and
//! the settings files as they are at that moment. That moment's copy is what
//! Save writes: a change made while the picker is open never reaches the file
//! unseen. Save asks the OS where (the game link's heartbeat and ping replies
//! run on the session flow's own thread, `crate::ui_flow`, so the dialog's wait
//! cannot stop them). Nothing is sent anywhere. A test build opens no dialog
//! and writes no file.
//!
//! The files marked [`share::Mark::Yes`] are never shown, so they leave only
//! as their own parser reads them (decoded, then encoded): a comment or an
//! unknown line in them stays home.
//!
//! Eden-original glue; the rules are `eden_client::share`'s.

use std::path::PathBuf;

use eden_client::keybinds::KeyBindsFile;
use eden_client::options::OptionsPrefs;
use eden_client::qol::lists::Lists;
use eden_client::qol::widget_layout::WidgetLayout;
use eden_client::share::{
    self, ImportChoice, ImportPlan, Selection, ShareFile, ShownItem, Sources,
};
use eden_ui::game::layout::LayoutFile;
use eden_ui::game::share_picker::{PickerEvent, ShareImport, SharePicker};
use eden_ui::game::{Notify, Tree};

use crate::options::OptionsHost;

mod import;
mod profile;
mod toolbox;

pub use import::{BACKUP_DIR, PENDING_DIR, apply_pending_at_start, file_slot, wait_for_start};
pub use profile::profile_names;

/// The most bytes read of one settings file (as the stores' own caps).
const MAX_FILE_BYTES: u64 = 4 << 20;
/// The save dialog's title and filter (OS dialog, English as the other
/// dialogs').
const SAVE_TITLE: &str = "Export settings";
/// See [`SAVE_TITLE`].
const SAVE_FILTER: &str = "Eden settings";
/// The file's extension.
const EXTENSION: &str = "toml";

/// The stores as the picker showed them.
#[derive(Debug)]
struct Snapshot {
    prefs: OptionsPrefs,
    lists: Lists,
    files: Vec<(ShareFile, String)>,
}

impl Snapshot {
    fn sources(&self) -> Sources<'_> {
        Sources {
            prefs: &self.prefs,
            lists: &self.lists,
            files: &self.files,
        }
    }
}

/// The picker between frames.
#[derive(Debug, Default)]
#[allow(
    clippy::struct_excessive_bools,
    clippy::option_option,
    reason = "independent presses; an asked answer that may itself be none"
)]
pub struct ShareHost {
    picker: Option<SharePicker>,
    /// The stores at the picker's open: what Save writes.
    snapshot: Option<Snapshot>,
    /// The Options' button was pressed: open at the next frame.
    asked: bool,
    /// Save was pressed with this choice.
    save: Option<Selection>,
    /// Cancel or the close box.
    close: bool,
    /// The import window, while up ([`import`]).
    import: Option<ShareImport>,
    /// The plan it shows.
    plan: Option<ImportPlan>,
    /// "Import settings..." pressed.
    import_asked: bool,
    /// Import pressed with this choice.
    apply: Option<ImportChoice>,
    /// The import window closes.
    close_import: bool,
    /// "Import from GWToolbox..." and its first-start question ([`toolbox`]).
    toolbox: toolbox::ToolboxImport,
    /// "Undo last import" pressed.
    undo_asked: bool,
    /// The undo question, while up.
    undo_box: Option<eden_ui::game::dlg_msg::MsgBox>,
    /// Its answer (a button's slot; `None`: closed).
    undo_answer: Option<Option<u32>>,
    /// `/tb save` asked (the name as typed).
    save_asked: Option<Option<String>>,
    /// `/tb load` asked.
    load_asked: Option<Option<String>>,
    /// The import window shows a profile's load: its lines follow Import.
    profile_loading: bool,
    /// The replace question of `/tb save` and the profile it would replace.
    overwrite: Option<(eden_ui::game::dlg_msg::MsgBox, PathBuf)>,
    /// Its answer.
    overwrite_answer: Option<Option<u32>>,
    /// Chat lines for the world (`take_lines`): Eden's text, its number.
    lines: Vec<(eden_client::eden_text::EdenText, Option<u32>)>,
}

/// Each settings file's place: its name in Eden's local data (the stores'
/// own: `agent_view::input`, `ui_demo`, `hud::qol_layout`, `hud::builds`,
/// `options::lists`, `hud::qol_hotkeys`).
fn file_path(file: ShareFile) -> Option<PathBuf> {
    eden_base::profile::data_file(file.name())
}

/// A file's text as it may leave: a [`share::Mark::Yes`] file as its own
/// parser reads it (`None` when it does not parse), a shown one as it is.
fn normalised(file: ShareFile, text: String) -> Option<String> {
    match file {
        ShareFile::Keybinds => KeyBindsFile::decode(&text).ok().map(|k| k.encode()),
        ShareFile::UiLayout => LayoutFile::decode(&text).ok().map(|l| l.encode()),
        ShareFile::WidgetLayout => Some(WidgetLayout::parse(&text).to_text()),
        ShareFile::Builds | ShareFile::HeroBuilds | ShareFile::Markers | ShareFile::Hotkeys => {
            Some(text)
        }
    }
}

/// The settings files that exist, read capped and normalised; none in a
/// test build.
fn read_files() -> Vec<(ShareFile, String)> {
    if cfg!(any(test, feature = "test-support")) {
        return Vec::new();
    }
    ShareFile::ALL
        .into_iter()
        .filter_map(|f| {
            let path = file_path(f)?;
            let len = std::fs::metadata(&path).ok()?.len();
            let text = (len <= MAX_FILE_BYTES)
                .then(|| std::fs::read_to_string(&path).ok())
                .flatten()?;
            normalised(f, text).map(|text| (f, text))
        })
        .collect()
}

impl ShareHost {
    /// The Options' "Export settings..." ([`share::FILE_NAME`]).
    pub const fn press(&mut self) {
        self.asked = true;
    }

    /// The picker's notifies; `true` when it took one.
    pub fn notify(&mut self, notify: Notify) -> bool {
        if self.undo_notify(notify) || self.profile_notify(notify) || self.toolbox_notify(notify) {
            return true;
        }
        if let Some(w) = self.import.as_mut() {
            match w.notify(notify) {
                PickerEvent::Pass(_) => {}
                PickerEvent::Import(choice) => {
                    self.apply = Some(choice);
                    return true;
                }
                PickerEvent::Closed => {
                    self.close_import = true;
                    return true;
                }
                PickerEvent::Handled | PickerEvent::Save(_) => return true,
            }
        }
        let Some(p) = self.picker.as_mut() else {
            return false;
        };
        match p.notify(notify) {
            PickerEvent::Pass(_) => return false,
            PickerEvent::Handled | PickerEvent::Import(_) => {}
            PickerEvent::Save(sel) => self.save = Some(sel),
            PickerEvent::Closed => self.close = true,
        }
        true
    }

    /// Each frame: open the picker when asked (the stores copied as shown),
    /// write the file on Save.
    pub fn frame(&mut self, tree: &mut Tree, options: &mut OptionsHost) {
        self.import_frame(tree, options);
        self.profile_frame(tree, options);
        self.toolbox_frame(tree, options);
        if let Some(sel) = self.save.take() {
            self.write(&sel);
            self.close = true;
        }
        if std::mem::take(&mut self.close) {
            if let Some(p) = self.picker.take() {
                p.close(tree);
            }
            self.snapshot = None;
        }
        if std::mem::take(&mut self.asked) && self.picker.is_none() {
            let snapshot = Snapshot {
                prefs: options.prefs().clone(),
                lists: options.lists().clone(),
                files: read_files(),
            };
            let items = share::shown_items(&snapshot.sources());
            // The window's row bound: the largest items named by size (the
            // export writes them whole either way).
            let language = u8::try_from(tree.scale().inputs.language).unwrap_or(0);
            let language = eden_client::ui_strings::Language(language);
            let items = import::fit_shown(items.clone(), language).unwrap_or(items);
            self.picker = Some(SharePicker::open(tree, &items));
            self.snapshot = Some(snapshot);
        }
    }

    /// The file `sel` gives from the stores as the picker showed them.
    fn text(&self, sel: &Selection) -> Option<String> {
        let snapshot = self.snapshot.as_ref()?;
        Some(share::export(&snapshot.sources(), sel))
    }

    /// The file for `sel`, where the user picks; nothing in a test build.
    fn write(&self, sel: &Selection) {
        if cfg!(any(test, feature = "test-support")) {
            return;
        }
        let Some(text) = self.text(sel) else {
            return;
        };
        let Some(path) =
            eden_platform::picker::save_file(SAVE_TITLE, share::FILE_NAME, SAVE_FILTER, EXTENSION)
        else {
            return;
        };
        match eden_client::setup::settings::write_atomic(&path, text.as_bytes()) {
            Ok(()) => tracing::info!("settings exported"),
            Err(error) => eden_base::report(&format_args!("{}: {error}", path.display())),
        }
    }

    /// The shot page: the picker open over invented items (an alias list,
    /// a hero build file, the hotkeys), as the stores of a test profile are empty.
    pub fn open_shot(&mut self, tree: &mut Tree) {
        use eden_client::qol::lists::ListId;
        if let Some(p) = self.picker.take() {
            p.close(tree);
        }
        let items = [
            ShownItem::List(
                ListId::CommandAliases,
                vec!["/gg\t/resign".into(), "/home\t/tp gtob".into()],
            ),
            ShownItem::File(
                ShareFile::HeroBuilds,
                "{\"builds\":[{\"name\":\"Synthetic Team\",\"codes\":[\"OQASEZ\"]}]}".into(),
            ),
            ShownItem::File(ShareFile::Hotkeys, "[hotkey]\nkey=F5\nsend=/age".into()),
        ];
        self.picker = Some(SharePicker::open(tree, &items));
    }

    /// Closes the shot pages' picker and import window.
    pub fn close_shot(&mut self, tree: &mut Tree) {
        if let Some(p) = self.picker.take() {
            p.close(tree);
        }
        if let Some(w) = self.import.take() {
            w.close(tree);
        }
        self.close_toolbox_ask(tree);
    }
}

#[cfg(test)]
mod tests {
    use eden_client::qol::lists::ListId;
    use eden_client::share::{Selection, ShareFile};
    use eden_ui::game::{FaceHeights, Resources, ScaleInputs, Tree, UiScale, UiScaleLevel};

    use super::{ShareHost, normalised};
    use crate::options::OptionsHost;

    fn tree() -> Tree {
        let res = Resources::synthetic(FaceHeights {
            per_step: vec![12, 14, 16, 22, 26],
            base: 12,
        });
        Tree::new(UiScale::new(
            ScaleInputs::desktop(UiScaleLevel::Normal),
            &res.heights(0),
            [1280, 800],
        ))
    }

    /// Save writes the stores as the picker showed them: a row added while
    /// it is open stays out.
    #[test]
    fn the_file_holds_what_the_picker_showed() {
        let mut tree = tree();
        let mut options = OptionsHost::default();
        options.set_list(ListId::TravelAliases, vec![vec!["SHOWN-ROW".into()]]);
        let mut host = ShareHost::default();
        host.press();
        host.frame(&mut tree, &mut options);
        options.set_list(
            ListId::TravelAliases,
            vec![vec!["SHOWN-ROW".into()], vec!["LATER-ROW".into()]],
        );
        let text = host.text(&Selection::everything()).expect("open");
        assert!(text.contains("SHOWN-ROW"), "{text}");
        assert!(!text.contains("LATER-ROW"), "{text}");
    }

    /// A never-shown file leaves only as its parser reads it: a comment
    /// line in it does not.
    #[test]
    fn a_yes_file_leaves_as_its_parser_reads_it() {
        let widgets = "# SECRET-COMMENT\n".to_owned();
        let out = normalised(ShareFile::WidgetLayout, widgets).unwrap_or_default();
        assert!(!out.contains("SECRET-COMMENT"), "{out}");
        let binds = "eden-keybinds 1\n# SECRET-COMMENT\n".to_owned();
        let out = normalised(ShareFile::Keybinds, binds).unwrap_or_default();
        assert!(!out.contains("SECRET-COMMENT"), "{out}");
    }
}
