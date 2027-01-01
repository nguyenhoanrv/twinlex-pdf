//! The command as the app runs it: output, exit codes, and what happens to the other processes.
//! Needs the model gateway (`npm run build --workspace @twinlex/gateway`) and the Python environment of the repository (`uv sync`).

use std::io::{BufRead, BufReader, Lines, Read, Write};
use std::path::Path;
use std::process::{Child, ChildStdout, Command, ExitStatus, Output, Stdio};
use std::time::Duration;

use serde_json::{Value, json};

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

#[test]
fn the_help_lists_what_this_engine_does() {
    for help in ["--help", "-h"] {
        let (code, stdout, stderr) = run(&[help]);
        assert_eq!((code, stderr.as_str()), (Some(0), ""));
        let commands = stdout.split_once("Commands:").unwrap().1.split_once("Options:").unwrap().0;
        let names: Vec<&str> = commands.lines().filter_map(|line| line.split_whitespace().next()).collect();
        assert_eq!(names, ["annotate", "assist", "catalog", "check", "glossary", "ocr", "translate"], "{stdout}");
    }
}

/// The app knows a core that is new enough by this text.
#[test]
fn the_help_of_translate_needs_no_python() {
    let (code, stdout, stderr) = run(&["translate", "--help"]);
    assert_eq!((code, stderr.as_str()), (Some(0), ""));
    assert!(stdout.contains("--progress-json") && stdout.contains("PDF cần dịch"), "{stdout}");
}

/// The commands this engine does not know run in the repository's Python core.
#[test]
fn another_command_runs_in_the_python_core() {
    let (code, stdout, stderr) = run(&["proxy", "--help"]);
    assert!(code == Some(0) && stdout.contains("--dump"), "{stderr}");
    assert!(stderr.starts_with("lõi Python chạy lệnh proxy\n"), "{stderr}");
    assert_eq!(run(&["khong-co"]).0, Some(2));
    assert_eq!(run(&["translate", "/khong-co.pdf", "--progress-json"]).0, Some(1));
}

/// Waits for a process to end by itself.
fn ended(process: &mut Child) -> ExitStatus {
    let end = (0..400).find_map(|_| {
        std::thread::sleep(Duration::from_millis(50));
        process.try_wait().unwrap()
    });
    end.unwrap_or_else(|| {
        process.kill().unwrap();
        panic!("still running")
    })
}

/// Windows has no way to replace a process, so the Python core is a child there, which must not outlive the engine. Closing stdin is how the
/// app stops a translation there.
#[cfg(windows)]
#[test]
fn the_python_core_ends_when_the_engine_is_killed_or_its_stdin_closed() {
    // A provider that never answers, so that the translation does not end by itself.
    let provider = std::net::TcpListener::bind("127.0.0.1:0").unwrap();
    let base = format!("http://{}/v1", provider.local_addr().unwrap());
    for kill in [true, false] {
        let folder = tempfile::tempdir().unwrap();
        let (pdf, out) = (format!("{REPOSITORY}/tools/golden/fixtures/text.pdf"), folder.path().join("out"));
        let mut args = vec!["translate", &pdf, "--out", out.to_str().unwrap(), "--model", "openai/stub", "--api-base", &base];
        args.extend(["--progress-json", "--cancel-on-stdin-eof"]);
        let mut engine = twinlex(&args).stdin(Stdio::piped()).stdout(Stdio::piped()).stderr(Stdio::null()).spawn().unwrap();
        let mut stdout = BufReader::new(engine.stdout.take().unwrap());
        let mut first = String::new();
        stdout.read_line(&mut first).unwrap();
        assert!(first.starts_with('{'), "the Python core answers: {first}");
        if kill {
            engine.kill().unwrap();
        } else {
            drop(engine.stdin.take());
        }
        let (done, gone) = std::sync::mpsc::channel();
        std::thread::spawn(move || {
            let mut rest = Vec::new();
            let _ = stdout.read_to_end(&mut rest); // ends when nobody can write any more
            let _ = done.send(());
        });
        gone.recv_timeout(Duration::from_secs(30)).expect("the Python core is still there");
        ended(&mut engine);
    }
}

// ---------- the assistant as a process of its own

/// Answers every question with the beginning of a text, and never ends it.
fn endless_provider() -> String {
    let provider = std::net::TcpListener::bind("127.0.0.1:0").unwrap();
    let base = format!("http://{}/v1", provider.local_addr().unwrap());
    std::thread::spawn(move || {
        for mut stream in provider.incoming().flatten() {
            std::thread::spawn(move || {
                let mut request = BufReader::new(stream.try_clone().unwrap());
                while request.by_ref().lines().next().is_some_and(|line| line.is_ok_and(|line| !line.is_empty())) {}
                let event = r#"data: {"id": "x", "choices": [{"index": 0, "delta": {"content": "chữ "}, "finish_reason": null}]}"#;
                let _ = stream.write_all(format!("HTTP/1.1 200 OK\r\nContent-Type: text/event-stream\r\n\r\n{event}\n\n").as_bytes());
                while stream.write_all(format!("{event}\n\n").as_bytes()).is_ok() {
                    std::thread::sleep(Duration::from_millis(20));
                }
            });
        }
    });
    base
}

