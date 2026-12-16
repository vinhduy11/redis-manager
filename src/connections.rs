//! Saved connection URLs, one per line in `~/.config/redis-manager/connections.txt`.
//! ponytail: plaintext file (URLs may embed a password); move to the OS keychain if that matters.
use std::path::PathBuf;

fn path() -> Option<PathBuf> {
    Some(PathBuf::from(std::env::var_os("HOME")?).join(".config/redis-manager/connections.txt"))
}

pub fn parse(text: &str) -> Vec<String> {
    text.lines().map(str::trim).filter(|l| !l.is_empty() && !l.starts_with('#')).map(String::from).collect()
}

/// Saved URLs, or the `REDIS_URL` default when nothing is saved.
pub fn load() -> Vec<String> {
    let saved = path().and_then(|p| std::fs::read_to_string(p).ok()).map(|t| parse(&t)).unwrap_or_default();
    if saved.is_empty() { vec![crate::redis_client::url()] } else { saved }
}

pub fn save(urls: &[String]) -> std::io::Result<()> {
    let Some(p) = path() else { return Ok(()) };
    std::fs::create_dir_all(p.parent().unwrap())?;
    std::fs::write(p, urls.join("\n") + "\n")
}

/// Tab label: the URL without scheme and without credentials.
pub fn label(url: &str) -> String {
    let rest = url.split_once("://").map_or(url, |x| x.1);
    rest.rsplit_once('@').map_or(rest, |x| x.1).to_string()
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
}
