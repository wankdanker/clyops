//! clyops — declarative CLI parsing. Behavior follows `spec/SPEC.md`.
//!
//! ```no_run
//! use clyops::Cli;
//!
//! let mut cli = Cli::new();
//! cli.arg("input", "Input file", "", "path");
//! cli.opt("PORT", "port", "p", "8080", "Server port").group("Network").rule("port");
//! cli.opt("VERBOSE", "verbose", "v", "flag", "Verbose output");
//! let args = cli.run();
//! println!("{} {} {}", args.str("input"), args.int("PORT"), args.bool("VERBOSE"));
//! ```

mod completions;

use regex::Regex;
use std::collections::{HashMap, HashSet};
use std::fmt::Write as _;
use std::io::{IsTerminal, Write as _};
use std::path::Path;
use std::sync::atomic::{AtomicBool, Ordering};

// ---------------------------------------------------------------------------
// Values
// ---------------------------------------------------------------------------

/// A resolved, typed value.
#[derive(Debug, Clone, PartialEq)]
pub enum Value {
    /// No value was supplied.
    Null,
    /// Boolean flag or bool-rule value.
    Bool(bool),
    /// Signed integer produced by int or port validation.
    Int(i64),
    /// Floating-point value.
    Float(f64),
    /// String value.
    Str(String),
    /// Values of an array option or variadic argument.
    List(Vec<Value>),
}

impl Value {
    /// Return the string, or None for another variant.
    pub fn as_str(&self) -> Option<&str> {
        if let Value::Str(s) = self {
            Some(s)
        } else {
            None
        }
    }
    /// Return the integer, or None for another variant.
    pub fn as_int(&self) -> Option<i64> {
        if let Value::Int(n) = self {
            Some(*n)
        } else {
            None
        }
    }
    /// Return a float, converting Int values; None for nonnumeric variants.
    pub fn as_float(&self) -> Option<f64> {
        match self {
            Value::Float(f) => Some(*f),
            Value::Int(n) => Some(*n as f64),
            _ => None,
        }
    }
    /// Return the boolean, or None for another variant.
    pub fn as_bool(&self) -> Option<bool> {
        if let Value::Bool(b) = self {
            Some(*b)
        } else {
            None
        }
    }
    /// Return list elements, or an empty slice for another variant.
    pub fn as_list(&self) -> &[Value] {
        if let Value::List(l) = self {
            l
        } else {
            &[]
        }
    }
    /// Whether this is an unset value.
    pub fn is_null(&self) -> bool {
        matches!(self, Value::Null)
    }
}

/// Resolved values keyed by option var and argument name, in registration order.
#[derive(Debug, Clone, Default)]
pub struct Values(Vec<(String, Value)>);

static NULL: Value = Value::Null;

impl Values {
    /// The value for `name`, or `Value::Null` when unknown or unset.
    pub fn get(&self, name: &str) -> &Value {
        self.0.iter().find(|(k, _)| k == name).map(|(_, v)| v).unwrap_or(&NULL)
    }
    /// String value, or "" when unset.
    pub fn str(&self, name: &str) -> &str {
        self.get(name).as_str().unwrap_or("")
    }
    /// Integer value (int*/port rules), or 0 when unset.
    pub fn int(&self, name: &str) -> i64 {
        self.get(name).as_int().unwrap_or(0)
    }
    /// Number value (float*/int* rules), or 0.0 when unset.
    pub fn float(&self, name: &str) -> f64 {
        self.get(name).as_float().unwrap_or(0.0)
    }
    /// Boolean value (flags, bool rule), or false when unset.
    pub fn bool(&self, name: &str) -> bool {
        self.get(name).as_bool().unwrap_or(false)
    }
    /// List of strings (array options, variadics).
    pub fn strs(&self, name: &str) -> Vec<&str> {
        self.get(name).as_list().iter().filter_map(Value::as_str).collect()
    }
    /// Iterate over resolved name/value pairs in registration order.
    pub fn iter(&self) -> impl Iterator<Item = (&str, &Value)> {
        self.0.iter().map(|(k, v)| (k.as_str(), v))
    }
    fn set(&mut self, name: &str, value: Value) {
        self.0.push((name.to_string(), value));
    }
}

// ---------------------------------------------------------------------------
// Minimal JSON writer (pretty, two-space indent)
// ---------------------------------------------------------------------------

enum Json {
    Null,
    Bool(bool),
    Num(String),
    Str(String),
    Arr(Vec<Json>),
    Obj(Vec<(&'static str, Json)>),
    Map(Vec<(String, Json)>),
    // JSON text written as given (a declared fd schema).
    Raw(String),
}

fn json_str(s: &str, out: &mut String) {
    out.push('"');
    for c in s.chars() {
        match c {
            '"' => out.push_str("\\\""),
            '\\' => out.push_str("\\\\"),
            '\n' => out.push_str("\\n"),
            '\r' => out.push_str("\\r"),
            '\t' => out.push_str("\\t"),
            c if (c as u32) < 0x20 => {
                let _ = write!(out, "\\u{:04x}", c as u32);
            }
            c => out.push(c),
        }
    }
    out.push('"');
}

impl Json {
    fn render(&self, depth: usize, out: &mut String) {
        let pad = |d: usize, out: &mut String| out.push_str(&"  ".repeat(d));
        match self {
            Json::Null => out.push_str("null"),
            Json::Bool(b) => out.push_str(if *b { "true" } else { "false" }),
            Json::Num(n) => out.push_str(n),
            Json::Raw(text) => out.push_str(text),
            Json::Str(s) => json_str(s, out),
            Json::Arr(items) if items.is_empty() => out.push_str("[]"),
            Json::Arr(items) => {
                out.push_str("[\n");
                for (i, item) in items.iter().enumerate() {
                    pad(depth + 1, out);
                    item.render(depth + 1, out);
                    out.push_str(if i + 1 < items.len() { ",\n" } else { "\n" });
                }
                pad(depth, out);
                out.push(']');
            }
            Json::Obj(_) | Json::Map(_) => {
                let entries: Vec<(&str, &Json)> = match self {
                    Json::Obj(e) => e.iter().map(|(k, v)| (*k, v)).collect(),
                    Json::Map(e) => e.iter().map(|(k, v)| (k.as_str(), v)).collect(),
                    _ => unreachable!(),
                };
                if entries.is_empty() {
                    out.push_str("{}");
                    return;
                }
                out.push_str("{\n");
                for (i, (k, v)) in entries.iter().enumerate() {
                    pad(depth + 1, out);
                    json_str(k, out);
                    out.push_str(": ");
                    v.render(depth + 1, out);
                    out.push_str(if i + 1 < entries.len() { ",\n" } else { "\n" });
                }
                pad(depth, out);
                out.push('}');
            }
        }
    }

    fn pretty(&self) -> String {
        let mut out = String::new();
        self.render(0, &mut out);
        out
    }

    fn from_value(v: &Value) -> Json {
        match v {
            Value::Null => Json::Null,
            Value::Bool(b) => Json::Bool(*b),
            Value::Int(n) => Json::Num(n.to_string()),
            Value::Float(f) => Json::Num(if f.is_finite() { format!("{f}") } else { "null".into() }),
            Value::Str(s) => Json::Str(s.clone()),
            Value::List(l) => Json::Arr(l.iter().map(Json::from_value).collect()),
        }
    }
}

// ---------------------------------------------------------------------------
// Logging
// ---------------------------------------------------------------------------

static SILENT: AtomicBool = AtomicBool::new(false);

/// Suppress info/warn/error/success output (die and parse errors still print).
pub fn set_silent(value: bool) {
    SILENT.store(value, Ordering::Relaxed);
}

#[cfg(unix)]
fn timestamp() -> String {
    // Local time via the C library; the leading fields of `struct tm` are the
    // same on every Unix we target.
    #[repr(C)]
    struct Tm {
        sec: i32,
        min: i32,
        hour: i32,
        mday: i32,
        mon: i32,
        year: i32,
        wday: i32,
        yday: i32,
        isdst: i32,
        gmtoff: i64,
        zone: *const i8,
    }
    extern "C" {
        fn time(t: *mut i64) -> i64;
        fn localtime_r(t: *const i64, tm: *mut Tm) -> *mut Tm;
    }
    let mut tm =
        Tm { sec: 0, min: 0, hour: 0, mday: 0, mon: 0, year: 0, wday: 0, yday: 0, isdst: 0, gmtoff: 0, zone: std::ptr::null() };
    unsafe {
        let now = time(std::ptr::null_mut());
        localtime_r(&now, &mut tm);
    }
    format!("{:04}-{:02}-{:02} {:02}:{:02}:{:02}", tm.year + 1900, tm.mon + 1, tm.mday, tm.hour, tm.min, tm.sec)
}

#[cfg(not(unix))]
fn timestamp() -> String {
    // UTC without a date library: civil-from-days (Howard Hinnant).
    let secs = std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).map(|d| d.as_secs() as i64).unwrap_or(0);
    let (days, rem) = (secs.div_euclid(86400), secs.rem_euclid(86400));
    let z = days + 719468;
    let era = z.div_euclid(146097);
    let doe = z - era * 146097;
    let yoe = (doe - doe / 1460 + doe / 36524 - doe / 146096) / 365;
    let doy = doe - (365 * yoe + yoe / 4 - yoe / 100);
    let mp = (5 * doy + 2) / 153;
    let d = doy - (153 * mp + 2) / 5 + 1;
    let m = if mp < 10 { mp + 3 } else { mp - 9 };
    let y = yoe + era * 400 + if m <= 2 { 1 } else { 0 };
    format!("{y:04}-{m:02}-{d:02} {:02}:{:02}:{:02}", rem / 3600, rem / 60 % 60, rem % 60)
}

fn emit(level: &str, msg: &str, force: bool) {
    if !force && (SILENT.load(Ordering::Relaxed) || std::env::var("CLYOPS_SILENT").as_deref() == Ok("true")) {
        return;
    }
    let mut tag = level.to_string();
    if std::io::stderr().is_terminal() && std::env::var_os("NO_COLOR").is_none() {
        let color = match level {
            "info" => "1;37",
            "warning" => "0;33",
            "success" => "0;32",
            _ => "0;31",
        };
        tag = format!("\x1b[{color}m{level}\x1b[0m");
    }
    let _ = writeln!(std::io::stderr(), "{} [{}] {}", timestamp(), tag, msg);
}

/// Write an informational message to stderr unless silent.
pub fn info(msg: &str) {
    emit("info", msg, false)
}
/// Write a warning to stderr unless silent.
pub fn warn(msg: &str) {
    emit("warning", msg, false)
}
/// Write an error message to stderr unless silent.
pub fn error(msg: &str) {
    emit("error", msg, false)
}
/// Write a success message to stderr unless silent.
pub fn success(msg: &str) {
    emit("success", msg, false)
}

/// Print an error and exit with `code`. Never suppressed.
pub fn die(code: i32, msg: &str) -> ! {
    emit("error", msg, true);
    std::process::exit(code)
}

// ---------------------------------------------------------------------------
// Rules
// ---------------------------------------------------------------------------

fn re(pattern: &str) -> Regex {
    Regex::new(pattern).expect("built-in pattern")
}

fn full(pattern: &str, value: &str) -> bool {
    re(&format!("^(?:{pattern})$")).is_match(value)
}

fn bool_word(value: &str) -> Option<bool> {
    match value.to_ascii_lowercase().as_str() {
        "true" | "yes" | "1" | "on" => Some(true),
        "false" | "no" | "0" | "off" => Some(false),
        _ => None,
    }
}

const FIXED_RULES: &[&str] = &[
    "int",
    "float",
    "string",
    "path",
    "ip",
    "hostname",
    "url",
    "port",
    "email",
    "uuid",
    "json",
    "bool",
    "date:YYYY-MM-DD",
    "file:exists",
    "file:readable",
    "file:writable",
    "file:executable",
    "dir:exists",
    "dir:writable",
];

fn known_rule(rule: &str) -> bool {
    rule.is_empty()
        || FIXED_RULES.contains(&rule)
        || full(r"int:(\d+-\d*|-\d+)", rule)
        || full(r"float:(\d*\.?\d+-(\d*\.?\d+)?|-\d*\.?\d+)", rule)
        || full(r"string:(\d+|\d+-\d*|-\d+)", rule)
        || (rule.starts_with("choice:") && rule.len() > 7)
        || (rule.starts_with("regex:") && rule.len() > 6 && Regex::new(&rule[6..]).is_ok())
        || (rule.starts_with("json:") && rule.len() > 5 && (!rule.starts_with("json:{") || is_json(&rule[5..])))
}

/// The JSON Schema a `json:SCHEMA` rule names (spec section 5), as JSON text, or
/// None: inline JSON, `{"$ref": URL}`, or a file read relative to `root`. A file
/// that can't be read or isn't JSON is a warning and None.
fn rule_schema(rule: &str, root: &str, name: &str) -> Option<String> {
    let spec = rule.strip_prefix("json:")?;
    if spec.starts_with('{') {
        return Some(spec.to_string());
    }
    if re("^[A-Za-z][A-Za-z0-9+.-]+:").is_match(spec) {
        let mut text = String::new();
        Json::Obj(vec![("$ref", Json::Str(spec.to_string()))]).render(0, &mut text);
        return Some(text);
    }
    let path = join_norm(root, spec);
    match std::fs::read_to_string(&path) {
        Ok(text) if is_json(&text) => Some(text),
        _ => {
            emit("warning", &format!("{name} schema is not a readable JSON file: {path}"), true);
            None
        }
    }
}

fn bounds(rule: &str) -> (&str, &str) {
    let range = &rule[rule.find(':').map_or(0, |i| i + 1)..];
    range.split_once('-').unwrap_or((range, ""))
}

fn is_path_rule(rule: &str) -> bool {
    rule == "path" || rule.starts_with("file:") || rule.starts_with("dir:")
}

/// Help text for a validation rule (spec section 5).
pub fn describe_rule(rule: &str) -> String {
    let fixed = match rule {
        "int" => "integer",
        "float" => "number",
        "string" => "text",
        "path" => "path",
        "ip" => "IP address",
        "hostname" => "hostname",
        "url" => "URL",
        "port" => "port: 1-65535",
        "email" => "email address",
        "uuid" => "UUID",
        "json" => "JSON",
        "bool" => "true/false, yes/no, 1/0, on/off",
        "date:YYYY-MM-DD" => "date: YYYY-MM-DD",
        "file:exists" => "existing file",
        "file:readable" => "readable file",
        "file:writable" => "writable file",
        "file:executable" => "executable",
        "dir:exists" => "existing directory",
        "dir:writable" => "writable directory",
        _ => "",
    };
    if !fixed.is_empty() {
        return fixed.to_string();
    }
    for (prefix, noun, suffix) in [("int:", "integer", ""), ("float:", "number", ""), ("string:", "text", " chars")] {
        if let Some(range) = rule.strip_prefix(prefix) {
            if !range.contains('-') {
                return format!("{noun}: {range}{suffix}");
            }
            let (lo, hi) = bounds(rule);
            return match (lo.is_empty(), hi.is_empty()) {
                (false, false) => format!("{noun}: {lo}-{hi}{suffix}"),
                (false, true) => format!("{noun}: >={lo}{suffix}"),
                _ => format!("{noun}: <={hi}{suffix}"),
            };
        }
    }
    if let Some(c) = rule.strip_prefix("choice:") {
        return format!("choices: {}", c.split(',').collect::<Vec<_>>().join(", "));
    }
    if let Some(p) = rule.strip_prefix("regex:") {
        return format!("pattern: {p}");
    }
    if let Some(p) = rule.strip_prefix("json:") {
        return if p.starts_with('{') { "JSON".to_string() } else { format!("JSON: {p}") };
    }
    rule.to_string()
}

#[cfg(unix)]
fn access(path: &str, mode: i32) -> bool {
    extern "C" {
        fn access(path: *const std::os::raw::c_char, mode: std::os::raw::c_int) -> std::os::raw::c_int;
    }
    match std::ffi::CString::new(path) {
        Ok(c) => unsafe { access(c.as_ptr(), mode) == 0 },
        Err(_) => false,
    }
}

#[cfg(not(unix))]
fn access(path: &str, mode: i32) -> bool {
    match std::fs::metadata(path) {
        Ok(m) => mode != W_OK || !m.permissions().readonly(),
        Err(_) => false,
    }
}

const R_OK: i32 = 4;
const W_OK: i32 = 2;
const X_OK: i32 = 1;

const JSON_MAX_DEPTH: usize = 512;

/// Whether `text` is exactly one JSON value, by the grammar in spec section 5.
pub fn is_json(text: &str) -> bool {
    let mut p = JsonGrammar { b: text.as_bytes(), i: 0 };
    if !p.value(0) {
        return false;
    }
    p.skip_space();
    p.i == p.b.len()
}

struct JsonGrammar<'a> {
    b: &'a [u8],
    i: usize,
}

