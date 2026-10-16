# Explicit multi-source queries

Status: F2 implementation in progress. The persistent chosen-source registry, native aggregate query boundary and
native folder-batch capabilities, per-source admission/cancellation, watcher ownership and the native removal boundary
are implemented, together with the production aggregate Grid/Photo view and its macOS restart path.
Folder entry routing now shares batch admission across picker, native drop, OS-open events and startup arguments.
macOS entry routing and startup pass their targeted tests; one source keyboard case remains red while the screen
is locked. Slow/disconnected-source qualification and Windows remain open.

## Problem

The current browse and viewport contracts identify one catalogue root. The folder picker returns one opaque grant,
the scan controller owns one foreground scan, and opening a root replaces the previous watcher. Treating the last
chosen folder as the whole result would lose the user's explicit selection of sources. Reusing a root UUID for an
aggregate would also confuse catalogue edits, direct Photo sessions and return context.

The source-scope work exposes another distinction: a direct scan may observe two images while the catalogue retains
three. Scan observations, catalogue totals and filtered query totals are separate values.

## Decision

- Introduce a native `SourceQuery` identity containing an explicitly ordered, bounded set of chosen source IDs.
  Use the existing limit of 24 recent roots as the initial membership limit. Reject an oversized selection atomically;
  never silently truncate it or discover neighbouring folders.
- Persist chosen sources independently of the recent-library ordering. Preserve each source's direct/recursive
  preference and represent inaccessible sources explicitly. Removing a chosen source stops its work and watch;
  it does not delete catalogue rows, original files or moodboard references.
- Keep folder selection capabilities single-use and opaque. Picker and drop share the same batch admission path.
  Validate the whole batch before scanning and preserve its order. Scans run through bounded native admission,
  with a generation and cancellation identity per source; cancelling one source leaves the others intact.
- Replace the single watcher slot with a bounded registry keyed by source ID. Coalesce changes independently and
  serialize catalogue writes through the existing scan gate. Removing a source also invalidates pending results.
- Query and paginate the aggregate in Rust. A query item has an opaque identity and refers to its catalogue location;
  the source ID remains the real catalogue root. Never rewrite asset root IDs to the query ID.
- Deduplicate overlapping roots by a verified absolute native path, kept private in Rust. Distinct files with identical
  bytes remain distinct. Keep query-item identities stable when their representative catalogue location changes,
  so selection and return context survive removal of an overlapping source.
- Use one global natural-name order, then explicit source order and opaque identity for ties. Apply filters and
  pagination to the complete query, rather than merging already limited per-root pages in React.
- Extend the native content context additively with `SourceQuery`, retaining the single-root adapter. Camera, picking,
  culling and detail residency remain native. Photo entered from an aggregate returns to that query; an OS image
  entry continues to open its immediate parent directly.
- Persist a validated reference to the active aggregate query, view and Photo item in the WebView profile. Keep paths,
  catalogue snapshots, image data and camera state out of that reference. Reopen the persisted native query at a fresh
  revision and resolve the current ordinal of its stable display item before restoring Photo. Missing targets fall
  back to their saved ordinal; explicit context changes supersede startup and clear the reference. Idle home without
  an aggregate reference remains idle. Restore chosen-source watches without applying a legacy root to the chrome.
- Route folder batches from native drop, OS-open events and startup arguments through the same source-management
  owner as the multi-folder picker. Retain one pending native notice until the WebView subscribes, consume it once,
  and discard the previous capability when a newer pending notice replaces it. Only opaque grant IDs and a native
  open revision cross this boundary. Keep direct-image and mixed image/folder behavior compatible with Photo.
- Capture the native open revision with a folder intake. Conditional retirement checks that revision before clearing
  worker capabilities or retiring a direct Photo session. A newer image open supersedes the folder's requested view;
  successfully scanned sources remain available. An additional intake received during an admission is released and
  reported, with no second simultaneous batch or unbounded queue. Multiple admitted folders open the chosen-source
  aggregate from home; picker additions to an existing context preserve that context.
- Publish query revision, filtered total, catalogue total and scan progress separately. Failed or stale results
  cannot overwrite another query, remove out-of-scope descendants or change its selection.
