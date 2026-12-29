//! Compiles eden-render's GLSL shaders to SPIR-V, or verifies the checked-in `.spv`.
//!
//! Eden does not use `vulkano-shaders`: it build-depends on `shaderc-sys`, which
//! needs `CMake` and a C++ compiler, and that fires on Windows too. So the `.spv`
//! artefacts are committed beside their `.vert`/`.frag`/`.comp` sources and the
//! compiler is a *developer tool*, not a dependency. This example is the
//! documented rebuild command, and `--check` is the guard: a rebuild-and-compare
//! step that fails when a `.spv` has drifted from the source next to it.
//!
//! ```text
//! cargo run -p eden-render --example build-shaders                # rebuild the .spv
//! cargo run -p eden-render --example build-shaders -- --check     # rebuild to a temp dir, compare
//! ```
//!
//! Options: `--check`, `--require-compiler`, `--glslang <exe>`.
//!
//! **Why the version is pinned, and why a mismatch skips rather than fails.**
//! glslang stamps its own generator magic word into SPIR-V header word 2 and is
//! free to change instruction selection between releases, so "same source" does
//! not imply "same bytes" across compiler versions. A byte comparison is
//! therefore only meaningful against the exact version that produced the
//! committed files. Two failure shapes are possible and they are not the same
//! failure:
//!
//! * compiler absent, or a different version: SKIP, exit 0, say so loudly. A
//!   developer without the tool is not a drifted shader.
//! * pinned version present, bytes differ: FAIL, exit 1.
//!
//! The skip is deliberately noisy and deliberately not a pass: a check that
//! reports success because it did not run is a defect. CI must therefore install
//! the pinned glslang and run with `--require-compiler`, which turns the skip into
//! a failure. Without that flag in CI the guard is decorative.
//!
//! Get the compiler from the Khronos glslang releases page
//! (<https://github.com/KhronosGroup/glslang/releases/tag/16.6.0>); it is a
//! single self-contained executable and needs no install. Point the example at it
//! with `--glslang` or the `GLSLANG` environment variable if it is not on `PATH`.

use std::path::{Path, PathBuf};
use std::process::{Command, ExitCode};

/// The version the committed `.spv` files were produced by, exactly as glslang
/// prints it: `<spirv-generator-version>:<glslang-version>`. Both halves matter:
/// the generator number is written into SPIR-V header word 2, so a glslang built
/// with a different generator id produces different bytes from identical source.
/// Bumping this means rebuilding and committing every artefact in the same change.
const PINNED_VERSION: &str = "11:16.6.0";

/// Versions known to produce byte-identical output to [`PINNED_VERSION`].
///
/// This is not a relaxation of the pin; it is the pin's own question answered
/// directly. None is listed: `11:16.4.0` folds a constant differently in
/// `dx9s.vert`. The list decides whether to attempt the comparison, never
/// whether it passed: `--check` still compares.
///
/// If `--check --require-compiler` fails on a machine holding the real pin, do
/// NOT rebuild-and-commit: diff the SPIR-V. If the only differences are the
/// generator magic in header word 2 and instruction selection, that is a version
/// difference and belongs in this list, not in a new set of committed bytes.
const SAME_OUTPUT_VERSIONS: &[&str] = &[];

/// Vulkan 1.0 SPIR-V 1.0: the renderer's floor is plain Vulkan 1.0 plus the
/// portability subset, so the shaders must not require anything newer.
const TARGET_ENV: &str = "vulkan1.0";

/// Source extensions and the glslang stage each compiles as.
const STAGES: &[(&str, &str)] = &[("vert", "vert"), ("frag", "frag"), ("comp", "comp")];

