use crate::error::{ChronosError, ChronosResult};
use chrono::{DateTime, Utc};
use rusqlite::{params, Connection, ErrorCode, OpenFlags, TransactionBehavior};
use serde::{Deserialize, Serialize};
use std::fs;
use std::io::{ErrorKind, Write};
use std::path::{Path, PathBuf};
use std::sync::{Arc, Mutex, MutexGuard};
use std::time::{Duration, Instant};
use tokio_util::sync::CancellationToken;
use walkdir::WalkDir;

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct DatabaseHealth {
    pub storage_label: String,
    pub db_size_bytes: u64,
    pub wal_size_bytes: u64,
    pub integrity_ok: bool,
    pub integrity_message: String,
    pub freelist_pages: i64,
    pub page_count: i64,
    pub table_count: i64,
    pub total_rows: i64,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct VaultHealth {
    pub storage_label: String,
    pub total_parquet_bytes: u64,
    pub parquet_file_count: u64,
    pub oldest_file_date: Option<DateTime<Utc>>,
    pub newest_file_date: Option<DateTime<Utc>>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct HealthSnapshot {
    pub captured_at: DateTime<Utc>,
    pub database: DatabaseHealth,
    pub vault: VaultHealth,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct BenchmarkResult {
    pub iterations: u32,
    pub total_elapsed_ms: u64,
    pub mean_elapsed_us: u64,
    pub min_elapsed_us: u64,
    pub max_elapsed_us: u64,
}

#[derive(Debug, Clone)]
pub struct HealthService {
    root: PathBuf,
    db_path: PathBuf,
    vault_path: PathBuf,
    state: Arc<Mutex<HealthState>>,
}

#[derive(Debug, Default)]
struct HealthState {
    cached: Option<(Instant, HealthSnapshot)>,
}

impl HealthService {
    pub fn new(root: impl Into<PathBuf>) -> Self {
        let root = root.into();
        Self {
            db_path: root.join("chronos-showcase.db"),
            vault_path: root.join("vault"),
            root,
            state: Arc::new(Mutex::new(HealthState::default())),
        }
    }

    fn state(&self) -> ChronosResult<MutexGuard<'_, HealthState>> {
        self.state
            .lock()
            .map_err(|_| storage("health state poisoned"))
    }

    pub fn initialize_demo(&self) -> ChronosResult<()> {
        let mut state = self.state()?;
        state.cached = None;
        fs::create_dir_all(&self.root).map_err(storage)?;
        fs::create_dir_all(&self.vault_path).map_err(storage)?;
        let mut conn = self.open_connection(true)?;
        enable_wal(&conn)?;
        conn.execute_batch(
            "CREATE TABLE IF NOT EXISTS demo_events (
               id INTEGER PRIMARY KEY AUTOINCREMENT,
               recorded_at TEXT NOT NULL,
               event_type TEXT NOT NULL,
               payload TEXT NOT NULL
             );
             CREATE TABLE IF NOT EXISTS nest_metrics (
               id INTEGER PRIMARY KEY AUTOINCREMENT,
               recorded_at TEXT NOT NULL,
               db_size_bytes INTEGER NOT NULL,
               total_rows INTEGER NOT NULL,
               table_count INTEGER NOT NULL
             );
             CREATE TABLE IF NOT EXISTS vault_metrics (
               id INTEGER PRIMARY KEY AUTOINCREMENT,
               recorded_at TEXT NOT NULL,
               total_parquet_bytes INTEGER NOT NULL,
               parquet_file_count INTEGER NOT NULL,
               oldest_file_date TEXT,
               newest_file_date TEXT
             );",
        )
        .map_err(storage)?;

        // Independently constructed services do not share the in-process mutex.
        let transaction = conn
            .transaction_with_behavior(TransactionBehavior::Immediate)
            .map_err(storage)?;
        let count: i64 = transaction
            .query_row("SELECT COUNT(*) FROM demo_events", [], |row| row.get(0))
            .map_err(storage)?;
        if count == 0 {
            for index in 0..240 {
                transaction
                    .execute(
                        "INSERT INTO demo_events (recorded_at, event_type, payload) VALUES (?, ?, ?)",
                        params![Utc::now().to_rfc3339(), "showcase.seed", format!("sample-{index:03}")],
                    )
                    .map_err(storage)?;
            }
        }
        transaction.commit().map_err(storage)?;

        for index in 0..4 {
            let path = self.vault_path.join(format!("showcase-{index:02}.parquet"));
            let length = 16_384 * (index + 1);
            publish_demo_fixture(&path, length, |file| {
                file.write_all(&vec![index as u8; length])
            })?;
        }
        Ok(())
    }

    /// Fresh diagnostics, serialized with all storage operations.
    pub fn snapshot(&self) -> ChronosResult<HealthSnapshot> {
        let mut state = self.state()?;
        self.refresh(&mut state)
    }

    /// Coalesce concurrent readers and reuse a recently completed scan.
    pub fn cached_snapshot(&self, max_age: Duration) -> ChronosResult<HealthSnapshot> {
        let mut state = self.state()?;
        if let Some((captured, snapshot)) = &state.cached {
            if captured.elapsed() < max_age {
                return Ok(snapshot.clone());
            }
        }
        self.refresh(&mut state)
    }

    fn refresh(&self, state: &mut HealthState) -> ChronosResult<HealthSnapshot> {
        state.cached = None;
        let snapshot = self.scan()?;
        state.cached = Some((Instant::now(), snapshot.clone()));
        Ok(snapshot)
    }

    fn scan(&self) -> ChronosResult<HealthSnapshot> {
        Ok(HealthSnapshot {
            captured_at: Utc::now(),
            database: self.database_health()?,
            vault: self.vault_health()?,
        })
    }

    pub fn record_snapshot(&self) -> ChronosResult<HealthSnapshot> {
        let mut state = self.state()?;
        state.cached = None;
        let snapshot = self.scan()?;
        let mut conn = self.connection()?;
        let transaction = conn.transaction().map_err(storage)?;
        transaction.execute(
            "INSERT INTO nest_metrics (recorded_at, db_size_bytes, total_rows, table_count) VALUES (?, ?, ?, ?)",
            params![
                snapshot.captured_at.to_rfc3339(),
                snapshot.database.db_size_bytes as i64,
                snapshot.database.total_rows,
                snapshot.database.table_count,
            ],
        )
        .map_err(storage)?;
        transaction.execute(
            "INSERT INTO vault_metrics (recorded_at, total_parquet_bytes, parquet_file_count, oldest_file_date, newest_file_date) VALUES (?, ?, ?, ?, ?)",
            params![
                snapshot.captured_at.to_rfc3339(),
                snapshot.vault.total_parquet_bytes as i64,
                snapshot.vault.parquet_file_count as i64,
                snapshot.vault.oldest_file_date.as_ref().map(|value| value.to_rfc3339()),
                snapshot.vault.newest_file_date.as_ref().map(|value| value.to_rfc3339()),
            ],
        )
        .map_err(storage)?;
        transaction.commit().map_err(storage)?;
        // Return the recorded pre-write observation, but invalidate the cache.
        Ok(snapshot)
    }

    pub fn optimize(&self) -> ChronosResult<()> {
        let mut state = self.state()?;
        state.cached = None;
        self.connection()?
            .execute_batch("VACUUM; ANALYZE;")
            .map_err(storage)
    }

    pub fn checkpoint_wal(&self) -> ChronosResult<()> {
        let mut state = self.state()?;
        state.cached = None;
        let busy: i64 = self
            .connection()?
            .query_row("PRAGMA wal_checkpoint(TRUNCATE)", [], |row| row.get(0))
            .map_err(storage)?;
        if busy != 0 {
            return Err(storage("WAL checkpoint incomplete: database busy"));
        }
        Ok(())
    }

    pub fn benchmark(&self, iterations: u32) -> ChronosResult<BenchmarkResult> {
        self.benchmark_cancelable(iterations, &CancellationToken::new())
    }

    /// Check cancellation between SQLite queries, not by dropping the blocking worker.
    pub fn benchmark_cancelable(
        &self,
        iterations: u32,
        token: &CancellationToken,
    ) -> ChronosResult<BenchmarkResult> {
        if token.is_cancelled() {
            return Err(ChronosError::Cancelled);
        }
        let _state = self.state()?;
        if token.is_cancelled() {
            return Err(ChronosError::Cancelled);
        }
        let conn = self.connection()?;
        let total_started = Instant::now();
        let mut min_us = u64::MAX;
        let mut max_us = 0;
        let mut sum_us = 0;
        for _ in 0..iterations {
            if token.is_cancelled() {
                return Err(ChronosError::Cancelled);
            }
            let started = Instant::now();
            let _: i64 = conn
                .query_row("SELECT COUNT(*) FROM sqlite_master", [], |row| row.get(0))
                .map_err(storage)?;
            let elapsed = started.elapsed().as_micros() as u64;
            min_us = min_us.min(elapsed);
            max_us = max_us.max(elapsed);
            sum_us += elapsed;
        }
        if token.is_cancelled() {
            return Err(ChronosError::Cancelled);
        }
        Ok(BenchmarkResult {
            iterations,
            total_elapsed_ms: total_started.elapsed().as_millis() as u64,
            mean_elapsed_us: if iterations == 0 {
                0
            } else {
                sum_us / iterations as u64
            },
            min_elapsed_us: if min_us == u64::MAX { 0 } else { min_us },
            max_elapsed_us: max_us,
        })
    }

    fn database_health(&self) -> ChronosResult<DatabaseHealth> {
        let conn = self.connection()?;
        let integrity_message: String = conn
            .query_row("PRAGMA integrity_check", [], |row| row.get(0))
            .map_err(storage)?;
        let freelist_pages = scalar(&conn, "PRAGMA freelist_count")?;
        let page_count = scalar(&conn, "PRAGMA page_count")?;
        let table_count = scalar(
            &conn,
            "SELECT COUNT(*) FROM sqlite_master WHERE type='table' AND lower(name) NOT GLOB 'sqlite_*'",
        )?;
        let mut statement = conn
            .prepare(
                "SELECT name FROM sqlite_master WHERE type='table' AND lower(name) NOT GLOB 'sqlite_*'",
            )
            .map_err(storage)?;
        let tables = statement
            .query_map([], |row| row.get::<_, String>(0))
            .map_err(storage)?;
        let mut total_rows = 0;
        for table in tables {
            let table = table.map_err(storage)?;
            let escaped = table.replace('"', "\"\"");
            total_rows += scalar(&conn, &format!("SELECT COUNT(*) FROM \"{escaped}\""))?;
        }
        Ok(DatabaseHealth {
            storage_label: "local://chronos-showcase.db".into(),
            db_size_bytes: file_size(&self.db_path, false)?,
            wal_size_bytes: file_size(&wal_path(&self.db_path), true)?,
            integrity_ok: integrity_message == "ok",
            integrity_message,
            freelist_pages,
            page_count,
            table_count,
            total_rows,
        })
    }

    fn vault_health(&self) -> ChronosResult<VaultHealth> {
        let mut total = 0;
        let mut count = 0;
        let mut oldest = None;
        let mut newest = None;
        // Do not silently publish partial totals when a traversal fails.
        for (index, entry) in WalkDir::new(&self.vault_path).into_iter().enumerate() {
            if index >= 100_000 {
                return Err(storage("vault scan entry limit exceeded"));
            }
            let entry = entry.map_err(|_| storage("vault traversal failed"))?;
            if !entry.file_type().is_file()
                || entry.path().extension().and_then(|value| value.to_str()) != Some("parquet")
            {
                continue;
            }
            let metadata = entry.metadata().map_err(storage)?;
            total += metadata.len();
            count += 1;
            if let Ok(modified) = metadata.modified() {
                let timestamp: DateTime<Utc> = modified.into();
                oldest = Some(
                    oldest.map_or_else(|| timestamp, |value: DateTime<Utc>| value.min(timestamp)),
                );
                newest =
                    Some(newest.map_or(timestamp, |value: DateTime<Utc>| value.max(timestamp)));
            }
        }
        Ok(VaultHealth {
            storage_label: "local://vault/*.parquet".into(),
            total_parquet_bytes: total,
            parquet_file_count: count,
            oldest_file_date: oldest,
            newest_file_date: newest,
        })
    }

    fn connection(&self) -> ChronosResult<Connection> {
        self.open_connection(false)
    }

    fn open_connection(&self, create: bool) -> ChronosResult<Connection> {
        let mut flags = OpenFlags::SQLITE_OPEN_READ_WRITE;
        if create {
            flags |= OpenFlags::SQLITE_OPEN_CREATE;
        }
        let conn = Connection::open_with_flags(&self.db_path, flags).map_err(storage)?;
        conn.busy_timeout(Duration::from_secs(2)).map_err(storage)?;
        Ok(conn)
    }
}

fn scalar(conn: &Connection, sql: &str) -> ChronosResult<i64> {
    conn.query_row(sql, [], |row| row.get(0)).map_err(storage)
}

fn wal_path(path: &Path) -> PathBuf {
    let mut name = path.as_os_str().to_os_string();
    name.push("-wal");
    PathBuf::from(name)
}

fn file_size(path: &Path, allow_missing: bool) -> ChronosResult<u64> {
    match fs::metadata(path) {
        Ok(metadata) if metadata.is_file() => Ok(metadata.len()),
        Ok(_) => Err(storage("database path is not a regular file")),
        Err(error) if allow_missing && error.kind() == std::io::ErrorKind::NotFound => Ok(0),
        Err(error) => Err(storage(error)),
    }
}

// The initial rollback-journal to WAL transition can return BUSY without
// invoking SQLite's busy handler. Retry only this idempotent initialization
// step, within the normal storage contention window.
fn enable_wal(connection: &Connection) -> ChronosResult<()> {
    let started = Instant::now();
    loop {
        match connection.query_row("PRAGMA journal_mode=WAL", [], |row| row.get::<_, String>(0)) {
            Ok(mode) if mode.eq_ignore_ascii_case("wal") => return Ok(()),
            Ok(_) => return Err(storage("could not enable WAL journal mode")),
            Err(error)
                if error.sqlite_error_code() == Some(ErrorCode::DatabaseBusy)
                    && started.elapsed() < Duration::from_secs(2) =>
            {
                std::thread::sleep(Duration::from_millis(10));
            }
            Err(error) => return Err(storage(error)),
        }
    }
}

// The vault can outlive a failed initializer. Publish only complete files and
// never replace a pre-existing destination, even if two instances race.
fn publish_demo_fixture(
    path: &Path,
    length: usize,
    write: impl FnOnce(&mut fs::File) -> std::io::Result<()>,
) -> ChronosResult<()> {
    let complete = || match fs::symlink_metadata(path) {
        Ok(metadata) if metadata.is_file() && metadata.len() == length as u64 => Ok(true),
        Ok(_) => Err(storage(format!(
            "incomplete or unexpected demo fixture: {}; existing path preserved",
            path.display()
        ))),
        Err(error) if error.kind() == ErrorKind::NotFound => Ok(false),
        Err(error) => Err(storage(error)),
    };
    if complete()? {
        return Ok(());
    }
    let parent = path
        .parent()
        .ok_or_else(|| storage("missing vault directory"))?;
    let mut pending = tempfile::NamedTempFile::new_in(parent).map_err(storage)?;
    write(pending.as_file_mut()).map_err(storage)?;
    if pending.as_file().metadata().map_err(storage)?.len() != length as u64 {
        return Err(storage("incomplete staged demo fixture"));
    }
    pending.as_file().sync_all().map_err(storage)?;
    match pending.persist_noclobber(path) {
        Ok(_) => Ok(()),
        Err(error) if error.error.kind() == ErrorKind::AlreadyExists => {
            if complete()? {
                Ok(())
            } else {
                Err(storage("concurrently published demo fixture disappeared"))
            }
        }
        Err(error) => Err(storage(error.error)),
    }
}

#[cfg(test)]
mod initialization_tests {
    use super::*;

    #[test]
    fn interrupted_fixture_write_is_not_published_and_retry_succeeds() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("showcase-00.parquet");
        let result = publish_demo_fixture(&path, 4, |file| {
            file.write_all(b"12")?;
            Err(std::io::Error::other("injected write interruption"))
        });
        assert!(result.is_err());
        assert_eq!(fs::read_dir(dir.path()).unwrap().count(), 0);
        publish_demo_fixture(&path, 4, |file| file.write_all(b"1234")).unwrap();
        assert_eq!(fs::read(path).unwrap(), b"1234");
    }
    // Invoked only through the exact, temporary-data subprocess fixtures below.
    #[test]
    #[ignore = "invoked only by the isolated process tests"]
    fn initialization_process_child() {
        use std::io::Read;
        let root = PathBuf::from(std::env::var_os("CHRONOS_TEST_INIT_ROOT").unwrap());
        let mut start = [0_u8; 1];
        std::io::stdin().read_exact(&mut start).unwrap();
        if start == [2] {
            let path = root.join("vault/showcase-00.parquet");
            publish_demo_fixture(&path, 16_384, |file| {
                file.write_all(&[0; 1024])?;
                file.sync_all()?;
                std::process::exit(73);
            })
            .unwrap();
            panic!("interruption fixture was not executed");
        }
        assert_eq!(start, [1]);
        HealthService::new(root).initialize_demo().unwrap();
    }

    fn initialization_process(root: &Path) -> std::process::Child {
        std::process::Command::new(std::env::current_exe().unwrap())
            .args([
                "--exact",
                "health::initialization_tests::initialization_process_child",
                "--ignored",
            ])
            .env("CHRONOS_TEST_INIT_ROOT", root)
            .stdin(std::process::Stdio::piped())
            .spawn()
            .unwrap()
    }

    fn await_initializer(child: &mut std::process::Child) -> std::process::ExitStatus {
        let deadline = Instant::now() + Duration::from_secs(10);
        loop {
            if let Some(status) = child.try_wait().unwrap() {
                return status;
            }
            if Instant::now() >= deadline {
                child.kill().unwrap();
                child.wait().unwrap();
                panic!("initializer deadline");
            }
            std::thread::sleep(Duration::from_millis(5));
        }
    }

    #[test]
    fn independent_processes_seed_exactly_once() {
        let root = tempfile::tempdir().unwrap();
        let mut children: Vec<_> = (0..6)
            .map(|_| initialization_process(root.path()))
            .collect();
        for child in &mut children {
            child.stdin.take().unwrap().write_all(&[1]).unwrap();
        }
        let statuses: Vec<_> = children.iter_mut().map(await_initializer).collect();
        assert!(
            statuses.iter().all(std::process::ExitStatus::success),
            "{statuses:?}"
        );
        let db = Connection::open(root.path().join("chronos-showcase.db")).unwrap();
        let counts: (i64, i64) = db
            .query_row(
                "SELECT count(*),count(DISTINCT payload) FROM demo_events",
                [],
                |r| Ok((r.get(0)?, r.get(1)?)),
            )
            .unwrap();
        assert_eq!(counts, (240, 240));
    }

    #[test]
    fn interrupted_process_does_not_publish_partial_vault_fixture() {
        let root = tempfile::tempdir().unwrap();
        let vault = root.path().join("vault");
        fs::create_dir(&vault).unwrap();
        let unrelated = vault.join("user.parquet");
        fs::write(&unrelated, b"keep").unwrap();
        let final_path = vault.join("showcase-00.parquet");
        let mut child = initialization_process(root.path());
        child.stdin.take().unwrap().write_all(&[2]).unwrap();
        assert_eq!(await_initializer(&mut child).code(), Some(73));
        assert!(!final_path.exists());
        let service = HealthService::new(root.path());
        service.initialize_demo().unwrap();
        assert_eq!(fs::read(&final_path).unwrap(), vec![0; 16_384]);
        assert_eq!(fs::read(&unrelated).unwrap(), b"keep");
        assert_eq!(service.snapshot().unwrap().vault.parquet_file_count, 5);
    }
}

