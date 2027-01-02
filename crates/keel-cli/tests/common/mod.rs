//! Helpers of the tests of the built `keel` binary. Every test works in a temporary data folder
//! it makes and removes; none runs the binary without `KEEL_DATA_DIR`, and none reads the real
//! data folder.
#![allow(dead_code)]

use std::collections::BTreeSet;
use std::path::{Path, PathBuf};
use std::process::{Command, Stdio};

use keel_core::{
    AuthorContext, ChangedEntity, Client, Command as CoreCommand, CompactionPolicy, Core,
    CoreConfig, LocalDate, NewPerson, NodeId, NodeKind, PersonId, PersonKind, Place, Priority,
    Query, QueryResult, SeededIdSource, SeededPeerIds, StatusId, SteppingClock, Timestamp,
};
use serde_json::Value;

#[path = "../../../keel-core/tests/common/temp_dir.rs"]
pub mod temp_dir;

pub use temp_dir::TempDir;

/// The human who creates the workspaces of the tests.
pub fn human() -> AuthorContext {
    AuthorContext::new(
        "01900000-0000-7000-8000-000000000011".parse().unwrap(),
        Client::App,
    )
}

/// A second human, whose replica of a workspace is a peer of its own.
pub fn other() -> AuthorContext {
    AuthorContext::new(
        "01900000-0000-7000-8000-000000000022".parse().unwrap(),
        Client::App,
    )
}

pub fn config(seed: u64) -> CoreConfig {
    config_for(human(), seed)
}

pub fn config_for(author: AuthorContext, seed: u64) -> CoreConfig {
    CoreConfig::new(author)
        .with_clock(SteppingClock::new(
            Timestamp::from_millis(1_760_000_000_000),
            1_000,
        ))
        .with_ids(SeededIdSource::new(seed))
        .with_peer_ids(SeededPeerIds::new(seed))
}

/// The data folder of a test: a folder inside its temporary directory, which need not exist.
pub fn dir(data: &TempDir) -> PathBuf {
    data.path("data")
}

/// The folder of the workspace `folder` of the data folder of `data`.
pub fn folder(data: &TempDir, folder: &str) -> PathBuf {
    dir(data).join("workspaces").join(folder)
}

/// A new workspace called `name` in the data folder, made by the human.
pub fn create(data: &TempDir, name: &str, seed: u64) -> Core {
    Core::create(
        &folder(data, name),
        name,
        &NewPerson {
            display_name: "Ada".to_owned(),
            email: Some("ada@example.com".to_owned()),
        },
        config(seed),
    )
    .unwrap()
}

/// A copy of the folder `from` at `to`, which is another replica of the same workspace.
pub fn copy_dir(from: &Path, to: &Path) {
    std::fs::create_dir_all(to).unwrap();
    for entry in std::fs::read_dir(from).unwrap() {
        let entry = entry.unwrap();
        let target = to.join(entry.file_name());
        if entry.file_type().unwrap().is_dir() {
            copy_dir(&entry.path(), &target);
        } else {
            std::fs::copy(entry.path(), target).unwrap();
        }
    }
}

pub fn run(core: &mut Core, command: CoreCommand) -> Vec<ChangedEntity> {
    core.execute(&human(), command).unwrap().created
}

pub fn project(core: &mut Core, name: &str, key: &str) -> NodeId {
    let created = run(
        core,
        CoreCommand::CreateProject {
            name: name.to_owned(),
            key_prefix: key.to_owned(),
            workflow: None,
        },
    );
    created
        .into_iter()
        .find_map(|entity| match entity {
            ChangedEntity::Project(id) => Some(id),
            _ => None,
        })
        .unwrap()
}

pub fn item(core: &mut Core, kind: NodeKind, parent: NodeId, title: &str) -> NodeId {
    create_item(core, kind, parent, title, None, None, None)
}

pub fn create_item(
    core: &mut Core,
    kind: NodeKind,
    parent: NodeId,
    title: &str,
    priority: Option<Priority>,
    due: Option<&str>,
    status: Option<StatusId>,
) -> NodeId {
    let created = run(
        core,
        CoreCommand::CreateItem {
            kind,
            parent,
            title: title.to_owned(),
            place: Place::Last,
            status,
            assignees: BTreeSet::new(),
            start_date: None,
            due_date: due.map(|date| date.parse::<LocalDate>().unwrap()),
            priority,
            fields: std::collections::BTreeMap::new(),
        },
    );
    created
        .into_iter()
        .find_map(|entity| match entity {
            ChangedEntity::Item(id) => Some(id),
            _ => None,
        })
        .unwrap()
}

pub fn person(core: &mut Core, name: &str) -> PersonId {
    let created = run(
        core,
        CoreCommand::CreatePerson {
            kind: PersonKind::Human,
            display_name: name.to_owned(),
            email: None,
        },
    );
    created
        .into_iter()
        .find_map(|entity| match entity {
            ChangedEntity::Person(id) => Some(id),
            _ => None,
        })
        .unwrap()
}

/// The status of the default workflow called `name`.
pub fn status(core: &Core, name: &str) -> StatusId {
    let QueryResult::Workflows(workflows) = core
        .query(&Query::ListWorkflows {
            include_deleted: false,
        })
        .unwrap()
    else {
        panic!("not workflows");
    };
    workflows[0]
        .statuses
        .iter()
        .find(|status| status.name == name)
        .unwrap()
        .id
}

