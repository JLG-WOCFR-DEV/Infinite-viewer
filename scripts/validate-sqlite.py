#!/usr/bin/env python3
"""Validate Atlas catalogue migrations and the Browse/cache query path."""

from __future__ import annotations

import sqlite3
import uuid
from pathlib import Path

ROOT = Path(__file__).resolve().parents[1]
MIGRATIONS = ROOT / "crates" / "catalog-store" / "migrations"


def apply_migrations(connection: sqlite3.Connection) -> int:
    connection.executescript(
        """
        CREATE TABLE schema_migrations (
          version INTEGER PRIMARY KEY NOT NULL,
          applied_at INTEGER NOT NULL DEFAULT (unixepoch('subsec') * 1000)
        ) STRICT;
        """
    )
    versions: list[int] = []
    paths = sorted(MIGRATIONS.glob("[0-9][0-9][0-9][0-9]_*.sql"))
    for path in paths:
        version = int(path.name.split("_", 1)[0])
        connection.executescript(path.read_text(encoding="utf-8"))
        connection.execute("INSERT INTO schema_migrations(version) VALUES (?)", (version,))
        versions.append(version)
        if version == 7:
            finalize_v7_sql_contract(connection)
        elif version == 8:
            finalize_v8_sql_contract(connection)
    assert versions == list(range(1, max(versions) + 1)), versions
    return max(versions)


def browse_geometry(connection: sqlite3.Connection, asset_id: bytes) -> tuple[int, int]:
    row = connection.execute(
        """
        SELECT assets.geometry_revision, COALESCE(geometry.quarter_turns, 0)
        FROM assets
        LEFT JOIN geometry_edits geometry ON geometry.asset_id = assets.id
        WHERE assets.id = ?
        """,
        (asset_id,),
    ).fetchone()
    assert row is not None
    return row


def browse_crop(connection: sqlite3.Connection, asset_id: bytes) -> tuple[float, float, float, float] | None:
    row = connection.execute(
        """
        SELECT crop_x, crop_y, crop_width, crop_height
        FROM geometry_edits
        WHERE asset_id = ?
        """,
        (asset_id,),
    ).fetchone()
    if row is None or row[0] is None:
        return None
    return row


def assert_v7_structure(connection: sqlite3.Connection) -> None:
    """Check v7 SQL shape only; native-key encoding belongs to Rust tests."""
    root_columns = {row[1] for row in connection.execute("PRAGMA table_info(roots)")}
    assert {
        "path_key",
        "path_display",
        "directory_file_id_key",
        "path_key_verified",
    } <= root_columns
    location_columns = {row[1] for row in connection.execute("PRAGMA table_info(asset_locations)")}
    assert {
        "location_id",
        "relative_path_key",
        "relative_path_display",
        "file_id_key",
        "path_key_verified",
    } <= location_columns
    assert connection.execute(
        "SELECT COUNT(*) FROM sqlite_master WHERE type = 'table' AND name = 'asset_locations_v6'"
    ).fetchone() == (0,)
    assert connection.execute(
        "SELECT COUNT(*) FROM sqlite_master WHERE type = 'table' AND name = 'asset_locations_v7'"
    ).fetchone() == (0,)
    indexes = {
        row[1]
        for row in connection.execute(
            "SELECT type, name FROM sqlite_master "
            "WHERE type = 'index' AND tbl_name = 'asset_locations'"
        )
    }
    assert {
        "asset_locations_path_unique",
        "asset_locations_file_id_idx",
        "asset_locations_root_seen_idx",
        "asset_locations_root_search_idx",
        "asset_locations_root_layout_idx",
        "asset_locations_root_scan_idx",
        "asset_locations_native_key_unique",
    } <= indexes


