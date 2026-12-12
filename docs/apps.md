# Apps, Accounts & Tool Rules

## Adding apps

Ask your agent to add an app, use `gw ui` / `gw tui`, or run:

```sh
gw apps                                        # browse built-in apps; `gw apps mail` searches
gw add ticktick                                # prints a sign-in link (Enter opens, c copies)
gw add gmail --account work                    # add a second account as gmail-work
gw add mytool https://example.com/mcp          # any remote MCP server
gw add other -- npx -y some-mcp-server@1.2.3   # any local MCP server
gw remove ticktick
```

## Multiple accounts

Add another account with `--account work` (or **+ account** in `gw ui`). Agents see one Gmail
with two accounts and pick based on what you ask—"check my work mail" routes to the `work`
alias. Set `default = true` on one account to use it when you don't specify; without a
default, the agent asks instead of guessing.

```toml
[servers.gmail-work]
alias = "work"
default = true
```

## Per-tool rules

Read-only tools run freely. By default gw is read-only: tools that send, edit, or delete are
hidden from agents, as if they didn't exist. Switch to **ask me** (a native confirmation
dialog before each write) or **auto-accept** under *Write tools* in `gw ui` → config. To
override one tool, open the app in `gw ui` and click **runs**, **asks**, or **off** next to
it—for example, letting an agent create drafts while everything else stays read-only. A
tool's own setting wins over the gateway mode. Wildcard patterns like `send_*` also work in `config.toml`, and an exact tool
name always wins over a pattern.

## Google sign-in

Google requires your own free OAuth app key (one per Google account). `gw add gmail` opens
Google Cloud with the fields pre-filled: create a project, download the JSON, and gw picks it
up and completes sign-in. You only do this once per account—Gmail, Calendar, Drive, and Tasks
all share it.

Why not a hosted "Sign in with Google" button? A shared OAuth app requires Google's review and
forces every user to share one small daily quota. With your own key you get your own quota,
and your data never touches a third-party server.
