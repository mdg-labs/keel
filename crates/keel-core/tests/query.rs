//! Item queries through `Core::query`: filters over built-in and custom fields, sorting with a
//! total order, paging, the read-time rules (a deleted status falls back, a value of another
//! type reads as empty), and what a query answers when the index cannot.
//!
//! `matches_reference` compares the index-backed answer with an in-memory evaluator written
//! from the rules alone (`support/reference.rs`) on random workspaces and random queries. Every
//! test works in a temporary directory it creates and removes.

#![allow(clippy::too_many_lines)]

mod common;
mod support;

mod query {
    use std::collections::BTreeMap;
    use std::fmt::Debug;
    use std::path::Path;
    use std::str::FromStr;
    use std::sync::atomic::{AtomicUsize, Ordering};
    use std::time::{Duration, Instant};

    use keel_core::{
        AuthorContext, ChangedEntity, Command, Compare, Core, CustomOp, DateFilter, Direction,
        FieldId, FieldRead, FieldType, Filter, FilterError, IdSourceExt, ItemPage, ItemQuery,
        KeelError, LocalDate, MAX_FILTER_DEPTH, MAX_PAGE_LIMIT, NewStatus, Node, NodeId, NodeKind,
        Page, Patch, PersonId, Place, Predicate, Priority, Query, QueryResult, SearchQuery,
        SeededIdSource, SortKey, SortSpec, StatusCategory, StatusId, TextOp, ValidationError,
        read_value,
    };
    use proptest::prelude::*;
    use proptest::test_runner::{Config, TestRunner};
    use serde_json::json;

    use crate::common::{
        TempDir, author, config, copy_dir, create, create_item, create_project, get_item, make,
        project_id, retitle, walked,
    };
    use crate::support::generator::{
        FIELD_TYPES, World, command, date, pick, seed, value_for, world,
    };
    use crate::support::reference::{RefRow, Reference};

    // ---- helpers -------------------------------------------------------------------------

    fn run(core: &mut Core, command: Command) -> keel_core::Executed {
        core.execute(&author(1), command).unwrap()
    }

    fn page_of(core: &Core, query: ItemQuery) -> ItemPage {
        match core.query(&Query::Items(query)).unwrap() {
            QueryResult::Items(page) => page,
            other => panic!("not items: {other:?}"),
        }
    }

    fn nodes(core: &Core, query: ItemQuery) -> Vec<Node> {
        page_of(core, query)
            .rows
            .into_iter()
            .map(|row| row.node)
            .collect()
    }

    /// The rows of a page as the reference gives them: what each is shown by.
    fn shown_by(page: &ItemPage) -> Vec<RefRow> {
        page.rows
            .iter()
            .map(|row| RefRow {
                id: row.node.id,
                shown_status: row.shown_status,
                shown_parent: row.shown_parent,
                project: row.project,
            })
            .collect()
    }

    fn ids(core: &Core, query: ItemQuery) -> Vec<NodeId> {
        nodes(core, query).into_iter().map(|node| node.id).collect()
    }

    fn titles(core: &Core, query: ItemQuery) -> Vec<String> {
        nodes(core, query)
            .into_iter()
            .map(|node| node.title)
            .collect()
    }

    fn all(limit: u32) -> Page {
        Page { limit, offset: 0 }
    }

    fn only(filter: Filter) -> ItemQuery {
        ItemQuery {
            filter,
            page: all(MAX_PAGE_LIMIT),
            ..ItemQuery::default()
        }
    }

    fn predicate(predicate: Predicate) -> Filter {
        Filter::Predicate(predicate)
    }

    fn sorted(key: SortKey, direction: Direction) -> ItemQuery {
        ItemQuery {
            sort: vec![SortSpec { key, direction }],
            page: all(MAX_PAGE_LIMIT),
            ..ItemQuery::default()
        }
    }

    fn unknown<T: FromStr>() -> T
    where
        T::Err: Debug,
    {
        "01900000-0000-7000-8000-00000000dead".parse().unwrap()
    }

    fn created_field(done: &keel_core::Executed) -> FieldId {
        match done.created.first() {
            Some(ChangedEntity::Field(field)) => *field,
            other => panic!("no field created: {other:?}"),
        }
    }

    fn item_with(
        core: &mut Core,
        parent: NodeId,
        title: &str,
        edit: impl FnOnce(&mut Command),
    ) -> NodeId {
        let mut create = create_item(NodeKind::Task, parent, title);
        edit(&mut create);
        crate::common::created_item(&run(core, create))
    }

    fn date_of(year: u16, month: u8, day: u8) -> LocalDate {
        LocalDate::new(year, month, day).unwrap()
    }

    // ---- the property --------------------------------------------------------------------

    /// What the random generator reached over a whole run, so that the property is known to
    /// have looked at the cases it is about.
    static FALLBACKS: AtomicUsize = AtomicUsize::new(0);
    static FOREIGN_STATUSES: AtomicUsize = AtomicUsize::new(0);
    static ADOPTED: AtomicUsize = AtomicUsize::new(0);
    static STALE: AtomicUsize = AtomicUsize::new(0);
    static DELETED: AtomicUsize = AtomicUsize::new(0);
    static NON_EMPTY: AtomicUsize = AtomicUsize::new(0);
    static SELECTIVE: AtomicUsize = AtomicUsize::new(0);
    static EMPTY_LISTS: AtomicUsize = AtomicUsize::new(0);

    const TITLES: [&str; 14] = [
        "item", "Item 1", "RETITLED", "e", "", "task", "Epic", "alpha", "É", "é", "same", "a%b",
        "a_b", "'",
    ];
    const NEW_TITLES: [&str; 8] = ["Éa", "éa", "SAME", "same", "Same", "a%b", "a_b", "O'Brien"];
    const TEXTS: [&str; 8] = [
        "v1",
        "V1",
        "v",
        "alpha",
        "Äpfel",
        "a%b",
        "https://example.com/1",
        "",
    ];
    const NUMBERS: [f64; 6] = [-3.0, 0.0, 1.0, 2.5, 7.0, 100.0];

