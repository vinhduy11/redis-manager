# Safety

- Local dev Redis is the shared lab-infra one (`127.0.0.1:6379`). Before any test or run that opens a connection, print the target and get the user's go (global test-environment rule). Only read-only tests are approved; the write paths (console, Add / Rename / TTL / Delete) have not been exercised against a live server.
- `KEYS`, `FLUSHDB` and `FLUSHALL` are refused by `commands::blocked`. Delete uses `UNLINK` after a second click.
- Connection URLs may contain passwords and are stored in plain text in the user's config folder; never log them and never commit one (`.env` is gitignored, `.env.example` is blank).