def assert_v8_structure(connection: sqlite3.Connection) -> None:
    """Check the final v8 shape; native key encoding remains Rust-owned."""
    columns = {row[1] for row in connection.execute("PRAGMA table_info(asset_locations)")}
    assert {"location_id", "relative_path_key", "relative_path_display", "file_id_key"} <= columns
    assert connection.execute(
        "SELECT COUNT(*) FROM sqlite_master WHERE type = 'table' AND name IN "
        "('asset_locations_v7', 'asset_locations_v8')"
    ).fetchone() == (0,)
    indexes = {
        row[1]
        for row in connection.execute(
            "SELECT type, name FROM sqlite_master WHERE type = 'index' AND tbl_name = 'asset_locations'"
        )
    }
    assert {
        "asset_locations_file_id_idx",
        "asset_locations_file_id_key_idx",
        "asset_locations_asset_id_idx",
        "asset_locations_root_relative_path_idx",
        "asset_locations_root_seen_idx",
        "asset_locations_root_search_idx",
        "asset_locations_root_layout_idx",
        "asset_locations_root_display_layout_idx",
        "asset_locations_root_scan_idx",
        "asset_locations_native_key_unique",
    } <= indexes
    index_uniqueness = {
        row[1]: row[2] for row in connection.execute("PRAGMA index_list(asset_locations)")
    }
    assert index_uniqueness["asset_locations_native_key_unique"] == 1
    assert all(
        unique == 0
        for name, unique in index_uniqueness.items()
        if name.startswith("asset_locations_")
        and name
        not in {
            "asset_locations_native_key_unique",
            "asset_locations_root_location_unique",
        }
    )
    expected_index_columns = {
        "asset_locations_asset_id_idx": ["asset_id"],
        "asset_locations_file_id_key_idx": ["root_id", "file_id_key"],
        "asset_locations_root_relative_path_idx": ["root_id", "relative_path"],
        "asset_locations_root_layout_idx": ["root_id", "relative_path", "asset_id"],
        "asset_locations_root_display_layout_idx": ["root_id", "relative_path_display", "location_id"],
        "asset_locations_native_key_unique": ["root_id", "relative_path_key"],
    }
    for name, expected_columns in expected_index_columns.items():
        columns = [row[2] for row in connection.execute(f"PRAGMA index_info('{name}')")]
        assert columns == expected_columns, (name, columns)
    native_index_sql = connection.execute(
        "SELECT sql FROM sqlite_master WHERE type = 'index' AND name = 'asset_locations_native_key_unique'"
    ).fetchone()[0]
    assert "WHERE relative_path_key IS NOT NULL" in native_index_sql
    assert connection.execute(
        "SELECT COUNT(*) FROM sqlite_master WHERE type = 'table' AND name = 'scan_observations'"
    ).fetchone() == (1,)
    fk_rows = [
        row
        for row in connection.execute("PRAGMA foreign_key_list(scan_observations)")
        if row[2] == "active_root_scans"
    ]
    assert {(row[3], row[4]) for row in fk_rows} == {
        ("root_id", "root_id"),
        ("scan_id", "scan_id"),
    }
    assert {row[6] for row in fk_rows} == {"CASCADE"}


def assert_v10_structure(connection: sqlite3.Connection) -> None:
    columns = {row[1] for row in connection.execute("PRAGMA table_info(cache_entries)")}
    assert {
        "source_location_id",
        "source_file_id_key",
        "source_byte_size",
        "source_modified_at",
    } <= columns
    assert connection.execute(
        "SELECT COUNT(*) FROM sqlite_master "
        "WHERE type = 'index' AND name = 'cache_entries_source_location_idx'"
    ).fetchone() == (1,)
    foreign_keys = list(connection.execute("PRAGMA foreign_key_list(cache_entries)"))
    assert any(
        row[2] == "asset_locations"
        and row[3] == "source_location_id"
        and row[4] == "location_id"
        and row[6] == "CASCADE"
        for row in foreign_keys
    )


def assert_v11_structure(connection: sqlite3.Connection) -> None:
    assert connection.execute(
        "SELECT COUNT(*) FROM sqlite_master WHERE type = 'table' "
        "AND name IN ('rename_operations', 'rename_entries')"
    ).fetchone() == (2,)
    assert connection.execute(
        "SELECT COUNT(*) FROM sqlite_master WHERE type = 'trigger' "
        "AND name IN ('rename_operations_state_transition', 'rename_entries_state_transition')"
    ).fetchone() == (2,)
    indexes = {
        row[0]
        for row in connection.execute(
            "SELECT name FROM sqlite_master WHERE type = 'index' AND name IN "
            "('rename_operations_active_root_unique', 'rename_operations_state_updated_idx', "
            "'rename_entries_state_idx', 'rename_entries_location_idx')"
        )
    }
    assert indexes == {
        "rename_operations_active_root_unique",
        "rename_operations_state_updated_idx",
        "rename_entries_state_idx",
        "rename_entries_location_idx",
    }
    foreign_keys = list(connection.execute("PRAGMA foreign_key_list(rename_entries)"))
    assert any(
        row[2] == "rename_operations"
        and row[3] == "operation_id"
        and row[4] == "operation_id"
        and row[6] == "CASCADE"
        for row in foreign_keys
    )


