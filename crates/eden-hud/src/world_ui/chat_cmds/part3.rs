//! GWToolbox's chat commands part 3 in the world, built on what
//! Eden holds:
//!
//! - `/config` (`eden_client::qol::config_cmd`): Eden's switches.
//! - `/exportskills` (`eden_client::qol::skill_export`): every skill's
//!   texts decoded (in batches: the string service keeps at most
//!   `MAX_WIRES` wire texts), then `skills.json` written under Eden's data
//!   root (`EDEN_SKILLS_JSON` names the file) and the chat line.
//!
//! Eden-original glue; the rules are the `eden_client::qol` modules'.

use eden_feeds::wire_release::release_all;
use std::time::Instant;

use eden_client::qol::{config_cmd, skill_export};
use eden_client::skill::{SkillData, SkillId};
use eden_client::ui_strings::{StringKey, StringService, WireHandle};
use eden_ui::game::Resources;
use eden_ui::game::strings::{StringState, plain_text};

use super::super::WorldUi;

/// `EDEN_SKILLS_JSON`: the export's file (else `skills.json` in Eden's
/// data root).
const EXPORT_ENV: &str = "EDEN_SKILLS_JSON";
/// **OURS**: skills asked per batch (two wire texts each, under the
/// string service's `MAX_WIRES`).
const BATCH: usize = 1000;

/// One skill of the batch in flight: its index and its asks.
#[derive(Debug)]
struct Asked {
    index: usize,
    name: Option<u32>,
    description: Option<WireHandle>,
    concise: Option<WireHandle>,
}

/// `/exportskills` in progress (`export_pending`).
#[derive(Debug)]
struct Export {
    data: SkillData,
    /// The next skill to ask for.
    next: usize,
    batch: Vec<Asked>,
    /// When the batch was asked (its timeout, `kExportDecodeTimeout`).
    asked_at: Instant,
    /// Each skill's object, in id order.
    objects: Vec<String>,
    incomplete: usize,
}

/// What the part-3 commands keep across frames.
#[derive(Debug, Default)]
pub(crate) struct Part3Host {
    /// `/exportskills` asked (taken by the frame).
    export_asked: bool,
    export: Option<Export>,
    /// `/litecensus all`'s sweep, running on its own thread: its report.
    census: Option<std::sync::mpsc::Receiver<Vec<String>>>,
}

/// `/litecensus`'s archive (Eden's container first, `game_dat` behind it) and
/// the maps' files (the profile's recorded pairs, Kryta's behind them).
fn census_sources(
    game_dat: Option<&std::path::Path>,
    cache: Option<&std::path::Path>,
) -> (
    Option<eden_client::PregameLoader>,
    eden_client::map_content::files::MapFiles,
) {
    let loader = eden_client::PregameLoader::open_container_then_legacy(None, game_dat)
        .inspect_err(|error| tracing::info!(%error, "/litecensus: no archive"))
        .ok();
    let files = eden_client::map_content::files::MapFiles::cached_then_kryta(cache);
    (loader, files)
}

/// One map's census: its file read from `loader`, else none.
fn census_of(
    loader: Option<&eden_client::PregameLoader>,
    files: &eden_client::map_content::files::MapFiles,
    map: u32,
) -> eden_client::qol::lite_census::Census {
    use eden_client::qol::lite_census as lc;
    let file = lc::map_file_of(files, map);
    match loader {
        Some(l) => l.lite_census(map, file),
        None => lc::census_one(map, file, None, false),
    }
}

/// `/litecensus all`'s sweep over maps `0..count`: each distinct file once,
/// at most `budget` (0: all) read; the report's lines.
fn sweep_report(
    loader: Option<&eden_client::PregameLoader>,
    files: &eden_client::map_content::files::MapFiles,
    count: u32,
    budget: u32,
) -> Vec<String> {
    use eden_client::qol::lite_census as lc;
    let started = Instant::now();
    let mut sweep = lc::Sweep::new(count, loader.is_some());
    let mut seen = std::collections::BTreeSet::new();
    for map in 0..count {
        let file = lc::map_file_of(files, map);
        if file == 0 {
            continue;
        }
        sweep.resolved = sweep.resolved.saturating_add(1);
        if !seen.insert(file) {
            continue;
        }
        if budget != 0 && sweep.files_read >= budget {
            sweep.over_budget = sweep.over_budget.saturating_add(1);
            continue;
        }
        sweep.files_read = sweep.files_read.saturating_add(1);
        sweep.add(&census_of(loader, files, map));
    }
    sweep.finish(count, started.elapsed().as_millis())
}

