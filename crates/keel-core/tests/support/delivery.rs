//! The replicas of a convergence case and how updates travel between them.
//!
//! Each replica is a `Core` on its own folder (`replica-0`, `replica-1`, ...), with its own
//! person, client, peer ID, ID source and clock. A round runs each replica's commands with no
//! delivery in between, so the commands of different replicas in a round are concurrent.
//!
//! The updates each replica exports go into a pool. Between rounds, one of two deliveries is
//! chosen at random. In the first, a replica takes in a random subset of what the others put
//! in the pool, one blob after the other, in random order, some of it twice, so a blob can
//! arrive before the blobs it builds on, which the core refuses and which leaves the replica as
//! it was. In the second, the replicas are paired at random and each pair exchanges everything
//! it lacks *at the same moment*: both exports are made before either import, so each replica
//! normalizes the same merged document without having seen the other's repairs. Equal repairs
//! are what a deterministic normalization writes, and `checks::repairs` compares them.
//!
//! Once the rounds are over, the pool is delivered (in about half the cases) and the replicas
//! exchange what each lacks, pass after pass, until they all hold one version, which takes the
//! repairs made on the way into every replica. The first pass (when the replicas differ) is
//! always simultaneous, as above (for three or more replicas every replica takes in all the
//! others' exports of the pass, made from the versions the pass starts with); later passes are
//! simultaneous or go pair after pair, each chosen at random. A repair that depends on the
//! replica is detected by `checks::repairs` in the pair exchanges (two replicas whose imports
//! both changed the document), which also happen between the replicas of cases of three and
//! four. The simultaneous pass of three or more replicas makes no comparison, and the bound on
//! the passes does not detect disagreeing repairs: it only guards against an exchange that
//! never settles, and a pass that goes pair after pair lets one replica's repair win.
#![allow(dead_code)]

use std::collections::{BTreeMap, BTreeSet, HashSet};
use std::path::{Path, PathBuf};
use std::sync::Mutex;

use keel_core::{
    AgentIdentity, AuthorContext, ChangedEntity, Client, Command, Core, CoreConfig, Filter,
    KeelError, NodeId, Place, Query, QueryResult, SeededIdSource, SeededPeerIds, SteppingClock,
    Timestamp, ValidationError, Version, ViewKind, ViewScope, WorkspaceId, WorkspaceSummary,
};

use crate::common::{TempDir, author, config_for, copy_dir, person};
use crate::support::checks;
use crate::support::collide::{Case, Op, Setup, command_for, inside};
use crate::support::generator::{FIELD_TYPES, World, command, pooled, seed, world};

/// The setup's clock starts here (`common::config_for`); a replica's clock starts a million
/// milliseconds later, past everything the setup wrote.
const SETUP_CLOCK_START: i64 = 1_760_000_000_000;
const REPLICA_CLOCK_START: i64 = SETUP_CLOCK_START + 1_000_000;

/// The most exchange passes the replicas get to settle after the last delivery. Replicas that
/// normalize the same merged document on their own write equal repairs (ADR-0006, consequences),
/// so the passes that follow carry equal values and settle in a few; a case that needs more has
/// not converged. The bound guards against an exchange that never settles; it is not what
/// detects repairs that depend on the replica (that is `checks::repairs`), since a pass that
/// goes pair after pair settles replicas whose repairs disagree.
pub const MAX_EXCHANGES: usize = 8;

/// A small deterministic generator (splitmix64) for the delivery decisions, so that a case
/// replays from its inputs and proptest can shrink it.
pub struct Rng(u64);

impl Rng {
    pub const fn new(seed: u64) -> Self {
        Self(seed)
    }

    pub fn next(&mut self) -> u64 {
        self.0 = self.0.wrapping_add(0x9E37_79B9_7F4A_7C15);
        let mut z = self.0;
        z = (z ^ (z >> 30)).wrapping_mul(0xBF58_476D_1CE4_E5B9);
        z = (z ^ (z >> 27)).wrapping_mul(0x94D0_49BB_1331_11EB);
        z ^ (z >> 31)
    }

    pub fn below(&mut self, n: usize) -> usize {
        usize::try_from(self.next() % u64::try_from(n.max(1)).unwrap()).unwrap()
    }

    pub fn one_in(&mut self, n: u64) -> bool {
        self.next().is_multiple_of(n)
    }

    pub fn shuffle<T>(&mut self, items: &mut [T]) {
        for at in (1..items.len()).rev() {
            items.swap(at, self.below(at + 1));
        }
    }
}

