# Changelog

## [Unreleased]
### Added
- Mouse in text fields: a click places the caret, dragging selects, a double click selects a word, a triple click selects all, Shift+click extends the selection. Clicks on text that wraps onto several lines are approximate.

### Fixed
- Text fields can select text: Cmd/Ctrl+A selects everything in the focused field, Shift with the arrows, Home and End extends the selection, and Cmd/Ctrl+C and Cmd/Ctrl+X copy and cut it. Typing, pasting or deleting replaces the selection, and the selected text is highlighted.

## [0.3.0] - 2026-12-17
### Added
- Slow Query page (`SLOWLOG GET`, with Reload and Reset), opened from the connection menu.
- Memory Analysis page: memory by type and by key prefix and the 50 biggest keys (`MEMORY USAGE` of the loaded keys).
- Export keys (selected keys, or the loaded ones) to a JSON file in Downloads; Import keys from such a file (existing keys are kept) and Import commands from a text file, from the database menu.
- Settings page: key delimiter and the most keys loaded per search; saved in `~/.config/redis-manager/settings.txt`.
- History page: the write operations of this session with their time and result.
- Value editor: a read-only Hex view next to Text.
- The database is a select at the top of the key list (`db0 · 3 keys ▾`) instead of a list in the left panel; click it to choose a database, right-click it for Reload and Flush DB.
- Connection page (shown when no key is open): server version, mode, role, uptime, clients, memory, ops/s, hits and misses.
- Connection menu: Close connection, Rename, Duplicate, Mark color (a colored bar next to the connection). Names and colors are saved next to the URL (still no password).
- Key page like the reference app: an inline TTL field with apply and reset, Refresh, Delete (two clicks), Size, Copy and, for string and JSON keys, a whole-value editor with Format JSON, Minify and Save (Cmd/Ctrl+S). Strings up to 64 KB are shown whole.
- Database menu: Flush DB, behind a dialog that asks you to type FLUSH.
- Select many keys and delete them at once: Cmd/Ctrl+click toggles a key (or a whole folder), Shift+click selects a range, Cmd/Ctrl+A selects all keys of the list; a selection bar offers All, Clear and a two-step Delete. Keys are removed with one `UNLINK` each (Cluster-safe).
- Right-click Reload on a key, on a database (key list and counts; for another database only the counts) and on a connection (reconnect); Cmd/Ctrl+R reloads the current database.

### Fixed
- The macOS `.dmg` now contains a shortcut to `/Applications` next to the app, so installing is a drag and drop.

## [0.2.0] - 2026-12-17
### Changed
- New look: layout "B" (source list with connections and databases, key tree, tabs and value table, console strip) in a light theme with the violet-blue accent of the app icon; databases are listed with their key counts and selectable.
- Version 0.2.0 raises the minor version because of the new look and the new features below.

### Added
- TTL inputs (New key dialog and Set TTL) accept digits and `-` only, typed or pasted; empty or `-1` means no expiry, and a red message shows when the value is not valid (for example `0` or `-2`).
- Console (light, same surface as the rest of the UI): scrolling output that follows the newest line, an inline prompt (`host db ›`), command history with ↑/↓, Clear (also Ctrl+L / Cmd+K), a draggable resize handle on its top edge, Hide (or Cmd/Ctrl+J), and colored replies (errors red, integers blue, strings green, nil grey).
- RedisJSON (`json`) keys: shown as indented JSON, created from the New key form and edited with `JSON.SET` after validating the text; a clear message when the server has no RedisJSON module.
- Right-click menus for connections (edit, remove) and keys (edit, rename, TTL, delete); `+ Key` to create a key of any type.
- Databases: every database of the server is listed with its key count and can be selected.
- New key dialog: choose the data type, key name, value inputs and an optional TTL.

## [0.1.2] - 2026-12-17
### Added
- App icon (gradient squircle with a white key): `.icns` in the macOS bundle, `.ico` embedded in the Windows `.exe`, `redis-manager.png` in the Linux archive.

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

## [0.1.0] - 2026-12-16
### Added
- Search, add/edit, rename, TTL, confirmed delete, console and multiple saved connections.
- CLAUDE.md and docs/claude reference files; README rewritten.
- Live Redis data (read-only) replaces mock data; `REDIS_URL` env var.
- Layout B+C: connection tabs, key tree, open-key tabs, inspector, console drawer.
- UI shell (connections, key list, value viewer, console) with mock data and design tokens.
- GPUI window scaffold; CI release workflow for dmg, exe and Linux tar.gz.
