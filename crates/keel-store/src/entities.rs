//! People, peers, workflows, custom field definitions, saved views and dependencies as document
//! rows.
//!
//! Each is a map from the entity's ID to a row map, and rows that hold further collections (a
//! workflow's statuses, a field's options) keep them as child maps keyed by their own IDs, so
//! concurrent edits to different members merge. Nothing here removes a row: deletion is the
//! `deleted_at` and `deleted_by` fields (ADR-0005, rule 4).
//!
//! The `put_*` writers store every field of the entity they are given and skip the ones the
//! document already holds. They never remove a member the entity no longer lists (a status, an
//! option): the stored members of a workflow or a field only grow.

use std::collections::BTreeMap;

use keel_domain::{
    Dependency, DependencyId, FieldDef, FieldId, FieldOption, FieldType, PeerId, PeerInfo, Person,
    PersonId, Rank, SavedView, Status, StatusId, UnreadableDependency, UnreadableView, ViewId,
    Workflow, WorkflowId,
};
use loro::{LoroMap, LoroValue, ValueOrContainer};

use crate::codec::{Reader, Result, Writer, enum_name};
use crate::doc::{DEPENDENCIES, FIELDS, PEERS, PEOPLE, VIEWS, WORKFLOWS, WorkspaceDoc};
use crate::error::StoreError;

fn row_map(root: &LoroMap, id: impl std::fmt::Display) -> Result<LoroMap> {
    root.ensure_mergeable_map(&id.to_string())
        .map_err(StoreError::crdt)
}

/// Every row of a root map, in key order.
fn rows(root: &LoroMap, entity: &'static str) -> Result<BTreeMap<String, LoroMap>> {
    let mut found = BTreeMap::new();
    for key in root.keys() {
        match root.get(&key) {
            Some(ValueOrContainer::Container(loro::Container::Map(row))) => {
                found.insert(key.to_string(), row);
            }
            _ => return Err(StoreError::malformed(entity, key, "not a map")),
        }
    }
    Ok(found)
}

/// The row under `id`: `None` when the key is absent, an error when it holds anything but a map.
fn row_of(
    root: &LoroMap,
    entity: &'static str,
    id: impl std::fmt::Display,
) -> Result<Option<LoroMap>> {
    let id = id.to_string();
    match root.get(&id) {
        None => Ok(None),
        Some(ValueOrContainer::Container(loro::Container::Map(row))) => Ok(Some(row)),
        Some(_) => Err(StoreError::malformed(entity, id, "not a map")),
    }
}

