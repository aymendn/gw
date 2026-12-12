<p align="center">
  <img src="assets/logo.svg" width="96" height="96" alt="gw">
</p>

<h1 align="center">gw</h1>

<p align="center">
  <b>All your apps, for every AI agent.</b><br>
  Silent until asked. Nothing sent or deleted without your OK.
</p>

<p align="center">
  <a href="#start">Start</a> ·
  <a href="#adding-apps">Adding apps</a> ·
  <a href="#several-accounts">Accounts</a> ·
  <a href="#skills">Skills</a> ·
  <a href="#safety">Safety</a>
</p>

<br>

Connect Gmail, TickTick, Notion, GitHub or any MCP server once. Every AI agent on your
computer can then use them: only when you say so, or whenever a request needs one, as you
choose. Agents see which apps you have and five tiny tools; nothing runs until they need it.

<picture>
  <source media="(prefers-color-scheme: dark)" srcset="assets/how-it-works-dark.svg">
  <img src="assets/how-it-works-light.svg" width="100%" alt="AI agents talk to gw, which routes each call to the right app and account, with skills behind it">
</picture>

> **gw: what's on my list today, and any mail I need to answer?**

### Why it's light

Connected directly, many agents load every app's whole tool list before you say anything:
139,000 tokens for the apps below. Claude Code now hides MCP tools behind its own search, so
there the saving is smaller; elsewhere it's all of it. Through gw, every agent sees the same
five small tools and opens an app only when it needs it, and with fewer tools in view it
picks the right one more often.

<picture>
  <source media="(prefers-color-scheme: dark)" srcset="assets/tokens-dark.svg">
  <img src="assets/tokens-light.svg" width="100%" alt="Every app connected directly: 139,000 tokens. Through gw: 600 tokens, 99.6% less">
</picture>

### In your browser

`gw ui` shows everything on one page: your apps and their accounts, what each tool may do,
the skills agents read, what they did, and the config. It runs only on your computer.

<table>
  <tr>
    <td width="50%" valign="top">
      <img src="assets/screenshots/apps.png" width="100%" alt="An app's page in gw ui: two Gmail accounts, the default one, recent calls and what each tool may do">
      <p><b>Apps and accounts</b><br>Each app with its accounts and which one is the default, its skills, recent calls, and whether each tool runs freely or asks you first.</p>
    </td>
    <td width="50%" valign="top">
      <img src="assets/screenshots/add.png" width="100%" alt="Adding an app, or another account of one you have">
      <p><b>Add an app</b><br>Search by name to add an app, or another account of one you already have.</p>
    </td>
  </tr>
  <tr>
    <td width="50%" valign="top">
      <img src="assets/screenshots/skills.png" width="100%" alt="Editing a skill: plain markdown with colored titles">
      <p><b>Skills</b><br>Write the notes agents read before using an app, in plain markdown.</p>
    </td>
    <td width="50%" valign="top">
      <img src="assets/screenshots/config.png" width="100%" alt="Editing config.toml with suggestions">
      <p><b>Config</b><br>Edit <code>config.toml</code> with suggestions and live checks; it saves once it's valid.</p>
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

That creates `~/.gw` and connects the AI agents it finds (Claude Code, Codex, OpenCode,
Antigravity, Gemini CLI, Pi, Hermes Agent, OpenClaw, Cursor). Restart your agent and tell it:

> **Set up gw for me.**

It does the rest. You approve, sign in, and never paste a password into a chat.

From source: `./install.sh` in a checkout (needs Rust; Node too if you change the web page).
`gw setup` asks once whether agents should use gw only when you say "gw", or whenever a
request needs one of your apps. Change it later in `gw ui` (config) or with
`gw setup --use-when asked|relevant`.

Prefer clicking? `gw ui` opens everything in your browser: your apps and accounts, skills,
what agents did, and the config, with a terminal that shows each command as it runs.

## Adding apps

Ask your agent, use `gw tui`, or:

```sh
gw apps                          # what can be added by name; `gw apps mail` searches
gw add ticktick                  # shows a sign-in link: Enter opens it, c copies it
gw add gmail --account work      # a second account: gmail-work
gw add mytool https://example.com/mcp           # any remote MCP server
gw add other -- npx -y some-mcp-server@1.2.3    # any local one
gw remove ticktick
```

### Several accounts

Add a second account with `--account work` (or **+ account** in `gw ui`). Agents then see
one Gmail with two accounts and pick by what you say: "check my work mail" uses the
account aliased `work`. Mark one `default = true` and it's used when you don't say; with no
default, the agent asks you which one instead of guessing. Set both in `gw ui` (edit) or
in `config.toml`:

```toml
[servers.gmail-work]
alias = "work"
default = true
```

### What each tool may do

Read-only tools run freely; anything that sends, changes or deletes asks you first. To
change one, open the app in `gw ui` and click **runs**, **asks** or **blocked** next to
the tool: let an agent list and read mail but never create a draft, say. Patterns like
`send_*` go in `config.toml`; a tool's own name beats a pattern.