/// What a case did, for the minimums the suite asserts over a whole run.
#[derive(Debug, Clone, Default)]
pub struct Stats {
    pub cases: u64,
    /// The commands the generator built, by name; a selector that aimed at nothing built none.
    pub generated: BTreeMap<&'static str, u64>,
    /// The ones that changed the document.
    pub accepted: BTreeMap<&'static str, u64>,
    pub no_target: u64,
    pub refused: u64,
    pub no_change: u64,
    /// Entities written by two or more replicas in the same round, summed over rounds: the
    /// same item, project, workflow or field edited concurrently.
    pub concurrent_entities: u64,
    /// The saved views among them: views written by two or more replicas in the same round,
    /// summed over rounds.
    pub concurrent_views: u64,
    /// The restores of a view among them that another replica wrote to the same view in the
    /// same round, whatever the other command: summed over rounds.
    pub racing_restores: u64,
    /// The changes of a project's key prefix among them that another replica wrote to the same
    /// project in the same round (it created an item in it, or changed its prefix too): summed
    /// over rounds.
    pub racing_prefix_changes: u64,
    pub imports: u64,
    pub duplicate_imports: u64,
    /// Imports of an update that builds on changes the replica lacked: the core refuses it and
    /// the replica stays as it was.
    pub refused_imports: u64,
    /// Repair commits made by normalization during delivery.
    pub repair_commits: u64,
    /// Deliveries in which two replicas each took in the other's changes at the same moment
    /// (both exports made before either import), so that each normalized the same merged
    /// document on its own: pair deliveries of the random rounds, and the exchange passes that
    /// are simultaneous.
    pub simultaneous_passes: u64,
    /// Of the pair deliveries, those in which both replicas then wrote repair commits for the
    /// merged document, and the repairs of the two were compared.
    pub independent_repairs: u64,
    pub exchanges: u64,
    pub max_exchanges: u64,
    pub cases_with_concurrent_entities: u64,
    pub cases_with_refused_imports: u64,
    pub cases_with_repairs: u64,
    /// Cases with at least one delivery in which two replicas repaired the same merged document
    /// independently.
    pub cases_with_independent_repairs: u64,
    /// Cases that ended with a marker (a misplaced node, a duplicate name or prefix, an item
    /// missing a required value) on replica 0.
    pub cases_with_markers: u64,
    /// Cases that ended with a violation normalization tolerates, on replica 0.
    pub cases_with_tolerated: u64,
    /// Cases that ended with a dependency on a cycle (a marker `DependencyCycle`), on replica 0.
    pub cases_with_dependency_cycles: u64,
    /// Cases that ended with a node that stores one content twice (two replicas attached it
    /// concurrently), on replica 0.
    pub cases_with_repeated_attachment: u64,
    /// Cases that ended with a live node whose parent is deleted (a node moved or created below
    /// a node another replica deleted), the state of ARCHITECTURE.md section 4.1 that is shown
    /// under the nearest live ancestor.
    pub cases_with_deleted_nodes: u64,
    /// The commands the agent replica ran that changed its document, and the cases that held one.
    pub agent_commands: u64,
    pub cases_with_agent_commands: u64,
    /// Batches the core accepted that created an item and then deleted or restored the node it
    /// was created under or an ancestor of that node, so that the batch deleted or restored a
    /// node below which it had created items.
    pub batches_creating_then_deleting: u64,
    /// The item creations to the first place among the siblings that the accepted commands held,
    /// those inside an accepted batch included.
    pub first_creates: u64,
    /// The item moves to the first place among the siblings that the accepted commands held,
    /// those inside an accepted batch included.
    pub first_moves: u64,
    /// The imports that changed the document and left an index equal to a rebuild without
    /// rebuilding it: a catch-up from the version it recorded.
    pub caught_up_imports: u64,
    /// The imports that changed the document and rebuilt the index in full: one whose changes
    /// history cannot place, or that wrote the `peers` map while the index holds history rows of
    /// commits without metadata, or whose catch-up failed.
    pub rebuilt_imports: u64,
    /// Replicas on one folder: the calls of `take_in_local_changes`, and those that took
    /// changes in.
    pub local_takes: u64,
    pub local_changed: u64,
}

impl Stats {
    pub const fn new() -> Self {
        Self {
            cases: 0,
            generated: BTreeMap::new(),
            accepted: BTreeMap::new(),
            no_target: 0,
            refused: 0,
            no_change: 0,
            concurrent_entities: 0,
            concurrent_views: 0,
            racing_restores: 0,
            racing_prefix_changes: 0,
            imports: 0,
            duplicate_imports: 0,
            refused_imports: 0,
            repair_commits: 0,
            simultaneous_passes: 0,
            independent_repairs: 0,
            exchanges: 0,
            max_exchanges: 0,
            cases_with_concurrent_entities: 0,
            cases_with_refused_imports: 0,
            cases_with_repairs: 0,
            cases_with_independent_repairs: 0,
            cases_with_markers: 0,
            cases_with_tolerated: 0,
            cases_with_dependency_cycles: 0,
            cases_with_repeated_attachment: 0,
            cases_with_deleted_nodes: 0,
            agent_commands: 0,
            cases_with_agent_commands: 0,
            batches_creating_then_deleting: 0,
            first_creates: 0,
            first_moves: 0,
            caught_up_imports: 0,
            rebuilt_imports: 0,
            local_takes: 0,
            local_changed: 0,
        }
    }

    pub fn add(&mut self, other: &Self) {
        self.cases += other.cases;
        for (name, count) in &other.generated {
            *self.generated.entry(name).or_default() += count;
        }
        for (name, count) in &other.accepted {
            *self.accepted.entry(name).or_default() += count;
        }
        self.no_target += other.no_target;
        self.refused += other.refused;
        self.no_change += other.no_change;
        self.concurrent_entities += other.concurrent_entities;
        self.concurrent_views += other.concurrent_views;
        self.racing_restores += other.racing_restores;
        self.racing_prefix_changes += other.racing_prefix_changes;
        self.imports += other.imports;
        self.duplicate_imports += other.duplicate_imports;
        self.refused_imports += other.refused_imports;
        self.repair_commits += other.repair_commits;
        self.simultaneous_passes += other.simultaneous_passes;
        self.independent_repairs += other.independent_repairs;
        self.exchanges += other.exchanges;
        self.max_exchanges = self.max_exchanges.max(other.max_exchanges);
        self.cases_with_concurrent_entities += other.cases_with_concurrent_entities;
        self.cases_with_refused_imports += other.cases_with_refused_imports;
        self.cases_with_repairs += other.cases_with_repairs;
        self.cases_with_independent_repairs += other.cases_with_independent_repairs;
        self.cases_with_markers += other.cases_with_markers;
        self.cases_with_tolerated += other.cases_with_tolerated;
        self.cases_with_dependency_cycles += other.cases_with_dependency_cycles;
        self.cases_with_repeated_attachment += other.cases_with_repeated_attachment;
        self.cases_with_deleted_nodes += other.cases_with_deleted_nodes;
        self.agent_commands += other.agent_commands;
        self.cases_with_agent_commands += other.cases_with_agent_commands;
        self.batches_creating_then_deleting += other.batches_creating_then_deleting;
        self.first_creates += other.first_creates;
        self.first_moves += other.first_moves;
        self.caught_up_imports += other.caught_up_imports;
        self.rebuilt_imports += other.rebuilt_imports;
        self.local_takes += other.local_takes;
        self.local_changed += other.local_changed;
    }
}