- Treat file availability as a property of the selected physical location and its verified overlapping aliases.
  A byte-identical file at another path remains available. Retain unavailable location identities so live-session
  restoration can recover the same query items and board references. Serialize filesystem mutation and catalogue
  reconciliation with scans; keep slow OS file operations outside the WebView thread.

## Implementation and evidence

Schema 17 adds chosen sources, ordered query membership, revisions and persistent query-item identities without
choosing any legacy root or changing its notes, classification, geometry or Canvas placement. Native queries apply
source depth, overlap deduplication, natural order and filters before pagination. Catalogue totals retain indexed
descendants separately from the scoped/filtered total. Removing a member or changing its representative preserves
the item identity; catalogue location identity also wins over a former path during a rename cycle.

The Tauri commands list/choose existing opaque catalogue sources, create/read/change query membership and page
the query. Dedicated DTOs exclude absolute path evidence. Effect schemas reject malformed membership, incoherent
pages, unsafe numeric revisions and responses belonging to another query or revision. The native scenario uses a
parent, nested root and separate byte-identical copy, then verifies filtering, representative changes and retained edits.
The [11 October query report](../../artifacts/v1-finalisation/source-query-2026-10-11-summary.json) preserves the
targeted proofs and the still-red general Canvas timing test. This boundary does not yet expose multi-folder selection
in the user interface or maintain all its watchers.

1. Add persistent chosen-source/query membership and test reopening, limits, stale revisions and missing sources.
2. Add batch capabilities, bounded scan admission and per-source cancellation for picker and drop.
3. Add native aggregate queries with overlap deduplication, stable identities and global filtered pagination.
4. Add the watcher registry, then connect native viewport/Photo context and the Quiet Gallery source controls.
5. Prove two real folders, nested roots, distinct copies, source removal and restart through browser and native E2E.
6. Record optimized before/after benchmarks when viewport, cache or scheduling behavior changes. Existing budgets
   remain unchanged; Windows execution is required before claiming Windows support.

The remaining steps are required before declaring the complete multi-source user workflow delivered.

## Folder admission boundary

The native multi-folder picker issues one opaque, single-use batch capability. Admission rechecks every directory,
resolves identities using the same catalogue logic as scans and persists all root/choice changes in one transaction.
It preserves caller order separately from the existing chosen-source order and retains each source's scan depth.
Canonical aliases are duplicates; inaccessible entries and a global choice count above 24 reject the entire batch.
Admission probes directory identity without enumerating images or creating recent-library/scan entries.

The capability registry accounts for at most 1024 folder slots, including folders inside pending batches. It expires
capabilities after ten minutes and rejects saturation without evicting another live grant. An admitted batch becomes
individual opaque scan grants bound to the resolved source IDs. A replaced directory rejects the scan claim and
rolls back its catalogue changes. Explicit discard releases unused capabilities; it does not cancel a consumed scan.
Chosen sources whose native evidence becomes unverifiable remain visible with their saved preference.

The Effect boundary validates the batch identity, distinct ordered source IDs, complete scan grants and depth
agreement. The picker and native-path fixtures call the same admission helper intended for folder drops. The
production drop event still uses its existing single-folder consumer; switching that event requires the aggregate
UI/context integration. Catalogue writes still use one scan gate; watcher ownership is now per source, as specified below.

## Scan admission and cancellation

`library-scanner` owns executor-independent lifecycle admission: at most 48 running/queued requests, at most two
per identified source. Native code reserves a request before awaiting catalogue access. Each reservation gets a
fresh generation UUID, including when a caller reuses a finished scan UUID. Released or cancelled generations
cannot start or publish, and a stale release cannot remove a newer reservation.

The native source scan endpoint requires a source-bound folder capability. Its snapshot distinguishes queued,
running and cancelling work without native paths. Source cancellation invalidates all requests and discards unused
bound grants for that source, leaving other sources intact. A queued request wakes and releases its lifecycle slot
without waiting for the scan currently holding the catalogue gate. Legacy unbound folder requests retain scan-ID
cancellation until their durable catalogue root is resolved and bound.

