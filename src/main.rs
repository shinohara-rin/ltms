mod client;
mod commands;
mod config;

use anyhow::Result;
use clap::{Parser, Subcommand};

#[derive(Parser)]
#[command(name = "ltms")]
#[command(about = "Lightweight Telegram Message Search - export chats to ripgrep-friendly files")]
#[command(version)]
struct Cli {
    #[command(subcommand)]
    command: Commands,
}

#[derive(Subcommand)]
enum Commands {
    /// Fetch messages from a chat (incremental if already fetched). Without chat_id, shows chat list.
    Fetch {
        /// Chat ID to fetch messages from (optional - shows list if not provided)
        #[arg()]
        chat_id: Option<i64>,
        /// Maximum number of text messages to fetch
        #[arg(short = 'c', long = "count", default_value_t = 2000)]
        count: u32,
        /// Output as JSON for scripting (only for list mode)
        #[arg(long)]
        json: bool,
    },
    /// Search stored chats using ripgrep
    Search {
        /// Pattern to search for (passed to ripgrep)
        pattern: String,
        /// Optional chat ID to scope the search
        #[arg(long)]
        chat_id: Option<i64>,
        /// Output as JSON for scripting
        #[arg(long)]
        json: bool,
    },
}

#[tokio::main]
async fn main() -> Result<()> {
    let cli = Cli::parse();
    let paths = config::Paths::new()?;

    match cli.command {
        Commands::Fetch { chat_id, count, json } => {
            let client = client::connect_or_login(&paths.session_file).await?;
            if chat_id.is_none() {
                // No chat_id provided - show list
                commands::list(&client, &paths, json).await?;
            } else {
                commands::fetch(&client, &paths, chat_id, count).await?;
            }
        }
        Commands::Search { pattern, chat_id, json } => {
            commands::search(&paths, &pattern, chat_id, json)?;
        }
    }

    Ok(())
}
