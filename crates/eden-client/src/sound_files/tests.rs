//! The reader over a scripted source: it blocks, fails, then answers. No
//! archive and no network.

use std::sync::mpsc::{Receiver, Sender, SyncSender, channel};
use std::sync::{Arc, Mutex};
use std::task::Poll;
use std::thread::ThreadId;
use std::time::{Duration, Instant};

use eden_core::AssetId;
use eden_store::{
    Asset, AssetSource, BoxFuture, Completion, FetchRequest, Presence, Provenance, StoreError,
    Verification,
};

use super::{Fetch, KEEP_LANDED, MAX_FETCHES, SoundFiles, lock};

/// What the source answers a fetch with.
enum Answer {
    Bytes(&'static [u8]),
    NoSuchFile,
    Fails(StoreError),
}

/// A network failure, as a transport with no runtime gives it: nothing is
/// opened and no host is named.
fn down() -> StoreError {
    let error = eden_store::bootstrap_network_only().expect_err("no runtime here");
    assert!(matches!(error, StoreError::Network { .. }));
    error
}

/// A file that came and could not be stored.
fn not_stored() -> StoreError {
    StoreError::Container {
        origin: "scripted",
        error: eden_container::ContainerError::NotFound(AssetId::from_raw(7)),
    }
}

/// A source whose every fetch blocks until the test sends its answer.
#[derive(Debug)]
struct Scripted {
    presence: Mutex<Presence>,
    /// Each fetch's file and thread.
    asked: Mutex<Vec<(u64, ThreadId)>>,
    answers: Mutex<Receiver<Answer>>,
    caller: ThreadId,
}

impl AssetSource for Scripted {
    fn name(&self) -> &'static str {
        "scripted"
    }

    fn fetch(&self, req: FetchRequest) -> BoxFuture<'_, Result<Asset, StoreError>> {
        let thread = std::thread::current().id();
        self.asked
            .lock()
            .expect("asked")
            .push((req.id.raw(), thread));
        // Fails the test at once where a wait would hang it.
        assert!(
            self.probe(req.id) != Presence::Unknown || thread != self.caller,
            "a network fetch on the caller's thread"
        );
        Box::pin(async move {
            let answer = self.answers.lock().expect("answers").recv();
            match answer {
                Ok(Answer::Bytes(bytes)) => Ok(Asset {
                    id: req.id,
                    bytes: Arc::from(bytes),
                    provenance: Provenance::Fixture,
                    verification: Verification::Unchecked,
                }),
                Ok(Answer::NoSuchFile) => Err(StoreError::NotFound {
                    id: req.id,
                    origin: "scripted",
                }),
                Ok(Answer::Fails(error)) => Err(error),
                Err(_) => Err(StoreError::Unavailable { origin: "scripted" }),
            }
        })
    }

    fn probe(&self, _: AssetId) -> Presence {
        *self.presence.lock().expect("presence")
    }

    fn fetch_many(&self, _: Vec<AssetId>, _: SyncSender<Completion>) -> BoxFuture<'_, ()> {
        Box::pin(async {})
    }
}

fn scripted(presence: Presence) -> (SoundFiles, Arc<Scripted>, Sender<Answer>) {
    let (answers, receiver) = channel();
    let source = Arc::new(Scripted {
        presence: Mutex::new(presence),
        asked: Mutex::default(),
        answers: Mutex::new(receiver),
        caller: std::thread::current().id(),
    });
    let shared: Arc<dyn AssetSource> = Arc::<Scripted>::clone(&source);
    (SoundFiles::open_source(shared), source, answers)
}

impl Scripted {
    fn count(&self) -> usize {
        self.asked.lock().expect("asked").len()
    }
}

/// Waits (5 s at most) until `done`.
fn until(what: &str, done: impl Fn() -> bool) {
    let began = Instant::now();
    while !done() {
        assert!(began.elapsed() < Duration::from_secs(5), "never: {what}");
        std::thread::sleep(Duration::from_millis(2));
    }
}