/// What every case of the process did, added up.
pub static TOTAL: Mutex<Stats> = Mutex::new(Stats::new());

pub struct Replica {
    pub core: Core,
    pub author: AuthorContext,
    pub dir: PathBuf,
    /// The version the last export of this replica went up to.
    exported: Version,
    counter: u32,
}

struct Blob {
    from: usize,
    bytes: Vec<u8>,
    delivered_to: BTreeSet<usize>,
}

pub struct Cluster {
    pub replicas: Vec<Replica>,
    pool: Vec<Blob>,
    rng: Rng,
    pub stats: Stats,
    /// Last, so that it is dropped after the replicas have closed their folders.
    _tmp: TempDir,
}

fn fail(what: &str, error: &impl std::fmt::Debug) -> String {
    format!("{what}: {error:?}")
}

fn client_of(replica: usize) -> Client {
    [Client::Cli, Client::Mcp, Client::App, Client::Cli][replica % 4]
}

/// The replica that runs as an agent identity ("Claude via MCP") opened with
/// `Core::open_as_agent`: its person is written by its first command that changes the document,
/// in a commit of its own, and the other replicas and the checks see it like any other person.
/// Every case has at least two replicas.
pub const AGENT_REPLICA: usize = 1;

/// The replica `at` of `case`, opened on `dir`: as the agent identity when it is the agent
/// replica, as its own person otherwise.
fn open_replica(
    case: &Case,
    at: usize,
    dir: &Path,
    workspace: WorkspaceId,
) -> Result<Core, KeelError> {
    let config = replica_config(case, at);
    if at != AGENT_REPLICA {
        return Core::open(dir, config);
    }
    let summary = WorkspaceSummary {
        id: Some(workspace),
        dir: dir.to_path_buf(),
        name: None,
        read_only: false,
        damaged_snapshot: None,
        problem: None,
    };
    let identity = AgentIdentity::new("Claude", client_of(at))?;
    // The settings are the replica's own; the author is the identity's.
    Core::open_as_agent_with(&summary, &identity, |_| config)
}

fn replica_config(case: &Case, replica: usize) -> CoreConfig {
    let by = AuthorContext::new(
        person(u32::try_from(replica).unwrap() + 1),
        client_of(replica),
    );
    let (skew, step) = case.clocks[replica];
    let ids = case
        .seed
        .wrapping_mul(31)
        .wrapping_add(10_000 * (u64::try_from(replica).unwrap() + 1));
    CoreConfig::new(by)
        .with_clock(SteppingClock::new(
            Timestamp::from_millis(REPLICA_CLOCK_START + i64::from(skew)),
            step,
        ))
        .with_ids(SeededIdSource::new(ids))
        .with_peer_ids(SeededPeerIds::new(ids ^ 0x5EED))
}

/// Whether `command` is a batch that creates an item and then deletes or restores the node it
/// created that item under, or an ancestor of that node, as the replica's `world` has them
/// before the batch runs. A delete or restore of an unrelated node does not count, and nor does
/// one that comes before the creation.
pub fn creates_then_deletes(world: &World, command: &Command) -> bool {
    let Command::Batch { commands } = command else {
        return false;
    };
    let mut parents = Vec::new();
    for inner in commands {
        match inner {
            Command::CreateItem { parent, .. } => parents.push(*parent),
            Command::DeleteItem { id } | Command::RestoreItem { id }
                if parents.iter().any(|parent| inside(world, *parent, *id)) =>
            {
                return true;
            }
            _ => {}
        }
    }
    false
}

/// The projects `command` creates items in and the projects whose key prefix it changes, read
/// against the replica's `world` before the command runs. An item created under another item
/// that the same batch created has no project in that world and is left out.
fn project_writes(
    world: &World,
    command: &Command,
    creating: &mut HashSet<NodeId>,
    prefixing: &mut HashSet<NodeId>,
) {
    match command {
        Command::CreateItem { parent, .. } => {
            creating.extend(world.project_of(*parent).map(|project| project.id));
        }
        Command::SetProjectKeyPrefix { project, .. } => {
            prefixing.insert(*project);
        }
        Command::Batch { commands } => {
            for inner in commands {
                project_writes(world, inner, creating, prefixing);
            }
        }
        _ => {}
    }
}

/// How many item creations and how many item moves `command` holds that put the item first
/// among its siblings.
fn first_placements(command: &Command) -> (u64, u64) {
    match command {
        Command::CreateItem { place, .. } => (u64::from(*place == Place::First), 0),
        Command::MoveItem { place, .. } => (0, u64::from(*place == Place::First)),
        Command::Batch { commands } => commands.iter().map(first_placements).fold(
            (0, 0),
            |(creates, moves), (more_creates, more_moves)| {
                (creates + more_creates, moves + more_moves)
            },
        ),
        _ => (0, 0),
    }
}

