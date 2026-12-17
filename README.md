<p align="center">
  <b>Redis Manager</b> — a fast, native desktop Redis client with a tabbed workspace, key tree, value editor and console.
</p>

<p align="center">
  <a href="https://github.com/vinhduy11/redis-manager/releases/latest"><b>Download</b></a>
  &nbsp;·&nbsp;
  <a href="#features">Features</a>
  &nbsp;·&nbsp;
  <a href="#keyboard">Keyboard</a>
  &nbsp;·&nbsp;
  <a href="#build-and-run">Build and run</a>
  &nbsp;·&nbsp;
  <a href="#security">Security</a>
</p>

> **Early version.** The builds are not code signed or notarized, so macOS may block the first launch:
> right-click the app, choose Open, confirm (or `xattr -dr com.apple.quarantine "/Applications/Redis Manager.app"`).
> The Windows `.exe` and the Linux `.tar.gz` have not been tested on a real machine yet, and the Windows build is not signed, so SmartScreen warns on the first launch (More info, Run anyway).
> Please test and [open an issue](https://github.com/vinhduy11/redis-manager/issues) when something breaks.

Redis Manager is a native desktop app written in Rust with [GPUI](https://www.gpui.rs) (the UI toolkit of the Zed editor): one process, no webview, no Node. It is modeled on [AnotherRedisDesktopManager](https://github.com/qishibo/AnotherRedisDesktopManager).

## Features

- **Connections**: many Redis servers as tabs; add with `+` (the app connects first and saves only if that works), remove with `✕`. URLs are saved in `~/.config/redis-manager/connections.txt` and passwords in the OS keychain. With nothing saved, the app uses `REDIS_URL` (default `redis://127.0.0.1:6379`).
- **Key tree**: keys are grouped into folders on `:` with a key count per folder, a colored type badge (string, hash, list, set, zset, stream), and a search box (plain text means "contains", glob characters are used as typed). Listing uses `SCAN`, never `KEYS`, and stops at 2000 keys.
- **Key page**: an inline TTL field (apply, reset), Refresh, Delete, Size and Copy; string and JSON keys open in a whole-value editor with Format JSON, Minify and Save (Cmd/Ctrl+S).
- **Pages** (tabs next to the key tabs): **Slow Query** (`SLOWLOG`), **Memory Analysis** (by type, by prefix, biggest keys), **Settings** (key delimiter, max keys per search) and **History** (write operations of the session).
- **Export / Import**: from the database menu, export the selected (or all loaded) keys to a JSON file in Downloads, import such a file (keys that already exist are kept), or run a text file of Redis commands. Streams and keys too big to export whole are skipped and counted.
- **Connection page**: with no key open, the first tab shows the server version, mode, role, memory, clients and ops per second.
- **JSON type**: RedisJSON keys (`json` badge) are shown as indented JSON and can be created and edited (the text is validated first). It needs a server with the RedisJSON module (Redis Stack); on a plain Redis the app says so.
- **Tabbed values**: open several keys at once. Each read is bounded (200 items), so a huge key cannot freeze the app. An inspector shows type, TTL and item count.
- **Select many keys**: Cmd/Ctrl+click toggles a key or a folder, Shift+click selects a range, Cmd/Ctrl+A selects all; the bar above the tree deletes them after a second click.
- **Edit**: click a row or press **Add / edit** to set a string, `HSET`, `RPUSH`, `SADD`, `ZADD` or `XADD`; **Rename**, **TTL** (empty = no expiry) and **Delete** (asks to confirm, uses `UNLINK`).
- **Right-click menus**: on a connection (Reload, Edit connection, Remove), on a database (Reload, Open) and on a key in the tree or a key tab (Reload, Edit / add value, Rename, Set TTL, Delete with confirmation). Cmd/Ctrl+R reloads the current database.
- **New key**: the `+ Key` button creates a key of any type, e.g. `string mykey hello`, `hash h field value`, `zset z member 1.5`; it refuses a key that already exists.
- **Console**: light strip with an inline prompt, ↑/↓ history, Clear, Hide (Cmd/Ctrl+J) and a drag handle to resize it; replies are colored.
- **Console (commands)**: run any Redis command with quoting (`SET k "a b"`). `KEYS`, `FLUSHDB` and `FLUSHALL` are refused.
- **Databases**: a select at the top of the key list shows the current database and its key count; open it to switch (each database is listed with its count).
- **Light theme** with a violet-blue accent and a console strip (mockup: [`docs/artifact/2026-12-17-ui-redesign.html`](docs/artifact/2026-12-17-ui-redesign.html)).

## Security

- **Passwords are never written to a file.** `connections.txt` keeps each URL without its password; the password is stored in the OS keychain (macOS Keychain, Windows Credential Manager, Linux keyutils). If the keychain is unavailable, the connection works for the session and is not saved. On Linux the store is the kernel keyring, which is cleared on reboot, so you re-enter passwords after a restart. A file from an earlier version with raw passwords is migrated on the next launch. The tab label hides credentials too. Use a Redis ACL user limited to what you need.
- The console and the editor send real writes to the connected server. Refused: `KEYS`, `FLUSHDB`, `FLUSHALL`, `AUTH`, `HELLO`, `SELECT`, `CLIENT`, `XREAD*`, scripting (`EVAL*`, `FCALL*`, `SCRIPT`, `FUNCTION`), admin (`CONFIG`, `DEBUG`, `SHUTDOWN`, `ACL`, `MIGRATE`, `REPLICAOF`) and blocking or pub/sub commands (`B*POP`, `*SUBSCRIBE`, `MONITOR`).
- Reads are bounded: 64 KB of a string, 200 items of a collection, 2000 keys per search, console output of 200 lines. Values that cannot be edited without loss (over 64 KB, binary, a hash field with a space, stream entries) are not editable in the UI. **Rename** never overwrites (`RENAMENX`) and TTL `0` is refused because it would delete the key.
- Nothing is sent anywhere except to the Redis servers you add.

## Keyboard

| Key | Action |
| --- | --- |
| Enter | Run the search, the console command, or apply the open prompt |
| Esc | Cancel the prompt and the delete confirmation |
| Mouse click, drag, double click | Place the caret, select, select a word (triple click: all) |
| Cmd or Ctrl+A / C / X / V | Select all / copy / cut / paste in the focused field (Shift + arrows, Home, End select part of it) |

## Build and run

Requirements: Rust 1.94 or newer. On macOS the full Xcode (not only the command line tools) must be installed and selected, because GPUI compiles Metal shaders: `xcrun --find metal` must resolve. `gpui` is pinned to 0.2.x because 0.3.0 needs a newer Rust than 1.94.

```bash
cargo run                       # run the app against REDIS_URL
cargo test                      # unit tests, no network
cargo test -- --ignored         # read-only checks against REDIS_URL (default 127.0.0.1:6379)
cargo build --release           # target/release/redis-manager
```

## Linux runtime

The `.tar.gz` holds one binary. On a minimal Ubuntu it needs `libxcb1`, `libxkbcommon0` and `libxkbcommon-x11-0` (checked with `ldd` on Ubuntu 22.04: with those three installed the binary loads and only stops for lack of a display), and a Vulkan driver (`libvulkan1` plus the GPU's ICD) for rendering. Running it on a real Linux desktop has not been tested.

## Releases

Push a tag `vX.Y.Z`. GitHub Actions builds a DMG for macOS (Apple Silicon and Intel), an `.exe` for Windows and a `.tar.gz` for Linux, and publishes the GitHub Release (`.github/workflows/release.yml`). Pull requests build all four targets without publishing. What changed in each version: [`CHANGELOG.md`](CHANGELOG.md).

## Project structure

```
├── Cargo.toml, Cargo.lock       # one binary crate, gpui 0.2 and redis 0.27
├── src/
│   ├── main.rs                  # window, state, key handling and all GPUI views
│   ├── redis_client.rs          # read-only access: SCAN, TYPE, bounded per-type reads (integration tests are #[ignore])
│   ├── commands.rs              # console tokenizer, blocked commands, key-action commands, reply formatting
│   ├── connections.rs           # saved connection URLs (no passwords), keychain, tab labels
│   ├── memory.rs                # memory analysis: MEMORY USAGE, grouping by type and prefix
│   ├── transfer.rs              # export / import of keys (JSON) and command files
│   ├── settings.rs              # key delimiter and max keys, saved as settings.txt
│   ├── text_edit.rs             # caret editing of the text fields
│   ├── key_tree.rs              # groups keys by ":" into a folder tree
│   └── theme.rs                 # color tokens and type colors
├── vendor/xattr/                # xattr 0.2.3 with a Linux fix (libc dropped ENOATTR); see [patch.crates-io] in Cargo.toml
├── packaging/icon/              # app icon: icon.svg (source), build_icons.sh, generated icon.png, AppIcon.icns, icon.ico
├── build.rs                     # embeds icon.ico into the Windows .exe
├── design-system/               # generated UI/UX design system (MASTER.md)
├── .github/workflows/           # release.yml: build on PRs, DMG, exe and tar.gz on tag v*
├── docs/                        # claude/ (reference files), changelog/ (dated reports), artifact/ (UI mockups)
└── CHANGELOG.md, LICENSE, CLAUDE.md
```

## Design notes

The design lives in [`docs/claude/`](docs/claude/): [architecture](docs/claude/architect.md), [commands](docs/claude/commands.md) and [safety](docs/claude/safety.md). The three UI layouts that were compared are in [`docs/artifact/`](docs/artifact/2026-12-16-ui-variants.html).

## License

[MIT](LICENSE).

<sub>Not affiliated with Redis Ltd. Redis is a trademark of its owner.</sub>
