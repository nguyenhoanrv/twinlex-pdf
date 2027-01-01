//! The command as the app runs it: output, exit codes, and what happens to the other processes.
//! Needs the model gateway (`npm run build --workspace @twinlex/gateway`) and the Python environment of the repository (`uv sync`).

use std::io::{BufRead, BufReader, Read};
use std::path::Path;
use std::process::{Command, Output, Stdio};
use std::time::Duration;

use serde_json::Value;

const REPOSITORY: &str = concat!(env!("CARGO_MANIFEST_DIR"), "/../..");

/// The command, without the keys and settings a developer may have.
fn twinlex(args: &[&str]) -> Command {
    let mut command = Command::new(env!("CARGO_BIN_EXE_twinlex"));
    for (name, _) in std::env::vars_os() {
        let name = name.to_string_lossy().into_owned();
        if name.ends_with("_API_KEY") || name.starts_with("TWINLEX_") {
            command.env_remove(name);
        }
    }
    command.args(args);
    command
}

fn run(args: &[&str]) -> (Option<i32>, String, String) {
    let Output { status, stdout, stderr } = twinlex(args).output().unwrap();
    (status.code(), String::from_utf8_lossy(&stdout).into_owned(), String::from_utf8_lossy(&stderr).into_owned())
}

#[test]
fn the_version_is_the_python_cores() {
    let source = std::fs::read_to_string(format!("{REPOSITORY}/packages/core/src/twinlex/__init__.py")).unwrap();
    let version = source.lines().find_map(|line| line.strip_prefix("__version__ = \"")?.strip_suffix('"')).unwrap();
    assert_eq!(run(&["--version"]), (Some(0), format!("twinlex {version}\n"), String::new()));
}

