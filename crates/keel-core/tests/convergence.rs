//! Property-based convergence tests (ADR-0006): replicas of one workspace run random core
//! commands in parallel, exchange updates in a random order with duplicates and partial delivery,
//! and must end in the same state.
//!
//! A case (`support::collide::Case`) is a starting workspace, 2 to 4 replicas and 1 to 3 rounds
//! of commands per replica. Replica 1 runs as an agent identity ("Claude via MCP"), opened with
//! `Core::open_as_agent`: its person is written by its first command that changes the document, in
//! a commit of its own, and `checks::agent_person` holds the converged document to having it. After each round's commands the incrementally updated index of
//! every replica that changed its document is compared with a rebuild; then the replicas
//! exchange updates, either each taking in a random subset of what the others exported, or
//! paired at random and exchanging everything at the same moment (so that each of the two
//! normalizes the same merged document before seeing the other's repair). After the last round
//! the replicas exchange until they all hold one version; the first pass of that is
//! simultaneous, and normalization's repairs travel in the passes that follow
//! (`support::delivery` has the details). The converged replicas are then held to the four
//! properties of ADR-0006, rule 4, each a function of `support::checks` that names itself in
//! its failure, and a fifth check, `repairs`, is asked during delivery:
//!
//! * `documents`: the same canonical export and version on every replica;
//! * `queries`: the same answer to each query of the fixed list (`checks::probes`), history
//!   included, and the same answer from the document when the index is unavailable;
//! * `invariants`: no violation left that normalization repairs or no rule covers, and the same
//!   tolerated violations everywhere;
//! * `index`: the incrementally updated index equals one rebuilt from the document, checked on
//!   every replica that wrote in a round right after its commands (the next delivery rebuilds
//!   the index of a replica that takes in changes) and on every replica after the final
//!   exchange;
//! * `repairs`: two replicas that took in each other's changes at the same moment (each import
//!   changing the document, so that each ran normalization), and so normalized the same merged
//!   document on their own, wrote equal values (ADR-0006, consequences). A repair that depends
//!   on the replica is detected here, in the pair exchanges (between the rounds, and in the
//!   final pass of a case of two replicas, which also happen in cases of three and four), before
//!   the replicas have seen each other's repair commits. The simultaneous final pass of three or
//!   more replicas compares nothing, and the bound on the number of passes is not what detects
//!   disagreeing repairs: a pass that goes pair after pair lets one replica's repair win and
//!   settles them.
//!
//! The suite checks that replicas agree with each other, that the document keeps the domain
//! invariants and that the index equals a rebuild. It does not check what a command or a read
//! ought to do against a model: a rule that is wrong in the same way on every replica passes.
//!
//! `documents` says that the replicas agree, not that each one's changes are still there. For a
//! project's enabled fields a third property, `fields_enabled_and_disabled_at_once_are_merged`,
//! holds the merged set to what the replicas did: they enable and disable fields of one project
//! with nothing exchanged in between, and every field that one of them changed reads as that one
//! left it, or as one of them left it when several changed it.
//!
//! A second property, `replicas_on_one_folder_converge`, runs the same cases with the replicas
//! opened on one folder, as the processes of one workspace are: no blob travels, each replica
//! takes in the others' changes by reading their logs (`Core::take_in_local_changes`), at random
//! moments between the rounds and then in passes until they all hold one version, and the
//! converged replicas are held to `documents`, `queries` and `invariants`, to the index (where a
//! replica's index is current: the processes share one index file, which records the version of
//! whoever wrote it last), and to the document a fresh process reads from every log.
//!
//! The case count is 128 by default and is set by `KEEL_PROPTEST_CASES` (a value that is not a
//! whole number above 0 is an error). Failing cases are shrunk by proptest and recorded in
//! `convergence.proptest-regressions`, next to this file, which is read on every run. The tests
//! that follow the property show that each check can fail, that every command variant has a
//! generator entry and is accepted by the core, and that a case replays from its inputs.

#![allow(clippy::too_many_lines)]

mod common;
mod support;

mod convergence {
    use std::collections::{BTreeMap, BTreeSet};
    use std::env;
    use std::time::Instant;

    use keel_core::{Command, Core, KeelError, PeerId, Query, QueryResult, ValidationError};
    use keel_domain::Handling;
    use proptest::prelude::*;
    use proptest::strategy::ValueTree;
    use proptest::test_runner::{FileFailurePersistence, TestRunner};

    use crate::common::{TempDir, author, copy_dir, create};
    use crate::support::checks;
    use crate::support::collide::{self, Case, KINDS, MAX_REPLICAS, Setup};
    use crate::support::delivery::{
        self, AGENT_REPLICA, Cluster, MAX_EXCHANGES, Stats, TOTAL, run_case,
    };
    use crate::support::generator::{command, seed, world};

    const DEFAULT_CASES: u32 = 128;

    /// The dependency commands, by the name a result tallies them under.
    const DEPENDENCY_COMMANDS: [&str; 2] = ["add_dependency", "remove_dependency"];

    /// The view commands, by the name a result tallies them under.
    const VIEW_COMMANDS: [&str; 6] = [
        "create_view",
        "rename_view",
        "update_view",
        "reorder_view",
        "delete_view",
        "restore_view",
    ];

    fn cases() -> u32 {
        match env::var("KEEL_PROPTEST_CASES") {
            Err(env::VarError::NotPresent) => DEFAULT_CASES,
            Err(error) => panic!("KEEL_PROPTEST_CASES: {error}"),
            Ok(text) => match text.trim().parse::<u32>() {
                Ok(count) if count > 0 => count,
                _ => panic!("KEEL_PROPTEST_CASES must be a whole number above 0, not {text:?}"),
            },
        }
    }

    /// How many runs a failing case may spend shrinking, unless `PROPTEST_MAX_SHRINK_ITERS`
    /// says otherwise: every run is a whole case, so the library's own bound (none) could keep
    /// a failing CI job busy for its whole timeout.
    const SHRINK_ITERATIONS: u32 = 1_000;

    fn config(cases: u32) -> ProptestConfig {
        let mut config = ProptestConfig {
            cases,
            // The file next to this one, `convergence.proptest-regressions`.
            failure_persistence: Some(Box::new(FileFailurePersistence::WithSource(
                "proptest-regressions",
            ))),
            source_file: Some(file!()),
            ..ProptestConfig::default()
        };
        if env::var_os("PROPTEST_MAX_SHRINK_ITERS").is_none() {
            config.max_shrink_iters = SHRINK_ITERATIONS;
        }
        config
    }

    /// What one case runs: the commands and deliveries, then the checks, in the order of
    /// ADR-0006 rule 4. The first that fails names itself.
    fn property(case: &Case) -> Result<Stats, String> {
        let mut cluster = run_case(case, |cluster, round, ran| {
            // A replica that wrote nothing has only what its last import rebuilt.
            let wrote: Vec<&Core> = cluster
                .cores()
                .into_iter()
                .zip(ran)
                .filter_map(|(core, ran)| ran.then_some(core))
                .collect();
            checks::index(
                &wrote,
                &format!("after the commands of round {round} and before the next delivery"),
            )
        })?;
        checks::documents(&cluster.cores())?;
        if cluster.stats.agent_commands > 0 {
            checks::agent_person(
                &cluster.replicas[0].core,
                cluster.replicas[AGENT_REPLICA].author.person,
            )?;
        }
        checks::queries(&cluster.cores())?;
        checks::invariants(&cluster.cores())?;
        checks::index(&cluster.cores(), "after the final exchange")?;
        cluster.stats.cases_with_repeated_attachment +=
            u64::from(checks::attachments(&cluster.replicas[0].core)?);
        let (markers, tolerated, deleted_below) = checks::merge_states(&cluster.replicas[0].core);
        cluster.stats.cases_with_markers += u64::from(markers);
        cluster.stats.cases_with_tolerated += u64::from(tolerated);
        cluster.stats.cases_with_dependency_cycles +=
            u64::from(checks::has_dependency_cycle(&cluster.replicas[0].core));
        cluster.stats.cases_with_deleted_nodes += u64::from(deleted_below);
        let replica = &mut cluster.replicas[0];
        checks::queries_without_index(&mut replica.core, &replica.author)?;
        Ok(cluster.stats)
    }

