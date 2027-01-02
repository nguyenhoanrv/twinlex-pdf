//! Downloads against a local HTTP server.

use std::collections::BTreeMap;
use std::fs;
use std::io::{Cursor, Write};
use std::path::{Path, PathBuf};
use std::process::Command;
use std::sync::LazyLock;
use std::time::{Duration, Instant};

use sha2::Digest;

use super::support::{FakeServer, Reply, Request};
use crate::cancel::{CancellationToken, Cancelled};
use crate::downloads::{
    DownloadError, EMBEDDING_MODEL, EnsureError, File, FolderLock, Hash, JAPANESE_FONTS, LAYOUT_MODEL, OCR_MODELS, Package, Source, TEMP_PREFIX, ensure,
};
use crate::embed_model::{E5, Embedder, Kind, MODEL_ID};

fn hex(bytes: impl AsRef<[u8]>) -> &'static str {
    bytes.as_ref().iter().map(|byte| format!("{byte:02x}")).collect::<String>().leak()
}

fn body(seed: u8, size: usize) -> Vec<u8> {
    (0..size).map(|i| (i % 251) as u8 ^ seed).collect()
}

static BODIES: LazyLock<BTreeMap<&str, Vec<u8>>> =
    LazyLock::new(|| [("a.onnx", body(1, 900_000)), ("b.onnx", body(2, 300_000))].into());
static FILES: LazyLock<[File; 2]> = LazyLock::new(|| {
    let (a, b) = (&BODIES["a.onnx"], &BODIES["b.onnx"]);
    [
        File { name: "a.onnx", size: a.len() as u64, hash: Hash::Sha256(hex(sha2::Sha256::digest(a))) },
        File { name: "b.onnx", size: b.len() as u64, hash: Hash::Sha3(hex(sha3::Sha3_256::digest(b))) },
    ]
});
const TOTAL: u64 = 1_200_000;
/// A user name with Vietnamese letters.
const FOLDER: &str = "Tài liệu của tôi/models";

fn good(request: &Request) -> Reply {
    let name = request.path.rsplit('/').next().unwrap();
    BODIES.get(name).map_or_else(|| Reply::new(404, ""), |body| Reply::new(200, body.clone()))
}

fn package(server: &FakeServer) -> Package {
    let mirror = |base: &str| Source::Mirror(FILES.iter().map(|file| &*server.url(&format!("{base}/{}", file.name)).leak()).collect::<Vec<_>>().leak());
    Package { what: "model thử", folder: FOLDER, files: &*FILES, sources: vec![mirror("/one"), mirror("/two")].leak() }
}

struct Home(tempfile::TempDir);

impl Home {
    fn new() -> Self {
        Self(tempfile::tempdir().unwrap())
    }

    fn folder(&self) -> PathBuf {
        self.0.path().join(FOLDER)
    }

    /// Returns the figures of the progress.
    async fn ensure(&self, package: &Package) -> Result<Vec<u64>, EnsureError> {
        let mut seen = Vec::new();
        let report = &mut |done, total| {
            assert_eq!(total, TOTAL);
            seen.push(done);
        };
        assert_eq!(ensure(package, self.0.path(), report, &CancellationToken::new()).await?, self.folder());
        assert!(seen.is_sorted());
        Ok(seen)
    }

    fn files(&self) -> BTreeMap<String, Vec<u8>> {
        let entries = fs::read_dir(self.folder()).unwrap().map(|entry| entry.unwrap());
        let named = entries.map(|entry| (entry.file_name().into_string().unwrap(), fs::read(entry.path()).unwrap_or_default()));
        named.filter(|(name, _)| name != ".lock").collect()
    }

    fn assert_complete(&self) {
        let files = self.files();
        assert!(files.keys().eq(BODIES.keys()) && files.values().eq(BODIES.values()), "{:?}", files.keys());
    }
}

