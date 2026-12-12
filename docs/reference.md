# Reference

## CLI commands

| Command | What it does |
|---|---|
| `gw ui` | Open the local web dashboard |
| `gw tui` | Open the terminal UI |
| `gw setup` | Create `~/.gw` and connect installed AI agents (`--use-when asked\|relevant`) |
| `gw status` | Show configured apps, running state, and expiring sign-ins |
| `gw auth APP` | Re-authenticate an app |
| `gw skills [add\|update\|remove]` | Manage skills |
| `gw secret set\|get\|list\|rm` | Manage secrets (`set` prompts you, or takes `--file` / `--stdin`) |
| `gw index [APP]` | Refresh the searchable tool index |
| `gw stop [APP]` | Stop one app, or shut down the background service |
| `gw agents [--remove]` | Connect or disconnect installed AI agents |
| `gw guide` | Print the instructions sent to agents |
| `gw export FILE` / `gw import FILE` | Move your setup to another machine |

## `~/.gw/config.toml`

Changes take effect immediately.

```toml
use_when = "asked"                    # or "relevant": use gw whenever a request needs an app
idle_minutes = 10                     # shut down an app after this many idle minutes
confirm = "deny"                      # write tools: "deny" (read-only, hidden), "dialog" (ask), "off" (auto-accept)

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

## Platforms

macOS and Linux. On headless machines, write approvals fall back to MCP elicitation if the
client supports it, and are denied otherwise. Windows isn't supported yet.

## Under the hood

Single Rust binary (~9 MB RAM while active, zero when idle). The first agent that connects
starts a shared local daemon, which exits automatically after 15 idle minutes. Override the
data directory with `GW_HOME`.

Building from source: run `./install.sh` in a checkout (requires Rust, plus Node if you edit
`ui/`). `cargo test` requires Python 3 and `curl`, and never touches your real `~/.gw`.
Built-in app templates live in `templates/apps.toml`.
