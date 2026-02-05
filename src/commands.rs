use anyhow::{bail, Context, Result};
use chrono::{DateTime, TimeZone, Utc};
use grammers_client::types::Chat;
use grammers_client::Client;
use grammers_tl_types as tl;
use unicode_width::UnicodeWidthStr;
use std::collections::HashMap;
use std::fs::OpenOptions;
use std::io::{self, Write};
use std::time::{Duration, Instant};
use std::process::Command;

use crate::config::{self, ChatMeta, Paths};
use std::io::BufRead;

/// Count local messages for a chat
fn count_local_messages(paths: &Paths, chat_id: i64) -> usize {
    let chat_file = paths.chat_file(chat_id);
    if !chat_file.exists() {
        return 0;
    }
    match std::fs::File::open(&chat_file) {
        Ok(file) => std::io::BufReader::new(file).lines().count(),
        Err(_) => 0,
    }
}

/// Minimum interval between API requests to avoid rate limiting
const HISTORY_INTERVAL: Duration = Duration::from_millis(500);
/// Number of messages to fetch per batch
const BATCH_LIMIT: i32 = 100;

/// Truncate a string to fit in `max_width` display cells (unicode-aware), adding "..." if trimmed.
fn truncate_display_width(s: &str, max_width: usize) -> String {
    if UnicodeWidthStr::width(s) <= max_width {
        return s.to_string();
    }

    let mut acc = String::new();
    let mut width = 0;
    for ch in s.chars() {
        let w = UnicodeWidthStr::width(ch.to_string().as_str());
        if width + w > max_width.saturating_sub(3) {
            acc.push_str("...");
            return acc;
        }
        acc.push(ch);
        width += w;
    }
    acc
}

/// Progress tracker for fetch operations
struct Progress {
    fetched: usize,
    total: Option<usize>,
    start: Instant,
    last_update: Instant,
    last_timestamp: Option<DateTime<Utc>>,
}

impl Progress {
    fn new(total: Option<usize>) -> Self {
        let now = Instant::now();
        Self {
            fetched: 0,
            total,
            start: now,
            last_update: now,
            last_timestamp: None,
        }
    }

    fn print(&self) {
        let elapsed = self.start.elapsed().as_secs_f64();
        let rate = if elapsed > 0.0 {
            self.fetched as f64 / elapsed
        } else {
            0.0
        };

        let elapsed_str = format!(
            "{:02}:{:02}",
            (elapsed as u64) / 60,
            (elapsed as u64) % 60
        );

        let last_ts = self
            .last_timestamp
            .map(|t| t.format("%Y-%m-%dT%H:%M:%SZ").to_string())
            .unwrap_or_else(|| "-".to_string());

        let progress_str = match self.total {
            Some(total) => format!(
                "\r[fetch] {}/{} msgs | {:.0} msg/s | {} | last: {}",
                self.fetched, total, rate, elapsed_str, last_ts
            ),
            None => format!(
                "\r[fetch] {} msgs | {:.0} msg/s | {} | last: {}",
                self.fetched, rate, elapsed_str, last_ts
            ),
        };

        eprint!("{}", progress_str);
        io::stderr().flush().ok();
    }

    fn finish(&self) {
        self.print();
        eprintln!(); // Newline after progress
    }
}

