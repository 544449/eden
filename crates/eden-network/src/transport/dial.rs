//! The dial policy: which hosts any Eden socket may reach. **Loopback only,
//! unless this run selected live.**
//!
//! Every contact with a host of the game's servers is a deliberate per-run choice.
//! Nothing in the code enforced it:
//! `TcpTransport` resolved and dialled any string, `UreqTransport` went to any
//! origin, and a default somewhere upstream was always the live host. This
//! module is the one gate both transports consult, and it runs **before name
//! resolution** — a refused host is never looked up, so the refusal cannot
//! leak even a DNS query.
//!
//! # What counts as loopback
//!
//! The same rule as `eden_portal::HostConfig::is_loopback`, so the two guards
//! cannot disagree: `localhost` in any ASCII case, or an IP **literal** that
//! is loopback (`127.0.0.0/8`, `::1`, with or without IPv6 brackets). **Any
//! other name is refused even if it would resolve to loopback** — deciding
//! that would need the lookup this gate exists to prevent.
//!
//! # The permit, and who can mint one
//!
//! Anything else needs a [`LiveDial`]. It has one constructor,
//! [`LiveDial::from_selection`], and that constructor takes **no
//! argument that could carry the decision** — the [`LiveSelection`] only
//! names which check to run. It requires the process to have said that it is
//! the client ([`LiveDial::this_is_the_client`], the first act of the `eden`
//! program's `main`; the file's name does not matter), then requires that run
//! to have selected live itself: [`LiveDial::FLOW_ENV`] `=` [`LiveDial::LIVE_FLOW`] for the
//! session flow, or [`LiveDial::IMAGE_SWITCH`] on its command line for the
//! bootstrap image, or the user's pick in this process's own launcher window
//! ([`LiveSelection::Launcher`]).
//! Selecting live is the user's choice. So:
//!
//! - **A test cannot mint one.** A test binary never runs the program's
//!   `main`, so it is not the client, whatever its name, environment or
//!   arguments. The mark's one call is in that `main`; the live-dial check
//!   refuses any other, **in test code too**.
//! - **A library cannot mint one on its own.** It can call the constructor, but
//!   the constructor only succeeds inside `eden-cli` on a run the user
//!   started live. No config field and no response value reaches it.
//! - **`eden-cli` is the intended caller**, once per run, at the point it is
//!   about to go live. The permit is neither `Clone` nor `Copy` and is lent by
//!   reference; it dies with the caller.
//!
//! ## The protection is the runtime gate, not the crate graph
//!
//! Stated plainly because the opposite is the natural assumption: **crate
//! edges do not restrict who can mint a permit.** A `pub use` of [`LiveDial`]
//! — `eden-link` re-exports it so `eden-cli` never names `eden-network` —
//! re-exports its constructor with it, and any crate that can name the type
//! can call [`LiveDial::from_selection`]. What protects a live dial
//! is the constructor's **runtime** gate: *this process* is the client, and
//! its run selected live.
//!
//! One mechanical check backs it up: the live-dial check fails unless
//! every non-test call of the constructor in the workspace is in
//! `crates/eden-cli`, and there is at most one — so a second minting site is a
//! failed check and a review, not a quiet addition.
//!
//! What this cannot stop is code that the user's live run executes deciding
//! to dial somewhere else with the permit it was lent. That is a review
//! question, not a type question, and it is why the permit is lent to a
//! transport at construction ([`super::tcp::TcpTransport::with_live_dial`])
//! rather than passed per connect.

use std::ffi::OsStr;
use std::net::IpAddr;
use std::sync::OnceLock;

use crate::error::NetworkError;

/// Set once this process has said that it is the client
/// ([`LiveDial::this_is_the_client`]).
static CLIENT: OnceLock<()> = OnceLock::new();

/// Whether `host` may be dialled without a [`LiveDial`].
///
/// Decided on the string alone, with no lookup; see the module docs.
#[must_use]
pub fn is_loopback_host(host: &str) -> bool {
    if host.eq_ignore_ascii_case("localhost") {
        return true;
    }
    let literal = host
        .strip_prefix('[')
        .and_then(|h| h.strip_suffix(']'))
        .unwrap_or(host);
    literal.parse::<IpAddr>().is_ok_and(|ip| ip.is_loopback())
}

