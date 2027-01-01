//! Hands a command to the Python core, which still does what this engine does not do yet.
//!
//! The caller must not be able to tell: the Python core gets the same arguments, stdin, stdout, stderr, environment and working directory,
//! and its exit code becomes ours. On Unix it takes the place of this process, so signals and the process id stay what the app knows. Windows
//! cannot do that: there it is a child process that ends whenever this one does.

use std::ffi::OsString;
use std::io;
use std::process::Command;

use crate::install;

/// The bundled core next to this executable, or the repository's own when this executable was built in it.
fn command() -> io::Result<Command> {
    let missing = |message| io::Error::new(io::ErrorKind::NotFound, message);
    if let Some(bundle) = install::bundle() {
        let launcher = bundle.launcher().ok_or_else(|| missing("bản twinlex này không có lõi Python, nên không chạy được lệnh với các tham số này"))?;
        let mut command = Command::new(bundle.python());
        // -B: launch.py starts a second Python that writes its bytecode into the user's cache, never into the app. -s: no packages of the user.
        command.args(["-B", "-s"]).arg(launcher);
        return Ok(command);
    }
    let Some(repository) = install::repository() else {
        return Err(missing("không tìm thấy lõi Python cạnh lệnh twinlex: hãy cài lại ứng dụng"));
    };
    let mut command = Command::new("uv");
    command.args(["run", "--project"]).arg(repository).args(["--package", "twinlex", "twinlex"]);
    Ok(command)
}

/// Returns only when the Python core could not be started, on Unix.
#[cfg(unix)]
pub fn run(args: &[OsString]) -> io::Result<i32> {
    use std::os::unix::process::CommandExt;
    Err(command()?.args(args).exec())
}

#[cfg(windows)]
pub fn run(args: &[OsString]) -> io::Result<i32> {
    use windows_sys::Win32::Foundation::TRUE;
    use windows_sys::Win32::System::Console::SetConsoleCtrlHandler;

    /// Ctrl+C in the console also reaches the Python core: it cleans up, and this process waits for it.
    unsafe extern "system" fn ignore(_event: u32) -> i32 {
        TRUE
    }

    // What this process starts from here on ends when it does, also when it is killed.
    let limits = || -> Result<(), win32job::JobError> {
        let mut limits = win32job::ExtendedLimitInfo::new();
        limits.limit_kill_on_job_close();
        let job = win32job::Job::create_with_limit_info(&limits)?;
        job.assign_current_process()?;
        std::mem::forget(job); // closing it would end this process
        Ok(())
    };
    limits().map_err(io::Error::other)?;
    // SAFETY: the handler is a function of this program and touches nothing.
    unsafe { SetConsoleCtrlHandler(Some(ignore), TRUE) };
    let status = command()?.args(args).status()?;
    Ok(status.code().unwrap_or(1))
}
