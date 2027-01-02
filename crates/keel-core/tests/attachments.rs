//! Attachments: storing content, `AddAttachment` and `RemoveAttachment`, reading what a node
//! holds, and what a merge, a backup and a restore do with them. Every test works in temporary
//! directories it creates and removes.

mod common;

mod attachments {
    use std::fs::{self, File};
    use std::io::Read as _;
    use std::path::{Path, PathBuf};

    use keel_core::{
        AttachmentContent, AttachmentRef, BackupOptions, Command, Core, HistoryEntity, KeelError,
        MAX_ATTACHMENT_BYTES, NodeId, NodeKind, Page, Query, QueryResult, RestoreOptions,
        Sha256Hex, ValidationError, resolve_attachment, restore,
    };
    use keel_store::test_support::Migration;
    use keel_store::{CURRENT_SCHEMA_VERSION, PeerPolicy, Store};

    use crate::common::{
        TempDir, ahead_of_this_build, assert_commits, author, config, copy_dir, create,
        create_project, get_item, item, make, project, project_id,
    };

    /// SHA-256 of `abc`.
    const ABC: &str = "ba7816bf8f01cfea414140de5dae2223b00361a396177a9cb410ff61f20015ad";

    /// A workspace with the project KEEL and one task in it.
    struct Fixture {
        dir: PathBuf,
        core: Core,
        keel: NodeId,
        task: NodeId,
        /// Last, so that it is removed after the core has closed its files.
        tmp: TempDir,
    }

    fn fixture() -> Fixture {
        let tmp = TempDir::new();
        let dir = tmp.path("ws");
        let mut core = create(&dir);
        run(&mut core, create_project("Keel", "KEEL"));
        let keel = project_id(&core, "KEEL");
        let task = make(&mut core, NodeKind::Task, keel, "Draft");
        Fixture {
            dir,
            core,
            keel,
            task,
            tmp,
        }
    }

    fn run(core: &mut Core, command: Command) -> keel_core::Executed {
        let author = core.author();
        core.execute(&author, command).unwrap()
    }

    fn file(tmp: &TempDir, name: &str, content: &[u8]) -> PathBuf {
        let path = tmp.path(name);
        fs::write(&path, content).unwrap();
        path
    }

    /// Stores `content` as the file `name` and returns the command that attaches it to `node`.
    fn stored(core: &mut Core, tmp: &TempDir, node: NodeId, name: &str, content: &[u8]) -> Command {
        let blob = core.store_blob(&file(tmp, name, content)).unwrap();
        Command::AddAttachment {
            node,
            sha256: blob.sha256,
            file_name: blob.file_name,
            media_type: blob.media_type,
        }
    }

    fn sha_of(command: &Command) -> Sha256Hex {
        match command {
            Command::AddAttachment { sha256, .. } | Command::RemoveAttachment { sha256, .. } => {
                sha256.clone()
            }
            other => panic!("not an attachment command: {other:?}"),
        }
    }

    fn add(node: NodeId, sha256: &Sha256Hex, file_name: &str) -> Command {
        Command::AddAttachment {
            node,
            sha256: sha256.clone(),
            file_name: file_name.to_owned(),
            media_type: "text/plain".to_owned(),
        }
    }

    fn names(core: &Core, node: NodeId) -> Vec<String> {
        item(core, node)
            .attachments
            .into_iter()
            .map(|held| held.file_name)
            .collect()
    }

    fn content(core: &Core, sha256: &Sha256Hex) -> Option<Vec<u8>> {
        match core.open_attachment(sha256).unwrap() {
            AttachmentContent::Present(mut file) => {
                let mut bytes = Vec::new();
                file.read_to_end(&mut bytes).unwrap();
                Some(bytes)
            }
            AttachmentContent::Missing => None,
        }
    }

    fn blob_path(dir: &Path, sha256: &str) -> PathBuf {
        dir.join("attachments")
            .join("sha256")
            .join(&sha256[..2])
            .join(&sha256[2..])
    }

    /// A blob of `size` zero bytes placed in the store under `digit` repeated, without its
    /// content being written byte by byte.
    fn placed(dir: &Path, digit: char, size: u64) -> Sha256Hex {
        let sha256 = digit.to_string().repeat(64);
        let path = blob_path(dir, &sha256);
        fs::create_dir_all(path.parent().unwrap()).unwrap();
        File::create(path).unwrap().set_len(size).unwrap();
        sha256.parse().unwrap()
    }

