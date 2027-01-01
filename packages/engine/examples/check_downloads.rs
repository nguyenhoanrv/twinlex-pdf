//! Asks every address of the files the engine downloads whether it still serves them: others host most of these files.
//!
//! ```text
//! cargo run --example check_downloads             # sizes only, a few seconds
//! cargo run --example check_downloads -- --full   # downloads each package from each address and checks it (about 600 MB)
//! ```
//!
//! Ends with 1 when an address fails.

use std::error::Error;
use std::process::ExitCode;
use std::time::Duration;

use reqwest::Client;
use reqwest::header::{ACCEPT_ENCODING, CONTENT_LENGTH, CONTENT_RANGE, RANGE};
use twinlex_engine::cancel::CancellationToken;
use twinlex_engine::downloads::{EMBEDDING_MODEL, JAPANESE_FONTS, LAYOUT_MODEL, OCR_MODELS, Package, Source, USER_AGENT, ensure};

const PACKAGES: [Package; 4] = [LAYOUT_MODEL, OCR_MODELS, JAPANESE_FONTS, EMBEDDING_MODEL];
const PAUSES: [Duration; 2] = [Duration::from_secs(5), Duration::from_secs(10)];

/// The size of the file, asked for with its first byte: some hosts answer HEAD without a length.
async fn served_size(client: &Client, url: &str) -> Result<u64, Box<dyn Error>> {
    let request = client.get(url).header(RANGE, "bytes=0-0").header(ACCEPT_ENCODING, "identity");
    let answer = request.send().await?.error_for_status()?;
    let header = |name| answer.headers().get(name).and_then(|value| value.to_str().ok());
    let whole = header(CONTENT_RANGE).and_then(|range| range.rsplit('/').next()).or_else(|| header(CONTENT_LENGTH));
    Ok(whole.ok_or("the answer has no length")?.parse()?)
}

async fn check(client: &Client, url: &str, size: u64) -> Result<(), Box<dyn Error>> {
    let mut found = served_size(client, url).await;
    for pause in PAUSES {
        if found.is_ok() {
            break;
        }
        tokio::time::sleep(pause).await;
        found = served_size(client, url).await;
    }
    let found = found?;
    if found == size { Ok(()) } else { Err(format!("size {found}, expected {size}").into()) }
}

/// Every address of `source`, with the size of what it should serve.
fn addresses(package: &Package, source: &Source) -> Vec<(&'static str, u64)> {
    match source {
        Source::Archive { file, url, .. } => vec![(*url, file.size)],
        Source::Mirror(urls) => urls.iter().copied().zip(package.files.iter().map(|file| file.size)).collect(),
    }
}

/// Gets the package from one of its sources only, as the engine does, which checks every file.
async fn download(package: &Package, source: usize) -> Result<(), Box<dyn Error>> {
    let home = tempfile::tempdir()?;
    let alone = Package { sources: &package.sources[source..=source], ..*package };
    ensure(&alone, home.path(), &mut |_, _| {}, &CancellationToken::new()).await?;
    Ok(())
}

#[tokio::main(flavor = "current_thread")]
async fn main() -> Result<ExitCode, Box<dyn Error>> {
    let is_full = std::env::args().any(|arg| arg == "--full");
    let client = Client::builder().user_agent(USER_AGENT).timeout(Duration::from_secs(30)).build()?;
    let mut has_failed = false;
    let mut report = |what: &str, done: Result<(), Box<dyn Error>>| match done {
        Ok(()) => println!("ok   {what}"),
        Err(why) => {
            has_failed = true;
            println!("FAIL {what}: {why}");
        }
    };
    for package in &PACKAGES {
        for (index, source) in package.sources.iter().enumerate() {
            for (url, size) in addresses(package, source) {
                report(url, check(&client, url, size).await);
            }
            if is_full {
                report(&format!("{} from source {}", package.what, index + 1), download(package, index).await);
            }
        }
    }
    Ok(if has_failed { ExitCode::FAILURE } else { ExitCode::SUCCESS })
}
