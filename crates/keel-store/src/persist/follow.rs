//! Reading what the other local processes append to their logs while the workspace is open.
//!
//! A store keeps, for every log segment it has read, where the next record starts and how long the
//! file was when it last looked. A scan lists the peers and their segments, reads from that offset
//! on only the segments whose length changed (and the ones that end in a record that does not check
//! out, which are read at every call, see below), and imports the records that are complete and
//! whose checksum matches straight from the other peer's log: the record is in that log already, so
//! it is not written again to this peer's.
//!
//! * A file that ends inside a record, or inside a header, is a writer that is still appending
//!   (or one that died): the scan imports nothing from it, reports nothing, and reads the rest
//!   when the file has grown. The offset moves only past records that were imported or that
//!   cannot be imported, never past bytes that were not read. Only a complete, valid record found
//!   inside the missing record's bytes shows that the length was damaged; a search that ran out
//!   of its budget shows nothing (a large append in flight does that), so the tail stays an
//!   append in flight. Such a file is not opened again while its length has not changed.
//! * A record that does not check out and has bytes after it, a header that does not check out
//!   and has records after it, a segment of another workspace, a record's length that reaches
//!   past the end of the file with a complete record inside it, and a segment shorter than what
//!   was read from it are damage: the scan reports them once and stops reading that segment, and
//!   nothing else. Logs are never cut and never skipped over, because without a trusted length
//!   there is no way to find the next record.
//! * A record that does not check out and reaches exactly to the end of the file (or a file of
//!   zeros from there on) may be an append the writer has not finished: a file whose size grew
//!   before its data landed shows exactly that. The scan treats it like an incomplete tail, and
//!   reads it again at every call, whatever the length, until it is whole. It is damage once
//!   bytes follow it. The cost is the bytes of that one record at every call, for as long as the
//!   file ends that way (a writer that died there leaves it so). Unlike a file that ends inside a
//!   record, such a file is opened at every call even when its length has not changed.
//! * A record that checks out and that the library refuses is reported and passed over, as a
//!   load does.
//!
//! While the store holds its peer slot its own peer's segments are not read: this process is
//! their only writer. Without a slot (the store went read-only, and another process may write as
//! that peer from then on) they are read like the others', from where the load left them; the
//! records of them that the document holds already are not counted.

use std::collections::{BTreeMap, BTreeSet};
use std::fs::{self, File};
use std::io::{self, Read, Seek, SeekFrom};
use std::path::{Path, PathBuf};

use keel_domain::{PeerId, WorkspaceId};
use loro::VersionVector;

use super::layout::Layout;
use super::log::{self, HEADER_LEN, Tail};
use super::{LogPosition, SkipKind, Skipped, Source, import_record, skip_for_tail};
use crate::doc::WorkspaceDoc;
use crate::error::StoreError;

/// How far one segment was read.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(super) struct SegmentRead {
    /// Where the next record starts: right after the last record read. Before the header is
    /// whole it is 0.
    offset: u64,
    /// How many bytes the file had when it was read.
    len: u64,
    /// Reading stopped for good: the segment holds damage (the load or an earlier scan reported
    /// it).
    stopped: bool,
    /// What follows `offset` may be an append that is not finished, but does not look like an
    /// incomplete record, so it is read again at every call.
    suspect: bool,
}

impl SegmentRead {
    /// Whether reading stopped for good at damage.
    pub(super) const fn is_stopped(&self) -> bool {
        self.stopped
    }

    /// What is known of a segment of `len` bytes whose records were read and left `tail`.
    pub(super) const fn after(tail: &Tail, len: u64) -> Self {
        let (offset, stopped, suspect) = match tail {
            Tail::Clean => (len, false, false),
            // Only a record that was found inside the tail is damage. A search that ran out of
            // its budget shows nothing, and an append in flight is as long as it is.
            Tail::Incomplete { offset, found, .. } => (*offset, *found, false),
            Tail::Invalid { offset, at_end, .. } => (*offset, !*at_end, *at_end),
            Tail::WrongWorkspace { .. } => (0, true, false),
        };
        Self {
            offset,
            len,
            stopped,
            suspect,
        }
    }
}

/// The identity of a segment: its peer and number.
pub(super) type SegmentKey = (PeerId, u64);

/// What a store knows of the other processes' logs: how far each segment was read, which
/// snapshot was the newest when the folder was last looked at, and how many segments scans opened.
pub(super) struct Follow {
    reads: BTreeMap<SegmentKey, SegmentRead>,
    /// Where final damage was reported to a caller already (by an open, a scan or a compaction),
    /// so that a later reload of the logs, which reads a damaged segment from its start again,
    /// does not report it a second time.
    reported: BTreeSet<LogPosition>,
    /// The final damage that compactions found and no open or scan had reported, until
    /// [`take_kept_damage`](Self::take_kept_damage) hands it out.
    kept: Vec<Skipped>,
    /// The number of the newest snapshot file there was when the folder was last looked at; a
    /// newer one means another process compacted meanwhile.
    pub(super) snapshots_seen: u64,
    opened: u64,
}

