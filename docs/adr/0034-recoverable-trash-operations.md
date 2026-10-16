# Recoverable trash operations

Status: catalogue journal and macOS executor implemented; packaged UI latency and complete qualification remain open.

## Problem

The photo trash command stored its receipt only in a process-global vector. A second process could retain the
query and catalogue tombstone but could not undo the physical file action. A stop between the OS move and its
catalogue update also lacked durable intent. Scanning that temporarily missing path could delete the location
needed to recover the operation.

## Decision

Schema 21 stores private, bounded trash intents in the catalogue. Its core module depends on SQLite and native
identity/path types, not Tauri. An intent captures operation, asset and location identities, exact original path,
original parent identity, expected trash directory identity and file ID/size/modification-time evidence. These
objects have no serialization or Debug implementation. Neither source bytes nor receipts enter IPC results.

The transitions are prepared → moved → trashed → restoring → restored, or prepared → cancelled. Immutable evidence,
receipt and restore-target guards reject illegal SQL transitions. SQLite commits the final move state and physical
location availability together; restoration closes its journal in the same transaction that restores availability.
The original location and verified overlapping paths remain protected from stale scan deletion while an operation
is active. Distinct copies and hard links at other paths retain their separate availability semantics.

The caller keeps the owned scan/mutation permit through the blocking filesystem operation and catalogue update.
Before mutating the filesystem, the host verifies the selected capability and persists intent. The OS receipt is
verified and persisted before catalogue reconciliation. Undo resolves the current location path, validates its
parent directory identity, rejects an occupied destination and verifies the receipt fingerprint. A re-admitted
directory can therefore provide a current target path without trusting a WebView pathname.

