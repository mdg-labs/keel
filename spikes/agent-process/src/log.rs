//! Per-peer update log: one append-only segment file of records `len u32 LE | crc32 u32 LE | blob`.
//!
//! The CRC covers the length bytes and the blob, so neither a torn tail nor a zero-filled extension
//! of the file ever parses as a record. Only the process holding the peer's lock writes the file;
//! every other process only reads it and never skips a record it cannot parse.

use std::fs::{File, OpenOptions};
use std::io::{self, Read, Seek, SeekFrom, Write};
use std::path::{Path, PathBuf};

pub const HEADER: usize = 8;
pub const MAX_BLOB: usize = 64 * 1024 * 1024;

fn checksum(len_bytes: &[u8], blob: &[u8]) -> u32 {
    let mut h = crc32fast::Hasher::new();
    h.update(len_bytes);
    h.update(blob);
    h.finalize()
}

pub fn encode(blob: &[u8]) -> Vec<u8> {
    let len = u32::try_from(blob.len())
        .expect("blob under 4 GiB")
        .to_le_bytes();
    let mut out = Vec::with_capacity(HEADER + blob.len());
    out.extend_from_slice(&len);
    out.extend_from_slice(&checksum(&len, blob).to_le_bytes());
    out.extend_from_slice(blob);
    out
}

/// What follows the last complete, valid record.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Tail {
    Clean,
    /// The next record is not all there yet: header or blob shorter than declared.
    Incomplete,
    /// The next record does not check out. `at_end`: no bytes follow it in the file.
    Invalid {
        reason: String,
        at_end: bool,
    },
}

pub struct Parsed<'a> {
    /// Each record's blob and the offset just past it, relative to the parsed buffer.
    pub records: Vec<(&'a [u8], usize)>,
    pub valid_len: usize,
    pub tail: Tail,
}

pub fn parse(buf: &[u8]) -> Parsed<'_> {
    let mut pos = 0;
    let mut records = Vec::new();
    let tail = loop {
        let rest = &buf[pos..];
        if rest.is_empty() {
            break Tail::Clean;
        }
        if rest.len() < HEADER {
            break Tail::Incomplete;
        }
        let len = u32::from_le_bytes(rest[0..4].try_into().expect("4 bytes")) as usize;
        let crc = u32::from_le_bytes(rest[4..8].try_into().expect("4 bytes"));
        if len == 0 || len > MAX_BLOB {
            break Tail::Invalid {
                reason: format!("record length {len} at offset {pos}"),
                at_end: rest.iter().all(|b| *b == 0),
            };
        }
        if rest.len() < HEADER + len {
            break Tail::Incomplete;
        }
        let blob = &rest[HEADER..HEADER + len];
        if checksum(&rest[0..4], blob) != crc {
            break Tail::Invalid {
                reason: format!("checksum mismatch at offset {pos}"),
                at_end: rest.len() == HEADER + len,
            };
        }
        pos += HEADER + len;
        records.push((blob, pos));
    };
    Parsed {
        records,
        valid_len: pos,
        tail,
    }
}

/// The owner's view of its own segment when it takes the peer's lock.
#[derive(Debug, PartialEq, Eq)]
pub enum OwnLog {
    /// Records up to `valid_len` are kept. The `torn_bytes` after it, if any, are a strict prefix of
    /// one record with no complete record inside: what a writer that died mid-append leaves, and
    /// what the owner cuts. The same bytes can also be damage to a record readers already imported
    /// (the end of the file lost, or the last record's length raised past the end); the bytes alone
    /// do not tell these apart.
    Usable { valid_len: u64, torn_bytes: u64 },
    /// A record that does not check out, anywhere in the file, or an incomplete record with a
    /// complete one inside it. Records there may have been imported before the damage, so cutting
    /// could make this peer reuse op ids.
    Damaged(String),
}

pub fn check_own(path: &Path) -> io::Result<OwnLog> {
    match std::fs::read(path) {
        Ok(buf) => Ok(classify_own(&buf)),
        Err(e) if e.kind() == io::ErrorKind::NotFound => Ok(classify_own(&[])),
        Err(e) => Err(e),
    }
}

pub fn classify_own(buf: &[u8]) -> OwnLog {
    let p = parse(buf);
    let tail = &buf[p.valid_len..];
    match p.tail {
        Tail::Clean | Tail::Incomplete => match (1..tail.len()).find(|&o| record_at(&tail[o..])) {
            None => OwnLog::Usable {
                valid_len: p.valid_len as u64,
                torn_bytes: tail.len() as u64,
            },
            Some(o) => OwnLog::Damaged(format!(
                "incomplete record at offset {} holds a complete record at offset {}",
                p.valid_len,
                p.valid_len + o
            )),
        },
        Tail::Invalid { reason, .. } => OwnLog::Damaged(reason),
    }
}

