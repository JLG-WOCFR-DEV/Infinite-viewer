# ADR 0003 — Media decoding runs out of process

- Status: accepted
- Date: 2026-08-07

## Decision

Scanning, metadata parsing, preview decoding and LOD generation run in a separate Rust process. Bounded previews use a dedicated binary process channel; full images and animation retain file leases. Control messages remain small and typed.

## Consequences

- Codec crashes do not terminate the application.
- Jobs can be cancelled and reprioritized.
- Packaging and protocol compatibility must be tested from the beginning.
- The channel copies bytes into bounded native memory; GPU upload still occurs. This is not a zero-copy claim.

## Amendment, 23 October 2026: bounded preview transport (protocol 7)

The host creates one loopback-only TCP rendezvous per worker generation. A private stdin command carries a 32-byte secret drawn independently of public IDs. The authenticated child receives an acknowledgement; the listener then closes. Version 6 is incompatible. Readiness requires both the v7 greeting and explicit transport negotiation. A failed startup can explicitly negotiate File before jobs; losing an established channel invalidates the generation instead of substituting File per lease.

The host issues a grant before each bounded preview decode, binding session, generation, job, asset, lease and reservation to a maximum RGBA8 shape. A dedicated worker writer transfers the decoded Vec without an extra clone while the runtime continues to process heartbeats, cancellation and releases. The independent host reader joins fixed-size binary framing and stdout metadata in either arrival order. No incomplete buffer is delivered.

Limits are 64 MiB per bounded preview, 256 MiB of user-space transport buffers across living generations per host instance, and 256 reservations. Credits initially cover both worker and host copies. Only publication completion after worker ownership ends allows shrinking to the host buffer; a guard follows that buffer through native consumption. Codec, kernel and renderer allocations are separate from this bound. DecodeImage, DecodeEditedImage and DecodeAnimation keep File and their existing descriptor limits.

The serialized public lease contains exactly leaseId, byteLen and transport (file or binaryChannel). Private configuration, locators, transport checksums, handles and pixel bytes never cross Tauri. Descriptor content identity, source revalidation and durable cache integrity remain required. The durable preview cache can persist before GPU completion; this transport change does not reorder the S0-owned cache/renderer integration.

File remains an explicit, tested fallback: temporary write then atomic rename, without transport fsync or checksum. The host derives its filename in the owning locked session, rejects a final symlink/reparse point and checks file length before allocation, then reads exactly that length and checks for growth. Both transports keep descriptor/content-hash checks at the existing native consumer. The std socket/framing/ownership implementation also compiles on Windows; native Windows qualification remains P9.

The choice follows the prior Astra review recorded with the L2 evidence. Optimized before/after measurements cover publication start through completed GPU submission for 100/1000 previews at 160/640 px, using raw monotonic clock calibration rather than JavaScript time.

The same grants and limits apply to bounded previews when File is explicitly negotiated. Classification derives from the submitted job, including previews delivered to NativeImage; malformed preview edges cannot select the legacy image path. The File writer owns pixels on a separate bounded service, performs atomic publication, and drops its Vec before terminal metadata. File deletion is also asynchronous; full images and animations share that service while retaining their existing limits. After a bounded File publication, credits cover the future native allocation; a unique read ticket transfers them before reading and defers deletion through consumption. A private pixel container moves its reservation with its Vec, including into blocking cache tasks after their waiters disappear. Only an unreserved legacy animation may extract its Vec. Locked sessions remain pinned by File readers, and confirmed child reaping never revokes an accepted native buffer. The opt-in native observer also samples shared current and peak transport credits once per second; it records no pixels or source paths.
