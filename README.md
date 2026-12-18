<p align="center">
  <img src="assets/logo.svg" width="96" height="96" alt="gw">
</p>

<h1 align="center">gw</h1>

<p align="center">
  <b>One local MCP gateway for all your AI agents.</b><br>
  Connect your apps once. Route multiple accounts. Approve writes with a native dialog.
</p>

<p align="center">
  <a href="#quick-start">Quick start</a> ·
  <a href="#web-ui">Web UI</a> ·
  <a href="docs/apps.md">Apps &amp; accounts</a> ·
  <a href="docs/skills.md">Skills</a> ·
  <a href="docs/safety.md">Safety</a> ·
  <a href="docs/reference.md">Reference</a>
</p>

<br>

**gw** is a local Rust proxy that sits between your AI agents (Claude Code, Codex, Cursor,
OpenCode, Gemini CLI, and more) and your apps (Gmail, Notion, TickTick, GitHub, or any MCP
server). Connect an app once and every agent shares it—with lazy tool loading, named accounts,
and read-only by default: nothing is sent, edited, or deleted unless you allow it.

<picture>
  <source media="(prefers-color-scheme: dark)" srcset="assets/how-it-works-dark.svg">
  <img src="assets/how-it-works-light.svg" width="100%" alt="AI agents talk to gw, which routes each call to the right app and account, with skills loaded on demand">
</picture>

### **139K → 600 tokens** (99.6% less)

Connecting 7 apps directly dumps **139,000 tokens** of tool schemas into context before your
first message. Through `gw`, every agent sees **5 small tools (~600 tokens)** and loads an app
only when needed.

<picture>
  <source media="(prefers-color-scheme: dark)" srcset="assets/tokens-dark.svg">
  <img src="assets/tokens-light.svg" width="100%" alt="139,000 tokens connected directly vs 600 tokens through gw — 99.6% less">
</picture>

<sub>Measured on 7 apps (260 tools) before the first prompt (~4 chars/token). Claude Code hides MCP tools behind its own tool search, so the token win is biggest in Codex, Cursor, and other clients—and fewer tools in view means fewer wrong tool calls everywhere.</sub>

## Quick start

```sh
brew tap aymendn/gw https://github.com/aymendn/gw && brew install aymendn/gw/gw
# or
curl -fsSL https://raw.githubusercontent.com/aymendn/gw/master/install.sh | sh

gw setup
```

Restart your agent and paste this prompt:

```text
Set up gw for me and connect my apps.
```

Or run `gw ui` to add apps, accounts, skills, and tool rules in your browser.

## Web UI

<img src="assets/screenshots/apps.png" width="100%" alt="An app's page in gw ui: two Gmail accounts, the default one, recent calls and what each tool may do">

**Apps & accounts** — Manage multiple accounts, see recent calls, and toggle any tool between *runs*, *asks*, and *blocked*.

<table>
  <tr>
    <td width="50%" valign="top">
      <img src="assets/screenshots/skills.png" width="100%" alt="Editing a skill: plain markdown with colored titles">
      <p><b>Skills</b><br>Markdown notes and instructions loaded only when an agent opens that app.</p>
    </td>
    <td width="50%" valign="top">
      <img src="assets/screenshots/config.png" width="100%" alt="Editing config.toml with suggestions">
      <p><b>Config</b><br>Edit <code>config.toml</code> with autocomplete and live validation.</p>
    </td>
  </tr>
</table>

## Docs

| Guide | What's inside |
|---|---|
| [Apps, accounts & tool rules](docs/apps.md) | Adding apps, multiple accounts (`work` / `personal`), per-tool rules, Google sign-in |
| [Skills](docs/skills.md) | App notes, official & GitHub skills, on-demand loading |
| [Safety & secrets](docs/safety.md) | Native approvals, secrets storage, audit log, and what gw does not do |
| [Reference](docs/reference.md) | CLI commands, `config.toml` options, platforms, building from source |

**Coming next:** Cross-agent MCP & skill manager, and response trimming for oversized MCP outputs.

MIT License · macOS & Linux

### Updates and data migrations

Run `gw update` to install the latest GitHub release. Homebrew users can run `brew upgrade gw`. The updater verifies the release checksum and stops the running service before replacing the binary.

When gw starts, it checks the data format in `GW_HOME` (normally `~/.gw`) and runs any needed migrations, regardless of how gw was installed. Before each migration, gw saves a snapshot in `backups/migration-<old>-to-<new>`; existing backups and temporary cache and run directories are excluded. Symbolic links are preserved as links. The old encrypted vault is migrated when first accessed, since it may require a recovery code.