/// Whether `rest` starts with a complete record that checks out.
fn record_at(rest: &[u8]) -> bool {
    if rest.len() < HEADER {
        return false;
    }
    let len = u32::from_le_bytes(rest[0..4].try_into().expect("4 bytes")) as usize;
    let crc = u32::from_le_bytes(rest[4..8].try_into().expect("4 bytes"));
    len > 0
        && len <= MAX_BLOB
        && rest.len() >= HEADER + len
        && checksum(&rest[0..4], &rest[HEADER..HEADER + len]) == crc
}

/// How a test splits one record into two writes, to show a reader the record half written.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Split {
    /// Two of the four length bytes.
    InLength,
    /// The 8-byte header and nothing of the blob.
    HeaderOnly,
    /// The header and half the blob.
    MidBlob,
    /// Everything but the last byte.
    LastByteMissing,
    /// The file is first extended with zeros to the record's full size, then the record is written
    /// over them (what a reader can see if the size grows before the data lands).
    ZeroFilled,
}

impl Split {
    pub fn parse(s: &str) -> Option<Split> {
        Some(match s {
            "in-length" => Split::InLength,
            "header-only" => Split::HeaderOnly,
            "mid-blob" => Split::MidBlob,
            "last-byte-missing" => Split::LastByteMissing,
            "zero-filled" => Split::ZeroFilled,
            _ => return None,
        })
    }

    pub const ALL: [&'static str; 5] = [
        "in-length",
        "header-only",
        "mid-blob",
        "last-byte-missing",
        "zero-filled",
    ];
}

pub struct LogWriter {
    file: File,
}

impl LogWriter {
    /// Opens the owner's segment for appending, cutting it back to `valid_len` first.
    pub fn open(path: &Path, valid_len: u64) -> io::Result<LogWriter> {
        let mut file = OpenOptions::new()
            .create(true)
            .truncate(false)
            .read(true)
            .write(true)
            .open(path)?;
        if file.metadata()?.len() != valid_len {
            file.set_len(valid_len)?;
            file.sync_all()?;
        }
        file.seek(SeekFrom::End(0))?;
        Ok(LogWriter { file })
    }

    /// Appends one record and returns once `sync_all` has returned for it.
    pub fn append(&mut self, blob: &[u8]) -> io::Result<()> {
        self.file.write_all(&encode(blob))?;
        self.file.sync_all()
    }

    /// Appends one record in two writes and calls `between` after the first one.
    pub fn append_split(
        &mut self,
        blob: &[u8],
        split: Split,
        between: impl FnOnce(),
    ) -> io::Result<()> {
        let rec = encode(blob);
        if split == Split::ZeroFilled {
            let start = self.file.stream_position()?;
            self.file.set_len(start + rec.len() as u64)?;
            self.file.sync_all()?;
            between();
            self.file.seek(SeekFrom::Start(start))?;
            self.file.write_all(&rec)?;
            return self.file.sync_all();
        }
        let cut = match split {
            Split::InLength => 2,
            Split::HeaderOnly => HEADER,
            Split::MidBlob => HEADER + blob.len() / 2,
            Split::LastByteMissing => rec.len() - 1,
            Split::ZeroFilled => unreachable!(),
        };
        self.file.write_all(&rec[..cut])?;
        self.file.sync_all()?;
        between();
        self.file.write_all(&rec[cut..])?;
        self.file.sync_all()
    }
}

/// A reader's position in another peer's segment. It moves only past records that were imported.
pub struct LogCursor {
    pub path: PathBuf,
    pub offset: u64,
}

pub struct NewRecords {
    /// Each blob with the file offset just past it.
    pub records: Vec<(Vec<u8>, u64)>,
    pub tail: Tail,
}

impl LogCursor {
    pub fn new(path: PathBuf) -> LogCursor {
        LogCursor { path, offset: 0 }
    }

