use keel_crdt_spike::fixture::{generate, Scale};
use keel_crdt_spike::loro_impl::LoroReplica;
use keel_crdt_spike::model::*;
use keel_crdt_spike::replica::{build_history, Replica};
use keel_crdt_spike::scenarios::*;
use loro::{CommitOptions, LoroDoc};

#[test]
fn same_node_moved_to_two_parents_converges_without_duplicates_or_lost_edits() {
    let (a, b) = same_node_two_parents::<LoroReplica>();
    assert_eq!(digest(&a), digest(&b), "replicas converge");
    assert_eq!(a.len(), 5, "no node duplicated or lost");
    let t = &a["T"];
    assert!(
        matches!(t.parent.as_deref(), Some("E2") | Some("E3")),
        "parent is one of the two targets: {:?}",
        t.parent
    );
    assert_eq!(
        a.values()
            .filter(|i| i.fields.get("id") == Some(&FieldValue::Str("T".into())))
            .count(),
        1
    );
    assert_eq!(
        t.fields["title"],
        FieldValue::Str("renamed by A".into()),
        "A's field edit kept"
    );
    assert_eq!(
        t.fields["status"],
        FieldValue::Str("done".into()),
        "B's field edit kept"
    );
    assert!(!has_cycle(&a));
}

#[test]
fn a_under_b_versus_b_under_a_never_forms_a_cycle() {
    let (a, b) = swap_parents::<LoroReplica>();
    assert_eq!(digest(&a), digest(&b), "replicas converge");
    assert_eq!(a.len(), 3);
    assert!(!has_cycle(&a), "one of the two moves is ineffective");
    let x_under_y = a["X"].parent.as_deref() == Some("Y");
    let y_under_x = a["Y"].parent.as_deref() == Some("X");
    assert!(
        x_under_y ^ y_under_x,
        "exactly one move wins: X under Y = {x_under_y}, Y under X = {y_under_x}"
    );
}

#[test]
fn delete_versus_edit_keeps_the_edit_and_the_tombstone() {
    let (a, b) = delete_vs_edit::<LoroReplica>();
    assert_eq!(digest(&a), digest(&b));
    let t = &a["T"];
    assert!(t.fields.contains_key("deleted_at"), "tombstone kept");
    assert_eq!(
        t.fields["title"],
        FieldValue::Str("edited by B".into()),
        "concurrent edit kept"
    );
    assert!(
        t.description
            .as_deref()
            .unwrap()
            .starts_with("B wrote this. "),
        "concurrent description edit kept"
    );
}

#[test]
fn native_tree_delete_versus_edit_keeps_the_edit_in_the_deleted_node() {
    let mut p = Pair::<LoroReplica>::new();
    seed_tree(&mut p);
    p.a.hard_delete("T", Some(&meta("alice", "desktop", "delete_item", 1)))
        .unwrap();
    p.b.apply(
        &set("T", "title", "edited by B"),
        Some(&meta("bob", "desktop", "set_fields", 2)),
    )
    .unwrap();
    p.b.apply(
        &create("C", Some("T"), "child created under T"),
        Some(&meta("bob", "desktop", "create_item", 3)),
    )
    .unwrap();
    p.exchange();
    let (a, b) = p.views();
    assert_eq!(digest(&a), digest(&b));
    assert!(!a.contains_key("T"), "deleted node is not visible");
    for r in [&mut p.a, &mut p.b] {
        let t = r.tree_id("T").unwrap();
        assert!(r.tree().is_node_deleted(&t).unwrap());
        let title = r.tree().get_meta(t).unwrap().get_deep_value();
        assert!(
            format!("{title:?}").contains("edited by B"),
            "edit survives inside the deleted node"
        );
        let c = r.tree_id("C").unwrap();
        assert!(
            r.tree().is_node_deleted(&c).unwrap(),
            "a child created under a deleted parent is hidden, not lost"
        );
        assert!(r.tree().contains(c));
    }
}

#[test]
fn identical_commit_messages_merge_into_one_change() {
    let same = LoroDoc::new();
    same.set_peer_id(1).unwrap();
    for i in 0..3 {
        same.get_map("m").insert("k", i).unwrap();
        same.commit_with(CommitOptions::new().commit_msg("set_fields").timestamp(10));
    }
    assert_eq!(same.len_changes(), 1, "same message, same peer: one Change");

    let distinct = LoroDoc::new();
    distinct.set_peer_id(1).unwrap();
    for i in 0..3 {
        distinct.get_map("m").insert("k", i).unwrap();
        distinct.commit_with(
            CommitOptions::new()
                .commit_msg(&format!("set_fields {i}"))
                .timestamp(10),
        );
    }
    assert_eq!(
        distinct.len_changes(),
        3,
        "a distinct message per command keeps one Change per command"
    );
}

