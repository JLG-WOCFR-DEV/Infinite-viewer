-- Semantic format boundary: board_history accepts exclusive presence-v1 snapshots
-- for complete source-selection appends. No table or row rewrite is necessary.
-- Schema-26 readers with the future-schema guard must reject this catalogue.
-- Earlier development readers cannot decode these snapshots (no legacy nodes field).
SELECT 1;
