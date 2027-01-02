//! Keeps the files this process has open to itself. MuPDF opens PDFs so that every child process gets them too; on Windows the file then cannot
//! be replaced, moved or deleted until the child ends, long after this process closed it, and the children of the app and the engine run long.
//!
//! Every PDF is opened while [`no_child_starts`] is held, and every child is started with [`start_child`], so none is opened in between. On
//! other systems an open file is in nobody's way, and both do nothing more than take turns.

use std::sync::{PoisonError, RwLock, RwLockReadGuard};

static STARTING: RwLock<()> = RwLock::new(());

/// No child process starts while this is held: hold it while a file is opened.
pub fn no_child_starts() -> RwLockReadGuard<'static, ()> {
    STARTING.read().unwrap_or_else(PoisonError::into_inner)
}

/// Starts a child process with `start`, without the files of this one.
pub fn start_child<T>(start: impl FnOnce() -> T) -> T {
    let _no_file_is_opened = STARTING.write().unwrap_or_else(PoisonError::into_inner);
    #[cfg(windows)]
    keep();
    start()
}

/// Takes the files this process has open, and its own stdin, stdout and stderr, out of what a child inherits. A child that should have one of
/// those three gets a copy, which the standard library makes; one that is not told of it must not keep the reader of the output waiting. Pipes
/// stay as they are: another thread may be starting a child with them.
#[cfg(windows)]
fn keep() {
    use windows_sys::Win32::Foundation::{GetHandleInformation, HANDLE, HANDLE_FLAG_INHERIT, SetHandleInformation};
    use windows_sys::Win32::Storage::FileSystem::{FILE_TYPE_DISK, GetFileType};
    use windows_sys::Win32::System::Console::{GetStdHandle, STD_ERROR_HANDLE, STD_INPUT_HANDLE, STD_OUTPUT_HANDLE};
    use windows_sys::Win32::System::Threading::{GetCurrentProcess, GetProcessHandleCount};

    /// Handles are multiples of four, and low numbers are used first.
    const STEP: usize = 4;
    const LAST: usize = 1 << 20;

    // SAFETY: these calls take any number and answer with an error when no handle has it.
    unsafe {
        let own = [STD_INPUT_HANDLE, STD_OUTPUT_HANDLE, STD_ERROR_HANDLE].map(|which| GetStdHandle(which));
        let mut left = 0;
        GetProcessHandleCount(GetCurrentProcess(), &mut left);
        for handle in (STEP..LAST).step_by(STEP).map(|number| number as HANDLE) {
            if left == 0 {
                break;
            }
            let mut flags = 0;
            if GetHandleInformation(handle, &mut flags) == 0 {
                continue;
            }
            left -= 1;
            if flags & HANDLE_FLAG_INHERIT != 0 && (own.contains(&handle) || GetFileType(handle) == FILE_TYPE_DISK) {
                SetHandleInformation(handle, HANDLE_FLAG_INHERIT, 0);
            }
        }
    }
}