/// List command: show available chats
pub async fn list(client: &Client, paths: &Paths) -> Result<()> {
    eprintln!("Fetching dialogs...");

    // Load existing meta files to show last_fetched_at
    let fetched_ids = config::list_fetched_chats(paths)?;
    let mut meta_map: HashMap<i64, ChatMeta> = HashMap::new();
    for id in fetched_ids {
        if let Some(meta) = config::load_meta(paths, id)? {
            meta_map.insert(id, meta);
        }
    }

    let mut dialogs = client.iter_dialogs();
    let mut count = 0;

    const NAME_COL_WIDTH: usize = 40;
    const MESSAGES_COL_WIDTH: usize = 15;

    println!(
        "{:<name_width$} | {:>15} | {:>msg_width$} | {}",
        "Chat Name",
        "Chat ID",
        "Messages",
        "Last Fetched",
        name_width = NAME_COL_WIDTH,
        msg_width = MESSAGES_COL_WIDTH
    );
    println!(
        "{}",
        "-".repeat(NAME_COL_WIDTH + 3 + 15 + 3 + MESSAGES_COL_WIDTH + 3 + "Last Fetched".len())
    );

    while let Some(dialog) = dialogs.next().await? {
        let chat = dialog.chat();
        let chat_id = chat.id();
        let name = chat.name().to_string();

        let last_fetched = meta_map
            .get(&chat_id)
            .map(|m| m.last_fetched_at.format("%Y-%m-%d %H:%M").to_string())
            .unwrap_or_else(|| "never".to_string());

        // Get local and total message counts
        let local_count = count_local_messages(paths, chat_id);
        let peer = chat_to_input_peer(&chat);
        let total_count = get_total_count(client, &peer).await.unwrap_or(None).unwrap_or(0);
        let messages_str = format!("({}/{})", local_count, total_count);

        // Truncate name safely on display width
        let display_name = truncate_display_width(&name, NAME_COL_WIDTH);
        let pad = NAME_COL_WIDTH.saturating_sub(UnicodeWidthStr::width(display_name.as_str()));
        println!(
            "{}{} | {:>15} | {:>msg_width$} | {}",
            display_name,
            " ".repeat(pad),
            chat_id,
            messages_str,
            last_fetched,
            msg_width = MESSAGES_COL_WIDTH
        );
        count += 1;
    }

    eprintln!("\nTotal: {} chats", count);
    Ok(())
}

/// Search stored chats using ripgrep. If chat_id is Some, limit to that chat file; otherwise search all chats.
pub fn search(paths: &Paths, pattern: &str, chat_id: Option<i64>) -> Result<()> {
    let target_path = match chat_id {
        Some(id) => paths.chat_file(id),
        None => paths.chats_dir.clone(),
    };

    if !target_path.exists() {
        bail!("Target path does not exist: {:?}", target_path);
    }

    eprintln!("Searching for '{}' in {:?}", pattern, target_path);

    let status = Command::new("rg")
        .arg("-i")
        .arg(pattern)
        .arg(&target_path)
        .status()
        .context("Failed to run ripgrep (is 'rg' installed?)")?;

    match status.code() {
        Some(0) => { /* matches found */ }
        Some(1) => {
            // ripgrep exits 1 when no matches are found
            eprintln!("No matches found.");
        }
        _ => {
            bail!("ripgrep exited with status: {}", status);
        }
    }

    Ok(())
}

/// Find a chat by ID from dialogs
async fn find_chat_by_id(client: &Client, chat_id: i64) -> Result<Chat> {
    let mut dialogs = client.iter_dialogs();
    while let Some(dialog) = dialogs.next().await? {
        let chat = dialog.chat();
        if chat.id() == chat_id {
            return Ok(chat.clone());
        }
    }
    bail!("Chat with ID {} not found. Run 'ltms list' to see available chats.", chat_id)
}

/// Get the InputPeer for a chat (needed for raw API calls)
fn chat_to_input_peer(chat: &Chat) -> tl::enums::InputPeer {
    match chat {
        Chat::User(u) => tl::types::InputPeerUser {
            user_id: u.id(),
            access_hash: u.pack().access_hash.unwrap_or(0),
        }
        .into(),
        Chat::Group(g) => tl::types::InputPeerChat {
            chat_id: g.id(),
        }
        .into(),
        Chat::Channel(c) => tl::types::InputPeerChannel {
            channel_id: c.id(),
            access_hash: c.pack().access_hash.unwrap_or(0),
        }
        .into(),
    }
}

/// Get total message count for a chat via lightweight GetHistory(limit=1)
async fn get_total_count(client: &Client, peer: &tl::enums::InputPeer) -> Result<Option<usize>> {
    let result = client
        .invoke(&tl::functions::messages::GetHistory {
            peer: peer.clone(),
            offset_id: 0,
            offset_date: 0,
            add_offset: 0,
            limit: 1,
            max_id: 0,
            min_id: 0,
            hash: 0,
        })
        .await;

    match result {
        Ok(tl::enums::messages::Messages::Slice(slice)) => Ok(Some(slice.count as usize)),
        Ok(tl::enums::messages::Messages::ChannelMessages(cm)) => Ok(Some(cm.count as usize)),
        Ok(tl::enums::messages::Messages::Messages(m)) => Ok(Some(m.messages.len())),
        _ => Ok(None),
    }
}

