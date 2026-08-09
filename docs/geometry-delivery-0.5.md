# Atlas Geometry & Delivery 0.5

## Milestone intent

This source milestone closes two architectural gaps before the future Codex handoff:

1. crop and fine straighten are no longer UI-only concepts; their interactive state and geometry live in Rust;
2. capture sharing/archiving is no longer a collection of provider-specific buttons; it is a persistent delivery
   subsystem with explicit artifacts, destinations, capabilities, retries, secrets, and provider boundaries.

No third-party reference application code was copied. MacShot, Flameshot, RapidRAW, ViewSkater, and provider clients
remain comparison material only. The implementation remains Rust-first around the viewport, geometry, catalogue,
worker, cache, capture contracts, and delivery core.

## Commits in this tranche

```text
ab3b0be feat(geometry): add constrained free crop interactions
ab78358 feat(crop): add Rust-owned free crop and straighten workflow
2cfd6a7 feat(delivery): add atomic local-folder provider
e5f5756 feat(delivery): persist resumable delivery jobs
b1f1886 feat(delivery): add share and archive plans
0636c03 feat(secrets): add fail-closed provider secret store
d79f11e feat(delivery): add secure pCloud protocol plans
e52ddbe feat(delivery): add secure S3 and R2 protocol plans
9374601 feat(delivery): add safe Filen CLI archive plans
```

## Geometry result

`geometry-core` now provides a renderer-independent crop controller:

```text
Move
North / East / South / West
NorthWest / NorthEast / SouthEast / SouthWest
```

The controller supports:

- normalized storage with source-pixel constraints;
- freeform or pixel-aspect-locked resizing;
- minimum crop dimensions;
- snapping to image edges and centre axes;
- pointer/handle hit-testing;
- bounds clamping;
- crop-preserving fine rotation;
- a single geometry revision for crop plus straighten.

The desktop viewport maps logical screen coordinates into crop space, owns drag lifetime, updates the wgpu instance
buffer during the gesture, and returns only the committed normalized rectangle to React. The shader and native overlay
support fine rotation, outside dimming, thirds, crop border, and eight handles.

## Delivery result

The delivery model separates output generation from remote delivery:

```text
Capture or Atlas asset
    ↓
ArtifactSet
    ├── PreviewSdr
    ├── MasterHdr
    └── EditableProject
    ↓
DeliveryPlan
    ↓
Persistent DeliveryJob
    ↓
Provider-specific plan / transport
```

### Queue

The SQLite queue persists:

- destination and conflict policy;
- selected share artifact and options;
- exact state at failure;
- attempts and retry timing;
- remote objects;
- public links and revocation state.

Claims are transactional and interrupted jobs can be recovered after restart.

### Local folder

The local provider is already executable without network dependencies. It performs verified temporary copies and
publishes with rename, replacement, or no-clobber semantics while confining paths to the configured root. A pCloud
Drive or Filen Desktop synchronized folder can therefore already serve as a basic private archive destination.

### Secrets

Provider configuration carries only `SecretReference` identifiers. Secret values are not serializable and render as
redacted in debug output. The current production placeholder fails closed until Keychain and Credential Manager
backends are implemented.

### pCloud

The pCloud crate validates and serializes official API operations without executing them. It permits only the official
US and EU API hosts, references the OAuth token indirectly, plans upload/public-link/delete calls, requests long links,
and classifies provider failures. The strict fail-if-exists conflict policy is rejected because the API plan cannot
provide an atomic no-clobber guarantee.

### S3 / Cloudflare R2

The S3 crate supports AWS-style, R2, and compatible HTTPS endpoints. It validates buckets and portable object keys,
encodes canonical paths, uses deterministic artifact-UUID suffixes for retry-stable rename, and represents
`If-None-Match: *` for no-clobber uploads. Private links use bounded SigV4 GET plans; permanent direct links require an
explicit public/custom base URL. Signing and HTTP streaming remain future work.

### Filen CLI

The Filen provider deliberately starts as private archive only. It targets the official CLI v0.2.7 or newer, requires
an absolute executable path, disables self-update, requests quiet JSON output, and never passes email, password, or
2FA values. It supports deterministic rename uploads and normal trash-aware removal plans. Public links remain disabled
until a stable non-interactive machine contract is validated.

## Validation boundary

The full offline suite passes. It checks TypeScript syntax, Rust lexical structure, SQLite migrations and fixtures,
media and geometry behavior, selection, scheduling, pagination, Focus, accessibility, worker/cache recovery, capture
contracts, local delivery, queue recovery, delivery plans, secret handling, and all three provider plan families.

This environment still lacks Cargo/rustc and a usable npm package mirror. Therefore this milestone is not a compiled
binary, a network integration test, a SigV4 cryptographic validation, or a target-platform performance result.

## Next engineering gate

The next session should begin with real compilation on the Mac mini. After compiler fixes, the next source work is:

1. Keychain and Windows Credential Manager implementations;
2. pCloud OAuth/HTTP streaming transport;
3. audited SigV4 signer and S3/R2 streaming transport;
4. Filen no-shell process runner;
5. runtime crop/straighten smoke tests;
6. then the Codex handoff requested for the following session.
