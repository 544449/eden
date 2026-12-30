//! `GWToolbox`'s own settings as an import (**OURS**;
//! `eden_client::share::toolbox`): Options > System > "Import from
//! GWToolbox...", and one question on the first start.
//!
//! - **Found** in the user's Documents (`GWToolboxpp/<computer>`); else the
//!   user picks the folder. It is only read.
//! - **Shown and applied** as every import: the same window, everything
//!   ticked (the settings are the user's own), the lists and files by name
//!   and count instead of in full, the same backup and undo.
//! - **Asked once**: the login screen offers it when the folder is there;
//!   any answer, or a press of the button, leaves [`ASKED`] in Eden's data
//!   folder. A run with `--profile` (a tool's, a test's) is never asked.
//! - Nothing of this runs in a test build.

use std::path::PathBuf;

use eden_client::eden_text::EdenText;
use eden_client::setup::profile::ProfileOrigin;
use eden_client::share::toolbox::folder;
use eden_client::share::{ImportPlan, Mark, ShareFile};
use eden_client::ui_strings::StringKey;
use eden_platform::picker::{PickKind, pick};
use eden_ui::game::dlg_msg::MsgBox;
use eden_ui::game::strings::TextSlot;
use eden_ui::game::text::LabelText;
use eden_ui::game::{Notify, TextSource, Tree};

use super::import::Whose;
use super::{ShareHost, read_files};
use crate::options::OptionsHost;

/// The empty file that says the question was answered.
const ASKED: &str = "gwtoolbox-import-asked";
/// The folder dialog's title (OS dialog, English as the other dialogs').
const PICK_TITLE: &str = "GWToolbox settings folder (Documents\\GWToolboxpp)";
/// The question's box name and buttons.
const ASK_NAME: &str = "EdenToolboxImport";
/// See [`ASK_NAME`].
const SLOT_LATER: u32 = 2;
/// See [`ASK_NAME`].
const SLOT_IMPORT: u32 = 5;

/// The import from `GWToolbox` between frames.
#[derive(Debug, Default)]
#[allow(
    clippy::option_option,
    reason = "an asked answer that may itself be none"
)]
pub(super) struct ToolboxImport {
    /// The button was pressed.
    pressed: bool,
    /// The login screen came up: whether to ask was looked at.
    offered: bool,
    /// The question, while up.
    ask: Option<MsgBox>,
    /// Its answer (a button's slot; `None`: closed).
    answer: Option<Option<u32>>,
}

/// `GWToolbox`'s settings folder on this PC; none in a test build.
fn found() -> Option<PathBuf> {
    if cfg!(any(test, feature = "test-support")) {
        return None;
    }
    let env = |name| eden_base::profile::process_env(name).filter(|v| !v.is_empty());
    let documents: Vec<PathBuf> = ["USERPROFILE", "OneDrive"]
        .into_iter()
        .filter_map(env)
        .map(|home| PathBuf::from(home).join("Documents"))
        .collect();
    folder::find(&documents, env("COMPUTERNAME").as_deref())
}

/// Whether this run may ask at all: its own profile, not answered yet.
fn may_ask() -> bool {
    let own = eden_base::profile::get().is_some_and(|p| p.origin() != ProfileOrigin::Flag);
    own && eden_base::profile::data_file(ASKED).is_some_and(|f| !f.exists())
}

/// The question is answered for good.
fn remember() {
    if let Some(path) = eden_base::profile::data_file(ASKED)
        && !path.exists()
        && let Err(error) = eden_client::setup::settings::write_atomic(&path, b"")
    {
        eden_base::report(&format_args!("{}: {error}", path.display()));
    }
}

/// Every option of `plan` is a row of the window with its own tick, as a
/// guarded one is: a file of one's own has no other list of what it changes.
fn each_shown(plan: &mut ImportPlan) {
    for change in &mut plan.prefs {
        change.mark = Mark::Guarded;
    }
}

