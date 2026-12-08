//! JSON input to a command line through a tool's `--help-json-schema`
//! (spec/SPEC.md section 13), as `toArgv` in clyops-tools does it.

use serde_json::{Map, Value};
use std::collections::BTreeMap;

/// The schema of one runnable tool: a program without commands, or a command
/// expanded with what it inherits (spec section 13, "Commands").
#[derive(Clone, Debug)]
pub struct Tool {
    pub command: Vec<String>,
    pub options: Vec<Value>,
    pub arguments: Vec<Value>,
    pub roles: Vec<Value>,
}

impl Tool {
    /// Whether the tool declares an `out` role named `name` (spec section 14).
    pub fn writes_role(&self, name: &str) -> bool {
        self.roles.iter().any(|r| r["name"] == name && r["direction"] == "out")
    }

    /// Every option and argument with the input keys that match it, options first.
    pub fn inputs(&self) -> Vec<(&Value, Vec<String>)> {
        self.options
            .iter()
            .filter(|o| o["name"] != "help")
            .chain(self.arguments.iter())
            .map(|item| (item, input_keys(item)))
            .collect()
    }
}

fn str_of<'a>(item: &'a Value, key: &str) -> &'a str {
    item[key].as_str().unwrap_or("")
}

/// Input keys for an option or argument, in order of preference: the name with
/// `-` as `_`, the name, and the variable name in lower case.
pub fn input_keys(item: &Value) -> Vec<String> {
    let name = str_of(item, "name");
    let variable = item["variableName"].as_str().unwrap_or(name).to_lowercase();
    let mut out: Vec<String> = Vec::new();
    for key in [name.replace('-', "_"), name.to_string(), variable] {
        if !key.is_empty() && !out.contains(&key) {
            out.push(key);
        }
    }
    out
}

/// Expand `schema` to the tool `words` select: for a program with commands,
/// the words (after the program) are followed through its command tree, past
/// options and their values (global options may come before a command), down
/// to a command without commands.
pub fn select(schema: &Value, words: &[String]) -> Result<Tool, String> {
    let commands = |s: &Value| s["commands"].as_array().cloned().unwrap_or_default();
    let names =
        |s: &Value| commands(s).iter().filter_map(|c| c["name"].as_str().map(str::to_string)).collect::<Vec<_>>().join(", ");
    let mut chain = vec![schema];
    let mut rest = words.iter();
    while !commands(chain[chain.len() - 1]).is_empty() {
        let node = chain[chain.len() - 1];
        let Some(word) = rest.next() else {
            return Err(format!("the command words name none of its commands ({})", names(node)));
        };
        if word == "--" {
            return Err(format!("the command words name none of its commands ({})", names(node)));
        }
        if word.starts_with('-') {
            if takes_value(&chain, word) {
                rest.next();
            }
            continue;
        }
        let Some(child) = node["commands"].as_array().and_then(|c| c.iter().find(|c| c["name"] == word.as_str())) else {
            return Err(format!("'{word}' is none of its commands ({})", names(node)));
        };
        chain.push(child);
    }
    Ok(flatten(&chain))
}

/// Whether option word `word` (`--name`, `-n`) takes the next word as its value.
fn takes_value(chain: &[&Value], word: &str) -> bool {
    let matches = |o: &Value| match word.strip_prefix("--") {
        Some(long) => !long.contains('=') && o["name"] == long,
        None => word.chars().count() == 2 && o["shortName"] == word[1..],
    };
    chain
        .iter()
        .rev()
        .flat_map(|s| s["options"].as_array().into_iter().flatten())
        .find(|o| matches(o))
        .is_some_and(|o| o["isFlag"] != true)
}

fn flatten(chain: &[&Value]) -> Tool {
    let list = |s: &Value, key: &str| s[key].as_array().cloned().unwrap_or_default();
    let leaf = chain[chain.len() - 1];
    let mut roles: Vec<Value> = Vec::new();
    for level in chain.iter().rev() {
        for role in list(level, "roles") {
            if !roles.iter().any(|r| r["name"] == role["name"]) {
                roles.push(role);
            }
        }
    }
    // Nearest first; a command's option shadows an ancestor's of the same name (1.7).
    let mut options: Vec<Value> = Vec::new();
    for option in chain.iter().rev().flat_map(|s| list(s, "options")) {
        if !options.iter().any(|o| o["name"] == option["name"]) {
            options.push(option);
        }
    }
    let command = chain[1..].iter().filter_map(|s| s["name"].as_str().map(str::to_string)).collect();
    Tool { command, options, arguments: list(leaf, "arguments"), roles }
}

/// A command line built from input.
#[derive(Debug, Default, PartialEq)]
pub struct Argv {
    pub argv: Vec<String>,
    /// `argv` with secret values as `***`.
    pub shown: Vec<String>,
    /// Secret options passed in the environment, by variable name.
    pub secret_env: BTreeMap<String, String>,
}

