use super::{BuildQueue, Level, tag};
use std::sync::atomic::{AtomicUsize, Ordering};
use std::sync::mpsc::{Receiver, channel};
use std::sync::{Arc, Condvar, Mutex};
use std::time::Duration;

/// Waits for `n` jobs to say they finished.
fn finished(done: &Receiver<()>, n: usize) {
    for _ in 0..n {
        done.recv_timeout(Duration::from_secs(10))
            .expect("a job finished");
    }
}

/// A gate a job waits at until the test opens it: the queue's one worker
/// stays busy meanwhile, so the jobs pushed after queue up.
#[derive(Default)]
struct Gate {
    open: Mutex<bool>,
    opened: Condvar,
}

impl Gate {
    fn wait(&self) {
        let mut open = self.open.lock().unwrap();
        while !*open {
            open = self.opened.wait(open).unwrap();
        }
    }

    fn open(&self) {
        *self.open.lock().unwrap() = true;
        self.opened.notify_all();
    }
}

/// One worker held at a gate, then `jobs` pushed (tag, level, name); the
/// order they ran in.
fn run_order(jobs: &[(u64, Level, u32)], promote: Option<u64>) -> Vec<u32> {
    let queue = BuildQueue::new(1);
    let gate = Arc::new(Gate::default());
    let order = Arc::new(Mutex::new(Vec::new()));
    let (done, finished_rx) = channel();
    let held = Arc::clone(&gate);
    queue.push(0, Level::Waited, "gate", Box::new(move || held.wait()));
    for &(t, level, name) in jobs {
        let (order, done) = (Arc::clone(&order), done.clone());
        queue.push(
            t,
            level,
            "test",
            Box::new(move || {
                order.lock().unwrap().push(name);
                let _ = done.send(());
            }),
        );
    }
    if let Some(t) = promote {
        assert!(queue.promote(t));
    }
    gate.open();
    finished(&finished_rx, jobs.len());
    order.lock().unwrap().clone()
}

/// **Never more than the workers at once**, and the peak counter says so.
#[test]
fn never_more_builds_run_than_there_are_workers() {
    let queue = BuildQueue::new(2);
    let (running, most) = (Arc::new(AtomicUsize::new(0)), Arc::new(AtomicUsize::new(0)));
    let (done, finished_rx) = channel();
    for i in 0..10_u64 {
        let (running, most, done) = (Arc::clone(&running), Arc::clone(&most), done.clone());
        queue.push(
            i,
            Level::Waited,
            "mesh",
            Box::new(move || {
                let now = running.fetch_add(1, Ordering::SeqCst) + 1;
                most.fetch_max(now, Ordering::SeqCst);
                std::thread::sleep(Duration::from_millis(15));
                running.fetch_sub(1, Ordering::SeqCst);
                let _ = done.send(());
            }),
        );
    }
    finished(&finished_rx, 10);
    assert!(most.load(Ordering::SeqCst) <= 2);
    std::thread::sleep(Duration::from_millis(20));
    let load = queue.load();
    assert!(load.peak <= 2 && load.peak >= 1, "peak {}", load.peak);
    assert!(
        load.busy_ms >= 70.0,
        "ten 15 ms builds on two workers: {} ms",
        load.busy_ms
    );
    assert_eq!(load.passes[0].pass, "mesh");
    assert!(load.passes[0].peak <= 2 && load.passes[0].busy_ms >= 70.0);
}

/// **First in, first out** within a level.
#[test]
fn builds_of_one_level_run_in_ask_order() {
    let jobs: Vec<_> = (1..=5).map(|n| (u64::from(n), Level::Waited, n)).collect();
    assert_eq!(run_order(&jobs, None), [1, 2, 3, 4, 5]);
}

/// **A speculative build waits behind a waited one asked for later**; a
/// promoted spare joins the waited ones' end.
#[test]
fn speculative_builds_wait_behind_every_waited_one() {
    let jobs = [
        (1, Level::Spare, 1),
        (2, Level::Spare, 2),
        (3, Level::Waited, 3),
    ];
    assert_eq!(run_order(&jobs, None), [3, 1, 2]);
    assert_eq!(run_order(&jobs, Some(2)), [3, 2, 1], "spare 2 promoted");
    let queue = BuildQueue::new(1);
    assert!(!queue.promote(9), "nothing to promote");
}

/// **A panicking build frees its worker and marks its key failed**, as the
/// thread-per-build did: the next build runs on the same (only) worker.
#[test]
fn a_panicking_build_frees_its_worker_and_marks_its_key() {
    let queue = BuildQueue::new(1);
    let started = Arc::new(Mutex::new(std::collections::HashSet::from([7_u32])));
    let failed = Arc::new(Mutex::new(std::collections::HashSet::new()));
    let (s, f) = (Arc::clone(&started), Arc::clone(&failed));
    queue.push(
        7,
        Level::Waited,
        "mesh",
        Box::new(move || {
            let _mark = crate::mesh::registry::BuildMark::new(7_u32, &s, &f);
            panic!("a build that panics");
        }),
    );
    let (done, finished_rx) = channel();
    queue.push(
        8,
        Level::Waited,
        "mesh",
        Box::new(move || {
            let _ = done.send(());
        }),
    );
    finished(&finished_rx, 1);
    assert!(failed.lock().unwrap().contains(&7));
    assert!(!started.lock().unwrap().contains(&7));
}

/// A key's tag is the same for the same key and site, and differs by site.
#[test]
fn a_tag_names_a_key_at_a_site() {
    assert_eq!(tag("dx9s", &(1_u32, 2_u64)), tag("dx9s", &(1_u32, 2_u64)));
    assert_ne!(tag("dx9s", &1_u32), tag("mesh", &1_u32));
}
