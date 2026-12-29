//! Merge normalization: what the core does about the states a merge can leave in the document
//! that no command writes (ARCHITECTURE.md section 4.1, ADR-0004 rule 5, ADR-0006).
//!
//! The rules and the analysis are `keel_domain::normalize`; this module reads the document
//! ([`check_invariants`]), turns the repairs into commits and runs them.
//!
//! # What happens to each state
//!
//! * **Repaired**, with a commit authored by `SYSTEM_PERSON` through client `system`, named
//!   `normalize_keys` or `normalize_ranks`: an item whose key is under another prefix than the
//!   one its project holds (the prefix was changed while another replica created the item, or
//!   two replicas changed it to two prefixes and the register of an item kept the key of the
//!   one that lost: the item gets the project's prefix with the number it holds, and the key it
//!   had and the key it gets go to its aliases, as `SetProjectKeyPrefix` does), a duplicate
//!   display key (the later item by `(created_at, id)` gets the project's next free number and
//!   its old key becomes an alias), an item counter that is not past the numbers its project's
//!   items hold, and equal ranks within a project (the item with the highest ID of each group
//!   keeps the rank, the others get ranks between the next smaller one and it, in ID order, so
//!   no item changes place and the project's highest rank stays).
//! * **Tolerated**, nothing written: a deleted status or one of another workflow (read as the
//!   first live status of the same category, `keel_domain::fallback_status_among`), a live node
//!   under a deleted parent (every query and command shows it under its nearest live ancestor,
//!   whatever its kind, and shows it nowhere only when it has none, below a deleted project;
//!   when its kind does not fit where it is shown it is also misplaced), and the states
//!   [`Query::Markers`](crate::Query::Markers) reports: a node of the wrong kind for the node
//!   it is shown under, a project prefix, a status name or a field name used twice, a workflow
//!   with no live `todo` or no live `done` status (two replicas each took a different one of the
//!   last two away, by deleting it or by moving it to another category: workflow commands are
//!   refused for it only when they take the last live status of a category away, so the workflow
//!   stays editable, and adding a status of the category or moving one into it clears the state;
//!   `CreateItem` without a status, which starts the item in the first live `todo` status, stays
//!   refused with none, and an item whose status is gone reads with none), an item without a value for a required field. A value of a field's former
//!   type reads as empty. A node that an ancestor's deletion marked and that was moved out of
//!   the ancestor's subtree meanwhile, or whose marking node was restored meanwhile, is deleted
//!   (its mark says so), is reported as a stale deletion mark, and comes back when the marking
//!   node is restored, if that node is deleted, or when it is restored on its own. Dependencies
//!   that form a cycle (two replicas each added one direction of a pair of items, or an item
//!   was restored whose dependencies close one) are all kept and each gets a
//!   [`Marker::DependencyCycle`](keel_domain::Marker::DependencyCycle); only a dependency that
//!   `Query::ListDependencies` lists counts (live, with ends that are live items shown
//!   somewhere, one per pair), so a dependency hidden by a deleted end closes no cycle until
//!   the end is restored. Two live rows of one pair are read as one, and a dependency whose end
//!   is deleted is hidden while it is; neither is a violation and neither is written away. Two
//!   entries of one content in a node's attachment list (two replicas attached it concurrently)
//!   are read by `keel-store` as the one with the earliest `(added_at, added_by)`; that is no
//!   violation either, and `RemoveAttachment` deletes both.
//! * **Unhandled**: a state no sequence of Keel commands on any number of replicas produces. It
//!   is reported by [`check_invariants`] and [`Normalized::unhandled`] and left alone.
//!
//! The history of a repair commit shows, per rewritten item, the old key and the new key and
//! the alias that was added, or the old rank and the new one, and per project the counter.
//! A repair does not change an item's `updated_at` and `updated_by`.
//!
//! # When it runs
//!
//! After every [`Core::import_updates`](crate::Core::import_updates) that took in changes, after
//! a compaction that took in the changes of other processes, and in
//! [`Core::open`](crate::Core::open), before the index catches up, so an import or a compaction
//! that repairs updates the index once. A workspace that opens read-only is never repaired: one
//! written by a newer Keel, and one of an older schema version that an older build has open for
//! writing. Ordinary commands do not run it. A command's plan is checked against the
//! document, so none of the commands makes a state above on a document that holds none of
//! them, apart from these: `ReorderItem` gives two items the same rank when two reorders into
//! one gap name the same two neighbours (a reorder that meets two neighbours with one rank
//! re-spaces them by the same rule, and the next open or import repairs the ties it did not
//! meet); `SetFieldRequired`, `EnableFieldForProject`, `RestoreField` and `ChangeFieldType`
//! (which clears a value the new type cannot hold) leave items without a value for a required
//! field; `DeleteProject` leaves the nodes below the project under a deleted parent, which the
//! project hides; and `RestoreItem` on a node whose deletion marked it, while the node above it
//! is still deleted, leaves a live node under a deleted one, which is shown under the nearest
//! live ancestor (all four tolerated by design). `DeleteItem` marks what is below the node, so
//! it leaves no live node under a deleted one.
//!
//! A pass reads the whole document (`Loaded`), computes the repairs from it and commits them.
//! The keys under a prefix their project left come first, in commits of at most 500 items (like
//! the other repairs of keys); the document is then read again, because the analysis numbers
//! the items it renumbers past the keys under the project's prefix. The same detection
//! (`keel_domain::normalize::stale_key_prefixes`) makes [`check_invariants`] report those keys
//! as [`Violation::StaleKeyPrefix`], so it lists them on a document that has not been
//! normalized, with no duplicate key or counter behind; no merge of the commands leaves them
//! once a normalization has run. Passes repeat until one finds nothing to
//! repair, at most [`MAX_PASSES`]: a repair is a pure
//! function of the document, so the second pass finds nothing unless the first could not
//! write everything, and a bound that is hit leaves the rest to the next import or open
//! ([`Normalized::settled`] is `false`). The cost is one read of the nodes, workflows and
//! fields per pass, two for a pass that repairs keys under a stale prefix, plus the commits.
//!
//! # Deterministic and idempotent
//!
//! The values a repair writes are computed from the document alone, with no clock, no random
//! ID and no dependence on the replica or the order updates arrived in: two replicas that hold
//! the same changes write the same values. Only the commit's metadata, its command ID and its
//! time, come from the core's ID source and clock, and are not part of the document's state.
//! Every repair writes values to registers of the node (its key and rank, the counter) and
//! members to the alias set; two replicas that both repair and then exchange updates hold what
//! one repair writes, and the pass after the exchange finds nothing. A repair concurrent with a
//! *new* conflicting edit (a third item created with the number the repair just gave) is found
//! by the pass after the merge and repaired again.
//!
//! Each replica's repair is its own commit, so after the exchange the history holds one system
//! entry for each replica that repaired, with that replica's clock and command ID and the same
//! change (old key to new key, alias added): the entries are truthful, and the second one
//! writes values the document already holds. Making the two commits one is not possible: a
//! commit is named by its peer and counter, which differ between replicas.
//!
//! # A repair that fails
//!
//! The import or the open that triggered it has already succeeded and is durable: a failing
//! repair never turns it into an error. The core drops the half-written commit by opening the
//! workspace again (see the `core` module docs), stops, and reports the reason in
//! [`Normalized::error`]. The violations are still in the document, recomputed by the next
//! import or open; nothing else depends on a repair having run.

