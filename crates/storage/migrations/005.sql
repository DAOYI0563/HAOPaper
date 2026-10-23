CREATE TABLE IF NOT EXISTS pivot_decisions (
 id TEXT PRIMARY KEY,
 project_id TEXT NOT NULL REFERENCES projects(id),
 kind TEXT NOT NULL,
 target_id TEXT,
 status TEXT NOT NULL,
 created_at TEXT NOT NULL,
 decided_at TEXT,
 data TEXT NOT NULL
);
CREATE INDEX IF NOT EXISTS pivot_decisions_project ON pivot_decisions(project_id, created_at, id);
CREATE INDEX IF NOT EXISTS pivot_decisions_pending ON pivot_decisions(project_id, status, created_at);
PRAGMA user_version=5;
