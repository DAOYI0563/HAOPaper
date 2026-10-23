use haopaper_domain::*;
use haopaper_storage::Store;
use rusqlite::Connection;

fn legacy_workspace(root: &std::path::Path) -> Project {
    let store = Store::open(root).unwrap();
    let project: Project = serde_json::from_value(
        store
            .create_project(&new_id(), "Existing project", "Original description")
            .unwrap(),
    )
    .unwrap();
    drop(store);
    let connection = Connection::open(root.join("workspace.sqlite3")).unwrap();
    connection.execute_batch("DROP TABLE browser_actions; DROP TABLE browser_sessions; DROP INDEX records_attempt; PRAGMA user_version=2;").unwrap();
    project
}

#[test]
fn schema_upgrade_publishes_checked_copy_and_retains_original_database() {
    let root = tempfile::tempdir().unwrap();
    let project = legacy_workspace(root.path());
    let store = Store::open(root.path()).unwrap();
    assert_eq!(store.project(&project.id).unwrap().brief, project.brief);
    let previous = std::fs::read_dir(root.path().join("upgrades"))
        .unwrap()
        .map(|e| e.unwrap().path())
        .find(|p| {
            p.file_name()
                .unwrap()
                .to_string_lossy()
                .starts_with("workspace-v2-")
        })
        .unwrap();
    let connection = Connection::open(previous).unwrap();
    assert_eq!(
        connection
            .query_row("PRAGMA user_version", [], |r| r.get::<_, u32>(0))
            .unwrap(),
        2
    );
    assert_eq!(
        connection
            .query_row(
                "SELECT count(*) FROM projects WHERE id=?1",
                [project.id],
                |r| r.get::<_, i64>(0)
            )
            .unwrap(),
        1
    );
}

#[test]
fn failed_migration_does_not_replace_original_workspace() {
    let root = tempfile::tempdir().unwrap();
    let project = legacy_workspace(root.path());
    let original = Connection::open(root.path().join("workspace.sqlite3")).unwrap();
    original
        .execute_batch("CREATE TABLE browser_sessions(unexpected TEXT);")
        .unwrap();
    drop(original);
    assert!(Store::open(root.path()).is_err());
    let original = Connection::open(root.path().join("workspace.sqlite3")).unwrap();
    assert_eq!(
        original
            .query_row("PRAGMA user_version", [], |r| r.get::<_, u32>(0))
            .unwrap(),
        2
    );
    assert_eq!(
        original
            .query_row(
                "SELECT title FROM projects WHERE id=?1",
                [project.id],
                |r| r.get::<_, String>(0)
            )
            .unwrap(),
        "Existing project"
    );
}
