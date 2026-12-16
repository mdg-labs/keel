//! Creating a workspace, and finding where workspaces live. Nothing here opens, creates or lists
//! the real data folder: the lookup is checked against made-up environments, and every
//! workspace is in a temporary directory.
//!
//! The tests that kill a creation start this test binary again, running only `child_process`,
//! which does what the `KEEL_WORKSPACE_CHILD` variable names; each child is killed and waited
//! for when its guard drops, also when an assertion fails. The paths a child works with are each
//! in a variable of their own, set from a `Path` and read back as one, so that no path passes
//! through text.

mod common;

mod workspace {
    use std::cell::Cell;
    use std::collections::BTreeMap;
    use std::ffi::OsString;
    use std::fs;
    use std::path::{Path, PathBuf};
    use std::process::{Child, Command, ExitStatus, Stdio};
    use std::time::{Duration, Instant};

    use keel_core::{
        AuthorContext, Client, Core, KeelError, NewPerson, Person, PersonError, PersonKind, Query,
        QueryResult, SYSTEM_PERSON, StatusCategory, ValidationError, default_data_dir_with,
    };
    use keel_store::CreateStage;

    use crate::common::{
        TempDir, author, config, config_for, create, first_person, people, person, workflows,
    };

    const CHILD_ENV: &str = "KEEL_WORKSPACE_CHILD";
    const CHILD_DIR_ENV: &str = "KEEL_WORKSPACE_CHILD_DIR";
    const CHILD_FILE_ENV: &str = "KEEL_WORKSPACE_CHILD_FILE";
    const CHILD_STAGE_ENV: &str = "KEEL_WORKSPACE_CHILD_STAGE";
    const WAIT: Duration = Duration::from_secs(60);
    const STAGES: [CreateStage; 5] = [
        CreateStage::FolderLocked,
        CreateStage::MarkerWritten,
        CreateStage::SnapshotWritten,
        CreateStage::StoreOpened,
        CreateStage::CommandDurable,
    ];

    struct Guard(Child);

    impl Drop for Guard {
        fn drop(&mut self) {
            // The child may have exited already; killing it by handle never touches another
            // process.
            let _ = self.0.kill();
            let _ = self.0.wait();
        }
    }

    /// Starts a child that plays `role` on the workspace folder `dir`. `file` is the path the
    /// child publishes to (the marker of `abort_at`, the acknowledgement of `create_then_abort`)
    /// and `stage` the stage `abort_at` stops at.
    fn spawn_child(role: &str, dir: &Path, file: &Path, stage: Option<CreateStage>) -> Guard {
        let mut command = Command::new(std::env::current_exe().unwrap());
        command
            .args(["--exact", "workspace::child_process", "--nocapture"])
            .env(CHILD_ENV, role)
            .env(CHILD_DIR_ENV, dir)
            .env(CHILD_FILE_ENV, file)
            .stdin(Stdio::null())
            .stdout(Stdio::null());
        if let Some(stage) = stage {
            command.env(CHILD_STAGE_ENV, format!("{stage:?}"));
        }
        Guard(command.spawn().unwrap())
    }

    fn wait_exit(child: &mut Guard) -> ExitStatus {
        let deadline = Instant::now() + WAIT;
        loop {
            if let Some(status) = child.0.try_wait().unwrap() {
                return status;
            }
            assert!(Instant::now() < deadline, "the child did not exit in time");
            std::thread::sleep(Duration::from_millis(20));
        }
    }

    fn stage_named(name: &str) -> CreateStage {
        *STAGES
            .iter()
            .find(|stage| format!("{stage:?}") == name)
            .unwrap_or_else(|| panic!("unknown stage {name}"))
    }

