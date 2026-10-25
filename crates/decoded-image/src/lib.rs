//! v2 decoding contract (ADR 0035).
//!
//! Decoders produce straight-alpha RGBA f16 in linear Rec.2020 (D65), unclamped, with 1.0 = 203 cd/m². What the
//! file declared is kept apart in `SourceEncoding`, and an ISO 21496-1 gain map stays a separate image. Phase 1
//! lot P1.3 adds the types from the phase 0 fidelity spike; this crate has no codec dependency.

/// Reference white of the working space, in cd/m² (BT.2408).
pub const REFERENCE_WHITE_NITS: f32 = 203.0;