/// Waits until `file`'s fetch has ended.
fn ended(files: &SoundFiles, file: u32) {
    until("the fetch ends", || {
        !matches!(
            lock(&files.fetches).files.get(&file),
            Some(Fetch::Running) | None
        )
    });
}

/// A file only the network has is fetched off the caller's thread; while the
/// fetch blocks every poll answers `Pending` and starts no second one. A
/// failure is tried again after 5 s, the next after 10 s, and the file then
/// arrives. Catches a frame waiting on the network, a failure taken as "no such
/// file", a retry every frame, or a pause that does not grow.
#[test]
fn a_failed_fetch_is_tried_again_after_a_growing_pause() {
    let (files, source, answers) = scripted(Presence::Unknown);
    assert_eq!(files.poll(7), Poll::Pending);
    until("the first fetch", || source.count() == 1);
    assert_eq!(files.poll(7), Poll::Pending, "still blocked");

    answers
        .send(Answer::Fails(down()))
        .expect("the fetch listens");
    ended(&files, 7);
    let failed = Instant::now();
    let after = |s| failed + Duration::from_secs(s);
    assert_eq!(files.poll_at(7, failed), Poll::Pending);
    assert_eq!(files.poll_at(7, after(4)), Poll::Pending);
    assert_eq!(source.count(), 1, "not within the pause");
    assert_eq!(files.poll_at(7, after(5)), Poll::Pending);
    until("the second fetch", || source.count() == 2);

    answers
        .send(Answer::Fails(down()))
        .expect("the fetch listens");
    ended(&files, 7);
    let failed = Instant::now();
    let after = |s| failed + Duration::from_secs(s);
    assert_eq!(files.poll_at(7, after(9)), Poll::Pending);
    assert_eq!(source.count(), 2, "the pause grew");
    assert_eq!(files.poll_at(7, after(10)), Poll::Pending);
    until("the third fetch", || source.count() == 3);

    answers
        .send(Answer::Bytes(b"sound"))
        .expect("the fetch listens");
    ended(&files, 7);
    assert_eq!(files.poll(7), Poll::Ready(Some(Arc::from(&b"sound"[..]))));
}

/// "No such file" is the answer from the network and from this machine, and
/// the network is not asked again. Catches a missing file asked for again and
/// again.
#[test]
fn no_such_file_is_final() {
    let (files, source, answers) = scripted(Presence::Unknown);
    assert_eq!(files.poll(7), Poll::Pending);
    answers.send(Answer::NoSuchFile).expect("the fetch listens");
    ended(&files, 7);
    assert_eq!(files.poll(7), Poll::Ready(None));
    assert_eq!(files.poll(7), Poll::Ready(None));
    assert_eq!(source.count(), 1);

    let (files, source, answers) = scripted(Presence::Absent);
    answers.send(Answer::NoSuchFile).expect("a receiver");
    assert_eq!(files.poll(7), Poll::Ready(None));
    assert_eq!(source.count(), 1);
}

/// A file given up on is read once it is on this machine after all: the
/// background download stores the game's files meanwhile. Catches a music track
/// that stays silent until the next start with its file here.
#[test]
fn a_file_given_up_on_is_read_once_it_is_here() {
    let (files, source, answers) = scripted(Presence::Unknown);
    assert_eq!(files.poll(7), Poll::Pending);
    answers.send(Answer::NoSuchFile).expect("the fetch listens");
    ended(&files, 7);
    assert_eq!(files.poll(7), Poll::Ready(None));

    *source.presence.lock().expect("presence") = Presence::Present;
    answers.send(Answer::Bytes(b"stored")).expect("a receiver");
    assert_eq!(files.poll(7), Poll::Ready(Some(Arc::from(&b"stored"[..]))));
}

