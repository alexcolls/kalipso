#!/usr/bin/env bash
# End-to-end check: drives the real binary in an isolated tmux server, so personal
# tmux and terminal keybindings are not involved. Usage: tests/e2e/e2e.sh
set -u
cd "$(dirname "$0")/../.." || exit 1
cargo build -q || exit 1
BIN=$PWD/target/debug/kalipso-cli
T=(tmux -L "kalipso-test-$$" -f /dev/null)
WORK=$(mktemp -d)
CONFIG=$(mktemp -d)
trap '"${T[@]}" kill-server 2>/dev/null; rm -rf "$WORK" "$CONFIG"' EXIT
FAILED=0

screen() { "${T[@]}" capture-pane -p -t kalipso; }
key() { "${T[@]}" send-keys -t kalipso "$@"; }
pass() { echo "ok    $1"; }
fail() { echo "FAIL  $1"; screen | sed 's/^/      | /'; FAILED=1; }

# Wait up to 5s for text to appear, or to disappear with `gone`.
expect() {
    local name=$1 text=$2 i
    for i in $(seq 50); do
        screen | grep -qF -- "$text" && { pass "$name"; return; }
        sleep 0.1
    done
    fail "$name (expected: $text)"
}
gone() {
    local name=$1 text=$2 i
    for i in $(seq 50); do
        screen | grep -qF -- "$text" || { pass "$name"; return; }
        sleep 0.1
    done
    fail "$name (still showing: $text)"
}
file_has() {
    local name=$1 file=$2 text=$3 i
    for i in $(seq 50); do
        grep -qF -- "$text" "$file" 2>/dev/null && { pass "$name"; return; }
        sleep 0.1
    done
    fail "$name (not in $file: $text)"
}
# Column and row of some text on screen, counting from 1. Python, because mawk's index()
# counts bytes and the borders are multi-byte.
locate() {
    screen | python3 -c 'import sys
for row, line in enumerate(sys.stdin, 1):
    col = line.find(sys.argv[1])
    if col >= 0:
        print(col + 1, row)
        break' "$1"
}
# Waits for the terminal's cursor to be on some text. `extra` is for wide characters before
# it on the line, which take two columns but count as one here.
cursor_on() {
    local name=$1 text=$2 extra=${3:-0} i col row
    for i in $(seq 50); do
        read -r col row < <(locate "$text")
        [ "$("${T[@]}" display-message -p -t kalipso '#{cursor_x} #{cursor_y}')" = "$((col - 1 + extra)) $((row - 1))" ] && { pass "$name"; return; }
        sleep 0.1
    done
    fail "$name (cursor at $("${T[@]}" display-message -p -t kalipso '#{cursor_x} #{cursor_y}'), text at $col $row)"
}
# Drags the mouse over `length` columns starting at some text, using real SGR mouse input.
drag_over() {
    local col row end
    read -r col row < <(locate "$1")
    end=$((col + $2 - 1))
    key -l $'\e[<0;'"$col;$row"'M'
    key -l $'\e[<32;'"$end;$row"'M'
    key -l $'\e[<0;'"$end;$row"'m'
}
# What the app sent to the clipboard. tmux keeps it because of set-clipboard below.
clipboard_is() {
    local name=$1 want=$2 i
    for i in $(seq 30); do
        [ "$("${T[@]}" show-buffer 2>/dev/null)" = "$want" ] && { pass "$name"; return; }
        sleep 0.1
    done
    fail "$name (clipboard: $("${T[@]}" show-buffer 2>/dev/null))"
}
# The footer starts with the focused pane's title.
focus() {
    local name=$1 title=$2 i
    for i in $(seq 50); do
        # The focused pane is named at the start of the footer.
        screen | tail -1 | grep -qF -- "$title" && { pass "$name"; return; }
        sleep 0.1
    done
    fail "$name (expected focus: $title)"
}

# Fixture project.
mkdir -p "$WORK/sub"
printf 'fn main() {\n    println!("hello");\n}\n' > "$WORK/hello.rs"
printf 'inner text here\n' > "$WORK/sub/nested.txt"
printf 'first\nneedle_in_file();\n' > "$WORK/sub/searchable.txt"
printf 'ignored.txt\n' > "$WORK/.gitignore"
printf 'secret\n' > "$WORK/ignored.txt"
printf 'fn target() {}\nfn main() { let s = "😀"; target(); }\nBAD line\n' > "$WORK/zcode.rs"
git -C "$WORK" init -q
git -C "$WORK" add -A
git -C "$WORK" -c user.name=t -c user.email=t@example.com commit -qm first