#[tokio::test]
async fn files_are_downloaded_once_with_progress_that_never_goes_back() {
    let (server, home) = (FakeServer::start(good), Home::new());
    assert_eq!(home.ensure(&package(&server)).await.unwrap().last(), Some(&TOTAL));
    home.assert_complete();
    assert!(home.ensure(&package(&server)).await.unwrap().is_empty(), "nothing is left to download");
    assert_eq!(server.paths(), ["/one/a.onnx", "/one/b.onnx"]);
}

#[tokio::test]
async fn only_the_broken_file_is_downloaded_again() {
    let (server, home) = (FakeServer::start(good), Home::new());
    home.ensure(&package(&server)).await.unwrap();
    let mut broken = BODIES["b.onnx"].clone();
    broken[100] ^= 0xFF; // the size stays
    fs::write(home.folder().join("b.onnx"), broken).unwrap();
    ensure(&package(&server), home.0.path(), &mut |_, _| {}, &CancellationToken::new()).await.unwrap();
    home.assert_complete();
    assert_eq!(server.paths(), ["/one/a.onnx", "/one/b.onnx", "/one/b.onnx"]);
}

#[tokio::test]
async fn wrong_content_is_refused_and_the_second_address_used() {
    let long = [BODIES["a.onnx"].clone(), body(3, 400_000)].concat();
    for bad in [body(9, 900_000), BODIES["a.onnx"][..1000].to_vec(), long, Vec::new()] {
        let home = Home::new();
        let server = FakeServer::start(move |request| if request.path.starts_with("/one") { Reply::new(200, bad.clone()) } else { good(request) });
        home.ensure(&package(&server)).await.unwrap();
        home.assert_complete();
    }
}

/// As ModelScope does.
#[tokio::test]
async fn a_second_address_that_wants_to_know_the_client_is_used() {
    let server = FakeServer::start(|request| match request.path.split('/').nth(1) {
        Some("one") => Reply::new(404, ""),
        _ if request.agent.is_empty() => Reply::new(403, "denied by UA ACL"),
        _ => good(request),
    });
    let home = Home::new();
    home.ensure(&package(&server)).await.unwrap();
    home.assert_complete(); // with the right content, which is checked for every address
    assert!(server.requests().iter().all(|request| request.agent == "reqwest"), "the hosts do not learn which program asks");
}

#[tokio::test]
async fn a_busy_server_is_asked_again_and_a_cut_connection_is_an_error() {
    let busy = std::sync::atomic::AtomicBool::new(true);
    let server = FakeServer::start(move |request| {
        if busy.swap(false, std::sync::atomic::Ordering::SeqCst) { Reply::new(503, "busy") } else { good(request) }
    });
    let home = Home::new();
    home.ensure(&package(&server)).await.unwrap();
    home.assert_complete();
    assert_eq!(server.paths(), ["/one/a.onnx", "/one/a.onnx", "/one/b.onnx"]);

    let server = FakeServer::start(|request| {
        if request.path != "/one/a.onnx" {
            return good(request);
        }
        Reply { length: Some(900_000), ..Reply::new(200, &BODIES["a.onnx"][..500_000]) }
    });
    let home = Home::new();
    home.ensure(&package(&server)).await.unwrap();
    home.assert_complete();
}

#[tokio::test]
async fn when_no_address_answers_the_message_says_what_to_do_by_hand() {
    let (server, home) = (FakeServer::start(|_| Reply::new(503, "")), Home::new());
    let Err(EnsureError::Download(error)) = home.ensure(&package(&server)).await else { panic!("expected a download error") };
    let message = error.to_string();
    for part in [home.folder().to_str().unwrap(), "/one/a.onnx", "/one/b.onnx", "model thử (1 MB)", "503"] {
        assert!(message.contains(part), "{part}: {message}");
    }
    assert_eq!(DownloadError::CODE, "asset_download");
    assert!(home.files().is_empty());
}

#[tokio::test]
async fn cancelling_leaves_nothing_behind() {
    let (server, home) = (FakeServer::start(good), Home::new());
    let cancel = CancellationToken::new();
    let stopped = ensure(&package(&server), home.0.path(), &mut |_, _| cancel.cancel(), &cancel).await;
    assert!(matches!(stopped, Err(EnsureError::Cancelled(Cancelled))), "{stopped:?}");
    assert!(home.files().is_empty());
    home.ensure(&package(&server)).await.unwrap();
    home.assert_complete();
}

