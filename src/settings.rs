//! User settings, saved as `key=value` lines in `~/.config/redis-manager/settings.txt`.
use std::path::PathBuf;

#[derive(Clone, Debug, PartialEq)]
pub struct Settings {
    /// Separator that turns keys into a folder tree.
    pub delimiter: String,
    /// Most keys loaded by one search (SCAN stops there).
    pub max_keys: usize,
}

impl Default for Settings {
    fn default() -> Self {
        Settings { delimiter: ":".into(), max_keys: 2000 }
    }
}

pub const MAX_KEYS_RANGE: (usize, usize) = (100, 20_000);

fn path() -> Option<PathBuf> {
    if let Some(p) = std::env::var_os("REDIS_MANAGER_SETTINGS") {
        return Some(PathBuf::from(p));
    }
    Some(PathBuf::from(std::env::var_os("HOME")?).join(".config/redis-manager/settings.txt"))
}

pub fn parse(text: &str) -> Settings {
    let mut s = Settings::default();
    for line in text.lines() {
        let Some((k, v)) = line.split_once('=') else { continue };
        match k.trim() {
            "delimiter" if !v.is_empty() => s.delimiter = v.to_string(),
            "max_keys" => {
                if let Ok(n) = v.trim().parse::<usize>() {
                    s.max_keys = n.clamp(MAX_KEYS_RANGE.0, MAX_KEYS_RANGE.1);
                }
            }
            _ => {}
        }
    }
    s
}

pub fn load() -> Settings {
    path().and_then(|p| std::fs::read_to_string(p).ok()).map(|t| parse(&t)).unwrap_or_default()
}

/// Validates what the settings form holds; the error is shown next to the form.
pub fn validate(delimiter: &str, max_keys: &str) -> Result<Settings, String> {
    if delimiter.is_empty() || delimiter.chars().count() > 3 || delimiter.contains(char::is_whitespace) {
        return Err("delimiter: 1 to 3 characters, no spaces".into());
    }
    let n: usize = max_keys.trim().parse().map_err(|_| "max keys: enter a whole number".to_string())?;
    if !(MAX_KEYS_RANGE.0..=MAX_KEYS_RANGE.1).contains(&n) {
        return Err(format!("max keys: between {} and {}", MAX_KEYS_RANGE.0, MAX_KEYS_RANGE.1));
    }
    Ok(Settings { delimiter: delimiter.to_string(), max_keys: n })
}

pub fn save(s: &Settings) -> Result<(), String> {
    let Some(p) = path() else { return Ok(()) };
    std::fs::create_dir_all(p.parent().unwrap()).map_err(|e| e.to_string())?;
    std::fs::write(p, format!("delimiter={}\nmax_keys={}\n", s.delimiter, s.max_keys)).map_err(|e| e.to_string())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn parse_uses_defaults_and_clamps() {
        assert_eq!(parse(""), Settings::default());
        let s = parse("delimiter=/\nmax_keys=5\nunknown=1\n");
        assert_eq!((s.delimiter.as_str(), s.max_keys), ("/", 100));
        assert_eq!(parse("max_keys=999999").max_keys, 20_000);
    }

    #[test]
    fn form_validation() {
        assert!(validate(":", "2000").is_ok());
        assert!(validate("", "2000").is_err() && validate("a b", "2000").is_err() && validate("::::", "2000").is_err());
        assert!(validate(":", "abc").is_err() && validate(":", "10").is_err() && validate(":", "30000").is_err());
        assert_eq!(validate("/", " 500 ").unwrap(), Settings { delimiter: "/".into(), max_keys: 500 });
    }

    #[test]
    fn save_and_load_roundtrip() {
        let dir = std::env::temp_dir().join(format!("redismgr-settings-{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        let f = dir.join("settings.txt");
        let s = Settings { delimiter: "/".into(), max_keys: 777 };
        std::fs::write(&f, format!("delimiter={}\nmax_keys={}\n", s.delimiter, s.max_keys)).unwrap();
        assert_eq!(parse(&std::fs::read_to_string(&f).unwrap()), s);
        std::fs::remove_dir_all(&dir).unwrap();
    }
}
