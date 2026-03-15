use anyhow::{Context, Result};
use grammers_client::{Client, Config, InitParams, SignInError};
use grammers_session::Session;
use std::fs;
use std::io::{self, BufRead, Write};
use std::path::Path;
use dotenvy::dotenv;

const API_ID_ENV: &str = "LTMS_API_ID";
const API_HASH_ENV: &str = "LTMS_API_HASH";

/// Prompt for user input
fn prompt(msg: &str) -> Result<String> { eprint!("{}", msg); io::stderr().flush()?; let mut s = String::new(); io::stdin().lock().read_line(&mut s)?; Ok(s.trim().to_string()) }

/// Get API credentials from environment or prompt user
fn get_api_credentials() -> Result<(i32, String)> {
    let _ = dotenv();
    let api_id = std::env::var(API_ID_ENV).map(|v| v.parse::<i32>().context("Invalid API_ID")).unwrap_or_else(|_| prompt("Enter API ID: ")?.parse::<i32>().context("Invalid API_ID"))?;
    let api_hash = std::env::var(API_HASH_ENV).unwrap_or_else(|_| prompt("Enter API Hash: ").unwrap_or_default());
    Ok((api_id, api_hash))
}

/// Connect to Telegram, creating a new session
pub async fn login(session_file: &Path) -> Result<Client> {
    let (api_id, api_hash) = get_api_credentials()?;
    eprintln!("Connecting to Telegram...");
    let client = Client::connect(Config { session: Session::new(), api_id, api_hash: api_hash.clone(), params: InitParams::default() }).await.context("Failed to connect to Telegram")?;

    if !client.is_authorized().await? {
        let phone = prompt("Enter phone number (with country code): ")?;
        let token = client.request_login_code(&phone).await.context("Failed to request login code")?;
        let code = prompt("Enter the code you received: ")?;
        let r = client.sign_in(&token, &code).await;
        match r {
            Ok(_) => {},
            Err(SignInError::PasswordRequired(t)) => { client.check_password(t, &prompt("Enter 2FA password: ")?).await.context("Failed to verify 2FA password")?; },
            Err(e) => return Err(e).context("Failed to sign in"),
        }
        eprintln!("Logged in successfully!");
    }

    if let Some(p) = session_file.parent() { fs::create_dir_all(p).with_context(|| format!("Failed to create session directory: {:?}", p))?; }
    fs::write(session_file, client.session().save()).context("Failed to write session file")?;
    eprintln!("Session saved to {:?}", session_file);
    Ok(client)
}

/// Load existing session and connect
pub async fn connect(session_file: &Path) -> Result<Client> {
    let (api_id, api_hash) = get_api_credentials()?;
    let session = Session::load_file(session_file).context("Failed to load session. Run 'ltms login' first.")?;
    let client = Client::connect(Config { session, api_id, api_hash, params: InitParams::default() }).await.context("Failed to connect to Telegram")?;
    if !client.is_authorized().await? { anyhow::bail!("Session expired. Please run 'ltms login' again."); }
    Ok(client)
}

/// Try to connect, or login if no session exists
pub async fn connect_or_login(session_file: &Path) -> Result<Client> {
    if session_file.exists() {
        match connect(session_file).await {
            Ok(c) => Ok(c),
            Err(_) => login(session_file).await,
        }
    } else {
        login(session_file).await
    }
}