/// The assistant, ready for questions. Without a provider it has no key either.
fn assistant(provider: Option<&str>) -> (Child, Lines<BufReader<ChildStdout>>) {
    let mut command = twinlex(&["assist", "--stdio", "--env-file", if cfg!(windows) { "NUL" } else { "/dev/null" }]);
    command.args(provider.into_iter().flat_map(|base| ["--api-base", base]));
    let mut assistant = command.stdin(Stdio::piped()).stdout(Stdio::piped()).stderr(Stdio::null()).spawn().unwrap();
    let mut lines = BufReader::new(assistant.stdout.take().unwrap()).lines();
    assert_eq!(event(&mut lines)["type"], "ready");
    (assistant, lines)
}

fn event(lines: &mut impl Iterator<Item = std::io::Result<String>>) -> Value {
    serde_json::from_str(&lines.next().unwrap().unwrap()).unwrap()
}

fn ask(assistant: &mut Child, folder: &Path, model: &str) {
    let question = json!({"id": "q", "type": "ask", "mode": "explain", "model": model, "out_dir": folder, "selection": "abc"});
    assistant.stdin.as_mut().unwrap().write_all(format!("{question}\n").as_bytes()).unwrap();
}

/// Reads until the text of the answer begins.
fn until_text(lines: &mut impl Iterator<Item = std::io::Result<String>>) {
    loop {
        let event = event(lines)["event"].take();
        assert_ne!(event["type"], "RUN_ERROR", "{event}");
        if event["type"] == "TEXT_MESSAGE_CONTENT" {
            return;
        }
    }
}

#[test]
fn the_assistant_ends_when_the_app_closes_either_end() {
    let (mut idle, _lines) = assistant(None);
    drop(idle.stdin.take());
    assert_eq!(ended(&mut idle).code(), Some(0));

    let (folder, base) = (tempfile::tempdir().unwrap(), endless_provider());
    let (mut asked, mut lines) = assistant(Some(&base));
    ask(&mut asked, folder.path(), "openai/stub");
    until_text(&mut lines);
    drop(asked.stdin.take());
    let last: Vec<Value> = lines.map(|line| serde_json::from_str(&line.unwrap()).unwrap()).collect();
    assert_eq!((&last.last().unwrap()["event"]["code"], ended(&mut asked).code()), (&json!("cancelled"), Some(0)));

    let (mut dead, mut lines) = assistant(Some(&base)); // the app has died: nobody reads any more
    ask(&mut dead, folder.path(), "openai/stub");
    until_text(&mut lines);
    drop(lines);
    assert_eq!(ended(&mut dead).code(), Some(0));
}

/// Keys come from `--env-file` and the environment only, not from a file in the folder the app happens to run in.
#[test]
fn the_assistant_reads_no_configuration_it_was_not_given() {
    let folder = tempfile::tempdir().unwrap();
    std::fs::write(folder.path().join([".", "env"].concat()), "OPENROUTER_API_KEY=key-of-the-folder\n").unwrap();
    let mut command = twinlex(&["assist", "--stdio", "--env-file", if cfg!(windows) { "NUL" } else { "/dev/null" }]);
    let mut assistant = command.current_dir(&folder).stdin(Stdio::piped()).stdout(Stdio::piped()).stderr(Stdio::null()).spawn().unwrap();
    ask(&mut assistant, folder.path(), "openrouter/deepseek/deepseek-chat");
    let mut lines = BufReader::new(assistant.stdout.take().unwrap()).lines();
    let error = (0..3).map(|_| event(&mut lines)).last().unwrap();
    assert!(error["event"]["message"].as_str().unwrap().contains("thiếu key"), "{error}");
    drop(assistant.stdin.take());
    assert_eq!(ended(&mut assistant).code(), Some(0));
}

#[cfg(unix)]
fn ps(args: &[&str]) -> String {
    String::from_utf8_lossy(&Command::new("ps").args(args).output().unwrap().stdout).into_owned()
}

/// The process id of the gateway the engine started.
#[cfg(unix)]
fn gateway_of(engine: &Child) -> String {
    let processes = ps(&["-axo", "pid=,ppid=,args="]);
    let gateway = processes.lines().find_map(|line| {
        let mut words = line.split_whitespace();
        let (id, parent) = (words.next()?, words.next()?);
        (parent == engine.id().to_string() && line.contains("twinlex-gateway")).then(|| id.to_owned())
    });
    gateway.expect("the gateway is a child of the engine")
}

