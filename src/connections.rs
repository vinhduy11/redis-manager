//! Saved connections: `~/.config/redis-manager/connections.txt` holds URLs WITHOUT passwords;
//! the password of each lives in the OS keychain (service `redis-manager`, account = stripped URL).
use std::path::PathBuf;

const SERVICE: &str = "redis-manager";

/// `REDIS_MANAGER_CONNECTIONS` overrides the file location (used by tests).
fn path() -> Option<PathBuf> {
    if let Some(p) = std::env::var_os("REDIS_MANAGER_CONNECTIONS") {
        return Some(PathBuf::from(p));
    }
    Some(PathBuf::from(std::env::var_os("HOME")?).join(".config/redis-manager/connections.txt"))
}

/// Name and color mark of a saved connection (stored after the URL, separated by tabs).
#[derive(Clone, Default, PartialEq, Debug)]
pub struct Meta {
    pub name: String,
    pub color: Option<u32>,
}

/// Marks a connection can get (right-click → Mark Color).
pub const COLORS: [(&str, u32); 6] =
    [("Red", 0xEF4444), ("Orange", 0xF97316), ("Yellow", 0xEAB308), ("Green", 0x22C55E), ("Blue", 0x3B82F6), ("Purple", 0x8B5CF6)];

/// `url`, `url<TAB>name` or `url<TAB>name<TAB>#rrggbb`; blank lines and `#` comments are skipped.
pub fn parse(text: &str) -> Vec<(String, Meta)> {
    text.lines()
        .map(str::trim)
        .filter(|l| !l.is_empty() && !l.starts_with('#'))
        .map(|l| {
            let mut p = l.split('\t');
            let url = p.next().unwrap_or_default().trim().to_string();
            let name = p.next().unwrap_or_default().trim().to_string();
            let color = p.next().and_then(|c| u32::from_str_radix(c.trim().trim_start_matches('#'), 16).ok());
            (url, Meta { name, color })
        })
        .collect()
}

/// The text shown for a connection: its name, or the address without credentials.
pub fn display_name(url: &str, meta: &Meta) -> String {
    if meta.name.is_empty() { label(url) } else { meta.name.clone() }
}

/// Split `scheme://user:pw@host` into (`scheme://user@host`, Some(pw)). No password: (url, None).
/// `rest` (after `://`) split into (authority, tail): an `@` after the first `/` or `?` is not userinfo.
fn authority(rest: &str) -> (&str, &str) {
    rest.split_at(rest.find(['/', '?']).unwrap_or(rest.len()))
}

pub fn split_password(url: &str) -> (String, Option<String>) {
    let Some((scheme, rest)) = url.split_once("://") else { return (url.to_string(), None) };
    let (auth, tail) = authority(rest);
    let Some((userinfo, host)) = auth.rsplit_once('@') else { return (url.to_string(), None) };
    match userinfo.split_once(':') {
        Some((user, pw)) if !pw.is_empty() => {
            let user = if user.is_empty() { String::new() } else { format!("{user}@") };
            (format!("{scheme}://{user}{host}{tail}"), Some(pw.to_string()))
        }
        _ => (url.to_string(), None),
    }
}

/// Inverse of `split_password`.
pub fn with_password(stripped: &str, pw: &str) -> String {
    let Some((scheme, rest)) = stripped.split_once("://") else { return stripped.to_string() };
    let (auth, tail) = authority(rest);
    match auth.rsplit_once('@') {
        Some((user, host)) => format!("{scheme}://{user}:{pw}@{host}{tail}"),
        None => format!("{scheme}://:{pw}@{auth}{tail}"),
    }
}

fn entry(account: &str) -> Option<keyring::Entry> {
    keyring::Entry::new(SERVICE, account).ok()
}

fn read_file() -> Vec<(String, Meta)> {
    path().and_then(|p| std::fs::read_to_string(p).ok()).map(|t| parse(&t)).unwrap_or_default()
}

