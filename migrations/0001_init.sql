CREATE TABLE prefs(id INTEGER PRIMARY KEY CHECK(id=1),voice TEXT NOT NULL DEFAULT 'gemini-live-1',writer TEXT DEFAULT '',style TEXT DEFAULT 'Kathavachak',limit_min INTEGER DEFAULT 120);
INSERT INTO prefs(id) VALUES(1);
CREATE TABLE devices(token TEXT PRIMARY KEY,id TEXT UNIQUE,created INTEGER DEFAULT(unixepoch()));
CREATE TABLE jobs(id TEXT PRIMARY KEY,nonce TEXT UNIQUE,request TEXT,minutes INTEGER,fiction INTEGER,writer TEXT,created INTEGER DEFAULT(unixepoch()),status TEXT DEFAULT 'queued',lease INTEGER DEFAULT 0,owner TEXT,plan TEXT,memory TEXT,error TEXT,section INTEGER DEFAULT 0,offset INTEGER DEFAULT 0,bookmark TEXT,paused INTEGER DEFAULT 0);
CREATE TABLE parts(job TEXT REFERENCES jobs ON DELETE CASCADE,n INTEGER,script TEXT,evidence TEXT,samples INTEGER DEFAULT 0,PRIMARY KEY(job,n));
CREATE TABLE events(t INTEGER DEFAULT(unixepoch()),component TEXT,code TEXT,model TEXT,ref TEXT);
CREATE TRIGGER trim AFTER INSERT ON events BEGIN DELETE FROM events WHERE rowid <= NEW.rowid-400; END;
