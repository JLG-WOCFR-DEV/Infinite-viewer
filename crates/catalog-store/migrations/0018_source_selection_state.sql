-- Remember an explicit choice even after its last source is removed. Automatic
-- restoration must not turn an intentionally empty choice into a legacy root.
CREATE TABLE source_selection_state (
  singleton INTEGER PRIMARY KEY NOT NULL CHECK(singleton = 1),
  initialized INTEGER NOT NULL CHECK(initialized IN (0, 1))
) STRICT;
INSERT INTO source_selection_state (singleton, initialized)
SELECT 1, EXISTS(SELECT 1 FROM chosen_sources) OR EXISTS(SELECT 1 FROM source_queries);
CREATE TRIGGER chosen_source_initializes_selection AFTER INSERT ON chosen_sources
BEGIN
  UPDATE source_selection_state SET initialized = 1 WHERE singleton = 1;
END;