/// Saved connections with their passwords restored from the keychain. A legacy file that still has raw
/// passwords is migrated (passwords moved to the keychain, file rewritten without them).
/// With nothing saved, the `REDIS_URL` default (not persisted).
pub fn load() -> (Vec<String>, Vec<Meta>) {
    let saved = read_file();
    if saved.is_empty() {
        return (vec![crate::redis_client::url()], vec![Meta::default()]);
    }
    let urls: Vec<String> = saved
        .iter()
        .map(|(u, _)| match split_password(u) {
            (stripped, Some(pw)) => {
                if let Some(e) = entry(&stripped) {
                    let _ = e.set_password(&pw); // legacy file: move the password to the keychain
                }
                with_password(&stripped, &pw)
            }
            (stripped, None) => match entry(&stripped).and_then(|e| e.get_password().ok()) {
                Some(pw) => with_password(&stripped, &pw),
                None => stripped,
            },
        })
        .collect();
    let metas: Vec<Meta> = saved.iter().map(|(_, m)| m.clone()).collect();
    if saved.iter().any(|(u, _)| split_password(u).1.is_some()) {
        let _ = save(&urls, &metas);
    }
    (urls, metas)
}

/// Writes URLs without passwords (with their name and color); passwords go to the keychain. Fails (and
/// writes nothing) if a password cannot be stored, so a secret never lands in the file by accident.
pub fn save(urls: &[String], metas: &[Meta]) -> Result<(), String> {
    let Some(p) = path() else { return Ok(()) };
    let mut lines = Vec::new();
    for (i, u) in urls.iter().enumerate() {
        let (stripped, pw) = split_password(u);
        if let Some(pw) = pw {
            entry(&stripped)
                .ok_or("no OS keychain available")?
                .set_password(&pw)
                .map_err(|e| format!("keychain: {e}"))?;
        }
        let m = metas.get(i).cloned().unwrap_or_default();
        let name = m.name.replace(['\t', '\n'], " ");
        lines.push(match m.color {
            Some(c) => format!("{stripped}\t{name}\t#{c:06X}"),
            None if name.is_empty() => stripped,
            None => format!("{stripped}\t{name}"),
        });
    }
    std::fs::create_dir_all(p.parent().unwrap()).map_err(|e| e.to_string())?;
    std::fs::write(p, lines.join("\n") + "\n").map_err(|e| e.to_string())
}

/// Forget the keychain password of a removed connection.
pub fn forget(url: &str) {
    if let Some(e) = entry(&split_password(url).0) {
        let _ = e.delete_credential();
    }
}

/// URL for display while typing: the password becomes bullets.
pub fn mask(url: &str) -> String {
    match split_password(url) {
        (stripped, Some(pw)) => {
            let at = stripped.rfind('@').map(|i| i + 1).unwrap_or_else(|| stripped.find("://").map_or(0, |i| i + 3));
            let (head, host) = stripped.split_at(at);
            let head = if head.ends_with('@') { format!("{}:{}@", head.trim_end_matches('@'), "•".repeat(pw.chars().count())) } else { format!("{head}:{}@", "•".repeat(pw.chars().count())) };
            format!("{head}{host}")
        }
        (s, None) => {
            // Still typing, no `@` yet: `user:pass` looks like `host:port`, so only a non-numeric
            // part after the last `:` is treated as a password and hidden.
            let Some((scheme, rest)) = s.split_once("://") else { return s };
            let (auth, tail) = authority(rest);
            match auth.rsplit_once(':') {
                Some((head, seg)) if !auth.contains('@') && seg.chars().any(|c| !c.is_ascii_digit()) => {
                    format!("{scheme}://{head}:{}{tail}", "•".repeat(seg.chars().count()))
                }
                _ => s,
            }
        }
    }
}