Startup recovery cancels an unexecuted intent only when its original still matches. On macOS, intent includes an
opaque Foundation bookmark created before mutation. It is private, immutable and capped at 64 KiB. Resolution
uses no UI, no volume mounting and no implicit security-scope access. The returned file must have the captured
fingerprint and be a direct child of the recorded, identity-verified trash directory before its receipt is accepted.
This avoids enumerating the user's protected trash. A matching hard link outside that directory is rejected.
The bookmark mechanism is documented by [Apple](https://developer.apple.com/library/archive/documentation/FileManagement/Conceptual/FileSystemProgrammingGuide/AccessingFilesandDirectories/AccessingFilesandDirectories.html).
Adapters without a bookmark use a bounded identity search that rejects multiple matches.
An inaccessible directory or unavailable receipt leaves the intent pending. An interrupted restore either finishes
the verified OS restore or only commits catalogue reconciliation when the original has already returned. A completed
restore is not repeated. The host currently reports a count of unresolved startup operations; a user-facing history
and detailed recovery status remain required.

Active intents and undoable records are capped at 1024 without evicting a live operation. Terminal history retention
and its eventual UI remain separate work. Durable execution currently requires native file IDs. The macOS adapter
uses Foundation's [trash API](<https://developer.apple.com/documentation/foundation/filemanager/trashitem(at:resultingitemurl:)>)
and [directory lookup](<https://developer.apple.com/documentation/Foundation/FileManager/url(for:in:appropriateFor:create:)>).
This implementation does not yet qualify other volumes, unsupported native identities, Linux or Windows trash adapters.

## Evidence required

- A real two-process UI scenario trashes and restores the original bytes, query item, location, classification,
  note and legacy Canvas rectangle. The in-memory pre-fix history must fail in the second process.
- Faults before receipt persistence and before/after OS restore preserve enough evidence for idempotent recovery.
- Real forced process termination at each mutation boundary is required in addition to controlled return faults.
- Catalogue write failures roll back availability and keep the exact receipt; wrong owners, malformed evidence,
  replaced receipts, occupied destinations and directory replacements cannot redirect restoration.
- Migration from schema 20 preserves catalogue, rename history and Canvas data and passes integrity checks.
- Pending operations retain selected and overlapping location references through watcher/scan reconciliation.
- Browser and local native E2E, strict Rust gates and artifact-safety checks qualify the exact current source.

The broader F2 recovery work, physical unavailable volumes, native privacy permissions, Windows execution and
the complete V1 roadmap remain open until these boundaries and their required evidence are complete.

## Current qualification boundary

The two-process UI scenario passed for ordinary Undo and for the pre-receipt gap after introducing bookmarks.
Five real SIGKILL boundaries passed in isolated Rust subprocesses using the same Foundation executor. These are
separate from Tauri window/WebView/IPC crash qualification. The current manual matrix also passed with exact-byte checks
and preserves its private fixture on failure; its subprocess entry point and matrix are ignored by the
ordinary suite and explicitly executed in the local qualification job.

The packaged UI later exceeded its original 15-second waits. A stack sample shows Foundation trash operations
inside DesktopServices property retrieval/getattrlist. A longer probe reached the receipt boundary with a seed
body duration of 58.7 seconds; its restore phase remained red at the original wait. No renderer budget changes.
The previous raw reports and the longer probe remain separate; native filesystem latency is still open.

Detailed evidence and remaining scope are recorded in the [local report](../../artifacts/v1-finalisation/durable-trash-2026-10-12/summary.json).

## Recovery history in the chrome

The history API returns twenty newest-first rows and an opaque operation-ID cursor. Only the basename, phase,
redacted failure code and update time cross IPC. Original paths, directory/native file identities, receipt paths
and Foundation bookmarks remain private to the catalogue. Rust owns mutation and the native scan permit; React
owns only the dialog and its loading, pagination and announcement state.

Pending preparation, movement and restoration offer a recovery action. Completed trash operations offer a restore
of that particular operation rather than only the most recent Undo. A failed restore preserves the operation and
receipt, reports a coarse phase-based failure, and can be retried after the user resolves access or a name collision.
The UI never claims that a coarse code identifies the exact system failure.

Forgetting requires explicit confirmation and only removes history metadata for a trashed, restored or cancelled
operation. It cannot remove an unfinished operation, delete a physical file, or clear a missing-location tombstone.
Completed restored/cancelled rows are retained up to 256; up to 1024 active recoverable operations remain protected.
The UI holds twenty rows at once, retains the displayed page after a read error, and offers refresh.

A refused system move cancels its prepared intent only when the original file fingerprint and native parent identity
still match. A restore or pending recovery also verifies the recorded native Trash directory identity. A replacement
Trash folder with a hard link to the original inode cannot redirect the operation.

The menu and command palette expose the history even without an open library. A context notice links interrupted
operations to the dialog. Base UI manages the dialog/confirmation focus, keyboard dismissal and focus return; both
light/dark theme families reuse existing StyleX tokens. Browser history is an explicit synthetic E2E adapter and
ordinary web mode reports that persistent recovery requires the macOS desktop application.

## History qualification — 13 October 2026

The history UI and redacted IPC are implemented. Six new browser scenarios pass together with the existing suite
(90 cases). The affected catalogue/desktop packages pass 341 tests, with 11 cases still excluded/ignored by the
ordinary local profile. Five explicit SIGKILL boundaries pass separately on the final executor. The earlier full
workspace run passed 961 cases before the additional native directory-URL regressions; unrelated Rust source is
unchanged. Frontend execution counts are 702/103/7/45, and React Doctor remains 84 on changed scope.

Native UI history is not qualified. The whole journey exceeds its unchanged 60-second runner limit, a fixture hook
also exceeds that limit, and restoration of a separately prepared native receipt does not finish within the unchanged
15-second wait. The UI remains responsive with a pending action, while the private journal retains phase Restoring.
The observed macOS session is locked. This is an environment fact, not proof of the cause of the native wait; an
unlocked rerun and investigation of native access/metadata calls remain necessary.

The native URL builder incorrectly declared directories as files. A deterministic failing test proves that separate
bug; preserving the directory hint fixes it without removing the packaged-process wait. A direct exclusive-rename
prototype also retained the wait and was removed. The final executor continues to use Foundation. Tests preserve
existing files, directories and dangling destination links, plus file identity, timestamp and bytes on success.

Failed native reports remain red. The isolated profile of a failed seeded-history fixture is retained privately for
recovery; private catalogue/receipt paths and source bytes are never copied into public artifacts. Details are in the
[current history report](../../artifacts/v1-finalisation/trash-history-2026-10-13/summary.json). F2 and global native
qualification remain open.
