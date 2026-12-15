# Using kalipso-cli

```sh
kalipso-cli path/to/project              # defaults to the current folder
cargo run --release -- path/to/project   # or from source
```

With no folder, from your home folder or `/` (as the Kalipso app starts it from its icon), it
reopens the project you worked in last, with its files and tabs. The first time there's none, and it
shows the welcome: a recent project, a git repository found in your home folder, or any folder by
its path (Tab completes it), and the tutorials and docs on [kalipso.sh](https://kalipso.sh). Typing a
word finds a project. Its "Switch from a shell" row opens a real shell, as the
[Project popover](#the-footer) does: `cd` anywhere, then Ctrl+O, or a click on the folder's button
at the bottom, opens that folder. Esc closes the shell. **Alt+O** brings the welcome back to open
another folder. In the Kalipso window, its **Terminal** row (or Ctrl+T) turns the tab into a plain
shell instead.

**Ctrl+Q** quits. It asks first when files are unsaved or the Terminal pane has tabs open, as Kalipso
can't tell whether an agent is in the middle of a task: `y` quits, Esc stays. Agent sessions stop
with it, and come back when Kalipso reopens in the folder.

When a new release is out, kalipso-cli offers to install it and reopen. See
[Updates](installation.md#updates).

kalipso-cli is multi-agent. The Terminal pane runs as many sessions as you like, side by side:
[Claude Code](https://claude.com/claude-code), [Codex](https://github.com/openai/codex), Antigravity
CLI, OpenCode, Copilot CLI and seven more coding agents, and plain terminals. Each session is a tab,
and the tabs mix tools, models and skills: one Claude tab can refactor on Opus 5.5 at xhigh while
another answers quick questions on Haiku 5.5, and Codex fixes a test on its own branch. See
[Coding agents](agents.md).

The first tab runs Claude Code. If it isn't installed, the tab shows Anthropic's installer and runs
it when you type `y`. Claude Code then asks you to log in, with your Claude plan or an API key. Every
other agent signs in its own way too. Kalipso never sees those credentials.

## Layout

Three panes, each with tabs:

| Pane | Tabs | Read |
|---|---|---|
| **1 Explorer** | **Files**, the project's tree, then **Changes** and **History**, its git | [Explorer](files.md), [Git](git.md) |
| **2 Editor** | The open files, diffs and commits | [Editor](editor.md) |
| **3 Terminal** | Claude Code, other coding agents and shells, one session per tab | [Coding agents](agents.md) |

The focused pane has the accent-colored border. A click focuses a pane, and dragging the border
between two panes resizes them. Alt+←/→ walk through every tab of every pane in a row, and
Alt+1…9 go to a tab of the focused pane. Kalipso remembers the sizes. **Alt+-** splits the
Terminal pane in two, one tab above the other: see [Two tabs at once](agents.md#two-tabs-at-once).

Drag an editor or Terminal tab onto another to put it there. A double click on an editor tab
renames its file, and on a Terminal tab names the tab, in place of its program's title (empty
gives that back); the name is kept with the tab when the project reopens. A Terminal tab's
number is its place in the row, as Alt+1…9 count, so the numbers close up as tabs open, close
and move.

The project's name sits in the middle of the editor's top border.

## The footer

Below the panes is a one-row footer of buttons: **Find** and **Search** run their command, and those
with a ▴ open a popover above them with that button's commands and settings. Arrows, Enter or a click
pick a row, and Esc or a click outside closes it. A setting stays open so you can try another; a ✓
marks the current one. A row that runs a command shows its keys at the end, as a keycap.

- **Project**: switch projects and make new ones. "Switch from a shell" opens a real shell in
  the project: `cd` anywhere (`cd ../other`, `cd ~/code/app`), then Ctrl+O, or a click on the
  folder's button at the bottom, reopens Kalipso there. The project you leave keeps its files and
  tabs for next time. Also: the welcome (Alt+O); a new project (a folder made with `git init`)
  or a clone, both next to this one; run a task (package.json scripts with npm, pnpm, yarn or
  bun, cargo build/test/run/clippy, Makefile targets, justfile recipes) in a new terminal tab;
  open the project in the file manager or copy its path; a new terminal tab; in the Kalipso window,
  a new project tab or window on the welcome; and the projects you worked in last, with a ✓ on this
  one. Typing filters, as in every popover.
- **Keys**: the focused pane's keys. Enter runs one.
- **Claude**: new terminal, Claude Code, Codex or other agent tabs, the model and effort new Claude
  tabs start with (Opus 5.5 at xhigh until you pick others), and whether Claude
  [suggests code as you type](editor.md#suggestions-as-you-type).
- **Skills**: the skills of each coding agent you have, to type into its tab or turn on and off.
  See [Skills](agents.md#skills).
- **Git**: commit, compare branches, open a pull request, review, cherry-pick. See [Git](git.md).
- **Layout**: go to a pane, zoom, split the Terminal pane in two, hide or show the Explorer and
  Terminal panes (a ✓ on those shown),
  and a layout: default (which also brings back hidden panes and ends a zoom), wide editor, wide
  terminal, or editor and terminal half each. In the Kalipso window, also full screen and back
  (Alt+Enter), its splits (a terminal above, below or on either side) and its opacity, from 40% to
  100% (70% by default). Also whether the Explorer shows dotfiles and ignored files, and whether
  the footer shows market quotes.
- **Theme**: themes and accent colors, tried out as you move over them. See [Themes](#themes).
- **Stats**: three tabs, switched with ←/→ or a click.
  - **Repo**: files, lines by language, TODOs, problems in open files, commits, the latest tag,
    contributors, branches, stashes and the remote.
  - **Machine**: small live charts of the CPU, RAM, GPU, disk and network (download and upload).
    The GPU is an NVIDIA one's, through `nvidia-smi`, or an AMD one's. An NVIDIA GPU that's
    powered down shows as asleep rather than being woken to ask.
  - **Kalipso**: what this Kalipso uses, with every program it started: in the Kalipso window,
    the window and all its project tabs. Charts of its CPU, RAM, disk and processes, then each
    project tab's CPU and RAM, and the programs using the most RAM.

  Charts are measured once a second, only while the popover is open.

### Market quotes

Next come market quotes: the VIX, S&P 500, Nasdaq, Russell 2000, DAX, Euro Stoxx 50, FTSE 100,
Nikkei 225, Hang Seng, Nifty 50, the US 10-year Treasury yield, the US dollar index, gold, silver,
copper, WTI and Brent oil, natural gas, bitcoin, ether, Solana, the pound, euro and Australian
dollar against the US dollar, and the US dollar against the yen, Swiss franc and yuan. Each has its last price and its change
with ▲ or ▼, in green or red. A market outside its session has a gray price, and all of them turn
gray when Yahoo Finance hasn't answered for a few minutes. Quotes that don't fit take turns. A
message, or the keys of a mode such as Alt+S scroll mode, shows in their place.

A click opens the **Markets** popover with all of them:

- **Timeframes:** tabs for the change over the last hour, four hours, day, week, month, quarter, half
  year, year, three, five and ten years (H1 to Y10). ←/→ or a click switch them, and the footer's
  quotes follow. Today's change (D1) until you pick another.
- **A chart** of the quote under the mouse, or picked with ↑/↓, over that timeframe.
- **Enter** on a quote opens its page on Yahoo Finance, and the last row turns the quotes off, which
  also stops the requests (one a minute).

### Branch and version

On the right are the git branch with how many commits it is ahead of and behind its upstream
(↑ ↓) and how many files have changed, which open the Git popover, and Kalipso's version, which
opens a popover to turn the hourly update check off. When an update is ready, the version reads
"update" and its tag. Kalipso remembers every setting: see [Settings and files](configuration.md).

## Themes

The footer's **Theme** popover, or "Change the theme or the accent color" in F1, picks one of twenty
themes, five of them gradients, or your terminal's own colors, and an accent color for the focused pane
and the selection. Themes set the terminal's own colors, so they work in most terminals and color
Claude Code and shells too. Kalipso remembers both, and gives the terminal its own colors back when
it quits. The Kalipso window draws a gradient behind the text; other terminals get its middle color.
In the Kalipso window, Alt+5 to Alt+0 still switch the window's own ten themes. Choose
"Terminal's own" here to let them show through.

## Global keys

These work everywhere, including inside the Terminal pane's agents and shells. Every other key is
in [Keyboard shortcuts](keys.md).

| Key | Action |
|---|---|
| Alt+←/→ | Previous / next tab, on into the next pane: past the last tab of the Explorer comes the editor's first, past the terminal's last the Files tab. A pane with no tabs is one stop |
| Alt+1…9 | The focused pane's first to ninth tab: Alt+2 in the Explorer is Changes, Alt+3 in the terminal its third tab. In the Kalipso window only Alt+1…4, as Alt+5 to Alt+0 switch its themes |
| Alt+Shift+←/→ | Move the focused pane's border, or the editor's border on that side. In the Kalipso window they split the window instead: see [Kalipso desktop](desktop.md#keys-and-themes) |
| Alt+Z | Zoom the focused pane to the whole window, and back |
| Ctrl+B | Hide / show the Explorer (not in the Terminal pane, where it goes to the tab's program). Going to the Explorer shows it |
| F1 | Every command, with its keys |
| Alt+T / Alt+W | New / close a tab in the editor or the Terminal pane, whichever has the focus. In the Terminal pane, the new tab asks which agent or shell to run; in the editor it's a new file |
| Alt+Shift+T / Alt+Shift+D / Alt+Shift+R | Reopen the tab closed last (Alt+U too) / duplicate the focused tab / rename it, in the editor or the Terminal pane. A right-click on a tab has them too: see [Tab menus](keys.md#tab-menus) |
| Alt+PgUp / Alt+PgDn | Previous / next tab |
| Alt+O | Open another folder: back to the welcome. With a tab open or unsaved changes, it asks first |
| Alt+Home / Alt+End | The first tab (Files) / the last tab of the Terminal pane |
| Ctrl+Q | Quit |

If these don't arrive, see [Troubleshooting](troubleshooting.md).

## Finding things

These work from anywhere except the Terminal pane, where their keys belong to the tab's program.

- **Ctrl+P** finds a file by fuzzy name: a few letters in order are enough, so `wavrs` finds
  `src/wave.rs`. Enter opens it.
- **Alt+F** searches the project's text. It starts with the selected text typed, when the
  selection is on one line, or else with your last search. Enter lists every match as
  `path:line: text`, and Enter on one opens it at its line. Search skips gitignored files and
  files that may hold secrets, such as `.env` files and private keys.
- **F1** finds a command by name, and runs it.

Inside the open file, Ctrl+F finds text and Ctrl+G goes to a line. See [Editor](editor.md).

## Copying

Drag in the Terminal pane to copy what's on screen, or use Claude Code's `/copy` for the whole last reply.
While the text is highlighted, Ctrl+C copies it rather than interrupt the program; any other key puts it away.
kalipso-cli captures the mouse, so hold Shift for your terminal's own selection, which runs across all
panes. In the editor, Ctrl+C copies the selection, or the line.

## Not built yet

Completion, hover and rename from language servers, editor splits, multi-cursor, a settings UI,
mouse clicks for the Terminal pane's programs (the wheel reaches them), and a Vim mode.
