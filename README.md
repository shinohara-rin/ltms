# ltms

Lightweight Telegram Message Search. `ltms` is a small Rust CLI that logs into Telegram, exports chat messages into plain text files, and lets you search them with `ripgrep`.

## What it does

- Logs into Telegram and saves a local session file.
- Lists your available chats and shows local vs. remote message counts.
- Fetches messages for a chat into append-only text files.
- Supports incremental re-fetches using the last saved Telegram message ID.
- Searches exported messages with `rg`.

## Requirements

- Rust toolchain with Cargo
- `ripgrep` (`rg`) installed and available on `PATH`
- Telegram API credentials:
  - `LTMS_API_ID`
  - `LTMS_API_HASH`

## Setup

### 1. Install dependencies

Install Rust using your preferred method, then make sure `rg` is available:

```bash
rg --version
cargo --version
```

If `rg` is missing:

```bash
# macOS
brew install ripgrep

# Debian/Ubuntu
sudo apt-get install ripgrep
```

### 2. Get Telegram API credentials

Create a Telegram API application and obtain an API ID and API hash. `ltms` reads them from environment variables or prompts for them interactively if they are not set.

### 3. Create a local `.env`

`.env` is already ignored by git.

```dotenv
LTMS_API_ID=123456
LTMS_API_HASH=your_api_hash_here
```

### 4. Build the project

```bash
cargo build
```

You can also run commands directly with `cargo run -- ...` without a separate install step.

## First-time login

Run:

```bash
cargo run -- login
```

On first login, `ltms` will prompt for:

- your phone number in international format
- the login code sent by Telegram
- your 2FA password, if enabled

After a successful login, the session is saved locally so later commands can reuse it.

## Typical workflow

### List chats

```bash
cargo run -- list
```

This prints:

- chat name
- Telegram chat ID
- local/remote message counts in `(local/total)` form
- last fetch time

### Fetch a chat

```bash
cargo run -- fetch 123456789
```

Fetch up to a custom number of text messages:

```bash
cargo run -- fetch 123456789 --count 5000
```

Notes:

- Fetches are incremental after the first run for a chat.
- Messages are stored oldest-first in the local text file.
- Only non-empty text messages are written.
- Multi-line Telegram messages are flattened into a single line.

### Search exported messages

Search all fetched chats:

```bash
cargo run -- search "invoice"
```

Search a single chat:

```bash
cargo run -- search "invoice" --chat-id 123456789
```

`ltms search` passes your pattern to `rg -i`, so matching is case-insensitive by default and uses ripgrep's pattern rules.

## Storage layout

By default, `ltms` stores data in `./ltms_store` under the current working directory:

```text
ltms_store/
  session.bin
  chats/
    <chat_id>.txt
    <chat_id>_meta.json
```

You can override the base directory with `LTMS_STORE_DIR`:

```bash
LTMS_STORE_DIR=/path/to/data cargo run -- list
```

## Message format

Each exported line looks like this:

```text
[2026-03-15T11:42:10Z] user:123456789: message text here
```

The sender label is a Telegram peer identifier, not a resolved display name.

## Command summary

```bash
ltms login
ltms list
ltms fetch <CHAT_ID> [--count <N>]
ltms search <PATTERN> [--chat-id <CHAT_ID>]
```

## Troubleshooting

### `Failed to load session. Run 'ltms login' first.`

Run:

```bash
cargo run -- login
```

### `Session expired. Please run 'ltms login' again.`

Your saved Telegram session is no longer valid. Log in again.

### `Failed to run ripgrep`

Install `ripgrep` and confirm `rg` is on your `PATH`.

### No matches found

`rg` exits with status `1` when nothing matches; `ltms` treats this as a normal result and prints `No matches found.`

## Development

Run the compiled binary help:

```bash
target/debug/ltms --help
```

Or use Cargo during development:

```bash
cargo run -- --help
```