    /// What the cases of the shared-folder property did, added up.
    static SHARED_TOTAL: std::sync::Mutex<Stats> = std::sync::Mutex::new(Stats::new());

    /// The same case with the replicas on one folder: each takes in the others' logs.
    fn shared_property(case: &Case) -> Result<Stats, String> {
        let mut cluster = Cluster::start_shared(case)?;
        for round in &case.rounds {
            cluster.commands(round)?;
            cluster.take_in_some()?;
        }
        cluster.take_in_everything(MAX_EXCHANGES)?;
        checks::documents(&cluster.cores())?;
        if cluster.stats.agent_commands > 0 {
            checks::agent_person(
                &cluster.replicas[0].core,
                cluster.replicas[AGENT_REPLICA].author.person,
            )?;
        }
        checks::queries(&cluster.cores())?;
        checks::invariants(&cluster.cores())?;
        // The processes share one index file: a replica whose index is current has what a rebuild
        // holds, and the rebuilds, being derived from equal documents, are equal.
        let mut rebuilt = None;
        let mut current = 0;
        for (at, core) in cluster.cores().into_iter().enumerate() {
            let fresh = core
                .rebuilt_index_dump()
                .map_err(|error| format!("[index] replica {at}: {error:?}"))?;
            if rebuilt.get_or_insert_with(|| fresh.clone()) != &fresh {
                return Err(format!(
                    "[index] a rebuild of replica {at} differs from one of replica 0"
                ));
            }
            if core.index_is_current() {
                current += 1;
                checks::index_of(core, &format!("replica {at}"), "after the final exchange")?;
            }
        }
        // The index file records the version of whoever wrote it last, so a handle may find it
        // recorded for another version; at least one handle holds a current index, and that one
        // has to equal a rebuild before the observer opens.
        if current == 0 {
            return Err(
                "[index] no replica holds a current index after the final exchange".to_owned(),
            );
        }
        // A process that starts now reads every log: nothing was lost on the way, and nothing
        // the replicas took in from each other's logs was written to their own.
        let observer = Core::open(&cluster.replicas[0].dir, crate::common::config(9, 77))
            .map_err(|error| format!("[documents] open a fresh process: {error:?}"))?;
        let mut everyone = cluster.cores();
        everyone.push(&observer);
        checks::documents(&everyone)?;
        cluster.stats.cases_with_repeated_attachment +=
            u64::from(checks::attachments(&cluster.replicas[0].core)?);
        cluster.stats.cases = 1;
        Ok(cluster.stats)
    }

    fn describe(stats: &Stats) -> String {
        let mut text = format!("{stats:#?}");
        text.push('\n');
        text
    }

    /// What a whole run must have reached for its result to mean anything, so that a generator
    /// that stops colliding fails the suite instead of passing it: commands accepted, view
    /// commands accepted, key prefix changes accepted and written while another replica wrote
    /// to the same project, entities written by two replicas in one round, views among them,
    /// updates delivered twice and delivered before the ones they build on, simultaneous
    /// deliveries, cases in which the agent replica ran a command that changed its document,
    /// deliveries in which two replicas repaired the same merged document on their
    /// own, cases that made a repair during delivery and that ended with a tolerated violation,
    /// batches that created an item and then deleted or restored one, item creations to the first
    /// place among the siblings and, counted apart from them, item moves to it, and, from 64
    /// cases on, one that ended with a marker.
    /// The bounds scale with the case count, and are far enough below what the generator reaches
    /// that a correct run of 128 cases misses any of them less than once in 10,000 runs. A change
    /// to the weights of the kinds, to the races of a round or to a bound has to keep that, which
    /// the counts of single cases show: a rare miss does not show in a few runs. A run of fewer
    /// than 16 cases (one that replays a saved failure, say) is not held to them.
    fn minimums(stats: &Stats, cases: u64) -> Result<(), String> {
        if cases < 16 {
            return Ok(());
        }
        let accepted: u64 = stats.accepted.values().sum();
        let mut missing = Vec::new();
        let mut need = |what: &str, found: u64, least: u64| {
            if found < least {
                missing.push(format!("only {found} {what} (at least {least})"));
            }
        };
        need(
            &format!("commands were accepted in {cases} cases"),
            accepted,
            cases * 3,
        );
        need(
            "entities were written by two replicas in one round",
            stats.concurrent_entities,
            cases / 4,
        );
        need(
            "view commands were accepted",
            VIEW_COMMANDS
                .iter()
                .map(|name| stats.accepted.get(name).copied().unwrap_or(0))
                .sum(),
            cases / 8,
        );
        need(
            "dependency commands were accepted",
            DEPENDENCY_COMMANDS
                .iter()
                .map(|name| stats.accepted.get(name).copied().unwrap_or(0))
                .sum(),
            cases / 8,
        );
        need(
            "remove_dependency commands were accepted",
            stats
                .accepted
                .get("remove_dependency")
                .copied()
                .unwrap_or(0),
            cases / 32,
        );
        // The fixed case (`cycle_case`) always ends on a cycle, so the bound holds whatever the
        // random cases drew; their own tally is in the printout.
        need(
            "cases ended with a dependency on a cycle",
            stats.cases_with_dependency_cycles,
            cases / 128,
        );
        need(
            "add_attachment commands were accepted",
            stats.accepted.get("add_attachment").copied().unwrap_or(0),
            cases / 8,
        );
        need(
            "remove_attachment commands were accepted",
            stats
                .accepted
                .get("remove_attachment")
                .copied()
                .unwrap_or(0),
            cases / 32,
        );
        // The fixed case (`attachment_case`) always ends with one, so the bound holds whatever
        // the random cases drew.
        need(
            "cases ended with a content one node stores twice",
            stats.cases_with_repeated_attachment,
            cases / 128,
        );
        need(
            "set_project_key_prefix commands were accepted",
            stats
                .accepted
                .get("set_project_key_prefix")
                .copied()
                .unwrap_or(0),
            cases / 10,
        );
        need(
            "key prefix changes were written while another replica wrote to the same project",
            stats.racing_prefix_changes,
            cases / 12,
        );
        need(
            "restore_view commands were accepted",
            stats.accepted.get("restore_view").copied().unwrap_or(0),
            cases / 32,
        );
        need(
            "views were restored while another replica wrote to them in the round",
            stats.racing_restores,
            cases / 32,
        );
        need(
            "views were written by two replicas in one round",
            stats.concurrent_views,
            cases / 32,
        );
        need(
            "updates were delivered twice",
            stats.duplicate_imports,
            cases / 8,
        );
        need(
            "cases delivered an update before the ones it builds on",
            stats.cases_with_refused_imports,
            cases / 32,
        );
        need(
            "imports that changed the document were followed by an index caught up, not rebuilt",
            stats.caught_up_imports,
            cases,
        );
        need(
            "cases made a repair during delivery",
            stats.cases_with_repairs,
            cases / 32,
        );
        need(
            "deliveries were simultaneous",
            stats.simultaneous_passes,
            cases / 2,
        );
        need(
            "cases ran a command that changed the document on the agent replica",
            stats.cases_with_agent_commands,
            cases / 2,
        );
        need(
            "deliveries in which two replicas repaired one merged document on their own",
            stats.independent_repairs,
            cases / 16,
        );
        need(
            "cases had two replicas repair one merged document on their own",
            stats.cases_with_independent_repairs,
            cases / 32,
        );
        need(
            "cases ended with a tolerated violation",
            stats.cases_with_tolerated,
            cases / 32,
        );
        need(
            "item creations to the first place among the siblings were accepted",
            stats.first_creates,
            cases / 8,
        );
        // Moves are drawn less often than creations, and a move to the first place the item holds
        // already changes nothing: about one case in ten accepts one, some 20 in a run of 128.
        need(
            "item moves to the first place among the siblings were accepted",
            stats.first_moves,
            cases / 128,
        );
        need(
            "batches created an item and then deleted or restored one",
            stats.batches_creating_then_deleting,
            cases / 64,
        );
        if cases >= 64 {
            need("cases ended with a marker", stats.cases_with_markers, 1);
        }
        if missing.is_empty() {
            Ok(())
        } else {
            Err(missing.join("; "))
        }
    }

