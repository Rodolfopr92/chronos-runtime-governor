use chronos_core::health::HealthService;
use rusqlite::Connection;
use std::sync::{Arc, Barrier};

#[test]
fn concurrent_health_initialization_seeds_once_and_preserves_existing_data() {
    let root = tempfile::tempdir().unwrap();
    let db = root.path().join("chronos-showcase.db");
    HealthService::new(root.path()).initialize_demo().unwrap();
    let conn = Connection::open(&db).unwrap();
    conn.execute("DELETE FROM demo_events", []).unwrap();
    const WORKERS: usize = 8;
    let start = Arc::new(Barrier::new(WORKERS));
    std::thread::scope(|scope| {
        let workers: Vec<_> = (0..WORKERS)
            .map(|_| {
                let independent = HealthService::new(root.path());
                let start = start.clone();
                scope.spawn(move || {
                    start.wait();
                    independent.initialize_demo()
                })
            })
            .collect();
        for worker in workers {
            worker.join().unwrap().unwrap();
        }
    });
    let counts: (i64, i64) = conn
        .query_row(
            "SELECT COUNT(*), COUNT(DISTINCT payload) FROM demo_events",
            [],
            |row| Ok((row.get(0)?, row.get(1)?)),
        )
        .unwrap();
    assert_eq!(counts, (240, 240));
    conn.execute(
        "INSERT INTO demo_events (recorded_at,event_type,payload) VALUES ('now','user','preserve')",
        [],
    )
    .unwrap();
    HealthService::new(root.path()).initialize_demo().unwrap();
    let retained: i64 = conn
        .query_row(
            "SELECT COUNT(*) FROM demo_events WHERE event_type='user' AND payload='preserve'",
            [],
            |row| row.get(0),
        )
        .unwrap();
    assert_eq!(retained, 1);
}

#[test]
fn partial_legacy_fixture_is_reported_and_not_overwritten() {
    let root = tempfile::tempdir().unwrap();
    let vault = root.path().join("vault");
    std::fs::create_dir(&vault).unwrap();
    let reserved = vault.join("showcase-00.parquet");
    let unrelated = vault.join("personal.parquet");
    std::fs::write(&reserved, b"short existing contents").unwrap();
    std::fs::write(&unrelated, b"user data").unwrap();
    let service = HealthService::new(root.path());
    assert!(
        service.initialize_demo().is_err(),
        "incomplete fixture was accepted"
    );
    assert_eq!(
        std::fs::read(&reserved).unwrap(),
        b"short existing contents"
    );
    assert_eq!(std::fs::read(&unrelated).unwrap(), b"user data");
    std::fs::rename(&reserved, vault.join("preserved.partial")).unwrap();
    service.initialize_demo().unwrap();
    assert_eq!(std::fs::read(&reserved).unwrap(), vec![0; 16_384]);
    assert_eq!(
        std::fs::read(vault.join("preserved.partial")).unwrap(),
        b"short existing contents"
    );
}

#[test]
fn interrupted_seed_transaction_recovers_without_partial_rows() {
    let root = tempfile::tempdir().unwrap();
    let service = HealthService::new(root.path());
    service.initialize_demo().unwrap();
    let conn = Connection::open(root.path().join("chronos-showcase.db")).unwrap();
    conn.execute_batch(
        "DELETE FROM demo_events;
        CREATE TRIGGER stop_seed BEFORE INSERT ON demo_events
        WHEN NEW.payload = 'sample-005'
        BEGIN SELECT RAISE(ABORT, 'test seed interruption'); END;",
    )
    .unwrap();
    let count = || {
        conn.query_row("SELECT COUNT(*) FROM demo_events", [], |r| {
            r.get::<_, i64>(0)
        })
        .unwrap()
    };
    assert!(service.initialize_demo().is_err());
    assert_eq!(count(), 0);
    conn.execute_batch("DROP TRIGGER stop_seed;").unwrap();
    service.initialize_demo().unwrap();
    assert_eq!(count(), 240);
}

#[test]
fn concurrent_cold_initialization_creates_one_complete_demo() {
    let root = tempfile::tempdir().unwrap();
    let start = Arc::new(Barrier::new(4));
    std::thread::scope(|scope| {
        let workers: Vec<_> = (0..4)
            .map(|_| {
                let independent = HealthService::new(root.path());
                let start = start.clone();
                scope.spawn(move || {
                    start.wait();
                    independent.initialize_demo()
                })
            })
            .collect();
        for worker in workers {
            worker.join().unwrap().unwrap();
        }
    });
    let view = HealthService::new(root.path()).snapshot().unwrap();
    assert_eq!(view.database.total_rows, 240);
    assert_eq!(view.vault.parquet_file_count, 4);
}