Registration stays alive through result publication. Invalidated progress is ignored, and file-type notification
and watch attachment check the generation while holding the registry lock. Cancellation that loses the scanner's
completion CAS still invalidates its late response; already committed catalogue edits remain intact. Watcher
cancellation is reported as a voluntary stop, without an error event. Catalogue reconciliation, camera, picking,
LOD and rendering remain owned by their Rust modules.

The Effect boundary checks the requested source and scan identity on progress and results, and ignores progress
after the request settles. Admission costs have separate optimized before/after reports; they measure registration,
scan-ID cancellation and release, excluding enumeration, I/O, IPC and GPU. They do not qualify scan throughput or
the complete V1. Viewport/chrome integration and exposing chosen-source removal remain required to finish F2.

## Per-source watch ownership

The native registry retains at most 24 real root IDs. Opening another source preserves existing subscriptions;
opening the same canonical root reuses its watch generation. Saturation rejects a new subscription without evicting
a live source. Each root keeps its own bounded coalescer, revision and latest rescan diagnostic; catalogue writes
remain serialized through the shared scan gate. The legacy diagnostic endpoint returns the latest delivered event.

A Rust watch lease owns at most one queued/running rescan. Stopping or replacing the watch invalidates that scan's
admission token, including a completion winner's late response, and wakes the asynchronous coordinator. A stopped
lease cannot attach another scan. Watch publication checks both membership and generation under the native
membership lock; retiring that generation prevents later file-type notifications, diagnostics and rescan events.
Platform watcher joins happen outside the membership lock. Registration publication keeps the lock order
scan registry → watch membership; watch retirement never acquires the scan registry lock.

The startup library command restores available chosen sources in choice order independently of recent libraries.
After an explicit choice, the recent-library fallback is restricted to chosen roots. Schema 18 retains that policy
after removing the last choice, so an intentionally empty selection cannot restore a retired legacy root.
Disconnected/unverifiable choices remain in the catalogue. The native E2E
commands expose only root/watch UUIDs and metadata; stopping a watch through those fixtures does not remove a
chosen source or erase catalogue rows. Chrome integration and a real multi-source restart remain required before closing F2.

Optimized before/after reports measure native subscriptions and stop ownership on empty directories. The baseline
retains one watch while the current implementation retains all requested sources. This is an observational resource
comparison, not a UI-frame, scan-throughput or release qualification; no existing budget is changed.

## Chosen-source retirement

`library_remove_chosen_source` serializes catalogue choice mutations, invalidates pending watch starts, retires the
source's active watch and cancels its identified scans. It also matches legacy unbound requests and folder batches
using private directory identity retained in the catalogue. An unverified source can therefore be removed without
probing its directory. Catalogue rows, notes, classification, geometry, Canvas placement and originals remain intact.
Removing an already absent choice has no lifecycle side effects and does not increment query revisions.

Folder batches retain a bounded, revocable reservation while directory metadata is revalidated outside the capability
mutex. Retirement invalidates the whole matching batch, including one already being validated. In-flight reservations
keep their capacity until their owner releases them; cancellation cannot hide their memory cost or let a stale owner
release a replacement. Only a new explicit capability may choose that source again after retirement.

Watch start reservations are bounded to 48 globally and two per root. Directory probes and native subscriptions run
outside the scan registry, watch membership mutex and scan gate. Publication checks the reservation and active scan
generation; platform cleanup runs after releasing membership/control locks. Reopen commands reserve before disk work,
so a start prepared before retirement stays invalid after the temporary retirement guard ends.

The selection-state migration is additive, backfills existing schema-17 choices, preserves legacy implicit restoration
for catalogues that never had an explicit selection and rolls back on failure. Slow-volume response latency remains
to be qualified before F2/F6 close.

## Pre-issuance preparations and response availability

Before directory I/O, native code reserves folder capacity for at most 48 preparations globally and two per known source.
These reservations share the existing 1024-folder bound with issued capabilities. Cancellation and expiry never release
capacity while an uninterruptible probe still owns its reservation. A known-source preparation is invalidated directly
by source UUID, before directory availability or catalogue reads can finish. It cannot later issue a grant or update the
saved scan preference. Choice and preference publication remain serialized, with directory probes outside that gate.

