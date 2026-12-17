//! Console tokenizer, key-action command builders and reply formatting (pure, unit-tested).
use redis::{Connection, Value};

/// Split a console line into args; supports "double" (with `\` escapes) and 'single' quotes.
pub fn tokenize(line: &str) -> Result<Vec<String>, String> {
    let (mut out, mut cur, mut has) = (Vec::new(), String::new(), false);
    let mut chars = line.chars();
    while let Some(c) = chars.next() {
        match c {
            '"' | '\'' => {
                has = true;
                loop {
                    match chars.next() {
                        None => return Err("unterminated quote".into()),
                        Some(q) if q == c => break,
                        Some('\\') if c == '"' => match chars.next() {
                            Some('n') => cur.push('\n'),
                            Some(e) => cur.push(e),
                            None => return Err("unterminated quote".into()),
                        },
                        Some(ch) => cur.push(ch),
                    }
                }
            }
            c if c.is_whitespace() => {
                if has || !cur.is_empty() {
                    out.push(std::mem::take(&mut cur));
                    has = false;
                }
            }
            c => cur.push(c),
        }
    }
    if has || !cur.is_empty() {
        out.push(cur);
    }
    Ok(out)
}

/// Commands refused on the shared Redis: KEYS blocks the server, FLUSH* wipes it, scripts and
/// admin commands can do either behind our back, blocking and pub/sub commands would hang the UI thread.
pub fn blocked(cmd: &str) -> bool {
    matches!(
        cmd.to_ascii_uppercase().as_str(),
        "KEYS" | "FLUSHDB" | "FLUSHALL" | "EVAL" | "EVALSHA" | "EVAL_RO" | "EVALSHA_RO" | "FCALL" | "FCALL_RO"
            | "SCRIPT" | "FUNCTION" | "DEBUG" | "SHUTDOWN" | "CONFIG" | "ACL" | "MIGRATE" | "REPLICAOF"
            | "SLAVEOF" | "MONITOR" | "SUBSCRIBE" | "PSUBSCRIBE" | "SSUBSCRIBE" | "BLPOP" | "BRPOP"
            | "BLMOVE" | "BRPOPLPUSH" | "BZPOPMIN" | "BZPOPMAX" | "BLMPOP" | "BZMPOP" | "WAIT" | "WAITAOF"
            | "SAVE" | "SYNC" | "PSYNC" | "XREAD" | "XREADGROUP" | "CLIENT" | "MODULE" | "FAILOVER" | "CLUSTER"
            | "SWAPDB" | "BGREWRITEAOF" | "AUTH" | "HELLO" | "SELECT" | "MULTI" | "WATCH" | "RESET" | "SORT"
            | "SORT_RO" | "SUNION" | "SINTER" | "SDIFF" | "ZUNION" | "ZINTER" | "ZDIFF" | "SUNIONSTORE" | "SINTERSTORE" | "SDIFFSTORE"
    )
}

/// Read-only commands: after these the key list does not need a rescan.
pub fn is_read(cmd: &str) -> bool {
    const READ: &[&str] = &[
        "GET", "MGET", "GETRANGE", "STRLEN", "EXISTS", "TYPE", "TTL", "PTTL", "HGET", "HMGET", "HGETALL",
        "HKEYS", "HVALS", "HLEN", "HEXISTS", "HSCAN", "LRANGE", "LLEN", "LINDEX", "SMEMBERS", "SCARD",
        "SISMEMBER", "SSCAN", "ZRANGE", "ZRANGEBYSCORE", "ZREVRANGE", "ZSCORE", "ZRANK", "ZCARD", "ZCOUNT",
        "ZSCAN", "XRANGE", "XREVRANGE", "XLEN", "XINFO", "SCAN", "DBSIZE", "PING", "INFO", "ECHO", "TIME",
        "OBJECT", "MEMORY", "COMMAND", "RANDOMKEY",
    ];
    READ.contains(&cmd.to_ascii_uppercase().as_str())
}

#[derive(Clone, Copy, PartialEq, Debug)]
pub enum Action {
    Add,
    Rename,
    Ttl,
}

fn v(a: &[&str]) -> Vec<String> {
    a.iter().map(|s| s.to_string()).collect()
}

