//! New versions, from a server on this machine to the file that is exchanged.

use std::collections::HashMap;
use std::io::{BufRead as _, BufReader, Write as _};
use std::net::TcpListener;
use std::path::{Path, PathBuf};
use std::sync::{Arc, Mutex};

use base64::Engine as _;
use base64::prelude::BASE64_STANDARD;
use cargo_packager_resource_resolver::PackageFormat;
use gpui_kit::TestAppContext;
use minisign::KeyPair;
use semver::Version;
use serde_json::{Value, json};

use super::Ui;
use super::queue::order;
use crate::actions::CheckForUpdates;
use crate::shell::{SettingsTab, open_settings_at};
use crate::update::install::{Kind, linux_kind, macos_kind, replace_bundle, replacing, windows_kind};
use crate::update::package::{KEY, LIST, NO_PACKAGE, Source, newer, verify};
use crate::update::words::{parts, percent, plain};
use crate::update::{Memory, Pending, Stage, Step, Updates};

const NEW: &str = "9.0.0";

fn version(text: &str) -> Version {
    Version::parse(text).unwrap()
}

/// As `tauri signer sign --app-version` writes it.
fn sign(keys: &KeyPair, bytes: &[u8], version: Option<&str>) -> String {
    let comment = version.map_or("timestamp:1\tfile:app".to_owned(), |version| format!("timestamp:1\tfile:app\tversion:{version}"));
    BASE64_STANDARD.encode(minisign::sign(None, &keys.sk, bytes, Some(&comment), None).unwrap().to_string())
}

fn public(keys: &KeyPair) -> String {
    BASE64_STANDARD.encode(keys.pk.to_box().unwrap().to_string())
}

/// Gives files over HTTP, for as long as the test process runs.
#[derive(Clone)]
struct Server {
    address: String,
    files: Arc<Mutex<HashMap<String, Vec<u8>>>>,
    asked: Arc<Mutex<Vec<String>>>,
}

impl Server {
    fn start() -> Self {
        let listener = TcpListener::bind("127.0.0.1:0").unwrap();
        let server = Self { address: format!("http://{}", listener.local_addr().unwrap()), files: Arc::default(), asked: Arc::default() };
        let (files, asked) = (server.files.clone(), server.asked.clone());
        std::thread::spawn(move || {
            for mut stream in listener.incoming().flatten() {
                let mut lines = BufReader::new(stream.try_clone().unwrap()).lines().map_while(Result::ok);
                let path = lines.next().and_then(|line| line.split(' ').nth(1).map(str::to_owned)).unwrap_or_default();
                lines.take_while(|line| !line.is_empty()).for_each(drop);
                asked.lock().unwrap().push(path.clone());
                let (status, body) = files.lock().unwrap().get(&path).cloned().map_or(("404 Not Found", Vec::new()), |body| ("200 OK", body));
                let _ = write!(stream, "HTTP/1.1 {status}\r\nContent-Length: {}\r\nConnection: close\r\n\r\n", body.len());
                let _ = stream.write_all(&body);
            }
        });
        server
    }

    fn gives(&self, path: &str, body: impl Into<Vec<u8>>) {
        self.files.lock().unwrap().insert(path.into(), body.into());
    }

    fn asked(&self, path: &str) -> usize {
        self.asked.lock().unwrap().iter().filter(|asked| *asked == path).count()
    }
}

struct Publisher {
    server: Server,
    keys: KeyPair,
    /// The file the app runs from.
    app: PathBuf,
}

impl Publisher {
    /// A newer version is there for the AppImage of `ui`.
    fn new(ui: &mut Ui) -> Self {
        let app = ui.home.path().join("Twinlex.AppImage");
        std::fs::write(&app, "bản cũ").unwrap();
        let this = Self { server: Server::start(), keys: KeyPair::generate_unencrypted_keypair().unwrap(), app };
        this.publish(NEW, "bản mới".as_bytes(), Some(NEW));
        let source = Source {
            list: format!("{}/latest.json", this.server.address),
            key: public(&this.keys),
            target: "test",
            dir: ui.home.path().join("packages"),
            allow_http: true,
        };
        let kind = Kind::AppImage(this.app.clone());
        ui.window(|_, cx| Updates::global(cx).update(cx, |updates, _| updates.use_source(source, kind)));
        this
    }

