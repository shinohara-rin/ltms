use anyhow::{bail, Context, Result};
use chrono::{DateTime, TimeZone, Utc};
use grammers_client::types::{Chat, Message};
use grammers_client::Client;
use unicode_width::UnicodeWidthStr;
use std::collections::HashMap;
use std::fs::OpenOptions;
use std::io::{self, Write};
use std::time::Instant;

use crate::config::{self, ChatMeta, Paths};

/// Format a message for the text file (ripgrep-friendly)
fn format_message(msg: &Message) -> String {
    let timestamp = Utc.timestamp_opt(msg.date().timestamp(), 0)
        .single()
        .unwrap_or_else(Utc::now);
    
    let sender_name = msg
        .sender()
        .map(|s| match s {
            Chat::User(u) => u.first_name().to_string(),
            Chat::Group(g) => g.title().to_string(),
            Chat::Channel(c) => c.title().to_string(),
        })
        .unwrap_or_else(|| "Unknown".to_string());

    let text = msg.text().replace('\n', " "); // Single line for grep

    format!("[{}] {}: {}", timestamp.format("%Y-%m-%dT%H:%M:%SZ"), sender_name, text)
}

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

    fn update(&mut self, msg: &Message) {
        self.fetched += 1;
        self.last_timestamp = Utc.timestamp_opt(msg.date().timestamp(), 0).single();

        // Update display every 250ms
        if self.last_update.elapsed().as_millis() >= 250 {
            self.print();
            self.last_update = Instant::now();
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

    println!("{:<name_width$} | {:>15} | {}", "Chat Name", "Chat ID", "Last Fetched", name_width = NAME_COL_WIDTH);
    println!("{}", "-".repeat(NAME_COL_WIDTH + 3 + 15 + 3 + "Last Fetched".len()));

    while let Some(dialog) = dialogs.next().await? {
        let chat = dialog.chat();
        let chat_id = chat.id();
        let name = chat.name().to_string();

        let last_fetched = meta_map
            .get(&chat_id)
            .map(|m| m.last_fetched_at.format("%Y-%m-%d %H:%M").to_string())
            .unwrap_or_else(|| "never".to_string());

        // Truncate name safely on display width
        let display_name = truncate_display_width(&name, NAME_COL_WIDTH);
        let pad = NAME_COL_WIDTH.saturating_sub(UnicodeWidthStr::width(display_name.as_str()));
        println!("{}{} | {:>15} | {}", display_name, " ".repeat(pad), chat_id, last_fetched);
        count += 1;
    }

    eprintln!("\nTotal: {} chats", count);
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

/// Fetch command: download messages for a chat
pub async fn fetch(client: &Client, paths: &Paths, chat_id: i64) -> Result<()> {
    // Resolve chat by iterating dialogs
    let chat = find_chat_by_id(client, chat_id)
        .await
        .with_context(|| format!("Failed to find chat ID: {}", chat_id))?;

    let chat_name = chat.name().to_string();
    eprintln!("Fetching messages from: {} ({})", chat_name, chat_id);

    // Load existing meta
    let existing_meta = config::load_meta(paths, chat_id)?;
    let last_message_id = existing_meta.as_ref().map(|m| m.last_message_id).unwrap_or(0);

    if last_message_id > 0 {
        eprintln!("Incremental sync from message ID: {}", last_message_id);
    } else {
        eprintln!("Full sync (no previous data)");
    }

    // Try to get total message count for progress
    let total = {
        let mut iter = client.iter_messages(&chat);
        iter.total().await.ok()
    };

    if let Some(t) = total {
        eprintln!("Total messages in chat: {}", t);
    }

    // Collect new messages (newest first from API)
    let mut new_messages: Vec<String> = Vec::new();
    let mut newest_id: i32 = last_message_id;
    let mut progress = Progress::new(total);

    let mut messages = client.iter_messages(&chat);

    while let Some(msg) = messages.next().await? {
        let msg_id = msg.id();

        // Stop when we reach already-fetched messages
        if msg_id <= last_message_id {
            break;
        }

        // Track newest message ID
        if msg_id > newest_id {
            newest_id = msg_id;
        }

        // Only store non-empty text messages
        if !msg.text().is_empty() {
            new_messages.push(format_message(&msg));
        }

        progress.update(&msg);
    }

    progress.finish();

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