impl JsonGrammar<'_> {
    fn at(&self, k: usize) -> u8 {
        self.b.get(k).copied().unwrap_or(0)
    }

    fn skip_space(&mut self) {
        while matches!(self.at(self.i), b' ' | b'\t' | b'\n' | b'\r') {
            self.i += 1;
        }
    }

    fn digits(&mut self) -> bool {
        let start = self.i;
        while self.at(self.i).is_ascii_digit() {
            self.i += 1;
        }
        self.i > start
    }

    fn string(&mut self) -> bool {
        self.i += 1;
        while self.i < self.b.len() {
            match self.b[self.i] {
                b'"' => {
                    self.i += 1;
                    return true;
                }
                c if c < 0x20 => return false,
                b'\\' => match self.at(self.i + 1) {
                    b'"' | b'\\' | b'/' | b'b' | b'f' | b'n' | b'r' | b't' => self.i += 2,
                    b'u' if (2..6).all(|k| self.at(self.i + k).is_ascii_hexdigit()) => self.i += 6,
                    _ => return false,
                },
                _ => self.i += 1,
            }
        }
        false
    }

    fn number(&mut self) -> bool {
        if self.at(self.i) == b'-' {
            self.i += 1;
        }
        match self.at(self.i) {
            b'0' => self.i += 1,
            b'1'..=b'9' => {
                self.digits();
            }
            _ => return false,
        }
        if self.at(self.i) == b'.' {
            self.i += 1;
            if !self.digits() {
                return false;
            }
        }
        if matches!(self.at(self.i), b'e' | b'E') {
            self.i += 1;
            if matches!(self.at(self.i), b'+' | b'-') {
                self.i += 1;
            }
            if !self.digits() {
                return false;
            }
        }
        true
    }

    fn value(&mut self, depth: usize) -> bool {
        self.skip_space();
        let c = self.at(self.i);
        match c {
            b'{' | b'[' => {
                if depth >= JSON_MAX_DEPTH {
                    return false;
                }
                let close = if c == b'{' { b'}' } else { b']' };
                self.i += 1;
                self.skip_space();
                if self.at(self.i) == close {
                    self.i += 1;
                    return true;
                }
                loop {
                    if c == b'{' {
                        self.skip_space();
                        if self.at(self.i) != b'"' || !self.string() {
                            return false;
                        }
                        self.skip_space();
                        if self.at(self.i) != b':' {
                            return false;
                        }
                        self.i += 1;
                    }
                    if !self.value(depth + 1) {
                        return false;
                    }
                    self.skip_space();
                    match self.at(self.i) {
                        b',' => self.i += 1,
                        x if x == close => {
                            self.i += 1;
                            return true;
                        }
                        _ => return false,
                    }
                }
            }
            b'"' => self.string(),
            b'-' | b'0'..=b'9' => self.number(),
            _ => {
                for word in [&b"true"[..], b"false", b"null"] {
                    if self.b[self.i..].starts_with(word) {
                        self.i += word.len();
                        return true;
                    }
                }
                false
            }
        }
    }
}

/// Whether a `file:executable` value names a program on PATH rather than a path (spec section 5).
pub fn is_bare_program(value: &str) -> bool {
    !(value.is_empty() || value.contains('/') || (cfg!(windows) && value.contains('\\')))
}

/// Whether `value` is a program: a bare name found on PATH, or a path to an executable regular file
/// (spec section 5).
pub fn is_executable(value: &str) -> bool {
    if !is_bare_program(value) {
        return is_executable_file(Path::new(value));
    }
    let mut exts = vec![String::new()];
    if cfg!(windows) {
        let pathext = std::env::var("PATHEXT").unwrap_or_else(|_| ".COM;.EXE;.BAT;.CMD".into());
        exts.extend(pathext.split(';').filter(|e| !e.is_empty()).map(String::from));
    }
    let path = std::env::var_os("PATH").unwrap_or_default();
    std::env::split_paths(&path)
        .filter(|dir| !dir.as_os_str().is_empty())
        .any(|dir| exts.iter().any(|ext| is_executable_file(&dir.join(format!("{value}{ext}")))))
}

// A regular file the user may run; without access(2) (Windows), one that exists.
fn is_executable_file(path: &Path) -> bool {
    path.is_file() && path.to_str().is_some_and(|p| access(p, X_OK))
}

// A path value resolved (spec section 6), except a bare program name, which stays as given.
fn resolve_value(rule: &str, value: &str, base: &str, search_dirs: &[String]) -> String {
    if rule == "file:executable" && is_bare_program(value) {
        value.to_string()
    } else {
        resolve_path(value, base, search_dirs)
    }
}

/// Validate `value` against `rule` and convert it to its typed form.
/// The error is the spec's error text.
pub fn validate(value: &str, rule: &str, name: &str) -> Result<Value, String> {
    let fail = |msg: String| Err(format!("{name} {msg}"));
    let check_bounds = |num: f64, (lo, hi): (&str, &str)| -> Result<(), String> {
        if !lo.is_empty() && num < lo.parse::<f64>().unwrap_or(f64::MIN) {
            return Err(format!("{name} must be >= {lo}, got {value}"));
        }
        if !hi.is_empty() && num > hi.parse::<f64>().unwrap_or(f64::MAX) {
            return Err(format!("{name} must be <= {hi}, got {value}"));
        }
        Ok(())
    };

    if rule == "int" || rule.starts_with("int:") {
        if !full("-?[0-9]+", value) {
            return fail(format!("must be an integer, got '{value}'"));
        }
        let num: i64 = value.parse().map_err(|_| format!("{name} must be an integer, got '{value}'"))?;
        if rule != "int" {
            check_bounds(num as f64, bounds(rule))?;
        }
        return Ok(Value::Int(num));
    }
    if rule == "float" || rule.starts_with("float:") {
        if !full(r"-?[0-9]*\.?[0-9]+", value) {
            return fail(format!("must be a number, got '{value}'"));
        }
        let num: f64 = value.parse().unwrap_or(0.0);
        if rule != "float" {
            check_bounds(num, bounds(rule))?;
        }
        return Ok(Value::Float(num));
    }
    if let Some(spec) = rule.strip_prefix("string:") {
        let len = value.chars().count();
        if !spec.contains('-') {
            if len != spec.parse::<usize>().unwrap_or(0) {
                return fail(format!("must be exactly {spec} characters, got {len}"));
            }
        } else {
            let (lo, hi) = bounds(rule);
            if !lo.is_empty() && len < lo.parse().unwrap_or(0) {
                return fail(format!("must be at least {lo} characters, got {len}"));
            }
            if !hi.is_empty() && len > hi.parse().unwrap_or(usize::MAX) {
                return fail(format!("must be at most {hi} characters, got {len}"));
            }
        }
        return Ok(Value::Str(value.into()));
    }
    if let Some(choices) = rule.strip_prefix("choice:") {
        if !choices.split(',').any(|c| c == value) {
            return fail(format!("must be one of: {}, got '{value}'", choices.split(',').collect::<Vec<_>>().join(", ")));
        }
        return Ok(Value::Str(value.into()));
    }
    if let Some(pattern) = rule.strip_prefix("regex:") {
        if !re(pattern).is_match(value) {
            return fail(format!("does not match required pattern, got '{value}'"));
        }
        return Ok(Value::Str(value.into()));
    }
    let rule = if rule.starts_with("json:") { "json" } else { rule };

    let ok = match rule {
        "bool" => {
            return match bool_word(value) {
                Some(b) => Ok(Value::Bool(b)),
                None => fail(format!("must be a boolean (true/false, yes/no, 1/0, on/off), got '{value}'")),
            }
        }
        "port" => {
            return match value.parse::<i64>() {
                Ok(p) if full("[0-9]+", value) && (1..=65535).contains(&p) => Ok(Value::Int(p)),
                _ => fail(format!("must be a valid port (1-65535), got '{value}'")),
            }
        }
        "ip" => full(r"([0-9]{1,3}\.){3}[0-9]{1,3}", value) || full("([0-9a-fA-F]{0,4}:){1,7}[0-9a-fA-F]{0,4}", value),
        "hostname" => full(r"[a-zA-Z0-9]([a-zA-Z0-9-]{0,61}[a-zA-Z0-9])?(\.[a-zA-Z0-9]([a-zA-Z0-9-]{0,61}[a-zA-Z0-9])?)*", value),
        "url" => full(r"https?://[a-zA-Z0-9.-]+(:[0-9]+)?(/(?s:.)*)?", value),
        "email" => full(r"[a-zA-Z0-9._%+-]+@[a-zA-Z0-9.-]+\.[a-zA-Z]{2,}", value),
        "uuid" => full("[0-9a-fA-F]{8}-[0-9a-fA-F]{4}-[0-9a-fA-F]{4}-[0-9a-fA-F]{4}-[0-9a-fA-F]{12}", value),
        "date:YYYY-MM-DD" => full("[0-9]{4}-[0-9]{2}-[0-9]{2}", value),
        "json" => is_json(value),
        _ => true,
    };
    if !ok {
        let what = match rule {
            "ip" => "must be a valid IP address".to_string(),
            "hostname" => "must be a valid hostname".to_string(),
            "url" => "must be a valid URL".to_string(),
            "email" => "must be a valid email address".to_string(),
            "uuid" => "must be a valid UUID".to_string(),
            "json" => "must be valid JSON".to_string(),
            _ => "must be in YYYY-MM-DD format".to_string(),
        };
        return fail(format!("{what}, got '{value}'"));
    }

    let p = Path::new(value);
    match rule {
        "file:exists" if !p.is_file() => return fail(format!("file does not exist: {value}")),
        "file:readable" if !access(value, R_OK) => return fail(format!("file is not readable: {value}")),
        "file:writable" => {
            if p.symlink_metadata().is_ok() {
                if !access(value, W_OK) {
                    return fail(format!("file is not writable: {value}"));
                }
            } else {
                let dir = dirname(value);
                if !Path::new(&dir).is_dir() || !access(&dir, W_OK) {
                    return fail(format!("directory is not writable: {dir}"));
                }
            }
        }
        "file:executable" if !is_executable(value) => return fail(format!("is not an executable: {value}")),
        "dir:exists" if !p.is_dir() => return fail(format!("directory does not exist: {value}")),
        "dir:writable" if !p.is_dir() || !access(value, W_OK) => {
            return fail(format!("directory does not exist or is not writable: {value}"))
        }
        _ => {}
    }
    Ok(Value::Str(value.into()))
}

