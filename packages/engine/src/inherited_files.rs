//! Keeps the files this process has open to itself. MuPDF opens PDFs so that every child process gets them too; on Windows the file then cannot
//! be replaced until the child ends, long after this process closed it, and the gateway runs as long as the engine does.

use windows_sys::Win32::Foundation::{GetHandleInformation, HANDLE, HANDLE_FLAG_INHERIT, SetHandleInformation};
use windows_sys::Win32::Storage::FileSystem::{FILE_TYPE_DISK, GetFileType};
use windows_sys::Win32::System::Console::{GetStdHandle, STD_ERROR_HANDLE, STD_INPUT_HANDLE, STD_OUTPUT_HANDLE};
use windows_sys::Win32::System::Threading::{GetCurrentProcess, GetProcessHandleCount};

/// Handles are multiples of four, and low numbers are used first.
const STEP: usize = 4;
const LAST: usize = 1 << 20;

/// Call it just before a child process starts.
pub fn keep() {
    // SAFETY: these calls take any number and answer with an error when no handle has it. Only files lose the flag: the pipes of a child that
    // another thread is starting, and the files this process was given as its own stdin, stdout and stderr, keep it.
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
            if flags & HANDLE_FLAG_INHERIT != 0 && !own.contains(&handle) && GetFileType(handle) == FILE_TYPE_DISK {
                SetHandleInformation(handle, HANDLE_FLAG_INHERIT, 0);
            }
        }
    }
}
