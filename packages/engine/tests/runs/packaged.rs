//! The core that tools/build-core/build.ts has made, or the one inside an app: everything it needs is in its folder, and it runs on a machine
//! that has nothing else. `TWINLEX_PACKAGE` names the folder; the other tests use its command too then.

use std::collections::BTreeMap;
use std::io::{BufRead, BufReader, Write};
use std::path::{Path, PathBuf};
use std::process::{ChildStdin, Command, Stdio};
use std::time::{Duration, Instant, SystemTime};

use serde_json::{Value, json};
use twinlex_engine::cancel::CancellationToken;
use twinlex_engine::downloads::{self, EMBEDDING_MODEL, LAYOUT_MODEL, OCR_MODELS, Package};

use crate::command::{NO_FILE, Translate, twinlex};
use crate::documents::{Folder, names_in, pages_of};
use crate::first_run::{NO_NETWORK, shipped_fonts};
use crate::stub::{Provider, Stub};

fn package() -> PathBuf {
    let folder = std::env::var_os("TWINLEX_PACKAGE").expect("TWINLEX_PACKAGE names the folder of the core");
    dunce::canonicalize(folder).unwrap()
}

/// Every file below `folder`, with when it was written and its size.
fn files(folder: &Path) -> BTreeMap<PathBuf, (SystemTime, u64)> {
    let mut found = BTreeMap::new();
    for entry in folder.read_dir().unwrap() {
        let path = entry.unwrap().path();
        let about = path.symlink_metadata().unwrap();
        assert!(!about.file_type().is_symlink(), "an installer copies the file behind a link: {}", path.display());
        if about.is_dir() {
            found.extend(files(&path));
        } else {
            found.insert(path, (about.modified().unwrap(), about.len()));
        }
    }
    found
}

/// What a user has who installed only the app: the tools of the system, an empty home folder, and no network.
fn on_a_clean_machine(command: &mut Command, home: &Path) {
    let path = if cfg!(windows) { [std::env::var("SystemRoot").unwrap(), "\\System32".into()].concat() } else { "/usr/bin:/bin".into() };
    command.envs(NO_NETWORK).envs([("HOME", home), ("USERPROFILE", home)]).env("PATH", path).current_dir(home);
}

/// Downloads the files as the engine does, and puts them into the home folder of the test.
fn provide(package: &Package, home: &Path) {
    let real = std::env::home_dir().unwrap();
    let runtime = tokio::runtime::Builder::new_current_thread().enable_all().build().unwrap();
    runtime.block_on(downloads::ensure(package, &real, &mut |_, _| {}, &CancellationToken::new())).unwrap();
    std::fs::create_dir_all(home.join(package.folder)).unwrap();
    for file in package.files {
        let place = Path::new(package.folder).join(file.name);
        std::fs::copy(real.join(&place), home.join(&place)).unwrap();
    }
}

fn answer(stdin: &mut ChildStdin, lines: &mut impl Iterator<Item = String>, question: &Value) -> Vec<Value> {
    writeln!(stdin, "{question}").unwrap();
    let mut events = Vec::new();
    loop {
        let mut line: Value = serde_json::from_str(&lines.next().expect("the assistant answers")).unwrap();
        events.push(line["event"].take());
        if ["RUN_FINISHED", "RUN_ERROR"].contains(&events.last().unwrap()["type"].as_str().unwrap_or_default()) {
            return events;
        }
    }
}

