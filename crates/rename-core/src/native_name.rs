use std::ffi::{OsStr, OsString};

use thiserror::Error;

/// Entropy carried by one private staging leaf name.
///
/// The bytes must come from the platform cryptographic random source. This type deliberately does
/// not implement `Debug` or Serde so staging capabilities do not appear in logs or IPC.
#[derive(Clone, Copy, Eq, Hash, PartialEq)]
pub struct StagingNonce([u8; 16]);

impl StagingNonce {
    /// Creates a nonce unless every byte is zero.
    #[must_use]
    pub const fn new(bytes: [u8; 16]) -> Option<Self> {
        let mut index = 0;
        while index < bytes.len() {
            if bytes[index] != 0 {
                return Some(Self(bytes));
            }
            index += 1;
        }
        None
    }
}

/// A fail-closed native leaf-name validation error that never embeds the name.
#[derive(Clone, Copy, Debug, Eq, Error, PartialEq)]
pub enum NativeNameError {
    /// The native component contains no code units.
    #[error("rename target name is empty")]
    Empty,
    /// The supplied filesystem component limit is zero.
    #[error("rename filesystem component limit is invalid")]
    InvalidComponentLimit,
    /// The native component exceeds the limit queried from its destination directory.
    #[error("rename target exceeds the filesystem component limit")]
    ComponentTooLong,
    /// The value is not exactly one safe native leaf component.
    #[error("rename target contains a forbidden native character or separator")]
    ForbiddenComponent,
    /// Windows reserves this device-name family independently of an extension.
    #[error("rename target is a reserved Windows device name")]
    ReservedWindowsName,
    /// Windows strips a terminal dot or space and therefore cannot address it exactly through the
    /// supported API contract.
    #[error("rename target ends in a Windows-reserved dot or space")]
    WindowsTrailingDotOrSpace,
}

/// Builds an ASCII, cross-platform-safe staging leaf from 128 bits of caller-supplied entropy.
///
/// The result is 42 native ASCII code units and contains no operation, asset, location or source
/// name. Existence and exclusive reservation are still the responsibility of the native backend.
#[must_use]
pub fn staging_leaf_name(nonce: StagingNonce) -> OsString {
    const HEX: &[u8; 16] = b"0123456789abcdef";
    let mut value = String::with_capacity(42);
    value.push_str(".iv-stage-");
    for byte in nonce.0 {
        value.push(char::from(HEX[usize::from(byte >> 4)]));
        value.push(char::from(HEX[usize::from(byte & 0x0f)]));
    }
    OsString::from(value)
}

/// Validates one current-platform native leaf against a component limit queried from its actual
/// destination directory.
///
/// This function performs no filesystem I/O and does not infer a universal `NAME_MAX`. The native
/// backend must query the directory and pass its non-zero limit. Case/normalization collisions and
/// target occupancy remain directory observations, not string validation.
///
/// # Errors
///
/// Returns [`NativeNameError`] for an empty name, invalid limit, over-limit representation,
/// separators/NULs, dot traversal, or Windows reserved syntax.
pub fn validate_native_leaf(name: &OsStr, maximum_component_units: usize) -> Result<(), NativeNameError> {
    if maximum_component_units == 0 {
        return Err(NativeNameError::InvalidComponentLimit);
    }
    validate_native_leaf_platform(name, maximum_component_units)
}

#[cfg(unix)]
fn validate_native_leaf_platform(
    name: &OsStr,
    maximum_component_units: usize,
) -> Result<(), NativeNameError> {
    use std::os::unix::ffi::OsStrExt;

    let bytes = name.as_bytes();
    if bytes.is_empty() {
        return Err(NativeNameError::Empty);
    }
    if bytes.len() > maximum_component_units {
        return Err(NativeNameError::ComponentTooLong);
    }
    if matches!(bytes, b"." | b"..") || bytes.iter().any(|byte| matches!(byte, 0 | b'/')) {
        return Err(NativeNameError::ForbiddenComponent);
    }
    Ok(())
}

#[cfg(windows)]
fn validate_native_leaf_platform(
    name: &OsStr,
    maximum_component_units: usize,
) -> Result<(), NativeNameError> {
    use std::os::windows::ffi::OsStrExt;

    let units = name.encode_wide().collect::<Vec<_>>();
    if units.is_empty() {
        return Err(NativeNameError::Empty);
    }
    if units.len() > maximum_component_units {
        return Err(NativeNameError::ComponentTooLong);
    }
    if matches!(units.as_slice(), [0x2e] | [0x2e, 0x2e])
        || units.iter().any(|unit| {
            *unit == 0
                || *unit < 0x20
                || matches!(
                    *unit,
                    0x22 | 0x2a | 0x2f | 0x3a | 0x3c | 0x3e | 0x3f | 0x5c | 0x7c
                )
        })
    {
        return Err(NativeNameError::ForbiddenComponent);
    }
    if units.last().is_some_and(|unit| matches!(*unit, 0x20 | 0x2e)) {
        return Err(NativeNameError::WindowsTrailingDotOrSpace);
    }
    if is_reserved_windows_device_name(&units) {
        return Err(NativeNameError::ReservedWindowsName);
    }
    Ok(())
}