    fn publish(&self, version: &str, package: &[u8], signed: Option<&str>) {
        let list = json!({
            "version": version,
            "notes": "- Nhanh hơn\n\n### Chi tiết\n\n- việc nhỏ",
            "pub_date": "2027-01-02T03:04:05Z",
            "platforms": { "test": { "url": format!("{}/package", self.server.address), "signature": sign(&self.keys, package, signed), "size": package.len() } },
        });
        self.server.gives("/latest.json", list.to_string());
        self.server.gives("/package", package);
    }
}

impl Ui<'_> {
    fn updates<R>(&mut self, f: impl FnOnce(&mut Updates, &mut gpui_kit::Context<Updates>) -> R) -> R {
        let result = self.window(|_, cx| Updates::global(cx).update(cx, f));
        self.frame();
        result
    }

    fn stage(&mut self) -> Stage {
        self.updates(|updates, _| updates.stage().clone())
    }

    fn messages(&mut self) -> usize {
        self.window(|window, cx| gpui_kit::component::WindowExt::notifications(window, cx).len())
    }

    fn check_for_updates(&mut self) {
        self.window(|window, cx| window.dispatch_action(Box::new(CheckForUpdates), cx));
        self.frame();
    }
}

#[test]
fn only_a_newer_version_is_offered() {
    let list = json!({ "version": "v1.2.0", "notes": " ", "platforms": { "a": { "url": "u", "signature": "s", "size": 7 } } });
    let release = newer(&list, "a", &version("1.1.9")).unwrap().unwrap();
    assert_eq!((release.version, release.notes, release.size), (version("1.2.0"), None, Some(7)));
    assert_eq!(newer(&list, "a", &version("1.2.0")), Ok(None));
    assert_eq!(newer(&list, "a", &version("1.10.0")), Ok(None));
    // A version that came out for another system first is no error for those who have nothing newer.
    assert!(newer(&list, "b", &version("1.1.9")).unwrap_err().starts_with(NO_PACKAGE));
    assert_eq!(newer(&list, "b", &version("1.2.0")), Ok(None));
    assert!(newer(&json!({}), "a", &version("1.0.0")).is_err());
}

#[test]
fn a_package_must_be_signed_by_the_publisher_for_this_version() {
    let (keys, other) = (KeyPair::generate_unencrypted_keypair().unwrap(), KeyPair::generate_unencrypted_keypair().unwrap());
    let (package, key, new) = (b"package".as_slice(), public(&keys), version(NEW));
    assert_eq!(verify(package, &sign(&keys, package, Some(NEW)), &new, &key), Ok(()));
    let refused = [
        ("changed bytes", verify(b"Package", &sign(&keys, package, Some(NEW)), &new, &key)),
        ("another key", verify(package, &sign(&other, package, Some(NEW)), &new, &key)),
        ("an older version", verify(package, &sign(&keys, package, Some("8.0.0")), &new, &key)),
        ("no version", verify(package, &sign(&keys, package, None), &new, &key)),
        ("no signature", verify(package, "", &new, &key)),
        ("the key of the releases", verify(package, &sign(&keys, package, Some(NEW)), &new, KEY)),
    ];
    for (what, result) in refused {
        assert!(result.as_ref().is_err_and(|why| plain(why).contains("chữ ký")), "{what}: {result:?}");
    }
}

