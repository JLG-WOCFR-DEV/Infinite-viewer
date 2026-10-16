use std::ffi::OsStr;

const DISTRIBUTION_BUILD: &str = "INFINITE_VIEWER_DISTRIBUTION_BUILD";

fn validate_distribution_build() -> Result<(), &'static str> {
    let Some(request) = std::env::var_os(DISTRIBUTION_BUILD) else {
        return Ok(());
    };
    if request != "1" {
        return Err("distribution build marker must be exactly 1");
    }
    if std::env::var_os("CARGO_FEATURE_E2E").is_some() {
        return Err("distribution builds cannot include the e2e feature");
    }
    if std::env::var_os("PROFILE").as_deref() != Some(OsStr::new("release")) {
        return Err("distribution builds require the release profile");
    }
    let optimization = std::env::var_os("OPT_LEVEL");
    if !matches!(
        optimization.as_deref().and_then(OsStr::to_str),
        Some("1" | "2" | "3" | "s" | "z")
    ) {
        return Err("distribution builds require optimization");
    }
    if std::env::var_os("CARGO_CFG_DEBUG_ASSERTIONS").is_some() {
        return Err("distribution builds cannot enable debug assertions");
    }
    Ok(())
}

fn main() -> Result<(), &'static str> {
    println!("cargo:rerun-if-env-changed={DISTRIBUTION_BUILD}");
    validate_distribution_build()?;
    tauri_build::build();
    Ok(())
}
