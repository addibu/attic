-- Contents on disk but to be deleted: upload not stored yet, or deletion in progress.
-- Read on startup, so that an interruption leaves no ghost file.
CREATE TABLE loose (id TEXT PRIMARY KEY) STRICT;
