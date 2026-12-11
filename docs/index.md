# Kalipso documentation

**>_ Kalipso** is a multi-agent open-source IDE for the terminal, built with [WezTerm](https://wezterm.org) and
[Ratatui](https://ratatui.rs):
an alternative to Cursor and VS Code where Claude Code, Codex, Antigravity CLI, OpenCode, Copilot CLI
and seven more coding agents work side by side, in as many sessions as you like, mixing tools,
models and skills.

It is two separate programs that work well together.

| Program | What it is | Platforms |
|---|---|---|
| **Kalipso** | A desktop terminal: [WezTerm](https://wezterm.org) with a curated configuration, ten live-switchable themes and FiraCode Nerd Font. Nothing else to install. | Linux x86_64, Apple silicon macOS, Windows x86_64 |
| **kalipso-cli** | A VS Code/Cursor-style IDE that runs entirely in a terminal: project files, git changes and history, an editor, and a pane of agent sessions, as many as you like: [Claude Code](https://claude.com/claude-code), [Codex](https://github.com/openai/codex), ten other coding agents' CLIs and plain terminals. | Linux x86_64, Apple silicon macOS, Windows through WSL |

```
┌ 1 Files ┬ 2 Editor ────────┬ 3 Terminal ─────────────────────┐
│         │                  │ 1 claude  2 claude  3 codex  4 … │
│         │                  │ > _                              │
│         │                  │                                  │
└─────────┴──────────────────┴──────────────────────────────────┘
```

## Many agents, one window

The Terminal pane runs as many sessions as you like, and each is its own: a different coding agent,
or the same one on another task or model, with that agent's skills, on its own branch.

- **Twelve agents:** Claude Code, Codex, Antigravity CLI, OpenCode, Copilot CLI, Aider, Qwen Code,
  Cursor CLI, Amp, Crush, Goose and Droid, plus plain terminals. Alt+T picks one for a new tab, and a
  missing one offers its official installer.
- **Any model:** each Claude Code tab starts on the model and effort you choose, from Fable 5.2 to
  Haiku 5.5, and the other agents use their own models and providers.
- **Their skills:** one popover lists every agent's skills, types one into the right tab, and turns
  it on or off in that agent's own settings.
- **Sessions that come back:** reopen Kalipso and each agent picks up where it left off.

Each agent runs unmodified, with your own login, settings and permission rules. See
[Using kalipso-cli](cli.md#terminal-pane-agents-and-shells) and the
[team of agents](tutorials/03-agents.md) tutorial.

## Where to go

| If you want to... | Read |
|---|---|
| Install or update either program | [Installation](installation.md) |
| Know what the desktop program does and how to remove it | [Kalipso desktop](desktop.md) |
| Learn the panes, keys, editor, git tabs and search | [Using kalipso-cli](cli.md) |
| Run several agents at once, with their own models and skills | [A team of agents](tutorials/03-agents.md) |
| Get go-to-definition and diagnostics | [Language servers](language-servers.md) |
| Fix Alt keys, tmux, WezTerm or Windows problems | [Troubleshooting](troubleshooting.md) |
| Build, test and release | [Development](development.md) |

## Platform status

| | Linux | macOS | Windows |
|---|---|---|---|
| Kalipso | tested | not run by hand | not run by hand |
| kalipso-cli | tested | test suite passes, not run by hand | WSL only |
