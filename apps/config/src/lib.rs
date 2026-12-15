//! clyops-config: read, check and edit clyops config files (spec/SPEC.md
//! sections 4 and 17) without running the programs that read them.
//!
//! ```text
//! clyops-config resolve /run/matcher.cfg matcher: experiment: matcher-serve: --json
//! clyops-config check /run/matcher.cfg matcher: matcher-serve: --tool matcher.sh
//! clyops-config set /opt/whisper/etc/matcher/a.cfg matcher-serve:store-shards=4 --in /run/matcher.cfg
//! clyops-config argv /run/archive.cfg mq-archive: --tool mq_archive
//! ```

pub mod edit;
pub mod read;

use clyops::Cli;
use read::{Entry, Include, Mode, Read};
use serde_json::{json, Map, Value};
use std::collections::{BTreeMap, HashSet};
use std::io::{Read as _, Write};

/// The command line of `clyops-config`.
#[rustfmt::skip]
pub fn cli() -> Cli {
    let mut cli = Cli::new();
    cli.name("clyops-config");
    cli.description("Read, check and edit clyops config files (prefix:key=value lines and @include) without the programs that read them.");
    cli.epilog("Examples:\n  clyops-config resolve run.cfg matcher: matcher-serve: --json\n  clyops-config check run.cfg matcher: matcher-serve: --tool matcher.sh\n  clyops-config set etc/a.cfg matcher-serve:store-shards=4 --in run.cfg\n  clyops-config unset etc/a.cfg matcher-serve:store-shards\n  clyops-config argv run.cfg mq-archive: --tool mq_archive\n\nWith prefixes a file is read as a program declared with them reads it; without, every prefix is resolved on its own.");

    let resolve = cli.command("resolve", "Print the effective values, with where each came from");
    resolve.arg("file", "Config file to read", "", "path");
    resolve.arg_variadic("prefix", "Prefixes, in the program's order (none: every prefix on its own)", "");
    resolve.opt("CLYOPS_CONFIG_SCHEMA", "schema", "s", "optional", "A --help-json-schema document (- for stdin), to hide secret values");
    resolve.opt("CLYOPS_CONFIG_TOOL", "tool", "t", "optional", "A program to ask for its --help-json-schema, to hide secret values");
    resolve.opt("CLYOPS_CONFIG_JSON", "json", "j", "flag", "Write JSON: values with prefix, file and line, and the include tree");
    resolve.effects(&["read-only"]);

    let check = cli.command("check", "Report unknown keys, invalid values and overridden lines against a program's schema");
    check.arg("file", "Config file to read", "", "path");
    check.arg_variadic("prefix", "The program's prefixes, in its order", "");
    check.opt("CLYOPS_CONFIG_SCHEMA", "schema", "s", "optional", "The program's --help-json-schema document (- for stdin)");
    check.opt("CLYOPS_CONFIG_TOOL", "tool", "t", "optional", "The program, asked for its --help-json-schema");
    check.opt_array("CLYOPS_CONFIG_STRICT", "strict", "", "Also treat this prefix as strict (repeatable)");
    check.opt("CLYOPS_CONFIG_JSON", "json", "j", "flag", "Write the findings as a JSON array");
    check.effects(&["read-only"]);

    let set = cli.command("set", "Make one file hold PREFIX:KEY=VALUE, changing nothing else");
    set.arg("file", "Config file to edit (created when missing)", "", "path");
    set.arg("assignment", "PREFIX:KEY=VALUE, written exactly as given", "", "");
    set.opt("CLYOPS_CONFIG_IN", "in", "", "optional", "The top file of the stack FILE belongs to, to warn when a later line overrides it").rule("path");
    set.effects(&["idempotent"]);

    let unset = cli.command("unset", "Remove every line for PREFIX:KEY from one file");
    unset.arg("file", "Config file to edit", "", "path");
    unset.arg("key", "PREFIX:KEY", "", "");
    unset.opt("CLYOPS_CONFIG_IN", "in", "", "optional", "The top file of the stack FILE belongs to, to warn when another line still sets the key").rule("path");
    unset.effects(&["idempotent", "destructive"]);

    let argv = cli.command("argv", "Write a program's command line from its config, NUL-terminated");
    argv.arg("file", "Config file to read", "", "path");
    argv.arg_variadic("prefix", "Prefixes to read, in order", "");
    argv.opt("CLYOPS_CONFIG_SCHEMA", "schema", "s", "optional", "The program's --help-json-schema document (- for stdin)");
    argv.opt("CLYOPS_CONFIG_TOOL", "tool", "t", "optional", "The program, asked for its --help-json-schema");
    argv.opt("CLYOPS_CONFIG_ENV", "env", "e", "flag", "Write NAME=VALUE entries for the secret options instead of the words");
    argv.effects(&["read-only"]);
    cli
}

