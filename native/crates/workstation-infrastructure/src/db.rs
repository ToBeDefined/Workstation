use rusqlite::{Connection, OpenFlags};
use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, AtomicU64, Ordering};
use tokio::sync::{Semaphore, mpsc, oneshot};

mod schema;

use schema::init_schema;

const READ_POOL_SIZE: usize = 4;

type Job = Box<dyn FnOnce(&mut Connection) + Send>;

enum DbCommand {
    Job(Job),
    Close,
}

struct DbInner {
    tx: mpsc::Sender<DbCommand>,
    thread: parking_lot::Mutex<Option<std::thread::JoinHandle<()>>>,
    read_pool: parking_lot::Mutex<Vec<Connection>>,
    read_sem: Arc<Semaphore>,
    read_pool_size: usize,
    read_closed: AtomicBool,
    read_count: AtomicU64,
    run_count: AtomicU64,
    is_in_memory: bool,
    pub path: PathBuf,
}

enum DbMode {
    File(PathBuf),
    InMemory,
}

#[derive(Clone)]
pub struct Db {
    inner: Arc<DbInner>,
}

fn open_read_connection(path: &Path) -> anyhow::Result<Connection> {
    let conn = Connection::open_with_flags(
        path,
        OpenFlags::SQLITE_OPEN_READ_ONLY | OpenFlags::SQLITE_OPEN_NO_MUTEX,
    )?;
    conn.execute_batch(
        "PRAGMA query_only=ON;
         PRAGMA busy_timeout=5000;
         PRAGMA cache_size=-16384;
         PRAGMA mmap_size=67108864;",
    )?;
    Ok(conn)
}

impl Db {
    pub async fn open(path: &Path) -> anyhow::Result<Self> {
        if let Some(parent) = path.parent() {
            std::fs::create_dir_all(parent)?;
        }
        Self::open_with_mode(DbMode::File(path.to_path_buf())).await
    }

    pub async fn open_in_memory() -> anyhow::Result<Self> {
        Self::open_with_mode(DbMode::InMemory).await
    }

    async fn open_with_mode(mode: DbMode) -> anyhow::Result<Self> {
        let is_in_memory = matches!(mode, DbMode::InMemory);
        let db_path = match &mode {
            DbMode::File(path) => path.clone(),
            DbMode::InMemory => PathBuf::from(":memory:"),
        };
        let (tx, mut rx) = mpsc::channel::<DbCommand>(1024);
        let (ready_tx, ready_rx) = oneshot::channel::<anyhow::Result<()>>();

        let handle = std::thread::Builder::new()
            .name("workstation-sqlite-writer".into())
            .spawn(move || {
                let init = (|| -> anyhow::Result<Connection> {
                    let conn = match &mode {
                        DbMode::File(thread_path) => {
                            let conn = Connection::open(thread_path)?;
                            conn.execute_batch(
                                "PRAGMA busy_timeout=5000;
                                 PRAGMA journal_mode=WAL;
                                 PRAGMA synchronous=NORMAL;
                                 PRAGMA foreign_keys=ON;
                                 PRAGMA cache_size=-32768;
                                 PRAGMA temp_store=FILE;
                                 PRAGMA mmap_size=67108864;
                                 PRAGMA wal_autocheckpoint=1000;
                                 PRAGMA journal_size_limit=16777216;",
                            )?;
                            conn
                        }
                        DbMode::InMemory => {
                            let conn = Connection::open_in_memory()?;
                            conn.execute_batch(
                                "PRAGMA busy_timeout=5000;
                                 PRAGMA foreign_keys=ON;",
                            )?;
                            conn
                        }
                    };
                    init_schema(&conn)?;
                    Ok(conn)
                })();
                let mut conn = match init {
                    Ok(c) => {
                        let _ = ready_tx.send(Ok(()));
                        c
                    }
                    Err(e) => {
                        let _ = ready_tx.send(Err(anyhow::anyhow!("{}", e)));
                        return;
                    }
                };
                while let Some(cmd) = rx.blocking_recv() {
                    match cmd {
                        DbCommand::Job(job) => job(&mut conn),
                        DbCommand::Close => break,
                    }
                }
                if !is_in_memory {
                    let _ = conn.execute_batch("PRAGMA wal_checkpoint(TRUNCATE);");
                }
                let _ = conn.close();
            })?;

        match ready_rx.await? {
            Ok(()) => {
                let (readers, read_pool_size) = if is_in_memory {
                    (Vec::new(), 0)
                } else {
                    let reader_path = db_path.clone();
                    let readers =
                        tokio::task::spawn_blocking(move || -> anyhow::Result<Vec<Connection>> {
                            let mut conns = Vec::with_capacity(READ_POOL_SIZE);
                            for _ in 0..READ_POOL_SIZE {
                                conns.push(open_read_connection(&reader_path)?);
                            }
                            Ok(conns)
                        })
                        .await
                        .map_err(|e| {
                            anyhow::anyhow!("sqlite reader init task panicked: {}", e)
                        })??;
                    (readers, READ_POOL_SIZE)
                };

                Ok(Self {
                    inner: Arc::new(DbInner {
                        tx,
                        thread: parking_lot::Mutex::new(Some(handle)),
                        read_pool: parking_lot::Mutex::new(readers),
                        read_sem: Arc::new(Semaphore::new(read_pool_size)),
                        read_pool_size,
                        read_closed: AtomicBool::new(false),
                        read_count: AtomicU64::new(0),
                        run_count: AtomicU64::new(0),
                        is_in_memory,
                        path: db_path,
                    }),
                })
            }
            Err(e) => Err(e),
        }
    }

