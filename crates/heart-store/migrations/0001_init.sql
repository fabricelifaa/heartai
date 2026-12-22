CREATE TABLE heart (
  id TEXT PRIMARY KEY, name TEXT NOT NULL,
  profile_json TEXT NOT NULL, last_seq INTEGER NOT NULL DEFAULT 0,
  created_ms INTEGER NOT NULL
) STRICT;

CREATE TABLE plugin (
  id TEXT NOT NULL, version TEXT NOT NULL,
  manifest_toml TEXT NOT NULL, wasm BLOB, sha256 TEXT NOT NULL,
  active INTEGER NOT NULL CHECK (active IN (0,1)),
  installed_ms INTEGER NOT NULL,
  PRIMARY KEY (id, version)
) STRICT;
CREATE UNIQUE INDEX plugin_one_active ON plugin(id) WHERE active = 1;

CREATE TABLE registry_log (
  revision INTEGER PRIMARY KEY,
  active_json TEXT NOT NULL,          -- {"joy":"1.0.0", ...}
  at_ms INTEGER NOT NULL
) STRICT;

CREATE TABLE emotion_state (
  heart_id TEXT NOT NULL REFERENCES heart(id) ON DELETE CASCADE,
  emotion_id TEXT NOT NULL,
  intensity REAL NOT NULL CHECK (intensity BETWEEN 0 AND 1),
  updated_ms INTEGER NOT NULL,
  PRIMARY KEY (heart_id, emotion_id)
) STRICT;

CREATE TABLE journal (
  heart_id TEXT NOT NULL REFERENCES heart(id) ON DELETE CASCADE,
  seq INTEGER NOT NULL,
  kind TEXT NOT NULL CHECK (kind IN ('created','feel','decide','profile')),
  idempotency_key TEXT, request_sha256 TEXT,
  registry_revision INTEGER NOT NULL REFERENCES registry_log(revision),
  payload_json TEXT NOT NULL, result_json TEXT NOT NULL,
  at_ms INTEGER NOT NULL,
  PRIMARY KEY (heart_id, seq),
  UNIQUE (heart_id, idempotency_key)
) STRICT;

CREATE TABLE memory (
  id INTEGER PRIMARY KEY,
  heart_id TEXT NOT NULL REFERENCES heart(id) ON DELETE CASCADE,
  seq INTEGER NOT NULL, summary TEXT NOT NULL,
  salience REAL NOT NULL, at_ms INTEGER NOT NULL
) STRICT;
CREATE INDEX memory_by_heart ON memory(heart_id, at_ms);

CREATE VIRTUAL TABLE memory_fts USING fts5(
  summary, content='memory', content_rowid='id',
  tokenize='unicode61 remove_diacritics 2'
);
CREATE TRIGGER memory_ai AFTER INSERT ON memory BEGIN
  INSERT INTO memory_fts(rowid, summary) VALUES (new.id, new.summary);
END;
CREATE TRIGGER memory_ad AFTER DELETE ON memory BEGIN
  INSERT INTO memory_fts(memory_fts, rowid, summary)
  VALUES ('delete', old.id, old.summary);
END;
