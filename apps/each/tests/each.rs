//! Runs the built clyops-each against a fake clyops tool.
#![cfg(unix)]

use std::fs;
use std::os::unix::fs::PermissionsExt;
use std::path::PathBuf;
use std::process::{Command, Output};

const BIN: &str = env!("CARGO_BIN_EXE_clyops-each");

const SCHEMA: &str = r#"{"clyops": 1, "script": "tool", "description": "A test tool",
 "arguments": [{"name": "input", "default": "", "validation": "", "isVariadic": false},
               {"name": "rest", "default": "", "validation": "int", "isVariadic": true}],
 "options": [{"name": "out-dir", "variableName": "OUT_DIR", "isFlag": false, "isArray": false, "choices": [], "validation": "path"},
             {"name": "fast", "variableName": "FAST", "isFlag": true, "isArray": false, "choices": [], "validation": ""},
             {"name": "tag", "variableName": "TAG", "isFlag": false, "isArray": true, "choices": [], "validation": ""},
             {"name": "level", "variableName": "LEVEL", "isFlag": false, "isArray": false, "choices": ["a", "b"], "validation": "choice:a,b"},
             {"name": "token", "variableName": "TOOL_TOKEN", "isFlag": false, "isArray": false, "choices": [], "validation": "", "secret": true},
             {"name": "payload", "variableName": "PAYLOAD", "isFlag": false, "isArray": false, "choices": [], "validation": "json:{\"type\": \"object\"}"},
             {"name": "help", "variableName": "HELP", "isFlag": true, "isArray": false, "choices": [], "validation": ""}],
 "roles": [{"name": "result", "direction": "out", "description": "", "contentType": "application/json", "schema": null}]}"#;

struct Dir(PathBuf);

impl Dir {
    fn new(name: &str) -> Dir {
        let root = std::env::temp_dir().join(format!("cetest-{name}-{}", std::process::id()));
        let _ = fs::remove_dir_all(&root);
        fs::create_dir_all(&root).unwrap();
        let tool = root.join("tool");
        // Prints its arguments, a variable and whether it got a token; writes
        // its first argument to the result role; fails on "fail".
        let script = format!(
            "#!/bin/sh\n# clyops-tool\ncase \" $* \" in *\" --help-json-schema \"*) echo probe >> {log}; cat <<'J'\n{SCHEMA}\nJ\nexit 0;; esac\n\
             echo \"tool $* region=${{REGION:-}} token=${{TOOL_TOKEN:-}}\"\necho \"err $1\" >&2\n\
             if [ -n \"$CLYOPS_FDS\" ]; then printf '{{\"first\": \"%s\"}}\\n' \"$1\" >&3; fi\n\
             case \" $* \" in *\" fail \"*) exit 3;; esac\nexit 0\n",
            log = root.join("probes.log").display()
        );
        fs::write(&tool, script).unwrap();
        fs::set_permissions(&tool, fs::Permissions::from_mode(0o755)).unwrap();
        Dir(root)
    }

    fn path(&self, rel: &str) -> String {
        self.0.join(rel).to_string_lossy().into_owned()
    }

    fn write(&self, rel: &str, text: &str) -> String {
        fs::write(self.0.join(rel), text).unwrap();
        self.path(rel)
    }

    fn read(&self, rel: &str) -> String {
        fs::read_to_string(self.0.join(rel)).unwrap_or_default()
    }

    fn run(&self, args: &[&str]) -> Output {
        Command::new(BIN).args(args).current_dir(&self.0).env("CLYOPS_SILENT", "").env_remove("CLYOPS_FDS").output().unwrap()
    }
}

impl Drop for Dir {
    fn drop(&mut self) {
        let _ = fs::remove_dir_all(&self.0);
    }
}

fn out(o: &Output) -> String {
    String::from_utf8_lossy(&o.stdout).into_owned()
}

fn err(o: &Output) -> String {
    String::from_utf8_lossy(&o.stderr).into_owned()
}

