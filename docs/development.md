# Development

## Layout

| Path | Contents |
|---|---|
| `src/` | kalipso-cli: `app` (UI and key handling; its tests in `app/tests.rs`), `modal` (popups and popovers), `ui` (tab and button rows), `commands` (every command and its keys, for F1 and the footer), `editor`, `files`, `git`, `changes` (the Changes and History tabs' git actions), `graph` (the History tab's branch graph), `lsp`, `term` (the terminal pane: PTY and VT emulation), `claude` (finds, installs and starts Claude Code, Codex and the other coding agents), `ide` (Claude Code's IDE protocol), `search` (project search), `stats` (the Stats popover), `market` (the footer's quotes), `theme` (terminal themes and the accent), `update` (release check, installer and reopening), `main` |
| `desktop/` | The Kalipso program: bundle script, WezTerm config (`kalipso.lua`), launcher |
| `tests/` | End-to-end and installer tests, plus a mock language server |
| `install.sh`, `install.ps1`, `install-cli.sh` | Installers |
| `docs/` | This documentation and its [web viewer](index.html) |

## Build and run

```sh
cargo run --release -- path/to/project
```

Rust 1.89 or newer.

## Tests

```sh
cargo test              # unit and integration tests, offline
tests/e2e.sh            # drives the real binary in an isolated tmux, with a fake claude and tests/mock_lsp.py
tests/install.sh        # drives install-cli.sh and install.sh offline, with stubs for downloads and builds
desktop/bundle.sh dev   # builds the Kalipso program for this OS into target/bundle, and checks it loads
tests/install.ps1       # Windows only: drives install.ps1 against that bundle, then opens the program
```

All of these run in CI, with `cargo fmt --check` and `cargo clippy`.

Unit tests run `sh` in the Claude pane, and the e2e test a fake `claude`, so neither starts a real
Claude session.

## Releasing

1. Bump `version` in `Cargo.toml` and `desktop/Cargo.toml` (`cargo check` updates `Cargo.lock`), in a
   `chore(release)` commit that goes through the pull request.
2. Once it's merged, tag `main` and push the tag, such as `v0.7.0`.

The Release workflow builds kalipso-cli for Linux x86_64 and Apple silicon, and Kalipso for those and
Windows. The release stays a draft until every build is uploaded, then is published, so installers
and update checks never see it half done. If a job fails, rerun it, and the release is published
once it passes.

Every kalipso-cli older than the tag offers it within the hour. Only plain `vX.Y.Z` tags count, so a
tag like `v1.0.0-rc1` isn't offered.

## Docs site

Pushes to `main` that change `docs/` publish this folder to
[GitHub Pages](https://alexcolls.github.io/kalipso/).

### Viewing these docs locally

The docs web is a static page that fetches the Markdown files, so serve the folder:

```sh
python3 -m http.server -d docs 8000   # then open http://localhost:8000
```
