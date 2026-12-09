use automerge::transaction::Transactable;
use automerge::{AutoCommit, ObjType, ReadDoc, ROOT};
use keel_crdt_spike::automerge_impl::AutomergeReplica;
use keel_crdt_spike::fixture::{generate, Scale};
use keel_crdt_spike::model::*;
use keel_crdt_spike::replica::{build_history, Replica};
use keel_crdt_spike::scenarios::*;

#[test]
fn same_node_moved_to_two_parents_converges_without_duplicates_or_lost_edits() {
    let (a, b) = same_node_two_parents::<AutomergeReplica>();
    assert_eq!(digest(&a), digest(&b), "replicas converge");
    assert_eq!(
        a.len(),
        5,
        "no node duplicated or lost (parent + rank fields, not list membership)"
    );
    let t = &a["T"];
    assert!(
        matches!(t.parent.as_deref(), Some("E2") | Some("E3")),
        "last-writer-wins on the parent field: {:?}",
        t.parent
    );
    assert_eq!(t.fields["title"], FieldValue::Str("renamed by A".into()));
    assert_eq!(t.fields["status"], FieldValue::Str("done".into()));
    assert!(!has_cycle(&a));
}

#[test]
fn a_under_b_versus_b_under_a_forms_a_cycle_that_merge_normalization_must_break() {
    let (a, b) = swap_parents::<AutomergeReplica>();
    assert_eq!(
        digest(&a),
        digest(&b),
        "replicas converge on the same (broken) state"
    );
    assert_eq!(a.len(), 3, "nothing is lost");
    assert_eq!(a["X"].parent.as_deref(), Some("Y"));
    assert_eq!(a["Y"].parent.as_deref(), Some("X"));
    assert!(
        has_cycle(&a),
        "X and Y are each other's parent: unreachable from the project"
    );
}

#[test]
fn delete_versus_edit_keeps_the_edit_and_the_tombstone() {
    let (a, b) = delete_vs_edit::<AutomergeReplica>();
    assert_eq!(digest(&a), digest(&b));
    let t = &a["T"];
    assert!(t.fields.contains_key("deleted_at"));
    assert_eq!(t.fields["title"], FieldValue::Str("edited by B".into()));
    assert!(t
        .description
        .as_deref()
        .unwrap()
        .starts_with("B wrote this. "));
}

#[test]
fn concurrent_appends_can_share_a_rank_and_still_converge() {
    let mut p = Pair::<AutomergeReplica>::new();
    p.seed(&[create("P", None, "project")]);
    p.a.apply(
        &create("A1", Some("P"), "a"),
        Some(&meta("alice", "desktop", "create_item", 1)),
    )
    .unwrap();
    p.b.apply(
        &create("B1", Some("P"), "b"),
        Some(&meta("bob", "desktop", "create_item", 2)),
    )
    .unwrap();
    p.exchange();
    let (a, b) = p.views();
    assert_eq!(digest(&a), digest(&b));
    assert_ne!(a["A1"].index, a["B1"].index);
    let rank = |r: &AutomergeReplica, id: &str| {
        let obj = r.item_obj(id).unwrap();
        r.doc_ref()
            .get(&obj, "rank")
            .unwrap()
            .unwrap()
            .0
            .into_string()
            .unwrap()
            .to_string()
    };
    assert_eq!(
        rank(&p.a, "A1"),
        rank(&p.b, "B1"),
        "both peers computed the same rank for the first child of P"
    );
}

#[test]
fn list_based_move_emulation_duplicates_the_node() {
    // The alternative to parent + rank fields: children lists with delete + re-insert.
    let mut base = AutoCommit::new();
    for e in ["E1", "E2", "E3"] {
        base.put_object(ROOT, e, ObjType::List).unwrap();
    }
    let e1 = base.get(ROOT, "E1").unwrap().unwrap().1;
    base.insert(&e1, 0, "T").unwrap();
    let mut a = base.fork();
    let mut b = base.fork();
    for (doc, target) in [(&mut a, "E2"), (&mut b, "E3")] {
        let from = doc.get(ROOT, "E1").unwrap().unwrap().1;
        doc.delete(&from, 0).unwrap();
        let to = doc.get(ROOT, target).unwrap().unwrap().1;
        doc.insert(&to, 0, "T").unwrap();
    }
    a.merge(&mut b).unwrap();
    let count = |doc: &AutoCommit, list: &str| doc.length(&doc.get(ROOT, list).unwrap().unwrap().1);
    assert_eq!(
        (count(&a, "E1"), count(&a, "E2"), count(&a, "E3")),
        (0, 1, 1),
        "T is now in two lists"
    );
}

