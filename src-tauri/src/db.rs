use crate::error::AppResult;
use parking_lot::Mutex;
use rusqlite::Connection;
use std::path::Path;

pub struct Db(pub Mutex<Connection>);

const MIGRATIONS: &[&str] = &[
    // v1
    r#"
    CREATE TABLE IF NOT EXISTS settings (
        key   TEXT PRIMARY KEY,
        value TEXT NOT NULL
    );
    CREATE TABLE IF NOT EXISTS transactions (
        id           TEXT PRIMARY KEY,
        kind         TEXT NOT NULL CHECK (kind IN ('income','expense','saving')),
        amount_cents INTEGER NOT NULL,
        category     TEXT NOT NULL,
        description  TEXT NOT NULL DEFAULT '',
        date         TEXT NOT NULL,
        source       TEXT NOT NULL DEFAULT 'manual',
        import_hash  TEXT UNIQUE,
        created_at   TEXT NOT NULL
    );
    CREATE INDEX IF NOT EXISTS idx_tx_date ON transactions(date);
    CREATE TABLE IF NOT EXISTS budgets (
        category     TEXT PRIMARY KEY,
        limit_cents  INTEGER NOT NULL
    );
    CREATE TABLE IF NOT EXISTS events (
        id               TEXT PRIMARY KEY,
        title            TEXT NOT NULL,
        description      TEXT NOT NULL DEFAULT '',
        category         TEXT NOT NULL DEFAULT 'perso',
        start            TEXT NOT NULL,
        end              TEXT NOT NULL,
        all_day          INTEGER NOT NULL DEFAULT 0,
        reminder_minutes INTEGER,
        notified_for     TEXT,
        source           TEXT NOT NULL DEFAULT 'local',
        external_id      TEXT,
        created_at       TEXT NOT NULL
    );
    CREATE INDEX IF NOT EXISTS idx_events_start ON events(start);
    "#,
    // v2 : sessions de jeu
    r#"
    CREATE TABLE IF NOT EXISTS game_sessions (
        id            TEXT PRIMARY KEY,
        path          TEXT NOT NULL,
        name          TEXT NOT NULL,
        started_at    INTEGER NOT NULL,
        duration_secs INTEGER NOT NULL,
        cpu_avg       REAL,
        cpu_temp_max  REAL,
        gpu_avg       REAL,
        gpu_temp_max  REAL,
        ram_max       INTEGER,
        vram_max      INTEGER
    );
    CREATE INDEX IF NOT EXISTS idx_games_start ON game_sessions(started_at);
    "#,
    // v3 : messages entre deux Pulse
    r#"
    CREATE TABLE IF NOT EXISTS friends (
        id    TEXT PRIMARY KEY,
        name  TEXT NOT NULL,
        key   TEXT NOT NULL,
        state TEXT NOT NULL,
        at    INTEGER NOT NULL
    );
    CREATE TABLE IF NOT EXISTS friend_messages (
        id     TEXT NOT NULL,
        friend TEXT NOT NULL,
        mine   INTEGER NOT NULL,
        text   TEXT NOT NULL,
        at     INTEGER NOT NULL,
        state  TEXT NOT NULL,
        seen   INTEGER NOT NULL,
        PRIMARY KEY (friend, mine, id)
    );
    CREATE INDEX IF NOT EXISTS idx_friend_messages ON friend_messages(friend, at);
    CREATE TABLE IF NOT EXISTS friend_outbox (
        n      INTEGER PRIMARY KEY AUTOINCREMENT,
        friend TEXT NOT NULL,
        body   TEXT NOT NULL
    );
    CREATE TABLE IF NOT EXISTS friend_invites (
        lookup TEXT PRIMARY KEY,
        code   TEXT NOT NULL,
        until  INTEGER NOT NULL
    );
    "#,
];

impl Db {
    pub fn open(path: &Path) -> AppResult<Self> {
        if let Some(dir) = path.parent() {
            std::fs::create_dir_all(dir)?;
        }
        let conn = Connection::open(path)?;
        conn.pragma_update(None, "journal_mode", "WAL")?;
        conn.pragma_update(None, "foreign_keys", "ON")?;
        let version: i64 = conn.pragma_query_value(None, "user_version", |r| r.get(0))?;
        for (i, sql) in MIGRATIONS.iter().enumerate() {
            let v = (i + 1) as i64;
            if version < v {
                conn.execute_batch(sql)?;
                conn.pragma_update(None, "user_version", v)?;
            }
        }
        Ok(Db(Mutex::new(conn)))
    }
}