fn storage(error: impl std::fmt::Display) -> ChronosError {
    ChronosError::Storage(error.to_string())
}

#[cfg(test)]
mod tests {
    use super::*;
    use tempfile::tempdir;

    #[test]
    fn benchmark_honors_preexisting_cancellation() {
        let temp = tempdir().expect("tempdir");
        let service = HealthService::new(temp.path());
        let token = CancellationToken::new();
        token.cancel();
        assert!(matches!(
            service.benchmark_cancelable(50, &token),
            Err(ChronosError::Cancelled)
        ));
    }

    #[test]
    fn cached_reads_are_coalesced_and_maintenance_invalidates() {
        let temp = tempdir().unwrap();
        let service = HealthService::new(temp.path());
        service.initialize_demo().unwrap();
        let first = service.cached_snapshot(Duration::from_secs(60)).unwrap();
        fs::write(service.vault_path.join("new.parquet"), b"test").unwrap();
        let cached = service
            .clone()
            .cached_snapshot(Duration::from_secs(60))
            .unwrap();
        assert_eq!(first.captured_at, cached.captured_at);
        assert_eq!(cached.vault.parquet_file_count, 4);
        service.checkpoint_wal().unwrap();
        let fresh = service.cached_snapshot(Duration::from_secs(60)).unwrap();
        assert_eq!(fresh.vault.parquet_file_count, 5);
    }

