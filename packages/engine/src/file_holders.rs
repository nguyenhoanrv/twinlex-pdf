//! Which programs have a file open, as Windows tells through its Restart Manager.

use std::iter::once;
use std::os::windows::ffi::OsStrExt;
use std::path::Path;
use std::ptr::null;

use windows_sys::Win32::Foundation::{ERROR_MORE_DATA, ERROR_SUCCESS};
use windows_sys::Win32::System::RestartManager::{CCH_RM_SESSION_KEY, RM_PROCESS_INFO, RmEndSession, RmGetList, RmRegisterResources, RmStartSession};

/// More than hold one file at a time.
const MOST: usize = 16;

/// Their names, each once; none when Windows does not say, or when the file is free again. Takes a moment, so it is for errors.
pub fn names(file: &Path) -> Vec<String> {
    let wide: Vec<u16> = file.as_os_str().encode_wide().chain(once(0)).collect();
    let mut key = [0_u16; CCH_RM_SESSION_KEY as usize + 1];
    let (mut session, mut needed, mut count, mut reasons) = (0, 0, MOST as u32, 0);
    // SAFETY: every pointer is to a value that outlives the call, the arrays have the lengths given, and the path ends with a zero. All zeros
    // are a valid value of `RM_PROCESS_INFO`, which Windows fills in up to `count`.
    let found = unsafe {
        let mut found: [RM_PROCESS_INFO; MOST] = std::mem::zeroed();
        if RmStartSession(&mut session, 0, key.as_mut_ptr()) != ERROR_SUCCESS {
            return Vec::new();
        }
        let mut code = RmRegisterResources(session, 1, &wide.as_ptr(), 0, null(), 0, null());
        if code == ERROR_SUCCESS {
            code = RmGetList(session, &mut needed, &mut count, found.as_mut_ptr(), &mut reasons);
        }
        RmEndSession(session);
        if code != ERROR_SUCCESS && code != ERROR_MORE_DATA {
            return Vec::new();
        }
        found
    };
    let mut names: Vec<String> = Vec::new();
    for info in &found[..MOST.min(count as usize)] {
        let end = info.strAppName.iter().position(|unit| *unit == 0).unwrap_or(info.strAppName.len());
        let name = String::from_utf16_lossy(&info.strAppName[..end]);
        if !name.is_empty() && !names.contains(&name) {
            names.push(name);
        }
    }
    names
}
