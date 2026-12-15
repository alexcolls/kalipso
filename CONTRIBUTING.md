# Contributing to Kalipso

Thanks for helping. Bug reports, ideas, docs and code are all welcome.

- **A bug or an idea:** open an [issue](https://github.com/nexow-ai/kalipso/issues/new/choose).
  Search first, as it may be there already.
- **A question:** ask in [Discussions](https://github.com/nexow-ai/kalipso/discussions).
- **A vulnerability:** report it privately, as [SECURITY.md](SECURITY.md) explains.

Everyone taking part follows the [Code of Conduct](CODE_OF_CONDUCT.md).

## Getting started

```sh
git clone https://github.com/nexow-ai/kalipso && cd kalipso
cargo run -- path/to/project   # a debug build, quicker to compile
tests/run.sh                   # every test suite
```

You need Rust 1.89 or newer. The e2e tests also need `tmux`, `vim` and `python3`, and the website
Node 24. [Development](docs/development.md) covers how the code fits together, recipes for adding an
agent, a key or a doc page, and the tests.

## Pull requests

1. Branch off `dev`, and open the pull request into `dev`.
2. Keep it to one change. Split unrelated fixes into their own pull requests.
3. Before you push, run:

   ```sh
   cargo fmt --all
   cargo clippy --workspace --all-targets -- -D warnings
   tests/run.sh
   ```

4. Update the docs in `docs/` along with the code. Unit tests check that every key is in
   `docs/keys.md`, every agent in `docs/agents.md` and every language server in
   `docs/language-servers.md`.
5. For a change on screen, add a screenshot or a short recording to the pull request.

## Commit messages

Commits follow [Conventional Commits](https://www.conventionalcommits.org/), one per logical change,
and CI checks them. Releases are made from them: when `dev` is promoted to `main`, the commits since
the last release pick the next version and fill [CHANGELOG.md](CHANGELOG.md).

| Type | Example | Releases |
|---|---|---|
| `feat` | `feat(editor): view PDFs and play videos` | a minor version |
| `fix`, `perf` | `fix(term): delete words with Ctrl+Backspace` | a patch version |
| `feat!`, or a `BREAKING CHANGE:` footer | `feat(cli)!: drop the chat pane` | a major version |
| `docs`, `refactor`, `test`, `style`, `build`, `ci`, `chore` | `docs(git): describe cherry-picks` | nothing by itself |

The scope is optional. It names the part that changed, usually a module (`editor`, `term`, `git`) or
`desktop`, `site` or `docs`.

## License

By contributing, you agree that your contributions are licensed under the [MIT License](LICENSE).
