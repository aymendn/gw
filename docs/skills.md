# Skills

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
