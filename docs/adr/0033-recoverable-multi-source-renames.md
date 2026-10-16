# Recoverable rename operations across explicit sources

Status: core ownership/journal, query-scoped history/status, reports and dedicated read/mutation IPC implemented in F2.
Query-bound mutation capabilities, strict contracts, Effect I/O, the shared aggregate panel and its generation fencing are implemented. The overlapping-location commit is implemented separately. Aggregate-panel process restart and large-batch panel qualification remain open.
Root execute, Undo execution and Resume now retain the shared native scan and mutation permits through blocking work.
The panel uses these boundaries through distinct Root and SourceQuery drivers; neither driver disguises a query as a root.

## Problem

The original rename journal owned one root. Its preview rejected a location from another root, catalogue commit
computed every target relative to that root, and history, Undo and Resume were root scoped. The aggregate frontend also passes
the legacy root and resident asset selection to the rename hook. Reusing a query UUID as a root or executing separate
root operations would lose the explicit context or expose partial batches after an interruption.

Renaming a physical file also changes its locations under overlapping roots. Those aliases must keep their own
asset/location identities, classification and board references. A distinct copy is a separate physical target.

## Decision

- Introduce an explicit rename owner: `Root(root_id)` or `SourceQuery(query_id, expected_revision)`. A query identity
  must never be stored or transported in a root field. Keep the existing root requests compatible and expose a
  dedicated aggregate boundary with validated Effect schemas.
- Prepare one immutable plan for the whole selected batch, in its captured selection order. Resolve the complete
  selection through native display-item/location identities rather than resident rows or asset deduplication.
  Keep the existing 10,000-entry limit explicit; reject an oversized batch without truncation. Deduplicate only
  verified aliases of the same physical file; distinct copies remain separate entries.
- Resolve actual parent folders and collisions in Rust. Apply template sequence numbering globally across the batch,
  preserving per-file folder/metadata values and existing no-clobber, native-name and fingerprint rules. Each target
  stays a sibling of its original. Preview reports leaf names and opaque identities without absolute paths or pixels.
- Migrate legacy operations to the root owner without changing their identifiers, lineage, hashes, checkpoints or
  native recovery evidence. Freeze the actual root and native source binding of every new entry. Protect operation
  ownership and entry provenance from mutation, and preserve query/location references needed for recovery.
- At durable preparation, validate the query revision, membership, scope and selected physical bindings together in
  one immediate transaction. Reject a changed context before touching files. Reserve all affected physical locations
  and roots against other unresolved operations, including operations started through a root view or an overlapping
  alias. A preview alone does not reserve files indefinitely.
- Execute the batch through one recoverable staging/publication/catalogue sequence. Keep the owned native scan permit
  and mutation lease through the blocking operation, even if the IPC future is cancelled. Reconcile every verified
  overlapping location in the catalogue transaction and close the journal only after all entries commit.
- Recovery uses the frozen plan and native fingerprints. Once work is durable, later removal of chosen sources or a
  query revision change must not discard it or silently invent a new plan. Missing/replaced sources and contradictory
  evidence remain visible as an intervention state. Never overwrite an occupied path.
- Undo creates one exact inverse operation linked to the completed forward batch. Preserve aggregate ownership,
  per-entry roots and no-clobber checks. Resume authorizations bind the owner, operation, revision and immutable plan;
  replay of a lost response returns the same durable outcome.
- Expose aggregate history independently of legacy root history. Restore actionable operations after process restart,
  including an interrupted batch. Reports and errors contain opaque identities and redacted leaf names only.
- Capture the frontend query generation at opening and completion. Freeze the complete selected locations for preview;
  do not re-resolve a changed selection during execution. Refresh the current accepted query after completion and
  retain its surviving display identities, active item, anchor and bounded Photo/Grid window. Late responses cannot
  reopen a panel or modify another view. The chrome uses Base UI, StyleX and the existing compact rename panel.

## Core history and reports

The catalogue exposes separate query history and status APIs. Query cursors use an explicit `ivq1` namespace and
reject root cursors, foreign queries and noncanonical boundaries. History follows immutable creation order and
remains available when a chosen source is removed. Missing owner evidence fails closed. The shared summary reader
validates current and Undo-parent ownership; query summaries never appear in legacy root history.

The runtime exposes query reports with the actual frozen root of each entry, opaque identities and safe leaf names.
Completed operations offer whole-batch Undo, interrupted operations offer Resume, and conflicts require review of
the source query. A report cannot authorize filesystem mutation. Dedicated read-only query commands and Effect schemas
keep `queryId` at the operation/page level and actual `rootId` only on report entries. The reader rejects foreign
query/operation responses, unknown fields and invalid requests before I/O; it never retries automatically. Distinct
locations sharing one asset identity remain valid report entries. Native serialization tests use a real two-root
batch and source removal; registered IPC is checked separately against a completed legacy root operation.

The common Root mutation executor acquires the application's scan gate and rename mutex in a detached task,
then moves both owned permits into the blocking filesystem/catalogue operation. Cancelling the IPC caller does
not release either permit before that operation finishes. Manual scans, watchers and trash use the same scan gate.
Unit regressions exercise caller cancellation and a paused scan. Registered Tauri commands are checked against a
paused scan in another real folder; the old binary fails and the rebuilt binary passes. Existing Root Undo,
Resume and startup recovery also pass. These observations do not qualify aggregate mutation authorization or Windows.