Unresolved selections retain their starting epoch and bounded private retirement evidence. A retired directory cannot
receive a late capability, including a batch beginning during retirement. An unrelated directory can still be admitted.
At most 24 retirement receipts are retained; an unresolved preparation older than discarded evidence must be selected
again. This bounded exhaustion rejects only stale unresolved preflights, without invalidating issued grants, live scans
or unrelated known-source preparations. A new explicit selection after retirement remains admissible.

Mutation responses take an immutable catalogue snapshot under the choice gate, then release it before probing folder
availability. Retirement, list reads and other choice mutations can continue while a previous response waits for I/O.
A delayed response describes its earlier committed mutation; the future chrome integration must fence older replies
by user intent rather than treating their arrival order as authority. The feature-gated native fixtures expose only
opaque IDs and counts and can suspend actual preparation/availability stages to prove these boundaries.

## Native aggregate layout and resident resources

The native layout loader now accepts either a legacy catalogue-root context or a source-query context. The query
context carries its opaque query ID, result revision, filter and sort. The core reads complete minimal layout
metadata in the same global SQL order as resident pages, without their 5,000-item limit. Display-ID bindings and
the layout snapshot commit together. This metadata stays in Rust; it contains neither image pixels nor previews.

Each resident query scene uses the query item ID for display, picking and navigation, and supplies a separate real
asset/root/location identity for its resource. Native validation rejects an absent item, a missing resource or an
outdated representative. A source-query ID never substitutes for a root, and a display item ID never substitutes
for a location. Legacy root scenes retain their location-based display identity. Query layouts do not import legacy
Canvas placements from different roots; independent board instances and persistence remain part of ADR 0031.

Grid and Focus share the native query layout. A membership update preserves surviving display identities and the
Grid identity anchor. Every query scene rechecks the authoritative result revision, including layout-cache
hits. Expensive complete-layout reads run outside the installation fence. A short native consumer transaction
checks the revision and prevents catalogue writers from committing until scene installation ends. Database
acquisition precedes host locking, so waiting for a writer leaves live camera input available. A layout read before
a later membership or content commit cannot be installed afterwards, and cached scenes cannot bypass rejection.
Resident resource validation on cache hits uses the native identity index rather than rebuilding a global map.

The native boundary tests exercise real folder admission/scanning, Grid/Focus context, representative replacement
and stale-revision/resource rejection. They do not prove the production multi-source chrome, decoded image
presentation, a UI Photo round trip or process restart. Those flows still require intent-fenced frontend integration.
Optimized aggregate-layout evidence measures SQL scope/order, minimal metadata and display-ID binding only;
it does not include database opening, IPC, permit waits, GPU work or frame latency.

## Resident media delivery

Decode jobs and cache reads continue to use real asset/location capabilities. The resident viewport now rebuilds
a native resource-to-display binding snapshot with each accepted scene. Preview delivery resolves that snapshot
under the host lock before queueing pixels; source dimensions are recorded against the resolved display target.
An absent or replaced resource cannot enqueue a preview for an unrelated or retired display target. Cached loads
return no result for an absent binding. Worker leases retain their existing verification and release ownership.

Animation installation, color preview and extraction of an export recipe also resolve the selected real resource
to its current display target. Legacy root/standalone Photo retains the existing location-based identity, including
saved color settings requested before scene installation. An aggregate Photo controller must await scene acceptance
before applying its saved settings. File access, cache notifications, classification and persistence still use real
catalogue identities; they never receive a query item ID disguised as a location.

Bindings retain distinct occurrences, but root/query delivery requires a unique target. A future independent board
with repeated media must supply an explicit instance target and implement shared texture residency; this stage does
not implement or qualify the board protocol. The native regression decodes real admitted PNGs into the thumbnail
cache, loads them into the query scene and verifies texture residency for the display item. It then retires the
representative, rejects an old cached delivery and verifies the replacement. GPU residency evidence does not prove
visible macOS output, visual fidelity or the production multi-source chrome.

The existing schema-17 triggers advance the result revision after membership, scan completion, depth, root-path,
classification, geometry, dimensions and location changes. Unrelated queries keep their revision. Frontend integration
must reread the query after a mutation/watch event and use that current revision when paging and installing a scene.
No second content-epoch protocol is needed. The previous resource-delivery audit incorrectly described revision as
membership-only; the SQL migration and its existing core regression contradict that interpretation. Historical
reports retain that mistaken inference; this correction and stronger consumer fence supersede it.

