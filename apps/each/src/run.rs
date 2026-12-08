//! Running planned records: workers, output, the `result` role and the report.

use crate::plan::Plan;
use std::fs::{self, File, OpenOptions};
use std::io::{Read, Write};
use std::path::PathBuf;
use std::process::{Command, Stdio};
use std::sync::atomic::{AtomicBool, AtomicUsize, Ordering};
use std::sync::Mutex;
use std::time::{Duration, Instant};

/// How records run.
pub struct Settings {
    pub parallel: usize,
    pub fail_fast: bool,
    pub logs: Option<String>,
    pub report: Option<File>,
}

/// Counts for the summary line.
#[derive(Default)]
pub struct Totals {
    pub ok: usize,
    pub failed: usize,
}

struct Outcome {
    exit: Option<i32>,
    signal: Option<i32>,
    error: Option<String>,
    result: Option<serde_json::Value>,
    stdout: Option<String>,
    stderr: Option<String>,
    duration: Duration,
}

/// Serializes spawning, so a pipe made for one child is close-on-exec before
/// any other child is forked.
static SPAWN: Mutex<()> = Mutex::new(());
/// Keeps one record's captured output together.
static OUTPUT: Mutex<()> = Mutex::new(());

pub fn run_all(plans: &[&Plan], settings: Settings) -> Totals {
    if let Some(dir) = &settings.logs {
        if let Err(e) = fs::create_dir_all(dir) {
            clyops::die(1, &format!("Cannot create {dir}: {e}"));
        }
    }
    let next = AtomicUsize::new(0);
    let stop = AtomicBool::new(false);
    let (ok, failed) = (AtomicUsize::new(0), AtomicUsize::new(0));
    let report = Mutex::new(settings.report);
    std::thread::scope(|scope| {
        for _ in 0..settings.parallel.max(1).min(plans.len().max(1)) {
            scope.spawn(|| loop {
                if stop.load(Ordering::SeqCst) {
                    break;
                }
                let i = next.fetch_add(1, Ordering::SeqCst);
                let Some(plan) = plans.get(i) else { break };
                let outcome = run_one(plan, settings.parallel, settings.logs.as_deref());
                let success = outcome.exit == Some(0);
                let secs = outcome.duration.as_secs_f64();
                if success {
                    ok.fetch_add(1, Ordering::SeqCst);
                    clyops::info(&format!("#{} ok ({secs:.1}s)", plan.number));
                } else {
                    failed.fetch_add(1, Ordering::SeqCst);
                    let why = match (&outcome.error, outcome.exit, outcome.signal) {
                        (Some(e), _, _) => e.clone(),
                        (_, Some(code), _) => format!("exit {code}"),
                        (_, _, Some(sig)) => format!("signal {sig}"),
                        _ => "no exit status".into(),
                    };
                    clyops::error(&format!("#{} failed: {why} ({secs:.1}s)", plan.number));
                    if settings.fail_fast {
                        stop.store(true, Ordering::SeqCst);
                    }
                }
                if let Some(file) = report.lock().unwrap().as_mut() {
                    let line = report_line(plan, &outcome, success);
                    if let Err(e) = file.write_all(line.as_bytes()).and_then(|_| file.flush()) {
                        clyops::warn(&format!("Cannot write the report: {e}"));
                    }
                }
            });
        }
    });
    Totals { ok: ok.into_inner(), failed: failed.into_inner() }
}

fn report_line(plan: &Plan, o: &Outcome, success: bool) -> String {
    use serde_json::{json, to_string as js};
    let mut fields = vec![
        ("row", json!(plan.number)),
        ("status", json!(if success { "ok" } else { "failed" })),
        ("exit", json!(o.exit)),
        ("signal", json!(o.signal)),
        ("durationMs", json!(o.duration.as_millis() as u64)),
        ("command", json!(plan.shown)),
        ("env", json!(plan.env)),
        ("key", json!(plan.key)),
    ];
    if let Some(result) = &o.result {
        fields.push(("result", result.clone()));
    }
    if let (Some(out), Some(err)) = (&o.stdout, &o.stderr) {
        fields.push(("stdout", json!(out)));
        fields.push(("stderr", json!(err)));
    }
    fields.push(("error", json!(o.error)));
    let body: Vec<String> = fields.iter().map(|(k, v)| format!("{}:{}", js(k).unwrap(), js(v).unwrap())).collect();
    format!("{{{}}}\n", body.join(","))
}

fn log_path(dir: &str, number: usize, ext: &str) -> String {
    PathBuf::from(dir).join(format!("{number}.{ext}")).to_string_lossy().into_owned()
}

