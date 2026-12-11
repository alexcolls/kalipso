# Kalipso documentation

**>_ Kalipso** is an agentic open-source IDE for the terminal, built with WezTerm and Ratatui: an
alternative to Cursor and VS Code, with Claude Code, Codex and Antigravity CLI.

It is two separate programs that work well together.

| Program | What it is | Platforms |
|---|---|---|
| **Kalipso** | A desktop terminal: [WezTerm](https://wezterm.org) with a curated configuration, ten live-switchable themes and FiraCode Nerd Font. Nothing else to install. | Linux x86_64, Apple silicon macOS, Windows x86_64 |
| **kalipso-cli** | A VS Code/Cursor-style IDE that runs entirely in a terminal: project files, git changes and history, an editor, terminals, [Claude Code](https://claude.com/claude-code) with Opus 5.5 at xhigh effort, [Codex](https://github.com/openai/codex) and ten other coding agents' CLIs. | Linux x86_64, Apple silicon macOS, Windows through WSL |

```
┌ 1 Files ┬ 2 Editor ────────┬ 3 Claude ───┐
│         │                  │             │
│         │                  │ > _         │
│         │                  │             │
└─────────┴──────────────────┴─────────────┘
```

## Where to go

| If you want to... | Read |
|---|---|
| Install or update either program | [Installation](installation.md) |
| Know what the desktop program does and how to remove it | [Kalipso desktop](desktop.md) |
| Learn the panes, keys, editor, git tabs and search | [Using kalipso-cli](cli.md) |
| Get go-to-definition and diagnostics | [Language servers](language-servers.md) |
| Fix Alt keys, tmux, WezTerm or Windows problems | [Troubleshooting](troubleshooting.md) |
| Build, test and release | [Development](development.md) |

## Platform status

| | Linux | macOS | Windows |
|---|---|---|---|
| Kalipso | tested | not run by hand | not run by hand |
| kalipso-cli | tested | test suite passes, not run by hand | WSL only |
