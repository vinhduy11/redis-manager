# Safety

- Local dev Redis is the shared lab-infra one (`127.0.0.1:6379`). Before any test or run that opens a connection, print the target and get the user's go (global test-environment rule). The read-only tests are approved by default; the write test needs the user's go in that session.
- `KEYS`, `FLUSHDB` and `FLUSHALL` are refused by `commands::blocked`. Delete uses `UNLINK` after a second click.
- Connection passwords never go to a file: `connections.rs` strips them from `connections.txt` and keeps them in the OS keychain (`keyring`). `save` fails rather than write a password. Never log a URL with credentials; `.env` is gitignored and `.env.example` is blank.
- `commands::blocked` also covers scripting, admin and blocking commands; `is_read` decides whether a console command needs a key rescan.
- The user allowed creating test data in the lab Redis for this session. The live write test (`write_paths_roundtrip_on_live_redis`) only touches `redismgr:test:<pid>:*`, sets a TTL on every key and removes its own keys.
