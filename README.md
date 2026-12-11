<div align="center">

<img src="docs/logo.svg" width="128" alt="Kalipso logo">

# >_ Kalipso

**Agentic open-source IDE for the terminal, built with WezTerm and Ratatui. Alternative to Cursor and VS Code, with Claude Code, Codex and Gravity CLI.**

[![CI](https://github.com/alexcolls/kalipso/actions/workflows/ci.yml/badge.svg)](https://github.com/alexcolls/kalipso/actions/workflows/ci.yml)
[![Release](https://img.shields.io/github/v/release/alexcolls/kalipso)](https://github.com/alexcolls/kalipso/releases)
[![License: MIT](https://img.shields.io/badge/license-MIT-blue.svg)](LICENSE)

[Documentation](https://alexcolls.github.io/kalipso/) ·
[Installation](docs/installation.md) ·
[Releases](https://github.com/alexcolls/kalipso/releases)

</div>

Kalipso is two separate programs that work well together:

| | **Kalipso** | **kalipso-cli** |
|---|---|---|
| **What** | Desktop terminal: [WezTerm](https://wezterm.org) with [a curated config](https://github.com/alexcolls/wezterm-config), ten live-switchable themes and FiraCode Nerd Font | VS Code/Cursor-style IDE that runs entirely in a terminal |
| **Includes** | Nothing else to install | Project files, git changes and history, an editor, language servers, and Claude Code |
| **AI** | n/a | [Claude Code](https://claude.com/claude-code) (Opus 5.5 at xhigh effort), [Codex](https://github.com/openai/codex), Antigravity CLI, OpenCode, Copilot CLI, Aider, Qwen Code, Cursor CLI, Amp, Crush, Goose and Droid, next to plain terminals |
| **Platforms** | Linux x86_64, Apple silicon macOS, Windows x86_64 | Linux x86_64, Apple silicon macOS, Windows via WSL |

```
┌ 1 Files ┬ 2 Editor ────────┬ 3 Claude ───┐
│         │                  │             │
│         │                  │ > _         │
│         │                  │             │
└─────────┴──────────────────┴─────────────┘
```

## Quick start

**Kalipso (desktop)**

```sh
# Linux x86_64, Apple silicon macOS
curl -fsSL https://raw.githubusercontent.com/alexcolls/kalipso/main/install.sh | sh
```

```powershell
# Windows x86_64, PowerShell
irm https://raw.githubusercontent.com/alexcolls/kalipso/main/install.ps1 | iex
```

On Linux and macOS, `install.sh` installs kalipso-cli too, and the Kalipso window opens it.

**kalipso-cli (terminal IDE), on its own**

```sh
curl -fsSL https://raw.githubusercontent.com/alexcolls/kalipso/main/install-cli.sh | sh
kalipso-cli path/to/project
```

Press **Ctrl+Q** to quit, **Alt+3** for Claude, and `!` in Claude to run a shell command. Without
Claude Code, the Claude pane offers Anthropic's installer. New releases install themselves once you
say yes, so there's nothing to run again.

## Highlights

- **Three panes** with tabs: files, editor and Claude, driven by Alt keys and the mouse. F1 lists every command with its keys, and the footer's buttons open popovers with their commands and settings (keys, Claude's model and effort, every coding agent's skills, git, layout, theme, project stats), next to live market quotes and the project's branch and state.
- **Ten themes and an accent color**, the Kalipso window's own, that work in any terminal that takes color changes.
- **Claude Code on the right**, started as Opus 5.5 at xhigh effort, in tabs. `!` runs shell commands, and everything else is Claude Code's own.
- **Claude sees the editor**: the open file and selection, Alt+K to mention them, and its edits shown as diffs you accept with Ctrl+S.
- **Git next to your files**, like VS Code's Source Control: a Changes tab with every changed file and its diff, and a History tab with the branch graph and every commit. Compare any two branches, cherry-pick, and let Claude write Conventional Commits and pull requests (with no AI attribution) or review your changes.
- **Editor** with undo/redo, find, go to line, git change gutter, and fuzzy file and text search. Files Claude changes reload by themselves.
- **Claude in the editor**: Ctrl+K asks about the selection in a popover by the cursor, or has Claude rewrite it, or fix the problem on the line. Alt+K carries the thread on in a Claude Code tab. Optional suggestions as you type, taken with Tab.
- **Language servers** for Rust, Python, TypeScript, Go and C/C++: diagnostics and go to definition, started only with your consent.
- **Updates itself**: it checks for a release every hour, asks, installs it, and reopens in the same folder with Claude's conversation intact.

## Documentation

Browse it at **<https://alexcolls.github.io/kalipso/>**, or read the Markdown in [`docs/`](docs/).

| Guide | Covers |
|---|---|
| [Installation](docs/installation.md) | Installers, updates, manual and source installs, uninstalling |
| [Kalipso desktop](docs/desktop.md) | The desktop program, keys, themes, platform notes |
| [Using kalipso-cli](docs/cli.md) | Panes, every key binding, editor, search, copying |
| [Language servers](docs/language-servers.md) | Supported servers, consent, features |
| [Troubleshooting](docs/troubleshooting.md) | Alt keys on macOS, WezTerm and tmux; Windows issues |
| [Development](docs/development.md) | Layout, tests, releases, previewing the docs |

## Security

The Claude pane is Claude Code, with your own settings and permission mode. Its permissions are the
security boundary: kalipso-cli adds no sandbox around it. Claude reaches the editor on a local port,
with a token in `~/.claude/ide` that only your user can read. Language servers run project code, so each
one asks before it starts. Git never runs programs a repository's own config names, such as filters,
diff drivers or signature checks, so opening a folder you don't trust runs none of its code.

kalipso-cli asks github.com for the latest release once an hour. It installs one only when you say
yes, with the installer from this repository's `main` branch, which checks each release archive
against its published SHA-256.

## Status

Linux is the tested platform. macOS passes the test suite but hasn't been run by hand; Windows isn't
tested by hand either. See [Kalipso desktop](docs/desktop.md#whats-been-tried).

## Contributing

```sh
tests/run.sh        # unit, integration, installer and e2e tests, offline
tests/e2e/e2e.sh    # just the e2e: drives the real binary in tmux, with a fake claude and language server
```

CI also runs `cargo fmt --check`, `cargo clippy` and the installer tests. See
[Development](docs/development.md).

## License

[MIT](LICENSE)
