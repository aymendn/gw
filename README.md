# gw

All your apps for every AI agent: **silent until asked, one encrypted vault, nothing sent or
deleted without your OK.**

Connect Gmail, TickTick, Notion, GitHub or any MCP server once. Every AI agent on your
computer can then use them, but only when you say so. Until then the agent sees five tiny
tools and nothing runs.

```
Claude Code ─┐
Codex ───────┼─► gw ──► gmail · gmail-work · ticktick · notion · ...
OpenCode ────┤          (connected only while in use)
Antigravity ─┘
```

> **gw: what's on my list today, and any mail I need to answer?**

## Start

```sh
cargo install --path .
gw setup
```

That creates your vault and connects the AI agents it finds (Claude Code, Codex, OpenCode,
Antigravity, Gemini CLI, Pi, Cursor). Restart your agent and tell it:

> **Set up gw for me.**

It does the rest. You approve, sign in, and never paste a password into a chat.

## Adding apps

Ask your agent, use `gw tui`, or:

```sh
gw apps                          # what can be added by name; `gw apps mail` searches
gw add ticktick                  # opens your browser to sign in. Done.
gw add gmail --account work      # a second account
gw add mytool https://example.com/mcp           # any remote MCP server
gw add other -- npx -y some-mcp-server@1.2.3    # any local one
gw remove ticktick
```

### Google

Google requires everyone to have their own free app key, one per Google account. `gw add
gmail` opens the page with everything filled in: create a project, download the file, and gw
picks it up and signs you in. It takes a minute, it's needed once, and it's shared by Gmail,
Calendar, Drive and Tasks on that account.

Why not just a "Sign in with Google" button? An app that has one must pass Google's review,
and all of its users share one small daily allowance for AI agents. With your own key you get
your own allowance, and your mail goes through nobody else.

## Your vault

Keys and sign-ins live in one encrypted file, `~/.gw/vault.gw`. Your computer opens it by
itself: the key is kept in the macOS Keychain or the Linux system keyring (or, on a server
without one, a file only you can read).

`gw setup` shows you a **recovery code**. Put it in your password manager. You need it only on
a new computer, or if this one loses its keychain.

| | |
|---|---|
| Lost the code? | `gw vault recovery` makes a new one, on any computer where gw works |
| Lost the computer? | Your backup of `~/.gw` and the code |
| Lost both? | Nothing is gone for good: sign in to your apps again |
| New computer? | `gw vault export FILE` there, `gw vault import FILE` and `gw vault unlock` here |
| Rather pick a passphrase? | `gw vault passwd` |

## Safety

- **You approve what matters.** Only clearly read-only tools run freely. Sending, changing
  and deleting open a window on your screen, which the AI can't answer.
- **The AI can't loosen the rules.** What an app runs, receives and may do is remembered in
  the vault. If its settings change, even by hand, you're asked again.
- **Secrets stay out of chats.** gw asks you for keys itself. Showing a stored one to a
  program needs your approval too.
- **Apps can't see each other.** Each local one gets its own home folder and none of your
  environment.
- **Nothing on the network.** Agents reach gw through a socket only your user can open. The
  one exception is a local port that is open while you sign in.
- **A log of every call**, in `~/.gw/audit.log`: what was called, never the contents.

What it doesn't do:

- Protect you from malware. A hostile program running as you can do what you can.
- Sandbox local MCP servers. They are ordinary programs; add ones you trust, pin versions.
  While one runs, its own token files are plain text in `~/.gw/run`. Remote apps (nearly all
  of the built-in ones) have none.

## Reference

| | |
|---|---|
| `gw status` | what's set up, what's running, what needs attention |
| `gw tui` | everything on one screen |
| `gw auth APP` | sign in again |
| `gw secret set/get/list/rm` | API keys. `set` asks you; or use `--file` / `--stdin` |
| `gw index [APP]` | refresh the searchable tool list |
| `gw stop [APP]` | stop one app, or the whole service |
| `gw agents [--remove]` | connect or disconnect your AI agents |
| `gw guide` | what the agents read |
| `gw vault status/lock/unlock` | the vault |

### `~/.gw/config.toml`

Edits apply at once.

```toml
idle_minutes = 10                     # stop an app after this long unused
confirm = "dialog"                    # or "deny" (read-only) or "off" (never ask)

[servers.name]                        # its tools are name.tool
url = "https://example.com/mcp"       # a remote server...
bearer = "secret:some_token"          # with a token instead of browser sign-in
headers = { X-Key = "secret:key" }
oauth = { client = "secret:app" }     # for services that need your own app key

# command = "npx"                     # ...or a local one
# args = ["-y", "some-mcp@1.2.3"]
# env = { API_KEY = "secret:key" }
# files = { ".some/keys.json" = "secret:some_json" }
# auth = { command = "npx", args = ["some-mcp", "login"] }   # its own sign-in

skill = "name"                        # ~/.gw/skills/name.md
allow = ["get_*"]                     # runs without asking
confirm = ["export_*"]                # always asks
deny = ["*delete*"]                   # never runs
start_timeout_secs = 90
call_timeout_secs = 180
enabled = true
```

### Skills

`~/.gw/skills/<name>.md` tells agents how you like an app used. They read it only when using
that app, and don't know it exists until then.

### Platforms

macOS and Linux. On a computer without a screen, approvals go through your AI client if it
supports that (MCP elicitation), and are refused otherwise. Windows is not supported yet.

### Under the hood

One Rust binary, about 9 MB of memory while in use, nothing otherwise. The first agent to
connect starts a small service shared by all of them; it exits after 15 idle minutes. Vault:
[age](https://age-encryption.org), post-quantum. Environment variables: `GW_HOME`,
`GW_PASSPHRASE` (the recovery code, for scripts), `GW_NEW_PASSPHRASE`, `GW_KEYSTORE=file|none`.

`cargo test` needs Python 3 and `curl`, and never touches your real gw or keychain. The app
list is `templates/apps.toml`.
