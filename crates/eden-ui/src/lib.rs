//! The game's user interface: the frame tree, its widgets, windows and
//! screens, from login and character select to the in-game HUD, laid out and
//! drawn as renderer-neutral draw lists. What it shows is a function of
//! `eden-client` values, so its tests need no window.
//!
//! # What is here
//!
//! | Module | What it is |
//! |---|---|
//! | [`canvas`] | the launcher's CPU canvas |
//! | [`demo`] | a synthetic snapshot, so the character select can be run with no account data of any kind |
//! | [`game`] | the client-faithful game-UI layer |
//!
//! # What is deliberately not here
//!
//! - **No window, no event loop, no swapchain.** The input plumbing and the
//!   mesh upload are in `eden-platform` and `eden-render`. This crate names
//!   `egui`, `eden-core`, `eden-client` and a JPEG decoder — not `winit`, not
//!   `vulkano`, not `eden-render`, not `eden-platform`.
//! - **No `tracing`, so no diagnostics leave this crate as a log line**, and
//!   no wire. Something to report is returned. That makes *render, never log*
//!   mechanical: a `&str` in a crate with no logging facade has no route to a
//!   sink.
//! - **No composition.** Nothing here builds a `PregameCharacters` from
//!   game messages or from the session machine. The composition root wires those.

pub mod canvas;
pub mod demo;
pub mod game;

pub use demo::{demo_characters, demo_labels};
