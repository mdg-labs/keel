//! Agent identities through the public API: choosing a workspace of a data folder, opening it as
//! an identity ("Claude via MCP") and the person that the first command that changes the
//! document writes.
//!
//! Two cores opened on one folder stand for two processes of one workspace: each has its own
//! document, peer and log, and they exchange changes with `export_updates_since` and
//! `import_updates`. Two folders copied from one stand for two replicas. Every test works in a
//! temporary directory it creates and removes, which is declared first so that it is dropped
//! after the cores.

#![allow(clippy::too_many_lines)]

mod agent {
    use std::collections::BTreeMap;
    use std::fs;
    use std::panic::{AssertUnwindSafe, catch_unwind, resume_unwind};
    use std::path::{Path, PathBuf};
    use std::sync::atomic::{AtomicU32, Ordering};
    use std::time::{SystemTime, UNIX_EPOCH};

    use keel_core::{
        AgentIdentity, Attribution, AuthorContext, AuthorKind, ChangeEvent, ChangedEntity, Client,
        Command, CompactionPolicy, Core, CoreConfig, HistoryEntry, KeelError, MAX_CANDIDATES,
        NewPerson, NodeId, Page, Person, PersonKind, Query, QueryResult, ResolveKind,
        SeededIdSource, SeededPeerIds, SteppingClock, Subscription, Timestamp, ValidationError,
        WorkspaceId, WorkspaceSummary, choose_workspace, list_workspaces,
    };
    use keel_domain::PersonError;
    use keel_store::test_support::{Migration, Registry};
    use keel_store::{PeerPolicy, Store};

    // ---- helpers -------------------------------------------------------------------------

    struct TempDir(PathBuf);

    impl TempDir {
        fn new() -> Self {
            static NEXT: AtomicU32 = AtomicU32::new(0);
            let nanos = SystemTime::now()
                .duration_since(UNIX_EPOCH)
                .unwrap()
                .as_nanos();
            let path = std::env::temp_dir().join(format!(
                "keel-core-agent-{}-{}-{nanos}",
                std::process::id(),
                NEXT.fetch_add(1, Ordering::Relaxed)
            ));
            fs::create_dir(&path).unwrap();
            Self(path)
        }

        fn path(&self, name: &str) -> PathBuf {
            self.0.join(name)
        }
    }

    impl Drop for TempDir {
        fn drop(&mut self) {
            // The directory was made by `new` and is this test's own.
            let _ = fs::remove_dir_all(&self.0);
        }
    }

    fn human() -> AuthorContext {
        AuthorContext::new(
            "01900000-0000-7000-8000-000000000011".parse().unwrap(),
            Client::App,
        )
    }

    fn clock(start: i64) -> SteppingClock {
        SteppingClock::new(Timestamp::from_millis(start), 1_000)
    }

    fn human_config(seed: u64) -> CoreConfig {
        CoreConfig::new(human())
            .with_clock(clock(1_760_000_000_000))
            .with_ids(SeededIdSource::new(seed))
            .with_peer_ids(SeededPeerIds::new(seed))
    }

    /// The folder of the workspace `folder` of a data folder.
    fn folder(data: &Path, folder: &str) -> PathBuf {
        data.join("workspaces").join(folder)
    }

    /// Creates the workspace `name` as the human of the tests and closes it again.
    fn make(data: &Path, name: &str, seed: u64) {
        make_in(data, name, name, seed);
    }

    /// [`make`], in the folder `folder_name`.
    fn make_in(data: &Path, folder_name: &str, name: &str, seed: u64) {
        Core::create(
            &folder(data, folder_name),
            name,
            &NewPerson {
                display_name: "Ada".to_owned(),
                email: None,
            },
            human_config(seed),
        )
        .unwrap();
    }

    fn open_human(summary: &WorkspaceSummary, seed: u64) -> Core {
        Core::open(&summary.dir, human_config(seed + 500)).unwrap()
    }

    fn claude(client: Client) -> AgentIdentity {
        AgentIdentity::new("Claude", client).unwrap()
    }

    /// `summary` opened as `identity`, with seeded sources of its own so that two cores never
    /// draw the same ID.
    fn open_agent(summary: &WorkspaceSummary, identity: &AgentIdentity, seed: u64) -> Core {
        Core::open_as_agent_with(summary, identity, |config| {
            config
                .with_clock(clock(
                    1_770_000_000_000 + 1_000_000 * i64::try_from(seed).unwrap(),
                ))
                .with_ids(SeededIdSource::new(seed))
                .with_peer_ids(SeededPeerIds::new(seed))
        })
        .unwrap()
    }

    /// The only workspace of the data folder.
    fn only(data: &Path) -> WorkspaceSummary {
        choose_workspace(data, None).unwrap()
    }

    fn run(core: &mut Core, command: Command) -> keel_core::Executed {
        let author = core.author();
        core.execute(&author, command).unwrap()
    }

    fn project(name: &str, key: &str) -> Command {
        Command::CreateProject {
            name: name.to_owned(),
            key_prefix: key.to_owned(),
            workflow: None,
        }
    }

    fn rename(name: &str) -> Command {
        Command::RenameWorkspace {
            name: name.to_owned(),
        }
    }

    fn people(core: &Core) -> Vec<Person> {
        match core
            .query(&Query::ListPeople {
                include_deleted: true,
            })
            .unwrap()
        {
            QueryResult::People(people) => people,
            other => panic!("not people: {other:?}"),
        }
    }

    fn agents(core: &Core) -> Vec<Person> {
        people(core)
            .into_iter()
            .filter(|person| person.kind == PersonKind::Agent)
            .collect()
    }

    fn projects(core: &Core) -> Vec<NodeId> {
        match core
            .query(&Query::ListProjects {
                include_deleted: true,
            })
            .unwrap()
        {
            QueryResult::Projects(projects) => projects.into_iter().map(|node| node.id).collect(),
            other => panic!("not projects: {other:?}"),
        }
    }

    fn live_projects(core: &Core) -> Vec<NodeId> {
        match core
            .query(&Query::ListProjects {
                include_deleted: false,
            })
            .unwrap()
        {
            QueryResult::Projects(projects) => projects.into_iter().map(|node| node.id).collect(),
            other => panic!("not projects: {other:?}"),
        }
    }

