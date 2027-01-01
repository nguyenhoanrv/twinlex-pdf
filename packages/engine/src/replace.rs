//! Putting a set of files in place, all of them or none: a translation is made of files that belong together, and a new PDF beside the old
//! paragraph map would lead every note and edit to the wrong place.

use std::io;
use std::path::{Path, PathBuf};
use std::time::Duration;

use crate::file_errors::is_held;
use crate::files::remove_if_there;

const TRIES: usize = 10;
const PAUSE: Duration = Duration::from_millis(200);
/// Where old files go that cannot be put back: nothing ever deletes it.
const RESCUED: &str = "ban-cu-chua-tra-lai";

/// A file that takes the place of another.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Replacement {
    /// On the same disk as its place. `None` takes away what is there.
    pub new: Option<PathBuf>,
    pub place: PathBuf,
}

/// Keeps `file` under another name, without moving it; false when it is not there.
fn keep(file: &Path, kept: &Path) -> io::Result<bool> {
    if !file.exists() {
        return Ok(false);
    }
    // some disks have no links
    std::fs::hard_link(file, kept).or_else(|_| std::fs::copy(file, kept).map(drop))?;
    Ok(true)
}

/// Tries again for about two seconds while another program holds the file: on Windows virus scanners do so for a moment with every new file.
fn patiently<T>(mut work: impl FnMut() -> io::Result<T>) -> io::Result<T> {
    for _ in 0..TRIES {
        match work() {
            Err(e) if is_held(&e) => std::thread::sleep(PAUSE),
            other => return other,
        }
    }
    work()
}

/// Puts the old files back, also after one that could not be: those go into a new folder beside them, which is returned. `done` names places
/// that have a new file now, each with its old one, if there was any.
fn put_back(done: Vec<(&Path, Option<PathBuf>)>) -> io::Result<Option<PathBuf>> {
    let mut lost = Vec::new();
    let mut left = Ok(None);
    for (place, old) in done.into_iter().rev() {
        let back = patiently(|| match &old {
            Some(old) => std::fs::rename(old, place),
            None => remove_if_there(place),
        });
        match (back, old) {
            (Err(_), Some(old)) => lost.push((place, old)),
            (Err(e), None) => left = Err(e),
            (Ok(()), _) => {}
        }
    }
    let Some(beside) = lost.first().and_then(|(place, _)| place.parent()) else { return left };
    let rescued = (1..).map(|n| beside.join(format!("{RESCUED}-{n}"))).find(|folder| !folder.exists()).unwrap_or_default();
    std::fs::create_dir(&rescued)?;
    for (_, old) in lost {
        let name = rescued.join(old.file_name().unwrap_or_default());
        patiently(|| std::fs::rename(&old, &name)).or_else(|_| std::fs::copy(&old, &name).map(drop))?;
    }
    Ok(Some(rescued))
}

