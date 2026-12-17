# Contributing

Thanks for helping. This guide covers setup, the project's rules, and how changes get in.

## Setup

You need:

- Rust (via [rustup](https://rustup.rs)). `rust-toolchain.toml` picks the right version.
- Node 20+ and [pnpm](https://pnpm.io) for the npm package and web app.
- `wasm-bindgen-cli` at the version in `Cargo.lock`. `cargo xtask wasm` prints the exact install command if it is missing.
- Optional: `wasm-opt` from [binaryen](https://github.com/WebAssembly/binaryen) for smaller WASM output.

```sh
pnpm install
cargo test --workspace         # Rust tests
cargo xtask wasm               # build the WebAssembly module
pnpm test                      # npm package tests
pnpm dev                       # web app at http://localhost:5173
```

## Rules that keep it stable

These are enforced by lints and CI, so they are not up for debate in review:

1. **No `unsafe`.** Every crate has `unsafe_code = "forbid"`.
2. **No panics in library code.** `unwrap`, `expect`, `panic!`, slice indexing and unchecked arithmetic are denied by Clippy. Return an `Error` instead. Tests may unwrap.
3. **Check limits before allocating.** Any size read from a file goes through `Limits` first.
4. **Every parser gets a fuzz target** in `fuzz/` in the same pull request.
5. **No networking code** anywhere in the Rust workspace. `deny.toml` bans HTTP crates.
6. **Size budgets.** `cargo xtask size` must pass. If a change has to grow the output, explain why in the pull request.
7. **New dependencies need a reason.** Core crates stay dependency-free. Decoders for complex formats may use tested crates ([key decisions](docs/architecture.md#key-decisions)); licenses must pass `cargo deny check`.

## Making a change

1. For anything larger than a small fix, open an issue first so the approach can be agreed.
2. Keep pull requests focused: one change, with tests.
3. Run before pushing:

   ```sh
   cargo fmt --all
   cargo clippy --workspace --all-targets -- -D warnings
   cargo test --workspace
   pnpm lint                  # oxlint + oxfmt check; `pnpm format` fixes formatting
   ```

4. Add a line to `CHANGELOG.md` under **Unreleased** if users will notice the change.
5. Commit messages follow [Conventional Commits](https://www.conventionalcommits.org) (`feat(png): ...`, `fix(cli): ...`).

## Decisions

Significant design decisions are summarized under [Key decisions](docs/architecture.md#key-decisions). If your change reverses or adds one, update that section in the same pull request.
