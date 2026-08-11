# ADR 0028 — Magika in a dedicated, lazy local sidecar

- Status: accepted for R16 implementation
- Date: 2026-08-11
- Scope: optional file-type detection on macOS and Windows

## Context

R15 compares embedding the official Rust Magika library in the desktop process with hosting the same library in a
persistent sidecar. The feature is advisory and disabled by default. It must remain local, must not delay the normal
rename path when disabled, and must honor the timeout/cancellation contract fixed by ADR 0027.

The current official Rust crate is `magika` 1.1.0 under Apache-2.0. It embeds the `standard_v3_3` ONNX model and depends
on `ort = 2.0.0-rc.12`; ONNX Runtime must be provided by the final binary. The upstream API accepts an already-open
`std::fs::File`, but inference takes `&mut Session` and does not expose per-run cancellation through Magika. Upstream
documents a few hundred bytes to about 2 KiB read per file, per-type thresholds, and modes rather than one global score
threshold.

Primary references:

- [Magika repository and performance overview](https://github.com/google/magika)
- [Rust binding documentation](https://docs.rs/magika/1.1.0/magika/)
- [How Magika samples files](https://securityresearch.google/magika/core-concepts/how-magika-works/)
- [Per-type thresholds and prediction modes](https://securityresearch.google/magika/core-concepts/prediction-modes/)
- [Known limitations, including no polyglot detection](https://securityresearch.google/magika/contributing/known-limitations/)
- [Official ONNX Runtime 1.24.2 release and platform archives](https://github.com/microsoft/onnxruntime/releases/tag/v1.24.2)
- [ONNX Runtime license and third-party notice sources](https://github.com/microsoft/onnxruntime)

## Local spike

The R15 spike built the same release binary in two modes on `macos-26.6.1-arm64-apple-m4-24gb`, Rust 1.96.0:

| Measure                       | Embedded library | Persistent sidecar |
| ----------------------------- | ---------------: | -----------------: |
| Session startup, three runs   |     11.3–17.4 ms |       14.5–15.3 ms |
| Detection p50, 500/run        |     1.75–1.78 ms |       1.75–1.79 ms |
| Detection p95, 500/run        |     2.26–2.82 ms |       2.28–2.47 ms |
| Detection maximum, three runs |     3.55–17.8 ms |       3.42–5.08 ms |
| Resident set after 500 calls  |          ~44 MiB |            ~44 MiB |

The RSS values are whole-process observations after the measured loop, not an allocation delta. The useful finding is
that line-framed persistent IPC did not materially change inference latency. The release spike binary was
27,457,616 bytes, 20,120,120 bytes after stripping, and contains the 3,163,737-byte model. The model SHA-256 was
`fe2d2eb49c5f88a9e0a6c048e15d6ffdf86235519c2afc535044de433169ec8c`. The tracked aggregate report, total durations,
runner source, pinned lockfile and exact reproduction commands are in `artifacts/benchmarks/magika-r15-macos.json` and
`benchmarks/magika-r15/`.

These figures are engineering measurements on one machine, not upstream guarantees. R16 must repeat them on both the
target macOS and Windows machines with the actual protocol, native source validation, cold/warm cases, cancellation,
idle shutdown, and packaged binaries.

## Decision

Use a dedicated `file-type-worker` sidecar, separate from the desktop process and the image media worker.

- Start it lazily only when the user enables content/extension verification; stop it after a bounded idle period.
- Pin `magika` 1.1.0, `ort` 2.0.0-rc.12, model name and model SHA. No runtime download or model update is allowed.
- Pin the native CPU runtime to official Microsoft ONNX Runtime 1.24.2 release assets. The initial supported targets are
  Apple Silicon macOS and x64 Windows. Their verified archives and shipped library hashes are:

  | Target               | Official archive SHA-256                                           | Shipped library SHA-256                                            |
  | -------------------- | ------------------------------------------------------------------ | ------------------------------------------------------------------ |
  | macOS arm64 `.tgz`   | `0af4fa503e8ea285245b47ee42d0a7461b8156a81270857da0c1d4ecf858abde` | `87df6f94dd559ea958748adc80fd4c46d91c52bc025771f513291d155539590a` |
  | Windows x64 `.zip`   | `8e3e9c826375352e29cb2614fe44f3d7a4b0ff7b8028ad7a456af9d949a7e8b0` | `114947d633e6844ce3c4b51ef6678f776628571d08a5763859c61642c8dcca9c` |
  | Windows provider DLL | included in the same `.zip`                                        | `c10763a3764f5c292072533560c341565be64f38fd2807ed5035cd177d3bbb26` |

- Product manifests use `ort` with `default-features = false` and `load-dynamic`; `download-binaries`, TLS download
  features and model fetching are forbidden. A deliberate local provisioning command downloads an official archive,
  checks its pinned hash, extracts only the required runtime libraries plus `LICENSE` and `ThirdPartyNotices.txt`, and
  then permits an offline build. That command and the actual bundle wiring are delivered in R16.
- On macOS, package the dylib inside the application bundle, resolve it by an application-derived absolute path, and
  include it in the future nested-code signing/notarization pass. On Windows, place the two pinned DLLs beside the
  sidecar and initialize ORT from their application-derived absolute paths; never rely on the process search path. The
  unsigned internal milestone still verifies hashes before launch.
- Magika is Apache-2.0; `ort`/`ort-sys` are MIT OR Apache-2.0; the selected ONNX Runtime binary is MIT and ships its own
  target-specific third-party notices. R16 copies those notices into the distribution and runs the existing local
  license/source gate against the final lockfile and bundle inventory.
- Use one bounded worker/session initially. Batch only within a small bounded request window; do not create an unbounded
  session or process pool.
- Keep `NativePathWire`, file identity, size and modification time inside the native host/worker boundary. The sidecar
  opens once without following the final symlink/reparse point, validates a regular file and exact identity before and
  after sampling, and reports `SourceChanged` on drift. React receives no path, content bytes or model output.
- Use length-prefixed bounded binary frames, not unbounded JSON lines. Unknown fields/versions and oversized frames fail
  closed. Logs contain only request UUID, normalized stage/code and safe counters.
- A timeout or cancellation first requests cooperative stop. If inference does not acknowledge within a short grace
  period, terminate the sidecar, discard every in-flight result, and restart lazily. Never kill or stall the image worker.
- Preserve Magika's processed `output` decision. A generic fallback remains `GenericFallback`; the score alone never
  upgrades it to `Trusted`.
- Treat mismatch as an advisory warning before confirmation. It never changes a filename, extension, rename plan, hash,
  journal, catalogue record or decoder choice.

## Rejected alternatives

### Embed Magika in the desktop process

This has the smallest process count, but an ONNX crash, deadlock or non-cooperative inference would affect the viewer.
Dropping an async future does not stop active native inference, so the ADR 0027 cancellation guarantee could not be
enforced honestly.

### Add Magika to the image media worker

Killing that process to enforce detection cancellation would also discard preview/decode work and couple two unrelated
queues. The small saved process cost is not worth the reliability and scheduling interference.

### Invoke the Magika CLI once per file

This pays model/session startup for each file, makes 10,000-file verification impractical, and expands path-bearing CLI
and log surfaces. A persistent private protocol is both faster and easier to bound.

## Exit conditions for R16

- Native macOS and Windows builds with bundled, offline ONNX Runtime and pinned model hash.
- Same-handle or exact-open identity revalidation before and after sampling, including rename/replacement/symlink and
  Windows reparse tests.
- Timeout test that forces an unresponsive inference, kills the sidecar within the grace bound, discards the late result,
  and successfully restarts.
- Raw p50/p95/p99/max, startup, RSS, binary/package size and 10k throughput reports on both operating systems.
- License inventory for Magika, ONNX Runtime and transitive shipped components.

## R16 implementation progress

The local provisioner is intentionally absent from every default quality command. It runs only when a developer
supplies either a previously downloaded archive or an explicit network opt-in:

```sh
npm run provision:file-type-runtime -- --target aarch64-apple-darwin --download
npm run provision:file-type-runtime -- --target x86_64-pc-windows-msvc --archive /absolute/path/to/archive.zip
npm run stage:file-type-sidecar -- --target aarch64-apple-darwin
npm run bench:file-type -- --stage "$PWD/.cache/file-type-sidecar/aarch64-apple-darwin" --source "$PWD/package.json" --samples 10000 --output "$PWD/artifacts/benchmarks/file-type-r16-macos.json" --machine <safe-machine-id>
```

It writes the verified runtime, license, notices and a content manifest below `.cache/file-type-runtime/<target>/`.
The staging command requires a clean worktree, builds the sidecar itself in release mode with `--locked --offline`,
then revalidates those hashes and adds Magika/`ort` licenses plus the offline Cargo dependency inventory below
`.cache/file-type-sidecar/<target>/`. Both directories are ignored and are not themselves
distributable bundles. R16A-C additionally provide the strict private binary protocol, the same-handle Magika worker,
and a lazy supervisor that verifies every executable/runtime hash before spawn and enforces kill/reap/restart. R16
remains open until native packaged macOS and Windows evidence satisfies the exit conditions above.

The development cache is not a production trust boundary. Hash verification detects missing, stale or corrupted local
artifacts, but a same-user process could still replace a pathname between verification and OS loading. The desktop must
not expose this sidecar from `.cache`: product integration remains gated on an immutable app-owned bundle, macOS code
signature/notarization checks, and the equivalent signed adjacent executable/DLL policy on Windows.

The interim optimized macOS report is tracked at
`artifacts/benchmarks/file-type-r16-macos.json`. On an Apple M4 with 24 GiB it records one cold startup at 850.160 ms,
then 10,000 repeated detections of the same 7,357-byte source at p50 5.051 ms, p95 7.631 ms, p99 10.233 ms and maximum
77.979 ms. This is deliberately labelled `singleSourceWarmRepeated`; it is not evidence for a 10,000-file corpus and
does not close the missing process-tree RSS or Windows measurements.
