use std::io::Write as _;
use std::sync::{Arc, Mutex};
use std::time::Instant;

use eden_client::map_content::files::{JoinMessage, MapFiles};
use eden_link::game::MapJoinEvent;

use super::{
    CHARACTER_ENV, EMAIL_ENV, MapFilesTap, PASSWORD_ENV, join_message, map_containers, sweep_login,
};

const EMAIL: &str = "sweep-account@example.invalid";
const PASSWORD: &str = "correct horse battery staple 7741";
const CHARACTER: &str = "Sweeper Of Maps";

fn env(key: &str) -> Option<String> {
    match key {
        EMAIL_ENV => Some(EMAIL.to_owned()),
        PASSWORD_ENV => Some(PASSWORD.to_owned()),
        CHARACTER_ENV => Some(CHARACTER.to_owned()),
        _ => None,
    }
}

/// A `MakeWriter` into a shared buffer.
#[derive(Clone, Default)]
struct Buffer(Arc<Mutex<Vec<u8>>>);

impl std::io::Write for Buffer {
    fn write(&mut self, bytes: &[u8]) -> std::io::Result<usize> {
        self.0.lock().expect("no panic").extend_from_slice(bytes);
        Ok(bytes.len())
    }
    fn flush(&mut self) -> std::io::Result<()> {
        Ok(())
    }
}

impl<'a> tracing_subscriber::fmt::MakeWriter<'a> for Buffer {
    type Writer = Self;
    fn make_writer(&'a self) -> Self::Writer {
        self.clone()
    }
}

fn holds_a_secret(text: &str) -> bool {
    [EMAIL, PASSWORD, CHARACTER]
        .iter()
        .any(|secret| text.contains(secret))
}

/// Fails when a credential reaches the log (a `Debug` of the login, the error
/// naming a value) or the cache file. The values are literals no other code
/// produces.
#[test]
fn the_credentials_never_reach_the_log_or_the_cache_file() {
    let log = Buffer::default();
    let subscriber = tracing_subscriber::fmt()
        .with_writer(log.clone())
        .with_max_level(tracing::Level::TRACE)
        .finish();
    let dir = std::env::temp_dir().join(format!("eden-sweep-creds-{}", std::process::id()));
    let path = dir
        .join("cache")
        .join(eden_client::map_content::files::CACHE_FILE);
    tracing::subscriber::with_default(subscriber, || {
        let login = sweep_login(env).expect("all three set");
        // Everything a careless caller could print.
        tracing::info!(
            email = ?login.email,
            password = ?login.password,
            character = ?login.character,
            "the wrapped credentials, printed"
        );
        let shown = format!(
            "{:?} {:?} {:?}",
            login.email, login.password, login.character
        );
        assert!(!holds_a_secret(&shown), "a Debug printed a value");
        let mut tap = MapFilesTap::new(
            MapFiles::default(),
            Some(path.clone()),
            [157_179].into_iter().collect(),
        );
        tap.link_changed(12_345);
        tap.record(
            &[
                JoinMessage::MapData { map_id: 220 },
                JoinMessage::LoadMap {
                    map_file_id: 157_179,
                },
            ],
            Instant::now(),
        );
        drop(login);
    });
    let _ = log.clone().flush();
    let logged = String::from_utf8_lossy(&log.0.lock().expect("no panic")).into_owned();
    assert!(!logged.is_empty(), "the subscriber saw the event");
    assert!(
        !holds_a_secret(&logged),
        "the log holds a credential: {logged}"
    );
    let written = std::fs::read_to_string(&path).expect("the cache was written");
    assert!(written.contains("220\t157179\tload\t12345"), "{written}");
    assert!(!holds_a_secret(&written));
    let _ = std::fs::remove_dir_all(&dir);
}

#[test]
fn a_missing_credential_is_named_by_its_variable_only() {
    let only_email = |k: &str| (k == EMAIL_ENV).then(|| EMAIL.to_owned());
    assert_eq!(sweep_login(only_email).err(), Some(PASSWORD_ENV));
    let empty = |k: &str| (k == EMAIL_ENV).then(String::new);
    assert_eq!(sweep_login(empty).err(), Some(EMAIL_ENV));
    assert_eq!(sweep_login(|_| None).err(), Some(EMAIL_ENV));
}

#[test]
fn the_map_sweep_cache_lists_both_ids_of_each_map() {
    let text = "# Eden map sweep cache, v1.\nkey\t1\t2\t3\n10682\t380764\t768\t384\n99\t\t0\t0\n";
    let got: Vec<u32> = map_containers(text).into_iter().collect();
    assert_eq!(got, vec![99, 10_682, 380_764]);
}

#[test]
fn every_join_event_converts() {
    assert_eq!(
        join_message(MapJoinEvent::Manifest {
            kind: 3,
            mission: 4,
            version: 9,
            files: vec![1]
        }),
        Some(JoinMessage::Manifest {
            kind: 3,
            mission: 4,
            files: vec![1]
        })
    );
    assert_eq!(
        join_message(MapJoinEvent::PrefetchBatch(vec![(1, 2)])),
        Some(JoinMessage::PrefetchBatch(vec![(1, 2)]))
    );
}
