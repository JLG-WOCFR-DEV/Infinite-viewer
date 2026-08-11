# ADR 0025 — Snapshot staging and file-identity reconciliation

- Status: accepted
- Date: 2026-08-11
- Scope: Viewer scan ingestion, rename/replacement/hardlink reconciliation and catalogue search refresh

## Context

Scanner batches are delivery units, not complete filesystem snapshots. Updating catalogue assets as each batch arrives
makes rename decisions depend on enumeration order and cannot distinguish a rename from a hardlink or a replacement.
The scanner's transitional UUIDs are also derived from legacy path text or file-ID text; neither is a persistent asset
identity. A native file ID is reusable after deletion and may be shared by hardlinks.

The catalogue must see the complete successful snapshot before it decides which persistent roots, assets and locations
an observation belongs to.

## Decision

### Observation boundary

The scanner emits non-authoritative observations containing an exact relative path key, display text, an optional native
file-ID key, size and modification time. Decode metadata is optional so an existing but unreadable image remains present.
The scanner's legacy `root_id` and `asset_id` fields are ignored by the new reconciliation path and removed after the
transition.

`begin_scan` resolves the durable root by exact native path key and, when needed, a unique directory file-ID hint. It
returns the authoritative root ID in the scan claim. Heartbeats, batches and completion are fenced by that claim and the
scan ID, never by an ID recomputed from display text.

### Durable staging

Schema v8 removes legacy TEXT path uniqueness from `asset_locations` and adds durable `scan_observations` owned by an
active scan. A staged row is keyed by `(scan_id, relative_path_key)` and indexed by `(scan_id, file_id_key)`. Replaying an
identical observation is idempotent; replaying the same key with different content is an error. Batch application only
stages observations and renews the lease. It does not mutate assets, locations or FTS.

Cancellation and takeover delete the prior active-scan parent and cascade its staging. A recovered scan is inserted as a
new fenced owner; its scan ID is never rewritten in place beneath a composite foreign key.

### Atomic completion

Completion acquires one `IMMEDIATE` transaction, bulk-loads the staged snapshot and existing locations, constructs an
O(n) reconciliation plan in memory, applies it atomically, refreshes FTS once for each affected asset, verifies integrity,
then removes staging and the lease. No query is executed once per observation.

Matches are reserved in this order:

1. Exact native path plus equal file ID, or an explicitly bootstrapped legacy `None → Some`, preserves asset and location.
2. An exact path with two different present file IDs joins the unmatched group for the observed file ID instead of
   bypassing its cardinality checks:
   - if that file ID already has a reserved exact-path match, the occupied path becomes a new hardlink location for the
     established asset;
   - if exactly one unmatched old location has that file ID and the group contains exactly this one observation, the
     incoming location is renamed onto the occupied path and preserves its asset/location UUIDs;
   - if no old location has that file ID, it is a true replacement and receives a new asset and location UUID.
     In every case the previous path occupant is stale only when no other reconciliation action reserves it. This also
     permits deterministic file swaps without discarding either location UUID.
3. One unmatched old location and one unmatched observation with the same file ID is rename or case-only rename and
   preserves both UUIDs and metadata, including when the destination displaces another exact-path occupant.
4. A new path whose file ID already has an exact-path match is a hardlink: it shares the asset but receives a new location.
5. Multiple new paths with one previously unseen file ID create one asset with distinct locations.
6. A changed path without a file ID is never guessed; it creates a new asset/location and the old location becomes stale.
7. Remaining many-to-many, one-to-many or many-to-one groups, or one file ID already attached to several asset IDs, return
   `AmbiguousReconciliation`. Completion rolls back and retains staging for inspection, retry or explicit cancellation.

Stale locations are selected from the planner's unreserved location IDs after exact-path and file-ID reconciliation,
never from display text. Exact path presence alone does not preserve the previous occupant when both file IDs differ.
An asset becomes missing only after it has no remaining location. Search refresh preserves tags and metadata and chooses
a deterministic canonical display path when an asset has hardlinks.

## Required schema properties

- `location_id` remains the primary key and the only location capability exposed to the WebView.
- `(root_id, relative_path_key)` is unique only when the key is present; legacy TEXT is display/transition data.
- `(root_id, file_id_key)` is indexed but never unique.
- Roots have a partial unique exact path key and a non-authoritative directory file-ID hint.
- Staging has bounded row counts, composite ownership by the active scan and cascade cleanup.
- Every migration, plan and completion failure leaves the previous catalogue state intact.

## Required evidence

- Unchanged, rename, case-only rename, replacement with equal size/mtime, hardlink add/remove/rename and ambiguous
  many-to-many fixtures.
- Decode failure still stages presence; cancelled/taken-over scans purge staging; identical batch replay is idempotent and
  conflicting replay fails.
- Fault injection before and after plan application, plus foreign-key, quick-check and FTS integrity.
- Invalid UTF-8 Unix names and native Windows case/separator behavior on their real platforms.
- Optimized 10k cold/warm reports covering probe cost, staging WAL, completion percentiles and peak reconciliation memory.

## Consequences

The implementation is split into independently reviewable changes: additive native file-ID observations; schema v8;
pure reconciliation planner; staged lease integration; atomic completion and FTS integration; native/performance proof.
The current multi-open scanner tuple is not a reconciliation proof: completion or worker use must revalidate file identity
before committing identity-sensitive effects.