/// A key's plain text: `None` while pending; empty when it failed.
fn text_of(res: &mut Resources, key: StringKey) -> Option<String> {
    match res.strings().get(key) {
        StringState::Pending => None,
        StringState::Ready(text) => Some(plain_text(&text)),
        StringState::Failed(_) => Some(String::new()),
    }
}

impl WorldUi {
    /// `CmdConfig` over Eden's switches: the writes through the Options
    /// model (saved, as the Options window's), then the lines.
    pub(super) fn cmd_config(&mut self, args: &[String]) {
        let out = {
            let options = &self.options;
            config_cmd::run(args, &|id| options.pref(id), &|id| options.loaded_pref(id))
        };
        for (id, value) in out.writes {
            tracing::info!(?id, value, "/config: the switch set");
            self.options.set_pref(id, value);
        }
        for line in &out.lines {
            self.cmd_text(line);
        }
    }

    /// `CmdSettingViaChatCommand` over Eden's
    /// switches, written through the Options model as `/config`'s.
    pub(super) fn cmd_tb_setting(&mut self, args: &[String]) {
        let out = {
            let options = &self.options;
            config_cmd::tb_setting(args, &|id| options.pref(id))
        };
        for (id, value) in out.writes {
            tracing::info!(?id, value, "/tb_setting: the switch set");
            self.options.set_pref(id, value);
        }
        for line in &out.lines {
            self.cmd_text(line);
        }
    }

    /// `CmdLiteCensus` → `MapLights::ChatCommand`: one map's census (the
    /// given id, else the current map) in chat (16 lights) and the log
    /// (256), or `all [max]`'s sweep (the report in the log, the chat from
    /// its summary). The archive is opened for the command (Eden's
    /// container first, `EDEN_GAME_DAT` behind it, no network); a map's file
    /// is the profile's recorded pair, Kryta's behind it (as the explorer's).
    pub(super) fn cmd_lite_census(&mut self, args: &[String]) {
        use eden_client::qol::lite_census::{self as lc, CensusArg};
        let game_dat = eden_base::profile::game_dat();
        let cache = eden_base::profile::data_file(eden_client::setup::import::CACHE_DIR);
        match lc::parse(args) {
            CensusArg::One(map) => {
                let map = map.or(self.alcohol.mission()).unwrap_or(0);
                let (loader, files) = census_sources(game_dat.as_deref(), cache.as_deref());
                let c = census_of(loader.as_ref(), &files, map);
                for line in lc::format_census(&c, lc::LOG_LISTED) {
                    tracing::info!("[litecensus] {line}");
                }
                for line in lc::format_census(&c, lc::CHAT_LISTED) {
                    self.cmd_text(&line);
                }
                if let Some(line) = lc::further_line(c.parsed) {
                    self.cmd_text(&line);
                }
            }
            CensusArg::All(budget) => {
                self.cmd_text(&lc::sweep_line(budget != 0));
                let count =
                    u32::try_from(eden_base::game_tables::exe_tables().0.len()).unwrap_or(0);
                // Several hundred map parses: on their own thread, so the
                // frame (and the game connection) goes on; the frame takes
                // the report when it is done.
                let (tx, rx) = std::sync::mpsc::channel();
                let spawned = std::thread::Builder::new()
                    .name("litecensus".to_owned())
                    .spawn(move || {
                        let (loader, files) = census_sources(game_dat.as_deref(), cache.as_deref());
                        let _ = tx.send(sweep_report(loader.as_ref(), &files, count, budget));
                    });
                match spawned {
                    Ok(_) => self.chat_cmds_part3.census = Some(rx),
                    Err(error) => tracing::info!(%error, "/litecensus: no sweep thread"),
                }
            }
        }
    }

