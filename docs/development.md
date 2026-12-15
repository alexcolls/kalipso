# Development

## Getting started

```sh
git clone https://github.com/nexow-ai/kalipso && cd kalipso
cargo run -- path/to/project             # a debug build, quicker to compile
cargo run --release -- path/to/project   # as users get it
tests/run.sh                             # every test suite
```

You need Rust 1.89 or newer. The e2e tests also need `tmux`, `vim` and `python3`, and the website
Node 24.

## Layout

| Path | Contents |
|---|---|
| `src/` | kalipso-cli: `main.rs` and `app.rs`, then a folder per area, listed in `main.rs`: see below |
| `desktop/` | The Kalipso program: bundle script, WezTerm config (`kalipso.lua`), launcher |
| `tests/` | `unit/` (each module's tests, compiled into it through `#[path]`), `integration/` (the binary in a pseudo-terminal, talking to it as Claude Code would), `e2e/` (tmux), `install/` (installers), `fixtures/` (a mock language server), `run.sh` |
| `install.sh`, `install.ps1`, `install-cli.sh` | Installers |
| `docs/` | This documentation, with the tutorials in `docs/tutorials/` |
| `site/` | The website: `build.ts` turns `docs/` into the pages, with the styles and scripts in `site/src/` |

### Modules

| Module | What it does |
|---|---|
| `main` | Sets the terminal up, starts the input and tick threads, and runs the frame loop |
| `app` | The app's state, key and mouse handling, the footer and its popovers, and drawing |
| `agents/claude` | The coding agents' table, and starting Claude Code and the others |
| `agents/assist` | Ctrl+K and suggestions as you type |
| `agents/ide` | Claude Code's IDE protocol: the lock file, the local WebSocket and its MCP tools |
| `agents/skills` | Each coding agent's skills, for the Skills popover |
| `footer/market`, `footer/stats` | The footer's quotes and the Stats popover |
| `footer/update` | The release check, the installer and reopening |
| `panes/files` | The Files tab: the tree, its actions, the Trash and dragging |
| `panes/editor` | Buffers, editing, undo, selection, find, highlighting and the gutter |
| `panes/markdown`, `panes/media` | The Markdown preview, and pictures |
| `panes/term` | The Terminal pane: pseudo-terminals, VT emulation, tabs, the Alt+T menu, scroll mode |
| `panes/shell` | The git branch after the directory in a Terminal tab's zsh or bash prompt (startup files in `src/panes/shell/`) |
| `project/lsp` | Language servers, their consent, and where the settings file lives |
| `project/search` | Project search |
| `project/session` | Each project's open files and tabs, saved and reopened |
| `project/tasks` | The Project popover's tasks: package.json scripts, cargo, Makefile and justfile |
| `repo/git` | Read-only git for the tree, gutter, Changes and History, which never runs a program a repository's config names |
| `repo/changes` | The Changes and History tabs' actions: commits, pull requests, reviews, cherry-picks, comparisons |
| `repo/graph` | The History tab's branch graph |
| `ui/commands` | Every command and its keys, for F1 and the footer |
| `ui/modal` | Popups and popovers: pick lists, prompts, questions, and the Markets chart |
| `ui/theme` | Themes, accents and the window's opacity |
| `ui/welcome` | The welcome screen, its project list and its links to kalipso.sh |
| `ui/widgets` | Rows of tabs and buttons |

## How it fits together

- **One thread owns the app.** `main` runs a loop that takes `Event`s from a channel, hands them to
  `App`, and draws when something changed, at most once a frame. Every other thread only sends
  events: terminal input, a tick every second, each tab's output, language servers, Claude's IDE
  calls, git snapshots, search results, quotes, Claude's replies and finished git actions.
- **Nothing slow runs on that thread.** git, `claude -p`, `curl`, searches and installers run in
  threads of their own and come back as events, so typing never waits on them.
- **The tick** saves the session, notices files that changed on disk, asks git for a snapshot every
  other second, offers a pending update once you've been idle, and turns the footer's quotes.
- **Each Terminal pane tab** is a pseudo-terminal running `/bin/sh` with the small script in
  `claude.rs`, which starts the agent or offers its installer. `term` feeds its output through a VT
  emulator and draws the screen.
- **Claude's link to the editor** is `ide`: a WebSocket on 127.0.0.1, a lock file in
  `~/.claude/ide` with its port and token, and `CLAUDE_CODE_SSE_PORT` in every tab's environment.
  Claude speaks MCP over it, and `App` answers its tool calls: the open file, the selection, diffs to
  propose.

## Recipes

### Add a coding agent

1. Add its row to `AGENTS` in `src/agents/claude.rs`: name, program, official installer, and the arguments
   that resume its last session. The Alt+T menu and the website follow from it. Add the key that
   picks it in the menu to `MENU_KEYS` in `src/panes/term.rs`, and to the menu's hint there.
2. If it reads skills, add it to `SPECS` in `src/agents/skills.rs`, with its folders, how its prompt calls
   one, and where it turns one off.
3. Add it to the tables in `docs/agents.md` and the list in `README.md`. A unit test checks that
   `docs/agents.md` names every agent's program and installer.

### Add a command or a key

1. Handle the key in `src/app.rs`, where its pane's keys are handled.
2. Add it to `COMMANDS` in `src/ui/commands.rs`, so F1 and the **Keys** popover list it. Running a
   command presses its keys, so the list can't drift from what they do.
3. Document it on its pane's page and in `docs/keys.md`. A unit test checks that every key in
   `COMMANDS` is in `docs/keys.md`.

### Add a doc page or a tutorial

- A new `docs/*.md` shows up on the website by itself. Give it a place in `DOC_ORDER` in
  `site/build.ts`, or it goes after the others, and a row in the table in `docs/index.md`.
- Tutorials go in `docs/tutorials/`, numbered. Each also needs an icon in `TUTORIAL_ICONS` in
  `site/build.ts`, and a link in `LINKS` in `src/ui/welcome.rs`, which a unit test checks.
- `npm run build` in `site/` fails on a link to a missing page or heading, so run it after moving
  things.

### Add a language server

Add it to `SERVERS` in `src/project/lsp.rs`, with its command and the file extensions it takes, and to the
table in `docs/language-servers.md`. A unit test checks that the page names every server's program
and extensions.

### Things that must agree

- The first ten themes in `src/ui/theme.rs` are the Kalipso window's, from
  [wezterm-config](https://github.com/alexcolls/wezterm-config), in its order: the window gets those
  by number and the others, gradients included, by their colors (`desktop/kalipso.lua`). The website
  shows them all.
- `site/build.ts` reads the version, themes and agents from the Rust code, and stops if it can't.

## Tests

```sh
tests/run.sh                        # the next four; name suites (unit, integration, e2e, install) for fewer
cargo test --bins                   # unit: tests/unit/<module>.rs, offline
cargo test --test integration       # the real binary in a pseudo-terminal, with a fake HOME and claude,
                                    # and the test acting as Claude Code on the IDE socket
tests/e2e/e2e.sh                    # builds, then drives the debug binary in an isolated tmux, with
                                    # a fake claude and tests/fixtures/mock_lsp.py
tests/install/install.sh            # drives install-cli.sh and install.sh offline, with stubs for
                                    # downloads and builds
desktop/bundle.sh dev               # builds the Kalipso program for this OS into target/bundle, and
                                    # checks it loads
tests/install/install.ps1           # Windows only: drives install.ps1 against that bundle, then
                                    # opens the program
```

A module's unit tests live in `tests/unit/<module>.rs` and are compiled as that module's `tests`
child (`#[cfg(test)] #[path = "../tests/unit/<module>.rs"] mod tests;`), so they reach its private
items. Cargo doesn't build them as test targets of their own.

A unit test that needs files gets a fresh folder from `crate::test_support::dir("<module>-<name>")`
(`tests/unit/support.rs`), with a name no other test uses. The folders are in one
`kalipso-tests-<pid>` folder in the temp folder, which goes when the run ends, so tests don't clean up
after themselves. Each `App` a test makes gets its own `config.json` there too, never yours.

All of these run in CI on Linux, with `cargo fmt --check` and `cargo clippy -- -D warnings`; the
unit and integration tests also run on macOS, and the desktop bundle on every platform.

Unit tests run `sh` in the Terminal pane, and the integration and e2e tests a fake `claude`, so none
starts a real Claude session.

**Don't run the tests from a command git starts**, such as `git rebase -x`, `git bisect run` or a
hook. Git exports `GIT_DIR` to it, and the tests' own `git init`, `git config` and `git tag` in
temporary folders then change your real repository instead. Check commits one by one from a plain
shell.

## Branches and pull requests

- Work on a branch off `dev`, and open the pull request into `dev`.
- Commits follow [Conventional Commits](https://www.conventionalcommits.org/): `feat`, `fix`,
  `refactor`, `docs`, `test`, `chore` and so on, one per logical change. CI checks them with
  commitlint (`.commitlintrc.json`), since releases are made from them.
- `main` is what's released, and what the installers and update checks read. `stg` follows it.

## Releasing

Releases are automatic. Promote `dev` with a pull request into `main`, and another into `stg`. Merging
the one into `main` releases, if it brings a `feat`, `fix` or `perf` commit, or a breaking change:

1. [semantic-release](https://semantic-release.gitbook.io/) (`.releaserc.json`) reads the commits
   since the last tag and picks the version: a breaking change (`feat!:` or a `BREAKING CHANGE:`
   footer) bumps the major, `feat` the minor, `fix` and `perf` the patch. `docs`, `refactor`,
   `test`, `chore` and the rest release nothing by themselves.
2. It sets that version in `Cargo.toml`, `desktop/Cargo.toml` and `Cargo.lock`, adds the release's
   notes to the top of [CHANGELOG.md](../CHANGELOG.md), commits that to `main` as
   `chore(release): X.Y.Z`, and tags it `vX.Y.Z`. `dev` is fast-forwarded to that commit; if
   something was merged into `dev` meanwhile, the run warns, so merge `main` into `dev` by hand.
3. The Release workflow's other jobs build kalipso-cli for Linux x86_64 and Apple silicon, and Kalipso
   for those and Windows, from the tag. The release stays a draft until every build is uploaded, then
   is published, so installers and update checks never see it half done. If a job fails, rerun it,
   and the release is published once it passes.
4. It starts the Docs workflow, so GitHub Pages shows the new version.

There's no version to bump and no tag to push by hand. If a run stopped before it tagged, run the
Release workflow again from the Actions tab, on `main`.

Every kalipso-cli older than the tag offers it within the hour. Only plain `vX.Y.Z` tags count, so a
tag like `v1.0.0-rc1` isn't offered.

## Website

[kalipso.sh](https://kalipso.sh/) is built from `docs/` by `site/build.ts`, which also reads the
themes from `src/ui/theme.rs`, the coding agents from `src/agents/claude.rs` and the version from `Cargo.toml`,
and stops if it can't. Pushes to `main` that change any of them publish it to GitHub Pages, at
[nexow-ai.github.io/kalipso](https://nexow-ai.github.io/kalipso/); pull requests only build it.
kalipso.sh is a Cloudflare Worker serving the same files, deployed by hand with `npm run deploy`
(wrangler, logged in to the account that holds the domain; see `site/wrangler.jsonc`).

```sh
cd site
npm install
npm run dev     # http://localhost:8000, rebuilt on every page load
npm run check   # type-check
npm run build   # into site/dist, checking every link
npm run deploy  # build for kalipso.sh and upload it to Cloudflare
```

It needs Node 24, and no framework. Tutorials' ```` ```keys ```` blocks list the keys to press, one
per line: the keys, two spaces, then what they do. `"text"` in place of keys is something to type.

### Tutorial videos

Each tutorial's video in `site/videos/` is recorded from the real Kalipso window by `site/record.ts`,
which presses the keys of the scene with the tutorial's name in `site/scenes.ts`. It runs the window on
a hidden X screen, so it needs Linux with Kalipso installed, `Xvfb`, `xdotool`, `ffmpeg` (with libass)
and the Fira Code font.

It uses the installed Kalipso desktop app and the `kalipso-cli` on PATH; `KALIPSO_LIB` and
`KALIPSO_CLI` point it at others, such as a fresh `target/release/kalipso-cli`.

```sh
cd site
node record.ts                  # every video
node record.ts git-flow agents  # some of them
HOLD=1 node record.ts agents    # set the scene up, then leave the window for xdotool to drive
```

A scene marks where each part starts with the id of a heading in its tutorial, and the recording
stops if the id isn't there. `build.ts` turns those marks into the chapter buttons under the video and
the ▶ next to each heading. Record again after a change to the screens a video shows.
