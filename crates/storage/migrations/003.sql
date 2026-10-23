CREATE TABLE browser_sessions (
 id TEXT PRIMARY KEY, profile_id TEXT NOT NULL, browser TEXT NOT NULL,
 state TEXT NOT NULL, last_seen TEXT NOT NULL, data TEXT NOT NULL
);
CREATE INDEX browser_sessions_profile ON browser_sessions(profile_id,state);
CREATE TABLE browser_actions (
 id TEXT PRIMARY KEY, project_id TEXT NOT NULL REFERENCES projects(id),
 run_id TEXT NOT NULL REFERENCES runs(id), task_id TEXT NOT NULL REFERENCES tasks(id),
 attempt_id TEXT NOT NULL REFERENCES attempts(id), scope_id TEXT NOT NULL,
 session_id TEXT NOT NULL, state TEXT NOT NULL, created_at TEXT NOT NULL, data TEXT NOT NULL
);
CREATE INDEX browser_actions_pending ON browser_actions(session_id,state,created_at);
CREATE INDEX browser_actions_project ON browser_actions(project_id,created_at);
CREATE INDEX records_attempt ON records(project_id,kind,json_extract(data,'$.attempt_id'));
PRAGMA user_version=3;