// Windows path rules (spec section 6) apply when compiled for Windows. The helpers take the
// style as a parameter so both are tested on every platform.
const WINDOWS: bool = cfg!(windows);

fn is_sep(c: char, win: bool) -> bool {
    c == '/' || (win && c == '\\')
}

/// Split `path` into its absolute prefix and the rest. POSIX: `/`. Windows: a drive root
/// (`C:\`, `C:/`), a UNC share (`\\server\share\`), or a single leading separator. The prefix
/// is returned in its normalized form (`/` on POSIX, `\` separators on Windows).
fn split_root(path: &str, win: bool) -> Option<(String, &str)> {
    if !win {
        return path.strip_prefix('/').map(|rest| ("/".to_string(), rest));
    }
    let b = path.as_bytes();
    if b.len() >= 3 && b[0].is_ascii_alphabetic() && b[1] == b':' && is_sep(b[2] as char, true) {
        return Some((format!("{}:\\", &path[..1]), &path[3..]));
    }
    let mut chars = path.chars();
    if chars.next().is_some_and(|c| is_sep(c, true)) && chars.next().is_some_and(|c| is_sep(c, true)) {
        let mut parts = path[2..].splitn(3, |c| is_sep(c, true));
        if let (Some(server), Some(share)) = (parts.next(), parts.next()) {
            if !server.is_empty() && !share.is_empty() {
                return Some((format!("\\\\{server}\\{share}\\"), parts.next().unwrap_or("")));
            }
        }
    }
    path.strip_prefix(|c| is_sep(c, true)).map(|rest| ("\\".to_string(), rest))
}

fn is_absolute(path: &str, win: bool) -> bool {
    split_root(path, win).is_some()
}

fn dirname_in(path: &str, win: bool) -> String {
    if win {
        let (prefix, rest) = split_root(path, true).unwrap_or_default();
        return match rest.rfind(|c| is_sep(c, true)) {
            Some(i) => format!("{prefix}{}", &rest[..i]),
            None if !prefix.is_empty() => prefix,
            None => ".".into(),
        };
    }
    match path.rfind('/') {
        Some(0) => "/".into(),
        Some(i) => path[..i].into(),
        None => ".".into(),
    }
}

fn dirname(path: &str) -> String {
    dirname_in(path, WINDOWS)
}

/// Lexically join and normalize (no symlink resolution).
fn join_norm_in(base: &str, value: &str, win: bool) -> String {
    let joined = if is_absolute(value, win) { value.to_string() } else { format!("{base}/{value}") };
    let (prefix, rest) = match split_root(&joined, win) {
        Some((prefix, rest)) => (prefix, rest),
        None if win => (String::new(), joined.as_str()),
        None => ("/".to_string(), joined.as_str()),
    };
    let mut parts: Vec<&str> = Vec::new();
    for part in rest.split(|c| is_sep(c, win)) {
        match part {
            "" | "." => {}
            ".." => {
                parts.pop();
            }
            p => parts.push(p),
        }
    }
    format!("{prefix}{}", parts.join(if win { "\\" } else { "/" }))
}

fn join_norm(base: &str, value: &str) -> String {
    join_norm_in(base, value, WINDOWS)
}

/// Resolve a path value against `base` (spec section 6).
pub fn resolve_path(value: &str, base: &str, search_dirs: &[String]) -> String {
    resolve_path_in(value, base, search_dirs, WINDOWS)
}

fn resolve_path_in(value: &str, base: &str, search_dirs: &[String], win: bool) -> String {
    if value.is_empty() || ["-", "disabled", "optional"].contains(&value) || is_absolute(value, win) {
        return value.to_string();
    }
    if re("^[A-Za-z][A-Za-z0-9+.-]+:").is_match(value) {
        return value.to_string();
    }
    let from_base = join_norm_in(base, value, win);
    let v = if win { value.replace('\\', "/") } else { value.to_string() };
    let bare = !(v == "." || v == ".." || v.starts_with("./") || v.starts_with("../"));
    if bare && !search_dirs.is_empty() && !Path::new(&from_base).exists() {
        for dir in search_dirs {
            let candidate = join_norm_in(dir, value, win);
            if Path::new(&candidate).exists() {
                return candidate;
            }
        }
    }
    from_base
}

/// Greedy word wrap that keeps existing line breaks (spec section 7).
pub fn wrap_text(text: &str, width: usize) -> Vec<String> {
    let mut out = Vec::new();
    for original in text.split('\n') {
        let original = original.strip_suffix('\r').unwrap_or(original);
        let mut line = String::new();
        let mut any = false;
        for word in original.split_whitespace() {
            any = true;
            if line.is_empty() {
                line = word.to_string();
            } else if line.chars().count() + 1 + word.chars().count() <= width {
                line.push(' ');
                line.push_str(word);
            } else {
                out.push(std::mem::replace(&mut line, word.to_string()));
            }
        }
        out.push(if any { line } else { String::new() });
    }
    out
}

fn command_available(cmd: &str, path_var: &str) -> bool {
    let is_exec = |p: &Path| -> bool {
        match p.metadata() {
            #[cfg(unix)]
            Ok(m) => m.is_file() && std::os::unix::fs::PermissionsExt::mode(&m.permissions()) & 0o111 != 0,
            #[cfg(not(unix))]
            Ok(m) => m.is_file(),
            Err(_) => false,
        }
    };
    if cmd.contains('/') {
        return is_exec(Path::new(cmd));
    }
    std::env::split_paths(path_var).any(|dir| is_exec(&dir.join(cmd)))
}

fn completion_kind(rule: &str, dirs: &[String]) -> (&'static str, String) {
    if rule == "file:executable" {
        ("command", dirs.join(":"))
    } else if rule == "path" || rule.starts_with("file:") {
        ("file", dirs.join(":"))
    } else if rule.starts_with("dir:") {
        ("dir", dirs.join(":"))
    } else if let Some(c) = rule.strip_prefix("choice:") {
        ("choice", c.to_string())
    } else if rule == "bool" {
        ("choice", "true,false".into())
    } else if rule == "hostname" || rule == "ip" {
        ("host", String::new())
    } else if rule.is_empty() {
        ("default", String::new())
    } else {
        ("none", String::new())
    }
}

/// What a completer is asked for (spec section 9.2).
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct CompleteRequest {
    /// The words typed after the program's command words.
    pub words: Vec<String>,
    /// The text being completed; empty for shell completion.
    pub prefix: String,
    /// The most values wanted; 0 means no limit.
    pub limit: usize,
    /// How many matching values to skip.
    pub offset: usize,
}

/// A page of values (spec section 9.3).
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct ValuesPage {
    /// The values, at most the limit asked for.
    pub values: Vec<String>,
    /// Whether values beyond the limit were left out.
    pub more: bool,
}

/// What a completer returns: the values, or an error that keeps the rule's shell completion and
/// makes `--complete-values` fail (spec section 9.2).
pub type CompleteResult = Result<Vec<String>, Box<dyn std::error::Error>>;

type CompleterFn = dyn Fn(&CompleteRequest) -> CompleteResult + Send + Sync;

/// A registered completer (spec section 9.2): the function, and whether it pages itself.
#[derive(Clone)]
struct Completer {
    f: std::sync::Arc<CompleterFn>,
    paged: bool,
}

// A completer only runs inside `catch_unwind` (with `AssertUnwindSafe`), so it doesn't take
// unwind safety away from `Cli`.
impl std::panic::UnwindSafe for Completer {}
impl std::panic::RefUnwindSafe for Completer {}

impl std::fmt::Debug for Completer {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str(if self.paged { "Completer(paged)" } else { "Completer" })
    }
}

/// The completion records' request limit (spec section 9.2).
const SHELL_COMPLETION_LIMIT: usize = 1000;

/// Ask a completer for a page of values (spec section 9.2): the library pages unless the
/// completer was registered as paged. `shell` also drops values the completion scripts would
/// split. `None` when the completer returns an error or panics.
fn list_values(c: &Completer, words: &[String], prefix: &str, limit: usize, offset: usize, shell: bool) -> Option<ValuesPage> {
    let request = if c.paged {
        CompleteRequest { words: words.to_vec(), prefix: prefix.to_string(), limit: limit.saturating_add(1), offset }
    } else {
        CompleteRequest { words: words.to_vec(), prefix: prefix.to_string(), limit: 0, offset: 0 }
    };
    let list = match std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| (c.f)(&request))) {
        Ok(Ok(list)) => list,
        _ => return None,
    };
    let mut seen = HashSet::new();
    let mut values: Vec<String> = list
        .into_iter()
        .filter(|v| !(v.is_empty() || shell && v.contains([',', ' ', '\t', '\r', '\n'])) && seen.insert(v.clone()))
        .collect();
    if !c.paged {
        values = values.into_iter().filter(|v| v.starts_with(prefix)).skip(offset).collect();
    }
    let more = values.len() > limit;
    values.truncate(limit);
    Some(ValuesPage { values, more })
}

/// The kind and values of a completion record, asking the completer first (spec section 9.2).
/// A completer that returns an error or panics keeps the rule's kind and values.
fn completion_record(rule: &str, dirs: &[String], completer: Option<&Completer>, words: &[String]) -> (&'static str, String) {
    if let Some(page) = completer.and_then(|c| list_values(c, words, "", SHELL_COMPLETION_LIMIT, 0, true)) {
        return ("choice", page.values.join(","));
    }
    completion_kind(rule, dirs)
}

// ---------------------------------------------------------------------------
// Cli
// ---------------------------------------------------------------------------

#[derive(Debug, Clone, Copy, PartialEq)]
enum Kind {
    Flag,
    Value,
    Array,
}