    /// The body of a child process; a plain run of the test binary skips it.
    #[test]
    fn child_process() {
        let Ok(role) = std::env::var(CHILD_ENV) else {
            return;
        };
        let path = |name: &str| {
            PathBuf::from(std::env::var_os(name).unwrap_or_else(|| panic!("{name} is not set")))
        };
        let dir = path(CHILD_DIR_ENV);
        let file = path(CHILD_FILE_ENV);
        match role.as_str() {
            // Creates the workspace and dies without any cleanup when it reaches the stage,
            // after publishing the stage it died at, so that a child that stopped any other way
            // is told apart.
            "abort_at" => {
                let stage = stage_named(&std::env::var(CHILD_STAGE_ENV).unwrap());
                let hook = move |at: CreateStage| {
                    if at == stage {
                        publish(&file, &format!("{at:?}"));
                        std::process::abort();
                    }
                };
                let _ = Core::create_hooked(&dir, "Home", &first_person(), config(1, 100), &hook);
                panic!("the creation was meant to stop at {stage:?}");
            }
            // Creates the workspace, says so, and dies without any cleanup.
            "create_then_abort" => {
                let core = Core::create(&dir, "Home", &first_person(), config(1, 100)).unwrap();
                publish(&file, "acknowledged");
                std::mem::forget(core);
                std::process::abort();
            }
            other => panic!("unknown child role {other}"),
        }
    }

    /// Writes a file another process reads, whole or not at all.
    fn publish(path: &Path, text: &str) {
        let temp = path.with_extension("partial");
        fs::write(&temp, text).unwrap();
        fs::rename(temp, path).unwrap();
    }

    /// Every file under `dir` with its bytes.
    fn files_of(dir: &Path) -> BTreeMap<PathBuf, Vec<u8>> {
        fn walk(dir: &Path, out: &mut BTreeMap<PathBuf, Vec<u8>>) {
            for entry in fs::read_dir(dir).unwrap() {
                let entry = entry.unwrap();
                if entry.file_type().unwrap().is_dir() {
                    walk(&entry.path(), out);
                } else {
                    out.insert(entry.path(), fs::read(entry.path()).unwrap());
                }
            }
        }
        let mut out = BTreeMap::new();
        walk(dir, &mut out);
        out
    }

    /// Like `files_of`, for a folder that is open: a lock file is listed without its bytes, as
    /// it holds nothing and cannot be read on Windows while it is held.
    fn files_of_open(dir: &Path) -> BTreeMap<PathBuf, Vec<u8>> {
        fn walk(dir: &Path, out: &mut BTreeMap<PathBuf, Vec<u8>>) {
            for entry in fs::read_dir(dir).unwrap() {
                let entry = entry.unwrap();
                if entry.file_type().unwrap().is_dir() {
                    walk(&entry.path(), out);
                } else if entry.path().extension().is_some_and(|ext| ext == "lock") {
                    out.insert(entry.path(), Vec::new());
                } else {
                    out.insert(entry.path(), fs::read(entry.path()).unwrap());
                }
            }
        }
        let mut out = BTreeMap::new();
        walk(dir, &mut out);
        out
    }

    /// Asserts that the folder holds a whole workspace: its row, its first person and its
    /// default workflow.
    fn assert_complete(dir: &Path) {
        let core = Core::open(dir, config(1, 200)).unwrap();
        assert_eq!(people(&core, true).len(), 1);
        match core.query(&Query::Workspace).unwrap() {
            QueryResult::Workspace(Some(row)) => assert_eq!(row.name, "Home"),
            other => panic!("no workspace row: {other:?}"),
        }
        drop(core);
        assert_eq!(workflows(dir).len(), 1);
    }

    fn env(pairs: &[(&str, &str)]) -> impl Fn(&str) -> Option<OsString> + use<> {
        let vars: BTreeMap<String, OsString> = pairs
            .iter()
            .map(|(name, value)| ((*name).to_owned(), OsString::from(*value)))
            .collect();
        move |name| vars.get(name).cloned()
    }

