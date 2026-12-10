# gw

A lazy MCP gateway. AI clients connect only to `gw`, which shows them five small tools.
Your MCP servers and skills stay out of sight, and not running, until you ask for them.
Every secret lives in one encrypted, portable file.

```
Claude Code ─┐                          ┌ google-personal ┐ started on first use,
Cursor ──────┼─ gw stdio ─► service ────┼ google-work     │ each in its own HOME,
Gemini CLI ──┘             (on demand)  ├ clickup ...     ┘ stopped when idle
                                        └ skills/*.md
```

In any client: **`gw: triage my work inbox`**, or "use the gateway to ...".

## Setup

```sh
cargo install --path .
gw vault init            # choose a passphrase (12+ characters)
gw init                  # starter ~/.gw/config.toml and skills
$EDITOR ~/.gw/config.toml
gw secret set <name>     # for each `secret:<name>` you use
gw auth <server>         # sign in; repeat for each server
claude mcp add --scope user gw -- gw stdio
```

Other clients (Cursor, Gemini CLI, ...): `{"mcpServers": {"gw": {"command": "gw", "args": ["stdio"]}}}`.
Use gw's full path if the client doesn't see your `PATH`.

### Google (Gmail, Calendar, YouTube)

In [Google Cloud Console](https://console.cloud.google.com/):

1. Make a project. Enable the **Gmail**, **Google Calendar** and **YouTube Data v3** APIs.
2. OAuth consent screen: External, then **Publish app**. Left in "Testing", every sign-in
   expires after 7 days. Unpublished-verification warnings are normal for personal use.
3. Credentials > OAuth client ID, type **Desktop app**: store as `google_client_id` and
   `google_client_secret`. One client serves all your Google accounts.
4. For YouTube, another client, type **Web application**, redirect URI
   `http://localhost:31415/oauth2callback`: `youtube_client_id`, `youtube_client_secret`.

## Everyday commands

| | |
|---|---|
| `gw tui` | servers, secrets, skills and the call log in one screen |
| `gw status` | what is running |
| `gw stop [server]` | stop one server, or everything |
| `gw index [server]` | refresh the searchable tool list |
| `gw vault lock` / `unlock` | drop / restore the cached key |
| `gw vault export FILE` | bundle for another machine; there: `gw vault import FILE`, `gw vault unlock` |
| `gw vault passwd` | new passphrase and key; deletes old backups |

## Adding a server

```toml
[servers.name]                        # tools appear as name.tool
command = "npx"                       # a local server...
args = ["-y", "some-mcp@1.2.3"]
env = { API_KEY = "secret:some_key" }
files = { ".some/keys.json" = "secret:some_json" }  # written into its HOME
# url = "https://..."                 # ...or a remote one
# bearer = "secret:token"
# headers = { X-Key = "secret:key" }
skill = "name"                        # ~/.gw/skills/name.md
allow = ["get_*"]                     # runs without asking
confirm = ["export_*"]                # always asks
deny = ["*delete*"]                   # never runs
auth = { command = "npx", args = ["some-mcp", "login"] }  # or { tool = "..." }
start_timeout_secs = 90
call_timeout_secs = 180
```

Remote servers that need a browser sign-in: `npx -y mcp-remote@0.18.1 <url>`.

## Safety

- **Approvals.** A tool runs freely only if it is clearly read-only. Everything else opens
  a macOS dialog, so the model can't approve itself. Change this per tool with the rules above.
- **Accounts can't mix.** Each server gets a private HOME and a minimal environment.
- **Nothing on the network.** Clients reach the service through a Unix socket only you can open.
- **Audit log.** `~/.gw/audit.log` has every call and its argument names, not values.

What it does not protect against:

- A server's token files are plain text in `~/.gw/run/` while it runs, then deleted.
- Programs running as you, including AI agents with a shell, can run `gw secret get` while
  the vault is unlocked (`gw vault lock` prevents that), or edit `config.toml`. Approvals
  guard against mistakes and bad instructions, not against a hostile program on your Mac.
- MCP servers are ordinary programs, not sandboxed. Only add ones you trust; pin versions.

## Files

Everything is in `~/.gw` (or `$GW_HOME`): `vault.gw` (encrypted: secrets and token files),
`backups/` (last 5 vaults), `config.toml`, `skills/`, `cache/`, `logs/`, `audit.log`.

`vault.gw` is a random key encrypted with your passphrase (age, scrypt), followed by the
data encrypted to that key (age, post-quantum hybrid). The key is cached in the macOS
Keychain so nothing has to prompt. After rebuilding gw, macOS may ask once whether it may
use that item: choose "Always Allow".

Scripts can set `GW_PASSPHRASE`, and `GW_NEW_PASSPHRASE` for `passwd`. `GW_KEYSTORE=none`
turns off key caching.

`cargo test` runs everything against temporary folders, without the Keychain.