    /// `/litecensus all`'s report, once its thread is done: every line in
    /// the log, the chat from its summary.
    fn lite_census_frame(&mut self) {
        use eden_client::qol::lite_census as lc;
        let Some(rx) = self.chat_cmds_part3.census.as_ref() else {
            return;
        };
        let report = match rx.try_recv() {
            Ok(report) => report,
            Err(std::sync::mpsc::TryRecvError::Empty) => return,
            Err(std::sync::mpsc::TryRecvError::Disconnected) => Vec::new(),
        };
        self.chat_cmds_part3.census = None;
        for line in &report {
            tracing::info!("[litecensus] {line}");
        }
        let from = report.iter().position(|l| l == lc::SUMMARY).unwrap_or(0);
        for line in report.iter().skip(from) {
            self.cmd_text(line);
        }
    }

    /// `CmdExportSkills` → `ExportToJSON`: ignored while one is in flight.
    pub(super) fn cmd_export_skills(&mut self) {
        if self.chat_cmds_part3.export.is_some() {
            return;
        }
        self.chat_cmds_part3.export_asked = true;
    }

    /// One frame: the export's batch asked, its texts taken once landed (or
    /// at its timeout), the file written after the last.
    pub(in super::super) fn chat_cmds_part3_frame(
        &mut self,
        res: &mut Resources,
        service: &mut StringService,
    ) {
        self.lite_census_frame();
        if std::mem::take(&mut self.chat_cmds_part3.export_asked) {
            if let Some(data) = self.skill_host.data().filter(|d| !d.is_empty()) {
                tracing::info!(skills = data.len(), "/exportskills: decoding");
                self.chat_cmds_part3.export = Some(Export {
                    data,
                    next: 0,
                    batch: Vec::new(),
                    asked_at: Instant::now(),
                    objects: Vec::new(),
                    incomplete: 0,
                });
            } else {
                tracing::info!("/exportskills: no skill table");
            }
        }
        let Some(mut export) = self.chat_cmds_part3.export.take() else {
            return;
        };
        if export.batch.is_empty() {
            ask_batch(&mut export, service);
        }
        let timed_out =
            export.asked_at.elapsed().as_secs_f32() >= skill_export::DECODE_TIMEOUT_SECS;
        let mut texts = Vec::with_capacity(export.batch.len());
        for asked in &export.batch {
            let name = asked.name.map(|id| text_of(res, StringKey::Id(id)));
            let description = asked.description.map(|h| text_of(res, StringKey::Wire(h)));
            let concise = asked.concise.map(|h| text_of(res, StringKey::Wire(h)));
            let landed = [name.clone(), description.clone(), concise.clone()]
                .iter()
                .all(|t| t.as_ref().is_none_or(Option::is_some));
            if !landed && !timed_out {
                self.chat_cmds_part3.export = Some(export);
                return;
            }
            let get = |t: Option<Option<String>>| t.flatten().unwrap_or_default();
            texts.push((
                asked.index,
                skill_export::Texts {
                    name: get(name),
                    description: get(description),
                    concise: get(concise),
                    complete: landed,
                },
            ));
        }
        for asked in std::mem::take(&mut export.batch) {
            release_all(service, asked.description.into_iter().chain(asked.concise));
        }
        for (index, text) in texts {
            let Some(row) = u32::try_from(index)
                .ok()
                .and_then(|i| export.data.raw_row(SkillId(i)))
            else {
                continue;
            };
            export.incomplete = export
                .incomplete
                .saturating_add(usize::from(!text.complete));
            export.objects.push(skill_export::skill_json(row, &text));
        }
        if export.next < export.data.len() {
            self.chat_cmds_part3.export = Some(export);
            return;
        }
        self.write_skill_export(&export);
    }

