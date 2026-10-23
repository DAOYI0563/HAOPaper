CREATE TABLE IF NOT EXISTS policy_variants (
 id TEXT PRIMARY KEY,
 kind TEXT NOT NULL,
 name TEXT NOT NULL,
 status TEXT NOT NULL,
 created_at TEXT NOT NULL,
 updated_at TEXT NOT NULL,
 data TEXT NOT NULL
);
CREATE INDEX IF NOT EXISTS policy_variants_kind ON policy_variants(kind, status, created_at);
PRAGMA user_version=6;