/// What a scan imported.
#[derive(Debug, Default)]
pub(super) struct Followed {
    /// How many records were imported.
    pub records: usize,
    /// The bytes of those records' blobs.
    pub bytes: u64,
    /// Segments of other peers with a record the document did not hold before.
    pub foreign_to_flush: Vec<PathBuf>,
}

/// The bytes of the file `path` from `start` on.
fn read_from(path: &Path, start: u64) -> io::Result<Vec<u8>> {
    let mut file = File::open(path)?;
    if start > 0 {
        file.seek(SeekFrom::Start(start))?;
    }
    let mut bytes = Vec::new();
    file.read_to_end(&mut bytes)?;
    Ok(bytes)
}

/// What a scan works with.
struct Scan<'a> {
    layout: &'a Layout,
    workspace: WorkspaceId,
    /// What the document held before the scan: a record of another peer's segment that it holds
    /// already needs no flush.
    baseline: VersionVector,
    /// The peer of the store. Records of it that the document holds are not taken in.
    own: PeerId,
    skipped: &'a mut Vec<Skipped>,
    followed: Followed,
    /// Where the final damage this scan reported is.
    reported: Vec<LogPosition>,
}

impl Scan<'_> {
    /// Reports `entry` as damage that is final: no later scan reports it again.
    fn report_final(&mut self, entry: Skipped) {
        if let Source::Log(at) = entry.source {
            self.reported.push(at);
        }
        self.skipped.push(entry);
    }
}

impl Follow {
    /// What a load of all logs left, with the final damage it reported (see
    /// [`OpenReport::damage`](super::OpenReport::damage)).
    pub(super) fn new(
        reads: BTreeMap<SegmentKey, SegmentRead>,
        snapshots_seen: u64,
        damage: &[Skipped],
    ) -> Self {
        let mut follow = Self {
            reads,
            reported: BTreeSet::new(),
            kept: Vec::new(),
            snapshots_seen,
            opened: 0,
        };
        follow.note_reported(damage);
        follow
    }

    fn note_reported(&mut self, damage: &[Skipped]) {
        self.reported
            .extend(damage.iter().filter_map(|entry| match entry.source {
                Source::Log(at) => Some(at),
                Source::Snapshot { .. } => None,
            }));
    }

    /// Keeps the entries of `damage`, the final damage a load of all logs found, that no open,
    /// scan or compaction reported before. They count as reported from here on.
    pub(super) fn keep_unreported(&mut self, damage: &[Skipped]) {
        let fresh: Vec<Skipped> = damage
            .iter()
            .filter(|entry| match entry.source {
                Source::Log(at) => {
                    !self.reported.contains(&at)
                        && !self
                            .reads
                            .get(&(at.peer, at.segment))
                            .is_some_and(SegmentRead::is_stopped)
                }
                Source::Snapshot { .. } => false,
            })
            .cloned()
            .collect();
        self.note_reported(&fresh);
        self.kept.extend(fresh);
    }

    /// What [`keep_unreported`](Self::keep_unreported) kept since the last call.
    pub(super) fn take_kept_damage(&mut self) -> Vec<Skipped> {
        std::mem::take(&mut self.kept)
    }

    /// Every log is read again by the next scan, from its start.
    pub(super) fn forget_reads(&mut self) {
        self.reads.clear();
        self.reported.clear();
    }

    /// Replaces what is known of the logs by what a load of all of them left.
    pub(super) fn replace_reads(&mut self, reads: BTreeMap<SegmentKey, SegmentRead>) {
        self.reads = reads;
    }

    /// The segment was removed; a segment of that name can be created again.
    pub(super) fn forget_segment(&mut self, key: SegmentKey) {
        self.reads.remove(&key);
        self.reported.retain(|at| (at.peer, at.segment) != key);
    }

    /// How many segments scans opened for reading.
    pub(super) const fn opened(&self) -> u64 {
        self.opened
    }