    /// A case that always ends with a dependency on a cycle: the first two replicas add the two
    /// opposite dependencies between the same two items of the seed project in one round. The
    /// random cases reach a cycle in about one case in eleven; this one makes sure of one whatever
    /// they draw. It is part of every run of `replicas_converge`, and is held to all the
    /// properties as the others are.
    fn cycle_case() -> Case {
        let race = |from, to| vec![[collide::RACING_DEPENDENCY, from, to, 1]];
        Case {
            setup: Setup {
                people: 0,
                projects: 0,
                workflows: 0,
                fields: 0,
                deleted: 0,
                items: 0,
                item_seed: 0,
            },
            replicas: 2,
            rounds: vec![[race(0, 1), race(1, 0), Vec::new(), Vec::new()]],
            clocks: [(0, 1_000); MAX_REPLICAS],
            seed: 1,
        }
    }

    /// A case that always ends with one content stored twice on a node, after two removals on two
    /// replicas: both attach the third content of the pool to the seed project, which holds the
    /// other two, then each takes a different one of those two off.
    fn attachment_case() -> Case {
        let attach = vec![[50, 0, 2, 1]];
        let take = |content| vec![[51, 0, content, 1]];
        Case {
            rounds: vec![
                [attach.clone(), attach, Vec::new(), Vec::new()],
                [take(0), take(1), Vec::new(), Vec::new()],
            ],
            ..cycle_case()
        }
    }

    #[test]
    fn replicas_converge() {
        let cases = cases();
        let started = Instant::now();
        let fixed =
            property(&cycle_case()).unwrap_or_else(|error| panic!("the cycle case: {error}"));
        assert_eq!(
            fixed.cases_with_dependency_cycles, 1,
            "the cycle case did not end with a dependency on a cycle"
        );
        TOTAL.lock().unwrap().add(&fixed);
        let attached = property(&attachment_case())
            .unwrap_or_else(|error| panic!("the attachment case: {error}"));
        assert_eq!(
            (
                attached.accepted.get("add_attachment").copied(),
                attached.accepted.get("remove_attachment").copied(),
                attached.cases_with_repeated_attachment,
            ),
            (Some(2), Some(2), 1),
            "the attachment case did not reach what it is for"
        );
        TOTAL.lock().unwrap().add(&attached);
        let mut runner = TestRunner::new(config(cases));
        let result = runner.run(&collide::case(), |case| {
            let stats = property(&case).map_err(TestCaseError::fail)?;
            TOTAL.lock().unwrap().add(&stats);
            Ok(())
        });
        if let Err(error) = result {
            panic!("{error}");
        }
        let total = TOTAL.lock().unwrap().clone();
        // `cases` counts every case that ran, the saved failures that are replayed first included.
        eprintln!(
            "convergence: {} cases passed in {:.1?} (the count asked for is {cases}, the default \
             {DEFAULT_CASES}); tallies:\n{}",
            total.cases,
            started.elapsed(),
            describe(&total)
        );
        if let Err(missing) = minimums(&total, total.cases) {
            panic!("the run did not reach what it claims to cover: {missing}");
        }
    }

    #[test]
    fn replicas_on_one_folder_converge() {
        let cases = cases();
        let started = Instant::now();
        let mut runner = TestRunner::new(config(cases));
        let result = runner.run(&collide::case(), |case| {
            let stats = shared_property(&case).map_err(TestCaseError::fail)?;
            SHARED_TOTAL.lock().unwrap().add(&stats);
            Ok(())
        });
        if let Err(error) = result {
            panic!("{error}");
        }
        let total = SHARED_TOTAL.lock().unwrap().clone();
        eprintln!(
            "convergence on one folder: {} cases passed in {:.1?}; tallies:\n{}",
            total.cases,
            started.elapsed(),
            describe(&total)
        );
        // What the run has to have reached for its result to mean anything.
        if total.cases >= 16 {
            let accepted: u64 = total.accepted.values().sum();
            let mut missing = Vec::new();
            if accepted < total.cases * 3 {
                missing.push(format!("only {accepted} commands were accepted"));
            }
            if total.local_changed < total.cases {
                missing.push(format!(
                    "only {} calls took changes in",
                    total.local_changed
                ));
            }
            if total.concurrent_entities < total.cases / 4 {
                missing.push(format!(
                    "only {} entities were written by two replicas in one round",
                    total.concurrent_entities
                ));
            }
            if total.repair_commits < total.cases / 32 {
                missing.push(format!(
                    "only {} repair commits were made",
                    total.repair_commits
                ));
            }
            assert!(
                missing.is_empty(),
                "the run did not reach what it claims to cover: {}",
                missing.join("; ")
            );
        }
    }

    // ---- concurrent enabling and disabling of fields ---------------------------------------

    /// The fields the property works with.
    const RACED_FIELDS: usize = 4;

    /// Which fields a project has enabled, and what each replica then does with them: a field
    /// and whether it enables or disables it.
    #[derive(Debug, Clone)]
    struct FieldCase {
        enabled: [bool; RACED_FIELDS],
        replicas: Vec<Vec<(usize, bool)>>,
    }

    fn field_case() -> impl Strategy<Value = FieldCase> {
        let edit = (0..RACED_FIELDS, proptest::bool::ANY);
        (
            proptest::array::uniform4(proptest::bool::ANY),
            proptest::collection::vec(proptest::collection::vec(edit, 0..6), 2..=3),
        )
            .prop_map(|(enabled, replicas)| FieldCase { enabled, replicas })
    }

    fn toggle(field: keel_core::FieldId, project: keel_core::NodeId, on: bool) -> Command {
        if on {
            Command::EnableFieldForProject { field, project }
        } else {
            Command::DisableFieldForProject { field, project }
        }
    }

    fn enabled_fields(core: &Core, project: keel_core::NodeId) -> Vec<keel_core::FieldId> {
        crate::common::project(core, project)
            .expect("the project")
            .enabled_fields
    }

    /// What a case reached: the fields one replica changed and those several changed.
    #[derive(Debug, Default, Clone, Copy)]
    struct FieldsChanged {
        by_one: u64,
        by_several: u64,
        to_different_states: u64,
    }

