use std::time::{SystemTime, UNIX_EPOCH};

use serde::{Deserialize, Serialize};
use serde_json::Value;

#[derive(Clone, Copy, Debug, Deserialize, Eq, Hash, PartialEq, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum EventType {
    Danmaku,
    SuperChat,
    Gift,
    UserEnter,
    Follow,
    System,
    Connection,
}

#[derive(Clone, Debug, Deserialize, Serialize)]
pub struct Event {
    pub id: String,
    pub event_type: EventType,
    pub room_id: u64,
    pub user_id: Option<u64>,
    pub user_name: Option<String>,
    pub content: String,
    pub color: Option<String>,
    pub timestamp_ms: u64,
    #[serde(default)]
    pub metadata: Value,
}

impl Event {
    pub fn danmaku(
        room_id: u64,
        user_id: Option<u64>,
        user_name: impl Into<String>,
        content: impl Into<String>,
    ) -> Self {
        Self::new(
            EventType::Danmaku,
            room_id,
            user_id,
            Some(user_name.into()),
            content.into(),
        )
    }

    pub fn new(
        event_type: EventType,
        room_id: u64,
        user_id: Option<u64>,
        user_name: Option<String>,
        content: impl Into<String>,
    ) -> Self {
        let timestamp_ms = SystemTime::now()
            .duration_since(UNIX_EPOCH)
            .unwrap_or_default()
            .as_millis() as u64;

        Self {
            id: format!("{room_id}-{timestamp_ms}"),
            event_type,
            room_id,
            user_id,
            user_name,
            content: content.into(),
            color: None,
            timestamp_ms,
            metadata: Value::Null,
        }
    }
}