#[derive(Debug, Clone)]
struct Opt {
    var: String,
    long: String,
    short: String,
    kind: Kind,
    default: String,
    required: bool,
    description: String,
    group: String,
    rule: String,
    search_dirs: Vec<String>,
    secret: bool,
    completer: Option<Completer>,
}

impl Opt {
    fn label(&self) -> String {
        let head =
            if self.short.is_empty() { format!("    --{}", self.long) } else { format!("-{}, --{}", self.short, self.long) };
        if self.kind == Kind::Flag {
            head
        } else {
            head + "=<value>"
        }
    }
    fn bool_like(&self) -> bool {
        self.kind == Kind::Flag || ["bool", "choice:true,false", "choice:false,true"].contains(&self.rule.as_str())
    }
}

#[derive(Debug, Clone)]
struct Arg {
    name: String,
    description: String,
    default: String,
    rule: String,
    variadic: bool,
    completer: Option<Completer>,
}

#[derive(Debug, Clone)]
enum Raw {
    One(String),
    Many(Vec<String>),
}

/// Outcome of [`Cli::parse`].
#[derive(Debug, Clone, PartialEq)]
pub enum Parsed {
    /// Parsing succeeded; read resolved values from the CLI.
    Ok,
    /// Help was requested; the caller decides how to display it.
    Help,
    /// Parsing failed; contains the message and help-display policy.
    Error {
        /// Human-readable failure message.
        message: String,
        /// Whether usage should accompany the error.
        show_usage: bool,
        /// Extra details, such as installation hints for missing commands.
        detail: Vec<String>,
    },
}

impl Parsed {
    fn err(message: String) -> Parsed {
        Parsed::Error { message, show_usage: true, detail: Vec::new() }
    }
}

/// A declared role: a stream on a descriptor the runner chooses (spec sections 1.3 and 14).
#[derive(Debug, Clone)]
struct RoleDecl {
    name: String,
    output: bool,
    description: String,
    content_type: String,
    schema: Option<String>,
}

/// Handle returned by [`Cli::role`] for its optional schema on the same line.
pub struct RoleRef<'a> {
    cli: &'a mut Cli,
    index: usize,
}

impl<'a> RoleRef<'a> {
    /// JSON Schema, as JSON text, that each document or line of the role matches.
    pub fn schema(self, schema: &str) -> Self {
        self.cli.roles[self.index].schema = Some(schema.to_string());
        self
    }
}

/// Handle returned by [`Cli::opt`] and friends for optional settings on the same line.
pub struct OptRef<'a> {
    cli: &'a mut Cli,
    index: usize,
}

impl<'a> OptRef<'a> {
    /// Help section (default "Options").
    pub fn group(self, group: &str) -> Self {
        self.cli.options[self.index].group = group.to_string();
        self
    }
    /// Validation rule (spec section 5); `secret` or `secret:RULE` marks a secret
    /// (spec section 1.5). Panics on an unknown rule.
    pub fn rule(self, rule: &str) -> Self {
        let long = self.cli.options[self.index].long.clone();
        let (secret, rule) = match rule.strip_prefix("secret") {
            Some("") => (true, ""),
            Some(r) if r.starts_with(':') => (true, &r[1..]),
            _ => (false, rule),
        };
        if !known_rule(rule) {
            panic!("Unknown validation rule '{rule}' for --{long}");
        }
        self.cli.options[self.index].rule = rule.to_string();
        self.cli.options[self.index].secret = secret;
        self
    }
}

/// Handle returned by [`Cli::arg`] for an optional rule on the same line.
pub struct ArgRef<'a> {
    cli: &'a mut Cli,
    index: usize,
}

impl<'a> ArgRef<'a> {
    /// Set a positional validation rule. Panics if the rule is unknown; returns this argument handle.
    pub fn rule(self, rule: &str) -> Self {
        let name = self.cli.args[self.index].name.clone();
        if !known_rule(rule) {
            panic!("Unknown validation rule '{rule}' for {name}");
        }
        self.cli.args[self.index].rule = rule.to_string();
        self
    }
}

#[derive(Debug, Clone)]
/// A program CLI. Register options and arguments before parsing; registration errors panic.
pub struct Cli {
    name: String,
    root: String,
    cwd: String,
    env: HashMap<String, String>,
    description: String,
    epilog: String,
    options: Vec<Opt>,
    args: Vec<Arg>,
    commands: Vec<(String, String, String)>,
    config_option: String,
    config_prefixes: Vec<String>,
    raw: HashMap<String, Raw>,
    arg_raw: HashMap<String, Raw>,
    sources: HashMap<String, &'static str>,
    config: HashMap<String, (String, String)>,
    values: Values,
    effects: Vec<String>,
    stdin: Option<(String, String)>,
    stdout: Option<(String, String)>,
    roles: Vec<RoleDecl>,
    // CLYOPS_FDS as read by the first parse (spec section 14).
    fd_map: Option<HashMap<String, i32>>,
    constraints: Vec<(&'static str, Vec<String>)>,
    children: Vec<Cli>,
    word: String,
    // The ancestors' option names, for checking relationships at registration.
    inherited: Vec<String>,
    // The command selected by the last parse, as indexes into `children`.
    selected: Vec<usize>,
}

impl Default for Cli {
    fn default() -> Self {
        Self::new()
    }
}

impl Cli {
    /// A CLI named after `argv[0]`, rooted at the current directory, reading the process environment.
    pub fn new() -> Cli {
        let name = std::env::args().next().map(|a| a.rsplit('/').next().unwrap_or("").to_string()).unwrap_or_default();
        let cwd = std::env::current_dir().map(|p| p.to_string_lossy().into_owned()).unwrap_or_else(|_| "/".into());
        Cli {
            name,
            root: cwd.clone(),
            cwd,
            env: std::env::vars().collect(),
            description: String::new(),
            epilog: String::new(),
            options: Vec::new(),
            args: Vec::new(),
            commands: Vec::new(),
            config_option: String::new(),
            config_prefixes: Vec::new(),
            raw: HashMap::new(),
            arg_raw: HashMap::new(),
            sources: HashMap::new(),
            config: HashMap::new(),
            values: Values::default(),
            effects: Vec::new(),
            stdin: None,
            stdout: None,
            roles: Vec::new(),
            fd_map: None,
            constraints: Vec::new(),
            children: Vec::new(),
            word: String::new(),
            inherited: Vec::new(),
            selected: Vec::new(),
        }
    }

    /// Program name shown in usage.
    pub fn name(&mut self, name: &str) -> &mut Self {
        self.name = name.into();
        self
    }
    /// Base directory for default/env path values and search dirs (relative to cwd).
    pub fn root(&mut self, root: &str) -> &mut Self {
        self.root = join_norm(&self.cwd, root);
        self
    }
    /// Directory command-line paths are relative to.
    pub fn cwd(&mut self, cwd: &str) -> &mut Self {
        self.cwd = cwd.into();
        self
    }
    /// Replace the environment options are read from.
    pub fn env<I: IntoIterator<Item = (String, String)>>(&mut self, env: I) -> &mut Self {
        self.env = env.into_iter().collect();
        self
    }
    /// Set the description below the usage line and return this CLI.
    pub fn description(&mut self, text: &str) -> &mut Self {
        self.description = text.into();
        self
    }
    /// Set the final help text and return this CLI.
    pub fn epilog(&mut self, text: &str) -> &mut Self {
        self.epilog = text.into();
        self
    }

    /// What running the program does: read-only, idempotent, destructive, network.
    pub fn effects(&mut self, effects: &[&str]) -> &mut Self {
        for e in effects {
            if !["read-only", "idempotent", "destructive", "network"].contains(e) {
                panic!("Unknown effect '{e}'");
            }
        }
        self.effects = effects.iter().map(|e| e.to_string()).collect();
        self
    }
    /// What the program reads on stdin; `content_type` is a MIME type or a comma-separated list.
    pub fn stdin(&mut self, description: &str, content_type: &str) -> &mut Self {
        self.stdin = Some((description.into(), content_type.into()));
        self
    }
    /// What the program writes on stdout; undeclared means text.
    pub fn stdout(&mut self, description: &str, content_type: &str) -> &mut Self {
        self.stdout = Some((description.into(), content_type.into()));
        self
    }
    /// Declare a role (spec section 1.3): a stream the program writes (`"out"`) or reads (`"in"`) on a
    /// descriptor its runner chooses; set its schema on the returned handle. `name` is `meta`,
    /// `progress`, `log`, `result` or another agreed name. Panics on an invalid or duplicate name, or
    /// another direction.
    pub fn role(&mut self, name: &str, direction: &str, description: &str, content_type: &str) -> RoleRef<'_> {
        let valid = name.chars().next().is_some_and(|c| c.is_ascii_alphabetic())
            && name.chars().all(|c| c.is_ascii_alphanumeric() || "_.-".contains(c));
        if !valid {
            panic!("Invalid role name '{name}'");
        }
        if direction != "in" && direction != "out" {
            panic!("Unknown role direction '{direction}'");
        }
        if self.roles.iter().any(|r| r.name == name) {
            panic!("Duplicate role '{name}'");
        }
        self.roles.push(RoleDecl {
            name: name.into(),
            output: direction == "out",
            description: description.into(),
            content_type: content_type.into(),
            schema: None,
        });
        let index = self.roles.len() - 1;
        RoleRef { cli: self, index }
    }

    /// The declared role, searching the selected command then its ancestors.
    fn find_role(&self, name: &str) -> Option<&RoleDecl> {
        self.chain().into_iter().find_map(|node| node.roles.iter().find(|r| r.name == name))
    }

    /// Read `CLYOPS_FDS` on the first parse, then remove it from the process environment.
    fn read_fd_mapping(&mut self) {
        if self.fd_map.is_some() {
            return;
        }
        let raw = self.env.get("CLYOPS_FDS").cloned();
        self.fd_map = Some(parse_fd_mapping(raw.as_deref().unwrap_or(""), true));
        if raw.is_some() && std::env::var("CLYOPS_FDS").ok() == raw {
            std::env::remove_var("CLYOPS_FDS");
        }
    }

    /// The descriptor `CLYOPS_FDS` maps to `name`, when it is open.
    fn mapped_fd(&self, name: &str) -> Option<i32> {
        // Before a parse, read the environment without keeping it.
        let fd = match &self.fd_map {
            Some(map) => *map.get(name)?,
            None => *parse_fd_mapping(self.env.get("CLYOPS_FDS").map(String::as_str).unwrap_or(""), false).get(name)?,
        };
        (cfg!(unix) && Path::new(&format!("/dev/fd/{fd}")).exists()).then_some(fd)
    }

    /// Warn about each role the selected chain declares that `CLYOPS_FDS` maps to a closed descriptor.
    fn warn_unopened_roles(&self) {
        let mut seen = HashSet::new();
        for node in self.chain() {
            for role in &node.roles {
                if !seen.insert(role.name.as_str()) {
                    continue;
                }
                let mapped = self.fd_map.as_ref().and_then(|m| m.get(&role.name)).copied();
                if let Some(fd) = mapped.filter(|_| self.mapped_fd(&role.name).is_none()) {
                    warn(&format!("CLYOPS_FDS maps '{}' to {fd}, but descriptor {fd} isn't open", role.name));
                }
            }
        }
    }

    /// The descriptor for a declared role when `CLYOPS_FDS` maps it and it is open, else `None`
    /// (spec section 14).
    pub fn fd_open(&self, name: &str) -> Option<i32> {
        self.find_role(name)?;
        self.mapped_fd(name)
    }

    /// Write `text` and a newline (unless it ends with one) to a declared `"out"` role (spec section
    /// 14). Does nothing when the runner didn't map it; write errors are ignored. Panics when `name`
    /// isn't declared or is an input.
    pub fn emit(&self, name: &str, text: &str) {
        let decl = self.find_role(name).unwrap_or_else(|| panic!("Unknown role '{name}'"));
        if !decl.output {
            panic!("Role '{name}' is not an output");
        }
        let Some(fd) = self.mapped_fd(name) else { return };
        let mut line = text.to_string();
        if !line.ends_with('\n') {
            line.push('\n');
        }
        write_fd(fd, line.as_bytes());
    }