    /// Builds queries from a stream of bytes and the world they are about, so that the values
    /// they name (statuses, people, options, nodes, fields) mostly exist and sometimes do not.
    struct Gen<'a> {
        bytes: &'a [u8],
        at: usize,
        world: &'a World,
    }

    impl Gen<'_> {
        fn byte(&mut self) -> u8 {
            let byte = self.bytes[self.at % self.bytes.len()];
            self.at += 1;
            byte
        }

        fn choose<T: Clone>(&mut self, items: &[T]) -> Option<T> {
            let at = self.byte();
            pick(items, at).cloned()
        }

        /// Up to `max` picks, none included: an empty list is a case on its own.
        fn some<T: Clone>(&mut self, items: &[T], max: u8) -> Vec<T> {
            let count = self.byte() % (max + 1);
            (0..count).filter_map(|_| self.choose(items)).collect()
        }

        /// A date the nodes hold, half of the time, so that the ends of a range meet real dates.
        fn day(&mut self) -> LocalDate {
            let (b, c) = (self.byte(), self.byte());
            let held: Vec<LocalDate> = self
                .world
                .everything()
                .iter()
                .flat_map(|node| [node.start_date, node.due_date])
                .flatten()
                .collect();
            match self.choose(&held) {
                Some(day) if b % 2 == 0 => day,
                _ => date_of(2026 + u16::from(b % 2), 1 + b % 12, 1 + c % 28),
            }
        }

        fn date_filter(&mut self) -> DateFilter {
            match self.byte() % 4 {
                0 => DateFilter::Before { date: self.day() },
                1 => DateFilter::After { date: self.day() },
                2 => DateFilter::Between {
                    from: self.day(),
                    to: self.day(),
                },
                _ => DateFilter::Empty,
            }
        }

        fn text_op(&mut self) -> TextOp {
            if self.byte().is_multiple_of(2) {
                TextOp::Contains
            } else {
                TextOp::Equals
            }
        }

        fn statuses(&self) -> Vec<StatusId> {
            let mut all: Vec<StatusId> = self
                .world
                .workflows
                .iter()
                .flat_map(|flow| flow.statuses.iter().map(|status| status.id))
                .collect();
            all.push(unknown());
            all
        }

        fn people(&self) -> Vec<PersonId> {
            let mut all: Vec<PersonId> = self.world.people.iter().map(|p| p.id).collect();
            all.push(unknown());
            all
        }

        fn custom_op(&mut self, field_type: FieldType, def: &keel_core::FieldDef) -> CustomOp {
            let kind = if self.byte().is_multiple_of(6) {
                // An operator that may not fit the field's type.
                [
                    FieldType::Text,
                    FieldType::Number,
                    FieldType::Date,
                    FieldType::SingleSelect,
                    FieldType::Person,
                    FieldType::Checkbox,
                    FieldType::Url,
                ][usize::from(self.byte()) % 7]
            } else {
                field_type
            };
            if self.byte().is_multiple_of(7) {
                return CustomOp::IsEmpty;
            }
            match kind {
                FieldType::Text | FieldType::Url => CustomOp::Text {
                    op: self.text_op(),
                    value: self.choose(&TEXTS).unwrap().to_owned(),
                },
                FieldType::Number => CustomOp::Number {
                    op: [
                        Compare::Equals,
                        Compare::Greater,
                        Compare::GreaterOrEqual,
                        Compare::Less,
                        Compare::LessOrEqual,
                    ][usize::from(self.byte()) % 5],
                    value: if self.byte().is_multiple_of(3) {
                        f64::from(self.byte())
                    } else {
                        self.choose(&NUMBERS).unwrap()
                    },
                },
                FieldType::Date => CustomOp::Date {
                    date: self.date_filter(),
                },
                FieldType::SingleSelect | FieldType::MultiSelect => {
                    let mut options: Vec<_> = def.options.iter().map(|option| option.id).collect();
                    options.push(unknown());
                    CustomOp::Options {
                        options: self.some(&options, 3),
                    }
                }
                FieldType::Person => CustomOp::People {
                    people: {
                        let people = self.people();
                        self.some(&people, 3)
                    },
                },
                FieldType::Checkbox => CustomOp::Checkbox {
                    value: self.byte().is_multiple_of(2),
                },
            }
        }

        fn field(&mut self) -> Option<(FieldId, FieldType, keel_core::FieldDef)> {
            let fields = &self.world.fields;
            let at = usize::from(self.byte()) % (fields.len() + 1);
            fields
                .get(at)
                .map(|def| (def.id, def.field_type, def.clone()))
        }

        fn predicate(&mut self) -> Predicate {
            let world = self.world;
            let everything: Vec<NodeId> = world.everything().iter().map(|node| node.id).collect();
            match self.byte() % 19 {
                0 | 1 => Predicate::Title {
                    op: self.text_op(),
                    value: self.choose(&TITLES).unwrap().to_owned(),
                },
                2 => Predicate::Kind {
                    kinds: self.some(
                        &[
                            NodeKind::Project,
                            NodeKind::Epic,
                            NodeKind::Task,
                            NodeKind::Subtask,
                        ],
                        2,
                    ),
                },
                3 => {
                    let mut projects: Vec<NodeId> = world.projects.iter().map(|p| p.id).collect();
                    projects.push(unknown());
                    Predicate::Project {
                        projects: self.some(&projects, 2),
                    }
                }
                4 => Predicate::Parent {
                    parent: if self.byte().is_multiple_of(5) {
                        None
                    } else {
                        self.choose(&everything)
                    },
                },
                5 | 6 => {
                    let statuses = self.statuses();
                    Predicate::Status {
                        statuses: self.some(&statuses, 3),
                    }
                }
                7 => Predicate::StatusCategory {
                    categories: self.some(
                        &[
                            StatusCategory::Todo,
                            StatusCategory::InProgress,
                            StatusCategory::Done,
                        ],
                        2,
                    ),
                },
                8 => {
                    let people = self.people();
                    Predicate::Assignee {
                        people: self.some(&people, 2),
                    }
                }
                9 => Predicate::Unassigned,
                10 => Predicate::Priority {
                    priorities: self.some(
                        &[
                            Priority::Low,
                            Priority::Medium,
                            Priority::High,
                            Priority::Urgent,
                        ],
                        2,
                    ),
                },
                11 => Predicate::NoPriority,
                12 => Predicate::StartDate {
                    date: self.date_filter(),
                },
                13 => Predicate::DueDate {
                    date: self.date_filter(),
                },
                14 => Predicate::Deleted {
                    deleted: self.byte().is_multiple_of(2),
                },
                _ => match self.field() {
                    Some((field, field_type, def)) => Predicate::Custom {
                        field,
                        op: self.custom_op(field_type, &def),
                    },
                    None => Predicate::Custom {
                        field: unknown(),
                        op: if self.byte().is_multiple_of(2) {
                            CustomOp::IsEmpty
                        } else {
                            CustomOp::Checkbox { value: true }
                        },
                    },
                },
            }
        }

        fn filter(&mut self, depth: usize) -> Filter {
            if depth >= 3 {
                return Filter::Predicate(self.predicate());
            }
            match self.byte() % 8 {
                0 => Filter::And(
                    (0..self.byte() % 4)
                        .map(|_| self.filter(depth + 1))
                        .collect(),
                ),
                1 => Filter::Or(
                    (0..self.byte() % 4)
                        .map(|_| self.filter(depth + 1))
                        .collect(),
                ),
                2 => Filter::Not(Box::new(self.filter(depth + 1))),
                _ => Filter::Predicate(self.predicate()),
            }
        }

        fn sort(&mut self) -> Vec<SortSpec> {
            (0..self.byte() % 4)
                .map(|_| {
                    let key = match self.byte() % 12 {
                        0 => SortKey::Title,
                        1 => SortKey::Status,
                        2 => SortKey::Priority,
                        3 => SortKey::StartDate,
                        4 => SortKey::DueDate,
                        5 => SortKey::CreatedAt,
                        6 => SortKey::UpdatedAt,
                        7 => SortKey::Rank,
                        8 => SortKey::DeletedAt,
                        9 => SortKey::Tree,
                        _ => match self.field() {
                            Some((field, ..)) => SortKey::Custom { field },
                            None => SortKey::Custom { field: unknown() },
                        },
                    };
                    let direction = if self.byte().is_multiple_of(2) {
                        Direction::Ascending
                    } else {
                        Direction::Descending
                    };
                    SortSpec { key, direction }
                })
                .collect()
        }

        fn query(&mut self) -> ItemQuery {
            ItemQuery {
                filter: self.filter(0),
                sort: self.sort(),
                page: Page {
                    limit: [1, 3, 10, 100, 1_000][usize::from(self.byte()) % 5],
                    offset: [0, 0, 0, 2, 5, 50][usize::from(self.byte()) % 6],
                },
                include_deleted: self.byte().is_multiple_of(3),
            }
        }
    }

    /// The setup every case starts from, after `seed`: a field of every type enabled for the
    /// project, a second workflow, people on items, dates, priorities and values.
    fn scaffold(core: &mut Core) {
        let alpha = project_id(core, "ALPHA");
        run(
            core,
            Command::CreatePerson {
                kind: keel_core::PersonKind::Agent,
                display_name: "Robot".to_owned(),
                email: None,
            },
        );
        for (at, field_type) in FIELD_TYPES.into_iter().enumerate() {
            let done = run(
                core,
                Command::CreateField {
                    name: format!("Field {at}"),
                    field_type,
                    options: if field_type.has_options() {
                        vec!["Red".to_owned(), "Green".to_owned(), "Blue".to_owned()]
                    } else {
                        Vec::new()
                    },
                },
            );
            run(
                core,
                Command::EnableFieldForProject {
                    field: created_field(&done),
                    project: alpha,
                },
            );
        }
        let standard = world(core).workflows[0].id;
        for (name, category) in [
            ("Backlog", StatusCategory::Todo),
            ("Review", StatusCategory::InProgress),
            ("Shipped", StatusCategory::Done),
        ] {
            run(
                core,
                Command::AddStatus {
                    workflow: standard,
                    name: name.to_owned(),
                    category,
                    color: "gray".to_owned(),
                    after: None,
                },
            );
        }
        run(
            core,
            Command::CreateWorkflow {
                name: "Alt".to_owned(),
                statuses: [
                    ("Open", StatusCategory::Todo),
                    ("Doing", StatusCategory::InProgress),
                    ("Closed", StatusCategory::Done),
                ]
                .into_iter()
                .map(|(name, category)| NewStatus {
                    name: name.to_owned(),
                    category,
                    color: "gray".to_owned(),
                })
                .collect(),
            },
        );
        for at in 0..4 {
            make(core, NodeKind::Task, alpha, &format!("Extra {at}"));
        }
        let view = world(core);
        let people: Vec<PersonId> = view.live_people().iter().map(|p| p.id).collect();
        let mut commands = Vec::new();
        for (at, (item, _)) in view.nodes.iter().enumerate() {
            let n = u8::try_from(at).unwrap();
            commands.push(Command::UpdateItem {
                id: item.id,
                title: None,
                start_date: if at % 3 == 0 {
                    Patch::Set(date(n, n))
                } else {
                    Patch::Keep
                },
                due_date: Patch::Set(date_of(2027, 1 + n % 12, 1 + (n * 5) % 28)),
                priority: match at % 5 {
                    0 => Patch::Set(Priority::High),
                    1 => Patch::Set(Priority::Low),
                    2 => Patch::Set(Priority::Urgent),
                    _ => Patch::Keep,
                },
            });
            commands.push(Command::SetAssignees {
                id: item.id,
                persons: people
                    .iter()
                    .skip(at % 3)
                    .copied()
                    .take(at % 2 + 1)
                    .collect(),
            });
            for (k, field) in view.fields.iter().enumerate() {
                if (at + k) % 3 != 0 {
                    commands.push(Command::SetFieldValue {
                        item: item.id,
                        field: field.id,
                        value: Some(value_for(
                            &view,
                            field,
                            n,
                            u8::try_from(k).unwrap() + 3,
                            u32::from(n),
                        )),
                    });
                }
            }
        }
        run(core, Command::Batch { commands });
    }

    /// Replaces a few titles with ones that differ only in case, in accents or by a wildcard
    /// character, so that sorts have ties and matching has near misses.
    fn decorate(core: &mut Core, bytes: &mut Gen<'_>) {
        let view = world(core);
        let items: Vec<NodeId> = view.nodes.iter().map(|(node, _)| node.id).collect();
        for _ in 0..4 {
            let (Some(id), Some(title)) = (bytes.choose(&items), bytes.choose(&NEW_TITLES)) else {
                continue;
            };
            let _ = core.execute(&author(1), retitle(id, title));
        }
    }

    /// Two replicas change the workspace at once and one takes in the other's changes: a
    /// status is deleted while an item moves onto it, a project switches workflow while an
    /// item moves to a status of the old one, a field's type changes while an item gets a value
    /// of the old type. The merged document holds what no command could write.
    fn fork(core: Core, dir: &Path, replica_dir: &Path, bytes: &mut Gen<'_>) -> Core {
        drop(core);
        copy_dir(dir, replica_dir);
        let mut a = Core::open(dir, config(1, 700)).unwrap();
        let mut b = Core::open(replica_dir, config(2, 701)).unwrap();
        // What `b` has that `a` lacks, which includes the repairs `b` made when it opened.
        let since = a.version().unwrap();
        let view = world(&a);
        let alpha = view.projects[0].clone();
        let items: Vec<&Node> = view
            .nodes
            .iter()
            .filter(|(node, _)| view.project_of(node.id).map(|p| p.id) == Some(alpha.id))
            .filter(|(node, _)| !view.hidden(node.id))
            .map(|(node, _)| node)
            .collect();
        let mode = bytes.byte() % 4;
        let item = bytes.choose(&items);
        if let (Some(item), Some(old)) = (item, view.workflow(Some(&alpha))) {
            let live = old.live_statuses();
            match mode {
                0 => {
                    let status = bytes.choose(&live);
                    let to = bytes.choose(&live);
                    if let (Some(status), Some(to)) = (status, to) {
                        let _ = b.execute(
                            &author(2),
                            Command::SetStatus {
                                id: item.id,
                                status: status.id,
                            },
                        );
                        let _ = a.execute(
                            &author(1),
                            Command::DeleteStatus {
                                status: status.id,
                                move_items_to: to.id,
                            },
                        );
                    }
                }
                1 => {
                    let others: Vec<_> = view
                        .live_workflows()
                        .into_iter()
                        .filter(|flow| flow.id != old.id)
                        .collect();
                    if let (Some(new), Some(status)) = (bytes.choose(&others), bytes.choose(&live))
                    {
                        let targets = new.live_statuses();
                        let mapping: BTreeMap<StatusId, StatusId> = old
                            .statuses
                            .iter()
                            .enumerate()
                            .map(|(at, status)| (status.id, targets[at % targets.len()].id))
                            .collect();
                        // Several edits, so that this replica's write of the status is the
                        // later one when the two meet, and the item holds a status of the
                        // old workflow in the merged document.
                        for hop in [live[0], live[live.len() - 1], live[0], status] {
                            let _ = b.execute(
                                &author(2),
                                Command::SetStatus {
                                    id: item.id,
                                    status: hop.id,
                                },
                            );
                        }
                        let _ = a.execute(
                            &author(1),
                            Command::SetProjectWorkflow {
                                project: alpha.id,
                                workflow: new.id,
                                mapping,
                            },
                        );
                    }
                }
                3 => {
                    // One replica deletes an epic while the other moves a task under it: the
                    // task is not marked, so the merged document has a live node under a
                    // deleted one.
                    let epics: Vec<&&Node> = items
                        .iter()
                        .filter(|node| node.kind == NodeKind::Epic && node.is_live())
                        .collect();
                    if let Some(epic) = bytes.choose(&epics) {
                        let tasks: Vec<&&Node> = items
                            .iter()
                            .filter(|node| {
                                node.kind == NodeKind::Task
                                    && node.is_live()
                                    && view.parent_of(node.id) != Some(epic.id)
                            })
                            .collect();
                        if let Some(task) = bytes.choose(&tasks) {
                            let _ = b.execute(
                                &author(2),
                                Command::MoveItem {
                                    id: task.id,
                                    new_parent: epic.id,
                                    place: Place::Last,
                                },
                            );
                            let _ = a.execute(&author(1), Command::DeleteItem { id: epic.id });
                        }
                    }
                }
                _ => {
                    let enabled: Vec<_> = view
                        .live_fields()
                        .into_iter()
                        .filter(|field| alpha.enabled_fields.contains(&field.id))
                        .collect();
                    if let Some(field) = bytes.choose(&enabled) {
                        // An item without a value for the field: the type change leaves it
                        // alone, so the other replica's value is the only write to it.
                        let bare: Vec<&&Node> = items
                            .iter()
                            .filter(|node| !node.field_values.contains_key(&field.id))
                            .collect();
                        let item = bytes.choose(&bare).unwrap_or(&item);
                        let (n, c) = (bytes.byte(), bytes.byte());
                        let old = FIELD_TYPES
                            .iter()
                            .position(|field_type| *field_type == field.field_type)
                            .unwrap();
                        let new_type = FIELD_TYPES[(old + 1 + usize::from(c) % 7) % 8];
                        let _ = b.execute(
                            &author(2),
                            Command::SetFieldValue {
                                item: item.id,
                                field: field.id,
                                value: Some(value_for(&view, field, n, c, 9_000)),
                            },
                        );
                        let _ = a.execute(
                            &author(1),
                            Command::ChangeFieldType {
                                field: field.id,
                                new_type,
                            },
                        );
                    }
                }
            }
        }
        let blob = b.export_updates_since(&since).unwrap();
        a.import_updates(&blob).unwrap();
        a
    }

    fn tally(view: &World, queries: &[(ItemQuery, usize)]) {
        let mut fallback = false;
        let mut foreign = false;
        let mut adopted = false;
        let mut stale = false;
        let mut deleted = false;
        for (node, parent) in &view.nodes {
            deleted |= !node.is_live();
            // A live task or epic whose parent is deleted is listed under the nearest live
            // ancestor.
            adopted |= node.is_live()
                && matches!(
                    node.kind,
                    keel_core::NodeKind::Task | keel_core::NodeKind::Epic
                )
                && view
                    .nodes
                    .iter()
                    .any(|(other, _)| other.id == *parent && !other.is_live());
            if let (Some(status), Some(flow)) =
                (node.status, view.workflow(view.project_of(node.id)))
            {
                fallback |= flow.status(status).is_none_or(|found| !found.is_live());
                // A status of another workflow than the project's.
                foreign |= flow.status(status).is_none()
                    && view
                        .workflows
                        .iter()
                        .any(|other| other.id != flow.id && other.status(status).is_some());
            }
            for (field_id, raw) in &node.field_values {
                if let Some(def) = view.fields.iter().find(|def| def.id == *field_id) {
                    stale |= read_value(def, raw) == FieldRead::Invalid;
                }
            }
        }
        FALLBACKS.fetch_add(usize::from(fallback), Ordering::Relaxed);
        FOREIGN_STATUSES.fetch_add(usize::from(foreign), Ordering::Relaxed);
        ADOPTED.fetch_add(usize::from(adopted), Ordering::Relaxed);
        STALE.fetch_add(usize::from(stale), Ordering::Relaxed);
        DELETED.fetch_add(usize::from(deleted), Ordering::Relaxed);
        let total = view.everything().len();
        for (query, found) in queries {
            NON_EMPTY.fetch_add(usize::from(*found > 0), Ordering::Relaxed);
            SELECTIVE.fetch_add(usize::from(*found > 0 && *found < total), Ordering::Relaxed);
            let empty_list = format!("{:?}", query.filter).contains("[]");
            EMPTY_LISTS.fetch_add(usize::from(empty_list), Ordering::Relaxed);
        }
    }

    /// A random workspace: the seed and the scaffold, random commands, retitles, and in most
    /// cases a second replica whose concurrent changes were merged in.
    fn random_workspace(ops: &[[u8; 4]], recipe: &[u8]) -> Result<(TempDir, Core), TestCaseError> {
        let tmp = TempDir::new();
        let dir = tmp.path("ws");
        let mut core = create(&dir);
        seed(&mut core);
        scaffold(&mut core);
        let mut counter = 0;
        for (at, op) in ops.iter().enumerate() {
            let Some(next) = command(&world(&core), &mut counter, *op) else {
                continue;
            };
            let name = next.name();
            match core.execute(&author(1), next) {
                Ok(_) | Err(KeelError::Validation(_) | KeelError::NotFound { .. }) => {}
                Err(other) => {
                    return Err(TestCaseError::fail(format!(
                        "command {at} ({name}): {other}"
                    )));
                }
            }
        }
        let view = world(&core);
        decorate(
            &mut core,
            &mut Gen {
                bytes: recipe,
                at: 0,
                world: &view,
            },
        );
        let core = if recipe[0].is_multiple_of(8) {
            core
        } else {
            let view = world(&core);
            fork(
                core,
                &dir,
                &tmp.path("replica"),
                &mut Gen {
                    bytes: recipe,
                    at: 3,
                    world: &view,
                },
            )
        };
        prop_assert!(core.index_is_current());
        Ok((tmp, core))
    }

    fn check(ops: &[[u8; 4]], recipe: &[u8]) -> Result<(), TestCaseError> {
        let (_tmp, mut core) = random_workspace(ops, recipe)?;
        let view = world(&core);
        let reference = Reference::new(&view);
        let mut generator = Gen {
            bytes: recipe,
            at: 7,
            world: &view,
        };
        let queries: Vec<ItemQuery> = (0..6).map(|_| generator.query()).collect();
        let mut tallied = Vec::new();
        for query in &queries {
            let wanted = reference.run(query);
            let (rows, total) = reference.rows(query);
            let page = page_of(&core, query.clone());
            prop_assert_eq!(&ids(&core, query.clone()), &wanted, "indexed {:?}", query);
            prop_assert_eq!(&shown_by(&page), &rows, "rows of {:?}", query);
            prop_assert_eq!(page.total, total as u64, "total of {:?}", query);
            tallied.push((query.clone(), wanted.len()));
        }
        tally(&view, &tallied);
        agree_on_every_node(&core, &reference)?;

        // The index goes unavailable: the document answers, and the answer is the same.
        core.fail_next_index_update();
        run(
            &mut core,
            Command::RenameWorkspace {
                name: "Renamed".to_owned(),
            },
        );
        prop_assert!(!core.index_is_current());
        for query in &queries {
            let page = page_of(&core, query.clone());
            let (rows, total) = reference.rows(query);
            prop_assert_eq!(
                ids(&core, query.clone()),
                reference.run(query),
                "from the document {:?}",
                query
            );
            prop_assert_eq!(
                &shown_by(&page),
                &rows,
                "rows from the document {:?}",
                query
            );
            prop_assert_eq!(
                page.total,
                total as u64,
                "total from the document {:?}",
                query
            );
        }
        agree_on_every_node(&core, &reference)?;
        Ok(())
    }

    /// `GetItem` and `ListChildren`, which read the document, give every node the facts the
    /// listing of the whole workspace gives it, and those are the reference's.
    fn agree_on_every_node(core: &Core, reference: &Reference<'_>) -> Result<(), TestCaseError> {
        let everything = page_of(
            core,
            ItemQuery {
                page: all(MAX_PAGE_LIMIT),
                ..ItemQuery::default()
            },
        );
        let (wanted, total) = reference.rows(&ItemQuery {
            page: all(MAX_PAGE_LIMIT),
            ..ItemQuery::default()
        });
        prop_assert_eq!(&shown_by(&everything), &wanted);
        prop_assert_eq!(everything.total, total as u64);
        for row in &everything.rows {
            let id = row.node.id;
            if row.node.kind != NodeKind::Project {
                let detail = get_item(core, id, false);
                let detail = detail.ok_or_else(|| TestCaseError::fail(format!("no item {id}")))?;
                prop_assert_eq!(&detail.node, &row.node);
                prop_assert_eq!(Some(detail.parent), row.shown_parent, "parent of {}", id);
                prop_assert_eq!(detail.shown_status, row.shown_status, "status of {}", id);
                prop_assert_eq!(detail.project, row.project, "project of {}", id);
            }
            let children = match core
                .query(&Query::ListChildren {
                    parent: id,
                    include_deleted: false,
                })
                .unwrap()
            {
                QueryResult::Items(children) => children,
                other => panic!("not items: {other:?}"),
            };
            prop_assert_eq!(children.total, children.rows.len() as u64);
            for child in &children.rows {
                let listed = everything
                    .rows
                    .iter()
                    .find(|listed| listed.node.id == child.node.id)
                    .ok_or_else(|| TestCaseError::fail(format!("{} not listed", child.node.id)))?;
                prop_assert_eq!(child, listed, "child {} of {}", child.node.id, id);
            }
        }
        Ok(())
    }

    /// `Query::Items` returns exactly the IDs, in exactly the order, of an evaluator written
    /// from the rules, on random workspaces (deleted nodes and statuses, merged states, changed
    /// field types with stale values, cleared values, non-ASCII and equal texts) and random
    /// filters, sorts and pages, both from the index and from the document.
    #[test]
    fn matches_reference() {
        let mut runner = TestRunner::new(Config {
            cases: 256,
            failure_persistence: None,
            ..Config::default()
        });
        let strategy = (
            proptest::collection::vec(any::<[u8; 4]>(), 1..24),
            proptest::collection::vec(any::<u8>(), 64..96),
        );
        runner
            .run(&strategy, |(ops, recipe)| check(&ops, &recipe))
            .unwrap();
        let reached = |counter: &AtomicUsize| counter.load(Ordering::Relaxed);
        println!(
            "reached over 256 cases: {} with an item on a deleted status, {} with a stale value,              {} with a deleted node; {} non-empty and {} selective answers, {} filters with an empty list",
            reached(&FALLBACKS),
            reached(&STALE),
            reached(&DELETED),
            reached(&NON_EMPTY),
            reached(&SELECTIVE),
            reached(&EMPTY_LISTS),
        );
        assert!(
            reached(&FALLBACKS) > 10,
            "items on deleted statuses: {}",
            reached(&FALLBACKS)
        );
        println!(
            "{} cases with a status of another workflow, {} with a node listed under the nearest live ancestor",
            reached(&FOREIGN_STATUSES),
            reached(&ADOPTED),
        );
        assert!(
            reached(&FOREIGN_STATUSES) > 3,
            "statuses of another workflow: {}",
            reached(&FOREIGN_STATUSES)
        );
        assert!(
            reached(&ADOPTED) > 3,
            "nodes under a deleted parent: {}",
            reached(&ADOPTED)
        );
        assert!(reached(&STALE) > 10, "stale values: {}", reached(&STALE));
        assert!(
            reached(&DELETED) > 10,
            "deleted nodes: {}",
            reached(&DELETED)
        );
        assert!(
            reached(&NON_EMPTY) > 300,
            "non-empty answers: {}",
            reached(&NON_EMPTY)
        );
        assert!(
            reached(&SELECTIVE) > 200,
            "selective answers: {}",
            reached(&SELECTIVE)
        );
        assert!(
            reached(&EMPTY_LISTS) > 50,
            "empty lists: {}",
            reached(&EMPTY_LISTS)
        );
    }

    // ---- built-in fields -----------------------------------------------------------------

    fn workspace_with_items() -> (TempDir, Core, NodeId) {
        let tmp = TempDir::new();
        let dir = tmp.path("ws");
        let mut core = create(&dir);
        run(&mut core, create_project("Keel", "KEEL"));
        let keel = project_id(&core, "KEEL");
        (tmp, core, keel)
    }

    #[test]
    fn sorting_orders_text_dates_and_ties_totally() {
        let (_tmp, mut core, keel) = workspace_with_items();
        let with_due = |due: Option<LocalDate>| {
            move |command: &mut Command| {
                if let Command::CreateItem { due_date, .. } = command {
                    *due_date = due;
                }
            }
        };
        item_with(&mut core, keel, "b", with_due(Some(date_of(2026, 3, 1))));
        item_with(&mut core, keel, "A", with_due(None));
        item_with(&mut core, keel, "a", with_due(Some(date_of(2026, 1, 1))));
        item_with(&mut core, keel, "B", with_due(Some(date_of(2026, 1, 1))));
        let q = |key, direction| titles(&core, sorted(key, direction));

        // ASCII letters fold for the order, then the exact text decides: A before a.
        assert_eq!(
            q(SortKey::Title, Direction::Ascending),
            ["A", "a", "B", "b", "Keel"]
        );
        assert_eq!(
            q(SortKey::Title, Direction::Descending),
            ["Keel", "b", "B", "a", "A"]
        );
        // Nothing sorts before something: the nodes without a due date come last either way,
        // and equal dates fall back to rank.
        assert_eq!(
            q(SortKey::DueDate, Direction::Ascending),
            ["a", "B", "b", "Keel", "A"]
        );
        assert_eq!(
            q(SortKey::DueDate, Direction::Descending),
            ["b", "a", "B", "Keel", "A"]
        );
        // No keys at all is rank order: the tree's own order of creation here.
        assert_eq!(
            titles(&core, ItemQuery::default()),
            ["Keel", "b", "A", "a", "B"]
        );
    }

    /// The tree key orders depth-first with siblings in the tree's order, which a move changes
    /// and `rank` does not; it reverses, pages, keeps its order under a filter and composes with
    /// other keys.
    #[test]
    fn the_tree_key_orders_depth_first_in_sibling_order() {
        let (_tmp, mut core, keel) = workspace_with_items();
        let first = make(&mut core, NodeKind::Epic, keel, "First");
        let second = make(&mut core, NodeKind::Epic, keel, "Second");
        let a = make(&mut core, NodeKind::Task, first, "a");
        let b = make(&mut core, NodeKind::Task, first, "b");
        make(&mut core, NodeKind::Subtask, a, "s");
        make(&mut core, NodeKind::Task, keel, "c");
        run(&mut core, create_project("Web", "WEB"));
        let web = project_id(&core, "WEB");
        make(&mut core, NodeKind::Task, web, "w");
        for (id, new_parent) in [(second, keel), (b, first)] {
            run(
                &mut core,
                Command::MoveItem {
                    id,
                    new_parent,
                    place: Place::First,
                },
            );
        }
        let tree = |direction| sorted(SortKey::Tree, direction);
        let wanted = ["Keel", "Second", "First", "b", "a", "s", "c", "Web", "w"];
        assert_eq!(titles(&core, tree(Direction::Ascending)), wanted);
        assert_eq!(ids(&core, tree(Direction::Ascending)), walked(&core, false));
        assert_ne!(
            titles(&core, sorted(SortKey::Rank, Direction::Ascending)),
            wanted,
            "a move keeps the rank"
        );
        let mut reversed = wanted;
        reversed.reverse();
        assert_eq!(titles(&core, tree(Direction::Descending)), reversed);

        let paged: Vec<String> = (0..5)
            .flat_map(|page| {
                titles(
                    &core,
                    ItemQuery {
                        page: Page {
                            limit: 2,
                            offset: page * 2,
                        },
                        ..tree(Direction::Ascending)
                    },
                )
            })
            .collect();
        assert_eq!(paged, wanted);

        let below_epics = ItemQuery {
            filter: predicate(Predicate::Kind {
                kinds: vec![NodeKind::Task, NodeKind::Subtask],
            }),
            ..tree(Direction::Ascending)
        };
        assert_eq!(titles(&core, below_epics), ["b", "a", "s", "c", "w"]);

        let composed = ItemQuery {
            sort: vec![
                SortSpec {
                    key: SortKey::Priority,
                    direction: Direction::Ascending,
                },
                SortSpec {
                    key: SortKey::Tree,
                    direction: Direction::Ascending,
                },
            ],
            ..tree(Direction::Ascending)
        };
        run(
            &mut core,
            Command::UpdateItem {
                id: a,
                title: None,
                start_date: Patch::Keep,
                due_date: Patch::Keep,
                priority: Patch::Set(Priority::Low),
            },
        );
        assert_eq!(
            titles(&core, composed),
            ["a", "Keel", "Second", "First", "b", "s", "c", "Web", "w"]
        );
    }

    /// A live item whose parent is deleted stands where `ListChildren` lists it: after the own
    /// children of its nearest live ancestor. With deleted nodes listed it stands where the
    /// tree keeps it.
    #[test]
    fn the_tree_key_places_an_item_under_a_deleted_parent_as_the_listing_does() {
        let (_tmp, mut core, keel) = workspace_with_items();
        let gone = make(&mut core, NodeKind::Epic, keel, "Gone");
        let kept = make(&mut core, NodeKind::Task, gone, "Kept");
        make(&mut core, NodeKind::Task, keel, "Own");
        run(&mut core, Command::DeleteItem { id: gone });
        run(&mut core, Command::RestoreItem { id: kept });
        let tree = |include_deleted| ItemQuery {
            include_deleted,
            ..sorted(SortKey::Tree, Direction::Ascending)
        };
        assert_eq!(titles(&core, tree(false)), ["Keel", "Own", "Kept"]);
        assert_eq!(ids(&core, tree(false)), walked(&core, false));
        assert_eq!(titles(&core, tree(true)), ["Keel", "Gone", "Kept", "Own"]);
        assert_eq!(ids(&core, tree(true)), walked(&core, true));
    }

    #[test]
    fn built_in_predicates_select_what_they_say() {
        let (_tmp, mut core, keel) = workspace_with_items();
        let ada = crate::common::person_id(&core, "Ada");
        let epic = make(&mut core, NodeKind::Epic, keel, "Epic");
        let urgent = item_with(&mut core, epic, "Urgent one", |command| {
            if let Command::CreateItem {
                priority,
                assignees,
                due_date,
                ..
            } = command
            {
                *priority = Some(Priority::Urgent);
                assignees.insert(ada);
                *due_date = Some(date_of(2026, 5, 1));
            }
        });
        let plain = make(&mut core, NodeKind::Task, keel, "Plain");
        let find = |filter| ids(&core, only(filter));

        assert_eq!(
            find(predicate(Predicate::Kind {
                kinds: vec![NodeKind::Epic]
            })),
            [epic]
        );
        assert_eq!(
            find(predicate(Predicate::Kind { kinds: vec![] })),
            Vec::<NodeId>::new()
        );
        assert_eq!(
            find(predicate(Predicate::Parent { parent: Some(epic) })),
            [urgent]
        );
        assert_eq!(find(predicate(Predicate::Parent { parent: None })), [keel]);
        assert_eq!(
            find(predicate(Predicate::Project {
                projects: vec![keel]
            })),
            [keel, epic, urgent, plain]
        );
        assert_eq!(
            find(predicate(Predicate::Assignee { people: vec![ada] })),
            [urgent]
        );
        assert_eq!(find(predicate(Predicate::Unassigned)), [keel, epic, plain]);
        assert_eq!(
            find(predicate(Predicate::Priority {
                priorities: vec![Priority::Urgent]
            })),
            [urgent]
        );
        assert_eq!(find(predicate(Predicate::NoPriority)), [keel, epic, plain]);
        let between = DateFilter::Between {
            from: date_of(2026, 5, 1),
            to: date_of(2026, 5, 1),
        };
        assert_eq!(
            find(predicate(Predicate::DueDate { date: between })),
            [urgent]
        );
        // Not is plain negation: a node without a due date is not "not before" anything.
        let before = predicate(Predicate::DueDate {
            date: DateFilter::Before {
                date: date_of(2026, 6, 1),
            },
        });
        assert_eq!(find(before.clone()), [urgent]);
        assert_eq!(find(Filter::Not(Box::new(before))), [keel, epic, plain]);
        assert_eq!(find(Filter::Or(vec![])), Vec::<NodeId>::new());
        assert_eq!(find(Filter::And(vec![])).len(), 4);
    }

    // ---- deleted nodes ---------------------------------------------------------------------

    #[test]
    fn deleted_nodes_and_their_subtrees_are_candidates_only_when_asked_for() {
        let (_tmp, mut core, keel) = workspace_with_items();
        let epic = make(&mut core, NodeKind::Epic, keel, "Epic");
        let below = make(&mut core, NodeKind::Task, epic, "Below the epic");
        let other = make(&mut core, NodeKind::Task, keel, "Other");
        let sibling = make(&mut core, NodeKind::Task, keel, "Sibling");
        run(&mut core, Command::DeleteItem { id: epic });
        run(&mut core, Command::DeleteItem { id: other });

        // By default a deleted node is not there, and neither is what its deletion marked: the
        // task below the epic.
        assert_eq!(ids(&core, only(Filter::default())), [keel, sibling]);
        assert_eq!(
            ids(&core, only(predicate(Predicate::Deleted { deleted: true }))),
            Vec::<NodeId>::new()
        );
        let with = |filter| ItemQuery {
            include_deleted: true,
            ..only(filter)
        };
        assert_eq!(
            ids(&core, with(Filter::default())),
            [keel, epic, below, other, sibling]
        );
        // `Deleted` picks the nodes that are deleted: the epic and the task it deleted with it.
        assert_eq!(
            ids(&core, with(predicate(Predicate::Deleted { deleted: true }))),
            [epic, below, other]
        );
        assert_eq!(
            ids(
                &core,
                with(predicate(Predicate::Deleted { deleted: false }))
            ),
            [keel, sibling]
        );

        run(&mut core, Command::RestoreItem { id: epic });
        assert_eq!(
            ids(&core, only(Filter::default())),
            [keel, epic, below, sibling]
        );
        assert_eq!(
            ids(
                &core,
                only(predicate(Predicate::Parent { parent: Some(epic) }))
            ),
            [below]
        );
    }

    #[test]
    fn the_time_of_deletion_orders_the_trash_whatever_the_last_edit_was() {
        let (_tmp, mut core, keel) = workspace_with_items();
        let oldest = make(&mut core, NodeKind::Task, keel, "Edited longest ago");
        let middle = make(&mut core, NodeKind::Task, keel, "Edited in between");
        let newest = make(&mut core, NodeKind::Task, keel, "Edited last");
        let live = make(&mut core, NodeKind::Task, keel, "Still here");
        run(&mut core, retitle(middle, "Edited in between, again"));
        run(&mut core, retitle(newest, "Edited last, again"));
        // The one edited longest ago is deleted last; deleting leaves `updated_at` as it was.
        for id in [newest, middle, oldest] {
            run(&mut core, Command::DeleteItem { id });
        }
        let trash = |key, direction| ItemQuery {
            filter: predicate(Predicate::Deleted { deleted: true }),
            include_deleted: true,
            ..sorted(key, direction)
        };

        assert_eq!(
            ids(&core, trash(SortKey::UpdatedAt, Direction::Descending)),
            [newest, middle, oldest],
            "the last edit orders them the other way round"
        );
        assert_eq!(
            ids(&core, trash(SortKey::DeletedAt, Direction::Descending)),
            [oldest, middle, newest]
        );
        assert_eq!(
            ids(&core, trash(SortKey::DeletedAt, Direction::Ascending)),
            [newest, middle, oldest]
        );

        // A node without a tombstone has no deletion time: it comes after the deleted ones in
        // both directions, in rank order.
        let everything = |direction| ItemQuery {
            include_deleted: true,
            ..sorted(SortKey::DeletedAt, direction)
        };
        assert_eq!(
            ids(&core, everything(Direction::Descending)),
            [oldest, middle, newest, keel, live]
        );
        assert_eq!(
            ids(&core, everything(Direction::Ascending)),
            [newest, middle, oldest, keel, live]
        );

        // Pages are windows of that order.
        let window = |offset| ItemQuery {
            page: Page { limit: 2, offset },
            ..trash(SortKey::DeletedAt, Direction::Descending)
        };
        assert_eq!(ids(&core, window(0)), [oldest, middle]);
        assert_eq!(ids(&core, window(2)), [newest]);

        // A restored item has no deletion time again, and a later deletion is the newest.
        run(&mut core, Command::RestoreItem { id: oldest });
        assert_eq!(
            ids(&core, trash(SortKey::DeletedAt, Direction::Descending)),
            [middle, newest]
        );
        run(&mut core, Command::DeleteItem { id: oldest });
        assert_eq!(
            ids(&core, trash(SortKey::DeletedAt, Direction::Descending)),
            [oldest, middle, newest]
        );
    }

    // ---- custom fields -----------------------------------------------------------------------

    #[test]
    fn custom_fields() {
        let (tmp, mut core, keel) = workspace_with_items();
        let ada = crate::common::person_id(&core, "Ada");
        run(
            &mut core,
            crate::common::create_person(keel_core::PersonKind::Human, "Bob"),
        );
        let bob = crate::common::person_id(&core, "Bob");
        let mut fields = BTreeMap::new();
        for (name, field_type) in [
            ("text", FieldType::Text),
            ("number", FieldType::Number),
            ("date", FieldType::Date),
            ("single", FieldType::SingleSelect),
            ("multi", FieldType::MultiSelect),
            ("person", FieldType::Person),
            ("checkbox", FieldType::Checkbox),
            ("url", FieldType::Url),
        ] {
            let options = if field_type.has_options() {
                vec!["Red".to_owned(), "Green".to_owned()]
            } else {
                Vec::new()
            };
            let done = run(
                &mut core,
                Command::CreateField {
                    name: name.to_owned(),
                    field_type,
                    options,
                },
            );
            let field = created_field(&done);
            run(
                &mut core,
                Command::EnableFieldForProject {
                    field,
                    project: keel,
                },
            );
            fields.insert(name, field);
        }
        let option = |core: &Core, field: FieldId, name: &str| {
            let def = world(core)
                .fields
                .into_iter()
                .find(|def| def.id == field)
                .unwrap();
            def.options
                .iter()
                .find(|option| option.name == name)
                .unwrap()
                .id
        };
        let (red, green) = (
            option(&core, fields["single"], "Red"),
            option(&core, fields["single"], "Green"),
        );
        let (m_red, m_green) = (
            option(&core, fields["multi"], "Red"),
            option(&core, fields["multi"], "Green"),
        );

        let one = make(&mut core, NodeKind::Task, keel, "One");
        let two = make(&mut core, NodeKind::Task, keel, "Two");
        let three = make(&mut core, NodeKind::Task, keel, "Three");
        let none = make(&mut core, NodeKind::Task, keel, "None");
        let set = |core: &mut Core, item, field: &str, value: serde_json::Value| {
            run(
                core,
                Command::SetFieldValue {
                    item,
                    field: fields[field],
                    value: Some(value),
                },
            );
        };
        set(&mut core, one, "text", json!("Hello World"));
        set(&mut core, two, "text", json!("hello"));
        set(&mut core, three, "text", json!("Äpfel"));
        set(&mut core, one, "number", json!(1.5));
        set(&mut core, two, "number", json!(10));
        set(&mut core, three, "number", json!(-4));
        set(&mut core, one, "date", json!("2026-01-10"));
        set(&mut core, two, "date", json!("2026-02-20"));
        set(&mut core, one, "single", json!(red));
        set(&mut core, two, "single", json!(green));
        set(&mut core, one, "multi", json!([m_red, m_green]));
        set(&mut core, two, "multi", json!([m_green]));
        set(&mut core, three, "multi", json!([]));
        set(&mut core, one, "person", json!(ada));
        set(&mut core, two, "person", json!(bob));
        set(&mut core, one, "checkbox", json!(true));
        set(&mut core, two, "checkbox", json!(false));
        set(&mut core, one, "url", json!("https://Example.com/A"));
        // A cleared value is no value.
        set(&mut core, three, "url", json!("https://example.com/b"));
        run(
            &mut core,
            Command::SetFieldValue {
                item: three,
                field: fields["url"],
                value: None,
            },
        );

        let find = |core: &Core, field: &str, op: CustomOp| {
            let found = ids(
                core,
                only(predicate(Predicate::Custom {
                    field: fields[field],
                    op,
                })),
            );
            found
                .into_iter()
                .filter(|id| ![keel].contains(id))
                .collect::<Vec<_>>()
        };
        let text = |op, value: &str| CustomOp::Text {
            op,
            value: value.to_owned(),
        };
        let number = |op, value| CustomOp::Number { op, value };

        // Text: equality and containment ignore the case of ASCII letters only.
        assert_eq!(find(&core, "text", text(TextOp::Equals, "HELLO")), [two]);
        assert_eq!(
            find(&core, "text", text(TextOp::Contains, "hello")),
            [one, two]
        );
        assert_eq!(
            find(&core, "text", text(TextOp::Contains, "äpfel")),
            Vec::<NodeId>::new()
        );
        assert_eq!(find(&core, "text", text(TextOp::Contains, "Äp")), [three]);
        assert_eq!(find(&core, "text", CustomOp::IsEmpty), [none]);
        // Number.
        assert_eq!(find(&core, "number", number(Compare::Equals, 10.0)), [two]);
        assert_eq!(find(&core, "number", number(Compare::Greater, 1.5)), [two]);
        assert_eq!(
            find(&core, "number", number(Compare::GreaterOrEqual, 1.5)),
            [one, two]
        );
        assert_eq!(find(&core, "number", number(Compare::Less, 1.5)), [three]);
        assert_eq!(
            find(&core, "number", number(Compare::LessOrEqual, 1.5)),
            [one, three]
        );
        assert_eq!(find(&core, "number", CustomOp::IsEmpty), [none]);
        // Date.
        let date_op = |date| CustomOp::Date { date };
        assert_eq!(
            find(
                &core,
                "date",
                date_op(DateFilter::Before {
                    date: date_of(2026, 2, 20)
                })
            ),
            [one]
        );
        assert_eq!(
            find(
                &core,
                "date",
                date_op(DateFilter::After {
                    date: date_of(2026, 1, 10)
                })
            ),
            [two]
        );
        assert_eq!(
            find(
                &core,
                "date",
                date_op(DateFilter::Between {
                    from: date_of(2026, 1, 10),
                    to: date_of(2026, 2, 20)
                })
            ),
            [one, two]
        );
        assert_eq!(
            find(&core, "date", date_op(DateFilter::Empty)),
            [three, none]
        );
        assert_eq!(find(&core, "date", CustomOp::IsEmpty), [three, none]);
        // Single and multi select: any of the options; a multi select without options is empty.
        assert_eq!(
            find(
                &core,
                "single",
                CustomOp::Options {
                    options: vec![green, unknown()]
                }
            ),
            [two]
        );
        assert_eq!(
            find(
                &core,
                "multi",
                CustomOp::Options {
                    options: vec![m_red]
                }
            ),
            [one]
        );
        assert_eq!(
            find(
                &core,
                "multi",
                CustomOp::Options {
                    options: vec![m_green]
                }
            ),
            [one, two]
        );
        assert_eq!(
            find(&core, "multi", CustomOp::Options { options: vec![] }),
            Vec::<NodeId>::new()
        );
        assert_eq!(find(&core, "multi", CustomOp::IsEmpty), [three, none]);
        // Person and checkbox: an unchecked box is a value.
        assert_eq!(
            find(&core, "person", CustomOp::People { people: vec![bob] }),
            [two]
        );
        assert_eq!(
            find(&core, "checkbox", CustomOp::Checkbox { value: false }),
            [two]
        );
        assert_eq!(
            find(&core, "checkbox", CustomOp::Checkbox { value: true }),
            [one]
        );
        assert_eq!(find(&core, "checkbox", CustomOp::IsEmpty), [three, none]);
        // URL reads as text; a cleared one is empty.
        assert_eq!(
            find(&core, "url", text(TextOp::Contains, "example.com/a")),
            [one]
        );
        assert_eq!(find(&core, "url", CustomOp::IsEmpty), [two, three, none]);
        // An operator that does not fit the field's type matches nothing, `IsEmpty` apart.
        assert_eq!(
            find(&core, "text", number(Compare::Equals, 1.0)),
            Vec::<NodeId>::new()
        );
        assert_eq!(
            find(&core, "number", text(TextOp::Contains, "")),
            Vec::<NodeId>::new()
        );
        assert_eq!(
            find(&core, "checkbox", CustomOp::People { people: vec![ada] }),
            Vec::<NodeId>::new()
        );
        // A field that does not exist has no value on any node.
        let ghost = |op| {
            ids(
                &core,
                only(predicate(Predicate::Custom {
                    field: unknown(),
                    op,
                })),
            )
        };
        assert_eq!(
            ghost(CustomOp::Checkbox { value: true }),
            Vec::<NodeId>::new()
        );
        assert_eq!(ghost(CustomOp::IsEmpty).len(), 5);

        // Sorting by a field: nothing sorts before something, a select by the option's place.
        let by = |field: &str, direction| {
            titles(
                &core,
                sorted(
                    SortKey::Custom {
                        field: fields[field],
                    },
                    direction,
                ),
            )
            .into_iter()
            .filter(|title| title != "Keel")
            .collect::<Vec<_>>()
        };
        assert_eq!(
            by("number", Direction::Ascending),
            ["Three", "One", "Two", "None"]
        );
        assert_eq!(
            by("number", Direction::Descending),
            ["Two", "One", "Three", "None"]
        );
        assert_eq!(
            by("single", Direction::Ascending),
            ["One", "Two", "Three", "None"]
        );
        assert_eq!(
            by("single", Direction::Descending),
            ["Two", "One", "Three", "None"]
        );
        assert_eq!(
            by("checkbox", Direction::Ascending),
            ["Two", "One", "Three", "None"]
        );
        assert_eq!(
            by("text", Direction::Ascending),
            ["Two", "One", "Three", "None"]
        );
        // A multi select and a person field have no order: rank decides.
        assert_eq!(
            by("multi", Direction::Descending),
            ["One", "Two", "Three", "None"]
        );

        // A value of another type than the field's now reads as empty: another replica sets a
        // text value on the field while this one turns the field into a number.
        let dir = tmp.path("ws");
        drop(core);
        let replica_dir = tmp.path("replica");
        copy_dir(&dir, &replica_dir);
        let mut a = Core::open(&dir, config(1, 501)).unwrap();
        let mut b = Core::open(&replica_dir, config(2, 502)).unwrap();
        let since = b.version().unwrap();
        b.execute(
            &author(2),
            Command::SetFieldValue {
                item: none,
                field: fields["text"],
                value: Some(json!("late")),
            },
        )
        .unwrap();
        run(
            &mut a,
            Command::ChangeFieldType {
                field: fields["text"],
                new_type: FieldType::Number,
            },
        );
        assert_eq!(find(&a, "number", CustomOp::IsEmpty), [none]);
        a.import_updates(&b.export_updates_since(&since).unwrap())
            .unwrap();
        // The text is in the document, tagged as text, and the field is a number now.
        let QueryResult::Item(Some(held)) = a
            .query(&Query::GetItem {
                id: none,
                include_deleted: false,
            })
            .unwrap()
        else {
            panic!("the item is gone");
        };
        assert!(held.node.field_values.contains_key(&fields["text"]));
        assert_eq!(find(&a, "text", CustomOp::IsEmpty), [one, two, three, none]);
        assert_eq!(
            find(&a, "text", number(Compare::Less, 1_000.0)),
            Vec::<NodeId>::new()
        );
        assert_eq!(
            find(&a, "text", text(TextOp::Contains, "late")),
            Vec::<NodeId>::new()
        );
    }

    // ---- the status a node is shown with -------------------------------------------------------

    fn standard_statuses(core: &Core) -> (StatusId, StatusId, StatusId) {
        let flow = &crate::common::list_workflows(core, false)[0];
        let by_category = |wanted| {
            flow.statuses
                .iter()
                .find(|status| status.category == wanted)
                .unwrap()
                .id
        };
        (
            by_category(StatusCategory::Todo),
            by_category(StatusCategory::InProgress),
            by_category(StatusCategory::Done),
        )
    }

    /// Two replicas change the same workspace; the first takes in what the second did.
    fn merged(
        tmp: &TempDir,
        core: Core,
        first: impl FnOnce(&mut Core),
        second: impl FnOnce(&mut Core),
    ) -> Core {
        let dir = tmp.path("ws");
        drop(core);
        let replica_dir = tmp.path("replica");
        copy_dir(&dir, &replica_dir);
        let mut a = Core::open(&dir, config(1, 601)).unwrap();
        let mut b = Core::open(&replica_dir, config(2, 602)).unwrap();
        let since = b.version().unwrap();
        second(&mut b);
        first(&mut a);
        a.import_updates(&b.export_updates_since(&since).unwrap())
            .unwrap();
        a
    }

    #[test]
    fn deleted_status_fallback() {
        let (tmp, mut core, keel) = workspace_with_items();
        let (todo, doing, done) = standard_statuses(&core);
        let workflow = crate::common::list_workflows(&core, false)[0].id;
        let review = match run(
            &mut core,
            Command::AddStatus {
                workflow,
                name: "Review".to_owned(),
                category: StatusCategory::InProgress,
                color: "blue".to_owned(),
                after: Some(doing),
            },
        )
        .created
        .as_slice()
        {
            [ChangedEntity::Workflow(_), ChangedEntity::Status(status)]
            | [ChangedEntity::Status(status)] => *status,
            other => panic!("not a status: {other:?}"),
        };
        let stuck = make(&mut core, NodeKind::Task, keel, "Stuck");
        let steady = make(&mut core, NodeKind::Task, keel, "Steady");
        let finished = make(&mut core, NodeKind::Task, keel, "Finished");
        run(
            &mut core,
            Command::SetStatus {
                id: finished,
                status: done,
            },
        );

        // One replica moves "Stuck" to Review while the other deletes Review.
        let core = merged(
            &tmp,
            core,
            |a| {
                a.execute(
                    &author(1),
                    Command::DeleteStatus {
                        status: review,
                        move_items_to: doing,
                    },
                )
                .unwrap();
            },
            |b| {
                b.execute(
                    &author(2),
                    Command::SetStatus {
                        id: stuck,
                        status: review,
                    },
                )
                .unwrap();
            },
        );
        let held = crate::common::item(&core, stuck).status;
        assert_eq!(
            held,
            Some(review),
            "the document keeps the status it was given"
        );

        let on =
            |statuses: Vec<StatusId>| ids(&core, only(predicate(Predicate::Status { statuses })));
        let in_category = |category| {
            ids(
                &core,
                only(predicate(Predicate::StatusCategory {
                    categories: vec![category],
                })),
            )
        };
        // It is shown with the first live status of its category, which is "In progress".
        assert_eq!(on(vec![doing]), [stuck]);
        assert_eq!(on(vec![review]), Vec::<NodeId>::new());
        assert_eq!(in_category(StatusCategory::InProgress), [stuck]);
        assert_eq!(on(vec![todo]), [steady]);
        assert_eq!(on(vec![done]), [finished]);
        assert_eq!(in_category(StatusCategory::Todo), [steady]);
        assert_eq!(in_category(StatusCategory::Done), [finished]);
        // Sorting by status uses the shown status too: "Stuck" is in the middle of the three.
        assert_eq!(
            titles(&core, sorted(SortKey::Status, Direction::Ascending)),
            ["Steady", "Stuck", "Finished", "Keel"]
        );
    }

    #[test]
    fn a_status_with_no_live_status_in_its_category_falls_back_to_the_first_todo() {
        let (tmp, mut core, keel) = workspace_with_items();
        let (todo, doing, done) = standard_statuses(&core);
        let stuck = make(&mut core, NodeKind::Task, keel, "Stuck");
        // The workflow keeps a live todo and done status but may lose its last in-progress one.
        let core = merged(
            &tmp,
            core,
            |a| {
                a.execute(
                    &author(1),
                    Command::DeleteStatus {
                        status: doing,
                        move_items_to: todo,
                    },
                )
                .unwrap();
            },
            |b| {
                b.execute(
                    &author(2),
                    Command::SetStatus {
                        id: stuck,
                        status: doing,
                    },
                )
                .unwrap();
            },
        );
        assert_eq!(crate::common::item(&core, stuck).status, Some(doing));
        assert_eq!(
            ids(
                &core,
                only(predicate(Predicate::Status {
                    statuses: vec![todo]
                }))
            ),
            [stuck]
        );
        assert_eq!(
            ids(
                &core,
                only(predicate(Predicate::StatusCategory {
                    categories: vec![StatusCategory::Todo]
                }))
            ),
            [stuck]
        );
        assert_eq!(
            ids(
                &core,
                only(predicate(Predicate::StatusCategory {
                    categories: vec![StatusCategory::InProgress, StatusCategory::Done]
                }))
            ),
            Vec::<NodeId>::new()
        );
        let _ = done;
    }

    #[test]
    fn a_status_of_the_previous_workflow_falls_back_to_the_first_status_of_its_category() {
        let (tmp, mut core, keel) = workspace_with_items();
        let (todo, doing, done) = standard_statuses(&core);
        let item = make(&mut core, NodeKind::Task, keel, "Moved");
        let alt = match run(
            &mut core,
            Command::CreateWorkflow {
                name: "Alt".to_owned(),
                statuses: [
                    ("Open", StatusCategory::Todo),
                    ("Closed", StatusCategory::Done),
                ]
                .into_iter()
                .map(|(name, category)| NewStatus {
                    name: name.to_owned(),
                    category,
                    color: "x".to_owned(),
                })
                .collect(),
            },
        )
        .created
        .first()
        {
            Some(ChangedEntity::Workflow(id)) => *id,
            other => panic!("{other:?}"),
        };
        let alt_flow = crate::common::list_workflows(&core, false)
            .into_iter()
            .find(|f| f.id == alt)
            .unwrap();
        let open = alt_flow.statuses[0].id;
        let closed = alt_flow.statuses[1].id;
        let old = crate::common::list_workflows(&core, false)[0].clone();
        let mapping: BTreeMap<StatusId, StatusId> = old
            .statuses
            .iter()
            .map(|status| (status.id, open))
            .collect();
        // One replica switches the project to "Alt" while the other moves the item in the old one.
        let core = merged(
            &tmp,
            core,
            |a| {
                a.execute(
                    &author(1),
                    Command::SetProjectWorkflow {
                        project: keel,
                        workflow: alt,
                        mapping,
                    },
                )
                .unwrap();
            },
            |b| {
                // Several edits, so that this replica's write of the status is the later one
                // when the two meet, whatever the order of the replicas' IDs.
                for status in [todo, doing, todo, doing, todo, doing, done] {
                    b.execute(&author(2), Command::SetStatus { id: item, status })
                        .unwrap();
                }
            },
        );
        assert_eq!(crate::common::item(&core, item).status, Some(done));
        // The old `done` status reads as the first live `done` status of "Alt", not as its
        // first `todo` status.
        let shown = |filter| ids(&core, only(filter));
        assert_eq!(
            shown(predicate(Predicate::Status {
                statuses: vec![closed]
            })),
            [item]
        );
        assert_eq!(
            shown(predicate(Predicate::StatusCategory {
                categories: vec![StatusCategory::Done]
            })),
            [item]
        );
        assert_eq!(
            shown(predicate(Predicate::Status {
                statuses: vec![open]
            })),
            Vec::<NodeId>::new()
        );
        assert_eq!(
            shown(predicate(Predicate::StatusCategory {
                categories: vec![StatusCategory::Todo]
            })),
            Vec::<NodeId>::new()
        );
    }

    // ---- paging -------------------------------------------------------------------------

    fn big_workspace(items: usize) -> (TempDir, Core, NodeId) {
        let (tmp, mut core, keel) = workspace_with_items();
        for chunk in (0..items).collect::<Vec<_>>().chunks(500) {
            let commands = chunk
                .iter()
                .map(|n| {
                    let mut create = create_item(NodeKind::Task, keel, &format!("Task {}", n % 40));
                    if let Command::CreateItem {
                        priority, due_date, ..
                    } = &mut create
                    {
                        *priority = [None, Some(Priority::Low), Some(Priority::High)][n % 3];
                        *due_date = Some(date_of(
                            2026,
                            1 + u8::try_from(n % 12).unwrap(),
                            1 + u8::try_from(n % 28).unwrap(),
                        ));
                    }
                    create
                })
                .collect();
            run(&mut core, Command::Batch { commands });
        }
        (tmp, core, keel)
    }

    /// Paging through 1,000 items with a sort full of ties (40 titles, 12 months) returns every
    /// item exactly once, in the order one big page has.
    #[test]
    fn pagination_stable() {
        let (_tmp, core, keel) = big_workspace(1_000);
        let query = |offset| ItemQuery {
            filter: Filter::Not(Box::new(predicate(Predicate::Kind {
                kinds: vec![NodeKind::Project],
            }))),
            sort: vec![
                SortSpec {
                    key: SortKey::Title,
                    direction: Direction::Ascending,
                },
                SortSpec {
                    key: SortKey::DueDate,
                    direction: Direction::Descending,
                },
            ],
            page: Page { limit: 50, offset },
            include_deleted: false,
        };
        let mut seen = Vec::new();
        for page in 0..21 {
            let found = ids(&core, query(page * 50));
            assert_eq!(found.len(), if page < 20 { 50 } else { 0 }, "page {page}");
            seen.extend(found);
        }
        assert_eq!(seen.len(), 1_000);
        let distinct: std::collections::BTreeSet<_> = seen.iter().collect();
        assert_eq!(distinct.len(), 1_000, "no item twice");
        assert!(!seen.contains(&keel));
        let whole = ItemQuery {
            page: all(MAX_PAGE_LIMIT),
            ..query(0)
        };
        assert_eq!(seen, ids(&core, whole));
        // A page past the end is empty, and the largest offset is accepted.
        assert_eq!(ids(&core, query(u32::MAX)), Vec::<NodeId>::new());
    }

    // ---- limits and the answer when the index cannot ---------------------------------------------

    #[test]
    fn a_query_beyond_the_limits_is_refused() {
        let (_tmp, core, _) = workspace_with_items();
        let too_deep =
            (0..MAX_FILTER_DEPTH).fold(Filter::default(), |inner, _| Filter::Not(Box::new(inner)));
        for (query, refusal) in [
            (only(too_deep), FilterError::TooDeep),
            (
                ItemQuery {
                    page: all(0),
                    ..ItemQuery::default()
                },
                FilterError::PageLimit,
            ),
            (
                ItemQuery {
                    page: all(MAX_PAGE_LIMIT + 1),
                    ..ItemQuery::default()
                },
                FilterError::PageLimit,
            ),
        ] {
            assert_eq!(
                core.query(&Query::Items(query)),
                Err(KeelError::Validation(ValidationError::Filter(refusal)))
            );
        }
    }

    /// A client sends the query as JSON: the item query sits next to the `type` tag, and every
    /// part but the tag may be left out.
    #[test]
    fn the_query_is_plain_data() {
        let query = Query::Items(ItemQuery {
            filter: predicate(Predicate::Title {
                op: TextOp::Contains,
                value: "x".to_owned(),
            }),
            sort: vec![SortSpec {
                key: SortKey::DueDate,
                direction: Direction::Descending,
            }],
            page: Page {
                limit: 5,
                offset: 10,
            },
            include_deleted: true,
        });
        let json = serde_json::to_value(&query).unwrap();
        assert_eq!(json["type"], "items");
        assert_eq!(json["page"]["limit"], 5);
        assert_eq!(serde_json::from_value::<Query>(json).unwrap(), query);
        assert_eq!(
            serde_json::from_str::<Query>(r#"{"type":"items"}"#).unwrap(),
            Query::Items(ItemQuery::default())
        );
    }

    #[test]
    fn the_document_answers_when_the_index_cannot() {
        let (tmp, mut core, keel) = workspace_with_items();
        let one = make(&mut core, NodeKind::Task, keel, "One");
        let query = || sorted(SortKey::Title, Direction::Ascending);
        assert_eq!(ids(&core, query()), [keel, one]);

        // The file records another process's document: this core's own state answers.
        let dir = tmp.path("ws");
        let mut other = Core::open(&dir, config(2, 800)).unwrap();
        other
            .execute(
                &author(2),
                create_item(NodeKind::Task, keel, "From the other"),
            )
            .unwrap();
        assert_eq!(titles(&core, query()), ["Keel", "One"]);
        assert_eq!(titles(&other, query()), ["From the other", "Keel", "One"]);
        let projects = |core: &Core| match core
            .query(&Query::ListProjects {
                include_deleted: false,
            })
            .unwrap()
        {
            QueryResult::Projects(projects) => {
                projects.into_iter().map(|p| p.id).collect::<Vec<_>>()
            }
            other => panic!("{other:?}"),
        };
        assert_eq!(projects(&core), [keel]);
        drop(other);

        // An index that failed to update is unavailable, and the document answers.
        core.fail_next_index_update();
        make(&mut core, NodeKind::Task, keel, "After the failure");
        assert!(!core.index_is_current());
        assert_eq!(titles(&core, query()), ["After the failure", "Keel", "One"]);
        assert_eq!(projects(&core), [keel]);
    }

    #[test]
    fn a_read_only_workspace_answers_from_the_document() {
        use keel_store::test_support::Migration;
        use keel_store::{PeerPolicy, Store};

        const TO_V2: &[Migration] = &[Migration {
            from: keel_store::CURRENT_SCHEMA_VERSION,
            to: keel_store::CURRENT_SCHEMA_VERSION + 1,
            name: "test-noop",
            apply: |_, _| Ok(()),
        }];
        let (tmp, mut core, keel) = workspace_with_items();
        make(&mut core, NodeKind::Task, keel, "One");
        drop(core);
        let dir = tmp.path("ws");
        let (newer, _) = Store::open_with_registry(
            &dir,
            &PeerPolicy::new(author(1)),
            &crate::common::ahead_of_this_build(TO_V2),
            &keel_core::SteppingClock::new(keel_core::Timestamp::from_millis(1_770_000_000_000), 1),
        )
        .unwrap();
        drop(newer);
        let core = Core::open(&dir, config(2, 5)).unwrap();
        assert!(core.is_read_only());
        assert!(!core.index_is_current());
        assert_eq!(
            titles(&core, sorted(SortKey::Title, Direction::Ascending)),
            ["Keel", "One"]
        );
        assert_eq!(
            titles(
                &core,
                only(predicate(Predicate::Title {
                    op: TextOp::Contains,
                    value: "on".to_owned()
                }))
            ),
            ["One"]
        );
    }

    // ---- the item a key resolves to ----------------------------------------------------------

    fn by_key(core: &Core, key: &str, include_deleted: bool) -> Option<keel_core::ItemDetail> {
        let asked = Query::ItemByKey {
            key: key.to_owned(),
            include_deleted,
        };
        match core.query(&asked).unwrap() {
            QueryResult::Item(item) => item.map(|item| *item),
            other => panic!("not an item: {other:?}"),
        }
    }

    fn id_by_key(core: &Core, key: &str, include_deleted: bool) -> Option<NodeId> {
        by_key(core, key, include_deleted).map(|detail| detail.node.id)
    }

    /// Replicas of one workspace, a project `KEEL` whose counter is at 7, that each create an
    /// item (so each holds `KEEL-7`) and then take in each other's changes until they agree,
    /// after the repairs that renumber the later items. Replica `at` writes as person `at + 1`
    /// with a clock that starts at `starts[at]` and IDs drawn from `seeds[at]`. Returns the
    /// items the replicas created, in replica order, and the project.
    fn collide(starts: &[i64], seeds: &[u64]) -> (TempDir, Vec<Core>, Vec<NodeId>, NodeId) {
        let tmp = TempDir::new();
        let base = tmp.path("r0");
        let mut first = create(&base);
        run(&mut first, create_project("Keel", "KEEL"));
        let keel = project_id(&first, "KEEL");
        for n in 1..=6 {
            make(&mut first, NodeKind::Task, keel, &format!("Existing {n}"));
        }
        drop(first);
        for at in 1..starts.len() {
            copy_dir(&base, &tmp.path(&format!("r{at}")));
        }
        let mut cores = Vec::new();
        let mut made = Vec::new();
        for (at, (start, seed)) in starts.iter().zip(seeds).enumerate() {
            let person = u32::try_from(at).unwrap() + 1;
            let config = keel_core::CoreConfig::new(author(person))
                .with_clock(keel_core::SteppingClock::new(
                    keel_core::Timestamp::from_millis(*start),
                    1_000,
                ))
                .with_ids(keel_core::SeededIdSource::new(*seed))
                .with_peer_ids(keel_core::SeededPeerIds::new(*seed));
            let mut core = Core::open(&tmp.path(&format!("r{at}")), config).unwrap();
            let done = core
                .execute(
                    &author(person),
                    create_item(NodeKind::Task, keel, &format!("From {at}")),
                )
                .unwrap();
            let id = crate::common::created_item(&done);
            assert_eq!(item_key(&core, id), "KEEL-7");
            made.push(id);
            cores.push(core);
        }
        settle(&mut cores);
        (tmp, cores, made, keel)
    }

    /// Every replica takes in what the others have until they all hold the same document.
    fn settle(cores: &mut [Core]) {
        for _ in 0..6 {
            for from in 0..cores.len() {
                for to in 0..cores.len() {
                    if from == to {
                        continue;
                    }
                    let since = cores[to].version().unwrap();
                    let blob = cores[from].export_updates_since(&since).unwrap();
                    cores[to].import_updates(&blob).unwrap();
                }
            }
        }
        for core in &*cores {
            assert_eq!(
                core.canonical_export().unwrap(),
                cores[0].canonical_export().unwrap(),
                "the replicas agree"
            );
            assert!(core.index_is_current());
        }
    }

    fn item_key(core: &Core, id: NodeId) -> String {
        get_item(core, id, true).unwrap().node.key.to_string()
    }

    /// The items of `made`, earliest first by `(created_at, id)`.
    fn by_creation(core: &Core, made: &[NodeId]) -> Vec<NodeId> {
        let mut order: Vec<_> = made
            .iter()
            .map(|id| {
                (
                    get_item(core, *id, true).unwrap().node.audit.created_at,
                    *id,
                )
            })
            .collect();
        order.sort();
        order.into_iter().map(|(_, id)| id).collect()
    }

    /// Texts that are not an item key, whatever the case, and that no spelling of a key reaches.
    const NOT_KEYS: [&str; 24] = [
        "",
        "KEEL",
        "keel",
        "KEEL-",
        "-1",
        "KEEL-0",
        "KEEL-01",
        "KEEL-+1",
        "KEEL--1",
        "KEEL-1 ",
        " KEEL-1",
        "KEEL-1\n",
        "KEEL-1-2",
        "KEEL 1",
        "KEEL-4294967296",
        "KEEL-\u{ff11}",
        "KEEL\u{2011}1",
        "K-1",
        "TOOLONGPREFIX-1",
        "K\u{131}EL-1",
        "KEEL-1' OR '1'='1",
        "KEEL-1; DROP TABLE nodes",
        "KEEL-%",
        "%-1",
    ];

    #[test]
    fn item_by_key() {
        let (_tmp, mut core, keel) = workspace_with_items();
        run(&mut core, create_project("Alpha", "ALPHA"));
        let alpha = project_id(&core, "ALPHA");
        let one = make(&mut core, NodeKind::Task, keel, "One");
        let two = make(&mut core, NodeKind::Task, keel, "Two");
        let epic = make(&mut core, NodeKind::Epic, keel, "Epic");
        let below = make(&mut core, NodeKind::Task, epic, "Below the epic");
        let other = make(&mut core, NodeKind::Task, alpha, "In Alpha");
        assert_eq!(
            [one, two, epic, below, other].map(|id| item_key(&core, id)),
            ["KEEL-1", "KEEL-2", "KEEL-3", "KEEL-4", "ALPHA-1"]
        );
        let found = |core: &Core, key: &str, include_deleted| id_by_key(core, key, include_deleted);

        // The current key, in any case: the detail is the one `GetItem` gives.
        for include_deleted in [false, true] {
            for spelled in ["KEEL-1", "keel-1", "Keel-1", "kEEL-1"] {
                assert_eq!(
                    found(&core, spelled, include_deleted),
                    Some(one),
                    "{spelled}"
                );
            }
            assert_eq!(found(&core, "ALPHA-1", include_deleted), Some(other));
            assert_eq!(
                by_key(&core, "keel-4", include_deleted),
                get_item(&core, below, include_deleted),
            );
        }
        // Nothing holds it, and what is not a key (also a project's prefix, which no item has).
        for include_deleted in [false, true] {
            for text in ["KEEL-99", "ZZZZ-1", "ALPHA-2", "KEEL-4294967295"]
                .into_iter()
                .chain(NOT_KEYS)
            {
                assert_eq!(found(&core, text, include_deleted), None, "{text:?}");
            }
        }
        assert!(core.index_is_current());

        // Letters that only Unicode upper-casing turns into ASCII ones do not read as ASCII
        // ones: the dotless i and the long s are not an `I` and an `S`.
        run(&mut core, create_project("Isle", "ISLE"));
        let isle = project_id(&core, "ISLE");
        let island = make(&mut core, NodeKind::Task, isle, "Island");
        assert_eq!(found(&core, "isle-1", false), Some(island));
        for text in ["\u{131}sle-1", "i\u{17f}le-1", "\u{131}\u{17f}LE-1"] {
            assert_eq!(found(&core, text, true), None, "{text:?}");
        }

        // A deleted item, and one deleted with the epic above it, are found only on request.
        run(&mut core, Command::DeleteItem { id: two });
        run(&mut core, Command::DeleteItem { id: epic });
        for gone in [two, epic, below] {
            let key = item_key(&core, gone);
            assert_eq!(found(&core, &key, false), None, "{key}");
            assert_eq!(
                by_key(&core, &key, true),
                get_item(&core, gone, true),
                "{key}"
            );
            assert_eq!(found(&core, &key.to_lowercase(), true), Some(gone));
        }
        assert_eq!(found(&core, "KEEL-1", false), Some(one));

        // What is below a deleted project is shown nowhere, though the items are not deleted
        // themselves; restoring the project shows them again.
        run(&mut core, Command::DeleteProject { id: alpha });
        assert_eq!(found(&core, "ALPHA-1", false), None);
        assert_eq!(found(&core, "ALPHA-1", true), Some(other));
        run(&mut core, Command::RestoreProject { id: alpha });
        assert_eq!(found(&core, "ALPHA-1", false), Some(other));
        assert!(core.index_is_current());
    }

    /// Two replicas create `KEEL-7` and the repair renumbers the later item: the old key is the
    /// keeper's current key and the renumbered item's alias, so it resolves to the keeper, and
    /// the renumbered item is found by its new key and by no other text.
    #[test]
    fn alias_resolves_after_duplicate_key_merge() {
        let (_tmp, cores, made, _keel) =
            collide(&[1_760_000_100_000, 1_760_000_200_000], &[11, 22]);
        for core in &cores {
            let order = by_creation(core, &made);
            let (keeper, renumbered) = (order[0], order[1]);
            assert_eq!(item_key(core, keeper), "KEEL-7");
            assert_eq!(item_key(core, renumbered), "KEEL-8");
            let aliases: Vec<String> = get_item(core, renumbered, false)
                .unwrap()
                .node
                .key_aliases
                .iter()
                .map(ToString::to_string)
                .collect();
            assert_eq!(
                aliases,
                ["KEEL-7"],
                "the repair kept the old key as an alias"
            );
            assert!(core.index_is_current());

            for include_deleted in [false, true] {
                assert_eq!(
                    by_key(core, "KEEL-7", include_deleted),
                    get_item(core, keeper, include_deleted),
                    "the old key resolves to the keeper"
                );
                assert_eq!(
                    by_key(core, "keel-8", include_deleted),
                    get_item(core, renumbered, include_deleted),
                    "the new key resolves to the renumbered item"
                );
                // By nothing else: no other text reaches the renumbered item, and in particular
                // not its alias, which is the keeper's current key.
                let reaching: Vec<String> = (0..=20)
                    .flat_map(|n| [format!("KEEL-{n}"), format!("keel-{n}")])
                    .chain(NOT_KEYS.map(str::to_owned))
                    .filter(|text| id_by_key(core, text, include_deleted) == Some(renumbered))
                    .collect();
                assert_eq!(reaching, ["KEEL-8", "keel-8"]);
            }
        }
    }

    /// With the keeper of `KEEL-7` deleted, the alias is the only live holder of the key: the
    /// choice of the candidates comes before the rule that a current key beats an alias.
    #[test]
    fn item_by_key_alias_of_a_live_item_when_the_current_key_is_deleted() {
        let (_tmp, mut cores, made, _keel) =
            collide(&[1_760_000_100_000, 1_760_000_200_000], &[11, 22]);
        let order = by_creation(&cores[0], &made);
        let (keeper, renumbered) = (order[0], order[1]);
        cores[0]
            .execute(&author(1), Command::DeleteItem { id: keeper })
            .unwrap();
        settle(&mut cores);
        for core in &cores {
            assert_eq!(id_by_key(core, "KEEL-7", false), Some(renumbered));
            assert_eq!(id_by_key(core, "KEEL-7", true), Some(keeper));
            assert_eq!(id_by_key(core, "KEEL-8", false), Some(renumbered));
        }
        // And the other way round: the renumbered item deleted, the keeper live.
        cores[0]
            .execute(&author(1), Command::RestoreItem { id: keeper })
            .unwrap();
        cores[0]
            .execute(&author(1), Command::DeleteItem { id: renumbered })
            .unwrap();
        settle(&mut cores);
        for core in &cores {
            assert_eq!(id_by_key(core, "KEEL-7", false), Some(keeper));
            assert_eq!(id_by_key(core, "KEEL-7", true), Some(keeper));
            assert_eq!(id_by_key(core, "KEEL-8", false), None);
            assert_eq!(id_by_key(core, "KEEL-8", true), Some(renumbered));
        }
    }

    /// Three replicas create `KEEL-7`: two items are renumbered and both hold it as an alias.
    /// Once the keeper is deleted the alias resolves to the earlier of the two by
    /// `(created_at, id)`, and the clocks and seeds are chosen so that this is the one with the
    /// larger ID.
    #[test]
    fn item_by_key_alias_held_by_two_items() {
        let mut checked = false;
        for seed in 30..70 {
            let (_tmp, mut cores, made, _keel) = collide(
                &[1_760_000_100_000, 1_760_000_200_000, 1_760_000_300_000],
                &[11, 22, seed],
            );
            let (second, third) = (made[1], made[2]);
            if second < third {
                continue;
            }
            checked = true;
            cores[0]
                .execute(&author(1), Command::DeleteItem { id: made[0] })
                .unwrap();
            settle(&mut cores);
            for core in &cores {
                for id in [second, third] {
                    let aliases = get_item(core, id, true).unwrap().node.key_aliases;
                    assert!(aliases.iter().any(|alias| alias.to_string() == "KEEL-7"));
                }
                assert_eq!(by_creation(core, &[second, third]), [second, third]);
                assert_eq!(
                    id_by_key(core, "KEEL-7", false),
                    Some(second),
                    "the earlier by creation time, though the other has the smaller ID"
                );
                assert_eq!(id_by_key(core, "KEEL-7", true), Some(made[0]));
                for id in [second, third] {
                    // A key that is one item's current key and another's alias is the former's.
                    assert_eq!(id_by_key(core, &item_key(core, id), false), Some(id));
                }
            }
            break;
        }
        assert!(checked, "no seed gave the later item the smaller ID");
    }

    /// The same answers when the file records another document, and when an index update
    /// failed, so that the document answers.
    #[test]
    fn item_by_key_without_index() {
        let (tmp, mut cores, made, keel) = collide(
            &[1_760_000_100_000, 1_760_000_200_000, 1_760_000_300_000],
            &[11, 22, 33],
        );
        let alpha = {
            run(&mut cores[0], create_project("Alpha", "ALPHA"));
            project_id(&cores[0], "ALPHA")
        };
        let hidden = make(&mut cores[0], NodeKind::Task, alpha, "Hidden");
        let gone = make(&mut cores[0], NodeKind::Task, keel, "Gone");
        run(&mut cores[0], Command::DeleteItem { id: gone });
        let keeper = by_creation(&cores[0], &made)[0];
        run(&mut cores[0], Command::DeleteItem { id: keeper });
        run(&mut cores[0], Command::DeleteProject { id: alpha });
        let mut core = cores.swap_remove(0);
        drop(cores);

        let texts: Vec<String> = (1..=12)
            .flat_map(|n| [format!("KEEL-{n}"), format!("alpha-{n}")])
            .chain(NOT_KEYS.map(str::to_owned))
            .collect();
        let answers = |core: &Core| -> Vec<Option<keel_core::ItemDetail>> {
            texts
                .iter()
                .flat_map(|text| [false, true].map(|deleted| by_key(core, text, deleted)))
                .collect()
        };
        assert!(core.index_is_current());
        let with_index = answers(&core);
        assert!(with_index.iter().flatten().count() > 10);
        assert_eq!(id_by_key(&core, "ALPHA-1", false), None);
        assert_eq!(id_by_key(&core, "ALPHA-1", true), Some(hidden));

        // Another process wrote the file: it records a document this core does not hold.
        let dir = tmp.path("r0");
        let mut other = Core::open(&dir, config(9, 900)).unwrap();
        other
            .execute(
                &author(9),
                create_item(NodeKind::Task, keel, "From the other"),
            )
            .unwrap();
        assert_eq!(answers(&core), with_index);
        drop(other);

        // An index update that failed leaves the index unavailable.
        core.fail_next_index_update();
        run(
            &mut core,
            Command::RenameWorkspace {
                name: "Without the index".to_owned(),
            },
        );
        assert!(!core.index_is_current());
        assert_eq!(answers(&core), with_index);
    }

    /// A current key is ranked before an alias also when the alias holder was created earlier,
    /// which no repair produces (the keeper of a key is the earlier item): the state is written
    /// below the command layer. Both the index and the document answer so, with the item that
    /// holds the key as its current key deleted or not.
    #[test]
    fn item_by_key_ranks_a_current_key_before_an_earlier_alias() {
        let (tmp, mut core, keel) = workspace_with_items();
        let [early, _, late] = [(); 3].map(|()| make(&mut core, NodeKind::Task, keel, "Item"));
        drop(core);
        let dir = tmp.path("ws");
        let (mut store, _) =
            keel_store::Store::open(&dir, &keel_store::PeerPolicy::new(author(1))).unwrap();
        let key: keel_core::ItemKey = "KEEL-77".parse().unwrap();
        let id: keel_core::CommandId =
            keel_core::IdSourceExt::next_id(&keel_core::SeededIdSource::new(900));
        let meta = keel_domain::CommitMeta::new(
            id,
            author(1),
            "foreign",
            keel_core::Timestamp::from_millis(5),
        );
        store
            .command(&meta, |doc| {
                let mut holder = doc.get_node(late)?.unwrap();
                holder.key = keel_core::NodeKey::Item(key.clone());
                doc.put_node_fields(&holder)?;
                let mut earlier = doc.get_node(early)?.unwrap();
                earlier.key_aliases = vec![key.clone()];
                doc.put_node_fields(&earlier)
            })
            .unwrap();
        drop(store);
        let mut core = Core::open(&dir, config(1, 910)).unwrap();
        assert!(!core.is_read_only());
        assert!(core.index_is_current());
        let created = |core: &Core, id| get_item(core, id, true).unwrap().node.audit.created_at;
        assert!(created(&core, early) < created(&core, late));
        let answers = |core: &Core| {
            [false, true].map(|include_deleted| id_by_key(core, "keel-77", include_deleted))
        };
        assert_eq!(answers(&core), [Some(late), Some(late)]);
        run(&mut core, Command::DeleteItem { id: late });
        assert_eq!(answers(&core), [Some(early), Some(late)]);
        core.fail_next_index_update();
        run(&mut core, Command::RestoreItem { id: late });
        assert!(!core.index_is_current());
        assert_eq!(answers(&core), [Some(late), Some(late)]);
        core.fail_next_index_update();
        run(&mut core, Command::DeleteItem { id: late });
        assert!(!core.index_is_current());
        assert_eq!(answers(&core), [Some(early), Some(late)]);
    }

    /// What the cases of `item_by_key_matches_reference` reached, counted once per replica a
    /// case checks: it holds an alias; a key resolves to an item that does not have it as its
    /// current key; a key resolves differently with and without deleted items.
    static KEY_ALIASED: AtomicUsize = AtomicUsize::new(0);
    static KEY_BY_ALIAS: AtomicUsize = AtomicUsize::new(0);
    static KEY_FILTERED: AtomicUsize = AtomicUsize::new(0);

    /// Every text a key can be asked by in `core` is resolved as the reference resolves it, with
    /// and without deleted items, and to the detail `GetItem` gives.
    fn keys_agree(core: &Core, what: &str) -> Result<(), TestCaseError> {
        let view = world(core);
        let reference = Reference::new(&view);
        let mut texts = vec![
            "KEEL-99".to_owned(),
            " KEEL-7".to_owned(),
            "KEEL-07".to_owned(),
            "ALPHA-0".to_owned(),
        ];
        for (node, _) in &view.nodes {
            let keys = std::iter::once(node.key.to_string())
                .chain(node.key_aliases.iter().map(ToString::to_string));
            for key in keys {
                texts.push(key.to_lowercase());
                texts.push(key);
            }
        }
        let (mut aliased, mut by_alias, mut filtered) = (false, false, false);
        aliased |= view
            .nodes
            .iter()
            .any(|(node, _)| !node.key_aliases.is_empty());
        for text in &texts {
            let mut answers = [None, None];
            for (at, include_deleted) in [false, true].into_iter().enumerate() {
                let wanted = reference.item_by_key(text, include_deleted);
                let found = by_key(core, text, include_deleted);
                prop_assert_eq!(
                    found.as_ref().map(|detail| detail.node.id),
                    wanted,
                    "{} {:?} (deleted ones too: {})",
                    what,
                    text,
                    include_deleted
                );
                if let Some(found) = &found {
                    let same = get_item(core, found.node.id, include_deleted);
                    prop_assert_eq!(Some(found), same.as_ref());
                    by_alias |= found.node.key.to_string() != text.to_ascii_uppercase();
                }
                answers[at] = wanted;
            }
            // Deleted ones too gives another answer than without: the filter came first.
            filtered |= answers[0].is_some() && answers[0] != answers[1];
        }
        KEY_ALIASED.fetch_add(usize::from(aliased), Ordering::Relaxed);
        KEY_BY_ALIAS.fetch_add(usize::from(by_alias), Ordering::Relaxed);
        KEY_FILTERED.fetch_add(usize::from(filtered), Ordering::Relaxed);
        Ok(())
    }

    /// Two replicas of a workspace with two projects each create an item in `KEEL` (the same
    /// key) and run the first half of `ops` concurrently; after they merged and the repair
    /// renumbered the later item, the second half runs on the first replica, aimed at
    /// the items that hold or have held a key twice, and the replicas merge again. Every key and
    /// alias is then resolved from the index of each replica and from the document of the first.
    fn key_check(ops: &[[u8; 3]]) -> Result<(), TestCaseError> {
        let tmp = TempDir::new();
        let base = tmp.path("r0");
        let mut first = create(&base);
        run(&mut first, create_project("Keel", "KEEL"));
        run(&mut first, create_project("Alpha", "ALPHA"));
        let (keel, alpha) = (project_id(&first, "KEEL"), project_id(&first, "ALPHA"));
        for parent in [keel, alpha] {
            for n in 1..=2 {
                make(&mut first, NodeKind::Task, parent, &format!("Existing {n}"));
            }
        }
        make(&mut first, NodeKind::Epic, keel, "Epic");
        drop(first);
        copy_dir(&base, &tmp.path("r1"));
        let mut cores = vec![
            Core::open(&base, config(1, 11)).unwrap(),
            Core::open(&tmp.path("r1"), config(2, 22)).unwrap(),
        ];
        let (concurrent, later) = ops.split_at(ops.len() / 2);
        for (at, core) in cores.iter_mut().enumerate() {
            let who = author(u32::try_from(at).unwrap() + 1);
            core.execute(&who, create_item(NodeKind::Task, keel, "Same key"))
                .unwrap();
        }
        let projects = [keel, alpha];
        let step = |core: &mut Core, who: &AuthorContext, op: &[u8; 3], aimed: bool| {
            let view = world(core);
            let project = projects[usize::from(op[1] % 2)];
            let items: Vec<NodeId> = view.nodes.iter().map(|(node, _)| node.id).collect();
            // The items that have an alias and the ones whose key that alias was.
            let held: Vec<NodeId> = view
                .nodes
                .iter()
                .filter(|(node, _)| !node.key_aliases.is_empty())
                .flat_map(|(node, _)| {
                    let old = &node.key_aliases;
                    view.nodes
                        .iter()
                        .filter(move |(other, _)| {
                            other.id == node.id
                                || old
                                    .iter()
                                    .any(|alias| other.key.to_string() == alias.to_string())
                        })
                        .map(|(other, _)| other.id)
                })
                .collect();
            let pool = if aimed && !held.is_empty() {
                &held
            } else {
                &items
            };
            let item = pool[usize::from(op[2]) % pool.len()];
            let command = match op[0] % 6 {
                0 | 1 => create_item(NodeKind::Task, project, "New"),
                2 => Command::DeleteItem { id: item },
                3 => Command::RestoreItem { id: item },
                4 => Command::DeleteProject { id: project },
                _ => Command::RestoreProject { id: project },
            };
            let _ = core.execute(who, command);
        };
        for (at, op) in concurrent.iter().enumerate() {
            step(
                &mut cores[at % 2],
                &author(u32::try_from(at % 2).unwrap() + 1),
                op,
                false,
            );
        }
        settle(&mut cores);
        for op in later {
            step(&mut cores[0], &author(1), op, true);
        }
        settle(&mut cores);
        for (at, core) in cores.iter().enumerate() {
            keys_agree(core, &format!("replica {at} from the index"))?;
        }
        let core = &mut cores[0];
        core.fail_next_index_update();
        run(
            core,
            Command::RenameWorkspace {
                name: "Without the index".to_owned(),
            },
        );
        prop_assert!(!core.index_is_current());
        keys_agree(core, "from the document")
    }

    /// `Query::ItemByKey` resolves every key and alias, in any case, as an evaluator written
    /// from the rules does (`Reference::item_by_key`), from the index and from the document, on
    /// replicas that created the same key at once, deleted and restored items and projects, and
    /// merged. Every case holds a renumbered item, and the second half of each case deletes and
    /// restores the items that hold or have held a key twice, so that a deleted keeper with a
    /// live alias holder (the deleted-first rule) is reached in about one case in seven; the
    /// counts below fail the test only if the generator stops reaching it.
    #[test]
    fn item_by_key_matches_reference() {
        let mut runner = TestRunner::new(Config {
            cases: 96,
            failure_persistence: None,
            ..Config::default()
        });
        let strategy = proptest::collection::vec(any::<[u8; 3]>(), 4..16);
        runner.run(&strategy, |ops| key_check(&ops)).unwrap();
        let reached = |counter: &AtomicUsize| counter.load(Ordering::Relaxed);
        println!(
            "reached over 96 cases (3 replica checks each): {} with an alias, {} with a key resolved by an alias, {} with a key that deleted ones too change",
            reached(&KEY_ALIASED),
            reached(&KEY_BY_ALIAS),
            reached(&KEY_FILTERED),
        );
        assert!(
            reached(&KEY_ALIASED) > 200,
            "aliases: {}",
            reached(&KEY_ALIASED)
        );
        assert!(
            reached(&KEY_BY_ALIAS) >= 6,
            "keys resolved by an alias: {}",
            reached(&KEY_BY_ALIAS)
        );
        assert!(
            reached(&KEY_FILTERED) >= 6,
            "keys that the deleted ones change: {}",
            reached(&KEY_FILTERED)
        );
    }

    // ---- the rows of a page and the match count --------------------------------------------------

    static ROW_STATUS_DIFFERS: AtomicUsize = AtomicUsize::new(0);
    static ROW_PARENT_DIFFERS: AtomicUsize = AtomicUsize::new(0);

    /// Every node of the workspace as a listing shows it, with the match count.
    fn everything(core: &Core, include_deleted: bool) -> ItemPage {
        let page = page_of(
            core,
            ItemQuery {
                page: all(MAX_PAGE_LIMIT),
                include_deleted,
                ..ItemQuery::default()
            },
        );
        assert_eq!(
            page.total,
            page.rows.len() as u64,
            "the page holds every match"
        );
        assert!(page.rows.len() < MAX_PAGE_LIMIT as usize);
        page
    }

    /// A filter on the status, the parent or the project of a row returns the rows that say they
    /// have it, in the order of the listing, and nothing else.
    fn filters_follow_rows(ops: &[[u8; 4]], recipe: &[u8]) -> Result<(), TestCaseError> {
        let (_tmp, core) = random_workspace(ops, recipe)?;
        let view = world(&core);
        for include_deleted in [false, true] {
            let listed = everything(&core, include_deleted);
            let ask = |predicate: Predicate| {
                page_of(
                    &core,
                    ItemQuery {
                        filter: Filter::Predicate(predicate),
                        page: all(MAX_PAGE_LIMIT),
                        include_deleted,
                        ..ItemQuery::default()
                    },
                )
            };
            let wanted = |keep: &dyn Fn(&keel_core::ItemRow) -> bool| -> Vec<NodeId> {
                listed
                    .rows
                    .iter()
                    .filter(|row| keep(row))
                    .map(|row| row.node.id)
                    .collect()
            };
            let found = |page: &ItemPage| -> Vec<NodeId> {
                page.rows.iter().map(|row| row.node.id).collect()
            };

            ROW_STATUS_DIFFERS.fetch_add(
                usize::from(
                    listed.rows.iter().any(|row| {
                        row.node.status.is_some() && row.shown_status != row.node.status
                    }),
                ),
                Ordering::Relaxed,
            );
            ROW_PARENT_DIFFERS.fetch_add(
                usize::from(
                    !include_deleted
                        && listed.rows.iter().any(|row| {
                            view.nodes.iter().any(|(node, parent)| {
                                node.id == row.node.id && row.shown_parent != Some(*parent)
                            })
                        }),
                ),
                Ordering::Relaxed,
            );

            let mut statuses: std::collections::BTreeSet<StatusId> = view
                .workflows
                .iter()
                .flat_map(|flow| flow.statuses.iter().map(|status| status.id))
                .collect();
            statuses.extend(listed.rows.iter().filter_map(|row| row.shown_status));
            for status in statuses {
                let page = ask(Predicate::Status {
                    statuses: vec![status],
                });
                prop_assert_eq!(
                    found(&page),
                    wanted(&|row| row.shown_status == Some(status)),
                    "status {}, include_deleted {}",
                    status,
                    include_deleted
                );
                prop_assert_eq!(page.total, page.rows.len() as u64);
                prop_assert!(page.rows.iter().all(|row| row.shown_status == Some(status)));
            }
            let mut parents: std::collections::BTreeSet<Option<NodeId>> =
                listed.rows.iter().map(|row| row.shown_parent).collect();
            parents.insert(None);
            for parent in parents {
                let page = ask(Predicate::Parent { parent });
                prop_assert_eq!(
                    found(&page),
                    wanted(&|row| row.shown_parent == parent),
                    "parent {:?}, include_deleted {}",
                    parent,
                    include_deleted
                );
                prop_assert_eq!(page.total, page.rows.len() as u64);
            }
            let projects: std::collections::BTreeSet<NodeId> =
                listed.rows.iter().map(|row| row.project).collect();
            for project in projects {
                let page = ask(Predicate::Project {
                    projects: vec![project],
                });
                prop_assert_eq!(
                    found(&page),
                    wanted(&|row| row.project == project),
                    "project {}, include_deleted {}",
                    project,
                    include_deleted
                );
            }
        }
        Ok(())
    }

    /// On random workspaces (merged states with statuses that were deleted or belong to another
    /// workflow, nodes below deleted parents, deleted nodes), a node is returned by a filter on
    /// status S exactly when its row's `shown_status` is S, and likewise for the parent and the
    /// project.
    #[test]
    fn rows_match_filters() {
        let mut runner = TestRunner::new(Config {
            cases: 128,
            failure_persistence: None,
            ..Config::default()
        });
        let strategy = (
            proptest::collection::vec(any::<[u8; 4]>(), 1..24),
            proptest::collection::vec(any::<u8>(), 64..96),
        );
        runner
            .run(&strategy, |(ops, recipe)| {
                filters_follow_rows(&ops, &recipe)
            })
            .unwrap();
        let reached = |counter: &AtomicUsize| counter.load(Ordering::Relaxed);
        println!(
            "reached over 128 cases: {} with a shown status that is not the stored one, {} with a node shown under another parent than its own",
            reached(&ROW_STATUS_DIFFERS),
            reached(&ROW_PARENT_DIFFERS),
        );
        assert!(
            reached(&ROW_STATUS_DIFFERS) > 10,
            "rows shown with another status than the stored one: {}",
            reached(&ROW_STATUS_DIFFERS)
        );
        assert!(
            reached(&ROW_PARENT_DIFFERS) > 3,
            "rows shown under another parent: {}",
            reached(&ROW_PARENT_DIFFERS)
        );
    }

    /// Replica A deletes a status while replica B sets an item to it: after the merge the row
    /// shows the status of the same category that is still live, and the node keeps the one it was
    /// given. `GetItem` and `ListChildren` say the same, and so does a filter on either status.
    #[test]
    fn shown_status_after_status_delete_merge() {
        let (tmp, mut core, keel) = workspace_with_items();
        let (todo, doing, _done) = standard_statuses(&core);
        let workflow = crate::common::list_workflows(&core, false)[0].id;
        let review = match run(
            &mut core,
            Command::AddStatus {
                workflow,
                name: "Review".to_owned(),
                category: StatusCategory::InProgress,
                color: "blue".to_owned(),
                after: Some(doing),
            },
        )
        .created
        .as_slice()
        {
            [ChangedEntity::Workflow(_), ChangedEntity::Status(status)]
            | [ChangedEntity::Status(status)] => *status,
            other => panic!("not a status: {other:?}"),
        };
        let stuck = make(&mut core, NodeKind::Task, keel, "Stuck");
        let steady = make(&mut core, NodeKind::Task, keel, "Steady");
        let core = merged(
            &tmp,
            core,
            |a| {
                a.execute(
                    &author(1),
                    Command::DeleteStatus {
                        status: review,
                        move_items_to: doing,
                    },
                )
                .unwrap();
            },
            |b| {
                b.execute(
                    &author(2),
                    Command::SetStatus {
                        id: stuck,
                        status: review,
                    },
                )
                .unwrap();
            },
        );

        let listed = everything(&core, false);
        let row = |id: NodeId| {
            listed
                .rows
                .iter()
                .find(|row| row.node.id == id)
                .unwrap_or_else(|| panic!("{id} is not listed"))
        };
        assert_eq!(row(stuck).node.status, Some(review));
        assert_eq!(row(stuck).shown_status, Some(doing));
        assert_eq!(row(steady).node.status, Some(todo));
        assert_eq!(row(steady).shown_status, Some(todo));
        assert_eq!(row(stuck).shown_parent, Some(keel));
        assert_eq!(row(stuck).project, keel);
        // The project is no item: it has no status to show.
        assert_eq!(row(keel).shown_status, None);
        assert_eq!(row(keel).shown_parent, None);
        assert_eq!(row(keel).project, keel);

        let detail = get_item(&core, stuck, false).unwrap();
        assert_eq!(detail.node.status, Some(review));
        assert_eq!(detail.shown_status, Some(doing));
        assert_eq!(detail.project, keel);
        let QueryResult::Items(children) = core
            .query(&Query::ListChildren {
                parent: keel,
                include_deleted: false,
            })
            .unwrap()
        else {
            panic!("not items");
        };
        let child = children
            .rows
            .iter()
            .find(|row| row.node.id == stuck)
            .unwrap();
        assert_eq!(child.node.status, Some(review));
        assert_eq!(child.shown_status, Some(doing));

        let on = |status: StatusId| {
            page_of(
                &core,
                only(predicate(Predicate::Status {
                    statuses: vec![status],
                })),
            )
        };
        assert_eq!(on(doing).rows.len(), 1);
        assert_eq!(on(doing).rows[0].node.id, stuck);
        assert_eq!(on(review).rows.len(), 0);
        assert_eq!(on(review).total, 0);
    }

    /// A node below a deleted parent is shown under its nearest live ancestor by `GetItem`,
    /// `ListChildren` and a listing alike; with `include_deleted` it is under its parent.
    #[test]
    fn get_item_under_a_deleted_parent_reports_the_shown_parent() {
        let (tmp, mut core, keel) = workspace_with_items();
        let epic = make(&mut core, NodeKind::Epic, keel, "Epic");
        let task = make(&mut core, NodeKind::Task, keel, "Task");
        let core = merged(
            &tmp,
            core,
            |a| {
                a.execute(&author(1), Command::DeleteItem { id: epic })
                    .unwrap();
            },
            |b| {
                b.execute(
                    &author(2),
                    Command::MoveItem {
                        id: task,
                        new_parent: epic,
                        place: Place::Last,
                    },
                )
                .unwrap();
            },
        );

        let detail = get_item(&core, task, false).unwrap();
        assert_eq!(
            detail.parent, keel,
            "shown under the project, not the deleted epic"
        );
        assert_eq!(detail.project, keel);
        let listed = everything(&core, false);
        let row = listed.rows.iter().find(|row| row.node.id == task).unwrap();
        assert_eq!(row.shown_parent, Some(keel));
        assert!(listed.rows.iter().all(|row| row.node.id != epic));
        let QueryResult::Items(children) = core
            .query(&Query::ListChildren {
                parent: keel,
                include_deleted: false,
            })
            .unwrap()
        else {
            panic!("not items");
        };
        let child = children
            .rows
            .iter()
            .find(|row| row.node.id == task)
            .unwrap();
        assert_eq!(child.shown_parent, Some(keel));
        assert_eq!(
            ids(
                &core,
                only(predicate(Predicate::Parent { parent: Some(keel) }))
            ),
            [task]
        );

        // With deleted nodes, the tree is shown as it is.
        let detail = get_item(&core, task, true).unwrap();
        assert_eq!(detail.parent, epic);
        let listed = everything(&core, true);
        let row = listed.rows.iter().find(|row| row.node.id == task).unwrap();
        assert_eq!(row.shown_parent, Some(epic));
        assert_eq!(row.project, keel);
    }

    /// Paging through 1,000 matches with 50 rows a page reports 1,000 on every page, the pages
    /// past the last and the largest offset included, for an item query and for a search.
    #[test]
    fn total_counts_all_pages() {
        let (_tmp, core, _keel) = big_workspace(1_000);
        let query = |offset| ItemQuery {
            filter: predicate(Predicate::Kind {
                kinds: vec![NodeKind::Task],
            }),
            sort: vec![
                SortSpec {
                    key: SortKey::Title,
                    direction: Direction::Ascending,
                },
                SortSpec {
                    key: SortKey::DueDate,
                    direction: Direction::Descending,
                },
            ],
            page: Page { limit: 50, offset },
            include_deleted: false,
        };
        for page in 0..22 {
            let found = page_of(&core, query(page * 50));
            assert_eq!(found.total, 1_000, "page {page}");
            assert_eq!(
                found.rows.len(),
                if page < 20 { 50 } else { 0 },
                "page {page}"
            );
        }
        assert_eq!(page_of(&core, query(u32::MAX)).total, 1_000);

        let search = |offset| match core
            .query(&Query::Search(SearchQuery {
                text: "task".to_owned(),
                page: Page { limit: 50, offset },
                ..SearchQuery::default()
            }))
            .unwrap()
        {
            QueryResult::Items(page) => page,
            other => panic!("not items: {other:?}"),
        };
        for page in 0..22 {
            let found = search(page * 50);
            assert_eq!(found.total, 1_000, "search page {page}");
            assert_eq!(
                found.rows.len(),
                if page < 20 { 50 } else { 0 },
                "search page {page}"
            );
        }
        assert_eq!(search(u32::MAX).total, 1_000);

        // A query that matches nothing counts nothing; one that matches one counts one.
        let none = page_of(
            &core,
            only(predicate(Predicate::Title {
                op: TextOp::Equals,
                value: "no such title".to_owned(),
            })),
        );
        assert_eq!((none.rows.len(), none.total), (0, 0));
        let one = page_of(
            &core,
            ItemQuery {
                filter: predicate(Predicate::Kind {
                    kinds: vec![NodeKind::Project],
                }),
                page: all(5),
                ..ItemQuery::default()
            },
        );
        assert_eq!((one.rows.len(), one.total), (1, 1));
    }

    /// Every list answer is the same when the index file cannot answer and the document does:
    /// the rows, the shown fields, the order and the total.
    #[test]
    fn rows_without_index() {
        let (tmp, mut core, keel) = workspace_with_items();
        let (todo, doing, _done) = standard_statuses(&core);
        let workflow = crate::common::list_workflows(&core, false)[0].id;
        let review = match run(
            &mut core,
            Command::AddStatus {
                workflow,
                name: "Review".to_owned(),
                category: StatusCategory::InProgress,
                color: "blue".to_owned(),
                after: Some(doing),
            },
        )
        .created
        .as_slice()
        {
            [ChangedEntity::Workflow(_), ChangedEntity::Status(status)]
            | [ChangedEntity::Status(status)] => *status,
            other => panic!("not a status: {other:?}"),
        };
        let epic = make(&mut core, NodeKind::Epic, keel, "Epic");
        let adopted = make(&mut core, NodeKind::Task, keel, "Adopted");
        let stuck = make(&mut core, NodeKind::Task, keel, "Stuck");
        for title in ["Gone", "Same", "Same", "Same"] {
            make(&mut core, NodeKind::Task, keel, title);
        }
        let mut core = merged(
            &tmp,
            core,
            |a| {
                a.execute(&author(1), Command::DeleteItem { id: epic })
                    .unwrap();
                a.execute(
                    &author(1),
                    Command::DeleteStatus {
                        status: review,
                        move_items_to: doing,
                    },
                )
                .unwrap();
            },
            |b| {
                b.execute(
                    &author(2),
                    Command::MoveItem {
                        id: adopted,
                        new_parent: epic,
                        place: Place::Last,
                    },
                )
                .unwrap();
                b.execute(
                    &author(2),
                    Command::SetStatus {
                        id: stuck,
                        status: review,
                    },
                )
                .unwrap();
            },
        );
        let titled = |text: &str| SearchQuery {
            text: text.to_owned(),
            ..SearchQuery::default()
        };
        let questions: Vec<Query> = vec![
            Query::Items(ItemQuery::default()),
            Query::Items(ItemQuery {
                include_deleted: true,
                ..ItemQuery::default()
            }),
            Query::Items(ItemQuery {
                sort: vec![SortSpec {
                    key: SortKey::Status,
                    direction: Direction::Descending,
                }],
                page: Page {
                    limit: 2,
                    offset: 1,
                },
                ..only(predicate(Predicate::Status {
                    statuses: vec![todo, doing, review],
                }))
            }),
            Query::Items(ItemQuery {
                page: Page {
                    limit: 3,
                    offset: 1_000,
                },
                ..only(predicate(Predicate::Parent { parent: Some(keel) }))
            }),
            Query::Items(ItemQuery {
                page: Page {
                    limit: 0,
                    offset: 0,
                },
                ..ItemQuery::default()
            }),
            Query::Search(titled("same")),
            Query::Search(SearchQuery {
                page: Page {
                    limit: 1,
                    offset: 1,
                },
                ..titled("t")
            }),
            Query::Search(SearchQuery {
                page: Page {
                    limit: 5,
                    offset: 500,
                },
                ..titled("t")
            }),
            Query::Search(titled("-")),
            Query::ListChildren {
                parent: keel,
                include_deleted: false,
            },
            Query::ListChildren {
                parent: keel,
                include_deleted: true,
            },
            Query::ListChildren {
                parent: epic,
                include_deleted: false,
            },
            Query::GetItem {
                id: adopted,
                include_deleted: false,
            },
            Query::GetItem {
                id: adopted,
                include_deleted: true,
            },
            Query::GetItem {
                id: stuck,
                include_deleted: false,
            },
        ];
        // The rename below moves the version an item read carries; the rest of the answer is compared.
        let answers = |core: &Core| -> Vec<String> {
            questions
                .iter()
                .map(|question| {
                    let mut answer = core.query(question);
                    if let Ok(QueryResult::Item(Some(detail))) = &mut answer {
                        detail.version.clear();
                    }
                    format!("{answer:?}")
                })
                .collect()
        };
        let indexed = answers(&core);
        assert!(core.index_is_current());

        // The answers are not all empty, and the rows have what they are tested for.
        let page = page_of(&core, ItemQuery::default());
        let row = |id| page.rows.iter().find(|row| row.node.id == id).unwrap();
        assert_eq!(row(stuck).shown_status, Some(doing));
        assert_eq!(row(adopted).shown_parent, Some(keel));
        assert_eq!(page.total, 7);
        assert!(indexed[3].contains("total: 6"), "{}", indexed[3]);
        assert!(
            indexed[4].contains("Err"),
            "a page of 0 is refused: {}",
            indexed[4]
        );
        assert!(indexed[8].contains("total: 0"), "{}", indexed[8]);

        core.fail_next_index_update();
        run(
            &mut core,
            Command::RenameWorkspace {
                name: "Renamed".to_owned(),
            },
        );
        assert!(!core.index_is_current());
        let from_document = answers(&core);
        for (at, (left, right)) in indexed.iter().zip(&from_document).enumerate() {
            assert_eq!(left, right, "{:?}", questions[at]);
        }
    }

    // ---- the benchmark -----------------------------------------------------------------------

    /// A filter and a sort over 10,000 items that return 200 rows. Run with
    /// `cargo test --release -p keel-core --test query -- --ignored --nocapture benchmark`.
    #[test]
    #[ignore = "benchmark: run with --release -- --ignored"]
    fn benchmark_query_with_10k_items() {
        let (_tmp, core, _) = big_workspace(10_000);
        assert!(core.index_is_current());
        let query = ItemQuery {
            filter: Filter::And(vec![
                predicate(Predicate::Priority {
                    priorities: vec![Priority::High],
                }),
                predicate(Predicate::StatusCategory {
                    categories: vec![StatusCategory::Todo],
                }),
                predicate(Predicate::DueDate {
                    date: DateFilter::After {
                        date: date_of(2026, 3, 1),
                    },
                }),
                Filter::Not(Box::new(predicate(Predicate::Title {
                    op: TextOp::Contains,
                    value: "9".to_owned(),
                }))),
            ]),
            sort: vec![
                SortSpec {
                    key: SortKey::DueDate,
                    direction: Direction::Ascending,
                },
                SortSpec {
                    key: SortKey::Title,
                    direction: Direction::Descending,
                },
            ],
            page: all(200),
            include_deleted: false,
        };
        let mut times = Vec::new();
        for _ in 0..20 {
            let start = Instant::now();
            let found = ids(&core, query.clone());
            times.push(start.elapsed());
            assert_eq!(found.len(), 200);
        }
        times.sort();
        let (best, median, worst) = (times[0], times[times.len() / 2], times[times.len() - 1]);
        println!(
            "query of 200 rows from 10,000 items: best {best:?}, median {median:?}, worst {worst:?}"
        );
        assert!(
            median <= Duration::from_millis(50),
            "the query took {median:?}"
        );
    }

    /// 1,000 epics of 9 tasks each under one project: 10,000 items.
    fn deep_workspace() -> (TempDir, Core, NodeId) {
        let (tmp, mut core, keel) = workspace_with_items();
        let epics: Vec<NodeId> = (0..1_000)
            .collect::<Vec<_>>()
            .chunks(500)
            .flat_map(|chunk| {
                let commands = chunk
                    .iter()
                    .map(|n| create_item(NodeKind::Epic, keel, &format!("Epic {n}")))
                    .collect();
                run(&mut core, Command::Batch { commands })
                    .created
                    .into_iter()
                    .map(|created| match created {
                        ChangedEntity::Item(id) => id,
                        other => panic!("not an item: {other:?}"),
                    })
            })
            .collect();
        for chunk in epics.chunks(50) {
            let commands = chunk
                .iter()
                .flat_map(|epic| {
                    (0..9).map(|n| create_item(NodeKind::Task, *epic, &format!("Task {n}")))
                })
                .collect();
            run(&mut core, Command::Batch { commands });
        }
        (tmp, core, keel)
    }

    /// Every page of the items of `project` in the order of `key`.
    fn pages(core: &Core, project: NodeId, key: SortKey) -> Vec<keel_core::ItemRow> {
        let mut rows = Vec::new();
        loop {
            let page = page_of(
                core,
                ItemQuery {
                    filter: Filter::And(vec![
                        predicate(Predicate::Project {
                            projects: vec![project],
                        }),
                        Filter::Not(Box::new(predicate(Predicate::Kind {
                            kinds: vec![NodeKind::Project],
                        }))),
                    ]),
                    page: Page {
                        limit: MAX_PAGE_LIMIT,
                        offset: u32::try_from(rows.len()).unwrap(),
                    },
                    ..sorted(key, Direction::Ascending)
                },
            );
            rows.extend(page.rows);
            if rows.len() as u64 >= page.total {
                return rows;
            }
        }
    }

    /// The items of a project as an outline, read in rank order with the children of each
    /// parent that has more than one asked for on their own: the order they give.
    fn outline_by_parent(core: &Core, project: NodeId) -> Vec<NodeId> {
        fn walk(below: &BTreeMap<NodeId, Vec<NodeId>>, parent: NodeId, found: &mut Vec<NodeId>) {
            for child in below.get(&parent).into_iter().flatten() {
                found.push(*child);
                walk(below, *child, found);
            }
        }
        let mut below: BTreeMap<NodeId, Vec<NodeId>> = BTreeMap::new();
        for row in pages(core, project, SortKey::Rank) {
            below
                .entry(row.shown_parent.unwrap())
                .or_default()
                .push(row.node.id);
        }
        for (parent, rows) in &mut below {
            if rows.len() > 1 {
                *rows = crate::common::child_ids(core, *parent);
            }
        }
        let mut found = Vec::new();
        walk(&below, project, &mut found);
        found
    }

    /// The outline of 10,000 items under 1,000 parents, read with one `ListChildren` per parent
    /// and with the tree key. Run with
    /// `cargo test --release -p keel-core --test query -- --ignored --nocapture benchmark_tree`.
    #[test]
    #[ignore = "benchmark: run with --release -- --ignored"]
    fn benchmark_tree_order_with_10k_items() {
        let (_tmp, core, keel) = deep_workspace();
        assert!(core.index_is_current());
        let timed = |read: &dyn Fn() -> Vec<NodeId>| {
            let mut times = Vec::new();
            let mut found = Vec::new();
            for _ in 0..5 {
                let start = Instant::now();
                found = read();
                times.push(start.elapsed());
            }
            times.sort();
            (found, times[times.len() / 2])
        };
        let ids_by = |key| -> Vec<NodeId> {
            pages(&core, keel, key)
                .into_iter()
                .map(|row| row.node.id)
                .collect()
        };
        let (_, by_rank) = timed(&|| ids_by(SortKey::Rank));
        let (before, by_parent) = timed(&|| outline_by_parent(&core, keel));
        let (after, by_key) = timed(&|| ids_by(SortKey::Tree));
        println!(
            "outline of 10,000 items under 1,000 parents, median of 5: one list_children per parent {by_parent:?}, tree key {by_key:?} (the pages alone in rank order: {by_rank:?})"
        );
        assert_eq!(after.len(), 10_000);
        assert_eq!(after, before);
    }

    // ---- saved views ---------------------------------------------------------------------

    /// A folder of schema version 2: the committed fixture, written as a workspace folder.
    fn version_2_folder(tmp: &TempDir) -> std::path::PathBuf {
        let bytes = std::fs::read(
            Path::new(env!("CARGO_MANIFEST_DIR"))
                .join("..")
                .join("keel-store")
                .join("tests")
                .join("fixtures")
                .join("schema-v2.bin"),
        )
        .unwrap();
        let doc = keel_store::WorkspaceDoc::from_snapshot(&bytes).unwrap();
        let dir = tmp.path("v2");
        keel_store::Store::create(
            &dir,
            doc.workspace_id().unwrap(),
            &keel_core::SeededIdSource::new(7),
            &keel_core::FixedClock::new(keel_core::Timestamp::from_millis(1)),
        )
        .unwrap();
        std::fs::write(dir.join("doc").join("snapshot-1.bin"), bytes).unwrap();
        dir
    }

    fn list_views(
        core: &Core,
        scope: Option<NodeId>,
        include_deleted: bool,
    ) -> keel_core::ViewList {
        match core
            .query(&Query::ListViews {
                scope,
                include_deleted,
            })
            .unwrap()
        {
            QueryResult::Views(list) => list,
            other => panic!("not views: {other:?}"),
        }
    }

    fn get_view(core: &Core, id: keel_core::ViewId) -> Option<keel_core::SavedView> {
        match core.query(&Query::GetView { id }).unwrap() {
            QueryResult::View(view) => view.map(|view| *view),
            other => panic!("not a view: {other:?}"),
        }
    }

    #[test]
    fn list_views_empty_after_migration() {
        let tmp = TempDir::new();
        let dir = version_2_folder(&tmp);
        let core = Core::open(&dir, config(1, 91)).unwrap();
        assert!(!core.is_read_only());
        let QueryResult::Workspace(Some(workspace)) = core.query(&Query::Workspace).unwrap() else {
            panic!("a workspace row");
        };
        assert_eq!(workspace.schema_version, keel_store::CURRENT_SCHEMA_VERSION);
        assert_eq!(workspace.schema_version, 5, "migrated from 2");

        for include_deleted in [false, true] {
            for scope in [None, Some(project_id(&core, "KEEL"))] {
                let list = list_views(&core, scope, include_deleted);
                assert!(list.views.is_empty() && list.unreadable.is_empty());
            }
        }
        let missing: keel_core::ViewId = SeededIdSource::new(3).next_id();
        assert_eq!(get_view(&core, missing), None);
    }

    fn sample_view(
        n: u32,
        name: &str,
        scope: keel_core::ViewScope,
        rank: keel_core::Rank,
    ) -> keel_core::SavedView {
        let ids = SeededIdSource::new(u64::from(n) + 500);
        keel_core::SavedView {
            id: ids.next_id(),
            name: name.to_owned(),
            kind: keel_core::ViewKind::List,
            scope,
            filter: Filter::default(),
            sort: Vec::new(),
            group_by: None,
            columns: Vec::new(),
            rank,
            audit: keel_core::Audit::created(
                keel_core::Timestamp::from_millis(10),
                crate::common::person(1),
            ),
            tombstone: None,
        }
    }

    #[test]
    fn list_views_by_scope_in_rank_order_and_get_view_as_stored() {
        use keel_core::{Rank, ViewScope};

        let tmp = TempDir::new();
        let dir = tmp.path("ws");
        let project = {
            let mut core = create(&dir);
            run(&mut core, create_project("Alpha", "ALPHA"));
            project_id(&core, "ALPHA")
        };
        let low = Rank::first();
        let high = Rank::after(&low);
        let mut dangling = sample_view(
            4,
            "Dangling",
            ViewScope::Project { project },
            Rank::after(&high),
        );
        // It names a status, a person and a field that this workspace does not have, and a
        // project that it does not have either.
        dangling.filter = Filter::And(vec![
            Filter::Predicate(Predicate::Status {
                statuses: vec![SeededIdSource::new(61).next_id()],
            }),
            Filter::Predicate(Predicate::Project {
                projects: vec![SeededIdSource::new(62).next_id()],
            }),
        ]);
        dangling.group_by = Some(keel_core::GroupKey::Custom {
            field: SeededIdSource::new(63).next_id(),
        });
        let mut deleted = sample_view(5, "Deleted", ViewScope::Workspace, low.clone());
        deleted.tombstone = Some(keel_core::Tombstone::new(
            keel_core::Timestamp::from_millis(20),
            crate::common::person(1),
        ));
        let views = [
            sample_view(1, "Second", ViewScope::Workspace, high.clone()),
            sample_view(2, "First", ViewScope::Workspace, low.clone()),
            sample_view(
                3,
                "In the project",
                ViewScope::Project { project },
                low.clone(),
            ),
            dangling.clone(),
            deleted.clone(),
        ];
        {
            let (mut store, _) =
                keel_store::Store::open(&dir, &keel_store::PeerPolicy::new(author(1))).unwrap();
            for (n, view) in views.iter().enumerate() {
                let meta = keel_domain::CommitMeta::new(
                    SeededIdSource::new(700 + n as u64).next_id(),
                    author(1),
                    "put_view",
                    keel_core::Timestamp::from_millis(30),
                );
                store
                    .command(&meta, |doc| doc.put_view(view))
                    .unwrap()
                    .unwrap();
            }
        }

        let core = Core::open(&dir, config(1, 92)).unwrap();
        let names = |list: keel_core::ViewList| -> Vec<String> {
            assert_eq!(list.unreadable.len(), 0);
            list.views.into_iter().map(|view| view.name).collect()
        };
        assert_eq!(names(list_views(&core, None, false)), ["First", "Second"]);
        assert_eq!(
            names(list_views(&core, None, true)),
            ["Deleted", "First", "Second"],
            "equal ranks go by ID"
        );
        assert_eq!(
            names(list_views(&core, Some(project), false)),
            ["In the project", "Dangling"]
        );
        let other: NodeId = SeededIdSource::new(64).next_id();
        assert_eq!(list_views(&core, Some(other), true).views.len(), 0);

        // The views come back as they were stored, references that resolve to nothing included,
        // deleted ones too.
        assert_eq!(get_view(&core, dangling.id), Some(dangling));
        assert_eq!(get_view(&core, deleted.id), Some(deleted));
    }
}
