use std::{
    env,
    error::Error,
    fs, io,
    path::{Path, PathBuf},
};

use atlas_psd_codec::{MAX_PSD_PIXELS, decode_psd_preview};

fn visit(path: &Path, successes: &mut usize, failures: &mut Vec<String>) -> Result<(), Box<dyn Error>> {
    if path.is_dir() {
        let mut entries: Vec<PathBuf> = fs::read_dir(path)
            .and_then(|entries| entries.map(|entry| entry.map(|entry| entry.path())).collect())?;
        entries.sort();
        for entry in entries {
            visit(&entry, successes, failures)?;
        }
        return Ok(());
    }
    let is_photoshop_document = path
        .extension()
        .and_then(|extension| extension.to_str())
        .is_some_and(|extension| {
            extension.eq_ignore_ascii_case("psd") || extension.eq_ignore_ascii_case("psb")
        });
    if !is_photoshop_document {
        return Ok(());
    }
    let bytes = fs::read(path)?;
    match decode_psd_preview(&bytes, 640, MAX_PSD_PIXELS) {
        Ok(decoded) => {
            *successes += 1;
            println!(
                "{}: {}x{} depth={} preview={}x{} first={:?} last={:?}",
                path.file_name()
                    .and_then(|name| name.to_str())
                    .unwrap_or("<non-utf8>"),
                decoded.metadata.width,
                decoded.metadata.height,
                decoded.metadata.depth,
                decoded.width,
                decoded.height,
                decoded.rgba.get(..4).unwrap_or_default(),
                decoded
                    .rgba
                    .get(decoded.rgba.len().saturating_sub(4)..)
                    .unwrap_or_default()
            );
        }
        Err(error) => failures.push(format!(
            "{}: {error:?}",
            path.file_name()
                .and_then(|name| name.to_str())
                .unwrap_or("<non-utf8>")
        )),
    }
    Ok(())
}

fn main() -> Result<(), Box<dyn Error>> {
    let root = env::args_os().nth(1).ok_or_else(|| {
        io::Error::new(
            io::ErrorKind::InvalidInput,
            "usage: audit-corpus <PSD fixture directory>",
        )
    })?;
    let mut successes = 0;
    let mut failures = Vec::new();
    visit(Path::new(&root), &mut successes, &mut failures)?;
    println!("decoded={successes} failed={}", failures.len());
    for failure in &failures {
        println!("{failure}");
    }
    if failures.is_empty() {
        Ok(())
    } else {
        Err(io::Error::other("PSD corpus contains decode failures").into())
    }
}