    /// The `CLYOPS_FDS` value passing these roles on to a program this one starts (spec section 14).
    pub fn forward_fds(&self, names: &[&str]) -> String {
        names.iter().filter_map(|n| self.mapped_fd(n).map(|fd| format!("{n}:{fd}"))).collect::<Vec<_>>().join(",")
    }

    /// At most one of these options may be given.
    pub fn exclusive(&mut self, longs: &[&str]) -> &mut Self {
        self.add_constraint("exclusive", longs.iter().copied())
    }
    /// When `long` is given, the others must be too.
    pub fn requires(&mut self, long: &str, longs: &[&str]) -> &mut Self {
        self.add_constraint("requires", std::iter::once(long).chain(longs.iter().copied()))
    }
    /// At least one of these options must be given.
    pub fn one_of(&mut self, longs: &[&str]) -> &mut Self {
        self.add_constraint("oneOf", longs.iter().copied())
    }

    fn add_constraint<'a>(&mut self, kind: &'static str, longs: impl Iterator<Item = &'a str>) -> &mut Self {
        let longs: Vec<String> = longs.map(String::from).collect();
        for long in &longs {
            if !self.options.iter().any(|o| &o.long == long) && !self.inherited.contains(long) {
                panic!("Unknown option --{long} in constraint");
            }
        }
        self.constraints.push((kind, longs));
        self
    }

    /// Register a command (spec section 1.7) and return it, to register its options and arguments on.
    pub fn command(&mut self, name: &str, description: &str) -> &mut Cli {
        if !self.args.is_empty() {
            panic!("Cannot mix commands and positional arguments");
        }
        if self.children.iter().any(|c| c.word == name) {
            panic!("Duplicate command {name}");
        }
        let mut child = Cli::new();
        child.name = format!("{} {name}", self.name);
        child.root = self.root.clone();
        child.cwd = self.cwd.clone();
        child.description = description.into();
        child.word = name.into();
        child.inherited = self.inherited.iter().cloned().chain(self.options.iter().map(|o| o.long.clone())).collect();
        self.children.push(child);
        self.children.last_mut().expect("just pushed")
    }

    /// The command words selected by the last parse, e.g. `["db", "migrate"]`.
    pub fn command_path(&self) -> Vec<String> {
        let mut node = self;
        let mut out = Vec::new();
        for &i in &self.selected {
            node = &node.children[i];
            out.push(node.word.clone());
        }
        out
    }

    /// The selected command, its parent, ... up to this one.
    fn chain(&self) -> Vec<&Cli> {
        let mut node = self;
        let mut out = vec![self];
        for &i in &self.selected {
            node = &node.children[i];
            out.push(node);
        }
        out.reverse();
        out
    }

    fn node(&self) -> &Cli {
        self.chain()[0]
    }

    fn chain_options(&self) -> Vec<Opt> {
        self.chain().iter().flat_map(|n| n.options.iter().cloned()).collect()
    }

    fn chain_find(&self, long: &str) -> Option<Opt> {
        self.chain_options().into_iter().find(|o| o.long == long)
    }

    /// `option` holds the config file path; `prefixes` is comma-separated.
    pub fn config(&mut self, option: &str, prefixes: &str) -> &mut Self {
        self.config_option = option.into();
        self.config_prefixes = prefixes.split(',').map(str::trim).filter(|p| !p.is_empty()).map(String::from).collect();
        self
    }

    /// Require an executable on PATH when parsing, with a description and optional installation hint.
    pub fn require_command(&mut self, command: &str, description: &str, install_hint: &str) -> &mut Self {
        self.commands.push((command.into(), description.into(), install_hint.into()));
        self
    }

    /// Fallback dirs (colon-separated, relative to root) for bare relative values of a path option.
    pub fn path_search(&mut self, long: &str, dirs: &str) -> &mut Self {
        let root = self.root.clone();
        let opt =
            self.options.iter_mut().find(|o| o.long == long).unwrap_or_else(|| panic!("path_search: unknown option --{long}"));
        opt.search_dirs = dirs.split(':').filter(|d| !d.is_empty()).map(|d| join_norm(&root, d)).collect();
        if opt.rule.is_empty() {
            opt.rule = "path".into();
        }
        self
    }

    /// List the values of the value option, array option or positional argument `name` of this
    /// level (options are looked up first; spec section 9.2), for shell completion and
    /// `--complete-values`. The function gets a [`CompleteRequest`] (the words typed after the
    /// commands, a prefix, a limit and an offset) and returns strings; the library keeps the
    /// values starting with the prefix and pages them. It doesn't validate anything, and
    /// returning an error (or panicking) keeps the rule's completion. Registering a name again
    /// replaces its completer. Panics on an unknown name or a flag.
    pub fn complete<F>(&mut self, name: &str, f: F) -> &mut Self
    where
        F: Fn(&CompleteRequest) -> CompleteResult + Send + Sync + 'static,
    {
        self.set_completer(name, Completer { f: std::sync::Arc::new(f), paged: false })
    }

    /// [`Cli::complete`] for a completer that applies the request's prefix, offset and limit
    /// itself, as a database query can (spec section 9.2). It is asked for one more value than
    /// wanted, so the library can tell whether more remain; the library only truncates.
    pub fn complete_paged<F>(&mut self, name: &str, f: F) -> &mut Self
    where
        F: Fn(&CompleteRequest) -> CompleteResult + Send + Sync + 'static,
    {
        self.set_completer(name, Completer { f: std::sync::Arc::new(f), paged: true })
    }

    fn set_completer(&mut self, name: &str, completer: Completer) -> &mut Self {
        if let Some(opt) = self.options.iter_mut().find(|o| o.long == name) {
            if opt.kind == Kind::Flag {
                panic!("Flag --{name} takes no value to complete");
            }
            opt.completer = Some(completer);
        } else if let Some(arg) = self.args.iter_mut().find(|a| a.name == name) {
            arg.completer = Some(completer);
        } else {
            panic!("Unknown option or argument '{name}' for complete");
        }
        self
    }

    /// A page of the values of `name` (spec section 9.3): an option of the chain the command
    /// words in `words` select (the nearest level first) or an argument of that command. Errors
    /// are `No completer for 'NAME'` and `Completer for 'NAME' failed`.
    pub fn complete_values(
        &self,
        name: &str,
        prefix: &str,
        limit: usize,
        offset: usize,
        words: &[&str],
    ) -> Result<ValuesPage, String> {
        let words: Vec<String> = words.iter().map(|w| w.to_string()).collect();
        let selected = self.follow_words(&words);
        let completer = selected.as_ref().and_then(|(chain, _)| {
            chain
                .iter()
                .find_map(|n| n.options.iter().find(|o| o.long == name).and_then(|o| o.completer.as_ref()))
                .or_else(|| chain[0].args.iter().find(|a| a.name == name).and_then(|a| a.completer.as_ref()))
        });
        let Some(completer) = completer else {
            return Err(format!("No completer for '{name}'"));
        };
        let skip = selected.as_ref().map_or(0, |(_, skip)| *skip);
        list_values(completer, &words[skip..], prefix, limit, offset, false)
            .ok_or_else(|| format!("Completer for '{name}' failed"))
    }

    /// The chain of commands `words` select (the selected command first) and how many words
    /// name them, or `None` when they stop at a command group (spec section 9).
    fn follow_words(&self, words: &[String]) -> Option<(Vec<&Cli>, usize)> {
        let mut chain = vec![self];
        let mut skip = 0;
        if self.children.is_empty() {
            return Some((chain, skip));
        }
        for w in words {
            match chain[0].children.iter().find(|c| c.word == *w) {
                Some(c) => chain.insert(0, c),
                None => break,
            }
            skip += 1;
        }
        if !chain[0].children.is_empty() && skip < words.len() && !words[skip].starts_with('-') {
            return None;
        }
        Some((chain, skip))
    }

    /// Register an option. `default` is a value, "flag", "optional", or "" (required).
    pub fn opt(&mut self, var: &str, long: &str, short: &str, default: &str, description: &str) -> OptRef<'_> {
        let kind = if default == "flag" { Kind::Flag } else { Kind::Value };
        let dflt = if default == "flag" || default == "optional" { "" } else { default };
        self.add_opt(var, long, short, kind, dflt, default.is_empty(), description)
    }

    /// Register a repeatable option whose values accumulate into a list.
    pub fn opt_array(&mut self, var: &str, long: &str, short: &str, description: &str) -> OptRef<'_> {
        self.add_opt(var, long, short, Kind::Array, "", false, description)
    }

    /// Register a positional argument. An empty default makes it required.
    pub fn arg(&mut self, name: &str, description: &str, default: &str, rule: &str) -> ArgRef<'_> {
        self.add_arg(name, description, default, false).rule(rule)
    }

    /// Register a final positional argument that collects all remaining tokens.
    pub fn arg_variadic(&mut self, name: &str, description: &str, rule: &str) -> ArgRef<'_> {
        self.add_arg(name, description, "", true).rule(rule)
    }

    #[allow(clippy::too_many_arguments)]
    fn add_opt(
        &mut self,
        var: &str,
        long: &str,
        short: &str,
        kind: Kind,
        default: &str,
        required: bool,
        description: &str,
    ) -> OptRef<'_> {
        if self.options.iter().any(|o| o.long == long) {
            panic!("Duplicate option --{long}");
        }
        if !short.is_empty() && (short.chars().count() != 1 || self.options.iter().any(|o| o.short == short)) {
            panic!("Invalid or duplicate short option -{short}");
        }
        self.options.push(Opt {
            var: var.into(),
            long: long.into(),
            short: short.into(),
            kind,
            default: default.into(),
            required,
            description: description.into(),
            group: "Options".into(),
            rule: String::new(),
            search_dirs: Vec::new(),
            secret: false,
            completer: None,
        });
        let index = self.options.len() - 1;
        OptRef { cli: self, index }
    }

    fn add_arg(&mut self, name: &str, description: &str, default: &str, variadic: bool) -> ArgRef<'_> {
        if !self.children.is_empty() {
            panic!("Cannot mix commands and positional arguments");
        }
        if self.args.iter().any(|a| a.variadic) {
            panic!("Argument {name} registered after a variadic argument");
        }
        self.args.push(Arg {
            name: name.into(),
            description: description.into(),
            default: default.into(),
            rule: String::new(),
            variadic,
            completer: None,
        });
        let index = self.args.len() - 1;
        ArgRef { cli: self, index }
    }

    fn ensure_help(&mut self) {
        if !self.options.iter().any(|o| o.long == "help") {
            let short = if self.options.iter().any(|o| o.short == "h") { "" } else { "h" };
            self.add_opt("HELP", "help", short, Kind::Flag, "", false, "Show this help message and exit").group("Global");
        }
    }

    // -- parsing --------------------------------------------------------------

    /// Parse without exiting. Values are available via [`Cli::values`] when the result is `Parsed::Ok`.
    pub fn parse<S: AsRef<str>>(&mut self, argv: &[S]) -> Parsed {
        let argv: Vec<String> = argv.iter().map(|s| s.as_ref().to_string()).collect();
        self.raw.clear();
        self.arg_raw.clear();
        self.sources.clear();
        self.config.clear();
        self.values = Values::default();
        self.selected.clear();
        self.read_fd_mapping();
        self.ensure_help();

        let mut result = self.scan(&argv);
        if result.is_ok() && !self.config_option.is_empty() {
            result = self.load_config();
        }
        if matches!(self.raw.get("help"), Some(Raw::One(v)) if v == "true") {
            return Parsed::Help;
        }
        if let Err(e) = result.and_then(|_| self.resolve()) {
            return Parsed::err(e);
        }

        let path_var = self.env.get("PATH").cloned().unwrap_or_default();
        let required: Vec<(String, String, String)> =
            self.chain().iter().rev().flat_map(|n| n.commands.iter().cloned()).collect();
        let missing: Vec<&(String, String, String)> = required.iter().filter(|c| !command_available(&c.0, &path_var)).collect();
        if !missing.is_empty() {
            let mut detail = Vec::new();
            for (cmd, desc, hint) in &missing {
                detail.push(format!("  {cmd} - {desc}"));
                if !hint.is_empty() {
                    detail.push(format!("    Install: {hint}"));
                }
            }
            let names: Vec<&str> = missing.iter().map(|c| c.0.as_str()).collect();
            return Parsed::Error {
                message: format!("Missing required command(s): {}", names.join(", ")),
                show_usage: false,
                detail,
            };
        }

        let missing: Vec<String> = self
            .chain_options()
            .iter()
            .filter(|o| o.required && !matches!(self.raw.get(&o.long), Some(Raw::One(v)) if !v.is_empty()))
            .map(|o| format!("--{}", o.long))
            .collect();
        if !missing.is_empty() {
            return Parsed::err(format!("Missing required argument(s): {}", missing.join(" ")));
        }
        match self.check_constraints() {
            Some(e) => Parsed::err(e),
            None => {
                self.warn_unopened_roles();
                Parsed::Ok
            }
        }
    }

    /// Spec section 1.6: the first relationship that fails, from the program down.
    fn check_constraints(&self) -> Option<String> {
        let given = |long: &str| {
            let var = self.chain_find(long).map(|o| o.var).unwrap_or_default();
            matches!(self.source(long), "cli" | "config" | "env")
                && !matches!(self.values.get(&var), Value::Bool(false))
                && !matches!(self.values.get(&var), Value::List(l) if l.is_empty())
        };
        for node in self.chain().iter().rev() {
            for (kind, longs) in &node.constraints {
                let on: Vec<&String> = longs.iter().filter(|l| given(l)).collect();
                match *kind {
                    "exclusive" if on.len() > 1 => {
                        return Some(format!("Options --{} and --{} cannot be used together", on[0], on[1]))
                    }
                    "requires" if given(&longs[0]) => {
                        if let Some(absent) = longs[1..].iter().find(|l| !given(l)) {
                            return Some(format!("Option --{} requires --{absent}", longs[0]));
                        }
                    }
                    "oneOf" if on.is_empty() => return Some(format!("One of --{} is required", longs.join(", --"))),
                    _ => {}
                }
            }
        }
        None
    }

    fn set_cli(&mut self, opt: &Opt, value: String) {
        let long = opt.long.clone();
        if opt.kind == Kind::Array {
            let mut list = match (self.sources.get(&long), self.raw.remove(&long)) {
                (Some(&"cli"), Some(Raw::Many(l))) => l,
                _ => Vec::new(),
            };
            list.push(value);
            self.raw.insert(long.clone(), Raw::Many(list));
        } else {
            self.raw.insert(long.clone(), Raw::One(value));
        }
        self.sources.insert(long, "cli");
    }

    fn scan(&mut self, argv: &[String]) -> Result<(), String> {
        let mut pos = 0;
        let mut rest: Option<Vec<String>> = None;
        let mut variadic_name = String::new();
        let mut end_of_options = false;
        let mut i = 0;
        let result = (|| {
            while i < argv.len() {
                let token = argv[i].clone();
                i += 1;
                if end_of_options || token == "-" || !token.starts_with('-') {
                    let node = self.node();
                    if let Some(r) = rest.as_mut() {
                        r.push(token);
                    } else if !node.children.is_empty() {
                        match node.children.iter().position(|c| c.word == token) {
                            Some(i) => self.selected.push(i),
                            None => return Err(format!("Unknown command: {token}")),
                        }
                    } else if pos >= node.args.len() {
                        return Err(format!("Unexpected argument: {token}"));
                    } else {
                        let arg = node.args[pos].clone();
                        pos += 1;
                        if arg.variadic {
                            variadic_name = arg.name.clone();
                            rest = Some(vec![token]);
                        } else {
                            self.arg_raw.insert(arg.name.clone(), Raw::One(token));
                        }
                    }
                } else if token == "--" {
                    end_of_options = true;
                } else if let Some(body) = token.strip_prefix("--") {
                    let (name, value) = match body.split_once('=') {
                        Some((n, v)) => (n.to_string(), Some(v.to_string())),
                        None => (body.to_string(), None),
                    };
                    if let Some(opt) = self.chain_find(&name) {
                        let kind = opt.kind;
                        match value {
                            Some(v) if kind == Kind::Flag => match bool_word(&v) {
                                Some(b) => self.set_cli(&opt, b.to_string()),
                                None => return Err(format!("Option --{name} expects a boolean value, got '{v}'")),
                            },
                            Some(v) => self.set_cli(&opt, v),
                            None if kind == Kind::Flag => self.set_cli(&opt, "true".into()),
                            None => match argv.get(i) {
                                Some(next) if !next.starts_with("--") => {
                                    let next = next.clone();
                                    self.set_cli(&opt, next);
                                    i += 1;
                                }
                                _ => return Err(format!("Option --{name} requires an argument")),
                            },
                        }
                    } else if let (Some(target), None) = (name.strip_prefix("no-").and_then(|n| self.chain_find(n)), &value) {
                        if !target.bool_like() {
                            return Err(format!("Option --{name} can only be used with flag/boolean options"));
                        }
                        self.set_cli(&target, "false".into());
                    } else {
                        return Err(format!("Unknown option: --{name}"));
                    }
                } else {
                    let cluster: Vec<char> = token[1..].chars().collect();
                    for (j, ch) in cluster.iter().enumerate() {
                        let opt = self
                            .chain_options()
                            .into_iter()
                            .find(|o| o.short == ch.to_string())
                            .ok_or(format!("Unknown option: -{ch}"))?;
                        if opt.kind == Kind::Flag {
                            self.set_cli(&opt, "true".into());
                            continue;
                        }
                        if j + 1 < cluster.len() {
                            self.set_cli(&opt, cluster[j + 1..].iter().collect());
                            break;
                        }
                        match argv.get(i) {
                            Some(next) if !next.starts_with('-') => {
                                let next = next.clone();
                                self.set_cli(&opt, next);
                                i += 1;
                            }
                            _ => return Err(format!("Option -{ch} requires an argument")),
                        }
                    }
                }
            }
            Ok(())
        })();
        if let Some(r) = rest {
            self.arg_raw.insert(variadic_name, Raw::Many(r));
        }
        result
    }

    fn load_config(&mut self) -> Result<(), String> {
        let Some(opt) = self.chain_find(&self.config_option.clone()) else { return Ok(()) };
        let (path, source) = match self.raw.get(&opt.long) {
            Some(Raw::One(v)) => (v.clone(), "cli"),
            _ => match self.env.get(&opt.var).filter(|v| !v.is_empty()) {
                Some(v) => (v.clone(), "env"),
                None => (opt.default.clone(), "default"),
            },
        };
        if path.is_empty() || path == "disabled" {
            return Ok(());
        }
        let resolved = resolve_path(&path, &self.cwd, &opt.search_dirs);
        self.raw.insert(opt.long.clone(), Raw::One(resolved.clone()));
        self.sources.insert(opt.long.clone(), source);
        self.read_config(&resolved, 0, &mut HashSet::new())?;

        let entries: Vec<(String, String)> = self.config.iter().map(|(k, (v, _))| (k.clone(), v.clone())).collect();
        for (key, value) in entries {
            let Some(t) = self.chain_find(&key) else { continue };
            if t.long == opt.long || self.sources.get(&key) == Some(&"cli") {
                continue;
            }
            let raw = match t.kind {
                Kind::Flag => match bool_word(&value) {
                    Some(b) => Raw::One(b.to_string()),
                    None => return Err(format!("Config value for --{key} must be a boolean, got '{value}'")),
                },
                Kind::Array => Raw::Many(vec![value]),
                Kind::Value => Raw::One(value),
            };
            self.raw.insert(key.clone(), raw);
            self.sources.insert(key, "config");
        }
        Ok(())
    }

    fn read_config(&mut self, path: &str, depth: usize, stack: &mut HashSet<String>) -> Result<(), String> {
        if depth > 10 {
            return Err(format!("Config include depth exceeded (10) while processing: {path}"));
        }
        if !Path::new(path).is_file() {
            return Err(format!("Config file not found: {path}"));
        }
        if !stack.insert(path.to_string()) {
            return Err(format!("Circular config include detected: {path}"));
        }
        let dir = dirname(path);
        let text = std::fs::read_to_string(path).map_err(|_| format!("Config file not found: {path}"))?;
        let include = re(r"^\s*@include\s+(.+)$");
        for line in text.split('\n') {
            let line = line.strip_suffix('\r').unwrap_or(line);
            let trimmed = line.trim();
            if trimmed.is_empty() || trimmed.starts_with('#') {
                continue;
            }
            if let Some(cap) = include.captures(line) {
                let mut target = cap[1].trim();
                for q in ['"', '\''] {
                    if target.len() >= 2 && target.starts_with(q) && target.ends_with(q) {
                        target = &target[1..target.len() - 1];
                    }
                }
                self.read_config(&join_norm(&dir, target), depth + 1, stack)?;
                continue;
            }
            let body = if self.config_prefixes.is_empty() {
                line
            } else {
                match self.config_prefixes.iter().find(|p| line.starts_with(p.as_str())) {
                    Some(p) => &line[p.len()..],
                    None => continue,
                }
            };
            let Some((key, value)) = body.split_once('=') else { continue };
            let key = key.trim();
            let key = key.strip_prefix("--").unwrap_or(key);
            if !key.is_empty() {
                self.config.insert(key.to_string(), (value.trim().to_string(), dir.clone()));
            }
        }
        stack.remove(path);
        Ok(())
    }

    fn resolve(&mut self) -> Result<(), String> {
        if !self.node().children.is_empty() {
            return Err("Missing command".into());
        }
        let options = self.chain_options();
        let args = self.node().args.clone();
        for arg in &args {
            if self.arg_raw.contains_key(&arg.name) {
                continue;
            }
            if arg.variadic {
                self.arg_raw.insert(arg.name.clone(), Raw::Many(Vec::new()));
            } else if arg.default.is_empty() {
                return Err(format!("Missing required positional argument: {}", arg.name));
            } else {
                self.arg_raw.insert(arg.name.clone(), Raw::One(arg.default.clone()));
            }
        }

        for opt in &options {
            if self.sources.contains_key(&opt.long) {
                continue;
            }
            let env_value = if opt.kind == Kind::Array { None } else { self.env.get(&opt.var).filter(|v| !v.is_empty()) };
            if let Some(v) = env_value {
                let v = if opt.kind == Kind::Flag {
                    bool_word(v).ok_or(format!("Environment variable {} must be a boolean, got '{v}'", opt.var))?.to_string()
                } else {
                    v.clone()
                };
                self.raw.insert(opt.long.clone(), Raw::One(v));
                self.sources.insert(opt.long.clone(), "env");
            } else if opt.kind == Kind::Flag {
                self.raw.insert(opt.long.clone(), Raw::One("false".into()));
                self.sources.insert(opt.long.clone(), "default");
            } else if !opt.default.is_empty() {
                self.raw.insert(opt.long.clone(), Raw::One(opt.default.clone()));
                self.sources.insert(opt.long.clone(), "default");
            }
        }

        // Path resolution: the base depends on where the value came from.
        for opt in &options {
            if !is_path_rule(&opt.rule) || opt.long == self.config_option {
                continue;
            }
            let Some(raw) = self.raw.get_mut(&opt.long) else { continue };
            let base = match self.sources.get(&opt.long) {
                Some(&"cli") => self.cwd.clone(),
                Some(&"config") => self.config[&opt.long].1.clone(),
                _ => self.root.clone(),
            };
            match raw {
                Raw::One(v) => *v = resolve_value(&opt.rule, v, &base, &opt.search_dirs),
                Raw::Many(l) => l.iter_mut().for_each(|v| *v = resolve_value(&opt.rule, v, &base, &opt.search_dirs)),
            }
        }
        for arg in &args {
            if !is_path_rule(&arg.rule) {
                continue;
            }
            match self.arg_raw.get_mut(&arg.name) {
                Some(Raw::One(v)) => *v = resolve_value(&arg.rule, v, &self.cwd, &[]),
                Some(Raw::Many(l)) => l.iter_mut().for_each(|v| *v = resolve_value(&arg.rule, v, &self.cwd, &[])),
                None => {}
            }
        }

        let convert = |v: &str, rule: &str, name: &str| -> Result<Value, String> {
            if v.is_empty() || rule.is_empty() {
                Ok(Value::Str(v.into()))
            } else {
                validate(v, rule, name)
            }
        };
        let convert_raw = |raw: &Raw, rule: &str, name: &str| -> Result<Value, String> {
            match raw {
                Raw::One(v) => convert(v, rule, name),
                Raw::Many(l) => Ok(Value::List(l.iter().map(|v| convert(v, rule, name)).collect::<Result<_, _>>()?)),
            }
        };
        let mut values = Values::default();
        for opt in &options {
            let value = match (self.raw.get(&opt.long), opt.kind) {
                (None, Kind::Array) => Value::List(Vec::new()),
                (None, _) => Value::Null,
                (Some(Raw::One(v)), Kind::Flag) => Value::Bool(v == "true"),
                (Some(raw), _) => convert_raw(raw, &opt.rule, &format!("--{}", opt.long))?,
            };
            values.set(&opt.var, value);
        }
        for arg in &args {
            values.set(&arg.name, convert_raw(&self.arg_raw[&arg.name], &arg.rule, &arg.name)?);
        }
        if !self.children.is_empty() {
            values.set("command", Value::List(self.command_path().into_iter().map(Value::Str).collect()));
        }
        self.values = values;
        Ok(())
    }

    /// Parse `std::env::args()` like a CLI: handles --help, --help-json-schema, --completion,
    /// --bash-completion and --complete-values, prints errors and exits on failure. Returns the values.
    pub fn run(&mut self) -> Values {
        let argv: Vec<String> = std::env::args().skip(1).collect();
        self.run_with(&argv)
    }

    /// [`Cli::run`] with explicit arguments (excluding the program name).
    pub fn run_with<S: AsRef<str>>(&mut self, argv: &[S]) -> Values {
        let head = argv.iter().map(AsRef::as_ref).take_while(|a| *a != "--");
        let words: Vec<&str> = argv.iter().map(AsRef::as_ref).skip_while(|a| *a != "--").skip(1).collect();
        let head: Vec<&str> = head.collect();
        if head.contains(&"--help-json-schema") {
            println!("{}", self.json_schema());
            std::process::exit(0);
        }
        if let Some(at) = head.iter().position(|a| *a == "--complete-values") {
            self.ensure_help();
            let argv: Vec<&str> = argv.iter().map(AsRef::as_ref).collect();
            let slot = |i: usize| argv.get(at + i).copied();
            let number = |text: Option<&str>| {
                // From 0 to 1000000000 (spec section 9.3).
                text.filter(|t| !t.is_empty() && t.bytes().all(|b| b.is_ascii_digit()))
                    .and_then(|t| t.parse::<usize>().ok())
                    .filter(|n| *n <= 1_000_000_000)
            };
            let (Some(name), Some(prefix), Some(limit), Some(offset)) = (slot(1), slot(2), number(slot(3)), number(slot(4)))
            else {
                die(1, "LIMIT and OFFSET must be integers (LIMIT >= 1)")
            };
            if limit < 1 {
                die(1, "LIMIT and OFFSET must be integers (LIMIT >= 1)");
            }
            let words: &[&str] = match argv.iter().skip(at + 5).position(|a| *a == "--") {
                Some(i) => &argv[at + 5 + i + 1..],
                None => &[],
            };
            match self.complete_values(name, prefix, limit, offset, words) {
                Ok(page) => {
                    let mut out = String::from("{\"values\":[");
                    for (i, v) in page.values.iter().enumerate() {
                        if i > 0 {
                            out.push(',');
                        }
                        json_str(v, &mut out);
                    }
                    let _ = write!(out, "],\"more\":{}}}", page.more);
                    println!("{out}");
                    std::process::exit(0);
                }
                Err(message) => die(1, &message),
            }
        }
        for a in head {
            if a == "--bash-completion" {
                print!("{}", self.completion_data_for(&words));
                std::process::exit(0);
            }
            if a == "--completion" {
                let shell = argv.iter().map(AsRef::as_ref).skip_while(|x| *x != "--completion").nth(1).unwrap_or("");
                match self.completion_script(shell) {
                    Some(script) => {
                        print!("{script}");
                        std::process::exit(0);
                    }
                    None => die(1, &format!("Unknown shell '{shell}' (expected bash, zsh or fish)")),
                }
            }
        }
        match self.parse(argv) {
            Parsed::Ok => self.values.clone(),
            Parsed::Help => {
                print!("{}", self.usage());
                std::process::exit(0)
            }
            Parsed::Error { message, show_usage, detail } => {
                emit("error", &message, true);
                for line in detail {
                    eprintln!("{line}");
                }
                if show_usage {
                    eprint!("{}", self.usage());
                }
                std::process::exit(1)
            }
        }
    }

    // -- accessors ------------------------------------------------------------

    /// Read resolved values from the last successful parse.
    pub fn values(&self) -> &Values {
        &self.values
    }

    /// Where an option's value came from: cli, config, env, default or unset.
    pub fn source(&self, long: &str) -> &'static str {
        self.sources.get(long.strip_prefix("--").unwrap_or(long)).copied().unwrap_or("unset")
    }

    /// Whether an option came from the command line.
    pub fn is_set(&self, long: &str) -> bool {
        self.source(long) == "cli"
    }

    /// Whether an option came from CLI, config, or environment rather than a default.
    pub fn is_explicitly_set(&self, long: &str) -> bool {
        matches!(self.source(long), "cli" | "config" | "env")
    }

    /// Resolved values as JSON (spec section 10).
    pub fn values_json(&self) -> String {
        let secrets: Vec<String> = self.chain_options().into_iter().filter(|o| o.secret).map(|o| o.var).collect();
        let mask = |k: &str, v: &Value| match v {
            _ if !secrets.iter().any(|s| s == k) => Json::from_value(v),
            Value::Null => Json::Null,
            Value::List(l) => Json::Arr(l.iter().map(|_| Json::Str("***".into())).collect()),
            _ => Json::Str("***".into()),
        };
        Json::Map(self.values.iter().map(|(k, v)| (k.to_string(), mask(k, v))).collect()).pretty()
    }

    // -- output ---------------------------------------------------------------

    /// Help text (spec section 7), for the selected command.
    pub fn usage(&mut self) -> String {
        self.ensure_help();
        let chain = self.chain();
        let node = chain[0];
        let options = self.chain_options();
        let max_width = self.env.get("CLYOPS_MAX_WIDTH").and_then(|w| w.parse::<usize>().ok()).filter(|w| *w > 0).unwrap_or(100);
        let longest = options
            .iter()
            .map(|o| o.label().chars().count())
            .chain(node.children.iter().map(|c| c.word.chars().count()))
            .max()
            .unwrap_or(0);
        let indent = (longest + 4).clamp(32, 50);
        let text_width = max_width.saturating_sub(indent).max(20);

        let row = |label: &str, text: &str| -> Vec<String> {
            let mut left = format!("  {label}");
            let len = left.chars().count();
            if len < indent {
                left.push_str(&" ".repeat(indent - len))
            } else {
                left.push(' ')
            }
            let lines = wrap_text(text, text_width);
            let mut out = vec![format!("{left}{}", lines[0])];
            out.extend(lines[1..].iter().map(|l| format!("{}{l}", " ".repeat(indent))));
            out
        };
        let annotate = |text: &str, notes: &[String]| {
            if notes.is_empty() {
                text.to_string()
            } else {
                format!("{text} ({})", notes.join(", "))
            }
        };

        let mut sections: Vec<Vec<String>> = Vec::new();
        let mut usage = format!("Usage: {}", node.name);
        if !node.children.is_empty() {
            usage += " <command>";
        }
        for a in &node.args {
            usage += &if a.variadic {
                format!(" [<{}...>]", a.name)
            } else if a.default.is_empty() {
                format!(" <{}>", a.name)
            } else {
                format!(" [<{}>]", a.name)
            };
        }
        sections.push(vec![usage + " [OPTIONS]"]);

        if !node.description.is_empty() {
            sections.push(wrap_text(&node.description, max_width));
        }

        let fd_lines: Vec<(String, Option<(String, String)>)> = node
            .roles
            .iter()
            .map(|r| {
                let label = format!("{} [{}]:", if r.output { "Output" } else { "Input" }, r.name);
                (label, Some((r.description.clone(), r.content_type.clone())))
            })
            .collect();
        let streams = [("Input:".to_string(), node.stdin.clone()), ("Output:".to_string(), node.stdout.clone())];
        let io: Vec<String> = streams
            .iter()
            .chain(fd_lines.iter())
            .filter_map(|(label, decl)| {
                let (d, t) = decl.as_ref()?;
                let mut line = label.to_string();
                if !d.is_empty() {
                    line += &format!(" {d}");
                }
                if !t.is_empty() {
                    line += &format!(" ({t})");
                }
                Some(line)
            })
            .collect();
        if !io.is_empty() {
            sections.push(io);
        }

        if !node.children.is_empty() {
            let mut lines = vec!["Commands:".to_string()];
            for c in &node.children {
                lines.extend(row(&c.word, &c.description));
            }
            sections.push(lines);
        }

        if !node.args.is_empty() {
            let mut lines = vec!["Positional Arguments:".to_string()];
            for a in &node.args {
                let mut notes = Vec::new();
                if a.variadic {
                    notes.push("variadic".to_string())
                }
                if !a.default.is_empty() {
                    notes.push(format!("default: {}", a.default))
                }
                if !a.rule.is_empty() {
                    notes.push(format!("accepts: {}", describe_rule(&a.rule)))
                }
                lines.extend(row(&a.name, &annotate(&a.description, &notes)));
            }
            sections.push(lines);
        }

        let required: Vec<&(String, String, String)> = chain.iter().rev().flat_map(|n| n.commands.iter()).collect();
        if !required.is_empty() {
            let path_var = self.env.get("PATH").cloned().unwrap_or_default();
            let mut lines = vec!["Required Commands:".to_string()];
            for (cmd, desc, hint) in required {
                let status = if command_available(cmd, &path_var) { "installed" } else { "not found" };
                let text = if hint.is_empty() { desc.clone() } else { format!("{desc} ({hint})") };
                lines.extend(row(&format!("{cmd} [{status}]"), &text));
            }
            sections.push(lines);
        }

        let constraints: Vec<&(&str, Vec<String>)> = chain.iter().rev().flat_map(|n| n.constraints.iter()).collect();
        let list = |longs: &[&String]| longs.iter().map(|l| format!("--{l}")).collect::<Vec<_>>().join(", ");
        let mut groups: Vec<&str> = Vec::new();
        for o in &options {
            if !groups.contains(&o.group.as_str()) {
                groups.push(&o.group);
            }
        }
        for group in groups {
            let mut lines = vec![format!("{group}:")];
            for o in options.iter().filter(|o| o.group == group) {
                let mut notes = Vec::new();
                if o.required {
                    notes.push("required".to_string())
                }
                if o.kind == Kind::Array {
                    notes.push("multiple".to_string())
                }
                if o.secret {
                    notes.push("secret".to_string())
                }
                if let Some((v, _)) = self.config.get(&o.long) {
                    notes.push(format!("config: {}", if o.secret { "***" } else { v }))
                }
                if !o.default.is_empty() {
                    notes.push(format!("default: {}", o.default))
                }
                if !o.rule.is_empty() {
                    notes.push(format!("accepts: {}", describe_rule(&o.rule)))
                }
                for (kind, longs) in constraints.iter().map(|c| (c.0, &c.1)) {
                    if !longs.contains(&o.long) {
                        continue;
                    }
                    match kind {
                        "exclusive" => notes.push(format!(
                            "conflicts with: {}",
                            list(&longs.iter().filter(|l| **l != o.long).collect::<Vec<_>>())
                        )),
                        "requires" if longs[0] == o.long => {
                            notes.push(format!("requires: {}", list(&longs[1..].iter().collect::<Vec<_>>())))
                        }
                        "oneOf" => notes.push(format!("one of: {}", list(&longs.iter().collect::<Vec<_>>()))),
                        _ => {}
                    }
                }
                lines.extend(row(&o.label(), &annotate(&o.description, &notes)));
            }
            sections.push(lines);
        }

        if !node.epilog.is_empty() {
            sections.push(node.epilog.trim_end_matches('\n').split('\n').map(String::from).collect());
        }

        let text = sections.iter().map(|s| s.join("\n")).collect::<Vec<_>>().join("\n\n");
        text.split('\n').map(str::trim_end).collect::<Vec<_>>().join("\n") + "\n"
    }

    /// JSON description of the CLI (spec section 8).
    pub fn json_schema(&mut self) -> String {
        self.ensure_help();
        let mut fields = vec![("clyops", Json::Num("1".into())), ("script", Json::Str(self.name.clone()))];
        fields.extend(self.schema_node());
        Json::Obj(fields).pretty()
    }

    fn schema_node(&self) -> Vec<(&'static str, Json)> {
        let type_of = |o: &Opt| {
            let r = o.rule.as_str();
            if o.kind == Kind::Flag || r == "bool" {
                "boolean"
            } else if r.starts_with("int") || r == "port" {
                "integer"
            } else if r.starts_with("float") {
                "number"
            } else if r.starts_with("choice:") {
                "choice"
            } else if is_path_rule(r) {
                "path"
            } else {
                "string"
            }
        };
        let s = |v: &str| Json::Str(v.to_string());
        let stream = |d: &Option<(String, String)>| match d {
            Some((d, t)) => Json::Obj(vec![("description", s(d)), ("contentType", s(t))]),
            None => Json::Null,
        };
        let mut fields = if self.word.is_empty() { Vec::new() } else { vec![("name", s(&self.word))] };
        fields.extend(vec![
            ("description", s(&self.description)),
            ("epilog", s(&self.epilog)),
            (
                "arguments",
                Json::Arr(
                    self.args
                        .iter()
                        .map(|a| {
                            Json::Obj(vec![
                                ("name", s(&a.name)),
                                ("description", s(&a.description)),
                                ("required", Json::Bool(!a.variadic && a.default.is_empty())),
                                ("isVariadic", Json::Bool(a.variadic)),
                                ("default", s(&a.default)),
                                ("validation", s(&a.rule)),
                                ("schema", rule_schema(&a.rule, &self.root, &a.name).map(Json::Raw).unwrap_or(Json::Null)),
                                ("dynamic", Json::Bool(a.completer.is_some())),
                            ])
                        })
                        .collect(),
                ),
            ),
            (
                "options",
                Json::Arr(
                    self.options
                        .iter()
                        .map(|o| {
                            Json::Obj(vec![
                                ("name", s(&o.long)),
                                ("shortName", s(&o.short)),
                                ("variableName", s(&o.var)),
                                ("description", s(&o.description)),
                                ("default", s(if o.kind == Kind::Flag { "false" } else { &o.default })),
                                ("group", s(&o.group)),
                                ("type", s(type_of(o))),
                                ("isFlag", Json::Bool(o.kind == Kind::Flag)),
                                ("isArray", Json::Bool(o.kind == Kind::Array)),
                                ("required", Json::Bool(o.required)),
                                ("validation", s(&o.rule)),
                                (
                                    "choices",
                                    Json::Arr(
                                        o.rule.strip_prefix("choice:").map(|c| c.split(',').map(s).collect()).unwrap_or_default(),
                                    ),
                                ),
                                (
                                    "schema",
                                    rule_schema(&o.rule, &self.root, &format!("--{}", o.long))
                                        .map(Json::Raw)
                                        .unwrap_or(Json::Null),
                                ),
                                ("secret", Json::Bool(o.secret)),
                                ("dynamic", Json::Bool(o.completer.is_some())),
                            ])
                        })
                        .collect(),
                ),
            ),
            (
                "requiredCommands",
                Json::Arr(
                    self.commands
                        .iter()
                        .map(|(c, d, h)| Json::Obj(vec![("command", s(c)), ("description", s(d)), ("installHint", s(h))]))
                        .collect(),
                ),
            ),
            ("effects", Json::Arr(self.effects.iter().map(|e| s(e)).collect())),
            (
                "constraints",
                Json::Arr(
                    self.constraints
                        .iter()
                        .map(|(k, l)| Json::Obj(vec![("type", s(k)), ("options", Json::Arr(l.iter().map(|o| s(o)).collect()))]))
                        .collect(),
                ),
            ),
            ("stdin", stream(&self.stdin)),
            ("stdout", stream(&self.stdout)),
            (
                "roles",
                Json::Arr(
                    self.roles
                        .iter()
                        .map(|r| {
                            Json::Obj(vec![
                                ("name", s(&r.name)),
                                ("direction", s(if r.output { "out" } else { "in" })),
                                ("description", s(&r.description)),
                                ("contentType", s(&r.content_type)),
                                ("schema", r.schema.clone().map(Json::Raw).unwrap_or(Json::Null)),
                            ])
                        })
                        .collect(),
                ),
            ),
            ("commands", Json::Arr(self.children.iter().map(|c| Json::Obj(c.schema_node())).collect())),
        ]);
        if self.word.is_empty() {
            let config = if self.config_option.is_empty() {
                Json::Null
            } else {
                Json::Obj(vec![
                    ("option", s(&self.config_option)),
                    ("prefixes", Json::Arr(self.config_prefixes.iter().map(|p| s(p)).collect())),
                ])
            };
            let at = fields.iter().position(|(k, _)| *k == "options").map_or(fields.len(), |i| i + 1);
            fields.insert(at, ("config", config));
        }
        fields
    }

    /// Shell script that enables completion for this program (spec section 9):
    /// `eval "$(prog --completion bash)"`. `None` for an unknown shell.
    pub fn completion_script(&self, shell: &str) -> Option<String> {
        let template = match shell {
            "bash" => completions::BASH,
            "zsh" => completions::ZSH,
            "fish" => completions::FISH,
            _ => return None,
        };
        let func: String = self.name.chars().map(|c| if c.is_ascii_alphanumeric() || c == '_' { c } else { '_' }).collect();
        Some(template.replace("__CLYOPS_FUNC__", &func).replace("__CLYOPS_PROG__", &self.name))
    }

    /// Tab-separated completion records (spec section 9).
    pub fn completion_data(&mut self) -> String {
        self.completion_data_for(&[])
    }

    /// Completion records for the words typed after the program name: a
    /// program with commands follows them (spec section 9).
    pub fn completion_data_for(&mut self, words: &[&str]) -> String {
        self.ensure_help();
        let clean = |s: &str| s.replace(['\t', '\n'], " ");
        let mut out = String::from("#clyops-completion 1\n");
        let mut words: Vec<String> = words.iter().map(|w| w.to_string()).collect();
        let Some((chain, skip)) = self.follow_words(&words) else {
            return out;
        };
        if !self.children.is_empty() {
            let _ = writeln!(out, "skip\t{skip}");
            words.drain(..skip);
            for c in &chain[0].children {
                let _ = writeln!(out, "cmd\t{}\t{}", c.word, clean(&c.description));
            }
        }
        for o in chain.iter().flat_map(|n| n.options.iter()) {
            let short = if o.short.is_empty() { "-".to_string() } else { format!("-{}", o.short) };
            if o.kind == Kind::Flag {
                let _ = writeln!(out, "opt\t--{}\t{short}\tflag\tnone\t-\t{}", o.long, clean(&o.description));
            } else {
                let (kind, values) = completion_record(&o.rule, &o.search_dirs, o.completer.as_ref(), &words);
                let values = if values.is_empty() { "-".to_string() } else { values };
                let _ = writeln!(out, "opt\t--{}\t{short}\tvalue\t{kind}\t{values}\t{}", o.long, clean(&o.description));
            }
            if o.bool_like() {
                let _ = writeln!(out, "opt\t--no-{}\t-\tflag\tnone\t-\t{}", o.long, clean(&o.description));
            }
        }
        for a in &chain[0].args {
            let (kind, values) = completion_record(&a.rule, &[], a.completer.as_ref(), &words);
            let values = if values.is_empty() { "-".to_string() } else { values };
            let arity = if a.variadic { "variadic" } else { "single" };
            let _ = writeln!(out, "arg\t{}\t{arity}\t{kind}\t{values}\t{}", a.name, clean(&a.description));
        }
        out
    }
}