/// Whether taking in an update that replica `from` exported again, after convergence, left replica
/// `to` as it was: the import reported no change and the replica's version, read before it and
/// after, is the same. A refused import (`None`) or one that reported a change is not that, and
/// nor is one that reported no change over a version that moved.
pub fn replay_left_alone(
    from: usize,
    to: usize,
    before: &Version,
    after: &Version,
    replayed: Option<(bool, u32)>,
) -> Result<(), String> {
    match replayed {
        Some((false, _)) if before == after => Ok(()),
        Some((false, _)) => Err(format!(
            "[exchange] after convergence, taking in an update replica {from} exported again \
             reported no change but moved the version of replica {to}"
        )),
        _ => Err(format!(
            "[exchange] after convergence, taking in an update replica {from} exported again did \
             not leave replica {to} as it was"
        )),
    }
}

/// Runs `command` on the setup workspace. The core refusing it as invalid is part of normal
/// operation (the generator aims at what the workspace has, and not every aim is valid) and
/// gives `Ok(false)`; any other error fails the setup, since the workspace the replicas start
/// from would then not be the one the case asked for.
pub fn setup_run(core: &mut Core, command: Command) -> Result<bool, String> {
    match core.execute(&author(1), command) {
        Ok(_) => Ok(true),
        Err(KeelError::Validation(_)) => Ok(false),
        Err(other) => Err(fail("run a setup command", &other)),
    }
}

/// Builds the starting workspace: the generator's seed workspace, then what `setup` asks for, two
/// saved views and, unless `setup` deletes the seed project, two attachments on it.
fn build_base(core: &mut Core, setup: &Setup) -> Result<(), String> {
    let alpha = seed(core);
    let mut counter = 0;
    let run_op = |core: &mut Core, op: Op, counter: &mut u32| -> Result<(), String> {
        if let Some(next) = command(&world(core), counter, op) {
            setup_run(core, next)?;
        }
        Ok(())
    };
    for at in 0..setup.people {
        run_op(core, [0, at, at, at], &mut counter)?;
    }
    for at in 0..setup.workflows {
        run_op(core, [17, at, at, at], &mut counter)?;
    }
    for at in 0..setup.projects {
        // An odd `c` leaves the project on the default workflow.
        run_op(core, [4, at, 1, 1], &mut counter)?;
    }
    // Two views of the workspace, for the view commands to aim at from the first round (a
    // reorder needs two), and two attachments for the removals to aim at. They are written in
    // one commit, with the first wave of items the core accepts as a whole, or else after the
    // waves, so that the setup makes at most one commit more: the history of every commit is
    // derived at every index rebuild.
    let new_view = |name: &str| Command::CreateView {
        name: name.to_owned(),
        kind: ViewKind::List,
        scope: ViewScope::Workspace,
        filter: Filter::default(),
        sort: Vec::new(),
        group_by: None,
        columns: Vec::new(),
    };
    let attached = |content: u8| Command::AddAttachment {
        node: alpha,
        sha256: pooled(content),
        file_name: format!("pool-{content}.txt"),
        media_type: "text/plain".to_owned(),
    };
    let mut base_views = vec![new_view("First view"), new_view("Second view")];
    for at in 0..setup.fields {
        let kind = u8::try_from(FIELD_TYPES.len()).unwrap();
        run_op(core, [26, (at + 3) % kind, at, at], &mut counter)?;
        run_op(core, [36, at, at, 0], &mut counter)?;
    }
    for (bit, op) in [[2, 1, 0, 0], [34, 0, 0, 0], [6, 1, 0, 0], [15, 0, 0, 0]]
        .into_iter()
        .enumerate()
    {
        if setup.deleted >> bit & 1 == 1 {
            run_op(core, op, &mut counter)?;
        }
    }
    // `AddAttachment` refuses a deleted project, and a batch is refused as a whole.
    if world(core)
        .projects
        .iter()
        .any(|project| project.id == alpha && project.is_live())
    {
        base_views.extend([attached(0), attached(1)]);
    }
    let mut base_views = Some(base_views);
    for wave in setup.item_selectors().chunks(12) {
        let world = world(core);
        let creates: Vec<Command> = wave
            .iter()
            .filter_map(|[b, c, d]| command(&world, &mut counter, [8, *b, *c, *d]))
            .collect();
        if creates.is_empty() {
            continue;
        }
        let mut commands = creates.clone();
        commands.extend(base_views.iter().flatten().cloned());
        // A wave the core refuses as a whole is run command by command, so that what it accepts
        // is still made.
        if setup_run(core, Command::Batch { commands })? {
            base_views = None;
        } else {
            for create in creates {
                setup_run(core, create)?;
            }
        }
    }
    if let Some(commands) = base_views
        && !setup_run(core, Command::Batch { commands })?
    {
        return Err("the core refused the views or attachments of the setup".to_owned());
    }
    Ok(())
}

impl Cluster {
    /// A workspace made from `case.setup`, copied to `case.replicas` folders and opened as that
    /// many replicas that have not exchanged anything.
    pub fn start(case: &Case) -> Result<Self, String> {
        Self::start_in(case, false)
    }