/// Command for a key action; `input` is what the user typed in the prompt.
pub fn action_args(action: Action, kind: &str, key: &str, input: &str) -> Result<Vec<String>, String> {
    let raw = input;
    let input = input.trim();
    if input.is_empty() && action != Action::Ttl {
        return Err("input is empty".into());
    }
    match action {
        Action::Rename => Ok(v(&["RENAMENX", key, input])),
        Action::Ttl => match input {
            "" | "-1" => Ok(v(&["PERSIST", key])),
            n if n.parse::<u64>().is_ok_and(|s| s > 0) => Ok(v(&["EXPIRE", key, n])),
            _ => Err("TTL must be a positive number of seconds, or empty/-1 for no expiry".into()),
        },
        Action::Add => match kind {
            "string" => Ok(v(&["SET", key, raw, "KEEPTTL"])),
            "list" => Ok(v(&["RPUSH", key, input])),
            "set" => Ok(v(&["SADD", key, input])),
            "json" => Ok(v(&["JSON.SET", key, "$", &compact_json(raw)?])),
            "hash" | "stream" => {
                // the value keeps its own spaces: only the separator after the field is dropped
                let (f, val) = raw.trim_start().split_once(char::is_whitespace).ok_or("use: field value")?;
                Ok(if kind == "hash" { v(&["HSET", key, f, val]) } else { v(&["XADD", key, "*", f, val]) })
            }
            "zset" => {
                let (m, score) = input.rsplit_once(char::is_whitespace).ok_or("use: member score")?;
                score.trim().parse::<f64>().map_err(|_| "score must be a number")?;
                Ok(v(&["ZADD", key, score.trim(), m.trim()]))
            }
            k => Err(format!("cannot add to type {k}")),
        },
    }
}

/// TTL typed in a form: empty or `-1` = no expiry (`None`), otherwise a positive number of seconds.
pub fn parse_ttl(input: &str) -> Result<Option<u64>, String> {
    let t = input.trim();
    if t.is_empty() || t == "-1" {
        return Ok(None);
    }
    match t.parse::<u64>() {
        Ok(n) if n > 0 => Ok(Some(n)),
        _ => Err("TTL: seconds greater than 0, or -1 (or empty) for no expiry".into()),
    }
}

/// Keeps only the digits of `text` (a number input: typed or pasted).
pub fn digits_only(text: &str) -> String {
    text.chars().filter(char::is_ascii_digit).collect()
}

/// `xxd`-style dump (offset, 16 hex bytes, text) of the UTF-8 bytes of `text`.
pub fn hex_dump(text: &str) -> String {
    text.as_bytes()
        .chunks(16)
        .enumerate()
        .map(|(i, c)| {
            let hex: Vec<String> = c.iter().map(|b| format!("{b:02x}")).collect();
            let asc: String = c.iter().map(|&b| if (0x20..0x7f).contains(&b) { b as char } else { '.' }).collect();
            format!("{:08x}  {:<47}  {asc}", i * 16, hex.join(" "))
        })
        .collect::<Vec<_>>()
        .join("\n")
}

/// What a TTL input accepts when typing or pasting: digits and a `-` (only `-1` is valid, but the
/// message tells the user so instead of the key being silently ignored).
pub fn ttl_chars(text: &str) -> String {
    text.chars().filter(|c| c.is_ascii_digit() || *c == '-').collect()
}

pub const KEY_TYPES: [&str; 7] = ["string", "hash", "list", "set", "zset", "stream", "json"];

/// What the two value inputs of the New key form mean for a type: (label of `a`, label of `b` if used).
pub fn key_form_labels(kind: &str) -> (&'static str, Option<&'static str>) {
    match kind {
        "string" => ("Value", None),
        "hash" | "stream" => ("Field", Some("Value")),
        "list" => ("Item", None),
        "set" => ("Member", None),
        "zset" => ("Member", Some("Score")),
        "json" => ("JSON", None),
        _ => ("Value", None),
    }
}