#[test]
fn literal_templates_run_in_order() {
    let d = Dir::new("literal");
    d.write("list.csv", "url,id,sub\na.wav,1,x\n\"b c.wav\",2,\n");
    let o = d.run(&["list.csv", "--", "./tool", "{{row.sub}}", "{{row.url}}", "--out", "build/{{row.id}}-{{each.row}}"]);
    assert!(o.status.success(), "{}", err(&o));
    assert_eq!(out(&o), "tool x a.wav --out build/1-1 region= token=\ntool b c.wav --out build/2-2 region= token=\n");
    assert!(err(&o).contains("#1 ok") && err(&o).contains("2 records: 2 ok, 0 failed, 0 skipped"), "{}", err(&o));
    // Nothing was mapped, so the tool was never asked for its schema.
    assert_eq!(d.read("probes.log"), "");
}

#[test]
fn map_and_auto_through_the_schema() {
    let d = Dir::new("map");
    d.write("rows.jsonl", "{\"src\": \"a\", \"fast\": \"yes\", \"tag\": [\"x\", \"y\"], \"rest\": [1, 2], \"level\": \"\", \"key\": \"s3\", \"r\": \"eu\"}\n{\"src\": \"-b\", \"fast\": false, \"notes\": \"hi\"}\n");
    let o = d.run(&[
        "rows.jsonl",
        "--auto",
        "--skip",
        "rest",
        "--map",
        "input={{row.src}}",
        "--map",
        "out-dir=build/{{each.row}}",
        "--map",
        "token={{row.key}}",
        "--env",
        "REGION={{row.r}}",
        "--dry-run",
        "--",
        "./tool",
    ]);
    assert!(o.status.success(), "{}", err(&o));
    assert_eq!(
        out(&o),
        "#1 REGION=eu ./tool a --out-dir build/1 --fast --tag x --tag y\n#2 ./tool --out-dir build/2 --no-fast -- -b\n"
    );
    // One probe for the one distinct command.
    assert_eq!(d.read("probes.log"), "probe\n");
    let o =
        d.run(&["rows.jsonl", "--auto", "--map", "input={{row.src}}", "--map", "token={{row.key}}", "-P", "2", "--", "./tool"]);
    assert!(o.status.success(), "{}", err(&o));
    assert!(out(&o).contains("tool a 1 2 --fast --tag x --tag y region= token=s3\n"), "{}", out(&o));
}

#[test]
fn checks_every_record_before_running() {
    let d = Dir::new("check");
    d.write("list.csv", "src,fast,level,n\na,maybe,c,x\nb,yes,a,1\n");
    let o = d.run(&["list.csv", "--auto", "--map", "input={{row.src}}", "--map", "rest={{row.n}}", "--", "./tool", "fail"]);
    assert_eq!(o.status.code(), Some(1));
    let e = err(&o);
    assert!(e.contains("#1: --fast must be a boolean (true/false, yes/no, 1/0, on/off), got 'maybe'"), "{e}");
    assert!(e.contains("#1: --level must be one of"), "{e}");
    assert!(e.contains("#1: rest must be an integer"), "{e}");
    assert!(!e.contains("#2"), "{e}");
    assert_eq!(out(&o), "", "nothing ran");

    let o = d.run(&["list.csv", "--", "./tool", "{{row.nope}}"]);
    assert!(err(&o).contains("No record has a field 'nope'"), "{}", err(&o));
    let o = d.run(&["list.csv", "--map", "bogus=1", "--", "./tool"]);
    assert!(err(&o).contains("./tool: --map bogus matches no option or argument"), "{}", err(&o));
    let o = d.run(&["list.csv", "--", "./tool", "{{params.x}}"]);
    assert!(err(&o).contains("unknown template value '{{params.x}}'"), "{}", err(&o));
}

