//! The attachment commands: `AddAttachment` and `RemoveAttachment` write and take away the
//! reference a live project or item keeps to a file in the attachment store (ADR-0005, rule 6).
//!
//! # The content and the reference
//!
//! [`Core::store_blob`](crate::Core::store_blob) puts the content in the store and returns what
//! a reference names; `AddAttachment` then writes the reference. They are two writes in this
//! order, so a crash between them leaves content nothing refers to, never a reference without
//! content. A reference can still lose its content later (a backup of the document only, a file
//! removed by hand, a replica the content never reached); it stays readable and removable, and
//! [`Core::open_attachment`](crate::Core::open_attachment) says that the content is missing.
//!
//! # One reference per content
//!
//! A node names one content once, whatever the file name. Adding content the node has changes
//! nothing. Two replicas that add one content to one node concurrently each store an entry; a
//! node reads as holding the earlier one (ARCHITECTURE.md section 4.1), and `RemoveAttachment`
//! takes both.
//!
//! # What is refused
//!
//! Both commands: a node that does not exist, is deleted or is shown nowhere. `AddAttachment`
//! also: a file name that is empty or holds a path separator, content the store does not hold,
//! and content over [`MAX_ATTACHMENT_BYTES`]. Removing content the node does not have changes
//! nothing.
//!
//! # Inverses
//!
//! | Command | Inverse |
//! |---|---|
//! | `AddAttachment` | `RemoveAttachment` of the content |
//! | `RemoveAttachment` | `AddAttachment` with the name and media type the node read |
//!
//! The inverse of a removal writes a new reference, by the person and at the time of the undo,
//! after the node's other attachments. A removal has no inverse when that addition would be
//! refused: the store does not hold the content, or holds more than the limit of it, or the
//! name is not one `AddAttachment` accepts.

use keel_domain::{AttachmentRef, Node, NodeId, NodeKind, Sha256Hex};

use super::{Command, Draft, Env, Inverse, Step, item};
use crate::error::{
    Candidate, Candidates, KeelError, MAX_CANDIDATES, ResolveKind, ValidationError,
};

/// The largest file an attachment can have: every blob is copied into every backup.
pub const MAX_ATTACHMENT_BYTES: u64 = 100 * 1024 * 1024;

/// Content [`Core::store_blob`](crate::Core::store_blob) put in the attachment store, as
/// [`Command::AddAttachment`] names it.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct StoredBlob {
    pub sha256: Sha256Hex,
    /// The name of the file that was stored.
    pub file_name: String,
    pub size: u64,
    /// Read from the file name's extension; `application/octet-stream` for one not known.
    pub media_type: String,
}

/// Refuses a name no attachment can have.
pub(crate) fn check_file_name(name: &str) -> Result<(), ValidationError> {
    if name.trim().is_empty() || name.contains(['/', '\\']) {
        return Err(ValidationError::AttachmentName(name.to_owned()));
    }
    Ok(())
}

/// The media type the extension of `file_name` stands for.
pub(crate) fn media_type(file_name: &str) -> &'static str {
    let extension = file_name
        .rsplit_once('.')
        .map(|(_, extension)| extension.to_ascii_lowercase());
    match extension.as_deref().unwrap_or_default() {
        "txt" | "log" => "text/plain",
        "md" => "text/markdown",
        "csv" => "text/csv",
        "html" | "htm" => "text/html",
        "json" => "application/json",
        "pdf" => "application/pdf",
        "zip" => "application/zip",
        "png" => "image/png",
        "jpg" | "jpeg" => "image/jpeg",
        "gif" => "image/gif",
        "webp" => "image/webp",
        "svg" => "image/svg+xml",
        "mp3" => "audio/mpeg",
        "mp4" => "video/mp4",
        "docx" => "application/vnd.openxmlformats-officedocument.wordprocessingml.document",
        "xlsx" => "application/vnd.openxmlformats-officedocument.spreadsheetml.sheet",
        "pptx" => "application/vnd.openxmlformats-officedocument.presentationml.presentation",
        _ => "application/octet-stream",
    }
}

