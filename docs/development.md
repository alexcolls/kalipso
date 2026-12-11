# Development

## Layout

| Path | Contents |
|---|---|
| `src/` | kalipso-cli: `app` (UI and key handling), `modal` (popups and popovers), `ui` (tab and button rows), `commands` (every command and its keys, for F1 and the footer), `editor`, `files`, `git`, `changes` (the Changes and History tabs' git actions), `graph` (the History tab's branch graph), `lsp`, `term` (the terminal pane: PTY and VT emulation), `claude` (finds, installs and starts Claude Code, Codex and the other coding agents), `ide` (Claude Code's IDE protocol), `search` (project search), `stats` (the Stats popover), `skills` (each coding agent's skills, for the Skills popover), `market` (the footer's quotes), `theme` (terminal themes and the accent), `update` (release check, installer and reopening), `main` |
| `desktop/` | The Kalipso program: bundle script, WezTerm config (`kalipso.lua`), launcher |
| `tests/` | `unit/` (each module's tests, compiled into it through `#[path]`), `integration/` (the binary in a pseudo-terminal, talking to it as Claude Code would), `e2e/` (tmux), `install/` (installers), `fixtures/` (a mock language server), `run.sh` |
| `install.sh`, `install.ps1`, `install-cli.sh` | Installers |
| `docs/` | This documentation, with the tutorials in `docs/tutorials/` |
| `site/` | The website: `build.ts` turns `docs/` into the pages, with the styles and scripts in `site/src/` |

## Build and run

```sh
cargo run --release -- path/to/project
```

Rust 1.89 or newer.

## Tests

```sh
tests/run.sh                        # the next four; name suites (unit, integration, e2e, install) for fewer
cargo test --bins                   # unit: tests/unit/<module>.rs, offline
cargo test --test integration       # the real binary in a pseudo-terminal, with a fake HOME and claude,
                                    # and the test acting as Claude Code on the IDE socket
tests/e2e/e2e.sh                    # drives the real binary in an isolated tmux, with a fake claude
                                    # and tests/fixtures/mock_lsp.py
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

All of these run in CI, with `cargo fmt --check` and `cargo clippy`.

Unit tests run `sh` in the Terminal pane, and the integration and e2e tests a fake `claude`, so none
starts a real Claude session.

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

## Website

[kalipso.sh](https://kalipso.sh/) is built from `docs/` by `site/build.ts`, which also reads the
themes from `src/theme.rs`, the coding agents from `src/claude.rs` and the version from `Cargo.toml`,
and stops if it can't. Pushes to `main` that change any of them publish it to GitHub Pages, at
[alexcolls.github.io/kalipso](https://alexcolls.github.io/kalipso/); pull requests only build it.
kalipso.sh is a Cloudflare Worker serving the same files, deployed by hand with `npm run deploy`
(wrangler, logged in to the account that holds the domain; see `site/wrangler.jsonc`).

```sh
cd site
npm install
npm run dev     # http://localhost:8000, rebuilt on every page load
npm run check   # type-check
npm run build   # into site/dist
npm run deploy  # build for kalipso.sh and upload it to Cloudflare
```

It needs Node 24, and no framework. A new `docs/*.md` shows up on the site by itself. Tutorials go in
`docs/tutorials/`, numbered, and their ```` ```keys ```` blocks list the keys to press, one per line:
the keys, two spaces, then what they do. `"text"` in place of keys is something to type.
