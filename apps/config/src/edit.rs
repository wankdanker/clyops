//! `set` and `unset`: change the lines for one key in one file, and nothing else.

use crate::read::{grouped_prefix, include_target, is_skipped, key_value};
use std::io::Write;
use std::path::{Path, PathBuf};

/// A prefixed key as `set` and `unset` take it: `matcher:store-shards`, or a
/// bare key for a file read without prefixes.
#[derive(Clone, Debug, PartialEq)]
pub struct Key {
    pub prefix: String,
    /// Without a leading `--`.
    pub key: String,
}

impl Key {
    /// Parse `KEY` (no `=`).
    pub fn parse(text: &str) -> Result<Key, String> {
        if text.contains('=') {
            return Err(format!("'{text}' is not a key: it holds '='"));
        }
        let (prefix, rest) = grouped_prefix(text);
        let key = rest.strip_prefix("--").unwrap_or(rest);
        if key.is_empty() || key.trim() != key || text.trim() != text {
            return Err(format!("'{text}' is not a key"));
        }
        if text.starts_with('#') || include_target(text).is_some() {
            return Err(format!("'{text}' is not a key: section 4 would read the line as a comment or an include"));
        }
        Ok(Key { prefix: prefix.to_string(), key: key.to_string() })
    }

    /// Whether config line `line` sets this key.
    fn matches(&self, line: &str) -> bool {
        if is_skipped(line) || include_target(line).is_some() {
            return false;
        }
        let (prefix, body) = grouped_prefix(line);
        prefix == self.prefix && key_value(body).is_some_and(|(k, _)| k == self.key)
    }

    /// The key as written, `prefix` and key.
    pub fn text(&self) -> String {
        format!("{}{}", self.prefix, self.key)
    }
}

/// Refuse a value section 4 couldn't read back unchanged.
pub fn check_value(value: &str) -> Result<(), String> {
    if value.contains(['\n', '\r', '\0']) {
        return Err("a config value can't hold a line break or a NUL byte".into());
    }
    if value.trim() != value {
        return Err("a config value can't start or end with whitespace: section 4 trims values".into());
    }
    Ok(())
}

/// A file's lines, each with its line ending, so unchanged lines are written
/// back byte for byte.
fn lines(text: &str) -> Vec<String> {
    text.split_inclusive('\n').map(String::from).collect()
}

fn content(line: &str) -> &str {
    let line = line.strip_suffix('\n').unwrap_or(line);
    line.strip_suffix('\r').unwrap_or(line)
}

/// `path` with symlinks followed, so a link is edited at its target.
fn target(path: &str) -> PathBuf {
    std::fs::canonicalize(path).unwrap_or_else(|_| PathBuf::from(path))
}

/// Make `file` hold the line `written` for `key`: replace the last line for
/// `key`, or append. Returns the line number written.
pub fn set(file: &str, key: &Key, written: &str) -> Result<usize, String> {
    let path = target(file);
    let text = match std::fs::read_to_string(&path) {
        Ok(text) => text,
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => String::new(),
        Err(_) => return Err(format!("Config file not readable: {file}")),
    };
    let mut lines = lines(&text);
    let number = match lines.iter().rposition(|l| key.matches(content(l))) {
        Some(i) => {
            let ending = &lines[i][content(&lines[i]).len()..];
            lines[i] = format!("{written}{}", if ending.is_empty() { "\n" } else { ending });
            i + 1
        }
        None => {
            let crlf = lines.last().is_some_and(|l| l.ends_with("\r\n"));
            if let Some(last) = lines.last_mut() {
                if !last.ends_with('\n') {
                    last.push('\n');
                }
            }
            lines.push(format!("{written}{}", if crlf { "\r\n" } else { "\n" }));
            lines.len()
        }
    };
    write(&path, file, &lines.concat())?;
    Ok(number)
}

/// Remove every line for `key` in `file`; returns how many were removed.
pub fn unset(file: &str, key: &Key) -> Result<usize, String> {
    let path = target(file);
    let text = match std::fs::read_to_string(&path) {
        Ok(text) => text,
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => return Err(format!("Config file not found: {file}")),
        Err(_) => return Err(format!("Config file not readable: {file}")),
    };
    let lines = lines(&text);
    let kept: Vec<&String> = lines.iter().filter(|l| !key.matches(content(l))).collect();
    let removed = lines.len() - kept.len();
    if removed > 0 {
        write(&path, file, &kept.into_iter().map(String::as_str).collect::<String>())?;
    }
    Ok(removed)
}

/// Replace `path` with `text` atomically: a temporary file in the same
/// directory, renamed over it, keeping its mode and owner.
fn write(path: &Path, shown: &str, text: &str) -> Result<(), String> {
    let dir = path.parent().filter(|d| !d.as_os_str().is_empty()).unwrap_or(Path::new("."));
    let name = path.file_name().map(|n| n.to_string_lossy().into_owned()).unwrap_or_default();
    let old = std::fs::metadata(path).ok();
    let fail = |what: &str, e: std::io::Error| format!("Cannot {what} {shown}: {e}");
    let mut n = 0;
    let (tmp, mut out) = loop {
        let tmp = dir.join(format!(".{name}.clyops-{}-{n}", std::process::id()));
        match std::fs::OpenOptions::new().write(true).create_new(true).open(&tmp) {
            Ok(f) => break (tmp, f),
            Err(e) if e.kind() == std::io::ErrorKind::AlreadyExists && n < 100 => n += 1,
            Err(e) => return Err(fail("write", e)),
        }
    };
    let result = (|| {
        out.write_all(text.as_bytes()).map_err(|e| fail("write", e))?;
        out.sync_all().map_err(|e| fail("write", e))?;
        if let Some(old) = &old {
            std::fs::set_permissions(&tmp, old.permissions()).map_err(|e| fail("keep the mode of", e))?;
            keep_owner(&tmp, old).map_err(|e| fail("keep the owner of", e))?;
        }
        std::fs::rename(&tmp, path).map_err(|e| fail("replace", e))
    })();
    if result.is_err() {
        let _ = std::fs::remove_file(&tmp);
    }
    result
}

#[cfg(unix)]
fn keep_owner(tmp: &Path, old: &std::fs::Metadata) -> std::io::Result<()> {
    use std::os::unix::fs::MetadataExt;
    let new = std::fs::metadata(tmp)?;
    if (new.uid(), new.gid()) == (old.uid(), old.gid()) {
        return Ok(());
    }
    std::os::unix::fs::chown(tmp, Some(old.uid()), Some(old.gid()))
}

#[cfg(not(unix))]
fn keep_owner(_: &Path, _: &std::fs::Metadata) -> std::io::Result<()> {
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn parses_keys() {
        assert_eq!(Key::parse("matcher:--a").unwrap(), Key { prefix: "matcher:".into(), key: "a".into() });
        assert_eq!(Key::parse("a").unwrap(), Key { prefix: "".into(), key: "a".into() });
        assert!(Key::parse("a=b").is_err());
        assert!(Key::parse("m:").is_err());
        assert!(Key::parse(" a").is_err());
        assert!(Key::parse("#a").is_err());
        assert!(Key::parse("@include x").is_err());
        assert!(check_value(" x").is_err());
        assert!(check_value("a\nb").is_err());
        assert!(check_value("").is_ok());
        let k = Key::parse("m:a").unwrap();
        assert!(k.matches("m:--a = 1"));
        assert!(!k.matches("n:a=1"));
        assert!(!k.matches("# m:a=1"));
        assert!(!k.matches("m:ab=1"));
    }
}
