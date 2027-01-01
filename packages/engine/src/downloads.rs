//! Files the engine downloads the first time they are needed: the layout model, the OCR models, the Japanese fonts, and the model of the
//! search in a book.
//!
//! Every file is pinned, most of them because this project does not host them: its size and hash are written here, the addresses name a
//! fixed revision, and a file that does not match is thrown away. A second address is tried when the first one fails. Each package can also be put
//! into its folder by hand; the error message says which files, from where and where to. A broken transfer starts that file again.
//!
//! The Python core (`downloads.py`) has the same table, folders and locks: what one of the two downloaded, the other finds, and both never
//! download the same file at once. A test compares the tables. BabelDOC and RapidOCR look for these files in the same folders too.

use std::fs::{self, File as Disk};
use std::io::{self, Write};
use std::path::{Path, PathBuf};
use std::time::{Duration, Instant};

use reqwest::Client;
use sha2::Digest;
use tokio::time::sleep;

use crate::cancel::{CancellationToken, Cancelled};
use crate::llm::causes;

const TIMEOUT: Duration = Duration::from_secs(30);
/// The pauses before trying an address again.
const PAUSES: [Duration; 2] =
    if cfg!(test) { [Duration::from_millis(1); 2] } else { [Duration::from_secs(1), Duration::from_secs(2)] };
