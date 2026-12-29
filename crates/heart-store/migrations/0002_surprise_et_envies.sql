-- Ajoute la graine des cœurs et le type d'entrée « impulse ». SQLite ne sait
-- pas modifier ces contraintes : les deux tables sont recopiées.
-- À exécuter avec foreign_keys=OFF, sinon DROP TABLE heart effacerait tout.

CREATE TABLE heart_new (
  id TEXT PRIMARY KEY, name TEXT NOT NULL,
  profile_json TEXT NOT NULL, last_seq INTEGER NOT NULL DEFAULT 0,
  created_ms INTEGER NOT NULL,
  seed BLOB NOT NULL CHECK (length(seed) = 32)
) STRICT;
INSERT INTO heart_new (id, name, profile_json, last_seq, created_ms, seed)
  SELECT id, name, profile_json, last_seq, created_ms, randomblob(32) FROM heart;
DROP TABLE heart;
ALTER TABLE heart_new RENAME TO heart;

CREATE TABLE journal_new (
  heart_id TEXT NOT NULL REFERENCES heart(id) ON DELETE CASCADE,
  seq INTEGER NOT NULL,
  kind TEXT NOT NULL CHECK (kind IN ('created','feel','decide','profile','impulse')),
  idempotency_key TEXT, request_sha256 TEXT,
  registry_revision INTEGER NOT NULL REFERENCES registry_log(revision),
  payload_json TEXT NOT NULL, result_json TEXT NOT NULL,
  at_ms INTEGER NOT NULL,
  PRIMARY KEY (heart_id, seq),
  UNIQUE (heart_id, idempotency_key)
) STRICT;
INSERT INTO journal_new (heart_id, seq, kind, idempotency_key, request_sha256,
                         registry_revision, payload_json, result_json, at_ms)
  SELECT heart_id, seq, kind, idempotency_key, request_sha256,
         registry_revision, payload_json, result_json, at_ms FROM journal;
DROP TABLE journal;
ALTER TABLE journal_new RENAME TO journal;
