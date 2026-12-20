# Contributing

Kern is a native macOS terminal written in Rust with
[Rune](https://github.com/anomalyco/rune) and libghostty-vt. Bug reports, plugin
examples, documentation fixes, and code changes are welcome.

## Before you start

- Open an issue for a behavior change or a large refactor, so the design can be
  agreed before the code exists. Small fixes (a crash, a typo, a wrong doc line)
  can go straight to a pull request.
- Report security problems privately. See [SECURITY.md](SECURITY.md), not a
  public issue.
- Read [CODE_OF_CONDUCT.md](CODE_OF_CONDUCT.md). It applies to issues, pull
  requests, and discussions.

## Setup

Requirements: macOS, the Rust toolchain pinned by `rust-toolchain.toml`, the
Xcode command line tools, and a shell.

```sh
cargo run              # open a terminal window running $SHELL
./scripts/bundle.sh    # build and ad-hoc sign target/Kern.app
```

The first build compiles Rune and takes a while. Every Rune crate is pinned to
one revision in `Cargo.toml`, including the `[patch.crates-io]` entries, so the
build needs network access to GitHub on the first run.

## Checks

Run all of them before opening a pull request:

```sh
cargo fmt --check
cargo clippy --all-targets -- -D warnings
cargo test --locked
./scripts/smoke.sh
```

For a visual change, also inspect the headless scenes:

```sh
cargo run -- --scene demo --chrome --snap target/kern-demo.png
cargo run -- --scene settings --window settings --chrome --snap target/kern-settings.png
```

## Code

- Follow the surrounding code: module layout, naming, error handling, and
  comment style.
- Keep `src/main.rs` as wiring. Behavior belongs in the module that owns it.
- Changes to the PTY session, the plugin sandbox, the control socket, or the
  resume token need tests in the matching `src/tests/` module.
- A new config key needs a default, a parser entry, a serializer entry, and a
  row in [docs/customize/configuration.md](docs/customize/configuration.md).
- A new escape sequence or IPC command needs a section in the matching
  reference page under [docs/reference/](docs/reference/).

[README.md](README.md#project-structure) describes the module layout and data
flow.

## Plugins and docs

- Examples live in [examples/plugins/](examples/plugins/). Each one has a README
  that lists its permissions.
- The Lua API reference is [docs/plugins/api-reference.md](docs/plugins/api-reference.md)
  and the LuaLS definitions are [docs/plugins/types/kern.lua](docs/plugins/types/kern.lua).
  When you change a `kern.*` function, update both plus the code in
  `src/plugins/api.rs`.
- Documentation pages use sentence-case headings, one `#` title per file,
  relative links, and tables for reference lists. Keep prose short and put the
  exact value in the table.

## Commits and pull requests

- One logical change per pull request.
- Commit subjects in the imperative mood: "Add pane weights", not "Added pane
  weights".
- Say what changed and why in the description, and link the issue it closes.
- Include a screenshot or a headless scene for visual changes.

## License

By contributing you agree that your work is licensed under the MIT license in
[LICENSE](LICENSE).
