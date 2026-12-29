//! The backup a writing open makes before it migrates a workspace, through `Core::open` and
//! `Core::open_as_agent`, the opens of the app, `keel` and `keel-mcp`. Every test works in
//! temporary directories it creates and removes.

mod common;

mod migration_backup {
    use std::fs::{self, File};
    use std::path::{Path, PathBuf};

    use keel_core::{AgentIdentity, Client, Core, KeelError, choose_workspace};
    use keel_domain::{FixedClock, SeededIdSource, Timestamp, WorkspaceId};
    use keel_store::{BackupArchive, CURRENT_SCHEMA_VERSION, Store};

    use crate::common::{TempDir, config, person};

    /// The document schema version of the committed fixture, one the current build migrates.
    const OLDER: u32 = 4;

    fn workspace_id() -> WorkspaceId {
        "01900000-0000-7000-8000-000000000001".parse().unwrap()
    }

    fn fixture() -> Vec<u8> {
        fs::read(
            Path::new(env!("CARGO_MANIFEST_DIR"))
                .join("..")
                .join("keel-store")
                .join("tests")
                .join("fixtures")
                .join("schema-v4.bin"),
        )
        .unwrap()
    }

    /// A data folder with one workspace of schema version 4. Returns both folders.
    fn data_folder(tmp: &TempDir) -> (PathBuf, PathBuf) {
        let data = tmp.path("data");
        let dir = data.join("workspaces").join("Home");
        let clock = FixedClock::new(Timestamp::from_millis(1_770_000_000_000));
        Store::create(&dir, workspace_id(), &SeededIdSource::new(7), &clock).unwrap();
        fs::write(dir.join("doc").join("snapshot-1.bin"), fixture()).unwrap();
        (data, dir)
    }

    /// The schema version each backup of the workspace holds.
    fn backed_up_versions(data: &Path) -> Vec<u32> {
        let folder = data.join("backups").join(workspace_id().to_string());
        fs::read_dir(folder)
            .unwrap()
            .map(|entry| {
                let path = entry.unwrap().path();
                let name = path.file_name().unwrap().to_string_lossy().into_owned();
                assert!(
                    name.starts_with("pre-schema-v4-") && name.ends_with(".keelbackup"),
                    "{name}"
                );
                BackupArchive::open(&path)
                    .unwrap()
                    .manifest()
                    .schema_version
            })
            .collect()
    }

    fn open_as(data: &Path, client: Client) -> Result<Core, KeelError> {
        let summary = choose_workspace(data, None).unwrap();
        Core::open_as_agent(&summary, &AgentIdentity::new("Claude", client).unwrap())
    }

    #[test]
    fn every_writing_open_backs_up_before_it_migrates() {
        let tmp = TempDir::new();
        let (data, dir) = data_folder(&tmp);
        drop(Core::open(&dir, config(1, 300)).unwrap());
        assert_eq!(backed_up_versions(&data), [OLDER]);

        for client in [Client::Cli, Client::Mcp] {
            let tmp = TempDir::new();
            let (data, _) = data_folder(&tmp);
            drop(open_as(&data, client).unwrap());
            assert_eq!(backed_up_versions(&data), [OLDER], "{client:?}");
        }
    }

    #[test]
    fn an_open_that_cannot_write_the_backup_fails_and_leaves_the_document() {
        let tmp = TempDir::new();
        let (data, dir) = data_folder(&tmp);
        fs::write(data.join("backups"), b"in the way").unwrap();

        let refusals = [
            Core::open(&dir, config(1, 300)).map(drop).unwrap_err(),
            open_as(&data, Client::Cli).map(drop).unwrap_err(),
            open_as(&data, Client::Mcp).map(drop).unwrap_err(),
        ];

        for refused in refusals {
            let KeelError::MigrationBackup { from, reason } = &refused else {
                panic!("{refused:?}");
            };
            assert_eq!(*from, OLDER);
            assert!(reason.contains("backups"), "{reason}");
            let wire = serde_json::to_value(&refused).unwrap();
            assert_eq!(wire["kind"], "storage");
            assert!(wire["message"].as_str().unwrap().contains(reason), "{wire}");
        }
        assert_eq!(
            fs::read(dir.join("doc").join("snapshot-1.bin")).unwrap(),
            fixture()
        );
        // The first open that can write the backup still finds version 4 to back up.
        fs::remove_file(data.join("backups")).unwrap();
        drop(Core::open(&dir, config(1, 300)).unwrap());
        assert_eq!(backed_up_versions(&data), [OLDER]);
    }

    fn lock_file(path: &Path) -> File {
        File::options()
            .create(true)
            .truncate(false)
            .read(true)
            .write(true)
            .open(path)
            .unwrap()
    }

    #[test]
    fn an_open_an_older_build_holds_back_writes_no_backup() {
        let tmp = TempDir::new();
        let (data, dir) = data_folder(&tmp);
        // An older build, stood in for by what it holds: the workspace lock and the lock of its
        // peer slot.
        let slot = dir.join("doc").join("updates").join("12345");
        fs::create_dir_all(&slot).unwrap();
        fs::write(slot.join("owner"), format!("mcp\n{}\n", person(1))).unwrap();
        let workspace = lock_file(&dir.join("workspace.lock"));
        workspace.lock_shared().unwrap();
        let peer = lock_file(&slot.join("peer.lock"));
        peer.lock().unwrap();

        for held in [
            Core::open(&dir, config(1, 300)).unwrap(),
            open_as(&data, Client::Cli).unwrap(),
        ] {
            assert_eq!(held.older_writer(), Some(Client::Mcp));
        }
        assert!(!data.join("backups").exists());

        drop((workspace, peer));
        let core = Core::open(&dir, config(1, 300)).unwrap();
        assert_eq!(
            core.canonical_export().unwrap()["meta"]["schema_version"],
            CURRENT_SCHEMA_VERSION
        );
        assert_eq!(backed_up_versions(&data), [OLDER]);
    }
}