    /// Runs `case` and holds the merged fields to what the replicas did.
    fn merged_fields(case: &FieldCase) -> Result<FieldsChanged, String> {
        let failed = |what: &str, error: KeelError| format!("[fields] {what}: {error:?}");
        let tmp = TempDir::new();
        let base_dir = tmp.path("replica-0");
        let mut base = create(&base_dir);
        base.execute(&author(1), crate::common::create_project("Alpha", "ALPHA"))
            .map_err(|error| failed("create the project", error))?;
        let project = crate::common::project_id(&base, "ALPHA");
        let mut fields = Vec::new();
        for at in 0..RACED_FIELDS {
            let made = base
                .execute(
                    &author(1),
                    Command::CreateField {
                        name: format!("Field {at}"),
                        field_type: keel_core::FieldType::Text,
                        options: Vec::new(),
                    },
                )
                .map_err(|error| failed("create a field", error))?;
            let Some(keel_core::ChangedEntity::Field(field)) = made.created.first().copied() else {
                return Err("[fields] no field was created".to_owned());
            };
            fields.push(field);
        }
        for (field, _) in fields.iter().zip(case.enabled).filter(|(_, on)| *on) {
            base.execute(&author(1), toggle(*field, project, true))
                .map_err(|error| failed("enable a field at the start", error))?;
        }
        let before = enabled_fields(&base, project);
        drop(base);

        let mut cores = Vec::new();
        let mut changed = vec![BTreeSet::new(); case.replicas.len()];
        for at in 1..case.replicas.len() {
            copy_dir(&base_dir, &tmp.path(&format!("replica-{at}")));
        }
        for (at, edits) in case.replicas.iter().enumerate() {
            // A person of its own, so that no copy writes under the peer ID of another.
            let person = u32::try_from(at).unwrap() + 1;
            let dir = tmp.path(&format!("replica-{at}"));
            let mut core = Core::open(&dir, crate::common::config(person, u64::from(person) * 11))
                .map_err(|error| failed("open a replica", error))?;
            for &(field, on) in edits {
                let done = core
                    .execute(&author(person), toggle(fields[field], project, on))
                    .map_err(|error| failed("enable or disable", error))?;
                if done.change.is_some() {
                    changed[at].insert(field);
                }
            }
            cores.push(core);
        }
        let held: Vec<Vec<keel_core::FieldId>> = cores
            .iter()
            .map(|core| enabled_fields(core, project))
            .collect();

        // Every replica takes in what every other one wrote.
        for _ in 0..2 {
            for from in 0..cores.len() {
                for to in 0..cores.len() {
                    if from == to {
                        continue;
                    }
                    let since = cores[to]
                        .version()
                        .map_err(|error| failed("version", error))?;
                    let update = cores[from]
                        .export_updates_since(&since)
                        .map_err(|error| failed("export", error))?;
                    cores[to]
                        .import_updates(&update)
                        .map_err(|error| failed("import", error))?;
                }
            }
        }
        checks::documents(&cores.iter().collect::<Vec<_>>())?;
        let merged = enabled_fields(&cores[0], project);

        let mut reached = FieldsChanged::default();
        for (at, field) in fields.iter().enumerate() {
            let is = merged.contains(field);
            let left: BTreeSet<bool> = held
                .iter()
                .zip(&changed)
                .filter(|(_, changed)| changed.contains(&at))
                .map(|(held, _)| held.contains(field))
                .collect();
            let writers = changed
                .iter()
                .filter(|changed| changed.contains(&at))
                .count();
            let as_left = if writers == 0 {
                is == before.contains(field)
            } else {
                left.contains(&is)
            };
            if !as_left {
                return Err(format!(
                    "[fields] field {at} is {is} after the merge; before {before:?}, the \
                     replicas left {held:?}"
                ));
            }
            reached.by_one += u64::from(writers == 1);
            reached.by_several += u64::from(writers > 1);
            reached.to_different_states += u64::from(left.len() > 1);
        }
        // Display order: the fields nobody changed keep theirs and come before those enabled
        // since, and the fields of one replica alone keep the order it gave them.
        let untouched = |field: &&keel_core::FieldId| {
            let at = fields.iter().position(|held| held == *field).unwrap();
            !changed.iter().any(|changed| changed.contains(&at))
        };
        let kept: Vec<_> = before.iter().filter(untouched).collect();
        if merged.iter().take(kept.len()).collect::<Vec<_>>() != kept {
            return Err(format!(
                "[fields] the unchanged fields {kept:?} do not lead the merged {merged:?}"
            ));
        }
        for (at, held) in held.iter().enumerate() {
            let alone = |field: &&keel_core::FieldId| {
                let number = fields.iter().position(|held| held == *field).unwrap();
                changed
                    .iter()
                    .enumerate()
                    .all(|(other, changed)| changed.contains(&number) == (other == at))
            };
            let own: Vec<_> = held.iter().filter(alone).collect();
            let merged_own: Vec<_> = merged.iter().filter(alone).collect();
            if own != merged_own {
                return Err(format!(
                    "[fields] replica {at} had {own:?} in this order, the merge {merged_own:?}"
                ));
            }
        }
        Ok(reached)
    }

    #[test]
    fn fields_enabled_and_disabled_at_once_are_merged() {
        // A case that always has what the random ones only may: a field each of two replicas
        // enables, one that each disables, and one that the two leave in different states.
        let fixed = FieldCase {
            enabled: [false, true, true, false],
            replicas: vec![
                vec![(0, true), (1, false), (2, false), (2, true)],
                vec![(3, true), (2, false)],
            ],
        };
        let reached =
            merged_fields(&fixed).unwrap_or_else(|error| panic!("the fixed case: {error}"));
        assert_eq!(
            (
                reached.by_one,
                reached.by_several,
                reached.to_different_states
            ),
            (3, 1, 1),
            "the fixed case did not reach what it is for"
        );
        let mut runner = TestRunner::new(config(cases()));
        let result = runner.run(&field_case(), |case| {
            merged_fields(&case).map_err(TestCaseError::fail)?;
            Ok(())
        });
        if let Err(error) = result {
            panic!("{error}");
        }
    }

    // ---- the generator covers every command ------------------------------------------------

    /// The variants of `Command`, read from the source of the enum: the type is
    /// `#[non_exhaustive]`, so a `match` in this crate could not be exhaustive, and the
    /// variants are the CamelCase names at the first indent of the enum body.
    fn variants_in_source() -> BTreeSet<String> {
        let source = include_str!("../src/commands/mod.rs");
        let body = source
            .split("pub enum Command {")
            .nth(1)
            .and_then(|rest| rest.split("\n}\n").next())
            .expect("the Command enum is in commands/mod.rs");
        body.lines()
            .filter(|line| {
                line.starts_with("    ")
                    && !line.starts_with("     ")
                    && line
                        .trim_start()
                        .starts_with(|c: char| c.is_ascii_uppercase())
            })
            .map(|line| {
                let name: String = line
                    .trim_start()
                    .chars()
                    .take_while(char::is_ascii_alphanumeric)
                    .collect();
                let mut snake = String::new();
                for (at, ch) in name.chars().enumerate() {
                    if ch.is_ascii_uppercase() && at > 0 {
                        snake.push('_');
                    }
                    snake.push(ch.to_ascii_lowercase());
                }
                snake
            })
            .collect()
    }

    /// A workspace in which every command has something to aim at: deleted and live people,
    /// projects, items, workflows and fields.
    fn rich_core(dir: &std::path::Path) -> Core {
        let mut core = create(dir);
        seed(&mut core);
        let mut counter = 0;
        let steps: [[u8; 4]; 23] = [
            [0, 0, 0, 0],
            [0, 1, 1, 0],
            [2, 1, 0, 0],
            [17, 1, 1, 1],
            [26, 3, 0, 0],
            [26, 4, 0, 0],
            [36, 1, 0, 0],
            [4, 1, 1, 1],
            [4, 2, 1, 1],
            [8, 0, 0, 1],
            [8, 1, 1, 1],
            [8, 2, 2, 1],
            [15, 1, 0, 0],
            [6, 1, 0, 0],
            [34, 2, 0, 0],
            [26, 0, 0, 0],
            [38, 0, 0, 1],
            [38, 1, 0, 1],
            [41, 0, 1, 1],
            [41, 1, 1, 2],
            [41, 2, 0, 0],
            [41, 3, 0, 0],
            [45, 1, 0, 0],
        ];
        for step in steps {
            if let Some(next) = command(&world(&core), &mut counter, step) {
                let _ = core.execute(&author(1), next);
            }
        }
        core
    }

    #[test]
    fn every_command_variant_has_a_generator_entry() {
        let from_source = variants_in_source();
        assert!(
            from_source.len() >= 40,
            "the variants were not read from the source: {from_source:?}"
        );
        let in_table: BTreeSet<String> = KINDS.iter().map(|(name, _)| (*name).to_owned()).collect();
        assert_eq!(
            in_table, from_source,
            "KINDS has to name exactly the variants of Command"
        );
        assert!(
            KINDS.iter().all(|(_, weight)| *weight > 0),
            "every kind is drawn with a weight above 0"
        );
        // Each kind of the table builds the command it is named for, from a fixed number of
        // draws over a workspace that has something for every command to aim at.
        let tmp = TempDir::new();
        let core = rich_core(&tmp.path("rich"));
        let world = world(&core);
        let mut built = BTreeSet::new();
        for (at, (name, _)) in KINDS.iter().enumerate() {
            let kind = u8::try_from(at).unwrap();
            let mut counter = 0;
            let found = (0..6u8).any(|b| {
                (0..6u8).any(|c| {
                    (1..6u8).any(|d| {
                        collide::command_for(&world, &mut counter, [kind, b, c, d])
                            .is_some_and(|next| next.name() == *name)
                    })
                })
            });
            assert!(found, "kind {at} never builds {name}");
            built.insert((*name).to_owned());
        }
        assert_eq!(built, from_source);
    }

