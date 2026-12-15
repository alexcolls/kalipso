# A team of agents

Kalipso is multi-agent: run Claude Code, Codex and other coding agents side by side, each session in
its own tab with its own model and skills, then bring their work together. About ten minutes.

## Open a tab for another agent

```keys
Alt+←, Alt+→  Walk the tabs to the Terminal pane, or click it
Alt+T  Open a new tab, which asks what to run
3  Pick Codex, or any other key from the menu
```

The menu has **1** a terminal, **2** Claude Code, **3** Codex, **4** Antigravity CLI, **5** OpenCode,
**6** Copilot CLI, **7** Aider, **8** Qwen Code, **9** Cursor CLI, **a** Amp, **b** Crush, **c** Goose
and **d** Droid. Esc closes the tab instead.

If the program isn't installed, its tab offers the official installer. Type `y` and press Enter, or
click its **Install** button, and it runs there.

## Switch between them

```keys
Shift+←, Shift+→  Previous or next tab in the Terminal pane
Alt+W  Close the focused tab
Alt+U  Bring it back: a Claude tab resumes its conversation
Alt+S  Scroll mode, to read back. Esc or q leaves it
```

Every other key goes to the tab's program, so each agent works as it does on its own. A plain
terminal tab is handy for tests next to them: Alt+T, then 1.

## Give each session its own model

Two tabs of the same agent can run different models. Click **Claude ▴** in the footer and pick a
model and effort: new Claude Code tabs start with them, and the tabs already open keep theirs.

```keys
Alt+T  Open a tab
2  Claude Code, on the model and effort the Claude popover shows
```

So pick Opus 5.5 at xhigh and open a tab for a refactor, then pick Haiku 5.5 at low and open another
for quick questions. Inside a session, `/model` and `/effort` change just that one. Codex, OpenCode, Aider and the other
agents keep their own model settings and providers: choose in each the way you always do.

## Use their skills

Agents read skills, folders with a `SKILL.md`, from their own config and from the project. Click
**Skills ▴** in the footer to see every agent's, with a ✓ on those that are on.

```keys
↑, ↓  Move to a skill, or click it
Enter  Type its call into that agent's tab: /name in Claude Code, $name in Codex, @name in OpenCode…
Tab  Turn it on or off in the agent's own settings, for its new sessions
```

The tabs running an agent are listed first; pick one to send skills there. If no tab runs that agent
yet, Enter opens one. [Skills](../agents.md#skills) lists the folders each agent reads them from.

## Give each agent its own branch

Two agents editing the same files trip over each other. Ask each one to work in its own git worktree
and branch, for example *"make a worktree on a new branch and fix the flaky test there"*. Kalipso's
Explorer keeps showing your checkout, and its History tab shows their branches as they commit.

## Bring their work in

```keys
Alt+←, Alt+→  Walk the tabs to the Explorer
Alt+2  Show its Changes tab
b  Compare two branches: the agent's, then yours. Type to filter the list
```

The comparison shows the commits only the agent's branch has, then the files it changed, as a pull
request between them would.

```keys
p  Cherry-pick the selected commit onto your branch
g  Take the selected file as it is on their branch
r  Have Claude review the comparison
```

`p` and `g` ask first. If a cherry-pick conflicts, Esc leaves the comparison and the files show
under **Merge conflicts**, marked `!`: fix them, then run `git cherry-pick --continue` in a terminal
tab.

## Come back tomorrow

When Kalipso reopens in the folder, the first tab of each agent picks up its last session, except
Amp's, which starts a new thread. Claude's tabs come back with their conversations.

Next: [Make it yours](04-make-it-yours.md).
