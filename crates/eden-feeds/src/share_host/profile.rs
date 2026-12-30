//! `/tb save <name>` and `/tb load <name>` (**OURS**, GWToolbox's `CmdTB`
//! profiles): the settings share's file in Eden's own profiles folder
//! (`<data>/profiles/<name>.toml`, `eden_client::share::profile_file_name`).
//!
//! - **A profile is settings**: options, layout, key binds, lists and
//!   hotkeys. Builds, hero builds and map markers are a person's data: never
//!   saved in a profile, ignored in one that has them (said in the line),
//!   so an old profile rolls none of them back.
//! - **Save** writes what the export writes with those parts ticked, the
//!   aliases and hotkeys too (it stays on this PC), under the same marks: no
//!   keys, no names. A profile of that name is replaced only after a yes.
//!   Without a name a line says Eden saves by itself. A name is the rest of
//!   the line, spaces and all.
//! - **Load** reads the file as an import does (bounds, marks, every
//!   carried file through its own parser; files through pending, a file
//!   equal to what is in place left out, a waiting one replaced, so loads
//!   switch also twice in a session). With no guarded option, alias or
//!   hotkey to change it applies at once, after the backup; else the import
//!   window opens with everything ticked (a file copied into the folder by
//!   someone else is seen once). The chat line says what is in effect now
//!   and what at the next start, or that it was not loaded.
//! - The profile's size is not the window's: a large build file saves and
//!   loads; the window names it by size when it does not fit
//!   (`super::import::fit_shown`).

use std::path::{Path, PathBuf};

use eden_client::eden_text::EdenText;
use eden_client::qol::command_list::Value;
use eden_client::qol::lists::ListId;
use eden_client::share::{self, ImportPlan, Mark, Selection, ShareFile};
use eden_client::ui_strings::StringKey;
use eden_ui::game::dlg_msg::MsgBox;
use eden_ui::game::strings::TextSlot;
use eden_ui::game::text::LabelText;
use eden_ui::game::{Notify, TextSource, Tree};

use super::import::{Refusal, Whose, read_capped, read_plan};
use super::{ShareHost, file_path, read_files};
use crate::options::OptionsHost;

/// The replace question's box name and buttons.
const REPLACE_NAME: &str = "EdenProfileReplace";
/// See [`REPLACE_NAME`].
const SLOT_CANCEL: u32 = 2;
/// See [`REPLACE_NAME`].
const SLOT_REPLACE: u32 = 5;

/// The profiles' folder; none in a test build.
fn profiles_dir() -> Option<PathBuf> {
    if cfg!(any(test, feature = "test-support")) {
        None
    } else {
        eden_base::profile::data_file(share::PROFILES_DIR)
    }
}

/// The saved profiles' names, sorted, for `/tb load`'s suggestions.
pub fn profile_names() -> Vec<Value> {
    let mut names: Vec<String> = profiles_dir()
        .and_then(|d| std::fs::read_dir(d).ok())
        .into_iter()
        .flatten()
        .flatten()
        .filter_map(|e| {
            let name = e.file_name().into_string().ok()?;
            let stem = name.strip_suffix(&format!(".{}", share::PROFILE_EXTENSION))?;
            (!stem.is_empty()).then(|| stem.to_owned())
        })
        .collect();
    names.sort_unstable();
    names.into_iter().map(Value::new).collect()
}

/// A person's data, not settings: builds, hero builds, map markers. A
/// profile never holds them (export and import keep them, ticked by hand).
const fn is_data(file: ShareFile) -> bool {
    matches!(
        file,
        ShareFile::Builds | ShareFile::HeroBuilds | ShareFile::Markers
    )
}

/// `options`' settings as a profile: the export with everything ticked,
/// aliases and hotkeys too, the data files ([`is_data`]) left out.
fn profile_text(options: &mut OptionsHost) -> String {
    let prefs = options.prefs().clone();
    let lists = options.lists().clone();
    let files: Vec<(ShareFile, String)> = read_files()
        .into_iter()
        .filter(|(f, _)| !is_data(*f))
        .collect();
    let src = share::Sources {
        prefs: &prefs,
        lists: &lists,
        files: &files,
    };
    let mut sel = Selection::everything();
    sel.parts.remove(&share::Part::Builds);
    sel.parts.remove(&share::Part::Markers);
    share::export(&src, &sel)
}