    fn refused(core: &mut Core, command: Command) -> ValidationError {
        let before = core.version().unwrap();
        let author = core.author();
        let error = core.execute(&author, command).unwrap_err();
        assert_eq!(core.version().unwrap(), before, "a refusal wrote something");
        match error {
            KeelError::Validation(error) => error,
            other => panic!("not a validation error: {other:?}"),
        }
    }

    #[test]
    fn adding_and_removing_are_one_commit_each_and_undo_each_other() {
        let Fixture {
            tmp,
            dir,
            mut core,
            task,
            ..
        } = fixture();
        let attach = stored(&mut core, &tmp, task, "spec.txt", b"abc");
        let sha256 = sha_of(&attach);
        assert_eq!(sha256.as_str(), ABC);
        assert_eq!(
            names(&core, task),
            [""; 0],
            "storing alone attaches nothing"
        );
        let edited = item(&core, task).audit.updated_at;

        let added = run(&mut core, attach);

        let held = item(&core, task).attachments;
        let [only] = held.as_slice() else {
            panic!("not one attachment: {held:?}")
        };
        assert_eq!(
            (only.file_name.as_str(), only.size, only.media_type.as_str()),
            ("spec.txt", 3, "text/plain")
        );
        assert_eq!(only.added_by, author(1).person);
        assert_eq!(item(&core, task).audit.updated_at, only.added_at);
        assert!(only.added_at > edited);
        assert_eq!(content(&core, &sha256), Some(b"abc".to_vec()));
        assert_eq!(
            added.inverse,
            Some(Command::RemoveAttachment {
                node: task,
                sha256: sha256.clone()
            })
        );

        let undone = run(&mut core, added.inverse.clone().unwrap());
        assert_eq!(names(&core, task), [""; 0]);
        assert_eq!(
            content(&core, &sha256),
            Some(b"abc".to_vec()),
            "the blob stays"
        );
        assert_eq!(undone.inverse, Some(add(task, &sha256, "spec.txt")));
        let redone = run(&mut core, undone.inverse.clone().unwrap());
        assert_eq!(names(&core, task), ["spec.txt"]);

        drop(core);
        assert_commits(
            &dir,
            author(3),
            &[
                (&added, "add_attachment", author(1)),
                (&undone, "remove_attachment", author(1)),
                (&redone, "add_attachment", author(1)),
            ],
        );
    }

    #[test]
    fn a_project_takes_attachments_too() {
        let Fixture {
            tmp,
            mut core,
            keel,
            ..
        } = fixture();
        let attach = stored(&mut core, &tmp, keel, "plan.md", b"plan");

        let added = run(&mut core, attach);

        let held = project(&core, keel).unwrap().attachments;
        assert_eq!(held.len(), 1);
        assert_eq!(held[0].media_type, "text/markdown");
        run(&mut core, added.inverse.unwrap());
        assert_eq!(project(&core, keel).unwrap().attachments, []);

        run(&mut core, Command::DeleteProject { id: keel });
        let attach = stored(&mut core, &tmp, keel, "plan.md", b"plan");
        assert!(matches!(
            refused(&mut core, attach),
            ValidationError::EntityDeleted {
                entity: "project",
                ..
            }
        ));
    }

    #[test]
    fn content_a_node_has_is_not_attached_twice() {
        let Fixture {
            tmp,
            mut core,
            task,
            ..
        } = fixture();
        let attach = stored(&mut core, &tmp, task, "spec.txt", b"abc");
        let sha256 = sha_of(&attach);
        run(&mut core, attach.clone());
        let before = item(&core, task);

        for again in [attach, add(task, &sha256, "other-name.txt")] {
            let done = run(&mut core, again);
            assert_eq!(done.change, None);
            assert_eq!(done.inverse, None);
        }
        assert_eq!(item(&core, task), before);

        // Removing content the node does not have changes nothing either.
        let other: Sha256Hex = "0".repeat(64).parse().unwrap();
        let done = run(
            &mut core,
            Command::RemoveAttachment {
                node: task,
                sha256: other,
            },
        );
        assert_eq!(done.change, None);
    }