/// `-D` variants of a source, built beside it: (output, source, defines). The
/// OIT pass's fragment stage is `mesh_bindless.frag` under `GAME_OIT`
/// (`crate::oit`); the prepass normal target and the indirect shadow normals have alpha-tested (`CUTOUT`)
/// and posed (`POSED`) builds; a weather batch's soft fade over the scene depth
/// is `particle.frag` under `GAME_SOFT`; what glows leaves its depth for the
/// screen's light under `GAME_GLOW` (`crate::glow`); Day and Night's water is `water.frag`
/// under `GAME_DAY`, and the water that knows its depth under `GAME_WATER_DEPTH`
/// (`crate::water::depth`); under `GAME_DAY` too is the client's sky it tints; the sky it paints
/// instead is `day_sky.frag` under `GAME_PAINTED`.
const VARIANTS: &[(&str, &str, &[&str])] = &[
    (
        "mesh_bindless_oit.frag.spv",
        "mesh_bindless.frag",
        &["GAME_OIT"],
    ),
    (
        "mesh_bindless_glow.frag.spv",
        "mesh_bindless.frag",
        &["GAME_GLOW"],
    ),
    ("particle_glow.frag.spv", "particle.frag", &["GAME_GLOW"]),
    (
        "prepass_nrm_cutout.frag.spv",
        "prepass_nrm.frag",
        &["CUTOUT"],
    ),
    (
        "shadow_indirect_nrm_posed.vert.spv",
        "shadow_indirect_nrm.vert",
        &["POSED"],
    ),
    (
        "shadow_indirect_nrm_cutout.frag.spv",
        "shadow_indirect_nrm.frag",
        &["CUTOUT"],
    ),
    ("particle_soft.frag.spv", "particle.frag", &["GAME_SOFT"]),
    ("water_day.frag.spv", "water.frag", &["GAME_DAY"]),
    ("water_depth.frag.spv", "water.frag", &["GAME_WATER_DEPTH"]),
    (
        "water_day_depth.frag.spv",
        "water.frag",
        &["GAME_DAY", "GAME_WATER_DEPTH"],
    ),
    (
        "day_sky_painted.frag.spv",
        "day_sky.frag",
        &["GAME_PAINTED"],
    ),
    ("sky_day.vert.spv", "sky.vert", &["GAME_DAY"]),
    ("sky_day.frag.spv", "sky.frag", &["GAME_DAY"]),
    (
        "cloud_shell_day.vert.spv",
        "cloud_shell.vert",
        &["GAME_DAY"],
    ),
    (
        "cloud_shell_day.frag.spv",
        "cloud_shell.frag",
        &["GAME_DAY"],
    ),
    (
        "cloud_sheet_day.vert.spv",
        "cloud_sheet.vert",
        &["GAME_DAY"],
    ),
    (
        "cloud_sheet_day.frag.spv",
        "cloud_sheet.frag",
        &["GAME_DAY"],
    ),
];

/// Plain builds whose artefact is named otherwise: `dx9s.vert` is the DX9S
/// translator's record form only (`dx9s::record`).
const RENAMED: &[(&str, &str)] = &[("dx9s.vert", "dx9s_record.vert.spv")];

/// The text glslang's `--version` puts before its version.
const VERSION_LABEL: &str = "Glslang Version:";

/// The command-line options.
#[derive(Default)]
struct Options {
    /// Do not write; rebuild to a temp dir and compare against the committed files.
    check: bool,
    /// Treat a missing or mismatched compiler as a failure rather than a skip.
    require_compiler: bool,
    /// The glslang executable.
    glslang: Option<PathBuf>,
}

/// One build: the source, the committed `.spv`, and its defines.
struct BuildItem {
    source: PathBuf,
    out: PathBuf,
    defines: Vec<String>,
}

fn main() -> ExitCode {
    let options = match parse(std::env::args().skip(1)) {
        Ok(options) => options,
        Err(message) => {
            eprintln!("error: {message}");
            eprintln!("usage: build-shaders [--check] [--require-compiler] [--glslang <exe>]");
            return ExitCode::from(2);
        }
    };
    run(&options)
}

/// The options from `args`.
fn parse(mut args: impl Iterator<Item = String>) -> Result<Options, String> {
    let mut options = Options::default();
    while let Some(arg) = args.next() {
        match arg.as_str() {
            "--check" => options.check = true,
            "--require-compiler" => options.require_compiler = true,
            "--glslang" => {
                let path = args.next().ok_or("--glslang needs a path")?;
                options.glslang = Some(PathBuf::from(path));
            }
            other => return Err(format!("unknown argument {other:?}")),
        }
    }
    Ok(options)
}