/// Writes `text` to `path`, its folder made.
fn write_profile(path: &Path, text: &str) -> std::io::Result<()> {
    if let Some(dir) = path.parent() {
        std::fs::create_dir_all(dir)?;
    }
    eden_client::setup::settings::write_atomic(path, text.as_bytes())
}

/// Whether loading `plan` needs the window: a guarded option, the command
/// aliases or the hotkeys would change.
fn needs_window(plan: &ImportPlan, options: &mut OptionsHost) -> bool {
    if plan.prefs.iter().any(|c| c.mark == Mark::Guarded) {
        return true;
    }
    let aliases = options.lists().get(ListId::CommandAliases).to_vec();
    if plan
        .lists
        .iter()
        .any(|(id, rows)| *id == ListId::CommandAliases && *rows != aliases)
    {
        return true;
    }
    plan.files.iter().any(|(f, text)| {
        *f == ShareFile::Hotkeys
            && file_path(*f)
                .and_then(|p| std::fs::read_to_string(p).ok())
                .is_none_or(|now| now != *text)
    })
}

impl ShareHost {
    /// `/tb save [name]`, answered at the next frame.
    pub fn ask_save(&mut self, name: Option<String>) {
        self.save_asked = Some(name);
    }

    /// `/tb load [name]`, answered at the next frame.
    pub fn ask_load(&mut self, name: Option<String>) {
        self.load_asked = Some(name);
    }

    /// The chat lines since the last call: Eden's text and its number.
    pub fn take_lines(&mut self) -> Vec<(EdenText, Option<u32>)> {
        std::mem::take(&mut self.lines)
    }

    /// The lines after a load: what is in effect now, what at the next
    /// start; nothing when it was not applied (the reason was reported).
    pub(super) fn loaded_lines(&mut self, applied: Option<usize>) {
        match applied {
            Some(0) => self.lines.push((EdenText::CmdTbLoadedNow, None)),
            Some(files) => {
                let n = u32::try_from(files).unwrap_or(u32::MAX);
                self.lines.push((EdenText::CmdTbLoadedFiles, Some(n)));
            }
            // Not applied (no backup, files not written): said in chat too.
            None => self.lines.push((EdenText::CmdTbNotApplied, None)),
        }
    }

    /// Each frame: a save or load asked, the replace question answered.
    pub(super) fn profile_frame(&mut self, tree: &mut Tree, options: &mut OptionsHost) {
        if let Some(slot) = self.overwrite_answer.take()
            && let Some((b, path)) = self.overwrite.take()
        {
            b.close(tree);
            if slot == Some(SLOT_REPLACE) {
                self.save_to(&path, options);
            }
        }
        if let Some(name) = self.save_asked.take() {
            self.save_profile(tree, options, name.as_deref());
        }
        if let Some(name) = self.load_asked.take() {
            self.load_profile(tree, options, name.as_deref());
        }
    }

    /// `/tb save`: the profile written, or the replace question asked.
    fn save_profile(&mut self, tree: &mut Tree, options: &mut OptionsHost, name: Option<&str>) {
        let Some(name) = name else {
            self.lines.push((EdenText::CmdTbSavesItself, None));
            return;
        };
        let Some(file) = share::profile_file_name(name) else {
            self.lines.push((EdenText::CmdTbBadName, None));
            return;
        };
        let Some(path) = profiles_dir().map(|d| d.join(file)) else {
            return;
        };
        if path.exists() {
            let eden = |text| LabelText::Client(TextSlot::new(StringKey::Eden { text, num: None }));
            let buttons = [
                (
                    SLOT_CANCEL,
                    eden(EdenText::ShareCancel),
                    TextSource::Runtime,
                ),
                (
                    SLOT_REPLACE,
                    eden(EdenText::CmdTbReplace),
                    TextSource::Runtime,
                ),
            ];
            let b = MsgBox::open_lines(
                tree,
                REPLACE_NAME,
                (eden(EdenText::CmdTbOverwriteAsk), 1),
                &buttons,
            );
            self.overwrite = Some((b, path));
            return;
        }
        self.save_to(&path, options);
    }