    #[test]
    fn the_node_the_name_the_blob_and_the_size_are_checked() {
        let Fixture {
            tmp,
            dir,
            mut core,
            task,
            ..
        } = fixture();
        let sha256 = sha_of(&stored(&mut core, &tmp, task, "spec.txt", b"abc"));

        for name in ["", "   ", "a/b.txt", "a\\b.txt", "/", "..\\up"] {
            assert_eq!(
                refused(&mut core, add(task, &sha256, name)),
                ValidationError::AttachmentName(name.to_owned())
            );
        }
        let unknown: Sha256Hex = "1".repeat(64).parse().unwrap();
        assert_eq!(
            refused(&mut core, add(task, &unknown, "gone.txt")),
            ValidationError::BlobNotStored(unknown)
        );
        let over = placed(&dir, '2', MAX_ATTACHMENT_BYTES + 1);
        assert_eq!(
            refused(&mut core, add(task, &over, "big.bin")),
            ValidationError::AttachmentTooLarge {
                limit: MAX_ATTACHMENT_BYTES
            }
        );
        let at_the_limit = placed(&dir, '3', MAX_ATTACHMENT_BYTES);
        run(&mut core, add(task, &at_the_limit, "exactly.bin"));
        assert_eq!(item(&core, task).attachments[0].size, MAX_ATTACHMENT_BYTES);

        let author = core.author();
        let missing: NodeId = "018f0000-0000-7000-8000-0000000000ff".parse().unwrap();
        for command in [
            add(missing, &sha256, "spec.txt"),
            Command::RemoveAttachment {
                node: missing,
                sha256: sha256.clone(),
            },
        ] {
            assert!(matches!(
                core.execute(&author, command),
                Err(KeelError::NotFound { .. })
            ));
        }
        run(&mut core, Command::DeleteItem { id: task });
        for command in [
            add(task, &sha256, "spec.txt"),
            Command::RemoveAttachment {
                node: task,
                sha256: at_the_limit,
            },
        ] {
            assert!(matches!(
                refused(&mut core, command),
                ValidationError::EntityDeleted { entity: "item", .. }
            ));
        }
    }

    #[test]
    fn a_file_that_cannot_be_an_attachment_is_not_stored() {
        let Fixture {
            tmp, dir, mut core, ..
        } = fixture();
        let big = tmp.path("big.bin");
        File::create(&big)
            .unwrap()
            .set_len(MAX_ATTACHMENT_BYTES + 1)
            .unwrap();

        assert_eq!(
            core.store_blob(&big),
            Err(KeelError::Validation(ValidationError::AttachmentTooLarge {
                limit: MAX_ATTACHMENT_BYTES
            }))
        );
        assert!(matches!(
            core.store_blob(&tmp.path("nothing.txt")),
            Err(KeelError::Storage(_))
        ));
        assert_eq!(fs::read_dir(dir.join("attachments")).unwrap().count(), 0);
    }

    #[test]
    fn a_read_only_workspace_stores_no_blob() {
        static TO_NEXT: &[Migration] = &[Migration {
            from: CURRENT_SCHEMA_VERSION,
            to: CURRENT_SCHEMA_VERSION + 1,
            name: "test-next-schema",
            apply: |_, _| Ok(()),
        }];
        let Fixture { tmp, dir, core, .. } = fixture();
        drop(core);
        Store::open_with_registry(
            &dir,
            &PeerPolicy::new(author(3)),
            &ahead_of_this_build(TO_NEXT),
            &keel_domain::SystemClock,
        )
        .unwrap();
        let mut core = Core::open(&dir, config(2, 900)).unwrap();

        let refused = core.store_blob(&file(&tmp, "spec.txt", b"abc"));

        assert!(
            matches!(refused, Err(KeelError::ReadOnly { .. })),
            "{refused:?}"
        );
        assert_eq!(fs::read_dir(dir.join("attachments")).unwrap().count(), 0);
    }

    #[test]
    fn a_stop_between_the_blob_and_the_command_leaves_no_reference() {
        let Fixture {
            tmp,
            dir,
            mut core,
            task,
            ..
        } = fixture();
        let attach = stored(&mut core, &tmp, task, "spec.txt", b"abc");
        // The command's record never reaches the log.
        core.fail_next_command_append(false);
        let author = core.author();
        assert!(core.execute(&author, attach).is_err());
        drop(core);

        let core = Core::open(&dir, config(2, 900)).unwrap();

        assert_eq!(names(&core, task), [""; 0]);
        assert_eq!(fs::read(blob_path(&dir, ABC)).unwrap(), b"abc");
    }

