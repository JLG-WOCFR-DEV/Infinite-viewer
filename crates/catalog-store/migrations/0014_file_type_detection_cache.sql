CREATE UNIQUE INDEX asset_locations_root_location_unique
  ON asset_locations(root_id, location_id);

CREATE TABLE file_type_detections (
  location_id BLOB PRIMARY KEY NOT NULL CHECK(length(location_id) = 16),
  root_id BLOB NOT NULL CHECK(length(root_id) = 16),
  relative_path_key BLOB NOT NULL
    CHECK(length(relative_path_key) BETWEEN 13 AND 131084)
    CHECK(substr(relative_path_key, 1, 4) = X'4956504B')
    CHECK(substr(relative_path_key, 7, 1) = X'02'),
  claimed_extension TEXT
    CHECK(claimed_extension IS NULL OR (
      length(claimed_extension) BETWEEN 1 AND 32
      AND claimed_extension NOT GLOB '*[^a-z0-9+_-]*'
    )),
  file_id_key BLOB NOT NULL
    CHECK(length(file_id_key) IN (28, 36))
    CHECK(substr(file_id_key, 1, 4) = X'49564649'),
  byte_size INTEGER NOT NULL CHECK(byte_size >= 0),
  modified_at_seconds INTEGER NOT NULL,
  modified_at_nanoseconds INTEGER NOT NULL
    CHECK(modified_at_nanoseconds BETWEEN 0 AND 999999999),
  detector_id TEXT NOT NULL
    CHECK(length(detector_id) BETWEEN 1 AND 64)
    CHECK(detector_id NOT GLOB '*[^ -~]*'),
  adapter_version TEXT NOT NULL
    CHECK(length(adapter_version) BETWEEN 1 AND 128)
    CHECK(adapter_version NOT GLOB '*[^ -~]*'),
  model_version TEXT NOT NULL
    CHECK(length(model_version) BETWEEN 1 AND 128)
    CHECK(model_version NOT GLOB '*[^ -~]*'),
  detector_mode TEXT NOT NULL
    CHECK(length(detector_mode) BETWEEN 1 AND 64)
    CHECK(detector_mode NOT GLOB '*[^ -~]*'),
  label TEXT NOT NULL
    CHECK(length(label) BETWEEN 1 AND 128)
    CHECK(label NOT GLOB '*[^ -~]*'),
  mime_type TEXT NOT NULL
    CHECK(length(mime_type) BETWEEN 3 AND 255)
    CHECK(mime_type NOT GLOB '*[^A-Za-z0-9!#$&^_.+/-]*')
    CHECK(mime_type GLOB '*/*'),
  type_group TEXT NOT NULL
    CHECK(length(type_group) BETWEEN 1 AND 64)
    CHECK(type_group NOT GLOB '*[^ -~]*'),
  score INTEGER NOT NULL CHECK(score BETWEEN 0 AND 1000000),
  decision TEXT NOT NULL CHECK(decision IN ('trusted', 'generic_fallback')),
  extension_assessment TEXT NOT NULL CHECK(extension_assessment IN ('match', 'mismatch', 'inconclusive')),
  created_at_ms INTEGER NOT NULL,
  updated_at_ms INTEGER NOT NULL CHECK(updated_at_ms >= created_at_ms),
  FOREIGN KEY(root_id, location_id)
    REFERENCES asset_locations(root_id, location_id)
    ON DELETE CASCADE,
  CHECK(decision = 'trusted' OR extension_assessment = 'inconclusive'),
  CHECK(claimed_extension IS NOT NULL OR extension_assessment = 'inconclusive')
) STRICT;

CREATE INDEX file_type_detections_root_location_idx
  ON file_type_detections(root_id, location_id);

CREATE INDEX file_type_detections_root_descriptor_idx
  ON file_type_detections(root_id, detector_id, adapter_version, model_version, detector_mode, location_id);
