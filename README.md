<p align="center">
  <img src="assets/logo.svg" width="96" height="96" alt="gw">
</p>

<h1 align="center">gw</h1>

<p align="center">
  <b>One local MCP gateway for all your AI agents.</b><br>
  Connect your apps once. Keep multiple accounts straight. Approve writes with a native dialog.
</p>

<p align="center">
  <a href="#start">Install</a> ·
  <a href="#adding-apps">Apps</a> ·
  <a href="#multiple-accounts">Accounts</a> ·
  <a href="#skills">Skills</a> ·
  <a href="#safety">Safety</a>
</p>

<br>

If you bounce between Claude Code, Codex, Cursor, or other AI agents, you end up configuring
and signing into the same MCP servers over and over. **gw** is a small local Rust proxy that
sits between all of your agents and your apps (Gmail, Notion, TickTick, GitHub, or any MCP
server).

Connect an app once and every agent on your machine can use it—with named accounts, on-demand
loading so agents only see 5 small tools instead of hundreds, and an OS confirmation dialog
before anything is sent, edited, or deleted.

<picture>
  <source media="(prefers-color-scheme: dark)" srcset="assets/how-it-works-dark.svg">
  <img src="assets/how-it-works-light.svg" width="100%" alt="AI agents talk to gw, which routes each call to the right app and account, with skills loaded on demand">
</picture>

> **gw: what's on my list today, and any mail I need to answer?**

### **139K → 600 tokens** (99.6% less)

Connecting 7 apps directly dumps **139,000 tokens** of tool schemas into context before your first message. Through `gw`, every agent sees **5 small tools (~600 tokens)** and only loads an app when needed.

<picture>
  <source media="(prefers-color-scheme: dark)" srcset="assets/tokens-dark.svg">
  <img src="assets/tokens-light.svg" width="100%" alt="139,000 tokens connected directly vs 600 tokens through gw — 99.6% less">
</picture>

<sub>Measured on 7 apps (260 tools) before the first prompt (~4 chars/token). Claude Code now hides MCP tools behind its own tool search, so the token win is biggest in Codex, Cursor, and other clients—and fewer tools in view means fewer wrong tool calls everywhere.</sub>

### Web UI

Run `gw ui` to manage everything from your browser (localhost only): apps and accounts,
per-tool permissions, skills, recent call logs, and `config.toml`.

<img src="assets/screenshots/apps.png" width="100%" alt="An app's page in gw ui: two Gmail accounts, the default one, recent calls and what each tool may do">

**Apps & accounts** — See every account and which one is the default, recent calls, and toggle any tool between *runs*, *asks*, and *blocked*.

<table>
  <tr>
    <td width="50%" valign="top">
      <img src="assets/screenshots/skills.png" width="100%" alt="Editing a skill: plain markdown with colored titles">
      <p><b>Skills</b><br>Markdown notes and instructions that agents load only when using that app.</p>
    </td>
    <td width="50%" valign="top">
      <img src="assets/screenshots/config.png" width="100%" alt="Editing config.toml with suggestions">
      <p><b>Config</b><br>Edit <code>config.toml</code> with autocomplete and live validation; saves automatically once valid.</p>
    </td>
  </tr>
</table>

## Start

```sh
brew tap aymendn/gw https://github.com/aymendn/gw && brew install aymendn/gw/gw
# or
curl -fsSL https://raw.githubusercontent.com/aymendn/gw/master/install.sh | sh
gw setup
```

`gw setup` creates `~/.gw` and wires up the agents it finds on your machine (Claude Code,
Codex, Cursor, OpenCode, Gemini CLI, Antigravity, Pi, Hermes Agent, OpenClaw). Restart your
agent and tell it:

> **Set up gw for me.**

It handles the rest—you just approve and sign in, without ever pasting a token into chat.

- **Trigger mode:** `gw setup` asks whether agents should only use gw when you mention "gw"
  (`asked`, the default) or automatically whenever a request needs one of your apps
  (`relevant`). Change it anytime in `gw ui` (Config) or via `gw setup --use-when asked|relevant`.
- **Prefer a GUI?** Run `gw ui` to open the local dashboard with a built-in terminal view.
- **Building from source:** Run `./install.sh` inside a checkout (requires Rust, plus Node if
  you edit `ui/`).

## Adding apps

Ask your agent to add one, use `gw ui` / `gw tui`, or run:

```sh
gw apps                                        # browse built-in apps; `gw apps mail` searches
gw add ticktick                                # prints a sign-in link (Enter opens, c copies)
gw add gmail --account work                    # add a second account as gmail-work
gw add mytool https://example.com/mcp          # any remote MCP server
gw add other -- npx -y some-mcp-server@1.2.3   # any local MCP server
gw remove ticktick
```

### Multiple accounts

Add another account with `--account work` (or **+ account** in `gw ui`). Agents see one Gmail
with two accounts and pick based on what you ask—"check my work mail" routes to the `work`
alias. Set `default = true` on one account to use it when you don't specify; without a
default, the agent asks instead of guessing.

```toml
[servers.gmail-work]
alias = "work"
default = true
```

### Per-tool rules

Read-only tools run freely; anything that sends, edits, or deletes pops up a confirmation
dialog. To override a tool, open the app in `gw ui` and click **runs**, **asks**, or
**blocked** next to it—for example, letting an agent read mail while blocking `create_draft`.
Wildcard patterns like `send_*` also work in `config.toml`, and an exact tool name always
wins over a pattern.

### Google sign-in

Google requires your own free OAuth app key (one per Google account). `gw add gmail` opens
Google Cloud with the fields pre-filled: create a project, download the JSON, and gw picks it
up and completes sign-in. You only do this once per account—Gmail, Calendar, Drive, and Tasks
all share it.