def assert_v12_structure(connection: sqlite3.Connection) -> None:
    columns = {row[1] for row in connection.execute("PRAGMA table_info(rename_operations)")}
    assert {"operation_kind", "parent_operation_id"} <= columns
    indexes = {
        row[0]
        for row in connection.execute(
            "SELECT name FROM sqlite_master WHERE type = 'index' AND name IN "
            "('rename_operations_parent_idx', 'rename_operations_live_undo_parent_unique')"
        )
    }
    assert indexes == {
        "rename_operations_parent_idx",
        "rename_operations_live_undo_parent_unique",
    }
    triggers = {
        row[0]
        for row in connection.execute(
            "SELECT name FROM sqlite_master WHERE type = 'trigger' AND name IN "
            "('rename_operations_legacy_insert_forbidden', "
            "'rename_operations_provenance_immutable')"
        )
    }
    assert triggers == {
        "rename_operations_legacy_insert_forbidden",
        "rename_operations_provenance_immutable",
    }
    foreign_keys = list(connection.execute("PRAGMA foreign_key_list(rename_operations)"))
    assert any(
        row[2] == "rename_operations"
        and row[3] == "parent_operation_id"
        and row[4] == "operation_id"
        and row[6] == "RESTRICT"
        for row in foreign_keys
    )


def assert_v13_structure(connection: sqlite3.Connection) -> None:
    location_columns = {row[1] for row in connection.execute("PRAGMA table_info(asset_locations)")}
    observation_columns = {
        row[1] for row in connection.execute("PRAGMA table_info(scan_observations)")
    }
    scan_state_columns = {row[1] for row in connection.execute("PRAGMA table_info(root_scan_state)")}
    assert {"modified_at_seconds", "modified_at_nanoseconds"} <= location_columns
    assert {"modified_at_seconds", "modified_at_nanoseconds"} <= observation_columns
    assert "last_completed_scan_id" in scan_state_columns


def assert_v14_structure(connection: sqlite3.Connection) -> None:
    columns = {row[1] for row in connection.execute("PRAGMA table_info(file_type_detections)")}
    assert {
        "location_id",
        "root_id",
        "relative_path_key",
        "claimed_extension",
        "file_id_key",
        "modified_at_seconds",
        "modified_at_nanoseconds",
        "detector_id",
        "adapter_version",
        "model_version",
        "detector_mode",
        "decision",
        "extension_assessment",
    } <= columns
    indexes = {
        row[0]
        for row in connection.execute(
            "SELECT name FROM sqlite_master WHERE type = 'index' AND name IN "
            "('asset_locations_root_location_unique', "
            "'file_type_detections_root_location_idx', "
            "'file_type_detections_root_descriptor_idx')"
        )
    }
    assert indexes == {
        "asset_locations_root_location_unique",
        "file_type_detections_root_location_idx",
        "file_type_detections_root_descriptor_idx",
    }
    foreign_keys = list(connection.execute("PRAGMA foreign_key_list(file_type_detections)"))
    assert {(row[3], row[4], row[6]) for row in foreign_keys} == {
        ("root_id", "root_id", "CASCADE"),
        ("location_id", "location_id", "CASCADE"),
    }


def assert_v15_structure(connection: sqlite3.Connection) -> None:
    board_columns = {row[1] for row in connection.execute("PRAGMA table_info(boards)")}
    node_columns = {row[1] for row in connection.execute("PRAGMA table_info(board_nodes)")}
    assert {"root_id", "is_default"} <= board_columns
    assert "location_id" in node_columns
    indexes = {
        row[0]
        for row in connection.execute(
            "SELECT name FROM sqlite_master WHERE type = 'index' AND name IN "
            "('boards_default_root_idx', 'boards_root_idx', 'board_nodes_location_idx')"
        )
    }
    assert indexes == {
        "boards_default_root_idx",
        "boards_root_idx",
        "board_nodes_location_idx",
    }
    assert any(
        row[2] == "asset_locations"
        and row[3] == "location_id"
        and row[4] == "location_id"
        and row[6] == "CASCADE"
        for row in connection.execute("PRAGMA foreign_key_list(board_nodes)")
    )


