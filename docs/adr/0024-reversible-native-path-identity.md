# ADR 0024 — Reversible native path identity

- Status: accepted
- Date: 2026-08-11
- Scope: Viewer catalogue, scanner, media worker and future rename/capture ingestion

## Context

The current Viewer converts filesystem paths with `to_string_lossy()` and uses the resulting text in catalogue
identity. On Unix, two byte-distinct names that are not valid UTF-8 can therefore collapse to the same replacement
character. On Windows, the scanner has no stable file identity, so an external rename or a case-only rename can detach
an asset from its metadata. The frontend also receives an absolute path and sends it back through Tauri, which cannot
round-trip every native path and gives the WebView more authority than it needs.

Path text is presentation data. It cannot be a filesystem identity or an IPC capability.

## Decision

### Native path codec

`atlas-native-path-key` owns an exact, versioned SQLite `BLOB` representation:

```text
offset  size  value
0       4     ASCII IVPK
4       1     version = 1
5       1     platform: 1 Unix, 2 Windows
6       1     kind: 1 absolute, 2 relative
7       1     flags = 0
8       4     payload length, u32 little-endian
12      N     native payload
```

- Unix payloads are the exact `OsStr` bytes.
- Windows payloads are the exact UTF-16 units encoded little-endian.
- Payloads are limited to 128 KiB and reject NUL, traversal, malformed metadata and trailing bytes.
- The core type stores only `Box<[u8]>`, has no Serde implementation and converts to `PathBuf` only on the encoded
  platform.
- A lossy string may be derived for display only. It is never compared as identity.

### Persistent identities

- `root_id`, `asset_id` and `location_id` are persistent UUIDs independent of path spelling.
- Existing root and asset UUIDs survive migration.
- `location_id`, exposed to TypeScript as `locationKey`, is the only location capability crossing Tauri.
- A platform file ID is a reconciliation hint, not an asset ID and not a globally unique database constraint.
- Unix file identity uses device and inode. Windows uses volume serial plus `FILE_ID_128` from `FileIdInfo`.
- Hardlinks may share a file ID while retaining distinct location IDs.

### Boundaries

React receives display strings and opaque UUIDs, never a native path key, absolute path, hex or base64 path. The Rust
host resolves `assetId + locationKey`, validates ownership and file identity, and only then builds a private bounded
worker message. The media worker protocol may use a dedicated serialized wire wrapper; the core path type remains
non-serializable and errors must not echo the encoded path.

### Catalogue migration

Schema v7 keeps the parent `roots` table and adds BLOB/display/file-ID columns. The leaf `asset_locations` table is
rebuilt transactionally with a persistent `location_id`, BLOB relative path, display text and file-ID hint. Backfill,
row-count checks, uniqueness checks, foreign-key check, quick check and migration registration occur in one
`IMMEDIATE` transaction.

The old lossy text cannot recover bytes that have already been discarded. A backfilled row is marked verified only
when it resolves unambiguously on the current filesystem. Ambiguous rows remain visible for explicit reconciliation;
metadata is never guessed onto an arbitrary native entry.

On Windows, legacy `/`-separated relative paths are parsed into components and rebuilt with `PathBuf::push` before
encoding. Unix backslashes remain ordinary filename bytes.

## Consequences

- Rename, replacement and hardlink reconciliation move from scanner order into catalogue completion.
- The scanner emits observations; it no longer invents asset identity from a path.
- Browse and preview contracts must replace `absolutePath` with `locationKey` before rename ships.
- Windows requires one narrowly isolated, documented FFI implementation. The workspace-wide unsafe-code policy is not
  relaxed.
- Migration and native E2E evidence are required independently on macOS and Windows at the same commit.

## Required evidence

- Codec golden and malformed-input tests, including invalid Unix UTF-8 and isolated Windows surrogates.
- Empty and v6-to-v7 migration tests, rollback injection, row/UUID preservation and database integrity checks.
- Rename, case-only rename, replacement, hardlink and stale-location tests.
- Worker TOCTOU tests where file identity changes with identical size and modification time.
- Optimized 10k scan/browse reports and native macOS/Windows E2E at the same commit.