    /// A workspace made from `case.setup` and opened as that many replicas on the one folder,
    /// which stand for as many processes of a workspace: they take in each other's changes from
    /// each other's logs (`take_in`), not from exported blobs.
    pub fn start_shared(case: &Case) -> Result<Self, String> {
        Self::start_in(case, true)
    }

    fn start_in(case: &Case, shared: bool) -> Result<Self, String> {
        let tmp = TempDir::new();
        let first = tmp.path("replica-0");
        let mut base = Core::create(
            &first,
            "Home",
            &crate::common::first_person(),
            config_for(author(1), 100),
        )
        .map_err(|error| fail("create the workspace", &error))?;
        build_base(&mut base, &case.setup)?;
        let workspace = match base.query(&Query::Workspace) {
            Ok(QueryResult::Workspace(Some(row))) => row.id,
            other => return Err(fail("read the workspace row", &other)),
        };
        drop(base);
        let mut replicas = Vec::new();
        for at in 0..case.replicas {
            let dir = if shared {
                first.clone()
            } else {
                tmp.path(&format!("replica-{at}"))
            };
            if at > 0 && !shared {
                copy_dir(&first, &dir);
            }
            let core = open_replica(case, at, &dir, workspace)
                .map_err(|error| fail(&format!("open replica {at}"), &error))?;
            let by = core.author();
            let exported = core
                .version()
                .map_err(|error| fail("read a version", &error))?;
            replicas.push(Replica {
                core,
                author: by,
                dir,
                exported,
                counter: 1_000,
            });
        }
        Ok(Self {
            replicas,
            pool: Vec::new(),
            rng: Rng::new(case.seed),
            stats: Stats::new(),
            _tmp: tmp,
        })
    }

    /// Runs each replica's commands for the round, one replica after the other with no
    /// delivery between them. A command the replica's document refuses is counted, not failed.
    pub fn commands(&mut self, round: &[Vec<Op>]) -> Result<Vec<bool>, String> {
        let mut written: Vec<HashSet<ChangedEntity>> = Vec::new();
        let mut restored: Vec<HashSet<ChangedEntity>> = Vec::new();
        // Per replica, the projects whose key prefix it changed, and those it created an item in
        // or changed the prefix of.
        let mut prefixed: Vec<HashSet<NodeId>> = Vec::new();
        let mut touched: Vec<HashSet<NodeId>> = Vec::new();
        let mut ran = Vec::new();
        for (at, replica) in self.replicas.iter_mut().enumerate() {
            let mut mine = HashSet::new();
            let mut mine_restored = HashSet::new();
            let mut mine_prefixed = HashSet::new();
            let mut mine_touched = HashSet::new();
            for op in &round[at] {
                let world = world(&replica.core);
                let Some(next) = command_for(&world, &mut replica.counter, *op) else {
                    self.stats.no_target += 1;
                    continue;
                };
                let name = next.name();
                let shaped = creates_then_deletes(&world, &next);
                let firsts = first_placements(&next);
                let (mut creating, mut prefixing) = (HashSet::new(), HashSet::new());
                project_writes(&world, &next, &mut creating, &mut prefixing);
                *self.stats.generated.entry(name).or_default() += 1;
                match replica.core.execute(&replica.author, next) {
                    Ok(done) if done.change.is_some() => {
                        *self.stats.accepted.entry(name).or_default() += 1;
                        self.stats.agent_commands += u64::from(at == AGENT_REPLICA);
                        self.stats.batches_creating_then_deleting += u64::from(shaped);
                        self.stats.first_creates += firsts.0;
                        self.stats.first_moves += firsts.1;
                        if name == "restore_view" {
                            mine_restored.extend(done.changed.iter().copied());
                        }
                        mine_touched.extend(creating.iter().chain(&prefixing).copied());
                        mine_prefixed.extend(prefixing);
                        mine.extend(done.changed);
                    }
                    Ok(_) => self.stats.no_change += 1,
                    Err(KeelError::Validation(_)) => self.stats.refused += 1,
                    Err(other) => {
                        return Err(fail(&format!("replica {at} ran {name}"), &other));
                    }
                }
            }
            ran.push(!mine.is_empty());
            written.push(mine);
            restored.push(mine_restored);
            prefixed.push(mine_prefixed);
            touched.push(mine_touched);
        }
        let mut raced = HashSet::new();
        for (at, views) in restored.iter().enumerate() {
            for view in views {
                if written
                    .iter()
                    .enumerate()
                    .any(|(other, entities)| other != at && entities.contains(view))
                {
                    raced.insert(*view);
                }
            }
        }
        self.stats.racing_restores += u64::try_from(raced.len()).unwrap();
        let mut raced_prefixes = 0u64;
        for (at, projects) in prefixed.iter().enumerate() {
            for project in projects {
                raced_prefixes += u64::from(
                    touched
                        .iter()
                        .enumerate()
                        .any(|(other, held)| other != at && held.contains(project)),
                );
            }
        }
        self.stats.racing_prefix_changes += raced_prefixes;
        let mut seen = HashSet::new();
        let mut again = HashSet::new();
        for entity in written.iter().flatten() {
            if !seen.insert(*entity) {
                again.insert(*entity);
            }
        }
        // `written` holds one set per replica, so an entity seen twice was written by two.
        self.stats.concurrent_entities += u64::try_from(again.len()).unwrap();
        self.stats.concurrent_views += u64::try_from(
            again
                .iter()
                .filter(|entity| matches!(entity, ChangedEntity::View(_)))
                .count(),
        )
        .unwrap();
        Ok(ran)
    }

    pub fn cores(&self) -> Vec<&Core> {
        self.replicas.iter().map(|replica| &replica.core).collect()
    }

