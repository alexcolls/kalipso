# Using kalipso-cli

```sh
kalipso-cli path/to/project              # defaults to the current folder
cargo run --release -- path/to/project   # or from source
```

With no folder, from your home folder or `/` (as the Kalipso app starts it from its icon), it
reopens the project you worked in last, with its files and tabs. The first time there's none, and it
shows the welcome: a recent project, a git repository found in your home folder, or any folder by
its path (Tab completes it), and the tutorials and docs on [kalipso.sh](https://kalipso.sh). Typing a
word finds a project. **Alt+O** brings the welcome back to open another folder.

**Ctrl+Q** quits. With unsaved changes it asks first: `y` quits, Esc stays. Agent sessions stop with
it, and come back when Kalipso reopens in the folder.

When a new release is out, kalipso-cli offers to install it and reopen. See
[Updates](installation.md#updates).

kalipso-cli is multi-agent. The Terminal pane runs as many sessions as you like, side by side:
[Claude Code](https://claude.com/claude-code), [Codex](https://github.com/openai/codex), Antigravity
CLI, OpenCode, Copilot CLI and seven more coding agents, and plain terminals. Each session is a tab,
and the tabs mix tools, models and skills: one Claude tab can refactor on Opus 5.5 at xhigh while
another answers quick questions on Haiku 5.5, and Codex fixes a test on its own branch. See
[Terminal pane](#terminal-pane-agents-and-shells).

The first tab runs Claude Code. If it isn't installed, the tab shows Anthropic's installer and runs
it when you type `y`. Claude Code then asks you to log in, with your Claude plan or an API key. Every
other agent signs in its own way too. Kalipso never sees those credentials.

## Layout

Three panes: **1 Files**, **2 Editor**, **3 Terminal**. Each has tabs: Files, Changes and History on
the left, open files in the editor, and Claude sessions, terminals and other coding agents on the right.
A click also focuses a pane, and dragging the border between two panes resizes them. Kalipso
remembers the sizes.

The project's name sits in the middle of the editor's top border. Below the panes is a one-row
footer. It starts with the focused pane's name, then buttons: **Find** and **Search** run their
command, and those with a ▴ open a popover above them
with that button's commands and settings. Arrows, Enter or a click pick a row, and Esc or a click
outside closes it. A setting stays open so you can try another; a ✓ marks the current one.

- **Keys**: the focused pane's keys. Enter runs one.
- **Claude**: new terminal, Claude Code, Codex or other agent tabs, and the model and effort new Claude tabs
  start with (Opus 5.5 at xhigh until you pick others).
- **Skills**: the skills (SKILL.md folders) of each coding agent you have, from its user and
  project folders, and for Claude Code its plugins and claude.ai's synced skills, with a ✓ on
  those that are on. The tabs running an agent come first, the ✓ on the one skills go to.
  Clicking one makes it that tab. Enter or a click on a skill types its call (`/name` for Claude
  Code, `$name` for Codex, `@name` for OpenCode…) into that agent's tab, without sending it,
  opening a tab if none runs it. Tab, or a click on the ✓, turns a skill on or off in the agent's
  own settings, for its new sessions: Claude Code's `skillOverrides`, Codex's
  `[[skills.config]]`, OpenCode's permissions, or the `disabledSkills` list of Copilot, Qwen
  Code and Droid. A Claude plugin's skills go on and off with the plugin. Skills a Claude tab's
  conversation has used say "used".
- **Git**: commit, compare branches, open a pull request, review, cherry-pick.
- **Layout**: go to a pane, zoom, hide or show the Files and Terminal panes (a ✓ on those shown),
  and a layout: default (which also brings back hidden panes and ends a zoom), wide editor, wide
  terminal, or editor and terminal half each. In the Kalipso window, also the window's opacity,
  from 40% to 100% (70% by default). Also whether the Files pane shows dotfiles and ignored files,
  and whether the footer shows market quotes.
- **Theme**: themes and accent colors, tried out as you move over them.
- **Stats**: files, lines by language, TODOs, problems in open files, commits, the latest tag,
  contributors, branches, stashes and the remote.

Next come market quotes: the VIX, S&P 500, Nasdaq, DAX, Euro Stoxx 50, Nikkei 225, the US 10-year
Treasury yield, the US dollar index, gold, silver, WTI and Brent oil, bitcoin, ether, Solana, and the
pound, euro, Australian dollar and yen against the US dollar. Each has its last price and today's
change with ▲ or ▼, in green or red. A market outside its session has a gray price, and all of
them turn gray when Yahoo Finance hasn't answered for a few minutes. Quotes that don't fit take
turns. A click opens the **Markets** popover with all of them; Enter on one opens its page on
Yahoo Finance, and the last row turns the quotes off, which also stops the requests (one a
minute). A message, or the keys of a mode such as Alt+S scroll mode, shows in their place.

On the right are the git branch with how many commits it is ahead of and behind its upstream
(↑ ↓) and how many files have changed, which open the Git popover, and Kalipso's version, which
opens a popover to turn the hourly update check off. When an update is ready, the version reads
"update" and its tag. Kalipso remembers every setting.

A click on a link in the Terminal pane's tabs opens it in your browser.

**F1** lists every command with its keys. Type to filter it, and Enter runs the command, wherever
its keys belong.

## Themes

The footer's **Theme** popover, or "Change the theme or the accent color" in F1, picks one of the
Kalipso window's ten themes, or your terminal's own colors, and an accent color for the focused pane
and the selection. Themes set the terminal's own colors, so they work in most terminals and color
Claude Code and shells too. Kalipso remembers both, and gives the terminal its own colors back when
it quits. In the Kalipso window, Alt+5 to Alt+0 still switch the window's own themes. Choose
"Terminal's own" here to let them show through.

## Global keys

These work everywhere, including inside the Terminal pane's agents and shells.

| Key | Action |
|---|---|
| Alt+←/→ | Previous / next tab, on into the next pane: past the last tab of Files comes the editor's first, past the terminal's last the Files tab. A pane with no tabs is one stop |
| Alt+1…9 | The focused pane's first to ninth tab: Alt+2 in Files is Changes, Alt+3 in the terminal its third tab. In the Kalipso window only Alt+1…4, as Alt+5 to Alt+0 switch its themes |
| Alt+Shift+←/→ | Move the focused pane's border, or the editor's border on that side |
| Alt+Z | Zoom the focused pane to full screen and back |
| Ctrl+B | Hide / show the Files pane (not in the Terminal pane, where it goes to the tab's program). Going to Files shows it |
| F1 | Every command, with its keys |
| Alt+T / Alt+W | New / close a tab in the focused pane. In the Terminal pane, the new tab asks which agent or shell to run |
| Alt+PgUp / Alt+PgDn | Previous / next tab |
| Alt+O | Open another folder: back to the welcome. With a tab open or unsaved changes, it asks first |
| Ctrl+Q | Quit |

If these don't arrive, see [Troubleshooting](troubleshooting.md).

## Finding things

**Ctrl+P** finds a file by fuzzy name and **Alt+F** searches the project's text, from anywhere except
the Terminal pane, where those keys belong to the tab's program. Search skips gitignored and private files.

## Files pane

| Key | Action |
|---|---|
| Enter | Open |
| ↑/↓ or `k`/`j` | Move |
| ←/→ or `h`/`l` | Fold / unfold |
| `n` / `N` | New file / folder |
| F2 or `r` | Rename |
| Delete or `d` | Move to the Trash |
| Shift+Delete | Delete for good |
| Ctrl+X / Ctrl+C / Ctrl+V | Cut / copy / paste (also `x` / `c` / `p`) |
| `D` | Duplicate |
| `y` / `Y` | Copy the relative / full path |
| Alt+K | Mention in Claude's prompt |
| `O` | Open the folder in the file manager |
| `t` | Open a terminal tab in the folder |
| Space | Pick or unpick the row |
| Shift+↑/↓ | Pick the rows you move over |
| Ctrl+A | Pick every row |
| Esc | Unpick, and forget what was cut |
| `C` | Collapse all folders |
| `.` | Hide / show dotfiles and gitignored files |
| `R` | Refresh |

As in VS Code, a **right-click** opens a menu with these commands, and the buttons at the top of
the tab make files and folders, rename and delete. A click opens a file or folds a folder. Ctrl+click
picks rows, and commands then act on every picked row. Most terminals keep Shift+click for their own
text selection, so Shift+↑/↓ is the dependable way to pick a range. **Drag** rows onto a folder to
move them there; Kalipso asks first. Moving the mouse along the tree's top or bottom edge while
dragging scrolls it.

New files, folders and pastes go into the selected folder, or the selected file's folder. To put
them in the project root, click below the last row first, so nothing is selected. A copy pasted
where its name is taken is named `name copy.ext`. A move never replaces a file. Open files follow
a rename or a move.

Delete moves files to the system's Trash, so they can be restored from there. On macOS, Finder's
"Put Back" doesn't work for them; drag them out of the Trash instead. If the Trash can't
take them (on some network drives and in WSL, for example), Kalipso asks before deleting them for
good.

Dotfiles show by default, and gitignored files show dimmed. `.git` never shows. The file open in the
editor has a gray background, and the tree reveals it when you switch tabs.

In a git repository, `M` marks changed files, `A` new ones, and `•` folders with changes inside, at
the pane's right edge.

In the Kalipso window, WezTerm and Ghostty, which all have Nerd Font symbols, files and folders get
icons.

The pane has three tabs: **Files**, **Changes** and **History**. Switch with Shift+←/→, Tab /
Shift+Tab, Alt+PgUp / Alt+PgDn or a click. Alt+Z gives the pane the whole screen, which helps with the history graph.

- **Changes** lists the changed files in sections, as VS Code does: merge conflicts (`!`), staged
  and changed. Each row shows the file's name, its folder dimmed, the lines added and removed, and
  a status letter (`M`, `A`, `D`, `R`, `U` for untracked). The first row counts the files, or the
  chosen ones, with their total lines. The tab can also compare two branches: their commits with
  short ages, then their files.
- **History** shows the commits on every branch, remote branch and tag as a coloured branch graph:
  each branch keeps its own lane and colour, `◉` marks HEAD, and names show as
  `(HEAD -> main, origin/main, tag: v1)`. When the tab is tall enough, the selected commit's full
  hash, author and email, date, parents and whole message show under the list. Reaching the
  bottom reads older commits.

Diffs and commits open in one read-only editor tab, which each new one replaces.

| Tab | Key | Action |
|---|---|---|
| Changes | Enter or click | Show the diff against HEAD, or open the file if it's new |
| Changes | `o` | Open the file |
| Changes | Space / `a` | Choose a file / all files, or none, for `c` and `r` |
| Changes | `c` | Commit, with messages Claude writes |
| Changes | `b` | Compare two branches |
| Changes | `P` | Open a pull request |
| Changes | `r` | Have Claude review the changes |
| Changes | `R` | Reload |
| History | Enter or click | Show the commit and its diff |
| History | `c` | Check out a branch on the commit, a remote one as a new local branch, or the commit on no branch |
| History | `b` | Make a branch at the commit and switch to it |
| History | `t` | Tag the commit |
| History | `p` | Cherry-pick the commit onto the current branch |
| History | `v` | Revert the commit: a new commit that undoes it |
| History | `x` | Reset the current branch to the commit: soft, mixed or hard (hard asks again) |
| History | `y` | Copy the commit's full hash |
| History | `/` / `n` | Find a commit by hash, name, message or author / the next one |
| History | `a` | Every branch, or only the current one |
| History | `r` | Have Claude review the commit |
| History | `R` | Reload |

The Changes and History tabs' buttons do the same as these keys. Each tab's buttons take one row:
those that don't fit the pane's width wait behind the **…** at its end, which lists them.

### Commits and pull requests

`c` sends the diff of the chosen files (all of them if none are chosen) to Claude Code, as
`claude -p --model claude-sonnet-5-5`, without tools or the project's settings. Claude groups them into
[Conventional Commits](https://www.conventionalcommits.org/), one per feature, fix, refactor and so on,
with no `Co-Authored-By` lines or mentions of AI. Kalipso also removes any such lines Claude adds. The
commits open in the editor, and `y` makes them with your own git and identity, hooks included. Each
commit takes only its own files, so anything else you staged stays staged.

`P` asks which branch to merge the current one into, or uses the compared branches, and Claude writes
a Conventional title and a body with Summary, Changes and Testing sections. After you check it, `y`
pushes the branch to `origin` and opens the pull request with the [GitHub CLI](https://cli.github.com/)
(`gh`).

`r` opens a Claude Code tab that reviews the chosen changes, or the compared branches, for bugs,
edge cases, security problems and improvements. It only reports; ask it to fix what it finds.

### Comparing branches

`b` asks for a branch and then the one to compare it with, as a pull request between them would show
it: the commits only the first has, then the files it changed since they split. Choose
**Uncommitted changes**, or press Esc, to go back.

| Key | Action |
|---|---|
| Enter or click | Show the commit, or how the file changed |
| `p` | Cherry-pick the commit onto the current branch |
| `g` | Take the file as it is on the compared branch, replacing yours |
| `P` / `r` | Pull request / review for these branches |

Each git action asks first. If a cherry-pick conflicts, the conflicted files show as `UU`: fix them,
then run `git cherry-pick --continue`, or `--abort`, in a terminal tab.

## Editor

VS Code-style.

| Key | Action |
|---|---|
| Ctrl+S | Save |
| Ctrl+Z / Ctrl+Y | Undo / redo |
| Ctrl+C / X / V | Clipboard |
| Ctrl+A | Select all |
| Ctrl+F, F3 / Shift+F3 | Find, next / previous match |
| Ctrl+G | Go to line |
| Ctrl+R | Reload from disk |
| Shift+motion | Select |
| F12 / Shift+F12 | Go to definition / back ([language servers](language-servers.md)) |
| F8 | Next problem |
| Alt+K | Mention the file in Claude's prompt, as `@path`, with `#L5-10` for the selected lines |
| Ctrl+K | Ask Claude about the file or the selection, or have it edit them (below) |
| Alt+V | A Markdown or SVG file's preview, or its code |

### Languages, previews and images

Code is highlighted in over 180 languages and file formats, from bat's grammars: Rust, Python,
TypeScript and TSX, Go, C and C++, Java, Kotlin, Swift, Zig, TOML, YAML, Dockerfile, Terraform, Nix,
Vue, Svelte and many more. Files such as `Dockerfile`, `Makefile` and `.gitignore` are recognized by
name.

Markdown and SVG files open as a preview: Markdown as GitHub renders it, with headings, lists,
task lists, tables, quotes, alerts and highlighted code blocks; SVG as a picture. The **Preview**
and **Code** buttons at the top right of the editor, or Alt+V, switch to the text to edit it. The
preview follows unsaved edits, and ↑/↓, PgUp/PgDn, Home/End and the wheel scroll it.

PNG, JPEG, GIF, WebP, BMP and ICO files open as pictures, fitted to the pane, with their size
underneath. Terminals that can draw pictures (WezTerm, kitty, iTerm2 and those with sixel) show
real pixels, and others show them in half-height blocks. A GIF shows its first frame.

### Ask Claude in the editor

Ctrl+K opens a small popover by the cursor, about the selection (or the cursor's line). Type a
question and press Enter: the answer streams in, and follow-up questions keep the thread. In views,
such as a diff, you can ask but not edit.

- **Tab** switches between **Ask** and **Edit**. In Edit mode Claude rewrites the selection, or
  writes code at the cursor, as you describe. The change lands in the file as one step, selected:
  Ctrl+Z undoes it, and nothing is saved until you press Ctrl+S.
- On a line with a language-server problem and no selection, the popover opens in Edit mode with
  `Fix: <the problem>` typed. Press Enter to have Claude fix that line.
- **Alt+K** carries the thread on in a new Claude Code tab, where Claude can read other files and
  run tools.
- **Esc** closes the popover and stops Claude if it's still writing.

**Suggestions as you type** are off by default. Turn them on with "Suggest code as you type" in
the footer's Claude popover. After a pause at the end of a line, Claude's suggestion shows dim after
the cursor. Tab takes it, and Esc or any other key puts it away.

All of these run `claude -p` with Sonnet 5.5, at low effort, with no tools or project settings, and
save nothing. They use your Claude plan like any other prompt. Suggestions ask after every pause in
your typing, so they use it most, and each can take a few seconds.

Ctrl+V pastes what you copied in kalipso-cli; use your terminal's paste (usually Ctrl+Shift+V, or
Cmd+V on macOS) for text from other programs.

The gutter marks lines that differ from git's HEAD: green added, yellow changed, red for deleted
lines. Binary files, files over 64 MB and anything that isn't a regular file won't open.

Files that Claude changes reload by themselves within a second, unless you have unsaved changes in
them: then the editor says so, and Ctrl+R reloads.

## Terminal pane: agents and shells

The right-hand pane is where the agents work, as many at once as you like. Each tab is one session:
a coding agent's own CLI, or a plain terminal, running in the project folder exactly as it would in a
shell, with your logins, settings, MCP servers and permission rules. Kalipso adds no layer between
you and the agent, so whatever an agent can do on its own, it does here.

### Many sessions, each its own

- **Tools.** Mix agents freely: Claude Code in one tab, Codex in the next, Antigravity CLI or
  OpenCode beside them, and a terminal for tests. Two tabs can run the same agent on different
  tasks.
- **Models.** A new Claude Code tab starts on the model and effort chosen in the footer's
  **Claude** popover: Fable 5.2, Opus 5.5, Sonnet 5.5 or Haiku 5.5, from low to max effort (Opus 5.5
  at xhigh until you pick others). Change it between two Alt+T's and the next tab gets the new one,
  while the tabs already open keep theirs. `/model` and `/effort` change one session. Every other
  agent uses its own models and providers, picked in that agent as usual.
- **Skills.** The footer's **Skills** popover lists the skills of every agent you have, types a
  skill's call into the right tab, and turns skills on or off in each agent's own settings. See
  [Layout](#layout).
- **Sessions.** When Kalipso reopens in the folder, every Claude tab comes back with its
  conversation, and the first tab of each other agent picks up its last session there, except
  Amp's, which starts a new thread.
- **Branches.** Agents that edit the same files trip over each other, so ask each to work in its own
  git worktree and branch. History shows their branches as they commit, and Changes compares them
  with yours, cherry-picks their commits or has Claude review them. The
  [team of agents](tutorials/03-agents.md) tutorial walks through it.

### Opening a session

Alt+T opens a new tab that asks what to run in it: **1** a terminal (your login shell), **2** Claude
Code, **3** Codex, **4** Antigravity CLI, **5** OpenCode, **6** Copilot CLI, **7** Aider, **8** Qwen
Code, **9** Cursor CLI, **a** Amp, **b** Crush, **c** Goose or **d** Droid. Press its key, pick with
↑/↓ and Enter, or click one, and it starts in that tab. Esc closes the tab instead. If the program
isn't installed, its tab offers the official installer (Codex's is `npm install -g @openai/codex`),
as Claude's does, with an **Install** button. It runs only when you click the button or type y.
Shift+←/→ switch tabs in the pane, and Alt+1…9 go straight to one.

The first tab, and each Claude Code tab, runs `claude --model claude-opus-5-5 --effort xhigh` (or the
model and effort you picked) in the project folder. Everything is Claude Code's own: `!` runs a shell
command, Shift+Tab cycles the permission mode, and Esc interrupts. The same goes for every other
agent: its own commands, keys and modes.

Every key goes to the tab's program except the global keys above, Shift+←/→ and Alt+S, which enters
scroll mode (Esc or `q` leaves). Shift+Enter adds a line in the Kalipso window and in terminals with
the kitty keyboard protocol (kitty, foot, Ghostty, WezTerm with `enable_kitty_keyboard`). Elsewhere
use Ctrl+J, or `\` then Enter.
Alt+T is Kalipso's new tab, so it doesn't toggle thinking.

### Claude Code and the editor

Claude Code also connects to the editor as its IDE (`/ide` shows Kalipso). It sees the open file and the
selection, and when it edits a file it can show the change in an editor tab marked `(proposed)`,
against the file as it is: Ctrl+S accepts it, and Claude writes the file; Alt+W rejects it. You can
edit the proposal before accepting it, or answer in its tab instead.

## Copying

Drag in the Terminal pane to copy what's on screen, or use Claude Code's `/copy` for the whole last reply.
kalipso-cli captures the mouse, so hold Shift for your terminal's own selection, which runs across all
panes.

## Not built yet

Completion, hover and rename from language servers, editor splits, multi-cursor, a settings UI, mouse
forwarding to the Terminal pane, and a Vim mode.
