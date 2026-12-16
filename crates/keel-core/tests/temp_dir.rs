//! The temporary directory the tests share: it is removed whatever the order its owners drop in,
//! and a folder that cannot be removed is reported. Windows refuses to delete files that are
//! still open, so a directory dropped before the workspace that lives in it is the case that
//! left folders behind; each test runs the order on a thread of its own and looks at the folder
//! after the thread has ended.

mod common;

mod temp_dir {
    use std::cell::Cell;
    use std::io;
    use std::path::{Path, PathBuf};
    use std::sync::{Arc, Mutex};
    use std::thread;
    use std::time::Duration;

    use keel_core::Core;

    use crate::common::temp_dir::settle_with;
    use crate::common::{TempDir, create};

    fn root_of(dir: &TempDir) -> PathBuf {
        dir.path("ws").parent().unwrap().to_path_buf()
    }

    #[test]
    fn a_directory_dropped_before_its_workspace_is_removed() {
        let root = thread::spawn(|| {
            let dir = TempDir::new();
            let core = create(&dir.path("ws"));
            let root = root_of(&dir);
            drop(dir);
            drop(core);
            root
        })
        .join()
        .unwrap();
        assert!(!root.exists(), "{} was left behind", root.display());
    }

    /// A tuple bound as one value drops its fields in order: the directory before the core.
    fn world() -> (TempDir, Core) {
        let dir = TempDir::new();
        let core = create(&dir.path("ws"));
        (dir, core)
    }

    #[test]
    fn a_tuple_that_holds_the_directory_in_front_of_the_workspace_is_removed() {
        let root = thread::spawn(|| {
            let world = world();
            let root = root_of(&world.0);
            assert!(root.exists());
            root
        })
        .join()
        .unwrap();
        assert!(!root.exists(), "{} was left behind", root.display());
    }

    #[test]
    fn a_failing_test_removes_the_directory_and_does_not_abort() {
        let seen = Arc::new(Mutex::new(None));
        let writer = Arc::clone(&seen);
        let outcome = thread::spawn(move || {
            let world = world();
            *writer.lock().unwrap() = Some(root_of(&world.0));
            panic!("the test fails with its workspace open");
        })
        .join();
        assert!(outcome.is_err());
        let root = seen.lock().unwrap().take().unwrap();
        assert!(!root.exists(), "{} was left behind", root.display());
    }

    #[test]
    fn a_thread_that_makes_many_workspaces_does_not_collect_them_until_it_ends() {
        let last = thread::spawn(|| {
            let mut earlier: Vec<PathBuf> = Vec::new();
            for _ in 0..5 {
                let world = world();
                // Making this directory removed the ones of the loops before it.
                for root in &earlier {
                    assert!(!root.exists(), "{} was kept", root.display());
                }
                earlier.push(root_of(&world.0));
            }
            earlier.pop().unwrap()
        })
        .join()
        .unwrap();
        assert!(!last.exists(), "{} was left behind", last.display());
    }

    fn failing(_: &Path) -> io::Result<()> {
        Err(io::Error::other("held open"))
    }

    #[test]
    fn a_folder_that_cannot_be_removed_is_returned_with_its_error() {
        let calls = Cell::new(0);
        let left = settle_with(
            vec![PathBuf::from("held")],
            &|path| {
                calls.set(calls.get() + 1);
                failing(path)
            },
            4,
            Duration::ZERO,
        );
        assert_eq!(calls.get(), 4);
        assert_eq!(left.len(), 1);
        assert_eq!(left[0].0, PathBuf::from("held"));
        assert_eq!(left[0].1.to_string(), "held open");
    }

    #[test]
    fn a_folder_that_is_released_during_the_tries_is_not_reported() {
        let calls = Cell::new(0);
        let left = settle_with(
            vec![PathBuf::from("slow"), PathBuf::from("quick")],
            &|path| {
                calls.set(calls.get() + 1);
                if path == Path::new("slow") && calls.get() < 3 {
                    failing(path)
                } else {
                    Ok(())
                }
            },
            4,
            Duration::ZERO,
        );
        assert!(left.is_empty());
        assert_eq!(calls.get(), 4);
    }
}
