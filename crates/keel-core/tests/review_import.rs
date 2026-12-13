//! What an import that took in nothing does.
//!
//! Every test works in temporary directories it creates and removes.

mod common;

mod review_import {
    use keel_core::normalize::MAX_PASSES;
    use keel_core::{Core, NodeId, NodeKind};

    use crate::common::{
        TempDir, author, config, copy_dir, create, create_item, create_project, item, project_id,
    };

    /// Two replicas of a workspace with the project `KEEL`, each of which created one task
    /// there, so that both tasks hold the key `KEEL-1`.
    struct Replicas {
        _tmp: TempDir,
        a: Core,
        b: Core,
        from_a: NodeId,
        from_b: NodeId,
    }

    fn replicas() -> Replicas {
        let tmp = TempDir::new();
        let a_dir = tmp.path("a");
        let mut base = create(&a_dir);
        base.execute(&author(1), create_project("Keel", "KEEL"))
            .unwrap();
        let keel = project_id(&base, "KEEL");
        drop(base);
        let b_dir = tmp.path("b");
        copy_dir(&a_dir, &b_dir);
        let mut a = Core::open(&a_dir, config(1, 11)).unwrap();
        let mut b = Core::open(&b_dir, config(2, 22)).unwrap();
        let make = |core: &mut Core, person: u32, title: &str| {
            let done = core
                .execute(
                    &crate::common::author(person),
                    create_item(NodeKind::Task, keel, title),
                )
                .unwrap();
            crate::common::created_item(&done)
        };
        let from_a = make(&mut a, 1, "From A");
        let from_b = make(&mut b, 2, "From B");
        Replicas {
            _tmp: tmp,
            a,
            b,
            from_a,
            from_b,
        }
    }

    fn keys(r: &Replicas) -> [String; 2] {
        [r.from_a, r.from_b].map(|id| item(&r.a, id).key.to_string())
    }

    #[test]
    fn an_import_that_took_in_nothing_settles_a_normalization_that_stopped_short() {
        let mut r = replicas();
        let blob = r.b.export_updates_since(&r.a.version().unwrap()).unwrap();

        // The repair that follows the import fails, so the document keeps the clash.
        r.a.fail_next_repair(0, 1, MAX_PASSES);
        let first = r.a.import_updates(&blob).unwrap();
        assert!(first.changed);
        assert!(!first.normalized.settled);
        assert!(!r.a.normalization().settled);
        assert_eq!(keys(&r)[0], keys(&r)[1]);

        // The same blob again brings nothing, and still repairs.
        let events = r.a.subscribe();
        let replay = r.a.import_updates(&blob).unwrap();
        assert!(!replay.changed);
        assert!(replay.normalized.settled, "{:?}", replay.normalized);
        assert!(r.a.normalization().settled);
        let [one, two] = keys(&r);
        assert_ne!(one, two);

        // Only what committed is announced: the repairs, and no event for the import.
        let mut announced = 0;
        while let Some(event) = events.try_recv() {
            assert!(event.command_id.is_some(), "{event:?}");
            announced += 1;
        }
        assert_eq!(announced, replay.normalized.commits);
        assert!(announced > 0);
    }

    #[test]
    fn an_import_that_took_in_nothing_leaves_a_settled_normalization_alone() {
        let mut r = replicas();
        let blob = r.b.export_updates_since(&r.a.version().unwrap()).unwrap();
        let first = r.a.import_updates(&blob).unwrap();
        assert!(first.normalized.settled);
        let version = r.a.version().unwrap();
        let events = r.a.subscribe();

        let replay = r.a.import_updates(&blob).unwrap();
        assert!(!replay.changed);
        assert_eq!(replay.normalized.passes, 0);
        assert_eq!(r.a.version().unwrap(), version);
        assert!(r.a.normalization().settled);
        assert!(events.try_recv().is_none());
    }
}
