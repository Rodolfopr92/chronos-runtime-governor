#[test]
fn bundled_sqlite_has_the_required_security_fix() {
    let database = rusqlite::Connection::open_in_memory().unwrap();
    let runtime_version: String = database
        .query_row("SELECT sqlite_version()", [], |row| row.get(0))
        .unwrap();
    let runtime_number = rusqlite::version_number();
    eprintln!("runtime SQLite: {runtime_version} ({runtime_number})");
    assert_eq!(runtime_version, rusqlite::version());
    assert!(
        runtime_number >= 3_054_000,
        "expected SQLite >= 3.54.0 for RUSTSEC-2026-0459"
    );
}