    /// Imports into `doc` the records that other peers than `own` appended to their logs since
    /// the last scan or load, and brings what is known of the logs forward. What cannot be read
    /// goes into `skipped`. While the store holds no slot (`writing` is false) it has let its
    /// peer go, so another process may write as `own` from then on: its segments are read like
    /// the others'. What the store itself appended is in the document and is not counted.
    ///
    /// Fails only before the first record is imported, when the peers cannot be listed.
    pub(super) fn scan(
        &mut self,
        layout: &Layout,
        workspace: WorkspaceId,
        doc: &mut WorkspaceDoc,
        (own, writing): (PeerId, bool),
        skipped: &mut Vec<Skipped>,
    ) -> Result<Followed, StoreError> {
        let before = doc.doc.oplog_vv();
        let mut scan = Scan {
            layout,
            workspace,
            baseline: before.clone(),
            own,
            skipped,
            followed: Followed::default(),
            reported: Vec::new(),
        };
        let peers = layout.peers()?;
        // The segments (and the peers whose list could not be read) that are still there.
        let mut present = BTreeSet::new();
        let mut unlisted = BTreeSet::new();
        for peer in peers {
            if writing && peer == own {
                continue;
            }
            match layout.segments(peer) {
                Ok(numbers) => {
                    for number in numbers {
                        if self.segment(&mut scan, doc, (peer, number)) {
                            present.insert((peer, number));
                        }
                    }
                }
                Err(err) => {
                    unlisted.insert(peer);
                    scan.skipped.push(Skipped {
                        source: Source::Log(LogPosition {
                            peer,
                            segment: 0,
                            offset: 0,
                        }),
                        kind: SkipKind::Unreadable,
                        detail: err.to_string(),
                    });
                }
            }
        }
        self.reads.retain(|key, _| {
            (writing && key.0 == own) || present.contains(key) || unlisted.contains(&key.0)
        });
        self.reported.extend(scan.reported.iter().copied());
        self.reported
            .retain(|at| self.reads.contains_key(&(at.peer, at.segment)));
        if doc.doc.oplog_vv() != before {
            doc.rescan();
        }
        Ok(scan.followed)
    }

    /// Reads what was added to one segment since it was last read. `false` when the segment is
    /// gone.
    fn segment(&mut self, scan: &mut Scan<'_>, doc: &mut WorkspaceDoc, key: SegmentKey) -> bool {
        let (peer, number) = key;
        let at = |offset: u64| LogPosition {
            peer,
            segment: number,
            offset,
        };
        let path = scan.layout.segment(peer, number);
        let known = self.reads.get(&key).copied();
        let len = match fs::metadata(&path) {
            Ok(meta) => meta.len(),
            Err(err) if err.kind() == io::ErrorKind::NotFound => return false,
            Err(err) => {
                scan.skipped.push(Skipped {
                    source: Source::Log(at(known.map_or(0, |read| read.offset))),
                    kind: SkipKind::Unreadable,
                    detail: err.to_string(),
                });
                return true;
            }
        };
        if let Some(read) = known {
            if read.stopped {
                return true;
            }
            if len < read.offset {
                scan.report_final(Skipped {
                    source: Source::Log(at(read.offset)),
                    kind: SkipKind::Damaged,
                    detail: format!(
                        "the segment has {len} bytes, fewer than the {} that were read from it",
                        read.offset
                    ),
                });
                self.reads.insert(
                    key,
                    SegmentRead {
                        stopped: true,
                        suspect: false,
                        len,
                        ..read
                    },
                );
                return true;
            }
            if len == read.len && !read.suspect {
                return true;
            }
        }
        // A header that was not whole is read again from the start.
        let start = known.map_or(0, |read| {
            if read.offset < HEADER_LEN as u64 {
                0
            } else {
                read.offset
            }
        });
        self.opened += 1;
        let bytes = match read_from(&path, start) {
            Ok(bytes) => bytes,
            Err(err) if err.kind() == io::ErrorKind::NotFound => return false,
            Err(err) => {
                scan.skipped.push(Skipped {
                    source: Source::Log(at(start)),
                    kind: SkipKind::Unreadable,
                    detail: err.to_string(),
                });
                return true;
            }
        };
        let read = import_from(scan, doc, key, path, (start, &bytes));
        self.reads.insert(key, read);
        true
    }
}

/// Imports the records of `bytes`, which are the bytes of the segment `path` from `start` on, and
/// returns what is known of the segment afterwards.
fn import_from(
    scan: &mut Scan<'_>,
    doc: &mut WorkspaceDoc,
    (peer, number): SegmentKey,
    path: PathBuf,
    (start, bytes): (u64, &[u8]),
) -> SegmentRead {
    let at = |offset: u64| LogPosition {
        peer,
        segment: number,
        offset,
    };
    let read_len = start + bytes.len() as u64;
    let parsed = if start == 0 {
        log::parse(bytes, scan.workspace, peer)
    } else {
        log::parse_records(bytes, start)
    };
    let mut brings_new = false;
    for record in &parsed.records {
        match import_record(doc, record.blob) {
            Ok(imported) => {
                let new = !scan.baseline.includes_vv(&imported.end);
                brings_new |= new;
                // What this store appended itself is in its document and in its stats.
                if new || peer != scan.own {
                    scan.followed.records += 1;
                    scan.followed.bytes += record.blob.len() as u64;
                }
            }
            Err(detail) => scan.report_final(Skipped {
                source: Source::Log(at(record.offset)),
                kind: SkipKind::Unimportable,
                detail,
            }),
        }
    }
    let read = SegmentRead::after(&parsed.tail, read_len);
    // An append in flight is not a finding; damage is, once.
    if read.stopped
        && let Some(entry) = skip_for_tail(
            &parsed.tail,
            usize::try_from(read_len).unwrap_or(usize::MAX),
            &at,
        )
    {
        scan.report_final(entry);
    }
    if brings_new {
        scan.followed.foreign_to_flush.push(path);
    }
    read
}
