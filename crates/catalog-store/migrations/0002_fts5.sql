CREATE VIRTUAL TABLE IF NOT EXISTS asset_search USING fts5(
  asset_id UNINDEXED,
  file_name,
  path,
  tags,
  metadata,
  tokenize = 'unicode61 remove_diacritics 2'
);