/// Downloads hundreds of MB: run it by hand before a release, with `--ignored`.
#[test]
#[ignore = "needs the network and the published version"]
fn the_published_package_is_accepted_and_takes_the_place_of_an_app() {
    let home = tempfile::tempdir().unwrap();
    let source = Source { list: LIST.into(), key: KEY.into(), target: "darwin-aarch64", dir: home.path().join("packages"), allow_http: false };
    let runtime = tokio::runtime::Runtime::new().unwrap();
    let release = runtime.block_on(source.look(&version("0.1.0"))).unwrap().unwrap();
    runtime.block_on(source.download(&release, |_, _| {})).unwrap();
    let package = source.kept(&release).unwrap();
    let app = bundle(home.path(), "cũ");
    replace_bundle(&app, &package).unwrap();
    assert!(app.join("Contents/Info.plist").is_file() && !app.join("Contents/MacOS/word").exists());
    if cfg!(target_os = "macos") {
        assert!(std::process::Command::new("codesign").args(["--verify", "--deep"]).arg(&app).status().unwrap().success());
    }
}

/// An app that only holds a word.
fn bundle(dir: &Path, word: &str) -> PathBuf {
    let app = dir.join("Twinlex PDF.app");
    std::fs::create_dir_all(app.join("Contents/MacOS")).unwrap();
    std::fs::write(app.join("Contents/MacOS/word"), word).unwrap();
    app
}

fn packed(app: &Path) -> Vec<u8> {
    let mut tar = tar::Builder::new(flate2::write::GzEncoder::new(Vec::new(), flate2::Compression::fast()));
    tar.append_dir_all(app.file_name().unwrap(), app).unwrap();
    tar.into_inner().unwrap().finish().unwrap()
}

fn names(dir: &Path) -> Vec<String> {
    std::fs::read_dir(dir).unwrap().map(|entry| entry.unwrap().file_name().into_string().unwrap()).collect()
}

#[test]
fn the_new_app_takes_the_place_of_the_old_one_and_leaves_nothing() {
    let (here, there) = (tempfile::tempdir().unwrap(), tempfile::tempdir().unwrap());
    let app = bundle(here.path(), "cũ");
    let word = || std::fs::read_to_string(app.join("Contents/MacOS/word")).unwrap();
    replace_bundle(&app, &packed(&bundle(there.path(), "mới"))).unwrap();
    assert_eq!(word(), "mới");
    assert_eq!(names(here.path()), ["Twinlex PDF.app"]);
    // What is no app leaves the one that is there alone.
    let nothing = tempfile::tempdir().unwrap();
    std::fs::create_dir(nothing.path().join("x.app")).unwrap();
    for package in [b"no archive".to_vec(), packed(&nothing.path().join("x.app"))] {
        assert!(replace_bundle(&app, &package).is_err());
        assert_eq!(word(), "mới");
        assert_eq!(names(here.path()), ["Twinlex PDF.app"]);
    }
}

#[test]
fn what_the_administrator_runs_brings_the_old_app_back() {
    let here = tempfile::Builder::new().prefix("it's \"here\" $x ").tempdir().unwrap();
    let app = bundle(here.path(), "cũ");
    let run = |new: &Path| std::process::Command::new("sh").args(["-c", &replacing(&app, new)]).output().unwrap().status.success();
    let word = || std::fs::read_to_string(app.join("Contents/MacOS/word")).unwrap();
    assert!(!run(&here.path().join("gone.app")));
    assert_eq!(word(), "cũ");
    let there = tempfile::tempdir_in(here.path()).unwrap();
    assert!(run(&bundle(there.path(), "mới")));
    assert_eq!(word(), "mới");
    assert!(!names(here.path()).iter().any(|name| name.ends_with(".old")));
}

