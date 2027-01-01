//! The packages of new versions: finding out about one, downloading it, and making sure that it is what the publisher signed.
//!
//! The list of packages is the one the versions up to 0.4 read as well, so its shape and the names of its targets must stay.

use std::path::{Path, PathBuf};

use base64::Engine as _;
use base64::prelude::BASE64_STANDARD;
use minisign_verify::{PublicKey, Signature};
use reqwest::Client;
use semver::Version;
use serde_json::Value;

/// Where the packages are announced, and the key that signs them.
#[derive(Clone, Debug)]
pub struct Source {
    pub list: String,
    pub key: String,
    /// The package of this system in the list.
    pub target: &'static str,
    /// Downloaded packages are kept here.
    pub dir: PathBuf,
    /// Only for a server on this machine, in tests.
    pub allow_http: bool,
}

pub const LIST: &str = "https://github.com/nguyenhoanrv/twinlex-pdf/releases/latest/download/latest.json";
pub const KEY: &str = "dW50cnVzdGVkIGNvbW1lbnQ6IG1pbmlzaWduIHB1YmxpYyBrZXk6IDY3Q0E4RjQzMDAzNENGRkQKUldUOXp6UUFRNC9LWjlmNmhSY2E2S2NCdk03b1hOQlhUamFrbTllMU85OTFhVmFjVjljQmo5ckIK";

#[derive(Clone, Debug, PartialEq)]
pub struct Release {
    pub version: Version,
    pub notes: Option<String>,
    /// ISO 8601.
    pub date: Option<String>,
    pub size: Option<u64>,
    url: String,
    signature: String,
}

/// What the list says about a target. `None` when nothing is newer than `current`.
pub fn newer(list: &Value, target: &str, current: &Version) -> Result<Option<Release>, String> {
    let text = |value: &Value| value.as_str().map(str::to_owned);
    let version = list["version"].as_str().ok_or("the list names no version")?;
    let version = Version::parse(version.trim_start_matches('v')).map_err(|error| format!("version {version}: {error}"))?;
    if version <= *current {
        return Ok(None);
    }
    let package = &list["platforms"][target];
    let (Some(url), Some(signature)) = (text(&package["url"]), text(&package["signature"])) else {
        return Err(format!("{NO_PACKAGE} {target}"));
    };
    let notes = text(&list["notes"]).filter(|notes| !notes.trim().is_empty());
    Ok(Some(Release { version, notes, date: text(&list["pub_date"]), size: package["size"].as_u64().filter(|size| *size > 0), url, signature }))
}

/// How the error starts when a new version has nothing for this kind of install.
pub const NO_PACKAGE: &str = "no package for";

/// The signature must be of the publisher, of these bytes, and made for this version: an older package with its own good signature is refused.
pub fn verify(bytes: &[u8], signature: &str, version: &Version, key: &str) -> Result<(), String> {
    let text = |encoded: &str| {
        let bytes = BASE64_STANDARD.decode(encoded.trim()).map_err(|error| format!("signature: {error}"))?;
        String::from_utf8(bytes).map_err(|error| format!("signature: {error}"))
    };
    let key = PublicKey::decode(&text(key)?).map_err(|error| format!("public key: {error}"))?;
    let signature = Signature::decode(&text(signature)?).map_err(|error| format!("signature: {error}"))?;
    key.verify(bytes, &signature, false).map_err(|error| format!("signature: {error}"))?;
    let signed = signature.trusted_comment().split('\t').find_map(|field| field.strip_prefix("version:"));
    match signed.map(|signed| Version::parse(signed.trim_start_matches('v'))) {
        Some(Ok(signed)) if signed == *version => Ok(()),
        Some(_) => Err("signature: the package was signed for another version".into()),
        None => Err("signature: no signed version".into()),
    }
}

impl Source {
    fn client(&self) -> Result<Client, String> {
        let client = Client::builder().user_agent("Twinlex-PDF").https_only(!self.allow_http).connect_timeout(std::time::Duration::from_secs(20));
        // A connection that stops giving anything; a slow one may take as long as it needs.
        client.read_timeout(std::time::Duration::from_secs(60)).build().map_err(|error| describe(&error))
    }

    pub async fn look(&self, current: &Version) -> Result<Option<Release>, String> {
        let asked = self.client()?.get(&self.list).send().await.and_then(|answer| answer.error_for_status());
        let list = asked.map_err(|error| describe(&error))?.json().await.map_err(|error| describe(&error))?;
        newer(&list, self.target, current)
    }

    pub fn path(&self, version: &Version) -> PathBuf {
        self.dir.join(format!("{version}.pkg"))
    }

    /// The package that was downloaded, when it still is what was signed. Anything else is removed.
    pub fn kept(&self, release: &Release) -> Option<Vec<u8>> {
        let path = self.path(&release.version);
        let bytes = std::fs::read(&path).ok()?;
        if let Err(why) = verify(&bytes, &release.signature, &release.version, &self.key) {
            eprintln!("removes a package that was downloaded before: {why}");
            let _ = std::fs::remove_file(path);
            return None;
        }
        Some(bytes)
    }

    /// Downloads and keeps a package. `told` hears how much came, and how much there is.
    pub async fn download(&self, release: &Release, mut told: impl FnMut(u64, Option<u64>)) -> Result<(), String> {
        let asked = self.client()?.get(&release.url).send().await.and_then(|answer| answer.error_for_status());
        let mut answer = asked.map_err(|error| describe(&error))?;
        let total = answer.content_length().or(release.size);
        let mut bytes = Vec::with_capacity(usize::try_from(release.size.unwrap_or_default()).unwrap_or_default().min(512 << 20));
        told(0, total);
        while let Some(chunk) = answer.chunk().await.map_err(|error| describe(&error))? {
            bytes.extend_from_slice(&chunk);
            told(bytes.len() as u64, total);
        }
        let (source, release) = (self.clone(), release.clone());
        // Hundreds of MB to check and write.
        let keeping = tokio::task::spawn_blocking(move || {
            verify(&bytes, &release.signature, &release.version, &source.key)?;
            source.keep(&release.version, &bytes).map_err(|error| error.to_string())
        });
        keeping.await.map_err(|error| error.to_string())?
    }

    /// A package is there as a whole or not at all, and alone.
    fn keep(&self, version: &Version, bytes: &[u8]) -> std::io::Result<()> {
        self.forget()?;
        std::fs::create_dir_all(&self.dir)?;
        let mut file = tempfile::NamedTempFile::new_in(&self.dir)?;
        std::io::Write::write_all(&mut file, bytes)?;
        file.persist(self.path(version))?;
        Ok(())
    }

    pub fn forget(&self) -> std::io::Result<()> {
        remove(&self.dir)
    }
}

fn remove(dir: &Path) -> std::io::Result<()> {
    match std::fs::remove_dir_all(dir) {
        Err(error) if error.kind() != std::io::ErrorKind::NotFound => Err(error),
        _ => Ok(()),
    }
}

/// With its causes: the first line only says that a request failed.
fn describe(error: &dyn std::error::Error) -> String {
    let causes = std::iter::successors(Some(error), |error| error.source());
    causes.map(ToString::to_string).collect::<Vec<_>>().join(": ")
}
