-- Reservations survive crashes without changing the last committed foreground destination.
CREATE TABLE viewer_session_clock (
  singleton INTEGER PRIMARY KEY CHECK(singleton = 1),
  generation INTEGER NOT NULL CHECK(generation >= 0)
) STRICT;
INSERT INTO viewer_session_clock VALUES(1, 0);

-- No row is the legacy state. Explicit none is a real versioned destination.
-- No FK: deleting a board must not delete its last known checkpoint receipt.
CREATE TABLE viewer_session (
  singleton INTEGER PRIMARY KEY CHECK(singleton = 1),
  format INTEGER NOT NULL CHECK(format > 0),
  generation INTEGER NOT NULL CHECK(generation > 0),
  destination TEXT NOT NULL CHECK(length(CAST(destination AS BLOB)) <= 4194304),
  request_hash BLOB NOT NULL CHECK(length(request_hash) = 32),
  committed_revision INTEGER CHECK(committed_revision >= 0),
  checksum BLOB NOT NULL CHECK(length(checksum) = 32)
) STRICT;