#[test]
fn report_result_and_resume() {
    let d = Dir::new("report");
    d.write("list.csv", "word\nok1\nfail\nok2\n");
    let args = ["list.csv", "--map", "input={{row.word}}", "--report", "report.jsonl", "--logs", "logs", "--", "./tool"];
    let o = d.run(&args);
    assert_eq!(o.status.code(), Some(1));
    assert!(err(&o).contains("#2 failed: exit 3"), "{}", err(&o));
    assert!(err(&o).contains("3 records: 2 ok, 1 failed, 0 skipped"), "{}", err(&o));
    assert_eq!(d.read("logs/1.out"), "tool ok1 region= token=\n");
    assert_eq!(d.read("logs/2.err"), "err fail\n");
    let report = d.read("report.jsonl");
    let lines: Vec<serde_json::Value> = report.lines().map(|l| serde_json::from_str(l).unwrap()).collect();
    assert_eq!(lines.len(), 3);
    let first = lines.iter().find(|l| l["row"] == 1).unwrap();
    assert_eq!(first["status"], "ok");
    assert_eq!(first["result"], serde_json::json!({"first": "ok1"}));
    assert_eq!(first["command"], serde_json::json!(["./tool", "ok1"]));
    assert!(first["stdout"].as_str().unwrap().ends_with("logs/1.out"));
    let failed = lines.iter().find(|l| l["row"] == 2).unwrap();
    assert_eq!((failed["status"].as_str(), failed["exit"].as_i64()), (Some("failed"), Some(3)));

    // The failing record is fixed and moved; only it runs again.
    d.write("list.csv", "word\nfixed\nok1\nok2\n");
    let o = d.run(&args[..7].iter().copied().chain(["--resume", "--", "./tool"]).collect::<Vec<_>>());
    assert!(o.status.success(), "{}", err(&o));
    assert!(err(&o).contains("3 records: 1 ok, 0 failed, 2 skipped"), "{}", err(&o));
    assert_eq!(d.read("report.jsonl").lines().count(), 4);
}

#[test]
fn fail_fast_and_parallel_output() {
    let d = Dir::new("parallel");
    let rows: String = (1..=12).map(|i| format!("w{i}\n")).collect();
    d.write("list.csv", &format!("word\n{rows}"));
    let o = d.run(&["list.csv", "-P", "4", "--", "./tool", "{{row.word}}"]);
    assert!(o.status.success(), "{}", err(&o));
    let text = out(&o);
    let mut lines: Vec<&str> = text.lines().collect();
    assert_eq!(lines.len(), 12);
    lines.sort();
    assert!(lines.iter().all(|l| l.starts_with("tool w")));

    d.write("list.csv", "word\nfail\nok\n");
    let o = d.run(&["list.csv", "--fail-fast", "--", "./tool", "{{row.word}}"]);
    assert_eq!(o.status.code(), Some(1));
    assert!(err(&o).contains("2 records: 0 ok, 1 failed, 1 skipped"), "{}", err(&o));
}

#[test]
fn own_schema_and_errors() {
    let d = Dir::new("own");
    let o = d.run(&["--help-json-schema"]);
    let schema: serde_json::Value = serde_json::from_str(&out(&o)).unwrap();
    assert_eq!(schema["script"], "clyops-each");
    let o = d.run(&["nofile.txt", "--", "x"]);
    assert!(err(&o).contains("Cannot tell the format of 'nofile.txt'"), "{}", err(&o));
    d.write("l.csv", "a\n1\n");
    let o = d.run(&["l.csv"]);
    assert!(err(&o).contains("Missing the command to run"), "{}", err(&o));
    let o = d.run(&["l.csv", "--", "./does-not-exist"]);
    assert!(err(&o).contains("#1 failed: cannot run ./does-not-exist"), "{}", err(&o));
}

/// A fake clyops tool with commands: `cmdtool [--verbose] [--profile P] db migrate [--steps N]`.
fn cmdtool(d: &Dir) {
    let schema = r#"{"clyops": 1, "script": "cmdtool", "arguments": [],
 "options": [{"name": "verbose", "shortName": "v", "variableName": "VERBOSE", "isFlag": true},
             {"name": "profile", "shortName": "p", "variableName": "PROFILE", "isFlag": false}],
 "commands": [{"name": "db", "options": [], "arguments": [], "commands": [
   {"name": "migrate", "arguments": [], "commands": [],
    "options": [{"name": "steps", "variableName": "STEPS", "isFlag": false, "isArray": false, "choices": [], "validation": "int"}]}]}]}"#;
    let script = format!(
        "#!/bin/sh\n# clyops-tool\ncase \" $* \" in *\" --help-json-schema \"*) echo \"probe $*\" >> {log}; cat <<'J'\n{schema}\nJ\nexit 0;; esac\necho \"cmdtool $*\"\n",
        log = d.0.join("probes.log").display()
    );
    fs::write(d.0.join("cmdtool"), script).unwrap();
    fs::set_permissions(d.0.join("cmdtool"), fs::Permissions::from_mode(0o755)).unwrap();
}