#[test]
fn only_an_installed_app_updates_itself() {
    let exe = Path::new("/Applications/Twinlex PDF.app/Contents/MacOS/app");
    assert_eq!(macos_kind(exe, false), Kind::Bundle("/Applications/Twinlex PDF.app".into()));
    assert_eq!(macos_kind(exe, true), Kind::Misplaced);
    assert_eq!(macos_kind(Path::new("/private/var/folders/x/AppTranslocation/1/d/Twinlex PDF.app/Contents/MacOS/app"), false), Kind::Misplaced);
    assert_eq!(macos_kind(Path::new("/src/target/debug/app"), false), Kind::ByHand);
    let file = tempfile::NamedTempFile::new().unwrap();
    let image = Some(file.path().to_owned());
    let installed = Path::new("/usr/bin/app");
    assert_eq!(linux_kind(Some(PackageFormat::AppImage), image.clone(), installed), Kind::AppImage(file.path().into()));
    assert_eq!(linux_kind(Some(PackageFormat::AppImage), None, installed), Kind::ByHand);
    assert_eq!(linux_kind(Some(PackageFormat::Deb), None, installed), Kind::Deb);
    assert_eq!(linux_kind(Some(PackageFormat::Deb), None, Path::new("/home/a/usr/bin/app")), Kind::ByHand);
    assert_eq!(linux_kind(None, image, installed), Kind::ByHand);
    let folder = tempfile::tempdir().unwrap();
    let exe = folder.path().join("app.exe");
    assert_eq!(windows_kind(Some(PackageFormat::Nsis), &exe), Kind::ByHand); // copied from somewhere, not installed
    std::fs::write(folder.path().join("uninstall.exe"), "").unwrap();
    assert_eq!(windows_kind(Some(PackageFormat::Nsis), &exe), Kind::Setup);
    assert_eq!(windows_kind(None, &exe), Kind::ByHand);
}

#[test]
fn words_about_updates() {
    assert_eq!(parts("- a\n\n### Chi tiết\n\n- b\n"), ("- a", Some("- b")));
    assert_eq!(parts("### Chi tiết\n- b"), ("- b", None));
    assert_eq!(parts("- a\n### Khác\n- b"), ("- a\n### Khác\n- b", None));
    assert_eq!((percent(1, Some(3)), percent(5, Some(3)), percent(5, None), percent(5, Some(0))), (Some(33), Some(100), None, None));
    assert!(plain("error sending request for url: dns error").contains("mạng"));
    assert!(plain("No space left on device (os error 28)").contains("chỗ trống"));
    assert!(plain("failed to install .deb package: Permission denied").contains(".deb"));
    assert!(plain("Permission denied (os error 13)").contains("quyền"));
    assert!(plain("?").contains("ngoài dự kiến"));
}

#[test]
fn what_the_version_before_wrote_is_understood_and_taken_once() {
    let home = tempfile::tempdir().unwrap();
    let memory = Memory(home.path().join("update.json"));
    assert_eq!((memory.announced(), memory.take()), (None, None));
    let old = json!({ "announced": "0.5.0", "pending": { "from": "0.4.10", "version": "0.5.0", "notes": null, "doc": "/s/a.pdf" }, "more": 1 });
    std::fs::write(&memory.0, old.to_string()).unwrap();
    let pending = Pending { from: "0.4.10".into(), version: "0.5.0".into(), notes: None, doc: Some("/s/a.pdf".into()) };
    assert_eq!(memory.take(), Some(pending));
    assert_eq!(memory.take(), None);
    memory.announce("0.6.0");
    let now: Value = serde_json::from_slice(&std::fs::read(&memory.0).unwrap()).unwrap();
    assert_eq!(now, json!({ "announced": "0.6.0", "more": 1 }));
}

