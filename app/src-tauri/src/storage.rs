//! Local SQLite database in the user's app data folder (never leaves the machine).
//!
//! The schema is versioned with `PRAGMA user_version`. Migrations only ever get
//! appended: each runs once, in its own transaction, so an upgrade never loses
//! data. A database written by a newer app version is refused rather than
//! guessed at, so downgrading the app cannot corrupt it.

use std::path::Path;
use std::sync::Mutex;

use rusqlite::{Connection, OptionalExtension, Transaction, params};

/// One schema upgrade: plain SQL, or Rust code for data conversions.
pub enum Step {
    Sql(&'static str),
    Rust(fn(&Transaction) -> rusqlite::Result<()>),
}

/// Append only. Index + 1 is the schema version after the migration runs.
const MIGRATIONS: &[Step] = &[
    // v1: key/value settings and focus profiles (profile body stored as JSON).
    Step::Sql(
        "CREATE TABLE settings (
             key   TEXT PRIMARY KEY,
             value TEXT NOT NULL
         );
         CREATE TABLE profiles (
             id      INTEGER PRIMARY KEY,
             name    TEXT NOT NULL UNIQUE,
             builtin INTEGER NOT NULL DEFAULT 0,
             data    TEXT NOT NULL
         );",
    ),
    // v2: session log (completed / ended early / interrupted / skipped).
    Step::Sql(
        "CREATE TABLE sessions (
             id         INTEGER PRIMARY KEY,
             at_ms      INTEGER NOT NULL,
             local_date TEXT NOT NULL,
             kind       TEXT NOT NULL,
             amount_ms  INTEGER NOT NULL DEFAULT 0
         );
         CREATE INDEX sessions_by_date ON sessions (local_date, kind);",
    ),
    // v3: service library, seeded once with the built-in templates (a
    // template the user deletes later is not brought back).
    Step::Rust(crate::service_store::migrate_v3),
    // v4: profiles tick services instead of listing sites and programs.
    Step::Rust(crate::profiles::migrate_v4),
    // v5: edits to time-limited services waiting until tomorrow.
    Step::Sql(crate::service_pending::MIGRATION_V5),
    // v6: local log of interceptions and unlocks.
    Step::Sql(crate::block_log::MIGRATION_V6),
    // v7: time focused in each round, for the weekly stats.
    Step::Sql(crate::sessions::MIGRATION_V7),
    // v8: imported calendars and their events.
    Step::Sql(crate::calendar_store::MIGRATION_V8),
    // v9: calendar keyword rules and the user's own events.
    Step::Sql(crate::calendar_store::MIGRATION_V9),
    // v10: when each calendar holiday first became one (open hours use it
    // only from the next day).
    Step::Sql(crate::holiday_eligibility::MIGRATION_V10),
    // v11: tasks for daily planning.
    Step::Sql(crate::plan_tasks::MIGRATION_V11),
    // v12: dates whose planning times differ from the usual.
    Step::Sql(crate::plan_settings::MIGRATION_V12),
    // v13: the confirmed plan (blocks accepted from proposals).
    Step::Sql(crate::plan_proposals::MIGRATION_V13),
    // v14: the task each focus round was for.
    Step::Sql(crate::sessions::MIGRATION_V14),
    // v15: manual changes to a task's progress.
    Step::Sql(crate::plan_progress::MIGRATION_V15),
];

#[derive(Debug)]
pub enum StorageError {
    Sqlite(rusqlite::Error),
    /// The file was written by a newer version of the app.
    TooNew {
        found: u32,
        supported: u32,
    },
}

impl std::fmt::Display for StorageError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            Self::Sqlite(e) => write!(f, "database error: {e}"),
            Self::TooNew { found, supported } => write!(
                f,
                "database version {found} is newer than this app supports ({supported}); please update the app"
            ),
        }
    }
}

impl std::error::Error for StorageError {}

impl From<rusqlite::Error> for StorageError {
    fn from(e: rusqlite::Error) -> Self {
        Self::Sqlite(e)
    }
}

pub type Result<T> = std::result::Result<T, StorageError>;

pub struct Db(Mutex<Connection>);

impl Db {
    pub fn open(path: &Path) -> Result<Self> {
        if let Some(dir) = path.parent() {
            let _ = std::fs::create_dir_all(dir);
        }
        let conn = Connection::open(path)?;
        conn.pragma_update(None, "journal_mode", "WAL")?;
        Self::init(conn)
    }

    pub fn open_in_memory() -> Result<Self> {
        Self::init(Connection::open_in_memory()?)
    }

    fn init(mut conn: Connection) -> Result<Self> {
        conn.pragma_update(None, "foreign_keys", "ON")?;
        migrate(&mut conn)?;
        Ok(Self(Mutex::new(conn)))
    }