mod check;
mod repair;

use keel_domain::normalize::stale_key_prefixes;
use keel_domain::{
    AuthorContext, CommandId, CommitMeta, Handling, IdSourceExt, PeerInfo, SYSTEM_PERSON,
    Violation, analyze,
};
use keel_store::{Store, StoreError};

use crate::commands::{self, Plan};
use crate::config::CoreConfig;
use crate::event::{ChangedEntity, Version};

pub use check::check_invariants;
pub(crate) use check::{Loaded, read_markers};

/// The most passes one normalization makes.
pub const MAX_PASSES: u32 = 4;

/// What one normalization did. The default, with no pass, is what an import that took in nothing
/// and a read-only workspace report: nothing was checked.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct Normalized {
    /// How many times the document was checked. 0 when nothing was checked: the workspace is
    /// read-only.
    pub passes: u32,
    /// How many repair commits were made.
    pub commits: u32,
    /// Whether the last pass found nothing left to repair. `false` when the bound was hit,
    /// when a repair failed, when the document could not be read and when nothing was checked.
    pub settled: bool,
    /// Why normalization stopped early: a repair that could not be written, or a document that
    /// could not be read.
    pub error: Option<String>,
    /// The violations of the last check that are neither repaired nor tolerated.
    pub unhandled: Vec<Violation>,
}

/// A repair commit that was made.
#[derive(Debug)]
pub(crate) struct Committed {
    pub command_id: CommandId,
    pub entities: Vec<ChangedEntity>,
    /// The document version right after the commit.
    pub version: Version,
}

/// What [`run`] did: the report, the commits for the subscribers, and the store error that
/// stopped it, which leaves the store to be opened again.
#[derive(Debug, Default)]
pub(crate) struct Outcome {
    pub report: Normalized,
    pub committed: Vec<Committed>,
    pub failed: Option<StoreError>,
}

