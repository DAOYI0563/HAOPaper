PRAGMA foreign_keys = ON;
CREATE TABLE IF NOT EXISTS workspace_meta (key TEXT PRIMARY KEY, value TEXT NOT NULL);
CREATE TABLE IF NOT EXISTS settings (revision INTEGER PRIMARY KEY, data TEXT NOT NULL, created_at TEXT NOT NULL);
CREATE TABLE IF NOT EXISTS projects (
 id TEXT PRIMARY KEY, title TEXT NOT NULL, revision INTEGER NOT NULL CHECK(revision > 0),
 archived INTEGER NOT NULL DEFAULT 0, updated_at TEXT NOT NULL, data TEXT NOT NULL
);
CREATE TABLE IF NOT EXISTS runs (
 id TEXT PRIMARY KEY, project_id TEXT NOT NULL REFERENCES projects(id), status TEXT NOT NULL,
 stage TEXT NOT NULL, revision INTEGER NOT NULL, queued_at TEXT NOT NULL, data TEXT NOT NULL
);
CREATE INDEX IF NOT EXISTS runs_admission ON runs(status, queued_at);
CREATE INDEX IF NOT EXISTS runs_project ON runs(project_id);
CREATE TABLE IF NOT EXISTS revisions (
 id TEXT PRIMARY KEY, project_id TEXT NOT NULL REFERENCES projects(id), revision INTEGER NOT NULL,
 data TEXT NOT NULL, UNIQUE(project_id, revision)
);
CREATE TABLE IF NOT EXISTS tasks (
 id TEXT PRIMARY KEY, project_id TEXT NOT NULL REFERENCES projects(id), run_id TEXT NOT NULL REFERENCES runs(id),
 revision INTEGER NOT NULL, stage TEXT NOT NULL, kind TEXT NOT NULL, status TEXT NOT NULL,
 created_at TEXT NOT NULL, data TEXT NOT NULL
);
CREATE INDEX IF NOT EXISTS tasks_dispatch ON tasks(run_id, status, created_at);
CREATE INDEX IF NOT EXISTS tasks_project ON tasks(project_id, revision);
CREATE TABLE IF NOT EXISTS task_dependencies (
 task_id TEXT NOT NULL REFERENCES tasks(id), depends_on TEXT NOT NULL REFERENCES tasks(id),
 PRIMARY KEY(task_id, depends_on), CHECK(task_id != depends_on)
);
CREATE TABLE IF NOT EXISTS attempts (
 id TEXT PRIMARY KEY, task_id TEXT NOT NULL REFERENCES tasks(id), project_id TEXT NOT NULL REFERENCES projects(id),
 run_id TEXT NOT NULL REFERENCES runs(id), revision INTEGER NOT NULL, status TEXT NOT NULL, data TEXT NOT NULL
);
CREATE INDEX IF NOT EXISTS attempts_task ON attempts(task_id);
CREATE TABLE IF NOT EXISTS records (
 id TEXT NOT NULL, revision INTEGER NOT NULL, project_id TEXT NOT NULL REFERENCES projects(id),
 run_id TEXT REFERENCES runs(id), research_revision INTEGER NOT NULL, kind TEXT NOT NULL,
 title TEXT NOT NULL, applicability TEXT NOT NULL, created_at TEXT NOT NULL, data TEXT NOT NULL,
 PRIMARY KEY(id, revision)
);
CREATE INDEX IF NOT EXISTS records_project_kind ON records(project_id, kind, created_at DESC);
CREATE INDEX IF NOT EXISTS records_revision ON records(project_id, research_revision, applicability);
CREATE VIRTUAL TABLE IF NOT EXISTS records_fts USING fts5(title, data, content='records', content_rowid='rowid', tokenize='trigram');
CREATE TRIGGER IF NOT EXISTS records_ai AFTER INSERT ON records BEGIN
 INSERT INTO records_fts(rowid,title,data) VALUES (new.rowid,new.title,new.data);
END;
CREATE TRIGGER IF NOT EXISTS records_au AFTER UPDATE ON records BEGIN
 INSERT INTO records_fts(records_fts,rowid,title,data) VALUES ('delete',old.rowid,old.title,old.data);
 INSERT INTO records_fts(rowid,title,data) VALUES (new.rowid,new.title,new.data);
END;
CREATE TABLE IF NOT EXISTS record_dependencies (
 project_id TEXT NOT NULL REFERENCES projects(id), record_id TEXT NOT NULL, record_revision INTEGER NOT NULL,
 source_id TEXT NOT NULL, source_revision INTEGER NOT NULL,
 PRIMARY KEY(record_id, record_revision, source_id, source_revision),
 FOREIGN KEY(record_id, record_revision) REFERENCES records(id,revision)
);
CREATE INDEX IF NOT EXISTS record_reverse_dependencies ON record_dependencies(project_id,source_id,source_revision);
CREATE TABLE IF NOT EXISTS artifacts (
 id TEXT NOT NULL, revision INTEGER NOT NULL, project_id TEXT NOT NULL REFERENCES projects(id),
 run_id TEXT REFERENCES runs(id), relative_path TEXT NOT NULL UNIQUE, size INTEGER NOT NULL, data TEXT NOT NULL,
 PRIMARY KEY(id, revision)
);
CREATE INDEX IF NOT EXISTS artifacts_project ON artifacts(project_id);
CREATE TABLE IF NOT EXISTS messages (
 id TEXT PRIMARY KEY, project_id TEXT NOT NULL REFERENCES projects(id), created_at TEXT NOT NULL, data TEXT NOT NULL
);
CREATE INDEX IF NOT EXISTS messages_project ON messages(project_id,created_at);
CREATE TABLE IF NOT EXISTS commands (
 request_id TEXT PRIMARY KEY, reply TEXT NOT NULL, created_at TEXT NOT NULL
);
CREATE TABLE IF NOT EXISTS events (
 sequence INTEGER PRIMARY KEY AUTOINCREMENT, project_id TEXT, kind TEXT NOT NULL,
 object_id TEXT NOT NULL, payload TEXT NOT NULL, created_at TEXT NOT NULL
);
CREATE INDEX IF NOT EXISTS events_project ON events(project_id, sequence);
CREATE TABLE IF NOT EXISTS checkpoints (
 id TEXT PRIMARY KEY, project_id TEXT NOT NULL REFERENCES projects(id), run_id TEXT NOT NULL REFERENCES runs(id),
 revision INTEGER NOT NULL, stage TEXT NOT NULL, state TEXT NOT NULL, data TEXT NOT NULL
);
CREATE TABLE IF NOT EXISTS backup_jobs (
 id TEXT PRIMARY KEY, project_id TEXT NOT NULL REFERENCES projects(id), trigger_id TEXT UNIQUE,
 state TEXT NOT NULL, created_at TEXT NOT NULL, data TEXT NOT NULL
);
PRAGMA user_version = 1;