    pub fn path(&self) -> &Path {
        &self.inner.path
    }

    pub fn read_count(&self) -> u64 {
        self.inner.read_count.load(Ordering::Relaxed)
    }

    pub fn reset_read_count(&self) {
        self.inner.read_count.store(0, Ordering::Relaxed);
    }

    pub fn run_count(&self) -> u64 {
        self.inner.run_count.load(Ordering::Relaxed)
    }

    pub fn reset_run_count(&self) {
        self.inner.run_count.store(0, Ordering::Relaxed);
    }

    pub(crate) async fn run<F, T>(&self, f: F) -> anyhow::Result<T>
    where
        F: FnOnce(&mut Connection) -> anyhow::Result<T> + Send + 'static,
        T: Send + 'static,
    {
        self.inner.run_count.fetch_add(1, Ordering::Relaxed);
        let (tx, rx) = oneshot::channel();
        self.inner
            .tx
            .send(DbCommand::Job(Box::new(move |conn| {
                let _ = tx.send(f(conn));
            })))
            .await
            .map_err(|_| anyhow::anyhow!("sqlite worker is closed"))?;
        rx.await
            .map_err(|_| anyhow::anyhow!("sqlite worker dropped reply"))?
    }

    pub(crate) async fn read<F, T>(&self, f: F) -> anyhow::Result<T>
    where
        F: FnOnce(&mut Connection) -> anyhow::Result<T> + Send + 'static,
        T: Send + 'static,
    {
        if self.inner.read_closed.load(Ordering::Acquire) {
            return Err(anyhow::anyhow!("sqlite read pool is closed"));
        }
        self.inner.read_count.fetch_add(1, Ordering::Relaxed);
        if self.inner.is_in_memory {
            return self.run(f).await;
        }
        let permit = self
            .inner
            .read_sem
            .clone()
            .acquire_owned()
            .await
            .map_err(|_| anyhow::anyhow!("sqlite read pool is closed"))?;
        if self.inner.read_closed.load(Ordering::Acquire) {
            return Err(anyhow::anyhow!("sqlite read pool is closed"));
        }
        let inner = self.inner.clone();
        tokio::task::spawn_blocking(move || {
            let _permit = permit;
            if inner.read_closed.load(Ordering::Acquire) {
                return Err(anyhow::anyhow!("sqlite read pool is closed"));
            }
            let mut conn = match inner.read_pool.lock().pop() {
                Some(c) => c,
                None => open_read_connection(&inner.path)?,
            };
            let res = f(&mut conn);
            if inner.read_closed.load(Ordering::Acquire) {
                let _ = conn.close();
            } else {
                inner.read_pool.lock().push(conn);
            }
            res
        })
        .await
        .map_err(|e| anyhow::anyhow!("sqlite read worker panicked: {}", e))?
    }

