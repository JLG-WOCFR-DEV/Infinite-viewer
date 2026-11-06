//! Hashes what the V1 shows for every file under the given roots, for exit criterion 2 of phase 2.
//!
//! ```text
//! v1-preview-hashes <root>...   one `<relative path> <edge> <SHA-256 or error>` line per file and edge
//! ```
//!
//! The file builds on its own at any commit since P2.0: run it there and here, on the same roots, and compare the
//! outputs. Each line hashes the size and every byte of `decode_preview`, the path the viewer uses.

use std::fs;
use std::path::{Path, PathBuf};

use atlas_media_protocol::{MAX_PREVIEW_EDGE, MediaSource};
use atlas_media_worker::decode_preview;
use sha2::{Digest, Sha256};

/// The viewer's edge and a thumbnail's.
const EDGES: [u16; 2] = [MAX_PREVIEW_EDGE, 512];

fn files(root: &Path, out: &mut Vec<PathBuf>) -> std::io::Result<()> {
    for entry in fs::read_dir(root)? {
        let path = entry?.path();
        if path.is_dir() {
            files(&path, out)?;
        } else {
            out.push(path);
        }
    }
    Ok(())
}

fn hash(path: &Path, edge: u16) -> Result<String, String> {
    let source = MediaSource::from_absolute_path(path, None, None, None).map_err(|e| e.to_string())?;
    let decoded = decode_preview(&source, edge).map_err(|e| e.to_string())?;
    let descriptor = decoded.descriptor;
    let mut digest = Sha256::new();
    digest.update(descriptor.width.to_le_bytes());
    digest.update(descriptor.height.to_le_bytes());
    digest.update(descriptor.stride_bytes.to_le_bytes());
    digest.update(&decoded.rgba);
    Ok(format!("{:x}", digest.finalize()))
}

fn main() -> std::io::Result<()> {
    for root in std::env::args().skip(1).map(PathBuf::from) {
        let mut paths = Vec::new();
        files(&root, &mut paths)?;
        paths.sort();
        for path in paths {
            let name = path.strip_prefix(&root).unwrap_or(&path).display().to_string();
            for edge in EDGES {
                match hash(&path, edge) {
                    Ok(digest) => println!("{name} {edge} {digest}"),
                    Err(error) => println!("{name} {edge} error: {error}"),
                }
            }
        }
    }
    Ok(())
}
