//! The client's Signet of Capture dialog on the world UI
//! (`eden_ui::game::vendor::skill_capture`, rules
//! `eden_client::skills_window::capture`).
//!
//! - **Opens** on `212 SkillCaptureBegin` over the bosses (`216`) and skills
//!   (`215`) sent before it (the item feed); a new one replaces the open
//!   dialog. The bosses are their coded names (the session's names; a boss Eden has
//!   no name for shows blank).
//! - **The list**: the offered skills in the server's order, known ones
//!   flagged (the player's learned set); GWToolbox's `hide_known_skills`
//!   (`EdenPref::HideKnownSkills`, off; the capture half) and
//!   `hide_nonelites_on_capture` (`EdenPref::HideNonElitesOnCapture`, off)
//!   leave rows out. A skill learned while open (`220`) turns known.
//!   Capture wants the skill's chapter in
//!   the PvM chapter mask (`380`'s; every chapter before one),
//!   else it stays off with the tip `0x11688`; `214` (the capture done)
//!   learns the target and puts it on the bar.
//! - **Capture** (enabled for a selected unknown row) **sends** `CtoS 91
//!   SkillCaptureComplete {skill}` and closes; Cancel and the close box
//!   **send** `CtoS 90 SkillCaptureCancel` and close (one tracing line
//!   each); `213 SkillCaptureCancel` closes it, sending nothing.
//!
//! Eden-original glue; the rules are the modules named above.

use eden_feeds::wire_release::release_all;
use std::collections::BTreeSet;

use eden_client::game_order::GameOrder;
use eden_client::skill::{SkillData, SkillId};
use eden_client::skillbar::data::{SkillRow, SkillRows};
use eden_client::skills_window::capture::{
    self, Accept, CaptureBegin, CaptureEvent, CaptureFilter, CaptureLists, CaptureRow,
};
use eden_client::ui_strings::{StringKey, StringService, WireHandle, WireText};
use eden_link::game::{CharacterMisc, CharacterSignal, ItemMessage, SkillMessage, WordList};
use eden_ui::game::skills_window::SkillView;
use eden_ui::game::vendor::skill_capture::{
    SkillCaptureNotify, SkillCaptureView, SkillCaptureWindow,
};
use eden_ui::game::vendor::unlock_skill::RowView;
use eden_ui::game::{Notify, Resources, Tree};

use super::super::WorldUi;

/// The shot page: two bosses and a few skills, one known.
pub const SHOT_PAGE: &str = "hud_skill_capture";

/// The blank string.
const BLANK: u32 = eden_client::vendor::unlock_skill::text::BLANK;

/// The dialog and its inputs.
#[derive(Debug, Default)]
pub(crate) struct SkillCaptureHost {
    lists: CaptureLists,
    begin: Option<CaptureBegin>,
    window: Option<SkillCaptureWindow>,
    selected: Option<u32>,
    /// The rows shown.
    rows: Vec<CaptureRow>,
    /// Skills learned while open (`220`), not yet applied.
    learned: Vec<SkillId>,
    orders: Vec<GameOrder>,
    dirty: bool,
    /// A new begin came: the open dialog goes first.
    reopen: bool,
    /// The bosses' coded names, in the begin's order.
    bosses: Vec<Option<WireHandle>>,
    /// Handles to release at the next frame.
    stale: Vec<WireHandle>,
    shot: bool,
    /// The screen the shot page's dialog was placed for.
    shot_screen: Option<[f32; 2]>,
    /// The PvM chapter mask (`380`'s first and third values), also the skill
    /// tome's; `None` before a `380` (every chapter counts as owned).
    pub pvm_chapters: Option<u32>,
}

