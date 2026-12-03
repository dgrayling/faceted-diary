//! Types shared between the diary server and the WASM frontend.
use serde::{Deserialize, Serialize};

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct Column {
    pub id: i64,
    pub title: String,
    pub position: i64,
    pub archived: bool,
    pub created_at: String,
    pub post_count: i64,
    pub last_post_at: Option<String>,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct Post {
    pub id: i64,
    pub column_id: i64,
    pub body: String,
    /// Manual sort order within its column (lowest first).
    #[serde(default)]
    pub position: i64,
    pub created_at: String,
    pub updated_at: String,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct Note {
    pub id: i64,
    pub body: String,
    /// Manual sort order (lowest first).
    #[serde(default)]
    pub position: i64,
    pub created_at: String,
    pub updated_at: String,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct NewColumn {
    pub title: String,
}

#[derive(Debug, Clone, Default, Serialize, Deserialize)]
pub struct UpdateColumn {
    pub title: Option<String>,
    pub position: Option<i64>,
    pub archived: Option<bool>,
}

/// Body for creating or editing a post or a note.
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct Body {
    pub body: String,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum TodoStatus {
    Open,
    Done,
    /// "Didn't do"
    Skipped,
}

impl TodoStatus {
    pub fn as_str(self) -> &'static str {
        match self {
            TodoStatus::Open => "open",
            TodoStatus::Done => "done",
            TodoStatus::Skipped => "skipped",
        }
    }

    pub fn parse(s: &str) -> Option<Self> {
        match s {
            "open" => Some(TodoStatus::Open),
            "done" => Some(TodoStatus::Done),
            "skipped" => Some(TodoStatus::Skipped),
            _ => None,
        }
    }
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct Todo {
    pub id: i64,
    pub title: String,
    pub urgent: bool,
    pub important: bool,
    /// Optional deadline as "YYYY-MM-DD".
    pub deadline: Option<String>,
    pub status: TodoStatus,
    /// Optional reason, for items marked "didn't do".
    pub reason: Option<String>,
    /// Manual sort order within its list (lowest first).
    #[serde(default)]
    pub position: i64,
    pub created_at: String,
    pub updated_at: String,
    /// When the item was marked done or didn't do.
    pub closed_at: Option<String>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct NewTodo {
    pub title: String,
    #[serde(default)]
    pub urgent: bool,
    #[serde(default)]
    pub important: bool,
    #[serde(default)]
    pub deadline: Option<String>,
}

/// Partial update. For `deadline` and `reason`, `Some("")` clears the value.
#[derive(Debug, Clone, Default, Serialize, Deserialize)]
pub struct UpdateTodo {
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub title: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub urgent: Option<bool>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub important: Option<bool>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub deadline: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub status: Option<TodoStatus>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub reason: Option<String>,
}

/// Body for the reorder endpoints: the ids of one list, in their new order.
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct Order {
    pub ids: Vec<i64>,
}