    #[test]
    fn missing_content_is_a_state_of_its_own_and_the_item_still_reads() {
        let Fixture {
            tmp,
            dir,
            mut core,
            task,
            ..
        } = fixture();
        let attach = stored(&mut core, &tmp, task, "spec.txt", b"abc");
        let sha256 = sha_of(&attach);
        run(&mut core, attach);

        fs::remove_file(blob_path(&dir, ABC)).unwrap();

        assert_eq!(content(&core, &sha256), None);
        let detail = get_item(&core, task, false).unwrap();
        assert_eq!(detail.node.attachments.len(), 1);
        // It can be taken off; no undo is offered, since it would be refused.
        let done = run(&mut core, Command::RemoveAttachment { node: task, sha256 });
        assert!(done.change.is_some());
        assert_eq!(done.inverse, None);
        assert_eq!(names(&core, task), [""; 0]);
    }

    #[test]
    fn a_batch_of_attachment_commands_is_undone_by_its_inverse() {
        let Fixture {
            tmp,
            mut core,
            task,
            ..
        } = fixture();
        let first = stored(&mut core, &tmp, task, "a.txt", b"a");
        let second = stored(&mut core, &tmp, task, "b.txt", b"b");
        run(&mut core, first.clone());

        let done = run(
            &mut core,
            Command::Batch {
                commands: vec![
                    second,
                    Command::RemoveAttachment {
                        node: task,
                        sha256: sha_of(&first),
                    },
                ],
            },
        );
        assert_eq!(names(&core, task), ["b.txt"]);

        run(&mut core, done.inverse.unwrap());
        assert_eq!(names(&core, task), ["a.txt"]);
    }

    #[test]
    fn history_shows_an_attachment_added_and_removed() {
        let Fixture {
            tmp,
            mut core,
            task,
            keel,
            ..
        } = fixture();
        for name in ["a.txt", "b.txt", "c.txt"] {
            let attach = stored(&mut core, &tmp, task, name, name.as_bytes());
            run(&mut core, attach);
        }
        // The one in the middle: only it counts as removed.
        let middle = item(&core, task).attachments[1].sha256.clone();
        run(
            &mut core,
            Command::RemoveAttachment {
                node: task,
                sha256: middle,
            },
        );
        let on_project = stored(&mut core, &tmp, keel, "p.txt", b"p");
        run(&mut core, on_project);

        let entries = |id| {
            let query = Query::History {
                entity: HistoryEntity::Node(id),
                page: Page::default(),
            };
            let QueryResult::History(page) = core.query(&query).unwrap() else {
                panic!("not history")
            };
            page.entries
                .into_iter()
                .filter(|entry| entry.command.ends_with("_attachment"))
                .map(|entry| {
                    let [change] = entry.changes.as_slice() else {
                        panic!("not one change: {:?}", entry.changes)
                    };
                    let delta = change.delta.expect("a size change");
                    (
                        entry.command,
                        change.field.clone(),
                        delta.added,
                        delta.removed,
                    )
                })
                .collect::<Vec<_>>()
        };
        let change = |command: &str, added, removed| {
            (command.to_owned(), "attachments".to_owned(), added, removed)
        };
        assert_eq!(
            entries(task),
            [
                change("remove_attachment", 0, 1),
                change("add_attachment", 1, 0),
                change("add_attachment", 1, 0),
                change("add_attachment", 1, 0),
            ]
        );
        assert_eq!(entries(keel), [change("add_attachment", 1, 0)]);
    }

    /// Two replicas of the workspace of a [`fixture`], `a` as person 1 and `b` as person 2.
    fn replicas(made: Fixture) -> (TempDir, Core, Core, NodeId) {
        let Fixture {
            tmp,
            dir,
            core,
            task,
            ..
        } = made;
        drop(core);
        let other = tmp.path("other");
        copy_dir(&dir, &other);
        let a = Core::open(&dir, config(1, 11)).unwrap();
        let b = Core::open(&other, config(2, 22)).unwrap();
        (tmp, a, b, task)
    }

    fn exchange(a: &mut Core, b: &mut Core) {
        let for_b = a.export_updates_since(&b.version().unwrap()).unwrap();
        let for_a = b.export_updates_since(&a.version().unwrap()).unwrap();
        b.import_updates(&for_b).unwrap();
        a.import_updates(&for_a).unwrap();
        assert_eq!(a.canonical_export().unwrap(), b.canonical_export().unwrap());
    }