def assert_v16_structure(connection: sqlite3.Connection) -> None:
    root_columns = {row[1]: row for row in connection.execute("PRAGMA table_info(roots)")}
    scan_columns = {row[1]: row for row in connection.execute("PRAGMA table_info(active_root_scans)")}
    state_columns = {row[1]: row for row in connection.execute("PRAGMA table_info(root_scan_state)")}
    assert "preferred_scan_depth" in root_columns
    assert "scan_depth" in scan_columns
    assert "last_scan_depth" in state_columns
    assert root_columns["preferred_scan_depth"][3] == 1
    assert scan_columns["scan_depth"][3] == 1
    assert "direct" in (root_columns["preferred_scan_depth"][4] or "")
    assert "recursive" in (scan_columns["scan_depth"][4] or "")
    assert state_columns["last_scan_depth"][3] == 0


def finalize_v8_sql_contract(connection: sqlite3.Connection) -> None:
    """Emulate the Rust v8 copy/swap and exact production index set."""
    connection.execute(
        """INSERT INTO asset_locations_v8(
          location_id, asset_id, root_id, relative_path, relative_path_key, relative_path_display,
          file_id, file_id_key, path_key_verified, byte_size, modified_at, last_seen_at,
          asset_id_search, last_seen_scan_id
        ) SELECT location_id, asset_id, root_id, relative_path, relative_path_key, relative_path_display,
          file_id, file_id_key, path_key_verified, byte_size, modified_at, last_seen_at,
          asset_id_search, last_seen_scan_id FROM asset_locations_v7"""
    )
    connection.executescript(
        """
        DROP TABLE asset_locations_v7;
        ALTER TABLE asset_locations_v8 RENAME TO asset_locations;
        CREATE INDEX asset_locations_file_id_idx ON asset_locations(root_id, file_id)
          WHERE file_id IS NOT NULL;
        CREATE INDEX asset_locations_file_id_key_idx ON asset_locations(root_id, file_id_key)
          WHERE file_id_key IS NOT NULL;
        CREATE INDEX asset_locations_root_relative_path_idx ON asset_locations(root_id, relative_path);
        CREATE INDEX asset_locations_root_seen_idx ON asset_locations(root_id, last_seen_at);
        CREATE INDEX asset_locations_root_search_idx ON asset_locations(root_id, asset_id_search);
        CREATE INDEX asset_locations_root_layout_idx
          ON asset_locations(root_id, relative_path COLLATE NOCASE, asset_id);
        CREATE INDEX asset_locations_root_display_layout_idx
          ON asset_locations(root_id, relative_path_display COLLATE NOCASE, location_id);
        CREATE INDEX asset_locations_root_scan_idx ON asset_locations(root_id, last_seen_scan_id);
        CREATE UNIQUE INDEX asset_locations_native_key_unique
          ON asset_locations(root_id, relative_path_key) WHERE relative_path_key IS NOT NULL;
        CREATE UNIQUE INDEX roots_native_path_key_unique ON roots(path_key) WHERE path_key IS NOT NULL;
        CREATE INDEX scan_observations_scan_file_id_key_idx
          ON scan_observations(scan_id, file_id_key) WHERE file_id_key IS NOT NULL;
        """
    )


def finalize_v7_sql_contract(connection: sqlite3.Connection) -> None:
    """Emulate the Rust swap using the v7 SQL phase-1 table, without encoding paths."""
    connection.executescript(
        """
        DROP TABLE asset_locations_v6;
        ALTER TABLE asset_locations_v7 RENAME TO asset_locations;
        CREATE UNIQUE INDEX asset_locations_path_unique
          ON asset_locations(root_id, relative_path);
        CREATE INDEX asset_locations_file_id_idx
          ON asset_locations(root_id, file_id)
          WHERE file_id IS NOT NULL;
        CREATE INDEX asset_locations_root_seen_idx
          ON asset_locations(root_id, last_seen_at);
        CREATE INDEX asset_locations_root_search_idx
          ON asset_locations(root_id, asset_id_search);
        CREATE INDEX asset_locations_root_layout_idx
          ON asset_locations(root_id, relative_path COLLATE NOCASE, asset_id);
        CREATE INDEX asset_locations_root_scan_idx
          ON asset_locations(root_id, last_seen_scan_id);
        CREATE UNIQUE INDEX asset_locations_native_key_unique
          ON asset_locations(root_id, relative_path_key)
          WHERE relative_path_key IS NOT NULL;
        """
    )