# A fake language server, found on PATH under the name of a real one.
mkdir "$CONFIG/bin"
printf '#!/bin/sh\nexec python3 "%s/tests/fixtures/mock_lsp.py"\n' "$PWD" > "$CONFIG/bin/rust-analyzer"
chmod +x "$CONFIG/bin/rust-analyzer"
# A fake Claude Code that shows how it was started, then is a plain shell. Folders with a real
# claude are left off PATH, and HOME is a fake one, so the real claude never runs and taking the
# fake away leaves no claude at all.
printf '#!/bin/sh\necho "claude args: $*"\nexec sh\n' > "$CONFIG/bin/claude"
chmod +x "$CONFIG/bin/claude"
path=$CONFIG/bin
IFS=: read -ra dirs <<<"$PATH"
for dir in "${dirs[@]}"; do [ -e "$dir/claude" ] || path=$path:$dir; done

# `env`, because tmux overwrites SHELL in new panes. Plain sh keeps results independent of
# anyone's shell config. The real config is left alone. The exit status goes to a file because
# tmux linked with libutempter, like Ubuntu's, can leave #{pane_dead_status} empty for good.
mkdir "$CONFIG/home"
"${T[@]}" new-session -d -s kalipso -x 140 -y 45 -c "$WORK" env SHELL=/bin/sh HOME="$CONFIG/home" \
    PATH="$path" MOCK_LSP_LOG="$CONFIG/lsp.log" \
    XDG_CONFIG_HOME="$CONFIG" XDG_DATA_HOME="$CONFIG" \
    sh -c '"$0"; echo $? > "$XDG_CONFIG_HOME/exit-status"' "$BIN"
"${T[@]}" set-option -s set-clipboard on
expect "starts with all panes" "1 Files"
expect "editor pane visible" "2 Editor"
expect "claude pane visible" "3 Terminal"
focus "files focused at start" "1 Files"

# Alt+number picks a tab in the focused pane; Alt+Left/Right walk the tabs, on across the panes.
key M-3; expect "Alt+3 in the Files pane shows its History tab" "first"
key M-1; gone "Alt+1 goes back to the Files tab" "first"
key M-Right; key M-Right; key M-Right; focus "Alt+Right past History reaches the editor" "2 Editor"
key M-Right; focus "Alt+Right past the editor's last tab reaches the terminal" "3 Terminal"
key M-Right; focus "Alt+Right past the terminal's last tab comes round to Files" "1 Files"
key M-Left; focus "Alt+Left from the Files tab goes round to the terminal" "3 Terminal"
key M-Down; focus "Alt+Down stays put" "3 Terminal"
key M-Left; focus "Alt+Left from the terminal's first tab reaches the editor" "2 Editor"

key M-z; gone "Alt+Z hides other panes" "1 Files"
key M-z; expect "Alt+Z restores layout" "1 Files"

# --- Files and Editor
# Alt+Left into the Files pane lands on its last tab, History; Alt+1 picks the Files tab.
key M-Left; key M-1
expect "tree lists files" "hello.rs"
expect "tree lists folders" "sub"
expect "tree lists gitignored files" "ignored.txt"
expect "tree lists dotfiles" ".gitignore"
key .; gone "dot hides ignored files" "ignored.txt"
gone "dot hides dotfiles" ".gitignore"
key Right; expect "Right expands a folder" "nested.txt"
key Left
key Down; key Enter
focus "Enter opens file in editor" "2 Editor"
expect "file content shown" 'println!("hello")'
key -l 'XYZ'
expect "typing edits the buffer" 'XYZfn main'
expect "tab marks unsaved changes" "hello.rs ●"
key C-z; gone "undo removes the edit" 'XYZfn'
key -l 'ABC'; key C-s
gone "save clears the unsaved mark" "hello.rs ●"
file_has "save writes to disk" "$WORK/hello.rs" 'ABCfn main'
for i in $(seq 50); do screen | grep -qE 'hello\.rs +M' && break; sleep 0.1; done
if screen | grep -qE 'hello\.rs +M'; then pass "the tree marks a file git sees as changed"
else fail "the tree marks a file git sees as changed"; fi
expect "the gutter marks a changed line" "▎ABCfn main"

printf 'changed outside\n' > "$WORK/hello.rs"
expect "clean buffer reloads outside changes" "changed outside"
key -l 'mine '
printf 'changed again\n' > "$WORK/hello.rs"
expect "dirty buffer shows conflict banner" "Changed on disk"
if screen | grep -qF "mine "; then pass "dirty buffer keeps your edits"; else fail "dirty buffer keeps your edits"; fi
key C-s; expect "save asks before overwriting" "Overwrite it with your version?"
key n
if grep -qF 'changed again' "$WORK/hello.rs"; then pass "declining keeps the file on disk"; else fail "declining keeps the file on disk"; fi
key C-r; expect "Ctrl+R reloads from disk" "changed again"
gone "reload clears the banner" "Changed on disk"

