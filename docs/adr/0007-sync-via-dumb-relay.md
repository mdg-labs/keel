# ADR-0007: Later sync through a dumb relay server

- Status: accepted (direction; protocol details are designed in M6)
- Date: 2026-12-09

## Context

Sync is not part of phase 1, but the data layer is built for it now
([ADR-0002](0002-local-first-crdt-source-of-truth.md), [ADR-0005](0005-sync-ready-data-model.md)).
This ADR fixes the shape of the server so phase-1 choices do not contradict it.

## Decision

1. Sync goes through a **relay/mailbox server** that only stores and forwards CRDT updates (and
   attachment blobs). It contains **no business logic** and does not interpret documents.
2. The server optionally sees only **encrypted blobs** (end-to-end encryption). It checks
   signatures and membership (which device or person may post to and read from which workspace),
   nothing else.
3. The server is **self-hostable as a Docker image**.
4. The app works **fully without the server**. Sync is an optional transport; no feature depends
   on it.
5. Order of delivery: first between one person's devices (M6), then for teams with membership,
   roles, invitations and revocation (M7).
6. LAN or peer-to-peer sync may be added later as another transport carrying the same updates.

## Consequences for phase 1

- Persistence keeps CRDT updates as discrete, exportable units ([ADR-0014](0014-persistence-on-disk.md)),
  so they can later be uploaded as blobs.
- The workspace is the unit of sharing: one CRDT document per workspace (see
  [ADR-0014](0014-persistence-on-disk.md)). Splitting into several documents later is a migration.
- Attachments are already content-addressed, so the relay can store them by hash.
- Authorship is in the commit metadata; in M7 it must also be cryptographically bound (signed),
  because the server cannot be trusted to vouch for it.

## Open points for M6/M7

Key management and device pairing, revocation and key rotation, compaction of the server mailbox,
whether permissions can be enforced at all when the server cannot read content (likely
client-side checks plus signature checks on the server), and the protocol for attachment upload.

## Implementation notes

- What sync delivers is untrusted input: whoever added an attachment chose its file name and its
  content. Opening one therefore never runs it: the shell opens only the document,
  picture, audio, video and archive types listed in [the design guide](../design.md) 6.5 and
  refuses every other name, which leaves "Save as…". It does so for every attachment, since a
  reference does not record the device it came from. The content of an attachment is not scanned.
