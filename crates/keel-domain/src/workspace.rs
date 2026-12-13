//! The workspace: the one document's identity, name and schema version.

use serde::{Deserialize, Serialize};

use crate::audit::Audit;
use crate::ids::WorkspaceId;

/// Why a workspace is not valid.
#[derive(Debug, Clone, PartialEq, Eq, thiserror::Error)]
pub enum WorkspaceError {
    #[error("the workspace name is empty")]
    EmptyName,
}

/// The `meta` of a workspace document. The creation fields of `audit` are the document's
/// `created_at` and `created_by`.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[cfg_attr(feature = "specta", derive(specta::Type))]
pub struct Workspace {
    pub id: WorkspaceId,
    pub name: String,
    pub schema_version: u32,
    pub audit: Audit,
}

impl Workspace {
    /// Checks the workspace against the domain rules.
    ///
    /// # Errors
    ///
    /// [`WorkspaceError::EmptyName`] when the name is empty or only whitespace.
    pub fn validate(&self) -> Result<(), WorkspaceError> {
        if self.name.trim().is_empty() {
            return Err(WorkspaceError::EmptyName);
        }
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::ids::{IdSourceExt, PersonId, SeededIdSource};
    use crate::time::Timestamp;

    fn workspace(name: &str) -> Workspace {
        let ids = SeededIdSource::new(1);
        Workspace {
            id: ids.next_id(),
            name: name.to_owned(),
            schema_version: 1,
            audit: Audit::created(Timestamp::from_millis(5), ids.next_id::<PersonId>()),
        }
    }

    #[test]
    fn a_named_workspace_validates_and_blank_names_do_not() {
        assert_eq!(workspace("Home").validate(), Ok(()));
        for name in ["", "  ", "\t\n"] {
            assert_eq!(workspace(name).validate(), Err(WorkspaceError::EmptyName));
        }
    }

    #[test]
    fn workspace_serializes_its_field_names() {
        let workspace = workspace("Home");
        let value = serde_json::to_value(&workspace).unwrap();
        let mut names: Vec<&str> = value
            .as_object()
            .unwrap()
            .keys()
            .map(String::as_str)
            .collect();
        names.sort_unstable();
        assert_eq!(names, ["audit", "id", "name", "schema_version"]);
        assert_eq!(
            serde_json::from_value::<Workspace>(value).unwrap(),
            workspace
        );
    }
}