#[test]
fn review_fixes() {
    let d = Dir::new("review");
    cmdtool(&d);
    d.write("list.csv", "file,steps,msg,payload\na.wav,1,hello world,{}\nb.wav,2,x,{}\nc.wav,3,y,{}\n");

    // --dry-run keeps NAME= outside the quotes, so a shell still reads an assignment.
    let o = d.run(&["list.csv", "--env", "MSG={{row.msg}}", "-n", "--", "./tool", "{{row.file}}"]);
    assert!(out(&o).starts_with("#1 MSG='hello world' ./tool a.wav\n"), "{}", out(&o));

    // A tool is asked for its schema once, however its words vary per record.
    let o = d.run(&["list.csv", "--auto", "--skip", "payload", "-n", "--", "./tool", "{{row.file}}"]);
    assert!(o.status.success(), "{}", err(&o));
    assert_eq!(d.read("probes.log"), "probe\n");

    // Global options, with values, before a command; the command's options are mapped.
    fs::remove_file(d.0.join("probes.log")).unwrap();
    let o =
        d.run(&["list.csv", "--map", "steps={{row.steps}}", "-n", "--", "./cmdtool", "--verbose", "-p", "prod", "db", "migrate"]);
    assert!(o.status.success(), "{}", err(&o));
    assert!(out(&o).starts_with("#1 ./cmdtool --verbose -p prod db migrate --steps 1\n"), "{}", out(&o));
    assert_eq!(d.read("probes.log"), "probe --help-json-schema\n");

    // Tool-level --map errors name the command path (without per-row positionals) and report once.
    let o = d.run(&["list.csv", "--map", "bogus=1", "-n", "--", "./tool", "{{row.file}}"]);
    assert_eq!(o.status.code(), Some(1));
    assert_eq!(err(&o).matches("./tool: --map bogus matches no option or argument").count(), 1, "{}", err(&o));
    let o = d.run(&["list.csv", "--map", "bogus=1", "-n", "--", "./cmdtool", "--verbose", "-p", "prod", "db", "migrate"]);
    assert_eq!(o.status.code(), Some(1));
    assert_eq!(err(&o).matches("./cmdtool db migrate: --map bogus matches no option or argument").count(), 1, "{}", err(&o));

    // json:SCHEMA values are checked as JSON before anything runs.
    d.write("bad.csv", "payload\nnot-json\n{}\n");
    let o = d.run(&["bad.csv", "--map", "payload={{row.payload}}", "-n", "--", "./tool", "x"]);
    assert_eq!(o.status.code(), Some(1));
    assert!(err(&o).contains("#1: --payload must be valid JSON"), "{}", err(&o));
    assert!(!err(&o).contains("#2"), "{}", err(&o));

    // Every bad CSV line is reported, and nothing runs.
    d.write("short.csv", "a,b\n1\n2,3\n4\n\"q\"x,5\n");
    let o = d.run(&["short.csv", "--", "./tool"]);
    assert_eq!(o.status.code(), Some(1));
    assert!(err(&o).contains("short.csv: line 5: text after a closing quote"), "{}", err(&o));
    d.write("short.csv", "a,b\n1\n2,3\n4\n");
    let o = d.run(&["short.csv", "--", "./tool"]);
    let e = err(&o);
    assert!(e.contains("short.csv: line 2: 1 fields") && e.contains("short.csv: line 4: 1 fields"), "{e}");
    assert_eq!(out(&o), "");
}