/// The frame's inputs.
pub(crate) struct CaptureInputs<'a> {
    /// The skill table's rows.
    pub table: Option<&'a dyn SkillRows>,
    /// The skill table (the energy costs).
    pub rows: Option<&'a SkillData>,
    /// The player's learned skills.
    pub learned: BTreeSet<SkillId>,
    /// The player's professions' name ids (primary, secondary).
    pub professions: Option<(u32, Option<u32>)>,
    /// GWToolbox's two switches.
    pub filter: CaptureFilter,
}

impl WorldUi {
    /// `214 SkillCaptureComplete {target, source, copy}`: the skills window's
    /// learned set and counts, an open dialog's list, then the controlled bar.
    pub(in crate::world_ui) fn capture_complete_item(&mut self, m: &ItemMessage, tree: &mut Tree) {
        let ItemMessage::Service(CharacterMisc::SkillCaptureComplete {
            values: [target, source],
            flag: copy,
        }) = m
        else {
            return;
        };
        let (target, source) = (u32::from(*target), u32::from(*source));
        tracing::info!(target, source, copy, "StoC 214 skill captured");
        if target == source {
            return;
        }
        self.skills
            .capture_complete(SkillId(target), SkillId(source));
        self.hud.skill_capture.captured(SkillId(target));
        self.skill_host
            .capture_complete(tree, (target, source, *copy));
    }
}

impl SkillCaptureHost {
    /// The dialog's list row under the pointer (its skill
    /// tip, `crate::world_ui::WorldUi::paint_over`).
    pub(crate) fn hovered_skill(&self, tree: &Tree) -> Option<(SkillId, eden_ui::game::FrameId)> {
        self.window.as_ref()?.hovered_skill(tree)
    }

    /// `214`'s learned target reaches an open dialog as `220`'s does.
    pub(crate) fn captured(&mut self, target: SkillId) {
        if self.begin.is_some() {
            self.learned.push(target);
            self.dirty = true;
        }
    }

    /// `220`: a skill learned.
    pub(crate) fn pump_skills(&mut self, messages: &[SkillMessage]) {
        for m in messages {
            if let SkillMessage::InventoryAdd { skill, .. } = m
                && self.begin.is_some()
            {
                self.learned.push(SkillId(skill.0));
                self.dirty = true;
            }
        }
    }

    /// One item message: `215` / `216` add to the lists, `212` opens the
    /// dialog, `213` closes it.
    pub(crate) fn item(&mut self, m: &ItemMessage) {
        // `380`: the chapter mask.
        if let ItemMessage::ChapterMask([mask_a, _, mask_b, _]) = m {
            self.pvm_chapters = Some(u32::from(*mask_a) | u32::from(*mask_b));
            self.dirty = true;
            return;
        }
        let ItemMessage::Service(c) = m else {
            return;
        };
        match c {
            CharacterMisc::Words {
                list: WordList::SkillCaptureBossList,
                words,
            } => self.lists.add_bosses(words),
            CharacterMisc::Words {
                list: WordList::SkillCaptureSkillList,
                words,
            } => self.lists.add_skills(words),
            CharacterMisc::Signal(CharacterSignal::SkillCaptureBegin) => {
                let begin = self.lists.begin();
                tracing::info!(
                    bosses = begin.bosses.len(),
                    skills = begin.skills.len(),
                    "StoC 212 skill capture"
                );
                self.begin = Some(begin);
                self.reopen = true;
                self.dirty = true;
            }
            CharacterMisc::Signal(CharacterSignal::SkillCaptureCancel) => {
                tracing::info!("StoC 213 skill capture cancelled");
                self.pending_close();
            }
            _ => {}
        }
    }

    /// Closes at the next frame (the tree is not at hand here).
    fn pending_close(&mut self) {
        self.begin = None;
        self.reopen = true;
        self.dirty = true;
    }

