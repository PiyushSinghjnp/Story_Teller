-- A partial reading is distinct from a fully verified replay.
ALTER TABLE parts ADD COLUMN prefix_pcm BLOB;
ALTER TABLE parts ADD COLUMN prefix_words TEXT;
ALTER TABLE parts ADD COLUMN prefix_voice TEXT;
