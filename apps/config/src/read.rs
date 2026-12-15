//! Reading config files as spec section 4 does, keeping where each value came
//! from: its prefix, file and line, and the include tree.

use std::collections::BTreeMap;
use std::path::Path;

/// Includes nest at most this many levels below the top file.
const MAX_DEPTH: usize = 10;

/// How a line's prefix and key are found (spec section 17, "Reading").
#[derive(Clone, Debug)]
pub enum Mode {
    /// As a program declared with these prefixes reads the file: a line belongs
    /// to the first prefix it starts with, and keys aren't kept apart by prefix.
    Program(Vec<String>),
    /// Every `KEY=VALUE` line, its prefix being the text up to the first `:`
    /// before the `=`, or `""`.
    Grouped,
}

/// One `KEY=VALUE` line read.
#[derive(Clone, Debug, PartialEq)]
pub struct Entry {
    pub prefix: String,
    pub key: String,
    pub value: String,
    /// Absolute path of the file the line is in.
    pub file: String,
    /// Line number, counted from 1.
    pub line: usize,
}

/// An `@include` or `@include?` line, and what it included.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Include {
    pub file: String,
    /// The line of the including file; 0 for the top file.
    pub line: usize,
    pub optional: bool,
    /// An `@include?` whose path doesn't exist, so it was skipped.
    pub missing: bool,
    pub includes: Vec<Include>,
}

/// Everything read from a top file: its lines in reading order, and the
/// include tree.
#[derive(Clone, Debug, Default)]
pub struct Read {
    pub entries: Vec<Entry>,
    pub tree: Include,
}

impl Read {
    /// The last entry for each key, keyed by key (program mode) or by prefix
    /// and key (grouped mode, the prefix first).
    pub fn winners(&self, grouped: bool) -> BTreeMap<(String, String), &Entry> {
        let mut out = BTreeMap::new();
        for e in &self.entries {
            let prefix = if grouped { e.prefix.clone() } else { String::new() };
            out.insert((prefix, e.key.clone()), e);
        }
        out
    }
}

/// `path` made absolute against the current directory and normalized
/// lexically, as the libraries resolve config paths.
pub fn absolute(path: &str) -> String {
    let base = std::env::current_dir().map(|d| d.to_string_lossy().into_owned()).unwrap_or_else(|_| "/".into());
    join_norm(&base, path)
}

/// Join `value` to `base` (an absolute `value` replaces it) and normalize
/// lexically, without resolving symlinks.
pub fn join_norm(base: &str, value: &str) -> String {
    let joined = if Path::new(value).is_absolute() { value.to_string() } else { format!("{base}/{value}") };
    let mut parts: Vec<&str> = Vec::new();
    for part in joined.split('/') {
        match part {
            "" | "." => {}
            ".." => {
                parts.pop();
            }
            p => parts.push(p),
        }
    }
    format!("/{}", parts.join("/"))
}

fn dirname(path: &str) -> String {
    match path.rfind('/') {
        Some(0) | None => "/".into(),
        Some(i) => path[..i].into(),
    }
}

/// Whether nothing at all exists at `path` (a broken symlink exists).
fn missing(path: &str) -> bool {
    std::fs::symlink_metadata(path).is_err_and(|e| e.kind() == std::io::ErrorKind::NotFound)
}

/// The target of an `@include` line, or None for any other line.
pub fn include_target(line: &str) -> Option<(bool, String)> {
    let rest = line.trim_start().strip_prefix("@include")?;
    let (optional, rest) = match rest.strip_prefix('?') {
        Some(r) => (true, r),
        None => (false, rest),
    };
    if !rest.starts_with(|c: char| c.is_whitespace()) {
        return None;
    }
    let mut target = rest.trim();
    if target.is_empty() {
        return None;
    }
    for q in ['"', '\''] {
        if target.len() >= 2 && target.starts_with(q) && target.ends_with(q) {
            target = &target[1..target.len() - 1];
        }
    }
    Some((optional, target.to_string()))
}

