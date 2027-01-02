//! SQLite WAL read/write split connection manager (Phase 1.1).
//!
//! - 1 exclusive write connection (`with_write` / `transaction` / `with_conn`).
//! - 3 read-only connections (`SQLITE_OPEN_READ_ONLY`) for file-backed DBs so
//!   heatmaps, overviews, lists and analytics run concurrently without blocking
//!   writes (`with_read`).
//! - Every connection enforces `foreign_keys = ON`, `busy_timeout = 5000`, and
//!   `cache_size = -4000` (4 MB cap per connection).
//! - Exposes `checkpoint_and_shrink` for post-sync, idle and shutdown cleanup.

pub mod migrator;
pub mod query;

use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicUsize, Ordering};
use std::sync::{Arc, Mutex, MutexGuard};

use rusqlite::{Connection, OpenFlags};

use crate::infra::db::migrator::{read_user_version, run_migrations};
use crate::infra::error::{AppError, AppResult};

const READ_POOL_SIZE: usize = 3;

/// Shared SQLite handle supporting WAL read/write separation.
#[derive(Clone)]
pub struct Database {
    write_conn: Arc<Mutex<Connection>>,
    read_pool: Arc<Vec<Mutex<Connection>>>,
    read_cursor: Arc<AtomicUsize>,
    db_path: Option<PathBuf>,
}

impl Database {
    /// Open (or create) a file-backed SQLite database, run `PRAGMA user_version`
    /// migrations (with `.bak` backup before upgrading), enable WAL, and open
    /// the read-only connection pool.
    pub fn open(path: impl AsRef<Path>) -> AppResult<Self> {
        let path = path.as_ref().to_path_buf();
        if let Some(parent) = path.parent() {
            std::fs::create_dir_all(parent)?;
        }

        let mut writer = Connection::open(&path)?;
        configure_connection(&writer, true)?;
        run_migrations(&mut writer, Some(&path))?;

        let mut readers = Vec::with_capacity(READ_POOL_SIZE);
        for _ in 0..READ_POOL_SIZE {
            let reader = Connection::open_with_flags(
                &path,
                OpenFlags::SQLITE_OPEN_READ_ONLY | OpenFlags::SQLITE_OPEN_NO_MUTEX,
            )?;
            configure_connection(&reader, false)?;
            readers.push(Mutex::new(reader));
        }

        Ok(Self {
            write_conn: Arc::new(Mutex::new(writer)),
            read_pool: Arc::new(readers),
            read_cursor: Arc::new(AtomicUsize::new(0)),
            db_path: Some(path),
        })
    }

    /// In-memory database for unit/integration tests. Uses the single shared
    /// connection for both reads and writes since `:memory:` is per-connection.
    pub fn open_in_memory() -> AppResult<Self> {
        let mut conn = Connection::open_in_memory()?;
        configure_connection(&conn, false)?;
        run_migrations(&mut conn, None)?;
        Ok(Self {
            write_conn: Arc::new(Mutex::new(conn)),
            read_pool: Arc::new(Vec::new()),
            read_cursor: Arc::new(AtomicUsize::new(0)),
            db_path: None,
        })
    }

    /// Lock the exclusive write connection. A poisoned mutex becomes a readable
    /// `BUG_LOCK_POISONED` error instead of a panic.
    pub fn lock(&self) -> AppResult<MutexGuard<'_, Connection>> {
        self.write_conn.lock().map_err(|_| {
            AppError::bug(
                "BUG_LOCK_POISONED",
                "数据库写连接锁状态异常，请重启应用后重试",
                "请重启 Mimir 以恢复数据库连接状态",
            )
        })
    }

    /// Run a closure on the exclusive write connection (compatible alias for
    /// [`Self::with_write`]).
    pub fn with_conn<T>(&self, f: impl FnOnce(&Connection) -> AppResult<T>) -> AppResult<T> {
        self.with_write(f)
    }

    /// Run a closure on the exclusive write connection.
    pub fn with_write<T>(&self, f: impl FnOnce(&Connection) -> AppResult<T>) -> AppResult<T> {
        let guard = self.lock()?;
        f(&guard)
    }

    /// Run a read-only closure on one of the WAL read-only pool connections
    /// (falls back to the writer for in-memory test databases).
    pub fn with_read<T>(&self, f: impl FnOnce(&Connection) -> AppResult<T>) -> AppResult<T> {
        if self.read_pool.is_empty() {
            return self.with_write(f);
        }
        let idx = self.read_cursor.fetch_add(1, Ordering::Relaxed) % self.read_pool.len();
        let slot = match self.read_pool.get(idx) {
            Some(slot) => slot,
            None => return self.with_write(f),
        };
        let guard = slot.lock().map_err(|_| {
            AppError::bug(
                "BUG_LOCK_POISONED",
                "数据库只读连接锁状态异常，请重启应用后重试",
                "请重启 Mimir 以恢复数据库连接池",
            )
        })?;
        f(&guard)
    }

    /// Run a closure inside a SQLite transaction on the exclusive write
    /// connection, committing only on `Ok`.
    pub fn transaction<T>(
        &self,
        f: impl FnOnce(&rusqlite::Transaction<'_>) -> AppResult<T>,
    ) -> AppResult<T> {
        let mut guard = self.lock()?;
        let tx = guard.transaction()?;
        let value = f(&tx)?;
        tx.commit()?;
        Ok(value)
    }

    /// Truncate the WAL file and shrink SQLite memory caches across writer and
    /// read pool connections (called after sync, during idle, and on exit).
    pub fn checkpoint_and_shrink(&self) {
        if let Ok(guard) = self.write_conn.lock() {
            let _ = guard.execute_batch("PRAGMA wal_checkpoint(TRUNCATE); PRAGMA shrink_memory;");
        }
        for slot in self.read_pool.iter() {
            if let Ok(guard) = slot.lock() {
                let _ = guard.execute_batch("PRAGMA shrink_memory;");
            }
        }
    }

    /// Current SQLite `PRAGMA user_version`.
    pub fn user_version(&self) -> AppResult<u32> {
        self.with_read(read_user_version)
    }

    /// Backing file path (if file-backed).
    pub fn path(&self) -> Option<&Path> {
        self.db_path.as_deref()
    }

    /// Current size of the `<db>-wal` file in bytes (`0` if absent or in-memory).
    pub fn wal_size_bytes(&self) -> u64 {
        let Some(path) = &self.db_path else {
            return 0;
        };
        let mut wal_os = path.as_os_str().to_os_string();
        wal_os.push("-wal");
        std::fs::metadata(PathBuf::from(wal_os))
            .map(|meta| meta.len())
            .unwrap_or(0)
    }
}

fn configure_connection(conn: &Connection, enable_wal: bool) -> AppResult<()> {
    conn.execute_batch(
        "PRAGMA foreign_keys = ON;
         PRAGMA busy_timeout = 5000;
         PRAGMA cache_size = -16000;
         PRAGMA temp_store = MEMORY;
         PRAGMA mmap_size = 67108864;",
    )?;
    if enable_wal {
        let _ = conn.query_row("PRAGMA journal_mode = WAL", [], |row| {
            row.get::<_, String>(0)
        });
        let _ = conn.execute_batch("PRAGMA synchronous = NORMAL;");
    }
    Ok(())
}
