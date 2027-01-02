//! The blob store: the content of every attached file, once, under the SHA-256 of its bytes.
//!
//! ```text
//! <workspace>/attachments/sha256/<first two hex characters>/<the other 62>
//! ```
//!
//! [`Store::store_blob`] copies a file into a temporary file in the workspace folder while it
//! hashes it, flushes that file and only then renames it to its name in the store, so a file
//! under a hash name is a whole blob. The temporary file is outside `attachments/`, so a backup
//! never takes a partial copy; a process that is killed while it copies leaves it behind. A blob
//! that is there already is not written again, and nothing deletes a blob: a reference the
//! document dropped can come back by undo, or from another replica.
//!
//! Storing a blob writes no commit and no log record. The reference in the document is another
//! write, made after this one returned, so a crash between the two leaves a blob nothing refers
//! to and no reference without its blob.

use std::fs::{self, File};
use std::io::{self, Read, Write};
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicU64, Ordering};

use keel_domain::Sha256Hex;
use sha2::{Digest, Sha256};

use super::Store;
use super::backup::hex;
use super::layout::{Layout, io_err, sync_dir};
use crate::error::StoreError;

type Result<T> = std::result::Result<T, StoreError>;

const CHUNK_BYTES: usize = 64 * 1024;

/// How many names a temporary file is tried under before storing gives up.
const TEMPORARY_ATTEMPTS: u32 = 1_000;

impl Store {
    /// Puts the content of the file at `source` into the blob store, unless it is there already,
    /// and returns its digest and size once it is flushed. `None`, with nothing stored, for a
    /// file of more than `max_size` bytes.
    ///
    /// # Errors
    ///
    /// [`StoreError::ReadOnly`] or [`StoreError::OlderWriter`] for a read-only store,
    /// [`StoreError::Unusable`], and [`StoreError::Io`] when `source` is not a file or cannot be
    /// read, or the blob cannot be written. No partial content is under a hash name then; when
    /// it is a flush of a folder after the rename that fails, the whole blob is in place.
    pub fn store_blob(&mut self, source: &Path, max_size: u64) -> Result<Option<(Sha256Hex, u64)>> {
        if !self.usable {
            return Err(StoreError::Unusable);
        }
        self.writing()?;
        // Before the file is opened: opening a pipe would wait for its writer.
        let metadata = fs::metadata(source).map_err(|err| io_err(source, &err))?;
        if !metadata.is_file() {
            return Err(StoreError::Io {
                path: source.display().to_string(),
                message: "is not a file".to_owned(),
            });
        }
        if metadata.len() > max_size {
            return Ok(None);
        }
        let file = File::open(source).map_err(|err| io_err(source, &err))?;
        store_from(&self.layout, file, source, max_size)
    }

    /// The size of the blob `sha256` names, or `None` when the store does not hold it.
    ///
    /// # Errors
    ///
    /// [`StoreError::Io`] when the store cannot be read, or what is there is not a plain file.
    pub fn blob_size(&self, sha256: &Sha256Hex) -> Result<Option<u64>> {
        plain_file_size(&blob_path(&self.layout, sha256))
    }

    /// The blob `sha256` names, opened for reading, or `None` when the store does not hold it.
    ///
    /// # Errors
    ///
    /// [`StoreError::Io`] when the blob is there and cannot be opened, or is not a plain file.
    pub fn open_blob(&self, sha256: &Sha256Hex) -> Result<Option<File>> {
        let path = blob_path(&self.layout, sha256);
        if plain_file_size(&path)?.is_none() {
            return Ok(None);
        }
        File::open(&path)
            .map(Some)
            .map_err(|err| io_err(&path, &err))
    }
}

fn blob_path(layout: &Layout, sha256: &Sha256Hex) -> PathBuf {
    let (shard, rest) = sha256.as_str().split_at(2);
    layout
        .attachments_dir()
        .join("sha256")
        .join(shard)
        .join(rest)
}

fn plain_file_size(path: &Path) -> Result<Option<u64>> {
    match fs::symlink_metadata(path) {
        Ok(metadata) if metadata.is_file() => Ok(Some(metadata.len())),
        Ok(_) => Err(StoreError::Io {
            path: path.display().to_string(),
            message: "is not a plain file".to_owned(),
        }),
        Err(err) if err.kind() == io::ErrorKind::NotFound => Ok(None),
        Err(err) => Err(io_err(path, &err)),
    }
}