Five dedicated mutation commands expose aggregate preview, Undo preview, confirmation, Resume preparation and
Resume. They use independent bounded preview/resume token registries that bind the query, captured revision,
operation and immutable plan. A foreign request does not consume valid authorization. Tokens expire after five
minutes and may be evicted at capacity; durable history/status/reports and fresh Resume preparation support
recovery after process restart. A valid lost-response replay during the token lifetime returns the same journal
outcome. Legacy Root pending and replay confirmations reject query-owned operations, including a correct public
plan hash. The catalogue exposes the immutable semantic owner independently of Tauri.

Preview resolves the complete requested display identities natively in 5,000-item chunks, preserving request order
under one captured query revision and rejecting more than 10,000 identities without truncation. A real 5,001-file
fixture verifies the final item and global sequence. Each preview row contains its actual root; the request and
top-level result never disguise the query as a root. Mutations reuse the shared owned scan/mutation executor.
Strict Effect contracts decode both boundaries, correlate owner/operation/revision, preserve native failures and
never retry a mutation automatically. Actual Tauri tests prove two-folder publication, foreign-owner rejection,
exact Undo, replay and Resume after removing a chosen source. These direct IPC tests do not qualify the panel.

The frontend freezes the complete display-item selection, including nonresident identities, with its query revision,
filter and sort. Monotonic workspace intent fences selection and view changes, including A-to-B-to-A, without treating
identical native selection echoes or the operation's own catalogue refresh as a new user intent. The shared panel
keeps native DTOs and capabilities inside typed drivers and uses common display receipts and opaque actions.
Preview/report rows identify their actual source by name. History, confirmation, refresh, exact Undo, Resume, errors
and focus restoration use the current owner; an oversized selection is retained and rejected explicitly before I/O.
Small preview/report lists use fixed 44-pixel grid tracks, matching the virtual window model instead of stretching
rows across the inspector. The Root driver preserves its existing folder-specific refresh hints.

An initial native panel run exercised two real folders for publication, journal Undo, forced durable interruption
and Resume after source removal with byte preservation. The following recipe failed before panel opening, both
in aggregate entry and in the overlapping-source case. Those reports remain preserved. A subsequent native probe
captured an obsolete startup query bookmark as one cause: the missing query kept its requested context and
suppressed creation of the new view. Automatic resume now retires only its own authoritative missing-query context,
preserving transient failures and newer user intentions.

The current frozen-code macOS recipe passes the actual panel with a deliberately obsolete bookmark, two-folder
publication, exact Undo and Resume after source removal. The overlapping-source case, registered aggregate read
and mutation commands, shared scan permit and three Root recovery cases also pass. Browser coverage includes the
two-source panel, focus, history, Undo, delayed selection cancellation and actual row positions. Six session
regressions include 5,001 frozen identities with 512 resident assets, A-to-B-to-A fencing, owned refresh and the
explicit limit. A two-process SourceQuery bookmark restart remains valid with 600 selected identities. A separate
two-process aggregate rename test now creates a completed batch and a durably prepared interrupted batch through
the actual panel. The new process recovers the latter at startup, restores the same query and selection, then
opens both persisted operations through history and undoes them in reverse order. It verifies each Undo parent,
original leaf names and byte preservation in both real folders. The runner also exercises canonical catalogue
migration from the transitional filename. The
[restart report](../../artifacts/v1-finalisation/query-rename-panel-restart-2026-10-12/summary.json) records both
passing phases without retry. This is orderly process restart after an injected preparation interruption;
it does not claim a new forced-kill test at other publication boundaries or recovery on an unavailable volume.
The large-list follow-up separates each scroll viewport from its inner virtualized ordered list. Under the global
border-box rule, putting large spacer padding on the viewport itself forced its height above the 264-pixel cap:
the 300-entry browser regression measured 12,716 pixels before the fix and 264 after it. Preview and journal report
retain 44-pixel rows, full position/size semantics and bounded mounted rows. Their two named scroll regions are
keyboard focusable with the existing focus token; intentional tabIndex lint allowances are restricted to those
attributes. Browser geometry uses 300 resident synthetic entries because browser mode has no complete native index.

The actual macOS panel now previews, scrolls, publishes and exactly undoes 5,001 real locations across two folders
with only 512 resident rows. Every expected leaf name and original byte sequence is checked, including the final
off-page entry and the complete surviving selection. The first native attempt remains failed at the inherited
60-second WDIO timer: its wrapper reads the runnable timeout before calling the test body. The intended five-minute
deadline is now declared on this single large-case suite before invocation; the default native suites and renderer
budgets remain unchanged. Both raw outcomes are preserved in the
[large-panel report](../../artifacts/v1-finalisation/large-query-rename-panel-2026-10-12/summary.json).
This qualifies the complete batch behavior; it does not measure optimized publication throughput. Other historical aggregate
counter observations without matching traces and keyboard failures are not declared resolved. The
[current report](../../artifacts/v1-finalisation/source-entry-io-2026-10-12/summary.json) records these boundaries.

## Required evidence

The implementation must prove one batch spanning two real folders, global sequence order, byte-identical distinct
copies, parent/child aliases, collisions, stale revisions and an off-page selection. Core tests must cover atomic
catalogue rollback, immutable ownership, root/query operation exclusion, migration rollback and legacy journal
compatibility. Native filesystem tests must cover interruption at staging/publication/catalogue boundaries, process
restart, exact Undo and occupied-destination refusal while preserving every original byte sequence and board reference.

Browser E2E must drive the aggregate panel, preview, confirmation, errors and context/selection changes. Native E2E
must use the real panel and files on each affected OS. Existing root rename, history and recovery tests remain required.
Optimized reports must distinguish metadata preparation, filesystem publication and catalogue reconciliation from
WebView/GPU/frame latency; preserve existing budgets and retain raw before/after reports where applicable.

The wider F2 unavailable-source and durable-trash requirements, and F1/F3–F8, remain in the finalisation roadmap.
