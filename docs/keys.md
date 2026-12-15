# Keyboard shortcuts

Every key in kalipso-cli on one page, by where it works. **F1** lists the commands with their keys
inside kalipso-cli too: type to filter, and Enter runs one wherever its keys belong. The footer's
**Keys** popover shows the focused pane's.

If Alt keys do nothing, your terminal keeps them: see
[Troubleshooting](troubleshooting.md#alt-keys-dont-reach-kalipso-cli). A click always works
meanwhile.

## Everywhere

These work in every pane, including inside the Terminal pane's agents and shells.

| Key | Action |
|---|---|
| Alt+← / Alt+→ | Previous / next tab, on into the next pane: Files, Changes, History, the editor's files, the Terminal pane's tabs, and round |
| Alt+1…9 | The focused pane's first to ninth tab. In the Kalipso window only Alt+1…4, as Alt+5 to Alt+0 switch its themes |
| Alt+PgUp / Alt+PgDn | Previous / next tab in the focused pane |
| Alt+T / Alt+W | New / close a tab in the editor or the Terminal pane, whichever has the focus |
| Alt+Shift+T or Alt+U | Reopen the tab closed last there: a file at its cursor, a Claude tab with its conversation, a terminal in its folder |
| Alt+Shift+D | Duplicate the focused tab: a copy of its file beside it, or the same program in a new tab |
| Alt+Shift+R | Rename the focused tab: its file, or a Terminal tab's name |
| Alt+Home / Alt+End | The first tab, in the Explorer / the last tab, in the Terminal pane |
| Alt+Shift+← / Alt+Shift+→ | Move the focused pane's border, or the editor's border on that side. In the Kalipso window they split it instead |
| Alt+Z | Zoom the focused pane to the whole window, and back |
| Alt+O | Open another folder: back to the welcome. The footer's **Project** popover has more ways |
| F1 | Every command, with its keys |
| Ctrl+Q | Quit. Asks first when files are unsaved or tabs are open. In the Kalipso window with other tabs, asks whether to quit this tab or all of them |

## Everywhere but the Terminal pane

In the Terminal pane these go to the tab's program.

| Key | Action |
|---|---|
| Ctrl+P | Find a file by fuzzy name |
| Alt+F | Search the project's text |
| Ctrl+B | Hide / show the Explorer |

## Lists, popovers and prompts

| Key | Action |
|---|---|
| ↑/↓, PgUp/PgDn | Move |
| Typing | Filter the list, in every popover, Ctrl+P, F1 and the welcome |
| Enter | Pick the row, or run the command |
| Esc | Close, or cancel |
| `y` / `n` | Answer a question such as "Quit?" (Esc is no) |
| Tab | In the Skills popover, turn the skill on or off. In the welcome, complete a folder's path |

A row that runs a command shows its keys at the end, as a keycap, in the popovers and in F1's list.

## Tab menus

A right-click on a tab opens its menu: an editor tab, a Terminal tab, or a project tab of the
Kalipso window. The menu acts on the tab clicked, and each row shows the keys that do the same
from the keyboard:

| Row | Editor and Terminal tabs | Project tabs |
|---|---|---|
| New tab | Alt+T | Ctrl+Shift+T |
| Reopen the tab closed last | Alt+Shift+T or Alt+U | Ctrl+Shift+R |
| Duplicate | Alt+Shift+D | Ctrl+Shift+D |
| Rename | Alt+Shift+R | Alt+R |
| Close | Alt+W | Ctrl+Shift+W |

Drag a tab onto another to put it there, in any of the three rows. A middle click on a project tab
closes it. More in [Editor](editor.md#tabs), [Coding agents](agents.md#opening-a-session) and
[Kalipso desktop](desktop.md#the-tab-menu-and-dragging).

## Files tab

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
| Shift+← / Shift+→, Tab / Shift+Tab | Previous / next tab of the Explorer |

More in [Explorer](files.md).

## Changes tab

| Key | Action |
|---|---|
| Enter or click | Show the diff against HEAD, or open the file if it's new |
| `o` | Open the file |
| Space / `a` | Choose a file / all files, or none |
| `c` | Commit, with messages Claude writes |
| `b` | Compare two branches |
| `P` | Open a pull request |
| `r` | Have Claude review the changes |
| `R` | Reload |

While comparing two branches:

| Key | Action |
|---|---|
| Enter or click | Show the commit, or how the file changed |
| `p` | Cherry-pick the commit onto the current branch |
| `g` | Take the file as it is on the compared branch |
| `o` | Open the file |
| `P` / `r` | Pull request / review for these branches |
| `b` | Compare other branches |
| `R` | Read the comparison again |
| Esc | Back to the uncommitted changes |

## History tab

| Key | Action |
|---|---|
| Enter or click | Show the commit and its diff |
| `c` | Check out a branch on the commit, or the commit |
| `b` | Make a branch at the commit and switch to it |
| `t` | Tag the commit |
| `p` | Cherry-pick the commit |
| `v` | Revert the commit |
| `x` | Reset the current branch to the commit |
| `y` | Copy the commit's full hash |
| `/` / `n` | Find a commit / the next one |
| `a` | Every branch, or only the current one |
| `r` | Have Claude review the commit |
| `R` | Reload |

More in [Git](git.md).

## Editor

| Key | Action |
|---|---|
| Ctrl+S | Save |
| Alt+T | New untitled file |
| Ctrl+Z / Ctrl+Y | Undo / redo (also Ctrl+Shift+Z) |
| Ctrl+C / Ctrl+X / Ctrl+V | Copy / cut / paste: the line, when nothing is selected |
| Ctrl+A | Select all |
| Shift+motion | Select |
| Ctrl+← / Ctrl+→ | Move by word |
| Home / End | Line start (first non-blank, then column 0) / end |
| Ctrl+Home / Ctrl+End | File start / end |
| Ctrl+Backspace / Ctrl+Delete | Delete a word back / forward |
| Tab / Shift+Tab | Indent / outdent |
| Ctrl+F, F3 / Shift+F3 | Find, next / previous match |
| Ctrl+G | Go to line |
| Ctrl+R | Reload from disk |
| F12 / Shift+F12 | Go to definition / back |
| F8 | Next problem |
| Ctrl+K | Ask Claude, or have it edit or fix |
| Alt+K | Mention the file and selected lines in Claude's prompt |
| Alt+V | Markdown or SVG preview, or its code |
| Space, ←/→ | PDF: turn the pages. Video: play/pause, back/forward 5 s |

In the Ctrl+K popover:

| Key | Action |
|---|---|
| Enter | Send |
| Tab | Switch between Ask and Edit |
| Alt+K | Carry the thread on in a Claude Code tab |
| Esc | Close, and stop Claude |

With suggestions on, Tab takes one and Esc puts it away. A `(proposed)` tab from Claude Code is
accepted with Ctrl+S and rejected with Alt+W. More in [Editor](editor.md).

## Terminal pane

| Key | Action |
|---|---|
| Alt+T | New tab: then 1 terminal, 2 Claude Code, 3 Codex, 4 Antigravity CLI, 5 OpenCode, 6 Copilot CLI, 7 Aider, 8 Qwen Code, 9 Cursor CLI, a Amp, b Crush, c Goose, d Droid |
| Shift+← / Shift+→ | Previous / next tab |
| Alt+- | Split the pane in two, one tab above the other: a new tab below asks what to run. Again, back to one tab, and both stay open |
| Alt+↑ / Alt+↓ | The half above or below, while the pane is split |
| Alt+S | Scroll mode: ↑/↓, PgUp/PgDn, Home/End. Esc or `q` leaves |
| Shift+Enter | New line in the prompt, where the terminal tells it from Enter. Elsewhere Ctrl+J |
| Ctrl+Backspace / Ctrl+Delete | Delete a word back / forward: sent as Ctrl+W and Alt+D, which Claude Code and the shells take |
| Ctrl+C | Copy the text a drag highlighted, while it shows. Otherwise it goes to the program |

Every other key goes to the tab's program. More in [Coding agents](agents.md).

In the shell that "Switch from a shell" opens, in the **Project** popover or the welcome, `cd`
anywhere, then **Ctrl+O** reopens Kalipso in that folder. See [The footer](cli.md#the-footer).

## The Kalipso window

The desktop program adds keys of its own. The splits, tabs and full screen are also in F1, and the
splits and full screen in the **Layout** popover.

| Key | Action |
|---|---|
| Alt+Shift+↑ / Alt+Shift+↓ / Alt+Shift+← / Alt+Shift+→ | Split: a terminal above, below, left or right of Kalipso |
| Alt+↑ / Alt+↓ | The split above or below, once past the halves of a split Terminal pane. Alt+←/→ walk on into the splits beside Kalipso |
| Ctrl+Shift+T | A new project tab, on the welcome |
| Ctrl+Shift+R | Reopen the project tab closed last, with its project or in its folder |
| Ctrl+Shift+D | Duplicate the project tab: the same project again, starting afresh, or a shell in the same folder |
| Ctrl+Shift+W | Close the project tab. Its kalipso-cli asks first, as Ctrl+Q does, about unsaved files and open Terminal tabs |
| Ctrl+Tab / Ctrl+Shift+Tab | Next / previous project tab (also Ctrl+PgDn / Ctrl+PgUp) |
| AltGr, then → / ← | Next / previous project tab: tap AltGr (press it and let go), then the arrow. Linux, with a layout that has AltGr |
| AltGr, then 1 … 9 | Project tab 1 to 9: tap AltGr, then the number. Held down, AltGr and a number still type their character, such as `@` |
| Ctrl+Shift+1 … 9 | Project tab 1 to 8, and Ctrl+Shift+9 the last, on a US keyboard |
| Alt+5 … Alt+0 | Its themes |
| Alt+Enter | Full screen, and again back to the small window Kalipso opens as. Also in F1 and the **Layout** popover |
| Alt+R | Name the tab, in place of its project; an empty name gives it back. Its number and its agents' marks stay |

More in [Kalipso desktop](desktop.md#keys-and-themes) and the
[wezterm-config README](https://github.com/alexcolls/wezterm-config#keybindings).