#[tokio::test]
async fn what_a_killed_process_left_is_removed() {
    let (server, home) = (FakeServer::start(good), Home::new());
    let stale = home.folder().join(format!("{TEMP_PREFIX}dead"));
    fs::create_dir_all(&stale).unwrap();
    fs::write(stale.join("tmpabc"), "x").unwrap();
    home.ensure(&package(&server)).await.unwrap();
    home.assert_complete();
}

#[tokio::test]
async fn files_come_out_of_an_archive() {
    let mut zip = zip::ZipWriter::new(Cursor::new(Vec::new()));
    let options = zip::write::SimpleFileOptions::default();
    for (name, content) in BODIES.iter() {
        zip.start_file(format!("lib/models/{name}"), options).unwrap();
        zip.write_all(content).unwrap();
    }
    let packed = zip.finish().unwrap().into_inner();
    let file = File { name: "lib.whl", size: packed.len() as u64, hash: Hash::Sha256(hex(sha2::Sha256::digest(&packed))) };
    let server = FakeServer::start(move |_| Reply::new(200, packed.clone()));
    let source = Source::Archive { file, url: server.url("/lib.whl").leak(), folder: "lib/models" };
    let home = Home::new();
    let package = Package { sources: vec![source].leak(), ..package(&server) };
    assert_eq!(home.ensure(&package).await.unwrap().last(), Some(&TOTAL));
    home.assert_complete();
    let wrong = Source::Archive { file, url: server.url("/lib.whl").leak(), folder: "elsewhere" };
    assert!(Home::new().ensure(&Package { sources: vec![wrong].leak(), ..package }).await.is_err());
}

#[cfg(unix)]
#[tokio::test]
async fn a_disk_that_cannot_be_written_is_not_a_network_problem() {
    use std::os::unix::fs::PermissionsExt;
    let (server, home) = (FakeServer::start(good), Home::new());
    fs::create_dir_all(home.folder()).unwrap();
    fs::set_permissions(home.folder(), fs::Permissions::from_mode(0o500)).unwrap();
    let refused = home.ensure(&package(&server)).await;
    fs::set_permissions(home.folder(), fs::Permissions::from_mode(0o700)).unwrap();
    let Err(EnsureError::Disk(error)) = refused else { panic!("expected an error of the disk") };
    assert_eq!(crate::file_errors::code_of(&error).as_deref(), Some("file_access"));
    assert!(server.requests().is_empty());
}

#[tokio::test]
async fn two_at_the_same_time_download_once() {
    let server = FakeServer::start(|request| Reply { delay: Duration::from_millis(300), ..good(request) });
    let (home, package) = (Home::new(), package(&server));
    let (first, second) = tokio::join!(home.ensure(&package), home.ensure(&package));
    assert!(first.is_ok() && second.is_ok());
    home.assert_complete();
    assert_eq!(server.paths(), ["/one/a.onnx", "/one/b.onnx"]);
}

/// A Python of the repository's environment, running `code` on the lock file.
fn python(code: &str, lock: &Path) -> Command {
    let mut command = Command::new("uv");
    let repository = Path::new(env!("CARGO_MANIFEST_DIR")).join("../..");
    command.args(["run", "--frozen", "--project"]).arg(repository).args(["--package", "twinlex", "python", "-c", code]).arg(lock);
    command
}

