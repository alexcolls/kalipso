# Explorer

The left-hand pane, **1 Explorer**, has three tabs: **Files**, the project's tree, and **Changes** and
**History**, its git. This page is about the tree; the other two are in [Git](git.md).

Switch tabs with Shift+←/→, Tab / Shift+Tab, Alt+1…3, Alt+PgUp / Alt+PgDn or a click. Ctrl+B hides
the pane and shows it again, and Alt+Z gives it the whole window.

## Keys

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

## The mouse

As in VS Code, a **right-click** opens a menu with these commands, and the buttons at the top of
the tab make files and folders, rename, delete and refresh. Buttons that don't fit the pane's
width wait behind the **…** at the end of their row. A click opens a file or folds a folder, and a
double click on a file renames it. The click leaves the focus in the Explorer, so Ctrl+C then Ctrl+V
duplicates the file you clicked; click the editor to type in it. Ctrl+click picks rows, and
commands then act on every picked row. Most terminals keep Shift+click for their own
text selection, so Shift+↑/↓ is the dependable way to pick a range.

**Drag** rows onto a folder to move them there; Kalipso asks first. Moving the mouse along the
tree's top or bottom edge while dragging scrolls it.

**Drop** files from your file manager on the window while the Explorer has the focus to move them
into the selected folder; Kalipso asks first. The terminal doesn't say where in the window a drop
landed, so the focused pane takes it: click the pane before you drag.

## Where new files go

New files, folders and pastes go into the selected folder, or the selected file's folder. To put
them in the project root, click below the last row first, so nothing is selected.

A copy pasted where its name is taken is named `name copy.ext`. A move never replaces a file. Open
files follow a rename or a move.

## Deleting

Delete moves files to the system's Trash, so they can be restored from there. On macOS, Finder's
"Put Back" doesn't work for them; drag them out of the Trash instead. If the Trash can't take them
(on some network drives and in WSL, for example), Kalipso asks before deleting them for good.

Shift+Delete skips the Trash, and asks first.

## What the tree shows

- Dotfiles show by default, and gitignored files show dimmed. `.` hides both, and the **Layout**
  popover has the same switch. `.git` never shows.
- The file open in the editor has a gray background, and the tree reveals it when you switch tabs.
- In a git repository, `M` marks changed files, `A` new ones, and `•` folders with changes inside,
  at the pane's right edge.
- In the Kalipso window, WezTerm and Ghostty, which all have Nerd Font symbols, files and folders
  get icons.

The tree follows the disk: files that agents or other programs make, move or delete show up by
themselves, within a second, and their git marks within two. `R`, or the **Refresh** button, does
both at once by hand.
