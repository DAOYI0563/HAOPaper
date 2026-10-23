CREATE INDEX IF NOT EXISTS records_branch ON records(project_id, branch_id);
CREATE INDEX IF NOT EXISTS tasks_branch ON tasks(project_id, branch_id);
CREATE INDEX IF NOT EXISTS artifacts_branch ON artifacts(project_id, branch_id);
UPDATE records
SET branch_id = (SELECT b.id FROM branches b WHERE b.project_id = records.project_id AND b.parent_id IS NULL LIMIT 1)
WHERE branch_id IS NULL;
UPDATE tasks
SET branch_id = (SELECT b.id FROM branches b WHERE b.project_id = tasks.project_id AND b.parent_id IS NULL LIMIT 1)
WHERE branch_id IS NULL;
UPDATE artifacts
SET branch_id = (SELECT b.id FROM branches b WHERE b.project_id = artifacts.project_id AND b.parent_id IS NULL LIMIT 1)
WHERE branch_id IS NULL;
PRAGMA user_version=7;
