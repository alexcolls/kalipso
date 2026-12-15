# Kalipso desktop

Kalipso is [WezTerm](https://wezterm.org) packaged with
[this configuration](https://github.com/alexcolls/wezterm-config), twenty live-switchable themes and
FiraCode Nerd Font. It opens [kalipso-cli](cli.md) in the folder you start it from, or your login
shell if kalipso-cli isn't installed. On Windows it opens PowerShell.

It keeps its own copy of WezTerm and its config, so a WezTerm you already use is left alone.

## Launching

- From your applications menu. It reopens the tabs it had when it closed, in the same order: each
  project with its files and tabs, and each shell in its folder. With none kept, it reopens the
  project you worked in last, or the first time shows the welcome, to pick a folder or read the
  tutorials. On Windows the Start menu's Kalipso opens PowerShell.
- From a shell: `kalipso [directory]`. It opens a new window there and gives the shell its prompt back.

The window opens small. **Alt+Enter** makes it full screen, and pressing it again makes it small
again. Full screen leaves the desktop's own bars, such as a top bar or taskbar, in view, so the window
keeps the opacity set in the [Layout popover](cli.md#the-footer).

When kalipso-cli installs an update, from any project tab, the window closes with all its tabs and
the new version opens them again, as it does after **Ctrl+Q** → *Quit Kalipso: all tabs*. The
question warns when a tab has unsaved files, which would be lost. See [Updates](installation.md#updates).

## Several projects in one window

Each tab of the Kalipso window is a project of its own: its own kalipso-cli, with its own files,
editor tabs, Terminal tabs and coding agents. Keep a backend and its frontend side by side, or a second
repository one key away. The tutorial
[Several projects in one window](tutorials/07-projects-in-tabs.md) shows it on video.

### Open a project in a new tab

**Ctrl+Shift+T**, the tab bar's **+**, or **New project tab** in the footer's **Project ▴** popover
opens a new tab on the welcome: pick the project there, or `cd` to it in the shell its "Switch from
a shell" row opens, then press Ctrl+O. **New window** in the same popover opens it in a
window of its own instead. For a plain shell in the tab, with no project, press **Ctrl+T** on the
welcome or pick its **Terminal** row. The window's shells, those tabs and the splits beside
kalipso-cli, show the git branch in their prompt as its [Terminal tabs](agents.md#opening-a-session) do.

The tab row shows up once there are two tabs, at the top of the window. Each tab shows its number and its project, such as
`1: tides` and `2: harbor`, and then what its coding agents are doing: `●` while one works, `✓` when
one has finished and you haven't typed in its tab since, `✗` when one failed. A yellow chip counts
those waiting on you for an answer, a permission or a plan, `?2` for two, so `1: tides ● ?2` has
work going on and two agents to answer. The marks are those of the
[Terminal tabs](agents.md#what-each-agent-is-doing).

While a project is the tab in front, its kalipso-cli draws that row itself, on its top row, so that
a right-click on a tab can open a menu; the window's own tab bar steps aside. On a shell's tab or the
welcome, the window's tab bar is back, where a right-click shows WezTerm's list of tabs instead.

### The tab menu, and dragging

A right-click on a project tab opens its menu. It acts on the tab clicked, whichever is in front,
and each row shows its keys, which act on the tab in front:

| Row | Keys | What it does |
|---|---|---|
| New project tab | Ctrl+Shift+T | A new tab on the welcome |
| Reopen the tab closed last | Ctrl+Shift+R | The tab closed last: its project, with its session, or a shell in its folder. Again for the one before |
| Duplicate | Ctrl+Shift+D | The same project in a new tab. The copy starts afresh, with Claude Code in a new conversation, and leaves the project's saved session to the first tab: it doesn't save its own. A shell's copy starts in the same folder |
| Rename | Alt+R | Names the tab, in place of its project's name |
| Close | Ctrl+Shift+W | Closes the tab. A project's kalipso-cli asks first, as Ctrl+Q does, if files are unsaved or Terminal tabs open |

Drag a tab onto another to put it there, and the numbers follow. A click on a tab goes to it, a
middle click closes it, and the **+** after the tabs opens a new one on the welcome. Kalipso
reopens two tabs on the same project the same way next time: the second afresh.

### Switch with AltGr: tap it, then the key

AltGr is the Alt key to the right of the space bar. **Don't hold it down: press it and let it go,
then press an arrow or a number** within a second and a half.

```keys
AltGr, →  The next project tab
AltGr, ←  The previous project tab
AltGr, 2  Project tab 2: any number from 1 to 9 picks that tab
```

Each tap readies one switch: tap AltGr again for the next one. Holding AltGr still does what it always
did, so AltGr+2 held down still types `@`, and AltGr+1 `|`, on a Spanish keyboard.

This works on Linux, with a keyboard layout that has AltGr: Spanish, German, French, UK and most
others outside the US.

### Other ways to switch

| Key | Project tab |
|---|---|
| Ctrl+Tab / Ctrl+Shift+Tab | Next / previous. Ctrl+PgDn / Ctrl+PgUp do the same |
| Ctrl+Shift+1 … Ctrl+Shift+8 | Tab 1 to 8, and Ctrl+Shift+9 the last, on a US keyboard. Where Shift and a number type a symbol, as on a Spanish one, use AltGr and the number |
| A click on its tab | That tab. Dragged onto another, it moves there |

F1 has "Next project tab" and "Previous project tab" too.

### Close one, and come back to it

**Ctrl+Shift+W**, or **Close** in a tab's menu, closes a project's tab, asking first about unsaved
files and open Terminal tabs. **Ctrl+Shift+R** opens the tab closed last again, its project with its
session. **Ctrl+Q** in a project, with other tabs open, asks what to quit:

- **This tab**: its kalipso-cli quits, after asking if Terminal tabs are open, and its tab closes.
  Kalipso won't reopen it next time, and it stays at the top of the welcome's list, a Ctrl+Shift+T
  away. Ctrl+Shift+R brings it back meanwhile.
- **Kalipso, all its tabs**: the window closes with every tab, asking first only if a project has
  unsaved files.

Each project saves its own session, its open files and Terminal tabs, as it goes. However the window
closes, with Ctrl+Q, its last tab or its close button, Kalipso reopens the tabs it had, each project
with its session. Starting it in a folder, as `kalipso ~/code/app` does, opens just that one.

## Keys and themes

They are documented in the
[wezterm-config README](https://github.com/alexcolls/wezterm-config#keybindings). Its shell, prompt and
git settings aren't part of Kalipso. Alt+1 to Alt+0 switch its ten themes; kalipso-cli's
[Theme popover](cli.md) has those and ten more, five of them gradients, which the window draws
behind the text.

While [kalipso-cli](cli.md) runs, the window passes Alt+←/→ and Alt+1 to Alt+4 through to it, so only
Alt+5 to Alt+0 still switch themes there. kalipso-cli's own keys are in
[Keyboard shortcuts](keys.md). The window adds:

| Key | Action |
|---|---|
| Alt+Shift+↑/↓/←/→ | Split: a terminal above, below, left or right of Kalipso, in the project's folder and Kalipso's theme. Also in F1 and the Layout popover |
| Alt+←/→ | Kalipso's tabs, then on into the split beside it, as if its panes were more tabs. Coming back in lands on Kalipso's nearest tab |
| Alt+↑/↓ | The split above or below. In a split Terminal pane, the other half first |
| Ctrl+Shift+T | A new project tab, on the welcome: see [Several projects in one window](#several-projects-in-one-window) |
| Ctrl+Shift+R / Ctrl+Shift+D / Ctrl+Shift+W | Reopen the project tab closed last / duplicate the tab in front / close it: see [The tab menu, and dragging](#the-tab-menu-and-dragging) |
| Ctrl+Tab / Ctrl+Shift+Tab | Next / previous project tab (Ctrl+PgDn / Ctrl+PgUp too) |
| AltGr, then → / ← | Next / previous project tab: tap AltGr (press it and let go), then the arrow. Linux, with a layout that has AltGr |
| AltGr, then 1 … 9 | Project tab 1 to 9: tap AltGr, then the number. Held down, AltGr and a number still type their character, such as `@` |
| Ctrl+Shift+1 … 9 | Project tab 1 to 8, and Ctrl+Shift+9 the last, on a US keyboard |
| Alt+5 … Alt+0 | The window's themes 5 to 10 |
| Alt+Enter | Full screen, and again back to the small window Kalipso opens as. Also in F1 and the **Layout** popover |
| Alt+R | Name the tab, in place of its project; an empty name gives it back. Its number and its agents' marks stay |

## What's been tried

- **Linux:** opening the window on Wayland, the Alt keys on X11, and updating and reopening on X11.
- **macOS:** not run by hand. The Dock may show the name WezTerm.
- **Windows:** not run by hand. `kalipso-cli` only runs through WSL there, and its Alt keys may not get
  through from it. Kalipso needs an OpenGL driver, which some virtual machines lack: without one no
  window opens, and the log in `%USERPROFILE%\.local\share\wezterm` says why.

To uninstall, see [Installation](installation.md#uninstalling).
