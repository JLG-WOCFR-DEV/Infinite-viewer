# Content-addressed cache

`crates/cache-store` implements the first durable cache boundary.

## Key layout

```text
<root>/<h0h1>/<h2h3>/<content-hash>/
  g<geometry-revision>/decoder-<revision>/<color-target>/
  <representation>/lod-<pixels>.<format>
```

Example:

```text
cache/7b/dc/7bdc…/g0004/decoder-3/srgb/thumbnail/lod-640.webp
```

Only validated BLAKE3 digests and enum-backed path segments enter the path. An
asset filename or user-controlled path is never interpolated into the cache
location.

## Publication protocol

1. Encode into a named temporary file in the destination directory.
2. Flush and synchronize the temporary file.
3. Publish with `persist_noclobber`.
4. When another writer already published the key, hash and compare the entry.
5. Treat different bytes for one immutable key as a deterministic-pipeline
   collision rather than silently replacing the file.

The caller receives the payload BLAKE3 hash and byte size for persistence in
`cache_entries`. Each entry is also bound to an opaque location UUID plus the
native file identity, source byte size and source modification time observed by
the worker. A cache hit is accepted only while the catalogue and the current
filesystem handle still match that fingerprint. Verified reads detect later
payload corruption without exposing a source path to React.

## Remaining work

- global and per-representation disk budgets;
- stale temporary-file scavenging after worker crashes;
- batch verification and repair reports;
- filesystem pressure notifications and adaptive eviction.