#[tokio::test]
async fn the_lock_is_the_one_of_the_python_core() {
    const HOLD: &str = "import sys, time\nfrom filelock import FileLock\nwith FileLock(sys.argv[1]):\n    print('held', flush=True)\n    time.sleep(2)\n";
    const TRY: &str = "import sys\nfrom filelock import FileLock, Timeout\ntry:\n    FileLock(sys.argv[1], timeout=0.2).acquire()\nexcept Timeout:\n    print('busy')\n";
    let folder = tempfile::tempdir().unwrap();
    let lock = folder.path().join(".lock");
    let cancel = CancellationToken::new();

    let mut holder = python(HOLD, &lock).stdout(std::process::Stdio::piped()).spawn().unwrap();
    std::io::Read::read_exact(holder.stdout.as_mut().unwrap(), &mut [0; 4]).unwrap();
    let started = Instant::now();
    let held = FolderLock::acquire(&lock, &cancel).await.unwrap();
    assert!(started.elapsed() > Duration::from_secs(1), "waited for Python: {:?}", started.elapsed());
    holder.wait().unwrap();

    assert_eq!(String::from_utf8(python(TRY, &lock).output().unwrap().stdout).unwrap().trim(), "busy", "Python waits for us");
    assert!(lock.is_file(), "Python, which deletes the file on Windows when it is done, must not take it from under us");
    cancel.cancel();
    assert!(matches!(FolderLock::acquire(&lock, &cancel).await, Err(EnsureError::Cancelled(_))), "waiting can be cancelled");
    drop(held);
    assert_eq!(python(TRY, &lock).output().unwrap().stdout, b"");
}

#[tokio::test]
async fn a_lock_file_that_cannot_be_written_is_an_error() {
    let folder = tempfile::tempdir().unwrap();
    let lock = folder.path().join(".lock");
    fs::write(&lock, "").unwrap();
    let writable = fs::metadata(&lock).unwrap().permissions();
    let mut read_only = writable.clone();
    read_only.set_readonly(true);
    fs::set_permissions(&lock, read_only).unwrap();
    let refused = tokio::time::timeout(Duration::from_secs(20), FolderLock::acquire(&lock, &CancellationToken::new())).await;
    fs::set_permissions(&lock, writable).unwrap();
    assert!(matches!(refused, Ok(Err(EnsureError::Disk(_)))), "it must not wait for ever");
}

/// Both engines must ask for the same bytes and put them into the same place.
#[test]
fn the_tables_are_those_of_the_python_core() {
    let repository = Path::new(env!("CARGO_MANIFEST_DIR")).join("../..");
    let python = fs::read_to_string(repository.join("packages/core/src/twinlex/downloads.py")).unwrap();
    let plain = python.replace('_', "");
    for package in [LAYOUT_MODEL, OCR_MODELS, JAPANESE_FONTS] {
        assert!(python.contains(package.what));
        let folder: Vec<&str> = package.folder.split('/').collect();
        match folder[..] {
            [".cache", "babeldoc", name] => assert!(python.contains(&format!("_babeldoc(\"{name}\")"))),
            _ => assert!(python.contains(&format!("\"{}\"", folder.join("\" / \"")))),
        }
        for source in package.sources {
            match source {
                Source::Mirror(urls) => {
                    assert_eq!(urls.len(), package.files.len());
                    for (url, file) in urls.iter().zip(package.files) {
                        assert!(url.ends_with(&format!("/{}", file.name)) && !url.contains("/main/") && !url.contains("/master/"), "{url}");
                        let base = url.rsplit_once('/').unwrap().0;
                        let base = base.trim_end_matches("/det").trim_end_matches("/rec");
                        assert!(python.contains(base), "{url}");
                    }
                }
                Source::Archive { file, url, .. } => assert!(python.contains(url) && plain.contains(&format!("{},", file.size))),
            }
        }
        assert!(package.sources.len() >= 2, "a second address");
        for file in package.files {
            let hash = match file.hash {
                Hash::Sha256(hash) => format!("sha256:{hash}"),
                Hash::Sha3(hash) => format!("sha3_256:{hash}"),
            };
            assert!(python.contains(&format!("\"{}\"", file.name)) && python.contains(&hash) && plain.contains(&format!("{},", file.size)));
        }
    }
    let Source::Archive { file: File { size, hash: Hash::Sha256(hash), .. }, url, .. } = OCR_MODELS.sources[0] else { panic!("an archive") };
    let locked = fs::read_to_string(repository.join("uv.lock")).unwrap();
    assert!(locked.contains(&format!("url = \"{url}\", hash = \"sha256:{hash}\", size = {size}")), "the wheel of uv.lock");
}

