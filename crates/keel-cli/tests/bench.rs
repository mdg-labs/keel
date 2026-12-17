//! The cold start of `keel` on a workspace of 10,000 items (ADR-0012: from a fresh process to the
//! first read in under 1 s, and to a flushed write in under 1.5 s). Ignored by default: it seeds a
//! workspace and is meant to be run on a machine whose speed is the one that counts.
//!
//! ```text
//! cargo test -p keel-cli --release --test bench -- --ignored --nocapture
//! ```

mod common;

use std::collections::{BTreeMap, BTreeSet};
use std::sync::{Mutex, MutexGuard};
use std::time::{Duration, Instant};

use common::{TempDir, create, dir, finish, keel, project, run};
use keel_core::{Command as CoreCommand, NodeKind, Place};

const ITEMS: usize = 10_000;
const RUNS: usize = 7;
const LIMIT: Duration = Duration::from_secs(1);
const WRITE_LIMIT: Duration = Duration::from_millis(1_500);

/// A workspace "Big" with the project KEEL and `ITEMS` tasks in it.
fn seed() -> TempDir {
    let data = TempDir::new();
    let mut core = create(&data, "Big", 1);
    let keel_project = project(&mut core, "Keel", "KEEL");
    for chunk in (0..ITEMS).collect::<Vec<_>>().chunks(500) {
        let commands = chunk
            .iter()
            .map(|n| CoreCommand::CreateItem {
                kind: NodeKind::Task,
                parent: keel_project,
                title: format!("Task {n}"),
                place: Place::Last,
                status: None,
                assignees: BTreeSet::new(),
                start_date: None,
                due_date: None,
                priority: None,
                fields: BTreeMap::new(),
            })
            .collect();
        run(&mut core, CoreCommand::Batch { commands });
    }
    drop(core);
    data
}

/// The two benchmarks time processes, so they must not run at the same time.
static ONE_AT_A_TIME: Mutex<()> = Mutex::new(());

fn one_at_a_time() -> MutexGuard<'static, ()> {
    ONE_AT_A_TIME
        .lock()
        .unwrap_or_else(std::sync::PoisonError::into_inner)
}

#[allow(clippy::assertions_on_constants)]
fn require_release() {
    assert!(
        !cfg!(debug_assertions),
        "time the build that ships: cargo test -p keel-cli --release --test bench -- --ignored"
    );
}

#[test]
#[ignore = "seeds 10,000 items and times fresh processes; run it by hand"]
fn the_first_answer_of_a_fresh_process_comes_in_under_a_second() {
    require_release();
    let _alone = one_at_a_time();
    let data = seed();

    let mut times = Vec::new();
    for _ in 0..RUNS {
        let started = Instant::now();
        let out = finish(
            keel(&dir(&data))
                .args(["--json", "task", "list"])
                .output()
                .unwrap(),
        );
        times.push(started.elapsed());
        assert_eq!(out.code, 0, "{out:?}");
        let page = out.json();
        assert_eq!(page["total"], ITEMS);
        assert_eq!(page["rows"].as_array().unwrap().len(), 100);
    }
    println!("first answer of `keel --json task list` on {ITEMS} items, {RUNS} fresh processes:");
    for time in &times {
        println!("  {time:?}");
    }
    let slowest = times.iter().max().unwrap();
    assert!(
        *slowest < LIMIT,
        "the slowest first answer took {slowest:?}, the limit is {LIMIT:?}"
    );
}

#[test]
#[ignore = "seeds 10,000 items and times fresh processes; run it by hand"]
fn a_task_is_created_by_a_fresh_process_in_under_a_second_and_a_half() {
    require_release();
    let _alone = one_at_a_time();
    let data = seed();

    let mut times = Vec::new();
    for n in 0..RUNS {
        let title = format!("Created by the benchmark {n}");
        let started = Instant::now();
        let out = finish(
            keel(&dir(&data))
                .args(["--json", "task", "create", &title, "--project", "KEEL"])
                .output()
                .unwrap(),
        );
        times.push(started.elapsed());
        assert_eq!(out.code, 0, "{out:?}");
        let created = out.json();
        assert_eq!(created["changed"], true);
        assert_eq!(created["key"], format!("KEEL-{}", ITEMS + n + 1));
    }
    println!(
        "`keel --json task create` on {ITEMS} items, from a fresh process to the flushed write, {RUNS} runs (the first also writes the agent's person):"
    );
    for time in &times {
        println!("  {time:?}");
    }
    let slowest = times.iter().max().unwrap();
    assert!(
        *slowest < WRITE_LIMIT,
        "the slowest create took {slowest:?}, the limit is {WRITE_LIMIT:?}"
    );
    let found = finish(
        keel(&dir(&data))
            .args([
                "--json",
                "task",
                "list",
                "--sort",
                "created:desc",
                "--limit",
                "1",
            ])
            .output()
            .unwrap(),
    );
    assert_eq!(found.code, 0, "{found:?}");
    assert_eq!(found.json()["total"], ITEMS + RUNS);
}
