use anyhow::{Context, Result};
use chrono::{DateTime, Utc};
use serde::{Deserialize, Serialize};
use std::fs;
use std::path::PathBuf;

/// Chat metadata stored alongside message files
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct ChatMeta { pub id: i64, pub name: String, pub last_message_id: i32, pub last_fetched_at: DateTime<Utc> }

/// Paths for LTMS data storage
pub struct Paths { pub session_file: PathBuf, pub chats_dir: PathBuf }

impl Paths {
    pub fn new() -> Result<Self> {
        let cwd = std::env::current_dir().context("Failed to determine current directory")?;
        let data_dir = std::env::var("LTMS_STORE_DIR").map(PathBuf::from).unwrap_or_else(|_| cwd.join("ltms_store"));
        fs::create_dir_all(&data_dir).context("Failed to create data directory")?;
        let (session_file, chats_dir) = (data_dir.join("session.bin"), data_dir.join("chats"));
        if let Some(p) = session_file.parent() { fs::create_dir_all(p).context("Failed to create session parent directory")?; }
        fs::create_dir_all(&chats_dir).context("Failed to create chats directory")?;
        Ok(Self { session_file, chats_dir })
    }
    pub fn chat_file(&self, chat_id: i64) -> PathBuf { self.chats_dir.join(format!("{}.txt", chat_id)) }
    pub fn meta_file(&self, chat_id: i64) -> PathBuf { self.chats_dir.join(format!("{}_meta.json", chat_id)) }
}

/// Load chat metadata if it exists
pub fn load_meta(paths: &Paths, chat_id: i64) -> Result<Option<ChatMeta>> {
    let p = paths.meta_file(chat_id);
    if !p.exists() { return Ok(None); }
    let c = fs::read_to_string(&p).with_context(|| format!("Failed to read meta file: {:?}", p))?;
    Ok(Some(serde_json::from_str(&c).with_context(|| format!("Failed to parse meta file: {:?}", p))?))
}

/// Save chat metadata
pub fn save_meta(paths: &Paths, meta: &ChatMeta) -> Result<()> {
    let p = paths.meta_file(meta.id);
    fs::write(&p, serde_json::to_string_pretty(meta).context("Failed to serialize meta")?).with_context(|| format!("Failed to write meta file: {:?}", p))?;
    Ok(())
}

/// List all chat IDs that have been fetched (have meta files)
pub fn list_fetched_chats(paths: &Paths) -> Result<Vec<i64>> {
    if !paths.chats_dir.exists() { return Ok(vec![]); }
    Ok(fs::read_dir(&paths.chats_dir)?.filter_map(|e| e.ok()).filter_map(|e| e.file_name().to_string_lossy().strip_suffix("_meta.json")?.parse::<i64>().ok()).collect())
}