/// Questions about a paragraph and about the book, the latter without and with the model for it.
fn ask_the_assistant(folder: &Folder, provider: &Provider, home: &Path) {
    let mut command = twinlex();
    command.args(["assist", "--stdio", "--env-file", NO_FILE, "--api-base", &provider.url()]).env("OPENAI_API_KEY", "stub");
    on_a_clean_machine(&mut command, home);
    let mut assistant = command.stdin(Stdio::piped()).stdout(Stdio::piped()).spawn().unwrap();
    let mut stdin = assistant.stdin.take().unwrap();
    let mut lines = BufReader::new(assistant.stdout.take().unwrap()).lines().map(Result::unwrap);
    assert!(lines.next().unwrap().contains("ready"));

    let paragraph = folder.results().paragraph(1);
    let question = |id: &str, more: Value| {
        let mut question = json!({"id": id, "type": "ask", "model": "openai/stub", "out_dir": folder.out});
        question.as_object_mut().unwrap().extend(more.as_object().unwrap().clone());
        question
    };
    let passage = json!({"mode": "explain", "selection": "method", "messages": [], "paragraph_id": paragraph["id"], "side": "src"});
    let explained = answer(&mut stdin, &mut lines, &question("explain", passage));
    let about_the_book = json!({"mode": "chat", "scope": "book", "pdf": folder.pdf, "messages": [{"role": "user", "content": "the router"}]});
    let refused = answer(&mut stdin, &mut lines, &question("offline", about_the_book.clone()));
    assert_eq!(refused.last().unwrap()["code"], "book_index", "{refused:?}");
    provide(&EMBEDDING_MODEL, home);
    let found = answer(&mut stdin, &mut lines, &question("book", about_the_book));
    for events in [&explained, &found] {
        assert!(events.iter().any(|event| event["type"] == "TEXT_MESSAGE_CONTENT"), "{events:?}");
        assert_eq!(events.last().unwrap()["type"], "RUN_FINISHED", "{events:?}");
    }
    let passages = found.iter().find(|event| event["type"] == "TOOL_CALL_RESULT").expect("a search");
    let passages: Value = serde_json::from_str(passages["content"].as_str().unwrap()).unwrap();
    assert!(!passages["passages"].as_array().unwrap().is_empty(), "{passages}");
    drop(stdin);
    assert_eq!(assistant.wait().unwrap().code(), Some(0));
}

#[test]
#[ignore = "needs a core made by tools/build-core/build.ts"]
fn packaged_core_holds_what_it_needs_and_nothing_else() {
    let core = package();
    let exe = std::env::consts::EXE_SUFFIX;
    let mut wanted = vec![format!("bin/twinlex{exe}"), format!("gateway/twinlex-gateway{exe}"), "gateway/THIRD-PARTY-LICENSES.txt".into()];
    wanted.extend(["THIRD-PARTY-NOTICES.md"].map(String::from));
    let licenses = ["AGPL-3.0", "Apache-2.0", "OFL-1.1", "ONNX-Runtime-MIT", "ONNX-Runtime-ThirdPartyNotices", "rust-libraries"];
    wanted.extend(licenses.map(|name| format!("licenses/{name}.txt")));
    wanted.extend(shipped_fonts().iter().map(|name| format!("models/babeldoc/fonts/{name}")));
    if cfg!(target_os = "linux") {
        wanted.push("bin/libonnxruntime.so".into());
    }
    if cfg!(windows) {
        wanted.extend(["msvcp140", "msvcp140_1", "vcruntime140", "vcruntime140_1"].map(|name| format!("bin/{name}.dll")));
    }
    wanted.sort();
    let found = files(&core).into_keys().map(|path| path.strip_prefix(&core).unwrap().to_str().unwrap().replace('\\', "/"));
    let mut found: Vec<String> = found.collect();
    found.sort();
    assert_eq!(found, wanted);
    let notices = std::fs::read_to_string(core.join("THIRD-PARTY-NOTICES.md")).unwrap();
    for name in ["BabelDOC", "MuPDF", "OpenCV", "PaddleOCR", "ONNX Runtime", "Noto", "Source Han Sans", "Droid"] {
        assert!(notices.contains(name), "{name}");
    }
    let texts = [
        ("AGPL-3.0.txt", "GNU AFFERO GENERAL PUBLIC LICENSE"),
        ("Apache-2.0.txt", "END OF TERMS AND CONDITIONS"),
        ("OFL-1.1.txt", "SIL OPEN FONT LICENSE Version 1.1"),
        ("OFL-1.1.txt", "Reserved Font Name 'Source'"),
        ("ONNX-Runtime-MIT.txt", "Copyright (c) Microsoft Corporation"),
        ("ONNX-Runtime-ThirdPartyNotices.txt", "protocolbuffers/protobuf"),
        // Libraries of the engine and of the app, one whose repository has the text, one that only names its license, and C code in one.
        ("rust-libraries.txt", "\nmupdf-sys "),
        ("rust-libraries.txt", "\ngpui "),
        ("rust-libraries.txt", "\nbabeldoc-engine "),
        ("rust-libraries.txt", "Copyright (c) Michael Lamparski"),
        ("rust-libraries.txt", "The FreeType Project LICENSE"),
    ];
    for (file, text) in texts {
        assert!(std::fs::read_to_string(core.join("licenses").join(file)).unwrap().contains(text), "{file}: {text}");
    }
    let licenses = std::fs::read_to_string(core.join("gateway/THIRD-PARTY-LICENSES.txt")).unwrap();
    for name in ["@earendil-works/pi-ai", "GNU LIBRARY GENERAL PUBLIC LICENSE", "GNU LESSER GENERAL PUBLIC LICENSE"] {
        assert!(licenses.contains(name), "{name}"); // Bun links LGPL code
    }
}

