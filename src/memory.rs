//! Memory analysis: which keys, types and prefixes use the most memory (from `MEMORY USAGE`).
use redis::{cmd, Connection};
use std::collections::HashMap;

/// `MEMORY USAGE` of every key, pipelined; `None` for a key that vanished.
pub fn usages(con: &mut Connection, keys: &[String]) -> redis::RedisResult<Vec<Option<u64>>> {
    let mut out = Vec::with_capacity(keys.len());
    for chunk in keys.chunks(500) {
        let mut p = redis::pipe();
        for k in chunk {
            p.cmd("MEMORY").arg("USAGE").arg(k);
        }
        out.extend(p.query::<Vec<Option<u64>>>(con)?);
    }
    Ok(out)
}

/// Bytes and number of keys of one group.
#[derive(Debug, PartialEq, Clone)]
pub struct Group {
    pub name: String,
    pub bytes: u64,
    pub keys: usize,
}

#[derive(Debug, Default)]
pub struct Report {
    pub total: u64,
    pub keys: usize,
    pub by_type: Vec<Group>,
    pub by_prefix: Vec<Group>,
    /// Biggest keys: (key, type, bytes).
    pub top: Vec<(String, String, u64)>,
}

fn sorted(m: HashMap<String, (u64, usize)>) -> Vec<Group> {
    let mut v: Vec<Group> = m.into_iter().map(|(name, (bytes, keys))| Group { name, bytes, keys }).collect();
    v.sort_by(|a, b| b.bytes.cmp(&a.bytes).then(a.name.cmp(&b.name)));
    v
}

/// Groups `(key, type, bytes)` by type and by the part of the key before the first `delim`.
pub fn analyze(items: &[(String, String, u64)], delim: &str, top_n: usize) -> Report {
    let (mut types, mut prefixes): (HashMap<String, (u64, usize)>, HashMap<String, (u64, usize)>) = Default::default();
    let mut total = 0;
    for (key, kind, bytes) in items {
        total += bytes;
        let e = types.entry(kind.clone()).or_default();
        e.0 += bytes;
        e.1 += 1;
        let prefix = match key.split_once(delim) {
            Some((p, _)) if !delim.is_empty() => format!("{p}{delim}"),
            _ => "(no prefix)".to_string(),
        };
        let e = prefixes.entry(prefix).or_default();
        e.0 += bytes;
        e.1 += 1;
    }
    let mut top = items.to_vec();
    top.sort_by(|a, b| b.2.cmp(&a.2).then(a.0.cmp(&b.0)));
    top.truncate(top_n);
    Report { total, keys: items.len(), by_type: sorted(types), by_prefix: sorted(prefixes), top }
}

pub fn read_usage(con: &mut Connection, keys: &[String], kinds: &std::collections::HashMap<String, String>) -> redis::RedisResult<Vec<(String, String, u64)>> {
    let _ = cmd("PING"); // keeps the `cmd` import used when MEMORY is unavailable
    let sizes = usages(con, keys)?;
    Ok(keys
        .iter()
        .zip(sizes)
        .filter_map(|(k, s)| s.map(|b| (k.clone(), kinds.get(k).cloned().unwrap_or_default(), b)))
        .collect())
}

#[cfg(test)]
mod tests {
    use super::*;

    fn it(k: &str, t: &str, b: u64) -> (String, String, u64) {
        (k.to_string(), t.to_string(), b)
    }

    #[test]
    fn groups_by_type_and_prefix_and_ranks_the_biggest() {
        let items = vec![it("user:1", "hash", 300), it("user:2", "hash", 200), it("session:a", "string", 50), it("plain", "string", 10)];
        let r = analyze(&items, ":", 2);
        assert_eq!((r.total, r.keys), (560, 4));
        assert_eq!(r.by_type[0], Group { name: "hash".into(), bytes: 500, keys: 2 });
        assert_eq!(r.by_prefix[0], Group { name: "user:".into(), bytes: 500, keys: 2 });
        assert!(r.by_prefix.iter().any(|g| g.name == "(no prefix)" && g.bytes == 10));
        assert_eq!(r.top, [it("user:1", "hash", 300), it("user:2", "hash", 200)]);
    }

    #[test]
    fn empty_input_is_an_empty_report() {
        let r = analyze(&[], ":", 5);
        assert_eq!((r.total, r.keys, r.top.len()), (0, 0, 0));
    }
}
