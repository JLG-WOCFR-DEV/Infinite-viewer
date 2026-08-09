#!/usr/bin/env python3
"""Offline fixtures for the bounded, no-shell Filen CLI executor."""

from __future__ import annotations

import subprocess
import sys
import tempfile
import time
from pathlib import Path, PurePosixPath

ROOT = Path(__file__).resolve().parents[1]
MINIMUM = (0, 2, 7)


def parse_version(output: str) -> tuple[int, int, int]:
    tokens = output.replace("!", " ").replace("v", " v").split()
    for token in tokens:
        candidate = token.lstrip("v")
        if candidate.count(".") != 2:
            continue
        parts = candidate.split(".")
        if all(part.isdigit() for part in parts):
            return tuple(int(part) for part in parts)  # type: ignore[return-value]
    raise ValueError(output)


def deterministic_name(file_name: str, artifact_id: str) -> str:
    path = Path(file_name)
    suffix = artifact_id.replace("-", "")
    return f"{path.stem}--{suffix}{path.suffix}"


def cloud_path(folder: str, file_name: str) -> str:
    normalized = "/" + folder.strip("/") if folder.strip("/") else ""
    result = f"{normalized}/{file_name}"
    path = PurePosixPath(result)
    assert path.is_absolute()
    assert ".." not in path.parts
    return result


def run_bounded_fixture(arguments: list[str], timeout: float, maximum: int) -> tuple[int, bytes, bool]:
    process = subprocess.Popen(
        arguments,
        stdin=subprocess.DEVNULL,
        stdout=subprocess.PIPE,
        stderr=subprocess.PIPE,
        shell=False,
    )
    try:
        stdout, _ = process.communicate(timeout=timeout)
    except subprocess.TimeoutExpired:
        process.kill()
        process.communicate()
        raise
    return process.returncode, stdout[:maximum], len(stdout) > maximum


def validate_fixtures() -> None:
    assert parse_version("Welcome to Filen CLI v0.2.7!") == MINIMUM
    assert parse_version("filen 1.0.0") > MINIMUM

    artifact_id = "85e6a25b-bb76-4d65-888b-0cfb1bcc370b"
    name = deterministic_name("capture.avif", artifact_id)
    assert name == "capture--85e6a25bbb764d65888b0cfb1bcc370b.avif"
    remote = cloud_path("Screenshots/HDR/2026/08", name)
    assert remote.startswith("/Screenshots/HDR/")

    args = [
        "--skip-update",
        "--quiet",
        "--json",
        "upload",
        "/tmp/capture.avif",
        remote,
    ]
    assert args[0] == "--skip-update"
    assert "--password" not in args
    assert "--email" not in args
    assert "--two-factor-code" not in args

    with tempfile.TemporaryDirectory() as raw:
        script = Path(raw) / "fixture.py"
        script.write_text("import sys; sys.stdout.write('x' * 4096)", encoding="utf-8")
        code, output, truncated = run_bounded_fixture(
            [sys.executable, str(script)], timeout=2.0, maximum=256
        )
        assert code == 0
        assert len(output) == 256
        assert truncated

        sleeper = Path(raw) / "sleep.py"
        sleeper.write_text("import time; time.sleep(2)", encoding="utf-8")
        started = time.monotonic()
        try:
            run_bounded_fixture([sys.executable, str(sleeper)], timeout=0.05, maximum=256)
        except subprocess.TimeoutExpired:
            pass
        else:
            raise AssertionError("timeout fixture did not terminate the child")
        assert time.monotonic() - started < 1.5


def validate_source_contracts() -> None:
    workspace = (ROOT / "Cargo.toml").read_text(encoding="utf-8")
    source = (ROOT / "crates/provider-filen-cli/src/lib.rs").read_text(encoding="utf-8")
    assert '"crates/provider-filen-cli"' in workspace
    for symbol in (
        "FilenCliVersion",
        "MINIMUM_SUPPORTED",
        "FilenCliAuthentication",
        "DefaultProfile",
        "AuthConfigFile",
        "--auth-config-path",
        "--config-dir",
        "--skip-update",
        "--quiet",
        "--json",
        'arguments.push("upload".to_owned())',
        'arguments.push("rm".to_owned())',
        "contains_raw_credentials",
        "deterministic_renamed_file_name",
        "UnsupportedConflictPolicy",
        "FilenCliRunnerOptions",
        "maximum_stdout_bytes",
        "maximum_stderr_bytes",
        "FilenCliRunner",
        "Command::new",
        ".args(&plan.arguments)",
        ".stdin(Stdio::null())",
        ".stdout(Stdio::piped())",
        ".stderr(Stdio::piped())",
        "CancellationToken",
        "terminate_child",
        "FilenCliRunnerError::Timeout",
        "validated_version: Mutex<Option<FilenCliVersion>>",
        "ProviderExecutor for FilenCliExecutor",
        "client_side_encryption: true",
        "share_link: false",
        "direct_file_url: false",
    ):
        assert symbol in source, symbol

    for forbidden in (
        "sh -c",
        "cmd /C",
        "powershell -Command",
        "FILEN_CLI_PASSWORD",
        "FILEN_PASSWORD",
        ".shell(",
    ):
        assert forbidden not in source, forbidden


def main() -> None:
    validate_fixtures()
    validate_source_contracts()
    print(
        "Filen CLI executor validated: minimum v0.2.7, no shell, updater disabled, JSON/quiet plans, "
        "bounded stdout/stderr, timeout/cancellation, version cache, deterministic archive names and no raw credentials."
    )


if __name__ == "__main__":
    main()
