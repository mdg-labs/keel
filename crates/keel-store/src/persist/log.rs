//! One peer's update log: segment files of checksummed records.
//!
//! ```text
//! segment = header record*
//! header  = "KEELSEG1" | workspace id (36 ASCII bytes) | peer id (u64 LE) | crc32 of the above (u32 LE)
//! record  = len (u32 LE, > 0) | crc32 of the len bytes and the blob (u32 LE) | blob (len bytes)
//! ```
//!
//! The header ties the file to its workspace and its peer, so a segment copied in from another
//! workspace or moved to another peer's directory is recognised before any of its records is
//! read. The checksum covers the length bytes, and `len > 0` rules out a zero-filled tail, so
//! neither a torn append nor a file extended with zeros parses as a record.
//!
//! A reader never skips a record it cannot parse: what follows the last good record is a
//! [`Tail`], and nothing after a bad record is read, because without a trusted length there is
//! no way to find where the next record starts.

use std::fs::{File, OpenOptions};
use std::io::{self, Seek, SeekFrom, Write};
use std::path::{Path, PathBuf};

use keel_domain::{PeerId, WorkspaceId};

use super::layout::{io_err, sync_dir};
use crate::error::StoreError;

const MAGIC: &[u8; 8] = b"KEELSEG1";
const WORKSPACE_TEXT_LEN: usize = 36;
const PEER_AT: usize = MAGIC.len() + WORKSPACE_TEXT_LEN;
const HEADER_CRC_AT: usize = PEER_AT + 8;
pub(crate) const HEADER_LEN: usize = HEADER_CRC_AT + 4;
const RECORD_HEADER_LEN: usize = 8;

/// The most bytes the search for a record inside an incomplete tail may checksum, in all. The
/// search tries a record at every offset of the tail, and a candidate whose length field fits
/// the tail checksums that many bytes, so a damaged tail of size `n` could cost on the order of
/// `n` squared. A real torn append has no candidate that fits, or a few, and costs a small
/// fraction of this; a CRC-32 runs at some gigabytes a second, so the bound keeps a read of one
/// segment well under a second. A search that reaches it has not shown that no record is inside,
/// so it reports one (see [`Tail::Incomplete`]).
const RECORD_SEARCH_BUDGET: usize = 64 * 1024 * 1024;

fn checksum(parts: &[&[u8]]) -> u32 {
    let mut hasher = crc32fast::Hasher::new();
    for part in parts {
        hasher.update(part);
    }
    hasher.finalize()
}

fn encode_header(workspace: WorkspaceId, peer: PeerId) -> [u8; HEADER_LEN] {
    let mut header = [0; HEADER_LEN];
    header[..MAGIC.len()].copy_from_slice(MAGIC);
    header[MAGIC.len()..PEER_AT].copy_from_slice(workspace.to_string().as_bytes());
    header[PEER_AT..HEADER_CRC_AT].copy_from_slice(&peer.get().to_le_bytes());
    let crc = checksum(&[&header[..HEADER_CRC_AT]]);
    header[HEADER_CRC_AT..].copy_from_slice(&crc.to_le_bytes());
    header
}

fn encode_record(blob: &[u8]) -> Result<Vec<u8>, StoreError> {
    let len = u32::try_from(blob.len())
        .ok()
        .filter(|len| *len > 0)
        .ok_or(StoreError::RecordTooLarge(blob.len()))?;
    let len = len.to_le_bytes();
    let mut record = Vec::with_capacity(RECORD_HEADER_LEN + blob.len());
    record.extend_from_slice(&len);
    record.extend_from_slice(&checksum(&[&len, blob]).to_le_bytes());
    record.extend_from_slice(blob);
    Ok(record)
}

/// What follows the last record that parsed.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) enum Tail {
    /// The file ends exactly after a record.
    Clean,
    /// The file ends inside the header or a record: the next record is not all there. What a
    /// writer that died mid-append leaves, or one still appending. `record_inside` is set when
    /// a complete, valid record starts somewhere in the missing record's bytes, which a torn
    /// append never leaves: the length field was damaged. It is set as well when the search for
    /// such a record ran out of its budget ([`RECORD_SEARCH_BUDGET`]) before it had covered the
    /// tail: the tail is then not shown to be only a torn append, and its segment is kept.
    Incomplete { offset: u64, record_inside: bool },
    /// The next record, or the header, does not check out.
    Invalid { offset: u64, reason: String },
    /// The header names another workspace.
    WrongWorkspace { found: String },
}

impl Tail {
    /// Whether the tail is only an interrupted append: nothing was lost that a record held.
    pub(crate) fn is_torn_only(&self) -> bool {
        matches!(
            self,
            Self::Incomplete {
                record_inside: false,
                ..
            }
        )
    }
}