#[test]
fn record_timestamp_is_not_persisted_and_timestamps_are_seconds() {
    let doc = LoroDoc::new();
    doc.set_peer_id(1).unwrap();
    doc.set_record_timestamp(true);
    doc.get_map("m").insert("k", 1).unwrap();
    doc.commit_with(
        CommitOptions::new()
            .commit_msg("a")
            .timestamp(1_760_000_000),
    );
    let snapshot = doc.export(loro::ExportMode::Snapshot).unwrap();

    let loaded = LoroDoc::from_snapshot(&snapshot).unwrap();
    loaded.set_peer_id(2).unwrap();
    loaded.get_map("m").insert("k", 2).unwrap();
    loaded.commit_with(CommitOptions::new().commit_msg("b"));
    let first = loaded.get_change(loro::ID::new(1, 0)).unwrap();
    assert_eq!(
        first.timestamp, 1_760_000_000,
        "explicit timestamp is persisted, in seconds"
    );
    let second = loaded.get_change(loro::ID::new(2, 0)).unwrap();
    assert_eq!(second.timestamp, 1_760_000_000, "a loaded doc records no wall-clock time: the new change just inherits the latest timestamp");

    loaded.set_record_timestamp(true);
    loaded.get_map("m").insert("k", 3).unwrap();
    loaded.commit_with(CommitOptions::new().commit_msg("c"));
    let now = std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .unwrap()
        .as_secs() as i64;
    let third = loaded.get_change(loro::ID::new(2, 1)).unwrap();
    assert!(
        (now - 10..=now + 10).contains(&third.timestamp),
        "after set_record_timestamp(true) the wall clock is used: {} vs {now}",
        third.timestamp
    );
}

#[test]
fn attribution_is_readable_per_field_write() {
    let a = attribution::<LoroReplica>();
    assert_attribution(&a);
}

fn assert_attribution(a: &Attribution) {
    // `create` wrote status first (seed), then the agent, then the human.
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
    assert!(
        ts[1] < ts[2] && ts[0] < ts[1],
        "millisecond timestamps are distinct and ordered: {ts:?}"
    );
    assert_eq!(
        a.status_history[1].value,
        Some(FieldValue::Str("in_progress".into()))
    );
    assert_eq!(
        a.status_history[2].value,
        Some(FieldValue::Str("done".into()))
    );
    assert_eq!(a.priority_history.len(), 1);
    assert_eq!(
        a.priority_history[0].meta.as_ref().unwrap().author,
        "agent:claude"
    );
    assert_eq!(
        a.after_reload.len(),
        a.status_history.len(),
        "history survives snapshot + load"
    );
    assert_eq!(a.after_reload[1].meta.as_ref().unwrap().client, "mcp");
}

#[test]
fn truncated_and_bit_flipped_update_blobs_return_errors_and_never_panic() {
    let c = corrupt_update_blobs::<LoroReplica>();
    eprintln!("loro update blobs: {c:?}");
    assert_no_silent_damage(&c);
}

#[test]
fn truncated_and_bit_flipped_snapshots_return_errors_and_never_panic() {
    let c = corrupt_snapshots::<LoroReplica>();
    eprintln!("loro snapshots: {c:?}");
    assert_no_silent_damage(&c);
}

#[test]
fn a_generated_history_converges_on_every_peer() {
    let plan = generate(&Scale::small(), 3);
    let (replicas, stats) = build_history::<LoroReplica>(&plan, true).unwrap();
    assert_eq!(replicas.len(), 3);
    assert_eq!(stats.commands, plan.stats.commands);
}

/// Loro's header holds a 16-byte checksum field (blob bytes 4..20) of which only the last 4 bytes
/// (`checksum[12..16]`, blob bytes 16..20) are verified for its current formats
/// (`verify_checksum` in loro-internal's encoding.rs), so a flip in blob bytes 4..16 is accepted -
/// and the resulting document equals the intact one.
fn assert_no_silent_damage(c: &Corruption) {
    assert_eq!(c.panicked, 0, "{c:?}");
    assert_eq!(
        c.accepted_ignored + c.accepted_partial,
        0,
        "damaged data never changes the result silently: {c:?}"
    );
    assert_eq!(c.rejected + c.accepted_intact, c.tried, "{c:?}");
    assert_eq!(
        c.rejected_but_changed, 0,
        "a rejected import leaves the document untouched: {c:?}"
    );
    assert!(
        c.accepted_intact <= 108,
        "only header bytes 4..16 may be flipped without notice: {c:?}"
    );
}

#[test]
fn fractional_index_setting_is_persisted_but_record_timestamp_is_not() {
    let doc = LoroDoc::new();
    doc.set_peer_id(1).unwrap();
    let tree = doc.get_tree("items");
    tree.enable_fractional_index(0);
    tree.create_at(None, 0).unwrap();
    doc.commit();
    let loaded = LoroDoc::from_snapshot(&doc.export(loro::ExportMode::Snapshot).unwrap()).unwrap();
    let before = loaded.get_tree("items").is_fractional_index_enabled();
    eprintln!("fractional index enabled after load, without re-enabling: {before}");
    assert!(before, "the fractional-index setting is stored in the snapshot (record_timestamp is not, see the test above)");
}
