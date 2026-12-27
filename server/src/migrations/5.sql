-- Several accounts. Until now there was only one: it manages the others.
ALTER TABLE users ADD COLUMN admin INTEGER NOT NULL DEFAULT 0;
UPDATE users SET admin = 1;
-- Only the token's hash is kept, as for sessions.
CREATE TABLE invites (token TEXT PRIMARY KEY, expires INTEGER NOT NULL) STRICT;

-- A file keeps its id when its content changes. `content` names the content on disk.
ALTER TABLE items ADD COLUMN content TEXT;
UPDATE items SET content = id WHERE folder = 0;
-- Who sent the current content.
ALTER TABLE items ADD COLUMN author TEXT REFERENCES users(id) ON DELETE SET NULL;
UPDATE items SET author = owner_id WHERE folder = 0;
CREATE TABLE versions (
  id       TEXT PRIMARY KEY,
  item_id  TEXT NOT NULL REFERENCES items(id) ON DELETE CASCADE,
  size     INTEGER NOT NULL,
  modified INTEGER NOT NULL,
  sha256   TEXT,
  added    INTEGER NOT NULL,
  author   TEXT REFERENCES users(id) ON DELETE SET NULL
) STRICT;
CREATE INDEX versions_item ON versions(item_id);

-- Each person has their own favourites, including on other people's files.
CREATE TABLE stars (
  item_id TEXT NOT NULL REFERENCES items(id) ON DELETE CASCADE,
  user_id TEXT NOT NULL REFERENCES users(id) ON DELETE CASCADE,
  PRIMARY KEY (item_id, user_id)
) STRICT;
INSERT INTO stars SELECT id, owner_id FROM items WHERE starred = 1;
ALTER TABLE items DROP COLUMN starred;

-- A share applies to the item and everything it contains.
CREATE TABLE shares (
  item_id TEXT NOT NULL REFERENCES items(id) ON DELETE CASCADE,
  user_id TEXT NOT NULL REFERENCES users(id) ON DELETE CASCADE,
  edit    INTEGER NOT NULL,
  PRIMARY KEY (item_id, user_id)
) STRICT;
CREATE INDEX shares_user ON shares(user_id);
-- The token is kept in the clear, so that the person can copy their link again.
CREATE TABLE links (
  token    TEXT PRIMARY KEY,
  item_id  TEXT NOT NULL REFERENCES items(id) ON DELETE CASCADE,
  created  INTEGER NOT NULL,
  expires  INTEGER NOT NULL,
  password TEXT
) STRICT;
CREATE INDEX links_item ON links(item_id);

-- Uploads in progress, resumed after an interruption. `received`: bytes safely written to disk.
-- `item_id` is filled in on arrival, to answer a browser that did not get the confirmation.
CREATE TABLE uploads (
  id         TEXT PRIMARY KEY,
  user_id    TEXT NOT NULL REFERENCES users(id) ON DELETE CASCADE,
  name       TEXT NOT NULL,
  parent_id  TEXT,
  replace_id TEXT,
  modified   INTEGER NOT NULL,
  size       INTEGER NOT NULL,
  received   INTEGER NOT NULL DEFAULT 0,
  expires    INTEGER NOT NULL,
  item_id    TEXT
) STRICT;
