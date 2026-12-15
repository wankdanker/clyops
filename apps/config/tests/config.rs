//! clyops-config end to end (spec/SPEC.md section 17).

use std::fs;
use std::path::{Path, PathBuf};
use std::process::{Command, Output};

const BIN: &str = env!("CARGO_BIN_EXE_clyops-config");

struct Dir(PathBuf);

impl Dir {
    fn new(name: &str) -> Dir {
        let dir = std::env::temp_dir().join(format!("clyops-config-{name}-{}", std::process::id()));
        let _ = fs::remove_dir_all(&dir);
        fs::create_dir_all(&dir).unwrap();
        Dir(dir.canonicalize().unwrap())
    }
    fn write(&self, name: &str, text: &str) -> &Self {
        let path = self.0.join(name);
        fs::create_dir_all(path.parent().unwrap()).unwrap();
        fs::write(path, text).unwrap();
        self
    }
    fn read(&self, name: &str) -> String {
        fs::read_to_string(self.0.join(name)).unwrap()
    }
    fn path(&self, name: &str) -> String {
        self.0.join(name).to_string_lossy().into_owned()
    }
    fn run(&self, args: &[&str]) -> Output {
        Command::new(BIN).args(args).current_dir(&self.0).output().unwrap()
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

/// A stack like the ops one: defaults, a profile, the instance file, a run file.
fn stack(name: &str) -> Dir {
    let d = Dir::new(name);
    d.write(
        "etc/defaults.cfg",
        "# defaults\nmatcher:shards=2\nmatcher:url=http://broker:5672\nmatcher-serve:store-shards=1\nops:version=3\n",
    )
    .write("etc/profiles/big.cfg", "matcher:shards=3\nmatcher-serve:shards=5\n")
    .write(
        "etc/a.cfg",
        "@include? defaults.cfg\n@include profiles/big.cfg\n@include? nope/nope.cfg\nmatcher-serve:store-shards=4\nplain=1\n",
    )
    .write("run.cfg", "@include etc/a.cfg\nmatcher:--shards = 8\n");
    d
}

#[test]
fn resolve_reads_like_a_program() {
    let d = stack("resolve");
    // matcher:shards and matcher-serve:shards are one key `shards`: the last line wins.
    let o = d.run(&["resolve", "run.cfg", "matcher:", "matcher-serve:"]);
    assert!(o.status.success(), "{}", err(&o));
    assert_eq!(out(&o), "shards=8\nstore-shards=4\nurl=http://broker:5672\n");
    let o = d.run(&["resolve", "run.cfg", "matcher-serve:", "matcher:"]);
    assert_eq!(out(&o), "shards=8\nstore-shards=4\nurl=http://broker:5672\n");
    let o = d.run(&["resolve", "etc/a.cfg", "matcher:", "matcher-serve:"]);
    assert_eq!(out(&o), "shards=5\nstore-shards=4\nurl=http://broker:5672\n");
    let o = d.run(&["resolve", "run.cfg", "ops:"]);
    assert_eq!(out(&o), "version=3\n");
}

#[test]
fn resolve_groups_every_prefix() {
    let d = stack("grouped");
    let o = d.run(&["resolve", "run.cfg"]);
    assert_eq!(
        out(&o),
        "plain=1\nmatcher-serve:shards=5\nmatcher-serve:store-shards=4\nmatcher:shards=8\nmatcher:url=http://broker:5672\nops:version=3\n"
    );
}

#[test]
fn resolve_json_has_provenance_and_the_include_tree() {
    let d = stack("json");
    let o = d.run(&["resolve", "run.cfg", "matcher:", "matcher-serve:", "--json"]);
    let doc: serde_json::Value = serde_json::from_slice(&o.stdout).unwrap();
    assert_eq!(
        doc["values"]["shards"],
        serde_json::json!({"value": "8", "prefix": "matcher:", "file": d.path("run.cfg"), "line": 2})
    );
    assert_eq!(doc["values"]["store-shards"]["file"], d.path("etc/a.cfg"));
    let tree = &doc["include"];
    assert_eq!(tree["file"], d.path("run.cfg"));
    let a = &tree["includes"][0];
    assert_eq!((a["file"].as_str().unwrap(), a["line"].as_u64().unwrap()), (d.path("etc/a.cfg").as_str(), 1));
    let kids: Vec<(&str, bool, bool)> = a["includes"]
        .as_array()
        .unwrap()
        .iter()
        .map(|i| (i["file"].as_str().unwrap(), i["optional"].as_bool().unwrap(), i["missing"].as_bool().unwrap()))
        .collect();
    assert_eq!(
        kids,
        [
            (d.path("etc/defaults.cfg").as_str(), true, false),
            (d.path("etc/profiles/big.cfg").as_str(), false, false),
            (d.path("etc/nope/nope.cfg").as_str(), true, true)
        ]
    );
    let o = d.run(&["resolve", "run.cfg", "--json"]);
    let doc: serde_json::Value = serde_json::from_slice(&o.stdout).unwrap();
    assert_eq!(doc["values"][""]["plain"]["value"], "1");
    assert_eq!(doc["values"]["matcher:"]["shards"]["line"], 2);
    assert_eq!(doc["values"]["matcher-serve:"]["shards"]["value"], "5");
}

#[test]
fn reading_errors_follow_section_4() {
    let d = Dir::new("errors");
    d.write("a.cfg", "@include b.cfg\n").write("b.cfg", "@include a.cfg\n").write("c.cfg", "@include? dir\n");
    fs::create_dir(d.0.join("dir")).unwrap();
    let o = d.run(&["resolve", "a.cfg"]);
    assert_eq!(o.status.code(), Some(1));
    assert!(err(&o).contains(&format!("Circular config include detected: {}", d.path("a.cfg"))), "{}", err(&o));
    let o = d.run(&["resolve", "missing.cfg"]);
    assert!(err(&o).contains(&format!("Config file not found: {}", d.path("missing.cfg"))), "{}", err(&o));
    let o = d.run(&["resolve", "c.cfg"]);
    assert!(err(&o).contains(&format!("Config file not found: {}", d.path("dir"))), "{}", err(&o));
}

const SCHEMA: &str = r#"{"clyops": 1, "script": "tool", "arguments": [],
 "config": {"option": "config", "prefixes": ["tool:", "shared:"], "strict": ["tool:"]},
 "options": [
  {"name": "config", "variableName": "CONFIG", "env": "CONFIG", "isFlag": false, "isArray": false, "validation": "path", "secret": false},
  {"name": "count", "variableName": "COUNT", "env": "COUNT", "isFlag": false, "isArray": false, "validation": "int:1-10", "secret": false},
  {"name": "verbose", "variableName": "VERBOSE", "env": "VERBOSE", "isFlag": true, "isArray": false, "validation": "", "secret": false},
  {"name": "src", "variableName": "SRC", "env": "SRC", "isFlag": false, "isArray": false, "validation": "file:exists", "secret": false},
  {"name": "tag", "variableName": "TAG", "env": null, "isFlag": false, "isArray": true, "validation": "", "secret": false},
  {"name": "size", "variableName": "SIZE", "env": "SIZE", "isFlag": false, "isArray": false, "validation": "uint", "secret": false},
  {"name": "key", "variableName": "KEY", "env": "TOOL_KEY", "isFlag": false, "isArray": false, "validation": "int", "secret": true},
  {"name": "help", "variableName": "HELP", "env": null, "isFlag": true, "isArray": false, "validation": "", "secret": false}
 ]}"#;

#[test]
fn check_reports_each_kind() {
    let d = Dir::new("check");
    d.write("schema.json", SCHEMA).write("inc/data.txt", "x").write(
        "inc/a.cfg",
        "tool:count=4\ntool:cuont=5\nshared:verbose=perhaps\nshared:mystery=1\nshared:count=6\ntool:src=data.txt\ntool:key=abc\ntool:size=-3\n",
    );
    d.write("top.cfg", "@include inc/a.cfg\n");
    let a = d.path("inc/a.cfg");
    let o = d.run(&["check", "top.cfg", "tool:", "shared:", "--schema", "schema.json"]);
    assert_eq!(o.status.code(), Some(1), "{}", err(&o));
    assert_eq!(
        out(&o),
        format!(
            "{a}:1: overridden: count is overridden by {a}:5\n\
             {a}:2: unknown: cuont is not an option (prefix tool: is strict)\n\
             {a}:3: invalid: Config value for --verbose must be a boolean, got 'perhaps'\n\
             {a}:4: ignored: mystery is not an option; the program ignores it\n\
             {a}:7: invalid: --key must be an integer, got '***'\n"
        )
    );
    // --strict makes more prefixes strict; --json gives the same findings.
    let o = d.run(&["check", "top.cfg", "tool:", "shared:", "--schema", "schema.json", "--strict", "shared:", "--json"]);
    let list: serde_json::Value = serde_json::from_slice(&o.stdout).unwrap();
    let kinds: Vec<(&str, bool, u64)> = list
        .as_array()
        .unwrap()
        .iter()
        .map(|f| (f["kind"].as_str().unwrap(), f["error"].as_bool().unwrap(), f["line"].as_u64().unwrap()))
        .collect();
    assert_eq!(
        kinds,
        [("overridden", false, 1), ("unknown", true, 2), ("invalid", true, 3), ("unknown", true, 4), ("invalid", true, 7)]
    );
    assert_eq!(list[1]["prefix"], "tool:");
    assert_eq!(list[1]["file"], a);
    // A clean file exits 0, and a relative path is checked against its file's directory.
    d.write("ok.cfg", "tool:count=2\ntool:src=inc/data.txt\nshared:other=1\n");
    let o = d.run(&["check", "ok.cfg", "tool:", "shared:", "--schema", "schema.json"]);
    assert!(o.status.success(), "{}{}", out(&o), err(&o));
    d.write("inc/bad.cfg", "tool:src=nope.txt\n");
    let o = d.run(&["check", "inc/bad.cfg", "tool:", "--schema", "schema.json"]);
    assert!(out(&o).contains(&format!("invalid: --src file does not exist: {}", d.path("inc/nope.txt"))), "{}", out(&o));
}

#[test]
fn set_changes_one_line_and_keeps_the_rest() {
    let d = Dir::new("set");
    d.write("a.cfg", "# keep\r\nm:a=1\r\n\r\n@include? x.cfg\r\nm:--a = 2\r\nn:a=9\r\n");
    let o = d.run(&["set", "a.cfg", "m:a=3"]);
    assert!(o.status.success(), "{}", err(&o));
    assert_eq!(d.read("a.cfg"), "# keep\r\nm:a=1\r\n\r\n@include? x.cfg\r\nm:a=3\r\nn:a=9\r\n");
    d.run(&["set", "a.cfg", "m:--b=x y"]);
    assert_eq!(d.read("a.cfg"), "# keep\r\nm:a=1\r\n\r\n@include? x.cfg\r\nm:a=3\r\nn:a=9\r\nm:--b=x y\r\n");
    // A missing final newline is added before appending; a new file is created.
    d.write("b.cfg", "m:a=1");
    d.run(&["set", "b.cfg", "m:c="]);
    assert_eq!(d.read("b.cfg"), "m:a=1\nm:c=\n");
    d.run(&["set", "new.cfg", "plain=1"]);
    assert_eq!(d.read("new.cfg"), "plain=1\n");
    // Values section 4 couldn't read back are refused, and nothing changes.
    for bad in ["m:a= x", "m:a=x ", "m:a", "m:=1", "#m:a=1", "@include x=1"] {
        let o = d.run(&["set", "b.cfg", bad]);
        assert_eq!(o.status.code(), Some(1), "{bad}");
    }
    let o = d.run(&["set", "b.cfg", "m:a=line\nbreak"]);
    assert_eq!(o.status.code(), Some(1));
    assert_eq!(d.read("b.cfg"), "m:a=1\nm:c=\n");
}

#[cfg(unix)]
#[test]
fn set_keeps_mode_and_edits_a_link_at_its_target() {
    use std::os::unix::fs::PermissionsExt;
    let d = Dir::new("mode");
    d.write("real.cfg", "m:a=1\n");
    fs::set_permissions(d.0.join("real.cfg"), fs::Permissions::from_mode(0o640)).unwrap();
    std::os::unix::fs::symlink("real.cfg", d.0.join("link.cfg")).unwrap();
    let o = d.run(&["set", "link.cfg", "m:a=2"]);
    assert!(o.status.success(), "{}", err(&o));
    assert_eq!(d.read("real.cfg"), "m:a=2\n");
    assert!(fs::symlink_metadata(d.0.join("link.cfg")).unwrap().file_type().is_symlink());
    assert_eq!(fs::metadata(d.0.join("real.cfg")).unwrap().permissions().mode() & 0o777, 0o640);
    // Root editing another user's file keeps its owner.
    use std::os::unix::fs::MetadataExt;
    if fs::metadata("/").map(|m| m.uid()).ok() == Some(0)
        && Command::new("id").arg("-u").output().map(|o| o.stdout == b"0\n").unwrap_or(false)
    {
        std::os::unix::fs::chown(d.0.join("real.cfg"), Some(65534), Some(65534)).unwrap();
        d.run(&["set", "real.cfg", "m:a=3"]);
        let meta = fs::metadata(d.0.join("real.cfg")).unwrap();
        assert_eq!((meta.uid(), meta.gid()), (65534, 65534));
        assert_eq!(d.read("real.cfg"), "m:a=3\n");
    }
    let leftovers: Vec<_> =
        fs::read_dir(&d.0).unwrap().filter_map(|e| e.ok()).filter(|e| e.file_name().to_string_lossy().starts_with('.')).collect();
    assert!(leftovers.is_empty(), "no temporary file is left behind");
}

#[test]
fn set_and_unset_warn_about_the_stack() {
    let d = stack("warn");
    let o = d.run(&["set", "etc/defaults.cfg", "matcher:shards=5", "--in", "run.cfg"]);
    assert!(o.status.success());
    assert!(err(&o).contains(&format!("matcher:shards is overridden by {}:2", d.path("run.cfg"))), "{}", err(&o));
    assert!(d.read("etc/defaults.cfg").contains("matcher:shards=5\n"));
    let o = d.run(&["set", "run.cfg", "matcher:url=http://other", "--in", "run.cfg"]);
    assert!(!err(&o).contains("warning"), "{}", err(&o));
    let o = d.run(&["unset", "etc/a.cfg", "matcher-serve:store-shards", "--in", "run.cfg"]);
    assert!(o.status.success());
    assert!(
        err(&o).contains(&format!("matcher-serve:store-shards is still set by {}:4", d.path("etc/defaults.cfg"))),
        "{}",
        err(&o)
    );
    assert!(!d.read("etc/a.cfg").contains("store-shards"));
}

#[test]
fn unset_removes_every_line_for_the_key_only() {
    let d = Dir::new("unset");
    d.write("a.cfg", "m:a=1\n# m:a=0\nm:--a=2\nmm:a=3\nm:ab=4\na=5\n");
    let o = d.run(&["unset", "a.cfg", "m:a"]);
    assert!(o.status.success(), "{}", err(&o));
    assert_eq!(d.read("a.cfg"), "# m:a=0\nmm:a=3\nm:ab=4\na=5\n");
    d.run(&["unset", "a.cfg", "a"]);
    assert_eq!(d.read("a.cfg"), "# m:a=0\nmm:a=3\nm:ab=4\n");
    let o = d.run(&["unset", "a.cfg", "nothing:here"]);
    assert!(o.status.success());
}

#[test]
fn argv_builds_the_command_line() {
    let d = Dir::new("argv");
    d.write("schema.json", SCHEMA)
        .write("a.cfg", "tool:count=4\nshared:verbose=no\ntool:tag=x y\ntool:size=-3\ntool:config=/etc/x.json\nother:nope=1\n");
    let o = d.run(&["argv", "a.cfg", "tool:", "shared:", "--schema", "schema.json"]);
    assert!(o.status.success(), "{}", err(&o));
    // Options in schema order; the config option is left out; `uint` is no rule here.
    assert_eq!(out(&o), "--count\x004\x00--no-verbose\x00--tag\x00x y\x00--size\x00-3\x00");

    // Secrets go in the environment, under the option's env.
    d.write("s.cfg", "tool:key=42\ntool:count=2\n");
    let o = d.run(&["argv", "s.cfg", "tool:", "--schema", "schema.json"]);
    assert_eq!(out(&o), "--count\x002\x00");
    assert!(err(&o).contains("TOOL_KEY") && err(&o).contains("--env"), "{}", err(&o));
    let o = d.run(&["argv", "s.cfg", "tool:", "--schema", "schema.json", "--env"]);
    assert_eq!(out(&o), "TOOL_KEY=42\x00");

    // A key that is no option, an invalid value, or a secret without env is an error.
    for (text, message) in [
        ("tool:bogus=1\n", "bogus (".to_string()),
        ("tool:count=99\n", "--count must be <= 10, got 99".to_string()),
        ("tool:verbose=perhaps\n", "--verbose must be a boolean".to_string()),
    ] {
        d.write("e.cfg", text);
        let o = d.run(&["argv", "e.cfg", "tool:", "--schema", "schema.json"]);
        assert_eq!(o.status.code(), Some(1), "{text}");
        assert!(err(&o).contains(&message), "{text}: {}", err(&o));
        assert!(o.stdout.is_empty());
    }
    let schema = SCHEMA.replace(r#""env": "TOOL_KEY""#, r#""env": """#);
    d.write("noenv.json", &schema);
    let o = d.run(&["argv", "s.cfg", "tool:", "--schema", "noenv.json", "--env"]);
    assert!(err(&o).contains("--key is secret but names no environment variable"), "{}", err(&o));
}

#[test]
fn resolve_hides_secrets_given_a_schema() {
    let d = Dir::new("secret");
    d.write("schema.json", SCHEMA).write("a.cfg", "tool:key=42\ntool:count=2\n");
    let o = d.run(&["resolve", "a.cfg", "tool:", "--schema", "schema.json"]);
    assert_eq!(out(&o), "count=2\nkey=***\n");
    let o = d.run(&["resolve", "a.cfg", "tool:"]);
    assert_eq!(out(&o), "count=2\nkey=42\n");
    // The schema can come from stdin.
    let mut child = Command::new(BIN)
        .args(["resolve", "a.cfg", "--schema", "-", "--json"])
        .current_dir(&d.0)
        .stdin(std::process::Stdio::piped())
        .stdout(std::process::Stdio::piped())
        .spawn()
        .unwrap();
    use std::io::Write;
    child.stdin.take().unwrap().write_all(SCHEMA.as_bytes()).unwrap();
    let o = child.wait_with_output().unwrap();
    let doc: serde_json::Value = serde_json::from_slice(&o.stdout).unwrap();
    assert_eq!(doc["values"]["tool:"]["key"]["value"], "***");
}

#[test]
fn tool_is_asked_for_its_schema() {
    let d = Dir::new("tool");
    d.write("schema.json", SCHEMA).write("a.cfg", "tool:key=42\n");
    let tool = d.0.join("tool");
    fs::write(&tool, format!("#!/bin/sh\ncat '{}'\n", d.path("schema.json"))).unwrap();
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        fs::set_permissions(&tool, fs::Permissions::from_mode(0o755)).unwrap();
    }
    let o = d.run(&["resolve", "a.cfg", "tool:", "--tool", tool.to_str().unwrap()]);
    assert_eq!(out(&o), "key=***\n", "{}", err(&o));
    let o = d.run(&["check", "a.cfg", "tool:"]);
    assert_eq!(o.status.code(), Some(1));
    assert!(err(&o).contains("--schema FILE or --tool PROGRAM"), "{}", err(&o));
    assert!(Path::new(&d.path("a.cfg")).exists());
}
