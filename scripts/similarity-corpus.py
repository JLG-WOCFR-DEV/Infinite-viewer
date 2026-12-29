#!/usr/bin/env python3
"""Corpus R7 of the similarity bench (roadmap v2, jalon S): openly licensed photos, downloaded outside the repository.

    python3 scripts/similarity-corpus.py fetch --root <corpus>/R7      # download, extract, write the manifest
    python3 scripts/similarity-corpus.py verify --root <corpus>/R7     # every file against the manifest's SHA-256

The selection is deterministic: the same sources give the same files. Downloads resume after an interruption, and a
file only takes its final name once complete. `fetch` writes `tests/similarity-corpus/manifest.tsv`, which holds
public URLs and hashes, never a local path. HPatches' PPM files become PNG, without loss, because the app reads PNG.

Groups of the `hdrplus` rows are NOT known here: the time between two photos does not say they show the same subject.
They come from `tests/similarity-corpus/hdrplus-groups.tsv`, annotated by eye.
"""

from __future__ import annotations

import concurrent.futures
import datetime
import hashlib
import json
import re
import struct
import sys
import time
import urllib.parse
import urllib.request
import zipfile
import zlib
from pathlib import Path

REPOSITORY = Path(__file__).resolve().parents[1]
MANIFEST = REPOSITORY / "tests" / "similarity-corpus" / "manifest.tsv"
COLUMNS = ("id", "file", "source", "role", "group", "unit", "captured_at_ms", "licence", "sha256", "url")

BUCKET = "https://storage.googleapis.com/hdrplusdata/"
LISTING = "https://storage.googleapis.com/storage/v1/b/hdrplusdata/o?"
RESULTS = "20171106/results_20171023/"
MIT = "https://data.csail.mit.edu/multilum/multi_illumination_test_mip2_jpg.zip"
HPATCHES = "https://huggingface.co/datasets/vbalnt/hpatches/resolve/main/hpatches-sequences-release.zip"
HPATCHES_REFERENCES = "https://raw.githubusercontent.com/hpatches/hpatches-dataset/master/references.txt"

SERIES_GAP_S = 60
SERIES_MIN = 3
# An isolated photo has no neighbour from the same camera within this time, so it is unlikely to share a subject.
ISOLATED_GAP_S = 600
ISOLATED_COUNT = 300
MIT_LIGHTS = (0, 6, 12, 18, 24)


def burst_time(name: str) -> tuple[str, int] | None:
    """The camera prefix and the capture time, in Unix milliseconds, of an HDR+ burst name. The name has no time zone:
    only differences between photos of one camera mean anything."""
    match = re.fullmatch(r"(\w{4})_(\d{8})_(\d{6})_(\d{3})", name)
    if match is None:
        return None
    moment = datetime.datetime.strptime(match[2] + match[3], "%Y%m%d%H%M%S").replace(tzinfo=datetime.timezone.utc)
    return match[1], int(moment.timestamp()) * 1000 + int(match[4])


def select_bursts(names: list[str]) -> tuple[list[list[str]], list[str]]:
    """The series (at least SERIES_MIN photos, SERIES_GAP_S apart at most) and the isolated photos."""
    cameras: dict[str, list[tuple[int, str]]] = {}
    for name in names:
        parsed = burst_time(name)
        if parsed:
            cameras.setdefault(parsed[0], []).append((parsed[1], name))
    series, isolated = [], []
    for photos in cameras.values():
        photos.sort()
        run = [photos[0]]
        for photo in photos[1:]:
            if photo[0] - run[-1][0] <= SERIES_GAP_S * 1000:
                run.append(photo)
            else:
                series.append(run)
                run = [photo]
        series.append(run)
        for index, (moment, name) in enumerate(photos):
            near = [photos[i][0] for i in (index - 1, index + 1) if 0 <= i < len(photos)]
            if all(abs(moment - other) > ISOLATED_GAP_S * 1000 for other in near):
                isolated.append(name)
    kept = sorted([name for _, name in run] for run in series if len(run) >= SERIES_MIN)
    isolated.sort(key=lambda name: hashlib.sha256(name.encode()).hexdigest())
    return kept, sorted(isolated[:ISOLATED_COUNT])