/// A file that came and was refused is final where the same bytes would come
/// again, and at its third refusal where they might not. A dropped connection
/// is no refusal: it is tried again for as long as the file is asked for.
/// Catches a file downloaded whole every minute for as long as a map wants it,
/// or a connection given up on.
#[test]
fn a_refused_file_is_not_fetched_for_ever() {
    // Polls once a pause for at most seven fetches, answered in turn by
    // `errors`: how many it took to the final answer.
    let fetches = |errors: &[fn() -> StoreError]| {
        let (files, source, answers) = scripted(Presence::Unknown);
        for (fetch, error) in errors.iter().cycle().take(7).enumerate() {
            let later = Instant::now() + Duration::from_secs(61);
            if files.poll_at(7, later) == Poll::Ready(None) {
                assert_eq!(files.poll_at(7, later), Poll::Ready(None));
                assert_eq!(source.count(), fetch, "asked again after a final no");
                return Some(fetch);
            }
            until("the next fetch", || source.count() == fetch + 1);
            answers
                .send(Answer::Fails(error()))
                .expect("the fetch listens");
            ended(&files, 7);
        }
        None
    };
    let discarded = || StoreError::Discarded {
        id: AssetId::from_raw(7),
        origin: "scripted",
        reason: String::new(),
    };
    let wrong = || StoreError::WrongAsset {
        expected: AssetId::from_raw(7),
        found: AssetId::from_raw(8),
        origin: "scripted",
    };
    assert_eq!(fetches(&[wrong]), Some(1));
    assert_eq!(fetches(&[discarded]), Some(3));
    assert_eq!(fetches(&[not_stored]), Some(3));
    assert_eq!(fetches(&[not_stored, down]), Some(5), "the third refusal");
    assert_eq!(fetches(&[down]), None);
}

/// A file on this machine comes back from the poll that asks for it, read on
/// the caller's thread. One that will not read is missing, at once and from
/// there too. Catches a local sound a frame late, or a damaged file that keeps
/// a playlist waiting for good.
#[test]
fn a_file_on_this_machine_is_read_at_once() {
    let (files, source, answers) = scripted(Presence::Present);
    answers.send(Answer::Bytes(b"here")).expect("a receiver");
    assert_eq!(files.poll(7), Poll::Ready(Some(Arc::from(&b"here"[..]))));
    let here = std::thread::current().id();
    assert_eq!(*source.asked.lock().expect("asked"), [(7, here)]);

    answers
        .send(Answer::Fails(not_stored()))
        .expect("a receiver");
    assert_eq!(files.poll(8), Poll::Ready(None));
    assert_eq!(*source.asked.lock().expect("asked"), [(7, here), (8, here)]);
    assert!(lock(&files.fetches).files.is_empty(), "no try is planned");
}

/// At most [`MAX_FETCHES`] run at once and the next starts when one has
/// ended; a landed file nobody asks for again is let go once it is old.
/// Catches a thread per sound on a dead connection, a file past the limit
/// forgotten, or landed files kept for good.
#[test]
fn fetches_are_bounded_and_old_ones_let_go() {
    let (files, source, answers) = scripted(Presence::Unknown);
    let count = u32::try_from(MAX_FETCHES).expect("small");
    for file in 0..=count {
        assert_eq!(files.poll(file), Poll::Pending);
    }
    until("a full set", || source.count() == MAX_FETCHES);
    assert_eq!(files.poll(count), Poll::Pending);
    assert_eq!(lock(&files.fetches).running, MAX_FETCHES);

    answers.send(Answer::Bytes(b"one")).expect("a fetch");
    until("one landed", || {
        lock(&files.fetches).running == MAX_FETCHES - 1
    });
    let landed = || {
        lock(&files.fetches)
            .files
            .values()
            .filter(|f| matches!(f, Fetch::Landed(..)))
            .count()
    };
    assert_eq!(landed(), 1);
    let later = Instant::now() + KEEP_LANDED + Duration::from_secs(1);
    assert_eq!(files.poll_at(count, later), Poll::Pending);
    until("the ninth", || source.count() == MAX_FETCHES + 1);
    assert_eq!(landed(), 0, "the old one is gone");
}
