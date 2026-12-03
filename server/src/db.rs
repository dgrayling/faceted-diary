//! SQLite storage. A single connection behind a mutex is plenty for a one-person diary.
use anyhow::Result;
use rusqlite::{params, Connection, OptionalExtension, Row};
use shared::{Column, NewTodo, Note, Post, Todo, TodoStatus, UpdateColumn, UpdateTodo};

const POST_SELECT: &str = "SELECT id, column_id, body, position, created_at, updated_at FROM posts";
const NOTE_SELECT: &str = "SELECT id, body, position, created_at, updated_at FROM notes";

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
"#, r#"
CREATE TABLE todos (
    id         INTEGER PRIMARY KEY,
    title      TEXT    NOT NULL,
    urgent     INTEGER NOT NULL DEFAULT 0,
    important  INTEGER NOT NULL DEFAULT 0,
    deadline   TEXT,
    status     TEXT    NOT NULL DEFAULT 'open',
    reason     TEXT,
    created_at TEXT    NOT NULL,
    updated_at TEXT    NOT NULL,
    closed_at  TEXT
);
"#, r#"
ALTER TABLE notes ADD COLUMN position INTEGER NOT NULL DEFAULT 0;
ALTER TABLE posts ADD COLUMN position INTEGER NOT NULL DEFAULT 0;
ALTER TABLE todos ADD COLUMN position INTEGER NOT NULL DEFAULT 0;
UPDATE notes SET position = (
    SELECT COUNT(*) FROM notes n
    WHERE n.created_at > notes.created_at OR (n.created_at = notes.created_at AND n.id > notes.id));
UPDATE posts SET position = (
    SELECT COUNT(*) FROM posts p
    WHERE p.column_id = posts.column_id
      AND (p.created_at > posts.created_at OR (p.created_at = posts.created_at AND p.id > posts.id)));