/// The shot page's plan: an option, two lists, builds, hotkeys, a layout.
fn shot_plan() -> ImportPlan {
    use eden_client::options::{EdenPref, PrefId};
    use eden_client::qol::lists::ListId;
    use eden_client::share::{Part, PrefChange};
    let rows = |n: usize| vec![vec!["essence".to_owned(), "5".to_owned(), "1".to_owned()]; n];
    let builds = "{\"teambuilds\":[{\"name\":\"Synthetic Team\"}]}";
    let mut plan = ImportPlan {
        prefs: vec![PrefChange {
            id: PrefId::Eden(EdenPref::HealthWidget),
            old: 0,
            new: 1,
            mark: Mark::Yes,
            part: Part::Options,
        }],
        lists: vec![
            (ListId::TravelDestinations, rows(12)),
            (ListId::Pcons, rows(24)),
        ],
        files: vec![
            (ShareFile::Builds, builds.to_owned()),
            (
                ShareFile::Hotkeys,
                "[hotkey]\ntype=SendChat\nmsg=/age".to_owned(),
            ),
            (ShareFile::WidgetLayout, "Timer 10 20 30 40\n".to_owned()),
        ],
        refused: 0,
    };
    each_shown(&mut plan);
    plan
}

impl ShareHost {
    /// The Options' "Import from GWToolbox...".
    pub const fn press_toolbox(&mut self) {
        self.toolbox.pressed = true;
    }

    /// The login screen is up: the question, once, when `GWToolbox`'s folder
    /// is on this PC.
    pub fn offer_toolbox(&mut self, tree: &mut Tree) {
        if std::mem::replace(&mut self.toolbox.offered, true)
            || cfg!(any(test, feature = "test-support"))
            || !may_ask()
            || found().is_none()
        {
            return;
        }
        self.ask_toolbox(tree);
    }

    /// The question's box.
    pub fn ask_toolbox(&mut self, tree: &mut Tree) {
        let eden = |text| LabelText::Client(TextSlot::new(StringKey::Eden { text, num: None }));
        let buttons = [
            (
                SLOT_LATER,
                eden(EdenText::ShareToolboxLater),
                TextSource::Runtime,
            ),
            (
                SLOT_IMPORT,
                eden(EdenText::ShareImportButton),
                TextSource::Runtime,
            ),
        ];
        let body = (eden(EdenText::ShareToolboxAsk), 4);
        self.toolbox.ask = Some(MsgBox::open_lines(tree, ASK_NAME, body, &buttons));
    }

    /// The question's box closes, unanswered.
    pub(super) fn close_toolbox_ask(&mut self, tree: &mut Tree) {
        if let Some(b) = self.toolbox.ask.take() {
            b.close(tree);
        }
    }

    /// Each frame: the question's answer, the button.
    pub(super) fn toolbox_frame(&mut self, tree: &mut Tree, options: &mut OptionsHost) {
        self.take_answer(tree);
        if std::mem::take(&mut self.toolbox.pressed) && self.import.is_none() {
            self.open_toolbox(tree, options);
        }
    }

    /// The question answered: its box closes, Import presses the button.
    fn take_answer(&mut self, tree: &mut Tree) {
        let Some(slot) = self.toolbox.answer.take() else {
            return;
        };
        self.close_toolbox_ask(tree);
        self.toolbox.pressed |= slot == Some(SLOT_IMPORT);
        if !cfg!(any(test, feature = "test-support")) {
            remember();
        }
    }

    /// The folder read and shown (nothing in a test build).
    fn open_toolbox(&mut self, tree: &mut Tree, options: &mut OptionsHost) {
        if cfg!(any(test, feature = "test-support")) {
            return;
        }
        let Some(folder) = found().or_else(|| pick(PickKind::Folder, PICK_TITLE, None)) else {
            return;
        };
        remember();
        let own = read_files();
        let now = |file: ShareFile| {
            let at = own.iter().find(|(f, _)| *f == file);
            at.map(|(_, text)| text.as_str())
        };
        let plan = match folder::read(&folder) {
            None => Err((EdenText::ShareToolboxNone, 0)),
            Some(toolbox) => {
                let layout = now(ShareFile::WidgetLayout);
                let prefs = options.prefs().clone();
                let mut plan = toolbox.plan(&prefs, options.lists(), layout);
                each_shown(&mut plan);
                plan.files.retain(|(f, text)| now(*f) != Some(text));
                if plan.prefs.is_empty() && plan.lists.is_empty() && plan.files.is_empty() {
                    Err((EdenText::ShareToolboxNothing, 0))
                } else {
                    Ok(plan)
                }
            }
        };
        self.show_plan_ticked(tree, plan, Whose::Toolbox);
    }

