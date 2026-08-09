#!/usr/bin/env python3
"""Generate deterministic, synthetic media corpora for Infinite Viewer validation."""

from __future__ import annotations

import argparse
import hashlib
import json
import os
import random
from dataclasses import dataclass
from pathlib import Path
from typing import Final

from PIL import Image, ImageDraw

SCHEMA_VERSION: Final = 1
GENERATOR_VERSION: Final = "1.0.0"
FIXED_MTIME_NS: Final = 1_700_000_000_000_000_000
MINIMUM_COUNT: Final = 12
ORIENTATIONS: Final = (1, 3, 6, 8)
PROFILE_COUNTS: Final = {
    "smoke": 100,
    "load-10k": 10_000,
    "decode-range": 24,
}
DECODE_DIMENSIONS: Final = (
    (1_000, 1_000),
    (1_600, 1_200),
    (3_264, 2_448),
    (4_608, 3_456),
    (6_324, 6_324),
)


@dataclass(frozen=True)
class CorpusSpec:
    profile: str
    count: int
    seed: int


def parse_arguments() -> argparse.Namespace:
    parser = argparse.ArgumentParser(
        description=(
            "Generate synthetic JPEG/PNG fixtures. The output directory must be empty so the generator never "
            "overwrites user data."
        )
    )
    parser.add_argument("--output", type=Path, required=True)
    parser.add_argument("--profile", choices=tuple(PROFILE_COUNTS), default="smoke")
    parser.add_argument("--count", type=int, help="Override the profile count for validator development.")
    parser.add_argument("--seed", type=int, default=20_260_809)
    return parser.parse_args()


def validate_output_directory(output: Path) -> None:
    if output.exists() and not output.is_dir():
        raise ValueError(f"output is not a directory: {output}")
    if output.exists() and any(output.iterdir()):
        raise ValueError(f"refusing to overwrite non-empty output directory: {output}")
    output.mkdir(parents=True, exist_ok=True)


def dimensions_for(spec: CorpusSpec, index: int) -> tuple[int, int]:
    if spec.profile == "decode-range":
        width, height = DECODE_DIMENSIONS[index % len(DECODE_DIMENSIONS)]
        return (height, width) if index % 2 else (width, height)
    if spec.profile == "load-10k":
        return (128 + (index % 4) * 32, 96 + (index % 3) * 32)
    return (320 + (index % 4) * 80, 240 + (index % 3) * 60)


def relative_path_for(index: int, extension: str) -> Path:
    folder = index // 50
    basename = index % 50
    return Path(f"set-{folder:04d}") / "nested" / f"image-{basename:03d}.{extension}"


def fixture_kind(index: int) -> str:
    return {
        5: "extension-mismatch",
        6: "truncated",
        7: "mutation-target",
    }.get(index, "valid")


def image_for(spec: CorpusSpec, index: int) -> Image.Image:
    width, height = dimensions_for(spec, index)
    randomizer = random.Random(spec.seed + index)
    base = (
        randomizer.randrange(24, 224),
        randomizer.randrange(24, 224),
        randomizer.randrange(24, 224),
    )
    image = Image.new("RGB", (width, height), base)
    draw = ImageDraw.Draw(image)
    stripe = max(1, min(width, height) // 12)
    accent = tuple(255 - channel for channel in base)
    draw.rectangle((index % width, 0, min(width - 1, index % width + stripe), height - 1), fill=accent)
    draw.rectangle((0, index % height, width - 1, min(height - 1, index % height + stripe)), fill=accent)
    return image


def write_image(spec: CorpusSpec, index: int, destination: Path) -> tuple[str, int | None]:
    kind = fixture_kind(index)
    png_content = index % 4 == 0 or kind == "extension-mismatch"
    orientation = ORIENTATIONS[(index // 3) % len(ORIENTATIONS)] if not png_content else None
    destination.parent.mkdir(parents=True, exist_ok=True)

    image = image_for(spec, index)
    if png_content:
        image.save(destination, format="PNG", compress_level=6, optimize=False)
        media_type = "image/png"
    else:
        exif = Image.Exif()
        exif[274] = orientation
        image.save(
            destination,
            format="JPEG",
            quality=85,
            optimize=False,
            progressive=False,
            subsampling=2,
            exif=exif,
        )
        media_type = "image/jpeg"
    image.close()

    if kind == "truncated":
        payload = destination.read_bytes()
        destination.write_bytes(payload[: max(32, len(payload) // 3)])
    os.utime(destination, ns=(FIXED_MTIME_NS, FIXED_MTIME_NS))
    return media_type, orientation


def sha256(path: Path) -> str:
    digest = hashlib.sha256()
    with path.open("rb") as source:
        while chunk := source.read(64 * 1024):
            digest.update(chunk)
    return digest.hexdigest()


def generate(spec: CorpusSpec, output: Path) -> dict[str, object]:
    validate_output_directory(output)
    files: list[dict[str, object]] = []
    for index in range(spec.count):
        kind = fixture_kind(index)
        content_extension = "png" if index % 4 == 0 else "jpg"
        extension = "jpg" if kind == "extension-mismatch" else content_extension
        relative_path = relative_path_for(index, extension)
        destination = output / relative_path
        media_type, orientation = write_image(spec, index, destination)
        width, height = dimensions_for(spec, index)
        entry: dict[str, object] = {
            "relativePath": relative_path.as_posix(),
            "sha256": sha256(destination),
            "byteLength": destination.stat().st_size,
            "contentMediaType": media_type,
            "width": width,
            "height": height,
            "fixtureKind": kind,
            "expectedScannerOutcome": "indexed",
            "expectedDecodeOutcome": "decode-error" if kind == "truncated" else "decoded",
        }
        if orientation is not None:
            entry["exifOrientation"] = orientation
        files.append(entry)

    manifest: dict[str, object] = {
        "schemaVersion": SCHEMA_VERSION,
        "generatorVersion": GENERATOR_VERSION,
        "profile": spec.profile,
        "seed": spec.seed,
        "fileCount": spec.count,
        "totalBytes": sum(int(entry["byteLength"]) for entry in files),
        "files": files,
        "runtimeScenarios": [
            {
                "name": "source-modified-during-decode",
                "fixture": files[7]["relativePath"],
                "action": "replace-after-request-before-publication",
            },
            {
                "name": "permission-denied",
                "fixture": files[8]["relativePath"],
                "action": "remove-read-permission-in-platform-harness",
            },
        ],
    }
    manifest_path = output / "corpus-manifest.json"
    manifest_path.write_text(json.dumps(manifest, ensure_ascii=False, indent=2) + "\n", encoding="utf-8")
    os.utime(manifest_path, ns=(FIXED_MTIME_NS, FIXED_MTIME_NS))
    return manifest


def main() -> None:
    arguments = parse_arguments()
    count = arguments.count if arguments.count is not None else PROFILE_COUNTS[arguments.profile]
    if count < MINIMUM_COUNT:
        raise ValueError(f"count must be at least {MINIMUM_COUNT}")
    spec = CorpusSpec(profile=arguments.profile, count=count, seed=arguments.seed)
    manifest = generate(spec, arguments.output.resolve())
    print(
        f"Generated {manifest['fileCount']} synthetic files for {manifest['profile']} "
        f"({manifest['totalBytes']} bytes)."
    )


if __name__ == "__main__":
    main()