## Frontend result ownership and display projection

`SourceQuerySession` owns immutable query/header/page snapshots outside Zustand. Every page request rereads the
authoritative revision, captures filter/sort/window intent, and rejects late completions after a new query, window,
view or close. An out-of-range window caused by a smaller result requests one bounded global page; it does not merge
per-root results. A stale native revision is surfaced as an error instead of being retried with an obsolete header.

`BrowseDisplayAsset` carries an optional display ID beside unchanged asset/root/location identities. The shared
viewport scene builder passes those actual resource identities explicitly for query scenes, applies selection to
display IDs and rejects mixed or absent contexts. Root and standalone views retain location-based display identity.
Query Photo settings wait for current scene acceptance before restoring their saved color recipe.
Selection resolves display IDs back to real catalogue assets. Preview scheduling and Photo neighbour activation
also use display IDs; worker jobs, file actions and cache keys continue to use the real location. An empty query
installs an empty native scene and has a distinct empty-state message.

These boundaries are consumed by the existing viewport, preview and Photo components. Source management now
uses the native multi-folder picker and shows the explicit chosen-source list. A separate external owner fences
list/mutation responses, admits at most two scans concurrently, keeps failures local to their source and revokes
unused capabilities. Background completions preserve an existing browse context. Removing its active source
clears resident UI selection and native layout while preserving originals and catalogue records; inactive removal
leaves the current view intact. Options and counts share a compact row for every chosen source.

The production viewport still opens a single-root browse context. Query-session event wiring, aggregate
paging/navigation, nonresident selection resolution, standalone-file session retirement on source switches and
the complete aggregate Photo round trip remain to be integrated. Multi-folder drop and process-restart
qualification also remain open. The management controls do not claim those aggregate workflows.

## Shared folder entry routing — 12 October 2026

Folder drops, OS-open URLs and startup arguments now issue the same opaque batch capability used by the picker.
A native owner retains one pending notice until subscription, consumes it once and releases a replaced capability.
The frontend prepares and scans through the existing external source owner with two workers. Failed preparation,
superseded picker responses and busy external intake release their unused batch capabilities. Repeated activation
of a healthy aggregate preserves its query identity and selection.

An intake carries a native open revision. Retirement checks it before clearing worker capabilities and the direct
Photo session, so a newer image stays open. Successfully scanned folders remain available in the source list.
Picker additions preserve an existing context; folder drop/OS-open intents activate the admitted view after scans.
Multiple folders chosen from home open the aggregate. Direct and mixed image entries keep their existing immediate
parent behavior. Tauri's OS-open event is guarded for the platforms where its enum exposes that variant.

The [entry-routing report](../../artifacts/v1-finalisation/source-intake-2026-10-12-summary.json) records 911 Rust
and 776 frontend tests, strict default/all-features Clippy, 37 local validators and 78 browser tests. Native source
workflows run 13 cases: 12 pass, and the keyboard-focus case fails while macOS reports a locked screen. That red
case remains preserved. The additional startup, targeted drop and two-process restart scenarios all pass. The
routing case also sends a real folder-open event through LaunchServices and verifies newer-image retirement
protection without deleting fixture originals. Physical drag gestures and Windows remain unqualified.

Optimized coordination reports include percentiles, sample count, actual duration, SHA, source hashes and machine
identity for picker/external batches of 2/24 folders and native preparation of 1/24 capabilities. They measure
metadata/control work; disk, decode, React rendering, GPU and frame costs stay outside those samples. Small series
reach their sample cap before two seconds. Host workloads are uncontrolled and existing budgets remain unchanged.

## Aggregate search and temporary Photo return — 12 October

`library_search_source_query` searches the deduplicated native source scope with FTS, classification filters and
current sort. It accepts a revision, a UTF-8 query of at most 512 bytes and a bounded page of at most 100 hits;
the palette requests 40. Relevance orders the hits while each item retains its ordinal in the navigable view.
The DTO carries the query identity separately from each asset's real root/location and never exposes native
absolute-path keys. Note/search-document changes advance affected query revisions.

