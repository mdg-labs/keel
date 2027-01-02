//! The JSON form of the commands, queries and results that already had one before the types
//! gained their `specta::Type` derives (ADR-0008). Each fixture below was recorded from the
//! serialization of the crate as it was before those derives were added; a derive or a wire-type
//! attribute that changes a form fails here. The forms of the types that had none before
//! (`Executed`, `ChangeEvent`, `Version`, `KeelError`) are fixed at the end. The answers of
//! `Items`, `Search` and `ListChildren` (`items`) and of `GetItem` (`item_detail`) are the forms
//! of the pages with their shown fields and the match count, written when those answers got them.
//! The same holds for `ListViews`, `GetView` and their answers (`views`, `view`), recorded when
//! saved views were added, and for the view commands (`view_*`) and the view forms of
//! `ChangedEntity` and `HistoryEntity`, recorded when those commands were added. The `place` of
//! `CreateItem` and `MoveItem` (`item_create`, `item_create_first`, `item_move`,
//! `item_move_first`) was recorded when it replaced their `after`. `ListDependencies` and its
//! answer (`list_dependencies`, `dependencies`) were recorded when dependencies were added.

#![allow(clippy::too_many_lines)]

mod common;

use std::collections::{BTreeMap, BTreeSet};

use keel_core::{
    ChangedEntity, Command, CsvImportOptions, CustomOp, DateFilter, Direction, FieldType, Filter,
    HistoryEntity, HistoryPage, ItemDetail, ItemPage, ItemQuery, ItemRow, NewStatus, NodeId,
    NodeKind, Page, Patch, PersonKind, Place, Predicate, Priority, Query, QueryResult,
    SearchExcerpt, SearchMatch, SearchQuery, SortKey, SortSpec, StatusCategory, TextRange,
    Timestamp,
};
use serde::Serialize;
use serde::de::DeserializeOwned;
use serde_json::{Value, json};

use common::{TempDir, author, create, create_project};

fn id<T: std::str::FromStr>(n: u8) -> T
where
    T::Err: std::fmt::Debug,
{
    format!("018f0000-0000-7000-8000-0000000000{n:02x}")
        .parse()
        .unwrap()
}

fn commands() -> Vec<(&'static str, Command)> {
    let project: NodeId = id(1);
    vec![
        (
            "workspace",
            Command::RenameWorkspace {
                name: "Home".to_owned(),
            },
        ),
        (
            "person",
            Command::CreatePerson {
                kind: PersonKind::Agent,
                display_name: "Claude".to_owned(),
                email: None,
            },
        ),
        (
            "project",
            Command::CreateProject {
                name: "Alpha".to_owned(),
                key_prefix: "ALPHA".to_owned(),
                workflow: Some(id(2)),
            },
        ),
        (
            "project_key_prefix",
            Command::SetProjectKeyPrefix {
                project,
                key_prefix: "KEEL".to_owned(),
            },
        ),
        (
            "item_create",
            Command::CreateItem {
                kind: NodeKind::Task,
                parent: project,
                title: "First".to_owned(),
                place: Place::Last,
                status: Some(id(3)),
                assignees: BTreeSet::from([id(4)]),
                start_date: Some("2026-12-01".parse().unwrap()),
                due_date: None,
                priority: Some(Priority::High),
                fields: BTreeMap::from([(id(5), json!({"n": [1, 2.5, null, "x"]}))]),
            },
        ),
        (
            "item_create_first",
            Command::CreateItem {
                kind: NodeKind::Epic,
                parent: project,
                title: "Top".to_owned(),
                place: Place::First,
                status: None,
                assignees: BTreeSet::new(),
                start_date: None,
                due_date: None,
                priority: None,
                fields: BTreeMap::new(),
            },
        ),
        (
            "item_move",
            Command::MoveItem {
                id: id(6),
                new_parent: project,
                place: Place::After(id(7)),
            },
        ),
        (
            "item_move_first",
            Command::MoveItem {
                id: id(6),
                new_parent: project,
                place: Place::First,
            },
        ),
        (
            "item_update",
            Command::UpdateItem {
                id: id(6),
                title: Some("Renamed".to_owned()),
                start_date: Patch::Keep,
                due_date: Patch::Set("2026-12-31".parse().unwrap()),
                priority: Patch::Clear,
            },
        ),
        (
            "item_reorder",
            Command::ReorderItem {
                id: id(6),
                between: (Some(id(7)), None),
            },
        ),
        (
            "workflow_create",
            Command::CreateWorkflow {
                name: "Flow".to_owned(),
                statuses: vec![NewStatus {
                    name: "Open".to_owned(),
                    category: StatusCategory::InProgress,
                    color: "blue".to_owned(),
                }],
            },
        ),
        (
            "workflow_transitions",
            Command::SetTransitions {
                workflow: id(2),
                transitions: Some(vec![(id(3), id(8))]),
            },
        ),
        (
            "workflow_project",
            Command::SetProjectWorkflow {
                project,
                workflow: id(2),
                mapping: BTreeMap::from([(id(3), id(8))]),
            },
        ),
        (
            "field_create",
            Command::CreateField {
                name: "Estimate".to_owned(),
                field_type: FieldType::SingleSelect,
                options: vec!["S".to_owned(), "M".to_owned()],
            },
        ),
        (
            "field_value",
            Command::SetFieldValue {
                item: id(6),
                field: id(5),
                value: Some(json!(3.5)),
            },
        ),
        (
            "view_create",
            Command::CreateView {
                name: "Open work".to_owned(),
                kind: keel_core::ViewKind::Board,
                scope: keel_core::ViewScope::Project { project },
                filter: Filter::Predicate(Predicate::Status {
                    statuses: vec![id(3)],
                }),
                sort: vec![SortSpec {
                    key: SortKey::Custom { field: id(5) },
                    direction: Direction::Descending,
                }],
                group_by: Some(keel_core::GroupKey::Custom { field: id(5) }),
                columns: vec![keel_core::ColumnKey::DueDate],
            },
        ),
        (
            "view_rename",
            Command::RenameView {
                id: id(9),
                name: "Triage".to_owned(),
            },
        ),
        (
            "view_update",
            Command::UpdateView {
                id: id(9),
                filter: Patch::Set(Filter::Predicate(Predicate::NoPriority)),
                sort: Patch::Keep,
                group_by: Patch::Clear,
                columns: Patch::Set(vec![keel_core::ColumnKey::Title]),
            },
        ),
        (
            "view_reorder",
            Command::ReorderView {
                id: id(9),
                between: (Some(id(10)), None),
            },
        ),
        ("view_delete", Command::DeleteView { id: id(9) }),
        ("view_restore", Command::RestoreView { id: id(9) }),
        (
            "dependency_add",
            Command::AddDependency {
                from: id(6),
                to: id(10),
            },
        ),
        (
            "dependency_remove",
            Command::RemoveDependency {
                from: id(6),
                to: id(10),
            },
        ),
        (
            "attachment_add",
            Command::AddAttachment {
                node: id(6),
                sha256: "ab".repeat(32).parse().unwrap(),
                file_name: "spec.pdf".to_owned(),
                media_type: "application/pdf".to_owned(),
            },
        ),
        (
            "attachment_remove",
            Command::RemoveAttachment {
                node: id(6),
                sha256: "ab".repeat(32).parse().unwrap(),
            },
        ),
        (
            "batch",
            Command::Batch {
                commands: vec![
                    Command::DeleteItem { id: id(6) },
                    Command::RestoreItem { id: id(6) },
                ],
            },
        ),
    ]
}

fn queries() -> Vec<(&'static str, Query)> {
    let filter = Filter::And(vec![
        Filter::Predicate(Predicate::Parent {
            parent: Some(id(1)),
        }),
        Filter::Not(Box::new(Filter::Predicate(Predicate::NoPriority))),
    ]);
    vec![
        ("workspace", Query::Workspace),
        ("peers", Query::Peers),
        (
            "list_people",
            Query::ListPeople {
                include_deleted: true,
            },
        ),
        (
            "list_projects",
            Query::ListProjects {
                include_deleted: false,
            },
        ),
        (
            "list_workflows",
            Query::ListWorkflows {
                include_deleted: false,
            },
        ),
        (
            "list_fields",
            Query::ListFields {
                project: Some(id(1)),
                include_deleted: false,
            },
        ),
        ("get_project", Query::GetProject { id: id(1) }),
        (
            "list_views",
            Query::ListViews {
                scope: Some(id(1)),
                include_deleted: true,
            },
        ),
        ("get_view", Query::GetView { id: id(9) }),
        (
            "list_dependencies",
            Query::ListDependencies {
                project: id(1),
                include_deleted: true,
            },
        ),
        (
            "get_item",
            Query::GetItem {
                id: id(6),
                include_deleted: true,
            },
        ),
        (
            "item_by_key",
            Query::ItemByKey {
                key: "alpha-7".to_owned(),
                include_deleted: true,
            },
        ),
        (
            "list_children",
            Query::ListChildren {
                parent: id(1),
                include_deleted: false,
            },
        ),
        (
            "items",
            Query::Items(ItemQuery {
                filter: filter.clone(),
                sort: vec![SortSpec {
                    key: SortKey::Custom { field: id(5) },
                    direction: Direction::Descending,
                }],
                page: Page {
                    limit: 10,
                    offset: 20,
                },
                include_deleted: false,
            }),
        ),
        (
            "history",
            Query::History {
                entity: HistoryEntity::Node(id(6)),
                page: Page::default(),
            },
        ),
        (
            "activity",
            Query::Activity {
                since: Some(keel_core::Timestamp::from_millis(1_700_000_000_000)),
                page: Page::default(),
            },
        ),
        (
            "search",
            Query::Search(SearchQuery {
                text: "plan".to_owned(),
                filter,
                page: Page::default(),
                include_deleted: false,
            }),
        ),
        (
            "markers",
            Query::Markers {
                nodes: Some(vec![id(6)]),
            },
        ),
    ]
}

fn saved_view() -> keel_core::SavedView {
    keel_core::SavedView {
        id: id(9),
        name: "Open work".to_owned(),
        kind: keel_core::ViewKind::Board,
        scope: keel_core::ViewScope::Project { project: id(1) },
        filter: Filter::Predicate(Predicate::Status {
            statuses: vec![id(3)],
        }),
        sort: vec![SortSpec {
            key: SortKey::Custom { field: id(5) },
            direction: Direction::Descending,
        }],
        group_by: Some(keel_core::GroupKey::Custom { field: id(5) }),
        columns: vec![
            keel_core::ColumnKey::DueDate,
            keel_core::ColumnKey::Custom { field: id(5) },
        ],
        rank: keel_core::Rank::first(),
        audit: keel_core::Audit::created(
            keel_core::Timestamp::from_millis(1_700_000_000_000),
            id(4),
        ),
        tombstone: None,
    }
}