    /// Every kind of the table builds a command that the core accepts, in an order that lets the
    /// earlier ones make what the later ones need. The random run reports how often each is
    /// generated and accepted; this test is what guarantees that each can be.
    #[test]
    fn every_command_variant_is_accepted_by_the_core() {
        let order: [u8; 52] = [
            0, 26, 17, 4, 8, 8, 8, 36, 38, 9, 10, 12, 19, 20, 21, 22, 23, 11, 13, 14, 29, 30, 31,
            32, 33, 27, 28, 18, 25, 24, 15, 16, 6, 7, 5, 1, 2, 3, 37, 34, 35, 41, 42, 43, 44, 45,
            46, 47, 48, 49, 50, 51,
        ];
        let tmp = TempDir::new();
        let mut core = rich_core(&tmp.path("rich"));
        let mut counter = 0;
        let mut accepted = BTreeSet::new();
        let run = |core: &mut Core, kind: u8, counter: &mut u32| {
            let world = world(core);
            for b in 0..8u8 {
                for c in 0..8u8 {
                    for d in 1..6u8 {
                        let Some(next) = collide::command_for(&world, counter, [kind, b, c, d])
                        else {
                            continue;
                        };
                        let name = next.name();
                        if core
                            .execute(&author(1), next)
                            .is_ok_and(|done| done.change.is_some())
                        {
                            return Some(name);
                        }
                    }
                }
            }
            None
        };
        for kind in order.into_iter().chain([39, 40]) {
            if let Some(name) = run(&mut core, kind, &mut counter) {
                accepted.insert(name);
            } else {
                panic!("kind {kind} never builds a command the core accepts");
            }
        }
        let expected: BTreeSet<&str> = KINDS.iter().map(|(name, _)| *name).collect();
        assert_eq!(accepted, expected);
    }

    /// The batch of the generator that creates two items and then deletes a node deletes the item
    /// they were created under, never a project or some other item.
    #[test]
    fn a_creating_batch_deletes_the_item_its_items_are_created_under() {
        let tmp = TempDir::new();
        let core = rich_core(&tmp.path("rich"));
        let world = world(&core);
        let mut made = 0;
        for b in 0..=u8::MAX {
            for c in 0..3 {
                let mut counter = 0;
                let Some(Command::Batch { commands }) =
                    command(&world, &mut counter, [39, b, c, 1])
                else {
                    continue;
                };
                let [
                    Command::CreateItem { parent: first, .. },
                    Command::CreateItem { parent: second, .. },
                    Command::DeleteItem { id },
                    ..,
                ] = commands.as_slice()
                else {
                    panic!("not two creations and a delete: {commands:?}");
                };
                assert_eq!((first, second), (id, id), "b {b}, c {c}");
                assert!(
                    world.projects.iter().all(|project| project.id != *id),
                    "b {b}, c {c}: the parent is a project"
                );
                made += 1;
            }
        }
        assert!(made > 100, "only {made} batches were made");
    }

    /// The seed workspace stores a value of its select field on a task, so that the first
    /// field operation a case runs (a type change, say) converts a stored value and not an empty
    /// field.
    #[test]
    fn the_seed_stores_a_value_of_its_select_field() {
        let tmp = TempDir::new();
        let mut core = create(&tmp.path("seeded"));
        seed(&mut core);
        let world = world(&core);
        let field = world
            .fields
            .iter()
            .find(|field| field.name == "Pick")
            .expect("the seed makes the field Pick");
        let option = field.live_options()[0].id.to_string();
        let held: Vec<_> = world
            .nodes
            .iter()
            .filter_map(|(node, _)| node.field_values.get(&field.id).map(|v| (&node.title, v)))
            .collect();
        let stored = serde_json::json!({ "type": "single_select", "value": option });
        assert_eq!(held, [(&"Task".to_owned(), &stored)]);
    }

    /// The segments of the log of the process with `peer` in the folder `dir`, with their bytes.
    fn log_segments(dir: &std::path::Path, peer: PeerId) -> BTreeMap<String, Vec<u8>> {
        let folder = dir.join("doc").join("updates").join(peer.to_string());
        std::fs::read_dir(folder)
            .unwrap()
            .map(|entry| entry.unwrap())
            .filter(|entry| entry.path().extension().is_some_and(|ext| ext == "seg"))
            .map(|entry| {
                (
                    entry.file_name().into_string().unwrap(),
                    std::fs::read(entry.path()).unwrap(),
                )
            })
            .collect()
    }

    /// What the replicas of one folder took in from each other's logs is not written to their
    /// own: an intake that changes the document and needs no repair appends nothing, where a
    /// redundant copy of a foreign change would still converge to the same document and pass
    /// `checks::documents`.
    #[test]
    fn taking_in_the_logs_of_other_replicas_appends_nothing_to_the_own_log() {
        let tmp = TempDir::new();
        let dir = tmp.path("shared");
        let mut a = create(&dir);
        seed(&mut a);
        let mut b = Core::open(&dir, crate::common::config(2, 22)).unwrap();
        let (a_peer, b_peer) = (a.peer_id().unwrap(), b.peer_id().unwrap());
        assert_ne!(a_peer, b_peer);
        b.take_in_local_changes().unwrap();
        let project = seed_project(&b);

        let a_before = log_segments(&dir, a_peer);
        assert!(
            a_before.values().any(|bytes| bytes.len() > 56),
            "A has records of its own, so that the comparison can see an append"
        );
        let made = b
            .execute(
                &author(2),
                crate::common::create_item(keel_core::NodeKind::Task, project, "From B"),
            )
            .unwrap();
        let task = crate::common::created_item(&made);
        b.execute(&author(2), crate::common::retitle(task, "From B, renamed"))
            .unwrap();
        let b_before = log_segments(&dir, b_peer);

        let taken = a.take_in_local_changes().unwrap();
        assert!(taken.changed, "{taken:?}");
        assert_eq!(
            taken.normalized.commits, 0,
            "no repair was needed: {taken:?}"
        );
        assert_eq!(a.version().unwrap(), b.version().unwrap());
        assert_eq!(
            log_segments(&dir, a_peer),
            a_before,
            "A wrote a foreign change to its own log"
        );
        assert_eq!(log_segments(&dir, b_peer), b_before);

        // The other way round: what A writes next is taken in by B and not written again.
        a.execute(&author(1), crate::common::retitle(task, "From B, by A"))
            .unwrap();
        let a_after = log_segments(&dir, a_peer);
        assert_ne!(a_after, a_before, "a command of A is appended to its log");
        let taken = b.take_in_local_changes().unwrap();
        assert!(taken.changed, "{taken:?}");
        assert_eq!(
            taken.normalized.commits, 0,
            "no repair was needed: {taken:?}"
        );
        assert_eq!(log_segments(&dir, b_peer), b_before);
        assert_eq!(log_segments(&dir, a_peer), a_after);
        assert_eq!(checks::documents(&[&a, &b]), Ok(()));
    }

    /// The two commands of the cycle race, with the selectors exchanged, aim at opposite pairs of
    /// one project, whichever project the workspace has them in and whatever else it holds.
    #[test]
    fn the_racing_dependencies_aim_at_opposite_pairs_of_one_project() {
        let tmp = TempDir::new();
        let core = rich_core(&tmp.path("rich"));
        let world = world(&core);
        let mut pairs = 0;
        for d in 1..6u8 {
            for shift in 0..2u8 {
                let mut counter = 0;
                let mut pair = |b: u8, c: u8| {
                    let op = [collide::RACING_DEPENDENCY, b, c, d];
                    match collide::command_for(&world, &mut counter, op) {
                        Some(Command::AddDependency { from, to }) => Some((from, to)),
                        None => None,
                        other => panic!("not a dependency: {other:?}"),
                    }
                };
                let first = pair(shift, shift + 1);
                let second = pair(shift + 1, shift);
                assert_eq!(first.map(|(from, to)| (to, from)), second, "d {d}");
                if let Some((from, to)) = first {
                    assert_ne!(from, to, "d {d}");
                    assert_eq!(
                        world.project_of(from).map(|project| project.id),
                        world.project_of(to).map(|project| project.id),
                        "d {d}: the ends are in one project"
                    );
                    pairs += 1;
                }
            }
        }
        assert!(pairs > 0, "the workspace has no two items to aim at");
    }