#[test]
fn attribution_is_readable_per_field_write() {
    let a = attribution::<AutomergeReplica>();
    let by: Vec<(&str, &str)> = a
        .status_history
        .iter()
        .map(|c| {
            c.meta
                .as_ref()
                .map(|m| (m.author.as_str(), m.client.as_str()))
                .unwrap()
        })
        .collect();
    assert_eq!(
        by,
        [
            ("alice", "desktop"),
            ("agent:claude", "mcp"),
            ("alice", "desktop")
        ]
    );
    let ts: Vec<i64> = a
        .status_history
        .iter()
        .map(|c| c.meta.as_ref().unwrap().ts_ms)
        .collect();
    assert!(ts[0] < ts[1] && ts[1] < ts[2], "{ts:?}");
    assert_eq!(a.priority_history.len(), 1);
    assert_eq!(a.after_reload.len(), a.status_history.len());
    assert_eq!(a.after_reload[1].meta.as_ref().unwrap().client, "mcp");
}

#[test]
fn native_authors_open_a_new_actor_on_every_switch() {
    let mut doc = AutoCommit::new();
    let human = automerge::Author::from("alice".as_bytes());
    let agent = automerge::Author::from("agent:claude".as_bytes());
    let mut actors = std::collections::BTreeSet::new();
    for i in 0..6 {
        doc.set_author(Some(if i % 2 == 0 {
            human.clone().into_owned()
        } else {
            agent.clone().into_owned()
        }));
        doc.put(ROOT, "k", i as i64).unwrap();
        doc.commit();
        actors.insert(doc.get_actor().clone());
    }
    assert_eq!(actors.len(), 6, "each author switch allocates a fresh actor (set_author documents a TODO to re-use old ones)");
}

#[test]
fn truncated_and_bit_flipped_update_blobs_return_errors_and_never_panic() {
    let c = corrupt_update_blobs::<AutomergeReplica>();
    eprintln!("automerge update blobs: {c:?}");
    // Update blobs are bare concatenations of change chunks: a cut exactly between two chunks is a
    // well-formed shorter blob (4 changes in the blob, so 3 interior boundaries). Everything else is rejected.
    assert_eq!(c.panicked, 0);
    assert_eq!(c.rejected, c.tried - 3, "{c:?}");
    assert_eq!(c.accepted_partial, 3, "{c:?}");
    assert!(
        c.accepted_examples
            .iter()
            .all(|e| e.starts_with("truncated to ")),
        "{c:?}"
    );
    assert_eq!(c.rejected_but_changed, 0);
}

#[test]
fn truncated_and_bit_flipped_snapshots_return_errors_and_never_panic() {
    let c = corrupt_snapshots::<AutomergeReplica>();
    eprintln!("automerge snapshots: {c:?}");
    assert!(c.all_rejected(), "{c:?}");
}

#[test]
fn a_generated_history_converges_on_every_peer() {
    let plan = generate(&Scale::small(), 3);
    let (replicas, stats) = build_history::<AutomergeReplica>(&plan, true).unwrap();
    assert_eq!(replicas.len(), 3);
    assert_eq!(stats.commands, plan.stats.commands);
}

#[test]
fn plain_load_incremental_silently_accepts_damaged_blobs() {
    let c = corrupt_update_blobs_with::<AutomergeReplica>(|r, bytes| r.import_unchecked(bytes));
    eprintln!("automerge plain load_incremental: {c:?}");
    assert_eq!(c.panicked, 0, "no panic");
    assert_eq!(
        c.rejected, 0,
        "but also no error: damaged chunks are skipped and Ok is returned"
    );
    assert!(c.accepted_ignored + c.accepted_partial > 0, "{c:?}");
}