/// The environment variable an option reads (spec section 8, `env`), or None
/// for array options and `help`. Schemas from before `env` existed give the same
/// answer from `variableName`.
pub fn option_env(option: &Value) -> Option<&str> {
    match option.get("env") {
        Some(env) => env.as_str(),
        None if option["isArray"] == true || option["name"] == "help" => None,
        None => option["variableName"].as_str(),
    }
}

fn is_bare_flag(option: &Value) -> bool {
    let mut choices: Vec<&str> =
        option["choices"].as_array().map(|c| c.iter().filter_map(Value::as_str).collect()).unwrap_or_default();
    choices.sort_unstable();
    option["isFlag"] == true && choices != ["false", "true"]
}

fn is_json_rule(rule: &str) -> bool {
    rule == "json" || rule.starts_with("json:")
}

/// Rules checked before anything runs: everything but paths, since an earlier
/// record may create the file. `json:SCHEMA` values are checked as JSON.
fn checked(rule: &str) -> bool {
    !(rule.is_empty() || rule == "path" || rule.starts_with("file:") || rule.starts_with("dir:"))
}

fn text(value: &Value) -> String {
    crate::template::text(value)
}

/// Map `input` (keyed by the first input key of each option or argument) onto
/// `tool`'s command line. Positionals come first, unless one starts with `-`:
/// then options, `--` and the positionals.
pub fn to_argv(tool: &Tool, input: &Map<String, Value>) -> Result<Argv, Vec<String>> {
    let mut out = Argv::default();
    let mut errors = Vec::new();
    let pick = |item: &Value| -> Option<&Value> { input_keys(item).iter().find_map(|k| input.get(k)).filter(|v| !v.is_null()) };
    let check = |errors: &mut Vec<String>, value: &str, rule: &str, label: &str| {
        if checked(rule) && !value.is_empty() {
            if let Err(e) = clyops::validate(value, rule, label) {
                errors.push(e);
            }
        }
    };

    let (mut options, mut shown) = (Vec::new(), Vec::new());
    for option in tool.options.iter().filter(|o| o["name"] != "help") {
        let Some(value) = pick(option) else { continue };
        let name = str_of(option, "name");
        let label = format!("--{name}");
        let rule = str_of(option, "validation");
        if is_bare_flag(option) {
            let word = match value {
                Value::Bool(b) => Some(*b),
                Value::String(_) | Value::Number(_) => match text(value).to_ascii_lowercase().as_str() {
                    "true" | "1" | "yes" | "on" => Some(true),
                    "false" | "0" | "no" | "off" => Some(false),
                    _ => None,
                },
                _ => None,
            };
            match word {
                Some(set) => {
                    let flag = if set { label } else { format!("--no-{name}") };
                    shown.push(flag.clone());
                    options.push(flag);
                }
                None => {
                    errors.push(format!("{label} must be a boolean (true/false, yes/no, 1/0, on/off), got '{}'", text(value)))
                }
            }
            continue;
        }
        let secret = option["secret"] == true;
        let is_array = option["isArray"] == true;
        if secret && !is_array {
            let v = text(value);
            check(&mut errors, &v, rule, &label);
            let variable = option_env(option).unwrap_or_else(|| str_of(option, "variableName"));
            out.secret_env.insert(variable.to_string(), v);
            continue;
        }
        let items = match value {
            Value::Array(items) if !is_json_rule(rule) || is_array => items.clone(),
            other => vec![other.clone()],
        };
        for item in items {
            let v = text(&item);
            check(&mut errors, &v, rule, &label);
            options.push(label.clone());
            shown.push(label.clone());
            shown.push(if secret { "***".into() } else { v.clone() });
            options.push(v);
        }
    }
    // `shown` mirrors `options` entry for entry.
    debug_assert_eq!(options.len(), shown.len());

    let mut positionals = Vec::new();
    let mut skipped: Vec<&Value> = Vec::new();
    for argument in &tool.arguments {
        let Some(value) = pick(argument) else {
            skipped.push(argument);
            continue;
        };
        let name = str_of(argument, "name");
        for gap in skipped.drain(..) {
            let default = str_of(gap, "default");
            if default.is_empty() {
                errors.push(format!("{name} is given, so {} must be too", str_of(gap, "name")));
            } else {
                positionals.push(default.to_string());
            }
        }
        let rule = str_of(argument, "validation");
        let variadic = argument["isVariadic"] == true;
        let items = match value {
            Value::Array(items) if !is_json_rule(rule) || variadic => items.clone(),
            other => vec![other.clone()],
        };
        for item in items {
            let v = text(&item);
            check(&mut errors, &v, rule, name);
            positionals.push(v);
        }
    }
    if !errors.is_empty() {
        return Err(errors);
    }
    if positionals.iter().any(|p| p.starts_with('-')) {
        out.argv = options.into_iter().chain(["--".to_string()]).chain(positionals.iter().cloned()).collect();
        out.shown = shown.into_iter().chain(["--".to_string()]).chain(positionals).collect();
    } else {
        out.argv = positionals.iter().cloned().chain(options).collect();
        out.shown = positionals.into_iter().chain(shown).collect();
    }
    Ok(out)
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    fn tool() -> Tool {
        let schema = json!({
            "clyops": 1,
            "arguments": [
                {"name": "input", "default": "", "validation": "", "isVariadic": false},
                {"name": "mode", "default": "fast", "validation": "choice:fast,slow", "isVariadic": false},
                {"name": "rest", "default": "", "validation": "int", "isVariadic": true}
            ],
            "options": [
                {"name": "dry-run", "variableName": "DRY_RUN", "isFlag": true, "isArray": false, "choices": [], "validation": ""},
                {"name": "tag", "variableName": "TAG", "isFlag": false, "isArray": true, "choices": [], "validation": ""},
                {"name": "key", "variableName": "API_KEY", "isFlag": false, "isArray": false, "choices": [], "validation": "", "secret": true},
                {"name": "port", "variableName": "PORT", "isFlag": false, "isArray": false, "choices": [], "validation": "port"},
                {"name": "help", "variableName": "HELP", "isFlag": true, "isArray": false, "choices": [], "validation": ""}
            ],
            "roles": [{"name": "result", "direction": "out"}]
        });
        select(&schema, &[]).unwrap()
    }

    fn input(v: Value) -> Map<String, Value> {
        v.as_object().unwrap().clone()
    }

    #[test]
    fn maps_values() {
        let t = tool();
        let a = to_argv(&t, &input(json!({"input": "a.wav", "rest": [1, 2], "dry_run": "yes", "tag": ["x", "y"], "key": "s3"})))
            .unwrap();
        assert_eq!(a.argv, ["a.wav", "fast", "1", "2", "--dry-run", "--tag", "x", "--tag", "y"]);
        assert_eq!(a.secret_env.get("API_KEY").unwrap(), "s3");
        let a = to_argv(&t, &input(json!({"input": "-x", "dry_run": false}))).unwrap();
        assert_eq!(a.argv, ["--no-dry-run", "--", "-x"]);
        assert!(t.writes_role("result"));
    }

    #[test]
    fn reads_env() {
        let t = tool();
        let env: Vec<Option<&str>> = t.options.iter().map(option_env).collect();
        assert_eq!(env, [Some("DRY_RUN"), None, Some("API_KEY"), Some("PORT"), None]);
        assert_eq!(option_env(&json!({"name": "x", "variableName": "X", "env": null})), None);
        assert_eq!(option_env(&json!({"name": "x", "variableName": "X", "env": "Y"})), Some("Y"));
    }

    #[test]
    fn reports_errors() {
        let t = tool();
        let e = to_argv(&t, &input(json!({"dry_run": "maybe", "port": "99999", "mode": "slow"}))).unwrap_err();
        assert_eq!(e[0], "--dry-run must be a boolean (true/false, yes/no, 1/0, on/off), got 'maybe'");
        assert!(e[1].starts_with("--port"), "{e:?}");
        assert_eq!(e[2], "mode is given, so input must be too");
    }

    #[test]
    fn selects_commands() {
        let schema = json!({
            "options": [{"name": "verbose", "variableName": "VERBOSE", "isFlag": true}, {"name": "mode", "variableName": "MODE", "isFlag": true}],
            "commands": [{"name": "db", "options": [{"name": "url", "isFlag": false}, {"name": "mode", "isFlag": false}], "commands": [
                {"name": "migrate", "options": [{"name": "steps"}, {"name": "verbose", "isFlag": true, "description": "migrate's"}], "arguments": [], "roles": [{"name": "result", "direction": "out"}]}
            ]}]
        });
        let words = |w: &[&str]| w.iter().map(|s| s.to_string()).collect::<Vec<_>>();
        let t = select(&schema, &words(&["db", "migrate", "x"])).unwrap();
        let names: Vec<&str> = t.options.iter().map(|o| o["name"].as_str().unwrap()).collect();
        // migrate's own --verbose shadows the program's.
        assert_eq!(t.command, ["db", "migrate"]);
        assert_eq!(names, ["steps", "verbose", "url", "mode"]);
        assert_eq!(t.options[1]["description"], "migrate's");
        assert!(t.writes_role("result"));
        // Global options, with or without values, may come before a command; shadowed options use the deepest definition.
        assert!(select(&schema, &words(&["--verbose", "db", "--url", "migrate", "migrate"])).is_ok());
        assert!(select(&schema, &words(&["db", "--mode", "migrate", "migrate"])).is_ok());
        assert!(select(&schema, &words(&["--url=x", "db", "migrate"])).is_ok());
        assert_eq!(select(&schema, &words(&["db"])).unwrap_err(), "the command words name none of its commands (migrate)");
        assert_eq!(select(&schema, &words(&["dbx"])).unwrap_err(), "'dbx' is none of its commands (db)");
    }
}
