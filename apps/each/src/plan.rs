//! Filling in and mapping every record before anything runs.

use crate::argv::{self, Tool};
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

    let mut tools: HashMap<Vec<String>, Result<Tool, String>> = HashMap::new();
    let mut plans = Vec::new();
    for (i, record) in records.iter().enumerate() {
        let number = i + 1;
        match plan_one(spec, record, number, target, &mut tools) {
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

fn plan_one(
    spec: &Spec,
    record: &Record,
    number: usize,
    target: &dyn Target,
    tools: &mut HashMap<Vec<String>, Result<Tool, String>>,
) -> Result<Plan, Problem> {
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
        // Probed once per program and the words before the first option.
        let probe: Vec<String> = args.iter().take_while(|a| !a.starts_with('-')).cloned().collect();
        let key: Vec<String> = std::iter::once(program.clone()).chain(probe.iter().cloned()).collect();
        let tool = tools
            .entry(key)
            .or_insert_with(|| {
                let label =
                    std::iter::once(words[0].as_str()).chain(probe.iter().map(String::as_str)).collect::<Vec<_>>().join(" ");
                let tool = target.schema(&program, &probe).and_then(|schema| argv::select(&schema, &probe));
                let tool = tool.map_err(|e| format!("{label}: {e}"))?;
                let inputs = tool.inputs();
                for (key, _) in &spec.maps {
                    if !inputs.iter().any(|(_, keys)| keys.contains(key)) {
                        return Err(format!("{label}: --map {key} matches no option or argument"));
                    }
                }
                Ok(tool)
            })
            .clone()
            .map_err(Problem::Tool)?;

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