#[test]
fn annotate_prints_a_report_or_an_error() {
    let folder = tempfile::tempdir().unwrap();
    let path = |name: &str| folder.path().join(name).to_str().unwrap().to_owned();
    let (notes, out, pdf) = (path("notes.json"), path("out.pdf"), format!("{REPOSITORY}/tools/golden/fixtures/text.pdf"));
    std::fs::write(&notes, r#"{"version": 2, "highlights": [1]}"#).unwrap();
    let (code, stdout, stderr) = run(&["annotate", &pdf, "--notes", &notes, "--side", "src", "--out", &out]);
    assert_eq!((code, stdout.as_str()), (Some(0), "{\"annotations\": 0, \"skipped\": [{\"id\": \"#0\", \"reason\": \"mục sai dạng\"}]}\n"));
    assert_eq!(stderr, "lõi Rust chạy lệnh annotate\n");
    assert!(Path::new(&out).is_file());

    let (code, stdout, stderr) = run(&["annotate", &pdf, "--notes", &path("khong-co.json"), "--side", "src", "--out", &out]);
    assert_eq!((code, stdout.as_str()), (Some(1), ""));
    assert!(stderr.lines().last().unwrap().starts_with("lỗi: không đọc được file ghi chú"), "the app shows the last line: {stderr}");
    for wrong in [&["annotate", &pdf][..], &["annotate", &pdf, "--notes", &notes, "--side", "ca-hai", "--out", &out], &["check"]] {
        let (code, stdout, stderr) = run(wrong);
        assert_eq!((code, stdout.as_str(), stderr.is_empty()), (Some(2), "", false), "{wrong:?}");
    }
    let (code, stdout, _) = run(&["annotate", "--help"]);
    assert!(code == Some(0) && stdout.contains("--side") && stdout.contains("ghi chú"));
}

#[test]
fn check_and_catalog_print_one_line() {
    let (code, stdout, _) = run(&["catalog", "--provider", "openai"]);
    assert_eq!((code, stdout.lines().count()), (Some(0), 1));
    assert_eq!(serde_json::from_str::<Value>(&stdout).unwrap()["provider"], "openai");
    let (code, stdout, stderr) = run(&["catalog", "--live"]);
    assert_eq!((code, stdout.as_str(), stderr.lines().last()), (Some(1), "", Some("lỗi: --live cần --provider")));
    let (code, stdout, _) = run(&["check", "--env-file", "/khong-co"]);
    assert_eq!((code, stdout.lines().count()), (Some(1), 1));
    assert_eq!(serde_json::from_str::<Value>(&stdout).unwrap()["ok"], false);
}

/// The commands this engine does not know run in the repository's Python core.
#[test]
fn another_command_runs_in_the_python_core() {
    let (code, stdout, stderr) = run(&["translate", "--help"]);
    assert!(code == Some(0) && stdout.contains("--progress-json"), "{stderr}");
    assert!(stderr.starts_with("lõi Python chạy lệnh translate\n"), "{stderr}");
    let (code, stdout, _) = run(&["--help"]);
    assert!(code == Some(0) && stdout.contains("translate") && stdout.contains("annotate"));
    assert_eq!(run(&["khong-co"]).0, Some(2));
    assert_eq!(run(&["translate", "/khong-co.pdf", "--progress-json"]).0, Some(1));
}

/// Closing stdin is how the app stops the assistant, and a translation on Windows.
#[test]
fn the_python_core_sees_its_stdin_close() {
    let mut engine = twinlex(&["assist", "--stdio"]).stdin(Stdio::piped()).stdout(Stdio::piped()).stderr(Stdio::null()).spawn().unwrap();
    drop(engine.stdin.take());
    let mut answer = String::new();
    engine.stdout.take().unwrap().read_to_string(&mut answer).unwrap();
    assert!(engine.wait().unwrap().code().is_some(), "{answer}");
}

/// Windows has no way to replace a process, so the Python core is a child there, which must not outlive the engine.
#[cfg(windows)]
#[test]
fn a_killed_engine_takes_the_python_core_with_it() {
    let mut engine = twinlex(&["assist", "--stdio"]).stdin(Stdio::piped()).stdout(Stdio::piped()).spawn().unwrap();
    let mut stdout = BufReader::new(engine.stdout.take().unwrap());
    let mut first = String::new();
    stdout.read_line(&mut first).unwrap();
    assert!(first.starts_with('{'), "the Python core answers: {first}");
    engine.kill().unwrap();
    engine.wait().unwrap();
    let (done, ended) = std::sync::mpsc::channel();
    std::thread::spawn(move || {
        let mut rest = Vec::new();
        let _ = stdout.read_to_end(&mut rest); // ends when nobody can write any more
        let _ = done.send(());
    });
    ended.recv_timeout(Duration::from_secs(20)).expect("the Python core is still there");
}

#[cfg(unix)]
fn ps(args: &[&str]) -> String {
    String::from_utf8_lossy(&Command::new("ps").args(args).output().unwrap().stdout).into_owned()
}

/// Stopped in the middle of a call, the engine leaves no gateway behind, and no command line holds a key.
#[cfg(unix)]
#[test]
fn a_killed_engine_leaves_no_gateway_and_no_key_in_a_command_line() {
    const KEY: &str = "canary-key-of-the-command-line";
    // A provider that takes the call and never answers.
    let provider = std::net::TcpListener::bind("127.0.0.1:0").unwrap();
    provider.set_nonblocking(true).unwrap();
    let port = provider.local_addr().unwrap().port();
    let config = tempfile::NamedTempFile::new().unwrap();
    let lines = format!("OPENAI_API_KEY={KEY}\nTWINLEX_MODEL=openai/stub\nTWINLEX_API_BASE=http://127.0.0.1:{port}/v1\n");
    std::fs::write(config.path(), lines).unwrap();
    for signal in [libc::SIGKILL, libc::SIGTERM] {
        let mut command = twinlex(&["check", "--env-file", config.path().to_str().unwrap()]);
        // A proxy set for the system must get neither the calls to the gateway nor those to a server of this machine.
        command.envs([("HTTP_PROXY", "http://127.0.0.1:1"), ("ALL_PROXY", "http://127.0.0.1:1"), ("NO_PROXY", "127.0.0.1")]);
        let mut engine = command.stdout(Stdio::null()).stderr(Stdio::null()).spawn().unwrap();
        let call = (0..300).find_map(|_| {
            std::thread::sleep(Duration::from_millis(50));
            provider.accept().ok()
        });
        assert!(call.is_some(), "the gateway did not call: {:?}", engine.try_wait());
        let engine_id = engine.id().to_string();
        let processes = ps(&["-axo", "pid=,ppid=,args="]);
        let gateway = processes.lines().find_map(|line| {
            let mut words = line.split_whitespace();
            let (id, parent) = (words.next()?, words.next()?);
            (parent == engine_id && line.contains("twinlex-gateway")).then(|| id.to_owned())
        });
        let gateway = gateway.expect("the gateway is a child of the engine");
        assert!(!processes.contains(KEY));
        // SAFETY: the process is a child that has not been waited for.
        unsafe { libc::kill(engine_id.parse().unwrap(), signal) };
        engine.wait().unwrap();
        let gone = (0..100).any(|_| {
            std::thread::sleep(Duration::from_millis(100));
            let state = ps(&["-o", "stat=", "-p", &gateway]);
            state.trim().is_empty() || state.trim().starts_with('Z')
        });
        assert!(gone, "the gateway {gateway} is still there");
    }
}

/// A copy of the folder the app ships, whose Python is a shell script.
#[cfg(unix)]
fn fake_bundle(script: &str) -> tempfile::TempDir {
    use std::os::unix::fs::PermissionsExt;
    let core = tempfile::tempdir().unwrap();
    for folder in ["bin", "python/bin"] {
        std::fs::create_dir_all(core.path().join(folder)).unwrap();
    }
    std::fs::copy(env!("CARGO_BIN_EXE_twinlex"), core.path().join("bin/twinlex")).unwrap();
    std::fs::write(core.path().join("launch.py"), "").unwrap();
    let python = core.path().join("python/bin/python3");
    std::fs::write(&python, format!("#!/bin/sh\n{script}\n")).unwrap();
    std::fs::set_permissions(python, std::fs::Permissions::from_mode(0o755)).unwrap();
    core
}

#[cfg(unix)]
#[test]
fn the_python_core_of_the_app_takes_the_place_of_this_process() {
    let core = fake_bundle(
        r#"echo "$$ $PWD $KEPT"
for arg in "$@"; do echo "$arg"; done
read line; echo "got $line"
trap 'echo stopped; exit 130' TERM
echo ready
while :; do sleep 0.05; done"#,
    );
    let link = core.path().join("link"); // as in ~/.local/bin
    std::os::unix::fs::symlink(core.path().join("bin/twinlex"), &link).unwrap();
    let folder = tempfile::tempdir().unwrap();
    let folder = folder.path().canonicalize().unwrap();
    let mut command = Command::new(link);
    command.args(["translate", "a b.pdf", "--pages=1"]).current_dir(&folder).envs([("KEPT", "kept")]);
    let mut engine = command.stdin(Stdio::piped()).stdout(Stdio::piped()).stderr(Stdio::piped()).spawn().unwrap();
    let mut lines = BufReader::new(engine.stdout.take().unwrap()).lines().map(Result::unwrap);
    assert_eq!(lines.next().unwrap(), format!("{} {} kept", engine.id(), folder.display()), "the same process");
    let launcher = core.path().canonicalize().unwrap().join("launch.py");
    let passed: Vec<String> = lines.by_ref().take(6).collect();
    assert_eq!(passed, ["-B", "-s", launcher.to_str().unwrap(), "translate", "a b.pdf", "--pages=1"]);
    std::io::Write::write_all(engine.stdin.as_mut().unwrap(), b"a question\n").unwrap();
    assert_eq!(lines.next().unwrap(), "got a question", "streamed while it runs");
    assert_eq!(lines.next().unwrap(), "ready");
    // SAFETY: the process is a child that has not been waited for.
    unsafe { libc::kill(engine.id().try_into().unwrap(), libc::SIGTERM) };
    assert_eq!(lines.next().unwrap(), "stopped");
    assert_eq!(engine.wait().unwrap().code(), Some(130));
    let mut log = String::new();
    engine.stderr.take().unwrap().read_to_string(&mut log).unwrap();
    assert_eq!(log, "lõi Python chạy lệnh translate\n");
}

#[cfg(unix)]
#[test]
fn a_python_core_that_does_not_start_is_an_error() {
    let core = fake_bundle("");
    std::fs::remove_file(core.path().join("python/bin/python3")).unwrap();
    let out = Command::new(core.path().join("bin/twinlex")).args(["translate", "x.pdf"]).output().unwrap();
    assert_eq!(out.status.code(), Some(1));
    assert!(String::from_utf8(out.stderr).unwrap().lines().last().unwrap().starts_with("lỗi: không chạy được lõi Python"));
}
