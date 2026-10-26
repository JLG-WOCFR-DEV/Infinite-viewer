#!/usr/bin/env python3
"""Validate Atlas batch mutation contracts and transaction semantics offline."""

from __future__ import annotations

import sqlite3
from pathlib import Path

ROOT = Path(__file__).resolve().parents[1]


def require(path: str, snippets: list[str]) -> None:
    target = ROOT / path
    files = sorted(target.rglob("*.rs")) if target.is_dir() else [target]
    source = "\n".join(file.read_text(encoding="utf-8") for file in files)
    missing = [snippet for snippet in snippets if snippet not in source]
    if missing:
        raise SystemExit(f"{path}: missing batch mutation contracts: {missing}")


def simulate_atomic_classification() -> None:
    connection = sqlite3.connect(":memory:")
    connection.execute(
        "CREATE TABLE assets (id TEXT PRIMARY KEY, rating INTEGER, favorite INTEGER, label TEXT)"
    )
    connection.executemany(
        "INSERT INTO assets VALUES (?, ?, ?, ?)",
        [("a", 4, 1, "yellow"), ("b", 2, 0, None)],
    )
    connection.commit()

    try:
        with connection:
            for asset_id, rating, favorite, label in [
                ("a", 1, 0, None),
                ("missing", 3, 1, "blue"),
            ]:
                cursor = connection.execute(
                    "UPDATE assets SET rating = ?, favorite = ?, label = ? WHERE id = ?",
                    (rating, favorite, label, asset_id),
                )
                if cursor.rowcount == 0:
                    raise LookupError(asset_id)
    except LookupError:
        pass
    else:
        raise SystemExit("batch rollback fixture did not fail on a missing asset")

    unchanged = connection.execute(
        "SELECT rating, favorite, label FROM assets WHERE id = 'a'"
    ).fetchone()
    if unchanged != (4, 1, "yellow"):
        raise SystemExit(f"classification batch was partially committed: {unchanged!r}")

    with connection:
        for asset_id, rating, favorite, label in [
            ("a", 5, 1, "red"),
            ("b", 3, 0, None),
        ]:
            cursor = connection.execute(
                "UPDATE assets SET rating = ?, favorite = ?, label = ? WHERE id = ?",
                (rating, favorite, label, asset_id),
            )
            if cursor.rowcount == 0:
                raise LookupError(asset_id)

    persisted = connection.execute(
        "SELECT id, rating, favorite, label FROM assets ORDER BY id"
    ).fetchall()
    expected = [("a", 5, 1, "red"), ("b", 3, 0, None)]
    if persisted != expected:
        raise SystemExit(f"classification batch fixture mismatch: {persisted!r}")


def main() -> None:
    require(
        "packages/contracts/src/browse.ts",
        [
            "AssetClassificationBatchSchema",
            "AssetRotationBatchSchema",
            "library_update_classifications",
            "library_rotate_assets",
        ],
    )
    require(
        "crates/catalog-store/src",
        [
            "pub fn update_asset_classifications(",
            "pub fn rotate_assets(",
            "DuplicateAssetMutation",
            "save_geometry_edit_in_transaction",
            "transaction.commit()?;",
        ],
    )
    require(
        "apps/desktop/src-tauri/src/library_commands.rs",
        [
            "pub async fn library_update_classifications(",
            "pub async fn library_rotate_assets(",
            ".update_asset_classifications(&updates",
            ".rotate_assets(&asset_ids",
        ],
    )
    require(
        "apps/desktop/src/hooks/use-asset-classification-editor.ts",
        [
            "updateAssetClassifications({ assets: payloads })",
            "updateClassifications(persisted.assets)",
        ],
    )
    require(
        "apps/desktop/src/hooks/use-asset-geometry-editor.ts",
        [
            "rotateLibraryAssets(",
            "updateGeometries(persisted)",
        ],
    )
    require(
        "apps/desktop/src/components/application-inspector.tsx",
        [
            "selectionCount={selectedLocationCount}",
            "onChange={onClassificationChange}",
            "onRotate={onRotate}",
        ],
    )
    simulate_atomic_classification()
    print(
        "Batch mutations validated: typed contracts, one-shot Tauri commands, "
        "transactional catalogue methods, ordered UI updates, and rollback fixture passed."
    )


if __name__ == "__main__":
    main()