    /// A notify for the dialog: `true` when taken.
    pub(crate) fn on_notify(&mut self, tree: &mut Tree, n: Notify) -> bool {
        let Some(w) = self.window.as_ref() else {
            return false;
        };
        let event = match w.notify(tree, n) {
            SkillCaptureNotify::Pass(_) => return false,
            SkillCaptureNotify::Consumed => return true,
            SkillCaptureNotify::Row(skill) => {
                self.selected = Some(skill);
                self.dirty = true;
                return true;
            }
            SkillCaptureNotify::Accept => match self.selected {
                Some(s) => CaptureEvent::Complete(SkillId(s)),
                None => return true,
            },
            SkillCaptureNotify::Cancel => CaptureEvent::Cancel,
        };
        match event {
            CaptureEvent::Complete(skill) => {
                tracing::info!(skill = skill.0, "skill capture: Capture (CtoS 91)");
                self.orders
                    .push(GameOrder::SkillCaptureComplete { skill: skill.0 });
            }
            CaptureEvent::Cancel => {
                tracing::info!("skill capture: Cancel (CtoS 90)");
                self.orders.push(GameOrder::SkillCaptureCancel);
            }
        }
        self.close(tree);
        true
    }

    fn close(&mut self, tree: &mut Tree) {
        self.begin = None;
        self.selected = None;
        self.rows.clear();
        self.learned.clear();
        self.stale.extend(self.bosses.drain(..).flatten());
        if let Some(w) = self.window.take() {
            w.close(tree);
        }
    }

    /// The message's wrapped height and the layout (each frame).
    pub(crate) fn measure(&mut self, tree: &mut Tree, res: &mut Resources) {
        if let Some(w) = self.window.as_mut() {
            w.measure(tree, res);
        }
    }

    /// The orders since the last call.
    pub(crate) fn take_orders(&mut self) -> Vec<GameOrder> {
        std::mem::take(&mut self.orders)
    }

    /// The shot page asked.
    pub(crate) const fn want_shot(&mut self) {
        self.shot = true;
    }

    /// The shot page's dialog closed (the page's end).
    pub(super) fn close_shot(&mut self, tree: &mut Tree) {
        if std::mem::take(&mut self.shot) {
            self.shot_screen = None;
            self.close(tree);
        }
    }

    /// Whether the dialog is open (a probe).
    #[cfg(test)]
    pub(super) const fn is_open(&self) -> bool {
        self.window.is_some()
    }

    /// The rows shown (a probe).
    #[cfg(test)]
    pub(super) fn shown(&self) -> Vec<u32> {
        self.rows.iter().map(|r| r.skill.0).collect()
    }

