CREATE TABLE remote_jobs (
 id TEXT PRIMARY KEY,project_id TEXT NOT NULL REFERENCES projects(id),run_id TEXT NOT NULL REFERENCES runs(id),
 attempt_id TEXT NOT NULL REFERENCES attempts(id),target_id TEXT NOT NULL,manifest_id TEXT NOT NULL,
 state TEXT NOT NULL,cpu INTEGER NOT NULL,memory_mb INTEGER NOT NULL,submitted_at TEXT NOT NULL,data TEXT NOT NULL
);
CREATE INDEX remote_jobs_resources ON remote_jobs(target_id,state);
CREATE INDEX remote_jobs_attempt ON remote_jobs(attempt_id);
PRAGMA user_version=2;