#[cfg(unix)]
fn assert_gone(process: &str) {
    let gone = (0..100).any(|_| {
        std::thread::sleep(Duration::from_millis(100));
        let state = ps(&["-o", "stat=", "-p", process]);
        state.trim().is_empty() || state.trim().starts_with('Z')
    });
    assert!(gone, "the process {process} is still there");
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
        command.envs([("HTTP_PROXY", "http://127.0.0.1:1"), ("ALL_PROXY", "http://127.0.0.1:1"), ("NO_PROXY", ""), ("no_proxy", "")]);
        let mut engine = command.stdout(Stdio::null()).stderr(Stdio::null()).spawn().unwrap();
        let call = (0..300).find_map(|_| {
            std::thread::sleep(Duration::from_millis(50));
            provider.accept().ok()
        });
        assert!(call.is_some(), "the gateway did not call: {:?}", engine.try_wait());
        let gateway = gateway_of(&engine);
        assert!(!ps(&["-axo", "args="]).contains(KEY));
        // SAFETY: the process is a child that has not been waited for.
        unsafe { libc::kill(engine.id().try_into().unwrap(), signal) };
        engine.wait().unwrap();
        assert_gone(&gateway);
    }
}

/// The app was closed, or has crashed, in the middle of an answer.
#[cfg(unix)]
#[test]
fn an_assistant_that_is_stopped_leaves_no_gateway() {
    let (folder, base) = (tempfile::tempdir().unwrap(), endless_provider());
    for (signal, code) in [(libc::SIGTERM, Some(0)), (libc::SIGINT, Some(0)), (libc::SIGKILL, None)] {
        let (mut assistant, mut lines) = assistant(Some(&base));
        ask(&mut assistant, folder.path(), "openai/stub");
        until_text(&mut lines);
        let gateway = gateway_of(&assistant);
        // SAFETY: the process is a child that has not been waited for.
        unsafe { libc::kill(assistant.id().try_into().unwrap(), signal) };
        std::thread::spawn(move || lines.for_each(drop));
        assert_eq!(ended(&mut assistant).code(), code);
        assert_gone(&gateway);
    }
}

/// A copy of the folder the app ships, whose Python is a shell script.
#[cfg(unix)]
fn fake_bundle(script: &str) -> tempfile::TempDir {
    use std::os::unix::fs::PermissionsExt;
    let core = tempfile::tempdir().unwrap();
    for folder in ["bin", "gateway", "python/bin"] {
        std::fs::create_dir_all(core.path().join(folder)).unwrap();
    }
    std::fs::copy(env!("CARGO_BIN_EXE_twinlex"), core.path().join("bin/twinlex")).unwrap();
    for file in ["gateway/twinlex-gateway", "launch.py"] {
        std::fs::write(core.path().join(file), "").unwrap();
    }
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
    command.args(["translate", "a b.pdf", "--pages=1"]).current_dir(&folder).envs([("KEPT", "kept"), ("TWINLEX_ENGINE", "python")]);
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
    let out = Command::new(core.path().join("bin/twinlex")).args(["translate", "x.pdf"]).env("TWINLEX_ENGINE", "python").output().unwrap();
    assert_eq!(out.status.code(), Some(1));
    assert!(String::from_utf8(out.stderr).unwrap().lines().last().unwrap().starts_with("lỗi: không chạy được lõi Python"));
}

/// Reading a long document takes seconds before anything else happens. Here it never ends: the result of the translation is a pipe that
/// nobody writes into.
#[cfg(unix)]
#[test]
fn a_run_can_be_stopped_while_it_still_reads() {
    let folder = tempfile::tempdir().unwrap();
    let (pdf, out, result) = (format!("{REPOSITORY}/tools/golden/fixtures/text.pdf"), folder.path(), folder.path().join("result.json"));
    assert!(Command::new("mkfifo").arg(&result).status().unwrap().success());
    for signal in [libc::SIGTERM, libc::SIGINT] {
        let mut command = twinlex(&["translate", &pdf, "--out", out.to_str().unwrap(), "--rebuild", "--progress-json"]);
        let mut engine = command.stdin(Stdio::null()).stdout(Stdio::piped()).stderr(Stdio::null()).spawn().unwrap();
        let _result = std::fs::File::options().write(true).open(&result).unwrap(); // returns once the engine reads it
        // SAFETY: the process is a child that has not been waited for.
        unsafe { libc::kill(engine.id().try_into().unwrap(), signal) };
        let mut events = String::new();
        engine.stdout.take().unwrap().read_to_string(&mut events).unwrap();
        assert_eq!(ended(&mut engine).code(), Some(130));
        assert_eq!(serde_json::from_str::<Value>(&events).unwrap()["cancelled"], true, "{events}");
    }
}

/// A package without Python does its own work, and says why it cannot do the rest. It must not look for the Python core of a repository.
#[cfg(unix)]
#[test]
fn a_package_without_the_python_core_says_so() {
    let core = fake_bundle("");
    std::fs::remove_file(core.path().join("launch.py")).unwrap();
    let run = |args: &[&str]| Command::new(core.path().join("bin/twinlex")).args(args).output().unwrap();
    assert!(run(&["translate", "--help"]).status.success());
    let out = run(&["proxy"]);
    let log = String::from_utf8(out.stderr).unwrap();
    assert_eq!((out.status.code(), log.lines().last().unwrap().contains("không có lõi Python")), (Some(1), true), "{log}");
}