    /// The dialog follows the begin and its inputs; `name` gives a boss's
    /// coded name.
    #[allow(clippy::too_many_lines, reason = "one window frame, step by step")]
    pub(crate) fn frame(
        &mut self,
        tree: &mut Tree,
        res: &mut Resources,
        service: &mut StringService,
        inputs: &CaptureInputs<'_>,
        name: &dyn Fn(u32) -> Option<WireText>,
    ) {
        release_all(service, self.stale.drain(..));
        if self.shot && self.begin.is_none() && self.window.is_none() {
            // OURS: no bosses Eden can name, the table's first skills.
            let skills: Vec<SkillId> = inputs.table.map_or_else(Vec::new, |data| {
                (1..400)
                    .map(SkillId)
                    .filter(|&s| data.row(s).is_some())
                    .take(5)
                    .collect()
            });
            self.begin = Some(CaptureBegin {
                bosses: vec![1, 2],
                skills,
            });
            self.reopen = true;
            self.dirty = true;
        }
        // The shot page's passes change the interface size: the dialog is
        // placed again at each (OURS).
        let screen = tree.scale().screen;
        if self.shot && self.shot_screen.replace(screen) != Some(screen) {
            self.reopen = true;
            self.dirty = true;
        }
        if std::mem::take(&mut self.reopen) {
            if let Some(w) = self.window.take() {
                w.close(tree);
            }
            self.selected = None;
            self.rows.clear();
            self.learned.clear();
            self.stale.extend(self.bosses.drain(..).flatten());
        }
        let Some(begin) = self.begin.as_ref() else {
            return;
        };
        let data: &dyn SkillRows = inputs.table.unwrap_or(&NoRows);
        if self.window.is_none() {
            self.rows = capture::capture_rows(begin, &inputs.learned, data, inputs.filter);
            self.bosses = vec![None; begin.bosses.len()];
        }
        for skill in std::mem::take(&mut self.learned) {
            capture::learned(&mut self.rows, skill, data, inputs.filter);
        }
        for (slot, &agent) in self.bosses.iter_mut().zip(&begin.bosses) {
            if slot.is_none()
                && let Some(text) = name(agent)
            {
                *slot = Some(service.submit_wire(text));
                self.dirty = true;
            }
        }
        if !std::mem::take(&mut self.dirty) && self.window.is_some() {
            if let Some(w) = self.window.as_mut() {
                w.measure(tree, res);
            }
            return;
        }
        if self
            .selected
            .is_some_and(|s| !self.rows.iter().any(|r| r.skill.0 == s))
        {
            self.selected = None;
        }
        let selected_row = self.rows.iter().find(|r| Some(r.skill.0) == self.selected);
        let chapter = selected_row
            .and_then(|r| data.row(r.skill))
            .map_or(0, |r| r.campaign);
        // OURS: the shot page's player is a Monk/Necromancer.
        let shot_professions = self
            .shot
            .then(|| {
                Some((
                    eden_client::profession_string_id(3)?,
                    eden_client::profession_string_id(4),
                ))
            })
            .flatten();
        let list_title = inputs
            .professions
            .or(shot_professions)
            .and_then(|(primary, secondary)| {
                let (id, names) = capture::list_title(primary, secondary);
                StringKey::nested(id, &names)
            })
            .unwrap_or(StringKey::Id(BLANK));
        let accept = capture::accept(selected_row, chapter, self.pvm_chapters);
        let view = SkillCaptureView {
            message: capture::message(begin, &inputs.learned),
            bosses: self
                .bosses
                .iter()
                .map(|h| h.map_or(StringKey::Id(BLANK), StringKey::Wire))
                .collect(),
            list_title,
            rows: self
                .rows
                .iter()
                .map(|r| {
                    let selected = Some(r.skill.0) == self.selected;
                    row_view(r.skill, selected, data, inputs.rows)
                })
                .collect(),
            accept_enabled: accept == Accept::On,
            // `0x11688 {skill name, product name}`.
            accept_tip: (accept == Accept::NotOwned)
                .then(|| {
                    let name = selected_row.and_then(|r| data.row(r.skill))?.name;
                    capture::not_owned_tip(name, chapter)
                })
                .flatten(),
        };
        match self.window.as_mut() {
            Some(w) => w.update(tree, &view),
            None => self.window = Some(SkillCaptureWindow::open(tree, &view)),
        }
        if let Some(w) = self.window.as_mut() {
            w.measure(tree, res);
        }
    }
}

impl WorldUi {
    /// Each frame: the dialog follows the begin, the lists and the switches;
    /// its orders go out.
    pub fn skill_capture_frame(
        &mut self,
        tree: &mut Tree,
        res: &mut Resources,
        service: &mut StringService,
    ) {
        let rows = self.skill_host.data();
        let learned = self.learned_skills();
        let professions = self
            .party_host
            .controlled()
            .and_then(|a| self.party_host.professions_of(a))
            .and_then(|(p, s)| {
                let primary = eden_client::profession_string_id(p)?;
                Some((primary, eden_client::profession_string_id(s)))
            });
        let prefs = self.options.prefs();
        let on = |p| prefs.get(eden_client::options::PrefId::Eden(p)) != 0;
        let filter = CaptureFilter {
            hide_known: on(eden_client::options::EdenPref::HideKnownSkills),
            hide_non_elites: on(eden_client::options::EdenPref::HideNonElitesOnCapture),
        };
        let table = rows.as_ref().map(|d| -> &dyn SkillRows { d });
        let inputs = CaptureInputs {
            table,
            rows: rows.as_ref(),
            learned,
            professions,
            filter,
        };
        let names = &self.name_context.names;
        let name = |agent: u32| names.get(&agent).cloned();
        self.hud
            .skill_capture
            .frame(tree, res, service, &inputs, &name);
        let orders = self.hud.skill_capture.take_orders();
        self.requests
            .extend(super::super::WorldRequest::games(orders));
    }
}

