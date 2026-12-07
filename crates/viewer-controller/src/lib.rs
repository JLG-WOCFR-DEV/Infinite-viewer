//! Framework-agnostic Infinite Viewer application controller.
//!
//! Owns application identity, read-only catalog access, photo session navigation, the decode worker and preview
//! cache service, and persistent per-board Canvas history/indexing — with zero dependency on GPUI or NSH so
//! both frontends share the exact same domain layer.

pub mod canvas_index;
pub mod canvas_store;
pub mod catalog;
pub mod error;
pub mod identity;
pub mod image_service;
pub mod photo_session;
