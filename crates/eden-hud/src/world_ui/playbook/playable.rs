//! The skills the playbook editor's skill picker offers (GWToolbox's
//! `SkillPlayability`): the player skills whose English name and description
//! pass [`skill_picker::playable`], each name once.
//!
//! Source: behaviour from GWToolbox++ `Utils/SkillPlayability.cpp`.

use std::collections::{BTreeMap, BTreeSet};

use eden_client::qol::skill_picker::{self, is_player_skill};
use eden_client::skill::{SkillData, SkillId};
use eden_client::ui_strings::{Language, StringKey, StringService};
use eden_ui::game::strings::plain_text;

/// A string asked for here. Not [`StringKey::Id`]: a result goes to one
/// asker only, and Target Info asks for the same names under that key.
const fn key(id: u32) -> StringKey {
    StringKey::Plain(id)
}

/// The skills that pass, once their texts have landed.
#[derive(Debug, Default)]
pub(super) struct PlayableSkills {
    /// The language the texts were asked in, and the epoch.
    asked: Option<(Language, u32)>,
    /// The player skills in id order: the skill, its name, its description.
    candidates: Vec<(u32, u32, u32)>,
    /// The string ids still on their way.
    pending: BTreeSet<u32>,
    landed: BTreeMap<u32, String>,
    ready: Option<BTreeSet<u32>>,
}

impl PlayableSkills {
    /// The skills to offer; `None` while a text is on its way.
    pub(super) const fn ids(&self) -> Option<&BTreeSet<u32>> {
        self.ready.as_ref()
    }

    /// One frame: the texts asked for (again after a language switch, which
    /// drops them), the landed ones taken, the skills picked once all are in.
    /// In English, else in the game's language when the install has no
    /// English; with no string service every player skill passes. `data` (a
    /// copy of the skill table) is called only to ask; no table, no skill.
    pub(super) fn feed(
        &mut self,
        service: &mut StringService,
        data: impl FnOnce() -> Option<SkillData>,
    ) {
        if self.ready.is_some() {
            return;
        }
        if self.asked.is_none_or(|(_, epoch)| epoch != service.epoch()) {
            let Some(data) = data() else {
                self.ready = Some(BTreeSet::new());
                return;
            };
            if !self.ask(service, &data) {
                tracing::info!("skill picker: no string service; no skill left out");
                self.ready = Some(self.candidates.iter().map(|&(skill, ..)| skill).collect());
                return;
            }
        }
        let Some((asked, _)) = self.asked else {
            return;
        };
        let pending = &self.pending;
        let ours = |language: Language, k: StringKey| {
            language == asked && matches!(k, StringKey::Plain(id) if pending.contains(&id))
        };
        for (_, landed) in service.poll_in(ours) {
            if let StringKey::Plain(id) = landed.key {
                self.pending.remove(&id);
                let text = landed.result.map_or_default(|t| plain_text(&t));
                self.landed.insert(id, text);
            }
        }
        if !self.pending.is_empty() {
            return;
        }
        let text = |id| self.landed.get(&id).map_or("", String::as_str);
        let passed = skill_picker::playable(
            self.candidates
                .iter()
                .map(|&(skill, name, description)| (skill, text(name), text(description))),
        );
        self.ready = Some(passed.into_iter().collect());
        self.landed.clear();
    }

    /// Asks for every player skill's texts; `false` when the service takes
    /// none.
    fn ask(&mut self, service: &mut StringService, data: &SkillData) -> bool {
        let language = if service.languages().contains(&Language::ENGLISH) {
            Language::ENGLISH
        } else {
            service.language()
        };
        self.asked = Some((language, service.epoch()));
        self.landed.clear();
        self.candidates = (1..u32::try_from(data.len()).unwrap_or(0))
            .filter_map(|i| data.get(SkillId(i)))
            .filter(|r| is_player_skill(r))
            .map(|r| (r.id.0, r.name_id, r.description_id))
            .collect();
        self.pending = self
            .candidates
            .iter()
            .flat_map(|&(_, name, description)| [name, description])
            .collect();
        self.pending
            .iter()
            .all(|&id| service.request_in(key(id), language))
    }
}

#[cfg(test)]
#[allow(clippy::expect_used, reason = "tests")]
mod tests {
    use std::collections::BTreeSet;
    use std::time::{Duration, Instant};

