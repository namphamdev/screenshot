//! Where Snapr keeps its settings, history and temporary captures.

use std::path::PathBuf;

const APP_DIR: &str = "Snapr";

/// `~/Library/Application Support/Snapr`, `%APPDATA%\Snapr`, `~/.config/Snapr`.
pub fn config_dir() -> PathBuf { dirs::config_dir().unwrap_or_else(std::env::temp_dir).join(APP_DIR) }

/// History index, thumbnails and the captures that were never saved elsewhere.
pub fn data_dir() -> PathBuf { dirs::data_local_dir().unwrap_or_else(std::env::temp_dir).join(APP_DIR) }

pub fn history_dir() -> PathBuf { data_dir().join("history") }

pub fn settings_file() -> PathBuf { config_dir().join("settings.toml") }

/// The default folder for saved captures: the Desktop, else Pictures, else home.
pub fn default_save_dir() -> PathBuf {
    dirs::desktop_dir().or_else(dirs::picture_dir).or_else(dirs::home_dir).unwrap_or_else(std::env::temp_dir)
}
