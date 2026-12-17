## What and why

<!-- What does this change, and why is it needed? Link the issue if there is one. -->

## How it was tested

<!-- Tests added or run, images tried, benchmarks if performance changed. -->

## Checklist

- [ ] `cargo clippy --workspace --all-targets -- -D warnings` and `cargo test --workspace` pass
- [ ] New parsing code has a fuzz target in `fuzz/` and never panics on bad input
- [ ] Size budget still holds (`cargo xtask size`), or the PR explains why it grows
- [ ] `CHANGELOG.md` has an entry under "Unreleased" if users will notice the change
