---
title: Local development
summary: Run Zephyr locally, inspect the logs and check your changes before pushing.
---

## Prerequisites

- Install [Rust with rustup](https://www.rust-lang.org/tools/install). The first build uses the version pinned in [`rust-toolchain.toml`](https://github.com/z3k-md/zephyr/blob/develop/rust-toolchain.toml).
- Install [Bun](https://bun.sh/) for packages and scripts.
- Install [Node.js](https://nodejs.org/) 22.14 or later for the release script tests and `vue-tsc`. On Windows, running `vue-tsc` under Bun skips Vue files.

## Start the app

From the repository root, run:

```bash
bun install
bun dev
```

The dev server collects warnings, errors and uncaught exceptions from every window in `logs/frontend.log`. It clears the file on startup, so copy any output you need before restarting.

If you’re only [working on the docs](/contributing/docs), use `bun run docs:dev` instead of launching the desktop app.

## Check your changes

Run `bun run check` before pushing. It compares your branch with `origin/develop` and includes uncommitted and untracked files. It always checks formatting and documentation. Other checks depend on the files you changed.

| Changes                                       | Additional checks                                                                                        |
| --------------------------------------------- | -------------------------------------------------------------------------------------------------------- |
| Frontend                                      | Vue type checking, frontend tests and the frontend build                                                 |
| Rust                                          | Rust formatting, Clippy, Rust tests and a test that compares command and event names across Rust and Vue |
| Toolchain, package configuration or workflows | Both sets of checks                                                                                      |

On Windows, Rust changes also run Clippy for `aarch64-apple-darwin`. Clippy doesn’t link the app, so this check works without the macOS SDK. Use `bun run check --no-mac` to skip it or `bun run check --all` to check everything.

## Other commands

| Command                | Purpose                                                    |
| ---------------------- | ---------------------------------------------------------- |
| `bun run format`       | Apply Prettier and rustfmt                                 |
| `bun run lint`         | Check formatting, types, the frontend build and Rust lints |
| `bun run test`         | Run frontend and Rust tests                                |
| `bun run test:scripts` | Run release script tests                                   |

If you work across several checkouts, set `build.rustc-wrapper` in `~/.cargo/config.toml` to [sccache](https://github.com/mozilla/sccache) to share compiled dependencies.

## Version numbers

Local builds use the versions in `package.json` and `src-tauri/Cargo.toml`. Don’t bump them for a release. The [release workflow](/contributing/release) stamps both from the tag. When changing Rust versions, keep `rust-version` in `Cargo.toml` aligned with `rust-toolchain.toml`. A test checks that they match.
