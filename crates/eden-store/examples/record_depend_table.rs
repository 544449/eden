//! Offline backfill: record which dependency table a container was built
//! against, for a container `-image` built before it recorded that itself.
//!
//! ```text
//! cargo run -p eden-store --example record_depend_table -- <container root> <depend table id> [latest exe id]
//! ```
//!
//! The ids come from the `-image` run's own log (`the file service announced
//! its ids`, `depend_table=... latest_exe=...`). The table must already be in
//! the container and parse as a dependency table, or nothing is written. The container's writer is
//! taken, so this refuses while another process holds it (a running `-image`), and it closes
//! cleanly. No network. Run it on a copy of the container first.
//!
//! See `eden_store::provisioning_record` and
//! `eden_store::backfill_provisioning_record`.

use std::path::PathBuf;
use std::process::ExitCode;

fn main() -> ExitCode {
    let mut args = std::env::args().skip(1);
    let (Some(root), Some(table)) = (args.next(), args.next()) else {
        eprintln!("usage: record_depend_table <container root> <depend table id> [latest exe id]");
        return ExitCode::from(2);
    };
    let Ok(depend_table) = table.parse::<u32>() else {
        eprintln!("the dependency table id must be a decimal u32, got {table:?}");
        return ExitCode::from(2);
    };
    let latest_exe = match args.next().map(|exe| exe.parse::<u32>()) {
        None => 0,
        Some(Ok(exe)) => exe,
        Some(Err(_)) => {
            eprintln!("the executable id must be a decimal u32");
            return ExitCode::from(2);
        }
    };
    match eden_store::backfill_provisioning_record(&PathBuf::from(root), depend_table, latest_exe) {
        Ok(()) => {
            println!("recorded dependency table {depend_table} (exe {latest_exe})");
            ExitCode::SUCCESS
        }
        Err(error) => {
            eprintln!("not recorded: {error}");
            let mut source = std::error::Error::source(&error);
            while let Some(cause) = source {
                eprintln!("  caused by: {cause}");
                source = cause.source();
            }
            ExitCode::FAILURE
        }
    }
}
