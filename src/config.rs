use std::{fs, path::PathBuf};

use anyhow::{Context, Result};
use directories::BaseDirs;
use serde::{Deserialize, Serialize};

use crate::overlay::OverlayMode;

#[derive(Clone, Debug, Default, Deserialize, Serialize)]
#[serde(default)]
pub struct Config {
    pub room: RoomConfig,
    pub overlay: OverlayConfig,
    pub filter: FilterConfig,
    pub control: ControlConfig,
}

impl Config {
    pub fn path() -> Result<PathBuf> {
        let base_dirs =
            BaseDirs::new().context("cannot determine the user configuration directory")?;
        Ok(base_dirs.config_dir().join("bilioverlay/config.toml"))
    }

    pub fn load() -> Result<Self> {
        let path = Self::path()?;
        if !path.exists() {
            let config = Self::default();
            if let Some(parent) = path.parent() {
                fs::create_dir_all(parent)
                    .with_context(|| format!("failed to create {}", parent.display()))?;
            }
            fs::write(&path, toml::to_string_pretty(&config)?)
                .with_context(|| format!("failed to create {}", path.display()))?;
            return Ok(config);
        }

        let contents = fs::read_to_string(&path)
            .with_context(|| format!("failed to read {}", path.display()))?;
        toml::from_str(&contents).with_context(|| format!("failed to parse {}", path.display()))
    }

    pub fn socket_path(&self) -> Result<PathBuf> {
        let configured = self.control.socket_path.trim();
        if let Some(rest) = configured.strip_prefix("$XDG_RUNTIME_DIR") {
            let runtime_dir =
                std::env::var_os("XDG_RUNTIME_DIR").context("XDG_RUNTIME_DIR is not set")?;
            return Ok(PathBuf::from(runtime_dir).join(rest.trim_start_matches('/')));
        }
        Ok(PathBuf::from(configured))
    }
}

#[derive(Clone, Debug, Deserialize, Serialize)]
#[serde(default)]
pub struct RoomConfig {
    pub room_id: u64,
    pub auto_connect: bool,
}

impl Default for RoomConfig {
    fn default() -> Self {
        Self {
            room_id: 0,
            auto_connect: true,
        }
    }
}

#[derive(Clone, Debug, Deserialize, Serialize)]
#[serde(default)]
pub struct OverlayConfig {
    pub mode: OverlayMode,
    pub monitor: String,
    pub width: i32,
    pub height: i32,
    pub x_offset: i32,
    pub y_offset: i32,
    pub opacity: f64,
    pub font_size: i32,
    pub track_count: usize,
    pub message_lifetime_seconds: u64,
    pub click_through: bool,
}

impl Default for OverlayConfig {
    fn default() -> Self {
        Self {
            mode: OverlayMode::Expanded,
            monitor: "focused".into(),
            width: 520,
            height: 160,
            x_offset: 24,
            y_offset: 24,
            opacity: 0.92,
            font_size: 14,
            track_count: 4,
            message_lifetime_seconds: 10,
            click_through: true,
        }
    }
}

#[derive(Clone, Debug, Deserialize, Serialize)]
#[serde(default)]
pub struct FilterConfig {
    pub enabled: bool,
    pub show_danmaku: bool,
    pub show_super_chat: bool,
    pub show_gift: bool,
    pub show_user_enter: bool,
    pub show_system: bool,
    pub max_message_length: usize,
    pub max_messages_per_second: usize,
    pub blocked_users: Vec<u64>,
    pub blocked_keywords: Vec<String>,
}

impl Default for FilterConfig {
    fn default() -> Self {
        Self {
            enabled: true,
            show_danmaku: true,
            show_super_chat: true,
            show_gift: true,
            show_user_enter: false,
            show_system: false,
            max_message_length: 120,
            max_messages_per_second: 10,
            blocked_users: Vec::new(),
            blocked_keywords: Vec::new(),
        }
    }
}

#[derive(Clone, Debug, Deserialize, Serialize)]
#[serde(default)]
pub struct ControlConfig {
    pub socket_path: String,
}

impl Default for ControlConfig {
    fn default() -> Self {
        Self {
            socket_path: "$XDG_RUNTIME_DIR/bilioverlay.sock".into(),
        }
    }
}
