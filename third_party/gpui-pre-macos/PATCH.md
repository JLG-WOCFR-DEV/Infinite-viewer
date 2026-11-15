# Local patch of gpui-pre-macos 0.3.12 (Rust 1.96)

Upstream crate `gpui-pre-macos` 0.3.12, checksum
`2de7d3f4ad51ac387e822495db363fcc1188d349793365731d054444c4cb06ee`, the crates.io snapshot of
zed-industries/zed d2a4fb6ded7c470be25d1541281da3882495b65b that gpui-kit 0.9.1 pins.

`src/window.rs` calls `Option::map_or_default` three times. The workspace toolchain is pinned to
Rust 1.96.0 (`rust-toolchain.toml`), shared with the frozen V1, and that function is not stable
there: 1.97.1 refuses it, 1.99.0 accepts it. This tree keeps the published crate and writes those
three calls as `.map(..).unwrap_or_default()`, which is the same thing. Nothing else changes.

Do not edit the Cargo registry copy. The workspace `[patch.crates-io]` entry points here; drop it
and this directory as soon as the workspace toolchain accepts the published crate, or at the next
gpui-kit upgrade (ADR 0035, upgrades). The license remains the upstream Apache-2.0 license in
`LICENSE-APACHE`.