/// No skill table: every lookup misses. Also the tome's (`skill_tome`) and the
/// Priest's unlock page's.
pub(super) struct NoRows;

impl SkillRows for NoRows {
    fn row(&self, _: SkillId) -> Option<SkillRow> {
        None
    }

    fn icon_file(&self, _: SkillId, _: bool, _: bool) -> Option<u32> {
        None
    }
}

/// `skill`'s list row, without a status line; `data` gives its energy cost.
pub(super) fn row_view(
    skill: SkillId,
    selected: bool,
    table: &dyn SkillRows,
    data: Option<&SkillData>,
) -> RowView {
    RowView {
        skill: SkillView {
            skill,
            row: table.row(skill).unwrap_or_default(),
            energy: data.and_then(|d| d.energy_cost(skill)).unwrap_or(0),
            icon: table.icon_file(skill, false, false),
            locked: false,
        },
        selected,
        status: None,
    }
}

impl WorldUi {
    /// The player's learned skills.
    pub(super) fn learned_skills(&self) -> BTreeSet<SkillId> {
        self.skills
            .player_learned()
            .unwrap_or_default()
            .into_iter()
            .map(SkillId)
            .collect()
    }
}

#[cfg(test)]
mod tests {
    use std::collections::BTreeSet;

    use eden_client::game_order::GameOrder;
    use eden_client::skill::SkillId;
    use eden_client::skillbar::data::{SkillRow, SkillRows, flag};
    use eden_client::skills_window::capture::CaptureFilter;
    use eden_client::ui_strings::StringService;
    use eden_link::game::{CharacterMisc, CharacterSignal, ItemMessage, SkillMessage, WordList};
    use eden_ui::game::{Notify, Tree};

    use super::{CaptureInputs, SkillCaptureHost};
    use crate::world_ui::test_support::on_1280x800 as tree;
    use eden_ui::game::test_support::stepped_resources as res;

    fn service(m: &CharacterMisc) -> ItemMessage {
        ItemMessage::Service(m.clone())
    }

    fn open(host: &mut SkillCaptureHost, skills: Vec<u32>) {
        host.item(&service(&CharacterMisc::Words {
            list: WordList::SkillCaptureBossList,
            words: vec![7],
        }));
        host.item(&service(&CharacterMisc::Words {
            list: WordList::SkillCaptureSkillList,
            words: skills,
        }));
        host.item(&service(&CharacterMisc::Signal(
            CharacterSignal::SkillCaptureBegin,
        )));
    }