    // ---- each check can fail ---------------------------------------------------------------

    /// Two replicas of one small workspace, with nothing exchanged yet.
    fn two_cores() -> (TempDir, Core, Core) {
        let tmp = TempDir::new();
        let first = tmp.path("replica-0");
        let mut base = create(&first);
        seed(&mut base);
        drop(base);
        let second = tmp.path("replica-1");
        copy_dir(&first, &second);
        let a = Core::open(&first, crate::common::config(1, 11)).unwrap();
        let b = Core::open(&second, crate::common::config(2, 22)).unwrap();
        (tmp, a, b)
    }

    /// The project of the seed workspace.
    fn seed_project(core: &Core) -> keel_core::NodeId {
        crate::common::project_id(core, "ALPHA")
    }

    fn rename(core: &mut Core, person: u32, name: &str) {
        core.execute(
            &author(person),
            Command::RenameWorkspace {
                name: name.to_owned(),
            },
        )
        .unwrap();
    }

    #[test]
    fn the_documents_check_fails_for_replicas_that_differ() {
        let (_tmp, a, mut b) = two_cores();
        assert_eq!(checks::documents(&[&a, &b]), Ok(()));
        rename(&mut b, 2, "Only here");
        let reason = checks::documents(&[&a, &b]).unwrap_err();
        assert!(reason.starts_with("[documents]"), "{reason}");
    }

    #[test]
    fn the_queries_check_fails_for_replicas_that_answer_differently() {
        let (_tmp, a, mut b) = two_cores();
        assert_eq!(checks::queries(&[&a, &a]), Ok(()));
        rename(&mut b, 2, "Only here");
        let reason = checks::queries(&[&a, &b]).unwrap_err();
        assert!(reason.starts_with("[queries]"), "{reason}");
        // With `inject-sort-bug` the first query the replicas differ on is a listing, not the
        // workspace row.
        if !cfg!(feature = "inject-sort-bug") {
            assert!(reason.contains("workspace"), "{reason}");
        }
    }

    /// The index and the document give one answer to the queries the fallback check asks again,
    /// except when `inject-sort-bug` is on: that feature makes a replica whose folder name ends
    /// in an odd byte (`replica-1`) order nodes of one rank by descending ID through its index,
    /// which the document's answer (a temporary index in memory) does not.
    #[test]
    fn the_fallback_check_compares_the_document_with_the_index() {
        let (_tmp, mut a, mut b) = two_cores();
        assert_eq!(checks::queries_without_index(&mut a, &author(1)), Ok(()));
        assert!(!a.index_is_current());
        let result = checks::queries_without_index(&mut b, &author(2));
        assert_eq!(
            result.is_err(),
            cfg!(feature = "inject-sort-bug"),
            "{result:?}"
        );
        if let Err(reason) = result {
            assert!(
                reason.starts_with("[queries without the index]"),
                "{reason}"
            );
        }
    }

    /// Two replicas that both fail a query agree on nothing: the error is not an answer.
    #[test]
    fn an_error_from_both_replicas_is_not_an_answer() {
        let (_tmp, a, _b) = two_cores();
        let answer = a.query(&Query::Workspace);
        assert!(checks::same(&answer, &answer));
        let refusal: Result<QueryResult, KeelError> = Err(KeelError::Validation(
            ValidationError::InvalidUpdates("both replicas refuse".to_owned()),
        ));
        assert!(!checks::same(&refusal, &refusal.clone()));
        assert!(!checks::same(&answer, &refusal));
        assert_eq!(
            checks::answered("queries", "workspace", "replica 0", &answer),
            Ok(())
        );
        let reason = checks::answered("queries", "workspace", "replica 1", &refusal).unwrap_err();
        assert!(reason.starts_with("[queries]"), "{reason}");
        assert!(reason.contains("replica 1 fails"), "{reason}");
    }

    #[test]
    fn the_invariants_check_fails_for_a_state_no_rule_covers_and_for_unequal_tolerations() {
        use keel_core::SeededIdSource;
        use keel_domain::IdSourceExt;
        use keel_store::{PeerPolicy, Store};

        let tmp = TempDir::new();
        let dir = tmp.path("replica-0");
        let mut base = create(&dir);
        let project = seed(&mut base);
        drop(base);
        let core = Core::open(&dir, crate::common::config(1, 5)).unwrap();
        assert_eq!(checks::invariants(&[&core]), Ok(()));
        drop(core);
        // A project that names no workflow, written below the commands.
        let (mut store, _) = Store::open(&dir, &PeerPolicy::new(author(1))).unwrap();
        let meta = keel_domain::CommitMeta::new(
            SeededIdSource::new(900).next_id(),
            author(1),
            "foreign",
            keel_core::Timestamp::from_millis(5),
        );
        store
            .command(&meta, |doc| {
                let mut node = doc.get_node(project)?.unwrap();
                node.workflow = None;
                doc.put_node_fields(&node)
            })
            .unwrap();
        drop(store);
        let core = Core::open(&dir, crate::common::config(1, 6)).unwrap();
        let reason = checks::invariants(&[&core]).unwrap_err();
        assert!(reason.starts_with("[invariants]"), "{reason}");
        assert!(reason.contains("no rule covers"), "{reason}");
        assert_eq!(
            core.check_invariants()
                .unwrap()
                .iter()
                .map(keel_domain::Violation::handling)
                .collect::<Vec<_>>(),
            [Handling::Unhandled]
        );

        // Two replicas that each made a project with one prefix: once one of them has taken in
        // the other's, it tolerates a duplicate prefix that the other does not know of.
        let (_tmp2, mut a, mut b) = two_cores();
        for (core, person) in [(&mut a, 1), (&mut b, 2)] {
            core.execute(
                &author(person),
                crate::common::create_project("Twin", "TWIN"),
            )
            .unwrap();
        }
        let for_a = b.export_updates_since(&a.version().unwrap()).unwrap();
        a.import_updates(&for_a).unwrap();
        assert_eq!(checks::invariants(&[&a, &a]), Ok(()));
        let reason = checks::invariants(&[&a, &b]).unwrap_err();
        assert!(reason.contains("tolerates other violations"), "{reason}");
    }

    #[test]
    fn the_invariants_check_tolerates_a_workflow_that_a_merge_left_without_a_todo_status() {
        let (_tmp, mut a, mut b) = two_cores();
        let workflow = crate::common::list_workflows(&a, false).remove(0);
        a.execute(
            &author(1),
            Command::AddStatus {
                workflow: workflow.id,
                name: "Second".to_owned(),
                category: keel_core::StatusCategory::Todo,
                color: "blue".to_owned(),
                after: None,
            },
        )
        .unwrap();
        let for_b = a.export_updates_since(&b.version().unwrap()).unwrap();
        b.import_updates(&for_b).unwrap();
        let todos: Vec<_> = crate::common::list_workflows(&b, false)
            .remove(0)
            .live_statuses()
            .into_iter()
            .filter(|status| status.category == keel_core::StatusCategory::Todo)
            .map(|status| status.id)
            .collect();
        assert_eq!(todos.len(), 2);
        for (core, person, status, to) in [
            (&mut a, 1, todos[0], todos[1]),
            (&mut b, 2, todos[1], todos[0]),
        ] {
            core.execute(
                &author(person),
                Command::DeleteStatus {
                    status,
                    move_items_to: to,
                },
            )
            .unwrap();
        }
        let for_b = a.export_updates_since(&b.version().unwrap()).unwrap();
        let for_a = b.export_updates_since(&a.version().unwrap()).unwrap();
        a.import_updates(&for_a).unwrap();
        b.import_updates(&for_b).unwrap();
        assert_eq!(checks::documents(&[&a, &b]), Ok(()));
        assert_eq!(checks::invariants(&[&a, &b]), Ok(()));
        let tolerated = a.check_invariants().unwrap();
        let missing = keel_domain::Violation::WorkflowWithoutCategory {
            workflow: workflow.id,
            category: keel_core::StatusCategory::Todo,
        };
        assert!(tolerated.contains(&missing), "{tolerated:?}");
        assert_eq!(missing.handling(), Handling::Tolerated);
    }