/// What a run of `keel` printed and how it ended.
#[derive(Debug)]
pub struct Out {
    pub code: i32,
    pub stdout: String,
    pub stderr: String,
}

impl Out {
    /// Standard output as the one JSON value it has to be.
    pub fn json(&self) -> Value {
        serde_json::from_str(&self.stdout)
            .unwrap_or_else(|err| panic!("stdout is not one JSON value ({err}): {self:?}"))
    }

    /// Standard error as the one JSON object an error is.
    pub fn error(&self) -> Value {
        let value: Value = serde_json::from_str(&self.stderr)
            .unwrap_or_else(|err| panic!("stderr is not one JSON value ({err}): {self:?}"));
        assert!(value.is_object(), "{self:?}");
        value
    }

    /// The keys of the rows of an item page.
    pub fn keys(&self) -> Vec<String> {
        self.json()["rows"]
            .as_array()
            .unwrap()
            .iter()
            .map(|row| row["key"].as_str().unwrap().to_owned())
            .collect()
    }
}

/// The one place that makes a `keel` process: it always has its own data folder, so no test can
/// run the binary on the real one, and it never inherits the workspace or the agent from the
/// environment of the test run.
pub fn keel(data: &Path) -> Command {
    let mut command = Command::new(env!("CARGO_BIN_EXE_keel"));
    command
        .env("KEEL_DATA_DIR", data)
        .env_remove("KEEL_WORKSPACE")
        .env_remove("KEEL_AGENT")
        .stdin(Stdio::null());
    command
}

pub fn finish(output: std::process::Output) -> Out {
    Out {
        code: output.status.code().unwrap(),
        stdout: String::from_utf8(output.stdout).unwrap(),
        stderr: String::from_utf8(output.stderr).unwrap(),
    }
}

/// Runs `keel args` on the data folder `data`.
pub fn run_keel(data: &TempDir, args: &[&str]) -> Out {
    finish(keel(&dir(data)).args(args).output().unwrap())
}

/// Leaves the workspace folder `dir`, which nothing has open, with a damaged newest snapshot
/// that alone holds the project "Newer", and an older one that loads and holds the project
/// "Older". Returns the names of the damaged file and of the older one.
pub fn damage_newest_snapshot(dir: &Path) -> (String, String) {
    // A core that compacts after every command, which leaves one snapshot.
    let add = |name: &str, key: &str| {
        let compacting = CoreConfig::new(human()).with_compaction(CompactionPolicy {
            max_records: 1,
            max_bytes: u64::MAX,
        });
        let mut core = Core::open(dir, compacting).unwrap();
        project(&mut core, name, key);
    };
    let snapshot = || {
        let mut found: Vec<PathBuf> = std::fs::read_dir(dir.join("doc"))
            .unwrap()
            .map(|entry| entry.unwrap().path())
            .filter(|path| path.extension().is_some_and(|ext| ext == "bin"))
            .collect();
        assert_eq!(
            found.len(),
            1,
            "a compaction leaves one snapshot: {found:?}"
        );
        found.remove(0)
    };
    add("Older", "OLD");
    let older = snapshot();
    let older_bytes = std::fs::read(&older).unwrap();
    add("Newer", "NEW");
    let newest = snapshot();
    assert_ne!(older, newest);
    std::fs::write(&older, older_bytes).unwrap();
    let mut bytes = std::fs::read(&newest).unwrap();
    let middle = bytes.len() / 2;
    bytes[middle] ^= 0xff;
    std::fs::write(&newest, bytes).unwrap();
    let name = |path: &Path| path.file_name().unwrap().to_string_lossy().into_owned();
    (name(&newest), name(&older))
}

/// Leaves the workspace folder `dir`, which was just created and which nothing has open, as a
/// damaged first compaction does: `snapshot-2.bin`, the only file that holds the workspace's
/// name and person, is damaged, its log segments are gone, and `snapshot-1.bin`, the one the
/// creation wrote, is still there.
pub fn damage_first_compaction(dir: &Path) {
    let older = dir.join("doc").join("snapshot-1.bin");
    let older_bytes = std::fs::read(&older).unwrap();
    let compacting = CoreConfig::new(human()).with_compaction(CompactionPolicy {
        max_records: 1,
        max_bytes: u64::MAX,
    });
    let mut core = Core::open(dir, compacting).unwrap();
    project(&mut core, "Newer", "NEW");
    drop(core);
    assert!(!older.exists(), "the compaction removes the older one");
    std::fs::write(&older, older_bytes).unwrap();
    let newest = dir.join("doc").join("snapshot-2.bin");
    let mut bytes = std::fs::read(&newest).unwrap();
    let middle = bytes.len() / 2;
    bytes[middle] ^= 0xff;
    std::fs::write(&newest, bytes).unwrap();
}

/// Puts a snapshot of another workspace above every snapshot of the workspace folder `dir`, as
/// `snapshot-9.bin`.
pub fn add_foreign_snapshot(data: &TempDir, dir: &Path) {
    let foreign = data.path("foreign");
    drop(
        Core::create(
            &foreign,
            "Elsewhere",
            &NewPerson {
                display_name: "Eve".to_owned(),
                email: None,
            },
            config(900),
        )
        .unwrap(),
    );
    std::fs::copy(
        foreign.join("doc").join("snapshot-1.bin"),
        dir.join("doc").join("snapshot-9.bin"),
    )
    .unwrap();
}