    use eden_client::skill::SkillData;
    use eden_client::ui_strings::{Language, StringKey, StringService};
    use eden_ui::game::playbook_editor::EditorEvent;
    use eden_ui::game::strings::plain_text;

    use crate::world_ui::WorldUi;
    use crate::world_ui::test_support::stepped_1280x800 as tree;

    /// The editor's include button opens the skill picker once the names are
    /// in, over skills of different names, none a monster's. Needs the
    /// archive and the game's exe beside it; skipped without them. Fails if
    /// the picker takes the unfiltered list, or opens before the names land.
    #[test]
    fn the_picker_waits_for_the_names_and_offers_each_once() {
        let Some(dat) = std::env::var_os(eden_base::run_env::GAME_DAT_ENV) else {
            assert!(
                std::env::var("EDEN_REQUIRE_GAME_DAT").as_deref() != Ok("1"),
                "EDEN_REQUIRE_GAME_DAT=1 and EDEN_GAME_DAT is not set"
            );
            println!("SKIPPED -- NOT A PASS: set EDEN_GAME_DAT to a copy of the retail archive");
            return;
        };
        let dat = std::path::PathBuf::from(dat);
        let exe = dat.with_file_name("Gw.exe");
        let mut service =
            StringService::open(&dat, &exe, Language::ENGLISH).expect("string service");
        let mut t = tree();
        let mut ui = WorldUi::default();
        ui.skill_host
            .set_data(SkillData::from_exe(&exe).expect("the skill table"));
        let folder = std::env::temp_dir().join(format!("eden-playable-{}", std::process::id()));
        ui.edit_test_playbook(&mut t, folder, "Bridge");
        let editor = ui
            .playbook
            .editors
            .first()
            .expect("the editor")
            .window
            .window;
        ui.playbook
            .editor_presses
            .push((editor, EditorEvent::PickInclude));
        ui.playbook_names_frame(&mut service);
        ui.playbook_frame(&mut t);
        assert!(ui.playbook.editor_picker.is_none(), "before the names");
        let start = Instant::now();
        while ui.playbook.editor_picker.is_none() {
            assert!(start.elapsed() < Duration::from_secs(60), "never opened");
            std::thread::sleep(Duration::from_millis(5));
            let _ = service.poll();
            ui.playbook_names_frame(&mut service);
            ui.playbook_frame(&mut t);
        }
        println!("the names landed after {:?}", start.elapsed());

        let offered = ui.playable_items().expect("ready");
        let all = ui.skill_items().len();
        println!("{} of {all} player skills offered", offered.len());
        let ids: Vec<u32> = offered
            .iter()
            .filter_map(|i| i.name.and_then(StringKey::table_id))
            .collect();
        for &id in &ids {
            assert!(service.request_in(StringKey::Id(id), Language::ENGLISH));
        }
        let wanted: BTreeSet<u32> = ids.iter().copied().collect();
        let mut names = Vec::new();
        while names.len() < wanted.len() {
            assert!(start.elapsed() < Duration::from_secs(60), "names");
            std::thread::sleep(Duration::from_millis(5));
            let _ = service.poll();
            names.extend(
                service
                    .poll_in(|_, k| matches!(k, StringKey::Id(_)))
                    .into_iter()
                    .map(|(_, l)| l.result.map_or_default(|t| plain_text(&t))),
            );
        }
        let distinct: BTreeSet<&String> = names.iter().collect();
        assert_eq!(distinct.len(), offered.len(), "a name twice");
        assert!(offered.len() < all, "nothing left out");
    }

    /// With no string service the picker still opens, over every player
    /// skill. Fails if it waits for names that never come.
    #[test]
    fn with_no_strings_every_player_skill_is_offered() {
        let mut playable = super::PlayableSkills::default();
        let record = eden_client::skill::SkillRecord {
            id: eden_client::skill::SkillId(1),
            profession: 1,
            ..Default::default()
        };
        let data = SkillData::from_parts(
            vec![eden_client::skill::SkillRecord::default(), record],
            Vec::new(),
            Vec::new(),
            Vec::new(),
        );
        playable.feed(&mut StringService::unavailable(), || Some(data));
        assert_eq!(playable.ids(), Some(&BTreeSet::from([1])));
    }
}