    /// `WriteJsonFile`: the document written, the chat line.
    fn write_skill_export(&mut self, export: &Export) {
        let now = std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .map_or(0, |d| i64::try_from(d.as_secs()).unwrap_or(0));
        let doc =
            skill_export::export_json(&export.objects, export.data.len(), export.incomplete, now);
        let path = if cfg!(any(test, feature = "test-support")) {
            None
        } else {
            eden_base::profile::local_file(EXPORT_ENV, skill_export::FILE_NAME)
        };
        let Some(path) = path else {
            tracing::info!("/exportskills: no data folder; nothing written");
            return;
        };
        if let Some(dir) = path.parent() {
            let _ = std::fs::create_dir_all(dir);
        }
        match std::fs::write(&path, doc.as_bytes()) {
            Ok(()) => {
                tracing::info!(
                    skills = export.objects.len(),
                    incomplete = export.incomplete,
                    "/exportskills: written"
                );
                let line = skill_export::done_line(
                    &shown_path(&path, eden_base::profile::process_env),
                    export.incomplete,
                    export.objects.len(),
                    self.chat_language(),
                );
                self.cmd_text(&line);
            }
            Err(error) => tracing::warn!(%error, "/exportskills: the file did not write"),
        }
    }
}

/// `path` for a chat line: the home folder and the user's name masked
/// ([`eden_base::redact::redact`]), the marks in round brackets, as the
/// chat reads `<...>` as a tag and draws nothing for it.
fn shown_path(path: &std::path::Path, env: impl Fn(&str) -> Option<String>) -> String {
    eden_base::redact::redact(&path.display().to_string(), env)
        .replace('<', "(")
        .replace('>', ")")
}

/// The next [`BATCH`] skills asked: the name by id, the description and
/// concise as GWToolbox's coded strings.
fn ask_batch(export: &mut Export, service: &mut StringService) {
    let end = export.next.saturating_add(BATCH).min(export.data.len());
    for index in export.next..end {
        let Some(row) = u32::try_from(index)
            .ok()
            .and_then(|i| export.data.raw_row(SkillId(i)))
        else {
            continue;
        };
        let (name, description, concise) = skill_export::text_ids(row);
        let mut wire =
            |id: u32| skill_export::text_wire_text(row, id).map(|text| service.submit_wire(text));
        let description = wire(description);
        let concise = wire(concise);
        export.batch.push(Asked {
            index,
            name: (name != 0).then_some(name),
            description,
            concise,
        });
    }
    export.next = end;
    export.asked_at = Instant::now();
}

#[cfg(test)]
mod tests {
    use super::super::super::WorldUi;
    use super::shown_path;

    /// `/exportskills`' line names the file without the home folder or the
    /// user, and holds nothing the chat would take for a tag. Catches the
    /// user's name in the chat, or a mark that is not drawn.
    #[test]
    fn the_exports_path_names_no_user() {
        let env = |var: &str| match var {
            "USERPROFILE" => Some("C:\\Users\\alice".to_owned()),
            "USERNAME" => Some("alice".to_owned()),
            _ => None,
        };
        let shown = |path: &str| shown_path(std::path::Path::new(path), env);
        assert_eq!(
            shown("C:\\Users\\alice\\AppData\\Local\\Eden\\skills.json"),
            "(home)\\AppData\\Local\\Eden\\skills.json"
        );
        assert_eq!(shown("D:\\alice\\skills.json"), "D:\\(user)\\skills.json");
        assert_eq!(shown("D:\\eden\\skills.json"), "D:\\eden\\skills.json");
    }

    /// `/litecensus all` returns at once with its sweep running on its own
    /// thread; a later frame takes the report. Fails if the command runs
    /// the sweep itself: nothing is left for a frame to take.
    #[test]
    fn litecensus_all_runs_off_the_frame() {
        let mut ui = WorldUi::default();
        ui.cmd_lite_census(&["all".to_owned(), "1".to_owned()]);
        assert!(ui.chat_cmds_part3.census.is_some(), "the sweep runs");
        // A short report in the sweep's place, so no sweep is waited for.
        let (tx, rx) = std::sync::mpsc::channel();
        tx.send(vec!["done".to_owned()]).expect("the frame's end");
        ui.chat_cmds_part3.census = Some(rx);
        ui.lite_census_frame();
        assert!(ui.chat_cmds_part3.census.is_none(), "the report is taken");
    }
}