/// A failure: its message, printed as an error, and exit status 1.
type Fail = String;

/// Run `clyops-config` with `args` (excluding the program name); returns the
/// exit status, or exits with status 1 after printing an error.
pub fn main(args: &[String]) -> i32 {
    let mut cli = cli();
    let values = cli.run_with(args);
    let path = cli.command_path();
    let file = values.str("file").to_string();
    let prefixes: Vec<String> = values.strs("prefix").into_iter().map(String::from).collect();
    let schema = || load_schema(values.str("CLYOPS_CONFIG_SCHEMA"), values.str("CLYOPS_CONFIG_TOOL"));
    let mut out = std::io::stdout().lock();
    let result = match path.first().map(String::as_str) {
        Some("resolve") => {
            let schema = match values.str("CLYOPS_CONFIG_SCHEMA").is_empty() && values.str("CLYOPS_CONFIG_TOOL").is_empty() {
                true => None,
                false => schema().map(Some).unwrap_or_else(|e| clyops::die(1, &e)),
            };
            resolve(&file, &prefixes, schema.as_ref(), values.bool("CLYOPS_CONFIG_JSON"), &mut out)
        }
        Some("check") => schema().and_then(|schema| {
            let strict: Vec<String> = values.strs("CLYOPS_CONFIG_STRICT").into_iter().map(String::from).collect();
            check(&file, &prefixes, &schema, &strict, values.bool("CLYOPS_CONFIG_JSON"), &mut out)
        }),
        Some("set") => set(&file, values.str("assignment"), values.str("CLYOPS_CONFIG_IN")),
        Some("unset") => unset(&file, values.str("key"), values.str("CLYOPS_CONFIG_IN")),
        Some("argv") => schema().and_then(|schema| argv(&file, &prefixes, &schema, values.bool("CLYOPS_CONFIG_ENV"), &mut out)),
        _ => Err("Missing command".into()),
    };
    let _ = out.flush();
    match result {
        Ok(status) => status,
        // Errors print even under CLYOPS_SILENT, as the library's own usage errors do.
        Err(e) => clyops::die(1, &e),
    }
}

/// The schema from `--schema FILE` (`-` for stdin) or `--tool PROGRAM`.
fn load_schema(file: &str, tool: &str) -> Result<Value, Fail> {
    match (file, tool) {
        ("", "") => Err("This command needs the program's schema: --schema FILE or --tool PROGRAM".into()),
        (_, "") => {
            let text = if file == "-" {
                let mut text = String::new();
                std::io::stdin().read_to_string(&mut text).map(|_| text)
            } else {
                std::fs::read_to_string(file)
            }
            .map_err(|e| format!("Cannot read the schema {file}: {e}"))?;
            serde_json::from_str(&text).map_err(|e| format!("The schema {file} is not JSON: {e}"))
        }
        ("", _) => clyops_each::probe_schema(tool, &[]).map_err(|e| format!("{tool}: {e}")),
        _ => Err("Give --schema or --tool, not both".into()),
    }
}

/// The schema's top-level options by name.
fn options(schema: &Value) -> BTreeMap<String, &Value> {
    schema["options"].as_array().into_iter().flatten().filter_map(|o| Some((o["name"].as_str()?.to_string(), o))).collect()
}

fn read_or_fail(file: &str, prefixes: &[String]) -> Result<(Read, bool), Fail> {
    let grouped = prefixes.is_empty();
    let mode = if grouped { Mode::Grouped } else { Mode::Program(prefixes.to_vec()) };
    Ok((read::read(file, &mode)?, grouped))
}

fn tree_json(node: &Include) -> Value {
    let includes: Vec<Value> = node.includes.iter().map(tree_json).collect();
    if node.line == 0 {
        return json!({"file": node.file, "includes": includes});
    }
    json!({"file": node.file, "line": node.line, "optional": node.optional, "missing": node.missing, "includes": includes})
}

fn emit(out: &mut dyn Write, text: &str) -> Result<(), Fail> {
    out.write_all(text.as_bytes()).map_err(|e| format!("Cannot write the output: {e}"))
}

