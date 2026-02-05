use anyhow::{Context, Result};
use chrono::{DateTime, Utc};
use serde::{Deserialize, Serialize};
use std::fs;
use std::path::PathBuf;

/// Chat metadata stored alongside message files
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct ChatMeta {
    pub id: i64,
    pub name: String,
    pub last_message_id: i32,
    pub last_fetched_at: DateTime<Utc>,
}

/// Paths for LTMS data storage
pub struct Paths {
    pub session_file: PathBuf,
    pub chats_dir: PathBuf,
}

impl Paths {
    pub fn new() -> Result<Self> {
        // Store data alongside the binary directory
        let exe_dir = std::env::current_exe()
            .context("Failed to determine executable path")?
            .parent()
            .context("Executable has no parent directory")?
            .to_path_buf();

        let data_dir = exe_dir.join("ltms_store");
        let session_file = data_dir.join("session.bin");
        let chats_dir = data_dir.join("chats");

        // Ensure directories exist
        fs::create_dir_all(&data_dir)
            .context("Failed to create data directory")?;
        fs::create_dir_all(&chats_dir)
            .context("Failed to create chats directory")?;

        Ok(Self {
            session_file,
            chats_dir,
        })
    }

    /// Path to chat messages file
    pub fn chat_file(&self, chat_id: i64) -> PathBuf {
        self.chats_dir.join(format!("{}.txt", chat_id))
    }

    /// Path to chat metadata file
    pub fn meta_file(&self, chat_id: i64) -> PathBuf {
        self.chats_dir.join(format!("{}_meta.json", chat_id))
    }
}

/// Load chat metadata if it exists
pub fn load_meta(paths: &Paths, chat_id: i64) -> Result<Option<ChatMeta>> {
    let path = paths.meta_file(chat_id);
    if !path.exists() {
        return Ok(None);
    }
    let content = fs::read_to_string(&path)
        .with_context(|| format!("Failed to read meta file: {:?}", path))?;
    let meta: ChatMeta = serde_json::from_str(&content)
        .with_context(|| format!("Failed to parse meta file: {:?}", path))?;
    Ok(Some(meta))
}

/// Save chat metadata
pub fn save_meta(paths: &Paths, meta: &ChatMeta) -> Result<()> {
    let path = paths.meta_file(meta.id);
    let content = serde_json::to_string_pretty(meta)
        .context("Failed to serialize meta")?;
    fs::write(&path, content)
        .with_context(|| format!("Failed to write meta file: {:?}", path))?;
    Ok(())
}

/// List all chat IDs that have been fetched (have meta files)
pub fn list_fetched_chats(paths: &Paths) -> Result<Vec<i64>> {
    let mut chat_ids = Vec::new();
    
    if !paths.chats_dir.exists() {
        return Ok(chat_ids);
    }

    for entry in fs::read_dir(&paths.chats_dir)? {
        let entry = entry?;
        let name = entry.file_name();
        let name_str = name.to_string_lossy();
        
        // Look for *_meta.json files
        if name_str.ends_with("_meta.json") {
            if let Some(id_str) = name_str.strip_suffix("_meta.json") {
                if let Ok(id) = id_str.parse::<i64>() {
                    chat_ids.push(id);
                }
            }
        }
    }

    Ok(chat_ids)
}