#[test]
#[ignore = "needs a core made by tools/build-core/build.ts"]
fn packaged_core_runs_every_command_on_a_clean_machine() {
    let before = files(&package());
    let (folder, provider) = (Folder::fixture("text"), Stub::default().start());
    let home = folder.beside("home");
    std::fs::create_dir(&home).unwrap();
    let run = |args: &[&str]| {
        let mut command = twinlex();
        on_a_clean_machine(&mut command, &home);
        let output = command.args(args).output().unwrap();
        let text = |bytes: Vec<u8>| String::from_utf8(bytes).unwrap();
        (output.status.code(), text(output.stdout), text(output.stderr))
    };
    let translate = |args: &[&str]| {
        let mut run = Translate::with(&folder, &provider).args(args);
        on_a_clean_machine(run.command(), &home);
        run
    };

    let (code, help, _) = run(&["translate", "--help"]);
    assert!(code == Some(0) && help.contains("--progress-json"), "how the app knows the core: {help}");
    let first = translate(&["--pages", "1"]).run();
    assert_eq!((&first.last()["code"], provider.count()), (&json!("asset_download"), 0), "{}", first.stderr);
    let fonts = names_in(&home.join(".cache/babeldoc/fonts"));
    assert!(shipped_fonts().iter().all(|name| fonts.contains(name)), "{fonts:?}");

    provide(&LAYOUT_MODEL, &home);
    // The document has no picture, so nothing asks for the models that read pictures.
    translate(&["--pages", "1"]).variables(&[("TWINLEX_IMAGE_OCR", "rapid")]).succeed();
    translate(&["--append", "--pages", "2"]).succeed();
    translate(&["--rebuild"]).succeed();
    assert!(folder.results().pages().iter().all(|page| page.contains("[VI]")));

    let asked = Instant::now();
    let (scan, read) = (Folder::fixture("scan"), folder.beside("read.pdf"));
    let read_scan = || run(&["ocr", scan.pdf.to_str().unwrap(), read.to_str().unwrap()]);
    let (code, _, stderr) = read_scan();
    let why = stderr.lines().find(|line| line.starts_with("lỗi: ")).unwrap_or_default();
    assert!(code == Some(1) && why.contains(OCR_MODELS.what) && why.contains("Kiểm tra mạng") && !read.exists(), "{stderr}");
    assert!(asked.elapsed() < Duration::from_secs(60), "without a network it gives up soon: {:?}", asked.elapsed());
    provide(&OCR_MODELS, &home);
    let (code, _, stderr) = read_scan();
    assert!(code == Some(0) && pages_of(&read)[0].contains("Routing"), "{stderr}");

    let paragraph = folder.results().paragraph(1);
    let mark = json!({"id": "h1", "color": "yellow", "paragraph_id": paragraph["id"], "side": "src", "page": 1,
        "rects": [paragraph["src_box"]], "text": "x", "offset": 0, "note": "ghi chú thử"});
    let notes = folder.write("text-vi/notes.json", json!({"version": 2, "highlights": [mark]}).to_string());
    let path = |path: &Path| path.to_str().unwrap().to_owned();
    let marked = folder.beside("marked.pdf");
    let (code, report, stderr) = run(&["annotate", &path(&folder.pdf), "--notes", &path(&notes), "--side", "src", "--out", &path(&marked)]);
    assert!(code == Some(0) && report.contains("\"skipped\": []") && marked.is_file(), "{report} {stderr}");

    let settings = format!("OPENAI_API_KEY=stub\nTWINLEX_MODEL=openai/stub\nTWINLEX_API_BASE={}\n", provider.url());
    let settings = path(&folder.write("settings.txt", settings));
    let (code, report, stderr) = run(&["check", "--env-file", &settings]);
    let report: Value = serde_json::from_str(&report).unwrap();
    assert!(code == Some(0) && report["ok"] == true, "{report} {stderr}");
    let table = folder.beside("terms.csv");
    let (code, _, stderr) = run(&["glossary", &path(&folder.pdf), "--out", &path(&table), "--env-file", &settings]);
    assert!(code == Some(0) && table.is_file(), "{stderr}");
    let (code, catalog, stderr) = run(&["catalog"]);
    let catalog: Value = serde_json::from_str(&catalog).unwrap();
    assert!(code == Some(0) && !catalog["providers"].as_array().unwrap().is_empty(), "{stderr}");

    ask_the_assistant(&folder, &provider, &home);
    assert_eq!(files(&package()), before, "the app is signed: nothing may be written into it");
}