/// Puts every file in its place, in this order. At an error those already replaced come back from `kept`, an empty folder on the same disk.
/// The places are in one folder.
pub fn replace_all(files: &[Replacement], kept: &Path) -> io::Result<()> {
    std::fs::create_dir_all(kept)?;
    let mut done: Vec<(&Path, Option<PathBuf>)> = Vec::new();
    for Replacement { new, place } in files {
        let name = place.file_name().unwrap_or_default();
        let old = kept.join(name);
        let replaced = keep(place, &old).and_then(|was_there| {
            patiently(|| match new {
                Some(new) => std::fs::rename(new, place),
                None => remove_if_there(place),
            })?;
            Ok(was_there)
        });
        match replaced {
            Ok(was_there) => done.push((place, was_there.then_some(old))),
            Err(e) => {
                let why = match is_held(&e) {
                    true => format!("{} đang được chương trình khác mở nên không thay được: hãy đóng chương trình đó rồi thử lại", name.display()),
                    false => format!("không thay được {}: {e}", name.display()),
                };
                let more = match put_back(done) {
                    Ok(None) => String::new(),
                    Ok(Some(rescued)) => format!("; một số file cũ chưa trả lại được chỗ cũ, đang nằm trong {}", rescued.display()),
                    Err(other) => format!("; không trả lại được bản cũ: {other}"),
                };
                let kind = if is_held(&e) { io::ErrorKind::PermissionDenied } else { e.kind() };
                return Err(io::Error::new(kind, why + &more));
            }
        }
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    fn read(folder: &Path, name: &str) -> Option<String> {
        std::fs::read_to_string(folder.join(name)).ok()
    }

    fn start() -> (tempfile::TempDir, Vec<Replacement>) {
        let folder = tempfile::tempdir().unwrap();
        for (name, text) in [("a", "old a"), ("gone", "old gone"), ("z", "old z"), ("a.new", "new a"), ("b.new", "new b"), ("z.new", "new z")] {
            std::fs::write(folder.path().join(name), text).unwrap();
        }
        let at = |name: &str| folder.path().join(name);
        let files = [(Some("a.new"), "a"), (Some("b.new"), "b"), (None, "gone"), (Some("z.new"), "z")];
        let files = files.map(|(new, place)| Replacement { new: new.map(at), place: at(place) }).to_vec();
        (folder, files)
    }

    #[test]
    fn all_files_are_replaced() {
        let (folder, files) = start();
        replace_all(&files, &folder.path().join("kept")).unwrap();
        let found = ["a", "b", "gone", "z"].map(|name| read(folder.path(), name));
        assert_eq!(found, [Some("new a".into()), Some("new b".into()), None, Some("new z".into())]);
    }

    #[test]
    fn at_an_error_everything_is_as_before() {
        let (folder, files) = start();
        std::fs::remove_file(folder.path().join("z.new")).unwrap(); // the last one cannot be put in place
        assert_eq!(replace_all(&files, &folder.path().join("kept")).unwrap_err().kind(), io::ErrorKind::NotFound);
        let found = ["a", "b", "gone", "z"].map(|name| read(folder.path(), name));
        assert_eq!(found, [Some("old a".into()), None, Some("old gone".into()), Some("old z".into())]);
    }

    /// The one in the middle cannot be taken away again, as it is a folder.
    #[test]
    fn one_file_that_cannot_be_put_back_does_not_keep_the_others_from_it() {
        let (folder, mut files) = start();
        let at = |name: &str| folder.path().join(name);
        std::fs::create_dir(at("folder.new")).unwrap();
        files.insert(1, Replacement { new: Some(at("folder.new")), place: at("folder") });
        std::fs::remove_file(at("z.new")).unwrap();
        replace_all(&files, &at("kept")).unwrap_err();
        assert_eq!((read(folder.path(), "a"), read(folder.path(), "b")), (Some("old a".into()), None));
    }

    #[test]
    fn an_old_file_that_cannot_be_put_back_is_kept_beside_the_others() {
        let folder = tempfile::tempdir().unwrap();
        let at = |name: &str| folder.path().join(name);
        std::fs::create_dir_all(at("work/old")).unwrap();
        std::fs::create_dir_all(at("held/inside")).unwrap(); // nothing can take its place
        for name in ["a", "held"] {
            std::fs::write(at("work/old").join(name), format!("old {name}")).unwrap();
        }
        let (a, held) = (at("a"), at("held"));
        let done = vec![(&*a, Some(at("work/old/a"))), (&*held, Some(at("work/old/held")))];
        let rescued = put_back(done).unwrap().unwrap();
        std::fs::remove_dir_all(at("work")).unwrap();
        assert_eq!((read(folder.path(), "a"), read(&rescued, "held")), (Some("old a".into()), Some("old held".into())));
        assert_eq!(rescued.parent(), Some(folder.path()));
    }

    /// Opened as MuPDF opens files: others may read it, and not more.
    #[cfg(windows)]
    #[test]
    fn a_file_another_program_holds_is_named() {
        use std::os::windows::fs::OpenOptionsExt;
        let (folder, files) = start();
        let place = folder.path().join("z");
        let hold = || std::fs::File::options().read(true).share_mode(1).open(&place).unwrap();
        let held = hold();
        let error = replace_all(&files, &folder.path().join("kept")).unwrap_err();
        assert!(error.to_string().starts_with("z đang được chương trình khác mở"), "{error}");
        assert_eq!(crate::file_errors::code_of(&error).as_deref(), Some("file_access"));
        assert_eq!(read(folder.path(), "a").as_deref(), Some("old a"));
        drop(held);

        let (folder, files) = start();
        let held = std::fs::File::options().read(true).share_mode(1).open(folder.path().join("z")).unwrap();
        std::thread::spawn(move || {
            std::thread::sleep(PAUSE * 2);
            drop(held);
        });
        replace_all(&files, &folder.path().join("kept")).unwrap(); // it was only for a moment
    }
}