    fn activity(core: &Core) -> Vec<HistoryEntry> {
        match core
            .query(&Query::Activity {
                since: None,
                page: Page {
                    limit: 100,
                    offset: 0,
                },
            })
            .unwrap()
        {
            QueryResult::History(page) => page.entries,
            other => panic!("not history: {other:?}"),
        }
    }

    fn events(subscription: &Subscription) -> Vec<ChangeEvent> {
        std::iter::from_fn(|| subscription.try_recv()).collect()
    }

    /// Takes what `from` holds and `to` lacks into `to`.
    fn ship(from: &mut Core, to: &mut Core) {
        let blob = from.export_updates_since(&to.version().unwrap()).unwrap();
        to.import_updates(&blob).unwrap();
    }

    fn copy_dir(from: &Path, to: &Path) {
        fs::create_dir_all(to).unwrap();
        for entry in fs::read_dir(from).unwrap() {
            let entry = entry.unwrap();
            let target = to.join(entry.file_name());
            if entry.file_type().unwrap().is_dir() {
                copy_dir(&entry.path(), &target);
            } else {
                fs::copy(entry.path(), target).unwrap();
            }
        }
    }

    /// Every file under `dir` with its bytes.
    fn files(dir: &Path) -> BTreeMap<PathBuf, Vec<u8>> {
        fn walk(dir: &Path, found: &mut BTreeMap<PathBuf, Vec<u8>>) {
            let Ok(entries) = fs::read_dir(dir) else {
                return;
            };
            for entry in entries {
                let path = entry.unwrap().path();
                if path.is_dir() {
                    walk(&path, found);
                } else {
                    found.insert(path.clone(), fs::read(&path).unwrap());
                }
            }
        }
        let mut found = BTreeMap::new();
        walk(dir, &mut found);
        found
    }

    fn workspace_id(core: &Core) -> WorkspaceId {
        match core.query(&Query::Workspace).unwrap() {
            QueryResult::Workspace(Some(row)) => row.id,
            other => panic!("no workspace row: {other:?}"),
        }
    }

    // ---- choosing a workspace --------------------------------------------------------------

    fn no_match(error: KeelError) -> (ResolveKind, String, Vec<String>, usize) {
        match error {
            KeelError::Validation(ValidationError::NoMatch {
                kind,
                text,
                candidates,
            }) => (
                kind,
                text,
                candidates.shown.into_iter().map(|c| c.name).collect(),
                candidates.total,
            ),
            other => panic!("not a NoMatch: {other:?}"),
        }
    }

    #[test]
    fn the_only_workspace_is_chosen_without_a_text() {
        let tmp = TempDir::new();
        let data = tmp.path("data");
        make(&data, "home", 1);
        let chosen = choose_workspace(&data, None).unwrap();
        assert_eq!(chosen, list_workspaces(&data).unwrap().remove(0));
        assert_eq!(chosen.name.as_deref(), Some("home"));
        // A blank text is no text.
        assert_eq!(choose_workspace(&data, Some(" \t")).unwrap(), chosen);
    }

    #[test]
    fn a_text_names_a_workspace_by_its_id_or_by_its_name_ignoring_case() {
        let tmp = TempDir::new();
        let data = tmp.path("data");
        make(&data, "Work", 1);
        make(&data, "Private", 2);
        let all = list_workspaces(&data).unwrap();
        let private = all
            .iter()
            .find(|summary| summary.name.as_deref() == Some("Private"))
            .unwrap()
            .clone();
        let id = private.id.unwrap().to_string();

        assert_eq!(choose_workspace(&data, Some(&id)).unwrap(), private);
        assert_eq!(
            choose_workspace(&data, Some(&format!(" {} ", id.to_uppercase()))).unwrap(),
            private
        );
        assert_eq!(choose_workspace(&data, Some("private")).unwrap(), private);
        assert_eq!(
            choose_workspace(&data, Some("  PRIVATE  ")).unwrap(),
            private
        );
    }

    #[test]
    fn a_text_that_is_an_id_wins_over_a_name() {
        let tmp = TempDir::new();
        let data = tmp.path("data");
        make(&data, "Work", 1);
        let work = only(&data);
        // A second workspace that is called like the first one's ID.
        let target = folder(&data, "Other");
        Core::create(
            &target,
            &work.id.unwrap().to_string(),
            &NewPerson {
                display_name: "Ada".to_owned(),
                email: None,
            },
            human_config(2),
        )
        .unwrap();
        let chosen = choose_workspace(&data, Some(&work.id.unwrap().to_string())).unwrap();
        assert_eq!(chosen.dir, work.dir);
    }

    #[test]
    fn a_choice_that_cannot_be_made_is_an_error_that_lists_what_is_available() {
        let tmp = TempDir::new();
        let data = tmp.path("data");

        // No workspace at all, and no data folder: nothing is created for it.
        assert!(matches!(
            choose_workspace(&data, None),
            Err(KeelError::Validation(ValidationError::NoWorkspace { .. }))
        ));
        assert!(!data.exists());
        let error = choose_workspace(&data, Some("Home")).unwrap_err();
        assert_eq!(
            no_match(error),
            (ResolveKind::Workspace, "Home".to_owned(), vec![], 0)
        );

        make(&data, "Work", 1);
        make(&data, "Private", 2);
        make_in(&data, "twin-1", "Twin", 3);
        make_in(&data, "twin-2", "twin", 4);
        let before = files(&data);

        // A text that names none.
        let (kind, text, names, total) =
            no_match(choose_workspace(&data, Some(" Nope ")).unwrap_err());
        assert_eq!(
            (kind, text.as_str(), total),
            (ResolveKind::Workspace, "Nope", 4)
        );
        assert_eq!(names, ["Private", "Twin", "Work", "twin"]);

        // A text that names two.
        match choose_workspace(&data, Some("TWIN")).unwrap_err() {
            KeelError::Validation(ValidationError::Ambiguous {
                kind,
                text,
                candidates,
            }) => {
                assert_eq!(
                    (kind, text.as_str(), candidates.total),
                    (ResolveKind::Workspace, "TWIN", 2)
                );
                let names: Vec<_> = candidates.shown.iter().map(|c| c.name.as_str()).collect();
                assert_eq!(names, ["Twin", "twin"]);
            }
            other => panic!("not ambiguous: {other:?}"),
        }

        // Several workspaces and no text.
        match choose_workspace(&data, None).unwrap_err() {
            KeelError::Validation(ValidationError::WorkspaceNotChosen { candidates }) => {
                assert_eq!(candidates.total, 4);
                assert_eq!(candidates.shown.len(), 4);
            }
            other => panic!("not WorkspaceNotChosen: {other:?}"),
        }
        let message = choose_workspace(&data, None).unwrap_err().to_string();
        assert!(
            message.contains("Private") && message.contains("Work"),
            "{message}"
        );

        assert_eq!(files(&data), before, "no file changed");
    }