fn run_one(plan: &Plan, parallel: usize, logs: Option<&str>) -> Outcome {
    let start = Instant::now();
    let mut outcome =
        Outcome { exit: None, signal: None, error: None, result: None, stdout: None, stderr: None, duration: Duration::ZERO };
    let mut cmd = Command::new(&plan.program);
    cmd.args(&plan.args).env_remove("CLYOPS_FDS").envs(&plan.env).envs(&plan.secret_env).stdin(Stdio::null());

    let capture = logs.is_none() && parallel > 1;
    if let Some(dir) = logs {
        let (out, err) = (log_path(dir, plan.number, "out"), log_path(dir, plan.number, "err"));
        match (File::create(&out), File::create(&err)) {
            (Ok(o), Ok(e)) => {
                cmd.stdout(o).stderr(e);
            }
            (Err(e), _) | (_, Err(e)) => {
                outcome.error = Some(format!("cannot create its log files: {e}"));
                return outcome;
            }
        }
        outcome.stdout = Some(out);
        outcome.stderr = Some(err);
    } else if capture {
        cmd.stdout(Stdio::piped()).stderr(Stdio::piped());
    }

    let spawned = {
        let _guard = SPAWN.lock().unwrap_or_else(|e| e.into_inner());
        let pipe = if plan.result_role { fd::result_pipe(&mut cmd) } else { None };
        // The parent's write end closes once the child has its copy, so the
        // reader sees the end of the stream when the child exits.
        cmd.spawn().map(|child| (child, pipe.map(|(read, _write)| fd::reader(read))))
    };
    let (mut child, result_reader) = match spawned {
        Ok(pair) => pair,
        Err(e) => {
            outcome.error = Some(format!("cannot run {}: {e}", plan.program));
            outcome.duration = start.elapsed();
            return outcome;
        }
    };
    let read = |stream: Option<Box<dyn Read + Send>>| {
        std::thread::spawn(move || {
            let mut buf = Vec::new();
            if let Some(mut s) = stream {
                let _ = s.read_to_end(&mut buf);
            }
            buf
        })
    };
    let out_reader = read(child.stdout.take().map(|s| Box::new(s) as Box<dyn Read + Send>));
    let err_reader = read(child.stderr.take().map(|s| Box::new(s) as Box<dyn Read + Send>));
    let status = child.wait();
    let (out, err) = (out_reader.join().unwrap_or_default(), err_reader.join().unwrap_or_default());
    outcome.duration = start.elapsed();
    if capture {
        let _guard = OUTPUT.lock().unwrap_or_else(|e| e.into_inner());
        let _ = std::io::stdout().write_all(&out).and_then(|_| std::io::stdout().flush());
        let _ = std::io::stderr().write_all(&err);
    }
    if let Some(reader) = result_reader {
        let text = reader.join().unwrap_or_default();
        let text = text.trim();
        if !text.is_empty() {
            outcome.result = Some(serde_json::from_str(text).unwrap_or_else(|_| serde_json::Value::String(text.to_string())));
        }
    }
    match status {
        Ok(status) => {
            outcome.exit = status.code();
            #[cfg(unix)]
            {
                use std::os::unix::process::ExitStatusExt;
                outcome.signal = status.signal();
            }
        }
        Err(e) => outcome.error = Some(format!("cannot wait for it: {e}")),
    }
    outcome
}

/// The `result` role on descriptor 3 (spec section 14), Unix only.
#[cfg(unix)]
mod fd {
    use std::fs::File;
    use std::io::Read;
    use std::os::raw::c_int;
    use std::os::unix::io::FromRawFd;
    use std::os::unix::process::CommandExt;
    use std::process::Command;

    extern "C" {
        fn pipe(fds: *mut c_int) -> c_int;
        fn fcntl(fd: c_int, cmd: c_int, ...) -> c_int;
        fn dup2(old: c_int, new: c_int) -> c_int;
    }
    const F_SETFD: c_int = 2;
    const FD_CLOEXEC: c_int = 1;
    const TARGET: c_int = 3;

    /// Make a pipe whose write end the child gets as descriptor 3, and set
    /// `CLYOPS_FDS`. Returns the read and write ends. Call with the spawn lock
    /// held, and drop the write end once the child is spawned.
    pub fn result_pipe(cmd: &mut Command) -> Option<(File, File)> {
        let mut fds = [0 as c_int; 2];
        // SAFETY: plain libc calls on descriptors this function creates and owns.
        unsafe {
            if pipe(fds.as_mut_ptr()) != 0 {
                return None;
            }
            fcntl(fds[0], F_SETFD, FD_CLOEXEC);
            fcntl(fds[1], F_SETFD, FD_CLOEXEC);
        }
        let write = fds[1];
        // SAFETY: runs in the forked child before exec, and only makes
        // async-signal-safe calls. dup2 clears close-on-exec on the copy.
        unsafe {
            cmd.pre_exec(move || {
                let ok = if write == TARGET { fcntl(TARGET, F_SETFD, 0) } else { dup2(write, TARGET) };
                if ok < 0 {
                    return Err(std::io::Error::last_os_error());
                }
                Ok(())
            });
        }
        cmd.env("CLYOPS_FDS", "result:3");
        // SAFETY: both descriptors were just created and nothing else owns them.
        Some(unsafe { (File::from_raw_fd(fds[0]), File::from_raw_fd(write)) })
    }

    /// Read the role's output to its end.
    pub fn reader(mut file: File) -> std::thread::JoinHandle<String> {
        std::thread::spawn(move || {
            let mut text = String::new();
            let _ = file.read_to_string(&mut text);
            text
        })
    }
}

#[cfg(not(unix))]
mod fd {
    use std::fs::File;
    use std::process::Command;

    pub fn result_pipe(_cmd: &mut Command) -> Option<(File, File)> {
        None
    }

    pub fn reader(_file: File) -> std::thread::JoinHandle<String> {
        std::thread::spawn(String::new)
    }
}

/// Append to the report when resuming, else start it afresh.
pub fn open_report(path: &str, append: bool) -> File {
    let file = if append { OpenOptions::new().create(true).append(true).open(path) } else { File::create(path) };
    file.unwrap_or_else(|e| clyops::die(1, &format!("Cannot write the report {path}: {e}")))
}

/// Keys of the records an existing report says succeeded.
pub fn succeeded(path: &str) -> std::collections::HashSet<String> {
    let Ok(text) = fs::read_to_string(path) else { return Default::default() };
    text.lines()
        .filter_map(|l| serde_json::from_str::<serde_json::Value>(l).ok())
        .filter(|v| v["status"] == "ok")
        .filter_map(|v| v["key"].as_str().map(str::to_string))
        .collect()
}