    #[test]
    fn default_data_dir() {
        // KEEL_DATA_DIR wins over the platform's folder, whatever else is set, and is not
        // changed.
        let wanted = PathBuf::from("some").join("test").join("folder");
        let set = env(&[
            ("KEEL_DATA_DIR", wanted.to_str().unwrap()),
            ("APPDATA", "ignored"),
            ("XDG_DATA_HOME", "ignored"),
            ("HOME", "ignored"),
        ]);
        assert_eq!(default_data_dir_with(set).unwrap(), wanted);

        // Without it, the path ends in `Keel`, in the platform's data folder.
        let (without, base) = if cfg!(windows) {
            let base = PathBuf::from("C:\\Users\\someone\\AppData\\Roaming");
            (
                env(&[("APPDATA", "C:\\Users\\someone\\AppData\\Roaming")]),
                base,
            )
        } else {
            let base = PathBuf::from("/home/someone/.local/share");
            (env(&[("HOME", "/home/someone")]), base)
        };
        let found = default_data_dir_with(without).unwrap();
        assert_eq!(found, base.join("Keel"));
        assert!(found.ends_with("Keel"));

        // An empty KEEL_DATA_DIR is no setting.
        let empty = if cfg!(windows) {
            env(&[("KEEL_DATA_DIR", ""), ("APPDATA", "C:\\data")])
        } else {
            env(&[("KEEL_DATA_DIR", ""), ("XDG_DATA_HOME", "/data")])
        };
        let found = default_data_dir_with(empty).unwrap();
        assert!(found.ends_with("Keel"));
        assert!(found.starts_with(if cfg!(windows) { "C:\\data" } else { "/data" }));

        // With nothing to go by there is no folder to name, and nothing is guessed.
        let error = default_data_dir_with(env(&[])).unwrap_err();
        assert!(matches!(error, KeelError::Storage(_)), "{error:?}");

        // The real environment: the same answer as for the variables it holds.
        // Only the path is computed; nothing is created, opened or listed.
        match std::env::var_os("KEEL_DATA_DIR").filter(|value| !value.is_empty()) {
            Some(dir) => assert_eq!(keel_core::default_data_dir().unwrap(), PathBuf::from(dir)),
            None => {
                if let Ok(found) = keel_core::default_data_dir() {
                    assert!(found.ends_with("Keel"));
                }
            }
        }
    }

    #[test]
    fn a_new_workspace_has_its_first_person_and_the_default_workflow() {
        let tmp = TempDir::new();
        let dir = tmp.path("ws");
        let core = create(&dir);

        let found = people(&core, true);
        assert_eq!(found.len(), 1);
        assert_eq!(found[0].id, person(1), "the creator is the first person");
        assert_eq!(found[0].kind, PersonKind::Human);
        assert_eq!(found[0].display_name, "Ada");
        assert_eq!(found[0].email.as_deref(), Some("ada@example.com"));
        assert!(found[0].is_live());
        assert_eq!(found[0].audit.created_by, person(1));
        match core.query(&Query::Workspace).unwrap() {
            QueryResult::Workspace(Some(row)) => {
                assert_eq!(row.name, "Home");
                assert_eq!(row.audit.created_by, person(1));
            }
            other => panic!("no workspace row: {other:?}"),
        }
        drop(core);

        let workflows = workflows(&dir);
        assert_eq!(workflows.len(), 1);
        assert_eq!(workflows[0].validate(), Ok(()));
        let categories: Vec<StatusCategory> = workflows[0]
            .statuses
            .iter()
            .map(|status| status.category)
            .collect();
        assert_eq!(
            categories,
            [
                StatusCategory::Todo,
                StatusCategory::InProgress,
                StatusCategory::Done
            ]
        );
    }