/// Tab label: the URL without scheme and without credentials.
pub fn label(url: &str) -> String {
    let rest = url.split_once("://").map_or(url, |x| x.1);
    let (auth, tail) = authority(rest);
    format!("{}{tail}", auth.rsplit_once('@').map_or(auth, |x| x.1))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn parse_skips_blank_and_comments() {
        let p = parse("# c\n\nredis://a:1\n  redis://b:2  \n");
        assert_eq!(p.iter().map(|x| x.0.as_str()).collect::<Vec<_>>(), ["redis://a:1", "redis://b:2"]);
        assert!(p.iter().all(|x| x.1 == Meta::default()));
    }

    #[test]
    fn name_and_color_are_parsed() {
        let p = parse("redis://a:1\tprod db\t#EF4444\nredis://b:2\tstaging\nredis://c:3\t\t#22c55e\n");
        assert_eq!(p[0], ("redis://a:1".to_string(), Meta { name: "prod db".into(), color: Some(0xEF4444) }));
        assert_eq!(p[1].1, Meta { name: "staging".into(), color: None });
        assert_eq!(p[2].1, Meta { name: String::new(), color: Some(0x22C55E) });
        assert_eq!(display_name("redis://u:pw@h:1", &Meta::default()), "h:1");
        assert_eq!(display_name("redis://h:1", &Meta { name: "x".into(), color: None }), "x");
    }

    #[test]
    fn label_hides_credentials() {
        assert_eq!(label("redis://user:pw@host:6379/0"), "host:6379/0");
        assert_eq!(label("redis://127.0.0.1:6379"), "127.0.0.1:6379");
    }

    #[test]
    fn mask_hides_the_password() {
        assert_eq!(mask("redis://user:abc@host:6379"), "redis://user:•••@host:6379");
        assert_eq!(mask("redis://:abc@host:6379"), "redis://:•••@host:6379");
        assert_eq!(mask("redis://host:6379"), "redis://host:6379");
        assert_eq!(mask("redis://user:pa"), "redis://user:••");
        assert_eq!(mask("redis://user:12"), "redis://user:12", "digits look like a port until `@` is typed");
        assert_eq!(mask("redis://localhost"), "redis://localhost");
    }

    #[test]
    fn password_is_split_and_restored() {
        let (s, pw) = split_password("redis://user:p%40ss@host:6379/0");
        assert_eq!((s.as_str(), pw.as_deref()), ("redis://user@host:6379/0", Some("p%40ss")));
        assert_eq!(with_password(&s, "p%40ss"), "redis://user:p%40ss@host:6379/0");
        let (s, pw) = split_password("redis://:secret@host:6379");
        assert_eq!((s.as_str(), pw.as_deref()), ("redis://host:6379", Some("secret")));
        assert_eq!(with_password(&s, "secret"), "redis://:secret@host:6379");
        assert_eq!(split_password("redis://host:6379/0?x=a@b"), ("redis://host:6379/0?x=a@b".to_string(), None));
        let (s, pw) = split_password("redis://:pw@host:6379/0?x=a@b");
        assert_eq!((s.as_str(), pw.as_deref()), ("redis://host:6379/0?x=a@b", Some("pw")));
        assert_eq!(with_password(&s, "pw"), "redis://:pw@host:6379/0?x=a@b");
        assert_eq!(split_password("redis://host:6379"), ("redis://host:6379".to_string(), None));
    }

    /// Real OS keychain round trip with a throwaway account; removes it at the end.
    /// Run: cargo test -- --ignored keychain
    #[test]
    #[ignore]
    fn keychain_roundtrip() {
        let account = format!("redis://redismgr-test-{}@keychain-test:6379", std::process::id());
        let e = entry(&account).expect("entry");
        e.set_password("s3cret-pw").expect("set");
        assert_eq!(e.get_password().unwrap(), "s3cret-pw");
        e.delete_credential().expect("delete");
        assert!(e.get_password().is_err());
    }

    /// Full save/load through a temp HOME and the real keychain; cleans up after itself.
    /// Run alone: cargo test -- --ignored save_load
    #[test]
    #[ignore]
    fn save_load_never_writes_the_password() {
        let home = std::env::temp_dir().join(format!("redismgr-home-{}", std::process::id()));
        std::fs::create_dir_all(&home).unwrap();
        // single-threaded use: this ignored test is run on its own
        unsafe { std::env::set_var("REDIS_MANAGER_CONNECTIONS", home.join("connections.txt")) };
        let url = format!("redis://u:topsecret-{}@save-load-test:6379", std::process::id());
        save(&[url.clone()], &[Meta { name: "my db".into(), color: Some(0x3B82F6) }]).unwrap();
        let file = std::fs::read_to_string(path().unwrap()).unwrap();
        assert!(!file.contains("topsecret"), "password leaked into the file: {file}");
        let (urls, metas) = load();
        assert_eq!(urls, [url.clone()]);
        assert_eq!(metas[0], Meta { name: "my db".into(), color: Some(0x3B82F6) });
        forget(&url);
        assert_eq!(load().0, [split_password(&url).0], "password gone after forget");
        std::fs::remove_dir_all(&home).unwrap();
    }
}