fn parse_key<T: std::str::FromStr>(entity: &'static str, key: &str) -> Result<T>
where
    T::Err: std::fmt::Display,
{
    key.parse()
        .map_err(|err| StoreError::malformed(entity, key, err))
}

fn read_person(row: LoroMap, id: PersonId) -> Result<Person> {
    let row = Reader::new(row, "person", id);
    Ok(Person {
        id,
        kind: row.named("kind")?,
        display_name: row.str("display_name")?,
        email: row.opt_str("email")?,
        audit: row.audit()?,
        tombstone: row.tombstone()?,
    })
}

fn read_peer(row: LoroMap, peer: PeerId) -> Result<PeerInfo> {
    let row = Reader::new(row, "peer", peer);
    Ok(PeerInfo {
        peer,
        person: row.person("person_id")?,
        client: row.named("client")?,
        device_label: row.str("device_label")?,
        first_seen: row.timestamp("first_seen")?,
    })
}

fn transitions_value(transitions: &[(StatusId, StatusId)]) -> LoroValue {
    let pairs: Vec<LoroValue> = transitions
        .iter()
        .map(|(from, to)| LoroValue::from(vec![from.to_string(), to.to_string()]))
        .collect();
    LoroValue::from(pairs)
}

fn read_transitions(row: &Reader) -> Result<Option<Vec<(StatusId, StatusId)>>> {
    let Some(value) = row.value("transitions") else {
        return Ok(None);
    };
    let LoroValue::List(pairs) = value else {
        return Err(row.bad("transitions", "not a list"));
    };
    let mut transitions = Vec::with_capacity(pairs.len());
    for pair in pairs.iter() {
        let ends: Vec<&LoroValue> = match pair {
            LoroValue::List(ends) if ends.len() == 2 => ends.iter().collect(),
            _ => return Err(row.bad("transitions", "an entry is not a pair")),
        };
        let mut parsed = ends.into_iter().map(|end| match end {
            LoroValue::String(text) => text
                .parse::<StatusId>()
                .map_err(|err| row.bad("transitions", err)),
            _ => Err(row.bad("transitions", "an entry is not text")),
        });
        if let (Some(from), Some(to)) = (parsed.next(), parsed.next()) {
            transitions.push((from?, to?));
        }
    }
    Ok(Some(transitions))
}

fn read_workflow(row: LoroMap, id: WorkflowId) -> Result<Workflow> {
    let row = Reader::new(row, "workflow", id);
    let mut statuses = Vec::new();
    for (key, status_row) in row.rows("statuses")? {
        let status_id: StatusId = parse_key("status", &key)?;
        let status = Reader::new(status_row, "status", status_id);
        statuses.push(Status {
            id: status_id,
            name: status.str("name")?,
            category: status.named("category")?,
            color: status.str("color")?,
            rank: status.parse::<Rank>("rank")?,
            tombstone: status.tombstone()?,
        });
    }
    statuses.sort_by(|a, b| a.rank.cmp(&b.rank).then_with(|| a.id.cmp(&b.id)));
    Ok(Workflow {
        id,
        name: row.str("name")?,
        statuses,
        transitions: read_transitions(&row)?,
        audit: row.audit()?,
        tombstone: row.tombstone()?,
    })
}

fn read_field(row: LoroMap, id: FieldId) -> Result<FieldDef> {
    let row = Reader::new(row, "field", id);
    let mut options = Vec::new();
    for (key, option_row) in row.rows("options")? {
        let option_id = parse_key("option", &key)?;
        let option = Reader::new(option_row, "option", option_id);
        options.push(FieldOption {
            id: option_id,
            name: option.str("name")?,
            rank: option.parse::<Rank>("rank")?,
            tombstone: option.tombstone()?,
        });
    }
    options.sort_by(|a, b| a.rank.cmp(&b.rank).then_with(|| a.id.cmp(&b.id)));
    let field_type: FieldType = row.named("type")?;
    Ok(FieldDef {
        id,
        name: row.str("name")?,
        field_type,
        options,
        required: row.bool("required")?,
        audit: row.audit()?,
        tombstone: row.tombstone()?,
    })
}

fn read_view(row: LoroMap, id: ViewId) -> Result<SavedView> {
    let row = Reader::new(row, "view", id);
    Ok(SavedView {
        id,
        name: row.str("name")?,
        kind: row.named("kind")?,
        scope: row.json("scope")?,
        filter: row.json("filter")?,
        sort: row.json("sort")?,
        group_by: row.opt_json("group_by")?,
        columns: row.json("columns")?,
        rank: row.parse::<Rank>("rank")?,
        audit: row.audit()?,
        tombstone: row.tombstone()?,
    })
}

fn read_dependency(row: LoroMap, id: DependencyId) -> Result<Dependency> {
    let row = Reader::new(row, "dependency", id);
    Ok(Dependency {
        id,
        from: row.parse("from")?,
        to: row.parse("to")?,
        kind: row.named("kind")?,
        created_at: row.timestamp("created_at")?,
        created_by: row.person("created_by")?,
        tombstone: row.tombstone()?,
    })
}

/// The JSON a view property is stored as. A value that does not read back as the same type is
/// refused rather than stored: serde writes a number that is not finite as `null`.
fn view_json<T: serde::Serialize + serde::de::DeserializeOwned>(
    id: ViewId,
    key: &str,
    value: &T,
) -> Result<String> {
    let text = serde_json::to_string(value)
        .map_err(|err| StoreError::malformed("view", id, format!("{key}: {err}")))?;
    serde_json::from_str::<T>(&text).map_err(|err| {
        StoreError::malformed("view", id, format!("{key} does not read back: {err}"))
    })?;
    Ok(text)
}

/// The saved views of a document: those that could be read, and those that could not.
#[derive(Debug, Clone, PartialEq)]
pub struct StoredViews {
    /// The readable views, live and deleted, in ID order.
    pub views: Vec<SavedView>,
    /// The rows that could not be read, in ID order, each with the reason.
    pub unreadable: Vec<UnreadableView>,
}

/// The dependencies of a document: those that could be read, and those that could not.
#[derive(Debug, Clone, PartialEq)]
pub struct StoredDependencies {
    /// The readable dependencies, live and deleted, in ID order.
    pub dependencies: Vec<Dependency>,
    /// The rows that could not be read, in ID order, each with the reason.
    pub unreadable: Vec<UnreadableDependency>,
}

impl WorkspaceDoc {
    /// Writes a saved view. Every property is a key of its own in the view's row, and a key the
    /// row already holds with the same value is not written, so a replica that changes the name
    /// of a view it read and writes it back adds only the name (and the audit fields it
    /// changed), and the changes of two replicas to different properties both survive a merge.
    /// The filter, sort, scope and columns are each one stored value, so two replicas that
    /// change the same one keep the later write whole.
    ///
    /// The view is not validated here (`SavedView::validate` is the command layer's to call).
    ///
    /// # Errors
    ///
    /// [`StoreError::Malformed`] when a property cannot be encoded so that it reads back (a filter
    /// holding a number that is not finite), [`StoreError::Crdt`] when the library refuses a write. Nothing is written
    /// for the first.
    pub fn put_view(&mut self, view: &SavedView) -> Result<()> {
        let scope = view_json(view.id, "scope", &view.scope)?;
        let filter = view_json(view.id, "filter", &view.filter)?;
        let sort = view_json(view.id, "sort", &view.sort)?;
        let columns = view_json(view.id, "columns", &view.columns)?;
        let group_by = view
            .group_by
            .as_ref()
            .map(|group| view_json(view.id, "group_by", group))
            .transpose()?;
        let row = row_map(&self.doc.get_map(VIEWS), view.id)?;
        let row = Writer::new(&row);
        row.set("name", view.name.as_str())?;
        row.set("kind", enum_name(&view.kind))?;
        row.set("scope", scope)?;
        row.set("filter", filter)?;
        row.set("sort", sort)?;
        row.set_opt("group_by", group_by.map(LoroValue::from))?;
        row.set("columns", columns)?;
        row.set("rank", view.rank.as_str())?;
        row.audit(&view.audit)?;
        row.tombstone(view.tombstone.as_ref())
    }

    /// The saved view with this ID, live or deleted.
    ///
    /// # Errors
    ///
    /// [`StoreError::Malformed`] when the stored row is not a view.
    pub fn get_view(&self, id: ViewId) -> Result<Option<SavedView>> {
        row_of(&self.doc.get_map(VIEWS), "view", id)?
            .map(|row| read_view(row, id))
            .transpose()
    }

    /// Every saved view, deleted ones included. A row that cannot be read as a view (a property
    /// missing or of another shape, such as a view type a newer client wrote) is reported in
    /// [`StoredViews::unreadable`] and does not keep the other views from being read; the rest
    /// of the document is read as stored, and no view is repaired or written by reading.
    ///
    /// # Errors
    ///
    /// [`StoreError::Malformed`] when an entry of the `views` map is not a row or its key is not
    /// a view ID.
    pub fn views(&self) -> Result<StoredViews> {
        let mut views = Vec::new();
        let mut unreadable = Vec::new();
        for (key, row) in rows(&self.doc.get_map(VIEWS), "view")? {
            let id: ViewId = parse_key("view", &key)?;
            match read_view(row, id) {
                Ok(view) => views.push(view),
                Err(err) => unreadable.push(UnreadableView {
                    id,
                    reason: err.to_string(),
                }),
            }
        }
        views.sort_by_key(|view| view.id);
        unreadable.sort_by_key(|view| view.id);
        Ok(StoredViews { views, unreadable })
    }

    /// Writes a dependency. Every property is a key of its own in the dependency's row, and a
    /// key the row already holds with the same value is not written.
    ///
    /// The dependency is not validated here (`check_ends` and the existence of both ends are the
    /// command layer's to check).
    ///
    /// # Errors
    ///
    /// [`StoreError::Crdt`] when the library refuses a write.
    pub fn put_dependency(&mut self, dependency: &Dependency) -> Result<()> {
        let row = row_map(&self.doc.get_map(DEPENDENCIES), dependency.id)?;
        let row = Writer::new(&row);
        row.set("from", dependency.from.to_string())?;
        row.set("to", dependency.to.to_string())?;
        row.set("kind", enum_name(&dependency.kind))?;
        row.set("created_at", dependency.created_at.as_millis())?;
        row.set("created_by", dependency.created_by.to_string())?;
        row.tombstone(dependency.tombstone.as_ref())
    }

    /// The dependency with this ID, live or deleted.
    ///
    /// # Errors
    ///
    /// [`StoreError::Malformed`] when the stored row is not a dependency.
    pub fn get_dependency(&self, id: DependencyId) -> Result<Option<Dependency>> {
        row_of(&self.doc.get_map(DEPENDENCIES), "dependency", id)?
            .map(|row| read_dependency(row, id))
            .transpose()
    }

    /// Every dependency, deleted ones included. A row that cannot be read as a dependency (a
    /// property missing or of another shape, such as a kind a newer client wrote) is reported in
    /// [`StoredDependencies::unreadable`] and does not keep the other dependencies from being
    /// read; no row is repaired or written by reading.
    ///
    /// # Errors
    ///
    /// [`StoreError::Malformed`] when an entry of the `dependencies` map is not a row or its key
    /// is not a dependency ID.
    pub fn dependencies(&self) -> Result<StoredDependencies> {
        let mut dependencies = Vec::new();
        let mut unreadable = Vec::new();
        for (key, row) in rows(&self.doc.get_map(DEPENDENCIES), "dependency")? {
            let id: DependencyId = parse_key("dependency", &key)?;
            match read_dependency(row, id) {
                Ok(dependency) => dependencies.push(dependency),
                Err(err) => unreadable.push(UnreadableDependency {
                    id,
                    reason: err.to_string(),
                }),
            }
        }
        dependencies.sort_by_key(|dependency| dependency.id);
        unreadable.sort_by_key(|dependency| dependency.id);
        Ok(StoredDependencies {
            dependencies,
            unreadable,
        })
    }

    /// Writes a person.
    ///
    /// # Errors
    ///
    /// [`StoreError::Crdt`] when the library refuses a write.
    pub fn put_person(&mut self, person: &Person) -> Result<()> {
        let row = row_map(&self.doc.get_map(PEOPLE), person.id)?;
        let row = Writer::new(&row);
        row.set("kind", enum_name(&person.kind))?;
        row.set("display_name", person.display_name.as_str())?;
        row.set_opt("email", person.email.as_deref().map(LoroValue::from))?;
        row.audit(&person.audit)?;
        row.tombstone(person.tombstone.as_ref())
    }

    /// The person with this ID, live or deleted.
    ///
    /// # Errors
    ///
    /// [`StoreError::Malformed`] when the stored row is not a person.
    pub fn get_person(&self, id: PersonId) -> Result<Option<Person>> {
        row_of(&self.doc.get_map(PEOPLE), "person", id)?
            .map(|row| read_person(row, id))
            .transpose()
    }

    pub(crate) fn read_people(&self) -> Result<Vec<Person>> {
        let mut people = Vec::new();
        for (key, row) in rows(&self.doc.get_map(PEOPLE), "person")? {
            people.push(read_person(row, parse_key("person", &key)?)?);
        }
        people.sort_by_key(|person| person.id);
        Ok(people)
    }

    /// Writes a peer: which person and client a CRDT peer ID belongs to.
    ///
    /// # Errors
    ///
    /// [`StoreError::Crdt`] when the library refuses a write.
    pub fn put_peer(&mut self, peer: &PeerInfo) -> Result<()> {
        let row = row_map(&self.doc.get_map(PEERS), peer.peer)?;
        let row = Writer::new(&row);
        row.set("person_id", peer.person.to_string())?;
        row.set("client", enum_name(&peer.client))?;
        row.set("device_label", peer.device_label.as_str())?;
        row.set("first_seen", peer.first_seen.as_millis())
    }

    /// The peer with this ID.
    ///
    /// # Errors
    ///
    /// [`StoreError::Malformed`] when the stored row is not a peer.
    pub fn get_peer(&self, peer: PeerId) -> Result<Option<PeerInfo>> {
        row_of(&self.doc.get_map(PEERS), "peer", peer)?
            .map(|row| read_peer(row, peer))
            .transpose()
    }

    pub(crate) fn read_peers(&self) -> Result<Vec<PeerInfo>> {
        let mut peers = Vec::new();
        for (key, row) in rows(&self.doc.get_map(PEERS), "peer")? {
            peers.push(read_peer(row, parse_key("peer", &key)?)?);
        }
        peers.sort_by_key(|peer| peer.peer);
        Ok(peers)
    }

    /// Writes a workflow and the statuses it lists.
    ///
    /// # Errors
    ///
    /// [`StoreError::Crdt`] when the library refuses a write.
    pub fn put_workflow(&mut self, workflow: &Workflow) -> Result<()> {
        let row = row_map(&self.doc.get_map(WORKFLOWS), workflow.id)?;
        let row = Writer::new(&row);
        row.set("name", workflow.name.as_str())?;
        row.set_opt(
            "transitions",
            workflow.transitions.as_deref().map(transitions_value),
        )?;
        row.audit(&workflow.audit)?;
        row.tombstone(workflow.tombstone.as_ref())?;
        let statuses = row.child_map("statuses")?;
        for status in &workflow.statuses {
            let status_row = row_map(&statuses, status.id)?;
            let status_row = Writer::new(&status_row);
            status_row.set("name", status.name.as_str())?;
            status_row.set("category", enum_name(&status.category))?;
            status_row.set("color", status.color.as_str())?;
            status_row.set("rank", status.rank.as_str())?;
            status_row.tombstone(status.tombstone.as_ref())?;
        }
        Ok(())
    }

    /// The workflow with this ID, live or deleted.
    ///
    /// # Errors
    ///
    /// [`StoreError::Malformed`] when the stored row is not a workflow.
    pub fn get_workflow(&self, id: WorkflowId) -> Result<Option<Workflow>> {
        row_of(&self.doc.get_map(WORKFLOWS), "workflow", id)?
            .map(|row| read_workflow(row, id))
            .transpose()
    }

    pub(crate) fn read_workflows(&self) -> Result<Vec<Workflow>> {
        let mut workflows = Vec::new();
        for (key, row) in rows(&self.doc.get_map(WORKFLOWS), "workflow")? {
            workflows.push(read_workflow(row, parse_key("workflow", &key)?)?);
        }
        workflows.sort_by_key(|workflow| workflow.id);
        Ok(workflows)
    }

    /// Writes a custom field definition and the options it lists.
    ///
    /// # Errors
    ///
    /// [`StoreError::Crdt`] when the library refuses a write.
    pub fn put_field(&mut self, field: &FieldDef) -> Result<()> {
        let row = row_map(&self.doc.get_map(FIELDS), field.id)?;
        let row = Writer::new(&row);
        row.set("name", field.name.as_str())?;
        row.set("type", enum_name(&field.field_type))?;
        row.set("required", field.required)?;
        row.audit(&field.audit)?;
        row.tombstone(field.tombstone.as_ref())?;
        let options = row.child_map("options")?;
        for option in &field.options {
            let option_row = row_map(&options, option.id)?;
            let option_row = Writer::new(&option_row);
            option_row.set("name", option.name.as_str())?;
            option_row.set("rank", option.rank.as_str())?;
            option_row.tombstone(option.tombstone.as_ref())?;
        }
        Ok(())
    }

    /// The field definition with this ID, live or deleted.
    ///
    /// # Errors
    ///
    /// [`StoreError::Malformed`] when the stored row is not a field definition.
    pub fn get_field(&self, id: FieldId) -> Result<Option<FieldDef>> {
        row_of(&self.doc.get_map(FIELDS), "field", id)?
            .map(|row| read_field(row, id))
            .transpose()
    }

    pub(crate) fn read_fields(&self) -> Result<Vec<FieldDef>> {
        let mut fields = Vec::new();
        for (key, row) in rows(&self.doc.get_map(FIELDS), "field")? {
            fields.push(read_field(row, parse_key("field", &key)?)?);
        }
        fields.sort_by_key(|field| field.id);
        Ok(fields)
    }
}

pub(crate) fn read_workspace_row(doc: &WorkspaceDoc) -> Result<Option<keel_domain::Workspace>> {
    let meta = Reader::new(doc.doc.get_map(crate::doc::META), "workspace", "meta");
    if meta.opt_str("name")?.is_none() {
        return Ok(None);
    }
    Ok(Some(keel_domain::Workspace {
        id: doc.workspace_id()?,
        name: meta.str("name")?,
        schema_version: doc.schema_version()?,
        audit: meta.audit()?,
    }))
}

#[cfg(test)]
mod tests {
    use keel_domain::{
        Audit, Filter, FixedClock, IdSourceExt, SeededIdSource, Timestamp, ViewKind, ViewScope,
    };

    use super::*;

    fn complete(ids: &SeededIdSource) -> SavedView {
        SavedView {
            id: ids.next_id(),
            name: "Complete".to_owned(),
            kind: ViewKind::List,
            scope: ViewScope::Workspace,
            filter: Filter::default(),
            sort: Vec::new(),
            group_by: None,
            columns: Vec::new(),
            rank: Rank::first(),
            audit: Audit::created(Timestamp::from_millis(1), ids.next_id()),
            tombstone: None,
        }
    }

    #[test]
    fn a_row_that_is_not_a_whole_view_is_reported_and_the_others_are_read() {
        let ids = SeededIdSource::new(5);
        let clock = FixedClock::new(Timestamp::from_millis(1));
        let mut doc = WorkspaceDoc::new(ids.next_id(), &ids, &clock).unwrap();
        let whole = complete(&ids);
        doc.put_view(&whole).unwrap();

        // A row that holds only a name, as a merge with a writer that wrote less would leave.
        let half: ViewId = ids.next_id();
        let row = row_map(&doc.doc.get_map(VIEWS), half).unwrap();
        row.insert("name", "Half").unwrap();
        // A row of a kind of view this build does not know.
        let unknown = SavedView {
            id: ids.next_id(),
            ..complete(&ids)
        };
        doc.put_view(&unknown).unwrap();
        row_map(&doc.doc.get_map(VIEWS), unknown.id)
            .unwrap()
            .insert("kind", "timeline")
            .unwrap();

        let stored = doc.views().unwrap();
        assert_eq!(stored.views, std::slice::from_ref(&whole));
        let mut expected = vec![half, unknown.id];
        expected.sort();
        let reported: Vec<ViewId> = stored.unreadable.iter().map(|view| view.id).collect();
        assert_eq!(reported, expected);
        assert!(stored.unreadable.iter().all(|view| !view.reason.is_empty()));
        assert!(
            doc.get_view(half).is_err(),
            "asking for the unreadable view is an error, not an absent view"
        );
        assert_eq!(doc.get_view(whole.id).unwrap(), Some(whole));
    }

    #[test]
    fn a_present_entry_that_is_not_a_row_is_malformed_and_an_absent_one_is_none() {
        let ids = SeededIdSource::new(5);
        let clock = FixedClock::new(Timestamp::from_millis(1));
        let doc = WorkspaceDoc::new(ids.next_id(), &ids, &clock).unwrap();
        let view: ViewId = ids.next_id();
        let person: PersonId = ids.next_id();
        let peer = PeerId::new(77);
        let workflow: WorkflowId = ids.next_id();
        let field: FieldId = ids.next_id();
        for root in [VIEWS, PEOPLE, PEERS, WORKFLOWS, FIELDS] {
            let root = doc.doc.get_map(root);
            for key in [
                view.to_string(),
                person.to_string(),
                peer.to_string(),
                workflow.to_string(),
                field.to_string(),
            ] {
                root.insert(&key, "not a row").unwrap();
            }
        }

        assert!(matches!(
            doc.get_view(view),
            Err(StoreError::Malformed { entity: "view", .. })
        ));
        assert!(matches!(
            doc.get_person(person),
            Err(StoreError::Malformed {
                entity: "person",
                ..
            })
        ));
        assert!(matches!(
            doc.get_peer(peer),
            Err(StoreError::Malformed { entity: "peer", .. })
        ));
        assert!(matches!(
            doc.get_workflow(workflow),
            Err(StoreError::Malformed {
                entity: "workflow",
                ..
            })
        ));
        assert!(matches!(
            doc.get_field(field),
            Err(StoreError::Malformed {
                entity: "field",
                ..
            })
        ));

        assert_eq!(doc.get_view(ids.next_id()).unwrap(), None);
        assert_eq!(doc.get_person(ids.next_id()).unwrap(), None);
        assert_eq!(doc.get_peer(PeerId::new(78)).unwrap(), None);
        assert_eq!(doc.get_workflow(ids.next_id()).unwrap(), None);
        assert_eq!(doc.get_field(ids.next_id()).unwrap(), None);
    }
}
