# Redis Manager

Desktop Redis manager in Rust + [GPUI](https://crates.io/crates/gpui), modeled on AnotherRedisDesktopManager.

## Run
```
cargo run
```
Needs Rust >= 1.94. `gpui` is pinned to 0.2.x: 0.3.0 needs a newer nightly-only std API (`trim_prefix`) than the 1.94 toolchain has.

## Release
Push a tag (`git tag v0.1.0 && git push --tags`): CI builds `.dmg` (macOS arm64/x64), `.exe` (Windows) and `.tar.gz` (Linux) and attaches them to a GitHub Release (`.github/workflows/release.yml`). Binaries are unsigned.

## Project structure
- `src/main.rs` — app entry, opens the GPUI window.
- `.github/workflows/release.yml` — cross-platform build and release.
- `src/theme.rs` — design tokens (from `design-system/redis-manager/MASTER.md`).
- `src/redis_client.rs` — read-only Redis access (SCAN, per-type bounded reads); URL from `REDIS_URL`.
- `src/key_tree.rs` — groups keys by `:` into a folder tree (tested).
- `design-system/redis-manager/MASTER.md` — generated UI/UX design system (dark, dense, green accent).