    /// The profile written to `path`, its line.
    fn save_to(&mut self, path: &Path, options: &mut OptionsHost) {
        options.flush_save();
        match write_profile(path, &profile_text(options)) {
            Ok(()) => self.lines.push((EdenText::CmdTbSaved, None)),
            Err(error) => {
                eden_base::report(&format_args!("{}: {error}", path.display()));
                self.lines.push((EdenText::CmdTbNotSaved, None));
            }
        }
    }

    /// `/tb load`: applied at once, or shown with everything ticked.
    fn load_profile(&mut self, tree: &mut Tree, options: &mut OptionsHost, name: Option<&str>) {
        let Some(name) = name else {
            self.lines.push((EdenText::CmdTbSavesItself, None));
            return;
        };
        let Some(file) = share::profile_file_name(name) else {
            self.lines.push((EdenText::CmdTbBadName, None));
            return;
        };
        let Some(path) = profiles_dir().map(|d| d.join(file)).filter(|p| p.is_file()) else {
            self.lines.push((EdenText::CmdTbNoProfile, None));
            return;
        };
        if self.import.is_some() {
            return;
        }
        let plan: Result<ImportPlan, Refusal> =
            read_capped(&path).and_then(|t| read_plan(&t, options));
        // A profile is settings: a person's builds and markers in it are
        // ignored (an old profile must not roll them back), and said so.
        let plan = plan.map(|mut plan| {
            let before = plan.files.len();
            plan.files.retain(|(f, _)| !is_data(*f));
            if plan.files.len() < before {
                self.lines.push((EdenText::CmdTbDataLeftOut, None));
            }
            plan
        });
        match plan {
            Ok(plan) if !needs_window(&plan, options) => {
                self.plan = Some(plan);
                let choice = self.plan.as_ref().map(ImportPlan::everything_choice);
                let applied = choice.and_then(|c| self.apply_import(&c, options));
                self.plan = None;
                self.loaded_lines(applied);
            }
            plan => {
                self.profile_loading = plan.is_ok();
                self.show_plan_ticked(tree, plan, Whose::Profile);
            }
        }
    }

    /// The replace question's notifies; `true` when it took one.
    pub(super) fn profile_notify(&mut self, notify: Notify) -> bool {
        let Some((b, _)) = self.overwrite.as_ref() else {
            return false;
        };
        if !b.owns(notify) {
            return false;
        }
        self.overwrite_answer = Some(b.pressed(notify));
        true
    }
}

#[cfg(test)]
mod tests {
    #![allow(
        clippy::expect_used,
        clippy::indexing_slicing,
        reason = "test fixtures"
    )]

    use eden_client::share::{ShareFile, ShownItem};
    use eden_client::ui_strings::Language;
    use eden_ui::game::share_picker::{MAX_SHOWN_ROWS, shown_rows};

    use super::super::import::fit_shown;

    /// A large build file of one's own is not refused: the window names it
    /// by its size; the hotkeys stay in full.
    #[test]
    fn a_large_own_file_is_named_by_size_not_refused() {
        let big = "{\"name\":\"x\"}\n".repeat(MAX_SHOWN_ROWS * 2);
        let hotkeys = "[hotkey]\nsend=/age".to_owned();
        let shown = vec![
            ShownItem::File(ShareFile::Builds, big.clone()),
            ShownItem::File(ShareFile::Hotkeys, hotkeys.clone()),
        ];
        let fitted = fit_shown(shown, Language(0)).expect("fits");
        assert!(shown_rows(&fitted) <= MAX_SHOWN_ROWS);
        match &fitted[0] {
            ShownItem::File(ShareFile::Builds, line) => {
                assert!(line.contains(&big.len().to_string()), "{line}");
            }
            other => panic!("{other:?}"),
        }
        assert_eq!(fitted[1], ShownItem::File(ShareFile::Hotkeys, hotkeys));
    }
}
