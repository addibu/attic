-- Hash of the content, computed on upload: lets us detect a damaged file.
ALTER TABLE items ADD COLUMN sha256 TEXT;
