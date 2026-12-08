//! clyops-each: run a command once for each record of a CSV, TSV, JSON or
//! JSONL file, filling its words, arguments and environment from the record
//! (spec/SPEC.md section 16).
//!
//! The same code backs the `clyops-each` program and a dispatcher's `--each`
//! option: they differ only in the [`Target`] that turns filled-in command
//! words into a program to run.
//!
//! ```text
//! clyops-each list.csv --map input='{{row.url}}' -P 4 -- mytool render
//! mytool --each list.csv --auto -- media to-pcm
//! ```

pub mod argv;
pub mod plan;
pub mod records;
pub mod run;
pub mod template;

use clyops::Cli;
use std::io::Read;
use std::process::{Command, Stdio};
use std::time::{Duration, Instant};

/// How long a tool may take to answer `--help-json-schema`.
const PROBE_TIMEOUT: Duration = Duration::from_secs(5);
/// Errors listed before the rest are only counted.
const MAX_ERRORS: usize = 20;

/// Where filled-in command words lead.
pub trait Target {
    /// The program to run and its arguments.
    fn resolve(&self, words: &[String]) -> Result<(String, Vec<String>), String>;

    /// `program`'s `--help-json-schema`, asked with `words` (the arguments
    /// before the first option) in front of it.
    fn schema(&self, program: &str, words: &[String]) -> Result<serde_json::Value, String> {
        probe_schema(program, words)
    }

    /// Whether `program` is a dispatcher, which answers `--help-json-schema`
    /// only for its commands: its first line is a shebang running
    /// clyops-dispatch.
    fn is_dispatcher(&self, program: &str) -> bool {
        find_program(program).is_some_and(|path| {
            let mut head = [0u8; 256];
            let n = std::fs::File::open(path).and_then(|mut f| f.read(&mut head)).unwrap_or(0);
            let first = head[..n].split(|b| *b == b'\n').next().unwrap_or_default();
            first.starts_with(b"#!") && first.windows(15).any(|w| w == b"clyops-dispatch")
        })
    }
}

/// `program` as a path: as given when it names a directory, else found on `PATH`.
fn find_program(program: &str) -> Option<std::path::PathBuf> {
    let path = std::path::Path::new(program);
    if path.components().count() > 1 {
        return Some(path.to_path_buf());
    }
    std::env::split_paths(&std::env::var_os("PATH")?).map(|dir| dir.join(program)).find(|p| p.is_file())
}

/// The standalone program: the first word is the program, found on `PATH`.
pub struct Programs;

impl Target for Programs {
    fn resolve(&self, words: &[String]) -> Result<(String, Vec<String>), String> {
        Ok((words[0].clone(), words[1..].to_vec()))
    }
}

/// Run `program words... --help-json-schema` and parse its schema.
pub fn probe_schema(program: &str, words: &[String]) -> Result<serde_json::Value, String> {
    let mut child = Command::new(program)
        .args(words)
        .arg("--help-json-schema")
        .stdin(Stdio::null())
        .stdout(Stdio::piped())
        .stderr(Stdio::null())
        .spawn()
        .map_err(|e| format!("cannot run it: {e}"))?;
    let mut stdout = child.stdout.take().expect("piped stdout");
    let reader = std::thread::spawn(move || {
        let mut out = String::new();
        let _ = stdout.read_to_string(&mut out);
        out
    });
    let start = Instant::now();
    let status = loop {
        match child.try_wait() {
            Ok(Some(status)) => break status,
            Ok(None) if start.elapsed() < PROBE_TIMEOUT => std::thread::sleep(Duration::from_millis(10)),
            _ => {
                let _ = child.kill();
                let _ = child.wait();
                return Err("--help-json-schema did not answer in time".into());
            }
        }
    };
    let out = reader.join().unwrap_or_default();
    if !status.success() {
        return Err("--help-json-schema failed; --map and --auto need a clyops tool".into());
    }
    match serde_json::from_str::<serde_json::Value>(&out) {
        Ok(schema) if schema["clyops"] == 1 => Ok(schema),
        _ => Err("--help-json-schema gave no clyops schema; --map and --auto need a clyops tool".into()),
    }
}

