//! The update commands run for real: a mock app, the updater plugin, a local release server and a signed package.
//!
//! `testdata/update` holds a package (a tiny `.app` bundle) signed once for version 9.9.9 with a throwaway key: `tauri signer generate`, then
//! `tauri signer sign --app-version 9.9.9`. The private key was discarded.

use std::io::{BufRead, BufReader, Write};
use std::net::TcpListener;
use std::path::PathBuf;
use std::sync::atomic::{AtomicUsize, Ordering};
use std::sync::{Arc, Mutex};

use tauri::test::{mock_builder, mock_context, noop_assets, MockRuntime};
use tauri::{ipc::Channel, Manager, ResourceId, Webview};
use tauri_plugin_updater::UpdaterExt;

use crate::update_package::{cached_update, clear_update_packages, download_update, install_update};

const PACKAGE: &[u8] = include_bytes!("../testdata/update/package.tar.gz");
const SIGNATURE: &str = include_str!("../testdata/update/package.tar.gz.sig");
const PUBLIC_KEY: &str = include_str!("../testdata/update/key.pub");

#[derive(Clone, Copy, PartialEq)]
enum Serve {
    Whole,
    /// The connection drops in the middle of the package.
    Cut,
    ServerError,
}

struct Release {
    version: Mutex<&'static str>,
    serve: Mutex<Serve>,
    downloads: AtomicUsize,
    url: String,
}

fn release_server() -> Arc<Release> {
    let listener = TcpListener::bind("127.0.0.1:0").unwrap();
    let release = Arc::new(Release {
        version: Mutex::new("9.9.9"),
        serve: Mutex::new(Serve::Whole),
        downloads: AtomicUsize::new(0),
        url: format!("http://{}", listener.local_addr().unwrap()),
    });
    let shared = release.clone();
    std::thread::spawn(move || {
        for mut stream in listener.incoming().flatten() {
            let mut reader = BufReader::new(stream.try_clone().unwrap());
            let mut request = String::new();
            reader.read_line(&mut request).unwrap();
            let mut header = String::new();
            while reader.read_line(&mut header).unwrap() > 2 {
                header.clear();
            }
            let (status, body, sent) = if request.contains("/latest.json") {
                let manifest = serde_json::json!({
                    "version": *shared.version.lock().unwrap(),
                    "url": format!("{}/package", shared.url),
                    "signature": SIGNATURE.trim(),
                });
                let body = manifest.to_string().into_bytes();
                let len = body.len();
                ("200 OK", body, len)
            } else {
                shared.downloads.fetch_add(1, Ordering::SeqCst);
                match *shared.serve.lock().unwrap() {
                    Serve::Whole => ("200 OK", PACKAGE.to_vec(), PACKAGE.len()),
                    Serve::Cut => ("200 OK", PACKAGE.to_vec(), PACKAGE.len() / 2),
                    Serve::ServerError => ("500 Internal Server Error", Vec::new(), 0),
                }
            };
            let head = format!("HTTP/1.1 {status}\r\nContent-Length: {}\r\nConnection: close\r\n\r\n", body.len());
            let _ = stream.write_all(head.as_bytes());
            let _ = stream.write_all(&body[..sent]);
        }
    });
    release
}

/// One run of the app: its own updater handle, as after quitting and opening it again.
struct Run {
    app: tauri::App<MockRuntime>,
    webview: Webview<MockRuntime>,
}

impl Run {
    fn open(identifier: &str) -> Self {
        let mut context = mock_context(noop_assets());
        context.config_mut().identifier = identifier.into();
        context.config_mut().plugins.0.insert(
            "updater".into(),
            serde_json::json!({ "pubkey": PUBLIC_KEY.trim(), "requireSignedVersion": true, "dangerousInsecureTransportProtocol": true }),
        );
        let app = mock_builder().plugin(tauri_plugin_updater::Builder::new().build()).build(context).unwrap();
        let window = tauri::WebviewWindowBuilder::new(&app, "main", Default::default()).build().unwrap();
        let webview = AsRef::<Webview<MockRuntime>>::as_ref(&window).clone();
        Run { app, webview }
    }

    /// The check, against the fake release, for the app installed at `bundle`.
    async fn check(&self, release: &Release, bundle: &std::path::Path) -> ResourceId {
        let update = self
            .app
            .updater_builder()
            .endpoints(vec![format!("{}/latest.json", release.url).parse().unwrap()])
            .unwrap()
            .executable_path(bundle.join("Contents/MacOS/app"))
            .build()
            .unwrap()
            .check()
            .await
            .unwrap()
            .expect("a newer version is announced");
        self.webview.resources_table().add(update)
    }

    async fn cached(&self, rid: ResourceId) -> bool {
        cached_update(self.webview.clone(), rid).await.unwrap()
    }

    async fn download(&self, rid: ResourceId) -> Result<(), String> {
        download_update(self.webview.clone(), rid, Channel::new(|_| Ok(()))).await
    }

    fn packages(&self) -> Vec<PathBuf> {
        let dir = self.app.path().app_cache_dir().unwrap().join("update");
        std::fs::read_dir(dir).map(|entries| entries.map(|e| e.unwrap().path()).collect()).unwrap_or_default()
    }
}

/// A scratch app identifier and installed bundle; removes what the test left in the user's cache directory.
struct Scratch {
    identifier: String,
    dir: PathBuf,
}