    pub async fn close(&self) {
        let handle = self.inner.thread.lock().take();
        if let Some(h) = handle {
            // Drain all in-flight read-pool queries and close every reader connection before
            // checkpointing the WAL so PRAGMA wal_checkpoint(TRUNCATE) does not hit SQLITE_BUSY.
            self.inner.read_closed.store(true, Ordering::SeqCst);
            let permits = if self.inner.read_pool_size > 0 {
                self.inner
                    .read_sem
                    .acquire_many(self.inner.read_pool_size as u32)
                    .await
                    .ok()
            } else {
                None
            };
            self.inner.read_sem.close();
            let conns = std::mem::take(&mut *self.inner.read_pool.lock());
            if !conns.is_empty() {
                let _ = tokio::task::spawn_blocking(move || {
                    for conn in conns {
                        let _ = conn.close();
                    }
                })
                .await;
            }
            drop(permits);

            // Signal the writer thread to exit so it runs a single WAL checkpoint,
            // closes the SQLite connection, and releases all file locks before close() returns.
            let _ = self.inner.tx.send(DbCommand::Close).await;
            let _ = tokio::task::spawn_blocking(move || {
                let _ = h.join();
            })
            .await;
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::collections::HashSet;

    fn table_columns(conn: &Connection, table: &str) -> HashSet<String> {
        let mut stmt = conn
            .prepare(&format!("PRAGMA table_info({})", table))
            .expect("table_info");
        stmt.query_map([], |r| r.get::<_, String>(1))
            .expect("query columns")
            .flatten()
            .collect()
    }

    #[tokio::test]
    async fn open_in_memory_initializes_schema_pragmas_and_read_path() {
        let db = Db::open_in_memory().await.expect("open in-memory db");
        assert_eq!(db.path(), Path::new(":memory:"));

        let (fk, user_version, tables): (i64, i64, HashSet<String>) = db
            .run(|conn| {
                let fk: i64 = conn.query_row("PRAGMA foreign_keys;", [], |r| r.get(0))?;
                let user_version: i64 = conn.query_row("PRAGMA user_version;", [], |r| r.get(0))?;
                let mut stmt =
                    conn.prepare("SELECT name FROM sqlite_master WHERE type = 'table'")?;
                let tables: HashSet<String> = stmt
                    .query_map([], |r| r.get::<_, String>(0))?
                    .flatten()
                    .collect();
                Ok((fk, user_version, tables))
            })
            .await
            .expect("inspect schema");

        assert_eq!(fk, 1);
        assert_eq!(user_version, 3);
        for expected in [
            "meta",
            "tasks",
            "runs",
            "events",
            "gates",
            "task_specs",
            "workflow_nodes",
            "workflow_graph_versions",
            "workflow_idempotency",
            "checkpoints",
            "policy_rules",
        ] {
            assert!(tables.contains(expected), "missing table {expected}");
        }

        // Writes through `run` must be visible through `read` on the same in-memory connection.
        db.run(|conn| {
            conn.execute("INSERT INTO meta(key, value) VALUES ('probe', 'ok')", [])?;
            Ok(())
        })
        .await
        .expect("insert probe");

        let probe: String = db
            .read(|conn| {
                Ok(
                    conn.query_row("SELECT value FROM meta WHERE key = 'probe'", [], |r| {
                        r.get(0)
                    })?,
                )
            })
            .await
            .expect("read probe");
        assert_eq!(probe, "ok");

        db.close().await;
        assert!(db.read(|_| Ok(())).await.is_err());
    }

    #[tokio::test]
    async fn open_file_backed_db_in_tempdir_enables_wal_and_read_pool() {
        let dir = tempfile::tempdir().expect("tempdir");
        let db_path = dir.path().join("nested").join("workstation.db");

        let db = Db::open(&db_path).await.expect("open file db");
        assert_eq!(db.path(), db_path.as_path());
        assert!(db_path.exists());

        let (journal_mode, user_version): (String, i64) = db
            .run(|conn| {
                let jm: String = conn.query_row("PRAGMA journal_mode;", [], |r| r.get(0))?;
                let uv: i64 = conn.query_row("PRAGMA user_version;", [], |r| r.get(0))?;
                conn.execute("INSERT INTO meta(key, value) VALUES ('disk', 'yes')", [])?;
                Ok((jm, uv))
            })
            .await
            .expect("check wal");

        assert_eq!(journal_mode.to_ascii_lowercase(), "wal");
        assert_eq!(user_version, 3);

        let disk_val: String = db
            .read(|conn| {
                Ok(
                    conn.query_row("SELECT value FROM meta WHERE key = 'disk'", [], |r| {
                        r.get(0)
                    })?,
                )
            })
            .await
            .expect("read via pool");
        assert_eq!(disk_val, "yes");

        db.close().await;
    }

    #[test]
    fn init_schema_upgrades_legacy_tables_backfills_gates_and_cleans_meta() {
        let conn = Connection::open_in_memory().expect("open conn");

        // Create legacy schemas missing columns added via ensure_column.
        conn.execute_batch(
            "
            CREATE TABLE meta (key TEXT PRIMARY KEY, value TEXT NOT NULL);
            INSERT INTO meta(key, value) VALUES
                ('wf_mut:abc', '1'),
                ('wf_budget_done:t1', '1'),
                ('wf_budget_last:t1', '100'),
                ('keep_me', 'yes');

            CREATE TABLE tasks (
                id TEXT PRIMARY KEY,
                title TEXT NOT NULL,
                objective TEXT NOT NULL,
                status TEXT NOT NULL,
                mode TEXT NOT NULL,
                driver_kind TEXT NOT NULL,
                cwd TEXT NOT NULL,
                effective_cwd TEXT NOT NULL,
                workspace_mode TEXT NOT NULL,
                isolation_mode TEXT NOT NULL,
                autonomy_profile TEXT NOT NULL,
                created_at INTEGER NOT NULL,
                updated_at INTEGER NOT NULL,
                idempotency_key TEXT,
                thread_id TEXT,
                parent_task_id TEXT
            );
            INSERT INTO tasks(
                id, title, objective, status, mode, driver_kind, cwd, effective_cwd,
                workspace_mode, isolation_mode, autonomy_profile, created_at, updated_at
            ) VALUES ('t1', 'legacy', 'obj', 'ready', 'workflow', 'codex', '/tmp', '/tmp', 'shared', 'none', 'balanced', 1, 2);

            CREATE TABLE task_specs (
                task_id TEXT PRIMARY KEY,
                mobile_spec_json TEXT,
                workflow_spec_json TEXT,
                updated_at INTEGER NOT NULL
            );
            INSERT INTO task_specs(task_id, workflow_spec_json, updated_at) VALUES ('t1', '{}', 2);

            CREATE TABLE gates (
                id TEXT PRIMARY KEY,
                task_id TEXT,
                kind TEXT NOT NULL,
                status TEXT NOT NULL,
                title TEXT NOT NULL,
                summary TEXT NOT NULL DEFAULT '',
                risk_class TEXT NOT NULL DEFAULT 'medium',
                action_digest TEXT NOT NULL,
                choices_json TEXT NOT NULL,
                recommended TEXT,
                revision INTEGER NOT NULL DEFAULT 1,
                choice TEXT,
                context_json TEXT NOT NULL DEFAULT '{}',
                created_at INTEGER NOT NULL,
                resolved_at INTEGER,
                idempotency_key TEXT
            );
            INSERT INTO gates(id, task_id, kind, status, title, action_digest, choices_json, created_at, resolved_at) VALUES
                ('g-open', 't1', 'workflow_approval', 'open', 'Open gate', 'd1', '[]', 10, NULL),
                ('g-resolved', 't1', 'workflow_approval', 'resolved', 'Resolved gate', 'd2', '[]', 11, 1234),
                ('g-cancelled', 't1', 'workflow_approval', 'cancelled', 'Cancelled gate', 'd3', '[]', 12, NULL);
            ",
        )
        .expect("seed legacy schema");

        init_schema(&conn).expect("run migration");

        let task_cols = table_columns(&conn, "tasks");
        assert!(task_cols.contains("workflow_graph_version"));
        assert!(task_cols.contains("archived_at"));
        assert!(task_cols.contains("model"));
        assert!(task_cols.contains("reasoning_effort"));
        assert!(task_cols.contains("worktree_repo_root"));
        assert!(task_cols.contains("worktree_path"));
        assert!(task_cols.contains("pr_provider"));
        assert!(task_cols.contains("pr_url"));
        assert!(task_cols.contains("pr_number"));
        assert!(task_cols.contains("pr_head_sha"));
        assert!(task_cols.contains("ci_status"));

        let spec_cols = table_columns(&conn, "task_specs");
        assert!(spec_cols.contains("source_template_id"));
        assert!(spec_cols.contains("source_template_version"));
        assert!(spec_cols.contains("layout_json"));

        let gate_cols = table_columns(&conn, "gates");
        assert!(gate_cols.contains("consumed_at"));

        let (gv, archived_at, model, reasoning_effort): (i64, Option<i64>, Option<String>, Option<String>) = conn
            .query_row(
                "SELECT workflow_graph_version, archived_at, model, reasoning_effort FROM tasks WHERE id = 't1'",
                [],
                |r| Ok((r.get(0)?, r.get(1)?, r.get(2)?, r.get(3)?)),
            )
            .expect("query migrated task");
        assert_eq!(gv, 1);
        assert_eq!(archived_at, None);
        assert_eq!(model, None);
        assert_eq!(reasoning_effort, None);

        let layout_json: String = conn
            .query_row(
                "SELECT layout_json FROM task_specs WHERE task_id = 't1'",
                [],
                |r| r.get(0),
            )
            .expect("query migrated task_specs");
        assert_eq!(layout_json, "{}");

        let gate_consumed = |id: &str| -> Option<i64> {
            conn.query_row(
                "SELECT consumed_at FROM gates WHERE id = ?1",
                rusqlite::params![id],
                |r| r.get(0),
            )
            .expect("query gate consumed_at")
        };
        assert_eq!(gate_consumed("g-open"), None);
        assert_eq!(gate_consumed("g-resolved"), Some(1234));
        assert_eq!(gate_consumed("g-cancelled"), Some(0));

        let mut stmt = conn
            .prepare("SELECT key FROM meta ORDER BY key ASC")
            .expect("query meta");
        let meta_keys: Vec<String> = stmt
            .query_map([], |r| r.get::<_, String>(0))
            .expect("map meta")
            .flatten()
            .collect();
        assert!(!meta_keys.iter().any(|k| k.starts_with("wf_mut:")));
        assert!(!meta_keys.iter().any(|k| k.starts_with("wf_budget_done:")));
        assert!(!meta_keys.iter().any(|k| k.starts_with("wf_budget_last:")));
        assert!(meta_keys.contains(&"keep_me".to_string()));
        assert!(meta_keys.contains(&"schema_version".to_string()));

        // Re-running init_schema on an already-migrated DB must be idempotent.
        init_schema(&conn).expect("idempotent second init_schema");
    }

    #[test]
    fn init_schema_backfills_legacy_events_into_events_fts_idempotently() {
        let conn = Connection::open_in_memory().expect("open conn");
        conn.execute_batch(
            "
            CREATE TABLE meta (key TEXT PRIMARY KEY, value TEXT NOT NULL);
            CREATE TABLE tasks (
                id TEXT PRIMARY KEY,
                title TEXT NOT NULL,
                objective TEXT NOT NULL,
                status TEXT NOT NULL,
                mode TEXT NOT NULL,
                driver_kind TEXT NOT NULL,
                cwd TEXT NOT NULL,
                effective_cwd TEXT NOT NULL,
                workspace_mode TEXT NOT NULL,
                isolation_mode TEXT NOT NULL,
                autonomy_profile TEXT NOT NULL,
                created_at INTEGER NOT NULL,
                updated_at INTEGER NOT NULL,
                idempotency_key TEXT,
                thread_id TEXT,
                parent_task_id TEXT
            );
            INSERT INTO tasks(
                id, title, objective, status, mode, driver_kind, cwd, effective_cwd,
                workspace_mode, isolation_mode, autonomy_profile, created_at, updated_at
            ) VALUES ('t-legacy', 'Legacy task', 'fix auth', 'done', 'autonomy', 'omp-rpc', '/tmp', '/tmp', 'shared', 'none', 'A2', 1, 2);
            CREATE TABLE events (
                seq INTEGER PRIMARY KEY AUTOINCREMENT,
                task_id TEXT,
                task_seq INTEGER NOT NULL DEFAULT 0,
                run_id TEXT,
                kind TEXT NOT NULL,
                ts INTEGER NOT NULL,
                payload_json TEXT NOT NULL
            );
            INSERT INTO events(task_id, task_seq, run_id, kind, ts, payload_json)
            VALUES ('t-legacy', 1, NULL, 'agent_message', 100, '{\"text\":\"LegacyBackfillNeedle777\"}');
            ",
        )
        .expect("seed legacy events");

        init_schema(&conn).expect("upgrade and backfill");
        let res = crate::events::search_tasks_and_events_conn(
            &conn,
            "LegacyBackfillNeedle777",
            Some(10),
            true,
            true,
        )
        .expect("search backfilled events");
        assert_eq!(res.events.len(), 1);
        assert_eq!(res.events[0].task_id, "t-legacy");
        assert!(res.events[0].snippet.contains("LegacyBackfillNeedle777"));

        // Second init_schema is idempotent and does not duplicate FTS rows.
        init_schema(&conn).expect("second init_schema");
        let res2 = crate::events::search_tasks_and_events_conn(
            &conn,
            "LegacyBackfillNeedle777",
            Some(10),
            true,
            true,
        )
        .expect("search after second init");
        assert_eq!(res2.events.len(), 1);
    }
}
