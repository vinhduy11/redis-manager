# Commands

- Run: `cargo run` (uses `REDIS_URL`, default `redis://127.0.0.1:6379`, when no saved connections exist).
- Unit tests (no network): `cargo test`. One test: `cargo test commands::tests::tokenize_handles_quotes`.
- Redis tests (`#[ignore]`; two are read-only, `write_paths_roundtrip_on_live_redis` writes under `redismgr:test:<pid>:` and cleans up): `cargo test -- --ignored`. Follow the test-environment rule first: print the target, get the user's go.
- Needs Rust >= 1.94 and full Xcode on macOS (Metal). `gpui` is pinned to 0.2.x (0.3.0 needs a newer Rust).
- Release: push tag `vX.Y.Z`; `.github/workflows/release.yml` builds dmg, exe and tar.gz.
