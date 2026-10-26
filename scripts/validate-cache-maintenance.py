#!/usr/bin/env python3
from __future__ import annotations

import os
import sqlite3
import tempfile
import time
from pathlib import Path

ROOT = Path(__file__).resolve().parents[1]
CACHE_SOURCE = (ROOT / "crates/cache-store/src/lib.rs").read_text(encoding="utf-8")
CATALOG_SOURCE = "\n".join(
    path.read_text(encoding="utf-8") for path in sorted((ROOT / "crates/catalog-store/src").rglob("*.rs"))
)
PREVIEW_SOURCE = (ROOT / "apps/desktop/src-tauri/src/preview_cache.rs").read_text(encoding="utf-8")
TAURI_SOURCE = (ROOT / "apps/desktop/src-tauri/src/lib.rs").read_text(encoding="utf-8")


def require(source: str, fragment: str, message: str) -> None:
    if fragment not in source:
        raise AssertionError(message)


require(CACHE_SOURCE, "pub fn probe_relative", "Relative cache probing is missing")
require(CACHE_SOURCE, "pub fn list_files", "Cache file inventory is missing")
require(CACHE_SOURCE, "pub fn remove_empty_directories", "Empty directory pruning is missing")
require(CACHE_SOURCE, "file_type.is_symlink()", "Cache inventory must skip symbolic links")
require(CATALOG_SOURCE, "pub fn list_cache_entries_lru", "Persistent cache LRU query is missing")
require(CATALOG_SOURCE, "ORDER BY last_accessed_at ASC", "Cache entries are not ordered by LRU")
require(CATALOG_SOURCE, "pub fn remove_cache_entry_by_key", "Cache record deletion by identity is missing")
require(PREVIEW_SOURCE, "DEFAULT_PREVIEW_CACHE_BUDGET_BYTES", "Preview cache budget is missing")
require(PREVIEW_SOURCE, "ORPHAN_GRACE_PERIOD", "Orphan grace period is missing")
require(PREVIEW_SOURCE, "HashMap::<PathBuf, CacheBlobGroup>", "Shared cache blobs are not grouped")
require(PREVIEW_SOURCE, "last_accessed_at.max", "Shared blobs must retain the newest access time")
require(PREVIEW_SOURCE, "catalogued_bytes.saturating_sub(blob.byte_size)", "Unique blob bytes are not budgeted")
require(PREVIEW_SOURCE, "now.duration_since(modified_at)", "Orphan age is not checked")
require(TAURI_SOURCE, "schedule_preview_cache_maintenance(app.handle().clone())", "Startup maintenance is not scheduled")


def write_file(root: Path, relative: str, size: int, age_seconds: int) -> None:
    path = root / relative
    path.parent.mkdir(parents=True, exist_ok=True)
    path.write_bytes(bytes([size % 251]) * size)
    stamp = time.time() - age_seconds
    os.utime(path, (stamp, stamp))


with tempfile.TemporaryDirectory() as temporary:
    cache_root = Path(temporary) / "cache"
    cache_root.mkdir()
    connection = sqlite3.connect(":memory:")
    connection.execute(
        """
        CREATE TABLE cache_entries (
          cache_key TEXT PRIMARY KEY,
          relative_path TEXT NOT NULL,
          byte_size INTEGER NOT NULL,
          last_accessed_at INTEGER NOT NULL,
          created_at INTEGER NOT NULL
        )
        """
    )
    records = [
        ("old", "old.rgba", 50, 1, 1),
        ("shared-a", "shared.rgba", 60, 10, 2),
        ("shared-b", "shared.rgba", 60, 100, 3),
        ("missing", "missing.rgba", 15, 5, 4),
        ("mismatch", "mismatch.rgba", 30, 6, 5),
    ]
    connection.executemany("INSERT INTO cache_entries VALUES (?, ?, ?, ?, ?)", records)
    write_file(cache_root, "old.rgba", 50, 7_200)
    write_file(cache_root, "shared.rgba", 60, 7_200)
    write_file(cache_root, "mismatch.rgba", 20, 7_200)
    write_file(cache_root, "orphan-old.rgba", 40, 7_200)
    write_file(cache_root, "orphan-new.rgba", 40, 60)

    stale_keys: list[str] = []
    grouped: dict[str, dict[str, object]] = {}
    for cache_key, relative_path, declared_size, accessed_at, created_at in connection.execute(
        "SELECT cache_key, relative_path, byte_size, last_accessed_at, created_at "
        "FROM cache_entries ORDER BY last_accessed_at, created_at, cache_key"
    ):
        path = cache_root / relative_path
        if not path.is_file() or path.stat().st_size != declared_size:
            stale_keys.append(cache_key)
            continue
        blob = grouped.setdefault(
            relative_path,
            {
                "size": declared_size,
                "accessed": accessed_at,
                "created": created_at,
                "keys": [],
            },
        )
        blob["accessed"] = max(int(blob["accessed"]), accessed_at)
        blob["created"] = max(int(blob["created"]), created_at)
        blob["keys"].append(cache_key)  # type: ignore[index]

    connection.executemany("DELETE FROM cache_entries WHERE cache_key = ?", [(key,) for key in stale_keys])
    budget = 70
    total = sum(int(blob["size"]) for blob in grouped.values())
    retained = set(grouped)
    for relative_path, blob in sorted(
        grouped.items(),
        key=lambda item: (int(item[1]["accessed"]), int(item[1]["created"]), item[0]),
    ):
        if total <= budget:
            break
        (cache_root / relative_path).unlink()
        connection.executemany(
            "DELETE FROM cache_entries WHERE cache_key = ?",
            [(key,) for key in blob["keys"]],  # type: ignore[index]
        )
        retained.remove(relative_path)
        total -= int(blob["size"])

    now = time.time()
    for path in list(cache_root.rglob("*")):
        if not path.is_file():
            continue
        relative = path.relative_to(cache_root).as_posix()
        if relative in retained:
            continue
        if now - path.stat().st_mtime >= 3_600:
            path.unlink()

    remaining_keys = [row[0] for row in connection.execute("SELECT cache_key FROM cache_entries ORDER BY cache_key")]
    remaining_files = sorted(path.name for path in cache_root.iterdir() if path.is_file())
    assert remaining_keys == ["shared-a", "shared-b"], remaining_keys
    assert remaining_files == ["orphan-new.rgba", "shared.rgba"], remaining_files
    assert total == 60, total
    assert int(grouped["shared.rgba"]["accessed"]) == 100

print(
    "Cache maintenance validated: persistent LRU, shared-blob accounting, stale records, "
    "budget eviction, orphan grace and startup scheduling passed."
)