#[cfg(windows)]
fn is_reserved_windows_device_name(units: &[u16]) -> bool {
    let mut base = units
        .split(|unit| *unit == u16::from(b'.'))
        .next()
        .unwrap_or_default();
    while base.last().is_some_and(|unit| matches!(*unit, 0x20 | 0x2e)) {
        base = &base[..base.len() - 1];
    }
    let ascii_upper = base
        .iter()
        .map(|unit| match u8::try_from(*unit) {
            Ok(byte) if byte.is_ascii_lowercase() => u16::from(byte.to_ascii_uppercase()),
            _ => *unit,
        })
        .collect::<Vec<_>>();
    matches!(
        ascii_upper.as_slice(),
        [0x43, 0x4f, 0x4e]
            | [0x50, 0x52, 0x4e]
            | [0x41, 0x55, 0x58]
            | [0x4e, 0x55, 0x4c]
            | [0x43, 0x4c, 0x4f, 0x43, 0x4b, 0x24]
            | [0x43, 0x4f, 0x4e, 0x49, 0x4e, 0x24]
            | [0x43, 0x4f, 0x4e, 0x4f, 0x55, 0x54, 0x24]
    ) || is_numbered_windows_device(&ascii_upper, [0x43, 0x4f, 0x4d])
        || is_numbered_windows_device(&ascii_upper, [0x4c, 0x50, 0x54])
}

#[cfg(windows)]
fn is_numbered_windows_device(units: &[u16], prefix: [u16; 3]) -> bool {
    units.len() == 4 && units[..3] == prefix && matches!(units[3], 0x31..=0x39 | 0x00b9 | 0x00b2 | 0x00b3)
}

#[cfg(test)]
mod tests {
    use std::ffi::OsStr;

    use super::{NativeNameError, StagingNonce, staging_leaf_name, validate_native_leaf};

    #[test]
    fn staging_leaf_is_bounded_opaque_and_deterministic() -> Result<(), Box<dyn std::error::Error>> {
        let nonce = StagingNonce::new([0xa5; 16]).ok_or("valid test nonce")?;
        let leaf = staging_leaf_name(nonce);
        assert_eq!(leaf, ".iv-stage-a5a5a5a5a5a5a5a5a5a5a5a5a5a5a5a5");
        validate_native_leaf(&leaf, 255)?;
        assert!(StagingNonce::new([0; 16]).is_none());
        Ok(())
    }

    #[test]
    fn common_native_leaf_rules_are_fail_closed() {
        assert_eq!(
            validate_native_leaf(OsStr::new(""), 255),
            Err(NativeNameError::Empty)
        );
        assert_eq!(
            validate_native_leaf(OsStr::new("valid.png"), 0),
            Err(NativeNameError::InvalidComponentLimit)
        );
        assert_eq!(
            validate_native_leaf(OsStr::new("long.png"), 3),
            Err(NativeNameError::ComponentTooLong)
        );
        assert_eq!(
            validate_native_leaf(OsStr::new("../escape.png"), 255),
            Err(NativeNameError::ForbiddenComponent)
        );
    }

    #[cfg(unix)]
    #[test]
    fn unix_accepts_exact_non_utf8_and_windows_characters() -> Result<(), Box<dyn std::error::Error>> {
        use std::os::unix::ffi::OsStrExt;

        validate_native_leaf(OsStr::from_bytes(b"raw-\x80:*?.png"), 255)?;
        assert_eq!(
            validate_native_leaf(OsStr::from_bytes(b"bad\0name"), 255),
            Err(NativeNameError::ForbiddenComponent)
        );
        Ok(())
    }

    #[cfg(windows)]
    #[test]
    fn windows_rejects_devices_ads_reserved_characters_and_trailing_forms()
    -> Result<(), Box<dyn std::error::Error>> {
        for name in [
            "CON", "con.png", "con .png", "COM1.jpg", "lpt9", "AUX.txt", "CONIN$", "CLOCK$",
        ] {
            assert_eq!(
                validate_native_leaf(OsStr::new(name), 255),
                Err(NativeNameError::ReservedWindowsName)
            );
        }
        for name in ["stream:name.png", "bad?.png", "slash/name.png", "back\\name.png"] {
            assert_eq!(
                validate_native_leaf(OsStr::new(name), 255),
                Err(NativeNameError::ForbiddenComponent)
            );
        }
        for name in ["trailing.", "trailing "] {
            assert_eq!(
                validate_native_leaf(OsStr::new(name), 255),
                Err(NativeNameError::WindowsTrailingDotOrSpace)
            );
        }
        validate_native_leaf(OsStr::new("console.png"), 255)?;
        Ok(())
    }
}