/// `resolve`: the effective values.
pub fn resolve(file: &str, prefixes: &[String], schema: Option<&Value>, as_json: bool, out: &mut dyn Write) -> Result<i32, Fail> {
    let (read, grouped) = read_or_fail(file, prefixes)?;
    let secrets: HashSet<String> = match schema {
        Some(schema) => options(schema).into_iter().filter(|(_, o)| o["secret"] == true).map(|(n, _)| n).collect(),
        None => HashSet::new(),
    };
    let shown = |e: &Entry| if secrets.contains(&e.key) { "***".to_string() } else { e.value.clone() };
    let winners = read.winners(grouped);
    if as_json {
        let entry = |e: &Entry| json!({"value": shown(e), "prefix": e.prefix, "file": e.file, "line": e.line});
        let mut values = Map::new();
        for ((prefix, key), e) in &winners {
            if grouped {
                let group = values.entry(prefix.clone()).or_insert_with(|| Value::Object(Map::new()));
                group.as_object_mut().expect("object").insert(key.clone(), entry(e));
            } else {
                values.insert(key.clone(), entry(e));
            }
        }
        let doc = json!({"values": values, "include": tree_json(&read.tree)});
        emit(out, &format!("{}\n", serde_json::to_string_pretty(&doc).expect("JSON")))?;
    } else {
        for ((prefix, key), e) in &winners {
            emit(out, &format!("{prefix}{key}={}\n", shown(e)))?;
        }
    }
    Ok(0)
}

/// One `check` finding.
#[derive(Clone, Debug)]
pub struct Finding {
    pub kind: &'static str,
    pub entry: Entry,
    pub message: String,
}

impl Finding {
    fn error(&self) -> bool {
        matches!(self.kind, "unknown" | "invalid")
    }
}

fn bool_word(value: &str) -> bool {
    matches!(value.to_ascii_lowercase().as_str(), "true" | "false" | "1" | "0" | "yes" | "no" | "on" | "off")
}

fn is_path_rule(rule: &str) -> bool {
    rule == "path" || rule.starts_with("file:") || rule.starts_with("dir:")
}

/// The findings for `file` read with `prefixes` against `schema`.
pub fn findings(file: &str, prefixes: &[String], schema: &Value, extra_strict: &[String]) -> Result<Vec<Finding>, Fail> {
    if prefixes.is_empty() {
        return Err("check needs the program's prefixes, in its order".into());
    }
    let (read, _) = read_or_fail(file, prefixes)?;
    let options = options(schema);
    let strict: HashSet<String> = schema["config"]["strict"]
        .as_array()
        .into_iter()
        .flatten()
        .filter_map(|p| p.as_str().map(String::from))
        .chain(extra_strict.iter().cloned())
        .collect();
    let mut found = Vec::new();
    for (i, e) in read.entries.iter().enumerate() {
        let finding = |kind, message: String| Finding { kind, entry: e.clone(), message };
        match options.get(&e.key) {
            None if strict.contains(&e.prefix) => {
                found.push(finding("unknown", format!("{} is not an option (prefix {} is strict)", e.key, e.prefix)))
            }
            None => found.push(finding("ignored", format!("{} is not an option; the program ignores it", e.key))),
            Some(option) => {
                if let Some(problem) = invalid(option, e) {
                    found.push(finding("invalid", problem));
                }
            }
        }
        if let Some(later) = read.entries[i + 1..].iter().find(|l| l.key == e.key) {
            found.push(finding("overridden", format!("{} is overridden by {}:{}", e.key, later.file, later.line)));
        }
    }
    Ok(found)
}

/// Why `option` refuses the value of `e`, or None.
fn invalid(option: &Value, e: &Entry) -> Option<String> {
    let name = format!("--{}", e.key);
    if option["isFlag"] == true {
        return (!bool_word(&e.value))
            .then(|| format!("Config value for {name} must be a boolean, got '{}'", redact(option, &e.value, &e.value)));
    }
    let rule = option["validation"].as_str().unwrap_or("");
    if rule.is_empty() || e.value.is_empty() || !clyops::is_known_rule(rule) {
        return None;
    }
    let dir = e.file.rsplit_once('/').map(|(d, _)| if d.is_empty() { "/" } else { d }).unwrap_or("/");
    let value = if is_path_rule(rule) && !(rule == "file:executable" && !e.value.contains('/')) {
        read::join_norm(dir, &e.value)
    } else {
        e.value.clone()
    };
    clyops::validate(&value, rule, &name).err().map(|msg| redact(option, &msg, &e.value))
}

/// `text` with a secret option's `value` replaced by `***`.
fn redact(option: &Value, text: &str, value: &str) -> String {
    if option["secret"] == true && !value.is_empty() {
        text.replace(value, "***")
    } else {
        text.to_string()
    }
}