Why not a hosted "Sign in with Google" button? A shared OAuth app requires Google's review and
forces every user to share one small daily quota. With your own key you get your own quota,
and your data never touches a third-party server.

## Skills

Skills are plain markdown files in `~/.gw/skills` that tell agents how you want an app used:

| File | Scope |
|---|---|
| `gmail.md` | Your personal notes for an app |
| `notion/meeting-prep` | A reusable skill for a specific app |
| `daily-brief.md` | A general skill for anything |

Many app makers ship official skills—`gw add` pulls them in automatically. Agents don't see
them until they actually open an app; then they get your notes plus a one-line index of
available skills, loading the full text only when relevant.

```sh
gw skills                       # list installed and available skills
gw skills add notion            # install an app's official skills
gw skills add owner/repo name   # install from GitHub (asks for your OK)
gw skills update                # pull updates without overwriting your edits
```

Edit skills in `gw ui` (or `gw tui`) with live markdown highlighting and autosave.

## Secrets

API keys and OAuth tokens are stored in `~/.gw/secrets.json` with user-only permissions (the
same model as `~/.aws/credentials` or `~/.ssh`). No master password to re-type; the last five
versions are backed up in `~/.gw/backups`.

Moving to a new machine? Run `gw export FILE` on the old one, `gw import FILE` on the new
one, then delete `FILE`.

## Safety

- **Native write approvals.** Read-only tools run freely; sending, modifying, or deleting opens
  a system dialog on your screen that the agent cannot click or bypass.
- **Config drift checks.** gw tracks each app's command, endpoint, and permissions. If an
  app's config changes unexpectedly, you're asked to approve it again.
- **Secrets stay out of chats.** gw prompts you for keys directly. Even reading a stored
  secret through gw requires confirmation, and agents are instructed never to touch
  `secrets.json`.
- **Text-only skills.** Executable scripts inside skills are ignored, and third-party skills
  require your approval before install.
- **Isolated local apps.** Each local MCP server runs with its own home directory and a clean
  environment—no shared env vars.
- **Local-only transport.** Agents talk to gw over a user-only Unix socket. The only TCP port
  ever opened is a temporary localhost callback during OAuth sign-in.
- **Audit log.** Every tool call is logged to `~/.gw/audit.log` (tool name and status, never
  payload contents).

**What gw does not do:**

- It doesn't protect against malware or an agent you've given unrestricted shell access. Any
  process running as your user can read `~/.gw/secrets.json`, just like `~/.aws/credentials`
  or `~/.ssh`. `gw agents` adds deny rules so Claude Code won't read `secrets.json`,
  `backups/`, or `run/` via its file tools or plain `cat`, though a shell script it runs still
  could. Other agents don't support deny rules and are only instructed not to read them.
- It doesn't OS-sandbox local MCP servers. They are normal local processes—only add servers
  you trust and pin their versions. Active server token files live in `~/.gw/run`.

## Reference

| Command | What it does |
|---|---|
| `gw ui` | Open the local web dashboard |
| `gw tui` | Open the terminal UI |
| `gw status` | Show configured apps, running state, and expiring sign-ins |
| `gw auth APP` | Re-authenticate an app |
| `gw skills [add\|update\|remove]` | Manage skills |
| `gw secret set\|get\|list\|rm` | Manage secrets (`set` prompts you, or takes `--file` / `--stdin`) |
| `gw index [APP]` | Refresh the searchable tool index |
| `gw stop [APP]` | Stop one app, or shut down the background service |
| `gw agents [--remove]` | Connect or disconnect installed AI agents |
| `gw guide` | Print the instructions sent to agents |
| `gw export FILE` / `gw import FILE` | Move your setup to another machine |

### `~/.gw/config.toml`

Changes take effect immediately.

```toml
use_when = "asked"                    # or "relevant": use gw whenever a request needs an app
idle_minutes = 10                     # shut down an app after this many idle minutes
confirm = "dialog"                    # or "deny" (read-only) or "off" (never prompt)

[servers.name]                        # tools are exposed as name.tool
url = "https://example.com/mcp"       # remote MCP server...
bearer = "secret:some_token"          # bearer token instead of OAuth
headers = { X-Key = "secret:key" }
oauth = { client = "secret:app" }     # for providers requiring your own OAuth app

# command = "npx"                     # ...or a local MCP server
# args = ["-y", "some-mcp@1.2.3"]
# env = { API_KEY = "secret:key" }
# files = { ".some/keys.json" = "secret:some_json" }
# auth = { command = "npx", args = ["some-mcp", "login"] }

allow = ["get_*"]                     # run without prompting
confirm = ["export_*"]                # always prompt
deny = ["*delete*", "create_draft"]   # always block (exact tool names beat patterns)
start_timeout_secs = 90
call_timeout_secs = 180
enabled = true
```

### Coming next

- **Cross-agent MCP & skill manager:** View every agent's MCP servers, skills, and token
  footprint side by side, and copy skills between agents in one click.
- **Response trimming:** Shrink oversized MCP responses before they hit context—field
  filtering, pagination, and saving large payloads to disk with a short summary.

### Platforms

macOS and Linux. On headless machines, write approvals fall back to MCP elicitation if the
client supports it, and are denied otherwise. Windows isn't supported yet.

### Under the hood

Single Rust binary (~9 MB RAM while active, zero when idle). The first agent that connects
starts a shared local daemon, which exits automatically after 15 idle minutes. Override the
data directory with `GW_HOME`.

`cargo test` requires Python 3 and `curl`, and never touches your real `~/.gw`. Built-in app
templates live in `templates/apps.toml`.
