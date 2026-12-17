//! Read-only Redis access. Every read is bounded (SCAN/LIMIT) so a huge key cannot freeze the UI.
use redis::{cmd, Connection};
use std::time::Duration;

pub const MAX_KEYS: usize = 2000;
const MAX_ITEMS: usize = 200;
/// SCAN round trips (500 keys each) before giving up on a selective pattern.
const MAX_SCAN_ROUNDS: usize = 200;
pub const MAX_BYTES: usize = 64 * 1024;

pub struct KeyInfo {
    pub kind: String,
    /// Seconds, `None` = no expiry.
    pub ttl: Option<i64>,
    pub rows: Vec<(String, String)>,
    /// Real size (HLEN, SCARD, LLEN, ZCARD, XLEN, STRLEN); `rows` is capped.
    pub total: i64,
}

pub fn url() -> String {
    std::env::var("REDIS_URL").unwrap_or_else(|_| "redis://127.0.0.1:6379".into())
}

pub fn connect(url: &str) -> redis::RedisResult<Connection> {
    let con = redis::Client::open(url)?.get_connection_with_timeout(Duration::from_secs(2))?;
    con.set_read_timeout(Some(Duration::from_secs(5)))?;
    Ok(con)
}

const MAX_CELL: usize = 2048;
/// RedisJSON documents bigger than this (MEMORY USAGE) are not fetched.
const MAX_JSON_BYTES: i64 = 256 * 1024;
pub const CLIPPED: &str = "… (clipped)";

/// Shortens one displayed cell so 200 huge values cannot freeze the UI.
fn clip(mut v: String) -> String {
    if v.len() > MAX_CELL {
        let mut end = MAX_CELL;
        while !v.is_char_boundary(end) {
            end -= 1;
        }
        v.truncate(end);
        v.push_str(CLIPPED);
    }
    v
}

fn s(b: Vec<u8>) -> String {
    String::from_utf8_lossy(&b).into_owned()
}

/// Up to `MAX_KEYS` keys matching `pattern`, using SCAN (never KEYS). `true` = partial (a cap was hit).
pub fn scan(con: &mut Connection, pattern: &str) -> redis::RedisResult<(Vec<String>, bool)> {
    let (mut cursor, mut out) = (0u64, Vec::new());
    for _ in 0..MAX_SCAN_ROUNDS {
        let (next, batch): (u64, Vec<Vec<u8>>) =
            cmd("SCAN").arg(cursor).arg("MATCH").arg(pattern).arg("COUNT").arg(500).query(con)?;
        out.extend(batch.into_iter().map(s));
        cursor = next;
        if cursor == 0 {
            break;
        }
        if out.len() >= MAX_KEYS {
            break;
        }
    }
    let mut seen = std::collections::HashSet::new();
    out.retain(|k| seen.insert(k.clone())); // SCAN may return a key twice
    let partial = cursor != 0 || out.len() > MAX_KEYS;
    out.truncate(MAX_KEYS);
    Ok((out, partial))
}

/// `(db index, key count)` from `INFO keyspace` text (`db0:keys=3,expires=0,avg_ttl=0`).
pub fn parse_keyspace(info: &str) -> Vec<(u32, usize)> {
    info.lines()
        .filter_map(|l| {
            let (db, rest) = l.trim().strip_prefix("db")?.split_once(':')?;
            let keys = rest.split(',').find_map(|kv| kv.strip_prefix("keys="))?;
            Some((db.parse().ok()?, keys.parse().ok()?))
        })
        .collect()
}

/// Every database of the server with its key count (empty ones count 0). The number of databases comes
/// from `CONFIG GET databases`; when that is not allowed, it is the highest used index + 1 (at least 1).
pub fn databases(con: &mut Connection) -> redis::RedisResult<Vec<(u32, usize)>> {
    let info: String = cmd("INFO").arg("keyspace").query(con)?;
    let used = parse_keyspace(&info);
    let total = cmd("CONFIG")
        .arg("GET")
        .arg("databases")
        .query::<Vec<String>>(con)
        .ok()
        .and_then(|v| v.get(1).and_then(|n| n.parse::<u32>().ok()))
        .unwrap_or_else(|| used.iter().map(|d| d.0 + 1).max().unwrap_or(1));
    Ok((0..total).map(|i| (i, used.iter().find(|d| d.0 == i).map_or(0, |d| d.1))).collect())
}