/// It has one address: the release of this project.
#[test]
fn the_embedding_model_is_that_of_the_python_core() {
    let python = fs::read_to_string(Path::new(env!("CARGO_MANIFEST_DIR")).join("../core/src/twinlex/embed_model.py")).unwrap();
    let (root, tag) = EMBEDDING_MODEL.folder.rsplit_once('/').unwrap();
    assert!(python.contains(&format!("\"~/{root}\"")) && python.contains(&format!("RELEASE_TAG = \"{tag}\"")));
    assert!(python.contains(EMBEDDING_MODEL.what) && python.contains(&format!("MODEL_ID = \"{MODEL_ID}\"")));
    let [Source::Mirror(urls)] = EMBEDDING_MODEL.sources else { panic!("one address") };
    assert_eq!(urls.len(), EMBEDDING_MODEL.files.len());
    for (url, File { name, size, hash }) in urls.iter().zip(EMBEDDING_MODEL.files) {
        assert_eq!(*url, format!("https://github.com/nguyenhoanrv/twinlex-pdf/releases/download/{tag}/{name}"));
        let Hash::Sha256(hash) = hash else { panic!("SHA-256") };
        assert!(python.replace('_', "").contains(&format!("File(\"{name}\", {size}, \"sha256:{hash}\")")), "{name}");
    }
}

/// A passage about each of five subjects, and a question about the one of the same place.
const PASSAGES: [&str; 5] = [
    "The rate limiter uses a token bucket: every request takes a token, and a full bucket allows a short burst.",
    "Gradient descent follows the direction of steepest descent and converges slowly in narrow valleys.",
    "レート制限とは別に、翻訳では用語集を使って訳語を統一する。",
    "The kidneys filter the blood and keep the balance of water and salts in the body.",
    "Simulated annealing accepts a worse point with a probability that falls with the temperature.",
];
const QUESTIONS: [&str; 5] = [
    "how does rate limiting work",
    "vì sao gradient descent chậm trong thung lũng hẹp?",
    "訳語を統一するにはどうすればよいか",
    "cơ quan nào lọc máu?",
    "when does simulated annealing take a step that is worse",
];

fn cosine(a: &[f32], b: &[f32]) -> f32 {
    a.iter().zip(b).map(|(a, b)| a * b).sum() // both have length 1
}

/// ONNX Runtime multiplies the numbers of the quantised model with other code on other processors: on an Apple M4 (SME2) it rounds them row by
/// row, elsewhere all with one scale. The vectors then differ by a cosine of up to 0.005. The recorded ones are of the second kind. With 43
/// questions about a real book both kinds found the right page equally often (36 and 35 of 36), also in an index of the other kind, but not
/// always with the same eight passages in the same order. So this asks for what a user needs: a question finds its passage, also in the index
/// of a library that came from another computer.
#[test]
#[ignore = "needs the embedding model in the user's cache"]
fn the_real_model_finds_the_passage_also_in_an_index_of_another_computer() {
    let model = E5::open(&crate::downloads::home().unwrap().join(EMBEDDING_MODEL.folder)).unwrap();
    let mut here = model.embed(&PASSAGES, Kind::Passage).unwrap();
    here.extend(model.embed(&QUESTIONS, Kind::Query).unwrap());
    let there: Vec<Vec<f32>> = serde_json::from_str(include_str!("fixtures/e5-vectors.json")).unwrap();
    let same: Vec<f32> = here.iter().zip(&there).map(|(here, there)| cosine(here, there)).collect();
    assert!(same.len() == here.len() && same.iter().all(|same| *same > 0.99), "{same:?}");
    for (questions, index) in [(&here, &here), (&here, &there), (&there, &here)] {
        for (at, question) in questions[PASSAGES.len()..].iter().enumerate() {
            let scores: Vec<f32> = index[..PASSAGES.len()].iter().map(|passage| cosine(question, passage)).collect();
            let best = (0..scores.len()).max_by(|a, b| scores[*a].total_cmp(&scores[*b]));
            assert_eq!(best, Some(at), "{}: {scores:?}", QUESTIONS[at]);
        }
    }
}