    /// Takes `bytes` into replica `to`. `None` when the core refused them because they build on
    /// changes the replica lacks, which must leave the replica as it was; otherwise whether the
    /// document changed and how many repair commits normalization made after it. An import that
    /// changed the document and whose normalization did not settle or failed fails the case:
    /// normalization is a function of the document and finishes within its pass bound, so
    /// nothing a case does leaves it unsettled, and an unsettled replica could otherwise stay
    /// unrepaired until a later import happened to repair it.
    pub fn import(&mut self, to: usize, bytes: &[u8]) -> Result<Option<(bool, u32)>, String> {
        let core = &mut self.replicas[to].core;
        let before = core
            .version()
            .map_err(|error| fail("read a version", &error))?;
        self.stats.imports += 1;
        let rebuilds = core.index_rebuilds();
        match core.import_updates(bytes) {
            Ok(done) => {
                checks::index_of(core, &format!("replica {to}"), "after an import")?;
                if done.changed {
                    if core.index_rebuilds() == rebuilds {
                        self.stats.caught_up_imports += 1;
                    } else {
                        self.stats.rebuilt_imports += 1;
                    }
                }
                if done.pending {
                    return Err(format!("[exchange] replica {to} holds changes that wait"));
                }
                self.stats.repair_commits += u64::from(done.normalized.commits);
                if done.changed && (!done.normalized.settled || done.normalized.error.is_some()) {
                    return Err(format!(
                        "[exchange] replica {to} took in changes and normalization did not \
                         settle: {:?}",
                        done.normalized
                    ));
                }
                Ok(Some((done.changed, done.normalized.commits)))
            }
            Err(KeelError::Validation(ValidationError::InvalidUpdates(_))) => {
                self.stats.refused_imports += 1;
                let after = core
                    .version()
                    .map_err(|error| fail("read a version", &error))?;
                if after != before {
                    return Err(format!(
                        "[exchange] replica {to} refused an update and changed all the same"
                    ));
                }
                Ok(None)
            }
            Err(error) => Err(fail(&format!("replica {to} imports"), &error)),
        }
    }

    /// Replica `at` takes in what the others wrote to their logs in the shared folder. Whether
    /// the document changed. A call that changed it must leave its normalization settled; one
    /// that did not must leave the replica as it was; damage is never expected in a case.
    pub fn take_in(&mut self, at: usize) -> Result<bool, String> {
        let core = &mut self.replicas[at].core;
        let before = core
            .version()
            .map_err(|error| fail("read a version", &error))?;
        self.stats.local_takes += 1;
        let done = core
            .take_in_local_changes()
            .map_err(|error| fail(&format!("replica {at} takes in"), &error))?;
        if !done.damage.is_empty() {
            return Err(format!(
                "[exchange] replica {at} found damage in a log: {:?}",
                done.damage
            ));
        }
        let after = core
            .version()
            .map_err(|error| fail("read a version", &error))?;
        if done.version != after {
            return Err(format!(
                "[exchange] replica {at} reported another version than it holds"
            ));
        }
        if !done.changed {
            if before != after {
                return Err(format!(
                    "[exchange] replica {at} reported no change but moved its version"
                ));
            }
            return Ok(false);
        }
        self.stats.local_changed += 1;
        self.stats.repair_commits += u64::from(done.normalized.commits);
        if !done.normalized.settled || done.normalized.error.is_some() {
            return Err(format!(
                "[exchange] replica {at} took in changes and normalization did not settle: {:?}",
                done.normalized
            ));
        }
        Ok(true)
    }

    /// Between rounds: some of the replicas, in random order, look at the others' logs.
    pub fn take_in_some(&mut self) -> Result<(), String> {
        let mut order: Vec<usize> = (0..self.replicas.len()).collect();
        self.rng.shuffle(&mut order);
        for at in order {
            if self.rng.one_in(2) {
                self.take_in(at)?;
            }
        }
        Ok(())
    }

    /// Every replica looks at the others' logs, pass after pass in random order, until they all
    /// hold one version, which takes the repairs made on the way into every replica; fails when
    /// that takes more than `max_exchanges` passes, and when a replica that has looked again
    /// finds anything new.
    pub fn take_in_everything(&mut self, max_exchanges: usize) -> Result<(), String> {
        let n = self.replicas.len();
        for round in 1..=max_exchanges {
            if self.same_version()? {
                break;
            }
            self.stats.exchanges += 1;
            self.stats.max_exchanges = self.stats.max_exchanges.max(u64::try_from(round).unwrap());
            let mut order: Vec<usize> = (0..n).collect();
            self.rng.shuffle(&mut order);
            for at in order {
                self.take_in(at)?;
            }
        }
        if !self.same_version()? {
            return Err(format!(
                "[exchange] the replicas still differ after {max_exchanges} passes of looking at \
                 each other's logs: repairs made on the way keep arriving"
            ));
        }
        for at in 0..n {
            if self.take_in(at)? {
                return Err(format!(
                    "[exchange] replica {at} found something new after the replicas converged"
                ));
            }
        }
        Ok(())
    }

    /// Every replica exports what it has made or taken in since its last export, into the pool.
    fn export_all(&mut self) -> Result<(), String> {
        for at in 0..self.replicas.len() {
            let replica = &mut self.replicas[at];
            let version = replica
                .core
                .version()
                .map_err(|error| fail("read a version", &error))?;
            if version == replica.exported {
                continue;
            }
            let bytes = replica
                .core
                .export_updates_since(&replica.exported)
                .map_err(|error| fail(&format!("replica {at} exports"), &error))?;
            replica.exported = version;
            self.pool.push(Blob {
                from: at,
                bytes,
                delivered_to: BTreeSet::from([at]),
            });
        }
        Ok(())
    }

