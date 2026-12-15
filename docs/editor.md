# Editor

The middle pane, **2 Editor**, edits files the way VS Code does: Shift selects, Ctrl+S saves and
Ctrl+Z undoes. Each open file is a tab, and Kalipso reopens them at their cursors next time.

## Tabs

| Key | Action |
|---|---|
| Ctrl+P | Open a file by fuzzy name, from any pane but the Terminal |
| Alt+T | A new, untitled file. Ctrl+S asks where to save it, relative to the project |
| Alt+W | Close the tab. With unsaved changes it asks first |
| Alt+Shift+T or Alt+U | Reopen the tab closed last, at its cursor. Again for the one before |
| Alt+Shift+D | Duplicate the tab: a copy of the file beside it, `name copy.rs`, with its unsaved changes, opened in a new tab. A diff's or an untitled file's copy is a new untitled file |
| Alt+Shift+R | Rename the tab's file, and the tab follows. An untitled file asks where to save it |
| Alt+1…9 | The first to ninth tab (Alt+1…4 in the Kalipso window, whose Alt+5…0 switch themes) |
| Alt+PgUp / Alt+PgDn | Previous / next tab |

Diffs, commits and Claude's proposed edits open in tabs of their own. A diff or a commit is read-only,
and each new one replaces the last.

Drag a tab onto another to put it there. A double click on a tab renames its file, and the tab
follows the rename.

A right-click on a tab opens its menu: **New tab**, **Reopen the tab closed last**, **Duplicate**,
**Rename** and **Close**, each with its keys on the right. It acts on the tab clicked, which it
shows first.

## Keys

