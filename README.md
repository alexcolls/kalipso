<div align="center">

<img src="docs/logo.svg" width="112" alt="Kalipso logo">

# >_ Kalipso

**Multi-agent open-source IDE for the terminal, built with [WezTerm](https://wezterm.org) and [Ratatui](https://ratatui.rs). Alternative to Cursor and VS Code: run Claude Code, Codex, Antigravity CLI, OpenCode, Copilot CLI and seven more coding agents side by side.**

Files, editor, git and as many agent sessions as you like in one keyboard-driven window, each with
the tool, model and skills that suit its task.

[![CI](https://github.com/nexow-ai/kalipso/actions/workflows/ci.yml/badge.svg)](https://github.com/nexow-ai/kalipso/actions/workflows/ci.yml)
[![Release](https://img.shields.io/github/v/release/nexow-ai/kalipso)](https://github.com/nexow-ai/kalipso/releases)
[![License: MIT](https://img.shields.io/badge/license-MIT-blue.svg)](LICENSE)

[Install](#install) ·
[Keys](#keys-to-know) ·
[Features](#features) ·
[Documentation](https://kalipso.sh/) ·
[Releases](https://github.com/nexow-ai/kalipso/releases) ·
[Built with](#built-with)

</div>

![kalipso-cli with the Explorer on the left, showing the Files tree, src/claude.rs open in the editor with twelve lines selected, and Claude Code on the right, whose prompt shows those twelve selected lines](docs/screenshot.png)

<sub>kalipso-cli on its own repository, in the Kalipso window's default theme. Claude Code sees the
lines selected in the editor.</sub>

## Why Kalipso

- **Multi-agent, not one assistant.** Twelve coding agents' CLIs run side by side in tabs, as many
  sessions as you like: Claude Code, Codex, Antigravity CLI, OpenCode, Copilot CLI, Aider, Qwen Code,
  Cursor CLI, Amp, Crush, Goose and Droid, next to plain terminals. They pick up their last session
  when Kalipso reopens, all but Amp, which starts a new thread.
- **Different tools, models and skills per session.** Two Claude tabs can run Opus 5.5 and Haiku 5.5
  while Codex and OpenCode use their own models and providers. One popover lists every agent's
  skills, sends one to the right tab, and turns them on or off in each agent's own settings.
- **The agent is a pane, not a plugin.** Each runs as itself, with your logins, settings, MCP servers
  and permission rules. Claude Code also connects to the editor as its IDE: it sees the open file and
  selection, and shows its edits as diffs you accept with Ctrl+S.
- **Git that writes its own commits.** Claude groups your changes into Conventional Commits and
  writes pull requests, with no AI attribution, and your own git makes them, hooks included.
- **Just a terminal program.** One Rust binary that runs in any terminal, tmux included. No Kalipso
  account and no telemetry: the only requests it makes itself are an hourly release check on GitHub and the
  footer's market quotes, and both turn off.

## Install

Kalipso is two programs that work well together:

| | **Kalipso** (desktop) | **kalipso-cli** (terminal IDE) |
|---|---|---|
| **What** | [WezTerm](https://wezterm.org) with [a curated config](https://github.com/alexcolls/wezterm-config), twenty live-switchable themes and FiraCode Nerd Font. On Linux and macOS it opens kalipso-cli in the folder you start it from | The IDE itself, in any terminal: files, git, editor, language servers, Claude Code and other coding agents |
| **Linux x86_64** | Tested | Tested |
| **Apple silicon macOS** | Not run by hand yet | Test suite passes, not run by hand yet |
| **Windows x86_64** | Not run by hand yet | Through WSL |

**Kalipso, with kalipso-cli included** (Linux and macOS):

```sh
curl -fsSL https://raw.githubusercontent.com/nexow-ai/kalipso/main/install.sh | sh
```

**Kalipso on Windows**, in PowerShell:

```powershell
irm https://raw.githubusercontent.com/nexow-ai/kalipso/main/install.ps1 | iex
```

**kalipso-cli on its own**, for the terminal you already use:

```sh
curl -fsSL https://raw.githubusercontent.com/nexow-ai/kalipso/main/install-cli.sh | sh
kalipso-cli path/to/project
```

Open Kalipso from your applications menu: it reopens the project you worked in last, or the first
time shows a welcome with your git repositories and the tutorials. Or run `kalipso [folder]` or
`kalipso-cli [folder]`. If
Claude Code isn't installed, its tab offers Anthropic's installer. You then log in with your
Claude plan or an API key, which Kalipso never sees. New releases install themselves once you say
yes, so there's nothing to run again.

Also useful: `git` for the Git tabs, the [GitHub CLI](https://cli.github.com/) (`gh`) for pull
requests, and [language servers](docs/language-servers.md) for go to definition: see
[What else you need](docs/installation.md#what-else-you-need). To build from source you need Rust
1.89 or newer. See [Installation](docs/installation.md) for manual installs, updates and
uninstalling.

## Keys to know

| Key | Action |
|---|---|
| Alt+← / Alt+→ | Previous / next tab, on across the panes: Files, Changes, History, the editor's files, the Terminal pane's tabs, and round |
| Alt+1 … Alt+9 | A tab of the focused pane: Alt+2 in the Explorer is Changes. In the Kalipso window only Alt+1 … Alt+4, as Alt+5 to Alt+0 switch its themes |
| Ctrl+P | Find a file by name |
| Alt+F | Search the project's text |
| F1 | Every command, with its keys |
| Alt+T / Alt+W | New tab / close it. In the Terminal pane, the new tab asks which agent or shell to run |
| Right-click a tab | Its menu: new, reopen the tab closed last (Alt+Shift+T or Alt+U), duplicate (Alt+Shift+D), rename (Alt+Shift+R), close. Project tabs too |
| Alt+K | Mention the open file and its selected lines in Claude's prompt |
| Ctrl+K | In the editor, ask Claude about the selection, or have it edit it or fix the line |
| Alt+Z | Zoom the focused pane |
| Alt+- | Split the Terminal pane in two, one tab above the other; Alt+↑ / Alt+↓ go between the halves |
| Ctrl+B | Hide or show the Explorer |
| `!` in Claude | Run a shell command |
| Alt+O | Open another folder, or the footer's **Project** popover: a shell to `cd` into one, new, clone, run a task |
| Ctrl+Q | Quit |

Ctrl+P, Alt+F and Ctrl+B work everywhere but the Terminal pane, where those keys are the agent's.
The mouse works too: click to focus, drag a border to resize, drag tabs to reorder them,
double-click a file or a tab to rename it, and click the footer's buttons. Every
key is in [Keyboard shortcuts](docs/keys.md). If Alt keys don't arrive, see
[Troubleshooting](docs/troubleshooting.md).

## Features

### Many agents, many sessions

Kalipso is multi-agent. The Terminal pane runs as many sessions as you like, side by side, and they
mix tools, models and skills: one Claude Code tab refactoring on Opus 5.5 at xhigh, another
answering questions on Haiku 5.5, Codex fixing a test on its own branch, and a shell running them.

Alt+T in the Terminal pane asks what to run in the new tab:

| Key | Program | Key | Program |
|---|---|---|---|
| 1 | Terminal (your login shell) | 7 | Aider |
| 2 | [Claude Code](https://claude.com/claude-code) | 8 | Qwen Code |
| 3 | [Codex](https://github.com/openai/codex) | 9 | Cursor CLI |
| 4 | Antigravity CLI | a | Amp |
| 5 | OpenCode | b | Crush |
| 6 | Copilot CLI | c | Goose |
| | | d | Droid |

- **Each agent runs as itself**, with your login, settings, MCP servers and permission rules. A
  missing one shows its official installer behind an **Install** button, and runs it only when you
  click it or type `y`.
- **Models per session.** The **Claude** popover picks the model and effort new Claude Code tabs
  start with, from Fable 5.2 to Haiku 5.5 and low to max, so two tabs can run different ones.
  `/model` changes one session, and the other agents use their own models and providers.
- **Every agent's skills.** The **Skills** popover lists them all, types a skill's call (`/name`,
  `$name`, `@name`…) into the right tab, and turns skills on or off in each agent's own settings.
- **Sessions come back.** Reopen Kalipso in the folder and Claude's tabs resume their conversations,
  and each other agent's first tab its last session, but Amp's, which starts a new thread.
- **Work on separate branches.** Give each agent a worktree, then compare their branches with
  yours, cherry-pick commits or have Claude review them in the Changes tab.

### Claude Code, wired into the editor

Of the agents, Claude Code goes furthest: it also connects to the editor.

- Kalipso is Claude's IDE (`/ide` shows it). Claude sees the open file and selection, and Alt+K
  mentions them as `@path#L5-10`.
- Claude's edits can open as `(proposed)` diff tabs: Ctrl+S accepts one, Alt+W rejects it, and you
  can edit it first.
- Ctrl+K in the editor asks about the selection in a popover by the cursor, has Claude rewrite it,
  or fixes the problem on the line. Alt+K carries the thread on in a Claude Code tab, and optional
  suggestions as you type are taken with Tab.
- Files Claude changes reload in the editor by themselves.
- After an update, Claude carries on with the conversation it had open.

### Git, like VS Code's Source Control

![The History tab zoomed to the full window, showing every branch as a colored graph, with remote branch names, commit messages, authors and ages](docs/history.png)

- **Changes** lists merge conflicts, staged and changed files with their line counts. Enter shows a
  diff.
- **History** draws every branch, remote branch and tag as a colored graph, where you check out,
  branch, tag, cherry-pick, revert, reset and find commits.
- **Compare** two branches as a pull request would show them, then cherry-pick commits or take files
  across.
- `c` has Claude write [Conventional Commits](https://www.conventionalcommits.org/), one per feature,
  fix or refactor, with no `Co-Authored-By` lines or mentions of AI. You check them, and `y` makes
  them with your own identity and hooks.
- `P` writes a pull request and opens it with `gh`. `r` opens a Claude tab that reviews the changes,
  a commit or two branches.

### An editor that keeps up

- Undo and redo, find, go to line, Shift selection and the clipboard, as in VS Code.
- Highlighting for over 180 languages and file formats, from bat's grammars.
- A Markdown preview as GitHub renders it, and SVG, image, PDF and video viewers. Alt+V or the
  Preview/Code buttons switch a Markdown or SVG file to its code.
- A gutter that marks lines added, changed and deleted since git's HEAD.
- A fuzzy file finder, and project search that skips gitignored and private files.
- [Language servers](docs/language-servers.md) for Rust, Python, TypeScript and JavaScript, Go and
  C/C++: F12 goes to a definition and F8 to the next problem. Each asks before it starts, because it
  runs the project's code.

### A footer with everything else

- Buttons whose popovers hold commands and settings: **Project** (switch from a real shell, new,
  clone, run a task, recent projects), **Keys**, **Claude**, **Skills**, **Git**, **Layout**, **Theme**
  and **Stats** (lines by language, TODOs, contributors, branches…, then small live charts of the
  machine's CPU, RAM, GPU, disk and network, and of what Kalipso and its project tabs use).
- Twenty themes, five of them gradients, and six accent colors, previewed as you move over them.
  They color Claude Code and shells too.
- Live market quotes: stock indices, the US 10-year yield, gold, oil, crypto and currencies. A click lists them
  all, with tabs for their change over the last hour to the last ten years and a chart of the one under the
  mouse, and they turn off from there.
- The branch, how far it is ahead of and behind its upstream, and how many files have changed.

### Several projects in one window

In the Kalipso window, each tab is a project with its own kalipso-cli, files, editor and agents.
Ctrl+Shift+T opens one on the welcome, and Ctrl+Tab, or tapping AltGr then ← / → or a number,
switches between them. Alt+Shift+arrows split a terminal beside Kalipso, in the project's folder
and theme.

### It updates itself

Kalipso checks for a release every hour. Once you've paused with nothing unsaved, it asks, installs
it and reopens in the same folder, with Claude's conversation intact.

## Not built yet

Completion, hover and rename from language servers, editor splits, multi-cursor, a settings UI,
mouse clicks for the Terminal pane's programs (the wheel reaches them), and a Vim mode.

## Documentation

Browse it at **<https://kalipso.sh/>**, or read the Markdown in [`docs/`](docs/).

| Guide | Covers |
|---|---|
| [Installation](docs/installation.md) | Installers, what else you need, updates, manual and source installs, uninstalling |
| [Kalipso desktop](docs/desktop.md) | The desktop program, project tabs, splits, keys, themes, platform notes |
| [Using kalipso-cli](docs/cli.md) | Opening and quitting, the panes, the footer and its popovers, themes, search |
| [Editor](docs/editor.md) | Editing keys, previews and images, Ctrl+K and suggestions, Claude's proposed edits |
| [Explorer](docs/files.md) | The tree: making, moving, renaming and deleting files |
| [Git](docs/git.md) | Changes, History, commits and pull requests Claude writes, comparing branches |
| [Coding agents](docs/agents.md) | The twelve agents, installing them, models, skills, sessions that come back |
| [Keyboard shortcuts](docs/keys.md) | Every key, by where it works |
| [Language servers](docs/language-servers.md) | Supported servers, consent, features |
| [Settings and files](docs/configuration.md) | What's saved where, environment variables, network requests |
| [Troubleshooting](docs/troubleshooting.md) | Alt keys, Shift+Enter, Claude's editor link, pictures, Windows |
| [FAQ](docs/faq.md) | Short answers to what people ask first |
| [Tutorials](docs/tutorials/) | Hands-on walks: a first session, commits, a team of agents, settings, asking in the editor, finding and reading, several projects in one window |
| [Development](docs/development.md) | How it fits together, recipes for agents and keys, tests, releases, the website |

## Security

- **Each agent's permissions are the boundary.** A Terminal pane tab is the agent itself, Claude
  Code or any other, with your own settings and permission mode, and kalipso-cli adds no sandbox
  around it.
- **The editor link stays on your machine.** Claude reaches the editor on a local port, with a token
  in `~/.claude/ide` that only your user can read.
- **Opening a folder runs none of its code.** Language servers run project code, so each one asks
  before it starts. Git never runs programs a repository's own config names, such as filters, diff
  drivers or signature checks.
- **Updates are checked before they install.** kalipso-cli asks github.com for the latest release
  once an hour, and installs one only when you say yes, with the installer from this repository's
  `main` branch. That installer checks each release archive against its published SHA-256.

Found a vulnerability? Please report it privately, as [SECURITY.md](SECURITY.md) explains.

## Built with

<table>
<tr>
<td align="center" width="50%">
<a href="https://ratatui.rs"><img src="docs/ratatui.svg" width="72" alt="Ratatui logo"></a><br>
<a href="https://ratatui.rs"><b>Ratatui</b></a><br>
The Rust library for terminal user interfaces. kalipso-cli draws every pane, tab, popover and the footer with it.
</td>
<td align="center" width="50%">
<a href="https://wezterm.org"><img src="docs/wezterm.svg" width="72" alt="WezTerm logo"></a><br>
<a href="https://wezterm.org"><b>WezTerm</b></a><br>
Wez Furlong's GPU-accelerated terminal emulator. The Kalipso desktop program is WezTerm, with its own configuration, themes and font.
</td>
</tr>
</table>

Both are MIT-licensed open source ([Ratatui](https://github.com/ratatui/ratatui),
[WezTerm](https://github.com/wezterm/wezterm)), and their logos belong to their projects. Thank you
to their authors and contributors.

## Contributing

Issues and pull requests are welcome.

```sh
git clone https://github.com/nexow-ai/kalipso && cd kalipso
cargo run --release -- path/to/project   # run it from source
tests/run.sh                             # unit, integration, e2e (tmux) and installer tests
```

None of the tests starts a real Claude session. CI also runs `cargo fmt --check` and
`cargo clippy`. See [CONTRIBUTING.md](CONTRIBUTING.md) for pull requests and commit messages, and
[Development](docs/development.md) for the code layout and releases. Everyone taking part follows the
[Code of Conduct](CODE_OF_CONDUCT.md). What changed in each release is in
[CHANGELOG.md](CHANGELOG.md).

## License

[MIT](LICENSE)
