-- Passwords for other software (WebDAV, synchronisation). Only the hash is kept.
CREATE TABLE app_passwords (
  id      TEXT PRIMARY KEY,
  user_id TEXT NOT NULL REFERENCES users(id) ON DELETE CASCADE,
  name    TEXT NOT NULL,
  secret  TEXT NOT NULL UNIQUE,
  created INTEGER NOT NULL,
  seen    INTEGER
) STRICT;

-- Space allowed, in bytes. Empty: no limit.
ALTER TABLE users ADD COLUMN quota INTEGER;

CREATE TABLE groups (id TEXT PRIMARY KEY, name TEXT NOT NULL UNIQUE COLLATE NOCASE) STRICT;
CREATE TABLE members (
  group_id TEXT NOT NULL REFERENCES groups(id) ON DELETE CASCADE,
  user_id  TEXT NOT NULL REFERENCES users(id) ON DELETE CASCADE,
  PRIMARY KEY (group_id, user_id)
) STRICT;
CREATE INDEX members_user ON members(user_id);
CREATE TABLE group_shares (
  item_id  TEXT NOT NULL REFERENCES items(id) ON DELETE CASCADE,
  group_id TEXT NOT NULL REFERENCES groups(id) ON DELETE CASCADE,
  edit     INTEGER NOT NULL,
  PRIMARY KEY (item_id, group_id)
) STRICT;
CREATE INDEX group_shares_group ON group_shares(group_id);
-- Who has access to what, directly or through a group. One row per path of access.
CREATE VIEW access AS
  SELECT item_id, user_id, edit FROM shares
  UNION ALL SELECT g.item_id, m.user_id, g.edit FROM group_shares g JOIN members m ON m.group_id = g.group_id;

-- `name`: the item's name at that time. `detail`: its former name, or who it was shared with.
CREATE TABLE activity (
  id      INTEGER PRIMARY KEY AUTOINCREMENT,
  at      INTEGER NOT NULL,
  actor   TEXT REFERENCES users(id) ON DELETE SET NULL,
  kind    TEXT NOT NULL,
  item_id TEXT NOT NULL REFERENCES items(id) ON DELETE CASCADE,
  name    TEXT NOT NULL,
  detail  TEXT
) STRICT;
CREATE INDEX activity_item ON activity(item_id);
CREATE INDEX activity_at ON activity(at);

CREATE TABLE comments (
  id      TEXT PRIMARY KEY,
  item_id TEXT NOT NULL REFERENCES items(id) ON DELETE CASCADE,
  author  TEXT NOT NULL REFERENCES users(id) ON DELETE CASCADE,
  text    TEXT NOT NULL,
  created INTEGER NOT NULL
) STRICT;
CREATE INDEX comments_item ON comments(item_id);

-- `item_id` is empty when this comes from another Attic; `link` then gives its address.
CREATE TABLE notifications (
  id      INTEGER PRIMARY KEY AUTOINCREMENT,
  user_id TEXT NOT NULL REFERENCES users(id) ON DELETE CASCADE,
  at      INTEGER NOT NULL,
  kind    TEXT NOT NULL,
  actor   TEXT NOT NULL,
  item_id TEXT REFERENCES items(id) ON DELETE CASCADE,
  name    TEXT NOT NULL,
  detail  TEXT,
  link    TEXT,
  read    INTEGER NOT NULL DEFAULT 0
) STRICT;
CREATE INDEX notifications_user ON notifications(user_id);

-- Date taken, read from the photo. Empty: the photo does not give it.
CREATE TABLE photos (content TEXT PRIMARY KEY, taken INTEGER) STRICT;

-- Folders shared by other Attics. `cookie`: proof that the link's password was given.
CREATE TABLE neighbors (
  id      TEXT PRIMARY KEY,
  user_id TEXT NOT NULL REFERENCES users(id) ON DELETE CASCADE,
  origin  TEXT NOT NULL,
  token   TEXT NOT NULL,
  name    TEXT NOT NULL,
  folder  INTEGER NOT NULL,
  owner   TEXT NOT NULL,
  expires INTEGER NOT NULL,
  local   INTEGER NOT NULL,
  cookie  TEXT,
  UNIQUE (user_id, origin, token)
) STRICT;

-- Is its setup page finished? Those already turned on had none.
ALTER TABLE extensions ADD COLUMN ready INTEGER NOT NULL DEFAULT 1;