/// Why a dial was refused. Carries **no host**: a refused host may be a
/// server-supplied address (`AtoC 9`), which is redacted.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
#[non_exhaustive]
pub enum DialRefusal {
    /// A non-loopback host, and no [`LiveDial`] was lent.
    NotLoopback,
    /// The process is not the client ([`LiveDial::this_is_the_client`]).
    NotTheClient,
    /// The process did not select live ([`LiveSelection`]).
    NotSelected,
    /// This crate's **test build** refused a non-loopback host — the
    /// `test_fence`, below the policy. Never produced outside `cfg(test)`.
    TestFence,
}

impl DialRefusal {
    /// A fixed phrase for the error's `Display`.
    #[must_use]
    pub const fn as_str(self) -> &'static str {
        match self {
            Self::NotLoopback => "the host is not loopback and no live-dial permit was given",
            Self::NotTheClient => "only the Eden program itself may dial live hosts",
            Self::NotSelected => {
                "this run did not select live (EDEN_FLOW=live, -image or the launcher)"
            }
            Self::TestFence => "a test may reach only loopback hosts",
        }
    }
}

/// The test-build hard fence, called by both transports **after**
/// the policy and independently of it.
///
/// It is a separate call, so removing or inverting the policy leaves it standing, and in
/// this crate's test build it admits **loopback only**. It is stricter than "loopback,
/// TEST-NET or `.invalid`" would be: with TEST-NET admitted, a removed policy would let
/// the refusal tests try a connect to `192.0.2.1` and a DNS lookup of `.invalid`.
/// Loopback-only makes a removed policy a failing test and nothing on the wire. Outside
/// `cfg(test)` it is the identity, so it costs production nothing and changes no
/// behaviour there.
///
/// **Its reach is this crate's own tests.** A downstream crate's tests link
/// the non-test build; those are covered by the source scans
/// (`tests::no_connecting_test_names_a_real_host` here and in
/// `eden-account`) and by their own use of loopback only.
///
/// # Errors
///
/// [`NetworkError::DialRefused`] with [`DialRefusal::TestFence`], test builds
/// only.
#[cfg(test)]
pub(crate) fn test_fence(host: &str) -> Result<(), NetworkError> {
    if is_loopback_host(host) {
        Ok(())
    } else {
        Err(NetworkError::DialRefused {
            reason: DialRefusal::TestFence,
        })
    }
}

/// See the `cfg(test)` twin: outside this crate's test build, nothing.
///
/// # Errors
///
/// Never.
#[cfg(not(test))]
#[allow(
    clippy::unnecessary_wraps,
    reason = "the signature is the test twin's, so the call sites are identical in both builds"
)]
pub(crate) const fn test_fence(_host: &str) -> Result<(), NetworkError> {
    Ok(())
}

/// The user's permission, for this run, to dial non-loopback hosts.
///
/// See the module docs for why only `eden-cli`'s own process can hold one.
#[derive(Debug)]
pub struct LiveDial {
    _sealed: (),
}

/// Which of the user's three live selections a permit is asked for. It
/// names what [`LiveDial::from_selection`] verifies; it grants nothing.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum LiveSelection {
    /// The live session flow: [`LiveDial::FLOW_ENV`] `=` [`LiveDial::LIVE_FLOW`].
    LiveFlow,
    /// The bootstrap image: [`LiveDial::IMAGE_SWITCH`] on the command line.
    Image,
    /// The user's pick in this process's own launcher window: **Live**, or a download.
    Launcher(LauncherPick),
}

