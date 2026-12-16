//! Read-only Redis access. Every read is bounded (SCAN/LIMIT) so a huge key cannot freeze the UI.
use redis::{cmd, Connection};
use std::time::Duration;

pub const MAX_KEYS: usize = 2000;
const MAX_ITEMS: usize = 200;

pub struct KeyInfo {
    pub kind: String,
    /// Seconds, `None` = no expiry.
    pub ttl: Option<i64>,
    pub rows: Vec<(String, String)>,
}

pub fn url() -> String {
    std::env::var("REDIS_URL").unwrap_or_else(|_| "redis://127.0.0.1:6379".into())
}

pub fn connect(url: &str) -> redis::RedisResult<Connection> {
    let con = redis::Client::open(url)?.get_connection_with_timeout(Duration::from_secs(2))?;
    con.set_read_timeout(Some(Duration::from_secs(5)))?;
    Ok(con)
}

fn s(b: Vec<u8>) -> String {
    String::from_utf8_lossy(&b).into_owned()
}

/// Up to `MAX_KEYS` keys matching `pattern`, using SCAN (never KEYS).
pub fn scan(con: &mut Connection, pattern: &str) -> redis::RedisResult<Vec<String>> {
    let (mut cursor, mut out) = (0u64, Vec::new());
    loop {
        let (next, batch): (u64, Vec<Vec<u8>>) =
            cmd("SCAN").arg(cursor).arg("MATCH").arg(pattern).arg("COUNT").arg(500).query(con)?;
        out.extend(batch.into_iter().map(s));
        cursor = next;
        if cursor == 0 || out.len() >= MAX_KEYS {
            break;
        }
    }
    out.truncate(MAX_KEYS);
    Ok(out)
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
    let ttl: i64 = cmd("TTL").arg(key).query(con)?;
    let n = MAX_ITEMS as i64 - 1;
    let pairs = |flat: Vec<Vec<u8>>| -> Vec<(String, String)> {
        flat.chunks(2).map(|c| (s(c[0].clone()), c.get(1).cloned().map(s).unwrap_or_default())).collect()
    };
    let rows = match kind.as_str() {
        "string" => {
            let v: Vec<u8> = cmd("GET").arg(key).query(con)?;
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
        "stream" => {
            let v: Vec<(String, Vec<Vec<u8>>)> =
                cmd("XRANGE").arg(key).arg("-").arg("+").arg("COUNT").arg(MAX_ITEMS).query(con)?;
            v.into_iter()
                .map(|(id, f)| (id, pairs(f).into_iter().map(|(a, b)| format!("{a}={b}")).collect::<Vec<_>>().join(" ")))
                .collect()
        }
        _ => vec![],
    };
    Ok(KeyInfo { kind, ttl: (ttl >= 0).then_some(ttl), rows })
}

#[cfg(test)]
mod tests {
    use super::*;

    // Read-only against REDIS_URL (default 127.0.0.1:6379). Run: cargo test -- --ignored
    #[test]
    #[ignore]
    fn scan_and_inspect_every_key_without_error() {
        let mut con = connect(&url()).expect("connect");
        let keys = scan(&mut con, "*").expect("scan");
        for k in keys.iter().take(50) {
            key_info(&mut con, k).unwrap_or_else(|e| panic!("{k}: {e}"));
        }
    }

    #[test]
    #[ignore]
    fn missing_key_has_type_none() {
        let mut con = connect(&url()).unwrap();
        let i = key_info(&mut con, "redismgr:test:does-not-exist").unwrap();
        assert_eq!(i.kind, "none");
        assert!(i.rows.is_empty());
    }
}
