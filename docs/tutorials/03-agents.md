# A team of agents

Run Claude Code, Codex and other coding agents side by side, each in its own tab, and bring their work
together. About ten minutes.

## Open a tab for another agent

```keys
Alt+←, Alt+→  Walk the tabs to the Terminal pane, or click it
Alt+T  Open a new tab, which asks what to run
3  Pick Codex, or any other key from the menu
```

The menu has **1** a terminal, **2** Claude Code, **3** Codex, **4** Antigravity CLI, **5** OpenCode,
**6** Copilot CLI, **7** Aider, **8** Qwen Code, **9** Cursor CLI, **a** Amp, **b** Crush, **c** Goose
and **d** Droid. Esc closes the tab instead.

If the program isn't installed, its tab offers the official installer. Type `y`, or click its
**Install** button, and it runs there.

## Switch between them

```keys
Shift+←, Shift+→  Previous or next tab in the Terminal pane
Alt+W  Close the focused tab
Alt+S  Scroll mode, to read back. Esc or q leaves it
```

Every other key goes to the tab's program, so each agent works as it does on its own. A plain
terminal tab is handy for tests next to them: Alt+T, then 1.

## Give each agent its own branch

Two agents editing the same files trip over each other. Ask each one to work in its own git worktree
and branch, for example *"make a worktree on a new branch and fix the flaky test there"*. Kalipso's
Files pane keeps showing your checkout, and its History tab shows their branches as they commit.

## Bring their work in

```keys
Alt+←, Alt+→  Walk the tabs to the Files pane
Alt+2  Show its Changes tab
b  Compare two branches: the agent's, then yours
```

The comparison shows the commits only the agent's branch has, then the files it changed, as a pull
request between them would.

```keys
p  Cherry-pick the selected commit onto your branch
g  Take the selected file as it is on their branch
r  Have Claude review the comparison
```

Each asks first. If a cherry-pick conflicts, the files show as `UU`: fix them, then run
`git cherry-pick --continue` in a terminal tab.

## Come back tomorrow

When Kalipso reopens in the folder, the first tab of each agent picks up its last session, except
Amp's, which starts a new thread. Claude's tabs come back with their conversations.

Next: [Make it yours](04-make-it-yours.md).