/// The proof that this process's launcher window took the user's pick.
/// A click is neither an environment variable nor an
/// argument, and setting `EDEN_FLOW` from a running event loop is unsound
/// (`set_var` with threads alive), so the pick is a value.
///
/// **What protects it is a source gate, as for the mint:**
/// the live-dial check requires exactly one non-test call of
/// [`Self::from_launcher_window`] in the workspace, in
/// `crates/eden-cli/src/launcher/`, where the launcher's "user pressed Live"
/// request is carried out. The client rule still applies: the permit is
/// minted only inside `eden-cli` ([`LiveDial::from_selection`]).
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub struct LauncherPick {
    _sealed: (),
}

impl LauncherPick {
    /// The pick. Its one non-test call is the launcher's (see the type).
    #[must_use]
    pub const fn from_launcher_window() -> Self {
        Self { _sealed: () }
    }
}

impl LiveDial {
    /// The variable that selects `eden-cli`'s session flow.
    pub const FLOW_ENV: &'static str = "EDEN_FLOW";

    /// [`Self::FLOW_ENV`]'s value for the live flow.
    pub const LIVE_FLOW: &'static str = "live";

    /// Retail's bootstrap switch, without its prefix (`eden_client::args`).
    pub const IMAGE_SWITCH: &'static str = "image";

    /// Says that this process is the client, which the permit needs. The first
    /// act of the `eden` program's `main` and called nowhere else, no test
    /// included: a process that says it can mint a permit (module docs).
    pub fn this_is_the_client() {
        CLIENT.get_or_init(|| ());
    }

    /// Mints the permit from the **process's own** mark, environment and
    /// command line (module docs).
    ///
    /// # Errors
    ///
    /// [`NetworkError::DialRefused`] with [`DialRefusal::NotTheClient`] or
    /// [`DialRefusal::NotSelected`].
    pub fn from_selection(selection: LiveSelection) -> Result<Self, NetworkError> {
        if CLIENT.get().is_none() && !is_android_app() {
            return Err(NetworkError::DialRefused {
                reason: DialRefusal::NotTheClient,
            });
        }
        let selected = match selection {
            LiveSelection::LiveFlow => {
                flow_selects_live(std::env::var_os(Self::FLOW_ENV).as_deref())
            }
            LiveSelection::Image => args_select_image(std::env::args_os().skip(1)),
            LiveSelection::Launcher(_) => true,
        };
        if !selected {
            return Err(NetworkError::DialRefused {
                reason: DialRefusal::NotSelected,
            });
        }
        Ok(Self { _sealed: () })
    }
}

/// Android: the app is a library with no `main` of its own, so the client is
/// known by the app's process name (`/proc/self/cmdline`), Eden's package.
fn is_android_app() -> bool {
    #[cfg(target_os = "android")]
    {
        const APP_PACKAGE: &[u8] = b"dev.eden";
        std::fs::read("/proc/self/cmdline")
            .is_ok_and(|cmdline| cmdline.split(|&b| b == 0).next() == Some(APP_PACKAGE))
    }
    #[cfg(not(target_os = "android"))]
    false
}

/// Whether [`LiveDial::FLOW_ENV`]'s value selects the live flow — the same
/// exact match `eden-cli`'s `ui_flow::requested` makes.
fn flow_selects_live(value: Option<&OsStr>) -> bool {
    value.is_some_and(|v| v == LiveDial::LIVE_FLOW)
}

/// Whether an argument turns retail's image switch on: the prefix run of `-`
/// and `/` stripped, an optional `+`, the name ASCII case folded — the
/// spellings `eden_client::args::parse` reads as `Mode::Image`.
fn args_select_image(args: impl Iterator<Item = std::ffi::OsString>) -> bool {
    const PREFIXES: [char; 2] = ['-', '/'];
    const ON_SUFFIX: char = '+';
    args.into_iter().any(|arg| {
        arg.to_str().is_some_and(|token| {
            let Some(body) = token
                .starts_with(PREFIXES)
                .then(|| token.trim_start_matches(PREFIXES))
            else {
                return false;
            };
            let name = body.strip_suffix(ON_SUFFIX).unwrap_or(body);
            name.eq_ignore_ascii_case(LiveDial::IMAGE_SWITCH)
        })
    })
}

