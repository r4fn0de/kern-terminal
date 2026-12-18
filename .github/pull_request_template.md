## Summary

<!-- What changed, and why. -->

## Type

- [ ] Bug fix
- [ ] New feature
- [ ] Docs
- [ ] Plugin or example
- [ ] Refactor or performance

## Checks

- [ ] `cargo fmt --check`
- [ ] `cargo clippy --all-targets -- -D warnings`
- [ ] `cargo test --locked`
- [ ] `./scripts/smoke.sh` (for visual changes)

Visual changes include a headless scene:

```sh
cargo run -- --scene demo --chrome --snap target/kern-demo.png
```

## Related issue

Closes #
