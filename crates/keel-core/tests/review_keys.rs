//! A key under another prefix than its project's, as the invariant checker reports it: on its
//! own, with no duplicate key and no counter behind, and no more once normalization has rewritten
//! the key.

mod common;

use keel_core::normalize::check_invariants;
use keel_core::{Core, NodeKind, SeededIdSource, Violation};
use keel_domain::{Handling, IdSourceExt};
use keel_store::{PeerPolicy, Store};

use crate::common::{TempDir, author, config, create, create_project, item, make, project_id};

#[test]
fn a_stale_prefix_is_reported_without_a_duplicate_key_or_a_counter_behind() {
    let tmp = TempDir::new();
    let dir = tmp.path("ws");
    let mut base = create(&dir);
    base.execute(&author(1), create_project("Keel", "KEEL"))
        .unwrap();
    let keel = project_id(&base, "KEEL");
    let task = make(&mut base, NodeKind::Task, keel, "Task");
    let mut stale = item(&base, task);
    let before = stale.key.clone();
    drop(base);

    // A merge is the only way to this state: the item was created under a prefix its project
    // has since left.
    stale.key = "OLD-1".parse().unwrap();
    let (mut store, _) = Store::open(&dir, &PeerPolicy::new(author(1))).unwrap();
    let meta = keel_domain::CommitMeta::new(
        SeededIdSource::new(900).next_id(),
        author(1),
        "foreign",
        keel_core::Timestamp::from_millis(5),
    );
    store
        .command(&meta, |doc| doc.put_node_fields(&stale))
        .unwrap();
    assert_eq!(
        check_invariants(store.doc()).unwrap(),
        [Violation::StaleKeyPrefix {
            item: task,
            key: "OLD-1".parse().unwrap(),
            prefix: "KEEL".parse().unwrap(),
        }]
    );
    assert_eq!(
        check_invariants(store.doc()).unwrap()[0].handling(),
        Handling::Repaired
    );
    drop(store);

    // Opening the workspace rewrites the key, and the violation is gone.
    let core = Core::open(&dir, config(1, 5)).unwrap();
    assert_eq!(core.check_invariants().unwrap(), []);
    assert_eq!(item(&core, task).key, before);
}