Activation resolves the stable display identity under the accepted revision before loading a Photo window of
at most five images. A changed input, closed palette or stale scope cancels adoption. Whole-source search stores
the original filter, sort, window and selection as a temporary metadata-only return reference. The v1 bookmark
optionally persists this reference, preserving compatibility with older bookmarks. Returning uses current native
metadata, reconciles removed selections and exposes failures without discarding the reference. An empty saved
Photo scope restores the original grid. Camera and renderer ownership remain native.

The native search fixture explicitly clears chosen sources in the runner's temporary profile, resets sample
classification and reopens the view through production controls. This isolates it from unavailable roots retained
by preceding scenarios; it does not qualify disconnected-source behavior. A two-process native search restart
checks the saved Photo target and subsequent original-view return. Ordinary aggregate multi-selection resume,
global file actions, unavailable volumes and Windows remain in the open F2/F7 scope.

Dense-query profiling exposed repeated scans of the unindexed FTS `asset_id` column during joins. Matches (and
BM25 relevance for the rows query) now use a [SQLite MATERIALIZED optimization fence](https://www.sqlite.org/lang_with.html)
before joining representatives. A deterministic instruction envelope at 1,000 items rejects the previous plan;
source identity, relevance, filtering, pagination and global ordinals remain covered by the native tests. The
before/after comparison covers 1,000 synthetic items only; optimized 10,000/50,000-item reports remain SQL-only
and do not qualify frame latency. A roughly one-second 50,000-item query keeps the F4 cache/indexing work open.

## Complete ordinary selection resume — 12 October

The v1 bookmark now optionally saves the selected display identities, selection anchor and resident window limit.
Older active-item-only bookmarks remain valid. The native reconciliation command accepts at most 50,000 distinct
identities and checks them against the complete, revision-fenced filtered/sorted query. It retains surviving members
in their saved order, keeps the active member and valid anchor, and chooses a surviving member if the active target
was removed. If every previously selected target disappeared, it clamps the saved ordinal to the current view.
An explicitly empty selection stays empty. The response contains identity metadata only.

The frontend restores a bounded window around the active item, with at most five items for Photo. Query closure,
view changes and direct selection supersede a delayed selection or page response. A window loaded under a newer
catalogue revision rejects the old reconciled selection. Saving remains suspended while
restoration is opening or in error. Camera, culling, picking and animation remain native; the bookmark contains no
source paths, pixels or camera state. The 50,000-member cap is an explicit protocol limit.

Core regressions cover stable identities, removal, empty selection, duplicate input, stale revisions and 5,003
selected members under changed sort. Frontend regressions cover off-page membership and delayed responses.
The [current-source report](../../artifacts/v1-finalisation/source-selection-2026-10-12-summary.json) records
the actual two-process restart of 600 selected images across two folders, the off-page active item and watcher
refresh without selection loss. Both search-return restart stages also pass. One native keyboard test remains
red while macOS is locked. The file-action follow-up below supersedes the remaining-work statement for
single-file trash and live-session restoration; unavailable volumes and the other file workflows remain open.

## Reversible physical file availability — 12 October

Schema 19 adds an availability flag to catalogue locations. Trashing a selected file updates all verified aliases
of that physical path in one transaction. Other copies remain available, including copies sharing the same asset
identity. Aggregate queries, single-root layouts and missing-state reconciliation exclude retired locations without
deleting their identities or board references. Ordinary absence observed by a scan preserves these reversible
tombstones; replacement still follows the existing reconciliation policy. Observing a restored file clears its flag.
The schema-18 migration regression exercises rollback and reopening without changing location identity; the older
schema-16 fixture uses its historical SQL until reopening through the current migrations.

macOS uses Foundation's trash API and retains its returned URL privately, including when a same-name trash item
changes the destination name. Restoration refuses an occupied destination. The native regression creates an owned
collision, verifies both byte sequences, rejects overwrite and restores the correct file. No trash receipt or
absolute native path enters an IPC result. Slow system calls run in a blocking task; the owned scan permit remains
held through filesystem mutation and catalogue reconciliation, including cancellation of the IPC future.
Live-session history retains its receipt when a catalogue update fails. If filesystem restoration already succeeded,
a later attempt only finishes catalogue reconciliation. Durable history across a process stop is still required.

The external query workspace captures the action's query generation, refreshes the current revision after completion
and reconciles the complete current selection. Photo loads a bounded neighbouring window after removing its active
file. A context switch or newer selection rejects late results. File-action resolution keeps distinct locations;
classification continues to deduplicate asset identities. The chrome rejects duplicate pending mutations, announces
progress and presents scoped errors. Handled failures remain diagnostic warnings and do not mutate the current view.

The current native and browser qualification is recorded in the finalisation roadmap. This stage does not qualify
aggregate batch rename, forced interruption between filesystem and catalogue changes, replacement/rebinding recovery,
slow or disconnected volumes, permission-denied sources, or Windows. Camera and renderer ownership remain native.

## Obsolete startup bookmarks — 12 October

A bounded native I/O probe captured a startup bookmark from a previous catalogue profile. All four reads rejected
the same absent query; no query was created when new folders were selected. The workspace had retained
`requested: true` after failed automatic restoration, so source management preserved that invalid context.
This establishes the captured failure's cause; historical counter-zero observations without the same trace
remain unqualified.

Only the current read command's exact, owner-matching missing-query string becomes a typed terminal error.
The Effect-to-Promise boundary preserves that error. Automatic resume then releases its owned context, allowing
the existing bookmark writer to retire the obsolete signet and later source additions to create a new query.
Transient errors, foreign-query failures and unrecognized errors preserve the saved context. Generation fencing
prevents a late missing-query response from clearing a newer explicit view, even with the same query identity.

Unit regressions and a native WebView reload with a deliberately obsolete bookmark fail before the fix and pass
after it. The final native case also exercises real two-folder rename, Undo and Resume after source removal.
A separate two-process restart preserves a valid query bookmark, 600 selected identities, off-page Photo and
source watches. The temporary probe was removed before the final build. The
[qualification report](../../artifacts/v1-finalisation/source-entry-io-2026-10-12/summary.json) retains failed
evidence and distinguishes the collector's incorrect XML filenames from the passing test reports.

## Chosen directory availability — 12 October

Listing chosen sources probes the stored directory's current native file identity as well as its type and
readability. When admission recorded a native file ID, a different readable directory at the same path is
unavailable until explicitly admitted. The probe keeps its file ID and path private and runs outside the WebView
thread. A source without a stored native file ID retains the existing readable-path fallback; that fallback does
not establish replacement identity. Temporary absence never deletes the source, its saved depth or catalogue edits.

A valid watcher result refreshes chosen-source availability even when its scan failed. Failed or incomplete scans
still cannot reconcile the legacy library store. The source controls also refresh on window focus and expose a
manual check while any chosen source is unavailable. Listing generations continue to reject late results.
The recovery control and unavailable source labels use the existing Quiet Gallery chrome.

The Rust regression distinguishes absence, a readable replacement before readmission and the returning original
directory. Frontend regressions cover failed-watch refresh, malformed results and focus-listener cleanup. The
[availability report](../../artifacts/v1-finalisation/source-availability-2026-10-12/summary.json) records 945 passing
Rust tests, 849 frontend tests and 84 browser cases. Six native cases pass; the scan-scope keyboard case fails at
its focus guard. A read-only post-run observation finds the macOS session locked. That failure remains recorded
and requires qualification in an unlocked session.

The new native case exercises two real folders, disappearance, readable replacement, rejected trash of the
replacement file, original return, POSIX read denial and explicit re-admission at a moved path. It preserves the
query, complete selection, display/asset/location identities, classification, note and legacy Canvas rectangle.
Its initial wait incorrectly compared independent OS and overflow-fixture revisions; the diagnostic probe shows
the expected source-identity error with no pending scan. The corrected fixture subscribes before injection and
awaits the actual root-owned event. Both failed reports remain separate; native watcher code and deadlines are
unchanged. The focus-return checks exercise DOM focus events; physical focus and capture remain separate F1/F7 work.
Volume unplug, slow volumes, macOS privacy revocation, Windows ACLs and durable trash recovery remain required.
