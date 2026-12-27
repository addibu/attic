-- Two-factor authentication. `totp_step`: last code accepted, so that it only works once.
ALTER TABLE users ADD COLUMN totp TEXT;
ALTER TABLE users ADD COLUMN totp_step INTEGER NOT NULL DEFAULT 0;
CREATE TABLE recovery (
  user_id TEXT NOT NULL REFERENCES users(id) ON DELETE CASCADE,
  code    TEXT NOT NULL,
  PRIMARY KEY (user_id, code)
) STRICT;

CREATE TABLE tags (
  item_id TEXT NOT NULL REFERENCES items(id) ON DELETE CASCADE,
  name    TEXT NOT NULL COLLATE NOCASE,
  PRIMARY KEY (item_id, name)
) STRICT;

-- What each extension saves, separately for each person.
CREATE TABLE extension_data (
  user_id   TEXT NOT NULL REFERENCES users(id) ON DELETE CASCADE,
  extension TEXT NOT NULL,
  key       TEXT NOT NULL,
  value     TEXT NOT NULL,
  PRIMARY KEY (user_id, extension, key)
) STRICT;
-- Addresses given by the person. `secret` never leaves the server, except towards that address.
-- `local`: it pointed to the local network when it was accepted.
CREATE TABLE connections (
  id        TEXT PRIMARY KEY,
  user_id   TEXT NOT NULL REFERENCES users(id) ON DELETE CASCADE,
  extension TEXT NOT NULL,
  kind      TEXT NOT NULL,
  name      TEXT NOT NULL,
  url       TEXT NOT NULL,
  secret    TEXT,
  local     INTEGER NOT NULL
) STRICT;
CREATE INDEX connections_owner ON connections(user_id, extension);
-- Pages open to everyone, and what visitors send there.
CREATE TABLE public_pages (
  token     TEXT PRIMARY KEY,
  user_id   TEXT NOT NULL REFERENCES users(id) ON DELETE CASCADE,
  extension TEXT NOT NULL,
  page      TEXT NOT NULL,
  data      TEXT NOT NULL,
  created   INTEGER NOT NULL,
  expires   INTEGER
) STRICT;
CREATE TABLE answers (
  id      INTEGER PRIMARY KEY AUTOINCREMENT,
  token   TEXT NOT NULL REFERENCES public_pages(token) ON DELETE CASCADE,
  value   TEXT NOT NULL,
  created INTEGER NOT NULL
) STRICT;
CREATE INDEX answers_page ON answers(token);

-- Files that arrived or changed, to be shown to background tasks. Emptied as we go.
CREATE TABLE arrivals (seq INTEGER PRIMARY KEY AUTOINCREMENT, item_id TEXT NOT NULL) STRICT;
CREATE TRIGGER arrived AFTER INSERT ON items WHEN NEW.folder = 0 BEGIN INSERT INTO arrivals (item_id) VALUES (NEW.id); END;
CREATE TRIGGER changed AFTER UPDATE OF content ON items WHEN NEW.folder = 0 AND NEW.content IS NOT OLD.content
  BEGIN INSERT INTO arrivals (item_id) VALUES (NEW.id); END;
-- Tracking of each extension turned on. `seen`: last arrival handled. `next`: next run due.
CREATE TABLE extension_state (
  user_id   TEXT NOT NULL REFERENCES users(id) ON DELETE CASCADE,
  extension TEXT NOT NULL,
  badge     INTEGER NOT NULL DEFAULT 0,
  seen      INTEGER NOT NULL DEFAULT 0,
  next      INTEGER NOT NULL DEFAULT 0,
  error     TEXT,
  PRIMARY KEY (user_id, extension)
) STRICT;
-- Data shared by several people. `rev` increases with every write; an entry keeps that of its own.
CREATE TABLE spaces (
  id        TEXT PRIMARY KEY,
  extension TEXT NOT NULL,
  owner_id  TEXT NOT NULL REFERENCES users(id) ON DELETE CASCADE,
  name      TEXT NOT NULL,
  rev       INTEGER NOT NULL DEFAULT 0
) STRICT;
CREATE TABLE space_members (
  space_id TEXT NOT NULL REFERENCES spaces(id) ON DELETE CASCADE,
  user_id  TEXT NOT NULL REFERENCES users(id) ON DELETE CASCADE,
  PRIMARY KEY (space_id, user_id)
) STRICT;
CREATE INDEX space_members_user ON space_members(user_id);
CREATE TABLE space_data (
  space_id TEXT NOT NULL REFERENCES spaces(id) ON DELETE CASCADE,
  key      TEXT NOT NULL,
  value    TEXT NOT NULL,
  version  INTEGER NOT NULL,
  author   TEXT REFERENCES users(id) ON DELETE SET NULL,
  PRIMARY KEY (space_id, key)
) STRICT;
-- Addresses an extension answers, for other software.
CREATE TABLE endpoints (
  token     TEXT PRIMARY KEY,
  user_id   TEXT NOT NULL REFERENCES users(id) ON DELETE CASCADE,
  extension TEXT NOT NULL,
  data      TEXT NOT NULL,
  created   INTEGER NOT NULL
) STRICT;