| Key | Action |
|---|---|
| Ctrl+S | Save |
| Ctrl+Z / Ctrl+Y | Undo / redo (Ctrl+Shift+Z redoes too) |
| Ctrl+C / Ctrl+X / Ctrl+V | Copy / cut / paste. With nothing selected, Ctrl+C and Ctrl+X take the whole line |
| Ctrl+A | Select all |
| Shift+motion | Select |
| Ctrl+←/→ | Move by word |
| Home / End | Line start / end. Home goes to the first non-blank character, then to column 0 |
| Ctrl+Home / Ctrl+End | File start / end |
| PgUp / PgDn | Move a page |
| Ctrl+Backspace / Ctrl+Delete | Delete the word before / after the cursor |
| Tab / Shift+Tab | Indent / outdent. With a selection, Tab indents every line in it |
| Enter | New line, keeping the indentation |
| Ctrl+F, F3 / Shift+F3 | Find in the file, next / previous match |
| Ctrl+G | Go to line |
| Ctrl+R | Reload from disk |
| F12 / Shift+F12 | Go to definition / back ([language servers](language-servers.md)) |
| F8 | Next problem |
| Ctrl+K | Ask Claude about the file or the selection, or have it edit them ([below](#ask-claude-in-the-editor)) |
| Alt+K | Mention the file in Claude's prompt, as `@path`, with `#L5-10` for the selected lines |
| Alt+V | A Markdown or SVG file's preview, or its code |
| Space, ←/→ | In a PDF, turn the pages. In a video, play or pause, and go back or forward 5 seconds |

Tab indents with what the file already uses, tabs or spaces, to the next multiple of four columns.

The mouse works as you'd expect: click to place the cursor, double-click to select a word, drag
to select, and scroll with the wheel. Files dropped on the window from your file manager while the
editor has the focus open in tabs where they are, without moving.

## Clipboard

Ctrl+V pastes what you copied in kalipso-cli. For text from other programs, use your terminal's
paste: usually Ctrl+Shift+V, or Cmd+V on macOS. kalipso-cli takes the pasted text as one edit, so
Ctrl+Z takes it all back.

## Languages, previews and images

Code is highlighted in over 180 languages and file formats, from bat's grammars: Rust, Python,
TypeScript and TSX, Go, C and C++, Java, Kotlin, Swift, Zig, TOML, YAML, Dockerfile, Terraform, Nix,
Vue, Svelte and many more. Files such as `Dockerfile`, `Makefile` and `.gitignore` are recognized by
name.

Markdown and SVG files open as a preview: Markdown as GitHub renders it, with headings, lists,
task lists, tables, quotes, alerts, highlighted code blocks and the project's own pictures, at the
width an `<img>` asks for; SVG as a picture. Pictures from the web, such as badges, show their alt
text: the preview fetches nothing. The **Preview** and **Code** buttons at the top right of the editor, or Alt+V, switch to the text to edit it. The
preview follows unsaved edits, and ↑/↓, PgUp/PgDn, Home/End and the wheel scroll it.

PNG, JPEG, GIF, WebP, BMP and ICO files open as pictures, fitted to the pane, with their size
underneath. Terminals that can draw pictures (WezTerm, kitty, iTerm2 and those with sixel) show
real pixels, and others show them in half-height blocks. A GIF shows its first frame.

PDFs open a page at a time, fitted to the pane, with the page number and paper size underneath.
←/→, PgUp/PgDn, Space and the wheel turn the pages, and Home/End go to the first and the last.
poppler's `pdfinfo` and `pdftoppm` draw them (`apt install poppler-utils`, `brew install poppler`).

Videos (MP4, MOV, MKV, WebM, AVI, MPEG, WMV, FLV) open on their first frame. Space or a click plays
and pauses, ←/→ go back and forward 5 seconds, and Home/End go to the start and the end. A video
plays with its sound, at up to 15 frames a second and 960 pixels wide, and pauses when another tab
comes to the front. It needs ffmpeg: `ffprobe` and `ffmpeg` for the picture, `ffplay` for the sound
(`apt install ffmpeg`, `brew install ffmpeg`). Without these programs, opening the file says which
one is missing.

Other binary files, text that isn't UTF-8, text and pictures over 64 MB, and anything that isn't a
regular file won't open.

## The gutter

Lines that differ from git's HEAD are marked in the gutter: green for added lines, yellow for
changed ones, and red where lines were deleted. With a [language server](language-servers.md)
running, problems show next to their lines, and F8 goes to the next one.

## Files that change on disk

Files that Claude, another agent or any other program changes reload by themselves within a second,
unless you have unsaved changes in them. Then the editor says so: Ctrl+R reloads, dropping your
changes, and Ctrl+S overwrites the file with yours, after asking. If the file was deleted, Ctrl+S
saves it again.

## Ask Claude in the editor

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

### Suggestions as you type

Off by default. Turn them on with "Suggest code as you type" in the footer's **Claude** popover.
After a pause at the end of a line, Claude's suggestion shows dim after the cursor. **Tab** takes it,
and Esc or any other key puts it away.

### What runs

The popover and suggestions run `claude -p` with Sonnet 5.5, at low effort, with no tools, MCP
servers, hooks or project settings, and save no session. The popover sends the file, or the lines
around the cursor once it's over 60,000 characters, and a suggestion the 4,000 characters before
the cursor and 1,500 after it. Nothing else from the project goes. They use your Claude plan like
any other prompt. Suggestions ask after every pause in your typing, so they use it most, and each
can take a few seconds.

## Claude Code and the editor

Claude Code connects to the editor as its IDE: `/ide` in a Claude tab shows Kalipso. It sees the
open file and the selection without being told.

When Claude edits a file, it can show the change in an editor tab marked `(proposed)`, as a diff
against the file as it is now:

| Key | Action |
|---|---|
| Ctrl+S | Accept it, and Claude writes the file |
| Alt+W | Reject it |

You can edit the proposal before accepting it, or answer in Claude's tab instead.

The link is local: Claude finds the editor's port and a token in a lock file under `~/.claude/ide`,
which only your user can read, and the lock file goes when kalipso-cli quits. See
[Settings and files](configuration.md).
