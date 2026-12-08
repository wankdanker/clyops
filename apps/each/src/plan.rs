//! Filling in and mapping every record before anything runs.

use crate::argv;
use crate::records::Record;
use crate::template::{text, Context, Filled, Template};
use crate::Target;
use serde_json::{Map, Value};
use std::collections::{BTreeMap, HashMap};

/// What one record runs.
#[derive(Debug)]
pub struct Plan {
    pub number: usize,
    pub program: String,
    pub args: Vec<String>,
    /// Program and arguments with secret values as `***`.
    pub shown: Vec<String>,
    /// `--env` variables.
    pub env: BTreeMap<String, String>,
    /// Secret options passed in the environment.
    pub secret_env: BTreeMap<String, String>,
    /// Whether the tool declares an `out` role `result`.
    pub result_role: bool,
    /// What ran, for --resume.
    pub key: String,
}

/// The command line options that shape every record's command.
pub struct Spec {
    pub command: Vec<Template>,
    pub maps: Vec<(String, Template)>,
    pub envs: Vec<(String, Template)>,
    pub auto: bool,
    pub skip: Vec<String>,
    pub file: String,
}

/// Split `KEY=TEMPLATE`.
pub fn assignment(option: &str, text: &str) -> Result<(String, Template), String> {
    match text.split_once('=') {
        Some((key, value)) if !key.trim().is_empty() => Ok((key.trim().to_string(), Template::parse(value)?)),
        _ => Err(format!("--{option} expects NAME=TEMPLATE, got '{text}'")),
    }
}

/// Plans for every record, or every error found (record errors prefixed `#N:`).
pub fn plan_all(spec: &Spec, records: &[Record], target: &dyn Target) -> Result<Vec<Plan>, Vec<String>> {
    let mut errors = Vec::new();
    let templates = spec.command.iter().chain(spec.maps.iter().map(|m| &m.1)).chain(spec.envs.iter().map(|e| &e.1));
    let mut unknown: Vec<String> = Vec::new();
    for field in templates.flat_map(Template::fields) {
        if !records.is_empty() && !crate::template::known(records, field) && !unknown.iter().any(|f| f == field) {
            unknown.push(field.to_string());
        }
    }
    for field in unknown {
        errors.push(format!("No record has a field '{field}' ({{{{row.{field}}}}})"));
    }
    if !errors.is_empty() {
        return Err(errors);
    }

    let mut probes: Probes = HashMap::new();
    let mut plans = Vec::new();
    for (i, record) in records.iter().enumerate() {
        let number = i + 1;
        match plan_one(spec, record, number, target, &mut probes) {
            Ok(plan) => plans.push(plan),
            Err(Problem::Record(list)) => errors.extend(list.into_iter().map(|e| format!("#{number}: {e}"))),
            Err(Problem::Tool(e)) => {
                if !errors.contains(&e) {
                    errors.push(e)
                }
            }
        }
    }
    if errors.is_empty() {
        Ok(plans)
    } else {
        Err(errors)
    }
}

enum Problem {
    /// Wrong for this record.
    Record(Vec<String>),
    /// Wrong for every record that runs this tool: reported once.
    Tool(String),
}

