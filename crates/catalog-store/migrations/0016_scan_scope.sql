ALTER TABLE active_root_scans
  ADD COLUMN scan_depth TEXT NOT NULL DEFAULT 'recursive'
  CHECK(scan_depth IN ('direct', 'recursive'));

ALTER TABLE roots
  ADD COLUMN preferred_scan_depth TEXT NOT NULL DEFAULT 'direct'
  CHECK(preferred_scan_depth IN ('direct', 'recursive'));

ALTER TABLE root_scan_state
  ADD COLUMN last_scan_depth TEXT
  CHECK(last_scan_depth IS NULL OR last_scan_depth IN ('direct', 'recursive'));