/// Write all of `bytes` to an open descriptor the runner owns, without closing it. Errors (the reader
/// went away) are ignored: a declared descriptor is optional.
#[cfg(unix)]
fn write_fd(fd: i32, bytes: &[u8]) {
    use std::io::Write;
    use std::os::fd::FromRawFd;
    // SAFETY: mapped_fd checked the descriptor is open; ManuallyDrop leaves it open for the next call.
    let mut file = std::mem::ManuallyDrop::new(unsafe { std::fs::File::from_raw_fd(fd) });
    let _ = file.write_all(bytes);
}

#[cfg(not(unix))]
fn write_fd(_fd: i32, _bytes: &[u8]) {}

/// Parse `CLYOPS_FDS` (`name:fd` entries, spec section 14), warning about malformed ones when `warn_bad`.
fn parse_fd_mapping(raw: &str, warn_bad: bool) -> HashMap<String, i32> {
    let mut map = HashMap::new();
    for entry in raw.split(',').map(str::trim).filter(|e| !e.is_empty()) {
        let parsed = entry.split_once(':').and_then(|(name, fd)| {
            let valid = name.chars().next().is_some_and(|c| c.is_ascii_alphabetic())
                && name.chars().all(|c| c.is_ascii_alphanumeric() || "_.-".contains(c));
            let fd = fd.parse::<i32>().ok().filter(|n| *n >= 2 && fd.bytes().all(|b| b.is_ascii_digit()))?;
            valid.then(|| (name.to_string(), fd))
        });
        match parsed {
            Some((name, fd)) => {
                map.insert(name, fd);
            }
            None if warn_bad => warn(&format!("Ignoring CLYOPS_FDS entry '{entry}'")),
            None => {}
        }
    }
    map
}