/// [`Store::store_blob`] of what `source`, read from `source_path`, gives.
fn store_from(
    layout: &Layout,
    mut source: impl Read,
    source_path: &Path,
    max_size: u64,
) -> Result<Option<(Sha256Hex, u64)>> {
    let mut temporary = Temporary::create(layout.root())?;
    let mut hasher = Sha256::new();
    let mut size = 0_u64;
    let mut chunk = vec![0; CHUNK_BYTES];
    loop {
        let read = match source.read(&mut chunk) {
            Ok(0) => break,
            Ok(read) => read,
            Err(err) if err.kind() == io::ErrorKind::Interrupted => continue,
            Err(err) => return Err(io_err(source_path, &err)),
        };
        // The file can have grown since its size was read.
        size += read as u64;
        if size > max_size {
            return Ok(None);
        }
        hasher.update(&chunk[..read]);
        temporary.write(&chunk[..read])?;
    }
    temporary.flush()?;
    let sha256 = hex(&hasher.finalize(), source_path)?;
    let dest = blob_path(layout, &sha256);
    let attachments = layout.attachments_dir();
    let algorithm = attachments.join("sha256");
    let shard = algorithm.join(&sha256.as_str()[..2]);
    fs::create_dir_all(&shard).map_err(|err| io_err(&shard, &err))?;
    if plain_file_size(&dest)?.is_none() {
        temporary.rename_to(&dest)?;
    }
    // Also for a blob that was there: who wrote it may not have flushed its folders.
    for folder in [
        &shard,
        &algorithm,
        &attachments,
        &layout.root().to_path_buf(),
    ] {
        sync_dir(folder)?;
    }
    Ok(Some((sha256, size)))
}

/// A file being written in the workspace folder, removed when it drops unless it was renamed.
struct Temporary {
    path: PathBuf,
    file: Option<File>,
    renamed: bool,
}

impl Temporary {
    fn create(folder: &Path) -> Result<Self> {
        static NEXT: AtomicU64 = AtomicU64::new(0);
        let mut attempts = 0;
        loop {
            let number = NEXT.fetch_add(1, Ordering::Relaxed);
            let path = folder.join(format!("blob-{}-{number}.tmp", std::process::id()));
            match File::create_new(&path) {
                Ok(file) => {
                    return Ok(Self {
                        path,
                        file: Some(file),
                        renamed: false,
                    });
                }
                // Left behind by a process that had this one's ID.
                Err(err)
                    if err.kind() == io::ErrorKind::AlreadyExists
                        && attempts < TEMPORARY_ATTEMPTS =>
                {
                    attempts += 1;
                }
                Err(err) => return Err(io_err(&path, &err)),
            }
        }
    }

    fn write(&mut self, bytes: &[u8]) -> Result<()> {
        match &mut self.file {
            Some(file) => file
                .write_all(bytes)
                .map_err(|err| io_err(&self.path, &err)),
            None => Ok(()),
        }
    }

    /// Flushes what was written and closes the file.
    fn flush(&mut self) -> Result<()> {
        match self.file.take() {
            Some(file) => file.sync_all().map_err(|err| io_err(&self.path, &err)),
            None => Ok(()),
        }
    }

    fn rename_to(&mut self, dest: &Path) -> Result<()> {
        match fs::rename(&self.path, dest) {
            Ok(()) => {
                self.renamed = true;
                Ok(())
            }
            // Another process stored the same content meanwhile and someone has it open, which
            // on Windows refuses the replacement.
            Err(_) if plain_file_size(dest)?.is_some() => Ok(()),
            Err(err) => Err(io_err(dest, &err)),
        }
    }
}

impl Drop for Temporary {
    fn drop(&mut self) {
        self.file = None;
        if !self.renamed {
            // This call's own file; what failed is already on its way to the caller.
            let _ = fs::remove_file(&self.path);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::super::layout::ScratchDir;
    use super::*;

    /// Gives `left` bytes and then fails, as a source that goes away midway does.
    struct Fails {
        left: usize,
    }

    impl Read for Fails {
        fn read(&mut self, buffer: &mut [u8]) -> io::Result<usize> {
            if self.left == 0 {
                return Err(io::Error::other("the drive was removed"));
            }
            let read = self.left.min(buffer.len());
            buffer[..read].fill(7);
            self.left -= read;
            Ok(read)
        }
    }

    /// Every file below `folder`.
    fn files(folder: &Path) -> Vec<PathBuf> {
        let mut found = Vec::new();
        for entry in fs::read_dir(folder).unwrap() {
            let path = entry.unwrap().path();
            if path.is_dir() {
                found.extend(files(&path));
            } else {
                found.push(path);
            }
        }
        found
    }

    #[test]
    fn a_copy_that_fails_midway_leaves_no_file() {
        let scratch = ScratchDir::new("blob-midway");
        let layout = Layout::new(scratch.path());

        let failed = store_from(
            &layout,
            Fails {
                left: 3 * CHUNK_BYTES,
            },
            Path::new("source"),
            u64::MAX,
        );

        assert!(
            matches!(&failed, Err(StoreError::Io { path, .. }) if path == "source"),
            "{failed:?}"
        );
        assert_eq!(files(scratch.path()), Vec::<PathBuf>::new());
    }

    #[test]
    fn a_source_that_outgrows_the_limit_while_it_is_read_leaves_no_file() {
        let scratch = ScratchDir::new("blob-grows");
        let layout = Layout::new(scratch.path());
        let source = [1_u8; 11];

        let refused = store_from(&layout, &source[..], Path::new("source"), 10).unwrap();

        assert_eq!(refused, None);
        assert_eq!(files(scratch.path()), Vec::<PathBuf>::new());

        let stored = store_from(&layout, &source[..10], Path::new("source"), 10).unwrap();
        assert_eq!(stored.map(|(_, size)| size), Some(10));
        assert_eq!(files(scratch.path()).len(), 1);
    }
}