/// The database a URL selects (`redis://host/3` → 3, default 0).
pub fn url_db(url: &str) -> u32 {
    use redis::IntoConnectionInfo;
    url.into_connection_info().map_or(0, |i| i.redis.db.max(0) as u32)
}

/// TYPE for each key in one pipelined round trip per chunk.
pub fn kinds(con: &mut Connection, keys: &[String]) -> redis::RedisResult<Vec<String>> {
    let mut out = Vec::with_capacity(keys.len());
    for chunk in keys.chunks(500) {
        let mut p = redis::pipe();
        for k in chunk {
            p.cmd("TYPE").arg(k);
        }
        out.extend(p.query::<Vec<String>>(con)?);
    }
    Ok(out)
}

pub fn key_info(con: &mut Connection, key: &str) -> redis::RedisResult<KeyInfo> {
    let kind: String = cmd("TYPE").arg(key).query(con)?;
    let kind = if kind == "ReJSON-RL" { "json".to_string() } else { kind };
    let ttl: i64 = cmd("TTL").arg(key).query(con)?;
    let n = MAX_ITEMS as i64 - 1;
    let pairs = |flat: Vec<Vec<u8>>| -> Vec<(String, String)> {
        flat.chunks(2).map(|c| (s(c[0].clone()), c.get(1).cloned().map(s).unwrap_or_default())).collect()
    };
    let rows = match kind.as_str() {
        "string" => {
            let v: Vec<u8> = cmd("GETRANGE").arg(key).arg(0).arg(MAX_BYTES - 1).query(con)?;
            vec![("value".into(), s(v))]
        }
        "hash" => {
            let (_, flat): (u64, Vec<Vec<u8>>) =
                cmd("HSCAN").arg(key).arg(0).arg("COUNT").arg(MAX_ITEMS).query(con)?;
            pairs(flat)
        }
        "list" => {
            let v: Vec<Vec<u8>> = cmd("LRANGE").arg(key).arg(0).arg(n).query(con)?;
            v.into_iter().enumerate().map(|(i, x)| (i.to_string(), s(x))).collect()
        }
        "set" => {
            let (_, v): (u64, Vec<Vec<u8>>) =
                cmd("SSCAN").arg(key).arg(0).arg("COUNT").arg(MAX_ITEMS).query(con)?;
            v.into_iter().map(|x| (s(x), String::new())).collect()
        }
        "zset" => {
            let flat: Vec<Vec<u8>> =
                cmd("ZRANGE").arg(key).arg(0).arg(n).arg("WITHSCORES").query(con)?;
            pairs(flat)
        }
        "json" => {
            let size: i64 = cmd("MEMORY").arg("USAGE").arg(key).query(con).unwrap_or(0);
            if size > MAX_JSON_BYTES {
                vec![("value".into(), format!("(too large to display: {size} bytes)"))]
            } else {
                let text: String = cmd("JSON.GET").arg(key).query(con)?;
                vec![("$".into(), crate::commands::pretty_json(&text))]
            }
        }
        "stream" => {
            let v: Vec<(String, Vec<Vec<u8>>)> =
                cmd("XRANGE").arg(key).arg("-").arg("+").arg("COUNT").arg(MAX_ITEMS).query(con)?;
            v.into_iter()
                .map(|(id, f)| (id, pairs(f).into_iter().map(|(a, b)| format!("{a}={b}")).collect::<Vec<_>>().join(" ")))
                .collect()
        }
        _ => vec![],
    };
    let len_cmd = match kind.as_str() {
        "string" => Some("STRLEN"),
        "hash" => Some("HLEN"),
        "list" => Some("LLEN"),
        "set" => Some("SCARD"),
        "zset" => Some("ZCARD"),
        "stream" => Some("XLEN"),
        _ => None,
    };
    let total = match len_cmd {
        Some(c) => cmd(c).arg(key).query(con)?,
        None => 0,
    };
    let json = kind == "json";
    let total = if json {
        rows.first()
            .and_then(|r| serde_json::from_str::<serde_json::Value>(&r.1).ok())
            .map_or(0, |v| match v {
                serde_json::Value::Object(m) => m.len() as i64,
                serde_json::Value::Array(a) => a.len() as i64,
                _ => 1,
            })
    } else {
        total
    };
    let rows: Vec<(String, String)> = rows.into_iter().map(|(a, b)| if json { (a, b) } else { (clip(a), clip(b)) }).collect();
    Ok(KeyInfo { kind, ttl: (ttl >= 0).then_some(ttl), rows, total })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn keyspace_lines_are_parsed() {
        let info = "# Keyspace\r\ndb0:keys=12,expires=3,avg_ttl=0\r\ndb5:keys=1,expires=0,avg_ttl=0\r\n";
        assert_eq!(parse_keyspace(info), [(0, 12), (5, 1)]);
        assert!(parse_keyspace("# Keyspace\r\n").is_empty());
        assert_eq!(url_db("redis://h:6379/3"), 3);
        assert_eq!(url_db("redis://h:6379"), 0);
    }

    #[test]
    fn clip_shortens_on_a_char_boundary() {
        assert_eq!(clip("short".into()), "short");
        let long = "é".repeat(3000);
        let c = clip(long);
        assert!(c.ends_with(CLIPPED) && c.len() <= MAX_CELL + CLIPPED.len());
    }

    // Read-only against REDIS_URL (default 127.0.0.1:6379). Run: cargo test -- --ignored
    #[test]
    #[ignore]
    fn scan_and_inspect_every_key_without_error() {
        let mut con = connect(&url()).expect("connect");
        let (keys, _) = scan(&mut con, "*").expect("scan");
        for k in keys.iter().take(50) {
            key_info(&mut con, k).unwrap_or_else(|e| panic!("{k}: {e}"));
        }
    }

    #[test]
    #[ignore]
    fn databases_are_listed_with_counts() {
        let mut con = connect(&url()).unwrap();
        let dbs = databases(&mut con).unwrap();
        assert!(!dbs.is_empty() && dbs[0].0 == 0, "{dbs:?}");
        assert!(dbs.windows(2).all(|w| w[1].0 == w[0].0 + 1), "indexes are consecutive: {dbs:?}");
        eprintln!("databases: {dbs:?}");
    }

    #[test]
    #[ignore]
    fn missing_key_has_type_none() {
        let mut con = connect(&url()).unwrap();
        let i = key_info(&mut con, "redismgr:test:does-not-exist").unwrap();
        assert_eq!(i.kind, "none");
        assert!(i.rows.is_empty());
    }

    /// Writes only under `redismgr:test:<pid>:` with a TTL, and removes its own keys at the end.
    /// Needs the user's go (writes to the shared lab Redis). Run: cargo test -- --ignored
    #[test]
    #[ignore]
    fn write_paths_roundtrip_on_live_redis() {
        use crate::commands::{action_args, exec, Action};
        let mut con = connect(&url()).unwrap();
        let p = format!("redismgr:test:{}:", std::process::id());
        let k = |n: &str| format!("{p}{n}");
        let run = |con: &mut Connection, a: Vec<String>| exec(con, &a);
        let add = |con: &mut Connection, kind: &str, key: &str, input: &str| {
            let a = action_args(Action::Add, kind, key, input).unwrap();
            let out = run(con, a);
            assert!(!out.starts_with("(error)"), "{kind}: {out}");
            run(con, vec!["EXPIRE".into(), key.into(), "120".into()]);
        };
        add(&mut con, "string", &k("s"), "hello world");
        add(&mut con, "hash", &k("h"), "field one some value");
        add(&mut con, "list", &k("l"), "item");
        add(&mut con, "set", &k("set"), "member");
        add(&mut con, "zset", &k("z"), "alice smith 4.5");
        add(&mut con, "stream", &k("x"), "f v");

        for (n, kind, total) in [("s", "string", 11), ("h", "hash", 1), ("l", "list", 1), ("set", "set", 1), ("z", "zset", 1), ("x", "stream", 1)] {
            let i = key_info(&mut con, &k(n)).unwrap();
            assert_eq!((i.kind.as_str(), i.total), (kind, total), "{n}");
            assert!(i.ttl.is_some_and(|t| t > 0 && t <= 120), "{n} has TTL");
        }
        let h = key_info(&mut con, &k("h")).unwrap();
        assert_eq!(h.rows, [("field".to_string(), "one some value".to_string())]);
        let z = key_info(&mut con, &k("z")).unwrap();
        assert_eq!(z.rows[0].0, "alice smith");

        // TTL and persist
        run(&mut con, action_args(Action::Ttl, "string", &k("s"), "").unwrap());
        assert_eq!(key_info(&mut con, &k("s")).unwrap().ttl, None);
        run(&mut con, action_args(Action::Ttl, "string", &k("s"), "90").unwrap());
        assert!(key_info(&mut con, &k("s")).unwrap().ttl.is_some());

        // RENAMENX refuses to overwrite, then renames
        assert_eq!(run(&mut con, action_args(Action::Rename, "string", &k("s"), &k("h")).unwrap()), "(integer) 0");
        assert_eq!(run(&mut con, action_args(Action::Rename, "string", &k("s"), &k("s2")).unwrap()), "(integer) 1");
        assert_eq!(key_info(&mut con, &k("s")).unwrap().kind, "none");

        // big string is capped
        run(&mut con, vec!["SET".into(), k("big"), "x".repeat(100_000), "EX".into(), "120".into()]);
        let big = key_info(&mut con, &k("big")).unwrap();
        assert!(big.rows[0].1.ends_with(CLIPPED) && big.rows[0].1.len() <= MAX_CELL + CLIPPED.len());
        assert_eq!(big.total, 100_000);

        // SCAN finds only our keys with the pattern
        let (found, partial) = scan(&mut con, &format!("{p}*")).unwrap();
        assert!(!partial && found.len() == 7, "{found:?}");  // before the new-key part below

        // console path
        assert_eq!(run(&mut con, vec!["PING".into()]), "PONG");
        assert!(run(&mut con, vec!["FLUSHALL".into()]).starts_with("(blocked)"));
        assert!(run(&mut con, vec!["EVAL".into(), "return 1".into(), "0".into()]).starts_with("(blocked)"));
        assert!(run(&mut con, vec!["NOPE".into()]).starts_with("(error)"));
        assert_eq!(run(&mut con, vec!["HGET".into(), k("h"), "field".into()]), "\"one some value\"");

        // New key prompt: every type can be created, and an existing key is detected
        for (kind, a, b) in [("string", "hello world", ""), ("hash", "f", "v"), ("list", "item", ""), ("set", "m", ""), ("zset", "m", "1.5"), ("stream", "f", "v")] {
            let key = format!("{p}new-{kind}");
            let args = crate::commands::new_key_command(kind, &key, a, b).unwrap();
            assert_eq!(run(&mut con, vec!["EXISTS".into(), key.clone()]), "(integer) 0", "{key} must not exist yet");
            let out = run(&mut con, args);
            assert!(!out.starts_with("(error)"), "{kind}: {out}");
            run(&mut con, vec!["EXPIRE".into(), key.clone(), "120".into()]); // what the form does for a TTL
            assert_eq!(key_info(&mut con, &key).unwrap().kind, kind);
            assert!(key_info(&mut con, &key).unwrap().ttl.is_some_and(|t| t > 0 && t <= 120));
            assert_eq!(run(&mut con, vec!["EXISTS".into(), key]), "(integer) 1");
        }

        // JSON: works with RedisJSON, and says so clearly when the module is missing
        let jk = k("json");
        let args = crate::commands::new_key_command("json", &jk, r#"{"a":[1,2],"b":"x"}"#, "").unwrap();
        let out = run(&mut con, args);
        assert!(out == "OK" || out.starts_with("(error) the RedisJSON module is not available"), "{out}");
        if out == "OK" {
            run(&mut con, vec!["EXPIRE".into(), jk.clone(), "120".into()]);
            let info = key_info(&mut con, &jk).unwrap();
            assert_eq!((info.kind.as_str(), info.total), ("json", 2));
            assert!(info.rows[0].1.contains("\"a\": ["));
        }

        // whole-collection reads of a huge key are refused, small ones work
        let big = k("bighash");
        let mut pipe = redis::pipe();
        for i in 0..6000 {
            pipe.cmd("HSET").arg(&big).arg(format!("f{i}")).arg("v").ignore();
        }
        pipe.cmd("EXPIRE").arg(&big).arg(120).ignore();
        let _: () = pipe.query(&mut con).unwrap();
        assert!(run(&mut con, vec!["HGETALL".into(), big.clone()]).starts_with("(refused)"));
        assert!(run(&mut con, vec!["HGETALL".into(), k("h")]).contains("one some value"));
        assert!(run(&mut con, vec!["LRANGE".into(), k("l"), "0".into(), "-1".into()]).contains("item"));
        run(&mut con, vec!["UNLINK".into(), big]);

        // cleanup (own keys only)
        let (leftover, _) = scan(&mut con, &format!("{p}*")).unwrap();
        for key in leftover {
            run(&mut con, vec!["UNLINK".into(), key]);
        }
        assert!(scan(&mut con, &format!("{p}*")).unwrap().0.is_empty());
    }
}