/// `check`: print the findings; 1 when any is an error.
pub fn check(
    file: &str,
    prefixes: &[String],
    schema: &Value,
    strict: &[String],
    as_json: bool,
    out: &mut dyn Write,
) -> Result<i32, Fail> {
    let found = findings(file, prefixes, schema, strict)?;
    if as_json {
        let list: Vec<Value> = found
            .iter()
            .map(|f| {
                json!({"kind": f.kind, "error": f.error(), "prefix": f.entry.prefix, "key": f.entry.key,
                       "file": f.entry.file, "line": f.entry.line, "message": f.message})
            })
            .collect();
        emit(out, &format!("{}\n", serde_json::to_string_pretty(&list).expect("JSON")))?;
    } else {
        for f in &found {
            emit(out, &format!("{}:{}: {}: {}\n", f.entry.file, f.entry.line, f.kind, f.message))?;
        }
    }
    Ok(i32::from(found.iter().any(Finding::error)))
}

/// After an edit, the line that wins for `key` in the stack read from `top`.
fn winner(top: &str, key: &edit::Key) -> Result<Option<Entry>, Fail> {
    let read = read::read(top, &Mode::Grouped)?;
    let winners = read.winners(true);
    Ok(winners.get(&(key.prefix.clone(), key.key.clone())).map(|e| (*e).clone()))
}

/// `set`: write the line, then warn when a later line overrides it.
pub fn set(file: &str, assignment: &str, top: &str) -> Result<i32, Fail> {
    let Some((key_text, value)) = assignment.split_once('=') else {
        return Err(format!("'{assignment}' is not KEY=VALUE"));
    };
    let key = edit::Key::parse(key_text)?;
    edit::check_value(value)?;
    let line = edit::set(file, &key, assignment)?;
    let top = if top.is_empty() { file } else { top };
    if let Some(w) = winner(top, &key)? {
        if (w.file.as_str(), w.line) != (read::absolute(file).as_str(), line) {
            clyops::warn(&format!("{} is overridden by {}:{}", key.text(), w.file, w.line));
        }
    }
    Ok(0)
}

/// `unset`: remove the lines, then warn when another line still sets the key.
pub fn unset(file: &str, key: &str, top: &str) -> Result<i32, Fail> {
    let key = edit::Key::parse(key)?;
    edit::unset(file, &key)?;
    let top = if top.is_empty() { file } else { top };
    if let Some(w) = winner(top, &key)? {
        clyops::warn(&format!("{} is still set by {}:{}", key.text(), w.file, w.line));
    }
    Ok(0)
}

/// Whether option `o` is the program's own config file option, which `argv`
/// leaves out.
fn is_config_option(schema: &Value, o: &Value) -> bool {
    o["name"] == schema["config"]["option"] || matches!(o["role"].as_str(), Some("config-file" | "config-json"))
}

/// `argv`: the command line (or, with `env`, the secret variables) from the
/// config, NUL-terminated.
pub fn argv(file: &str, prefixes: &[String], schema: &Value, env: bool, out: &mut dyn Write) -> Result<i32, Fail> {
    if prefixes.is_empty() {
        return Err("argv needs the prefixes to read".into());
    }
    let (read, _) = read_or_fail(file, prefixes)?;
    // A rule this library can't check is treated as no rule.
    let mut schema = schema.clone();
    if let Some(list) = schema["options"].as_array_mut() {
        for o in list.iter_mut() {
            if !o["validation"].as_str().map_or(true, clyops::is_known_rule) {
                o["validation"] = json!("");
            }
        }
    }
    let options = options(&schema);
    let mut input = Map::new();
    let mut errors = Vec::new();
    for ((_, key), e) in read.winners(false) {
        match options.get(&key) {
            None => errors.push(format!("{key} ({}:{}) is not an option of the program", e.file, e.line)),
            Some(o) if is_config_option(&schema, o) => {}
            Some(o) => {
                if o["secret"] == true && clyops_each::argv::option_env(o).map_or(true, str::is_empty) {
                    errors.push(format!("--{key} is secret but names no environment variable (env)"));
                    continue;
                }
                let value = if o["isArray"] == true { json!([e.value]) } else { json!(e.value) };
                input.insert(key, value);
            }
        }
    }
    if errors.is_empty() {
        let tool = clyops_each::argv::select(&schema, &[])?;
        match clyops_each::argv::to_argv(&tool, &input) {
            Ok(built) => {
                if env {
                    for (name, value) in &built.secret_env {
                        emit(out, &format!("{name}={value}\0"))?;
                    }
                } else {
                    for word in &built.argv {
                        emit(out, &format!("{word}\0"))?;
                    }
                    if !built.secret_env.is_empty() {
                        let names: Vec<&str> = built.secret_env.keys().map(String::as_str).collect();
                        clyops::info(&format!("Secret options go in the environment ({}): run argv --env", names.join(", ")));
                    }
                }
                return Ok(0);
            }
            Err(e) => errors.extend(e),
        }
    }
    Err(errors.join("\n"))
}