    #[test]
    fn a_list_of_candidates_is_cut_after_the_limit() {
        let tmp = TempDir::new();
        let data = tmp.path("data");
        let count = MAX_CANDIDATES + 2;
        for n in 0..count {
            make(&data, &format!("ws-{n:02}"), u64::try_from(n).unwrap() + 1);
        }
        match choose_workspace(&data, None).unwrap_err() {
            KeelError::Validation(ValidationError::WorkspaceNotChosen { candidates }) => {
                assert_eq!(candidates.total, count);
                assert_eq!(candidates.shown.len(), MAX_CANDIDATES);
            }
            other => panic!("not WorkspaceNotChosen: {other:?}"),
        }
        let (_, _, shown, total) = no_match(choose_workspace(&data, Some("nope")).unwrap_err());
        assert_eq!((shown.len(), total), (MAX_CANDIDATES, count));
    }

    #[test]
    fn a_workspace_with_a_problem_is_not_chosen() {
        let tmp = TempDir::new();
        let data = tmp.path("data");
        make(&data, "Good", 1);
        let good = only(&data);
        let broken = folder(&data, "broken");
        fs::create_dir_all(&broken).unwrap();
        fs::write(broken.join("workspace.json"), b"{ not json").unwrap();

        // Without a text it is one of two workspaces; the one that can be read is named by ID.
        assert!(matches!(
            choose_workspace(&data, None),
            Err(KeelError::Validation(
                ValidationError::WorkspaceNotChosen { .. }
            ))
        ));
        assert_eq!(choose_workspace(&data, Some("good")).unwrap().dir, good.dir);

        // Alone, it is refused with its problem and the workspaces that are there.
        fs::remove_dir_all(&good.dir).unwrap();
        let before_alone = files(&data);
        match choose_workspace(&data, None).unwrap_err() {
            KeelError::Validation(ValidationError::WorkspaceUnreadable {
                workspace,
                problem,
                available,
            }) => {
                assert!(workspace.contains("broken"), "{workspace}");
                assert_ne!(problem, "");
                assert_eq!(available.total, 0);
            }
            other => panic!("not WorkspaceUnreadable: {other:?}"),
        }
        assert_eq!(files(&data), before_alone);
    }

    fn copied(error: KeelError) -> (String, Vec<String>) {
        match error {
            KeelError::Validation(ValidationError::WorkspaceCopied { workspace, folders }) => {
                (workspace, folders)
            }
            other => panic!("not WorkspaceCopied: {other:?}"),
        }
    }

    #[test]
    fn a_workspace_in_two_folders_is_not_chosen_by_its_id_its_name_or_without_a_text() {
        let tmp = TempDir::new();
        let data = tmp.path("data");
        make_in(&data, "Home", "Home", 1);
        let home = only(&data);
        let id = home.id.unwrap().to_string();
        copy_dir(&home.dir, &folder(&data, "Home - Copy"));
        let folders = vec![
            home.dir.display().to_string(),
            folder(&data, "Home - Copy").display().to_string(),
        ];

        // The ID, the name and no text all lead to the two folders, and none picks one.
        for text in [Some(id.as_str()), Some("home"), None] {
            let error = choose_workspace(&data, text).unwrap_err();
            let message = error.to_string();
            let (workspace, mut named) = copied(error);
            named.sort();
            let mut expected = folders.clone();
            expected.sort();
            assert_eq!((workspace, named), (id.clone(), expected), "{text:?}");
            assert!(
                folders.iter().all(|folder| message.contains(folder))
                    && message.contains("move or remove"),
                "{message}"
            );
        }

        // A third workspace is still chosen by its name and by its ID, and without a text the
        // data folder holds several workspaces.
        make(&data, "Work", 2);
        let before = files(&data);
        let work = choose_workspace(&data, Some("work")).unwrap();
        let work_id = work.id.unwrap().to_string();
        assert_eq!(choose_workspace(&data, Some(&work_id)).unwrap(), work);
        assert!(matches!(
            choose_workspace(&data, None),
            Err(KeelError::Validation(
                ValidationError::WorkspaceNotChosen { .. }
            ))
        ));
        assert_eq!(
            copied(choose_workspace(&data, Some("HOME")).unwrap_err()).0,
            id
        );
        assert_eq!(files(&data), before, "no file changed");
    }

    #[test]
    fn a_copy_with_another_name_does_not_make_either_name_choose_a_folder() {
        let tmp = TempDir::new();
        let data = tmp.path("data");
        make_in(&data, "Home", "Home", 1);
        let home = only(&data);
        let id = home.id.unwrap().to_string();
        let copy = folder(&data, "Home - Copy");
        copy_dir(&home.dir, &copy);
        // The original is renamed, so the two folders hold one workspace under two names.
        {
            let mut core = open_human(&home, 1);
            run(&mut core, rename("Office"));
        }
        let mut expected = vec![home.dir.display().to_string(), copy.display().to_string()];
        expected.sort();
        let listed: Vec<_> = list_workspaces(&data)
            .unwrap()
            .into_iter()
            .map(|summary| summary.name.unwrap())
            .collect();
        assert_eq!(listed, ["Home", "Office"]);

        // The ID, the name of the original, the name of the copy and no text are all refused.
        for text in [Some(id.as_str()), Some("office"), Some("HOME"), None] {
            let error = choose_workspace(&data, text).unwrap_err();
            let message = error.to_string();
            let (workspace, mut named) = copied(error);
            named.sort();
            assert_eq!(
                (workspace, named),
                (id.clone(), expected.clone()),
                "{text:?}"
            );
            assert!(
                expected.iter().all(|folder| message.contains(folder)),
                "{message}"
            );
        }

        // A third, healthy workspace is still chosen by its name and its ID; without a text the
        // data folder holds several workspaces. Naming it "Home" makes "home" match it and the
        // copy together, which is refused too.
        make(&data, "Work", 2);
        let work = choose_workspace(&data, Some("work")).unwrap();
        let work_id = work.id.unwrap().to_string();
        assert_eq!(choose_workspace(&data, Some(&work_id)).unwrap(), work);
        assert!(matches!(
            choose_workspace(&data, None),
            Err(KeelError::Validation(
                ValidationError::WorkspaceNotChosen { .. }
            ))
        ));
        make_in(&data, "Third", "home", 3);
        let before_third = files(&data);
        assert_eq!(
            copied(choose_workspace(&data, Some("home")).unwrap_err()).0,
            id
        );
        assert_eq!(files(&data), before_third, "no file changed");
    }