def list_bursts() -> list[str]:
    names, token = [], None
    while True:
        query = {"prefix": RESULTS, "maxResults": 1000, "fields": "nextPageToken,items(name)"}
        if token:
            query["pageToken"] = token
        with urllib.request.urlopen(LISTING + urllib.parse.urlencode(query), timeout=60) as response:
            page = json.load(response)
        names += [i["name"].split("/")[-2] for i in page.get("items", []) if i["name"].endswith("/final.jpg")]
        token = page.get("nextPageToken")
        if not token:
            return names


def download(url: str, target: Path) -> None:
    """Resumes a `.part` file; the final name appears only on a complete download."""
    if target.exists():
        return
    target.parent.mkdir(parents=True, exist_ok=True)
    part = target.with_name(target.name + ".part")
    for attempt in range(6):
        have = part.stat().st_size if part.exists() else 0
        request = urllib.request.Request(url, headers={"Range": f"bytes={have}-"} if have else {})
        try:
            with urllib.request.urlopen(request, timeout=60) as response:
                resumed = response.status == 206
                total = int(response.headers["Content-Length"]) + (have if resumed else 0)
                with part.open("ab" if resumed else "wb") as output:
                    while chunk := response.read(1 << 20):
                        output.write(chunk)
            if part.stat().st_size == total:
                part.rename(target)
                return
        except OSError as error:
            print(f"retry {attempt + 1}: {target.name}: {error}", flush=True)
            time.sleep(2**attempt)
    raise SystemExit(f"download failed: {url}")


def ppm_to_png(data: bytes) -> bytes:
    """An 8-bit binary PPM (P6) as an RGB PNG with the same samples."""
    header = re.match(rb"P6\s+(?:#[^\n]*\n\s*)*(\d+)\s+(?:#[^\n]*\n\s*)*(\d+)\s+(?:#[^\n]*\n\s*)*255\s", data)
    if header is None:
        raise ValueError("not an 8-bit P6 file")
    width, height, start = int(header[1]), int(header[2]), header.end()
    stride = width * 3
    if len(data) - start < stride * height:
        raise ValueError("truncated PPM")
    rows = b"".join(b"\0" + data[start + y * stride : start + (y + 1) * stride] for y in range(height))

    def chunk(kind: bytes, body: bytes) -> bytes:
        return struct.pack(">I", len(body)) + kind + body + struct.pack(">I", zlib.crc32(kind + body))

    return (b"\x89PNG\r\n\x1a\n" + chunk(b"IHDR", struct.pack(">IIBBBBB", width, height, 8, 2, 0, 0, 0))
            + chunk(b"IDAT", zlib.compress(rows, 6)) + chunk(b"IEND", b""))


def own_sequences(references: str) -> list[str]:
    """The viewpoint sequences HPatches introduced itself: `[]` in its reference list. The others are borrowed."""
    return sorted(re.findall(r"^(v_\w+)\s*-\s*\[\]\s*$", references, re.MULTILINE))


def store(root: Path, name: str, data: bytes) -> None:
    target = root / name
    if not target.exists():
        target.parent.mkdir(parents=True, exist_ok=True)
        part = target.with_name(target.name + ".part")
        part.write_bytes(data)
        part.rename(target)