/// One record of a segment: its blob and where it starts in the file.
#[derive(Debug)]
pub(crate) struct Record<'a> {
    pub blob: &'a [u8],
    pub offset: u64,
}

/// A segment read as far as it parses.
#[derive(Debug)]
pub(crate) struct Parsed<'a> {
    pub records: Vec<Record<'a>>,
    pub tail: Tail,
}

/// Reads a segment that should belong to `workspace` and `peer`.
pub(crate) fn parse(bytes: &[u8], workspace: WorkspaceId, peer: PeerId) -> Parsed<'_> {
    if let Err(tail) = check_header(bytes, workspace, peer) {
        return Parsed {
            records: Vec::new(),
            tail,
        };
    }
    let mut records = Vec::new();
    let mut at = HEADER_LEN;
    let tail = loop {
        let rest = &bytes[at..];
        if rest.is_empty() {
            break Tail::Clean;
        }
        let offset = at as u64;
        match record_at(rest) {
            RecordAt::Whole(blob) => {
                records.push(Record { blob, offset });
                at += RECORD_HEADER_LEN + blob.len();
            }
            RecordAt::Incomplete => {
                break Tail::Incomplete {
                    offset,
                    record_inside: record_may_be_inside(rest, RECORD_SEARCH_BUDGET),
                };
            }
            RecordAt::Invalid(reason) => {
                break Tail::Invalid {
                    offset,
                    reason: reason.to_owned(),
                };
            }
        }
    };
    Parsed { records, tail }
}

fn check_header(bytes: &[u8], workspace: WorkspaceId, peer: PeerId) -> Result<(), Tail> {
    let invalid = |reason: &str| Tail::Invalid {
        offset: 0,
        reason: reason.to_owned(),
    };
    if bytes.len() < HEADER_LEN {
        let expected = encode_header(workspace, peer);
        return Err(if expected.starts_with(bytes) {
            Tail::Incomplete {
                offset: 0,
                record_inside: false,
            }
        } else {
            invalid("the header is not a Keel log header")
        });
    }
    let header = &bytes[..HEADER_LEN];
    if &header[..MAGIC.len()] != MAGIC {
        return Err(invalid("not a Keel log segment"));
    }
    let stored = u32::from_le_bytes(header[HEADER_CRC_AT..].try_into().expect("4 bytes"));
    if stored != checksum(&[&header[..HEADER_CRC_AT]]) {
        return Err(invalid("the header checksum does not match"));
    }
    let found = &header[MAGIC.len()..PEER_AT];
    if found != workspace.to_string().as_bytes() {
        return Err(Tail::WrongWorkspace {
            found: String::from_utf8_lossy(found).into_owned(),
        });
    }
    let found_peer =
        u64::from_le_bytes(header[PEER_AT..HEADER_CRC_AT].try_into().expect("8 bytes"));
    if found_peer != peer.get() {
        return Err(invalid(&format!(
            "the segment belongs to peer {found_peer}, not to the peer directory it is in"
        )));
    }
    Ok(())
}

enum RecordAt<'a> {
    Whole(&'a [u8]),
    Incomplete,
    Invalid(&'static str),
}

/// A record's frame that fits in the bytes there are: its length bytes, its blob and the
/// checksum it claims.
struct Frame<'a> {
    len_bytes: &'a [u8],
    blob: &'a [u8],
    stored: u32,
}

impl Frame<'_> {
    fn is_valid(&self) -> bool {
        checksum(&[self.len_bytes, self.blob]) == self.stored
    }
}

/// The frame at the start of `rest`, or what is wrong with it before any checksum is computed.
fn frame_at(rest: &[u8]) -> Result<Frame<'_>, RecordAt<'_>> {
    if rest.len() < RECORD_HEADER_LEN {
        return Err(RecordAt::Incomplete);
    }
    let len_bytes = &rest[..4];
    let len = u32::from_le_bytes(len_bytes.try_into().expect("4 bytes"));
    let stored = u32::from_le_bytes(rest[4..8].try_into().expect("4 bytes"));
    let Ok(len) = usize::try_from(len) else {
        return Err(RecordAt::Invalid("the record length does not fit memory"));
    };
    if len == 0 {
        return Err(RecordAt::Invalid("a record of length 0"));
    }
    let Some(end) = RECORD_HEADER_LEN.checked_add(len) else {
        return Err(RecordAt::Invalid("the record length does not fit memory"));
    };
    if rest.len() < end {
        return Err(RecordAt::Incomplete);
    }
    Ok(Frame {
        len_bytes,
        blob: &rest[RECORD_HEADER_LEN..end],
        stored,
    })
}

fn record_at(rest: &[u8]) -> RecordAt<'_> {
    match frame_at(rest) {
        Ok(frame) if frame.is_valid() => RecordAt::Whole(frame.blob),
        Ok(_) => RecordAt::Invalid("the record checksum does not match"),
        Err(other) => other,
    }
}