/// Validates JSON text and returns it compact (what `JSON.SET` receives).
pub fn compact_json(text: &str) -> Result<String, String> {
    serde_json::from_str::<serde_json::Value>(text.trim())
        .map(|v| v.to_string())
        .map_err(|e| format!("not valid JSON: {e}"))
}

/// Indented JSON for display; text that is not JSON is returned unchanged.
pub fn pretty_json(text: &str) -> String {
    serde_json::from_str::<serde_json::Value>(text)
        .and_then(|v| serde_json::to_string_pretty(&v))
        .unwrap_or_else(|_| text.to_string())
}

/// Command that creates a key of `kind` from the New key form (`a`, `b` = the value inputs).
pub fn new_key_command(kind: &str, key: &str, a: &str, b: &str) -> Result<Vec<String>, String> {
    if key.trim().is_empty() {
        return Err("enter a key name".into());
    }
    let (la, lb) = key_form_labels(kind);
    if a.is_empty() {
        return Err(format!("enter the {}", la.to_lowercase()));
    }
    if lb.is_some() && b.is_empty() {
        return Err(format!("enter the {}", lb.unwrap().to_lowercase()));
    }
    let key = key.trim();
    Ok(match kind {
        "string" => v(&["SET", key, a]),
        "hash" => v(&["HSET", key, a, b]),
        "list" => v(&["RPUSH", key, a]),
        "set" => v(&["SADD", key, a]),
        "zset" => {
            b.trim().parse::<f64>().map_err(|_| "score must be a number")?;
            v(&["ZADD", key, b.trim(), a])
        }
        "stream" => v(&["XADD", key, "*", a, b]),
        "json" => v(&["JSON.SET", key, "$", &compact_json(a)?]),
        k => return Err(format!("unknown type {k}")),
    })
}

pub fn format_value(val: &Value, depth: usize) -> String {
    match val {
        Value::Nil => "(nil)".into(),
        Value::Int(i) => format!("(integer) {i}"),
        Value::BulkString(b) => format!("\"{}\"", String::from_utf8_lossy(b)),
        Value::SimpleString(s) => s.clone(),
        Value::Okay => "OK".into(),
        Value::Array(a) | Value::Set(a) => {
            if a.is_empty() {
                return "(empty)".into();
            }
            let pad = "  ".repeat(depth);
            a.iter()
                .enumerate()
                .map(|(i, x)| format!("{pad}{}) {}", i + 1, format_value(x, depth + 1)))
                .collect::<Vec<_>>()
                .join("\n")
        }
        other => format!("{other:?}"),
    }
}

const MAX_REPLY_ITEMS: i64 = 5000;

/// True when `LIMIT offset count` (count = 2nd value) or `COUNT n` (1st value) follows `word`
/// with a count between 0 and `MAX_REPLY_ITEMS`.
fn limit_ok(args: &[String], word: &str) -> bool {
    let Some(i) = args.iter().position(|a| a.eq_ignore_ascii_case(word)) else { return false };
    let at = if word.eq_ignore_ascii_case("LIMIT") { i + 2 } else { i + 1 };
    args.get(at).and_then(|n| n.parse::<i64>().ok()).is_some_and(|n| (0..=MAX_REPLY_ITEMS).contains(&n))
}

/// Refuses whole-collection reads of a huge key (the reply would be read on the UI thread).
fn too_big(con: &mut Connection, args: &[String]) -> Option<String> {
    let key = args.get(1)?;
    let len_cmd = match args[0].to_ascii_uppercase().as_str() {
        "HGETALL" | "HKEYS" | "HVALS" => "HLEN",
        "SMEMBERS" => "SCARD",
        "SCAN" | "SSCAN" | "HSCAN" | "ZSCAN" => {
            return (!limit_ok(args, "COUNT") && args.iter().any(|a| a.eq_ignore_ascii_case("COUNT")))
                .then(|| format!("(refused) COUNT must be between 0 and {MAX_REPLY_ITEMS}"));
        }
        "SRANDMEMBER" | "HRANDFIELD" => {
            let n: i64 = args.get(2)?.parse().ok()?;
            return (n.abs() > MAX_REPLY_ITEMS).then(|| format!("(refused) count must be at most {MAX_REPLY_ITEMS}"));
        }
        "ZRANGE" | "ZREVRANGE" | "ZRANGEBYSCORE" | "ZREVRANGEBYSCORE" | "ZRANGEBYLEX" => {
            if limit_ok(args, "LIMIT") {
                return None;
            }
            "ZCARD"
        }
        "XRANGE" | "XREVRANGE" => {
            if limit_ok(args, "COUNT") {
                return None;
            }
            "XLEN"
        }
        "LRANGE" => {
            let (a, b) = (args.get(2)?.parse::<i64>().ok()?, args.get(3)?.parse::<i64>().ok()?);
            if a >= 0 && b >= 0 && b - a < MAX_REPLY_ITEMS {
                return None;
            }
            "LLEN"
        }
        _ => return None,
    };
    let n: i64 = redis::cmd(len_cmd).arg(key).query(con).ok()?;
    (n > MAX_REPLY_ITEMS).then(|| {
        format!("(refused) {key} has {n} items; use HSCAN / SSCAN, or LRANGE with a small range (max {MAX_REPLY_ITEMS})")
    })
}

