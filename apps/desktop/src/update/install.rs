//! Putting a new version in the place of the one that runs.

use std::path::{Path, PathBuf};

use cargo_packager_resource_resolver::PackageFormat;

/// How this install gets new versions.
#[derive(Clone, Debug, PartialEq)]
pub enum Kind {
    /// The `.app` on macOS.
    Bundle(PathBuf),
    /// The file the AppImage runs from.
    AppImage(PathBuf),
    /// `dpkg` owns it, and asks for an administrator password.
    Deb,
    /// Windows: the setup program closes this app, installs over it and starts it again.
    Setup,
    /// By hand, from the page with the releases.
    ByHand,
    /// macOS: it runs from the disk image, or from where the system put it aside.
    Misplaced,
}

/// The `.app` an executable runs from.
pub fn bundle_of(exe: &Path) -> Option<&Path> {
    exe.ancestors().nth(3).filter(|path| path.extension().is_some_and(|e| e == "app"))
}

pub fn macos_kind(exe: &Path, read_only: bool) -> Kind {
    match bundle_of(exe) {
        None => Kind::ByHand,
        Some(_) if read_only || exe.components().any(|part| part.as_os_str() == "AppTranslocation") => Kind::Misplaced,
        Some(bundle) => Kind::Bundle(bundle.into()),
    }
}

/// `appimage` is the value of `APPIMAGE`: a directory unpacked from an AppImage has none.
pub fn linux_kind(format: Option<PackageFormat>, appimage: Option<PathBuf>, exe: &Path) -> Kind {
    match (format, appimage) {
        (Some(PackageFormat::AppImage), Some(file)) if file.is_file() => Kind::AppImage(file),
        // A package unpacked elsewhere would update /usr and start the old copy again.
        (Some(PackageFormat::Deb), _) if exe.starts_with("/usr") => Kind::Deb,
        _ => Kind::ByHand,
    }
}

/// The setup program leaves its uninstaller next to the app; a copy without one was not installed by it.
pub fn windows_kind(format: Option<PackageFormat>, exe: &Path) -> Kind {
    let installed = exe.with_file_name("uninstall.exe").is_file();
    if matches!(format, Some(PackageFormat::Nsis)) && installed { Kind::Setup } else { Kind::ByHand }
}

/// `/P`: shows its progress and asks nothing. `/R`: starts the app afterwards. `/NS`: makes no shortcuts, those that are there stay.
pub const SETUP_ARGS: [&str; 4] = ["/P", "/R", "/NS", "/UPDATE"];

#[cfg(unix)]
pub fn is_read_only(path: &Path) -> bool {
    // Unknown counts as writable: the install itself reports the failure.
    rustix::fs::statvfs(path).is_ok_and(|volume| volume.f_flag.contains(rustix::fs::StatVfsMountFlags::RDONLY))
}

impl Kind {
    pub fn of_this_app() -> Self {
        let Ok(exe) = std::env::current_exe() else { return Self::ByHand };
        #[cfg(target_os = "macos")]
        return macos_kind(&exe, is_read_only(&exe));
        #[cfg(target_os = "linux")]
        return linux_kind(cargo_packager_resource_resolver::current_format().ok(), std::env::var_os("APPIMAGE").map(Into::into), &exe);
        #[cfg(not(any(target_os = "macos", target_os = "linux")))]
        return windows_kind(cargo_packager_resource_resolver::current_format().ok(), &exe);
    }

    /// The name of its package in the list of a release.
    pub fn target(&self) -> Option<&'static str> {
        let arm = cfg!(target_arch = "aarch64");
        match self {
            Self::Bundle(_) => Some(if arm { "darwin-aarch64" } else { "darwin-x86_64" }),
            Self::AppImage(_) => Some(if arm { "linux-aarch64-appimage" } else { "linux-x86_64-appimage" }),
            Self::Deb => Some(if arm { "linux-aarch64-deb" } else { "linux-x86_64-deb" }),
            Self::Setup => Some(if arm { "windows-aarch64-nsis" } else { "windows-x86_64-nsis" }),
            Self::ByHand | Self::Misplaced => None,
        }
    }

    /// Takes long: it unpacks hundreds of MB, and may wait for a password. `dir` is where the package was kept.
    #[cfg_attr(unix, allow(unused_variables))]
    pub fn install(&self, package: &[u8], dir: &Path) -> Result<(), String> {
        match self {
            #[cfg(unix)]
            Self::Bundle(app) => replace_bundle(app, package),
            #[cfg(unix)]
            Self::AppImage(file) => replace_file(file, package).map_err(|error| error.to_string()),
            #[cfg(unix)]
            Self::Deb => install_deb(package),
            #[cfg(windows)]
            Self::Setup => run_setup(package, dir).map_err(|error| error.to_string()),
            _ => Err("this install does not update itself".into()),
        }
    }

    /// What to start afterwards; the running executable when there is no answer.
    pub fn starts(&self) -> Option<PathBuf> {
        match self {
            Self::Bundle(path) | Self::AppImage(path) => Some(path.clone()),
            _ => None,
        }
    }
}

