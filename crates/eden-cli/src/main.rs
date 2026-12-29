//! The `eden` executable: it says that this process is the client (only
//! that one may go live), then runs the program, `eden_cli::main`.

#![cfg_attr(not(test), windows_subsystem = "windows")]

fn main() -> std::process::ExitCode {
    eden_link::net::LiveDial::this_is_the_client();
    eden_cli::main()
}
