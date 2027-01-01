use std::fs;
use std::path::{Path, PathBuf};

use crate::bundled_assets::copy_babeldoc_assets;
use crate::cancel::CancellationToken;

const NAMES: [&str; 3] = ["fonts", "cmap", "tiktoken"];
const LINKED: [&str; 4] = ["fonts", "models", "cmap", "tiktoken"];

struct Setup {
    root: tempfile::TempDir,
    bundled: PathBuf,
    cache: PathBuf,
}

impl Setup {
    fn new() -> Self {
        let root = tempfile::tempdir().unwrap();
        let (bundled, cache) = (root.path().join("Ứng dụng/core/models/babeldoc"), root.path().join("Nguyễn Văn Ấ/.cache/babeldoc"));
        for name in NAMES {
            write(&bundled.join(name).join("file"), name);
        }
        fs::create_dir_all(&cache).unwrap();
        Self { root, bundled, cache }
    }

    async fn copy(&self) -> usize {
        copy_babeldoc_assets(Some(&self.bundled), &self.cache, &CancellationToken::new()).await.unwrap()
    }

    fn assert_copied(&self) {
        for name in NAMES {
            assert_eq!(fs::read_to_string(self.cache.join(name).join("file")).unwrap(), name);
            assert!(!is_link(&self.cache.join(name)));
        }
    }
}

fn write(path: &Path, content: &str) {
    fs::create_dir_all(path.parent().unwrap()).unwrap();
    fs::write(path, content).unwrap();
}

fn is_link(path: &Path) -> bool {
    path.symlink_metadata().is_ok_and(|found| found.file_type().is_symlink())
}

/// What versions up to 0.4.10 made: a junction on Windows, a symlink elsewhere.
fn link(target: &Path, path: &Path) {
    #[cfg(unix)]
    std::os::unix::fs::symlink(target, path).unwrap();
    #[cfg(windows)]
    {
        // Put together again with backslashes only: cmd takes what follows a `/` for an option.
        let [path, target] = [path, target].map(|given| given.components().collect::<PathBuf>());
        assert!(std::process::Command::new("cmd").args(["/C", "mklink", "/J"]).arg(path).arg(target).status().unwrap().success());
    }
}

#[tokio::test]
async fn the_first_run_copies_and_the_next_one_does_nothing() {
    let setup = Setup::new();
    assert_eq!(setup.copy().await, 3);
    setup.assert_copied();
    assert_eq!(setup.copy().await, 0);
    assert_eq!(fs::read_dir(setup.cache.join("fonts")).unwrap().count(), 1);
}

#[tokio::test]
async fn links_into_the_app_are_replaced_and_the_app_is_not_written() {
    for deleted in [true, false] {
        let setup = Setup::new();
        let old = setup.root.path().join("old/models/babeldoc");
        for name in LINKED {
            write(&old.join(name).join("old-file"), "old");
            link(&old.join(name), &setup.cache.join(name));
            if deleted {
                fs::remove_dir_all(old.join(name)).unwrap();
            }
        }
        setup.copy().await;
        setup.assert_copied();
        assert!(setup.cache.join("models").symlink_metadata().is_err(), "the layout model is downloaded into a real folder");
        if !deleted {
            assert!(LINKED.iter().all(|name| fs::read_dir(old.join(name)).unwrap().count() == 1));
        }
    }
}

#[tokio::test]
async fn folders_and_links_of_the_user_stay() {
    let setup = Setup::new();
    write(&setup.cache.join("fonts/another-font"), "mine");
    let elsewhere = setup.root.path().join("another-disk");
    fs::create_dir(&elsewhere).unwrap();
    link(&elsewhere, &setup.cache.join("models"));
    setup.copy().await;
    assert_eq!(fs::read_to_string(setup.cache.join("fonts/another-font")).unwrap(), "mine");
    setup.assert_copied();
    assert!(is_link(&setup.cache.join("models")));
}

#[tokio::test]
async fn a_damaged_file_is_replaced() {
    for damaged in ["fo", "fontz"] {
        let setup = Setup::new();
        write(&setup.cache.join("fonts/file"), damaged);
        assert_eq!(setup.copy().await, 3);
        setup.assert_copied();
    }
}

#[tokio::test]
async fn outside_the_app_only_the_old_links_go() {
    let setup = Setup::new();
    let old = setup.root.path().join("old/models/babeldoc/fonts");
    fs::create_dir_all(&old).unwrap();
    link(&old, &setup.cache.join("fonts"));
    assert_eq!(copy_babeldoc_assets(None, &setup.cache, &CancellationToken::new()).await.unwrap(), 0);
    assert!(setup.cache.join("fonts").symlink_metadata().is_err() && old.is_dir());
}