    #[test]
    fn one_content_added_on_two_replicas_reads_as_one_attachment() {
        let (tmp, mut a, mut b, task) = replicas(fixture());
        let first = stored(&mut a, &tmp, task, "first.txt", b"abc");
        run(&mut a, first);
        let second = stored(&mut b, &tmp, task, "second.txt", b"abc");
        run(&mut b, second);

        exchange(&mut a, &mut b);

        // Both replicas' clocks step alike, so the person decides: person 1's.
        for core in [&a, &b] {
            assert_eq!(names(core, task), ["first.txt"]);
            assert_eq!(core.check_invariants().unwrap(), []);
        }
        let done = run(
            &mut a,
            Command::RemoveAttachment {
                node: task,
                sha256: ABC.parse().unwrap(),
            },
        );
        assert!(done.change.is_some());
        exchange(&mut a, &mut b);
        for core in [&a, &b] {
            assert_eq!(names(core, task), [""; 0]);
        }
    }

    #[test]
    fn attachments_removed_on_two_replicas_both_stay_removed() {
        let mut made = fixture();
        let mut held = Vec::new();
        for name in ["a.txt", "b.txt", "c.txt"] {
            let attach = stored(&mut made.core, &made.tmp, made.task, name, name.as_bytes());
            held.push(sha_of(&attach));
            run(&mut made.core, attach);
        }
        let (_tmp, mut a, mut b, task) = replicas(made);
        for (core, sha256) in [(&mut a, &held[0]), (&mut b, &held[1])] {
            run(
                core,
                Command::RemoveAttachment {
                    node: task,
                    sha256: sha256.clone(),
                },
            );
        }

        exchange(&mut a, &mut b);

        for core in [&a, &b] {
            assert_eq!(names(core, task), ["c.txt"]);
        }
    }

    #[test]
    fn a_restored_backup_keeps_an_attachment_readable() {
        let Fixture {
            tmp,
            mut core,
            task,
            ..
        } = fixture();
        let attach = stored(&mut core, &tmp, task, "spec.txt", b"abc");
        let sha256 = sha_of(&attach);
        run(&mut core, attach);
        let backup = tmp.path("home.keelbackup");
        let report = core.backup(&backup, BackupOptions::default()).unwrap();
        assert_eq!(report.mismatched_attachments, [""; 0]);
        drop(core);

        let restored = restore(&tmp.path("target"), &backup, RestoreOptions::default()).unwrap();

        assert_eq!(restored.attachments, 1);
        let core = Core::open(&restored.dir, config(2, 900)).unwrap();
        assert_eq!(names(&core, task), ["spec.txt"]);
        assert_eq!(content(&core, &sha256), Some(b"abc".to_vec()));
    }

    #[test]
    fn an_attachment_is_named_by_its_file_name_or_its_digest() {
        let Fixture {
            tmp,
            mut core,
            task,
            ..
        } = fixture();
        let mut held = Vec::new();
        for (name, content) in [("Spec.txt", "one"), ("notes.txt", "two")] {
            let attach = stored(&mut core, &tmp, task, name, content.as_bytes());
            held.push(sha_of(&attach));
            run(&mut core, attach);
        }
        let other = sha_of(&stored(&mut core, &tmp, task, "three", b"three"));
        run(&mut core, add(task, &other, "notes.txt"));
        let node = item(&core, task);
        let found =
            |text: &str| resolve_attachment(&node, text).map(|held: AttachmentRef| held.sha256);

        assert_eq!(found(" spec.TXT "), Ok(held[0].clone()));
        assert_eq!(found(held[1].as_str()), Ok(held[1].clone()));
        assert_eq!(found(&other.as_str().to_uppercase()), Ok(other.clone()));
        match found("notes.txt") {
            Err(KeelError::Validation(ValidationError::Ambiguous { candidates, .. })) => {
                let ids: Vec<&str> = candidates.shown.iter().map(|c| c.id.as_str()).collect();
                assert_eq!(ids, [held[1].as_str(), other.as_str()]);
            }
            other => panic!("not ambiguous: {other:?}"),
        }
        for nothing in ["", "missing.txt"] {
            assert!(matches!(
                found(nothing),
                Err(KeelError::Validation(ValidationError::NoMatch { .. }))
            ));
        }
    }
}