    #[test]
    fn a_copy_that_cannot_be_read_still_holds_the_workspace() {
        let tmp = TempDir::new();
        let data = tmp.path("data");
        make_in(&data, "Home", "Home", 1);
        let home = only(&data);
        let id = home.id.unwrap().to_string();
        let copy = folder(&data, "Home - Copy");
        copy_dir(&home.dir, &copy);
        fs::write(copy.join("doc").join("snapshot-1.bin"), b"not a snapshot").unwrap();
        let listed = list_workspaces(&data).unwrap();
        assert_eq!(listed.iter().filter(|s| s.problem.is_some()).count(), 1);

        let before = files(&data);
        for text in [Some(id.as_str()), Some("home"), None] {
            assert_eq!(copied(choose_workspace(&data, text).unwrap_err()).0, id);
        }
        assert_eq!(files(&data), before, "no file changed");
    }

    #[test]
    fn a_workspace_with_a_problem_cannot_be_opened_as_an_agent() {
        let tmp = TempDir::new();
        let data = tmp.path("data");
        make(&data, "Good", 1);
        let broken = folder(&data, "broken");
        fs::create_dir_all(&broken).unwrap();
        fs::write(broken.join("workspace.json"), b"{ not json").unwrap();
        let summaries = list_workspaces(&data).unwrap();
        let unreadable = summaries
            .iter()
            .find(|summary| summary.problem.is_some())
            .unwrap();
        // It has no ID to name it by, so it cannot be opened either.
        let error = Core::open_as_agent(unreadable, &claude(Client::Mcp)).unwrap_err();
        assert!(
            matches!(
                error,
                KeelError::Validation(ValidationError::WorkspaceUnreadable { .. })
            ),
            "{error:?}"
        );
    }

    // ---- opening as an identity ------------------------------------------------------------

    #[test]
    fn an_identity_needs_a_name_and_an_agent_client() {
        for name in ["", "  "] {
            assert_eq!(
                AgentIdentity::new(name, Client::Mcp),
                Err(ValidationError::Person(PersonError::EmptyDisplayName).into())
            );
        }
        for client in [Client::App, Client::System] {
            assert_eq!(
                AgentIdentity::new("Claude", client),
                Err(ValidationError::AgentClient(client).into())
            );
        }
        assert!(AgentIdentity::new("Claude", Client::Cli).is_ok());
    }

    #[test]
    fn opening_and_reading_as_an_unused_identity_changes_nothing() {
        let tmp = TempDir::new();
        let data = tmp.path("data");
        make(&data, "Home", 1);
        let summary = only(&data);
        let reader = open_human(&summary, 1);
        let people_before = people(&reader);
        let version = reader.version().unwrap();
        let export = reader.canonical_export().unwrap();
        drop(reader);

        let core = open_agent(&summary, &claude(Client::Mcp), 7);
        assert_eq!(
            core.author(),
            claude(Client::Mcp).author(workspace_id(&core))
        );
        assert_eq!(people(&core), people_before);
        assert_eq!(workspace_id(&core), summary.id.unwrap());
        let _ = activity(&core);
        let _ = projects(&core);
        assert_eq!(core.version().unwrap(), version);
        assert_eq!(core.canonical_export().unwrap(), export);
        drop(core);

        let reader = open_human(&summary, 2);
        assert_eq!(people(&reader), people_before);
        assert_eq!(reader.version().unwrap(), version);
    }

    #[test]
    fn the_settings_cannot_change_who_the_core_writes_as() {
        let tmp = TempDir::new();
        let data = tmp.path("data");
        make(&data, "Home", 1);
        let summary = only(&data);
        let identity = claude(Client::Cli);
        // The settings are built for another author, whose policy is replaced by the identity's.
        let mut core = Core::open_as_agent_with(&summary, &identity, |_| {
            CoreConfig::new(human()).with_ids(SeededIdSource::new(3))
        })
        .unwrap();
        let expected = identity.author(summary.id.unwrap());
        assert_eq!(core.author(), expected);
        assert_ne!(core.author(), human());
        assert!(matches!(
            core.execute(&human(), rename("Nope")),
            Err(KeelError::Validation(ValidationError::ForeignAuthor { .. }))
        ));
        run(&mut core, rename("Written"));
        assert_eq!(agents(&core)[0].id, expected.person);
    }

    #[test]
    fn a_summary_of_another_workspace_is_refused() {
        let tmp = TempDir::new();
        let data = tmp.path("data");
        make(&data, "One", 1);
        make(&data, "Two", 2);
        let one = choose_workspace(&data, Some("One")).unwrap();
        let two = choose_workspace(&data, Some("Two")).unwrap();
        let wrong = WorkspaceSummary {
            dir: two.dir.clone(),
            ..one
        };
        let error = Core::open_as_agent(&wrong, &claude(Client::Mcp)).unwrap_err();
        assert!(matches!(error, KeelError::Storage(_)), "{error:?}");
    }

    #[test]
    fn a_folder_that_holds_another_workspace_is_refused_before_anything_is_written() {
        let tmp = TempDir::new();
        let data = tmp.path("data");
        make(&data, "One", 1);
        make(&data, "Two", 2);
        let one = choose_workspace(&data, Some("One")).unwrap();
        let two = choose_workspace(&data, Some("Two")).unwrap();
        let wrong = WorkspaceSummary {
            dir: two.dir.clone(),
            ..one.clone()
        };
        let before = files(&two.dir);
        let error = Core::open_as_agent(&wrong, &claude(Client::Mcp)).unwrap_err();
        let KeelError::Storage(message) = &error else {
            panic!("not a storage error: {error:?}");
        };
        assert!(
            message.contains(&two.id.unwrap().to_string())
                && message.contains(&one.id.unwrap().to_string()),
            "{message}"
        );
        // No peer slot, migration, repair commit, lock file or index file.
        assert_eq!(files(&two.dir), before);
        // The workspace it holds still opens.
        let own = open_agent(&two, &claude(Client::Mcp), 3);
        assert_eq!(workspace_id(&own), two.id.unwrap());
    }