    /// A delivery between the commands of two rounds, of one of two kinds chosen at random. Either
    /// each replica takes in a random subset of the blobs the others exported and it has not
    /// taken in yet, in random order, some of them twice, and now and then one it had already,
    /// one import after the other; or the replicas are paired at random and each pair exchanges
    /// everything at the same moment (see [`Cluster::exchange_pair`]).
    pub fn deliver_some(&mut self) -> Result<(), String> {
        self.export_all()?;
        if self.rng.one_in(2) {
            let mut order: Vec<usize> = (0..self.replicas.len()).collect();
            self.rng.shuffle(&mut order);
            for pair in order.as_chunks::<2>().0 {
                self.exchange_pair(pair[0], pair[1])?;
            }
            return Ok(());
        }
        for to in 0..self.replicas.len() {
            let mut batch: Vec<usize> = Vec::new();
            for (at, blob) in self.pool.iter().enumerate() {
                if blob.from == to {
                    continue;
                }
                let new = !blob.delivered_to.contains(&to);
                if (new && self.rng.one_in(2)) || (!new && self.rng.one_in(8)) {
                    batch.push(at);
                    if self.rng.one_in(4) {
                        batch.push(at);
                    }
                }
            }
            self.rng.shuffle(&mut batch);
            for at in batch {
                let bytes = self.pool[at].bytes.clone();
                let again = self.pool[at].delivered_to.contains(&to);
                if self.import(to, &bytes)?.is_some() {
                    if again {
                        self.stats.duplicate_imports += 1;
                    }
                    self.pool[at].delivered_to.insert(to);
                }
            }
        }
        Ok(())
    }

    /// Replicas `a` and `b` exchange everything each lacks at the same moment: both exports are
    /// made before either import, so each takes in the other's changes without the other's
    /// repairs and normalizes the same merged document on its own. Normalization is a function
    /// of the document, so what the two wrote has to be equal ([`checks::repairs`], asked when
    /// both imports changed the document); the repair commits themselves are two commits with
    /// equal content, which the next exchange carries.
    fn exchange_pair(&mut self, a: usize, b: usize) -> Result<(), String> {
        let version = |cluster: &Self, at: usize| {
            cluster.replicas[at]
                .core
                .version()
                .map_err(|error| fail("read a version", &error))
        };
        let (a_has, b_has) = (version(self, a)?, version(self, b)?);
        if a_has == b_has {
            return Ok(());
        }
        let for_b = self.replicas[a]
            .core
            .export_updates_since(&b_has)
            .map_err(|error| fail(&format!("replica {a} exports"), &error))?;
        let for_a = self.replicas[b]
            .core
            .export_updates_since(&a_has)
            .map_err(|error| fail(&format!("replica {b} exports"), &error))?;
        let (into_a, into_b) = if self.rng.one_in(2) {
            let into_a = self.import(a, &for_a)?;
            (into_a, self.import(b, &for_b)?)
        } else {
            let into_b = self.import(b, &for_b)?;
            (self.import(a, &for_a)?, into_b)
        };
        self.stats.simultaneous_passes += 1;
        // Updates since the other's version always apply; both took in the other's changes.
        let (Some((changed_a, repairs_a)), Some((changed_b, repairs_b))) = (into_a, into_b) else {
            return Err(format!(
                "[exchange] replica {a} or {b} refused what the other exported since its own \
                 version"
            ));
        };
        if repairs_a > 0 && repairs_b > 0 {
            self.stats.independent_repairs += 1;
        }
        // Normalization runs when an import changes the document. A replica that already held
        // everything the other exported did not normalize, and a state its own commands left
        // (tied ranks after a reorder, say) is repaired only by the next import or open; the two
        // are compared when both took in changes.
        if !(changed_a && changed_b) {
            return Ok(());
        }
        checks::repairs(
            &self.replicas[a].core,
            &self.replicas[b].core,
            &format!("replicas {a} and {b}"),
        )
    }

    fn same_version(&self) -> Result<bool, String> {
        let mut versions = Vec::new();
        for replica in &self.replicas {
            versions.push(
                replica
                    .core
                    .version()
                    .map_err(|error| fail("read a version", &error))?,
            );
        }
        Ok(versions.iter().all(|version| *version == versions[0]))
    }

    /// One exchange pass in which every replica takes in what each other lacks at the same
    /// moment: all exports are made from the versions the pass starts with, then the imports run
    /// in random order. Two replicas see each other's repairs only in the next pass.
    fn simultaneous_pass(&mut self) -> Result<(), String> {
        let n = self.replicas.len();
        if n == 2 {
            return self.exchange_pair(0, 1);
        }
        let mut versions = Vec::new();
        for replica in &self.replicas {
            versions.push(
                replica
                    .core
                    .version()
                    .map_err(|error| fail("read a version", &error))?,
            );
        }
        let mut blobs = Vec::new();
        for from in 0..n {
            for to in 0..n {
                if from != to && versions[from] != versions[to] {
                    let bytes = self.replicas[from]
                        .core
                        .export_updates_since(&versions[to])
                        .map_err(|error| fail(&format!("replica {from} exports"), &error))?;
                    blobs.push((from, to, bytes));
                }
            }
        }
        self.rng.shuffle(&mut blobs);
        for (from, to, bytes) in blobs {
            self.import(to, &bytes)?.ok_or_else(|| {
                format!(
                    "[exchange] replica {to} refused what replica {from} exported since its own \
                     version"
                )
            })?;
        }
        self.stats.simultaneous_passes += 1;
        Ok(())
    }