def selected_preview(connection: sqlite3.Connection, asset_id: bytes) -> str | None:
    row = connection.execute(
        """
        SELECT (
          SELECT cache.relative_path
          FROM cache_entries cache
          WHERE cache.asset_id = assets.id
            AND cache.representation = 'preview'
            AND cache.geometry_revision = assets.geometry_revision
            AND cache.source_location_id = locations.location_id
            AND cache.source_file_id_key IS locations.file_id_key
            AND cache.source_byte_size = locations.byte_size
            AND cache.source_modified_at = locations.modified_at
          ORDER BY ABS(cache.lod - 160), cache.created_at DESC
          LIMIT 1
        )
        FROM assets
        JOIN asset_locations locations ON locations.asset_id = assets.id
        WHERE assets.id = ?
        """,
        (asset_id,),
    ).fetchone()
    return None if row is None else row[0]


def main() -> None:
    connection = sqlite3.connect(":memory:")
    connection.execute("PRAGMA foreign_keys = ON")
    latest_version = apply_migrations(connection)
    assert latest_version == 16, latest_version
    assert_v8_structure(connection)
    assert_v10_structure(connection)
    assert_v11_structure(connection)
    assert_v12_structure(connection)
    assert_v13_structure(connection)
    assert_v14_structure(connection)
    assert_v15_structure(connection)
    assert_v16_structure(connection)

    root_id = uuid.uuid4().bytes
    asset_id = uuid.uuid4().bytes
    location_id = uuid.uuid4().bytes
    connection.execute(
        "INSERT INTO roots(id, path, volume_id, created_at) VALUES (?, ?, ?, ?)",
        (root_id, "/library", "volume-1", 1),
    )
    assert connection.execute(
        "SELECT preferred_scan_depth FROM roots WHERE id = ?",
        (root_id,),
    ).fetchone() == ("direct",)
    try:
        connection.execute(
            "UPDATE roots SET preferred_scan_depth = 'nested' WHERE id = ?",
            (root_id,),
        )
    except sqlite3.IntegrityError:
        pass
    else:
        raise AssertionError("v16 accepted an invalid preferred_scan_depth")
    connection.execute(
        """
        INSERT INTO assets(
          id, content_hash, media_type, width, height, rating, favorite,
          missing, geometry_revision, created_at, updated_at
        ) VALUES (?, ?, ?, ?, ?, ?, ?, ?, ?, ?, ?)
        """,
        (asset_id, "blake3:smoke", "image/jpeg", 6000, 4000, 4, 1, 0, 0, 1, 1),
    )
    connection.execute(
        """
        INSERT INTO asset_locations(
          location_id, asset_id, root_id, relative_path, relative_path_key,
          relative_path_display, file_id, file_id_key, path_key_verified,
          byte_size, modified_at, modified_at_seconds, modified_at_nanoseconds,
          last_seen_at, asset_id_search
        ) VALUES (?, ?, ?, ?, ?, ?, ?, ?, ?, ?, ?, ?, ?, ?, ?)
        """,
        (
            location_id,
            asset_id,
            root_id,
            "Bretagne/cote.jpg",
            b"fixture-native-relative-key",
            "Bretagne/cote.jpg",
            "file-1",
            b"fixture-file-id-key",
            1,
            12_000,
            2,
            2,
            123_456_789,
            3,
            str(uuid.UUID(bytes=asset_id)),
        ),
    )
    connection.execute(
        """
        INSERT INTO root_scan_state(
          root_id, last_scan_started_at, last_scan_completed_at, discovered_count, issue_count,
          last_completed_scan_id
        ) VALUES (?, ?, ?, ?, ?, ?)
        """,
        (root_id, 10, 20, 1, 0, uuid.uuid4().bytes),
    )
    scan_id = uuid.uuid4().bytes
    connection.execute(
        """INSERT INTO active_root_scans(
          root_id, scan_id, started_at, lease_expires_at, processed_count,
          total_count, discovered_count, issue_count
        ) VALUES (?, ?, 10, 100, 0, 1, 0, 0)""",
        (root_id, scan_id),
    )
    connection.execute(
        """INSERT INTO scan_observations(
          root_id, scan_id, relative_path_key, relative_path_display,
          file_id_key, byte_size, modified_at, modified_at_seconds, modified_at_nanoseconds
        ) VALUES (?, ?, ?, ?, ?, ?, ?, ?, ?)""",
        (
            root_id,
            scan_id,
            b"staged-relative-key",
            "Bretagne/staged.jpg",
            b"staged-file-key",
            100,
            11,
            11,
            987_654_321,
        ),
    )
    try:
        connection.execute(
            """INSERT INTO scan_observations(
              root_id, scan_id, relative_path_key, relative_path_display,
              file_id_key, byte_size, modified_at, media_type, width, height
            ) VALUES (?, ?, ?, ?, NULL, 100, 11, 'image/jpeg', NULL, NULL)""",
            (root_id, scan_id, b"invalid-decode-key", "Bretagne/invalid.jpg"),
        )
    except sqlite3.IntegrityError:
        pass
    else:
        raise AssertionError("v8 accepted an incoherent partially decoded observation")
    assert connection.execute("SELECT COUNT(*) FROM scan_observations").fetchone() == (1,)
    connection.execute("DELETE FROM active_root_scans WHERE scan_id = ?", (scan_id,))
    assert connection.execute("SELECT COUNT(*) FROM scan_observations").fetchone() == (0,)
    connection.execute(
        """
        INSERT INTO geometry_edits(
          asset_id, quarter_turns, flip_horizontal, flip_vertical,
          straighten_degrees, crop_x, crop_y, crop_width, crop_height,
          revision, updated_at
        ) VALUES (?, ?, ?, ?, ?, ?, ?, ?, ?, ?, ?)
        """,
        (asset_id, 1, 0, 0, -1.25, 0.1, 0.2, 0.7, 0.6, 3, 42),
    )
    search_id = str(uuid.UUID(bytes=asset_id))
    connection.execute(
        "INSERT INTO asset_search(asset_id, file_name, path, tags, metadata) VALUES (?, ?, ?, ?, ?)",
        (search_id, "cote.jpg", "Bretagne/cote.jpg", "Bretagne mer", "Nikon 50mm"),
    )

    for key, lod, path, created_at in (
        ("asset:preview:640", 640, "aa/bb/large.rgba", 10),
        ("asset:preview:160", 160, "aa/bb/browse.rgba", 20),
    ):
        connection.execute(
            """
            INSERT INTO cache_entries(
              cache_key, asset_id, representation, lod, geometry_revision, color_space,
              relative_path, byte_size, source_location_id, source_file_id_key,
              source_byte_size, source_modified_at, last_accessed_at, created_at
            ) VALUES (?, ?, 'preview', ?, 0, 'srgb', ?, ?, ?, ?, 12000, 2, ?, ?)
            """,
            (
                key,
                asset_id,
                lod,
                path,
                1024,
                location_id,
                b"fixture-file-id-key",
                created_at,
                created_at,
            ),
        )

    result = connection.execute(
        """
        SELECT asset_id FROM asset_search
        WHERE asset_search MATCH ?
        ORDER BY bm25(asset_search)
        LIMIT ?
        """,
        ("Bretagne", 10),
    ).fetchall()
    assert result == [(search_id,)], result
    assert selected_preview(connection, asset_id) == "aa/bb/browse.rgba"

    connection.execute("UPDATE assets SET geometry_revision = 1 WHERE id = ?", (asset_id,))
    assert selected_preview(connection, asset_id) is None
    connection.execute(
        """
        INSERT INTO cache_entries(
          cache_key, asset_id, representation, lod, geometry_revision, color_space,
          relative_path, byte_size, source_location_id, source_file_id_key,
          source_byte_size, source_modified_at, last_accessed_at, created_at
        ) VALUES (?, ?, 'preview', 320, 1, 'srgb', ?, 2048, ?, ?, 12000, 2, 30, 30)
        """,
        (
            "asset:preview:g1",
            asset_id,
            "cc/dd/current.rgba",
            location_id,
            b"fixture-file-id-key",
        ),
    )
    assert selected_preview(connection, asset_id) == "cc/dd/current.rgba"

    connection.execute(
        "UPDATE geometry_edits SET quarter_turns = 1, revision = 2, updated_at = 40 WHERE asset_id = ?",
        (asset_id,),
    )
    connection.execute(
        "UPDATE assets SET geometry_revision = 2, updated_at = 40 WHERE id = ?",
        (asset_id,),
    )
    assert browse_geometry(connection, asset_id) == (2, 1)
    assert selected_preview(connection, asset_id) is None

    connection.execute(
        """
        UPDATE geometry_edits
        SET crop_x = ?, crop_y = ?, crop_width = ?, crop_height = ?, revision = 3, updated_at = 45
        WHERE asset_id = ?
        """,
        (0.0, 1.0 / 6.0, 1.0, 2.0 / 3.0, asset_id),
    )
    connection.execute(
        "UPDATE assets SET geometry_revision = 3, updated_at = 45 WHERE id = ?",
        (asset_id,),
    )
    assert browse_geometry(connection, asset_id) == (3, 1)
    crop = browse_crop(connection, asset_id)
    assert crop is not None
    assert tuple(round(value, 6) for value in crop) == (0.0, 0.166667, 1.0, 0.666667)
    assert selected_preview(connection, asset_id) is None

    connection.execute(
        """
        UPDATE geometry_edits
        SET crop_x = NULL, crop_y = NULL, crop_width = NULL, crop_height = NULL,
            revision = 4, updated_at = 47
        WHERE asset_id = ?
        """,
        (asset_id,),
    )
    connection.execute(
        "UPDATE assets SET geometry_revision = 4, updated_at = 47 WHERE id = ?",
        (asset_id,),
    )
    assert browse_geometry(connection, asset_id) == (4, 1)
    assert browse_crop(connection, asset_id) is None

    connection.execute(
        "UPDATE assets SET rating = ?, favorite = ?, label = ?, updated_at = ? WHERE id = ?",
        (5, 1, "yellow", 50, asset_id),
    )
    classification = connection.execute(
        "SELECT rating, favorite, label, updated_at FROM assets WHERE id = ?",
        (asset_id,),
    ).fetchone()
    assert classification == (5, 1, "yellow", 50), classification

    assert connection.execute("SELECT COUNT(*) FROM assets").fetchone() == (1,)
    assert connection.execute("SELECT discovered_count FROM root_scan_state").fetchone() == (1,)
    assert connection.execute("SELECT MAX(version) FROM schema_migrations").fetchone() == (
        latest_version,
    )
    assert connection.execute("SELECT COUNT(*) FROM asset_locations").fetchone() == (1,)
    assert latest_version == 16, latest_version
    operation_id = uuid.uuid4().bytes
    connection.execute(
        """INSERT INTO rename_operations(
          operation_id, root_id, operation_kind, plan_hash, analysis_hash, state,
          entry_count, revision, created_at_ms, updated_at_ms
        ) VALUES (?, ?, 'forward', ?, ?, 'prepared', 1, 0, 10, 10)""",
        (operation_id, root_id, bytes(32), bytes([1]) * 32),
    )
    connection.execute(
        """INSERT INTO rename_entries(
          operation_id, entry_index, publish_order, asset_id, location_id,
          source_path_key, target_path_key, staging_path_key, source_file_id_key,
          source_byte_size, source_modified_at_seconds, source_modified_at_nanoseconds,
          transition_kind, state, updated_at_ms
        ) VALUES (?, 0, 0, ?, ?, ?, ?, ?, ?, 12000, 2, 3, 'rename', 'planned', 10)""",
        (
            operation_id,
            asset_id,
            location_id,
            b"source",
            b"target",
            b"staging",
            b"file-id",
        ),
    )
    try:
        connection.execute(
            "UPDATE rename_operations SET state = 'completed' WHERE operation_id = ?",
            (operation_id,),
        )
    except sqlite3.IntegrityError:
        pass
    else:
        raise AssertionError("v12 accepted an invalid prepared-to-completed transition")
    connection.execute(
        "UPDATE rename_entries SET state = 'cancelled' WHERE operation_id = ?",
        (operation_id,),
    )
    connection.execute(
        "UPDATE rename_operations SET state = 'cancelled' WHERE operation_id = ?",
        (operation_id,),
    )
    assert connection.execute("PRAGMA foreign_key_check").fetchone() is None
    assert connection.execute("PRAGMA quick_check").fetchone() == ("ok",)

    fts5 = connection.execute("SELECT sqlite_compileoption_used('ENABLE_FTS5')").fetchone()[0]
    print(
        f"SQLite catalogue validated: schema={latest_version}, SQLite {sqlite3.sqlite_version}, "
        f"FTS5={'yes' if fts5 else 'runtime-available'}, browse-cache=ok, v16-structure=ok, "
        "rotation=ok, crop=ok, foreign-key-check=ok, quick_check=ok."
    )


if __name__ == "__main__":
    main()