    /// Puts what `from` holds over `to`, as a folder replaced by a copy of another workspace
    /// would be, except for the lock files, which the process that has `to` open holds.
    fn replace_with(from: &Path, to: &Path) {
        for entry in fs::read_dir(from).unwrap() {
            let entry = entry.unwrap();
            let target = to.join(entry.file_name());
            if entry.file_type().unwrap().is_dir() {
                fs::create_dir_all(&target).unwrap();
                replace_with(&entry.path(), &target);
            } else if !entry.file_name().to_string_lossy().ends_with(".lock") {
                fs::copy(entry.path(), target).unwrap();
            }
        }
    }

    /// Every file under `dir` with its length and, where the file can be read, its bytes: a file
    /// whose range a process that has the folder open holds locked cannot be.
    fn files_while_open(dir: &Path) -> BTreeMap<PathBuf, (u64, Option<Vec<u8>>)> {
        fn walk(dir: &Path, found: &mut BTreeMap<PathBuf, (u64, Option<Vec<u8>>)>) {
            for entry in fs::read_dir(dir).unwrap() {
                let path = entry.unwrap().path();
                if path.is_dir() {
                    walk(&path, found);
                } else {
                    let len = fs::metadata(&path).unwrap().len();
                    found.insert(path.clone(), (len, fs::read(&path).ok()));
                }
            }
        }
        let mut found = BTreeMap::new();
        walk(dir, &mut found);
        found
    }

    #[test]
    fn a_reopen_after_a_failure_refuses_a_folder_that_now_holds_another_workspace() {
        let tmp = TempDir::new();
        let data = tmp.path("data");
        make(&data, "One", 1);
        make(&data, "Two", 2);
        let one = choose_workspace(&data, Some("One")).unwrap();
        let two = choose_workspace(&data, Some("Two")).unwrap();
        let mut core = open_agent(&one, &claude(Client::Mcp), 7);
        let author = core.author();
        run(&mut core, project("Alpha", "ALP"));

        replace_with(&two.dir, &one.dir);
        let swapped = files_while_open(&one.dir);

        // A write that fails makes the core open the folder again.
        core.fail_next_command_after(1);
        let failed = core.execute(&author, project("Beta", "BET"));
        assert!(matches!(failed, Err(KeelError::Storage(_))), "{failed:?}");

        // The core is closed, says why, and nothing was written to the folder.
        let held = two.id.unwrap().to_string();
        for result in [
            core.execute(&author, project("Gamma", "GAM")).map(|_| ()),
            core.query(&Query::Workspace).map(|_| ()),
        ] {
            let Err(KeelError::Storage(message)) = result else {
                panic!("a closed core answered: {result:?}");
            };
            assert!(message.contains(&held), "{message}");
            assert!(message.contains(&one.id.unwrap().to_string()), "{message}");
        }
        // The lock files are readable only once the core has let go of them.
        let after = files_while_open(&one.dir);
        assert_eq!(
            after.keys().collect::<Vec<_>>(),
            swapped.keys().collect::<Vec<_>>()
        );
        for (path, (len, bytes)) in &after {
            let (before_len, before_bytes) = &swapped[path];
            assert_eq!(len, before_len, "{}", path.display());
            if bytes.is_some() && before_bytes.is_some() {
                assert_eq!(bytes, before_bytes, "{}", path.display());
            }
        }
    }

    #[test]
    fn a_reopen_after_a_failure_takes_in_the_folder_of_the_same_workspace() {
        let tmp = TempDir::new();
        let data = tmp.path("data");
        make(&data, "One", 1);
        let one = only(&data);
        let mut core = open_agent(&one, &claude(Client::Mcp), 7);
        let author = core.author();
        core.fail_next_command_after(1);
        let failed = core.execute(&author, project("Alpha", "ALP"));
        assert!(matches!(failed, Err(KeelError::Storage(_))), "{failed:?}");
        let done = core.execute(&author, project("Alpha", "ALP")).unwrap();
        assert_eq!(projects(&core), [created_project(&done)]);
    }

    // ---- the first command -----------------------------------------------------------------

    #[test]
    fn the_first_command_that_changes_the_document_makes_two_commits() {
        let tmp = TempDir::new();
        let data = tmp.path("data");
        make(&data, "Home", 1);
        let summary = only(&data);
        let identity = claude(Client::Mcp);
        let person_id = identity.person_id(summary.id.unwrap());
        let mut core = open_agent(&summary, &identity, 7);
        let subscription = core.subscribe();
        let people_before = people(&core).len();

        let first = run(&mut core, project("Alpha", "ALP"));
        assert!(first.change.is_some());
        assert!(
            !first.created.contains(&ChangedEntity::Person(person_id))
                && !first.changed.contains(&ChangedEntity::Person(person_id))
        );
        let seen = events(&subscription);
        assert_eq!(seen.len(), 2);
        assert_eq!(seen[0].entities, [ChangedEntity::Person(person_id)]);
        assert!(seen[0].command_id.is_some() && seen[0].command_id != Some(first.command_id));
        assert_eq!(seen[1].command_id, Some(first.command_id));
        assert_eq!(seen[1].entities, first.changed);
        assert_ne!(seen[0].version, seen[1].version);
        assert_eq!(seen[1].version, core.version().unwrap());
        assert_eq!(first.version, core.version().unwrap());

        // The person: kind agent, named for the identity, live, created by itself.
        let agent = agents(&core);
        assert_eq!(agent.len(), 1);
        assert_eq!(agent[0].id, person_id);
        assert_eq!(agent[0].display_name, "Claude via MCP");
        assert!(agent[0].is_live());
        assert_eq!(agent[0].audit.created_by, person_id);
        assert_eq!(people(&core).len(), people_before + 1);

        // History names the person, its kind and the client for both commits, and the peer's row
        // names the same person.
        let mine: Vec<_> = activity(&core)
            .into_iter()
            .filter(|entry| entry.author == person_id)
            .collect();
        let commands: Vec<_> = mine.iter().map(|entry| entry.command.as_str()).collect();
        assert!(commands.contains(&"create_person"), "{commands:?}");
        assert!(commands.contains(&"create_project"), "{commands:?}");
        for entry in &mine {
            assert_eq!(entry.author_kind, AuthorKind::Agent);
            assert_eq!(entry.client, Client::Mcp);
            assert_eq!(entry.attribution, Attribution::Commit);
        }
        match core.query(&Query::Peers).unwrap() {
            QueryResult::Peers(peers) => {
                let row = peers
                    .into_iter()
                    .find(|peer| peer.peer == core.peer_id().unwrap())
                    .expect("the peer of the core has a row");
                assert_eq!((row.person, row.client), (person_id, Client::Mcp));
            }
            other => panic!("not peers: {other:?}"),
        }

        // A later command is one commit.
        let second = run(&mut core, project("Beta", "BET"));
        let seen = events(&subscription);
        assert_eq!(seen.len(), 1);
        assert_eq!(seen[0].command_id, Some(second.command_id));
        assert_eq!(agents(&core).len(), 1);
        drop(core);

        // And so is a later process of the identity.
        let mut core = open_agent(&summary, &identity, 8);
        let subscription = core.subscribe();
        run(&mut core, project("Gamma", "GAM"));
        assert_eq!(events(&subscription).len(), 1);
        assert_eq!(agents(&core).len(), 1);
    }