    #[test]
    fn creation_is_one_commit_that_records_author_and_client() {
        let tmp = TempDir::new();
        let dir = tmp.path("ws");
        let core = create(&dir);
        let peer = core.peer_id().unwrap();
        drop(core);

        let (store, _) =
            keel_store::Store::open(&dir, &keel_store::PeerPolicy::new(author(1))).unwrap();
        let mut commits = Vec::new();
        for counter in 0.. {
            let Some(meta) = store
                .doc()
                .read_commit_meta(keel_store::ChangeId { peer, counter })
                .unwrap()
            else {
                break;
            };
            if commits.last() != Some(&meta) {
                commits.push(meta);
            }
        }
        assert_eq!(commits.len(), 1);
        assert_eq!(commits[0].command, "create_workspace");
        assert_eq!(commits[0].author, person(1));
        assert_eq!(commits[0].client, Client::Cli);
    }

    #[test]
    fn creation_is_checked_before_anything_is_written() {
        let tmp = TempDir::new();
        let person = |name: &str| NewPerson {
            display_name: name.to_owned(),
            email: None,
        };
        let blank_workspace = tmp.path("blank-workspace");
        let error = Core::create(&blank_workspace, " ", &first_person(), config(1, 1)).unwrap_err();
        assert!(matches!(
            error,
            KeelError::Validation(ValidationError::Workspace(_))
        ));
        let blank_person = tmp.path("blank-person");
        let error = Core::create(&blank_person, "Home", &person(" "), config(1, 1)).unwrap_err();
        assert!(matches!(
            error,
            KeelError::Validation(ValidationError::Person(_))
        ));
        let as_system = tmp.path("as-system");
        let system = AuthorContext::system();
        assert_eq!(system.person, SYSTEM_PERSON);
        let error =
            Core::create(&as_system, "Home", &first_person(), config_for(system, 1)).unwrap_err();
        assert_eq!(error, KeelError::Validation(ValidationError::SystemPerson));
        for dir in [blank_workspace, blank_person, as_system] {
            assert!(!dir.exists(), "{} was created", dir.display());
        }
    }

    #[test]
    fn the_first_persons_email_is_checked_like_a_created_persons_before_anything_is_written() {
        let tmp = TempDir::new();
        let with_email = |email: Option<&str>| NewPerson {
            display_name: "Ada".to_owned(),
            email: email.map(str::to_owned),
        };
        let too_long = format!("{}@example.com", "a".repeat(Person::MAX_EMAIL_CHARS));
        let mut refused = Vec::new();
        for (index, email) in [
            "plain",
            "a@@b.c",
            "a@",
            "a b@c.d",
            "a@b.c\n",
            " a@b.c",
            too_long.as_str(),
        ]
        .into_iter()
        .enumerate()
        {
            let dir = tmp.path(&format!("refused-{index}"));
            let error =
                Core::create(&dir, "Home", &with_email(Some(email)), config(1, 1)).unwrap_err();
            let rule = Person::validate_email(email).unwrap_err();
            assert_eq!(
                error,
                KeelError::Validation(ValidationError::Person(rule)),
                "{email:?}"
            );
            assert!(
                matches!(
                    error,
                    KeelError::Validation(ValidationError::Person(
                        PersonError::InvalidEmail { .. }
                    ))
                ),
                "{email:?}"
            );
            refused.push(dir);
        }
        for dir in refused {
            assert!(!dir.exists(), "{} was created", dir.display());
        }

        for (index, email) in [None, Some("ada@example.com")].into_iter().enumerate() {
            let dir = tmp.path(&format!("accepted-{index}"));
            let core = Core::create(&dir, "Home", &with_email(email), config(1, 1)).unwrap();
            let found = people(&core, true);
            assert_eq!(found.len(), 1);
            assert_eq!(found[0].email.as_deref(), email);
        }
    }

