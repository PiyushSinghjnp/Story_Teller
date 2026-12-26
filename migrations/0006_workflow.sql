-- A request's private reference travels with its job, never in history titles.
ALTER TABLE jobs ADD COLUMN brief TEXT NOT NULL DEFAULT '{}';
ALTER TABLE jobs ADD COLUMN document TEXT;
ALTER TABLE jobs ADD COLUMN verbatim INTEGER NOT NULL DEFAULT 0;
-- Output transcript boundaries, indexed in 24 kHz audio samples.
ALTER TABLE parts ADD COLUMN alignment TEXT;
ALTER TABLE parts ADD COLUMN heard INTEGER NOT NULL DEFAULT 0;
CREATE TRIGGER remember_heard AFTER UPDATE OF section,offset ON jobs
WHEN NEW.status != 'cancelled' AND NEW.offset > 0 BEGIN
 UPDATE parts SET heard=max(heard,NEW.offset) WHERE job=NEW.id AND n=NEW.section;
END;