/// Init a takeout session for bulk export
async fn init_takeout(client: &Client) -> Result<i64> {
    let takeout = client
        .invoke(&tl::functions::account::InitTakeoutSession {
            contacts: false,
            message_users: true,
            message_chats: true,
            message_megagroups: true,
            message_channels: true,
            files: false,
            file_max_size: None,
        })
        .await
        .context("Failed to init takeout session")?;

    match takeout {
        tl::enums::account::Takeout::Takeout(t) => Ok(t.id),
    }
}

/// Finish a takeout session
async fn finish_takeout(client: &Client, takeout_id: i64, success: bool) {
    let _ = client
        .invoke(&tl::functions::InvokeWithTakeout {
            takeout_id,
            query: tl::functions::account::FinishTakeoutSession { success },
        })
        .await;
}

/// Fetch message history via takeout API with rate limiting
async fn fetch_history_batch(
    client: &Client,
    takeout_id: i64,
    peer: &tl::enums::InputPeer,
    offset_id: i32,
    min_id: i32,
) -> Result<(Vec<tl::enums::Message>, bool)> {
    let result = client
        .invoke(&tl::functions::InvokeWithTakeout {
            takeout_id,
            query: tl::functions::messages::GetHistory {
                peer: peer.clone(),
                offset_id,
                offset_date: 0,
                add_offset: 0,
                limit: BATCH_LIMIT,
                max_id: 0,
                min_id,
                hash: 0,
            },
        })
        .await
        .context("Failed to fetch message history")?;

    let messages = match result {
        tl::enums::messages::Messages::Messages(m) => (m.messages, false),
        tl::enums::messages::Messages::Slice(s) => {
            let has_more = s.messages.len() == BATCH_LIMIT as usize;
            (s.messages, has_more)
        }
        tl::enums::messages::Messages::ChannelMessages(cm) => {
            let has_more = cm.messages.len() == BATCH_LIMIT as usize;
            (cm.messages, has_more)
        }
        tl::enums::messages::Messages::NotModified(_) => (vec![], false),
    };

    Ok(messages)
}

/// Extract text content and metadata from a raw TL message
fn format_tl_message(msg: &tl::enums::Message) -> Option<(i32, i32, String)> {
    match msg {
        tl::enums::Message::Message(m) => {
            let text = m.message.trim();
            if text.is_empty() {
                return None;
            }
            let timestamp = Utc
                .timestamp_opt(m.date as i64, 0)
                .single()
                .unwrap_or_else(Utc::now);

            // Use from_id to determine sender name (simplified: just show peer type + id)
            let sender = match &m.from_id {
                Some(tl::enums::Peer::User(u)) => format!("user:{}", u.user_id),
                Some(tl::enums::Peer::Chat(c)) => format!("chat:{}", c.chat_id),
                Some(tl::enums::Peer::Channel(c)) => format!("channel:{}", c.channel_id),
                None => "Unknown".to_string(),
            };

            let line = text.replace('\n', " ");
            Some((
                m.id,
                m.date,
                format!("[{}] {}: {}", timestamp.format("%Y-%m-%dT%H:%M:%SZ"), sender, line),
            ))
        }
        _ => None,
    }
}