key C-f; expect "Ctrl+F asks what to find" "Find"
key -l 'again'; key Enter; gone "find popup closes" "╭ Find "

key M-t; expect "Alt+T opens an untitled tab" "untitled"
key -l 'draft'; key M-w; expect "closing unsaved tab asks" "Discard unsaved changes"
key y; gone "y closes the tab" "untitled"

key M-Left; key M-1; key n; expect "n prompts for a name" "New file"
key -l 'made/by/test.txt'; key Enter
focus "new file opens in editor" "2 Editor"
if [ -f "$WORK/made/by/test.txt" ]; then pass "new file created with parents"; else fail "new file created with parents"; fi
expect "tree reveals the new file" "test.txt"
# Round by the terminal to the Files tab: Alt+Left would show hello.rs, and the tree follows the editor.
key M-Right; key M-Right; key d; expect "delete asks first" "Move made/by/test.txt to the Trash?"
key y; gone "tree drops deleted file" "test.txt ●"
for i in $(seq 50); do [ -e "$WORK/made/by/test.txt" ] || break; sleep 0.1; done
if [ -e "$WORK/made/by/test.txt" ]; then fail "delete removes the file"; else pass "delete removes the file"; fi
# XDG_DATA_HOME is $CONFIG, on the same disk as $WORK, so that's where the Trash is.
if [ -e "$CONFIG/Trash/files/test.txt" ]; then pass "delete moves it to the Trash"; else fail "delete moves it to the Trash"; fi

key C-p; expect "Ctrl+P opens the file picker" "Open file"
key -l 'zzzz'; expect "the picker can match nothing" "(no matches)"
key BSpace; key BSpace; key BSpace; key BSpace
key -l 'nstd'; key Enter
focus "the picker opens the fuzzy match in the editor" "2 Editor"
expect "the matched file's content is shown" "inner text here"

# --- Language server
key C-p; key -l 'zcode'; key Enter
expect "a Rust file opens" "fn target() {}"
sleep 1.5
if [ -e "$CONFIG/lsp.log" ]; then fail "opening a file doesn't start a server"; else pass "opening a file doesn't start a server"; fi
key C-g; key -l '2'; key Enter
key Right; key Right; key Right; key Right; key Right; key Right; key Right; key Right; key Right; key Right
key Right; key Right; key Right; key Right; key Right; key Right; key Right; key Right; key Right; key Right
key Right; key Right; key Right; key Right; key Right
key F12; expect "F12 asks before starting a server" "Start rust-analyzer? It can run code from this project."
key n; gone "n closes the question" "Start rust-analyzer?"
sleep 1.5
if [ -e "$CONFIG/lsp.log" ]; then fail "declining starts nothing"; else pass "declining starts nothing"; fi
cursor_on "the cursor starts on the call" "target();" 1
key F12; key y
cursor_on "F12 finds the definition from past an emoji, and lands on its name" "target() {}"
expect "problems appear next to their line" "BAD line   mock problem: BAD"
key S-F12; cursor_on "Shift+F12 comes back to the call" "target();" 1
key F8; expect "F8 jumps to a problem and describes it" "1 problem: mock problem: BAD"
file_has "the answer is saved for this project" "$CONFIG/kalipso/config.json" "$(cd "$WORK" && pwd -P)"
file_has "the answer names the server" "$CONFIG/kalipso/config.json" '"rust-analyzer"'

key M-f; expect "Alt+F asks what to search for" "Search project"
key -l 'needle_in'; key Enter
expect "search lists matches" "sub/searchable.txt:2: needle_in_file();"
key Enter
focus "a search result opens in the editor" "2 Editor"
expect "the matching file is shown" "searchable.txt"
key C-p; key -l 'nstd'; key Enter
expect "back on the nested file" "inner text here"

