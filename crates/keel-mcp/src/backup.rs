//! The `back_up_workspace` tool: [`Core::backup`] of the workspace as the server holds it, into
//! the backups folder of the data folder.
//!
//! It is the one way to save a document that only this process holds: the core keeps the
//! document, read-only, when the workspace folder no longer gives it back (ADR-0014, point 7),
//! and a process that opens the folder anew, as `keel workspace backup` does, gets no copy of it
//! (ADR-0012).
//!
//! The tool takes no argument. The server names the file, so a client writes no file at a place
//! of its choosing, and no file is replaced. It writes nothing in the workspace, so it is not one
//! of the write tools and works on a read-only workspace.

use std::fs;
use std::io;
use std::path::{Path, PathBuf};
use std::sync::Arc;

use keel_core::{BackupOptions, Clock, Core, KeelError, SystemClock};
use rmcp::model::{JsonObject, Tool, ToolAnnotations};
use schemars::JsonSchema;
use serde::Deserialize;
use serde_json::{Value, json};

use crate::read::{Refusal, parse, to_json};

pub const NAME: &str = "back_up_workspace";

const DESCRIPTION: &str = "Save the whole workspace (the document with its history as \
     keel-mcp holds it, and the attachment files of the workspace folder) to a new file in the \
     backups folder of the data folder. It changes nothing in the workspace, works on a \
     read-only one and replaces no file. Call it when a note \
     says the workspace is kept in memory only: what keel-mcp holds is then lost when it ends \
     unless it is saved, and `keel workspace backup` cannot save it. A person restores the file, \
     after closing keel-mcp and the app, with `keel workspace restore <path> \
     --set-aside-existing`. A workspace that was opened from an older snapshot because the newest \
     one is damaged is not backed up. Answers {path, size, files, version, schema_version, \
     mismatched_attachments, left_out}; what is listed in left_out could not be read from the \
     logs on disk and may be missing from the file.";

#[derive(Debug, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
struct Args {}

/// The tool as `tools/list` shows it: it writes a file and removes nothing.
#[must_use]
pub fn definition() -> Tool {
    let mut tool = Tool::new(NAME, DESCRIPTION, JsonObject::new()).with_input_schema::<Args>();
    // A type without fields has a schema without `properties`, which clients expect of an object.
    Arc::make_mut(&mut tool.input_schema)
        .entry("properties")
        .or_insert_with(|| json!({}));
    tool.with_title("Back up the workspace").with_annotations(
        ToolAnnotations::new()
            .read_only(false)
            .destructive(false)
            .idempotent(false)
            .open_world(false),
    )
}

/// Writes a backup of the workspace of `core` to a new file in `folder`, which is made when it is
/// not there.
///
/// # Errors
///
/// [`Refusal::Usage`] for any argument; the core's refusal or failure, or a storage failure for
/// a folder that cannot be made. No backup was written then, except where
/// [`Core::backup`] says otherwise.
pub fn run(
    core: &mut Core,
    folder: &Path,
    arguments: Option<JsonObject>,
) -> Result<Value, Refusal> {
    let Args {} = parse(arguments)?;
    let dest = destination(folder).map_err(|error| {
        Refusal::Keel(KeelError::Storage(format!(
            "the backups folder {} cannot be made ready: {error}",
            folder.display()
        )))
    })?;
    let report = core.backup(&dest, BackupOptions::default())?;
    Ok(json!({
        "path": report.path.display().to_string(),
        "size": report.size,
        "files": report.entries.len(),
        "version": to_json(&report.version)?,
        "schema_version": report.schema_version,
        "mismatched_attachments": report.mismatched_attachments,
        "left_out": to_json(&report.left_out)?,
    }))
}

/// The absolute path of a new backup in `folder`. The folder, `backups/<workspace id>` of the
/// data folder, is made, and it and its parent are flushed into theirs: a backup can be the only
/// copy of a document.
fn destination(folder: &Path) -> io::Result<PathBuf> {
    fs::create_dir_all(folder)?;
    // Windows has no flush of a folder.
    #[cfg(unix)]
    for parent in folder.ancestors().skip(1).take(2) {
        fs::File::open(parent)?.sync_all()?;
    }
    let name = format!("mcp-{}.keelbackup", SystemClock.now().as_millis());
    std::path::absolute(folder.join(name))
}