    #[test]
    fn a_batch_is_one_command_and_the_undo_leaves_the_person() {
        let tmp = TempDir::new();
        let data = tmp.path("data");
        make(&data, "Home", 1);
        let summary = only(&data);
        let identity = claude(Client::Cli);
        let person_id = identity.person_id(summary.id.unwrap());
        let mut core = open_agent(&summary, &identity, 7);
        let subscription = core.subscribe();

        let done = run(
            &mut core,
            Command::Batch {
                commands: vec![project("Alpha", "ALP"), project("Beta", "BET")],
            },
        );
        assert_eq!(events(&subscription).len(), 2);
        assert_eq!(live_projects(&core).len(), 2);

        // The inverse is the command's: it deletes the projects, and not the person.
        let inverse = done.inverse.expect("a batch of creations has an inverse");
        run(&mut core, inverse);
        assert_eq!(events(&subscription).len(), 1);
        assert_eq!(live_projects(&core).len(), 0);
        assert_eq!(projects(&core).len(), 2, "the projects are tombstoned");
        assert!(agents(&core)[0].is_live());
        assert_eq!(agents(&core)[0].id, person_id);
    }

    #[test]
    fn a_first_command_that_is_refused_or_changes_nothing_writes_nothing() {
        let tmp = TempDir::new();
        let data = tmp.path("data");
        make(&data, "Home", 1);
        let summary = only(&data);
        let identity = claude(Client::Mcp);
        let ada = {
            let reader = open_human(&summary, 1);
            people(&reader)[0].clone()
        };
        let mut core = open_agent(&summary, &identity, 7);
        let subscription = core.subscribe();
        let version = core.version().unwrap();
        let export = core.canonical_export().unwrap();
        let author = core.author();

        // Refused.
        for refused in [rename(""), Command::Batch { commands: vec![] }] {
            assert!(matches!(
                core.execute(&author, refused),
                Err(KeelError::Validation(_))
            ));
        }
        // Changes nothing: the name it has, the values a person has, and a batch of both.
        let same_name = rename("Home");
        let same_person = Command::UpdatePerson {
            id: ada.id,
            display_name: ada.display_name.clone(),
            email: ada.email.clone(),
        };
        for unchanged in [
            same_name.clone(),
            same_person.clone(),
            Command::Batch {
                commands: vec![same_name, same_person],
            },
        ] {
            let done = core.execute(&author, unchanged).unwrap();
            assert!(done.change.is_none());
        }
        assert_eq!(agents(&core), []);
        assert_eq!(core.version().unwrap(), version);
        assert_eq!(core.canonical_export().unwrap(), export);
        assert_eq!(events(&subscription), []);

        // The command that does change something still makes both commits.
        run(&mut core, rename("Renamed"));
        assert_eq!(events(&subscription).len(), 2);
        assert_eq!(agents(&core).len(), 1);
    }

    #[test]
    fn a_command_that_fails_after_the_person_was_written_leaves_the_person_and_nothing_else() {
        let tmp = TempDir::new();
        let data = tmp.path("data");
        make(&data, "Home", 1);
        let summary = only(&data);
        let identity = claude(Client::Mcp);
        let mut core = open_agent(&summary, &identity, 7);
        let subscription = core.subscribe();
        let author = core.author();

        core.fail_next_command_after(1);
        let failed = core.execute(&author, project("Alpha", "ALP"));
        assert!(matches!(failed, Err(KeelError::Storage(_))), "{failed:?}");
        // The person is durable and the project is not; no rank cache and no index is left from
        // the command.
        assert_eq!(agents(&core).len(), 1);
        assert_eq!(projects(&core), []);
        assert!(core.cached_last_ranks().is_none());
        assert!(core.index_is_current());
        assert_eq!(
            core.index_dump().unwrap().unwrap(),
            core.rebuilt_index_dump().unwrap()
        );
        let seen = events(&subscription);
        assert_eq!(
            seen.len(),
            1,
            "only the person's commit was announced: {seen:?}"
        );
        assert_eq!(seen[0].version, core.version().unwrap());

        // The next command finds the person and makes one commit.
        let done = core.execute(&author, project("Alpha", "ALP")).unwrap();
        assert_eq!(events(&subscription).len(), 1);
        assert_eq!(agents(&core).len(), 1);
        assert_eq!(projects(&core), [created_project(&done)]);
        drop(core);

        // The same is true of a process that was gone when the command would have run.
        let reader = open_human(&summary, 1);
        assert_eq!(agents(&reader).len(), 1);
    }

    fn created_project(done: &keel_core::Executed) -> NodeId {
        match done.created.as_slice() {
            [ChangedEntity::Project(id), ..] => *id,
            other => panic!("no created project: {other:?}"),
        }
    }

    #[test]
    fn a_process_that_ends_between_the_two_commits_leaves_a_person_the_next_command_uses() {
        let tmp = TempDir::new();
        let data = tmp.path("data");
        make(&data, "Home", 1);
        let summary = only(&data);
        let identity = claude(Client::Mcp);
        let mut core = open_agent(&summary, &identity, 7);
        let author = core.author();
        // The process ends right after the first commit is durable.
        core.set_after_commit_hook(|| resume_unwind(Box::new(())));
        let ended = catch_unwind(AssertUnwindSafe(|| {
            core.execute(&author, project("Alpha", "ALP"))
        }));
        assert!(ended.is_err());
        drop(core);

        let mut core = open_agent(&summary, &identity, 8);
        assert_eq!(agents(&core).len(), 1);
        assert_eq!(projects(&core), []);
        let subscription = core.subscribe();
        run(&mut core, project("Alpha", "ALP"));
        assert_eq!(events(&subscription).len(), 1);
        let creations = activity(&core)
            .into_iter()
            .filter(|entry| entry.command == "create_person" && entry.author == author.person)
            .count();
        assert_eq!(creations, 1);
    }

