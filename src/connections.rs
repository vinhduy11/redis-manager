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

pub fn parse(text: &str) -> Vec<String> {
    text.lines().map(str::trim).filter(|l| !l.is_empty() && !l.starts_with('#')).map(String::from).collect()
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

fn read_file() -> Vec<String> {
    path().and_then(|p| std::fs::read_to_string(p).ok()).map(|t| parse(&t)).unwrap_or_default()
}

/// Saved URLs with their passwords restored from the keychain. A legacy file that still has raw
/// passwords is migrated (passwords moved to the keychain, file rewritten without them).
/// With nothing saved, the `REDIS_URL` default (not persisted).
pub fn load() -> Vec<String> {
    let saved = read_file();
    if saved.is_empty() {
        return vec![crate::redis_client::url()];
    }
    let urls: Vec<String> = saved
        .iter()
        .map(|u| match split_password(u) {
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
    if saved.iter().any(|u| split_password(u).1.is_some()) {
        let _ = save(&urls);
    }
    urls
}

/// Writes URLs without passwords; passwords go to the keychain. Fails (and writes nothing) if a
/// password cannot be stored, so a secret never lands in the file by accident.
pub fn save(urls: &[String]) -> Result<(), String> {
    let Some(p) = path() else { return Ok(()) };
    let mut lines = Vec::new();
    for u in urls {
        let (stripped, pw) = split_password(u);
        if let Some(pw) = pw {
            entry(&stripped)
                .ok_or("no OS keychain available")?
                .set_password(&pw)
                .map_err(|e| format!("keychain: {e}"))?;
        }
        lines.push(stripped);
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
        assert_eq!(parse("# c\n\nredis://a:1\n  redis://b:2  \n"), ["redis://a:1", "redis://b:2"]);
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
        save(&[url.clone()]).unwrap();
        let file = std::fs::read_to_string(path().unwrap()).unwrap();
        assert!(!file.contains("topsecret"), "password leaked into the file: {file}");
        assert_eq!(load(), [url.clone()]);
        forget(&url);
        assert_eq!(load(), [split_password(&url).0], "password gone after forget");
        std::fs::remove_dir_all(&home).unwrap();
    }
}
