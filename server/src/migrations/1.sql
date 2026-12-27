
CREATE TABLE IF NOT EXISTS users (
  id       TEXT PRIMARY KEY,
  name     TEXT NOT NULL UNIQUE COLLATE NOCASE,
  password TEXT NOT NULL
) STRICT;

-- Only the token's hash is kept: reading the database does not let anyone sign in.
CREATE TABLE IF NOT EXISTS sessions (
  token   TEXT PRIMARY KEY,
  user_id TEXT NOT NULL REFERENCES users(id) ON DELETE CASCADE,
  expires INTEGER NOT NULL
) STRICT;

CREATE TABLE IF NOT EXISTS items (
  id         TEXT PRIMARY KEY,
  owner_id   TEXT NOT NULL REFERENCES users(id),
  parent_id  TEXT REFERENCES items(id) ON DELETE CASCADE,
  name       TEXT NOT NULL,
  folder     INTEGER NOT NULL,
  size       INTEGER NOT NULL DEFAULT 0,
  modified   INTEGER NOT NULL,
  starred    INTEGER NOT NULL DEFAULT 0,
  trashed_at INTEGER
) STRICT;
CREATE INDEX IF NOT EXISTS items_parent ON items(parent_id);
CREATE INDEX IF NOT EXISTS items_owner ON items(owner_id);

-- Extensions turned on, with the permissions accepted at that time.
CREATE TABLE IF NOT EXISTS extensions (
  user_id     TEXT NOT NULL REFERENCES users(id) ON DELETE CASCADE,
  id          TEXT NOT NULL,
  permissions TEXT NOT NULL,
  PRIMARY KEY (user_id, id)
) STRICT;