    // ---- two processes and two replicas ----------------------------------------------------

    /// What both cores must hold once they have taken in each other's changes: one live person
    /// of the identity, and the changes of both commands credited to it.
    fn assert_one_person(cores: &[&Core], identity: &AgentIdentity, workspace: WorkspaceId) {
        let person_id = identity.person_id(workspace);
        for core in cores {
            let found = agents(core);
            assert_eq!(found.len(), 1, "{found:?}");
            assert_eq!(found[0].id, person_id);
            assert_eq!(found[0].display_name, identity.display_name());
            assert!(found[0].is_live());
            let created: Vec<_> = activity(core)
                .into_iter()
                .filter(|entry| entry.command == "create_project")
                .collect();
            assert_eq!(created.len(), 2);
            for entry in created {
                assert_eq!(entry.author, person_id);
                assert_eq!(entry.author_kind, AuthorKind::Agent);
            }
            let peers = match core.query(&Query::Peers).unwrap() {
                QueryResult::Peers(peers) => peers,
                other => panic!("not peers: {other:?}"),
            };
            let agent_peers: Vec<_> = peers
                .iter()
                .filter(|peer| peer.client == identity.client())
                .collect();
            assert_eq!(agent_peers.len(), 2, "{peers:?}");
            assert!(agent_peers.iter().all(|peer| peer.person == person_id));
        }
        assert_eq!(
            cores[0].canonical_export().unwrap(),
            cores[1].canonical_export().unwrap()
        );
    }

    #[test]
    fn two_processes_that_use_an_identity_for_the_first_time_create_one_person() {
        let tmp = TempDir::new();
        let data = tmp.path("data");
        make(&data, "Home", 1);
        let summary = only(&data);
        let identity = claude(Client::Mcp);
        let mut a = open_agent(&summary, &identity, 7);
        let mut b = open_agent(&summary, &identity, 8);
        assert_ne!(a.peer_id().unwrap(), b.peer_id().unwrap());

        // Neither has seen the other's changes.
        run(&mut a, project("Alpha", "ALP"));
        run(&mut b, project("Beta", "BET"));
        assert_eq!(agents(&a).len(), 1);
        assert_eq!(agents(&b).len(), 1);

        ship(&mut a, &mut b);
        ship(&mut b, &mut a);
        assert_one_person(&[&a, &b], &identity, summary.id.unwrap());
    }

    #[test]
    fn two_replicas_that_use_an_identity_for_the_first_time_create_one_person() {
        let tmp = TempDir::new();
        let data = tmp.path("data");
        make(&data, "Home", 1);
        let first = only(&data);
        let second_dir = tmp.path("replica");
        copy_dir(&first.dir, &second_dir);
        let second = WorkspaceSummary {
            dir: second_dir,
            ..first.clone()
        };
        let identity = claude(Client::Mcp);
        let mut a = open_agent(&first, &identity, 7);
        let mut b = open_agent(&second, &identity, 8);

        run(&mut a, project("Alpha", "ALP"));
        run(&mut b, project("Beta", "BET"));
        ship(&mut a, &mut b);
        ship(&mut b, &mut a);
        assert_one_person(&[&a, &b], &identity, first.id.unwrap());
    }

    #[test]
    fn a_person_another_process_created_is_used_once_it_is_taken_in() {
        let tmp = TempDir::new();
        let data = tmp.path("data");
        make(&data, "Home", 1);
        let summary = only(&data);
        let identity = claude(Client::Mcp);
        let mut late = open_agent(&summary, &identity, 7);
        let mut early = open_agent(&summary, &identity, 8);
        run(&mut early, project("Alpha", "ALP"));
        ship(&mut early, &mut late);

        let subscription = late.subscribe();
        run(&mut late, project("Beta", "BET"));
        assert_eq!(events(&subscription).len(), 1);
        assert_eq!(agents(&late).len(), 1);
    }

    #[test]
    fn a_person_that_one_replica_deletes_while_another_creates_it_stays_deleted_on_both() {
        let tmp = TempDir::new();
        let data = tmp.path("data");
        make(&data, "Home", 1);
        let first = only(&data);
        let second_dir = tmp.path("replica");
        copy_dir(&first.dir, &second_dir);
        let second = WorkspaceSummary {
            dir: second_dir,
            ..first.clone()
        };
        let identity = claude(Client::Mcp);
        let person_id = identity.person_id(first.id.unwrap());
        let mut a = open_agent(&first, &identity, 7);
        let mut b = open_agent(&second, &identity, 8);

        run(&mut a, project("Alpha", "ALP"));
        run(&mut a, Command::DeletePerson { id: person_id });
        run(&mut b, project("Beta", "BET"));
        ship(&mut a, &mut b);
        ship(&mut b, &mut a);

        assert_eq!(a.canonical_export().unwrap(), b.canonical_export().unwrap());
        for core in [&mut a, &mut b] {
            let found = agents(core);
            assert_eq!(found.len(), 1);
            assert!(!found[0].is_live());
            let author = core.author();
            let refused = core.execute(&author, project("Gamma", "GAM"));
            assert_eq!(
                refused,
                Err(ValidationError::AgentPersonDeleted {
                    person: person_id,
                    name: "Claude via MCP".to_owned(),
                }
                .into())
            );
        }
    }

    // ---- a person that was deleted or renamed ----------------------------------------------

