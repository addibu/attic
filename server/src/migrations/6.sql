-- Enough to recognise one's signed-in devices, and to sign one out remotely.
ALTER TABLE sessions ADD COLUMN device TEXT;
ALTER TABLE sessions ADD COLUMN seen INTEGER NOT NULL DEFAULT 0;
