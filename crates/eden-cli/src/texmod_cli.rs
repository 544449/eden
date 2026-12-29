//! `eden-cli texmod …`: the offline texture-pack tools,
//! ahead of the retail command
//! line (retail has no such verb, so nothing it parses is taken).
//!
//! ```text
//! eden-cli texmod scan <archive> [<out.tsv>]   every texture record's gMod hash
//! eden-cli texmod hash <archive> <file-id>      one record's
//! eden-cli texmod pack <pack.tpf|.zip|.dds>    a pack's entries and their hashes
//! ```
//!
//! Each reads only the paths given (`eden_client::texmod_scan`). A row is
//! `0x<hash>\t<file id>\t<container>\t<format>\t<w>x<h>`; a pack row is
//! `0x<hash>\t<entry name>`.

use std::ffi::OsString;
use std::io::Write;
use std::path::Path;
use std::process::ExitCode;

use eden_client::texmod_scan::{ScanRow, hash_file, list_pack, scan};

/// The verb that selects these tools.
const VERB: &str = "texmod";

/// Exit codes: done, failed, a usage error.
const EXIT_OK: u8 = 0;
const EXIT_FAILED: u8 = 1;
const EXIT_USAGE: u8 = 2;

const USAGE: &str = "usage: eden-cli texmod scan <Gw.dat> [<out.tsv>] | \
                     texmod hash <Gw.dat> <file-id> | texmod pack <pack file>";

/// Runs the tools when `args` (the command line after the program) starts
/// with `texmod`; `None` otherwise, and the retail parse goes on.
pub(crate) fn intercept(args: &[OsString]) -> Option<ExitCode> {
    let (verb, rest) = args.split_first()?;
    (verb.as_os_str() == VERB).then(|| ExitCode::from(run(rest)))
}

fn row_line(row: &ScanRow) -> String {
    format!(
        "{:#010x}\t{}\t{}\t{}\t{}x{}",
        row.crc32, row.file_id, row.container, row.format, row.width, row.height
    )
}

fn run(args: &[OsString]) -> u8 {
    let arg = |i: usize| args.get(i).map(Path::new);
    let tool = args.first().and_then(|a| a.to_str());
    match (tool, arg(1), arg(2)) {
        (Some("scan"), Some(dat), out) => run_scan(dat, out),
        (Some("hash"), Some(dat), Some(id)) => {
            let Some(id) = id.to_str().and_then(parse_id) else {
                let _lost = writeln!(std::io::stderr(), "{USAGE}");
                return EXIT_USAGE;
            };
            match hash_file(dat, id) {
                Ok(Some(row)) => {
                    let _lost = writeln!(std::io::stdout(), "{}", row_line(&row));
                    EXIT_OK
                }
                Ok(None) => {
                    let _lost = writeln!(
                        std::io::stderr(),
                        "file {id} is no texture this tool hashes"
                    );
                    EXIT_FAILED
                }
                Err(error) => {
                    let _lost = writeln!(std::io::stderr(), "texmod hash: {error}");
                    EXIT_FAILED
                }
            }
        }
        (Some("pack"), Some(pack), None) => match list_pack(pack) {
            Ok(entries) => {
                for (hash, name) in entries {
                    let _lost = writeln!(std::io::stdout(), "{hash:#010x}\t{name}");
                }
                EXIT_OK
            }
            Err(error) => {
                let _lost = writeln!(std::io::stderr(), "texmod pack: {error}");
                EXIT_FAILED
            }
        },
        _ => {
            let _lost = writeln!(std::io::stderr(), "{USAGE}");
            EXIT_USAGE
        }
    }
}

/// A file id, decimal or `0x` hex.
fn parse_id(text: &str) -> Option<u32> {
    match text.strip_prefix("0x").or_else(|| text.strip_prefix("0X")) {
        Some(hex) => u32::from_str_radix(hex, 16).ok(),
        None => text.parse().ok(),
    }
}

/// `texmod scan`: every row to `out` (or stdout), the counts to stderr.
fn run_scan(dat: &Path, out: Option<&Path>) -> u8 {
    let mut sink: Box<dyn Write> = match out {
        Some(path) => match std::fs::File::create(path) {
            Ok(file) => Box::new(std::io::BufWriter::new(file)),
            Err(error) => {
                let _lost = writeln!(
                    std::io::stderr(),
                    "texmod scan: {}: {error}",
                    path.display()
                );
                return EXIT_FAILED;
            }
        },
        None => Box::new(std::io::stdout().lock()),
    };
    let mut write_failed = None;
    let result = scan(dat, &mut |row| {
        if write_failed.is_none()
            && let Err(error) = writeln!(sink, "{}", row_line(row))
        {
            write_failed = Some(error);
        }
    });
    let flushed = sink.flush();
    match (result, write_failed.map_or(flushed, Err)) {
        (Ok(stats), Ok(())) => {
            let _lost = writeln!(
                std::io::stderr(),
                "texmod scan: {} ids, {} textures hashed, {} refused, {} unreadable",
                stats.ids,
                stats.textures,
                stats.refused,
                stats.unreadable
            );
            EXIT_OK
        }
        (Err(error), _) => {
            let _lost = writeln!(std::io::stderr(), "texmod scan: {error}");
            EXIT_FAILED
        }
        (_, Err(error)) => {
            let _lost = writeln!(std::io::stderr(), "texmod scan: writing: {error}");
            EXIT_FAILED
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Only `texmod` is taken; the retail line goes on untouched.
    #[test]
    fn only_the_texmod_verb_is_intercepted() {
        assert!(intercept(&[]).is_none());
        assert!(intercept(&[OsString::from("-image")]).is_none());
        assert!(intercept(&[OsString::from("texmod")]).is_some(), "usage");
        assert_eq!(parse_id("0x1F"), Some(31));
        assert_eq!(parse_id("31"), Some(31));
        assert_eq!(parse_id("x"), None);
        assert_eq!(run(&[OsString::from("bogus")]), EXIT_USAGE);
    }
}
