# Tab menus

Every row of tabs in Kalipso has the same menu: right-click a file in the editor, an agent in the
Terminal pane or a project at the top of the window, and pick **New tab**, **Reopen the tab closed
last**, **Duplicate**, **Rename** or **Close**. Each row shows its keys on the right, so you learn
them as you go. About five minutes.

## Right-click an editor tab

Open two files, then:

```keys
Right-click  On the first file's tab: it shows, and its menu opens below
"close"  Type to filter the menu, as in every popover
Enter  Close: the tab goes
Alt+Shift+T  Reopen the tab closed last: the file comes back at its cursor
```

Alt+Shift+T again opens the tab closed before it, and so on back. **Alt+U** does the same, with one
hand. The menu's other rows have keys of their own:

```keys
Alt+Shift+D  Duplicate: a copy of the file beside it, "main copy.rs", in a new tab
Alt+Shift+R  Rename the file. The tab follows the new name
Alt+W  Close the tab. With unsaved changes it asks first
```

A duplicate keeps the changes you haven't saved yet, and leaves the original as it was. A diff's or
an untitled file's duplicate is a new untitled file with its text.

## Right-click a Terminal tab

The same menu, on the agents and shells in the Terminal pane:

```keys
Right-click  On a terminal tab: its menu
"duplicate"  Duplicate
Enter  A new terminal in the same folder, after the last tab
Alt+W  Close it
Alt+Shift+T  Back again, with its name, in the folder it was in
```

Duplicate starts the same program again: Claude Code with a new conversation, Codex, or any other
agent. Reopen brings back the tab closed last, or the one whose program ended: a Claude tab
resumes its conversation where it stopped. **Alt+Shift+R** names a tab, as a double click does.

## Right-click a project tab

In the Kalipso window, with two projects or more open, the project tabs at the top have the menu
too. It acts on the tab you clicked, even when another one is in front:

```keys
Right-click  On project tab 2: its menu
"rename"  Rename
Enter  Type a name for the tab, then Enter. Ctrl+C keeps the old one
Ctrl+Shift+D  Duplicate the tab in front: the same project in a new tab
Ctrl+Shift+W  Close it. Its kalipso-cli asks first about unsaved files and open tabs
Ctrl+Shift+R  Reopen the project tab closed last, with its files and tabs
```

A duplicated project starts afresh, with Claude Code in a new conversation, and leaves the project's
saved files and tabs to the first tab. A middle click on a project tab closes it, and the **+** after
the tabs opens a new one.

## Drag tabs into place

In all three rows, drag a tab onto another and let go: it takes that tab's place, and the numbers
on the tabs follow. On the project tabs, a click without moving goes to the tab, as before.

That's the tour. **F1** lists every command, with its keys, whenever you forget one.