/// Whether a complete, valid record starts at some offset of `rest` after the first, or the
/// search could not tell within `budget`, the most bytes it may checksum in all. Every candidate
/// whose length fits `rest` costs its length and four bytes more, so a search over bytes that
/// all claim long records stops after `budget` and answers `true`: the answer that keeps a
/// segment is the safe one.
fn record_may_be_inside(rest: &[u8], mut budget: usize) -> bool {
    for skip in 1..rest.len() {
        let Ok(frame) = frame_at(&rest[skip..]) else {
            continue;
        };
        let cost = frame.len_bytes.len() + frame.blob.len();
        let Some(left) = budget.checked_sub(cost) else {
            return true;
        };
        budget = left;
        if frame.is_valid() {
            return true;
        }
    }
    false
}

/// The one writer of a peer's current segment. The holder of the peer's lock creates it.
#[derive(Debug)]
pub(crate) struct LogWriter {
    file: File,
    path: PathBuf,
}

impl LogWriter {
    /// Creates segment `path` with its header, flushed, and its directory entry made durable.
    pub(crate) fn create(
        path: &Path,
        workspace: WorkspaceId,
        peer: PeerId,
    ) -> Result<Self, StoreError> {
        let made = (|| -> io::Result<File> {
            let mut file = OpenOptions::new().write(true).create_new(true).open(path)?;
            file.write_all(&encode_header(workspace, peer))?;
            file.sync_all()?;
            Ok(file)
        })()
        .map_err(|err| io_err(path, &err))?;
        path.parent().map_or(Ok(()), sync_dir)?;
        Ok(Self::from_file(made, path))
    }

    /// Continues the segment at `path`, whose bytes the caller has parsed as clean.
    pub(crate) fn resume(path: &Path) -> Result<Self, StoreError> {
        let mut file = OpenOptions::new()
            .write(true)
            .open(path)
            .map_err(|err| io_err(path, &err))?;
        file.seek(SeekFrom::End(0))
            .map_err(|err| io_err(path, &err))?;
        Ok(Self::from_file(file, path))
    }

    pub(crate) fn from_file(file: File, path: &Path) -> Self {
        Self {
            file,
            path: path.to_path_buf(),
        }
    }

    pub(crate) fn path(&self) -> &Path {
        &self.path
    }

    /// Appends one record and returns after `sync_all` has returned for it: only then may the
    /// command that produced `blob` be acknowledged.
    pub(crate) fn append(&mut self, blob: &[u8]) -> Result<(), StoreError> {
        let record = encode_record(blob)?;
        self.file
            .write_all(&record)
            .and_then(|()| self.file.sync_all())
            .map_err(|err| io_err(&self.path, &err))
    }
}

#[cfg(test)]
mod tests {
    use keel_domain::{IdSourceExt, SeededIdSource};

    use super::*;

    fn ids() -> (WorkspaceId, PeerId) {
        (SeededIdSource::new(1).next_id(), PeerId::new(77))
    }

    fn segment(blobs: &[&[u8]]) -> Vec<u8> {
        let (workspace, peer) = ids();
        let mut bytes = encode_header(workspace, peer).to_vec();
        for blob in blobs {
            bytes.extend(encode_record(blob).unwrap());
        }
        bytes
    }

    #[test]
    fn every_prefix_of_a_segment_is_incomplete_and_the_whole_parses() {
        let (workspace, peer) = ids();
        let bytes = segment(&[b"one", b"second update"]);
        for cut in 0..bytes.len() {
            let parsed = parse(&bytes[..cut], workspace, peer);
            let at_boundary = cut == HEADER_LEN || cut == HEADER_LEN + RECORD_HEADER_LEN + 3;
            if at_boundary {
                assert_eq!(parsed.tail, Tail::Clean, "cut {cut}");
            } else {
                assert!(parsed.tail.is_torn_only(), "cut {cut}: {:?}", parsed.tail);
            }
        }
        let parsed = parse(&bytes, workspace, peer);
        assert_eq!(parsed.records.len(), 2);
        assert_eq!(parsed.records[1].blob, b"second update");
        assert_eq!(parsed.records[0].offset, HEADER_LEN as u64);
        assert_eq!(parsed.tail, Tail::Clean);
    }

    #[test]
    fn a_flipped_bit_in_a_record_is_invalid_or_leaves_no_record_behind() {
        let (workspace, peer) = ids();
        let bytes = segment(&[b"first", b"second record"]);
        let second = HEADER_LEN + RECORD_HEADER_LEN + 5;
        for bit in 0..(bytes.len() - second) * 8 {
            let mut damaged = bytes.clone();
            damaged[second + bit / 8] ^= 1 << (bit % 8);
            let parsed = parse(&damaged, workspace, peer);
            assert_eq!(parsed.records.len(), 1, "bit {bit} was accepted");
            assert_ne!(parsed.tail, Tail::Clean, "bit {bit}");
        }
    }

