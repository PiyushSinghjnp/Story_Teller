-- A forward seek does not imply the skipped words were heard.
ALTER TABLE parts ADD COLUMN heard_from INTEGER NOT NULL DEFAULT 0;
