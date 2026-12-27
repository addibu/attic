-- Accounts opened by a full-access extension (SSO, LDAP). Only that extension can let people into them:
-- a directory that knows someone called "admin" does not give access to the "admin" account here.
CREATE TABLE outside (
  user_id   TEXT PRIMARY KEY REFERENCES users(id) ON DELETE CASCADE,
  extension TEXT NOT NULL
) STRICT;
-- Contents kept elsewhere (remote storage). The file on disk is then only a temporary copy.
CREATE TABLE remote (
  content   TEXT PRIMARY KEY,
  extension TEXT NOT NULL,
  key       TEXT NOT NULL
) STRICT;