#[gpui_kit::test]
fn nothing_is_downloaded_or_installed_before_a_button_is_pressed(cx: &mut TestAppContext) {
    let mut ui = Ui::new(cx);
    let publisher = Publisher::new(&mut ui);
    let book = ui.files.pdf("book.pdf", &[super::reader::source_page()]);
    ui.open(&book);
    ui.settle();
    assert!(!ui.shows("app-update"));
    // Found by itself: a message and a button, nothing else.
    ui.updates(|updates, cx| updates.look(true, cx));
    assert!(matches!(ui.stage(), Stage::Available(_)));
    assert_eq!((ui.messages(), publisher.server.asked("/package")), (1, 0));
    assert!(ui.shows("app-update") && !ui.shows("update"));
    ui.click("toast-action");
    assert!(ui.shows("update") && ui.shows("release-notes"));
    assert_eq!(ui.messages(), 0);
    ui.click("download-update");
    let Stage::Ready(_) = ui.stage() else { panic!("{:?}", ui.stage()) };
    assert_eq!(publisher.server.asked("/package"), 1);
    assert_eq!(std::fs::read_to_string(&publisher.app).unwrap(), "bản cũ");
    // The dialog says it already.
    assert_eq!(ui.messages(), 0);
    let restart = ui.cx.expect_restart();
    ui.click("install-update");
    let (path, _) = ui.cx.foreground_executor().block_test(restart).unwrap();
    assert_eq!(path.as_deref(), Some(publisher.app.as_path()));
    assert_eq!(std::fs::read_to_string(&publisher.app).unwrap(), "bản mới");
    // The next start knows where to go on, and the package is gone.
    let pending = Memory(ui.home.path().join("update.json")).take().unwrap();
    assert_eq!((pending.version.as_str(), pending.doc.as_deref()), (NEW, book.to_str()));
    assert!(!ui.home.path().join("packages").exists());
}

#[gpui_kit::test]
fn a_version_is_told_once_and_a_downloaded_one_is_not_downloaded_again(cx: &mut TestAppContext) {
    let mut ui = Ui::new(cx);
    let publisher = Publisher::new(&mut ui);
    ui.updates(|updates, cx| updates.look(true, cx));
    ui.updates(|updates, cx| updates.look(true, cx));
    assert_eq!(ui.messages(), 1);
    // With the dialog closed the end of the download is told, for as long as it takes to be seen.
    ui.updates(|updates, cx| updates.download(cx));
    assert!(matches!(ui.stage(), Stage::Ready(_)));
    for _ in 0..10 {
        ui.cx.executor().advance_clock(std::time::Duration::from_secs(1));
        ui.frame();
    }
    assert_eq!(ui.messages(), 1);
    // As after the next start of the app.
    let home = ui.home.path().to_owned();
    ui.window(|_, cx| {
        let source = Source {
            list: format!("{}/latest.json", publisher.server.address),
            key: public(&publisher.keys),
            target: "test",
            dir: home.join("packages"),
            allow_http: true,
        };
        Updates::init(source, Kind::AppImage(publisher.app.clone()), Memory(home.join("update.json")), cx);
    });
    ui.updates(|updates, cx| updates.look(true, cx));
    assert!(matches!(ui.stage(), Stage::Ready(_)));
    assert_eq!(publisher.server.asked("/package"), 1);
    // A changed file is not trusted.
    std::fs::write(home.join("packages").join(format!("{NEW}.pkg")), "khác").unwrap();
    ui.window(|_, cx| {
        let restart = |updates: &mut Updates, cx: &mut gpui_kit::Context<Updates>| updates.restart(cx);
        Updates::global(cx).update(cx, restart);
    });
    ui.frame();
    assert!(matches!(ui.stage(), Stage::Failed { step: Step::Download, .. }));
    assert_eq!(std::fs::read_to_string(&publisher.app).unwrap(), "bản cũ");
}

#[gpui_kit::test]
fn the_app_does_not_go_away_while_it_translates(cx: &mut TestAppContext) {
    let (mut ui, core, book) = Ui::untranslated(cx);
    let publisher = Publisher::new(&mut ui);
    ui.queue(|queue, cx| queue.translate(order(&book), cx));
    ui.until_translating();
    ui.updates(|updates, cx| updates.look(true, cx));
    ui.updates(|updates, cx| updates.download(cx));
    assert!(matches!(ui.stage(), Stage::Ready(_)));
    // "Có bản mới" still stands; that it is ready is told later.
    assert!(ui.shows("app-update"));
    ui.click("app-update");
    ui.click("install-update");
    ui.updates(|updates, cx| updates.restart(cx));
    assert!(matches!(ui.stage(), Stage::Ready(_)));
    assert_eq!(std::fs::read_to_string(&publisher.app).unwrap(), "bản cũ");
    ui.click("close-update");
    let before = ui.messages();
    core.go();
    ui.until_idle();
    // The end of the translation, and the new version.
    assert_eq!(ui.messages(), before + 2);
}

