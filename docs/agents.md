# Coding agents

The right-hand pane, **3 Terminal**, is where the agents work, as many at once as you like. Each tab
is one session: a coding agent's own CLI, or a plain terminal, running in the project folder exactly
as it would in a shell, with your logins, settings, MCP servers and permission rules. Kalipso adds
no layer between you and the agent, so whatever an agent can do on its own, it does here.

## Many sessions, each its own

- **Tools.** Mix agents freely: Claude Code in one tab, Codex in the next, Antigravity CLI or
  OpenCode beside them, and a terminal for tests. Two tabs can run the same agent on different
  tasks.
- **Models.** A new Claude Code tab starts on the model and effort chosen in the footer's
  **Claude** popover. Every other agent uses its own models and providers, picked in that agent as
  usual. See [Models](#models).
- **Skills.** The footer's **Skills** popover lists the skills of every agent you have, types a
  skill's call into the right tab, and turns skills on or off in each agent's own settings. See
  [Skills](#skills).
- **Sessions.** When Kalipso reopens in the folder, every Claude tab comes back with its
  conversation, and the first tab of each other agent picks up its last session there. See
  [Sessions that come back](#sessions-that-come-back).
- **Branches.** Agents that edit the same files trip over each other, so ask each to work in its own
  git worktree and branch. See [Working on separate branches](#working-on-separate-branches).

## Opening a session

Alt+T in the Terminal pane opens a new tab that asks what to run in it. Press the program's key,
pick with ↑/↓ and Enter, or click one, and it starts in that tab. Esc closes the tab instead.

| Key | Program | Runs |
|---|---|---|
| 1 | Terminal | Your login shell |
| 2 | [Claude Code](https://claude.com/claude-code) | `claude` |
| 3 | [Codex](https://github.com/openai/codex) | `codex` |
| 4 | Antigravity CLI | `agy` |
| 5 | OpenCode | `opencode` |
| 6 | Copilot CLI | `copilot` |
| 7 | Aider | `aider` |
| 8 | Qwen Code | `qwen` |
| 9 | Cursor CLI | `cursor-agent` |
| a | Amp | `amp` |
| b | Crush | `crush` |
| c | Goose | `goose session` |
| d | Droid | `droid` |

The first tab of a project runs Claude Code. F1 also has "New terminal tab", "New Claude Code tab"
and "New Codex tab".

A terminal tab's zsh or bash prompt shows the git branch of the folder it's in after the directory,
`┌──(kali㉿kali)-[~/labs/kalipso]-[dev]` with Kali's prompt, and the commit when no branch is checked
out. Your own startup files run as usual; prompts that already show git, such as Starship's or
Oh My Zsh themes', are left as they are. `x` and Enter closes a zsh or bash terminal, in the
Kalipso window's own panes too, unless `x` is already something of yours.

Drag a tab onto another to put it there. A double click names a tab, in place of its program's
title (`3 server`, say); an empty name gives the title back. The name is saved with the session,
so it comes back when the project reopens.

A right-click on a tab opens its menu, with each row's keys on the right:

| Row | Keys | What it does |
|---|---|---|
| New tab | Alt+T | A new tab that asks what to run |
| Reopen the tab closed last | Alt+Shift+T or Alt+U | The tab closed last, or whose program ended, with its name: a Claude tab resumes its conversation, and a terminal starts in the folder it was in |
| Duplicate | Alt+Shift+D | The same program in a new tab, as Windows Terminal duplicates one: a terminal in the same folder, Claude Code with a new conversation |
| Rename | Alt+Shift+R | Names the tab, as a double click does |
| Close | Alt+W | Closes the tab and stops its program |

### Two tabs at once

**Alt+-** splits the pane in two, one tab above the other: the tab you were in stays above, and a
new tab below asks what to run, as Alt+T's does. Each program gets its half's size. The focused half
has the cursor, and Alt+↑ / Alt+↓ or a click go to the other. A tab you pick in the row, with
Shift+←/→, Alt+1…9 or a click, shows in the focused half, in place of the tab there. The wheel
scrolls the half under the mouse, and a drag copies only the half it starts in.

Alt+- again shows one tab again, and both stay open. Closing a tab a half shows does the same. The
split isn't saved with the session. It's also in F1, and in the **Claude** and **Layout** popovers,
with a ✓ while the pane is split.

### What each agent is doing

A mark at the end of each tab says what its agent is doing, so you can leave one working and see
from another tab when it needs you:

| Mark | The agent |
|---|---|
| `●` | is working |
| `?` (on yellow) | waits on you: a question, a permission to run a command, a plan to approve, a login |
| `✓` | has finished its task. The mark goes once you type in that tab |
| `✗` | failed and stopped |

Agents say it themselves through the Program Status Protocol (OSC 7501): Claude Code, Codex,
Antigravity CLI, OpenCode 2, Qwen Code, Amp, Crush, Goose and Droid, in their recent versions. For the
others, such as Cursor CLI, Kalipso guesses from the tab's output once you've typed there: `●` while
it keeps coming, `✓` once it stops. A guess can't tell a question from a pause, so those tabs never
show `?`. In the Kalipso window the [project tabs](desktop.md#several-projects-in-one-window) show
the same marks for their agents.

### Installing an agent

If the program isn't installed, its tab shows the agent's official installer and an **Install**
button. The installer runs only when you click the button or type `y` and press Enter; anything else
closes the tab. Once it's installed, the agent starts in the same tab.

| Agent | Official installer |
|---|---|
| Claude Code | `curl -fsSL https://claude.ai/install.sh \| bash` |
| Codex | `npm install -g @openai/codex` |
| Antigravity CLI | `curl -fsSL https://antigravity.google/cli/install.sh \| bash` |
| OpenCode | `curl -fsSL https://opencode.ai/install \| bash` |
| Copilot CLI | `npm install -g @github/copilot` |
| Aider | `curl -LsSf https://aider.chat/install.sh \| sh` |
| Qwen Code | `npm install -g @qwen-code/qwen-code@latest` |
| Cursor CLI | `curl https://cursor.com/install -fsS \| bash` |
| Amp | `curl -fsSL https://ampcode.com/install.sh \| bash` |
| Crush | `npm install -g @charmland/crush` |
| Goose | `curl -fsSL https://github.com/block/goose/releases/download/stable/download_cli.sh \| bash` |
| Droid | `curl -fsSL https://app.factory.ai/cli \| sh` |

Kalipso looks for each program on your `PATH`, then in `~/.local/bin`, where most installers put
it, then on your interactive shell's `PATH`, which is where nvm, pnpm and similar tools add theirs.

Every agent then signs in its own way, with your plan or an API key. Kalipso never sees those
credentials.

## Keys in the Terminal pane

Every key goes to the tab's program except the [global keys](cli.md#global-keys), and these:

| Key | Action |
|---|---|
| Shift+←/→ | Previous / next tab in the pane |
| Alt+- | Split the pane in two, one tab above the other, and back to one: see [Two tabs at once](#two-tabs-at-once) |
| Alt+↑ / Alt+↓ | The half above or below, while the pane is split |
| Alt+1…9 | The first to ninth tab (Alt+1…4 in the Kalipso window, whose Alt+5…0 switch themes) |
| Alt+T / Alt+W | New tab / close the tab |
| Alt+Shift+T / Alt+Shift+D / Alt+Shift+R | Reopen the tab closed last (Alt+U too) / duplicate the tab / rename it |
| Alt+S | Scroll mode: ↑/↓, PgUp/PgDn and Home/End move back through the tab's last 10,000 lines, or scroll a full-screen program such as Claude Code. Esc or `q` leaves |

So Ctrl+P, Ctrl+B and Alt+F belong to the agent here, not to Kalipso. Alt+T is Kalipso's new tab,
so it doesn't toggle Claude Code's thinking.

Everything else is the agent's own. In Claude Code, `!` runs a shell command, Shift+Tab cycles the
permission mode, and Esc interrupts. The same goes for every other agent: its own commands, keys and
modes.

**Shift+Enter** adds a line in the Kalipso window and in terminals with the kitty keyboard protocol
(kitty, foot, Ghostty, WezTerm with `enable_kitty_keyboard`). Elsewhere use Ctrl+J, or `\` then
Enter.

**The mouse:** the wheel scrolls, and programs that read the mouse, like Claude Code, scroll
themselves. Dragging selects text and copies it when you let go, and Ctrl+C copies it again while it's
highlighted rather than interrupt the program; Claude Code's `/copy` copies its whole last reply. A click on a link opens it in your browser. Hold Shift for your terminal's own
selection, which runs across all panes.

**Dropping files** from your file manager on the window while this pane has the focus @-mentions
them to an agent, as Alt+K does from the Explorer, or types their paths at a terminal's prompt,
relative to its folder.

## Models

A new Claude Code tab starts on the model and effort chosen in the footer's **Claude** popover:

- **Models:** Fable 5.2, Opus 5.5, Sonnet 5.5 or Haiku 5.5.
- **Effort:** low, medium, high, xhigh or max.

Opus 5.5 at xhigh until you pick others. Change them between two Alt+T's and the next tab gets the new
ones, while the tabs already open keep theirs, so one tab can refactor on Opus 5.5 at xhigh while
another answers quick questions on Haiku 5.5 at low. Inside a session, Claude Code's `/model` and
`/effort` change just that one.

Codex, OpenCode, Aider and the other agents keep their own model settings and providers: choose in
each the way you always do.

## Skills

Agents read skills, folders with a `SKILL.md`, from their own config and from the project. The
footer's **Skills** popover lists every agent's, with a ✓ on those that are on:

- The tabs running an agent come first, with a ✓ on the one skills go to. Clicking one makes it
  that tab.
- **Enter** or a click on a skill types its call into that agent's tab, without sending it, and
  opens a tab if none runs that agent.
- **Tab**, or a click on the ✓, turns a skill on or off in the agent's own settings, for its new
  sessions.
- Skills the active Claude tab's conversation has used say "used".

An agent shows when its own folder is in your home, such as `~/.codex` for Codex. Paths below are
under your home folder (`~`) or the project (`./`):

| Agent | Skills from | Call | Turned off in |
|---|---|---|---|
| Claude Code | `~/.claude/skills`, `./.claude/skills`, its plugins and claude.ai's synced skills | `/name` | `~/.claude/settings.json`, `skillOverrides` |
| Codex | `~/.agents/skills`, `~/.codex/skills`, `./.agents/skills`, `./.codex/skills` | `$name` | `~/.codex/config.toml`, `[[skills.config]]` |
| OpenCode | `~/.config/opencode/skills`, `./.opencode/skills`, and `.claude/skills` and `.agents/skills` in both | `@name` | `~/.config/opencode/opencode.json` (or `.jsonc`), `permissions` |
| Copilot CLI | `~/.copilot/skills`, `./.github/skills`, `./.claude/skills`, and `.agents/skills` in both | `/name` | `~/.copilot/settings.json`, `disabledSkills` |
| Qwen Code | `.qwen/skills` and `.agents/skills`, in both | `/name` | `~/.qwen/settings.json`, `skills.disabled` |
| Droid | `.factory/skills` and `.agents/skills`, in both | `/name` | `~/.factory/settings.json`, `disabledSkills` |
| Cursor CLI | `~/.cursor/skills`, `~/.cursor/skills-cursor`, `./.cursor/skills`, and `.claude/skills` and `.agents/skills` in both | `/name` | Not from Kalipso |
| Antigravity CLI | `~/.gemini/config/skills`, `~/.gemini/skills`, `~/.agents/skills`, `./.agents/skills`, `./.agent/skills` | `/name` | Not from Kalipso |
| Amp | `~/.config/agents/skills`, `~/.config/amp/skills`, and `.agents/skills` and `.claude/skills` in both | "Use the name skill" | Not from Kalipso |
| Goose | `~/.config/goose/skills`, `./.goose/skills`, and `.agents/skills` and `.claude/skills` in both | `/skills name` | Not from Kalipso |
| Crush | `~/.config/agents/skills`, `~/.config/crush/skills`, `./.crush/skills`, and `.agents/skills` and `.claude/skills` in both | Its own Ctrl+P menu | Not from Kalipso |

Aider reads no skills. A Claude plugin's skills go on and off with the plugin. Claude Code's folder
is `$CLAUDE_CONFIG_DIR` when that's set. Kalipso only edits your own settings files, so a skill a
project's config turns off still shows as on.

## Sessions that come back

kalipso-cli saves which tabs are open as they change, and when it reopens in the folder, it starts
them again:

| Tab | Reopens with |
|---|---|
| Claude Code | `claude --resume <id>`: each tab its own conversation |
| Codex | `codex resume --last` |
| Antigravity CLI, OpenCode, Copilot CLI, Qwen Code, Crush | `--continue` |
| Aider | `aider --restore-chat-history` |
| Cursor CLI | `cursor-agent resume` |
| Goose | `goose session --resume` |
| Droid | `droid --resume` |
| Amp | A new thread, as no flag picks up the last one |
| Terminal | A new shell |

Only the first tab of each agent other than Claude Code resumes, as these agents can only pick up
their last session in the folder; the others start new ones. After an update, Claude carries on with
the conversation it had open.

## Working on separate branches

Two agents editing the same files trip over each other. Ask each to work in its own git worktree and
branch, for example *"make a worktree on a new branch and fix the flaky test there"*. Kalipso's
Explorer keeps showing your checkout, its [History](git.md#history) tab shows their branches as they
commit, and [Compare](git.md#comparing-branches) brings their work in: cherry-pick their commits,
take files across, or have Claude review the branch. The [team of agents](tutorials/03-agents.md)
tutorial walks through it.

## What a tab runs in

Each tab is a terminal of its own: `TERM=xterm-256color` and `COLORTERM=truecolor`, in the project
folder, with your environment. It also gets `CLAUDE_CODE_SSE_PORT` and `ENABLE_IDE_INTEGRATION`, so
Claude Code connects to the editor even when you start it by hand in a terminal tab. See
[Claude Code and the editor](editor.md#claude-code-and-the-editor).

When kalipso-cli quits, every tab's program stops with it. Kalipso can't tell whether an agent is in
the middle of a task, so Ctrl+Q asks first whenever a tab is open.