    #[test]
    fn the_invariants_check_fails_for_a_violation_that_a_failed_repair_leaves() {
        let (_tmp, mut a, mut b) = two_cores();
        let project = seed_project(&a);
        for (core, person) in [(&mut a, 1), (&mut b, 2)] {
            core.execute(
                &author(person),
                crate::common::create_item(keel_core::NodeKind::Task, project, "Same key"),
            )
            .unwrap();
        }
        let for_a = b.export_updates_since(&a.version().unwrap()).unwrap();
        // The repair of the duplicate display key fails after its first write: the import
        // stands and the duplicate stays until the next open or import repairs it.
        a.fail_next_repair(0, 1, keel_core::normalize::MAX_PASSES);
        a.import_updates(&for_a).unwrap();
        let reason = checks::invariants(&[&a]).unwrap_err();
        assert!(reason.starts_with("[invariants]"), "{reason}");
        assert!(reason.contains("normalization repairs"), "{reason}");
    }

    #[test]
    fn the_repairs_check_compares_what_two_replicas_wrote_for_one_merged_document() {
        let (_tmp, mut a, mut b) = two_cores();
        let project = seed_project(&a);
        for (core, person) in [(&mut a, 1), (&mut b, 2)] {
            core.execute(
                &author(person),
                crate::common::create_item(keel_core::NodeKind::Task, project, "Same key"),
            )
            .unwrap();
        }
        // Both exports are made before either import, so neither replica sees the other's
        // repair: each renumbers the later of the two items on its own.
        let for_b = a.export_updates_since(&b.version().unwrap()).unwrap();
        let for_a = b.export_updates_since(&a.version().unwrap()).unwrap();
        let into_a = a.import_updates(&for_a).unwrap();
        let into_b = b.import_updates(&for_b).unwrap();
        assert!(into_a.normalized.commits > 0 && into_b.normalized.commits > 0);
        assert_ne!(a.version().unwrap(), b.version().unwrap());
        assert_eq!(checks::repairs(&a, &b, "a and b"), Ok(()));
        // A replica that has not taken in the other's changes holds other values.
        rename(&mut a, 1, "Only here");
        let reason = checks::repairs(&a, &b, "a and b").unwrap_err();
        assert!(reason.starts_with("[repairs]"), "{reason}");
    }

    #[test]
    fn the_index_check_fails_for_a_stale_index_and_for_a_dump_that_differs() {
        let (_tmp, mut a, b) = two_cores();
        assert_eq!(checks::index(&[&a, &b], "at the start"), Ok(()));
        let held = a.index_dump().unwrap().unwrap();
        let mut fresh = a.rebuilt_index_dump().unwrap();
        assert_eq!(checks::compare_dumps(&held, &fresh), Ok(()));
        let (table, rows) = fresh.iter_mut().find(|(_, rows)| !rows.is_empty()).unwrap();
        let table = table.clone();
        rows.pop();
        let reason = checks::compare_dumps(&held, &fresh).unwrap_err();
        assert!(reason.contains(&table), "{reason}");
        a.fail_next_index_update();
        rename(&mut a, 1, "The index misses this");
        let reason = checks::index(&[&a, &b], "after a command").unwrap_err();
        assert!(reason.starts_with("[index]"), "{reason}");
        assert!(reason.contains("stale"), "{reason}");
    }

    fn small_case(replicas: usize) -> Case {
        Case {
            setup: Setup {
                people: 1,
                projects: 1,
                workflows: 1,
                fields: 1,
                deleted: 0,
                items: 3,
                item_seed: 1,
            },
            replicas,
            rounds: Vec::new(),
            clocks: [(0, 1_000); MAX_REPLICAS],
            seed: 7,
        }
    }

    #[test]
    fn the_base_workspace_has_its_views_and_the_attachments_the_seed_project_takes() {
        // Bit 2 of `deleted` deletes a project, which is the seed project when there is no
        // other. The core refuses some of the twelve items, so their wave is run one by one.
        for (deleted, items, attachments) in [(0, 0, 2), (0, 12, 2), (4, 0, 0), (4, 12, 0)] {
            let mut case = small_case(2);
            case.setup = Setup {
                people: 0,
                projects: 0,
                workflows: 0,
                fields: 0,
                deleted,
                items,
                item_seed: 2,
            };
            let cluster = Cluster::start(&case).unwrap();
            let core = &cluster.replicas[0].core;
            let setup = format!("deleted {deleted}, items {items}");
            let held = world(core);
            let alpha = &held.projects[0];
            assert_eq!(alpha.is_live(), deleted == 0, "{setup}");
            assert_eq!(held.views.len(), 2, "{setup}");
            assert_eq!(alpha.attachments.len(), attachments, "{setup}");

            let QueryResult::History(history) = core
                .query(&Query::Activity {
                    since: None,
                    page: keel_core::Page {
                        limit: keel_core::MAX_PAGE_LIMIT,
                        offset: 0,
                    },
                })
                .unwrap()
            else {
                panic!("not a history");
            };
            let commits = |name: &str| {
                history
                    .entries
                    .iter()
                    .filter(|entry| entry.command == name)
                    .count()
            };
            // The four items of the seed workspace are listed twice each, under the item and its
            // project; more are a wave that was refused as a whole.
            if deleted == 0 && items > 0 {
                assert!(commits("create_item") > 8, "{setup}");
            }
            // The views and attachments share one commit, whatever happens to the items.
            assert_eq!(commits("create_view"), 0, "{setup}");
            assert_eq!(commits("add_attachment"), 0, "{setup}");
        }
    }

    #[test]
    fn delivery_fails_when_the_exchange_does_not_settle_in_the_rounds_it_is_given() {
        let case = small_case(2);
        let mut cluster = Cluster::start(&case).unwrap();
        cluster
            .commands(&[vec![[8, 0, 0, 1]], vec![[8, 0, 0, 2]], vec![], vec![]])
            .unwrap();
        let reason = cluster.deliver_everything(0).unwrap_err();
        assert!(reason.starts_with("[exchange]"), "{reason}");
        // The same replicas settle given the rounds the suite gives them.
        cluster.deliver_everything(MAX_EXCHANGES).unwrap();
        assert_eq!(checks::documents(&cluster.cores()), Ok(()));
    }

    #[test]
    fn an_update_delivered_before_the_one_it_builds_on_is_refused_and_leaves_the_replica_as_it_was()
    {
        let (_tmp, mut a, mut b) = two_cores();
        let start = a.version().unwrap();
        rename(&mut a, 1, "First");
        let middle = a.version().unwrap();
        rename(&mut a, 1, "Second");
        let first = a.export_updates_since(&start).unwrap();
        let second = a.export_updates_since(&middle).unwrap();
        let before = b.canonical_export().unwrap();
        assert!(matches!(
            b.import_updates(&second),
            Err(KeelError::Validation(ValidationError::InvalidUpdates(_)))
        ));
        assert_eq!(b.canonical_export().unwrap(), before);
        assert!(!b.import_updates(&first).unwrap().pending);
        assert!(!b.import_updates(&second).unwrap().pending);
        assert_eq!(a.canonical_export().unwrap(), b.canonical_export().unwrap());
    }

