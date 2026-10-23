#!/usr/bin/env python3
"""Exercise media assumptions that can be verified without the Rust toolchain."""

from __future__ import annotations

import json
import subprocess
import struct
import sys
import tempfile
from pathlib import Path

from PIL import Image, ImageOps
from jsonschema import Draft202012Validator

ROOT = Path(__file__).resolve().parents[1]
MAGIC = b"ATLRGBA1"
HEADER = struct.Struct("<8sIIIQ")


def validate_protocol_contract(protocol: str) -> None:
    assert "pub const PROTOCOL_VERSION: u32 = 7;" in protocol, (
        "media protocol must match the animation and photo export contract v7"
    )
    assert "NativePathWire" in protocol and "NativeFileIdWire" in protocol
    assert "MAX_COMMAND_FRAME_BYTES" in protocol and "read_bounded_line" in protocol
    assert "ImageBufferDescriptor" in protocol and "content_hash" in protocol
    assert "DecodeAnimation" in protocol and "AnimationBufferDescriptor" in protocol
    assert "DecodeEditedImage" in protocol and "PhotoEditRecipe" in protocol


def make_fixtures(directory: Path) -> tuple[Path, Path]:
    jpeg = directory / "oriented.jpg"
    png = directory / "wide.png"

    source = Image.new("RGB", (80, 40), (120, 40, 20))
    exif = Image.Exif()
    exif[274] = 6
    source.save(jpeg, format="JPEG", quality=90, exif=exif)
    Image.new("RGBA", (640, 320), (20, 80, 140, 255)).save(png, format="PNG")
    return jpeg, png


def validate_orientation(jpeg: Path) -> None:
    with Image.open(jpeg) as image:
        assert image.size == (80, 40)
        assert image.getexif().get(274) == 6
        oriented = ImageOps.exif_transpose(image)
        assert oriented.size == (40, 80), oriented.size


def validate_preview_and_container(png: Path) -> None:
    with Image.open(png) as image:
        image.thumbnail((160, 160), Image.Resampling.LANCZOS)
        rgba = image.convert("RGBA")
        assert rgba.size == (160, 80), rgba.size
        pixels = rgba.tobytes()

    width, height = rgba.size
    stride = width * 4
    payload = HEADER.pack(MAGIC, width, height, stride, len(pixels)) + pixels
    magic, decoded_width, decoded_height, decoded_stride, pixel_len = HEADER.unpack_from(payload)
    assert magic == MAGIC
    assert (decoded_width, decoded_height, decoded_stride) == (160, 80, 640)
    assert pixel_len == len(pixels) == decoded_stride * decoded_height
    assert payload[HEADER.size:] == pixels


def validate_source_contracts() -> None:
    protocol = (ROOT / "crates/media-protocol/src/lib.rs").read_text(encoding="utf-8")
    codec = (ROOT / "crates/media-worker/src/codec.rs").read_text(encoding="utf-8")
    runtime = (ROOT / "crates/media-worker/src/runtime.rs").read_text(encoding="utf-8")
    cache = (ROOT / "crates/cache-store/src/lib.rs").read_text(encoding="utf-8")
    scanner = (ROOT / "crates/library-scanner/src/lib.rs").read_text(encoding="utf-8")
    shader = (ROOT / "crates/renderer-wgpu/src/shaders/synthetic.wgsl").read_text(encoding="utf-8")

    validate_protocol_contract(protocol)
    assert "apply_orientation" in codec and ".thumbnail(" in codec
    assert "WorkerCommand::ReleaseLease" in runtime
    assert 'b"ATLRGBA1"' in cache
    assert "validate_relative_path" in cache and "PathEscapedRoot" in cache
    assert "decoder.orientation()" in scanner and "oriented_dimensions" in scanner
    assert "quarter_turns" in shader and "texture_corner" in shader
    assert "crop_rect" in shader and "inverse_straighten" in shader


def validate_deterministic_corpus(root: Path) -> None:
    generator = ROOT / "scripts/generate-media-corpus.py"
    first = root / "first"
    second = root / "second"
    command = [
        sys.executable,
        str(generator),
        "--profile",
        "smoke",
        "--count",
        "64",
        "--seed",
        "4242",
    ]
    subprocess.run([*command, "--output", str(first)], check=True, capture_output=True, text=True)
    subprocess.run([*command, "--output", str(second)], check=True, capture_output=True, text=True)

    first_manifest = json.loads((first / "corpus-manifest.json").read_text(encoding="utf-8"))
    second_manifest = json.loads((second / "corpus-manifest.json").read_text(encoding="utf-8"))
    assert first_manifest == second_manifest
    schema = json.loads(
        (ROOT / "schemas/media-corpus-manifest.schema.json").read_text(encoding="utf-8")
    )
    errors = sorted(
        Draft202012Validator(schema).iter_errors(first_manifest),
        key=lambda error: list(error.absolute_path),
    )
    assert not errors, "\n".join(error.message for error in errors)

    files = first_manifest["files"]
    assert len(files) == first_manifest["fileCount"] == 64
    assert {entry.get("exifOrientation") for entry in files} >= {1, 3, 6, 8}
    assert {entry["fixtureKind"] for entry in files} >= {
        "valid",
        "extension-mismatch",
        "truncated",
        "mutation-target",
    }
    truncated = next(entry for entry in files if entry["fixtureKind"] == "truncated")
    assert truncated["expectedScannerOutcome"] == "indexed"
    assert truncated["expectedDecodeOutcome"] == "decode-error"
    assert len({Path(entry["relativePath"]).name for entry in files}) < len(files)
    assert all(not Path(entry["relativePath"]).is_absolute() for entry in files)
    for entry in files:
        relative = Path(entry["relativePath"])
        assert (first / relative).read_bytes() == (second / relative).read_bytes()

    rejected = subprocess.run(
        [*command, "--output", str(first)],
        check=False,
        capture_output=True,
        text=True,
    )
    assert rejected.returncode != 0
    assert "refusing to overwrite non-empty output directory" in rejected.stderr


def main() -> None:
    with tempfile.TemporaryDirectory(prefix="infinite-viewer-media-fixtures-") as temporary:
        temporary_root = Path(temporary)
        jpeg, png = make_fixtures(temporary_root)
        validate_orientation(jpeg)
        validate_preview_and_container(png)
        validate_deterministic_corpus(temporary_root)
    validate_source_contracts()
    print(
        "Media fixtures validated: deterministic synthetic corpus, JPEG EXIF orientation, scanner orientation "
        "contract, PNG thumbnail, RGBA container, quarter-turn/crop shader, bounded native-path protocol v6."
    )


if __name__ == "__main__":
    main()
