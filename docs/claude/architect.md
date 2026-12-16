# Architecture

- `src/main.rs`: one `Root` entity holds all state (connections, keys, per-key details, open tabs, prompt, console, focus). GPUI has no text input here, so `Root::on_key` routes keystrokes to the focused string (`Focus::Search | Console | Prompt`) and the `field()` helper draws it. Views are methods on `Root` that build elements and attach `cx.listener` handlers.
- Redis calls are blocking and run on the UI thread (marked `ponytail:`). Every read is bounded: `scan` stops at 2000 keys, `key_info` reads at most 200 items.
- `redis_client.rs`: connect, `scan`, pipelined `kinds`, per-type `key_info`. No writes here.
- `commands.rs`: pure and tested. Tokenizer, `blocked` list, `action_args` (builds the write command for Add / Rename / TTL from the prompt text), `format_value`, `exec` (the only place that sends arbitrary commands).
- `connections.rs`: saved URLs in `~/.config/redis-manager/connections.txt`; `label()` strips credentials.
- `key_tree.rs`: `build` groups keys by `:`; `flatten` returns the visible rows for the expanded folders.
- Design tokens come from `design-system/redis-manager/MASTER.md` and live in `theme.rs`.
