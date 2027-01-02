//! The command as the app runs it: output, exit codes, and what happens to the other processes.
//! Needs the model gateway (`npm run build --workspace @twinlex/gateway`).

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
fn the_version_is_that_of_the_package() {
    assert_eq!(run(&["--version"]), (Some(0), format!("twinlex {}\n", env!("CARGO_PKG_VERSION")), String::new()));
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
fn the_help_of_translate_names_the_events() {
    let (code, stdout, stderr) = run(&["translate", "--help"]);
    assert_eq!((code, stderr.as_str()), (Some(0), ""));
    assert!(stdout.contains("--progress-json") && stdout.contains("PDF cần dịch"), "{stdout}");
}

#[test]
fn what_is_not_known_is_refused() {
    let refused: [&[&str]; 6] = [&[], &["proxy"], &["khong-co"], &["translate", "x.pdf", "--khong-co"], &["translate", "x.pdf", "--port", "9"], &["translate", "x.pdf", "--ocr-lang", "vie"]];
    for args in refused {
        let (code, stdout, stderr) = run(args);
        assert_eq!((code, stdout.as_str(), stderr.is_empty()), (Some(2), "", false), "{args:?}");
    }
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