#[cfg(test)]
mod path_tests {
    use super::{dirname_in, join_norm_in, resolve_path, resolve_path_in};

    #[test]
    fn posix_paths() {
        assert_eq!(resolve_path_in("/etc/x.conf", "/b", &[], false), "/etc/x.conf");
        assert_eq!(resolve_path_in("a/../c", "/b", &[], false), "/b/c");
        assert_eq!(resolve_path_in("..\\x", "/b", &[], false), "/b/..\\x");
        assert_eq!(resolve_path_in("C:\\x", "/b", &[], false), "/b/C:\\x");
        assert_eq!(resolve_path_in("x:y", "/b", &[], false), "/b/x:y");
        assert_eq!(dirname_in("/a/b.conf", false), "/a");
        assert_eq!(dirname_in("/b.conf", false), "/");
        assert_eq!(dirname_in("b.conf", false), ".");
    }

    #[test]
    fn windows_absolute_values_pass_through() {
        for v in ["C:\\x\\y.conf", "c:/x/y.conf", "\\\\server\\share\\y.conf", "\\x", "/x"] {
            assert_eq!(resolve_path_in(v, "C:\\b", &[], true), v);
        }
        assert_eq!(resolve_path_in("https://example.com/x", "C:\\b", &[], true), "https://example.com/x");
    }

