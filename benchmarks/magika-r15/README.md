# Magika R15 spike runner

This standalone crate reproduces the exploratory macOS comparison used by ADR 0028. It is not a workspace member and
is never shipped with Infinite Viewer.

The runner compares the same Magika session in-process and through a persistent child process. The line protocol is
deliberately only a measurement fixture; R16 must use the bounded binary protocol described by the ADR.

Run from this directory:

```sh
CARGO_TARGET_DIR=/tmp/infinite-viewer-magika-r15-target cargo build --release --locked
SPIKE=/tmp/infinite-viewer-magika-r15-target/release/infinite-viewer-magika-r15-spike
for mode in embedded sidecar; do
  for run in 1 2 3; do
    "$SPIKE" "$mode"
  done
done
```

This exploratory build enables the upstream `ort` defaults and may fetch its verified prebuilt archive. Product code
must not copy that behavior: R16 uses `default-features = false`, `load-dynamic`, and pre-provisioned official ONNX
Runtime binaries pinned in ADR 0028. No runtime download is permitted.
