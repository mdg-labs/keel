//! The audit and tombstone fields every entity carries (ADR-0005, rules 2 and 4).

use serde::{Deserialize, Serialize};

use crate::ids::{NodeId, PersonId};
use crate::time::Timestamp;

/// When and by whom an entity was created and last changed.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[cfg_attr(feature = "specta", derive(specta::Type))]
pub struct Audit {
    pub created_at: Timestamp,
    pub created_by: PersonId,
    pub updated_at: Timestamp,
    pub updated_by: PersonId,
}

impl Audit {
    /// The audit of an entity created at `at` by `by`; it has not been updated since.
    #[must_use]
    pub const fn created(at: Timestamp, by: PersonId) -> Self {
        Self {
            created_at: at,
            created_by: by,
            updated_at: at,
            updated_by: by,
        }
    }

    /// Records a change at `at` by `by`; the creation fields stay as they were.
    #[must_use]
    pub const fn touched(self, at: Timestamp, by: PersonId) -> Self {
        Self {
            updated_at: at,
            updated_by: by,
            ..self
        }
    }
}

/// The deletion marker of a soft-deleted entity. An entity without one is live; restoring
/// removes it.
///
/// A node can also be deleted by the deletion of an ancestor: `DeleteItem` marks every
/// descendant the node has at that moment, and `cascaded_from` names the node whose deletion
/// did. Then `deleted_at` and `deleted_by` are those of that deletion. A node that was deleted
/// on its own as well has the tombstone of its own deletion, with no `cascaded_from`.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[cfg_attr(feature = "specta", derive(specta::Type))]
pub struct Tombstone {
    pub deleted_at: Timestamp,
    pub deleted_by: PersonId,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub cascaded_from: Option<NodeId>,
}

impl Tombstone {
    #[must_use]
    pub const fn new(at: Timestamp, by: PersonId) -> Self {
        Self {
            deleted_at: at,
            deleted_by: by,
            cascaded_from: None,
        }
    }

    /// The tombstone of a node deleted by the deletion of its ancestor `root`, made at `at` by
    /// `by`.
    #[must_use]
    pub const fn cascaded(at: Timestamp, by: PersonId, root: NodeId) -> Self {
        Self {
            deleted_at: at,
            deleted_by: by,
            cascaded_from: Some(root),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::ids::{IdSourceExt, SeededIdSource};

    #[test]
    fn touching_keeps_the_creation_fields() {
        let ids = SeededIdSource::new(1);
        let creator: PersonId = ids.next_id();
        let editor: PersonId = ids.next_id();
        let created = Audit::created(Timestamp::from_millis(10), creator);
        assert_eq!(created.updated_at, created.created_at);
        assert_eq!(created.updated_by, creator);

        let touched = created.touched(Timestamp::from_millis(20), editor);
        assert_eq!(touched.created_at, Timestamp::from_millis(10));
        assert_eq!(touched.created_by, creator);
        assert_eq!(touched.updated_at, Timestamp::from_millis(20));
        assert_eq!(touched.updated_by, editor);
    }

    #[test]
    fn tombstone_serializes_its_field_names() {
        let person: PersonId = SeededIdSource::new(2).next_id();
        let json = serde_json::to_value(Tombstone::new(Timestamp::from_millis(7), person)).unwrap();
        assert_eq!(
            json,
            serde_json::json!({ "deleted_at": 7, "deleted_by": person.to_string() })
        );
    }
}