fn results() -> Vec<(&'static str, QueryResult)> {
    vec![
        ("workspace", QueryResult::Workspace(None)),
        ("projects", QueryResult::Projects(Vec::new())),
        ("project", QueryResult::Project(None)),
        ("item", QueryResult::Item(None)),
        (
            "item_detail",
            QueryResult::Item(Some(Box::new(ItemDetail {
                node: node(),
                parent: id(1),
                shown_status: Some(id(3)),
                project: id(1),
                description: "Text".to_owned(),
                unreadable_fields: vec![id(5)],
                version: "0a0b".to_owned(),
            }))),
        ),
        (
            "history",
            QueryResult::History(HistoryPage {
                entries: Vec::new(),
                total: 7,
            }),
        ),
        ("markers", QueryResult::Markers(Vec::new())),
        (
            "views",
            QueryResult::Views(keel_core::ViewList {
                views: vec![saved_view()],
                unreadable: vec![keel_core::UnreadableView {
                    id: id(10),
                    reason: "view 018f0000-0000-7000-8000-00000000000a is malformed: name: missing"
                        .to_owned(),
                }],
            }),
        ),
        ("view", QueryResult::View(Some(Box::new(saved_view())))),
        ("view_absent", QueryResult::View(None)),
        (
            "dependencies",
            QueryResult::Dependencies(keel_core::DependencyList {
                dependencies: vec![keel_core::DependencyRow {
                    dependency: keel_core::Dependency {
                        id: id(11),
                        from: id(6),
                        to: id(12),
                        kind: keel_core::DependencyKind::FinishToStart,
                        created_at: Timestamp::from_millis(1_700_000_000_003),
                        created_by: id(4),
                        tombstone: None,
                    },
                    predecessor: Some(node()),
                    successor: None,
                    state: keel_core::DependencyState::Unscheduled,
                }],
                unreadable: vec![keel_core::UnreadableDependency {
                    id: id(13),
                    reason:
                        "dependency 018f0000-0000-7000-8000-00000000000d is malformed: to: missing"
                            .to_owned(),
                }],
            }),
        ),
        (
            "items",
            QueryResult::Items(ItemPage {
                rows: vec![ItemRow {
                    node: node(),
                    shown_status: Some(id(8)),
                    shown_parent: Some(id(1)),
                    project: id(1),
                    search: None,
                }],
                total: 5,
            }),
        ),
    ]
}

fn node() -> keel_core::Node {
    serde_json::from_value(json!({
        "id": "018f0000-0000-7000-8000-000000000006",
        "kind": "task",
        "title": "First",
        "key": "ALPHA-1",
        "key_aliases": ["ALPHA-9"],
        "status": "018f0000-0000-7000-8000-000000000003",
        "workflow": null,
        "enabled_fields": [],
        "next_item_number": null,
        "assignees": ["018f0000-0000-7000-8000-000000000004"],
        "start_date": "2026-12-01",
        "due_date": null,
        "priority": "low",
        "rank": "80",
        "field_values": {"018f0000-0000-7000-8000-000000000005": [1, "a", {"b": null}]},
        "attachments": [{
            "sha256": "0000000000000000000000000000000000000000000000000000000000000000",
            "file_name": "a.txt",
            "size": 12,
            "media_type": "text/plain",
            "added_by": "018f0000-0000-7000-8000-000000000004",
            "added_at": 1_700_000_000_000_i64
        }],
        "audit": {
            "created_at": 1_700_000_000_000_i64,
            "created_by": "018f0000-0000-7000-8000-000000000004",
            "updated_at": 1_700_000_000_001_i64,
            "updated_by": "018f0000-0000-7000-8000-000000000004"
        },
        "tombstone": {
            "deleted_at": 1_700_000_000_002_i64,
            "deleted_by": "018f0000-0000-7000-8000-000000000004",
            "cascaded_from": "018f0000-0000-7000-8000-000000000001"
        }
    }))
    .unwrap()
}

