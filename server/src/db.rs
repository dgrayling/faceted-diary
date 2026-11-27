//! SQLite storage. A single connection behind a mutex is plenty for a one-person diary.
use anyhow::Result;
use rusqlite::{params, Connection, OptionalExtension, Row};
use shared::{Column, Note, Post, UpdateColumn};

const MIGRATIONS: &[&str] = &[r#"
CREATE TABLE columns (
    id         INTEGER PRIMARY KEY,
    title      TEXT    NOT NULL,
    position   INTEGER NOT NULL,
    archived   INTEGER NOT NULL DEFAULT 0,
    created_at TEXT    NOT NULL
);
CREATE TABLE posts (
    id         INTEGER PRIMARY KEY,
    column_id  INTEGER NOT NULL REFERENCES columns(id) ON DELETE CASCADE,
    body       TEXT    NOT NULL,
    created_at TEXT    NOT NULL,
    updated_at TEXT    NOT NULL
);
CREATE INDEX posts_column_created ON posts(column_id, created_at);
CREATE TABLE notes (
    id         INTEGER PRIMARY KEY,
    body       TEXT    NOT NULL,
    created_at TEXT    NOT NULL,
    updated_at TEXT    NOT NULL
);
"#, r#"
CREATE TABLE settings (
    key   TEXT PRIMARY KEY,
    value TEXT NOT NULL
);
CREATE TABLE sessions (
    token_hash TEXT    PRIMARY KEY,
    created_at TEXT    NOT NULL,
    expires_at INTEGER NOT NULL
);
"#];

pub fn now() -> String {
    chrono::Utc::now().to_rfc3339_opts(chrono::SecondsFormat::Secs, true)
}

pub struct Db {
    conn: Connection,
}

impl Db {
    pub fn open(path: &str) -> Result<Self> {
        let conn = Connection::open(path)?;
        conn.pragma_update(None, "journal_mode", "WAL")?;
        Self::init(conn)
    }

    pub fn open_in_memory() -> Result<Self> {
        Self::init(Connection::open_in_memory()?)
    }

    fn init(conn: Connection) -> Result<Self> {
        conn.pragma_update(None, "foreign_keys", true)?;
        let version: i64 = conn.pragma_query_value(None, "user_version", |r| r.get(0))?;
        for (i, sql) in MIGRATIONS.iter().enumerate().skip(version as usize) {
            conn.execute_batch(&format!("BEGIN; {sql} PRAGMA user_version = {}; COMMIT;", i + 1))?;
        }
        Ok(Self { conn })
    }

    /// Write a consistent snapshot of the database to `dest`.
    pub fn backup_to(&self, dest: &str) -> Result<()> {
        self.conn.execute("VACUUM INTO ?1", params![dest])?;
        Ok(())
    }

    // ---- columns ----

    const COLUMN_SELECT: &'static str = "SELECT c.id, c.title, c.position, c.archived, c.created_at,
            (SELECT COUNT(*) FROM posts p WHERE p.column_id = c.id),
            (SELECT MAX(created_at) FROM posts p WHERE p.column_id = c.id)
         FROM columns c";

    fn column_row(r: &Row) -> rusqlite::Result<Column> {
        Ok(Column {
            id: r.get(0)?,
            title: r.get(1)?,
            position: r.get(2)?,
            archived: r.get(3)?,
            created_at: r.get(4)?,
            post_count: r.get(5)?,
            last_post_at: r.get(6)?,
        })
    }

    pub fn list_columns(&self) -> Result<Vec<Column>> {
        let mut stmt = self
            .conn
            .prepare(&format!("{} ORDER BY c.position, c.id", Self::COLUMN_SELECT))?;
        let rows = stmt.query_map([], Self::column_row)?;
        Ok(rows.collect::<rusqlite::Result<_>>()?)
    }

    pub fn get_column(&self, id: i64) -> Result<Option<Column>> {
        Ok(self
            .conn
            .query_row(
                &format!("{} WHERE c.id = ?1", Self::COLUMN_SELECT),
                params![id],
                Self::column_row,
            )
            .optional()?)
    }

    pub fn create_column(&self, title: &str) -> Result<Column> {
        let pos: i64 = self
            .conn
            .query_row("SELECT COALESCE(MAX(position), -1) + 1 FROM columns", [], |r| r.get(0))?;
        self.conn.execute(
            "INSERT INTO columns (title, position, created_at) VALUES (?1, ?2, ?3)",
            params![title, pos, now()],
        )?;
        let id = self.conn.last_insert_rowid();
        Ok(self.get_column(id)?.expect("just inserted"))
    }

    pub fn update_column(&self, id: i64, u: &UpdateColumn) -> Result<Option<Column>> {
        if let Some(t) = &u.title {
            self.conn
                .execute("UPDATE columns SET title = ?1 WHERE id = ?2", params![t, id])?;
        }
        if let Some(p) = u.position {
            self.conn
                .execute("UPDATE columns SET position = ?1 WHERE id = ?2", params![p, id])?;
        }
        if let Some(a) = u.archived {
            self.conn
                .execute("UPDATE columns SET archived = ?1 WHERE id = ?2", params![a, id])?;
        }
        self.get_column(id)
    }

    pub fn delete_column(&self, id: i64) -> Result<bool> {
        Ok(self.conn.execute("DELETE FROM columns WHERE id = ?1", params![id])? > 0)
    }

    // ---- posts ----

    fn post_row(r: &Row) -> rusqlite::Result<Post> {
        Ok(Post {
            id: r.get(0)?,
            column_id: r.get(1)?,
            body: r.get(2)?,
            created_at: r.get(3)?,
            updated_at: r.get(4)?,
        })
    }

    /// Posts for a column, newest first.
    pub fn list_posts(&self, column_id: i64) -> Result<Vec<Post>> {
        let mut stmt = self.conn.prepare(
            "SELECT id, column_id, body, created_at, updated_at FROM posts
             WHERE column_id = ?1 ORDER BY created_at DESC, id DESC",
        )?;
        let rows = stmt.query_map(params![column_id], Self::post_row)?;
        Ok(rows.collect::<rusqlite::Result<_>>()?)
    }

    pub fn get_post(&self, id: i64) -> Result<Option<Post>> {
        Ok(self
            .conn
            .query_row(
                "SELECT id, column_id, body, created_at, updated_at FROM posts WHERE id = ?1",
                params![id],
                Self::post_row,
            )
            .optional()?)
    }

    pub fn create_post(&self, column_id: i64, body: &str) -> Result<Post> {
        let ts = now();
        self.conn.execute(
            "INSERT INTO posts (column_id, body, created_at, updated_at) VALUES (?1, ?2, ?3, ?3)",
            params![column_id, body, ts],
        )?;
        Ok(self.get_post(self.conn.last_insert_rowid())?.expect("just inserted"))
    }

    pub fn update_post(&self, id: i64, body: &str) -> Result<Option<Post>> {
        self.conn.execute(
            "UPDATE posts SET body = ?1, updated_at = ?2 WHERE id = ?3",
            params![body, now(), id],
        )?;
        self.get_post(id)
    }

    pub fn delete_post(&self, id: i64) -> Result<bool> {
        Ok(self.conn.execute("DELETE FROM posts WHERE id = ?1", params![id])? > 0)
    }

    // ---- notes ----

    fn note_row(r: &Row) -> rusqlite::Result<Note> {
        Ok(Note {
            id: r.get(0)?,
            body: r.get(1)?,
            created_at: r.get(2)?,
            updated_at: r.get(3)?,
        })
    }

    pub fn list_notes(&self) -> Result<Vec<Note>> {
        let mut stmt = self.conn.prepare(
            "SELECT id, body, created_at, updated_at FROM notes ORDER BY created_at DESC, id DESC",
        )?;
        let rows = stmt.query_map([], Self::note_row)?;
        Ok(rows.collect::<rusqlite::Result<_>>()?)
    }

    pub fn get_note(&self, id: i64) -> Result<Option<Note>> {
        Ok(self
            .conn
            .query_row(
                "SELECT id, body, created_at, updated_at FROM notes WHERE id = ?1",
                params![id],
                Self::note_row,
            )
            .optional()?)
    }

    pub fn create_note(&self, body: &str) -> Result<Note> {
        let ts = now();
        self.conn.execute(
            "INSERT INTO notes (body, created_at, updated_at) VALUES (?1, ?2, ?2)",
            params![body, ts],
        )?;
        Ok(self.get_note(self.conn.last_insert_rowid())?.expect("just inserted"))
    }

    pub fn update_note(&self, id: i64, body: &str) -> Result<Option<Note>> {
        self.conn.execute(
            "UPDATE notes SET body = ?1, updated_at = ?2 WHERE id = ?3",
            params![body, now(), id],
        )?;
        self.get_note(id)
    }

    pub fn delete_note(&self, id: i64) -> Result<bool> {
        Ok(self.conn.execute("DELETE FROM notes WHERE id = ?1", params![id])? > 0)
    }

    // ---- auth ----

    pub fn get_setting(&self, key: &str) -> Result<Option<String>> {
        Ok(self
            .conn
            .query_row("SELECT value FROM settings WHERE key = ?1", params![key], |r| r.get(0))
            .optional()?)
    }

    pub fn set_setting(&self, key: &str, value: &str) -> Result<()> {
        self.conn.execute(
            "INSERT INTO settings (key, value) VALUES (?1, ?2)
             ON CONFLICT(key) DO UPDATE SET value = excluded.value",
            params![key, value],
        )?;
        Ok(())
    }

    pub fn create_session(&self, token_hash: &str, expires_at: i64) -> Result<()> {
        self.conn.execute(
            "DELETE FROM sessions WHERE expires_at < ?1",
            params![chrono::Utc::now().timestamp()],
        )?;
        self.conn.execute(
            "INSERT INTO sessions (token_hash, created_at, expires_at) VALUES (?1, ?2, ?3)",
            params![token_hash, now(), expires_at],
        )?;
        Ok(())
    }

    pub fn session_valid(&self, token_hash: &str) -> Result<bool> {
        Ok(self
            .conn
            .query_row(
                "SELECT 1 FROM sessions WHERE token_hash = ?1 AND expires_at > ?2",
                params![token_hash, chrono::Utc::now().timestamp()],
                |_| Ok(()),
            )
            .optional()?
            .is_some())
    }

    pub fn delete_session(&self, token_hash: &str) -> Result<()> {
        self.conn
            .execute("DELETE FROM sessions WHERE token_hash = ?1", params![token_hash])?;
        Ok(())
    }

    pub fn delete_all_sessions(&self) -> Result<usize> {
        Ok(self.conn.execute("DELETE FROM sessions", [])?)
    }
}