    /// Runs `f` with exclusive access to the connection.
    pub fn with<T>(&self, f: impl FnOnce(&mut Connection) -> Result<T>) -> Result<T> {
        let mut conn = self.0.lock().unwrap_or_else(|e| e.into_inner());
        f(&mut conn)
    }

    pub fn get_setting(&self, key: &str) -> Result<Option<String>> {
        self.with(|c| {
            Ok(
                c.query_row("SELECT value FROM settings WHERE key = ?1", [key], |r| {
                    r.get(0)
                })
                .optional()?,
            )
        })
    }

    pub fn set_setting(&self, key: &str, value: &str) -> Result<()> {
        self.with(|c| {
            c.execute(
                "INSERT INTO settings (key, value) VALUES (?1, ?2)
                 ON CONFLICT(key) DO UPDATE SET value = excluded.value",
                params![key, value],
            )?;
            Ok(())
        })
    }
}

pub fn schema_version(conn: &Connection) -> Result<u32> {
    Ok(conn.pragma_query_value(None, "user_version", |r| r.get(0))?)
}

fn migrate(conn: &mut Connection) -> Result<()> {
    let supported = MIGRATIONS.len() as u32;
    let found = schema_version(conn)?;
    if found > supported {
        return Err(StorageError::TooNew { found, supported });
    }
    for (i, step) in MIGRATIONS.iter().enumerate().skip(found as usize) {
        let tx = conn.transaction()?;
        match step {
            Step::Sql(sql) => tx.execute_batch(sql)?,
            Step::Rust(f) => f(&tx)?,
        }
        tx.pragma_update(None, "user_version", i as u32 + 1)?;
        tx.commit()?;
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn fresh_database_is_migrated_to_latest() {
        let db = Db::open_in_memory().unwrap();
        let v = db.with(|c| schema_version(c)).unwrap();
        assert_eq!(v, MIGRATIONS.len() as u32);
    }

    #[test]
    fn settings_round_trip_and_overwrite() {
        let db = Db::open_in_memory().unwrap();
        assert_eq!(db.get_setting("x").unwrap(), None);
        db.set_setting("x", "1").unwrap();
        db.set_setting("x", "2").unwrap();
        assert_eq!(db.get_setting("x").unwrap().as_deref(), Some("2"));
    }

    #[test]
    fn reopening_keeps_data_and_does_not_rerun_migrations() {
        let dir = std::env::temp_dir().join(format!("sa-test-{}", std::process::id()));
        let path = dir.join("reopen.db");
        let _ = std::fs::remove_dir_all(&dir);
        {
            let db = Db::open(&path).unwrap();
            db.set_setting("kept", "yes").unwrap();
        }
        let db = Db::open(&path).unwrap();
        assert_eq!(db.get_setting("kept").unwrap().as_deref(), Some("yes"));
        drop(db);
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn upgrading_an_older_database_keeps_its_data() {
        let mut conn = Connection::open_in_memory().unwrap();
        let Step::Sql(v1) = MIGRATIONS[0] else {
            panic!("v1 is plain SQL")
        };
        conn.execute_batch(v1).unwrap();
        conn.pragma_update(None, "user_version", 1).unwrap();
        conn.execute(
            "INSERT INTO settings (key, value) VALUES ('old', 'kept')",
            [],
        )
        .unwrap();
        migrate(&mut conn).unwrap();
        assert_eq!(schema_version(&conn).unwrap(), MIGRATIONS.len() as u32);
        let v: String = conn
            .query_row("SELECT value FROM settings WHERE key = 'old'", [], |r| {
                r.get(0)
            })
            .unwrap();
        assert_eq!(v, "kept");
    }

    /// v9 -> v10: holiday records start empty, are filled from the calendar
    /// at the first start, and keep their times over later starts.
    #[test]
    fn upgrading_to_holiday_records_backfills_once() {
        use crate::holiday_eligibility::{eligible_between, sync};
        use chrono::{NaiveDate, NaiveDateTime};

        let day = |d| NaiveDate::from_ymd_opt(2027, 1, d).unwrap();
        let at = |d, h| {
            day(d)
                .and_hms_opt(h, 0, 0)
                .unwrap()
                .and_utc()
                .timestamp_millis()
        };
        let as_utc = |dt: NaiveDateTime| Some(dt.and_utc().timestamp_millis());
        let marks = |db: &Db| -> Vec<(String, i64)> {
            db.with(|c| {
                let mut stmt =
                    c.prepare("SELECT date, since_ms FROM holiday_marks ORDER BY date")?;
                let rows = stmt.query_map([], |r| Ok((r.get(0)?, r.get(1)?)))?;
                Ok(rows.collect::<rusqlite::Result<_>>()?)
            })
            .unwrap()
        };

        let dir = std::env::temp_dir().join(format!("sa-test-v10-{}", std::process::id()));
        let path = dir.join("upgrade.db");
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).unwrap();
        // A database left by the previous version, with the user's own
        // holiday on the 14th and 15th.
        {
            let mut conn = Connection::open(&path).unwrap();
            conn.pragma_update(None, "foreign_keys", "ON").unwrap();
            for (i, step) in MIGRATIONS[..9].iter().enumerate() {
                let tx = conn.transaction().unwrap();
                match step {
                    Step::Sql(sql) => tx.execute_batch(sql).unwrap(),
                    Step::Rust(f) => f(&tx).unwrap(),
                }
                tx.pragma_update(None, "user_version", i as u32 + 1)
                    .unwrap();
                tx.commit().unwrap();
            }
            conn.execute_batch(
                "INSERT INTO calendars (id, name, imported_ms, manual) VALUES (1, '我的行程', 0, 1);
                 INSERT INTO calendar_events
                     (calendar_id, uid, title, location, start_date, end_date, category)
                 VALUES (1, 'own:1', 'Trip', '', '2027-01-14', '2027-01-16', 'holiday');",
            )
            .unwrap();
        }

        // First start of the new version on the 14th.
        let db = Db::open(&path).unwrap();
        assert_eq!(
            db.with(|c| schema_version(c)).unwrap(),
            MIGRATIONS.len() as u32
        );
        assert!(marks(&db).is_empty());
        sync(&db, day(14), at(14, 10)).unwrap();
        assert_eq!(
            marks(&db),
            [
                ("2027-01-14".to_string(), at(14, 10)),
                ("2027-01-15".to_string(), at(14, 10))
            ]
        );
        // Today's holiday counts only from tomorrow, once.
        let eligible = eligible_between(&db, day(13), day(17), as_utc).unwrap();
        assert_eq!(eligible.into_iter().collect::<Vec<_>>(), [day(15)]);
        drop(db);

        // Started again the same evening: nothing changes.
        let db = Db::open(&path).unwrap();
        assert_eq!(
            db.with(|c| schema_version(c)).unwrap(),
            MIGRATIONS.len() as u32
        );
        sync(&db, day(14), at(14, 18)).unwrap();
        assert_eq!(marks(&db)[1], ("2027-01-15".to_string(), at(14, 10)));
        drop(db);

        // And the next morning.
        let db = Db::open(&path).unwrap();
        sync(&db, day(15), at(15, 8)).unwrap();
        let eligible = eligible_between(&db, day(14), day(17), as_utc).unwrap();
        assert_eq!(eligible.into_iter().collect::<Vec<_>>(), [day(15)]);
        assert_eq!(marks(&db)[1], ("2027-01-15".to_string(), at(14, 10)));
        drop(db);
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn foreign_keys_are_on_for_files_and_memory() {
        let on = |db: &Db| {
            db.with(|c| Ok(c.pragma_query_value(None, "foreign_keys", |r| r.get::<_, i64>(0))?))
                .unwrap()
        };
        assert_eq!(on(&Db::open_in_memory().unwrap()), 1);
        let dir = std::env::temp_dir().join(format!("sa-test-fk-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        let db = Db::open(&dir.join("fk.db")).unwrap();
        assert_eq!(on(&db), 1);
        drop(db);
        let _ = std::fs::remove_dir_all(&dir);
    }

    /// Sessions, a task and a confirmed block left by the version before
    /// sessions knew their task.
    #[test]
    fn upgrading_to_session_tasks_keeps_rows_and_stats() {
        use crate::stats::week;
        use chrono::NaiveDate;

        let dir = std::env::temp_dir().join(format!("sa-test-v14-{}", std::process::id()));
        let path = dir.join("upgrade.db");
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).unwrap();
        {
            let mut conn = Connection::open(&path).unwrap();
            conn.pragma_update(None, "foreign_keys", "ON").unwrap();
            for (i, step) in MIGRATIONS[..13].iter().enumerate() {
                let tx = conn.transaction().unwrap();
                match step {
                    Step::Sql(sql) => tx.execute_batch(sql).unwrap(),
                    Step::Rust(f) => f(&tx).unwrap(),
                }
                tx.pragma_update(None, "user_version", i as u32 + 1)
                    .unwrap();
                tx.commit().unwrap();
            }
            conn.execute_batch(
                "INSERT INTO sessions (at_ms, local_date, kind, amount_ms) VALUES
                     (1, '2026-12-07', 'focusCompleted', 0);
                 INSERT INTO sessions (at_ms, local_date, kind, amount_ms, focused_ms) VALUES
                     (2, '2026-12-07', 'focusCompleted', 0, 3000000),
                     (3, '2026-12-07', 'focusEndedEarly', 600000, 1200000),
                     (4, '2026-12-08', 'breakSkipped', 60000, NULL);
                 INSERT INTO tasks (id, title, rounds, priority, created_ms)
                     VALUES (1, '讀論文', 4, 'medium', 0);
                 INSERT INTO plan_blocks (task_id, start_ms, end_ms, rounds, reasons, confirmed_ms)
                     VALUES (1, 10, 20, 2, '[]', 0);",
            )
            .unwrap();
        }
        let monday = NaiveDate::from_ymd_opt(2026, 12, 7).unwrap();
        for _ in 0..2 {
            let db = Db::open(&path).unwrap();
            assert_eq!(
                db.with(|c| schema_version(c)).unwrap(),
                MIGRATIONS.len() as u32
            );
            let tasks: Vec<Option<i64>> = db
                .with(|c| {
                    let mut stmt = c.prepare("SELECT task_id FROM sessions ORDER BY id")?;
                    let rows = stmt.query_map([], |r| r.get(0))?;
                    Ok(rows.collect::<rusqlite::Result<_>>()?)
                })
                .unwrap();
            assert_eq!(tasks, [None; 4]);
            let blocks: i64 = db
                .with(|c| Ok(c.query_row("SELECT COUNT(*) FROM plan_blocks", [], |r| r.get(0))?))
                .unwrap();
            assert_eq!(blocks, 1);
            let d = &week(&db, monday).unwrap().days[0];
            assert_eq!(
                (d.completed, d.ended_early, d.focus_ms),
                (2, 1, 70 * 60_000)
            );
            assert!(
                crate::sessions::focus_completed_by_task(&db)
                    .unwrap()
                    .is_empty()
            );
        }
        let _ = std::fs::remove_dir_all(&dir);
    }

    /// Tasks, linked sessions and a confirmed block left by the version
    /// before manual progress changes.
    #[test]
    fn upgrading_to_manual_progress_keeps_rows() {
        let dir = std::env::temp_dir().join(format!("sa-test-v15-{}", std::process::id()));
        let path = dir.join("upgrade.db");
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).unwrap();
        {
            let mut conn = Connection::open(&path).unwrap();
            conn.pragma_update(None, "foreign_keys", "ON").unwrap();
            for (i, step) in MIGRATIONS[..14].iter().enumerate() {
                let tx = conn.transaction().unwrap();
                match step {
                    Step::Sql(sql) => tx.execute_batch(sql).unwrap(),
                    Step::Rust(f) => f(&tx).unwrap(),
                }
                tx.pragma_update(None, "user_version", i as u32 + 1)
                    .unwrap();
                tx.commit().unwrap();
            }
            conn.execute_batch(
                "INSERT INTO tasks (id, title, rounds, priority, created_ms)
                     VALUES (1, '讀論文', 4, 'medium', 0);
                 INSERT INTO sessions (at_ms, local_date, kind, amount_ms, focused_ms, task_id) VALUES
                     (1, '2026-12-07', 'focusCompleted', 0, 1500000, 1),
                     (2, '2026-12-07', 'focusCompleted', 0, 1500000, NULL);
                 INSERT INTO plan_blocks (task_id, start_ms, end_ms, rounds, reasons, confirmed_ms)
                     VALUES (1, 10, 20, 2, '[]', 0);",
            )
            .unwrap();
        }
        for _ in 0..2 {
            let db = Db::open(&path).unwrap();
            assert_eq!(
                db.with(|c| schema_version(c)).unwrap(),
                MIGRATIONS.len() as u32
            );
            let counts: (i64, i64, i64) = db
                .with(|c| {
                    Ok(c.query_row(
                        "SELECT (SELECT COUNT(*) FROM sessions), (SELECT COUNT(*) FROM plan_blocks),
                                (SELECT COUNT(*) FROM progress_adjustments)",
                        [],
                        |r| Ok((r.get(0)?, r.get(1)?, r.get(2)?)),
                    )?)
                })
                .unwrap();
            assert_eq!(counts, (2, 1, 0));
            let all = crate::plan_progress::progress_all(&db).unwrap();
            assert_eq!((all[&1].focus_rounds, all[&1].completed), (1, 1));
        }
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn refuses_a_database_from_a_newer_app_version() {
        let mut conn = Connection::open_in_memory().unwrap();
        conn.pragma_update(None, "user_version", 999).unwrap();
        let err = migrate(&mut conn).unwrap_err();
        assert!(matches!(err, StorageError::TooNew { found: 999, .. }));
    }
}