/// The workspace root (for printed paths) and the shader directory.
fn dirs() -> (PathBuf, PathBuf) {
    let crate_dir = PathBuf::from(env!("CARGO_MANIFEST_DIR"));
    let root = crate_dir
        .parent()
        .and_then(Path::parent)
        .map_or_else(|| crate_dir.clone(), Path::to_path_buf);
    (root, crate_dir.join("shaders"))
}

/// `path` relative to `root` where it lies under it.
fn shown(path: &Path, root: &Path) -> String {
    path.strip_prefix(root)
        .unwrap_or(path)
        .display()
        .to_string()
}

/// The glslang stage of `path`, by its extension.
fn stage_of(path: &Path) -> Option<&'static str> {
    let ext = path.extension()?.to_str()?;
    STAGES
        .iter()
        .find(|(e, _)| *e == ext)
        .map(|&(_, stage)| stage)
}

/// The shader sources under `dir`, sorted.
fn sources(dir: &Path) -> Vec<PathBuf> {
    let mut found: Vec<PathBuf> = std::fs::read_dir(dir).map_or_default(|entries| {
        entries
            .filter_map(Result::ok)
            .map(|e| e.path())
            .filter(|p| p.is_file() && stage_of(p).is_some())
            .collect()
    });
    found.sort();
    found
}

/// Every build: each source to its `.spv`, then [`VARIANTS`].
fn builds(files: &[PathBuf], dir: &Path) -> Vec<BuildItem> {
    let plain = files.iter().map(|source| {
        let name = source
            .file_name()
            .map_or_default(|n| n.to_string_lossy().into_owned());
        let out = RENAMED
            .iter()
            .find(|(from, _)| *from == name)
            .map_or_else(|| format!("{name}.spv"), |(_, to)| (*to).to_owned());
        BuildItem {
            source: source.clone(),
            out: dir.join(out),
            defines: Vec::new(),
        }
    });
    let variants = VARIANTS.iter().map(|&(out, source, defines)| BuildItem {
        source: dir.join(source),
        out: dir.join(out),
        defines: defines.iter().map(|d| (*d).to_owned()).collect(),
    });
    plain.chain(variants).collect()
}

/// `name` on `PATH`, as `shutil.which` finds it.
fn which(name: &str) -> Option<PathBuf> {
    let path = std::env::var_os("PATH")?;
    let names = if cfg!(windows) {
        vec![format!("{name}.exe"), name.to_owned()]
    } else {
        vec![name.to_owned()]
    };
    std::env::split_paths(&path)
        .flat_map(|dir| names.iter().map(move |n| dir.join(n)))
        .find(|candidate| candidate.is_file())
}

/// A usable glslang and the version it reports, either possibly absent.
fn find_glslang(explicit: Option<&Path>) -> (Option<PathBuf>, Option<String>) {
    let candidate = explicit
        .map(Path::to_path_buf)
        .or_else(|| std::env::var_os("GLSLANG").map(PathBuf::from))
        .or_else(|| which("glslang"))
        .or_else(|| which("glslangValidator"));
    let Some(path) = candidate else {
        return (None, None);
    };
    let Ok(output) = Command::new(&path).arg("--version").output() else {
        return (None, None);
    };
    let text = String::from_utf8_lossy(&output.stdout);
    let version = text.find(VERSION_LABEL).and_then(|at| {
        text.get(at.saturating_add(VERSION_LABEL.len())..)?
            .split_whitespace()
            .next()
            .map(str::to_owned)
    });
    (Some(path), version)
}

/// Compiles `item.source` to `out`.
fn compile_one(glslang: &Path, item: &BuildItem, out: &Path) -> Result<(), String> {
    let stage = stage_of(&item.source)
        .ok_or_else(|| format!("{}: not a shader source", item.source.display()))?;
    let status = Command::new(glslang)
        .args(["-S", stage, "--target-env", TARGET_ENV])
        .args(item.defines.iter().map(|d| format!("-D{d}")))
        .arg("-o")
        .arg(out)
        .arg(&item.source)
        .status()
        .map_err(|e| format!("{}: {e}", glslang.display()))?;
    if status.success() {
        Ok(())
    } else {
        Err(format!(
            "glslang failed on {} ({status})",
            item.source.display()
        ))
    }
}

