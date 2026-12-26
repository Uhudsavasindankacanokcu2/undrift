# Contributing to undrift

`undrift` is intentionally zero-dependency Rust (`[dependencies]` in `Cargo.toml` stays empty).

## Development

```sh
cargo fmt --check
cargo clippy --all-targets -- -D warnings
cargo test
cargo run -- test
```

## Guidelines

- Every new drift rule or parser enhancement should ship with a regression test in `src/lib.rs` covering both positive detection and a real-world false-positive guard.
- Keep execution strictly offline and deterministic.