    /// Reads every complete record after `offset`. Does not move the cursor: the caller sets
    /// `offset` to a record's end once that record is imported.
    pub fn read_new(&self) -> io::Result<NewRecords> {
        let mut file = match File::open(&self.path) {
            Ok(f) => f,
            Err(e) if e.kind() == io::ErrorKind::NotFound => {
                return Ok(NewRecords {
                    records: Vec::new(),
                    tail: Tail::Clean,
                })
            }
            Err(e) => return Err(e),
        };
        file.seek(SeekFrom::Start(self.offset))?;
        let mut buf = Vec::new();
        file.read_to_end(&mut buf)?;
        let p = parse(&buf);
        Ok(NewRecords {
            records: p
                .records
                .iter()
                .map(|(blob, end)| (blob.to_vec(), self.offset + *end as u64))
                .collect(),
            tail: p.tail,
        })
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn every_prefix_of_a_record_is_incomplete_and_the_whole_record_parses() {
        let rec = encode(b"update blob");
        for cut in 0..rec.len() {
            let p = parse(&rec[..cut]);
            assert!(p.records.is_empty(), "cut {cut}");
            assert_eq!(p.valid_len, 0);
            let expected = if cut == 0 {
                Tail::Clean
            } else {
                Tail::Incomplete
            };
            assert_eq!(p.tail, expected, "cut {cut}");
        }
        let p = parse(&rec);
        assert_eq!(p.records.len(), 1);
        assert_eq!(p.records[0].0, b"update blob");
        assert_eq!(p.tail, Tail::Clean);
    }

    #[test]
    fn zero_filled_tail_and_flipped_bits_are_invalid() {
        let mut buf = encode(b"first");
        let first = buf.len();
        buf.extend(std::iter::repeat_n(0u8, 20));
        let p = parse(&buf);
        assert_eq!(p.valid_len, first);
        assert!(matches!(p.tail, Tail::Invalid { at_end: true, .. }));

        let mut rec = encode(b"second record");
        for i in 0..rec.len() {
            rec[i] ^= 0x01;
            let p = parse(&rec);
            assert!(p.records.is_empty(), "flip at byte {i} accepted");
            rec[i] ^= 0x01;
        }
    }

    #[test]
    fn damage_followed_by_more_records_is_not_a_torn_tail() {
        let mut buf = encode(b"one");
        let second = buf.len();
        buf.extend(encode(b"two"));
        buf.extend(encode(b"three"));
        buf[second + HEADER] ^= 0xff;
        let p = parse(&buf);
        assert_eq!(p.records.len(), 1);
        assert!(matches!(p.tail, Tail::Invalid { at_end: false, .. }));
    }

    #[test]
    fn every_torn_append_after_complete_records_is_cut() {
        let mut buf = encode(b"one");
        buf.extend(encode(b"two"));
        let valid = buf.len() as u64;
        assert_eq!(
            classify_own(&buf),
            OwnLog::Usable {
                valid_len: valid,
                torn_bytes: 0
            }
        );
        let rec = encode(b"the record being appended");
        for cut in 1..rec.len() {
            let mut torn = buf.clone();
            torn.extend_from_slice(&rec[..cut]);
            assert_eq!(
                classify_own(&torn),
                OwnLog::Usable {
                    valid_len: valid,
                    torn_bytes: cut as u64
                },
                "cut {cut}"
            );
        }
    }

    #[test]
    fn a_zero_filled_tail_is_refused_by_the_owner() {
        let mut buf = encode(b"first");
        buf.extend(std::iter::repeat_n(0u8, 20));
        assert!(matches!(classify_own(&buf), OwnLog::Damaged(_)));
    }

    #[test]
    fn a_flipped_bit_in_a_middle_record_s_length_is_refused_not_cut() {
        let mut buf = encode(b"one");
        let second = buf.len();
        buf.extend(encode(b"second record"));
        buf.extend(encode(b"third record"));
        for bit in 0..32 {
            let mut damaged = buf.clone();
            damaged[second + bit / 8] ^= 1 << (bit % 8);
            let own = classify_own(&damaged);
            assert!(matches!(own, OwnLog::Damaged(_)), "bit {bit}: {own:?}");
        }
    }

    /// The one damage to the last record the owner cuts: a length raised past the end of the file
    /// leaves the same bytes a torn append of a longer record leaves.
    #[test]
    fn a_flipped_bit_in_the_last_record_is_refused_unless_its_length_points_past_the_end() {
        let mut buf = encode(b"first");
        let last = buf.len();
        buf.extend(encode(b"last record"));
        let mut cut = 0;
        for bit in 0..(buf.len() - last) * 8 {
            let mut damaged = buf.clone();
            damaged[last + bit / 8] ^= 1 << (bit % 8);
            let len = u32::from_le_bytes(damaged[last..last + 4].try_into().unwrap()) as usize;
            let own = classify_own(&damaged);
            if bit < 32 && len <= MAX_BLOB && last + HEADER + len > damaged.len() {
                assert_eq!(
                    own,
                    OwnLog::Usable {
                        valid_len: last as u64,
                        torn_bytes: (damaged.len() - last) as u64
                    },
                    "bit {bit}"
                );
                cut += 1;
            } else {
                assert!(matches!(own, OwnLog::Damaged(_)), "bit {bit}: {own:?}");
            }
        }
        assert!(cut > 0);
    }
}
