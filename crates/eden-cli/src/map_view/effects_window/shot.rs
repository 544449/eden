//! `EDEN_EFFWIN_SHOT=<dir>` beside `EDEN_MAP`: the Effects window, headless
//! (the in-window check, done with no window), and the census timed. A dev
//! tool.
//!
//! ```text
//! EDEN_GAME_DAT=<archive> EDEN_MAP=<file id> EDEN_EFFWIN_SHOT=<dir> [EDEN_SHOT_SIZE=WxH] eden-cli
//! ```
//!
//! The index is read and the census run on this thread, as the window's
//! threads do (the census line reported, its time the cold one of this
//! process). Then one picture per [`STEPS`] entry: the window after its
//! switches, over a plain backdrop (the stage is the map shots' job).
//!
//! Eden-original.

use std::path::Path;
use std::process::ExitCode;

use crate::agent_view::viewer_play::stage::{StageLook, StageStats};
use crate::agent_view::viewer_play::transport::PlayClock;
use eden_client::effect_index::structure::Structure;
use eden_client::effect_index::{EffectEntry, EffectKind, KindFilter, UsedBy};
use eden_render::OffscreenUi;

use super::{CensusState, EffectsWindow, IndexState, census, census_line, read_index};
use crate::epaint_adapter::UiFrame;

/// The output directory. See the module docs.
pub(crate) const SHOT_ENV: &str = "EDEN_EFFWIN_SHOT";
/// egui passes per picture: the window sizes itself on the first, the
/// skill icons come a few a pass.
const PASSES: usize = 12;
/// The longest the map list's sweep is waited for.
const SWEEP_WAIT: std::time::Duration = std::time::Duration::from_mins(30);
/// The backdrop.
const CLEAR: [f32; 4] = [0.08, 0.09, 0.11, 1.0];

/// One picture: its name, the search, the kind and used-by filters, and the
/// row selected (by position in the rows shown).
struct Step {
    name: &'static str,
    search: &'static str,
    kind: KindFilter,
    used_by: UsedBy,
    row: usize,
    sort: Option<(usize, bool)>,
}

/// The pictures.
const STEPS: [Step; 7] = [
    Step {
        name: "all",
        search: "",
        kind: KindFilter::All,
        used_by: UsedBy::Any,
        row: 3,
        sort: None,
    },
    Step {
        name: "skills",
        search: "fire",
        kind: KindFilter::Only(EffectKind::Effect),
        used_by: UsedBy::Skill,
        row: 0,
        sort: None,
    },
    Step {
        name: "models",
        search: "",
        kind: KindFilter::Only(EffectKind::Model),
        used_by: UsedBy::Prop,
        row: 0,
        sort: Some((4, true)),
    },
    Step {
        name: "map",
        search: "m",
        kind: KindFilter::All,
        used_by: UsedBy::Any,
        row: 0,
        sort: None,
    },
    // The Skills tab: name search, the first row's timeline.
    Step {
        name: "skilltab",
        search: "fireball",
        kind: KindFilter::All,
        used_by: UsedBy::Any,
        row: 0,
        sort: None,
    },
    // The window resized to the screen: the list and inspector grow.
    Step {
        name: "wide",
        search: "",
        kind: KindFilter::All,
        used_by: UsedBy::Any,
        row: 3,
        sort: None,
    },
    // The Skills tab resized, its icons.
    Step {
        name: "skillicons",
        search: "fire",
        kind: KindFilter::All,
        used_by: UsedBy::Any,
        row: 0,
        sort: None,
    },
];

/// Whether step `name` is a Skills tab picture.
fn skills_step(name: &str) -> bool {
    matches!(name, "skilltab" | "skillicons")
}

/// `EDEN_MAP` + [`SHOT_ENV`]: the pictures, then exit.
pub(crate) fn run(file_id: u32, dir: &Path) -> ExitCode {
    crate::headless_picture::run(|| shoot(file_id, dir))
}

