<p align="center">
  <img src="assets/logo.svg" width="96" height="96" alt="gw">
</p>

<h1 align="center">gw</h1>

<p align="center">
  <b>Connect your apps once and share them across all your AI agents.</b><br>
  Local Rust MCP gateway · 62+ apps · multiple accounts · native OS popups before writes.
</p>

<p align="center">
  <a href="#quick-start">Quick start</a> ·
  <a href="#whats-in-v10">What's in v1.0</a> ·
  <a href="#web-ui">Web UI</a> ·
  <a href="docs/apps.md">Apps &amp; accounts</a> ·
  <a href="docs/skills.md">Skills</a> ·
  <a href="docs/safety.md">Safety</a> ·
  <a href="docs/reference.md">Reference</a>
</p>

<br>

**gw** sits on your machine between your AI agents (Claude Code, Codex, Cursor, OpenCode,
Antigravity, Gemini CLI, Pi, Hermes, OpenClaw) and your apps (Gmail, Google Drive, Notion,
GitHub, Linear, Slack, Figma, 55+ more, or any custom MCP server).

Instead of setting up OAuth and API keys separately in every agent (and dumping hundreds of tool
schemas into every chat), you connect an app once in `gw`. Credentials stay on your computer,
everything is read-only by default, and writes ask you first with a native OS popup.

<picture>
  <source media="(prefers-color-scheme: dark)" srcset="assets/how-it-works-dark.svg">
  <img src="assets/how-it-works-light.svg" width="100%" alt="AI agents talk to gw, which routes each call to the right app and account with permissions and logging">
</picture>

### **139K → 600 tokens (-99.6%) · ~2× faster multi-app tasks**

Connecting 7 apps directly dumps **139,000 tokens** of tool definitions into context before your
first message. Through `gw`, your agent only sees **5 small tools (~600 tokens)**, finds what it
needs on demand, and runs multiple calls in parallel. On a real Codex multi-app task, that cut the
run from **43.5s (10 calls) down to 22.8s (4 calls)**.

<picture>
  <source media="(prefers-color-scheme: dark)" srcset="assets/tokens-dark.svg">
  <img src="assets/tokens-light.svg" width="100%" alt="139,000 tokens connected directly vs 600 tokens through gw (-99.6%), and 43.5s (10 calls) vs 22.8s (4 calls) on Codex multi-app tasks">
</picture>

<sub>Measured on 7 apps (260 tools) before the first prompt. Claude Code already hides MCP tools behind its own tool search, so the big token savings matter most in Codex, Cursor, and OpenCode. Speedup measured on live Codex (<code>gpt-6-luna</code>) runs pulling Drive files and two Gmail accounts.</sub>

## What's in v1.0

- **Connect once, use in every agent** — 62+ built-in apps (52 official, 10 community) plus any custom MCP server, shared across 9 AI agents. Supports multiple accounts for the same app, like work and personal Gmail, with in-chat sign-in links when an account needs reconnecting.
- **Tiny context footprint &amp; parallel calls** — Replaces hundreds of tool schemas with 5 small tools (`gw_search`, `gw_call`, `gw_connect`, `gw_describe`, `gw_skill`). Search handles synonyms and typos, calls can run in parallel, and oversized responses are trimmed automatically.
- **Native OS popups before writes** — Read-only by default. When an agent tries to send an email, edit a page, or delete something, a system dialog shows the exact action and lets you pick **Deny**, **Allow 15m**, or **Allow** (with a headless fallback if there's no desktop).
- **Per-agent &amp; input-level rules** — Set global defaults, then override per agent (for example: hide work Gmail from Cursor, keep Codex read-only, let Claude Code send with confirmation). You can also restrict a tool by its inputs, like only allowing emails to `@company.com`.
- **Built-in secret &amp; prompt-injection guard** — Stops stored passwords and API keys from being sent out in tool arguments, scrubs leaked secrets from responses, and forces confirmation if an agent tries to write right after reading untrusted external data.
- **Skills, activity log &amp; self-healing** — Attach short markdown notes or pinned GitHub skills that load only when relevant, inspect every call and blocked action in one log, and let `gw` fix conflicting agent configs or import duplicate MCPs automatically.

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

Or run `gw ui` to manage your apps, accounts, permissions, skills, and agents in the browser.

## Web UI

<img src="assets/screenshots/apps.png" width="100%" alt="gw ui Apps view showing connected apps on the left and Gmail Work details on the right">

**Apps &amp; Tool Playground** — Browse connected apps, switch accounts, test any tool live in the built-in playground, and set allow / ask / block rules without digging through config files.

<table>
  <tr>
    <td width="50%" valign="top">
      <img src="assets/screenshots/skills.png" width="100%" alt="gw ui Skills editor">
      <p><b>Skills</b><br>Write per-app notes or install GitHub skills in a markdown editor, loaded only when an agent actually needs them.</p>
    </td>
    <td width="50%" valign="top">
      <img src="assets/screenshots/agents.png" width="100%" alt="gw ui Agents Hub showing connected AI agents">
      <p><b>Agents</b><br>Connect or disconnect 9 AI agents in one place, fix conflicting rules in one click, and move duplicate MCP servers into <code>gw</code>.</p>
    </td>
  </tr>
</table>

<img src="assets/screenshots/config.png" width="100%" alt="gw ui Config editor showing config.toml">

**Config &amp; Secrets** — Edit settings visually or directly in `config.toml` with live validation, and manage API keys stored in your OS keychain.

## Docs

| Guide | What's inside |
|---|---|
| [Apps, accounts &amp; tool rules](docs/apps.md) | Adding apps, multiple accounts (`work` / `personal`), per-agent &amp; input rules, Google sign-in |
| [Skills](docs/skills.md) | App notes, GitHub skills, triggers, and SHA pinning |
| [Safety &amp; secrets](docs/safety.md) | Secret &amp; prompt-injection guard, native approvals, 15m grants, keychain storage, audit log |
| [Reference](docs/reference.md) | CLI commands, `config.toml` options, platforms, building from source |

### Updating

Run `gw update` (or `brew upgrade gw` if installed via Homebrew). It checks the release SHA-256 checksum, restarts the local service, and automatically backs up `~/.gw` before migrating data formats if anything changes between versions.

MIT License · macOS &amp; Linux