/// Print errors, at most [`MAX_ERRORS`] of them, then how many more there were.
fn report_errors(errors: &[String]) {
    for e in errors.iter().take(MAX_ERRORS) {
        clyops::error(e);
    }
    if errors.len() > MAX_ERRORS {
        clyops::error(&format!("… and {} more", errors.len() - MAX_ERRORS));
    }
}

/// The command line `prog` (`clyops-each`, or `mytool --each`) accepts.
#[rustfmt::skip]
pub fn cli(prog: &str) -> Cli {
    let mut cli = Cli::new();
    cli.name(prog);
    cli.description("Run a command once for each record of a CSV, TSV, JSON or JSONL file. Command words, --map and --env values may hold {{row.FIELD}}, {{each.row}} and {{each.file}} templates; --map and --auto pass fields to the tool's options and arguments through its --help-json-schema. Every record is checked before any runs.");
    cli.epilog(&format!("Examples:\n  {prog} list.csv -- mytool render '{{{{row.url}}}}' --out 'build/{{{{row.id}}}}'\n  {prog} list.csv --map input='{{{{row.url}}}}' --map out_dir='build/{{{{row.id}}}}' -P 4 -- mytool render\n  {prog} rows.jsonl --auto --skip notes --report report.jsonl --resume -- mytool '{{{{row.command}}}}'\n\nA word, --map or --env value that is exactly one template is left out for a record whose field is missing, null or empty."));
    cli.effects(&["destructive"]);
    cli.arg("file", "Records to read: .csv, .tsv, .json (an array of objects) or .jsonl; - for stdin", "", "");
    cli.arg_variadic("command", "The command to run for each record, after --", "");
    cli.opt("CLYOPS_EACH_FORMAT", "format", "f", "optional", "Format of the file (default: from its extension)").rule("choice:csv,tsv,json,jsonl");
    cli.opt_array("CLYOPS_EACH_MAP", "map", "m", "Pass KEY=TEMPLATE to the tool's option or argument KEY (repeatable)").group("Mapping");
    cli.opt("CLYOPS_EACH_AUTO", "auto", "a", "flag", "Also pass every field named like one of the tool's options or arguments").group("Mapping");
    cli.opt_array("CLYOPS_EACH_SKIP", "skip", "", "A field --auto leaves alone (repeatable)").group("Mapping");
    cli.opt_array("CLYOPS_EACH_ENV", "env", "e", "Set environment variable NAME=TEMPLATE for the tool (repeatable)").group("Mapping");
    cli.opt("CLYOPS_EACH_PARALLEL", "parallel", "P", "1", "Records to run at once").rule("int:1-").group("Running");
    cli.opt("CLYOPS_EACH_FAIL_FAST", "fail-fast", "", "flag", "Start no record after one fails").group("Running");
    cli.opt("CLYOPS_EACH_DRY_RUN", "dry-run", "n", "flag", "Check every record and print the commands, without running them").group("Running");
    cli.opt("CLYOPS_EACH_LOGS", "logs", "", "optional", "Write each record's stdout and stderr to DIR/N.out and DIR/N.err").rule("path").group("Output");
    cli.opt("CLYOPS_EACH_REPORT", "report", "r", "optional", "Write a JSON line per finished record to FILE").rule("path").group("Output");
    cli.opt("CLYOPS_EACH_RESUME", "resume", "", "flag", "Skip records the report says succeeded, and append to it").group("Output");
    cli.requires("resume", &["report"]);
    cli
}

