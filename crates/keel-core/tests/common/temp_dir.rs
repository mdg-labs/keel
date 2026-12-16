//! A temporary directory that tests make and that is removed whatever the order its owners drop
//! in. The crates `keel-core`, `keel-index` and `keel-store` include this one file in their test
//! helpers, so the folder name starts with the name of the crate that includes it.
//!
//! Windows refuses to delete a file that is still open. A test that drops this directory before
//! the workspace or index that lives in it (a tuple `(dir, core)`, a struct that declares the
//! directory first) makes the removal in `drop` fail while the files are open. The path is then
//! kept, retried whenever this thread makes or drops another directory, and retried again, with
//! short pauses, when the thread ends. The harness runs each test on a thread of its own, and a
//! thread-local destructor runs after the test function's values are gone. A folder that still
//! cannot be removed then is reported on standard error; the report never panics, because a
//! panic in a thread-local destructor aborts the process, and so does one in `drop` while the
//! test is already unwinding.
#![allow(dead_code)]

use std::cell::RefCell;
use std::fs;
use std::io;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicU32, Ordering};
use std::thread;
use std::time::{Duration, SystemTime, UNIX_EPOCH};

/// How often a folder is tried when its thread ends, and the pause between two tries.
const SETTLE_ATTEMPTS: u32 = 25;
const SETTLE_PAUSE: Duration = Duration::from_millis(40);

pub struct TempDir(PathBuf);

impl TempDir {
    pub fn new() -> Self {
        static NEXT: AtomicU32 = AtomicU32::new(0);
        retry_pending();
        let nanos = SystemTime::now()
            .duration_since(UNIX_EPOCH)
            .unwrap()
            .as_nanos();
        let path = std::env::temp_dir().join(format!(
            "{}-{}-{}-{nanos}",
            env!("CARGO_PKG_NAME"),
            std::process::id(),
            NEXT.fetch_add(1, Ordering::Relaxed)
        ));
        fs::create_dir(&path).unwrap();
        Self(path)
    }

    pub fn path(&self, name: &str) -> PathBuf {
        self.0.join(name)
    }
}

impl Drop for TempDir {
    fn drop(&mut self) {
        // The directory was made by `new` and is this test's own.
        if remove(&self.0).is_err() {
            keep_for_later(&self.0);
        }
        retry_pending();
    }
}

/// The folders this thread could not remove yet. Its destructor runs when the thread ends.
struct Pending(RefCell<Vec<PathBuf>>);

impl Drop for Pending {
    fn drop(&mut self) {
        let left = settle_with(
            std::mem::take(self.0.get_mut()),
            &remove,
            SETTLE_ATTEMPTS,
            SETTLE_PAUSE,
        );
        for (path, err) in left {
            report(&path, &err);
        }
    }
}

thread_local! {
    static PENDING: Pending = const { Pending(RefCell::new(Vec::new())) };
}

/// Removes `path`; a folder that is gone already counts as removed.
fn remove(path: &Path) -> io::Result<()> {
    match fs::remove_dir_all(path) {
        Err(err) if err.kind() == io::ErrorKind::NotFound => Ok(()),
        other => other,
    }
}

fn keep_for_later(path: &Path) {
    let kept = PENDING.try_with(|pending| pending.0.borrow_mut().push(path.to_path_buf()));
    if kept.is_err() {
        // The thread's destructors have run already: nothing is left to retry it.
        report(path, &io::Error::other("the thread that made it is ending"));
    }
}

/// One try for every folder this thread kept, so a property test that makes a workspace for each
/// case does not collect them until its thread ends.
fn retry_pending() {
    let _ = PENDING.try_with(|pending| {
        pending.0.borrow_mut().retain(|path| remove(path).is_err());
    });
}

/// Removes every path, trying each up to `attempts` times with `pause` between tries, and returns
/// the ones that could not be removed with the last error of each.
pub fn settle_with(
    paths: Vec<PathBuf>,
    remove: &dyn Fn(&Path) -> io::Result<()>,
    attempts: u32,
    pause: Duration,
) -> Vec<(PathBuf, io::Error)> {
    let mut left = Vec::new();
    for path in paths {
        let mut tries = 0;
        loop {
            tries += 1;
            match remove(&path) {
                Ok(()) => break,
                Err(err) if tries >= attempts => {
                    left.push((path, err));
                    break;
                }
                Err(_) => thread::sleep(pause),
            }
        }
    }
    left
}

fn report(path: &Path, err: &io::Error) {
    eprintln!(
        "KEEL TEST LEAK: could not remove the test folder {}: {err}; \
         something still holds a file in it open",
        path.display()
    );
}