    /// The shot page: the import window over an invented `GWToolbox` plan.
    pub fn open_toolbox_shot(&mut self, tree: &mut Tree) {
        self.show_plan_ticked(tree, Ok(shot_plan()), Whose::Toolbox);
    }

    /// The question's notifies; `true` when it took one.
    pub(super) fn toolbox_notify(&mut self, notify: Notify) -> bool {
        let Some(b) = self.toolbox.ask.as_ref().filter(|b| b.owns(notify)) else {
            return false;
        };
        self.toolbox.answer = Some(b.pressed(notify));
        true
    }
}

#[cfg(test)]
mod tests {
    use eden_ui::game::{FaceHeights, Resources, ScaleInputs, UiScale, UiScaleLevel};

    use super::*;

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

    /// Any answer closes the question; only Import goes on to the folder.
    #[test]
    fn the_question_closes_on_any_answer() {
        for answer in [Some(SLOT_IMPORT), Some(SLOT_LATER), None] {
            let mut tree = tree();
            let mut host = ShareHost::default();
            host.ask_toolbox(&mut tree);
            assert!(host.toolbox.ask.is_some());
            host.toolbox.answer = Some(answer);
            host.take_answer(&mut tree);
            assert!(host.toolbox.ask.is_none());
            assert_eq!(host.toolbox.pressed, answer == Some(SLOT_IMPORT));
        }
    }

    /// The window lists every option the import changes, each ticked, and an
    /// unticked one is not applied.
    #[test]
    fn every_option_is_shown_with_its_own_tick() {
        use eden_client::options::{EdenPref, PrefId};
        use eden_client::share::{Part, PrefChange};
        let change = |pref, mark| PrefChange {
            id: PrefId::Eden(pref),
            old: 0,
            new: 1,
            mark,
            part: Part::Options,
        };
        let mut plan = ImportPlan {
            prefs: vec![
                change(EdenPref::HealthWidget, Mark::Yes),
                change(EdenPref::PartyBroadcast, Mark::Guarded),
            ],
            ..ImportPlan::default()
        };
        each_shown(&mut plan);
        let mut choice = plan.everything_choice();
        assert_eq!(choice.guarded_on.len(), 2);
        assert_eq!(plan.chosen(&choice).prefs.len(), 2);
        choice
            .guarded_on
            .remove(&PrefId::Eden(EdenPref::HealthWidget));
        assert_eq!(
            plan.chosen(&choice).prefs,
            [(PrefId::Eden(EdenPref::PartyBroadcast), 1)]
        );
    }

    /// The user's own lists and files stand by name and count; a layout has
    /// no number. **Fails if** a list's rows or a file's text come back, or a
    /// count is not the entries'.
    #[test]
    fn lists_and_files_stand_by_their_count() {
        use eden_client::qol::lists::ListId;
        use eden_ui::game::share_picker::ItemKey;
        assert_eq!(
            super::super::import::counted(&shot_plan()),
            [
                (ItemKey::List(ListId::TravelDestinations), Some(12)),
                (ItemKey::List(ListId::Pcons), Some(24)),
                (ItemKey::File(ShareFile::Builds), Some(1)),
                (ItemKey::File(ShareFile::Hotkeys), Some(1)),
                (ItemKey::File(ShareFile::WidgetLayout), None),
            ]
        );
        let mut tree = tree();
        let mut host = ShareHost::default();
        host.open_toolbox_shot(&mut tree);
        assert!(host.import_open());
    }

    /// A test build neither looks for the folder nor asks.
    #[test]
    fn a_test_build_never_asks() {
        let mut tree = tree();
        let mut host = ShareHost::default();
        host.offer_toolbox(&mut tree);
        assert!(host.toolbox.ask.is_none());
        assert_eq!(found(), None);
    }
}