### Google

Google requires everyone to have their own free app key, one per Google account. `gw add
gmail` opens the page with everything filled in: create a project, download the file, and gw
picks it up and signs you in. It takes a minute, it's needed once, and it's shared by Gmail,
Calendar, Drive and Tasks on that account.

Why not just a "Sign in with Google" button? An app that has one must pass Google's review,
and all of its users share one small daily allowance for AI agents. With your own key you get
your own allowance, and your mail goes through nobody else.

## Skills

A skill teaches agents to do something well. They're text files in `~/.gw/skills`:

| | |
|---|---|
| `gmail.md` | your notes on an app: how you like it used |
| `notion/meeting-prep` | a skill for an app |
| `daily-brief.md` | a skill for anything |

Many app makers publish good ones. `gw add` gets them for you, and some apps bring their own.
Agents see none of it until they open an app; then they get your notes and one line per skill,
and read a skill only when it fits.

```sh
gw skills                              # what's there, and what could be added
gw skills add notion                   # an app's skills, from its maker
gw skills add owner/repo name          # any from GitHub, after your OK
gw skills update                       # newer versions; your edits stay
```

Edit them in `gw tui`: pick one on the left, click into the text on the right and type. It's a
plain text box, and saves by itself.

## Your secrets

Keys and sign-ins live in `~/.gw/secrets.json`, a plain file only your user can read (like
`~/.aws/credentials` or `~/.ssh`). Nothing to type, no code to keep. The last five versions
are kept in `~/.gw/backups`.

New computer? `gw export FILE` here, `gw import FILE` there, then delete `FILE`. Lost it all?
Nothing is gone for good: sign in to your apps again.

## Safety

- **You approve what matters.** Only clearly read-only tools run freely. Sending, changing
  and deleting open a window on your screen, which the AI can't answer.
- **Changes are noticed.** What an app runs, receives and may do is remembered. If its
  settings change, you're asked again.
- **Secrets stay out of chats.** gw asks you for keys itself. Showing a stored one through
  gw needs your approval too, and agents are told never to open the secrets file.
- **Skills are text.** Programs in them are left out, and any that aren't from an app's own
  maker need your approval.
- **Apps can't see each other.** Each local one gets its own home folder and none of your
  environment.
- **Nothing on the network.** Agents reach gw through a socket only your user can open. The
  one exception is a local port that is open while you sign in.
- **A log of every call**, in `~/.gw/audit.log`: what was called, never the contents.

What it doesn't do:

- Protect you from malware, or from an agent you let run any shell command. Anything
  running as you can read `~/.gw/secrets.json`, as it can `~/.aws/credentials` or
  `~/.ssh`. `gw agents` adds deny rules so Claude Code won't read the secrets, backups
  or `run/` (its file tools and plain `cat`; a script it runs still could). Other agents
  have no such setting; they are only asked not to.
- Sandbox local MCP servers. They are ordinary programs; add ones you trust, pin versions.
  While one runs, its own token files are in `~/.gw/run`.

## Reference

| | |
|---|---|
| `gw status` | what's set up, what's running, what needs attention (including sign-ins about to expire) |
| `gw tui` | everything on one screen |
| `gw ui` | the same in your browser (only on this computer, opened by a private link) |
| `gw auth APP` | sign in again |
| `gw skills [add/update/remove]` | skills |
| `gw secret set/get/list/rm` | API keys. `set` asks you; or use `--file` / `--stdin` |
| `gw index [APP]` | refresh the searchable tool list |
| `gw stop [APP]` | stop one app, or the whole service |
| `gw agents [--remove]` | connect or disconnect your AI agents |
| `gw guide` | what the agents read |
| `gw export FILE` / `gw import FILE` | move everything to another computer |

### `~/.gw/config.toml`

Edits apply at once.

```toml
use_when = "asked"                    # or "relevant": whenever a request needs an app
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

allow = ["get_*"]                     # runs without asking
confirm = ["export_*"]                # always asks
deny = ["*delete*", "create_draft"]   # never runs (an exact name beats a pattern)
start_timeout_secs = 90
call_timeout_secs = 180
enabled = true
```

### Coming next

- **Your agents, side by side.** Each agent's own MCP servers and skills, what they cost in
  tokens, and copying a skill from one agent to another.
- **Smaller answers.** Big responses trimmed before they reach the agent: only the fields
  asked for, pages instead of everything, and large results saved to a file with a short
  summary, always saying what was left out.

### Platforms

macOS and Linux. On a computer without a screen, approvals go through your AI client if it
supports that (MCP elicitation), and are refused otherwise. Windows is not supported yet.

### Under the hood

One Rust binary, about 9 MB of memory while in use, nothing otherwise. The first agent to
connect starts a small service shared by all of them; it exits after 15 idle minutes.
Environment variable: `GW_HOME`.

`cargo test` needs Python 3 and `curl`, and never touches your real gw. The app
list is `templates/apps.toml`.