def fetch(root: Path) -> None:
    rows = []
    series, isolated = select_bursts(list_bursts())
    print(f"hdrplus: {len(series)} series, {sum(map(len, series))} photos, {len(isolated)} isolated", flush=True)
    jobs = []
    for role, names in (("series", [n for run in series for n in run]), ("isolated", isolated)):
        for name in names:
            camera, moment = burst_time(name) or ("", 0)
            file, url = f"hdrplus/{name}.jpg", f"{BUCKET}{RESULTS}{name}/final.jpg"
            jobs.append((url, root / file))
            rows.append([f"hdrplus-{name}", file, "hdrplus", role, "", camera, str(moment), "CC-BY-SA-4.0", "", url])
    archives = root / "archives"
    jobs += [(MIT, archives / "mit-test-mip2.zip"), (HPATCHES, archives / "hpatches-sequences.zip"),
             (HPATCHES_REFERENCES, archives / "hpatches-references.txt")]
    with concurrent.futures.ThreadPoolExecutor(8) as pool:
        for done, _ in enumerate(pool.map(lambda job: download(*job), jobs), 1):
            if done % 100 == 0 or done == len(jobs):
                print(f"downloaded {done}/{len(jobs)}", flush=True)

    with zipfile.ZipFile(archives / "mit-test-mip2.zip") as archive:
        members = set(archive.namelist())
        scenes = sorted({name.split("/")[0] for name in members if name.endswith("/dir_0_mip2.jpg")})
        for scene in scenes:
            # `everett_kitchen17` and `everett_kitchen18` are the same place: they stay in the same half.
            place = re.sub(r"\d+$", "", scene)
            for light in MIT_LIGHTS:
                member, file = f"{scene}/dir_{light}_mip2.jpg", f"mit/{scene}-{light:02}.jpg"
                store(root, file, archive.read(member))
                rows.append([f"mit-{scene}-{light:02}", file, "mit", "light", scene, place, "", "CC-BY-4.0", "",
                             f"{MIT}#{member}"])
    sequences = own_sequences((archives / "hpatches-references.txt").read_text(encoding="utf-8"))
    with zipfile.ZipFile(archives / "hpatches-sequences.zip") as archive:
        for sequence in sequences:
            for index in range(1, 7):
                member = f"hpatches-sequences-release/{sequence}/{index}.ppm"
                file = f"hpatches/{sequence}-{index}.png"
                store(root, file, ppm_to_png(archive.read(member)))
                rows.append([f"hpatches-{sequence}-{index}", file, "hpatches", "angle", sequence, sequence, "",
                             "MIT (repository; photos not mentioned)", "", f"{HPATCHES}#{member}"])
    print(f"mit: {len(scenes)} scenes; hpatches: {len(sequences)} sequences", flush=True)
    for row in rows:
        row[8] = hashlib.sha256((root / row[1]).read_bytes()).hexdigest()
    MANIFEST.parent.mkdir(parents=True, exist_ok=True)
    MANIFEST.write_text("\n".join("\t".join(row) for row in [list(COLUMNS), *rows]) + "\n", encoding="utf-8")
    print(f"manifest: {len(rows)} photos, {sum((root / row[1]).stat().st_size for row in rows) / 1e9:.2f} GB")


def verify(root: Path) -> int:
    lines = MANIFEST.read_text(encoding="utf-8").splitlines()[1:]
    wrong = 0
    for line in lines:
        row = dict(zip(COLUMNS, line.split("\t")))
        path = root / row["file"]
        if not path.is_file() or hashlib.sha256(path.read_bytes()).hexdigest() != row["sha256"]:
            wrong += 1
            print(f"FAIL {row['id']}")
    print(f"{len(lines) - wrong}/{len(lines)} files match the manifest")
    return 1 if wrong else 0


def main(arguments: list[str]) -> int:
    if len(arguments) != 3 or arguments[0] not in ("fetch", "verify") or arguments[1] != "--root":
        print(__doc__)
        return 2
    root = Path(arguments[2])
    if arguments[0] == "verify":
        return verify(root)
    fetch(root)
    return 0


if __name__ == "__main__":
    raise SystemExit(main(sys.argv[1:]))