#[allow(
    clippy::too_many_lines,
    clippy::default_trait_access,
    clippy::arithmetic_side_effects,
    reason = "one shot pass"
)]
fn shoot(file_id: u32, dir: &Path) -> Result<(), String> {
    std::fs::create_dir_all(dir).map_err(|e| format!("{}: {e}", dir.display()))?;
    let request = crate::map_shot::shoot::ShotRequest::from_env()?;
    let extent = request.extent;
    let loader = crate::map_load::loaders::map_loader().ok_or("no asset chain; see above")?;
    let started = std::time::Instant::now();
    let index = read_index()?;
    crate::report(&format_args!(
        "effwin: index {} entries in {:.2} s",
        index.entries().len(),
        started.elapsed().as_secs_f32()
    ));
    // The explorer's whole list: its sweep, cached per archive.
    let mut list = super::super::list::MapList::new();
    list.start_sweep();
    list.finish_sweep(SWEEP_WAIT);
    let maps = list.listed_maps();
    crate::report(&format_args!(
        "effwin: {} maps listed, map {file_id} among them: {}",
        maps.len(),
        maps.contains(&file_id)
    ));
    let files: Vec<u32> = index
        .entries()
        .iter()
        .flat_map(|e| [e.file, e.tame_file])
        .collect();
    let source = loader.asset_source();
    let started = std::time::Instant::now();
    let listed = maps.clone();
    let (uses, timings) = census::run(&source, &maps, &files, &|_| {});
    crate::report(&format_args!(
        "effwin: {} (all {:.1} s)",
        census_line(&uses, timings),
        started.elapsed().as_secs_f32()
    ));
    let index = index.with_uses(uses);
    let blank = index.blank_counts();
    crate::report(&format_args!(
        "effwin: of {} effect and aura entries, {} files unread, {} with no cloud or \
         lightning, {} with every emitter on a parent's vertices",
        blank.entries, blank.unread, blank.no_emitters, blank.vertex_only
    ));
    let named = |vertex: bool| -> Vec<String> {
        let blank = |m: eden_client::effect_index::Emitters| {
            if vertex { m.vertex_only() } else { !m.any() }
        };
        index
            .entries()
            .iter()
            .filter(|e| e.kind != EffectKind::Model)
            .filter(|e| index.emitters_of(e.file).is_some_and(blank))
            .map(|e| format!("{} {}", e.kind.as_str(), e.id))
            .collect()
    };
    crate::report(&format_args!(
        "effwin: vertex-bound: {}",
        named(true).join(", ")
    ));
    let empty = named(false);
    crate::report(&format_args!(
        "effwin: no emitters (first 30 of {}): {}",
        empty.len(),
        empty
            .iter()
            .take(30)
            .cloned()
            .collect::<Vec<_>>()
            .join(", ")
    ));

    let ctx = egui::Context::default();
    ctx.all_styles_mut(|style| style.animation_time = 0.0);
    let mut ui = OffscreenUi::headless(extent).map_err(|e| e.to_string())?;
    let size = crate::headless_picture::egui_size(extent);
    for step in &STEPS {
        let search = if step.search == "m" {
            // `EDEN_MAP` when listed, else the first listed map placing an
            // emitter.
            let shown = |map: u32| {
                let query = eden_client::effect_index::Query::Map(map);
                !index
                    .search(&query, KindFilter::All, UsedBy::Any)
                    .is_empty()
            };
            let map = std::iter::once(file_id)
                .chain(listed.iter().copied())
                .find(|&m| shown(m))
                .unwrap_or(file_id);
            format!("m{map}")
        } else {
            step.search.to_owned()
        };
        let query = eden_client::effect_index::Query::parse(&search);
        let mut rows = index.search(&query, step.kind, step.used_by);
        if let Some((column, descending)) = step.sort {
            super::sort_rows(&index, &mut rows, column, descending);
        }
        let selected = rows.get(step.row).copied();
        let skills_tab = skills_step(step.name);
        let skill_rows = super::skills_tab::rows(&index, &query);
        if skills_tab {
            for &at in skill_rows.iter().take(12) {
                let cells = super::skills_tab::cells(&index, at);
                crate::report(&format_args!("effwin skill: {}", cells.join(" | ")));
            }
        }
        let skill_selected = skill_rows
            .get(step.row)
            .and_then(|&at| index.skills().get(at))
            .map(|s| s.id)
            .filter(|_| skills_tab);
        let structure = selected
            .and_then(|s| index.entries().get(s))
            .map(|e| (e.file, Structure::read(source.as_ref(), e.file)));
        let mut window = EffectsWindow {
            sort: step.sort,
            structure,
            // The skills step shows the transport as a held play would.
            clock: match step.name {
                "skills" => Some(PlayClock {
                    elapsed: 0.62,
                    length: 1.5,
                    paused: true,
                    speed: 0.5,
                    seeking: false,
                }),
                "skilltab" | "skillicons" => Some(PlayClock {
                    elapsed: 1.8,
                    length: 2.5,
                    paused: true,
                    speed: 1.0,
                    seeking: false,
                }),
                _ => None,
            },
            dummy: step.name == "skills",
            // ... with the stage's look on and a live count.
            look: StageLook {
                markers: step.name == "skills",
                floor: step.name == "skills",
                ab: step.name == "skills",
            },
            // ... and the authoring view of the selected file, read headless.
            authoring: match (step.name, selected.and_then(|s| index.entries().get(s))) {
                ("skills", Some(&EffectEntry { file, .. })) => {
                    let frame = crate::agent_view::api::headless_authoring(file, 1.5);
                    if let Some(view) = frame.view.as_ref() {
                        for c in &view.clouds {
                            crate::report(&format_args!(
                                "effwin authoring: cloud {}: {} emitters, texture {:?}, \
                                 swatch {:?}, life {:.2}",
                                c.cloud,
                                c.emitters,
                                c.texture,
                                c.swatch.as_ref().map(|s| s.size),
                                c.curves.life
                            ));
                        }
                    }
                    frame
                }
                _ => Default::default(),
            },
            // ... with cloud 0's live sliders open on an edit.
            mute: if step.name == "skills" {
                let file = selected
                    .and_then(|s| index.entries().get(s))
                    .map(|e| e.file);
                let mut mute = super::authoring::MuteState::for_file(file);
                mute.editing = Some(0);
                let edit = eden_client::agent_model::clouds::CloudEdit {
                    size: 2.0,
                    rate: 3.0,
                    ..eden_client::agent_model::clouds::CloudEdit::NONE
                };
                mute.set_edit(0, edit);
                mute
            } else {
                super::authoring::MuteState::default()
            },
            // ... with two stars and a recent list (no profile file read).
            browse: {
                let text = "fav effect 50\nfav effect 332\nrecent effect 332\nrecent skill 186\n";
                let mut browse = super::browse::Browse::from_text(text);
                browse.selected(super::browse::Key::Entry(EffectKind::Effect, 332));
                browse
            },
            stats: StageStats {
                particles: if step.name == "skills" { 214 } else { 0 },
                bounds: None,
                ab_foot: None,
            },
            // The skilltab step opens the sequencer as a held play shows it:
            // the playhead at 1.8 s, two events played (their lengths known).
            sequencer_open: skills_tab,
            shot_size: matches!(step.name, "wide" | "skillicons")
                .then(|| size - egui::vec2(16.0, 60.0)),
            lengths: if skills_tab {
                vec![Some(1.2), None, Some(1.0), None]
            } else {
                Vec::new()
            },
            skills_tab,
            skill_selected,
            search,
            kind: step.kind,
            used_by: step.used_by,
            census: CensusState::Over(None),
            selected,
            index: IndexState::Ready(index.clone()),
            ..EffectsWindow::default()
        };
        let path = dir.join(format!("effwin-{file_id}-{}.png", step.name));
        if !picture(&ctx, &mut ui, extent, &path, |ui| {
            window.show(ui, true, &list);
        })? {
            continue;
        }
        crate::report(&format_args!(
            "effwin {}: {} rows -> {}",
            step.name,
            rows.len(),
            path.display()
        ));
    }
    exit_shots(&ctx, &mut ui, extent, dir)
}

