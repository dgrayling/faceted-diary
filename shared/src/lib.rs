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
    pub created_at: String,
    pub updated_at: String,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct Note {
    pub id: i64,
    pub body: String,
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
