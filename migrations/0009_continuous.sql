-- Render the entire narration before starting playback for new requests.
-- Preserve explicitly selected precise timing and existing story positions.
ALTER TABLE prefs ADD COLUMN continuous INTEGER NOT NULL DEFAULT 1;
UPDATE prefs SET continuous=0 WHERE precise=1;
ALTER TABLE jobs ADD COLUMN continuous INTEGER NOT NULL DEFAULT 0;