/// The policy check both transports run before resolving anything.
///
/// # Errors
///
/// [`NetworkError::DialRefused`] with [`DialRefusal::NotLoopback`].
pub fn check(host: &str, permit: Option<&LiveDial>) -> Result<(), NetworkError> {
    if permit.is_some() || is_loopback_host(host) {
        Ok(())
    } else {
        Err(NetworkError::DialRefused {
            reason: DialRefusal::NotLoopback,
        })
    }
}

#[cfg(test)]
mod tests {
    use std::ffi::{OsStr, OsString};

    use super::{
        DialRefusal, LauncherPick, LiveDial, LiveSelection, args_select_image, check,
        flow_selects_live, is_loopback_host, test_fence,
    };
    use crate::error::NetworkError;

    /// The retail hosts are refused by the policy **as a pure function** —
    /// no transport, no socket — so a removed policy fails this and sends
    /// nothing. These are the only real game-server names allowed in this crate's
    /// tests.
    #[test]
    fn the_retail_hosts_are_refused_by_the_policy_itself() {
        let mut retail: Vec<String> = (1..=12)
            .map(|n| format!("File{n}.ArenaNetworks.com"))
            .collect();
        retail.extend(
            [
                "Auth1.ArenaNetworks.com",
                "webgate.ncplatform.net",
                "account.arena.net",
                "geodc.arenanetworks.com",
            ]
            .map(str::to_owned),
        );
        for host in &retail {
            assert!(
                matches!(
                    check(host, None),
                    Err(NetworkError::DialRefused {
                        reason: DialRefusal::NotLoopback
                    })
                ),
                "{host}"
            );
        }
    }

    /// The fence admits only hosts that cannot be a machine of the game's servers.
    #[test]
    fn the_test_fence_admits_loopback_only() {
        for ok in ["127.0.0.1", "localhost", "::1", "[::1]"] {
            assert!(test_fence(ok).is_ok(), "{ok}");
        }
        for refused in [
            "Auth1.ArenaNetworks.com",
            "webgate.ncplatform.net",
            "192.0.2.1",
            "203.0.113.7",
            "auth.invalid",
            "8.8.8.8",
            "",
        ] {
            assert!(
                matches!(
                    test_fence(refused),
                    Err(NetworkError::DialRefused {
                        reason: DialRefusal::TestFence
                    })
                ),
                "{refused}"
            );
        }
    }

    /// No test that constructs or drives a transport may name a real
    /// host of the game's servers, because removing the gate it tests would dial it.
    /// Scans every test region under `src/`. The needles are split so this test's
    /// own source does not match them.
    #[test]
    fn no_connecting_test_names_a_real_host() {
        let drivers = [
            concat!("Tcp", "Transport"),
            concat!("Ureq", "Transport"),
            concat!("Rustls", "Transport"),
            concat!("Byte", "Stream"),
            concat!(".con", "nect("),
            concat!(".exe", "cute("),
        ];
        let hosts = [
            concat!("arenanetworks", ".com"),
            concat!("ncplatform", ".net"),
            concat!("arena", ".net"),
            concat!("guildwars", ".com"),
        ];
        let src = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("src");
        let mut stack = vec![src];
        let mut offenders = Vec::new();
        let mut scanned = 0usize;
        while let Some(dir) = stack.pop() {
            for entry in std::fs::read_dir(&dir).expect("src is readable") {
                let path = entry.expect("entry").path();
                if path.is_dir() {
                    stack.push(path);
                    continue;
                }
                if path.extension().is_none_or(|e| e != "rs") {
                    continue;
                }
                let text = std::fs::read_to_string(&path).expect("utf-8 source");
                let whole_file = path.file_name().is_some_and(|n| n == "tests.rs");
                // The test region is the `#[cfg(test)]` that opens a test
                // MODULE, not the first one: a `cfg(test)` item elsewhere
                // (the fence, a test-only variant) is production code.
                let module_start = text.match_indices("#[cfg(test)]").find_map(|(at, m)| {
                    text[at + m.len()..]
                        .trim_start()
                        .starts_with("mod ")
                        .then_some(at)
                });
                let tests = if whole_file {
                    text.as_str()
                } else {
                    match module_start {
                        Some(at) => &text[at..],
                        None => continue,
                    }
                };
                scanned += 1;
                if !drivers.iter().any(|d| tests.contains(d)) {
                    continue;
                }
                for (n, line) in tests.lines().enumerate() {
                    let lower = line.to_ascii_lowercase();
                    if hosts.iter().any(|h| lower.contains(h)) {
                        offenders.push(format!("{}: test line {n}: {line}", path.display()));
                    }
                }
            }
        }
        assert!(scanned > 10, "the scan found only {scanned} test regions");
        assert!(offenders.is_empty(), "{offenders:#?}");
    }