    #[test]
    fn a_folder_that_holds_a_workspace_is_not_created_over() {
        let tmp = TempDir::new();
        let dir = tmp.path("ws");
        drop(create(&dir));
        let before = files_of(&dir);
        let error = Core::create(&dir, "Again", &first_person(), config(1, 2)).unwrap_err();
        assert!(matches!(error, KeelError::Storage(_)), "{error:?}");
        // Not a file of the workspace that was there is changed, and it opens as it was.
        assert_eq!(files_of(&dir), before);
        let core = Core::open(&dir, config(1, 3)).unwrap();
        assert_eq!(people(&core, true).len(), 1);

        // The same while the workspace is open in this process.
        let open_before = files_of_open(&dir);
        let error = Core::create(&dir, "Again", &first_person(), config(1, 4)).unwrap_err();
        assert!(matches!(error, KeelError::Storage(_)), "{error:?}");
        assert_eq!(files_of_open(&dir), open_before);
        drop(core);
        // Opening takes a peer slot, the one the creation used or a new one, so files may have
        // been added; nothing that was there is changed or removed.
        let after = files_of(&dir);
        for (path, bytes) in &before {
            assert_eq!(after.get(path), Some(bytes), "{} changed", path.display());
        }
    }

    #[test]
    fn killed_during_creation() {
        let tmp = TempDir::new();
        for run in 0..20 {
            let dir = tmp.path(&format!("ws-{run}"));
            // Two creations in a row are killed, at different points: the second starts from
            // what the first left.
            for (at, stage) in [STAGES[run % 5], STAGES[(run + 2) % 5]]
                .into_iter()
                .enumerate()
            {
                let marker = tmp.path(&format!("marker-{run}-{at}"));
                let mut child = spawn_child("abort_at", &dir, &marker, Some(stage));
                let status = wait_exit(&mut child);
                assert!(
                    !status.success(),
                    "run {run}: the child was meant to abort at {stage:?}"
                );
                // The child aborted from the hook of that stage, not before it (a setup error,
                // a folder that did not open) and not by stopping some other way.
                assert_eq!(
                    fs::read_to_string(&marker).ok(),
                    Some(format!("{stage:?}")),
                    "run {run}: the child did not abort at {stage:?}"
                );
                // What is left is not a usable-but-empty workspace: it does not open.
                let opened = Core::open(&dir, config(1, 200));
                assert!(
                    matches!(opened, Err(KeelError::Storage(_))),
                    "run {run}: a creation killed at {stage:?} left a folder that opens"
                );
            }
            // Creating again at the same place gives a complete workspace.
            drop(Core::create(&dir, "Home", &first_person(), config(1, 100)).unwrap());
            assert_complete(&dir);
        }
    }

    #[test]
    fn an_acknowledged_creation_survives_a_kill() {
        let tmp = TempDir::new();
        for run in 0..20 {
            let dir = tmp.path(&format!("ws-{run}"));
            let ack = tmp.path(&format!("ack-{run}"));
            let mut child = spawn_child("create_then_abort", &dir, &ack, None);
            assert!(
                !wait_exit(&mut child).success(),
                "the child was meant to abort"
            );
            assert_eq!(fs::read_to_string(&ack).unwrap(), "acknowledged");
            // A fresh process finds the workspace row, the first person and the workflow.
            assert_complete(&dir);
        }
    }

    #[test]
    fn a_creation_that_is_running_holds_the_folder() {
        let tmp = TempDir::new();
        let dir = tmp.path("ws");
        let refused = Cell::new(0);
        let hook = |stage: CreateStage| {
            // From the moment the folder is held until the creation is over, another creation
            // is refused and the folder does not open; neither changes what the first wrote.
            let again = Core::create(&dir, "Other", &first_person(), config(1, 7));
            assert!(
                matches!(again, Err(KeelError::Storage(_))),
                "{stage:?}: {again:?}"
            );
            assert!(Core::open(&dir, config(1, 8)).is_err(), "{stage:?}");
            refused.set(refused.get() + 1);
        };
        drop(Core::create_hooked(&dir, "Home", &first_person(), config(1, 100), &hook).unwrap());
        assert_eq!(refused.get(), STAGES.len());
        assert_complete(&dir);
    }
}