/// ModelScope refuses requests without this header. It names the HTTP library and not this program: the hosts need not know who asks.
pub const USER_AGENT: &str = "reqwest";
const LOCK_POLL: Duration = Duration::from_millis(50);
pub(crate) const TEMP_PREFIX: &str = ".download-";
const MB: f64 = 1_000_000.0;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Hash {
    Sha256(&'static str),
    Sha3(&'static str),
}

#[derive(Clone, Copy, Debug)]
pub struct File {
    pub name: &'static str,
    pub size: u64,
    /// With the algorithm of the library that reads the file.
    pub hash: Hash,
}

#[derive(Clone, Copy, Debug)]
pub enum Source {
    /// One address per file, in the order of the package's files.
    Mirror(&'static [&'static str]),
    /// A zip file (a wheel) that holds the files in `folder`.
    Archive { file: File, url: &'static str, folder: &'static str },
}

#[derive(Clone, Copy, Debug)]
pub struct Package {
    /// Named to the user.
    pub what: &'static str,
    /// Below the user's home; BabelDOC's own place cannot be changed.
    pub folder: &'static str,
    pub files: &'static [File],
    pub sources: &'static [Source],
}

pub const LAYOUT_MODEL: Package = Package {
    what: "phần nhận diện bố cục",
    folder: ".cache/babeldoc/models",
    files: &[File {
        name: "doclayout_yolo_docstructbench_imgsz1024.onnx",
        size: 75_324_598,
        hash: Hash::Sha3("60be061226930524958b5465c8c04af3d7c03bcb0beb66454f5da9f792e3cf2a"),
    }],
    sources: &[
        Source::Mirror(&["https://huggingface.co/wybxc/DocLayout-YOLO-DocStructBench-onnx/resolve/ee7c3d744e5c47c58e267044ac825f95abe69653/doclayout_yolo_docstructbench_imgsz1024.onnx"]),
        Source::Mirror(&["https://www.modelscope.cn/models/AI-ModelScope/DocLayout-YOLO-DocStructBench-onnx/resolve/6e1e0e0740d37cebdf76fee93e473119a2f1ac7e/doclayout_yolo_docstructbench_imgsz1024.onnx"]),
    ],
};

/// The files of the same name in PaddlePaddle's repositories on Hugging Face are different files.
pub const OCR_MODELS: Package = Package {
    what: "phần đọc chữ trong ảnh",
    folder: ".cache/twinlex/rapidocr",
    files: &[
        File {
            name: "PP-OCRv6_det_small.onnx",
            size: 9_929_594,
            hash: Hash::Sha256("090f04abcd9d9a7498bc4ebf677e4cb9bdce1fe4197ddb7e529f1ef44e1ff94f"),
        },
        File {
            name: "PP-OCRv6_rec_small.onnx",
            size: 21_234_383,
            hash: Hash::Sha256("6f327246b50388f3c176ae304bd95767ea6dc0c9ae92153ef8cbe210b3c14884"),
        },
    ],
    sources: &[
        // The wheel of the version the Python core uses, which ships both files (address and hash as in uv.lock).
        Source::Archive {
            file: File {
                name: "rapidocr-3.10.0-py3-none-any.whl",
                size: 27_288_134,
                hash: Hash::Sha256("2fc34e26cd0f48514804a94f8832283039c7334076bff60768b1fed9ad068050"),
            },
            url: "https://files.pythonhosted.org/packages/59/07/203065283bba0c5e9c10af3602dc25ab3e59ee54dc2d1d22c8faeabf5ed8/rapidocr-3.10.0-py3-none-any.whl",
            folder: "rapidocr/models",
        },
        Source::Mirror(&[
            "https://www.modelscope.cn/models/RapidAI/RapidOCR/resolve/v3.10.0/onnx/PP-OCRv6/det/PP-OCRv6_det_small.onnx",
            "https://www.modelscope.cn/models/RapidAI/RapidOCR/resolve/v3.10.0/onnx/PP-OCRv6/rec/PP-OCRv6_rec_small.onnx",
        ]),
    ],
};

pub const JAPANESE_FONTS: Package = Package {
    what: "font tiếng Nhật",
    folder: ".cache/babeldoc/fonts",
    files: &[
        File {
            name: "SourceHanSansJP-Regular.ttf",
            size: 5_723_960,
            hash: Hash::Sha3("722cfbdcc0fd83fe07a3d1b10e9e64343c924a351d02cfe8dbb6ec4c6bc38230"),
        },
        File {
            name: "SourceHanSansJP-Bold.ttf",
            size: 5_603_068,
            hash: Hash::Sha3("fb05bd84d62e8064117ee357ab6a4481e1cde931e8e984c0553c8c4b09dc3938"),
        },
        File {
            name: "GoNotoKurrent-Bold.ttf",
            size: 15_303_772,
            hash: Hash::Sha3("000b37f592477945b27b7702dcad39f73e23e140e66ddff9847eb34f32389566"),
        },
    ],
    sources: &[
        Source::Mirror(&[
            "https://raw.githubusercontent.com/funstory-ai/BabelDOC-Assets/1eeeec2a63b05fe6fe7a1f45f0955a8fa98793c4/fonts/SourceHanSansJP-Regular.ttf",
            "https://raw.githubusercontent.com/funstory-ai/BabelDOC-Assets/1eeeec2a63b05fe6fe7a1f45f0955a8fa98793c4/fonts/SourceHanSansJP-Bold.ttf",
            "https://raw.githubusercontent.com/funstory-ai/BabelDOC-Assets/1eeeec2a63b05fe6fe7a1f45f0955a8fa98793c4/fonts/GoNotoKurrent-Bold.ttf",
        ]),
        Source::Mirror(&[
            "https://huggingface.co/datasets/awwaawwa/BabelDOC-Assets/resolve/5f1a97ad776b502f1d967bfd9cc88860761e34fd/fonts/SourceHanSansJP-Regular.ttf",
            "https://huggingface.co/datasets/awwaawwa/BabelDOC-Assets/resolve/5f1a97ad776b502f1d967bfd9cc88860761e34fd/fonts/SourceHanSansJP-Bold.ttf",
            "https://huggingface.co/datasets/awwaawwa/BabelDOC-Assets/resolve/5f1a97ad776b502f1d967bfd9cc88860761e34fd/fonts/GoNotoKurrent-Bold.ttf",
        ]),
    ],
};

/// multilingual-e5-small (MIT), quantised to int8 by tools/eval/quantize-embedding-model.py and hosted by this project, so there is one
/// address. A change of the files changes the vectors: then `embed_model::MODEL_ID` has to change too.
pub const EMBEDDING_MODEL: Package = Package {
    what: "model tìm kiếm",
    folder: ".cache/twinlex/embed/models-e5-small-v1",
    files: &[
        File {
            name: "model-int8.onnx",
            size: 118_101_091,
            hash: Hash::Sha256("8da4c9ba0ad59f58e8566839425d7fd6339d31414d0ce5cba2d7d0afb75dd8b6"),
        },
        File {
            name: "tokenizer.json",
            size: 17_082_730,
            hash: Hash::Sha256("0b44a9d7b51c3c62626640cda0e2c2f70fdacdc25bbbd68038369d14ebdf4c39"),
        },
    ],
    sources: &[Source::Mirror(&[
        "https://github.com/nguyenhoanrv/twinlex-pdf/releases/download/models-e5-small-v1/model-int8.onnx",
        "https://github.com/nguyenhoanrv/twinlex-pdf/releases/download/models-e5-small-v1/tokenizer.json",
    ])],
};

/// The files cannot be had from any address; the message is meant for the user.
#[derive(Clone, Debug, PartialEq, thiserror::Error)]
#[error("{0}")]
pub struct DownloadError(pub String);

impl DownloadError {
    pub const CODE: &'static str = "asset_download";
}

#[derive(Debug, thiserror::Error)]
pub enum EnsureError {
    #[error(transparent)]
    Download(#[from] DownloadError),
    #[error(transparent)]
    Cancelled(#[from] Cancelled),
    /// A problem of the disk, not of the network.
    #[error(transparent)]
    Disk(#[from] io::Error),
}

/// Why one address did not give a file.
enum Refusal {
    Stop(EnsureError),
    Network(String),
    TooLarge,
    WrongContent,
}

impl<E: Into<EnsureError>> From<E> for Refusal {
    fn from(error: E) -> Self {
        Self::Stop(error.into())
    }
}

/// Where the user's downloads go.
pub fn home() -> io::Result<PathBuf> {
    std::env::home_dir().ok_or_else(|| io::Error::new(io::ErrorKind::NotFound, "không tìm thấy thư mục nhà của người dùng"))
}

fn digest<D: Digest + io::Write>(path: &Path) -> io::Result<String> {
    let mut hasher = D::new();
    io::copy(&mut Disk::open(path)?, &mut hasher)?;
    Ok(hasher.finalize().iter().map(|byte| format!("{byte:02x}")).collect())
}

/// Whether the file is there, with the right content.
fn is_valid(path: &Path, file: &File) -> bool {
    fs::metadata(path).is_ok_and(|found| found.len() == file.size)
        && match file.hash {
            Hash::Sha256(hash) => digest::<sha2::Sha256>(path).is_ok_and(|found| found == hash),
            Hash::Sha3(hash) => digest::<sha3::Sha3_256>(path).is_ok_and(|found| found == hash),
        }
}

/// The megabytes still to download before `package` is complete below `home`; `None` when it is.
pub async fn megabytes_missing(package: &Package, home: &Path) -> io::Result<Option<u64>> {
    let wanted = missing(package, &home.join(package.folder)).await?;
    Ok((!wanted.is_empty()).then(|| megabytes(package, &wanted)))
}

fn megabytes(package: &Package, wanted: &[usize]) -> u64 {
    (wanted.iter().map(|i| package.files[*i].size).sum::<u64>() as f64 / MB).round() as u64
}

/// The places in `package.files` of what is not in the folder, or is there with the wrong content.
async fn missing(package: &Package, folder: &Path) -> io::Result<Vec<usize>> {
    let (files, folder) = (package.files, folder.to_owned());
    let wanted = move || (0..files.len()).filter(|i| !is_valid(&folder.join(files[*i].name), &files[*i])).collect();
    Ok(tokio::task::spawn_blocking(wanted).await?) // reading 75 MB takes a moment
}

/// Opens the lock file; nothing when it has to be tried again.
#[cfg(unix)]
fn open_lock(path: &Path, _waited: Duration) -> io::Result<Option<Disk>> {
    Disk::options().read(true).write(true).create(true).truncate(false).open(path).map(Some)
}

/// Opens the lock file; nothing when it has to be tried again, because another process is deleting it.
///
/// Without FILE_SHARE_DELETE, which Rust gives by default: `filelock` deletes the file when it has given the lock back. Under a process that
/// waits for the lock, or has just got it, that would leave a file no other process can open.
#[cfg(windows)]
fn open_lock(path: &Path, waited: Duration) -> io::Result<Option<Disk>> {
    use std::os::windows::fs::OpenOptionsExt;
    use windows_sys::Win32::Foundation::{ERROR_ACCESS_DENIED, ERROR_SHARING_VIOLATION};
    use windows_sys::Win32::Storage::FileSystem::{FILE_SHARE_READ, FILE_SHARE_WRITE};
    /// A file that is being deleted is refused like one without permission; only a refusal that lasts is the latter.
    const GRACE: Duration = Duration::from_secs(1);
    let mut options = Disk::options();
    options.read(true).write(true).create(true).truncate(false).share_mode(FILE_SHARE_READ | FILE_SHARE_WRITE);
    match options.open(path) {
        Err(e) if e.raw_os_error() == Some(ERROR_SHARING_VIOLATION as i32) => Ok(None),
        Err(e) if e.raw_os_error() == Some(ERROR_ACCESS_DENIED as i32) && waited < GRACE => Ok(None),
        opened => opened.map(Some),
    }
}

/// A lock between processes, on the file the Python core's `filelock` locks: `flock` on Unix, `LockFileEx` on Windows. The engine leaves the
/// file there, because removing a locked file would split the waiting processes.
pub struct FolderLock(#[allow(dead_code, reason = "closing the file gives the lock back")] Disk);

impl FolderLock {
    pub async fn acquire(path: &Path, cancel: &CancellationToken) -> Result<Self, EnsureError> {
        let started = Instant::now();
        let mut opened = None;
        loop {
            if opened.is_none() {
                opened = open_lock(path, started.elapsed())?;
            }
            if let Some(file) = opened.take() {
                match file.try_lock() {
                    Ok(()) => return Ok(Self(file)),
                    Err(fs::TryLockError::WouldBlock) => opened = Some(file),
                    Err(fs::TryLockError::Error(e)) => return Err(e.into()),
                }
            }
            tokio::select! {
                () = cancel.cancelled() => return Err(Cancelled.into()),
                () = sleep(LOCK_POLL) => {}
            }
        }
    }
}

/// One progress figure over several files, which never goes back.
struct Meter<'a> {
    report: &'a mut (dyn FnMut(u64, u64) + Send),
    total: u64,
    /// Bytes of the files that are done.
    done: u64,
    highest: u64,
}

impl Meter<'_> {
    /// `got` of `size` bytes of a transfer that counts for `share` bytes are there.
    fn update(&mut self, got: u64, size: u64, share: u64) {
        let now = self.done + (share as f64 * (got as f64 / size as f64).min(1.0)).round() as u64;
        if now >= self.highest {
            self.highest = now;
            (self.report)(now, self.total);
        }
    }
}

struct Transfer<'a, 'b> {
    http: &'a Client,
    meter: &'a mut Meter<'b>,
    cancel: &'a CancellationToken,
}

impl Transfer<'_, '_> {
    async fn attempt(&mut self, url: &str, file: &File, share: u64, to: &Path) -> Result<(), Refusal> {
        let network = |e: reqwest::Error| Refusal::Network(causes(&e.without_url()));
        let mut response = self.http.get(url).send().await.and_then(reqwest::Response::error_for_status).map_err(network)?;
        let mut out = Disk::create(to)?;
        let mut got = 0;
        while let Some(bytes) = response.chunk().await.map_err(network)? {
            got += bytes.len() as u64;
            if got > file.size {
                return Err(Refusal::TooLarge);
            }
            out.write_all(&bytes)?;
            self.meter.update(got, file.size, share);
        }
        drop(out);
        if is_valid(to, file) { Ok(()) } else { Err(Refusal::WrongContent) }
    }

    /// Downloads one file; tries again after a pause unless it is not worth it.
    async fn fetch(&mut self, url: &str, file: &File, share: u64, to: &Path) -> Result<(), Refusal> {
        let mut pauses = PAUSES.iter();
        loop {
            let cancel = self.cancel;
            let refusal = tokio::select! {
                biased;
                () = cancel.cancelled() => return Err(Cancelled.into()),
                done = self.attempt(url, file, share, to) => match done {
                    Ok(()) => return Ok(()),
                    Err(refusal) => refusal,
                },
            };
            match (refusal, pauses.next()) {
                (Refusal::Network(_) | Refusal::WrongContent, Some(pause)) => tokio::select! {
                    () = cancel.cancelled() => return Err(Cancelled.into()),
                    () = sleep(*pause) => {}
                },
                (refusal, _) => return Err(refusal),
            }
        }
    }

    /// Puts the `wanted` files into `temp`, checked.
    async fn take_from(&mut self, source: &Source, files: &[File], wanted: &[usize], temp: &Path) -> Result<(), Refusal> {
        match source {
            Source::Mirror(urls) => {
                for i in wanted {
                    let file = &files[*i];
                    self.fetch(urls[*i], file, file.size, &temp.join(file.name)).await?;
                    self.meter.done += file.size;
                }
            }
            Source::Archive { file: archive, url, folder } => {
                let packed = temp.join("archive.zip");
                self.fetch(url, archive, self.meter.total, &packed).await?;
                let mut zip = zip::ZipArchive::new(Disk::open(packed)?).map_err(|_| Refusal::WrongContent)?;
                for file in wanted.iter().map(|i| &files[*i]) {
                    let mut member = zip.by_name(&format!("{folder}/{}", file.name)).map_err(|_| Refusal::WrongContent)?;
                    let unpacked = temp.join(file.name);
                    io::copy(&mut member, &mut Disk::create(&unpacked)?)?;
                    if !is_valid(&unpacked, file) {
                        return Err(Refusal::WrongContent);
                    }
                }
            }
        }
        Ok(())
    }
}

fn host(source: &Source) -> String {
    let url = match source {
        Source::Mirror(urls) => urls[0],
        Source::Archive { url, .. } => url,
    };
    url.split('/').nth(2).unwrap_or(url).to_owned()
}

fn failure(package: &Package, wanted: &[usize], folder: &Path, reasons: &[String]) -> DownloadError {
    let megabytes = megabytes(package, wanted);
    let mut message =
        format!("chưa tải được {} ({megabytes} MB): {}. Kiểm tra mạng rồi thử lại", package.what, reasons.join("; "));
    let mirrors = package.sources.iter().find_map(|source| if let Source::Mirror(urls) = source { Some(urls) } else { None });
    if let Some(urls) = mirrors {
        message += &format!(", hoặc tải tay các file sau rồi đặt vào {}:", folder.display());
        wanted.iter().for_each(|i| message += &format!("\n  {}", urls[*i]));
    }
    DownloadError(message)
}

/// The folder of `package` below `home`, with every file in it and checked; downloads the missing or broken ones first.
///
/// `report` is called only when something is downloaded, with the bytes there are and the bytes to have. Whatever happens, no partial file
/// is left behind.
pub async fn ensure(
    package: &Package,
    home: &Path,
    report: &mut (dyn FnMut(u64, u64) + Send),
    cancel: &CancellationToken,
) -> Result<PathBuf, EnsureError> {
    let folder = home.join(package.folder);
    if missing(package, &folder).await?.is_empty() {
        return Ok(folder);
    }
    fs::create_dir_all(&folder)?;
    let _lock = FolderLock::acquire(&folder.join(".lock"), cancel).await?;
    for entry in fs::read_dir(&folder)?.flatten() {
        // Left by a process killed midway; the lock means nobody is using it now.
        if entry.file_name().to_string_lossy().starts_with(TEMP_PREFIX) {
            let _ = fs::remove_dir_all(entry.path());
        }
    }
    let wanted = missing(package, &folder).await?; // another process may have downloaded them meanwhile
    if wanted.is_empty() {
        return Ok(folder);
    }
    let http = Client::builder().user_agent(USER_AGENT).connect_timeout(TIMEOUT).read_timeout(TIMEOUT);
    let http = http.build().map_err(|e| DownloadError(causes(&e)))?;
    let total = wanted.iter().map(|i| package.files[*i].size).sum();
    let mut meter = Meter { report, total, done: 0, highest: 0 };
    let mut reasons = Vec::new();
    for source in package.sources {
        let temp = tempfile::Builder::new().prefix(TEMP_PREFIX).tempdir_in(&folder)?;
        meter.done = 0;
        let mut transfer = Transfer { http: &http, meter: &mut meter, cancel };
        let reason = match transfer.take_from(source, package.files, &wanted, temp.path()).await {
            Ok(()) => {
                for file in wanted.iter().map(|i| &package.files[*i]) {
                    fs::rename(temp.path().join(file.name), folder.join(file.name))?;
                }
                return Ok(folder);
            }
            Err(Refusal::Stop(error)) => return Err(error),
            Err(Refusal::Network(reason)) => reason,
            Err(Refusal::TooLarge) => "file lớn hơn kích thước đã ghi trong lõi".to_owned(),
            Err(Refusal::WrongContent) => "file tải về không khớp mã kiểm tra đã ghi trong lõi".to_owned(),
        };
        reasons.push(format!("{}: {reason}", host(source)));
    }
    Err(failure(package, &wanted, &folder, &reasons).into())
}