/// A test hook: the repair commit with this index (counting from 0, over all passes) fails after
/// this many of its steps were written.
pub(crate) type FailAt = (usize, usize);

/// Checks the document and repairs it until a pass has nothing left to repair or `max_passes`
/// passes were made ([`MAX_PASSES`] in production).
pub(crate) fn run(
    store: &mut Store,
    config: &CoreConfig,
    fail_at: Option<FailAt>,
    max_passes: u32,
) -> Outcome {
    let mut outcome = Outcome::default();
    if store.is_read_only() {
        return outcome;
    }
    let mut attempt = 0;
    for pass in 1..=max_passes {
        outcome.report.passes = pass;
        let mut loaded = match Loaded::read(store.doc()) {
            Ok(loaded) => loaded,
            Err(err) => {
                outcome.report.error = Some(err.to_string());
                return outcome;
            }
        };
        // Keys under a prefix the project left come first: the analysis reads the keys as they
        // are, and its duplicate-key repair numbers past the keys under the project's prefix.
        let stale = stale_key_prefixes(loaded.nodes());
        if !stale.is_empty() {
            for chunk in stale.chunks(repair::MAX_NODES_PER_COMMIT) {
                let plan = match repair::rekey_plan(store.doc(), chunk) {
                    Ok(plan) => plan,
                    Err(err) => {
                        outcome.report.error = Some(err.to_string());
                        return outcome;
                    }
                };
                if !commit_plan(store, config, &plan, fail_at, &mut attempt, &mut outcome) {
                    return outcome;
                }
            }
            loaded = match Loaded::read(store.doc()) {
                Ok(loaded) => loaded,
                Err(err) => {
                    outcome.report.error = Some(err.to_string());
                    return outcome;
                }
            };
        }
        let analysis = analyze(&loaded.snapshot());
        outcome.report.unhandled = analysis
            .violations
            .into_iter()
            .filter(|violation| violation.handling() == Handling::Unhandled)
            .collect();
        if analysis.repairs.is_empty() {
            outcome.report.settled = true;
            return outcome;
        }
        for batch in repair::batches(&analysis.repairs) {
            // Written against the document as the commits before it left it.
            let plan = match batch.plan(store.doc()) {
                Ok(plan) => plan,
                Err(err) => {
                    outcome.report.error = Some(err.to_string());
                    return outcome;
                }
            };
            if !commit_plan(store, config, &plan, fail_at, &mut attempt, &mut outcome) {
                return outcome;
            }
        }
    }
    outcome
}

/// Commits `plan` and records it in `outcome`. `attempt` counts the commits made so far, for
/// the test hook. `false` when the commit failed: the outcome holds the error and normalization
/// stops.
fn commit_plan(
    store: &mut Store,
    config: &CoreConfig,
    plan: &Plan,
    fail_at: Option<FailAt>,
    attempt: &mut usize,
    outcome: &mut Outcome,
) -> bool {
    let fail_after = fail_at.and_then(|(index, steps)| (index == *attempt).then_some(steps));
    *attempt += 1;
    match commit(store, config, plan, fail_after) {
        Ok(Some(done)) => {
            outcome.report.commits += 1;
            outcome.committed.push(done);
            true
        }
        Ok(None) => true,
        Err(err) => {
            outcome.report.error = Some(err.to_string());
            outcome.failed = Some(err);
            false
        }
    }
}

/// Commits one repair plan as the system. Only the core's own normalization calls this: the
/// author is fixed here, and no command or query reaches it.
fn commit(
    store: &mut Store,
    config: &CoreConfig,
    plan: &Plan,
    fail_after: Option<usize>,
) -> Result<Option<Committed>, StoreError> {
    let at = config.clock.now();
    let command_id: CommandId = config.ids.next_id();
    let meta = CommitMeta::new(command_id, AuthorContext::system(), plan.name, at);
    let peer = PeerInfo {
        peer: store.peer_id(),
        person: config.peer_policy.author.person,
        client: config.peer_policy.author.client,
        device_label: config.device_label.clone(),
        first_seen: at,
    };
    let mut applied = None;
    let change = store.command(&meta, |doc| {
        let done = commands::apply(doc, plan, at, SYSTEM_PERSON, fail_after)?;
        if !done.entities.is_empty() && doc.get_peer(peer.peer)?.is_none() {
            doc.put_peer(&peer)?;
        }
        applied = Some(done);
        Ok(())
    })?;
    let (Some(_), Some(done)) = (change, applied) else {
        return Ok(None);
    };
    Ok(Some(Committed {
        command_id,
        entities: done.entities,
        version: Version(store.doc().version()?),
    }))
}