    #[test]
    fn an_identity_whose_person_was_deleted_reads_and_runs_no_command_until_it_is_restored() {
        let tmp = TempDir::new();
        let data = tmp.path("data");
        make(&data, "Home", 1);
        let summary = only(&data);
        let identity = claude(Client::Mcp);
        let person_id = identity.person_id(summary.id.unwrap());
        let mut agent = open_agent(&summary, &identity, 7);
        let mut person = open_human(&summary, 1);
        run(&mut agent, project("Alpha", "ALP"));
        ship(&mut agent, &mut person);
        run(&mut person, Command::DeletePerson { id: person_id });
        ship(&mut person, &mut agent);

        // Queries work.
        assert!(!agents(&agent)[0].is_live());
        assert_eq!(projects(&agent).len(), 1);
        let version = agent.version().unwrap();
        let export = agent.canonical_export().unwrap();
        let subscription = agent.subscribe();
        let author = agent.author();
        let expected: KeelError = ValidationError::AgentPersonDeleted {
            person: person_id,
            name: "Claude via MCP".to_owned(),
        }
        .into();
        // Every command is refused, valid or not, and so is the restoration of its own person.
        for command in [
            project("Beta", "BET"),
            rename("Written"),
            rename(""),
            Command::RestorePerson { id: person_id },
            Command::Batch {
                commands: vec![rename("One")],
            },
        ] {
            assert_eq!(agent.execute(&author, command), Err(expected.clone()));
        }
        let message = expected.to_string();
        assert!(
            message.contains(&person_id.to_string()) && message.contains("restore"),
            "{message}"
        );
        assert_eq!(agent.version().unwrap(), version);
        assert_eq!(agent.canonical_export().unwrap(), export);
        assert_eq!(events(&subscription), []);

        // Restored by someone else, it runs again.
        run(&mut person, Command::RestorePerson { id: person_id });
        ship(&mut person, &mut agent);
        events(&subscription);
        run(&mut agent, project("Beta", "BET"));
        assert_eq!(events(&subscription).len(), 1);
        assert_eq!(projects(&agent).len(), 2);
    }

    #[test]
    fn a_person_that_was_renamed_keeps_its_name_and_is_used() {
        let tmp = TempDir::new();
        let data = tmp.path("data");
        make(&data, "Home", 1);
        let summary = only(&data);
        let identity = claude(Client::Mcp);
        let person_id = identity.person_id(summary.id.unwrap());
        let mut agent = open_agent(&summary, &identity, 7);
        run(&mut agent, project("Alpha", "ALP"));
        drop(agent);
        let mut person = open_human(&summary, 1);
        run(
            &mut person,
            Command::UpdatePerson {
                id: person_id,
                display_name: "The assistant".to_owned(),
                email: None,
            },
        );
        drop(person);

        let mut agent = open_agent(&summary, &identity, 8);
        let subscription = agent.subscribe();
        run(&mut agent, project("Beta", "BET"));
        assert_eq!(events(&subscription).len(), 1);
        let found = agents(&agent);
        assert_eq!(found.len(), 1);
        assert_eq!(found[0].display_name, "The assistant");
        assert!(found[0].is_live());
    }

    // ---- compaction and read-only workspaces -----------------------------------------------

    #[test]
    fn a_one_shot_process_can_be_configured_never_to_compact() {
        let tmp = TempDir::new();
        let data = tmp.path("data");
        make(&data, "Home", 1);
        let summary = only(&data);
        // A second process has the workspace open and a log past the default byte threshold: a
        // few records with a large name.
        let mut other = Core::open(
            &summary.dir,
            human_config(501).with_compaction(CompactionPolicy {
                max_records: usize::MAX,
                max_bytes: u64::MAX,
            }),
        )
        .unwrap();
        let default = CompactionPolicy::default();
        let big = usize::try_from(default.max_bytes / 3).unwrap() + 1;
        for n in 0..4 {
            run_as_human(&mut other, rename(&format!("{n}{}", "x".repeat(big))));
        }
        let identity = claude(Client::Cli);

        // With the default policy the log is past the threshold, and the command tries a
        // compaction (which fails while the other process holds the workspace) ...
        let mut core = Core::open_as_agent_with(&summary, &identity, |config| {
            config
                .with_ids(SeededIdSource::new(7))
                .with_peer_ids(SeededPeerIds::new(7))
                .with_compaction(default)
        })
        .unwrap();
        run(&mut core, project("Alpha", "ALP"));
        assert!(core.compaction_attempts() >= 1);
        drop(core);

        // ... and with the policy that never compacts it does not.
        let mut core = Core::open_as_agent_with(&summary, &identity, |config| {
            config
                .with_ids(SeededIdSource::new(8))
                .with_peer_ids(SeededPeerIds::new(8))
                .with_compaction(CompactionPolicy::never())
        })
        .unwrap();
        run(&mut core, project("Beta", "BET"));
        run(&mut core, project("Gamma", "GAM"));
        assert_eq!(core.compaction_attempts(), 0);
        assert_eq!(projects(&core).len(), 3);
    }

    fn run_as_human(core: &mut Core, command: Command) {
        core.execute(&human(), command).unwrap();
    }

    const TO_NEXT_SCHEMA: &[Migration] = &[Migration {
        from: keel_store::CURRENT_SCHEMA_VERSION,
        to: keel_store::CURRENT_SCHEMA_VERSION + 1,
        name: "test-next-schema",
        apply: |_, _| Ok(()),
    }];

    #[test]
    fn a_workspace_written_by_a_newer_keel_opens_read_only_as_an_agent() {
        let tmp = TempDir::new();
        let data = tmp.path("data");
        make(&data, "Home", 1);
        let summary = only(&data);
        // A client that knows the next schema version migrates the workspace.
        let mut steps = Registry::shipped().migrations().to_vec();
        steps.extend_from_slice(TO_NEXT_SCHEMA);
        let ahead = Registry::new(
            Box::leak(steps.into_boxed_slice()),
            keel_store::CURRENT_SCHEMA_VERSION + 1,
        );
        let (newer, _) = Store::open_with_registry(
            &summary.dir,
            &PeerPolicy::new(human()),
            &ahead,
            &clock(1_770_000_000_000),
        )
        .unwrap();
        drop(newer);
        let summary = only(&data);
        assert!(summary.read_only);

        let mut core = open_agent(&summary, &claude(Client::Mcp), 7);
        assert!(core.is_read_only());
        assert_eq!(workspace_id(&core), summary.id.unwrap());
        let subscription = core.subscribe();
        let author = core.author();
        let expected = KeelError::ReadOnly {
            doc_version: keel_store::CURRENT_SCHEMA_VERSION + 1,
            supported: keel_store::CURRENT_SCHEMA_VERSION,
        };
        for command in [project("Alpha", "ALP"), rename("Written"), rename("")] {
            assert_eq!(core.execute(&author, command), Err(expected.clone()));
        }
        assert_eq!(agents(&core), []);
        assert_eq!(events(&subscription), []);
        let _ = activity(&core);
    }
}
