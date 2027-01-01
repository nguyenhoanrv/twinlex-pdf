//! What lies around the executable: the folder the app ships (`<core>/bin/twinlex` with the Python core and the model gateway beside it),
//! or this repository, when the executable was built in it.

use std::path::{Path, PathBuf};

pub const GATEWAY: &str = if cfg!(windows) { "twinlex-gateway.exe" } else { "twinlex-gateway" };

/// The folder the app ships.
pub struct Bundle(PathBuf);

impl Bundle {
    pub fn python(&self) -> PathBuf {
        self.0.join(if cfg!(windows) { "python/python.exe" } else { "python/bin/python3" })
    }

    pub fn launcher(&self) -> PathBuf {
        self.0.join("launch.py")
    }

    pub fn gateway(&self) -> PathBuf {
        self.0.join("gateway").join(GATEWAY)
    }

    /// The files of BabelDOC that the app carries.
    pub fn babeldoc(&self) -> PathBuf {
        self.0.join("models/babeldoc")
    }
}

/// The executable's own path, with links followed: a link in `~/.local/bin` must lead back to the core.
pub fn executable() -> Option<PathBuf> {
    dunce::canonicalize(std::env::current_exe().ok()?).ok()
}

fn bundle_of(executable: &Path) -> Option<Bundle> {
    let bundle = Bundle(executable.parent().filter(|folder| folder.ends_with("bin"))?.parent()?.to_owned());
    bundle.launcher().is_file().then_some(bundle)
}

pub fn bundle() -> Option<Bundle> {
    bundle_of(&executable()?)
}

/// The root of this repository.
pub fn repository() -> Option<PathBuf> {
    executable()?.ancestors().find(|folder| folder.join("packages/core/pyproject.toml").is_file()).map(Path::to_owned)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_bundle_is_the_folder_with_the_launcher() {
        let root = tempfile::tempdir().unwrap();
        let core = root.path().join("core");
        std::fs::create_dir_all(core.join("bin")).unwrap();
        assert!(bundle_of(&core.join("bin/twinlex")).is_none(), "no launcher");
        std::fs::write(core.join("launch.py"), "").unwrap();
        assert_eq!(bundle_of(&core.join("bin/twinlex")).unwrap().launcher(), core.join("launch.py"));
        assert!(bundle_of(&core.join("other/twinlex")).is_none());
    }

    #[test]
    fn the_repository_is_found_from_its_own_build() {
        assert!(repository().unwrap().join("packages/engine/Cargo.toml").is_file());
    }
}
