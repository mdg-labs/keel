//! Creating a workspace, and finding where workspaces live. Nothing here opens, creates or lists
//! the real data folder: the lookup is checked against made-up environments, and every
//! workspace is in a temporary directory.

mod common;

mod workspace {
    use std::collections::BTreeMap;
    use std::ffi::OsString;
    use std::path::PathBuf;

    use keel_core::{
        AuthorContext, Client, Core, KeelError, NewPerson, PersonKind, Query, QueryResult,
        SYSTEM_PERSON, StatusCategory, ValidationError, default_data_dir_with,
    };

    use crate::common::{
        TempDir, author, config, config_for, create, first_person, people, person, workflows,
    };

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
    fn a_folder_that_holds_a_workspace_is_not_created_over() {
        let tmp = TempDir::new();
        let dir = tmp.path("ws");
        drop(create(&dir));
        let error = Core::create(&dir, "Again", &first_person(), config(1, 2)).unwrap_err();
        assert!(matches!(error, KeelError::Storage(_)), "{error:?}");
        // The workspace that was there is untouched.
        let core = Core::open(&dir, config(1, 3)).unwrap();
        assert_eq!(people(&core, true).len(), 1);
    }
}