/// Fetch command: download messages for a chat using the takeout/export API
pub async fn fetch(client: &Client, paths: &Paths, chat_id: i64, count: u32) -> Result<()> {
    // Resolve chat by iterating dialogs
    let chat = find_chat_by_id(client, chat_id)
        .await
        .with_context(|| format!("Failed to find chat ID: {}", chat_id))?;

    let chat_name = chat.name().to_string();
    let peer = chat_to_input_peer(&chat);
    eprintln!("Fetching messages from: {} ({})", chat_name, chat_id);

    // Load existing meta
    let existing_meta = config::load_meta(paths, chat_id)?;
    let last_message_id = existing_meta.as_ref().map(|m| m.last_message_id).unwrap_or(0);

    if last_message_id > 0 {
        eprintln!("Incremental sync from message ID: {}", last_message_id);
    } else {
        eprintln!("Full sync (no previous data)");
    }

    // Get total message count for progress
    let total = get_total_count(client, &peer).await?;
    if let Some(t) = total {
        eprintln!("Total messages in chat: {}", t);
    }

    // Validate count and convert to usize for comparisons
    if count == 0 {
        bail!("Count must be at least 1");
    }
    let limit = count as usize;

    // Init takeout session
    eprintln!("Initializing takeout session...");
    let takeout_id = init_takeout(client).await?;
    eprintln!("Takeout session started (id: {})", takeout_id);

    // Fetch messages in batches (newest → oldest)
    let mut new_messages: Vec<String> = Vec::new();
    let mut text_fetched: usize = 0;
    let mut limit_reached = false;
    let mut newest_id: i32 = last_message_id;
    let mut offset_id: i32 = 0; // 0 = start from newest
    let mut progress = Progress::new(total);
    let mut last_request = Instant::now();

    loop {
        // Rate limiting: ensure minimum interval between requests
        let elapsed = last_request.elapsed();
        if elapsed < HISTORY_INTERVAL {
            tokio::time::sleep(HISTORY_INTERVAL - elapsed).await;
        }
        last_request = Instant::now();

        let (messages, has_more) =
            fetch_history_batch(client, takeout_id, &peer, offset_id, last_message_id).await?;

        if messages.is_empty() {
            break;
        }

        // Check if we've already reached the limit before processing this batch
        if text_fetched >= limit {
            limit_reached = true;
            break;
        }

        let mut batch_last_id = offset_id;
        for msg in &messages {
            if let Some((msg_id, date, formatted)) = format_tl_message(msg) {
                // Stop at already-fetched boundary
                if msg_id <= last_message_id {
                    continue;
                }

                if msg_id > newest_id {
                    newest_id = msg_id;
                }

                batch_last_id = msg_id;
                // Count towards text limit
                if text_fetched >= limit {
                    limit_reached = true;
                    break;
                }
                text_fetched += 1;
                new_messages.push(formatted);

                // Update progress with timestamp
                progress.fetched += 1;
                progress.last_timestamp = Utc.timestamp_opt(date as i64, 0).single();
                if progress.last_update.elapsed().as_millis() >= 250 {
                    progress.print();
                    progress.last_update = Instant::now();
                }
            } else {
                // Non-text message, still track ID for offset
                if let tl::enums::Message::Message(m) = msg {
                    batch_last_id = m.id;
                    // Count towards progress even if no text
                    progress.fetched += 1;
                    if progress.last_update.elapsed().as_millis() >= 250 {
                        progress.print();
                        progress.last_update = Instant::now();
                    }
                }
            }
        }

        if limit_reached || !has_more || batch_last_id == offset_id {
            break;
        }
        offset_id = batch_last_id;
    }

    progress.finish();

    if limit_reached {
        eprintln!("Limit reached: fetched {} text messages (limit: {})", text_fetched, limit);
    }

    // Finish takeout session
    finish_takeout(client, takeout_id, true).await;
    eprintln!("Takeout session finished.");

    if new_messages.is_empty() {
        eprintln!("No new messages to fetch.");
        return Ok(());
    }

    eprintln!("Writing {} new messages to file...", new_messages.len());

    // Reverse to get chronological order (oldest first)
    new_messages.reverse();

    // Append to chat file
    let chat_file = paths.chat_file(chat_id);
    let mut file = OpenOptions::new()
        .create(true)
        .append(true)
        .open(&chat_file)
        .with_context(|| format!("Failed to open chat file: {:?}", chat_file))?;

    for line in &new_messages {
        writeln!(file, "{}", line)?;
    }

    // Update meta
    let meta = ChatMeta {
        id: chat_id,
        name: chat_name,
        last_message_id: newest_id,
        last_fetched_at: Utc::now(),
    };
    config::save_meta(paths, &meta)?;

    eprintln!(
        "Done! {} messages written to {:?}",
        new_messages.len(),
        chat_file
    );

    Ok(())
}
