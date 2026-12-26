# Changli AI

Changli is an AI assistant for WhatsApp. You run the Rust bot on your computer or server and link it to a WhatsApp account. It answers questions in groups you choose. One account, the bot admin, can also chat with it privately.

Try sending a photo of a receipt with the caption `.ai How much did we spend?` When Changli answers, tap **Reply** and ask `How much each if we split it five ways?` You can keep talking without typing `.ai` again.

Changli sends questions and images to your AI provider. The default is xKiro. You can also connect Brave Search for current information and use video transcripts to summarize YouTube videos. Changli’s default prompts, help text, and status messages are in Indonesian.

[Quick start](#quick-start) · [Chat](#chat-with-changli) · [Commands](#commands) · [Web search](#web-search) · [YouTube](#youtube-summaries) · [Memory and privacy](#memory-and-privacy) · [Configuration](#configuration) · [Tech stack](#tech-stack) · [Architecture](#architecture) · [Development](#development) · [Troubleshooting](#troubleshooting)

## Quick start

Before you start, make sure you have the following.

- Rust 1.95 or newer with Cargo and Git to clone the repository.
- A C compiler and linker for bundled SQLite. On Windows, you can use Visual Studio Build Tools with the C++ desktop workload.
- A WhatsApp account for the bot and a second account for testing. Changli ignores messages from its own account.

### 1. Get the code

```sh
git clone https://github.com/rillToMe/Changli.git
cd Changli
```

Run the remaining commands from the directory that contains [Cargo.toml](Cargo.toml).

### 2. Create a local configuration

If you already have a `.env` file, keep it and update only the settings you need. For a new installation, create `.env` in the project root with these values.

```dotenv
PREFIX=.ai
LOG_LEVEL=info
ADMIN_LID=
ALLOWED_GROUP=
GROUP_CONTEXT_GROUPS=off
XKIRO_API_KEYS=
```

You can pair WhatsApp and test `.ai ping` without an AI key. For AI replies, put a key from your xKiro dashboard after `XKIRO_API_KEYS=`. If you use another provider, set [its base URL and model names](#configuration) too. The [full example](.env.example) lists optional services. Leave unused keys empty and remove any sample values you copied.

This setup keeps group memory off while you test. **If you omit `GROUP_CONTEXT_GROUPS` or leave it empty, Changli saves ordinary messages in every allowed group**, including messages that never mention the bot. Tell the group before you enable this feature.

### 3. Link WhatsApp

```sh
cargo run --locked
```

On the phone with the bot account, open **Linked devices → Link a device** and scan the QR code in the terminal. Wait for `Bot terhubung` (bot connected). Keep the terminal open.

Changli saves the session in `whatsapp.db` and reuses it on startup. After a logout such as a WhatsApp `401`, it requests a new QR code. If WhatsApp rejects the new session before pairing finishes, the process stops.

### 4. Find your account and group IDs

From your second account, send `.ai ping` to the bot in a private chat. Add the bot to each group where you want it to reply, then send `.ai ping` there too. With both access settings empty, Changli stays silent. It still logs the incoming IDs before checking access.

Look for `pesan masuk (adapter)` in the terminal or `logs/app.log`. Here’s a shortened example with fictional IDs.

```text
pesan masuk (adapter) chat=12345678901234@lid sender=12345678901234@lid from_me=false is_group=false
pesan masuk (adapter) chat=120363000000000001@g.us sender=12345678901234:75@lid from_me=false is_group=true
```

Use the admin’s `sender` value for `ADMIN_LID`. Drop any device suffix such as `:75` and keep `@lid`. An international phone number in the form `15550100001@s.whatsapp.net` also works. For each group, copy the full `chat` value ending in `@g.us`.

Press `Ctrl+C`, edit the two lines in `.env`, and substitute your own IDs. Separate multiple groups with commas.

```dotenv
ADMIN_LID=12345678901234@lid
ALLOWED_GROUP=120363000000000001@g.us,120363000000000002@g.us
```

Leave `ALLOWED_GROUP` empty for private use only. Run `cargo run --locked` again and send `.ai ping` from the admin account. You should see `Pong` and a status report. If you set `XKIRO_API_KEYS`, try `.ai Explain how a solar panel works.`

## Chat with Changli

| What you want to do | What to send |
| --- | --- |
| Ask a question | `.ai What can I cook with chicken and rice?` |
| Call Changli in a group | Type `@`, select the bot from WhatsApp’s list, then write your question. |
| Ask a follow-up | Use **Reply** on Changli’s message and type `Can you make that vegetarian?` |
| Ask about a photo | Add `.ai What does this sign say?` as the caption, or reply to a regular photo with that question. |

People can save the bot under different names. In groups, Changli checks which account you tagged. Mentioning someone else alone won’t trigger an answer. In the admin’s private chat, a leading `@name` also works as a shortcut.

Changli shows a typing indicator while it prepares an answer, then replies directly to the question. In groups, it also tags the person who asked. It converts common Markdown formatting to WhatsApp’s bold, italic, strikethrough, list, and code styles.

## Commands

Start a command with your configured prefix (`.ai` in these examples) or either alias, `.ch` or `.changli`. Command names ignore case. A mention or reply on its own goes to the AI, so replying with `clear` won’t erase anyone’s history.

| Command | What it does | Who can use it | Cooldown |
| --- | --- | --- | --- |
| `.ai help` | Lists available commands. | Everyone with access | 3s |
| `.ai ping` | Reports latency, uptime, and memory use. | Everyone with access | 5s |
| `.ai owner` | Shows the owner profile built into the code. | Everyone with access | 5s |
| `.ai remind 30m check the oven` | Tags you in the same chat when the timer ends. | Everyone with access | 3s |
| `.ai yt-ts <YouTube URL>` | Summarizes a video transcript in Indonesian. | Everyone with access | 30s |
| `.ai memory` | Shows group memory statistics or private memory as JSON. | Bot admin | 5s |
| `.ai clear` | Clears Changli’s memory for the current chat. | Bot admin | 10s |

The cooldown is how long each person waits before repeating that command. Wait at least two seconds between different commands.

For reminders, use one whole number followed by `s`, `m`, `h`, or `d` for seconds, minutes, hours, or days. For an hour and a half, write `90m`. The longest reminder is seven days. Restarting the bot cancels pending reminders.

The bot checks `ADMIN_LID` against WhatsApp account IDs. Changing a display name or becoming a WhatsApp group admin won’t grant bot admin access.

In Changli’s persona, Adit is her husband. Only the account configured in `ADMIN_LID` gets that greeting. Changli answers common questions about her husband and requests for private instructions locally, even during roleplay.

When you ask who Changli is or which model she uses, the bot sends a short version of the question and the available chat context to the AI provider. It skips web search. If the draft repeats an earlier reply or contains a known model name, Changli tries once more before using a short fallback. Only the final reply and the shortened question go into conversation memory when it’s enabled.

## Web search

Set `BRAVE_API_KEY` in `.env` and restart the bot. To choose exactly when Changli searches, set `BRAVE_AUTO_SEARCH=false` and ask explicitly.

```text
.ai browse latest stable Rust release
```

You can also mention the bot or reply to it with `search` or `cari di web` followed by your topic.

With `BRAVE_AUTO_SEARCH=true`, you can simply ask `.ai What changed in the latest Rust release?` For short, single-line text questions, the model can answer directly or call the `web_search` tool once. If the gateway rejects tool calls, Changli checks for keywords about current topics. To skip automatic search for a question, include `without searching the web` or `tanpa internet`.

Brave receives search terms from the current message, sometimes the entire question. Changli doesn’t append the chat history, quoted message, or sender profile to the search query. Include the topic in your question and leave out private details.

Changli gives the model snippets from up to five results and adds source links to the reply. It doesn’t open the pages. If the model fails to summarize the results, Changli still sends the links.

Search accepts text only, up to 600 characters and 75 words. Each account can search once every eight seconds. Across all chats, the bot can make one search per second.

## YouTube summaries

Send `.ai yt-ts` followed by a YouTube watch, `youtu.be`, or Shorts link. You need an AI key for the summary and at least one transcript source for a video that isn’t already cached.

1. Changli checks `data/transcript/` for a saved transcript.
2. If you set `SUPADATA_API_KEY`, it asks Supadata for captions.
3. If captions are missing or too short, Changli can download the audio with `yt-dlp` and upload it to AssemblyAI. To use this fallback, set `ASSEMBLYAI_API_KEYS` and install `yt-dlp`, `ffmpeg`, and `ffprobe` on your `PATH`.

The cache keeps the full transcript. The summary model receives roughly the first 30,000 bytes of text, so a summary can miss the end of a long video.

## Memory and privacy

Group discussions and private chats have separate histories. For example, if two people in a group discuss a budget and you ask `@Changli How much is left?`, the bot can use that discussion when group memory is on. With memory off, quote the budget message and add `.ai How much is left?`

### Group memory

`ALLOWED_GROUP` controls where Changli can reply. `GROUP_CONTEXT_GROUPS` controls where it remembers conversations. To let it answer in two groups but remember only the first, use the following settings.

```dotenv
ALLOWED_GROUP=120363000000000001@g.us,120363000000000002@g.us
GROUP_CONTEXT_GROUPS=120363000000000001@g.us
```

With memory enabled, Changli saves text and captions, sender IDs, display names, and timestamps. When someone asks a question, the model can see up to 50 recent entries, that person’s last three question-and-answer pairs, and eight highlights selected locally from older messages. Each entry holds up to 1,000 characters from a member or 3,000 from the bot.

All three parts cover the last six hours, measured from the original message time. Changli prunes expired entries when it accesses group memory, at startup, and every 15 minutes while running.

### Private memory

For private text questions, Changli sends the model up to eight entries from the past 24 hours plus a saved summary. Each question and answer counts as a separate entry. Once the history reaches 20 entries, Changli tries to summarize the oldest 15. Older data can stay on disk even after the 24-hour window closes.

For private photo questions, the vision model gets the current image and prompt without the saved private history.

### What leaves your computer

The AI provider can receive your question, display name, quoted text, relevant history, and any image you ask it to analyze. Changli uses temporary member numbers to label speakers in group history. Even with group memory off, a question can include sender details and a quote.

Changli skips view-once messages in conversation memory and ignores quoted view-once photos. If you ask a question in the original view-once caption, Changli still sends the image to the vision provider.

### Local files

Keep your QR code, `.env`, session database, data directory, and logs private. At the default log level, incoming message IDs and account IDs appear in logs even for blocked chats.

| Default path | Contents |
| --- | --- |
| `whatsapp.db` | Linked device session and recent message IDs used to prevent duplicate replies. |
| `data/groups/` | One JSON file per group with shared memory. |
| `data/private/` | Private conversation history and summaries by account. |
| `data/transcript/` | Cached video transcripts and temporary audio files. |
| `data/usage.json` | Daily AI token counts by sender, using UTC. |
| `logs/app.log` | Application logs. The bot doesn’t rotate this file. |

Use `.ai clear` in the chat whose memory you want to erase. WhatsApp messages, other chats, logs, token counts, cached transcripts, and the linked device session stay in place.

## Configuration

Restart Changli after editing `.env`. The defaults come from [the configuration loader](crates/infra/src/config.rs). The quick start overrides group memory to keep it off. The full [.env.example](.env.example) enables automatic search when a Brave key is present.

| Variable | Default | Purpose |
| --- | --- | --- |
| `PREFIX` | Required | Main command prefix. The examples use `.ai`. |
| `ADMIN_LID` | Empty | One account for private chat and admin commands. |
| `ALLOWED_GROUP` | Empty | Comma-separated group IDs. Empty blocks all groups. |
| `GROUP_CONTEXT_GROUPS` | All allowed groups | Use `off` or list the allowed groups that should keep memory. |
| `XKIRO_API_KEYS` | Empty | One or more comma-separated keys for chat, images, and summaries. Changli can rotate keys after a rate limit. |
| `XKIRO_BASE_URL` | `https://api.xkiro.com/v1` | OpenAI-compatible endpoint. Changli appends `/chat/completions`. |
| `XKIRO_MODEL` | `qwen/qwen3.7-flash:free` | Chat model. Choose one with tool calling for automatic search. |
| `XKIRO_VISION_MODEL` | `qwen/qwen3-vl-plus:free` | Model for images. |
| `XKIRO_SUMMARY_MODEL` | `qwen/qwen3.7-flash:free` | Model for video summaries. Set this separately if you change providers. |
| `BRAVE_API_KEY` | Empty | Enables web search. `BRAVE_SEARCH_API_KEY` also works. |
| `BRAVE_AUTO_SEARCH` | `false` | Set to `true` to let the AI decide when to search. Requires a Brave key. |
| `SUPADATA_API_KEY` | Empty | Fetches YouTube captions. |
| `ASSEMBLYAI_API_KEYS` | Empty | Comma-separated transcription keys. For one key you can use `ASSEMBLYAI_API_KEY`. |
| `YTDLP_BIN` | `yt-dlp` | Executable name or path for audio downloads. |
| `DATA_DIR` | `data` | Directory for memory, transcripts, and token counts. |
| `SESSION_DB` | `whatsapp.db` | SQLite database path. |
| `LOG_DIR` | `logs` | Directory for `app.log`. |
| `LOG_LEVEL` | `info` | Log filter. `RUST_LOG` takes precedence when set. |

Older setups can still use `GROQ_API_KEYS`, `GROQ_MODEL`, and `CEREBRAS_MODEL` as fallbacks for `XKIRO_API_KEYS`, `XKIRO_MODEL`, and `XKIRO_SUMMARY_MODEL` respectively.

## Tech stack

| Part | Tools |
| --- | --- |
| Language and runtime | Rust 2024 edition, Cargo workspace, Tokio for async tasks. |
| WhatsApp | `whatsapp-rust` 0.9.0 for messaging and linked devices, `qrcode` for terminal pairing. |
| AI and search | `reqwest` with Rustls for HTTP, an OpenAI-compatible Chat Completions API, and Brave Search for web results. |
| Storage | SQLite and Diesel for the session and duplicate checks. Serde and `serde_json` for local files. |
| Configuration and logs | `dotenvy` for `.env` and `tracing` for terminal and file logs. |

[Cargo.toml](Cargo.toml) lists the shared dependencies. [Cargo.lock](Cargo.lock) pins the versions used by `--locked` builds.

## Architecture

Changli uses ports and adapters. The application defines what it needs from WhatsApp, the AI gateway, and storage through Rust traits called [ports](crates/app/src/ports). The infrastructure crate implements those traits. This lets tests simulate an entire group conversation without connecting to WhatsApp.

| Package | Responsibility |
| --- | --- |
| [`changli`](src/main.rs) | Loads configuration, starts logging, and runs the WhatsApp client. |
| [`changli-domain`](crates/domain/src) | Defines messages, account IDs, and validation rules for inputs such as reminder durations and video IDs. |
| [`changli-app`](crates/app/src) | Decides who can use the bot, routes commands, builds the AI prompt, and manages memory. Depends on the domain crate. |
| [`changli-infra`](crates/infra/src/lib.rs) | Connects the application to WhatsApp, HTTP services, SQLite, and JSON files. Depends on the app and domain crates. |

### How a message becomes a reply

```text
WhatsApp event
  ├─ Offline, pre-start, or known replay → skip before routing or saving anything
  └─ Read the sender, text, mentions, media, and quoted message
      ├─ Ordinary message → update group memory if enabled, then stop
      └─ Prefix, mention, or reply to Changli
          └─ Check chat access, permissions, and cooldowns
              ├─ Known command with a prefix → run the command
              └─ AI question → check for duplicates and gather context
                  ├─ Photo → vision model
                  └─ Text  → built-in answer or chat model with optional search
```

The [WhatsApp adapter](crates/infra/src/whatsapp/event.rs) turns an event into an `IncomingMessage`. The [router](crates/app/src/router.rs) recognizes commands and questions. [Message processing](crates/app/src/process_message.rs) handles ordinary group messages separately, so they can add context without starting an AI request.

For AI requests, the [inbox](crates/infra/src/whatsapp/inbox.rs) remembers message IDs for about 24 hours across restarts of the same linked device using the same database. It can also filter repeated text from the same sender in the same chat for eight seconds. Replies to different messages count separately. The [AI handler](crates/app/src/middleware/ai_fallback.rs) formats the answer, sends it through WhatsApp, and records the reply when memory is enabled.

### Switching between a development machine and a server

Stop the development bot before you start the server, and vice versa. Each installation keeps its own `whatsapp.db` and conversation files. Two running copies can both answer the same live message. Keep the server clock synchronized and leave the server's session database in place when replacing the executable.

Changli [filters incoming messages](crates/infra/src/whatsapp/delivery.rs) before it runs commands, updates memory, or calls an AI provider. It skips the offline queue and messages sent before startup, even if nobody answered them. If you sent a question while the bot was down, send it again after `Bot terhubung` appears.

WhatsApp can still sync messages and request missing content. The filter tracks up to 16,384 recent offline or unreadable message IDs by chat in memory. This catches retries that arrive with a new timestamp. For a recovery marked with a phone resend request ID (PDO), Changli only accepts the message if it saw the original failure live in this session.

### Run Changli on Debian with systemd

The [service file](deploy/changli.service) assumes the Linux user is `changli` and the executable is `/home/changli/deploy/changli-ai/changli`. Adjust `User`, `WorkingDirectory`, and `ExecStart` if your setup differs. Keep `.env` and the existing session in the working directory. The service user needs write access there.

Stop any manually started copy. Upload `changli.service` next to the Linux executable, then run these commands on the server as the bot user with sudo access.

```sh
cd /home/changli/deploy/changli-ai
chmod +x changli
sudo install -m 0644 changli.service /etc/systemd/system/changli.service
sudo systemctl daemon-reload
sudo systemctl enable --now changli.service
sudo systemctl status changli.service --no-pager
sudo journalctl -u changli.service -n 30 -f -o cat
```

Wait for `Bot terhubung`. If WhatsApp requests pairing, scan the QR code from the log in a private terminal. Press Ctrl+C to leave the log view. You can now disconnect from SSH. The service starts at boot and retries ten seconds after the process exits. To pause it for development, run `sudo systemctl stop changli`. Use `sudo systemctl start changli` to resume or `sudo systemctl restart changli` after editing `.env`.

## Development

Run the standard tests, check for warnings, and build a release binary from the repository root.

```sh
cargo test --workspace --locked
cargo clippy --workspace --all-targets --locked --no-deps -- -D warnings
cargo build --release --locked
```

The executable is `target/release/changli` or `target\release\changli.exe` on Windows. Run it from the project root to keep using the same relative paths for the session, data, and logs.

Two optional tests use real API quota. The first needs a chat model that supports tools and `BRAVE_AUTO_SEARCH=true`. It simulates Brave Search. The second calls both the model and Brave. Neither sends WhatsApp messages.

```sh
cargo test --locked -p changli-infra --test group_context live_model_decides_when_to_search_in_a_reply -- --ignored
cargo test --locked -p changli-infra --test web_tool_live -- --ignored
```

### Customize your bot

- Edit [prompt.rs](crates/app/src/ai/prompt.rs) to change Changli’s personality and reply style. Keep the personal details in [identity.rs](crates/app/src/ai/identity.rs) in sync with that prompt. [address.rs](crates/app/src/ai/address.rs) controls the admin nickname `sayang`.
- Update [owner.rs](crates/app/src/commands/owner.rs) to change what `.ai owner` displays. The owner profile stays the same when you change `ADMIN_LID`.
- To add a command, implement [`Command`](crates/app/src/commands/traits.rs), declare the module in [mod.rs](crates/app/src/commands/mod.rs), and register it in [`build_all()`](crates/app/src/commands/registry.rs). Its metadata supplies the help text, permission, and cooldown.
- To change how Changli searches, start with [the search decision](crates/app/src/ai/browse.rs), [the chat provider](crates/infra/src/ai/openai.rs), and [the Brave adapter](crates/infra/src/ai/brave.rs).

## Troubleshooting

| Symptom | What to check |
| --- | --- |
| No QR code appears. | Look for `Bot terhubung`. An existing session can reconnect without a scan. |
| The bot connects but ignores `.ai ping`. | Check `from_me=false` in the log. Compare `sender` with `ADMIN_LID` for private chats or `chat` with `ALLOWED_GROUP` for groups. Restart after edits. |
| `.ai ping` works but AI questions fail. | Check `XKIRO_API_KEYS`, the model name, and the base URL. Search the log for `AI gagal menjawab`. |
| A group mention gets no reply. | Select the bot from the WhatsApp mention list and include a question. Typing a saved contact name alone won’t tag the bot. |
| Changli loses track of a discussion. | Have the bot admin run `.ai memory` in that chat. Quote the relevant message if it has fallen outside the memory window. |
| Automatic search never runs. | Try `.ai browse latest Rust release`. Check the startup log for `Brave Search` with `enabled=true` and `auto_search=true`. |
| `.ai yt-ts` can’t get a transcript. | Check the video link, caption key, and audio fallback setup. Look for `Transcript error` in the log. |
| `.ai ping` reports 0 MB of RAM. | The current memory estimate only works on Linux. |

## License

The workspace declares `UNLICENSED` in [Cargo.toml](Cargo.toml).