/// Builds or checks the GLSL `.spv` beside their sources.
#[allow(
    clippy::too_many_lines,
    reason = "one pass over the shader list, in order"
)]
fn run(options: &Options) -> ExitCode {
    let (root, dir) = dirs();
    let files = sources(&dir);
    if files.is_empty() {
        eprintln!("error: no shader sources under {}", dir.display());
        return ExitCode::FAILURE;
    }

    let (glslang, version) = find_glslang(options.glslang.as_deref());
    let version_shown = format!("{version:?}");
    let problem = match (&glslang, version.as_deref()) {
        (None, _) => Some("glslang not found on PATH, in $GLSLANG, or via --glslang".to_owned()),
        (Some(_), Some(v)) if SAME_OUTPUT_VERSIONS.contains(&v) => {
            // Not the pin, but byte-identical to it. The comparison
            // below is the check, and fails loudly if this version differs on
            // a shader added since the measurement.
            println!(
                "NOTE: glslang {v:?} is not the pin {PINNED_VERSION:?} but is recorded as \
                 byte-identical to it; comparing anyway, which is the check that actually \
                 matters."
            );
            None
        }
        (Some(path), v) if v != Some(PINNED_VERSION) => Some(format!(
            "glslang at {} reports version {version_shown}, but the committed .spv were \
             produced by {PINNED_VERSION:?}; a byte comparison across versions is not \
             meaningful",
            path.display()
        )),
        (Some(_), _) => None,
    };

    if let Some(problem) = problem {
        if options.require_compiler {
            eprintln!("FAIL: {problem}");
            return ExitCode::FAILURE;
        }
        eprintln!(
            "SKIPPED -- NOT A PASS: {problem}.\n         {} shader(s) were NOT verified. \
             Install glslang {PINNED_VERSION} and re-run;\n         CI must use \
             --require-compiler so this path cannot be mistaken for success.",
            files.len()
        );
        return ExitCode::SUCCESS;
    }
    let Some(glslang) = glslang else {
        return ExitCode::FAILURE;
    };

    if !options.check {
        for item in builds(&files, &dir) {
            if let Err(e) = compile_one(&glslang, &item, &item.out) {
                eprintln!("error: {e}");
                return ExitCode::FAILURE;
            }
            println!("built {}", shown(&item.out, &root));
        }
        return ExitCode::SUCCESS;
    }

    let tmp = std::env::temp_dir().join(format!("eden-build-shaders-{}", std::process::id()));
    if let Err(e) = std::fs::create_dir_all(&tmp) {
        eprintln!("error: {}: {e}", tmp.display());
        return ExitCode::FAILURE;
    }
    let mut drifted = Vec::new();
    let mut failed = None;
    for item in builds(&files, &dir) {
        let Some(name) = item.out.file_name() else {
            continue;
        };
        let fresh = tmp.join(name);
        if let Err(e) = compile_one(&glslang, &item, &fresh) {
            failed = Some(e);
            break;
        }
        match (std::fs::read(&item.out), std::fs::read(&fresh)) {
            (Err(_), _) => drifted.push(format!("{}: missing", shown(&item.out, &root))),
            (Ok(committed), Ok(built)) if committed == built => {}
            _ => drifted.push(format!(
                "{}: differs from a fresh build of {}",
                shown(&item.out, &root),
                item.source
                    .file_name()
                    .map_or_default(|n| n.to_string_lossy().into_owned())
            )),
        }
    }
    let _ = std::fs::remove_dir_all(&tmp);
    if let Some(e) = failed {
        eprintln!("error: {e}");
        return ExitCode::FAILURE;
    }

    if !drifted.is_empty() {
        eprintln!("FAIL: checked-in SPIR-V has drifted from its source:");
        for line in &drifted {
            eprintln!("  {line}");
        }
        eprintln!(
            "Rebuild with `cargo run -p eden-render --example build-shaders` and commit the \
             result."
        );
        return ExitCode::FAILURE;
    }

    println!(
        "ok: {} shader(s) match a fresh glslang {} build",
        files.len(),
        version.unwrap_or_default()
    );
    ExitCode::SUCCESS
}