/// Starts the setup program and does not wait: it can only go on once this app is closed.
#[cfg(windows)]
fn run_setup(package: &[u8], dir: &Path) -> std::io::Result<()> {
    let setup = dir.join("Twinlex.PDF-setup.exe");
    std::fs::write(&setup, package)?;
    std::process::Command::new(setup).args(SETUP_ARGS).spawn()?;
    Ok(())
}

#[cfg(unix)]
fn replace_file(file: &Path, package: &[u8]) -> std::io::Result<()> {
    let permissions = std::fs::metadata(file)?.permissions();
    let mut new = tempfile::NamedTempFile::new_in(file.parent().unwrap_or(Path::new("/")))?;
    std::io::Write::write_all(&mut new, package)?;
    new.as_file().set_permissions(permissions)?;
    new.as_file().sync_all()?;
    new.persist(file)?;
    Ok(())
}

/// Puts the `.app` of a `.tar.gz` in the place of `app`. At every moment one of the two is there.
#[cfg(unix)]
pub fn replace_bundle(app: &Path, package: &[u8]) -> Result<(), String> {
    use rustix::fs::{CWD, RenameFlags, renameat_with};

    let beside = app.parent().unwrap_or(Path::new("/"));
    let mut named = tempfile::Builder::new();
    let named = named.prefix(".twinlex-update-");
    // Only what is on the same volume can be moved in one step; a place the user may not write to needs the administrator anyway.
    let (dir, allowed) = match named.tempdir_in(beside) {
        Ok(dir) => (dir, true),
        Err(error) if error.kind() == std::io::ErrorKind::PermissionDenied => (named.tempdir().map_err(|error| error.to_string())?, false),
        Err(error) => return Err(error.to_string()),
    };
    let unpacked = dir.path().join("new");
    std::fs::create_dir(&unpacked).map_err(|error| error.to_string())?;
    tar::Archive::new(flate2::read::GzDecoder::new(package)).unpack(&unpacked).map_err(|error| format!("the package: {error}"))?;
    let entries = std::fs::read_dir(&unpacked).map_err(|error| error.to_string())?;
    let apps: Vec<PathBuf> = entries.filter_map(|entry| Some(entry.ok()?.path())).filter(|path| path.extension().is_some_and(|e| e == "app")).collect();
    let [new] = apps.as_slice() else { return Err("the package holds no app".into()) };
    if !new.join("Contents/MacOS").is_dir() {
        return Err("the package holds no app".into());
    }
    if !allowed {
        return replace_as_administrator(app, new);
    }
    // The old app is then in `dir`, which goes away.
    if renameat_with(CWD, new, CWD, app, RenameFlags::EXCHANGE).is_ok() {
        return Ok(());
    }
    // A volume that cannot exchange.
    let old = dir.path().join("old");
    std::fs::rename(app, &old).map_err(|error| error.to_string())?;
    if let Err(error) = std::fs::rename(new, app) {
        if let Err(lost) = std::fs::rename(&old, app) {
            // Not to be deleted: it is the only copy.
            return Err(format!("{error}; the old app is in {}: {lost}", dir.keep().display()));
        }
        return Err(error.to_string());
    }
    Ok(())
}

/// One word for the shell, whatever is in it.
#[cfg(unix)]
pub fn quoted(path: &Path) -> String {
    format!("'{}'", path.to_string_lossy().replace('\'', r"'\''"))
}

/// What the administrator runs: the old app goes only after the new one is there, and comes back otherwise.
#[cfg(unix)]
pub fn replacing(app: &Path, new: &Path) -> String {
    let mut old = app.as_os_str().to_owned();
    old.push(".old");
    let (app, new, old) = (quoted(app), quoted(new), quoted(Path::new(&old)));
    format!("rm -rf {old} && mv -f {app} {old} && {{ mv -f {new} {app} || {{ rm -rf {app}; mv -f {old} {app}; exit 1; }}; }} && rm -rf {old}")
}

#[cfg(unix)]
fn replace_as_administrator(app: &Path, new: &Path) -> Result<(), String> {
    let script = replacing(app, new).replace('\\', r"\\").replace('"', "\\\"");
    let asked = std::process::Command::new("/usr/bin/osascript").arg("-e").arg(format!("do shell script \"{script}\" with administrator privileges")).output();
    let asked = asked.map_err(|error| error.to_string())?;
    if asked.status.success() { Ok(()) } else { Err(format!("failed to move the new app: {}", String::from_utf8_lossy(&asked.stderr).trim())) }
}

#[cfg(unix)]
fn install_deb(package: &[u8]) -> Result<(), String> {
    let mut file = tempfile::Builder::new().suffix(".deb").tempfile().map_err(|error| error.to_string())?;
    std::io::Write::write_all(&mut file, package).map_err(|error| error.to_string())?;
    let installed = std::process::Command::new("pkexec").args(["dpkg", "-i"]).arg(file.path()).output();
    let installed = installed.map_err(|error| format!("failed to install .deb package: {error}"))?;
    if installed.status.success() {
        return Ok(());
    }
    Err(format!("failed to install .deb package: {}", String::from_utf8_lossy(&installed.stderr).trim()))
}
