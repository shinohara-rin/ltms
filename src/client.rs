use anyhow::{bail, Context, Result};
use grammers_client::{Client, Config, InitParams, SignInError};
use grammers_session::Session;
use std::fs;
use std::io::{self, BufRead, Write};
use std::path::Path;
use dotenvy::dotenv;

const API_ID_ENV: &str = "LTMS_API_ID";
const API_HASH_ENV: &str = "LTMS_API_HASH";

/// Get API credentials from environment or prompt user
fn get_api_credentials() -> Result<(i32, String)> {
    // Load .env if present
    let _ = dotenv();

    let api_id = match std::env::var(API_ID_ENV) {
        Ok(val) => val.parse::<i32>().context("Invalid API_ID")?,
        Err(_) => {
            eprint!("Enter API ID: ");
            io::stderr().flush()?;
            let mut input = String::new();
            io::stdin().lock().read_line(&mut input)?;
            input.trim().parse::<i32>().context("Invalid API_ID")?
        }
    };

    let api_hash = match std::env::var(API_HASH_ENV) {
        Ok(val) => val,
        Err(_) => {
            eprint!("Enter API Hash: ");
            io::stderr().flush()?;
            let mut input = String::new();
            io::stdin().lock().read_line(&mut input)?;
            input.trim().to_string()
        }
    };

    Ok((api_id, api_hash))
}

/// Prompt for user input
fn prompt(msg: &str) -> Result<String> {
    eprint!("{}", msg);
    io::stderr().flush()?;
    let mut input = String::new();
    io::stdin().lock().read_line(&mut input)?;
    Ok(input.trim().to_string())
}

/// Connect to Telegram, creating a new session
pub async fn login(session_file: &Path) -> Result<Client> {
    let (api_id, api_hash) = get_api_credentials()?;

    eprintln!("Connecting to Telegram...");

    let client = Client::connect(Config {
        session: Session::new(),
        api_id,
        api_hash: api_hash.clone(),
        params: InitParams::default(),
    })
    .await
    .context("Failed to connect to Telegram")?;

    if !client.is_authorized().await? {
        let phone = prompt("Enter phone number (with country code): ")?;
        
        let token = client
            .request_login_code(&phone)
            .await
            .context("Failed to request login code")?;

        let code = prompt("Enter the code you received: ")?;

        match client.sign_in(&token, &code).await {
            Ok(_) => {}
            Err(SignInError::PasswordRequired(password_token)) => {
                let password = prompt("Enter 2FA password: ")?;
                client
                    .check_password(password_token, password.trim())
                    .await
                    .context("Failed to verify 2FA password")?;
            }
            Err(e) => return Err(e).context("Failed to sign in"),
        }

        eprintln!("Logged in successfully!");
    }

    // Save session
    if let Some(parent) = session_file.parent() {
        fs::create_dir_all(parent)
            .with_context(|| format!("Failed to create session directory: {:?}", parent))?;
        if !parent.exists() {
            bail!("Session directory still missing after creation attempt: {:?}", parent);
        }
    }
    eprintln!("Saving session to {:?}", session_file);

    // Serialize to bytes and write manually to avoid any atomic-rename quirks
    let session_bytes = client
        .session()
        .save();

    fs::write(session_file, session_bytes)
        .context("Failed to write session file")?;

    eprintln!("Session saved to {:?}", session_file);

    Ok(client)
}

/// Load existing session and connect
pub async fn connect(session_file: &Path) -> Result<Client> {
    let (api_id, api_hash) = get_api_credentials()?;

    let session = Session::load_file(session_file)
        .context("Failed to load session. Run 'ltms login' first.")?;

    let client = Client::connect(Config {
        session,
        api_id,
        api_hash,
        params: InitParams::default(),
    })
    .await
    .context("Failed to connect to Telegram")?;

    if !client.is_authorized().await? {
        anyhow::bail!("Session expired. Please run 'ltms login' again.");
    }

    Ok(client)
}
