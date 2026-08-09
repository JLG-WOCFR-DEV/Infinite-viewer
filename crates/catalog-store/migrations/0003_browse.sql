CREATE TABLE IF NOT EXISTS root_scan_state (
  root_id BLOB PRIMARY KEY NOT NULL REFERENCES roots(id) ON DELETE CASCADE,
  last_scan_started_at INTEGER NOT NULL,
  last_scan_completed_at INTEGER NOT NULL,
  discovered_count INTEGER NOT NULL CHECK(discovered_count >= 0),
  issue_count INTEGER NOT NULL CHECK(issue_count >= 0)
) STRICT;

CREATE INDEX IF NOT EXISTS asset_locations_root_seen_idx
  ON asset_locations(root_id, last_seen_at);