    #[test]
    fn windows_relative_values_join_the_base() {
        assert_eq!(resolve_path_in("x.conf", "C:\\Users\\me", &[], true), "C:\\Users\\me\\x.conf");
        assert_eq!(resolve_path_in("..\\x.conf", "C:\\Users\\me", &[], true), "C:\\Users\\x.conf");
        assert_eq!(resolve_path_in("./a/../b/c", "C:/Users/me", &[], true), "C:\\Users\\me\\b\\c");
        assert_eq!(resolve_path_in("..\\..\\..\\x", "C:\\a", &[], true), "C:\\x");
        assert_eq!(resolve_path_in("x:y", "C:\\b", &[], true), "C:\\b\\x:y");
        assert_eq!(resolve_path_in("x", "\\\\srv\\share\\d", &[], true), "\\\\srv\\share\\d\\x");
        assert_eq!(resolve_path_in("..\\..\\x", "\\\\srv\\share\\d", &[], true), "\\\\srv\\share\\x");
    }

    #[test]
    fn windows_dirname_and_join() {
        assert_eq!(dirname_in("C:\\a\\b.conf", true), "C:\\a");
        assert_eq!(dirname_in("C:\\b.conf", true), "C:\\");
        assert_eq!(dirname_in("C:/a/b.conf", true), "C:\\a");
        assert_eq!(dirname_in("\\\\srv\\share\\b.conf", true), "\\\\srv\\share\\");
        assert_eq!(dirname_in("b.conf", true), ".");
        assert_eq!(join_norm_in("C:\\a", "D:\\x", true), "D:\\x");
    }

    #[test]
    fn public_resolve_path_follows_this_platform() {
        if cfg!(windows) {
            assert_eq!(resolve_path("x.conf", "C:\\Users\\me", &[]), "C:\\Users\\me\\x.conf");
        } else {
            assert_eq!(resolve_path("C:\\x", "/b", &[]), "/b/C:\\x");
        }
    }
}