/// Run one command and return printable output (server errors included).
pub fn exec(con: &mut Connection, args: &[String]) -> String {
    let Some(name) = args.first() else { return String::new() };
    if blocked(name) {
        return format!("(blocked) {} is not allowed from this app", name.to_ascii_uppercase());
    }
    if let Some(msg) = too_big(con, args) {
        return msg;
    }
    let mut c = redis::cmd(name);
    c.arg(&args[1..]);
    match c.query::<Value>(con) {
        Ok(val) => format_value(&val, 0),
        Err(e) if name.to_ascii_uppercase().starts_with("JSON.") && e.to_string().contains("unknown command") => {
            "(error) the RedisJSON module is not available on this server (use Redis Stack or load the module)".into()
        }
        Err(e) => format!("(error) {e}"),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn tokenize_handles_quotes() {
        assert_eq!(tokenize(r#"SET k "a b" 'c d'"#).unwrap(), ["SET", "k", "a b", "c d"]);
        assert_eq!(tokenize(r#"SET k """#).unwrap(), ["SET", "k", ""]);
        assert!(tokenize("SET \"x").is_err());
    }

    #[test]
    fn dangerous_commands_are_blocked() {
        assert!(blocked("flushall") && blocked("KEYS") && blocked("eval") && blocked("Blpop") && !blocked("GET"));
        assert!(is_read("get") && !is_read("SET") && !is_read("DEL"));
    }

    #[test]
    fn action_commands() {
        use Action::*;
        assert_eq!(action_args(Add, "hash", "k", "f some value").unwrap(), ["HSET", "k", "f", "some value"]);
        assert_eq!(action_args(Add, "zset", "k", "john smith 4.5").unwrap(), ["ZADD", "k", "4.5", "john smith"]);
        assert_eq!(action_args(Add, "string", "k", "x").unwrap(), ["SET", "k", "x", "KEEPTTL"]);
        assert_eq!(action_args(Add, "string", "k", " x ").unwrap()[2], " x ", "string values keep their spaces");
        assert_eq!(action_args(Add, "hash", "k", "f  x y ").unwrap(), ["HSET", "k", "f", " x y "]);
        assert!(blocked("MULTI") && blocked("sort"));
        assert!(blocked("AUTH") && blocked("select") && blocked("XREAD"));
        assert_eq!(action_args(Ttl, "string", "k", "60").unwrap(), ["EXPIRE", "k", "60"]);
        assert_eq!(action_args(Ttl, "string", "k", "").unwrap(), ["PERSIST", "k"]);
        assert!(action_args(Ttl, "string", "k", "abc").is_err());
        assert!(action_args(Ttl, "string", "k", "0").is_err(), "EXPIRE 0 would delete the key");
        assert_eq!(action_args(Rename, "string", "k", "n").unwrap(), ["RENAMENX", "k", "n"]);
        assert!(action_args(Add, "zset", "k", "m notnum").is_err());
        assert!(action_args(Rename, "string", "k", "").is_err());
    }

    #[test]
    fn json_keys() {
        assert_eq!(new_key_command("json", "j", r#" { "a" : [1, 2] } "#, "").unwrap(), ["JSON.SET", "j", "$", r#"{"a":[1,2]}"#]);
        assert!(new_key_command("json", "j", "{oops", "").is_err());
        assert_eq!(action_args(Action::Add, "json", "j", r#"{"a": 1}"#).unwrap(), ["JSON.SET", "j", "$", r#"{"a":1}"#]);
        assert!(action_args(Action::Add, "json", "j", "nope").is_err());
        assert_eq!(compact_json("[1, 2]").unwrap(), "[1,2]");
        assert!(pretty_json(r#"{"a":[1,2]}"#).contains("\n  \"a\": ["));
        assert_eq!(pretty_json("not json"), "not json");
    }

    #[test]
    fn hex_dump_and_digits() {
        assert_eq!(digits_only("1a2-3"), "123");
        assert_eq!(hex_dump("Hi!"), "00000000  48 69 21                                         Hi!");
        assert_eq!(hex_dump("").len(), 0);
        assert_eq!(hex_dump(&"x".repeat(17)).lines().count(), 2);
    }

    #[test]
    fn ttl_inputs_keep_digits_and_minus() {
        assert_eq!(ttl_chars("12a3 -4.5"), "123-45");
        assert_eq!(ttl_chars("abc"), "");
        assert_eq!(ttl_chars("-1"), "-1");
    }

    #[test]
    fn ttl_input() {
        assert_eq!(parse_ttl("").unwrap(), None);
        assert_eq!(parse_ttl("-1").unwrap(), None, "-1 means no expiry, like Redis TTL");
        assert!(parse_ttl("-2").is_err() && parse_ttl("1-").is_err() && parse_ttl("--1").is_err());
        assert_eq!(parse_ttl(" 60 ").unwrap(), Some(60));
        assert!(parse_ttl("0").is_err() && parse_ttl("-5").is_err() && parse_ttl("1h").is_err());
    }

    #[test]
    fn new_key_commands() {
        assert_eq!(new_key_command("string", "k", "hello world", "").unwrap(), ["SET", "k", "hello world"]);
        assert_eq!(new_key_command("hash", " h ", "f", "v v").unwrap(), ["HSET", "h", "f", "v v"]);
        assert_eq!(new_key_command("zset", "z", "alice smith", "4.5").unwrap(), ["ZADD", "z", "4.5", "alice smith"]);
        assert_eq!(new_key_command("stream", "x", "f", "v").unwrap(), ["XADD", "x", "*", "f", "v"]);
        assert_eq!(new_key_command("list", "l", "i", "").unwrap(), ["RPUSH", "l", "i"]);
        assert_eq!(new_key_command("set", "s", "m", "").unwrap(), ["SADD", "s", "m"]);
        assert!(new_key_command("zset", "z", "alice", "high").is_err());
        assert!(new_key_command("hash", "h", "f", "").is_err(), "hash needs a value");
        assert!(new_key_command("string", "", "v", "").is_err(), "key name is required");
        assert!(new_key_command("string", "k", "", "").is_err());
        assert!(new_key_command("blob", "k", "v", "").is_err());
    }

    #[test]
    fn limit_must_be_a_small_number() {
        let a = |s: &str| tokenize(s).unwrap();
        assert!(limit_ok(&a("ZRANGEBYSCORE k -inf +inf LIMIT 0 100"), "LIMIT"));
        assert!(!limit_ok(&a("ZRANGEBYSCORE k -inf +inf LIMIT 0 -1"), "LIMIT"));
        assert!(!limit_ok(&a("XRANGE k - + COUNT 99999999"), "COUNT"));
        assert!(limit_ok(&a("XRANGE k - + COUNT 10"), "COUNT"));
        assert!(!limit_ok(&a("XRANGE k - +"), "COUNT"));
        assert!(blocked("sunion") && blocked("SINTER"));
    }

    #[test]
    fn formats_replies() {
        let a = Value::Array(vec![Value::Int(1), Value::BulkString(b"x".to_vec())]);
        assert_eq!(format_value(&a, 0), "1) (integer) 1\n2) \"x\"");
        assert_eq!(format_value(&Value::Nil, 0), "(nil)");
    }
}
