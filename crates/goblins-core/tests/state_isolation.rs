use goblins_core::state::{StateError, StateStore};
use rusqlite::Connection;
use tempfile::TempDir;

#[test]
fn legacy_database_is_rejected_without_changing_it() {
    let temp = TempDir::new().unwrap();
    let path = temp.path().join("legacy.sqlite3");
    let connection = Connection::open(&path).unwrap();
    connection
        .execute("CREATE TABLE legacy_tasks(id TEXT)", [])
        .unwrap();
    connection
        .pragma_update(None, "application_id", 0x47425632_i64)
        .unwrap();
    assert!(matches!(
        StateStore::open(&path),
        Err(StateError::ForeignDatabase)
    ));
    let count: i64 = connection
        .query_row(
            "SELECT COUNT(*) FROM sqlite_master WHERE name='sessions'",
            [],
            |row| row.get(0),
        )
        .unwrap();
    assert_eq!(count, 0);
}

#[test]
fn unmarked_existing_tables_are_not_adopted_as_goblins_state() {
    let temp = TempDir::new().unwrap();
    let path = temp.path().join("foreign.sqlite3");
    Connection::open(&path)
        .unwrap()
        .execute("CREATE TABLE important_data(value TEXT)", [])
        .unwrap();
    assert!(matches!(
        StateStore::open(path),
        Err(StateError::ForeignDatabase)
    ));
}

#[test]
fn unsupported_future_schema_is_not_migrated_backwards() {
    let temp = TempDir::new().unwrap();
    let path = temp.path().join("future.sqlite3");
    let connection = Connection::open(&path).unwrap();
    connection
        .pragma_update(None, "application_id", 0x47424832_i64)
        .unwrap();
    connection.pragma_update(None, "user_version", 999).unwrap();
    assert!(matches!(
        StateStore::open(&path),
        Err(StateError::UnsupportedSchema(999))
    ));
    let version: i64 = connection
        .pragma_query_value(None, "user_version", |row| row.get(0))
        .unwrap();
    assert_eq!(version, 999);
}

#[tokio::test]
async fn event_replay_bounds_reject_invalid_requests() {
    let temp = TempDir::new().unwrap();
    let store = StateStore::open(temp.path().join("state.sqlite3")).unwrap();
    assert!(store.events(0, 10).await.unwrap().is_empty());
    assert!(matches!(
        store.events(0, 0).await,
        Err(StateError::InvalidInput(_))
    ));
    assert!(matches!(
        store.events(u64::MAX, 10).await,
        Err(StateError::InvalidInput(_))
    ));
}

#[cfg(unix)]
#[test]
fn symlinked_database_is_rejected() {
    let temp = TempDir::new().unwrap();
    let target = temp.path().join("target.sqlite3");
    Connection::open(&target).unwrap();
    let link = temp.path().join("link.sqlite3");
    std::os::unix::fs::symlink(&target, &link).unwrap();
    assert!(matches!(
        StateStore::open(link),
        Err(StateError::InvalidInput(_))
    ));
}