UPDATE todos SET position = (
    SELECT r.rn FROM (
        SELECT id, ROW_NUMBER() OVER (ORDER BY status != 'open',
            CASE WHEN status = 'open' THEN deadline IS NULL END,
            CASE WHEN status = 'open' THEN deadline END,
            CASE WHEN status = 'open' THEN created_at END,
            closed_at DESC, id DESC) AS rn
        FROM todos) r
    WHERE r.id = todos.id);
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

    /// Set `position` to each id's index in `ids`, in one transaction.
    /// `extra` is an optional `SET` fragment bound to `?3` (e.g. moving posts to a column).
    fn set_positions(&self, table: &str, ids: &[i64], extra: Option<(&str, i64)>) -> Result<()> {
        let tx = self.conn.unchecked_transaction()?;
        {
            let set = extra.map(|(f, _)| format!(", {f} = ?3")).unwrap_or_default();
            let mut stmt = tx.prepare(&format!("UPDATE {table} SET position = ?1{set} WHERE id = ?2"))?;
            for (i, id) in ids.iter().enumerate() {
                match extra {
                    Some((_, v)) => stmt.execute(params![i as i64, id, v])?,
                    None => stmt.execute(params![i as i64, id])?,
                };
            }
        }
        tx.commit()?;
        Ok(())
    }

    pub fn order_columns(&self, ids: &[i64]) -> Result<()> {
        self.set_positions("columns", ids, None)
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
            position: r.get(3)?,
            created_at: r.get(4)?,
            updated_at: r.get(5)?,
        })
    }

    /// Posts for a column, in manual order (new posts go on top).
    pub fn list_posts(&self, column_id: i64) -> Result<Vec<Post>> {
        let mut stmt = self.conn.prepare(&format!(
            "{POST_SELECT} WHERE column_id = ?1 ORDER BY position, created_at DESC, id DESC"
        ))?;
        let rows = stmt.query_map(params![column_id], Self::post_row)?;
        Ok(rows.collect::<rusqlite::Result<_>>()?)
    }

    pub fn get_post(&self, id: i64) -> Result<Option<Post>> {
        Ok(self
            .conn
            .query_row(
                &format!("{POST_SELECT} WHERE id = ?1"),
                params![id],
                Self::post_row,
            )
            .optional()?)
    }

    pub fn create_post(&self, column_id: i64, body: &str) -> Result<Post> {
        let ts = now();
        self.conn.execute(
            "INSERT INTO posts (column_id, body, position, created_at, updated_at)
             VALUES (?1, ?2, (SELECT COALESCE(MIN(position), 0) - 1 FROM posts WHERE column_id = ?1), ?3, ?3)",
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

    /// Put the posts `ids` into `column_id`, in that order (moving any that were elsewhere).
    pub fn order_posts(&self, column_id: i64, ids: &[i64]) -> Result<()> {
        self.set_positions("posts", ids, Some(("column_id", column_id)))
    }

    pub fn delete_post(&self, id: i64) -> Result<bool> {
        Ok(self.conn.execute("DELETE FROM posts WHERE id = ?1", params![id])? > 0)
    }

    // ---- notes ----

    fn note_row(r: &Row) -> rusqlite::Result<Note> {
        Ok(Note {
            id: r.get(0)?,
            body: r.get(1)?,
            position: r.get(2)?,
            created_at: r.get(3)?,
            updated_at: r.get(4)?,
        })
    }

    pub fn list_notes(&self) -> Result<Vec<Note>> {
        let mut stmt = self
            .conn
            .prepare(&format!("{NOTE_SELECT} ORDER BY position, created_at DESC, id DESC"))?;
        let rows = stmt.query_map([], Self::note_row)?;
        Ok(rows.collect::<rusqlite::Result<_>>()?)
    }

    pub fn get_note(&self, id: i64) -> Result<Option<Note>> {
        Ok(self
            .conn
            .query_row(
                &format!("{NOTE_SELECT} WHERE id = ?1"),
                params![id],
                Self::note_row,
            )
            .optional()?)
    }

    pub fn create_note(&self, body: &str) -> Result<Note> {
        let ts = now();
        self.conn.execute(
            "INSERT INTO notes (body, position, created_at, updated_at)
             VALUES (?1, (SELECT COALESCE(MIN(position), 0) - 1 FROM notes), ?2, ?2)",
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

    pub fn order_notes(&self, ids: &[i64]) -> Result<()> {
        self.set_positions("notes", ids, None)
    }

    pub fn delete_note(&self, id: i64) -> Result<bool> {
        Ok(self.conn.execute("DELETE FROM notes WHERE id = ?1", params![id])? > 0)
    }

    // ---- todos ----

    const TODO_SELECT: &'static str = "SELECT id, title, urgent, important, deadline, status, reason,
            created_at, updated_at, closed_at, position FROM todos";

    fn todo_row(r: &Row) -> rusqlite::Result<Todo> {
        let status: String = r.get(5)?;
        Ok(Todo {
            id: r.get(0)?,
            title: r.get(1)?,
            urgent: r.get(2)?,
            important: r.get(3)?,
            deadline: r.get(4)?,
            status: TodoStatus::parse(&status).unwrap_or(TodoStatus::Open),
            reason: r.get(6)?,
            created_at: r.get(7)?,
            updated_at: r.get(8)?,
            closed_at: r.get(9)?,
            position: r.get(10)?,
        })
    }

    /// All items in manual order. Each list (quadrant, done, didn't do) is a filter of this.
    pub fn list_todos(&self) -> Result<Vec<Todo>> {
        let mut stmt = self
            .conn
            .prepare(&format!("{} ORDER BY position, id", Self::TODO_SELECT))?;
        let rows = stmt.query_map([], Self::todo_row)?;
        Ok(rows.collect::<rusqlite::Result<_>>()?)
    }

    pub fn get_todo(&self, id: i64) -> Result<Option<Todo>> {
        Ok(self
            .conn
            .query_row(&format!("{} WHERE id = ?1", Self::TODO_SELECT), params![id], Self::todo_row)
            .optional()?)
    }

    /// `n` must already be validated (non-empty title, well-formed deadline).
    pub fn create_todo(&self, n: &NewTodo) -> Result<Todo> {
        let ts = now();
        self.conn.execute(
            "INSERT INTO todos (title, urgent, important, deadline, position, created_at, updated_at)
             VALUES (?1, ?2, ?3, ?4, (SELECT COALESCE(MAX(position), -1) + 1 FROM todos), ?5, ?5)",
            params![n.title, n.urgent, n.important, n.deadline, ts],
        )?;
        Ok(self.get_todo(self.conn.last_insert_rowid())?.expect("just inserted"))
    }

    /// `u` must already be validated. An empty `deadline` or `reason` clears it.
    /// Closing an item stamps `closed_at` and puts it at the top of its closed list;
    /// reopening clears `closed_at` and `reason`. Reopened or re-quadranted items go to the end.
    pub fn update_todo(&self, id: i64, u: &UpdateTodo) -> Result<Option<Todo>> {
        let Some(current) = self.get_todo(id)? else { return Ok(None) };
        let ts = now();
        let blank_to_null = |s: &str| (!s.is_empty()).then(|| s.to_string());
        if let Some(t) = &u.title {
            self.conn.execute("UPDATE todos SET title = ?1 WHERE id = ?2", params![t, id])?;
        }
        if u.urgent.is_some_and(|v| v != current.urgent) || u.important.is_some_and(|v| v != current.important) {
            self.conn.execute(
                "UPDATE todos SET position = (SELECT MAX(position) + 1 FROM todos) WHERE id = ?1",
                params![id],
            )?;
        }
        if let Some(v) = u.urgent {
            self.conn.execute("UPDATE todos SET urgent = ?1 WHERE id = ?2", params![v, id])?;
        }
        if let Some(v) = u.important {
            self.conn.execute("UPDATE todos SET important = ?1 WHERE id = ?2", params![v, id])?;
        }
        if let Some(d) = &u.deadline {
            self.conn
                .execute("UPDATE todos SET deadline = ?1 WHERE id = ?2", params![blank_to_null(d), id])?;
        }
        if let Some(s) = u.status {
            if s != current.status {
                if s == TodoStatus::Open {
                    self.conn.execute(
                        "UPDATE todos SET status = 'open', closed_at = NULL, reason = NULL,
                            position = (SELECT MAX(position) + 1 FROM todos) WHERE id = ?1",
                        params![id],
                    )?;
                } else {
                    self.conn.execute(
                        "UPDATE todos SET status = ?1, closed_at = ?2,
                            position = (SELECT MIN(position) - 1 FROM todos) WHERE id = ?3",
                        params![s.as_str(), ts, id],
                    )?;
                }
            }
        }
        if let Some(r) = &u.reason {
            self.conn
                .execute("UPDATE todos SET reason = ?1 WHERE id = ?2", params![blank_to_null(r), id])?;
        }
        self.conn.execute("UPDATE todos SET updated_at = ?1 WHERE id = ?2", params![ts, id])?;
        self.get_todo(id)
    }

    pub fn order_todos(&self, ids: &[i64]) -> Result<()> {
        self.set_positions("todos", ids, None)
    }

    pub fn delete_todo(&self, id: i64) -> Result<bool> {
        Ok(self.conn.execute("DELETE FROM todos WHERE id = ?1", params![id])? > 0)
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

#[cfg(test)]
mod tests {
    use super::*;

    /// Existing rows get positions that keep the order they had before manual ordering existed.
    #[test]
    fn position_migration_keeps_old_order() {
        let conn = Connection::open_in_memory().unwrap();
        for sql in &MIGRATIONS[..3] {
            conn.execute_batch(sql).unwrap();
        }
        conn.execute_batch(
            "PRAGMA user_version = 3;
             INSERT INTO notes (body, created_at, updated_at) VALUES
                ('old', '2026-01-01T00:00:00Z', 'x'), ('new', '2026-02-01T00:00:00Z', 'x');
             INSERT INTO columns (title, position, created_at) VALUES ('T', 0, 'x');
             INSERT INTO posts (column_id, body, created_at, updated_at) VALUES
                (1, 'old', '2026-01-01T00:00:00Z', 'x'), (1, 'new', '2026-02-01T00:00:00Z', 'x');
             INSERT INTO todos (title, deadline, status, closed_at, created_at, updated_at) VALUES
                ('undated', NULL, 'open', NULL, 'a', 'a'),
                ('closed', NULL, 'done', 'z', 'b', 'b'),
                ('soon', '2026-01-01', 'open', NULL, 'c', 'c');",
        )
        .unwrap();
        let db = Db::init(conn).unwrap();
        let notes: Vec<_> = db.list_notes().unwrap().into_iter().map(|n| n.body).collect();
        assert_eq!(notes, ["new", "old"]);
        let posts: Vec<_> = db.list_posts(1).unwrap().into_iter().map(|p| p.body).collect();
        assert_eq!(posts, ["new", "old"]);
        let todos: Vec<_> = db.list_todos().unwrap().into_iter().map(|t| t.title).collect();
        assert_eq!(todos, ["soon", "undated", "closed"]);
    }
}