    #[test]
    fn loopback_is_localhost_or_a_loopback_literal_and_nothing_else() {
        for yes in [
            "localhost",
            "LocalHost",
            "127.0.0.1",
            "127.255.0.9",
            "::1",
            "[::1]",
        ] {
            assert!(is_loopback_host(yes), "{yes}");
        }
        for no in [
            "192.0.2.1",
            "auth.invalid",
            "Auth1.ArenaNetworks.com",
            "File3.ArenaNetworks.com",
            "localhost.",
            "localhost.example",
            "127.0.0.1.nip.io",
            "0.0.0.0",
            "::ffff:127.0.0.1",
            "[127.0.0.1",
            "",
        ] {
            assert!(!is_loopback_host(no), "{no}");
        }
    }

    #[test]
    fn a_non_loopback_host_without_a_permit_is_refused() {
        assert!(matches!(
            check("192.0.2.1", None),
            Err(NetworkError::DialRefused {
                reason: DialRefusal::NotLoopback
            })
        ));
        assert!(check("127.0.0.1", None).is_ok());
    }

    /// A test binary never says it is the client, so no selection mints a permit —
    /// whatever `EDEN_FLOW` the shell left set, and **the launcher's pick
    /// included** (`Launcher` mints inside `eden-cli` only),
    /// although that selection is always "selected".
    ///
    /// Fails when the client check is dropped: `Launcher` mints here.
    #[test]
    fn a_test_process_cannot_mint_a_permit() {
        for selection in [
            LiveSelection::LiveFlow,
            LiveSelection::Image,
            LiveSelection::Launcher(LauncherPick::from_launcher_window()),
        ] {
            assert!(
                matches!(
                    LiveDial::from_selection(selection),
                    Err(NetworkError::DialRefused {
                        reason: DialRefusal::NotTheClient
                    })
                ),
                "{selection:?}"
            );
        }
    }

    #[test]
    fn only_eden_flow_live_selects_the_live_flow() {
        assert!(flow_selects_live(Some(OsStr::new("live"))));
        for no in ["", "Live", "LIVE", "live ", "offline", "image"] {
            assert!(!flow_selects_live(Some(OsStr::new(no))), "{no}");
        }
        assert!(!flow_selects_live(None));
    }

    #[test]
    fn the_image_switch_is_read_as_eden_client_reads_it() {
        let args = |list: &[&str]| -> bool {
            args_select_image(
                list.iter()
                    .map(|a| OsString::from(*a))
                    .collect::<Vec<_>>()
                    .into_iter(),
            )
        };
        for yes in [
            &["-image"][..],
            &["/image"],
            &["--IMAGE"],
            &["-image+"],
            &["-x", "-Image"],
        ] {
            assert!(args(yes), "{yes:?}");
        }
        for no in [
            &[][..],
            &["image"],
            &["-images"],
            &["-image-"],
            &["-noimage"],
            &["--image-off"],
        ] {
            assert!(!args(no), "{no:?}");
        }
    }

    /// The refusal names no host, in any rendering.
    #[test]
    fn a_refusal_renders_no_host() {
        let err = check("File3.ArenaNetworks.com", None).unwrap_err();
        for rendered in [err.to_string(), format!("{err:?}"), format!("{err:#?}")] {
            assert!(!rendered.contains("File3"), "{rendered}");
            assert!(!rendered.contains("ArenaNetworks"), "{rendered}");
        }
    }
}