/// A line's prefix and the rest after it in grouped mode: the text up to the
/// first `:` before the `=`, or `""`.
pub fn grouped_prefix(line: &str) -> (&str, &str) {
    let eq = line.find('=').unwrap_or(line.len());
    match line[..eq].find(':') {
        Some(i) => (&line[..=i], &line[i + 1..]),
        None => ("", line),
    }
}

/// The key and value of the rest of a line after its prefix: the trimmed text
/// before the first `=` without a leading `--`, and the trimmed rest. None when
/// there is no `=` or the key is empty.
pub fn key_value(body: &str) -> Option<(String, String)> {
    let (key, value) = body.split_once('=')?;
    let key = key.trim();
    let key = key.strip_prefix("--").unwrap_or(key);
    (!key.is_empty()).then(|| (key.to_string(), value.trim().to_string()))
}

/// Whether a line is blank or a comment.
pub fn is_skipped(line: &str) -> bool {
    let t = line.trim();
    t.is_empty() || t.starts_with('#')
}

/// Read `top` (made absolute) and everything it includes.
pub fn read(top: &str, mode: &Mode) -> Result<Read, String> {
    let top = absolute(top);
    let mut out = Read::default();
    let mut stack = Vec::new();
    let mut tree = Include { file: top.clone(), ..Default::default() };
    read_file(&top, 0, mode, &mut stack, &mut out.entries, &mut tree)?;
    out.tree = tree;
    Ok(out)
}

fn read_file(
    path: &str,
    depth: usize,
    mode: &Mode,
    stack: &mut Vec<String>,
    entries: &mut Vec<Entry>,
    node: &mut Include,
) -> Result<(), String> {
    if depth > MAX_DEPTH {
        return Err(format!("Config include depth exceeded ({MAX_DEPTH}) while processing: {path}"));
    }
    if !Path::new(path).is_file() {
        return Err(format!("Config file not found: {path}"));
    }
    if stack.iter().any(|p| p == path) {
        return Err(format!("Circular config include detected: {path}"));
    }
    let text = std::fs::read_to_string(path).map_err(|_| format!("Config file not readable: {path}"))?;
    stack.push(path.to_string());
    let dir = dirname(path);
    for (index, line) in text.split('\n').enumerate() {
        let line = line.strip_suffix('\r').unwrap_or(line);
        if is_skipped(line) {
            continue;
        }
        if let Some((optional, target)) = include_target(line) {
            let target = join_norm(&dir, &target);
            let mut child = Include { file: target.clone(), line: index + 1, optional, ..Default::default() };
            if optional && missing(&target) {
                child.missing = true;
            } else {
                read_file(&target, depth + 1, mode, stack, entries, &mut child)?;
            }
            node.includes.push(child);
            continue;
        }
        let (prefix, body) = match mode {
            Mode::Program(prefixes) if prefixes.is_empty() => ("", line),
            Mode::Program(prefixes) => match prefixes.iter().find(|p| line.starts_with(p.as_str())) {
                Some(p) => (p.as_str(), &line[p.len()..]),
                None => continue,
            },
            Mode::Grouped => grouped_prefix(line),
        };
        let Some((key, value)) = key_value(body) else { continue };
        entries.push(Entry { prefix: prefix.to_string(), key, value, file: path.to_string(), line: index + 1 });
    }
    stack.pop();
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn splits_lines() {
        assert_eq!(grouped_prefix("matcher:url=http://x:1"), ("matcher:", "url=http://x:1"));
        assert_eq!(grouped_prefix("url=unix:/run/s"), ("", "url=unix:/run/s"));
        assert_eq!(key_value(" --a = b c "), Some(("a".into(), "b c".into())));
        assert_eq!(key_value("novalue"), None);
        assert_eq!(key_value(" = x"), None);
        assert_eq!(include_target("  @include? 'a b.cfg'"), Some((true, "a b.cfg".into())));
        assert_eq!(include_target("@include x"), Some((false, "x".into())));
        assert_eq!(include_target("@includex y"), None);
        assert_eq!(join_norm("/a/b", "../c/./d"), "/a/c/d");
        assert_eq!(join_norm("/a", "/x/y"), "/x/y");
    }
}
