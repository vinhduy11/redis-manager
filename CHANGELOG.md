# Changelog

## [Unreleased]

## [0.1.2] - 2026-12-17
### Changed
- Review hardening: strings read with `GETRANGE` (64 KB cap) and real sizes from `*LEN`; `SCAN` stops after 200 rounds and reports partial; console output capped and rescans only after writes; blocked scripting, admin and blocking commands; `RENAMENX`; TTL `0` refused; new connections are checked before they are saved.
- Connection passwords are stored in the OS keychain, never in `connections.txt`.
- CI: Intel macOS runner is `macos-15-intel`, arm64 is `macos-15` (`macos-13` and `macos-14` are gone); vendored `xattr` patch (libc no longer has `ENOATTR` on Linux) so the Linux build works; branch names with `/` no longer break artifact names. All four targets build on CI.

### Fixed
- macOS: dark, transparent title bar that matches the theme.
- The search placeholder no longer wraps onto two lines.
- The password part of a connection URL is hidden while typing, before the `@` is entered, unless it is all digits (which looks like a port).
- Fourth review: the new-connection URL is masked in the value pane as well (it was visible while a key was open); hash/zset values with binary data are not editable; `LIMIT`/`COUNT` must be a small number; `SUNION`, `SINTER`, `SDIFF`, `ZUNION`, `ZINTER`, `SORT_RO` refused; `SCAN`-family `COUNT` and `SRANDMEMBER`/`HRANDFIELD` counts bounded.
- A window that cannot be opened (no display) now exits with a clear message instead of a panic; Linux runtime libraries documented.
- Third review: errors of write actions stay visible (status is set after the reloads), hash edit keeps the value's spaces and refuses empty or clipped fields, console guards ZRANGE/XRANGE families and refuses `SORT`, `MULTI`, `WATCH`, `RESET`, URLs with `@` after the host are split correctly.
- Console refuses `HGETALL`/`HKEYS`/`HVALS`/`SMEMBERS`/`LRANGE 0 -1` on keys with more than 5000 items; a connection that differs only by password is rejected as a duplicate; release uploads only installers.
- Each displayed cell is clipped to 2 KB; clipped values are not editable. Save/load of connections is tested end to end against the real keychain (`REDIS_MANAGER_CONNECTIONS` overrides the file path).
- Second review: lossless-edit guard, masked password while typing a connection URL, `AUTH`/`SELECT`/`CLIENT`/`XREAD*` and other commands refused, duplicate `SCAN` keys removed, save errors on connection removal shown.

### Added
- App icon (gradient squircle with a white key): `.icns` in the macOS bundle, `.ico` embedded in the Windows `.exe`, `redis-manager.png` in the Linux archive.

- Search, add/edit, rename, TTL, confirmed delete, console and multiple saved connections.
- CLAUDE.md and docs/claude reference files; README rewritten.
- Live Redis data (read-only) replaces mock data; `REDIS_URL` env var.
- Layout B+C: connection tabs, key tree, open-key tabs, inspector, console drawer.
- UI shell (connections, key list, value viewer, console) with mock data and design tokens.
- GPUI window scaffold; CI release workflow for dmg, exe and Linux tar.gz.
