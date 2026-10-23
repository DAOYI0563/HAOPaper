use super::*;

pub(crate) fn migrate(connection: &mut Connection) -> Result<()> {
    let version: u32 = connection.query_row("PRAGMA user_version", [], |r| r.get(0))?;
    if version > SCHEMA_VERSION {
        bail!("数据版本 {version} 高于当前应用支持的版本 {SCHEMA_VERSION}");
    }
    let tx = connection.transaction()?;
    if version == 0 {
        tx.execute_batch(include_str!("../migrations/001.sql"))?;
    }
    if version < 2 {
        tx.execute_batch(include_str!("../migrations/002.sql"))?;
    }
    if version < 3 {
        tx.execute_batch(include_str!("../migrations/003.sql"))?;
    }
    if version < 4 {
        tx.execute_batch(include_str!("../migrations/004.sql"))?;
    }
    if version < 5 {
        tx.execute_batch(include_str!("../migrations/005.sql"))?;
    }
    if version < 6 {
        tx.execute_batch(include_str!("../migrations/006.sql"))?;
    }
    if version < 7 {
        ensure_column(&tx, "records", "branch_id")?;
        ensure_column(&tx, "tasks", "branch_id")?;
        ensure_column(&tx, "artifacts", "branch_id")?;
        tx.execute_batch(include_str!("../migrations/007.sql"))?;
    }
    tx.commit()?;
    let integrity: String = connection.query_row("PRAGMA integrity_check", [], |r| r.get(0))?;
    if integrity != "ok" || connection.prepare("PRAGMA foreign_key_check")?.exists([])? {
        bail!("升级副本未通过数据库完整性或对象关联检查，原数据未替换");
    }
    Ok(())
}

pub(crate) fn open_workspace_database(root: &Path) -> Result<Connection> {
    let path = root.join("workspace.sqlite3");
    let mut original = Connection::open(&path)?;
    original.busy_timeout(std::time::Duration::from_secs(5))?;
    let version: u32 = original.query_row("PRAGMA user_version", [], |r| r.get(0))?;
    if version > SCHEMA_VERSION {
        bail!("数据版本 {version} 高于应用支持的版本 {SCHEMA_VERSION}，请升级应用");
    }
    if version == 0 {
        migrate(&mut original)?;
        return Ok(original);
    }
    if version == SCHEMA_VERSION {
        return Ok(original);
    }
    let directory = root.join("upgrades");
    fs::create_dir_all(&directory)?;
    let id = new_id();
    let staging = directory.join(format!("{id}.partial.sqlite3"));
    let previous = directory.join(format!("workspace-v{version}-{id}.sqlite3"));
    {
        let mut draft = Connection::open(&staging)?;
        let backup = rusqlite::backup::Backup::new(&original, &mut draft)?;
        backup.run_to_completion(256, std::time::Duration::from_millis(5), None)?;
        drop(backup);
        migrate(&mut draft)?;
        draft.close().map_err(|(_, e)| e)?;
    }
    let busy: i64 = original.query_row("PRAGMA wal_checkpoint(TRUNCATE)", [], |r| r.get(0))?;
    if busy != 0 {
        bail!("有其他程序正在读取研究数据库，请关闭后再升级；原数据保留");
    }
    original.close().map_err(|(_, e)| e)?;
    fs::rename(&path, &previous)?;
    if let Err(error) = fs::rename(&staging, &path) {
        fs::rename(&previous, &path)
            .context("升级发布未成功；原数据库保存在 upgrades 目录，需要恢复原路径")?;
        return Err(error.into());
    }
    Ok(Connection::open(path)?)
}

fn ensure_column(tx: &Transaction<'_>, table: &str, column: &str) -> Result<()> {
    let mut statement = tx.prepare(&format!("PRAGMA table_info({table})"))?;
    let exists = statement
        .query_map([], |row| row.get::<_, String>(1))?
        .collect::<rusqlite::Result<Vec<_>>>()?
        .iter()
        .any(|name| name == column);
    drop(statement);
    if !exists {
        tx.execute_batch(&format!("ALTER TABLE {table} ADD COLUMN {column} TEXT"))?;
    }
    Ok(())
}
