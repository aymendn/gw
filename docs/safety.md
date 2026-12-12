# Safety & Secrets

## Secrets

API keys and OAuth tokens are stored in `~/.gw/secrets.json` with user-only permissions (the
same model as `~/.aws/credentials` or `~/.ssh`). No master password to re-type; the last five
versions are backed up in `~/.gw/backups`.

Moving to a new machine? Run `gw export FILE` on the old one, `gw import FILE` on the new
one, then delete `FILE`.

## How gw keeps things safe

- **Read-only by default.** Tools that send, modify, or delete are hidden from agents until you
  allow them. In **ask me** mode, each write opens a system dialog on your screen that the
  agent cannot click or bypass.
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

## What gw does not do

- It doesn't protect against malware or an agent you've given unrestricted shell access. Any
  process running as your user can read `~/.gw/secrets.json`, just like `~/.aws/credentials`
  or `~/.ssh`. `gw agents` adds deny rules so Claude Code won't read `secrets.json`,
  `backups/`, or `run/` via its file tools or plain `cat`, though a shell script it runs still
  could. Other agents don't support deny rules and are only instructed not to read them.
- It doesn't OS-sandbox local MCP servers. They are normal local processes—only add servers
  you trust and pin their versions. Active server token files live in `~/.gw/run`.
