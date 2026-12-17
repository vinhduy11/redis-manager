//! Export keys to JSON and import them (or a file of Redis commands) back. Pure parts are unit-tested.
use serde_json::{json, Value};

/// One key as written to / read from an export file.
#[derive(Debug, PartialEq, Clone)]
pub struct Item {
    pub key: String,
    pub kind: String,
    /// Seconds left, `None` = no expiry.
    pub ttl: Option<i64>,
    /// string/json: one `("value", text)` row; hash/zset: (field, value); list/set: (index or member, value).
    pub rows: Vec<(String, String)>,
}

pub fn export_json(items: &[Item]) -> String {
    let arr: Vec<Value> = items
        .iter()
        .map(|i| json!({ "key": i.key, "type": i.kind, "ttl": i.ttl, "rows": i.rows.iter().map(|(a, b)| json!([a, b])).collect::<Vec<_>>() }))
        .collect();
    serde_json::to_string_pretty(&json!({ "format": "redis-manager-export", "version": 1, "keys": arr })).unwrap_or_default()
}

pub fn parse_import(text: &str) -> Result<Vec<Item>, String> {
    let v: Value = serde_json::from_str(text).map_err(|e| format!("not valid JSON: {e}"))?;
    let keys = v.get("keys").and_then(Value::as_array).ok_or("not a redis-manager export (no \"keys\" list)")?;
    keys.iter()
        .enumerate()
        .map(|(n, k)| {
            let s = |f: &str| k.get(f).and_then(Value::as_str).map(String::from);
            let key = s("key").filter(|x| !x.is_empty()).ok_or(format!("key #{n}: missing \"key\""))?;
            let kind = s("type").ok_or(format!("{key}: missing \"type\""))?;
            let ttl = k.get("ttl").and_then(Value::as_i64).filter(|t| *t > 0);
            let rows = k
                .get("rows")
                .and_then(Value::as_array)
                .map(|r| {
                    r.iter()
                        .filter_map(|p| Some((p.get(0)?.as_str()?.to_string(), p.get(1)?.as_str()?.to_string())))
                        .collect()
                })
                .unwrap_or_default();
            Ok(Item { key, kind, ttl, rows })
        })
        .collect()
}

/// Commands that recreate `item` (the caller checks that the key does not exist yet).
pub fn restore_commands(item: &Item) -> Result<Vec<Vec<String>>, String> {
    let mut out: Vec<Vec<String>> = Vec::new();
    let c = |parts: &[&str]| parts.iter().map(|s| s.to_string()).collect::<Vec<_>>();
    match item.kind.as_str() {
        "string" | "json" => {
            let (_, v) = item.rows.first().ok_or_else(|| format!("{}: no value", item.key))?;
            out.push(if item.kind == "string" { c(&["SET", &item.key, v]) } else { c(&["JSON.SET", &item.key, "$", v]) });
        }
        "hash" => {
            for (f, v) in &item.rows {
                out.push(c(&["HSET", &item.key, f, v]));
            }
        }
        "list" => {
            for (_, v) in &item.rows {
                out.push(c(&["RPUSH", &item.key, v]));
            }
        }
        "set" => {
            for (m, _) in &item.rows {
                out.push(c(&["SADD", &item.key, m]));
            }
        }
        "zset" => {
            for (m, s) in &item.rows {
                s.parse::<f64>().map_err(|_| format!("{}: score {s:?} is not a number", item.key))?;
                out.push(c(&["ZADD", &item.key, s, m]));
            }
        }
        k => return Err(format!("{}: type {k} cannot be imported", item.key)),
    }
    if out.is_empty() {
        return Err(format!("{}: nothing to import", item.key));
    }
    if let Some(t) = item.ttl {
        out.push(c(&["EXPIRE", &item.key, &t.to_string()]));
    }
    Ok(out)
}

/// Lines of a command file: blank lines and `#` comments are skipped.
pub fn command_lines(text: &str) -> Vec<&str> {
    text.lines().map(str::trim).filter(|l| !l.is_empty() && !l.starts_with('#')).collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    fn item(kind: &str, rows: &[(&str, &str)], ttl: Option<i64>) -> Item {
        Item { key: "k".into(), kind: kind.into(), ttl, rows: rows.iter().map(|(a, b)| (a.to_string(), b.to_string())).collect() }
    }

    #[test]
    fn export_then_import_roundtrips() {
        let items = vec![item("hash", &[("f", "v"), ("g", "w w")], Some(60)), item("string", &[("value", "x")], None)];
        let back = parse_import(&export_json(&items)).unwrap();
        assert_eq!(back, items);
    }

    #[test]
    fn bad_import_files_are_explained() {
        assert!(parse_import("nope").unwrap_err().contains("not valid JSON"));
        assert!(parse_import("{}").unwrap_err().contains("no \"keys\""));
        assert!(parse_import(r#"{"keys":[{"type":"string"}]}"#).unwrap_err().contains("missing \"key\""));
    }

    #[test]
    fn restore_commands_per_type() {
        let h = restore_commands(&item("hash", &[("f", "v")], Some(30))).unwrap();
        assert_eq!(h, [vec!["HSET", "k", "f", "v"], vec!["EXPIRE", "k", "30"]]);
        assert_eq!(restore_commands(&item("string", &[("value", "x y")], None)).unwrap(), [vec!["SET", "k", "x y"]]);
        assert_eq!(restore_commands(&item("zset", &[("m", "1.5")], None)).unwrap(), [vec!["ZADD", "k", "1.5", "m"]]);
        assert!(restore_commands(&item("zset", &[("m", "high")], None)).is_err());
        assert!(restore_commands(&item("stream", &[("a", "b")], None)).is_err());
        assert!(restore_commands(&item("list", &[], None)).is_err());
    }

    #[test]
    fn command_files_skip_comments_and_blanks() {
        assert_eq!(command_lines("# c\n\nSET a 1\n  GET a  \n"), ["SET a 1", "GET a"]);
    }
}