    #[test]
    fn recording_rolls_back_both_metrics_on_failure() {
        let temp = tempdir().unwrap();
        let service = HealthService::new(temp.path());
        service.initialize_demo().unwrap();
        let conn = service.connection().unwrap();
        conn.execute_batch(
            "CREATE TRIGGER reject_vault BEFORE INSERT ON vault_metrics
             BEGIN SELECT RAISE(ABORT, 'test failure'); END;",
        )
        .unwrap();
        assert!(service.record_snapshot().is_err());
        assert_eq!(
            scalar(&conn, "SELECT COUNT(*) FROM nest_metrics").unwrap(),
            0
        );
        assert_eq!(
            scalar(&conn, "SELECT COUNT(*) FROM vault_metrics").unwrap(),
            0
        );

        conn.execute_batch("DROP TRIGGER reject_vault;").unwrap();
        service.record_snapshot().unwrap();
        assert_eq!(
            scalar(&conn, "SELECT COUNT(*) FROM nest_metrics").unwrap(),
            1
        );
        assert_eq!(
            scalar(&conn, "SELECT COUNT(*) FROM vault_metrics").unwrap(),
            1
        );
    }

    #[test]
    fn recording_invalidates_cached_row_counts() {
        let temp = tempdir().unwrap();
        let service = HealthService::new(temp.path());
        service.initialize_demo().unwrap();
        let before = service.cached_snapshot(Duration::from_secs(60)).unwrap();
        service.record_snapshot().unwrap();
        let after = service.cached_snapshot(Duration::from_secs(60)).unwrap();
        assert_eq!(after.database.total_rows, before.database.total_rows + 2);
    }