    #[test]
    fn the_minimums_fail_for_a_run_that_reached_nothing() {
        let reason = minimums(&Stats::new(), 128).unwrap_err();
        assert!(reason.contains("commands were accepted"), "{reason}");
        assert!(reason.contains("by two replicas"), "{reason}");
        assert_eq!(minimums(&Stats::new(), 0), Ok(()));
    }

    #[test]
    fn first_place_creations_do_not_stand_in_for_first_place_moves() {
        let mut stats = Stats::new();
        stats.first_creates = 1_000;
        let reason = minimums(&stats, 128).unwrap_err();
        assert!(reason.contains("item moves to the first place"), "{reason}");
        assert!(
            !reason.contains("item creations to the first place"),
            "{reason}"
        );
        stats.first_creates = 0;
        stats.first_moves = 1_000;
        let reason = minimums(&stats, 128).unwrap_err();
        assert!(
            reason.contains("item creations to the first place"),
            "{reason}"
        );
        assert!(
            !reason.contains("item moves to the first place"),
            "{reason}"
        );
    }

    #[test]
    fn a_batch_creates_then_deletes_only_below_the_node_it_deletes_or_restores() {
        let (_tmp, a, _b) = two_cores();
        let world = world(&a);
        let by_title = |title: &str| {
            world
                .nodes
                .iter()
                .map(|(node, _)| node)
                .find(|node| node.title == title)
                .unwrap()
                .id
        };
        let (epic, task, loose) = (by_title("Epic"), by_title("Task"), by_title("Loose task"));
        let create = |parent| crate::common::create_item(keel_core::NodeKind::Task, parent, "New");
        let batch = |commands| Command::Batch { commands };
        let delete = |id| Command::DeleteItem { id };
        let restore = |id| Command::RestoreItem { id };
        let counts = |command| delivery::creates_then_deletes(&world, &command);
        // The node the item is created under, and the one above it, are deleted or restored.
        assert!(counts(batch(vec![create(task), delete(task)])));
        assert!(counts(batch(vec![create(task), delete(epic)])));
        assert!(counts(batch(vec![
            create(task),
            delete(epic),
            restore(epic)
        ])));
        // A node the item is not created below is not.
        assert!(!counts(batch(vec![create(task), delete(loose)])));
        assert!(!counts(batch(vec![create(task), restore(loose)])));
        assert!(!counts(batch(vec![create(epic), delete(task)])));
        // Nor is a delete before the creation, or a command that is no batch.
        assert!(!counts(batch(vec![delete(task), create(task)])));
        assert!(!counts(delete(task)));
    }

    #[test]
    fn the_setup_tells_a_refusal_from_an_error_that_fails_it() {
        use keel_core::SeededIdSource;
        use keel_domain::IdSourceExt;

        let (_tmp, mut a, _b) = two_cores();
        let rename = |name: &str| Command::RenameWorkspace {
            name: name.to_owned(),
        };
        assert_eq!(delivery::setup_run(&mut a, rename("Renamed")), Ok(true));
        // A command the core refuses as invalid is normal in a setup: nothing is made of it.
        assert_eq!(delivery::setup_run(&mut a, rename(" ")), Ok(false));
        // Any other error is not a refusal, and the setup fails with it.
        let unknown: keel_core::NodeId = SeededIdSource::new(5).next_id();
        let reason = delivery::setup_run(&mut a, Command::DeleteItem { id: unknown }).unwrap_err();
        assert!(reason.starts_with("run a setup command"), "{reason}");
        assert!(reason.contains("NotFound"), "{reason}");
    }

    #[test]
    fn a_key_prefix_change_races_only_an_item_creation_or_another_prefix_change_in_its_project() {
        // Replica 0 changes the prefix of the first project; replica 1 runs `other`.
        let race = |other: [u8; 4]| {
            let mut cluster = Cluster::start(&small_case(2)).unwrap();
            cluster
                .commands(&[vec![[47, 0, 0, 2]], vec![other], vec![], vec![]])
                .unwrap();
            cluster.stats
        };
        let accepted = |stats: &Stats, name: &str| stats.accepted.get(name).copied().unwrap_or(0);

        // A rename of the project writes it, but is no creation and no prefix change.
        let stats = race([5, 0, 0, 1]);
        assert_eq!(accepted(&stats, "set_project_key_prefix"), 1);
        assert_eq!(accepted(&stats, "rename_project"), 1);
        assert_eq!(stats.racing_prefix_changes, 0);
        // An item created in the project does race it, and a prefix change of another project
        // does not.
        let stats = race([8, 0, 0, 1]);
        assert_eq!(accepted(&stats, "create_item"), 1);
        assert_eq!(stats.racing_prefix_changes, 1);
        let stats = race([8, 1, 0, 1]);
        assert_eq!(accepted(&stats, "create_item"), 1);
        assert_eq!(stats.racing_prefix_changes, 0);
        // Each of two prefix changes of one project races the other.
        let stats = race([47, 0, 1, 2]);
        assert_eq!(accepted(&stats, "set_project_key_prefix"), 2);
        assert_eq!(stats.racing_prefix_changes, 2);
    }

    /// Each replica of the cluster creates an item with the same display key; returns what
    /// replica 0 made, for replica 1 to take in, which makes normalization repair one of the
    /// two keys.
    fn clashing_update(cluster: &mut Cluster) -> Vec<u8> {
        let project = crate::common::project_id(&cluster.replicas[0].core, "ALPHA");
        for replica in &mut cluster.replicas {
            replica
                .core
                .execute(
                    &replica.author,
                    crate::common::create_item(keel_core::NodeKind::Task, project, "Same key"),
                )
                .unwrap();
        }
        let since = cluster.replicas[1].core.version().unwrap();
        cluster.replicas[0]
            .core
            .export_updates_since(&since)
            .unwrap()
    }

    #[test]
    fn an_import_whose_normalization_does_not_settle_fails_the_case() {
        let case = small_case(2);
        // Normalization repairs the clash and settles: the import is accepted.
        let mut cluster = Cluster::start(&case).unwrap();
        let update = clashing_update(&mut cluster);
        let (changed, repairs) = cluster.import(1, &update).unwrap().unwrap();
        assert!(changed && repairs > 0);
        // The same import, with the repair failing after its first write, is a failure.
        let mut cluster = Cluster::start(&case).unwrap();
        let update = clashing_update(&mut cluster);
        cluster.replicas[1]
            .core
            .fail_next_repair(0, 1, keel_core::normalize::MAX_PASSES);
        let reason = cluster.import(1, &update).unwrap_err();
        assert!(reason.starts_with("[exchange]"), "{reason}");
        assert!(reason.contains("did not settle"), "{reason}");
    }

    #[test]
    fn a_replay_leaves_the_replica_as_it_was_only_when_the_version_agrees_with_the_flag() {
        let (_tmp, mut a, _b) = two_cores();
        let before = a.version().unwrap();
        rename(&mut a, 1, "Moves the version");
        let after = a.version().unwrap();
        assert_ne!(before, after);
        let check = |before: &_, after: &_, replayed| {
            delivery::replay_left_alone(1, 0, before, after, replayed)
        };
        assert_eq!(check(&before, &before, Some((false, 0))), Ok(()));
        // No change reported over a version that moved.
        let reason = check(&before, &after, Some((false, 0))).unwrap_err();
        assert!(reason.contains("moved the version"), "{reason}");
        // A change reported, with the version moved or not, and a refused import.
        assert!(check(&before, &after, Some((true, 0))).is_err());
        assert!(check(&before, &before, Some((true, 0))).is_err());
        assert!(check(&before, &before, None).is_err());
    }

    #[test]
    fn a_case_replays_identically_from_its_inputs() {
        let mut runner = TestRunner::deterministic();
        let case = collide::case().new_tree(&mut runner).unwrap().current();
        let mut exports = Vec::new();
        for _ in 0..2 {
            let cluster = run_case(&case, |_, _, _| Ok(())).unwrap();
            exports.push((
                cluster.replicas[0].core.canonical_export().unwrap(),
                format!("{:?}", cluster.stats),
            ));
        }
        assert_eq!(exports[0], exports[1]);
    }
}