impl Scratch {
    fn new(name: &str) -> Self {
        let identifier = format!("app.twinlex.test-{}-{name}", std::process::id());
        let dir = std::env::temp_dir().join(&identifier);
        std::fs::create_dir_all(dir.join("Test.app/Contents/MacOS")).unwrap();
        std::fs::write(dir.join("Test.app/Contents/MacOS/app"), "ban-cu").unwrap();
        Scratch { identifier, dir }
    }

    fn bundle(&self) -> PathBuf {
        self.dir.join("Test.app")
    }

    fn installed(&self) -> String {
        std::fs::read_to_string(self.bundle().join("Contents/MacOS/app")).unwrap()
    }
}

impl Drop for Scratch {
    fn drop(&mut self) {
        let run = Run::open(&self.identifier);
        if let Ok(cache) = run.app.path().app_cache_dir() {
            let _ = std::fs::remove_dir_all(cache);
        }
        let _ = std::fs::remove_dir_all(&self.dir);
    }
}

#[test]
fn a_package_downloaded_before_quitting_is_offered_without_downloading_again() {
    let (release, scratch) = (release_server(), Scratch::new("reopen"));
    tauri::async_runtime::block_on(async {
        let run = Run::open(&scratch.identifier);
        let rid = run.check(&release, &scratch.bundle()).await;
        assert!(!run.cached(rid).await, "nothing saved yet");
        run.download(rid).await.unwrap();
        assert!(run.cached(rid).await);
        drop(run);

        let reopened = Run::open(&scratch.identifier);
        let rid = reopened.check(&release, &scratch.bundle()).await;
        assert!(reopened.cached(rid).await);
        assert_eq!(release.downloads.load(Ordering::SeqCst), 1);

        // macOS installs from the saved file into the bundle it runs from; other systems install their own kind of package
        if cfg!(target_os = "macos") {
            install_update(reopened.webview.clone(), rid).await.unwrap();
            assert_eq!(scratch.installed(), "ban-moi");
            assert!(reopened.packages().is_empty(), "an installed package is removed");
        }
    });
}

#[test]
fn a_damaged_saved_package_is_removed_and_never_installed() {
    let (release, scratch) = (release_server(), Scratch::new("damaged"));
    tauri::async_runtime::block_on(async {
        let run = Run::open(&scratch.identifier);
        let rid = run.check(&release, &scratch.bundle()).await;
        let mut flipped = PACKAGE.to_vec();
        flipped[PACKAGE.len() / 2] ^= 1;
        for damaged in [PACKAGE[..PACKAGE.len() / 2].to_vec(), flipped, Vec::new()] {
            run.download(rid).await.unwrap();
            let file = run.packages().pop().unwrap();
            std::fs::write(&file, &damaged).unwrap();
            assert!(install_update(run.webview.clone(), rid).await.is_err());
            assert_eq!(scratch.installed(), "ban-cu");
            assert!(!run.cached(rid).await);
            assert!(!file.exists());
        }
        // the file is gone (the user or the system cleared the cache): installing fails, downloading again works
        assert!(install_update(run.webview.clone(), rid).await.is_err());
        run.download(rid).await.unwrap();
        assert!(run.cached(rid).await);
        clear_update_packages(run.app.handle().clone()).unwrap();
        clear_update_packages(run.app.handle().clone()).unwrap(); // nothing left is not an error
        assert!(!run.cached(rid).await);
    });
}

#[test]
fn a_failed_download_leaves_nothing_behind() {
    let (release, scratch) = (release_server(), Scratch::new("failed"));
    tauri::async_runtime::block_on(async {
        let run = Run::open(&scratch.identifier);
        for serve in [Serve::Cut, Serve::ServerError] {
            *release.serve.lock().unwrap() = serve;
            let rid = run.check(&release, &scratch.bundle()).await;
            assert!(run.download(rid).await.is_err());
            assert!(run.packages().is_empty());
        }
        // a manifest announcing another version than the signed one
        *release.serve.lock().unwrap() = Serve::Whole;
        *release.version.lock().unwrap() = "9.9.10";
        let rid = run.check(&release, &scratch.bundle()).await;
        assert!(run.download(rid).await.is_err());
        assert!(run.packages().is_empty());
    });
}

#[test]
fn a_saved_package_of_an_older_release_is_not_offered_for_a_newer_one() {
    let (release, scratch) = (release_server(), Scratch::new("newer"));
    tauri::async_runtime::block_on(async {
        let run = Run::open(&scratch.identifier);
        let rid = run.check(&release, &scratch.bundle()).await;
        run.download(rid).await.unwrap();
        *release.version.lock().unwrap() = "9.9.10";
        let rid = run.check(&release, &scratch.bundle()).await;
        assert!(!run.cached(rid).await);
        // even under the newer version's name the old bytes are refused: their signature says 9.9.9
        let saved = run.packages().pop().unwrap();
        std::fs::rename(&saved, saved.with_file_name("9.9.10.pkg")).unwrap();
        assert!(!run.cached(rid).await);
    });
}

#[test]
fn a_cache_directory_that_cannot_be_written_reports_an_error() {
    let (release, scratch) = (release_server(), Scratch::new("unwritable"));
    tauri::async_runtime::block_on(async {
        let run = Run::open(&scratch.identifier);
        let cache = run.app.path().app_cache_dir().unwrap();
        std::fs::create_dir_all(&cache).unwrap();
        std::fs::write(cache.join("update"), "a file where the directory belongs").unwrap();
        let rid = run.check(&release, &scratch.bundle()).await;
        let error = run.download(rid).await.unwrap_err();
        assert!(error.contains("Không lưu được gói cập nhật"), "{error}");
        assert!(!run.cached(rid).await);
    });
}