    #[test]
    fn a_zero_filled_tail_is_invalid() {
        let (workspace, peer) = ids();
        let mut bytes = segment(&[b"first"]);
        bytes.extend([0; 20]);
        let parsed = parse(&bytes, workspace, peer);
        assert_eq!(parsed.records.len(), 1);
        assert!(matches!(parsed.tail, Tail::Invalid { .. }));
    }

    #[test]
    fn damage_in_the_middle_stops_the_read_there() {
        let (workspace, peer) = ids();
        let mut bytes = segment(&[b"one", b"two", b"three"]);
        let second = HEADER_LEN + RECORD_HEADER_LEN + 3;
        bytes[second + RECORD_HEADER_LEN] ^= 0xff;
        let parsed = parse(&bytes, workspace, peer);
        assert_eq!(parsed.records.len(), 1);
        assert_eq!(
            parsed.tail,
            Tail::Invalid {
                offset: second as u64,
                reason: "the record checksum does not match".to_owned()
            }
        );
    }

    #[test]
    fn a_length_raised_past_the_end_leaves_a_record_inside_only_when_one_follows() {
        let (workspace, peer) = ids();
        let mut bytes = segment(&[b"one", b"two", b"three"]);
        let second = HEADER_LEN + RECORD_HEADER_LEN + 3;
        bytes[second + 3] = 0x40;
        let parsed = parse(&bytes, workspace, peer);
        assert_eq!(parsed.records.len(), 1);
        assert_eq!(
            parsed.tail,
            Tail::Incomplete {
                offset: second as u64,
                record_inside: true
            }
        );
    }

    /// Bytes in which every fourth offset claims a record of `claimed` bytes that fits what
    /// follows and fails its checksum, after a first length that reaches past the end.
    fn tail_of_long_claims(total: usize, claimed: u16) -> Vec<u8> {
        let mut tail = vec![0xff; 4];
        let claim = [claimed.to_le_bytes()[0], claimed.to_le_bytes()[1], 0, 0];
        while tail.len() < total {
            tail.extend(claim);
        }
        tail
    }

    #[test]
    fn the_search_inside_a_tail_gives_up_at_its_budget_and_keeps_the_segment() {
        let tail = tail_of_long_claims(8192, 2000);
        // About 1,500 candidates of 2,000 bytes each: 3 million bytes in all.
        assert!(!record_may_be_inside(&tail, 4 * 1024 * 1024));
        assert!(record_may_be_inside(&tail, 1024 * 1024));
        // The budget is spent by what is checksummed, not by the offsets looked at.
        assert!(record_may_be_inside(&tail, 2000 + 3));
        assert!(!record_may_be_inside(&tail, usize::MAX));
        assert!(!record_may_be_inside(&[], 0));
    }

    #[test]
    fn a_tail_that_runs_the_search_out_of_budget_is_not_torn_only() {
        let (workspace, peer) = ids();
        let mut bytes = segment(&[b"first"]);
        // Claims of 20,000 bytes at every fourth offset of a 70,000-byte tail: about 220 million
        // bytes to checksum, past the budget.
        bytes.extend(tail_of_long_claims(70_000, 20_000));
        let parsed = parse(&bytes, workspace, peer);
        assert_eq!(parsed.records.len(), 1);
        assert_eq!(
            parsed.tail,
            Tail::Incomplete {
                offset: (HEADER_LEN + RECORD_HEADER_LEN + 5) as u64,
                record_inside: true
            }
        );
        assert!(!parsed.tail.is_torn_only());
    }

    #[test]
    fn a_torn_append_with_no_record_inside_is_still_torn_only() {
        let (workspace, peer) = ids();
        let whole = segment(&[b"first", b"second record that is cut"]);
        let cut = HEADER_LEN + RECORD_HEADER_LEN + 5 + RECORD_HEADER_LEN + 10;
        let parsed = parse(&whole[..cut], workspace, peer);
        assert!(parsed.tail.is_torn_only(), "{:?}", parsed.tail);
    }

    #[test]
    fn a_header_of_another_workspace_or_peer_is_refused() {
        let (workspace, peer) = ids();
        let other: WorkspaceId = SeededIdSource::new(2).next_id();
        let bytes = segment(&[b"one"]);
        assert!(matches!(
            parse(&bytes, other, peer).tail,
            Tail::WrongWorkspace { .. }
        ));
        assert!(matches!(
            parse(&bytes, workspace, PeerId::new(78)).tail,
            Tail::Invalid { .. }
        ));
        assert!(parse(&bytes, other, peer).records.is_empty());
    }
}