# --- Claude: the fake claude is a shell, so these check the pane it runs in.
# The editor shows nested.txt, its third of five tabs (a deleted file's tab stays open).
key M-Right; key M-Right; key M-Right
focus "claude focused" "3 Terminal"
expect "claude starts with Opus 5.5 at xhigh effort" "claude args: --model claude-opus-5-5 --effort xhigh"
key -l 'echo sum=$((40+2))'; key Enter
expect "shell runs commands" "sum=42"
drag_over "sum=42" 6
expect "dragging in the claude pane reports a copy" "Copied 6 characters."
clipboard_is "dragging in the claude pane reaches the clipboard" "sum=42"
key C-p
if screen | grep -qF "Open file"; then fail "Ctrl+P is left to claude"; else pass "Ctrl+P is left to claude"; fi
key C-c
key -l 'pwd > pwd.txt'; key Enter
for i in $(seq 30); do [ -s "$WORK/pwd.txt" ] && break; sleep 0.1; done
if [ "$(cat "$WORK/pwd.txt" 2>/dev/null)" = "$(cd "$WORK" && pwd -P)" ]; then pass "claude starts in the project root"; else fail "claude starts in the project root"; fi
expect "new files appear in the tree" "pwd.txt"
key -l 'sleep 30'; key Enter
key C-c
key -l 'echo after=$((1+1))'; key Enter
expect "Ctrl+C reaches the program" "after=2"
key M-t; expect "Alt+T opens a tab that asks what it runs" "3 Codex"
expect "the question is in the new tab" "2 new"
key 2; expect "2 opens a second, numbered Claude session" "2 claude"
key -l 'echo second=$((2*2))'; key Enter
expect "second session works" "second=4"
gone "tabs have separate screens" "after=2"
key M-PPage; expect "Alt+PgUp switches back" "after=2"
key S-Right; expect "Shift+Right switches tabs" "second=4"
key S-Left; expect "Shift+Left switches back" "after=2"
key M-2; expect "Alt+2 in the terminal shows its second tab" "second=4"
key M-1; expect "Alt+1 its first" "after=2"
key -l 'seq 1 3000'; key Enter
expect "output flood finishes" "3000"
key M-s; expect "Alt+S shows scroll mode" "SCROLL MODE"
key PPage; expect "scroll mode reads scrollback" "2940"
gone "scrolling moves away from the end" "3000"
key Escape; gone "Esc leaves scroll mode" "SCROLL MODE"
expect "Esc returns to the live screen" "3000"
# Two separate commands, so "abcdef" can only come from vim drawing, not the typed command line.
key -l 'vim -u NONE -c "set noswapfile" -c "normal iabc" -c "normal adef" scratch.txt'; key Enter
expect "full-screen programs render" "abcdef"
key -l ':q!'; key Enter
gone "leaving a full-screen program restores the shell's screen" "abcdef"
key -l 'echo vimdone=$((5+5))'; key Enter
expect "shell is back after a full-screen program" "vimdone=10"
key M-Left; focus "Alt+Left leaves the terminal's first tab even mid-session" "2 Editor"
key M-Right; focus "Alt+Right from the editor's last tab returns to the terminal's first" "3 Terminal"
key -l 'exit'; key Enter
gone "exiting closes its tab" "1 claude"
key M-w; expect "closing the last tab shows a hint" "No tab open"
key M-t; key 2; key -l 'echo back=$((3+3))'; key Enter
expect "Alt+T starts a new session" "back=6"
chmod -x "$CONFIG/bin/claude"
key M-t; key 2; expect "without claude, the pane offers its installer" "Claude Code isn't installed"
expect "the installer is Anthropic's" "curl -fsSL https://claude.ai/install.sh | bash"
key Enter; gone "Enter alone closes the tab without installing" "isn't installed"
key M-t; key 1; key -l 'echo term=$((6*7))'; key Enter
expect "1 opens a terminal" "term=42"
expect "the terminal tab is named for it" "5 terminal"
key M-t; key 3; expect "3 starts Codex, or offers its installer" "Codex isn't installed"
expect "the Codex installer is OpenAI's" "npm install -g @openai/codex"
key Enter; gone "Enter closes the Codex tab" "Codex isn't installed"

# --- end of scenario: quitting must hand back a working terminal.
"${T[@]}" set-option -t kalipso remain-on-exit on >/dev/null
key C-q; expect "Ctrl+Q asks while a tab is open" "Terminal will be closed. Quit?"
key y
for i in $(seq 50); do
    [ -s "$CONFIG/exit-status" ] && break
    sleep 0.1
done
if [ "$(cat "$CONFIG/exit-status" 2>/dev/null)" = 0 ]; then
    pass "Ctrl+Q exits cleanly"
else
    fail "Ctrl+Q exits cleanly"
fi

server=$(python3 -c 'import json,sys; print(json.loads(open(sys.argv[1]).readline())["pid"])' "$CONFIG/lsp.log")
if [ -d "/proc/$server" ]; then fail "the language server stops with the app"; else pass "the language server stops with the app"; fi

[ "$FAILED" = 0 ] && echo "all e2e checks passed"
exit "$FAILED"