/// The attachment of `node` that `text` names: by the SHA-256 of its content, or else by its
/// file name, compared trimmed and ignoring case (the rules of the `resolve` module).
///
/// # Errors
///
/// [`ValidationError::NoMatch`] when the node has no such attachment, and
/// [`ValidationError::Ambiguous`] when several have the name.
pub fn resolve_attachment(node: &Node, text: &str) -> Result<AttachmentRef, KeelError> {
    let fold = |text: &str| text.trim().to_lowercase();
    let wanted = fold(text);
    let mut found: Vec<&AttachmentRef> = node
        .attachments
        .iter()
        .filter(|held| held.sha256.as_str() == wanted)
        .collect();
    if found.is_empty() {
        found = node
            .attachments
            .iter()
            .filter(|held| !wanted.is_empty() && fold(&held.file_name) == wanted)
            .collect();
    }
    let candidates = |of: &[&AttachmentRef]| Candidates {
        shown: of
            .iter()
            .take(MAX_CANDIDATES)
            .map(|held| Candidate {
                id: held.sha256.to_string(),
                name: held.file_name.clone(),
            })
            .collect(),
        total: of.len(),
    };
    match found[..] {
        [one] => Ok(one.clone()),
        [] => Err(ValidationError::NoMatch {
            kind: ResolveKind::Attachment,
            text: text.to_owned(),
            candidates: candidates(&node.attachments.iter().collect::<Vec<_>>()),
        }
        .into()),
        _ => Err(ValidationError::Ambiguous {
            kind: ResolveKind::Attachment,
            text: text.to_owned(),
            candidates: candidates(&found),
        }
        .into()),
    }
}

/// The node an attachment command writes: a live project, or a live item that is shown.
fn target(draft: &Draft, id: NodeId) -> Result<Node, KeelError> {
    let node = draft.node(id)?.ok_or_else(|| KeelError::NotFound {
        entity: "node",
        id: id.to_string(),
    })?;
    if node.kind != NodeKind::Project {
        return item::editable(draft, id);
    }
    if !node.is_live() {
        return Err(ValidationError::EntityDeleted {
            entity: "project",
            id: id.to_string(),
        }
        .into());
    }
    Ok(node)
}

/// Plans the write of `updated`, which is `current` with other attachments.
fn write(
    draft: &mut Draft,
    env: &Env,
    current: &Node,
    updated: Node,
    steps: &mut Vec<Step>,
) -> Result<(), KeelError> {
    if current.kind != NodeKind::Project {
        return item::changed(draft, env, current, updated, steps);
    }
    let updated = Node {
        audit: current.audit.touched(env.at, env.by),
        ..updated
    };
    updated.validate(&*draft).map_err(ValidationError::from)?;
    draft.set_project(updated.clone());
    steps.push(Step::PutProject(updated));
    Ok(())
}

pub(super) fn add(
    draft: &mut Draft,
    env: &Env,
    node: NodeId,
    sha256: Sha256Hex,
    file_name: String,
    media_type: String,
    steps: &mut Vec<Step>,
) -> Result<Inverse, KeelError> {
    let current = target(draft, node)?;
    check_file_name(&file_name)?;
    let size =
        (env.blobs)(&sha256)?.ok_or_else(|| ValidationError::BlobNotStored(sha256.clone()))?;
    if size > MAX_ATTACHMENT_BYTES {
        return Err(ValidationError::AttachmentTooLarge {
            limit: MAX_ATTACHMENT_BYTES,
        }
        .into());
    }
    if current.attachments.iter().any(|held| held.sha256 == sha256) {
        return Ok(Inverse::Nothing);
    }
    let mut updated = current.clone();
    updated.attachments.push(AttachmentRef {
        sha256: sha256.clone(),
        file_name,
        size,
        media_type,
        added_by: env.by,
        added_at: env.at,
    });
    write(draft, env, &current, updated, steps)?;
    Ok(Inverse::Command(Command::RemoveAttachment { node, sha256 }))
}

pub(super) fn remove(
    draft: &mut Draft,
    env: &Env,
    node: NodeId,
    sha256: Sha256Hex,
    steps: &mut Vec<Step>,
) -> Result<Inverse, KeelError> {
    let current = target(draft, node)?;
    let Some(held) = current
        .attachments
        .iter()
        .find(|held| held.sha256 == sha256)
    else {
        return Ok(Inverse::Nothing);
    };
    let held = held.clone();
    let mut updated = current.clone();
    updated.attachments.retain(|other| other.sha256 != sha256);
    write(draft, env, &current, updated, steps)?;
    // Content that cannot be read is not offered back.
    let stored = matches!((env.blobs)(&sha256), Ok(Some(size)) if size <= MAX_ATTACHMENT_BYTES);
    if !stored || check_file_name(&held.file_name).is_err() {
        return Ok(Inverse::Unavailable);
    }
    Ok(Inverse::Command(Command::AddAttachment {
        node,
        sha256,
        file_name: held.file_name,
        media_type: held.media_type,
    }))
}