    #[test]
    fn inspection_does_not_recreate_missing_database() {
        let temp = tempdir().unwrap();
        let service = HealthService::new(temp.path());
        service.initialize_demo().unwrap();
        service.cached_snapshot(Duration::from_secs(60)).unwrap();
        fs::remove_file(&service.db_path).unwrap();
        assert!(service.snapshot().is_err());
        assert!(service.cached_snapshot(Duration::from_secs(60)).is_err());
        assert!(service.benchmark(1).is_err());
        assert!(!service.db_path.exists());
    }

    #[test]
    fn sqlite_prefix_filter_does_not_exclude_user_tables() {
        let temp = tempdir().unwrap();
        let service = HealthService::new(temp.path());
        service.initialize_demo().unwrap();
        let before = service.snapshot().unwrap();
        service
            .connection()
            .unwrap()
            .execute_batch(
                "CREATE TABLE sqliteExample (value INTEGER); INSERT INTO sqliteExample VALUES (1);",
            )
            .unwrap();
        let after = service.snapshot().unwrap();
        assert_eq!(after.database.table_count, before.database.table_count + 1);
        assert_eq!(after.database.total_rows, before.database.total_rows + 1);
    }

    #[cfg(unix)]
    #[test]
    fn wal_path_preserves_non_utf8_components() {
        use std::os::unix::ffi::OsStrExt;
        let path = Path::new(std::ffi::OsStr::from_bytes(b"/tmp/db\xff"));
        assert_eq!(wal_path(path).as_os_str().as_bytes(), b"/tmp/db\xff-wal");
    }

    #[test]
    fn demo_storage_initializes_and_reports_health() {
        let temp = tempdir().expect("tempdir");
        let service = HealthService::new(temp.path());
        service.initialize_demo().expect("initialize");
        let snapshot = service.snapshot().expect("snapshot");
        assert!(snapshot.database.integrity_ok);
        assert!(snapshot.database.total_rows >= 240);
        assert_eq!(snapshot.vault.parquet_file_count, 4);
        assert!(!snapshot
            .database
            .storage_label
            .contains(temp.path().to_string_lossy().as_ref()));
    }
}