/// The explorer's exit bar (`exit_bar`), each kind over the backdrop: the
/// detached view's, and the launcher explorer's after a first Esc.
fn exit_shots(
    ctx: &egui::Context,
    ui: &mut OffscreenUi,
    extent: [u32; 2],
    dir: &Path,
) -> Result<(), String> {
    use super::super::exit_bar::{self, ExitKind};
    for (name, kind, armed) in [
        ("back", ExitKind::BackToGame, false),
        ("launcher", ExitKind::ExitExplorer, true),
    ] {
        let path = dir.join(format!("effwin-exit-{name}.png"));
        if !picture(ctx, ui, extent, &path, |ui| {
            exit_bar::show(ui.ctx(), kind, armed);
        })? {
            continue;
        }
        crate::report(&format_args!(
            "effwin exit {name} ({}) -> {}",
            kind.label(),
            path.display()
        ));
    }
    Ok(())
}

/// [`PASSES`] egui passes of `build` over the backdrop, written to `path`;
/// `false` for none.
fn picture(
    ctx: &egui::Context,
    ui: &mut OffscreenUi,
    extent: [u32; 2],
    path: &Path,
    build: impl FnMut(&mut egui::Ui),
) -> Result<bool, String> {
    use crate::headless_picture::{egui_passes, egui_size, render, write_png};
    let (output, textures) = egui_passes(ctx, egui_size(extent), PASSES, build);
    let Some(mut output) = output else {
        return Ok(false);
    };
    let primitives = ctx.tessellate(std::mem::take(&mut output.shapes), 1.0);
    let frame = UiFrame::from_primitives(&primitives, 1.0);
    let meshes = frame.meshes();
    let segments = frame.segments(&meshes);
    let pixels = render(ui, CLEAR, None, segments, &textures).map_err(|e| e.to_string())?;
    write_png(path, pixels, extent)?;
    Ok(true)
}