    /// The capture half, the non-elite filter and the dialog: `216`/`215`/`212` open it over
    /// the offered skills; `HideNonElitesOnCapture` leaves the non-elites out,
    /// `HideKnownSkills` the known one;
    /// a row and Capture send `91 {skill}` and close it. Fails when the
    /// switches are not passed to the rows.
    #[test]
    fn a_capture_lists_hides_and_captures() {
        let mut res = res();
        let mut tree = tree(&res);
        let mut strings = StringService::unavailable();
        let mut host = SkillCaptureHost::default();
        open(&mut host, vec![10, 11, 13]);
        let mut inputs = CaptureInputs {
            table: Some(&OddElites),
            rows: None,
            learned: [SkillId(13)].into(),
            professions: None,
            filter: CaptureFilter::default(),
        };
        host.frame(&mut tree, &mut res, &mut strings, &inputs, &|_| None);
        assert!(host.is_open());
        assert_eq!(host.shown(), [10, 11, 13]);
        // A new begin replaces the dialog; the switches apply to its rows.
        open(&mut host, vec![10, 11, 13]);
        inputs.filter = CaptureFilter {
            hide_known: true,
            hide_non_elites: true,
        };
        host.frame(&mut tree, &mut res, &mut strings, &inputs, &|_| None);
        assert_eq!(host.shown(), [11], "the non-elite and the known hidden");
        host.selected = Some(11);
        let accept = host
            .window
            .as_ref()
            .map(eden_ui::game::vendor::skill_capture::SkillCaptureWindow::accept_button)
            .expect("capture");
        tree.set_enabled(accept, true);
        assert!(host.on_notify(&mut tree, Notify::Activated(accept)));
        assert_eq!(
            host.take_orders(),
            [GameOrder::SkillCaptureComplete { skill: 11 }]
        );
        assert!(!host.is_open());
    }

    /// Capture follows `380`'s `PvM` mask
    /// (the PvM chapter mask): a Factions skill can be captured
    /// before a `380` and with Factions owned, not with core alone. Fails when
    /// the mask is not passed.
    #[test]
    fn capture_wants_the_skills_chapter_owned() {
        struct Factions;
        impl SkillRows for Factions {
            fn row(&self, _: SkillId) -> Option<SkillRow> {
                Some(SkillRow {
                    campaign: 2,
                    name: 77,
                    ..SkillRow::default()
                })
            }
            fn icon_file(&self, _: SkillId, _: bool, _: bool) -> Option<u32> {
                None
            }
        }
        let mut res = res();
        let mut tree = tree(&res);
        let mut strings = StringService::unavailable();
        let mut host = SkillCaptureHost::default();
        open(&mut host, vec![11]);
        let inputs = CaptureInputs {
            table: Some(&Factions),
            rows: None,
            learned: BTreeSet::new(),
            professions: None,
            filter: CaptureFilter::default(),
        };
        host.frame(&mut tree, &mut res, &mut strings, &inputs, &|_| None);
        host.selected = Some(11);
        let mut enabled = |host: &mut SkillCaptureHost, tree: &mut Tree| {
            host.dirty = true;
            host.frame(tree, &mut res, &mut strings, &inputs, &|_| None);
            let accept = host
                .window
                .as_ref()
                .map(eden_ui::game::vendor::skill_capture::SkillCaptureWindow::accept_button)
                .expect("open");
            tree.is_enabled(accept)
        };
        let tip = |host: &SkillCaptureHost, tree: &mut Tree| {
            let accept = host
                .window
                .as_ref()
                .map(eden_ui::game::vendor::skill_capture::SkillCaptureWindow::accept_button)
                .expect("open");
            tree.control_mut::<eden_ui::game::widgets::button::Button>(accept)
                .and_then(|b| b.tip())
        };
        assert!(enabled(&mut host, &mut tree), "no 380 yet");
        assert_eq!(tip(&host, &mut tree), None);
        host.item(&ItemMessage::ChapterMask([0b1, 0, 0, 0]));
        assert!(!enabled(&mut host, &mut tree), "core only");
        // `0x11688 {skill name, campaign name}`.
        assert_eq!(
            tip(&host, &mut tree),
            eden_client::skills_window::capture::not_owned_tip(77, 2)
        );
        host.item(&ItemMessage::ChapterMask([0b1, 0, 0b100, 0]));
        assert!(
            enabled(&mut host, &mut tree),
            "Factions from the third mask"
        );
        assert_eq!(tip(&host, &mut tree), None, "unregistered");
    }

