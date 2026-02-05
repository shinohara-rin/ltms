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
    /// Login to Telegram and save session
    Login,
    /// List available chats with their IDs and last fetch time
    List,
    /// Fetch messages from a chat (incremental if already fetched)
    Fetch {
        /// Chat ID to fetch messages from
        chat_id: i64,
        /// Maximum number of text messages to fetch (0 = invalid, must be >= 1)
        #[arg(short = 'c', long = "count", default_value_t = 2000)]
        count: u32,
    },
    /// Search stored chats using ripgrep
    Search {
        /// Pattern to search for (passed to ripgrep)
        pattern: String,
        /// Optional chat ID to scope the search
        #[arg(long)]
        chat_id: Option<i64>,
    },
}

#[tokio::main]
async fn main() -> Result<()> {
    let cli = Cli::parse();
    let paths = config::Paths::new()?;

    match cli.command {
        Commands::Login => {
            client::login(&paths.session_file).await?;
        }
        Commands::List => {
            let client = client::connect(&paths.session_file).await?;
            commands::list(&client, &paths).await?;
        }
        Commands::Fetch { chat_id, count } => {
            let client = client::connect(&paths.session_file).await?;
            commands::fetch(&client, &paths, chat_id, count).await?;
        }
        Commands::Search { pattern, chat_id } => {
            commands::search(&paths, &pattern, chat_id)?;
        }
    }

    Ok(())
}
