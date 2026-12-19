# Contributing to loco_shrine

Thanks for helping. Bug reports, tests and pull requests are welcome.

## Reporting bugs

Open an issue with: the `Shrine` builder setup (storages, plugins), the upload
(filename, content type, size), what you expected and what happened. A failing
test is the best bug report. For vulnerabilities see [SECURITY.md](SECURITY.md);
do not file them publicly.

## Development

```sh
git clone https://github.com/TOMOSIA-VIETNAM/loco_shrine
cd loco_shrine
cargo test --features "image s3 remote_url"
cargo fmt --all
cargo clippy --all-targets --features "image s3 remote_url" -- -D warnings
```

Before a PR, all three must pass (CI runs them, plus `cargo test --no-default-features`
and `cargo publish --dry-run`).

## Guidelines

* Behaviour follows [Shrine](https://shrinerb.com): when unsure, match its plugin
  names, option names and lifecycle (assign, cache, validate, promote), and say so in
  the PR. Add new plugins to the mapping table in `src/plugins/mod.rs`.
* Add tests with the change (`tests/shrine.rs`; `tests/features.rs` for feature-gated
  code). Endpoint changes need a request-level test through an axum `Router`.
* Security-sensitive changes (metadata trust, locations and paths, signed URLs,
  endpoint authorization) need a test showing the hostile input is rejected or
  neutralised.
* Keep the public surface small; no new dependency without a reason in the PR.
  Optional functionality goes behind a feature flag.
* Update the three READMEs (`README.md`, `README.vi.md`, `README.ja.md`) when
  behaviour or the feature map changes.
* Commit messages: short imperative subject (`fix: ...`, `feat: ...`).

## Releasing (maintainers)

1. Bump `version` in `Cargo.toml`.
2. Merge, then tag: `git tag vX.Y.Z && git push origin vX.Y.Z`.
3. The `Release` workflow checks the tag matches `Cargo.toml`, runs the tests,
   publishes to crates.io (needs the `CARGO_REGISTRY_TOKEN` repository secret;
   skipped if the version is already published) and creates the GitHub release.

## License

By contributing you agree your work is licensed under the [MIT License](LICENSE).
