# Your first session

Open a project, find your way around the three panes, and watch Claude make its first change. About
ten minutes.

You need Kalipso or kalipso-cli installed (see [Installation](../installation.md)) and a project
folder, ideally a git repository.

## Open a project

```sh
kalipso ~/code/my-project       # a new Kalipso window there
kalipso-cli ~/code/my-project   # or kalipso-cli in the terminal you're in
```

Or open Kalipso from your applications menu. The first time, its welcome lists the git repositories
in your home folder and opens any folder you type. Later it reopens the project you worked in last.

Three panes open: **1 Files**, **2 Editor** and **3 Terminal**, where Claude Code starts. Below them
is the footer. The first time, the Terminal pane may offer to install Claude Code, and Claude Code
then asks you to log in.

## Move between tabs and panes

```keys
Alt+→  The next tab: past a pane's last tab, the next pane's first
Alt+←  The previous tab: past a pane's first tab, the previous pane's last
Alt+1  The focused pane's first tab. Alt+2 its second, and so on up to Alt+9
Alt+Z  Zoom the focused pane to the whole screen, and back
```

The tabs go round in a row: Files, Changes and History, then the files open in the editor, then the
Terminal pane's tabs, and back to Files. Kalipso starts on the Files tab, so Alt+← goes straight to
Claude. The focused pane has the accent-colored border. A click focuses a pane too, and dragging the border
between two panes resizes them. If the Alt keys do nothing, see
[Troubleshooting](../troubleshooting.md#alt-keys-dont-reach-kalipso-cli).

## Open a file

```keys
Ctrl+P  Find a file by fuzzy name
"main"  Type part of its name
Enter  Open it in the editor
```

You can also browse the Files pane: ↑/↓ move, → unfolds a folder and Enter opens. Alt+F searches the
text of the whole project.

## Ask Claude about it

Select a few lines in the editor with Shift and the arrows, then:

```keys
Alt+K  Mention the file and the selected lines in Claude's prompt
"why does this loop never end?"  Ask your question
Enter  Send it
```

The prompt gets `@path#L5-10`, so Claude reads exactly those lines. Claude also sees the open file and
your selection without being told, because it connects to Kalipso as its IDE: `/ide` in the Claude
pane shows Kalipso.

## Accept or reject a change

When Claude edits a file, it can show the change in an editor tab marked `(proposed)`, as a diff
against the file as it is now.

```keys
Ctrl+S  Accept it, and Claude writes the file
Alt+W  Reject it
```

You can edit the proposal before you accept it. Files that Claude changes reload by themselves, and
the gutter marks lines that differ from git's HEAD: green added, yellow changed, red deleted.

## Leave, and come back

```keys
Ctrl+Q  Quit. With unsaved changes it asks first
Alt+O  Back to the welcome, to open another folder
```

Open the same folder again and your files come back at their cursors, with the Terminal pane's tabs
and Claude's conversation.

Next: [Commits that write themselves](02-git-flow.md).