/// Recorded before the `specta` derives were added: `(name, JSON)`.
const COMMAND_FIXTURES: &[(&str, &str)] = &[
    ("workspace", r#"{"type":"rename_workspace","name":"Home"}"#),
    (
        "person",
        r#"{"type":"create_person","kind":"agent","display_name":"Claude","email":null}"#,
    ),
    (
        "project",
        r#"{"type":"create_project","name":"Alpha","key_prefix":"ALPHA","workflow":"018f0000-0000-7000-8000-000000000002"}"#,
    ),
    (
        "project_key_prefix",
        r#"{"type":"set_project_key_prefix","project":"018f0000-0000-7000-8000-000000000001","key_prefix":"KEEL"}"#,
    ),
    (
        "item_create",
        r#"{"type":"create_item","kind":"task","parent":"018f0000-0000-7000-8000-000000000001","title":"First","place":{"type":"last"},"status":"018f0000-0000-7000-8000-000000000003","assignees":["018f0000-0000-7000-8000-000000000004"],"start_date":"2026-12-01","due_date":null,"priority":"high","fields":{"018f0000-0000-7000-8000-000000000005":{"n":[1,2.5,null,"x"]}}}"#,
    ),
    (
        "item_create_first",
        r#"{"type":"create_item","kind":"epic","parent":"018f0000-0000-7000-8000-000000000001","title":"Top","place":{"type":"first"},"status":null,"assignees":[],"start_date":null,"due_date":null,"priority":null,"fields":{}}"#,
    ),
    (
        "item_move",
        r#"{"type":"move_item","id":"018f0000-0000-7000-8000-000000000006","new_parent":"018f0000-0000-7000-8000-000000000001","place":{"type":"after","value":"018f0000-0000-7000-8000-000000000007"}}"#,
    ),
    (
        "item_move_first",
        r#"{"type":"move_item","id":"018f0000-0000-7000-8000-000000000006","new_parent":"018f0000-0000-7000-8000-000000000001","place":{"type":"first"}}"#,
    ),
    (
        "item_update",
        r#"{"type":"update_item","id":"018f0000-0000-7000-8000-000000000006","title":"Renamed","start_date":{"type":"keep"},"due_date":{"type":"set","value":"2026-12-31"},"priority":{"type":"clear"}}"#,
    ),
    (
        "item_reorder",
        r#"{"type":"reorder_item","id":"018f0000-0000-7000-8000-000000000006","between":["018f0000-0000-7000-8000-000000000007",null]}"#,
    ),
    (
        "workflow_create",
        r#"{"type":"create_workflow","name":"Flow","statuses":[{"name":"Open","category":"in_progress","color":"blue"}]}"#,
    ),
    (
        "workflow_transitions",
        r#"{"type":"set_transitions","workflow":"018f0000-0000-7000-8000-000000000002","transitions":[["018f0000-0000-7000-8000-000000000003","018f0000-0000-7000-8000-000000000008"]]}"#,
    ),
    (
        "workflow_project",
        r#"{"type":"set_project_workflow","project":"018f0000-0000-7000-8000-000000000001","workflow":"018f0000-0000-7000-8000-000000000002","mapping":{"018f0000-0000-7000-8000-000000000003":"018f0000-0000-7000-8000-000000000008"}}"#,
    ),
    (
        "field_create",
        r#"{"type":"create_field","name":"Estimate","field_type":"single_select","options":["S","M"]}"#,
    ),
    (
        "field_value",
        r#"{"type":"set_field_value","item":"018f0000-0000-7000-8000-000000000006","field":"018f0000-0000-7000-8000-000000000005","value":3.5}"#,
    ),
    (
        "view_create",
        r#"{"type":"create_view","name":"Open work","kind":"board","scope":{"type":"project","project":"018f0000-0000-7000-8000-000000000001"},"filter":{"type":"predicate","value":{"type":"status","statuses":["018f0000-0000-7000-8000-000000000003"]}},"sort":[{"key":{"type":"custom","field":"018f0000-0000-7000-8000-000000000005"},"direction":"descending"}],"group_by":{"type":"custom","field":"018f0000-0000-7000-8000-000000000005"},"columns":[{"type":"due_date"}]}"#,
    ),
    (
        "view_rename",
        r#"{"type":"rename_view","id":"018f0000-0000-7000-8000-000000000009","name":"Triage"}"#,
    ),
    (
        "view_update",
        r#"{"type":"update_view","id":"018f0000-0000-7000-8000-000000000009","filter":{"type":"set","value":{"type":"predicate","value":{"type":"no_priority"}}},"sort":{"type":"keep"},"group_by":{"type":"clear"},"columns":{"type":"set","value":[{"type":"title"}]}}"#,
    ),
    (
        "view_reorder",
        r#"{"type":"reorder_view","id":"018f0000-0000-7000-8000-000000000009","between":["018f0000-0000-7000-8000-00000000000a",null]}"#,
    ),
    (
        "view_delete",
        r#"{"type":"delete_view","id":"018f0000-0000-7000-8000-000000000009"}"#,
    ),
    (
        "view_restore",
        r#"{"type":"restore_view","id":"018f0000-0000-7000-8000-000000000009"}"#,
    ),
    (
        "dependency_add",
        r#"{"type":"add_dependency","from":"018f0000-0000-7000-8000-000000000006","to":"018f0000-0000-7000-8000-00000000000a"}"#,
    ),
    (
        "dependency_remove",
        r#"{"type":"remove_dependency","from":"018f0000-0000-7000-8000-000000000006","to":"018f0000-0000-7000-8000-00000000000a"}"#,
    ),
    (
        "attachment_add",
        r#"{"type":"add_attachment","node":"018f0000-0000-7000-8000-000000000006","sha256":"abababababababababababababababababababababababababababababababab","file_name":"spec.pdf","media_type":"application/pdf"}"#,
    ),
    (
        "attachment_remove",
        r#"{"type":"remove_attachment","node":"018f0000-0000-7000-8000-000000000006","sha256":"abababababababababababababababababababababababababababababababab"}"#,
    ),
    (
        "batch",
        r#"{"type":"batch","commands":[{"type":"delete_item","id":"018f0000-0000-7000-8000-000000000006"},{"type":"restore_item","id":"018f0000-0000-7000-8000-000000000006"}]}"#,
    ),
];

const QUERY_FIXTURES: &[(&str, &str)] = &[
    ("workspace", r#"{"type":"workspace"}"#),
    ("peers", r#"{"type":"peers"}"#),
    (
        "list_people",
        r#"{"type":"list_people","include_deleted":true}"#,
    ),
    (
        "list_projects",
        r#"{"type":"list_projects","include_deleted":false}"#,
    ),
    (
        "list_workflows",
        r#"{"type":"list_workflows","include_deleted":false}"#,
    ),
    (
        "list_fields",
        r#"{"type":"list_fields","project":"018f0000-0000-7000-8000-000000000001","include_deleted":false}"#,
    ),
    (
        "get_project",
        r#"{"type":"get_project","id":"018f0000-0000-7000-8000-000000000001"}"#,
    ),
    (
        "get_item",
        r#"{"type":"get_item","id":"018f0000-0000-7000-8000-000000000006","include_deleted":true}"#,
    ),
    (
        "item_by_key",
        r#"{"type":"item_by_key","key":"alpha-7","include_deleted":true}"#,
    ),
    (
        "list_children",
        r#"{"type":"list_children","parent":"018f0000-0000-7000-8000-000000000001","include_deleted":false}"#,
    ),
    (
        "items",
        r#"{"type":"items","filter":{"type":"and","value":[{"type":"predicate","value":{"type":"parent","parent":"018f0000-0000-7000-8000-000000000001"}},{"type":"not","value":{"type":"predicate","value":{"type":"no_priority"}}}]},"sort":[{"key":{"type":"custom","field":"018f0000-0000-7000-8000-000000000005"},"direction":"descending"}],"page":{"limit":10,"offset":20},"include_deleted":false}"#,
    ),
    (
        "history",
        r#"{"type":"history","entity":{"type":"node","id":"018f0000-0000-7000-8000-000000000006"},"page":{"limit":100,"offset":0}}"#,
    ),
    (
        "activity",
        r#"{"type":"activity","since":1700000000000,"page":{"limit":100,"offset":0}}"#,
    ),
    (
        "search",
        r#"{"type":"search","text":"plan","filter":{"type":"and","value":[{"type":"predicate","value":{"type":"parent","parent":"018f0000-0000-7000-8000-000000000001"}},{"type":"not","value":{"type":"predicate","value":{"type":"no_priority"}}}]},"page":{"limit":100,"offset":0},"include_deleted":false}"#,
    ),
    (
        "markers",
        r#"{"type":"markers","nodes":["018f0000-0000-7000-8000-000000000006"]}"#,
    ),
    (
        "list_views",
        r#"{"type":"list_views","scope":"018f0000-0000-7000-8000-000000000001","include_deleted":true}"#,
    ),
    (
        "get_view",
        r#"{"type":"get_view","id":"018f0000-0000-7000-8000-000000000009"}"#,
    ),
    (
        "list_dependencies",
        r#"{"type":"list_dependencies","project":"018f0000-0000-7000-8000-000000000001","include_deleted":true}"#,
    ),
];

const RESULT_FIXTURES: &[(&str, &str)] = &[
    ("workspace", r#"{"type":"workspace","value":null}"#),
    ("projects", r#"{"type":"projects","value":[]}"#),
    ("project", r#"{"type":"project","value":null}"#),
    ("item", r#"{"type":"item","value":null}"#),
    (
        "item_detail",
        r#"{"type":"item","value":{"node":{"id":"018f0000-0000-7000-8000-000000000006","kind":"task","title":"First","key":"ALPHA-1","key_aliases":["ALPHA-9"],"status":"018f0000-0000-7000-8000-000000000003","workflow":null,"enabled_fields":[],"next_item_number":null,"assignees":["018f0000-0000-7000-8000-000000000004"],"start_date":"2026-12-01","due_date":null,"priority":"low","rank":"80","field_values":{"018f0000-0000-7000-8000-000000000005":[1,"a",{"b":null}]},"attachments":[{"sha256":"0000000000000000000000000000000000000000000000000000000000000000","file_name":"a.txt","size":12,"media_type":"text/plain","added_by":"018f0000-0000-7000-8000-000000000004","added_at":1700000000000}],"audit":{"created_at":1700000000000,"created_by":"018f0000-0000-7000-8000-000000000004","updated_at":1700000000001,"updated_by":"018f0000-0000-7000-8000-000000000004"},"tombstone":{"deleted_at":1700000000002,"deleted_by":"018f0000-0000-7000-8000-000000000004","cascaded_from":"018f0000-0000-7000-8000-000000000001"}},"parent":"018f0000-0000-7000-8000-000000000001","shown_status":"018f0000-0000-7000-8000-000000000003","project":"018f0000-0000-7000-8000-000000000001","description":"Text","unreadable_fields":["018f0000-0000-7000-8000-000000000005"],"version":"0a0b"}}"#,
    ),
    (
        "history",
        r#"{"type":"history","value":{"entries":[],"total":7}}"#,
    ),
    ("markers", r#"{"type":"markers","value":[]}"#),
    (
        "views",
        r#"{"type":"views","value":{"views":[{"id":"018f0000-0000-7000-8000-000000000009","name":"Open work","kind":"board","scope":{"type":"project","project":"018f0000-0000-7000-8000-000000000001"},"filter":{"type":"predicate","value":{"type":"status","statuses":["018f0000-0000-7000-8000-000000000003"]}},"sort":[{"key":{"type":"custom","field":"018f0000-0000-7000-8000-000000000005"},"direction":"descending"}],"group_by":{"type":"custom","field":"018f0000-0000-7000-8000-000000000005"},"columns":[{"type":"due_date"},{"type":"custom","field":"018f0000-0000-7000-8000-000000000005"}],"rank":"80","audit":{"created_at":1700000000000,"created_by":"018f0000-0000-7000-8000-000000000004","updated_at":1700000000000,"updated_by":"018f0000-0000-7000-8000-000000000004"},"tombstone":null}],"unreadable":[{"id":"018f0000-0000-7000-8000-00000000000a","reason":"view 018f0000-0000-7000-8000-00000000000a is malformed: name: missing"}]}}"#,
    ),
    (
        "view",
        r#"{"type":"view","value":{"id":"018f0000-0000-7000-8000-000000000009","name":"Open work","kind":"board","scope":{"type":"project","project":"018f0000-0000-7000-8000-000000000001"},"filter":{"type":"predicate","value":{"type":"status","statuses":["018f0000-0000-7000-8000-000000000003"]}},"sort":[{"key":{"type":"custom","field":"018f0000-0000-7000-8000-000000000005"},"direction":"descending"}],"group_by":{"type":"custom","field":"018f0000-0000-7000-8000-000000000005"},"columns":[{"type":"due_date"},{"type":"custom","field":"018f0000-0000-7000-8000-000000000005"}],"rank":"80","audit":{"created_at":1700000000000,"created_by":"018f0000-0000-7000-8000-000000000004","updated_at":1700000000000,"updated_by":"018f0000-0000-7000-8000-000000000004"},"tombstone":null}}"#,
    ),
    ("view_absent", r#"{"type":"view","value":null}"#),
    (
        "dependencies",
        r#"{"type":"dependencies","value":{"dependencies":[{"dependency":{"id":"018f0000-0000-7000-8000-00000000000b","from":"018f0000-0000-7000-8000-000000000006","to":"018f0000-0000-7000-8000-00000000000c","kind":"finish_to_start","created_at":1700000000003,"created_by":"018f0000-0000-7000-8000-000000000004","tombstone":null},"predecessor":{"id":"018f0000-0000-7000-8000-000000000006","kind":"task","title":"First","key":"ALPHA-1","key_aliases":["ALPHA-9"],"status":"018f0000-0000-7000-8000-000000000003","workflow":null,"enabled_fields":[],"next_item_number":null,"assignees":["018f0000-0000-7000-8000-000000000004"],"start_date":"2026-12-01","due_date":null,"priority":"low","rank":"80","field_values":{"018f0000-0000-7000-8000-000000000005":[1,"a",{"b":null}]},"attachments":[{"sha256":"0000000000000000000000000000000000000000000000000000000000000000","file_name":"a.txt","size":12,"media_type":"text/plain","added_by":"018f0000-0000-7000-8000-000000000004","added_at":1700000000000}],"audit":{"created_at":1700000000000,"created_by":"018f0000-0000-7000-8000-000000000004","updated_at":1700000000001,"updated_by":"018f0000-0000-7000-8000-000000000004"},"tombstone":{"deleted_at":1700000000002,"deleted_by":"018f0000-0000-7000-8000-000000000004","cascaded_from":"018f0000-0000-7000-8000-000000000001"}},"successor":null,"state":"unscheduled"}],"unreadable":[{"id":"018f0000-0000-7000-8000-00000000000d","reason":"dependency 018f0000-0000-7000-8000-00000000000d is malformed: to: missing"}]}}"#,
    ),
    (
        "items",
        r#"{"type":"items","value":{"rows":[{"node":{"id":"018f0000-0000-7000-8000-000000000006","kind":"task","title":"First","key":"ALPHA-1","key_aliases":["ALPHA-9"],"status":"018f0000-0000-7000-8000-000000000003","workflow":null,"enabled_fields":[],"next_item_number":null,"assignees":["018f0000-0000-7000-8000-000000000004"],"start_date":"2026-12-01","due_date":null,"priority":"low","rank":"80","field_values":{"018f0000-0000-7000-8000-000000000005":[1,"a",{"b":null}]},"attachments":[{"sha256":"0000000000000000000000000000000000000000000000000000000000000000","file_name":"a.txt","size":12,"media_type":"text/plain","added_by":"018f0000-0000-7000-8000-000000000004","added_at":1700000000000}],"audit":{"created_at":1700000000000,"created_by":"018f0000-0000-7000-8000-000000000004","updated_at":1700000000001,"updated_by":"018f0000-0000-7000-8000-000000000004"},"tombstone":{"deleted_at":1700000000002,"deleted_by":"018f0000-0000-7000-8000-000000000004","cascaded_from":"018f0000-0000-7000-8000-000000000001"}},"shown_status":"018f0000-0000-7000-8000-000000000008","shown_parent":"018f0000-0000-7000-8000-000000000001","project":"018f0000-0000-7000-8000-000000000001"}],"total":5}}"#,
    ),
];

fn fixture(fixtures: &'static [(&'static str, &'static str)], name: &str) -> &'static str {
    fixtures
        .iter()
        .find(|(fixture, _)| *fixture == name)
        .unwrap_or_else(|| panic!("no fixture named {name}"))
        .1
}

fn check<T>(fixtures: &'static [(&'static str, &'static str)], samples: Vec<(&'static str, T)>)
where
    T: Serialize + DeserializeOwned + PartialEq + std::fmt::Debug,
{
    assert_eq!(
        samples.len(),
        fixtures.len(),
        "every fixture has a sample and every sample a fixture"
    );
    for (name, sample) in samples {
        let recorded: Value = serde_json::from_str(fixture(fixtures, name)).unwrap();
        assert_eq!(
            serde_json::to_value(&sample).unwrap(),
            recorded,
            "the JSON of {name} changed"
        );
        assert_eq!(
            serde_json::from_value::<T>(recorded).unwrap(),
            sample,
            "{name} no longer reads back from its recorded JSON"
        );
    }
}

#[test]
fn commands_keep_their_json_form() {
    check(COMMAND_FIXTURES, commands());
}

#[test]
fn an_item_command_without_a_place_goes_last() {
    let moved: Command = serde_json::from_value(json!({
        "type": "move_item",
        "id": id::<NodeId>(6).to_string(),
        "new_parent": id::<NodeId>(1).to_string(),
    }))
    .unwrap();
    assert_eq!(
        moved,
        Command::MoveItem {
            id: id(6),
            new_parent: id(1),
            place: Place::Last,
        }
    );
    let created: Command = serde_json::from_value(json!({
        "type": "create_item",
        "kind": "task",
        "parent": id::<NodeId>(1).to_string(),
        "title": "Task",
        "status": null,
        "start_date": null,
        "due_date": null,
        "priority": null,
    }))
    .unwrap();
    let Command::CreateItem { place, .. } = created else {
        panic!("not a CreateItem");
    };
    assert_eq!(place, Place::Last);
}

#[test]
fn queries_keep_their_json_form() {
    check(QUERY_FIXTURES, queries());
}

#[test]
fn query_results_keep_their_json_form() {
    check(RESULT_FIXTURES, results());
}

#[test]
fn a_search_row_carries_where_it_matched_and_other_rows_do_not() {
    let row = |search| ItemRow {
        node: node(),
        shown_status: Some(id(8)),
        shown_parent: Some(id(1)),
        project: id(1),
        search,
    };
    let plain = serde_json::to_value(row(None)).unwrap();
    assert!(
        plain.get("search").is_none(),
        "a row of another query has no `search`"
    );
    assert_eq!(serde_json::from_value::<ItemRow>(plain).unwrap(), row(None));

    let found = SearchMatch {
        title: vec![TextRange { start: 2, end: 6 }],
        excerpt: Some(SearchExcerpt {
            text: "an excerpt".to_owned(),
            ranges: vec![TextRange { start: 3, end: 10 }],
            cut_before: true,
            cut_after: false,
        }),
    };
    let wire = serde_json::to_value(row(Some(found.clone()))).unwrap();
    assert_eq!(
        wire["search"],
        json!({
            "title": [{ "start": 2, "end": 6 }],
            "excerpt": {
                "text": "an excerpt",
                "ranges": [{ "start": 3, "end": 10 }],
                "cut_before": true,
                "cut_after": false
            }
        })
    );
    assert_eq!(
        serde_json::from_value::<ItemRow>(wire).unwrap(),
        row(Some(found))
    );

    let title_only = SearchMatch {
        title: Vec::new(),
        excerpt: None,
    };
    let wire = serde_json::to_value(row(Some(title_only))).unwrap();
    assert_eq!(wire["search"], json!({ "title": [], "excerpt": null }));
}

#[test]
fn a_view_entity_is_tagged_in_changes_and_in_history() {
    let view: keel_core::ViewId = id(9);
    assert_eq!(
        serde_json::to_value(ChangedEntity::View(view)).unwrap(),
        json!({ "type": "view", "id": "018f0000-0000-7000-8000-000000000009" })
    );
    assert_eq!(
        serde_json::to_value(HistoryEntity::View(view)).unwrap(),
        json!({ "type": "view", "id": "018f0000-0000-7000-8000-000000000009" })
    );
    let read: HistoryEntity = serde_json::from_value(
        json!({ "type": "view", "id": "018f0000-0000-7000-8000-000000000009" }),
    )
    .unwrap();
    assert_eq!(read, HistoryEntity::View(view));
    assert_eq!(
        serde_json::to_value(Query::History {
            entity: HistoryEntity::View(view),
            page: Page::default(),
        })
        .unwrap()["entity"],
        json!({ "type": "view", "id": "018f0000-0000-7000-8000-000000000009" })
    );
}

#[test]
fn a_dependency_entity_is_tagged_in_changes_in_history_and_in_markers() {
    let dependency: keel_core::DependencyId = id(11);
    let wire = json!({ "type": "dependency", "id": "018f0000-0000-7000-8000-00000000000b" });
    assert_eq!(
        serde_json::to_value(ChangedEntity::Dependency(dependency)).unwrap(),
        wire
    );
    assert_eq!(
        serde_json::to_value(HistoryEntity::Dependency(dependency)).unwrap(),
        wire
    );
    let read: HistoryEntity = serde_json::from_value(wire.clone()).unwrap();
    assert_eq!(read, HistoryEntity::Dependency(dependency));
    assert_eq!(
        serde_json::to_value(Query::History {
            entity: HistoryEntity::Dependency(dependency),
            page: Page::default(),
        })
        .unwrap()["entity"],
        wire
    );
    let marker = keel_core::Marker::DependencyCycle { dependency };
    let wire = json!({
        "type": "dependency_cycle",
        "dependency": "018f0000-0000-7000-8000-00000000000b"
    });
    assert_eq!(serde_json::to_value(&marker).unwrap(), wire);
    assert_eq!(
        serde_json::from_value::<keel_core::Marker>(wire).unwrap(),
        marker
    );
}

fn is_lower_hex(value: &Value) -> bool {
    value.as_str().is_some_and(|text| {
        text.len() % 2 == 0 && text.bytes().all(|b| b"0123456789abcdef".contains(&b))
    })
}

#[test]
fn an_executed_command_and_its_change_event_serialize_to_the_form_the_bindings_describe() {
    let tmp = TempDir::new();
    let mut core = create(&tmp.path("ws"));
    let subscription = core.subscribe();
    let before = serde_json::to_value(core.version().unwrap()).unwrap();

    let executed = core
        .execute(&author(1), create_project("Alpha", "ALPHA"))
        .unwrap();
    let json = serde_json::to_value(&executed).unwrap();
    let mut keys: Vec<_> = json.as_object().unwrap().keys().cloned().collect();
    keys.sort();
    assert_eq!(
        keys,
        [
            "change",
            "changed",
            "command_id",
            "created",
            "inverse",
            "version"
        ]
    );
    assert_eq!(json["command_id"], executed.command_id.to_string());
    // A peer is a `u64`: it travels as decimal text, a counter as a number.
    let change = json["change"].as_object().unwrap();
    assert!(
        change["peer"]
            .as_str()
            .unwrap()
            .bytes()
            .all(|b| b.is_ascii_digit())
    );
    assert!(change["counter"].is_i64());
    assert_eq!(change.len(), 2);
    let ChangedEntity::Project(project) = executed.created[0] else {
        panic!("a project was created");
    };
    let entity = serde_json::to_value(executed.created[0]).unwrap();
    assert_eq!(entity["type"], "project");
    assert_eq!(json["created"], json!([entity.clone()]));
    assert_eq!(json["changed"], json!([entity]));
    // A project creation is undone by the deletion of the project.
    assert_eq!(
        json["inverse"],
        json!({"type": "delete_project", "id": project.to_string()})
    );
    // The version is the hex of its bytes: equal versions are equal text, a change moves it.
    assert!(is_lower_hex(&json["version"]));
    assert_ne!(json["version"], before);
    assert_eq!(
        json["version"],
        serde_json::to_value(core.version().unwrap()).unwrap()
    );

    // The event for the command carries the same command and version.
    let event = subscription.try_recv().expect("the command sent an event");
    let event = serde_json::to_value(&event).unwrap();
    assert_eq!(event["command_id"], json["command_id"]);
    assert_eq!(event["entities"], json["changed"]);
    assert_eq!(event["version"], json["version"]);
    assert_eq!(event.as_object().unwrap().len(), 3);

    // A command that changes nothing made no commit and leaves the version as it was.
    let unchanged = core
        .execute(
            &author(1),
            keel_core::Command::RenameProject {
                id: project,
                name: "Alpha".to_owned(),
            },
        )
        .unwrap();
    let unchanged = serde_json::to_value(&unchanged).unwrap();
    assert_eq!(unchanged["change"], Value::Null);
    assert_eq!(unchanged["created"], json!([]));
    assert_eq!(unchanged["changed"], json!([]));
    assert_eq!(unchanged["inverse"], Value::Null);
    assert_eq!(unchanged["version"], json["version"]);

    // The inverse of an item command is a command, in the form a client sends commands in.
    let created = core
        .execute(
            &author(1),
            Command::CreateItem {
                kind: NodeKind::Task,
                parent: project,
                title: "Task".to_owned(),
                place: Place::Last,
                status: None,
                assignees: BTreeSet::new(),
                start_date: None,
                due_date: None,
                priority: None,
                fields: BTreeMap::new(),
            },
        )
        .unwrap();
    let ChangedEntity::Item(item) = created.created[0] else {
        panic!("an item was created");
    };
    let created = serde_json::to_value(&created).unwrap();
    assert_eq!(
        created["inverse"],
        json!({"type": "delete_item", "id": item.to_string()})
    );
    // And it reads back as the command it is.
    let inverse: Command = serde_json::from_value(created["inverse"].clone()).unwrap();
    assert_eq!(inverse, Command::DeleteItem { id: item });
    // A batch is undone by a batch.
    let batched = core
        .execute(
            &author(1),
            Command::Batch {
                commands: vec![Command::UpdateItem {
                    id: item,
                    title: Some("Renamed".to_owned()),
                    start_date: Patch::Keep,
                    due_date: Patch::Keep,
                    priority: Patch::Keep,
                }],
            },
        )
        .unwrap();
    let batched = serde_json::to_value(&batched).unwrap();
    assert_eq!(
        batched["inverse"],
        json!({"type": "batch", "commands": [{
            "type": "update_item",
            "id": item.to_string(),
            "title": "Task",
            "start_date": {"type": "keep"},
            "due_date": {"type": "keep"},
            "priority": {"type": "keep"},
        }]})
    );
}

#[test]
fn a_core_error_serializes_as_its_kind_and_message_with_the_values_a_screen_acts_on() {
    use keel_core::{KeelError, ValidationError};

    let cases = [
        (
            KeelError::from(ValidationError::EmptyBatch),
            json!({ "kind": "validation", "message": "invalid: a batch holds no command" }),
        ),
        (
            KeelError::NotFound {
                entity: "project",
                id: "p1".to_owned(),
            },
            json!({ "kind": "not_found", "entity": "project", "id": "p1", "message": "project p1 does not exist" }),
        ),
        (
            KeelError::ReadOnly {
                doc_version: 9,
                supported: 2,
            },
            json!({
                "kind": "read_only",
                "doc_version": 9,
                "supported": 2,
                "message": "the document has schema version 9; this Keel supports up to 2 and opens it read-only"
            }),
        ),
        (
            KeelError::DamagedSnapshot {
                message: "the newest snapshot is damaged".to_owned(),
                doc_version: 2,
                supported: 2,
            },
            json!({
                "kind": "read_only",
                "doc_version": 2,
                "supported": 2,
                "message": "the newest snapshot is damaged"
            }),
        ),
        (
            KeelError::Conflict("moved".to_owned()),
            json!({ "kind": "conflict", "message": "conflict: moved" }),
        ),
        (
            KeelError::Storage("disk".to_owned()),
            json!({ "kind": "storage", "message": "storage: disk" }),
        ),
    ];
    for (error, expected) in cases {
        assert_eq!(serde_json::to_value(&error).unwrap(), expected, "{error:?}");
    }
}

fn refused_for(error: &serde_json::Error, field: &str) {
    let message = error.to_string();
    assert!(
        message.contains("unknown field") && message.contains(field),
        "not refused as an unknown field {field}: {message}"
    );
}

#[test]
fn a_command_with_an_unknown_field_is_refused() {
    let error = serde_json::from_value::<Command>(json!({
        "type": "rename_workspace",
        "name": "Home",
        "nmae": "Home",
    }))
    .unwrap_err();
    refused_for(&error, "nmae");
}

#[test]
fn a_move_item_that_still_sends_after_is_refused() {
    let error = serde_json::from_value::<Command>(json!({
        "type": "move_item",
        "id": id::<NodeId>(6).to_string(),
        "new_parent": id::<NodeId>(1).to_string(),
        "after": id::<NodeId>(7).to_string(),
    }))
    .unwrap_err();
    refused_for(&error, "after");
}

#[test]
fn a_create_item_that_still_sends_after_is_refused() {
    let error = serde_json::from_value::<Command>(json!({
        "type": "create_item",
        "kind": "task",
        "parent": id::<NodeId>(1).to_string(),
        "title": "Task",
        "after": id::<NodeId>(7).to_string(),
    }))
    .unwrap_err();
    refused_for(&error, "after");
}

#[test]
fn a_query_with_an_unknown_field_is_refused() {
    let error = serde_json::from_value::<Query>(json!({
        "type": "list_projects",
        "include_deleted": false,
        "include_delted": true,
    }))
    .unwrap_err();
    refused_for(&error, "include_delted");

    let error = serde_json::from_value::<Query>(json!({
        "type": "get_project",
        "id": id::<NodeId>(1).to_string(),
        "project": id::<NodeId>(1).to_string(),
    }))
    .unwrap_err();
    refused_for(&error, "project");
}

#[test]
fn a_query_without_fields_refuses_an_unknown_one() {
    let error =
        serde_json::from_value::<Query>(json!({ "type": "peers", "all": true })).unwrap_err();
    refused_for(&error, "all");
}

#[test]
fn a_status_of_a_new_workflow_with_an_unknown_field_is_refused() {
    let error = serde_json::from_value::<Command>(json!({
        "type": "create_workflow",
        "name": "Flow",
        "statuses": [{ "name": "Todo", "category": "todo", "color": "gray", "colour": "grey" }],
    }))
    .unwrap_err();
    refused_for(&error, "colour");
}

// One sample of every command, written out by hand and independent of the fixtures above, which
// hold only the commands that had a JSON form before the types gained their derives. `Command`
// is `#[non_exhaustive]`, so a test outside the crate cannot match it without a wildcard arm;
// `Command::NAMES` is the list the crate itself keeps complete (a variant without a row in its
// table does not compile), and `the_command_inventory_has_one_sample_of_every_command` fails
// until a command added to it has a sample here. The strictness tests below read every command
// from this list.
fn every_command() -> Vec<Command> {
    let project: NodeId = id(1);
    let filter = Filter::Predicate(Predicate::Unassigned);
    let sort = vec![SortSpec {
        key: SortKey::Title,
        direction: Direction::Ascending,
    }];
    vec![
        Command::RenameWorkspace {
            name: "Home".to_owned(),
        },
        Command::CreatePerson {
            kind: PersonKind::Human,
            display_name: "Ada".to_owned(),
            email: Some("ada@example.com".to_owned()),
        },
        Command::UpdatePerson {
            id: id(4),
            display_name: "Ada L.".to_owned(),
            email: None,
        },
        Command::DeletePerson { id: id(4) },
        Command::RestorePerson { id: id(4) },
        Command::CreateProject {
            name: "Alpha".to_owned(),
            key_prefix: "ALPHA".to_owned(),
            workflow: None,
        },
        Command::RenameProject {
            id: project,
            name: "Beta".to_owned(),
        },
        Command::DeleteProject { id: project },
        Command::RestoreProject { id: project },
        Command::SetProjectKeyPrefix {
            project,
            key_prefix: "BETA".to_owned(),
        },
        Command::CreateItem {
            kind: NodeKind::Task,
            parent: project,
            title: "First".to_owned(),
            place: Place::Last,
            status: None,
            assignees: BTreeSet::from([id(4)]),
            start_date: Some("2026-12-01".parse().unwrap()),
            due_date: None,
            priority: Some(Priority::High),
            fields: BTreeMap::from([(id(5), json!({"n": 1}))]),
        },
        Command::UpdateItem {
            id: id(6),
            title: Some("Renamed".to_owned()),
            start_date: Patch::Keep,
            due_date: Patch::Set("2026-12-31".parse().unwrap()),
            priority: Patch::Clear,
        },
        Command::SetDescription {
            id: id(6),
            text: "Text".to_owned(),
        },
        Command::SetStatus {
            id: id(6),
            status: id(3),
        },
        Command::SetAssignees {
            id: id(6),
            persons: BTreeSet::from([id(4)]),
        },
        Command::MoveItem {
            id: id(6),
            new_parent: project,
            place: Place::First,
        },
        Command::ReorderItem {
            id: id(6),
            between: (Some(id(7)), None),
        },
        Command::DeleteItem { id: id(6) },
        Command::RestoreItem { id: id(6) },
        Command::CreateWorkflow {
            name: "Flow".to_owned(),
            statuses: vec![NewStatus {
                name: "Open".to_owned(),
                category: StatusCategory::Todo,
                color: "blue".to_owned(),
            }],
        },
        Command::RenameWorkflow {
            id: id(2),
            name: "Flow 2".to_owned(),
        },
        Command::AddStatus {
            workflow: id(2),
            name: "Review".to_owned(),
            category: StatusCategory::InProgress,
            color: "red".to_owned(),
            after: Some(id(3)),
        },
        Command::RenameStatus {
            status: id(3),
            name: "Backlog".to_owned(),
        },
        Command::ReorderStatus {
            status: id(3),
            between: (None, Some(id(8))),
        },
        Command::SetStatusCategory {
            status: id(3),
            category: StatusCategory::Done,
        },
        Command::SetTransitions {
            workflow: id(2),
            transitions: Some(vec![(id(3), id(8))]),
        },
        Command::DeleteStatus {
            status: id(3),
            move_items_to: id(8),
        },
        Command::SetProjectWorkflow {
            project,
            workflow: id(2),
            mapping: BTreeMap::from([(id(3), id(8))]),
        },
        Command::CreateField {
            name: "Estimate".to_owned(),
            field_type: FieldType::SingleSelect,
            options: vec!["S".to_owned()],
        },
        Command::RenameField {
            field: id(5),
            name: "Size".to_owned(),
        },
        Command::SetFieldRequired {
            field: id(5),
            required: true,
        },
        Command::AddFieldOption {
            field: id(5),
            name: "M".to_owned(),
            after: Some(id(11)),
        },
        Command::RenameFieldOption {
            field: id(5),
            option: id(11),
            name: "Medium".to_owned(),
        },
        Command::ReorderFieldOption {
            field: id(5),
            option: id(11),
            between: (None, Some(id(12))),
        },
        Command::DeleteFieldOption {
            field: id(5),
            option: id(11),
        },
        Command::ChangeFieldType {
            field: id(5),
            new_type: FieldType::Text,
        },
        Command::DeleteField { field: id(5) },
        Command::RestoreField { field: id(5) },
        Command::EnableFieldForProject {
            field: id(5),
            project,
        },
        Command::DisableFieldForProject {
            field: id(5),
            project,
        },
        Command::SetFieldValue {
            item: id(6),
            field: id(5),
            value: Some(json!("x")),
        },
        Command::CreateView {
            name: "Open work".to_owned(),
            kind: keel_core::ViewKind::List,
            scope: keel_core::ViewScope::Workspace,
            filter: filter.clone(),
            sort: sort.clone(),
            group_by: Some(keel_core::GroupKey::Status),
            columns: vec![keel_core::ColumnKey::Title],
        },
        Command::RenameView {
            id: id(9),
            name: "Triage".to_owned(),
        },
        Command::UpdateView {
            id: id(9),
            filter: Patch::Set(filter),
            sort: Patch::Set(sort),
            group_by: Patch::Clear,
            columns: Patch::Keep,
        },
        Command::ReorderView {
            id: id(9),
            between: (None, Some(id(10))),
        },
        Command::DeleteView { id: id(9) },
        Command::RestoreView { id: id(9) },
        Command::AddDependency {
            from: id(6),
            to: id(10),
        },
        Command::RemoveDependency {
            from: id(6),
            to: id(10),
        },
        Command::AddAttachment {
            node: id(6),
            sha256: "ab".repeat(32).parse().unwrap(),
            file_name: "spec.pdf".to_owned(),
            media_type: "application/pdf".to_owned(),
        },
        Command::RemoveAttachment {
            node: id(6),
            sha256: "ab".repeat(32).parse().unwrap(),
        },
        Command::Batch {
            commands: vec![
                Command::RenameWorkspace {
                    name: "Home".to_owned(),
                },
                Command::DeleteItem { id: id(6) },
            ],
        },
    ]
}

#[test]
fn the_command_inventory_has_one_sample_of_every_command() {
    let inventory = every_command();
    let names: Vec<&str> = inventory.iter().map(Command::name).collect();
    let unique: BTreeSet<&str> = names.iter().copied().collect();
    assert_eq!(unique.len(), names.len(), "a command has two samples");
    let all: BTreeSet<&str> = Command::NAMES.iter().copied().collect();
    assert_eq!(
        unique, all,
        "the inventory and Command::NAMES name different commands"
    );
    for sample in inventory {
        let name = sample.name();
        let value = serde_json::to_value(&sample).unwrap();
        assert_eq!(
            value["type"], name,
            "the JSON of {name} is not tagged by its name"
        );
        assert_eq!(
            serde_json::from_value::<Command>(value).unwrap(),
            sample,
            "{name} does not read back"
        );
    }
}

#[test]
fn every_command_and_query_refuses_a_field_it_does_not_have() {
    fn with_extra(sample: &impl Serialize) -> Value {
        let mut value = serde_json::to_value(sample).unwrap();
        value
            .as_object_mut()
            .unwrap()
            .insert("unexpected".to_owned(), json!(1));
        value
    }

    for (name, command) in commands() {
        let error = serde_json::from_value::<Command>(with_extra(&command)).unwrap_err();
        assert!(
            error.to_string().contains("unknown field"),
            "command {name}: {error}"
        );
    }
    for command in every_command() {
        let error = serde_json::from_value::<Command>(with_extra(&command)).unwrap_err();
        assert!(
            error.to_string().contains("unknown field"),
            "command {}: {error}",
            command.name()
        );
    }
    for (name, query) in queries() {
        let error = serde_json::from_value::<Query>(with_extra(&query)).unwrap_err();
        assert!(
            error.to_string().contains("unknown field"),
            "query {name}: {error}"
        );
    }
}

// An adjacently tagged enum (`Place`, `Patch`) refuses a key beside `type` and `value` as an
// invalid key, not as an unknown field.
fn refused_as_key(error: &serde_json::Error, key: &str) {
    let message = error.to_string();
    assert!(
        message.contains(key) && message.contains("expected \"type\" or \"value\""),
        "not refused as a key {key}: {message}"
    );
}

#[test]
fn a_place_with_an_unknown_key_is_refused() {
    let error = serde_json::from_value::<Command>(json!({
        "type": "move_item",
        "id": id::<NodeId>(6).to_string(),
        "new_parent": id::<NodeId>(1).to_string(),
        "place": { "type": "last", "after": id::<NodeId>(7).to_string() },
    }))
    .unwrap_err();
    refused_as_key(&error, "after");

    let error = serde_json::from_value::<Command>(json!({
        "type": "create_item",
        "kind": "task",
        "parent": id::<NodeId>(1).to_string(),
        "title": "Task",
        "place": { "type": "after", "value": id::<NodeId>(7).to_string(), "extra": 1 },
    }))
    .unwrap_err();
    refused_as_key(&error, "extra");
}

#[test]
fn a_patch_with_an_unknown_key_is_refused() {
    for patch in [
        json!({ "type": "set", "value": "high", "extra": 1 }),
        json!({ "type": "keep", "extra": 1 }),
        json!({ "type": "clear", "extra": 1 }),
    ] {
        let error = serde_json::from_value::<Command>(json!({
            "type": "update_item",
            "id": id::<NodeId>(6).to_string(),
            "priority": patch,
        }))
        .unwrap_err();
        refused_as_key(&error, "extra");
    }
}

fn item_query(extra: &Value) -> Value {
    let mut query = json!({
        "type": "items",
        "filter": { "type": "predicate", "value": { "type": "no_priority" } },
        "sort": [{ "key": { "type": "title" }, "direction": "ascending" }],
        "page": { "limit": 10, "offset": 0 },
        "include_deleted": false,
    });
    query.as_object_mut().unwrap().extend(
        extra
            .as_object()
            .unwrap()
            .iter()
            .map(|(key, value)| (key.clone(), value.clone())),
    );
    query
}

#[test]
fn an_item_query_with_a_misspelled_key_next_to_its_page_is_refused() {
    let error = serde_json::from_value::<Query>(item_query(&json!({ "pgae": { "limit": 1 } })))
        .unwrap_err();
    refused_for(&error, "pgae");

    let error = serde_json::from_value::<Query>(json!({
        "type": "search",
        "text": "plan",
        "pgae": { "limit": 1 },
    }))
    .unwrap_err();
    refused_for(&error, "pgae");
}

#[test]
fn a_page_with_an_unknown_field_is_refused() {
    let error = serde_json::from_value::<Query>(item_query(&json!({
        "page": { "limit": 10, "offset": 0, "ofset": 5 },
    })))
    .unwrap_err();
    refused_for(&error, "ofset");

    for query in [
        json!({ "type": "activity", "page": { "limit": 10, "cursor": 1 } }),
        json!({
            "type": "history",
            "entity": { "type": "node", "id": id::<NodeId>(6).to_string() },
            "page": { "limit": 10, "cursor": 1 },
        }),
    ] {
        let error = serde_json::from_value::<Query>(query).unwrap_err();
        refused_for(&error, "cursor");
    }
}

#[test]
fn a_predicate_with_an_unknown_field_is_refused() {
    for predicate in [
        // A variant with fields and a variant without any.
        json!({ "type": "title", "op": "contains", "value": "x", "vlaue": "y" }),
        json!({ "type": "unassigned", "people": [] }),
    ] {
        let error = serde_json::from_value::<Query>(item_query(&json!({
            "filter": { "type": "predicate", "value": predicate },
        })))
        .unwrap_err();
        refused_for(
            &error,
            if predicate["type"] == "title" {
                "vlaue"
            } else {
                "people"
            },
        );
    }
}

#[test]
fn a_filter_with_an_unknown_key_is_refused() {
    let error = serde_json::from_value::<Query>(item_query(&json!({
        "filter": { "type": "and", "value": [], "x": 1 },
    })))
    .unwrap_err();
    refused_for(&error, "x");
}

#[test]
fn a_view_command_refuses_an_unknown_field_in_every_part_it_carries() {
    let create = |part: &str, value: Value| {
        let mut command = json!({
            "type": "create_view",
            "name": "View",
            "kind": "list",
            "scope": { "type": "workspace" },
        });
        command[part] = value;
        serde_json::from_value::<Command>(command).unwrap_err()
    };
    refused_for(
        &create("scope", json!({ "type": "workspace", "project": 1 })),
        "project",
    );
    refused_for(
        &create("sort", json!([{ "key": { "type": "title" }, "dir": "x" }])),
        "dir",
    );
    refused_for(
        &create("sort", json!([{ "key": { "type": "rank", "field": 1 } }])),
        "field",
    );
    refused_for(
        &create("group_by", json!({ "type": "status", "field": 1 })),
        "field",
    );
    refused_for(
        &create("columns", json!([{ "type": "title", "field": 1 }])),
        "field",
    );
}

// No command or query carries a `FieldOption`: `CreateField` takes the names of its options, and
// the stored option (with its ID, rank and tombstone) is only ever part of an answer.
#[test]
fn the_options_of_a_new_field_are_names_and_never_option_records() {
    let error = serde_json::from_value::<Command>(json!({
        "type": "create_field",
        "name": "Size",
        "field_type": "single_select",
        "options": [{ "name": "S", "label": "S" }],
    }))
    .unwrap_err();
    assert!(error.to_string().contains("string"), "{error}");
}

// One sample of every variant of the domain enums a command or a query carries. The functions
// that number the variants have no wildcard arm, so a variant added to one of the enums does not
// compile until it is listed here, and then the walk below checks it.
fn predicate_number(predicate: &Predicate) -> usize {
    match predicate {
        Predicate::Title { .. } => 0,
        Predicate::Kind { .. } => 1,
        Predicate::Project { .. } => 2,
        Predicate::Parent { .. } => 3,
        Predicate::Status { .. } => 4,
        Predicate::StatusCategory { .. } => 5,
        Predicate::Assignee { .. } => 6,
        Predicate::Unassigned => 7,
        Predicate::Priority { .. } => 8,
        Predicate::NoPriority => 9,
        Predicate::StartDate { date } => 10 + date_number(date),
        Predicate::DueDate { date } => 14 + date_number(date),
        Predicate::Deleted { .. } => 18,
        Predicate::Custom { op, .. } => {
            19 + match op {
                CustomOp::IsEmpty => 0,
                CustomOp::Text { .. } => 1,
                CustomOp::Number { .. } => 2,
                CustomOp::Date { .. } => 3,
                CustomOp::Options { .. } => 4,
                CustomOp::People { .. } => 5,
                CustomOp::Checkbox { .. } => 6,
            }
        }
    }
}
fn date_number(date: &DateFilter) -> usize {
    match date {
        DateFilter::Before { .. } => 0,
        DateFilter::After { .. } => 1,
        DateFilter::Between { .. } => 2,
        DateFilter::Empty => 3,
    }
}
fn predicates() -> Vec<Predicate> {
    let date: keel_core::LocalDate = "2026-12-01".parse().unwrap();
    let dates = [
        DateFilter::Before { date },
        DateFilter::After { date },
        DateFilter::Between {
            from: date,
            to: date,
        },
        DateFilter::Empty,
    ];
    let ops = vec![
        CustomOp::IsEmpty,
        CustomOp::Text {
            op: keel_core::TextOp::Contains,
            value: "x".to_owned(),
        },
        CustomOp::Number {
            op: keel_core::Compare::Less,
            value: 1.5,
        },
        CustomOp::Date { date: dates[0] },
        CustomOp::Options {
            options: vec![id(11)],
        },
        CustomOp::People {
            people: vec![id(4)],
        },
        CustomOp::Checkbox { value: true },
    ];
    let mut all = vec![
        Predicate::Title {
            op: keel_core::TextOp::Equals,
            value: "x".to_owned(),
        },
        Predicate::Kind {
            kinds: vec![NodeKind::Task],
        },
        Predicate::Project {
            projects: vec![id(1)],
        },
        Predicate::Parent { parent: None },
        Predicate::Status {
            statuses: vec![id(3)],
        },
        Predicate::StatusCategory {
            categories: vec![StatusCategory::Done],
        },
        Predicate::Assignee {
            people: vec![id(4)],
        },
        Predicate::Unassigned,
        Predicate::Priority {
            priorities: vec![Priority::Low],
        },
        Predicate::NoPriority,
        Predicate::Deleted { deleted: false },
    ];
    all.extend(
        dates
            .iter()
            .map(|date| Predicate::StartDate { date: *date }),
    );
    all.extend(dates.iter().map(|date| Predicate::DueDate { date: *date }));
    all.extend(
        ops.into_iter()
            .map(|op| Predicate::Custom { field: id(5), op }),
    );

    let numbers: BTreeSet<usize> = all.iter().map(predicate_number).collect();
    assert_eq!(
        numbers,
        (0..26).collect::<BTreeSet<_>>(),
        "a sample is missing"
    );
    all
}

fn sort_keys() -> Vec<SortKey> {
    let all = vec![
        SortKey::Title,
        SortKey::Status,
        SortKey::Priority,
        SortKey::StartDate,
        SortKey::DueDate,
        SortKey::CreatedAt,
        SortKey::UpdatedAt,
        SortKey::DeletedAt,
        SortKey::Rank,
        SortKey::Tree,
        SortKey::Custom { field: id(5) },
    ];
    for key in &all {
        match key {
            SortKey::Title
            | SortKey::Status
            | SortKey::Priority
            | SortKey::StartDate
            | SortKey::DueDate
            | SortKey::CreatedAt
            | SortKey::UpdatedAt
            | SortKey::DeletedAt
            | SortKey::Rank
            | SortKey::Tree
            | SortKey::Custom { .. } => {}
        }
    }
    all
}

fn group_keys() -> Vec<keel_core::GroupKey> {
    use keel_core::GroupKey;
    let all = vec![
        GroupKey::Status,
        GroupKey::Assignee,
        GroupKey::Priority,
        GroupKey::Kind,
        GroupKey::Parent,
        GroupKey::Custom { field: id(5) },
    ];
    for key in &all {
        match key {
            GroupKey::Status
            | GroupKey::Assignee
            | GroupKey::Priority
            | GroupKey::Kind
            | GroupKey::Parent
            | GroupKey::Custom { .. } => {}
        }
    }
    all
}

fn column_keys() -> Vec<keel_core::ColumnKey> {
    use keel_core::ColumnKey;
    let all = vec![
        ColumnKey::Title,
        ColumnKey::Key,
        ColumnKey::Kind,
        ColumnKey::Status,
        ColumnKey::Assignees,
        ColumnKey::Priority,
        ColumnKey::StartDate,
        ColumnKey::DueDate,
        ColumnKey::CreatedAt,
        ColumnKey::UpdatedAt,
        ColumnKey::Custom { field: id(5) },
    ];
    for key in &all {
        match key {
            ColumnKey::Title
            | ColumnKey::Key
            | ColumnKey::Kind
            | ColumnKey::Status
            | ColumnKey::Assignees
            | ColumnKey::Priority
            | ColumnKey::StartDate
            | ColumnKey::DueDate
            | ColumnKey::CreatedAt
            | ColumnKey::UpdatedAt
            | ColumnKey::Custom { .. } => {}
        }
    }
    all
}

fn nested_commands() -> Vec<(&'static str, Command)> {
    let filter = Filter::And(vec![
        Filter::Or(predicates().into_iter().map(Filter::Predicate).collect()),
        Filter::Not(Box::new(Filter::Predicate(Predicate::Unassigned))),
    ]);
    let sort: Vec<SortSpec> = sort_keys()
        .into_iter()
        .map(|key| SortSpec {
            key,
            direction: Direction::Ascending,
        })
        .collect();
    let group_by = group_keys();
    let columns = column_keys();
    let mut commands = vec![
        (
            "view_create_workspace",
            Command::CreateView {
                name: "V".to_owned(),
                kind: keel_core::ViewKind::List,
                scope: keel_core::ViewScope::Workspace,
                filter: filter.clone(),
                sort: sort.clone(),
                group_by: None,
                columns: columns.clone(),
            },
        ),
        (
            "view_update_set",
            Command::UpdateView {
                id: id(9),
                filter: Patch::Set(filter),
                sort: Patch::Set(sort),
                group_by: Patch::Keep,
                columns: Patch::Set(columns),
            },
        ),
    ];
    commands.extend(group_by.into_iter().map(|key| {
        (
            "view_update_group",
            Command::UpdateView {
                id: id(9),
                filter: Patch::Keep,
                sort: Patch::Keep,
                group_by: Patch::Set(key),
                columns: Patch::Keep,
            },
        )
    }));
    commands
}

fn nested_queries() -> Vec<(&'static str, Query)> {
    let filter = Filter::Or(predicates().into_iter().map(Filter::Predicate).collect());
    let mut queries = vec![
        (
            "items",
            Query::Items(ItemQuery {
                filter: filter.clone(),
                sort: sort_keys()
                    .into_iter()
                    .map(|key| SortSpec {
                        key,
                        direction: Direction::Descending,
                    })
                    .collect(),
                page: Page {
                    limit: 5,
                    offset: 1,
                },
                include_deleted: true,
            }),
        ),
        (
            "search",
            Query::Search(SearchQuery {
                text: "plan".to_owned(),
                filter,
                page: Page::default(),
                include_deleted: false,
            }),
        ),
    ];
    for entity in [
        HistoryEntity::Workspace(id(12)),
        HistoryEntity::Person(id(4)),
        HistoryEntity::Workflow(id(2)),
        HistoryEntity::Field(id(5)),
        HistoryEntity::View(id(9)),
        HistoryEntity::Node(id(6)),
        HistoryEntity::Unplaced,
    ] {
        queries.push((
            "history",
            Query::History {
                entity,
                page: Page::default(),
            },
        ));
    }
    queries
}

// Every JSON object of a sample, at any depth, is given a key its type does not have: the
// command or query must be refused for that key. A type that a command or query carries and that
// reads leniently fails here for the sample that holds it. The maps whose keys are data (the
// values of `fields` and `mapping`, the `value` of `set_field_value`) are not types and are left
// alone.
fn paths_of_objects(value: &Value, path: &mut Vec<String>, found: &mut Vec<Vec<String>>) {
    match value {
        Value::Object(map) => {
            found.push(path.clone());
            for (key, inner) in map {
                let data = matches!(key.as_str(), "fields" | "mapping")
                    || (key == "value" && map.get("type") == Some(&json!("set_field_value")));
                if !data {
                    path.push(key.clone());
                    paths_of_objects(inner, path, found);
                    path.pop();
                }
            }
        }
        Value::Array(items) => {
            for (index, inner) in items.iter().enumerate() {
                path.push(index.to_string());
                paths_of_objects(inner, path, found);
                path.pop();
            }
        }
        _ => {}
    }
}

fn walk_objects<T: Serialize + DeserializeOwned>(what: &str, samples: Vec<(&'static str, T)>) {
    let mut objects = 0;
    for (name, sample) in samples {
        let value = serde_json::to_value(&sample).unwrap();
        let mut paths = Vec::new();
        paths_of_objects(&value, &mut Vec::new(), &mut paths);
        for path in paths {
            let mut changed = value.clone();
            let mut at = &mut changed;
            for step in &path {
                at = match at {
                    Value::Array(items) => &mut items[step.parse::<usize>().unwrap()],
                    other => &mut other[step.as_str()],
                };
            }
            at.as_object_mut()
                .unwrap()
                .insert("unexpected".to_owned(), json!(1));
            let error = serde_json::from_value::<T>(changed)
                .err()
                .unwrap_or_else(|| panic!("{what} {name}: `unexpected` at {path:?} was accepted"));
            assert!(
                error.to_string().contains("unexpected"),
                "{what} {name} at {path:?}: refused for another reason: {error}"
            );
            objects += 1;
        }
    }
    assert!(objects > 0);
}

#[test]
fn an_unknown_key_in_any_object_of_a_command_or_query_is_refused() {
    walk_objects("command", commands());
    walk_objects(
        "command",
        every_command()
            .into_iter()
            .map(|command| (command.name(), command))
            .collect(),
    );
    walk_objects("command", nested_commands());
    walk_objects("query", queries());
    walk_objects("query", nested_queries());
}

#[test]
fn an_unknown_field_is_named_with_where_it_is() {
    let error = serde_json::from_value::<Query>(item_query(&json!({
        "sort": [
            { "key": { "type": "title" } },
            { "key": { "type": "rank" }, "dir": "x" },
        ],
    })))
    .unwrap_err();
    assert!(
        error
            .to_string()
            .contains("unknown field `dir` in `sort[1]`"),
        "{error}"
    );

    let error = serde_json::from_value::<Command>(json!({
        "type": "rename_workspace",
        "name": "Home",
        "nmae": "Home",
    }))
    .unwrap_err();
    assert!(
        error.to_string().contains("unknown field `nmae`"),
        "{error}"
    );
}

#[test]
fn an_unknown_field_in_a_command_of_a_batch_is_refused() {
    let error = serde_json::from_value::<Command>(json!({
        "type": "batch",
        "commands": [
            { "type": "rename_workspace", "name": "Home" },
            {
                "type": "create_view",
                "name": "View",
                "kind": "list",
                "scope": { "type": "workspace", "project": 1 },
            },
        ],
    }))
    .unwrap_err();
    refused_for(&error, "project");
}

fn refused_as_repeated(error: &serde_json::Error, key: &str) {
    assert_eq!(
        error.classify(),
        serde_json::error::Category::Data,
        "{error}"
    );
    let message = error.to_string();
    assert!(
        message.contains(&format!("duplicate field `{key}`")),
        "not refused as a repeated key {key}: {message}"
    );
}

#[test]
fn a_command_that_repeats_a_key_is_refused_when_read_from_text() {
    // At the top of the command.
    let error = serde_json::from_str::<Command>(
        r#"{"type":"rename_workspace","name":"Home","name":"Work"}"#,
    )
    .unwrap_err();
    refused_as_repeated(&error, "name");

    // The repeated key is the tag.
    let error = serde_json::from_str::<Command>(
        r#"{"type":"rename_workspace","type":"rename_workspace","name":"Home"}"#,
    )
    .unwrap_err();
    refused_as_repeated(&error, "type");

    // Spelled differently in the text, the same key.
    let error = serde_json::from_str::<Command>(
        r#"{"type":"rename_workspace","name":"Home","n\u0061me":"Work"}"#,
    )
    .unwrap_err();
    refused_as_repeated(&error, "name");

    // In a nested payload object.
    let error = serde_json::from_str::<Command>(
        r#"{"type":"update_view","id":"018f0000-0000-7000-8000-000000000009",
            "sort":{"type":"set","value":[{"key":{"type":"title"},"dir":"asc","dir":"desc"}]}}"#,
    )
    .unwrap_err();
    refused_as_repeated(&error, "dir");

    // In a command of a batch.
    let error = serde_json::from_str::<Command>(
        r#"{"type":"batch","commands":[
            {"type":"rename_workspace","name":"Home"},
            {"type":"rename_workspace","name":"A","name":"B"}]}"#,
    )
    .unwrap_err();
    refused_as_repeated(&error, "name");

    // From the other readers of text.
    let text = r#"{"type":"rename_workspace","name":"Home","name":"Work"}"#;
    refused_as_repeated(
        &serde_json::from_slice::<Command>(text.as_bytes()).unwrap_err(),
        "name",
    );
    refused_as_repeated(
        &serde_json::from_reader::<_, Command>(text.as_bytes()).unwrap_err(),
        "name",
    );
}

#[test]
fn a_query_that_repeats_a_key_is_refused_when_read_from_text() {
    let error = serde_json::from_str::<Query>(
        r#"{"type":"list_projects","include_deleted":false,"include_deleted":true}"#,
    )
    .unwrap_err();
    refused_as_repeated(&error, "include_deleted");

    // Nested, in the page of an items query.
    let error = serde_json::from_str::<Query>(r#"{"type":"items","page":{"limit":10,"limit":20}}"#)
        .unwrap_err();
    refused_as_repeated(&error, "limit");

    // In a unit variant, which has no fields.
    let error = serde_json::from_str::<Query>(r#"{"type":"peers","type":"peers"}"#).unwrap_err();
    refused_as_repeated(&error, "type");
}

#[test]
fn free_form_data_that_repeats_a_key_is_refused_when_read_from_text() {
    let project = id::<NodeId>(1).to_string();
    let field = id::<keel_core::FieldId>(5).to_string();
    let status = id::<keel_core::StatusId>(3).to_string();
    let other = id::<keel_core::StatusId>(8).to_string();

    // The `fields` map of a new item, keyed by field ID.
    let error = serde_json::from_str::<Command>(&format!(
        r#"{{"type":"create_item","kind":"task","parent":"{project}","title":"T",
            "fields":{{"{field}":1,"{field}":2}}}}"#
    ))
    .unwrap_err();
    refused_as_repeated(&error, &field);

    // A key inside a value of that map.
    let error = serde_json::from_str::<Command>(&format!(
        r#"{{"type":"create_item","kind":"task","parent":"{project}","title":"T",
            "fields":{{"{field}":{{"a":1,"a":2}}}}}}"#
    ))
    .unwrap_err();
    refused_as_repeated(&error, "a");

    // The status mapping of a workflow change.
    let error = serde_json::from_str::<Command>(&format!(
        r#"{{"type":"set_project_workflow","project":"{project}",
            "workflow":"{workflow}","mapping":{{"{status}":"{other}","{status}":"{status}"}}}}"#,
        workflow = id::<keel_core::WorkflowId>(2),
    ))
    .unwrap_err();
    refused_as_repeated(&error, &status);

    // The value of a custom field, at any depth.
    for value in [r#"{"k":1,"k":2}"#, r#"[{"x":{"k":1,"k":2}}]"#] {
        let error = serde_json::from_str::<Command>(&format!(
            r#"{{"type":"set_field_value","item":"{item}","field":"{field}","value":{value}}}"#,
            item = id::<NodeId>(6),
        ))
        .unwrap_err();
        refused_as_repeated(&error, "k");
    }
}

// What is read from an already parsed value has one entry per key, and is read as before.
#[test]
fn a_value_that_is_already_parsed_is_read_as_before() {
    let text = r#"{"type":"rename_workspace","name":"Home","name":"Work"}"#;
    let parsed: Value = serde_json::from_str(text).unwrap();
    assert_eq!(
        serde_json::from_value::<Command>(parsed).unwrap(),
        Command::RenameWorkspace {
            name: "Work".to_owned()
        }
    );

    // Text without a repeated key is read the same way as the value parsed from it.
    for (name, command) in commands() {
        let text = serde_json::to_string(&command).unwrap();
        assert_eq!(
            serde_json::from_str::<Command>(&text).unwrap(),
            command,
            "{name}"
        );
    }
    for (name, query) in queries() {
        let text = serde_json::to_string(&query).unwrap();
        assert_eq!(
            serde_json::from_str::<Query>(&text).unwrap(),
            query,
            "{name}"
        );
    }
}

// What the serialized form leaves out or writes as `null`, and the maps and values whose keys are
// data, are read as before: only a key no type has is refused.
#[test]
fn what_a_client_may_leave_out_or_send_as_null_is_still_accepted() {
    let project = id::<NodeId>(1).to_string();
    let command = |value: Value| serde_json::from_value::<Command>(value).unwrap();
    for email in [
        json!({}),
        json!({ "email": null }),
        json!({ "email": "a@b.c" }),
    ] {
        let mut person = json!({ "type": "create_person", "kind": "agent", "display_name": "C" });
        person
            .as_object_mut()
            .unwrap()
            .extend(email.as_object().unwrap().clone());
        command(person);
    }
    // A task with every optional left out, and the same with each of them sent as `null`.
    let bare = json!({ "type": "create_item", "kind": "task", "parent": project, "title": "T" });
    command(bare.clone());
    let mut nulls = bare;
    nulls.as_object_mut().unwrap().extend(
        json!({
            "status": null, "start_date": null, "due_date": null, "priority": null,
            "assignees": [], "fields": {}, "place": { "type": "last" },
        })
        .as_object()
        .unwrap()
        .clone(),
    );
    command(nulls);
    // Free-form data: a map keyed by IDs whose values are any JSON, a value of any shape, a
    // status mapping.
    let field = id::<keel_core::FieldId>(5).to_string();
    command(json!({
        "type": "create_item", "kind": "task", "parent": project, "title": "T",
        "fields": { field.clone(): { "any": { "key": [1, { "at": null }] } } },
    }));
    command(json!({
        "type": "set_field_value", "item": id::<NodeId>(6).to_string(), "field": field,
        "value": { "whatever": { "nested": [{ "x": 1 }] } },
    }));
    command(json!({
        "type": "set_project_workflow", "project": project, "workflow": id::<keel_core::WorkflowId>(2).to_string(),
        "mapping": { id::<keel_core::StatusId>(3).to_string(): id::<keel_core::StatusId>(8).to_string() },
    }));
    // A query without its optional parts, and with a page that holds only some of its keys.
    for query in [
        json!({ "type": "items" }),
        json!({ "type": "items", "page": {}, "sort": [{ "key": { "type": "title" } }] }),
        json!({ "type": "list_fields", "project": null }),
    ] {
        serde_json::from_value::<Query>(query).unwrap();
    }
}

#[test]
fn the_types_of_the_csv_import_keep_their_json_form() {
    let tmp = TempDir::new();
    let mut core = create(&tmp.path("ws"));
    core.execute(&author(1), create_project("Alpha", "ALPHA"))
        .unwrap();
    let project = common::project_id(&core, "ALPHA");

    let sent = json!({
        "map": [{"column": "status", "target": ""}],
        "map_at": [{"position": 2, "column": "x", "target": ""}],
        "delimiter": ";",
    });
    let options: CsvImportOptions = serde_json::from_value(sent.clone()).unwrap();
    assert_eq!(serde_json::to_value(&options).unwrap(), sent);
    for refused in [
        json!({"map": [], "map_at": [], "delimiter": null, "ignore": []}),
        json!({"map": [{"column": "a", "target": "", "field": null}]}),
        json!({"map_at": [{"position": 0, "column": "a", "target": "", "at": 0}]}),
    ] {
        let error = serde_json::from_value::<CsvImportOptions>(refused.clone()).unwrap_err();
        assert!(
            error.to_string().contains("unknown field"),
            "{refused}: {error}"
        );
    }

    let csv = "title;status;x;priority\nA;Nowhere;1;high\nB;;2;\n";
    let planned = core
        .plan_csv_import(project, csv.as_bytes(), &CsvImportOptions::default())
        .unwrap();
    let mut value = serde_json::to_value(&planned).unwrap();
    assert_eq!(value["project"].take(), json!(project.to_string()));
    let row = |number: u64, title: &str, priority: Option<&str>| {
        json!({
            "row": number, "type": "task", "title": title, "parent": null, "status": null,
            "priority": priority, "assignees": [], "start_date": null, "due_date": null,
            "fields": [], "description": "",
        })
    };
    assert_eq!(
        value,
        json!({
            "project": null,
            "delimiter": ";",
            "columns": [
                {"column": "title", "kind": "fixed", "target": "title", "field": null},
                {"column": "status", "kind": "fixed", "target": "status", "field": null},
                {"column": "x", "kind": "unmapped", "target": null, "field": null},
                {"column": "priority", "kind": "fixed", "target": "priority", "field": null},
            ],
            "ignored_columns": ["x"],
            "rows": [row(2, "A", Some("high")), row(3, "B", None)],
            "problems": [{
                "row": 2,
                "column": "status",
                "reason": "no status of the project's workflow is named \"Nowhere\"",
            }],
        })
    );
    let ignored = core
        .plan_csv_import(project, csv.as_bytes(), &options)
        .unwrap();
    let shown = serde_json::to_value(&ignored).unwrap();
    assert_eq!(
        shown["columns"][1],
        json!({"column": "status", "kind": "ignored", "target": null, "field": null})
    );
    assert_eq!(
        shown["columns"][2],
        json!({"column": "x", "kind": "ignored", "target": null, "field": null})
    );

    let done = core.apply_csv_import(&author(1), &ignored).unwrap();
    let value = serde_json::to_value(&done).unwrap();
    assert_eq!(value.as_object().unwrap().len(), 2);
    assert_eq!(
        value["items"][0],
        json!({"row": 2, "id": done.items[0].id.to_string(), "key": "ALPHA-1"})
    );
    assert_eq!(
        value["executed"],
        serde_json::to_value(&done.executed).unwrap()
    );
}

/// The desktop shell takes and returns these, so each has a TypeScript type (ADR-0008).
#[cfg(feature = "specta")]
#[test]
fn the_types_of_the_csv_import_are_bound() {
    fn bound<T: specta::Type>() {}
    bound::<CsvImportOptions>();
    bound::<keel_core::CsvColumnMapping>();
    bound::<keel_core::CsvPositionMapping>();
    bound::<keel_core::CsvDelimiter>();
    bound::<keel_core::CsvImportPlan>();
    bound::<keel_core::CsvImportRow>();
    bound::<keel_core::CsvImportField>();
    bound::<keel_core::CsvImportColumn>();
    bound::<keel_core::CsvColumnKind>();
    bound::<keel_core::CsvImportParent>();
    bound::<keel_core::CsvProblem>();
    bound::<keel_core::CsvImported>();
    bound::<keel_core::CsvImportedItem>();
}