    /// Cancel sends `90`; the server's `213` closes it sending nothing; a
    /// skill learned while open (`220`) turns known, and with `HideKnownSkills` on its row
    /// goes. Fails when `213` sends `90` too.
    #[test]
    fn cancel_sends_and_the_servers_cancel_does_not() {
        let mut res = res();
        let mut tree = tree(&res);
        let mut strings = StringService::unavailable();
        let mut host = SkillCaptureHost::default();
        let inputs = CaptureInputs {
            table: Some(&OddElites),
            rows: None,
            learned: std::collections::BTreeSet::default(),
            professions: None,
            filter: CaptureFilter {
                hide_known: true,
                hide_non_elites: false,
            },
        };
        open(&mut host, vec![10, 11]);
        host.frame(&mut tree, &mut res, &mut strings, &inputs, &|_| None);
        host.pump_skills(&[SkillMessage::InventoryAdd {
            skill: eden_link::game::SkillId(11),
            copies: 1,
        }]);
        host.frame(&mut tree, &mut res, &mut strings, &inputs, &|_| None);
        assert_eq!(host.shown(), [10], "learned while open: hidden");
        let cancel = host
            .window
            .as_ref()
            .map(eden_ui::game::vendor::skill_capture::SkillCaptureWindow::cancel_button)
            .expect("cancel");
        assert!(host.on_notify(&mut tree, Notify::Activated(cancel)));
        assert_eq!(host.take_orders(), [GameOrder::SkillCaptureCancel]);
        assert!(!host.is_open());
        open(&mut host, vec![10]);
        host.frame(&mut tree, &mut res, &mut strings, &inputs, &|_| None);
        assert!(host.is_open());
        host.item(&service(&CharacterMisc::Signal(
            CharacterSignal::SkillCaptureCancel,
        )));
        host.frame(&mut tree, &mut res, &mut strings, &inputs, &|_| None);
        assert!(!host.is_open());
        assert!(host.take_orders().is_empty(), "213 sends nothing");
    }

    /// `214 {target, source, copy}` learns the target in
    /// the skills window, spends a signet, and puts the target in the
    /// controlled bar's slot of the captured copy. Fails when the bar half is
    /// not called.
    #[test]
    fn a_completed_capture_reaches_the_window_and_the_bar() {
        use eden_link::game::{BuffAgentId, HOT_KEYS, HotKeyBar};
        const AGENT: u32 = 16;
        const SIGNET: u32 = 3;
        const TARGET: u32 = 50;
        let res = res();
        let mut tree = tree(&res);
        let mut ui = crate::world_ui::WorldUi::default();
        ui.skill_host.set_controlled(&mut tree, Some(AGENT));
        let mut skills = [0; HOT_KEYS];
        skills[2] = SIGNET;
        ui.skill_host.pump(
            &mut tree,
            vec![SkillMessage::HotKeys(HotKeyBar::full(
                BuffAgentId(AGENT),
                skills,
                [0; HOT_KEYS],
                1,
            ))],
        );
        // `219`: the signet learned (bit 3).
        ui.skills.pump(&[SkillMessage::CharacterLearned(
            eden_link::game::SkillBits::from_words(vec![1 << SIGNET]).expect("one word"),
        )]);
        ui.pump_items(
            vec![service(&CharacterMisc::SkillCaptureComplete {
                values: [50, 3],
                flag: 0,
            })],
            &mut tree,
        );
        assert_eq!(ui.skill_host.bar_skill_ids(AGENT)[2], TARGET);
        assert!(
            ui.skills
                .player_learned()
                .is_some_and(|l| l.contains(&TARGET))
        );
    }

    /// Odd skills are elite.
    struct OddElites;

    impl SkillRows for OddElites {
        fn row(&self, skill: SkillId) -> Option<SkillRow> {
            Some(SkillRow {
                flags: if skill.0 % 2 == 1 { flag::ELITE } else { 0 },
                ..SkillRow::default()
            })
        }

        fn icon_file(&self, _: SkillId, _: bool, _: bool) -> Option<u32> {
            None
        }
    }
}
