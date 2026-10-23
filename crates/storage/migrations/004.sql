CREATE TABLE IF NOT EXISTS branches (
 id TEXT PRIMARY KEY,
 project_id TEXT NOT NULL REFERENCES projects(id),
 run_id TEXT NOT NULL REFERENCES runs(id),
 parent_id TEXT REFERENCES branches(id),
 status TEXT NOT NULL,
 created_at TEXT NOT NULL,
 updated_at TEXT NOT NULL,
 data TEXT NOT NULL
);
CREATE INDEX IF NOT EXISTS branches_project ON branches(project_id, created_at, id);
CREATE INDEX IF NOT EXISTS branches_parent ON branches(project_id, parent_id);
INSERT OR IGNORE INTO branches
 (id, project_id, run_id, parent_id, status, created_at, updated_at, data)
SELECT
 'root-' || p.id,
 p.id,
 json_extract(p.data, '$.active_run_id'),
 NULL,
 'active',
 json_extract(p.data, '$.created_at'),
 p.updated_at,
 json_object(
   'id', 'root-' || p.id,
   'project_id', p.id,
   'run_id', json_extract(p.data, '$.active_run_id'),
   'parent_id', NULL,
   'title', '主线',
   'hypothesis', json_extract(p.data, '$.brief'),
   'falsifier', '',
   'status', 'active',
   'research_revision', 1,
   'score', NULL,
   'metric', NULL,
   'evidence_refs', json('[]'),
   'merge_reason', NULL,
   'prune_reason', NULL,
   'created_at', json_extract(p.data, '$.created_at'),
   'updated_at', p.updated_at
 )
FROM projects p;
PRAGMA user_version=4;