/// Run `prog` with `args` (excluding the program name) against `target`, and
/// return the exit status.
pub fn main(prog: &str, args: &[String], target: &dyn Target) -> i32 {
    let mut cli = cli(prog);
    let values = cli.run_with(args);
    let file = values.str("file").to_string();
    let format = match values.str("CLYOPS_EACH_FORMAT") {
        "" => records::Format::from_path(&file).unwrap_or_else(|| {
            clyops::die(1, &format!("Cannot tell the format of '{file}' from its name; use --format csv, tsv, json or jsonl"))
        }),
        name => records::Format::parse(name).expect("validated choice"),
    };
    let text = if file == "-" {
        let mut text = String::new();
        std::io::stdin().read_to_string(&mut text).map(|_| text)
    } else {
        std::fs::read_to_string(&file)
    }
    .unwrap_or_else(|e| clyops::die(1, &format!("Cannot read {file}: {e}")));
    let records = match records::parse(&text, format) {
        Ok(records) => records,
        Err(errors) => {
            report_errors(&errors.iter().map(|e| format!("{file}: {e}")).collect::<Vec<_>>());
            return 1;
        }
    };

    let die_on = |r: Result<template::Template, String>| r.unwrap_or_else(|e| clyops::die(1, &e));
    let command: Vec<template::Template> =
        values.strs("command").into_iter().map(|w| die_on(template::Template::parse(w))).collect();
    if command.is_empty() {
        clyops::die(1, &format!("Missing the command to run: {prog} FILE [OPTIONS] -- COMMAND..."));
    }
    let assignments = |option: &str, var: &str| -> Vec<(String, template::Template)> {
        values.strs(var).into_iter().map(|a| plan::assignment(option, a).unwrap_or_else(|e| clyops::die(1, &e))).collect()
    };
    let spec = plan::Spec {
        command,
        maps: assignments("map", "CLYOPS_EACH_MAP"),
        envs: assignments("env", "CLYOPS_EACH_ENV"),
        auto: values.bool("CLYOPS_EACH_AUTO"),
        skip: values.strs("CLYOPS_EACH_SKIP").into_iter().map(str::to_string).collect(),
        file: file.clone(),
    };

    let plans = match plan::plan_all(&spec, &records, target) {
        Ok(plans) => plans,
        Err(errors) => {
            report_errors(&errors);
            return 1;
        }
    };

    if values.bool("CLYOPS_EACH_DRY_RUN") {
        for p in &plans {
            // NAME=VALUE stays an assignment for the shell only with NAME= unquoted.
            let env = p.env.iter().map(|(k, v)| format!("{k}={}", plan::quote(v)));
            let words = env.chain(p.shown.iter().map(|w| plan::quote(w)));
            println!("#{} {}", p.number, words.collect::<Vec<_>>().join(" "));
        }
        return 0;
    }

    let report_path = values.str("CLYOPS_EACH_REPORT");
    let resume = values.bool("CLYOPS_EACH_RESUME");
    let done = if resume { run::succeeded(report_path) } else { Default::default() };
    let todo: Vec<&plan::Plan> = plans.iter().filter(|p| !done.contains(&p.key)).collect();
    let skipped = plans.len() - todo.len();
    let settings = run::Settings {
        parallel: values.int("CLYOPS_EACH_PARALLEL").max(1) as usize,
        fail_fast: values.bool("CLYOPS_EACH_FAIL_FAST"),
        logs: Some(values.str("CLYOPS_EACH_LOGS").to_string()).filter(|l| !l.is_empty()),
        report: (!report_path.is_empty()).then(|| run::open_report(report_path, resume)),
    };
    let totals = run::run_all(&todo, settings);
    let summary = format!(
        "{} record{}: {} ok, {} failed, {} skipped",
        plans.len(),
        if plans.len() == 1 { "" } else { "s" },
        totals.ok,
        totals.failed,
        skipped + todo.len() - totals.ok - totals.failed
    );
    if totals.failed > 0 {
        clyops::error(&summary);
        1
    } else {
        clyops::info(&summary);
        0
    }
}