    /// Delivers (in about half the cases) everything in the pool that a replica has not taken
    /// in, then has the replicas exchange what each lacks, in passes, until they all hold one
    /// version, which takes the repairs made on the way into every replica. The first pass is
    /// simultaneous (see [`Cluster::exchange_pair`] and `simultaneous_pass`). For two replicas
    /// that pass compares what each wrote ([`checks::repairs`], when both imports changed the
    /// document); for more it compares nothing, and the pass bound does not detect disagreeing
    /// repairs. Fails when that takes more than
    /// [`MAX_EXCHANGES`] passes, and when taking in a pooled update again changes anything or
    /// leaves a change waiting.
    pub fn deliver_everything(&mut self, max_exchanges: usize) -> Result<(), String> {
        self.export_all()?;
        // In about half the cases the pool is left where it is and the first, simultaneous pass
        // merges everything that the replicas have not exchanged yet.
        let skip_pool = self.rng.one_in(2);
        for to in 0..self.replicas.len() {
            if skip_pool {
                break;
            }
            let mut batch: Vec<usize> = (0..self.pool.len())
                .filter(|at| !self.pool[*at].delivered_to.contains(&to))
                .collect();
            self.rng.shuffle(&mut batch);
            for at in batch {
                let bytes = self.pool[at].bytes.clone();
                if self.import(to, &bytes)?.is_some() {
                    self.pool[at].delivered_to.insert(to);
                }
            }
        }
        let n = self.replicas.len();
        let mut settled = false;
        for round in 1..=max_exchanges {
            if self.same_version()? {
                settled = true;
                break;
            }
            self.stats.exchanges += 1;
            self.stats.max_exchanges = self.stats.max_exchanges.max(u64::try_from(round).unwrap());
            // The first pass is simultaneous, the later ones are a mix, so that both ways the
            // updates travel are explored: replicas that take in each other's changes at the
            // same moment, and replicas that take them in one pair after the other.
            if round == 1 || self.rng.one_in(2) {
                self.simultaneous_pass()?;
                continue;
            }
            let mut pairs: Vec<(usize, usize)> = (0..n)
                .flat_map(|from| {
                    (0..n)
                        .filter(move |to| *to != from)
                        .map(move |to| (from, to))
                })
                .collect();
            self.rng.shuffle(&mut pairs);
            for (from, to) in pairs {
                let since = self.replicas[to]
                    .core
                    .version()
                    .map_err(|error| fail("read a version", &error))?;
                if self.replicas[from]
                    .core
                    .version()
                    .map_err(|error| fail("read a version", &error))?
                    == since
                {
                    continue;
                }
                let bytes = self.replicas[from]
                    .core
                    .export_updates_since(&since)
                    .map_err(|error| fail(&format!("replica {from} exports"), &error))?;
                self.import(to, &bytes)?.ok_or_else(|| {
                    format!(
                        "[exchange] replica {to} refused what replica {from} exported since its \
                         own version"
                    )
                })?;
            }
        }
        if !settled && !self.same_version()? {
            return Err(format!(
                "[exchange] the replicas still differ after {max_exchanges} full exchanges: \
                 repairs made during the exchange keep arriving"
            ));
        }
        // Taking in an update again, now that everything is here, must change nothing and leave
        // nothing waiting. Each replica is given two of the updates, drawn at random.
        for to in 0..n {
            for _ in 0..2.min(self.pool.len()) {
                let at = self.rng.below(self.pool.len());
                let bytes = self.pool[at].bytes.clone();
                let before = self.replicas[to]
                    .core
                    .version()
                    .map_err(|error| fail("read a version", &error))?;
                let replayed = self.import(to, &bytes)?;
                let after = self.replicas[to]
                    .core
                    .version()
                    .map_err(|error| fail("read a version", &error))?;
                replay_left_alone(self.pool[at].from, to, &before, &after, replayed)?;
            }
        }
        Ok(())
    }
}

/// Runs a whole case: the rounds of commands and randomized deliveries, then everything
/// delivered. `after_commands` runs after each round's commands, before the delivery, with
/// the round and which replicas changed their document in it.
pub fn run_case(
    case: &Case,
    mut after_commands: impl FnMut(&Cluster, usize, &[bool]) -> Result<(), String>,
) -> Result<Cluster, String> {
    let mut cluster = Cluster::start(case)?;
    for (at, round) in case.rounds.iter().enumerate() {
        let ran = cluster.commands(round)?;
        after_commands(&cluster, at, &ran)?;
        cluster.deliver_some()?;
    }
    cluster.deliver_everything(MAX_EXCHANGES)?;
    cluster.stats.cases = 1;
    if cluster.stats.concurrent_entities > 0 {
        cluster.stats.cases_with_concurrent_entities = 1;
    }
    if cluster.stats.refused_imports > 0 {
        cluster.stats.cases_with_refused_imports = 1;
    }
    if cluster.stats.repair_commits > 0 {
        cluster.stats.cases_with_repairs = 1;
    }
    if cluster.stats.independent_repairs > 0 {
        cluster.stats.cases_with_independent_repairs = 1;
    }
    if cluster.stats.agent_commands > 0 {
        cluster.stats.cases_with_agent_commands = 1;
    }
    Ok(cluster)
}