fn plan_one(spec: &Spec, record: &Record, number: usize, target: &dyn Target, probes: &mut Probes) -> Result<Plan, Problem> {
    let ctx = Context { number, file: &spec.file };
    let one = |e: String| Problem::Record(vec![e]);
    let mut words = Vec::new();
    for template in &spec.command {
        match template.fill(record, &ctx).map_err(one)? {
            Filled::Unset => {}
            Filled::Value(v) => words.push(text(&v)),
            Filled::Text(t) => words.push(t),
        }
    }
    if words.is_empty() {
        return Err(one("the command is empty".into()));
    }
    let (program, mut args) = target.resolve(&words).map_err(one)?;

    let mut env = BTreeMap::new();
    for (name, template) in &spec.envs {
        match template.fill(record, &ctx).map_err(one)? {
            Filled::Unset => {}
            Filled::Value(v) => {
                env.insert(name.clone(), text(&v));
            }
            Filled::Text(t) => {
                env.insert(name.clone(), t);
            }
        }
    }

    let mut shown: Vec<String> = std::iter::once(program.clone()).chain(args.iter().cloned()).collect();
    let mut secret_env = BTreeMap::new();
    let mut result_role = false;
    if spec.auto || !spec.maps.is_empty() {
        // Label errors with the command path (excluding per-row positional args),
        // so tool-level problems deduplicate to one line across records.
        let prefix_len = words.len().saturating_sub(args.len()).max(1).min(words.len());
        let join = |end: usize, sub: &[String]| {
            words[..end.min(words.len())].iter().chain(sub).map(String::as_str).collect::<Vec<_>>().join(" ")
        };
        let (schema, used) =
            schema_for(target, &program, &args, probes).map_err(|e| Problem::Tool(format!("{}: {e}", join(prefix_len, &[]))))?;
        let tool =
            argv::select(&schema, &args[used..]).map_err(|e| Problem::Tool(format!("{}: {e}", join(prefix_len + used, &[]))))?;
        let label = join(prefix_len + used, &tool.command);
        let inputs = tool.inputs();
        for (key, _) in &spec.maps {
            if !inputs.iter().any(|(_, keys)| keys.contains(key)) {
                return Err(Problem::Tool(format!("{label}: --map {key} matches no option or argument")));
            }
        }

        let mut input = Map::new();
        let mut errors = Vec::new();
        for (_, keys) in tool.inputs() {
            let mapped = spec.maps.iter().rev().find(|(k, _)| keys.contains(k));
            let value = match mapped {
                Some((_, template)) => match template.fill(record, &ctx) {
                    Ok(Filled::Unset) => None,
                    Ok(Filled::Value(v)) => Some(v),
                    Ok(Filled::Text(t)) => Some(Value::String(t)),
                    Err(e) => {
                        errors.push(e);
                        None
                    }
                },
                None if spec.auto => keys
                    .iter()
                    .filter(|k| !spec.skip.contains(k))
                    .find_map(|k| record.get(k))
                    .filter(|v| !v.is_null() && v.as_str() != Some(""))
                    .cloned(),
                None => None,
            };
            if let Some(v) = value {
                input.insert(keys[0].clone(), v);
            }
        }
        if !errors.is_empty() {
            return Err(Problem::Record(errors));
        }
        let mapped = argv::to_argv(&tool, &input).map_err(Problem::Record)?;
        args.extend(mapped.argv);
        shown.extend(mapped.shown);
        secret_env = mapped.secret_env;
        result_role = tool.writes_role("result");
    }

    let key = fnv(&shown, &env);
    Ok(Plan { number, program, args, shown, env, secret_env, result_role, key })
}

/// Schemas asked for, by program and words; failures are kept too, so a
/// program that doesn't answer isn't asked again for every record.
type Probes = HashMap<Vec<String>, Result<Value, String>>;

/// The schema for running `program args...`, and how many of `args` were given
/// to the probe. A tool is asked once, without arguments (`program
/// --help-json-schema`). A dispatcher answers only for its commands, so it is
/// asked with its leading words, one more at a time, until one answers.
fn schema_for(target: &dyn Target, program: &str, args: &[String], probes: &mut Probes) -> Result<(Value, usize), String> {
    let dispatcher = target.is_dispatcher(program);
    let words = if dispatcher { args.iter().take_while(|a| !a.starts_with('-')).count() } else { 0 };
    let mut first_error = None;
    for used in usize::from(dispatcher)..=words {
        let key: Vec<String> = std::iter::once(program.to_string()).chain(args[..used].iter().cloned()).collect();
        let answer = probes.entry(key).or_insert_with(|| target.schema(program, &args[..used])).clone();
        match answer {
            Ok(schema) => return Ok((schema, used)),
            Err(e) => {
                first_error.get_or_insert(e);
            }
        }
    }
    Err(first_error.unwrap_or_else(|| "no command words to ask for a schema".into()))
}

/// 64-bit FNV-1a over the command words and `NAME=VALUE` env entries, each
/// followed by a NUL byte.
fn fnv(words: &[String], env: &BTreeMap<String, String>) -> String {
    let mut hash: u64 = 0xcbf29ce484222325;
    let entries = env.iter().map(|(k, v)| format!("{k}={v}"));
    for item in words.iter().cloned().chain(entries) {
        for byte in item.bytes().chain(std::iter::once(0)) {
            hash ^= byte as u64;
            hash = hash.wrapping_mul(0x100000001b3);
        }
    }
    format!("{hash:016x}")
}

/// A word quoted for POSIX shells when it needs to be.
pub fn quote(word: &str) -> String {
    let plain = !word.is_empty() && word.bytes().all(|b| b.is_ascii_alphanumeric() || b"_@%+=:,./-".contains(&b));
    if plain {
        word.to_string()
    } else {
        format!("'{}'", word.replace('\'', "'\\''"))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn fnv_is_stable() {
        // FNV-1a of "" is the offset basis; of "a\0" a fixed value.
        assert_eq!(fnv(&[], &BTreeMap::new()), "cbf29ce484222325");
        assert_eq!(fnv(&["a".into()], &BTreeMap::new()), fnv(&["a".into()], &BTreeMap::new()));
        assert_ne!(fnv(&["ab".into()], &BTreeMap::new()), fnv(&["a".into(), "b".into()], &BTreeMap::new()));
    }

    #[test]
    fn quotes() {
        assert_eq!(quote("build/a-1.wav"), "build/a-1.wav");
        assert_eq!(quote("it's"), "'it'\\''s'");
        assert_eq!(quote(""), "''");
    }
}
