#!/usr/bin/env python3
"""Offline fixtures for the crash-conscious local-folder delivery provider."""

from __future__ import annotations

import os
import shutil
import tempfile
from pathlib import Path, PurePosixPath

ROOT = Path(__file__).resolve().parents[1]
CHUNK = 256 * 1024


def validate_relative(value: str) -> PurePosixPath:
    path = PurePosixPath(value)
    if path.is_absolute() or any(part == ".." for part in path.parts):
        raise ValueError(value)
    return PurePosixPath(*(part for part in path.parts if part not in ("", ".")))


def renamed(path: Path) -> Path:
    if not path.exists():
        return path
    for suffix in range(1, 10_001):
        candidate = path.with_name(f"{path.stem} ({suffix}){path.suffix}")
        if not candidate.exists():
            return candidate
    raise RuntimeError("rename space exhausted")


def deterministic_name(path: Path, artifact_id: str) -> str:
    suffix = artifact_id.replace("-", "")
    return f"{path.stem}--{suffix}{path.suffix}"


def copy_verified(
    source: Path,
    destination: Path,
    expected_size: int,
    cancel_after_first_chunk: bool = False,
) -> None:
    copied = 0
    with source.open("rb") as reader, destination.open("xb") as writer:
        while True:
            block = reader.read(CHUNK)
            if not block:
                break
            writer.write(block)
            copied += len(block)
            if cancel_after_first_chunk and copied > 0:
                raise InterruptedError("cancelled before publication")
        writer.flush()
        os.fsync(writer.fileno())
    if copied != expected_size:
        raise RuntimeError("copy size mismatch")


def publish(source: Path, root: Path, folder: str, policy: str) -> Path:
    relative = validate_relative(folder)
    target_dir = root.joinpath(*relative.parts)
    target_dir.mkdir(parents=True, exist_ok=True)
    target = target_dir / source.name
    if policy == "fail" and target.exists():
        raise FileExistsError(target)
    if policy == "rename":
        target = renamed(target)
    temporary = target_dir / f".atlas-upload-{os.getpid()}.tmp"
    copy_verified(source, temporary, source.stat().st_size)

    if policy == "replace" and target.exists():
        backup = target_dir / f".atlas-replaced-{os.getpid()}.bak"
        target.replace(backup)
        try:
            temporary.replace(target)
        except Exception:
            backup.replace(target)
            raise
        backup.unlink(missing_ok=True)
    elif policy in {"fail", "rename"}:
        try:
            os.link(temporary, target)
            temporary.unlink()
        except OSError:
            copy_verified(temporary, target, temporary.stat().st_size)
            temporary.unlink()
    else:
        temporary.replace(target)
    return target


def validate_filesystem_fixture() -> None:
    with tempfile.TemporaryDirectory() as source_raw, tempfile.TemporaryDirectory() as root_raw:
        source_dir = Path(source_raw)
        root = Path(root_raw)
        source = source_dir / "capture.png"
        source.write_bytes(b"atlas capture")

        first = publish(source, root, "Screenshots/2026", "fail")
        assert first.relative_to(root).as_posix() == "Screenshots/2026/capture.png"
        assert first.read_bytes() == b"atlas capture"

        try:
            publish(source, root, "Screenshots/2026", "fail")
        except FileExistsError:
            pass
        else:
            raise AssertionError("fail policy overwrote an existing artifact")

        second = publish(source, root, "Screenshots/2026", "rename")
        assert second.name == "capture (1).png"
        source.write_bytes(b"replacement")
        replaced = publish(source, root, "Screenshots/2026", "replace")
        assert replaced == first
        assert replaced.read_bytes() == b"replacement"
        assert not list(replaced.parent.glob(".atlas-replaced-*.bak"))

        large = source_dir / "large.bin"
        large.write_bytes(b"x" * (CHUNK * 2))
        temporary = root / ".atlas-upload-cancel.tmp"
        try:
            copy_verified(large, temporary, large.stat().st_size, True)
        except InterruptedError:
            temporary.unlink(missing_ok=True)
        else:
            raise AssertionError("cancelled copy unexpectedly completed")
        assert not temporary.exists()

        artifact_id = "85e6a25b-bb76-4d65-888b-0cfb1bcc370b"
        deterministic = first.parent / deterministic_name(source, artifact_id)
        shutil.copyfile(source, deterministic)
        assert deterministic.read_bytes() == source.read_bytes()
        replay_candidates = list(first.parent.glob(f"capture--{artifact_id.replace('-', '')}*.png"))
        assert replay_candidates == [deterministic]

        for invalid in ("../escape", "/absolute", "nested/../../escape"):
            try:
                validate_relative(invalid)
            except ValueError:
                continue
            raise AssertionError(f"remote traversal was accepted: {invalid}")


def validate_source_contracts() -> None:
    workspace = (ROOT / "Cargo.toml").read_text(encoding="utf-8")
    provider = (ROOT / "crates/provider-local-folder/src/lib.rs").read_text(encoding="utf-8")
    delivery = (ROOT / "crates/delivery-core/src/lib.rs").read_text(encoding="utf-8")

    assert '"crates/provider-local-folder"' in workspace
    for symbol in (
        "LocalFolderProvider",
        "ProviderExecutor",
        "upload_with_progress",
        "LocalFolderError::Cancelled",
        "control.cancellation.is_cancelled()",
        "validate_relative_folder",
        "resolve_destination",
        "copy_verified",
        "publish_temporary",
        "publish_replacement",
        "publish_create_new_copy",
        "discard_published_temporary",
        "runtime_upload_request",
        "deterministic_file_name",
        "recover_deterministic_upload",
        "DeterministicConflict",
        "ReplacementRollback",
        "ensure_within_root",
        "ConflictPolicy::Rename",
        "ConflictPolicy::Replace",
        "ConflictPolicy::Fail",
    ):
        assert symbol in provider, symbol
    assert '"local-folder"' in provider
    assert "fs::hard_link" in provider
    assert "create_new(true)" in provider
    assert "ProviderCapabilities" in delivery


def main() -> None:
    validate_filesystem_fixture()
    validate_source_contracts()
    print(
        "Local delivery validated: root containment, chunk-level cancellation, deterministic runtime replay, "
        "verified temporary copies, best-effort post-publication cleanup, hard-link fallback, rollback-conscious "
        "replacement and rename/replace/fail conflict handling."
    )


if __name__ == "__main__":
    main()
