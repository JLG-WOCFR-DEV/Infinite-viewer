//! libdav1d is linked statically (decision D10, `scripts/build-libdav1d.sh`): no binary that links `media-decode`
//! loads a system libdav1d, such as Homebrew's, which requires the macOS version that built it.
#![cfg(target_os = "macos")]

use std::error::Error;
use std::process::Command;

#[test]
fn libdav1d_is_linked_into_the_binary() -> Result<(), Box<dyn Error>> {
    let executable = std::env::current_exe()?;
    let output = Command::new("otool").arg("-L").arg(&executable).output()?;
    assert!(output.status.success(), "otool failed");
    // The first line is the executable itself, whose name contains "dav1d".
    let listing = String::from_utf8(output.stdout)?;
    let libraries: String = listing.lines().skip(1).collect::<Vec<_>>().join("\n");
    assert!(
        !libraries.to_ascii_lowercase().contains("dav1d"),
        "libdav1d is loaded dynamically:\n{libraries}"
    );
    // The static library is really there: a decoder opens without any libdav1d being loaded.
    assert!(dav1d::Decoder::new().is_ok());
    Ok(())
}