#[gpui_kit::test]
fn what_goes_wrong_is_said_and_can_be_tried_again(cx: &mut TestAppContext) {
    let mut ui = Ui::new(cx);
    // No server yet: looking by itself says nothing.
    ui.updates(|updates, cx| updates.look(true, cx));
    assert_eq!((ui.messages(), ui.stage()), (0, Stage::Idle));
    ui.check_for_updates();
    assert!(ui.shows("update-failed"));
    assert!(matches!(ui.stage(), Stage::Failed { step: Step::Look, .. }));
    ui.press("escape");
    assert!(!ui.shows("update") && !ui.shows("app-update"));
    let publisher = Publisher::new(&mut ui);
    publisher.publish(NEW, b"package", Some("8.0.0"));
    ui.check_for_updates();
    ui.click("download-update");
    assert!(ui.shows("update-failed") && matches!(ui.stage(), Stage::Failed { step: Step::Download, .. }));
    assert!(!ui.home.path().join("packages").exists());
    // The signature came with the list, so asking again is what helps.
    publisher.publish(NEW, b"package", Some(NEW));
    ui.press("escape");
    ui.check_for_updates();
    ui.click("download-update");
    assert!(matches!(ui.stage(), Stage::Ready(_)), "{:?}", ui.stage());
    // No room for the new file.
    std::fs::remove_file(&publisher.app).unwrap();
    ui.click("install-update");
    assert!(matches!(ui.stage(), Stage::Failed { step: Step::Install, .. }));
    assert_eq!(Memory(ui.home.path().join("update.json")).take(), None);
    std::fs::write(&publisher.app, "bản cũ").unwrap();
    ui.click("retry-update");
    assert_eq!(std::fs::read(&publisher.app).unwrap(), b"package");
}

#[gpui_kit::test]
fn the_settings_say_the_version_and_look_for_a_new_one(cx: &mut TestAppContext) {
    let mut ui = Ui::new(cx);
    let publisher = Publisher::new(&mut ui);
    publisher.publish("0.0.1", b"", None);
    ui.window(|window, cx| open_settings_at(SettingsTab::App, window, cx));
    ui.frame();
    assert!(ui.shows("version-row"));
    ui.click("check-update");
    assert_eq!(ui.stage(), Stage::UpToDate);
    publisher.publish(NEW, b"package", Some(NEW));
    ui.click("check-update");
    // Found because someone asked: the dialog is there at once.
    assert!(ui.shows("download-update"));
    ui.click("close-update");
    assert!(ui.shows("show-update"));
    ui.click("show-update");
    assert!(ui.shows("download-update"));
}

#[gpui_kit::test]
fn the_first_start_after_an_update_goes_on_where_it_was(cx: &mut TestAppContext) {
    let mut ui = Ui::new(cx);
    let book = ui.files.pdf("book.pdf", &[super::reader::source_page()]);
    let now = ui.updates(|updates, _| updates.current().to_string());
    let memory = Memory(ui.home.path().join("update.json"));
    let pending = Pending { from: "0.4.10".into(), version: now.clone(), notes: Some("- Mới".into()), doc: book.to_str().map(Into::into) };
    memory.begin(&pending);
    ui.updates(Updates::watch);
    ui.settle();
    assert_eq!(ui.read(|reader, _| reader.path().to_owned()), book.to_str().unwrap());
    assert_eq!(ui.messages(), 1);
    ui.click("toast-action");
    assert!(ui.shows("release-notes"));
    ui.click("close-news");
    // The old app started again.
    memory.begin(&Pending { from: now, version: NEW.into(), ..pending });
    ui.updates(Updates::watch);
    assert_eq!(ui.messages(), 1);
    assert_eq!(memory.take(), None);
}
